mod apply_order;
mod arrows;
mod face;
mod freeform;
mod grid;
mod lanes;
mod sheet;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    App, AppContext, Bounds, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point,
    Render, Role, ScrollHandle, Styled, Subscription, WeakEntity, Window, canvas, div, point, prelude::*, px,
};

use ruqoku_core::cards::{self, CardArrangement, CardFace, CardForm, CardsBoardState, CardsLayout, GridMove};
use ruqoku_core::collections::{self, CollectionKind, CollectionRef, Subject};
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{
    CardPos, DropAt, ItemId, ItemKind, MetaChange, Place, StoreError, TextKind, WritingMode,
};
use ruqoku_core::search::BoardFilter;
use ruqoku_editor::keymap::context::CARDS;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::*;
use crate::notices::{NoticeAction, NoticeKind, Notices};
use crate::popup::{PopupMenu, PopupMenuItem};
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, act};

pub(crate) use self::face::label_tone;

use self::apply_order::OrderPreview;
use self::arrows::Arrow;

/// The room around the freeform board, and what is kept in sight around a
/// card the board scrolls to.
const BOARD_PAD: f32 = 20.0;
const STANDIN_MAX_CHARS: usize = 240;
const FALLBACK_VIEWPORT_WIDTH: f32 = 800.0;
const FALLBACK_VIEWPORT_HEIGHT: f32 = 600.0;

#[derive(Clone, Debug, PartialEq)]
pub enum CardsEvent {
    SelectionChanged,
    ClearFilter,
    OpenItem(ItemId),
    OpenInOther(ItemId),
    BoardStateChanged(CardsBoardState),
}

enum CardEdit {
    Arrow {
        arrow: Arrow,
        input: Entity<InputState>,
        _sub: Subscription,
    },
    Title {
        item: ItemId,
        input: Entity<InputState>,
        _subs: Vec<Subscription>,
    },
    Synopsis {
        item: ItemId,
        input: Entity<TextareaState>,
        original: String,
        _subs: Vec<Subscription>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CardDrop {
    GridCard(ItemId, DropAt),
    GridEnd,
    /// A place among the cards of a lane, and in the manuscript where the drop
    /// moves the card there.
    Lane { lane: usize, place: usize, slot: Option<usize> },
}

#[derive(Clone, Debug)]
struct RubberBand {
    start: Point<Pixels>,
    current: Point<Pixels>,
    base: Vec<ItemId>,
    additive: bool,
}

#[derive(Clone, Debug, Default)]
struct CardText {
    synopsis: String,
    standin: Option<String>,
}

enum FreeformInteraction {
    Idle,
    Connecting {
        from: ItemId,
        pointer: Point<Pixels>,
    },
    Panning {
        button: MouseButton,
        start_window: Point<Pixels>,
        start_pan: (f32, f32),
    },
    DraggingCards {
        items: Vec<(ItemId, CardPos)>,
        start_window: Point<Pixels>,
        delta: (f32, f32),
    },
}

#[derive(PartialEq)]
enum FreeformFit {
    Pending,
    Fitted,
    Manual,
}

struct FreeformState {
    pan: (f32, f32),
    zoom: f32,
    fit: FreeformFit,
    space_held: bool,
    ephemeral: HashMap<ItemId, CardPos>,
    grab: Option<(ItemId, Point<Pixels>)>,
    interaction: FreeformInteraction,
    arrow: Option<Arrow>,
    external_drop_pos: Option<(f32, f32)>,
    order_preview: Option<OrderPreview>,
}

impl Default for FreeformState {
    fn default() -> Self {
        FreeformState {
            pan: (0.0, 0.0),
            zoom: 1.0,
            fit: FreeformFit::Pending,
            space_held: false,
            ephemeral: HashMap::new(),
            grab: None,
            interaction: FreeformInteraction::Idle,
            arrow: None,
            external_drop_pos: None,
            order_preview: None,
        }
    }
}

pub struct CardsView {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    subject: Subject,
    // Totals, text loading and derived Freeform positions use the full
    // subject. Selection, navigation and drawing use only visible cards.
    all_cards: Vec<ItemId>,
    filter: Option<BoardFilter>,
    cards: Vec<ItemId>,
    container: Option<ItemId>,
    /// The runs a multi-selection's cards fall into under headings in the
    /// grid, each with the folder its cards come from; empty when
    /// the grid has no headings.
    runs: Vec<(Option<ItemId>, usize)>,
    cards_at: Option<u64>,
    layout: CardsLayout,
    /// Whether rows of cards start at the right.
    rtl: bool,
    face: CardFace,
    board: CardsBoardState,
    selection: Vec<ItemId>,
    cursor: Option<ItemId>,
    anchor: Option<ItemId>,
    editing: Option<CardEdit>,
    /// The card just written on, whose sheet is on its way back to it.
    folding: Option<ItemId>,
    texts: HashMap<ItemId, CardText>,
    loading_texts: HashSet<ItemId>,
    drop: Option<CardDrop>,
    rubber_band: Option<RubberBand>,
    freeform: FreeformState,
    scroll: ScrollHandle,
    pending_scroll: Option<f32>,
    viewport_width: Rc<Cell<f32>>,
    viewport_height: Rc<Cell<f32>>,
    board_bounds: Rc<Cell<Bounds<Pixels>>>,
    lanes_board_bounds: Rc<Cell<Bounds<Pixels>>>,
    freeform_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The memos that lie over the window, which cards are kept clear of.
    slips: Vec<Bounds<Pixels>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CardsEvent> for CardsView {}

impl Focusable for CardsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CardsView {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        subject: Subject,
        layout: CardsLayout,
        face: CardFace,
        board: CardsBoardState,
        initial_selection: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let subs = vec![
            cx.on_blur(&focus, window, |this: &mut Self, _, cx| this.release_pan(cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.release_pan(cx);
                }
            }),
            cx.observe(&project, |this: &mut Self, _, cx| {
                this.follow_binding(cx);
                this.refresh_cards(cx);
                cx.notify();
            }),
            cx.subscribe(&project, |this: &mut Self, _, ev: &ProjectEvent, cx| {
                this.on_project_event(ev, cx);
            }),
            cx.observe_global::<EditorConfig>(|this: &mut Self, cx| {
                this.follow_binding(cx);
                cx.notify();
            }),
        ];
        let mut view = CardsView {
            project,
            notices,
            focus,
            subject,
            all_cards: Vec::new(),
            filter: None,
            cards: Vec::new(),
            container: None,
            runs: Vec::new(),
            cards_at: None,
            layout: layout.clamped(),
            rtl: false,
            face,
            board,
            selection: Vec::new(),
            cursor: None,
            anchor: None,
            editing: None,
            folding: None,
            texts: HashMap::new(),
            loading_texts: HashSet::new(),
            drop: None,
            rubber_band: None,
            freeform: FreeformState::default(),
            scroll: ScrollHandle::new(),
            pending_scroll: None,
            viewport_width: Rc::new(Cell::new(0.0)),
            viewport_height: Rc::new(Cell::new(0.0)),
            board_bounds: Rc::new(Cell::new(Bounds::default())),
            lanes_board_bounds: Rc::new(Cell::new(Bounds::default())),
            freeform_bounds: Rc::new(Cell::new(Bounds::default())),
            slips: Vec::new(),
            _subs: subs,
        };
        view.follow_binding(cx);
        view.refresh_cards(cx);
        if let Some(id) = initial_selection
            && view.cards.contains(&id)
        {
            view.selection = vec![id.clone()];
            view.cursor = Some(id.clone());
            view.anchor = Some(id);
        }
        view
    }

    /// Takes up which way the book is bound: together with the setting for
    /// cards it decides whether they are slips and where their rows start.
    fn follow_binding(&mut self, cx: &App) {
        let binding = self.project.read(cx).binding();
        self.rtl = cx.global::<EditorConfig>().settings().cards_direction.rtl(binding);
        let form = CardForm::of(self.board.arrangement, binding == WritingMode::Vertical);
        if self.layout.form != form {
            self.layout.form = form;
            if self.freeform.fit == FreeformFit::Fitted {
                self.freeform.fit = FreeformFit::Pending;
            }
        }
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn set_subject(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if self.subject != subject {
            self.subject = subject;
            self.filter = None;
            self.cards_at = None;
            self.drop = None;
            self.rubber_band = None;
            self.freeform = FreeformState::default();
            self.refresh_cards(cx);
            cx.notify();
        }
    }

    pub fn board_state(&self) -> &CardsBoardState {
        &self.board
    }

    pub fn set_board_state(&mut self, state: CardsBoardState, cx: &mut Context<Self>) {
        if self.board != state {
            let arrangement_changed = self.board.arrangement != state.arrangement;
            self.board = state;
            if arrangement_changed {
                self.drop = None;
                self.rubber_band = None;
                self.freeform.fit = FreeformFit::Pending;
                self.freeform.space_held = false;
                self.freeform.grab = None;
                self.freeform.interaction = FreeformInteraction::Idle;
                self.freeform.arrow = None;
                if matches!(self.editing, Some(CardEdit::Arrow { .. })) {
                    self.editing = None;
                }
                self.freeform.external_drop_pos = None;
                self.freeform.order_preview = None;
                self.folding = None;
                self.follow_binding(cx);
            }
            cx.emit(CardsEvent::BoardStateChanged(self.board.clone()));
            cx.notify();
        }
    }

    pub fn set_arrangement(&mut self, arr: CardArrangement, cx: &mut Context<Self>) {
        if self.board.arrangement != arr {
            let mut next = self.board.clone();
            next.arrangement = arr;
            self.set_board_state(next, cx);
        }
    }

    fn manual_collection_id(&self, cx: &App) -> Option<String> {
        let Subject::Collection(CollectionRef::User(id)) = &self.subject else {
            return None;
        };
        let col = self.project.read(cx).project().collection(id)?;
        matches!(col.kind, CollectionKind::Manual { .. }).then(|| id.clone())
    }

    fn can_reorder(&self, cx: &App) -> bool {
        self.filter.is_none() && (self.container.is_some() || self.manual_collection_id(cx).is_some())
    }

    pub(crate) fn filter_counts(&self) -> Option<(usize, usize)> {
        self.filter.as_ref().map(|_| (self.cards.len(), self.all_cards.len()))
    }

    pub(crate) fn set_filter(&mut self, filter: Option<BoardFilter>, cx: &mut Context<Self>) {
        if filter.is_none() && self.filter.is_none() {
            return;
        }
        self.filter = filter;
        self.drop = None;
        self.rubber_band = None;
        self.freeform.interaction = FreeformInteraction::Idle;
        self.freeform.grab = None;
        self.freeform.external_drop_pos = None;
        self.freeform.order_preview = None;
        self.apply_filter(cx);
        cx.notify();
    }

    pub fn cards(&self) -> &[ItemId] {
        &self.cards
    }

    pub fn is_single_container(&self) -> bool {
        self.container.is_some()
    }

    pub fn selection(&self) -> Vec<ItemId> {
        if self.selection.len() <= 1 {
            return self.selection.clone();
        }
        // A connected group can span the board. Return it in manuscript
        // order without scanning the group again for every card.
        let selected: HashSet<_> = self.selection.iter().collect();
        self.cards.iter().filter(|id| selected.contains(id)).cloned().collect()
    }

    pub fn layout(&self) -> CardsLayout {
        self.layout
    }

    pub(crate) fn set_face(&mut self, face: &CardFace, cx: &mut Context<Self>) {
        self.face.clone_from(face);
        cx.notify();
    }

    pub fn set_layout(&mut self, layout: CardsLayout, cx: &mut Context<Self>) {
        // The pane keeps what the writer chose. The form is the board's own.
        let next = CardsLayout { form: self.layout.form, ..layout.clamped() };
        if self.layout != next {
            self.layout = next;
            cx.notify();
        }
    }

    pub fn scroll_y(&self) -> f32 {
        self.scroll.offset().y.as_f32()
    }

    pub fn restore_scroll(&mut self, y: f32, cx: &mut Context<Self>) {
        self.pending_scroll = Some(y);
        cx.notify();
    }

    pub fn title_input(&self) -> Option<&Entity<InputState>> {
        match &self.editing {
            Some(CardEdit::Title { input, .. }) => Some(input),
            _ => None,
        }
    }

    pub fn synopsis_input(&self) -> Option<&Entity<TextareaState>> {
        match &self.editing {
            Some(CardEdit::Synopsis { input, .. }) => Some(input),
            _ => None,
        }
    }

    /// Returns `(card_count, total_chars, selected_count)` for the band.
    pub fn footer_stats(&self, cx: &mut App) -> (usize, usize, usize) {
        let is_collection = matches!(self.subject, Subject::Collection(_));
        let total = self.project.update(cx, |m, cx| {
            let basis = m.project().manifest().primary_count;
            let mut seen = HashSet::new();
            let mut sum = 0;
            for card in &self.all_cards {
                if is_collection {
                    if m.project().is_document(card) && seen.insert(card.clone()) {
                        sum += m.counts(card, cx).unwrap_or_default().primary(basis);
                    }
                } else {
                    for id in m.project().subtree(card) {
                        if m.project().is_document(&id) && seen.insert(id.clone()) {
                            sum += m.counts(&id, cx).unwrap_or_default().primary(basis);
                        }
                    }
                }
            }
            sum
        });
        (self.all_cards.len(), total, self.selection().len())
    }

    /// The board's width and height: each as the viewport measured it, else
    /// as the scroll area or the freeform canvas last had it, else a stand-in.
    fn effective_viewport(&self) -> (f32, f32) {
        let pick = |measured: f32, scroll: Pixels, freeform: Pixels, fallback: f32| {
            [measured, scroll.as_f32(), freeform.as_f32()].into_iter().find(|&v| v > 0.0).unwrap_or(fallback)
        };
        let (scroll, freeform) = (self.scroll.bounds().size, self.freeform_bounds.get().size);
        (
            pick(self.viewport_width.get(), scroll.width, freeform.width, FALLBACK_VIEWPORT_WIDTH),
            pick(self.viewport_height.get(), scroll.height, freeform.height, FALLBACK_VIEWPORT_HEIGHT),
        )
    }

    /// The number of cards in each of the grid's runs.
    fn run_sizes(&self) -> Vec<usize> {
        self.runs.iter().map(|(_, n)| *n).collect()
    }

    fn refresh_cards(&mut self, cx: &mut Context<Self>) {
        let rev = self.project.read(cx).project().revision();
        let (cards, container) = match &self.subject {
            Subject::Items(ids) => {
                if self.cards_at == Some(rev) {
                    return;
                }
                let p = self.project.read(cx).project();
                cards::card_items(p, ids)
            }
            Subject::Collection(col) => {
                let col = col.clone();
                let cards = self.project.update(cx, |m, cx| m.collection_members(&col, cx));
                if self.cards_at == Some(rev) && self.all_cards == cards && self.container.is_none() {
                    return;
                }
                (cards, None)
            }
        };
        let docs = {
            let p = self.project.read(cx).project();
            let mut seen = HashSet::new();
            let mut docs = Vec::new();
            for card in &cards {
                for id in p.subtree(card) {
                    if p.is_document(&id) && seen.insert(id.clone()) {
                        docs.push(id);
                    }
                }
            }
            docs
        };
        self.cards_at = Some(rev);
        self.all_cards = cards;
        self.container = container;

        let card_set: HashSet<&ItemId> = self.all_cards.iter().collect();
        self.texts.retain(|id, _| card_set.contains(id));
        self.loading_texts.retain(|id| card_set.contains(id));
        self.freeform.ephemeral.retain(|id, _| card_set.contains(id));
        self.apply_filter(cx);
        if !docs.is_empty() {
            self.project.update(cx, |m, cx| m.ensure_counted(&docs, cx));
        }
        self.load_missing_texts(cx);
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let project = self.project.read(cx).project();
        if let Some(filter) = &self.filter {
            let lang = cx.lang();
            // Tab may have just renamed the card out of the results. Keep
            // the synopsis editor in the view until the writer is done.
            self.cards = self.all_cards.iter()
                .filter(|&id| {
                    matches!(&self.editing, Some(CardEdit::Synopsis { item, .. }) if item == id)
                        || filter.matches(project, id, self.texts.get(id).map(|t| t.synopsis.as_str()), lang)
                })
                .cloned()
                .collect();
        } else {
            self.cards.clone_from(&self.all_cards);
        }
        self.runs = match &self.subject {
            Subject::Items(ids) => cards::parent_runs(project, ids, &self.cards),
            Subject::Collection(_) => Vec::new(),
        };
        let card_set: HashSet<&ItemId> = self.cards.iter().collect();
        if let Some(arrow) = &self.freeform.arrow
            && (!card_set.contains(&arrow.from) || !card_set.contains(&arrow.to) || !self.has_arrow(arrow, cx))
        {
            self.freeform.arrow = None;
            if matches!(self.editing, Some(CardEdit::Arrow { .. })) {
                self.editing = None;
            }
        }
        let before = self.selection.len();
        self.selection.retain(|id| card_set.contains(id));
        if self.cursor.as_ref().is_some_and(|id| !card_set.contains(id)) {
            self.cursor = self.selection.first().cloned();
        }
        if self.anchor.as_ref().is_some_and(|id| !card_set.contains(id)) {
            self.anchor = self.cursor.clone();
        }
        if self.selection.len() != before {
            cx.emit(CardsEvent::SelectionChanged);
        }
    }

    fn load_missing_texts(&mut self, cx: &mut Context<Self>) {
        let mut jobs = Vec::new();
        {
            let m = self.project.read(cx);
            let p = m.project();
            for id in &self.all_cards {
                if self.texts.contains_key(id) || self.loading_texts.contains(id) {
                    continue;
                }
                let syn_file = p.plain_file(id, TextKind::Synopsis);
                let (open_standin, body_file) = if p.is_document(id) {
                    match m.open_doc(id) {
                        Some(doc) => {
                            let s = cards::text_standin(doc.read(cx).doc(), STANDIN_MAX_CHARS);
                            (Some(s), None)
                        }
                        None => (None, Some(p.body_file(id))),
                    }
                } else {
                    (None, None)
                };
                jobs.push((id.clone(), syn_file, open_standin, body_file));
            }
        }
        if jobs.is_empty() {
            return;
        }
        for (id, _, _, _) in &jobs {
            self.loading_texts.insert(id.clone());
        }
        let read = cx.background_spawn(async move {
            jobs.into_iter()
                .map(|(id, syn_file, open_standin, body_file)| {
                    let synopsis = syn_file.read().unwrap_or_default();
                    let standin = if synopsis.trim().is_empty() {
                        let raw = match open_standin {
                            Some(s) => Some(s),
                            None => body_file
                                .and_then(|f| f.read().ok())
                                .map(|b| cards::text_standin(&b.doc, STANDIN_MAX_CHARS)),
                        };
                        raw.filter(|s| !s.trim().is_empty())
                    } else {
                        None
                    };
                    (id, CardText { synopsis, standin })
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let loaded = read.await;
            let _ = this.update(cx, |this: &mut CardsView, cx| {
                for (id, text) in loaded {
                    if this.loading_texts.remove(&id) {
                        this.texts.entry(id).or_insert(text);
                    }
                }
                if this.filter.is_some() {
                    this.apply_filter(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_project_event(&mut self, ev: &ProjectEvent, cx: &mut Context<Self>) {
        let is_collection = matches!(self.subject, Subject::Collection(_));
        match ev {
            ProjectEvent::PlainChanged(id, TextKind::Synopsis, text) if self.all_cards.contains(id) => {
                if text.trim().is_empty() {
                    let standin = self.compute_open_standin(id, cx);
                    if standin.is_some() || !self.project.read(cx).project().is_document(id) {
                        self.texts.insert(id.clone(), CardText { synopsis: text.clone(), standin });
                    } else {
                        self.texts.remove(id);
                        self.loading_texts.remove(id);
                        self.load_missing_texts(cx);
                    }
                } else {
                    self.texts.insert(id.clone(), CardText { synopsis: text.clone(), standin: None });
                }
                if is_collection {
                    self.refresh_cards(cx);
                }
                if self.filter.is_some() {
                    self.apply_filter(cx);
                }
                cx.notify();
            }
            ProjectEvent::PlainSaved(_) if is_collection => {
                self.refresh_cards(cx);
                cx.notify();
            }
            ProjectEvent::TextChanged(id) => {
                let mut changed = false;
                if self.all_cards.contains(id) {
                    let needs_standin = self.texts.get(id).is_some_and(|t| t.synopsis.trim().is_empty());
                    if needs_standin {
                        if let Some(standin) = self.compute_open_standin(id, cx) {
                            if let Some(entry) = self.texts.get_mut(id) {
                                entry.standin = Some(standin);
                            }
                        } else if self.project.read(cx).open_doc(id).is_some() {
                            if let Some(entry) = self.texts.get_mut(id) {
                                entry.standin = None;
                            }
                        } else {
                            self.texts.remove(id);
                            self.loading_texts.remove(id);
                            self.load_missing_texts(cx);
                        }
                    }
                    changed = true;
                }
                if is_collection {
                    self.refresh_cards(cx);
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }
            ProjectEvent::Counted => {
                if is_collection {
                    self.refresh_cards(cx);
                }
                cx.notify();
            }
            ProjectEvent::ThumbnailDone(id) | ProjectEvent::PictureChanged(id) if self.cards.contains(id) => {
                cx.notify();
            }
            _ => {}
        }
    }

    fn compute_open_standin(&self, id: &ItemId, cx: &App) -> Option<String> {
        let doc = self.project.read(cx).open_doc(id)?;
        let s = cards::text_standin(doc.read(cx).doc(), STANDIN_MAX_CHARS);
        (!s.trim().is_empty()).then_some(s)
    }

    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
    }

    pub fn select_only(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if !self.cards.contains(id) {
            return;
        }
        self.freeform.arrow = None;
        let changed = self.selection.as_slice() != std::slice::from_ref(id);
        self.selection = vec![id.clone()];
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        if changed {
            cx.emit(CardsEvent::SelectionChanged);
        }
        cx.notify();
    }

    pub fn toggle_selected(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if !self.cards.contains(id) {
            return;
        }
        self.freeform.arrow = None;
        match self.selection.iter().position(|s| s == id) {
            Some(i) => {
                self.selection.remove(i);
            }
            None => self.selection.push(id.clone()),
        }
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        cx.emit(CardsEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_range(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let anchor = self.anchor.clone().unwrap_or_else(|| id.clone());
        let (Some(a), Some(b)) =
            (self.cards.iter().position(|c| *c == anchor), self.cards.iter().position(|c| c == id))
        else {
            return self.select_only(id, cx);
        };
        let (lo, hi) = (a.min(b), a.max(b));
        self.extend_selection_to(id, self.cards[lo..=hi].to_vec(), cx);
    }

    fn extend_selection_to(&mut self, id: &ItemId, next: Vec<ItemId>, cx: &mut Context<Self>) {
        self.freeform.arrow = None;
        let changed = self.selection != next;
        self.selection = next;
        self.cursor = Some(id.clone());
        if changed {
            cx.emit(CardsEvent::SelectionChanged);
        }
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        if self.cards.is_empty() {
            return;
        }
        self.freeform.arrow = None;
        let changed = self.selection != self.cards;
        self.selection = self.cards.clone();
        if self.cursor.is_none() {
            self.cursor = self.cards.first().cloned();
        }
        if self.anchor.is_none() {
            self.anchor = self.cursor.clone();
        }
        if changed {
            cx.emit(CardsEvent::SelectionChanged);
        }
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.freeform.arrow.take().is_some() {
            cx.notify();
        }
        if !self.selection.is_empty() {
            self.selection.clear();
            self.cursor = None;
            self.anchor = None;
            cx.emit(CardsEvent::SelectionChanged);
            cx.notify();
        }
    }

    fn select_kept(&mut self, items: &[ItemId], cx: &mut Context<Self>) {
        let kept: Vec<ItemId> = self.cards.iter().filter(|id| items.contains(id)).cloned().collect();
        if !kept.is_empty() {
            self.freeform.arrow = None;
            let changed = self.selection != kept;
            self.cursor = kept.first().cloned();
            self.anchor = self.cursor.clone();
            self.selection = kept;
            if changed {
                cx.emit(CardsEvent::SelectionChanged);
            }
        }
    }

    /// Starts a rubber band at `local`, adding to the selection when
    /// secondary or shift is held and in place of it otherwise.
    fn start_rubber_band(&mut self, ev: &MouseDownEvent, local: Point<Pixels>, cx: &mut Context<Self>) {
        self.freeform.arrow = None;
        let additive = ev.modifiers.secondary(cx) || ev.modifiers.shift;
        if !additive {
            self.clear_selection(cx);
        }
        self.rubber_band = Some(RubberBand {
            start: local,
            current: local,
            base: if additive { self.selection.clone() } else { Vec::new() },
            additive,
        });
        cx.notify();
    }

    /// Stretches the rubber band to `local` and returns its two corners. It
    /// drops the band once the left button is up.
    fn drag_rubber_band(
        &mut self,
        ev: &MouseMoveEvent,
        local: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<(Point<Pixels>, Point<Pixels>)> {
        if ev.pressed_button != Some(MouseButton::Left) {
            if self.rubber_band.take().is_some() {
                cx.notify();
            }
            return None;
        }
        let rb = self.rubber_band.as_mut()?;
        rb.current = local;
        Some((rb.start, rb.current))
    }

    fn apply_rubber_band_indices(&mut self, indices: Vec<usize>, cx: &mut Context<Self>) {
        let Some(rb) = &self.rubber_band else { return };
        let mut next: Vec<ItemId> = if rb.additive { rb.base.clone() } else { Vec::new() };
        for i in indices {
            if let Some(id) = self.cards.get(i)
                && !next.contains(id)
            {
                next.push(id.clone());
            }
        }
        if self.selection != next {
            self.selection = next;
            self.cursor = self.selection.last().cloned();
            if self.anchor.is_none() {
                self.anchor = self.selection.first().cloned();
            }
            cx.emit(CardsEvent::SelectionChanged);
        }
    }

    pub fn step_selection(&mut self, dir: GridMove, extend: bool, cx: &mut Context<Self>) {
        if self.cards.is_empty() {
            return;
        }
        match self.board.arrangement {
            CardArrangement::Grid => {
                let cols = self.card_grid().cols;
                let cur = self.cursor.as_ref().and_then(|c| self.cards.iter().position(|id| id == c));
                let next_idx = match cur {
                    Some(i) => cards::step_index(&self.run_sizes(), i, self.cards.len(), cols, dir, self.rtl),
                    None => 0,
                };
                let id = self.cards[next_idx].clone();
                self.scroll_card_into_view(next_idx);
                if extend {
                    self.select_range(&id, cx);
                } else {
                    self.select_only(&id, cx);
                }
            }
            CardArrangement::Lanes => self.step_lanes_selection(dir, extend, cx),
            CardArrangement::Freeform => self.step_freeform_selection(dir, extend, cx),
        }
    }

    /// How much of the board can be seen, in height.
    fn viewport_h(&self) -> f32 {
        self.viewport_height.get().max(self.scroll.bounds().size.height.as_f32())
    }

    /// The height to draw cards for, which a board's first frame has yet to
    /// measure.
    fn sight_h(&self) -> f32 {
        Some(self.viewport_h()).filter(|h| *h > 0.0).unwrap_or(FALLBACK_VIEWPORT_HEIGHT)
    }

    /// How far a board `height` high is scrolled down.
    fn scrolled(&self, height: f32) -> f32 {
        (-self.scroll.offset().y.as_f32()).clamp(0.0, (height - self.viewport_h()).max(0.0))
    }

    fn scroll_vertical_range_into_view(&self, y: f32, h: f32) {
        let viewport_h = self.viewport_h();
        if viewport_h <= 0.0 {
            return;
        }
        let off = self.scroll.offset();
        let visible_top = -off.y.as_f32();
        let visible_bottom = visible_top + viewport_h;
        let top = (y - BOARD_PAD).max(0.0);
        let bottom = y + h + BOARD_PAD;
        let new_y = if top < visible_top {
            -top
        } else if bottom > visible_bottom {
            -(bottom - viewport_h).max(0.0)
        } else {
            off.y.as_f32()
        };
        if (new_y - off.y.as_f32()).abs() > 0.5 {
            self.scroll.set_offset(point(off.x, px(new_y)));
        }
    }

    fn targets(&self, id: &ItemId) -> Vec<ItemId> {
        if self.selection.contains(id) { self.selection() } else { vec![id.clone()] }
    }

    fn active_card(&self) -> Option<ItemId> {
        self.cursor
            .clone()
            .filter(|id| self.selection.contains(id))
            .or_else(|| self.selection().into_iter().next())
    }

    /// Adds a card after the chosen one, or at the end where none is, and
    /// goes on to its title.
    pub fn new_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_card(self.active_card(), window, cx);
    }

    fn add_card(&mut self, after: Option<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(container) = self.container.clone() else { return };
        self.commit_edit(false, window, cx);
        self.set_filter(None, cx);
        cx.emit(CardsEvent::ClearFilter);
        let freeform_anchor = (self.board.arrangement == CardArrangement::Freeform).then(|| {
            let existing = self.resolve_freeform_positions(cx);
            let anchor = after
                .as_ref()
                .and_then(|sel| self.cards.iter().position(|c| c == sel))
                .and_then(|i| existing.get(i).copied());
            (existing, anchor)
        });
        let place = match after {
            Some(sel) => Place::After(sel),
            None => Place::LastIn(container),
        };
        match self.project.update(cx, |p, cx| p.command(cx, |s| s.create_item(ItemKind::Text, "", place))) {
            Ok(id) => {
                if let Some((existing, anchor)) = freeform_anchor {
                    let slips = self.slips_on_board();
                    let spot =
                        cards::freeform_clear_spot(&existing, &slips, anchor, self.layout, BOARD_PAD, self.rtl);
                    self.move_freeform_cards(&[(id.clone(), spot)], cx);
                    self.refresh_cards(cx);
                    self.select_only(&id, cx);
                    self.pan_freeform_pos_into_view(spot, cx);
                } else {
                    self.refresh_cards(cx);
                    self.select_only(&id, cx);
                    if let Some(idx) = self.cards.iter().position(|c| c == &id) {
                        match self.board.arrangement {
                            CardArrangement::Grid => self.scroll_card_into_view(idx),
                            CardArrangement::Lanes => self.scroll_lane_card_into_view(idx, cx),
                            CardArrangement::Freeform => {}
                        }
                    }
                }
                self.edit_title(&id, true, window, cx);
            }
            Err(e) => self.refused(e, cx),
        }
    }

    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active_card() {
            cx.emit(CardsEvent::OpenItem(id));
        }
    }

    pub fn start_rename(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_title(id, false, window, cx);
    }

    fn edit_title(&mut self, id: &ItemId, new_card: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        let p = self.project.read(cx).project();
        if p.is_fixed_root(id) || p.in_trash(id) {
            return;
        }
        let Some(title) = p.item(id).map(|it| it.title.clone()) else { return };
        let placeholder = cx.t("item.untitled");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(title));
        let item = id.clone();
        let subs =
            vec![cx.subscribe_in(&input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { secondary: false, shift: false } if new_card => {
                    this.start_synopsis_edit(&item, window, cx);
                }
                InputEvent::PressEnter { .. } => this.commit_edit(true, window, cx),
                InputEvent::Blur => this.commit_edit(false, window, cx),
                _ => {}
            })];
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.editing = Some(CardEdit::Title { item: id.clone(), input, _subs: subs });
        cx.notify();
    }

    pub fn start_synopsis_edit(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        let p = self.project.read(cx).project();
        if p.item(id).is_none_or(|it| it.kind == ItemKind::Root) {
            return;
        }
        // A fast Enter can beat the board's background read of a new card.
        let Some(original) =
            self.texts.get(id).map(|t| t.synopsis.clone()).or_else(|| p.plain_file(id, TextKind::Synopsis).read().ok())
        else {
            self.focus.focus(window, cx);
            return;
        };
        let placeholder = cx.t("inspector.synopsis_hint");
        let initial = original.clone();
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder).default_value(initial));
        let subs = vec![cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Blur) {
                this.commit_edit(false, window, cx);
            }
        })];
        input.update(cx, |s, cx| {
            s.focus(window, cx);
        });
        self.editing = Some(CardEdit::Synopsis { item: id.clone(), input, original, _subs: subs });
        cx.notify();
    }

    pub fn commit_edit(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let edited = self.edited_card().cloned();
        let Some(edit) = self.editing.take() else { return };
        self.folding = edited;
        match edit {
            CardEdit::Arrow { arrow, input, .. } => {
                self.commit_arrow_label(arrow, input.read(cx).value().trim(), cx);
            }
            CardEdit::Title { item, input, .. } => {
                let new = input.read(cx).value().trim().to_string();
                let old = self.project.read(cx).project().item(&item).map(|i| i.title.clone()).unwrap_or_default();
                if new != old
                    && let Err(e) = self.project.update(cx, |p, cx| p.command(cx, |s| s.rename(&item, &new)))
                {
                    self.refused(e, cx);
                }
            }
            CardEdit::Synopsis { item, input, original, .. } => {
                let new = input.read(cx).value().to_string();
                if new != original {
                    self.project.update(cx, |p, cx| p.save_plain(&item, TextKind::Synopsis, &new, cx));
                } else if self.filter.is_some() {
                    self.apply_filter(cx);
                }
            }
        }
        if refocus {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let edited = self.edited_card().cloned();
        if let Some(edit) = self.editing.take() {
            self.folding = edited;
            if self.filter.is_some() && matches!(edit, CardEdit::Synopsis { .. }) {
                self.apply_filter(cx);
            }
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn trash_selected(&mut self, cx: &mut Context<Self>) {
        let ids = self.selection();
        self.trash(&ids, cx);
    }

    fn trash(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let ids: Vec<ItemId> = ids.iter().filter(|id| p.is_collectible(id)).cloned().collect();
        if ids.is_empty() {
            return;
        }
        let first_idx = self.cards.iter().position(|c| ids.contains(c));
        match self.project.update(cx, |p, cx| p.command(cx, |s| s.move_to_trash(&ids))) {
            Ok(()) => {
                self.refresh_cards(cx);
                let next = first_idx
                    .and_then(|i| self.cards.get(i.min(self.cards.len().saturating_sub(1))))
                    .cloned();
                match next {
                    Some(n) => self.select_only(&n, cx),
                    None => self.clear_selection(cx),
                }
                self.notices.update(cx, |n, cx| {
                    let undo = Some(NoticeAction::UndoTree);
                    n.post_with(cx.t("tree.trashed"), Vec::new(), NoticeKind::Done, false, undo, cx)
                });
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        match self.project.update(cx, |p, cx| p.undo_tree(redo, cx)) {
            None => {}
            Some(Ok(o)) => {
                self.refresh_cards(cx);
                if let Some(s) = o.subject.filter(|s| self.cards.contains(s)) {
                    self.select_only(&s, cx);
                }
                cx.notify();
            }
            Some(Err(e)) => self.refused(e, cx),
        }
    }

    fn set_meta(&mut self, ids: &[ItemId], change: MetaChange, cx: &mut Context<Self>) {
        if let Err(e) = self.project.update(cx, |p, cx| p.command(cx, |s| s.set_meta(ids, change))) {
            self.refused(e, cx);
        }
        cx.notify();
    }

    pub fn remove_from_collection(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let Some(col_id) = self.manual_collection_id(cx) else { return };
        if ids.is_empty() {
            return;
        }
        let first_idx = self.cards.iter().position(|c| ids.contains(c));
        match self.project.update(cx, |p, cx| p.remove_from_collection(&col_id, ids, cx)) {
            Ok(_) => {
                self.refresh_cards(cx);
                let next = first_idx
                    .and_then(|i| self.cards.get(i.min(self.cards.len().saturating_sub(1))))
                    .cloned();
                match next {
                    Some(n) => self.select_only(&n, cx),
                    None => self.clear_selection(cx),
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// Reorders or nests `items` on a single-container board, or reorders/adds
    /// them in a manual collection without moving manuscript items.
    /// `target: Some((id, at))` drops relative to a card; `None` appends to the end.
    pub fn drop_items(&mut self, target: Option<(&ItemId, DropAt)>, items: &[ItemId], cx: &mut Context<Self>) {
        self.drop = None;
        if !self.can_reorder(cx) || items.is_empty() {
            cx.notify();
            return;
        }
        if let Some(col_id) = self.manual_collection_id(cx) {
            let current = self.project.read(cx).project().manual_collection_members(&col_id);
            let order = collections::drop_order(&current, items, |rest| match target {
                Some((target_id, at)) => {
                    let pos = rest.iter().position(|id| id == target_id)?;
                    Some(match at {
                        DropAt::Before => pos,
                        DropAt::After | DropAt::Into => pos + 1,
                    })
                }
                None => Some(rest.len()),
            });
            match self
                .project
                .update(cx, |p, cx| p.command(cx, |s| s.place_in_collection(&col_id, items, &order, &[])))
            {
                Ok(_) => {
                    self.refresh_cards(cx);
                    self.select_kept(items, cx);
                }
                Err(e) => self.refused(e, cx),
            }
            cx.notify();
            return;
        }
        let Some(container) = self.container.clone() else {
            cx.notify();
            return;
        };
        let place = match target {
            Some((target_id, at)) => {
                if items.contains(target_id) {
                    cx.notify();
                    return;
                }
                let p = self.project.read(cx).project();
                match p.drop_place(target_id, at, false) {
                    Some(place) => place,
                    None => {
                        self.refused(StoreError::CannotHold, cx);
                        cx.notify();
                        return;
                    }
                }
            }
            None => Place::LastIn(container),
        };
        match self.project.update(cx, |p, cx| p.command(cx, |s| s.move_items(items, place))) {
            Ok(()) => {
                self.refresh_cards(cx);
                self.select_kept(items, cx);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn board_mouse_up(&mut self, cx: &mut Context<Self>) {
        let mut changed = self.rubber_band.take().is_some();
        if self.freeform.grab.take().is_some() {
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn card_click(&mut self, id: &ItemId, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.freeform.grab = None;
        if self.editing.is_some() {
            self.commit_edit(false, window, cx);
        }
        self.focus.focus(window, cx);
        let m = ev.modifiers();
        if m.secondary(cx) {
            self.toggle_selected(id, cx);
        } else if m.shift {
            if let Some(group) = self.connected_group(id, cx) {
                self.extend_selection_to(id, group, cx);
            } else {
                self.select_range(id, cx);
            }
        } else {
            self.select_only(id, cx);
        }
    }

    fn render_rubber_band(&self, c: &Chrome) -> Option<Div> {
        self.rubber_band.as_ref().and_then(|rb| {
            let w = (rb.start.x - rb.current.x).abs();
            let h = (rb.start.y - rb.current.y).abs();
            (w.as_f32() > 2.0 || h.as_f32() > 2.0).then(|| {
                let x0 = rb.start.x.min(rb.current.x);
                let y0 = rb.start.y.min(rb.current.y);
                div()
                    .absolute()
                    .left(x0)
                    .top(y0)
                    .w(w)
                    .h(h)
                    .when(!c.eink, |d| d.bg(c.accent.opacity(0.12)))
                    .border_1()
                    .border_color(c.accent)
            })
        })
    }

    fn render_empty_hint(&self, lang: Lang, c: &Chrome) -> Div {
        div()
            .debug_selector(|| "cards-empty".into())
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .ui_body()
            .text_color(c.muted)
            .child(lang.t(if self.filter.is_some() { "board.filter_none" } else { "cards.empty" }))
    }
}

fn card_context_menu(
    view: &WeakEntity<CardsView>,
    id: &ItemId,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(v) = view.upgrade() else { return menu };
    let lang = cx.lang();
    let targets = v.read(cx).targets(id);
    let project = v.read(cx).project.clone();
    let p = project.read(cx).project();
    if p.item(id).is_none() {
        return menu;
    }
    let manifest = p.manifest().clone();
    let one = targets.len() == 1;
    let label_now = widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.label.clone()));
    let status_now = widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.status.clone()));

    let (id_open, id_other, id_rename, id_syn) = (id.clone(), id.clone(), id.clone(), id.clone());
    let mut menu = menu
        .item(widgets::menu_item(lang.t("cmd.cards_open"), "ruqoku::CardsOpen", cx).on_click(act(
            view,
            move |_, _, cx| cx.emit(CardsEvent::OpenItem(id_open.clone())),
        )))
        .item(
            PopupMenuItem::new(lang.t("cards.open_other_pane"))
                .on_click(act(view, move |_, _, cx| cx.emit(CardsEvent::OpenInOther(id_other.clone())))),
        )
        .separator();

    if targets.len() == 2 && v.read(cx).can_connect(cx) {
        menu = menu
            .item(widgets::menu_item(lang.t("cmd.cards_connect"), "ruqoku::CardsConnect", cx).on_click(act(
                view,
                |v, window, cx| {
                    v.focus.focus(window, cx);
                    v.connect_selection(cx);
                },
            )))
            .separator();
    }

    if one && !p.is_fixed_root(id) {
        menu = menu
            .item(widgets::menu_item(lang.t("cmd.cards_rename"), "ruqoku::CardsRename", cx).on_click(act(
                view,
                move |v, w, cx| v.start_rename(&id_rename, w, cx),
            )))
            .item(
                PopupMenuItem::new(lang.t("cards.edit_synopsis"))
                    .on_click(act(view, move |v, w, cx| v.start_synopsis_edit(&id_syn, w, cx))),
            )
            .separator();
    }

    let (view_meta, ids_meta) = (view.clone(), targets.clone());
    let pick = move |change: MetaChange, cx: &mut App| {
        let _ = view_meta.update(cx, |v, cx| v.set_meta(&ids_meta, change, cx));
    };
    let none = lang.t("meta.none");
    let (pick1, none1) = (pick.clone(), none.clone());
    let labels: Vec<_> = manifest.labels.iter().map(|l| (l.id.clone(), l.name.clone())).collect();
    menu = menu.submenu(manifest.label_title.clone(), window, cx, move |m, _, _| {
        widgets::value_menu(
            m,
            &none1,
            &labels,
            widgets::MenuCheck::from_shared(label_now.as_ref()),
            MetaChange::Label,
            pick1.clone(),
        )
    });
    let statuses: Vec<_> = manifest.statuses.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
    menu = menu.submenu(manifest.status_title.clone(), window, cx, move |m, _, _| {
        widgets::value_menu(
            m,
            &none,
            &statuses,
            widgets::MenuCheck::from_shared(status_now.as_ref()),
            MetaChange::Status,
            pick.clone(),
        )
    });

    let in_manual_collection = v.read(cx).manual_collection_id(cx).is_some();
    if in_manual_collection {
        let ids_remove = targets.clone();
        menu = menu.separator().item(
            PopupMenuItem::new(lang.t("collection.remove_member"))
                .on_click(act(view, move |v, _, cx| v.remove_from_collection(&ids_remove, cx))),
        );
    }

    let ids_trash = targets;
    menu.separator().item(
        widgets::menu_item(lang.t("cmd.cards_trash"), "ruqoku::CardsTrash", cx)
            .on_click(act(view, move |v, _, cx| v.trash(&ids_trash, cx))),
    )
}

fn visible_viewport_size(bounds: Bounds<Pixels>, window: &Window) -> (f32, f32) {
    let visible = bounds.intersect(&window.content_mask().bounds);
    (visible.size.width.as_f32(), visible.size.height.as_f32())
}

impl Render for CardsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_binding(cx);
        self.refresh_cards(cx);
        if !cx.has_active_drag() {
            self.drop = None;
            self.freeform.external_drop_pos = None;
            if matches!(self.freeform.interaction, FreeformInteraction::DraggingCards { .. }) {
                self.freeform.interaction = FreeformInteraction::Idle;
            }
        }
        let lang = cx.lang();
        let c = chrome(cx);

        if self.viewport_width.get() > 0.0
            && let Some(y) = self.pending_scroll.take()
        {
            self.scroll.set_offset(point(px(0.0), px(y)));
        }

        let vw_measure = self.viewport_width.clone();
        let vh_measure = self.viewport_height.clone();
        let weak_vp = cx.entity().downgrade();
        let freeform = self.board.arrangement == CardArrangement::Freeform;
        let opening = freeform && self.freeform.fit == FreeformFit::Pending && !self.all_cards.is_empty();
        let viewport_probe = canvas(
            move |bounds, window, _| {
                let (w, visible_h) = visible_viewport_size(bounds, window);
                // The pane rises into view. Its bottom is briefly clipped,
                // but we want the fit for the full height, not that frame.
                let h = if freeform { bounds.size.height.as_f32() } else { visible_h };
                let w_changed = w > 0.0 && (vw_measure.get() - w).abs() > 0.5;
                let h_changed = h > 0.0 && (vh_measure.get() - h).abs() > 0.5;
                if w_changed {
                    vw_measure.set(w);
                }
                if h_changed {
                    vh_measure.set(h);
                }
                let measured = w > 0.0 && h > 0.0;
                if w_changed || h_changed || (opening && measured) {
                    let weak = weak_vp.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if measured && this.board.arrangement == CardArrangement::Freeform {
                                this.fit_to_pane(cx);
                            }
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let moves = self.sheet_moves(window, cx);
        // Whoever reads the window out is told of every card, in sight or not.
        let all = window.is_a11y_active();
        let body = match self.board.arrangement {
            CardArrangement::Grid => self.render_grid(moves, all, &c, cx),
            CardArrangement::Lanes => self.render_lanes(moves, all, &c, cx),
            CardArrangement::Freeform => self.render_freeform(moves, all, &c, cx),
        };
        let modal = self.render_apply_order_modal(&c, cx);

        let suspend_cards_keys = self.editing.is_some() || self.freeform.order_preview.is_some();
        div()
            .id("cards-view")
            .role(Role::List)
            .aria_label(lang.t("pane.view_cards"))
            .when(!suspend_cards_keys, |d| d.key_context(CARDS))
            .when(!suspend_cards_keys && self.board.arrangement == CardArrangement::Freeform, |d| {
                d.on_key_down(cx.listener(Self::freeform_key_down)).on_key_up(cx.listener(Self::freeform_key_up))
            })
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CardsLeft, _, cx| this.step_selection(GridMove::Left, false, cx)))
            .on_action(cx.listener(|this, _: &CardsRight, _, cx| this.step_selection(GridMove::Right, false, cx)))
            .on_action(cx.listener(|this, _: &CardsUp, _, cx| this.step_selection(GridMove::Up, false, cx)))
            .on_action(cx.listener(|this, _: &CardsDown, _, cx| this.step_selection(GridMove::Down, false, cx)))
            .on_action(cx.listener(|this, _: &CardsSelectLeft, _, cx| this.step_selection(GridMove::Left, true, cx)))
            .on_action(cx.listener(|this, _: &CardsSelectRight, _, cx| this.step_selection(GridMove::Right, true, cx)))
            .on_action(cx.listener(|this, _: &CardsSelectUp, _, cx| this.step_selection(GridMove::Up, true, cx)))
            .on_action(cx.listener(|this, _: &CardsSelectDown, _, cx| this.step_selection(GridMove::Down, true, cx)))
            .on_action(cx.listener(|this, _: &CardsNew, window, cx| {
                if this.freeform.arrow.is_some() {
                    this.edit_arrow_label(window, cx);
                } else {
                    this.new_card(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CardsOpen, _, cx| this.open_selected(cx)))
            .on_action(cx.listener(|this, _: &CardsRename, window, cx| {
                if this.freeform.arrow.is_some() {
                    this.edit_arrow_label(window, cx);
                } else if let Some(id) = this.active_card() {
                    this.start_rename(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CardsTrash, _, cx| {
                if this.freeform.arrow.is_some() {
                    this.remove_arrow(cx);
                } else {
                    this.trash_selected(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CardsConnect, _, cx| this.connect_selection(cx)))
            .on_action(cx.listener(|this, _: &CardsReverseArrow, _, cx| this.reverse_arrow(cx)))
            .on_action(cx.listener(|this, _: &CardsCancelArrow, _, cx| this.cancel_arrow(cx)))
            .on_action(cx.listener(|this, _: &CardsUndo, _, cx| this.undo(false, cx)))
            .on_action(cx.listener(|this, _: &CardsRedo, _, cx| this.undo(true, cx)))
            .on_action(cx.listener(|this, _: &CardsSelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &CardsArrangementGrid, _, cx| {
                this.set_arrangement(CardArrangement::Grid, cx);
            }))
            .on_action(cx.listener(|this, _: &CardsArrangementLanes, _, cx| {
                this.set_arrangement(CardArrangement::Lanes, cx);
            }))
            .on_action(cx.listener(|this, _: &CardsArrangementFreeform, _, cx| {
                this.set_arrangement(CardArrangement::Freeform, cx);
            }))
            .on_action(cx.listener(|this, _: &CardsTidy, _, cx| {
                if this.board.arrangement == CardArrangement::Freeform {
                    this.tidy_freeform(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CardsApplyOrder, window, cx| {
                if this.board.arrangement == CardArrangement::Freeform && this.can_apply_order(cx) {
                    this.open_apply_order_preview(window, cx);
                }
            }))
            .relative()
            .size_full()
            .bg(c.surround)
            .child(viewport_probe)
            .child(body)
            .children(modal)
    }
}
