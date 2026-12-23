mod board_filter;
mod board_tools;
mod find;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{self as text_input, Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnimationExt, AnyElement, App, AppContext, Bounds, Context, Div, DragMoveEvent, Empty, Entity, EntityId, EventEmitter,
    ExternalPaths, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, Window,
    canvas, div, prelude::*, px, relative,
};

use ruqoku_core::cards::{
    CARD_WIDTH, CardArrangement, CardAspect, CardFace, CardField, CardSpacing, CardsBoardState, CardsLayout,
    LaneField, LanesConfig,
};
use ruqoku_core::collections::{CollectionKind, CollectionRef, Subject};
use ruqoku_core::count::{self, Counts};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n;
use ruqoku_core::nav::{NavEntry, NavHistory};
use ruqoku_core::outline::OutlineConfig;
use ruqoku_core::project::{
    CustomFieldKind, ItemId, ItemKind, MetaChange, Project, SnapshotId, WritingMode, display_title,
};
use ruqoku_core::targets::{DocumentTarget, Stats, TargetStatus};
use ruqoku_core::workspace::{CaretState, ComparePresentation, PaneState, ViewKind, WorkspaceState};
use ruqoku_editor::{DocModel, DocPos, EditorEvent, EditorView, Look, Meant, Translate, ViewSelection};

use crate::actions::{CloseFind, LookUpName, OpenNamePage};
use crate::cards::{CardsEvent, CardsView};
use crate::compare_view::{CompareEvent, CompareView, Versions};
use crate::image_view::ImageView;
use crate::motion;
use crate::name_card::{NameCard, NameCardEvent};
use crate::scale::{self, TypeScale};
use crate::web_view::WebView;
use crate::notices::Notices;
use crate::outline::{self, OutlineEvent, OutlineView};
use crate::pdf_view::PdfView;
use crate::project::{DocState, ProjectEvent, ProjectModel};
use crate::theme::{chrome, parse_hex};
use crate::viewer_find::FindBeyond;
use crate::widgets::{self, HoverPill, IconButton};
use gpui_kit::assets::IconName as AssetIcon;

#[derive(Clone, Debug, PartialEq)]
pub enum PaneEvent {
    Activated,
    /// What it shows, its view, the document holding the caret, its writing
    /// mode or its zoom changed: the layout is saved.
    Changed,
    /// The selection inside a Cards view changed.
    SelectionChanged,
    /// The revision note under the editor's caret changed.
    ActiveCommentChanged(Option<String>),
    SplitRight,
    SplitDown,
    ToggleWindow,
    Close,
    Dropped(Vec<ItemId>),
    /// Files from the operating system were dropped on the pane.
    DroppedFiles(Vec<std::path::PathBuf>),
    SelectInTree(ItemId),
    OpenAlone(ItemId),
    /// Open `item` in another pane without taking focus.
    OpenInOther(ItemId),
    /// Follow a link into another pane without taking focus.
    Follow(ruqoku_core::comments::Target),
    /// Per-project Cards grid settings changed.
    CardsLayoutChanged(CardsLayout),
    ToggleCardField(CardField),
    /// Per-project Outline column settings changed.
    OutlineConfigChanged(OutlineConfig),
    /// The find bar, opened from project search, went past the last match
    /// or before the first: the next or previous result goes on.
    FindBeyond { forward: bool },
    /// "Restore this version" was pressed in the compare view.
    RestoreSnapshot { item: ItemId, snapshot: SnapshotId },
    ComparePresented(ComparePresentation),
}

#[derive(Clone, Copy)]
pub(crate) struct DraggedPane(pub EntityId);

// Collapse header groups as a tile narrows. The grip and menu stay reachable.
const MODE_WIDTH: f32 = 280.0;
const NAV_WIDTH: f32 = 420.0;
const VIEW_NAME_WIDTH: f32 = 520.0;
const INLINE_TOOLS_WIDTH: f32 = 740.0;

impl Render for DraggedPane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // The workspace paints the projected layout instead of a cursor thumbnail.
        Empty
    }
}

/// The pane whose width slider is dragged; every pane's slider sees the drag.
#[derive(Clone)]
struct DragCardWidth(EntityId);

impl Render for DragCardWidth {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

enum PaneContent {
    Empty,
    Editor {
        item: ItemId,
        editor: Option<Entity<EditorView>>,
    },
    Continuous {
        subject: Subject,
        item: Option<ItemId>,
        members: Vec<ItemId>,
        members_at: Option<u64>,
        editor: Option<Entity<EditorView>>,
    },
    Cards {
        subject: Subject,
        view: Entity<CardsView>,
    },
    Outline {
        subject: Subject,
        view: Entity<OutlineView>,
    },
    Compare {
        item: ItemId,
        view: Entity<CompareView>,
    },
    /// A reference item in its viewer, which stands in for the Editor.
    Viewer {
        item: ItemId,
        view: Viewer,
    },
}

/// The viewer of an item that is not a text.
#[derive(Clone)]
pub enum Viewer {
    Image(Entity<ImageView>),
    Page(Entity<WebView>),
    Pdf(Entity<PdfView>),
}

impl Viewer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Viewer::Image(v) => v.read(cx).focus_handle(cx),
            Viewer::Page(v) => v.read(cx).focus_handle(cx),
            Viewer::Pdf(v) => v.read(cx).focus_handle(cx),
        }
    }

    /// What the status bar says of the item.
    fn summary(&self, cx: &App) -> Vec<String> {
        match self {
            Viewer::Image(v) => v.read(cx).summary(),
            Viewer::Page(v) => v.read(cx).summary(cx),
            Viewer::Pdf(v) => v.read(cx).summary(),
        }
    }

    fn into_any_element(self) -> AnyElement {
        match self {
            Viewer::Image(v) => v.into_any_element(),
            Viewer::Page(v) => v.into_any_element(),
            Viewer::Pdf(v) => v.into_any_element(),
        }
    }
}

pub struct Pane {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    content: PaneContent,
    pending: HashSet<ItemId>,
    unreadable: HashSet<ItemId>,
    pending_jump: Option<(ItemId, Range<Pos>)>,
    pending_note: Option<(ItemId, String)>,
    pending_comment: Option<String>,
    pending_add_comment: bool,
    pending_caret: Option<(ItemId, CaretState)>,
    last_active_comment: Option<String>,
    mode: Option<WritingMode>,
    zoom: f32,
    carets: HashMap<ItemId, CaretState>,
    cards_layout: CardsLayout,
    card_face: CardFace,
    cards_board: CardsBoardState,
    outline_config: OutlineConfig,
    open_in_other: bool,
    slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    path_space: Rc<Cell<Pixels>>,
    marked: bool,
    can_split: bool,
    can_close: bool,
    detached: bool,
    find: Option<find::FindBar>,
    board_filter: Option<board_filter::FilterBar>,
    /// In focus mode, its appearance; the pane then shows only the text.
    look: Option<Look>,
    history: NavHistory,
    locked: bool,
    title_edit: Option<FieldEdit>,
    target_edit: Option<FieldEdit>,
    name_card: Entity<NameCard>,
    content_subs: Vec<Subscription>,
    _subs: Vec<Subscription>,
}

/// A header field being edited in place: the item's title or its target.
struct FieldEdit {
    item: ItemId,
    input: Entity<InputState>,
    _sub: Subscription,
}

impl EventEmitter<PaneEvent> for Pane {}

impl Focusable for Pane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Pane {
    /// An empty pane with the writing mode, zoom and cards layout of `state`.
    /// What it shows is given by [`Self::restore`], [`Self::open`],
    /// [`Self::open_continuous`] or [`Self::open_cards`].
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        state: &PaneState,
        workspace: &WorkspaceState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let name_card = cx.new(|_| NameCard::new(project.clone(), window));
        let subs = vec![
            cx.on_focus_in(&focus, window, |_, _, cx| cx.emit(PaneEvent::Activated)),
            cx.subscribe(&name_card, |this: &mut Self, _, ev: &NameCardEvent, cx| match ev {
                NameCardEvent::Open(page) => cx.emit(PaneEvent::OpenInOther(page.clone())),
                NameCardEvent::Follow(target) => cx.emit(PaneEvent::Follow(target.clone())),
                NameCardEvent::Dismissed => {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |e, _| e.forget_pointed());
                    }
                }
            }),
            cx.observe(&name_card, |_, _, cx| cx.notify()),
            cx.on_focus(&focus, window, |this: &mut Self, window, cx| {
                if let Some(h) = this.content_focus(cx) {
                    h.focus(window, cx);
                }
            }),
            cx.observe_in(&project, window, |this: &mut Self, _, window, cx| {
                this.project_changed(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&project, window, |this: &mut Self, _, ev: &ProjectEvent, window, cx| match ev {
                ProjectEvent::Loaded(id, error) => this.batch_loaded(&[(id.clone(), error.clone())], window, cx),
                ProjectEvent::BatchLoaded(items) => this.batch_loaded(items, window, cx),
                ProjectEvent::TextChanged(_) | ProjectEvent::Counted | ProjectEvent::PlainSaved(_) => {
                    if this.is_continuous() && this.collection().is_some() {
                        this.refresh_members(window, cx);
                    }
                }
                ProjectEvent::CommentsChanged(id) if this.shows(id) => this.mark_broken_links(cx),
                _ => {}
            }),
        ];
        let outline_config = workspace.outline.sanitized_for(&project.read(cx).project().manifest().custom_fields);
        Pane {
            project,
            notices,
            focus,
            content: PaneContent::Empty,
            pending: HashSet::new(),
            unreadable: HashSet::new(),
            pending_jump: None,
            pending_note: None,
            pending_comment: None,
            pending_add_comment: false,
            pending_caret: None,
            last_active_comment: None,
            mode: state.mode,
            zoom: if state.zoom > 0.0 { state.zoom.clamp(0.5, 3.0) } else { 1.0 },
            carets: state.carets.clone(),
            cards_layout: workspace.cards.clamped(),
            card_face: workspace.card_face.clone(),
            cards_board: CardsBoardState {
                arrangement: state.cards_arrangement.unwrap_or_default(),
                lanes: state.cards_lanes.clone().unwrap_or_default(),
            },
            outline_config,
            open_in_other: state.open_in_other,
            slider_bounds: Rc::new(Cell::new(Bounds::default())),
            bounds: Rc::new(Cell::new(Bounds::default())),
            path_space: Rc::new(Cell::new(Pixels::MAX)),
            marked: false,
            can_split: true,
            can_close: false,
            detached: false,
            find: None,
            board_filter: None,
            look: None,
            history: NavHistory::default(),
            locked: state.locked,
            title_edit: None,
            target_edit: None,
            name_card,
            content_subs: Vec::new(),
            _subs: subs,
        }
    }

    pub(crate) fn bounds(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    /// The document shown, or in the Continuous view the one holding the
    /// caret.
    pub fn item(&self) -> Option<&ItemId> {
        match &self.content {
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } | PaneContent::Viewer { item, .. } => {
                Some(item)
            }
            PaneContent::Continuous { item, .. } => item.as_ref(),
            PaneContent::Empty | PaneContent::Cards { .. } | PaneContent::Outline { .. } => None,
        }
    }

    /// What the tree marks for this pane beside its item: what a Continuous,
    /// Cards or Outline view lays out (its container, or each item of a
    /// multi-selection), and the cards or rows chosen in it.
    pub fn marked(&self, cx: &App) -> Vec<ItemId> {
        let (subject, picked) = match &self.content {
            PaneContent::Cards { subject, view } => (subject, view.read(cx).selection()),
            PaneContent::Outline { subject, view } => (subject, view.read(cx).selection()),
            PaneContent::Continuous { subject, .. } => (subject, Vec::new()),
            _ => return Vec::new(),
        };
        let mut out = match subject {
            Subject::Items(items) => items.clone(),
            Subject::Collection(_) => Vec::new(),
        };
        out.extend(picked);
        out
    }

    /// The items a Continuous view stitches; empty in other views or when showing a collection.
    pub fn continuous(&self) -> &[ItemId] {
        match &self.content {
            PaneContent::Continuous { subject: Subject::Items(items), .. } => items,
            _ => &[],
        }
    }

    pub fn is_continuous(&self) -> bool {
        matches!(self.content, PaneContent::Continuous { .. })
    }

    /// The collection shown in this pane, if any.
    pub fn collection(&self) -> Option<&CollectionRef> {
        match &self.content {
            PaneContent::Continuous { subject: Subject::Collection(c), .. }
            | PaneContent::Cards { subject: Subject::Collection(c), .. }
            | PaneContent::Outline { subject: Subject::Collection(c), .. } => Some(c),
            _ => None,
        }
    }

    pub fn cards(&self) -> Option<&Entity<CardsView>> {
        match &self.content {
            PaneContent::Cards { view, .. } => Some(view),
            _ => None,
        }
    }

    pub fn is_cards(&self) -> bool {
        matches!(self.content, PaneContent::Cards { .. })
    }

    pub fn outline(&self) -> Option<&Entity<OutlineView>> {
        match &self.content {
            PaneContent::Outline { view, .. } => Some(view),
            _ => None,
        }
    }

    pub fn is_outline(&self) -> bool {
        matches!(self.content, PaneContent::Outline { .. })
    }

    pub fn compare(&self) -> Option<&Entity<CompareView>> {
        match &self.content {
            PaneContent::Compare { view, .. } => Some(view),
            _ => None,
        }
    }

    /// The image viewer, when the pane shows an image item.
    pub fn image(&self) -> Option<&Entity<ImageView>> {
        match &self.content {
            PaneContent::Viewer { view: Viewer::Image(view), .. } => Some(view),
            _ => None,
        }
    }

    /// The web snapshot viewer, when the pane shows a web page.
    pub fn web_view(&self) -> Option<&Entity<WebView>> {
        match &self.content {
            PaneContent::Viewer { view: Viewer::Page(view), .. } => Some(view),
            _ => None,
        }
    }

    pub fn pdf_view(&self) -> Option<&Entity<PdfView>> {
        match &self.content {
            PaneContent::Viewer { view: Viewer::Pdf(view), .. } => Some(view),
            _ => None,
        }
    }

    pub fn view_kind(&self) -> Option<ViewKind> {
        match &self.content {
            PaneContent::Empty => None,
            PaneContent::Editor { .. } | PaneContent::Compare { .. } | PaneContent::Viewer { .. } => {
                Some(ViewKind::Editor)
            }
            PaneContent::Continuous { .. } => Some(ViewKind::Continuous),
            PaneContent::Cards { .. } => Some(ViewKind::Cards),
            PaneContent::Outline { .. } => Some(ViewKind::Outline),
        }
    }

    /// The native subject shown in this pane: tree items or a collection.
    pub fn pane_subject(&self) -> Option<Subject> {
        match &self.content {
            PaneContent::Empty => None,
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } | PaneContent::Viewer { item, .. } => {
                Some(Subject::Items(vec![item.clone()]))
            }
            PaneContent::Continuous { subject, .. }
            | PaneContent::Cards { subject, .. }
            | PaneContent::Outline { subject, .. } => Some(subject.clone()),
        }
    }

    pub fn subject(&self) -> Vec<ItemId> {
        match self.pane_subject() {
            Some(Subject::Items(items)) => items,
            _ => Vec::new(),
        }
    }

    /// The pane's subject when it is one item, and the view it is shown in:
    /// a document in Editor, or an item in Continuous, Cards or Outline.
    pub fn subject_view(&self) -> Option<(ItemId, ViewKind)> {
        let Some(Subject::Items(items)) = self.pane_subject() else { return None };
        let [one] = <[ItemId; 1]>::try_from(items).ok()?;
        Some((one, self.view_kind()?))
    }

    /// Items the inspector should show when this pane is active.
    pub fn inspected_items(&self, cx: &App) -> Vec<ItemId> {
        let (subject, sel) = match &self.content {
            PaneContent::Cards { subject, view } => (subject, view.read(cx).selection()),
            PaneContent::Outline { subject, view } => (subject, view.read(cx).selection()),
            _ => return self.item().cloned().into_iter().collect(),
        };
        if !sel.is_empty() {
            sel
        } else if let Subject::Items(items) = subject
            && items.len() == 1
        {
            items.clone()
        } else {
            Vec::new()
        }
    }

    /// The documents the pane shows or is reading to show, which the project
    /// keeps open.
    pub fn shown_items(&self) -> Vec<ItemId> {
        match &self.content {
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } => vec![item.clone()],
            PaneContent::Continuous { members, .. } => members.clone(),
            PaneContent::Empty | PaneContent::Cards { .. } | PaneContent::Outline { .. } | PaneContent::Viewer { .. } => {
                Vec::new()
            }
        }
    }

    pub fn shows(&self, id: &ItemId) -> bool {
        match &self.content {
            PaneContent::Editor { item, .. } | PaneContent::Viewer { item, .. } => item == id,
            PaneContent::Continuous { members, .. } => members.contains(id),
            PaneContent::Empty | PaneContent::Cards { .. } | PaneContent::Outline { .. } | PaneContent::Compare { .. } => {
                false
            }
        }
    }

    pub fn editor(&self) -> Option<&Entity<EditorView>> {
        match &self.content {
            PaneContent::Editor { editor, .. } | PaneContent::Continuous { editor, .. } => editor.as_ref(),
            PaneContent::Empty
            | PaneContent::Cards { .. }
            | PaneContent::Outline { .. }
            | PaneContent::Compare { .. }
            | PaneContent::Viewer { .. } => None,
        }
    }

    fn shown_editor(&self, cx: &App) -> Option<Entity<EditorView>> {
        self.editor().or_else(|| self.compare()?.read(cx).keyboard_editor(cx)).cloned()
    }

    /// Text on its way: documents being read for the view.
    pub fn is_loading(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn open_in_other(&self) -> bool {
        self.open_in_other
    }

    pub fn set_open_in_other(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.open_in_other != on {
            self.open_in_other = on;
            cx.emit(PaneEvent::Changed);
            let sel = if on {
                self.cards()
                    .map(|v| v.read(cx).selection())
                    .or_else(|| self.outline().map(|v| v.read(cx).selection()))
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            if let [one] = sel.as_slice() {
                cx.emit(PaneEvent::OpenInOther(one.clone()));
            }
            cx.notify();
        }
    }

    pub fn cards_layout(&self) -> CardsLayout {
        self.cards_layout
    }

    pub fn set_cards_layout(&mut self, layout: CardsLayout, cx: &mut Context<Self>) {
        let clamped = layout.clamped();
        self.cards_layout = clamped;
        if let PaneContent::Cards { view, .. } = &self.content {
            view.update(cx, |v, cx| v.set_layout(clamped, cx));
        }
        cx.notify();
    }

    pub(crate) fn set_card_face(&mut self, face: &CardFace, cx: &mut Context<Self>) {
        self.card_face.clone_from(face);
        if let Some(view) = self.cards() {
            view.update(cx, |v, cx| v.set_face(face, cx));
        }
        cx.notify();
    }

    fn update_cards_layout(&mut self, f: impl FnOnce(&mut CardsLayout), cx: &mut Context<Self>) {
        let mut next = self.cards_layout;
        f(&mut next);
        next = next.clamped();
        if next != self.cards_layout {
            self.set_cards_layout(next, cx);
            cx.emit(PaneEvent::CardsLayoutChanged(next));
        }
    }

    pub fn cards_board_state(&self) -> &CardsBoardState {
        &self.cards_board
    }

    pub fn set_cards_arrangement(&mut self, arrangement: CardArrangement, cx: &mut Context<Self>) {
        if self.cards_board.arrangement != arrangement {
            self.cards_board.arrangement = arrangement;
            if let PaneContent::Cards { view, .. } = &self.content {
                let next = self.cards_board.clone();
                view.update(cx, |v, cx| v.set_board_state(next, cx));
            }
            cx.emit(PaneEvent::Changed);
            cx.notify();
        }
    }

    pub fn set_cards_lanes(&mut self, lanes: LanesConfig, cx: &mut Context<Self>) {
        if self.cards_board.lanes != lanes {
            self.cards_board.lanes = lanes;
            if let PaneContent::Cards { view, .. } = &self.content {
                let next = self.cards_board.clone();
                view.update(cx, |v, cx| v.set_board_state(next, cx));
            }
            cx.emit(PaneEvent::Changed);
            cx.notify();
        }
    }

    fn update_cards_lanes(&mut self, f: impl FnOnce(&mut LanesConfig), cx: &mut Context<Self>) {
        let mut next = self.cards_board.lanes.clone();
        f(&mut next);
        self.set_cards_lanes(next, cx);
    }

    pub fn outline_config(&self) -> &OutlineConfig {
        &self.outline_config
    }

    pub fn set_outline_config(&mut self, config: OutlineConfig, cx: &mut Context<Self>) {
        let clean = config.sanitized_for(&self.project.read(cx).project().manifest().custom_fields);
        self.outline_config = clean.clone();
        if let PaneContent::Outline { view, .. } = &self.content {
            view.update(cx, |v, cx| v.set_config(clean, cx));
        }
        cx.notify();
    }

    fn update_outline_config(&mut self, f: impl FnOnce(&mut OutlineConfig), cx: &mut Context<Self>) {
        let custom_fields = self.project.read(cx).project().manifest().custom_fields.clone();
        let mut next = self.outline_config.sanitized_for(&custom_fields);
        f(&mut next);
        next = next.sanitized_for(&custom_fields);
        if next != self.outline_config {
            self.set_outline_config(next.clone(), cx);
            cx.emit(PaneEvent::OutlineConfigChanged(next));
        }
    }

    /// A named layout remembers the view, not the writer's old position.
    pub(crate) fn layout_state(&self) -> PaneState {
        let (subject, collection) = match self.pane_subject() {
            Some(Subject::Items(ids)) => (ids, None),
            Some(Subject::Collection(col)) => (Vec::new(), Some(col)),
            None => (Vec::new(), None),
        };
        PaneState {
            view: self.view_kind(),
            subject,
            collection,
            mode: self.mode,
            zoom: self.zoom,
            locked: self.locked,
            open_in_other: self.open_in_other,
            cards_arrangement: (self.cards_board.arrangement != CardArrangement::Grid)
                .then_some(self.cards_board.arrangement),
            cards_lanes: (self.cards_board.lanes != LanesConfig::default()).then(|| self.cards_board.lanes.clone()),
            ..PaneState::default()
        }
    }

    /// What the last session saves, and what a split copies.
    pub fn state(&self, cx: &App) -> PaneState {
        let mut state = self.layout_state();
        state.item = self.item().cloned();
        state.carets = self.carets.clone();
        if self.is_continuous() {
            state.continuous_caret = self.caret(cx).map(|(_, c)| c);
        } else {
            state.carets.extend(self.caret(cx));
        }
        state
    }

    pub fn restore(&mut self, state: &PaneState, window: &mut Window, cx: &mut Context<Self>) {
        self.open_in_other = state.open_in_other;
        self.cards_board = CardsBoardState {
            arrangement: state.cards_arrangement.unwrap_or_default(),
            lanes: state.cards_lanes.clone().unwrap_or_default(),
        };
        match state.resolved_subject() {
            None => {}
            Some((view, Subject::Collection(col))) => {
                if let CollectionRef::User(id) = &col
                    && self.project.read(cx).project().collection(id).is_none()
                {
                    return;
                }
                let view = if view == ViewKind::Editor { ViewKind::Continuous } else { view };
                let caret = (view == ViewKind::Continuous)
                    .then(|| state.item.as_ref().and_then(|id| Some((id.clone(), state.continuous_caret?))))
                    .flatten();
                self.open_collection(col, view, window, cx);
                if view == ViewKind::Continuous {
                    self.caret_once_shown(caret, cx);
                }
            }
            Some((ViewKind::Editor, Subject::Items(subject))) => {
                if let Some(id) = subject.first() {
                    self.open(id, window, cx);
                }
            }
            Some((ViewKind::Continuous, Subject::Items(subject))) => {
                let caret = state.item.as_ref().and_then(|id| Some((id.clone(), state.continuous_caret?)));
                self.open_continuous(subject, window, cx);
                self.caret_once_shown(caret, cx);
            }
            Some((ViewKind::Cards, Subject::Items(subject))) => {
                self.open_cards(subject, window, cx);
            }
            Some((ViewKind::Outline, Subject::Items(subject))) => {
                self.open_outline(subject, window, cx);
            }
        }
    }

    fn caret_once_shown(&mut self, caret: Option<(ItemId, CaretState)>, cx: &mut Context<Self>) {
        match caret {
            Some((id, c)) if self.editor().is_some() => self.place_caret(&id, c, cx),
            c => self.pending_caret = c,
        }
    }

    pub fn mode(&self, cx: &App) -> Option<WritingMode> {
        self.shown_editor(cx).map(|e| e.read(cx).mode())
    }

    pub fn caret(&self, cx: &App) -> Option<(ItemId, CaretState)> {
        let e = self.editor()?.read(cx);
        let s = e.selection();
        let id = e.source(s.head.src).read(cx).item().clone();
        Some((id, CaretState { para: s.head.pos.para, off: s.head.pos.off, scroll: e.scroll() }))
    }

    fn remember_caret(&mut self, cx: &App) {
        if matches!(self.content, PaneContent::Editor { .. }) {
            let here = self.caret(cx);
            self.carets.extend(here);
        }
    }

    fn reset(&mut self, next_board: Option<&Subject>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(window, cx);
        if self.board_filter.is_some() && (next_board.is_none() || self.pane_subject().as_ref() != next_board) {
            self.board_filter = None;
        }
        self.remember_caret(cx);
        self.close_name_card(cx);
        self.content = PaneContent::Empty;
        self.content_subs.clear();
        self.pending.clear();
        self.unreadable.clear();
        self.pending_jump = None;
        self.pending_note = None;
        self.pending_comment = None;
        self.pending_add_comment = false;
        self.pending_caret = None;
        self.commit_title(false, window, cx);
        self.commit_target(false, window, cx);
        self.project.read(cx).queue().flush_soon();
    }

    /// Shows a document in the Editor view with the caret where the
    /// writer left it in this pane. A document not open yet is read in the
    /// background and shown when it arrives; one that cannot be read leaves
    /// a notice.
    pub fn open(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(|e| e.view == ViewKind::Editor && e.item.as_ref() == Some(id), cx);
        self.reset(None, window, cx);
        self.load(id, window, cx);
    }

    fn load(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        match self.project.read(cx).project().item(id).map(|it| it.kind) {
            Some(ItemKind::Image) => return self.show_image(id.clone(), cx),
            Some(ItemKind::Webpage) => {
                let view =
                    cx.new(|cx| WebView::new(self.project.clone(), self.notices.clone(), id.clone(), window, cx));
                return self.show_reader(id.clone(), view, Viewer::Page, cx);
            }
            Some(ItemKind::Pdf) => {
                let view =
                    cx.new(|cx| PdfView::new(self.project.clone(), self.notices.clone(), id.clone(), window, cx));
                return self.show_reader(id.clone(), view, Viewer::Pdf, cx);
            }
            _ => {}
        }
        match self.project.update(cx, |p, cx| p.load_doc(id, cx)) {
            DocState::Ready(model) => self.show_editor(id.clone(), model, window, cx),
            DocState::Loading => {
                self.pending.insert(id.clone());
                self.content = PaneContent::Editor { item: id.clone(), editor: None };
                self.content_subs.clear();
                cx.emit(PaneEvent::Changed);
                cx.notify();
            }
        }
    }

    /// Shows an image item in the viewer, in place of the Editor.
    fn show_image(&mut self, id: ItemId, cx: &mut Context<Self>) {
        self.find = None;
        let (project, notices) = (self.project.clone(), self.notices.clone());
        let view = cx.new(|cx| ImageView::new(project, notices, id.clone(), cx));
        self.content_subs = vec![cx.observe(&view, |_, _, cx| cx.notify())];
        self.content = PaneContent::Viewer { item: id, view: Viewer::Image(view) };
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    fn show_reader<V: EventEmitter<FindBeyond> + 'static>(
        &mut self,
        id: ItemId,
        view: Entity<V>,
        reader: fn(Entity<V>) -> Viewer,
        cx: &mut Context<Self>,
    ) {
        self.find = None;
        self.content_subs = vec![
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe(&view, |_, _, ev: &FindBeyond, cx| {
                cx.emit(PaneEvent::FindBeyond { forward: ev.forward });
            }),
        ];
        self.content = PaneContent::Viewer { item: id, view: reader(view) };
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// Shows a collection in Continuous, Cards or Outline view.
    /// `ViewKind::Editor` maps to `ViewKind::Continuous` for collections.
    pub fn open_collection(
        &mut self,
        collection: CollectionRef,
        view: ViewKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = match view {
            ViewKind::Editor => ViewKind::Continuous,
            other => other,
        };
        let subject = Subject::Collection(collection);
        self.leave(|e| e.view == view && e.subject == subject, cx);
        self.reset(matches!(view, ViewKind::Cards | ViewKind::Outline).then_some(&subject), window, cx);
        match view {
            ViewKind::Continuous | ViewKind::Editor => self.show_continuous(subject, window, cx),
            ViewKind::Cards => self.show_cards(subject, None, window, cx),
            ViewKind::Outline => self.show_outline(subject, None, window, cx),
        }
    }

    /// Shows the documents of a container or a multi-selection as one text,
    /// once all of them are read.
    pub fn open_continuous(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        let subject = Subject::Items(subject);
        self.leave(|e| e.view == ViewKind::Continuous && e.subject == subject, cx);
        self.reset(None, window, cx);
        self.show_continuous(subject, window, cx);
    }

    fn show_continuous(&mut self, subject: Subject, window: &mut Window, cx: &mut Context<Self>) {
        self.content = PaneContent::Continuous {
            subject,
            item: None,
            members: Vec::new(),
            members_at: None,
            editor: None,
        };
        self.content_subs.clear();
        self.refresh_members(window, cx);
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// Shows a container or multi-selection in the Cards view.
    pub fn open_cards(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_board(ViewKind::Cards, subject, None, window, cx);
    }

    /// Shows a container or multi-selection in the Outline view.
    pub fn open_outline(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_board(ViewKind::Outline, subject, None, window, cx);
    }

    /// Shows a container or multi-selection in the Cards view, or in the
    /// Outline view for [`ViewKind::Outline`], with `select` chosen.
    pub(crate) fn open_board(
        &mut self,
        kind: ViewKind,
        subject: Vec<ItemId>,
        select: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subject = Subject::Items(subject);
        self.leave(|e| e.view == kind && e.subject == subject, cx);
        self.reset(Some(&subject), window, cx);
        match kind {
            ViewKind::Outline => self.show_outline(subject, select, window, cx),
            _ => self.show_cards(subject, select, window, cx),
        }
    }

    fn show_cards(
        &mut self,
        subject: Subject,
        select: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.find = None;
        let project = self.project.clone();
        let notices = self.notices.clone();
        let layout = self.cards_layout;
        let board = self.cards_board.clone();
        let face = self.card_face.clone();
        let view =
            cx.new(|cx| CardsView::new(project, notices, subject.clone(), layout, face, board, select, window, cx));
        self.content_subs = vec![
            cx.subscribe_in(&view, window, |this: &mut Self, view, ev: &CardsEvent, window, cx| match ev {
                CardsEvent::SelectionChanged => {
                    cx.emit(PaneEvent::SelectionChanged);
                    if this.open_in_other {
                        let sel = view.read(cx).selection();
                        if let [one] = sel.as_slice() {
                            cx.emit(PaneEvent::OpenInOther(one.clone()));
                        }
                    }
                    cx.notify();
                }
                CardsEvent::ClearFilter => {
                    this.board_filter = None;
                    cx.notify();
                }
                CardsEvent::OpenItem(id) => {
                    let container = is_container(this.project.read(cx).project(), id);
                    if container {
                        this.open_cards(vec![id.clone()], window, cx);
                    } else {
                        this.open(id, window, cx);
                    }
                    this.focus(window, cx);
                }
                CardsEvent::OpenInOther(id) => {
                    cx.emit(PaneEvent::OpenInOther(id.clone()));
                }
                CardsEvent::BoardStateChanged(next) => {
                    if this.cards_board != *next {
                        this.cards_board = next.clone();
                        cx.emit(PaneEvent::Changed);
                        cx.notify();
                    }
                }
            }),
            cx.observe(&view, |_, _, cx| cx.notify()),
        ];
        self.content = PaneContent::Cards { subject, view };
        self.apply_board_filter(cx);
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    fn show_outline(
        &mut self,
        subject: Subject,
        select: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.find = None;
        let project = self.project.clone();
        let notices = self.notices.clone();
        let config = self.outline_config.clone();
        let view = cx.new(|cx| OutlineView::new(project, notices, subject.clone(), config, select, window, cx));
        self.content_subs = vec![
            cx.subscribe_in(&view, window, |this: &mut Self, view, ev: &OutlineEvent, window, cx| match ev {
                OutlineEvent::SelectionChanged => {
                    cx.emit(PaneEvent::SelectionChanged);
                    if this.open_in_other {
                        let sel = view.read(cx).selection();
                        if let [one] = sel.as_slice() {
                            cx.emit(PaneEvent::OpenInOther(one.clone()));
                        }
                    }
                    cx.notify();
                }
                OutlineEvent::OpenItem(id) => {
                    if this.open_in_other {
                        cx.emit(PaneEvent::OpenInOther(id.clone()));
                    } else {
                        let container = is_container(this.project.read(cx).project(), id);
                        if container {
                            this.open_outline(vec![id.clone()], window, cx);
                        } else {
                            this.open(id, window, cx);
                        }
                        this.focus(window, cx);
                    }
                }
                OutlineEvent::OpenInOther(id) => {
                    cx.emit(PaneEvent::OpenInOther(id.clone()));
                }
                OutlineEvent::ConfigChanged(cfg) => {
                    let clean = cfg.sanitized_for(&this.project.read(cx).project().manifest().custom_fields);
                    this.outline_config = clean.clone();
                    cx.emit(PaneEvent::OutlineConfigChanged(clean));
                }
            }),
            cx.observe(&view, |_, _, cx| cx.notify()),
        ];
        self.content = PaneContent::Outline { subject, view };
        self.apply_board_filter(cx);
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// `Mod+2` or `Mod+3`: from another view opens Cards or Outline, as
    /// `kind` says, of the same subject; from Editor opens it of `[id]` if
    /// container, else of the parent container with `id` selected.
    pub fn view_board(&mut self, kind: ViewKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.view_kind() == Some(kind) {
            self.focus(window, cx);
            return;
        }
        match &self.content {
            PaneContent::Empty => return,
            PaneContent::Continuous { subject, .. }
            | PaneContent::Cards { subject, .. }
            | PaneContent::Outline { subject, .. } => match subject.clone() {
                Subject::Items(ids) => self.open_board(kind, ids, None, window, cx),
                Subject::Collection(col) => self.open_collection(col, kind, window, cx),
            },
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } | PaneContent::Viewer { item, .. } => {
                let id = item.clone();
                let p = self.project.read(cx).project();
                let parent = p.item(&id).and_then(|it| it.parent.clone()).filter(|_| !is_container(p, &id));
                match parent {
                    Some(parent) => self.open_board(kind, vec![parent], Some(id), window, cx),
                    None => self.open_board(kind, vec![id], None, window, cx),
                }
            }
        }
        self.focus(window, cx);
    }

    /// `Mod+1`: Editor <-> Continuous keeping the caret; from Cards or
    /// Outline opens Continuous of the same subject.
    pub fn toggle_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.content {
            PaneContent::Empty | PaneContent::Viewer { .. } => {}
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } => {
                let id = item.clone();
                let at = self.selection(cx).map(|s| s.head.pos);
                self.open_continuous(vec![id.clone()], window, cx);
                if let Some(p) = at {
                    self.jump_to(&id, p, cx);
                }
                self.focus(window, cx);
            }
            PaneContent::Continuous { item, .. } => {
                let Some(id) = item.clone() else { return };
                let at = self.selection(cx).map(|s| s.head.pos);
                self.open(&id, window, cx);
                if let Some(p) = at {
                    self.jump_to(&id, p, cx);
                }
                self.focus(window, cx);
            }
            PaneContent::Cards { subject, .. } | PaneContent::Outline { subject, .. } => {
                match subject.clone() {
                    Subject::Items(ids) => {
                        if ids.is_empty() {
                            return;
                        }
                        self.open_continuous(ids, window, cx);
                    }
                    Subject::Collection(col) => {
                        self.open_collection(col, ViewKind::Continuous, window, cx);
                    }
                }
                self.focus(window, cx);
            }
        }
    }

    fn here(&self, cx: &App) -> Option<NavEntry> {
        match &self.content {
            PaneContent::Empty => None,
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } => {
                let caret = self.caret(cx).map(|(_, c)| c).or_else(|| self.carets.get(item).copied());
                Some(NavEntry {
                    view: ViewKind::Editor,
                    subject: Subject::Items(vec![item.clone()]),
                    item: Some(item.clone()),
                    mode: self.mode,
                    caret,
                })
            }
            PaneContent::Continuous { subject, item, .. } => {
                let (item, caret) = match self.caret(cx) {
                    Some((id, c)) => (Some(id), Some(c)),
                    None => {
                        let pending = self.pending_caret.clone();
                        (pending.as_ref().map(|(id, _)| id.clone()).or_else(|| item.clone()), pending.map(|(_, c)| c))
                    }
                };
                Some(NavEntry {
                    view: ViewKind::Continuous,
                    subject: subject.clone(),
                    item,
                    mode: self.mode,
                    caret,
                })
            }
            PaneContent::Cards { subject, view } => {
                let v = view.read(cx);
                Some(NavEntry {
                    view: ViewKind::Cards,
                    subject: subject.clone(),
                    item: v.selection().into_iter().next(),
                    mode: self.mode,
                    caret: Some(CaretState { para: 0, off: 0, scroll: v.scroll_y() }),
                })
            }
            PaneContent::Outline { subject, view } => {
                let v = view.read(cx);
                Some(NavEntry {
                    view: ViewKind::Outline,
                    subject: subject.clone(),
                    item: v.selection().into_iter().next(),
                    mode: self.mode,
                    caret: Some(CaretState { para: 0, off: 0, scroll: v.scroll_y() }),
                })
            }
            PaneContent::Viewer { item, .. } => Some(NavEntry {
                view: ViewKind::Editor,
                subject: Subject::Items(vec![item.clone()]),
                item: Some(item.clone()),
                mode: self.mode,
                caret: None,
            }),
        }
    }

    fn leave(&mut self, same: impl Fn(&NavEntry) -> bool, cx: &App) {
        if let Some(here) = self.here(cx).filter(|h| !same(h)) {
            self.history.push(here);
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_go_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_go_forward()
    }

    /// `Alt+Left` and `Alt+Right`: the place before or after this one
    /// in the pane's history, as it was left. Places whose items are gone
    /// are passed over.
    pub fn go(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(cx);
        let p = self.project.read(cx).project();
        self.history.retain(|e| retain_existing(e, p));
        let to = if forward { self.history.forward(here) } else { self.history.back(here) };
        let Some(to) = to else {
            cx.notify();
            return;
        };
        let focused = self.focus.contains_focused(window, cx);
        self.reset(matches!(to.view, ViewKind::Cards | ViewKind::Outline).then_some(&to.subject), window, cx);
        self.mode = to.mode;
        match to.view {
            ViewKind::Editor => {
                let first = match to.subject {
                    Subject::Items(ids) => ids.into_iter().next(),
                    Subject::Collection(_) => None,
                };
                let Some(id) = to.item.or(first) else { return };
                if let Some(c) = to.caret {
                    self.carets.insert(id.clone(), c);
                }
                self.load(&id, window, cx);
            }
            ViewKind::Continuous => {
                self.show_continuous(to.subject, window, cx);
                self.caret_once_shown(to.item.zip(to.caret), cx);
            }
            ViewKind::Cards => {
                self.show_cards(to.subject, to.item, window, cx);
                if let (Some(c), Some(v)) = (to.caret, self.cards()) {
                    v.update(cx, |v, cx| v.restore_scroll(c.scroll, cx));
                }
            }
            ViewKind::Outline => {
                self.show_outline(to.subject, to.item, window, cx);
                if let (Some(c), Some(v)) = (to.caret, self.outline()) {
                    v.update(cx, |v, cx| v.restore_scroll(c.scroll, cx));
                }
            }
        }
        if focused {
            self.focus(window, cx);
        }
        cx.notify();
    }

    /// `Alt+PageUp` and `Alt+PageDown`: the Continuous view's caret
    /// goes to the start of the document before or after the one holding
    /// it; the Editor view shows the document before or after its own in
    /// tree order, under the same root.
    pub fn step_document(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.item().cloned() else { return };
        if self.is_continuous() {
            let shown = self.source_items(cx);
            let Some(i) = shown.iter().position(|s| *s == id) else { return };
            let to = if forward { shown.get(i + 1) } else { i.checked_sub(1).and_then(|j| shown.get(j)) };
            if let Some(to) = to.cloned() {
                self.reveal(&to, cx);
            }
            return;
        }
        let Some(to) = self.project.read(cx).project().adjacent_document(&id, forward) else { return };
        let focused = self.focus.contains_focused(window, cx);
        self.open(&to, window, cx);
        if focused {
            self.focus(window, cx);
        }
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        if self.locked != locked {
            self.locked = locked;
            cx.emit(PaneEvent::Changed);
            cx.notify();
        }
    }

    /// The item whose title the header can edit: the single subject item, if
    /// it is not a fixed root.
    pub fn titled_item(&self, cx: &App) -> Option<ItemId> {
        let (id, _) = self.subject_view()?;
        let p = self.project.read(cx).project();
        (p.item(&id).is_some() && !p.is_fixed_root(&id)).then_some(id)
    }

    pub fn title_input(&self) -> Option<&Entity<InputState>> {
        self.title_edit.as_ref().map(|t| &t.input)
    }

    pub fn edit_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.titled_item(cx) else { return };
        let Some(title) = self.project.read(cx).project().item(&id).map(|it| it.title.clone()) else { return };
        let placeholder = cx.t("item.untitled");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(title));
        let sub = cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.commit_title(true, window, cx),
            InputEvent::Blur => this.commit_title(false, window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.title_edit = Some(FieldEdit { item: id, input, _sub: sub });
        cx.notify();
    }

    fn commit_title(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.title_edit.take() else { return };
        let new = t.input.read(cx).value().trim().to_string();
        let old = self.project.read(cx).project().item(&t.item).map(|i| i.title.clone());
        if old.is_some_and(|o| o != new)
            && let Err(e) = self.project.update(cx, |p, cx| p.command(cx, |s| s.rename(&t.item, &new)))
        {
            self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
        }
        if refocus {
            self.focus(window, cx);
        }
        cx.notify();
    }

    fn cancel_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.title_edit.take().is_some() {
            self.focus(window, cx);
            cx.notify();
        }
    }

    pub fn target_input(&self) -> Option<&Entity<InputState>> {
        self.target_edit.as_ref().map(|t| &t.input)
    }

    pub fn edit_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let PaneContent::Editor { item, .. } = &self.content else { return };
        let id = item.clone();
        let p = self.project.read(cx).project();
        if !p.is_document(&id) {
            return;
        }
        let current = p.item(&id).and_then(|it| it.target).map(|t| t.chars().to_string()).unwrap_or_default();
        let placeholder = cx.t("target.chars_placeholder");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(current));
        let sub = cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.commit_target(true, window, cx),
            InputEvent::Blur => this.commit_target(false, window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.target_edit = Some(FieldEdit { item: id, input, _sub: sub });
        cx.notify();
    }

    fn commit_target(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.target_edit.take() else { return };
        let raw = t.input.read(cx).value().trim().to_string();
        let old = self.project.read(cx).project().item(&t.item).and_then(|it| it.target);
        let next = if raw.is_empty() {
            Some(None)
        } else {
            widgets::parse_count(&raw).map(|n| {
                if n == 0 {
                    None
                } else {
                    DocumentTarget::new(n, old.and_then(DocumentTarget::max_chars))
                }
            })
        };
        if let Some(new_target) = next
            && new_target != old
            && let Err(e) = self.project.update(cx, |p, cx| {
                p.command(cx, |s| s.set_meta(std::slice::from_ref(&t.item), MetaChange::Target(new_target)))
            })
        {
            self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
        }
        if refocus {
            self.focus(window, cx);
        }
        cx.notify();
    }

    fn cancel_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.target_edit.take().is_some() {
            self.focus(window, cx);
            cx.notify();
        }
    }

    fn project_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let PaneContent::Editor { item, editor: Some(editor) } = &self.content {
            let project = self.project.read(cx).project();
            let lock = project.item(item).and_then(|it| it.mode_lock);
            let fallback = self.mode.unwrap_or(project.manifest().default_mode);
            editor.update(cx, |e, cx| e.set_mode_lock(lock, fallback, cx));
        }
        {
            let p = self.project.read(cx).project();
            self.history.retain(|e| retain_existing(e, p));
        }
        if let Some(e) = self.editor().cloned() {
            let names = self.project.read(cx).names().clone();
            e.update(cx, |e, cx| e.set_names(names, cx));
            self.mark_broken_links(cx);
        }
        match &mut self.content {
            PaneContent::Empty => {}
            PaneContent::Continuous { subject, members_at, .. } => match subject {
                Subject::Collection(CollectionRef::User(id))
                    if self.project.read(cx).project().collection(id).is_none() =>
                {
                    self.clear_content(cx);
                }
                Subject::Collection(_) => {
                    self.refresh_members(window, cx);
                }
                Subject::Items(_) => {
                    let rev = self.project.read(cx).project().revision();
                    if *members_at != Some(rev) {
                        self.refresh_members(window, cx);
                    }
                }
            },
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } | PaneContent::Viewer { item, .. } => {
                if self.project.read(cx).project().item(item).is_none() {
                    self.clear_content(cx);
                }
            }
            PaneContent::Cards { subject, .. } | PaneContent::Outline { subject, .. } => match subject {
                Subject::Collection(CollectionRef::User(id)) => {
                    if self.project.read(cx).project().collection(id).is_none() {
                        self.clear_content(cx);
                    }
                }
                Subject::Collection(_) => {}
                Subject::Items(ids) => {
                    let p = self.project.read(cx).project();
                    let before = ids.len();
                    ids.retain(|id| p.item(id).is_some());
                    if ids.is_empty() {
                        self.clear_content(cx);
                    } else if ids.len() != before {
                        let next = Subject::Items(ids.clone());
                        self.board_filter = None;
                        match &self.content {
                            PaneContent::Cards { view, .. } => view.update(cx, |v, cx| v.set_subject(next, cx)),
                            PaneContent::Outline { view, .. } => view.update(cx, |v, cx| v.set_subject(next, cx)),
                            _ => {}
                        }
                        cx.emit(PaneEvent::Changed);
                    }
                }
            },
        }
    }

    /// Empties the pane, as when what it showed is gone.
    fn clear_content(&mut self, cx: &mut Context<Self>) {
        self.close_name_card(cx);
        self.board_filter = None;
        self.content = PaneContent::Empty;
        self.content_subs.clear();
        cx.emit(PaneEvent::Changed);
    }

    pub(crate) fn sync_members(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_continuous() {
            self.refresh_members(window, cx);
        }
    }

    fn fallback_to_empty_folder(continuous: &[ItemId], ready: &[(ItemId, Entity<DocModel>)]) -> Option<Entity<DocModel>> {
        ready.iter().find(|(id, _)| continuous.contains(id)).map(|(_, m)| m.clone())
    }

    fn refresh_members(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subject = match &self.content {
            PaneContent::Continuous { subject, .. } => subject.clone(),
            _ => return,
        };
        let (revision, wanted) = match &subject {
            Subject::Items(ids) => {
                let p = self.project.read(cx).project();
                let wanted: Vec<ItemId> =
                    p.text_members(ids).into_iter().filter(|id| !self.unreadable.contains(id)).collect();
                (p.revision(), wanted)
            }
            Subject::Collection(col) => {
                let raw = self.project.update(cx, |m, cx| m.collection_members(col, cx));
                let p = self.project.read(cx).project();
                let wanted: Vec<ItemId> =
                    raw.into_iter().filter(|id| p.is_document(id) && !self.unreadable.contains(id)).collect();
                (p.revision(), wanted)
            }
        };
        if let PaneContent::Continuous { members, members_at, .. } = &mut self.content {
            *members_at = Some(revision);
            *members = wanted.clone();
        }
        self.pending.retain(|id| wanted.contains(id));
        let mut ready: Vec<(ItemId, Entity<DocModel>)> = Vec::with_capacity(wanted.len());
        let states = self.project.update(cx, |m, cx| m.load_docs(&wanted, cx));
        for (id, state) in states {
            match state {
                DocState::Ready(m) => ready.push((id, m)),
                DocState::Loading => {
                    self.pending.insert(id);
                }
            }
        }
        if !self.pending.is_empty() {
            cx.notify();
            return;
        }
        let shown: HashSet<ItemId> = self.source_items(cx).into_iter().collect();
        let p = self.project.read(cx).project();
        let keep = |id: &ItemId, m: &Entity<DocModel>| {
            p.item(id).is_some_and(|it| it.kind != ItemKind::Folder) || shown.contains(id) || !m.read(cx).doc().is_empty()
        };
        let mut models: Vec<Entity<DocModel>> =
            ready.iter().filter(|(id, m)| keep(id, m)).map(|(_, m)| m.clone()).collect();
        if models.is_empty()
            && let Subject::Items(ids) = &subject
        {
            models.extend(Self::fallback_to_empty_folder(ids, &ready));
        }
        if models.is_empty() {
            let had_item = if let PaneContent::Continuous { item, editor, .. } = &mut self.content {
                *editor = None;
                item.take().is_some()
            } else {
                false
            };
            self.content_subs.clear();
            if had_item {
                cx.emit(PaneEvent::Changed);
            }
            cx.notify();
            return;
        }
        match self.editor().cloned() {
            Some(e) => {
                let same = {
                    let v = e.read(cx);
                    v.source_count() == models.len()
                        && models.iter().enumerate().all(|(i, m)| v.source(i).entity_id() == m.entity_id())
                };
                if !same {
                    e.update(cx, |e, cx| e.set_sources(models, cx));
                    self.mark_broken_links(cx);
                    self.caret_moved(cx);
                }
                if let Some((id, range)) = self.pending_jump.take() {
                    self.select_in(&id, range, cx);
                }
                if let Some((id, note)) = self.pending_note.take() {
                    self.go_to_note(&id, note, cx);
                }
                if let Some(cid) = self.pending_comment.take() {
                    e.update(cx, |e, cx| e.set_active_comment(Some(cid), cx));
                }
                if self.pending_add_comment {
                    self.pending_add_comment = false;
                    e.update(cx, |e, cx| e.open_comment_popover(window, cx));
                }
            }
            None => self.show_continuous_editor(models, window, cx),
        }
        cx.notify();
    }

    fn source_items(&self, cx: &App) -> Vec<ItemId> {
        let Some(e) = self.editor() else { return Vec::new() };
        let e = e.read(cx);
        (0..e.source_count()).map(|i| e.source(i).read(cx).item().clone()).collect()
    }

    fn batch_loaded(&mut self, items: &[(ItemId, Option<String>)], window: &mut Window, cx: &mut Context<Self>) {
        let mut matched = false;
        let continuous = self.is_continuous();
        for (id, error) in items {
            if !self.pending.remove(id) {
                continue;
            }
            matched = true;
            if let Some(e) = error {
                let title = self.project.read(cx).project().item(id).map(|it| display_title(it, cx.lang()));
                let msg = cx.t_args("doc.read_failed", &[("error", e.as_str())]);
                let msg = match title {
                    Some(t) if continuous => format!("{t}: {msg}"),
                    _ => msg,
                };
                self.notices.update(cx, |n, cx| n.error(msg, cx));
                if !continuous {
                    self.pending_jump = None;
                    self.pending_note = None;
                    self.pending_comment = None;
                    self.pending_add_comment = false;
                    self.clear_content(cx);
                    cx.notify();
                    return;
                }
                self.unreadable.insert(id.clone());
            } else if !continuous
                && let DocState::Ready(model) = self.project.update(cx, |p, cx| p.load_doc(id, cx))
            {
                let focused = self.focus.contains_focused(window, cx);
                self.show_editor(id.clone(), model, window, cx);
                if self.pending_add_comment {
                    self.pending_add_comment = false;
                    if let Some(e) = self.editor().cloned() {
                        e.update(cx, |e, cx| e.open_comment_popover(window, cx));
                    }
                } else if focused && self.editor().is_some() {
                    self.focus(window, cx);
                }
                return;
            }
        }
        if !matched || !continuous {
            return;
        }
        let focused = self.focus.contains_focused(window, cx);
        if self.pending.is_empty() {
            self.refresh_members(window, cx);
            if self.editor().is_none() {
                cx.emit(PaneEvent::Changed);
            }
        }
        if focused && self.editor().is_some() {
            self.focus(window, cx);
        }
    }

    fn show_editor(&mut self, id: ItemId, model: Entity<DocModel>, window: &mut Window, cx: &mut Context<Self>) {
        let lock = self.project.read(cx).project().item(&id).and_then(|it| it.mode_lock);
        let editor = self.build_editor(vec![model], lock, self.carets.get(&id).copied(), window, cx);
        self.content = PaneContent::Editor { item: id, editor: Some(editor) };
        self.after_editor_shown(cx);
    }

    fn show_continuous_editor(
        &mut self,
        models: Vec<Entity<DocModel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = models[0].read(cx).item().clone();
        let editor = self.build_editor(models, None, None, window, cx);
        if let PaneContent::Continuous { item, editor: slot, .. } = &mut self.content {
            *item = Some(first);
            *slot = Some(editor);
        }
        self.after_editor_shown(cx);
    }

    fn build_editor(
        &mut self,
        models: Vec<Entity<DocModel>>,
        lock: Option<WritingMode>,
        caret: Option<CaretState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorView> {
        self.pending.clear();
        let mode = self.mode.unwrap_or(self.project.read(cx).project().manifest().default_mode);
        let (zoom, look) = (self.zoom, self.look.clone());
        let names = self.project.read(cx).names().clone();
        let paper = self.project.read(cx).paper.clone();
        let editor = cx.new(|cx| {
            let mut e = EditorView::with_sources(models, mode, window, cx).with_zoom(zoom).with_paper(paper, cx);
            e.set_mode_lock(lock, mode, cx);
            e.set_look(look, cx);
            e.set_names(names, cx);
            if let Some(c) = caret {
                e.restore_caret(ViewSelection::caret(DocPos::new(0, Pos::new(c.para, c.off))), c.scroll, cx);
            }
            e
        });
        self.close_name_card(cx);
        self.content_subs = vec![
            cx.subscribe(&editor, |this: &mut Self, _, ev: &EditorEvent, cx| this.editor_event(ev, cx)),
            cx.observe(&editor, |this: &mut Self, editor, cx| {
                if editor.read(cx).is_composing() {
                    this.close_name_card(cx);
                }
                cx.notify();
            }),
        ];
        editor
    }

    fn close_name_card(&mut self, cx: &mut Context<Self>) {
        if self.name_card.read(cx).is_active() {
            self.name_card.update(cx, |card, cx| card.close(cx));
        }
    }

    fn meant_at_caret(&mut self, cx: &mut Context<Self>) -> Option<Meant> {
        let editor = self.editor()?.clone();
        let at = editor.update(cx, |e, cx| e.meant_at_caret(cx));
        if at.is_none() {
            let hint = cx.t("name_card.none_at_caret");
            self.notices.update(cx, |n, cx| n.text(hint, cx));
        }
        at
    }

    fn open_meant(at: &Meant, cx: &mut Context<Self>) {
        match at {
            Meant::Link(link) => cx.emit(PaneEvent::Follow(link.target.clone())),
            Meant::Name(name) => {
                if let Some(page) = name.pages().into_iter().next() {
                    cx.emit(PaneEvent::OpenInOther(page));
                }
            }
        }
    }

    fn mark_broken_links(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let has_links = {
            let e = editor.read(cx);
            (0..e.source_count()).any(|i| e.source(i).read(cx).comments().iter().any(|c| c.target().is_some()))
        };
        if !has_links {
            if !editor.read(cx).broken_links().is_empty() {
                editor.update(cx, |e, cx| e.set_broken_links(std::sync::Arc::default(), cx));
            }
            return;
        }
        let targets: Vec<(String, ruqoku_core::comments::Target)> = {
            let e = editor.read(cx);
            (0..e.source_count())
                .flat_map(|i| e.source(i).read(cx).comments().iter())
                .filter_map(|c| Some((c.id.clone(), c.target()?.clone())))
                .collect()
        };
        let broken: std::collections::HashSet<String> = self.project.update(cx, |m, cx| {
            targets.into_iter().filter(|(_, t)| m.reach(t, cx).is_broken()).map(|(id, _)| id).collect()
        });
        editor.update(cx, |e, cx| e.set_broken_links(std::sync::Arc::new(broken), cx));
    }

    fn editor_event(&mut self, ev: &EditorEvent, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::Hint(s) => self.notices.update(cx, |n, cx| n.text(s.clone(), cx)),
            EditorEvent::ModeChanged(m) => {
                self.mode = Some(*m);
                cx.emit(PaneEvent::Changed);
            }
            EditorEvent::ZoomChanged(z) => {
                self.zoom = *z;
                cx.emit(PaneEvent::Changed);
            }
            EditorEvent::SelectionChanged => {
                self.close_name_card(cx);
                self.caret_moved(cx);
            }
            EditorEvent::Scrolled => self.close_name_card(cx),
            EditorEvent::HeadingClicked(id) => cx.emit(PaneEvent::SelectInTree(id.clone())),
            EditorEvent::OpenAlone(id) => cx.emit(PaneEvent::OpenAlone(id.clone())),
            EditorEvent::Pointed(at) => self.name_card.update(cx, |card, cx| card.pointed(at.clone(), cx)),
            EditorEvent::Open(at) => Self::open_meant(at, cx),
            EditorEvent::Snapshot { item, before, reason } => {
                self.project.update(cx, |p, cx| p.auto_snapshot(item, before, *reason, cx));
            }
        }
    }

    /// Shows two versions of `item` compared in place of the pane's view,
    /// in the pane's writing mode and zoom.
    pub fn compare_versions(
        &mut self,
        item: ItemId,
        versions: Versions,
        presentation: ComparePresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave(|e| e.view == ViewKind::Editor && e.item.as_ref() == Some(&item), cx);
        self.reset(None, window, cx);
        self.find = None;
        let mode = self.mode.unwrap_or(self.project.read(cx).project().manifest().default_mode);
        let (project, zoom) = (self.project.clone(), self.zoom);
        let view = cx.new(|cx| {
            CompareView::new(&project, item.clone(), versions, mode, zoom, window, cx).with_presentation(presentation)
        });
        let restored = item.clone();
        self.content_subs = vec![
            cx.subscribe_in(&view, window, move |this: &mut Self, _, ev: &CompareEvent, window, cx| match ev {
                CompareEvent::Editor(ev) => this.editor_event(ev, cx),
                CompareEvent::Presented(p) => cx.emit(PaneEvent::ComparePresented(*p)),
                CompareEvent::Restore(snapshot) => {
                    cx.emit(PaneEvent::RestoreSnapshot { item: restored.clone(), snapshot: snapshot.clone() });
                    this.close_compare(window, cx);
                }
                CompareEvent::Close => this.close_compare(window, cx),
            }),
            cx.observe(&view, |_, _, cx| cx.notify()),
        ];
        self.content = PaneContent::Compare { item, view };
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// Back from the compare view to the document it compared.
    pub fn close_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let PaneContent::Compare { item, .. } = &self.content else { return };
        let item = item.clone();
        let focused = self.focus.contains_focused(window, cx);
        self.reset(None, window, cx);
        self.load(&item, window, cx);
        if focused {
            self.focus(window, cx);
        }
    }

    fn after_editor_shown(&mut self, cx: &mut Context<Self>) {
        self.mark_broken_links(cx);
        self.caret_moved(cx);
        if let Some((id, c)) = self.pending_caret.take() {
            self.place_caret(&id, c, cx);
        }
        if let Some(bar) = &mut self.find {
            bar.forget_scope();
            self.find_changed(false, false, cx);
        }
        if let Some((id, range)) = self.pending_jump.take() {
            self.select_in(&id, range, cx);
        }
        if let Some((id, note)) = self.pending_note.take() {
            self.go_to_note(&id, note, cx);
        }
        if let Some(cid) = self.pending_comment.take()
            && let Some(e) = self.editor().cloned()
        {
            e.update(cx, |e, cx| e.set_active_comment(Some(cid), cx));
        }
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    fn caret_moved(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.editor().cloned() else { return };
        let id = e.read(cx).caret_source().read(cx).item().clone();
        let at_caret = e.read(cx).comment_at_caret(cx).map(|(_, cid)| cid);
        if at_caret != self.last_active_comment {
            self.last_active_comment = at_caret.clone();
            e.update(cx, |e, cx| e.set_active_comment(at_caret.clone(), cx));
            cx.emit(PaneEvent::ActiveCommentChanged(at_caret));
        }
        let changed = match &mut self.content {
            PaneContent::Editor { item, .. } => {
                let c = *item != id;
                *item = id;
                c
            }
            PaneContent::Continuous { item, .. } => {
                let c = item.as_ref() != Some(&id);
                *item = Some(id);
                c
            }
            _ => false,
        };
        if changed {
            cx.emit(PaneEvent::Changed);
        }
    }

    fn source_of(&self, id: &ItemId, cx: &App) -> Option<usize> {
        let e = self.editor()?.read(cx);
        (0..e.source_count()).find(|&i| e.source(i).read(cx).item() == id)
    }

    fn place_caret(&mut self, id: &ItemId, c: CaretState, cx: &mut Context<Self>) {
        let (Some(src), Some(e)) = (self.source_of(id, cx), self.editor().cloned()) else { return };
        e.update(cx, |e, cx| {
            e.restore_caret(ViewSelection::caret(DocPos::new(src, Pos::new(c.para, c.off))), c.scroll, cx);
        });
        self.caret_moved(cx);
    }

    pub fn selection(&self, cx: &App) -> Option<ViewSelection> {
        self.editor().map(|e| e.read(cx).selection())
    }

    /// Commits a composition in progress, or a card being renamed or given a
    /// synopsis, and queues the result at once, for a flush or a switch that
    /// follows.
    pub fn commit_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.cards().cloned() {
            v.update(cx, |v, cx| v.commit_edit(true, window, cx));
        }
        if let Some(v) = self.outline().cloned() {
            v.update(cx, |v, cx| v.commit_edit(true, window, cx));
        }
        let Some(e) = self.editor().cloned() else { return };
        if !e.read(cx).is_composing() {
            return;
        }
        let id = e.read(cx).caret_source().read(cx).item().clone();
        e.update(cx, |e, cx| e.commit_composition(cx));
        self.project.read(cx).queue_text(&id, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.content_focus(cx).unwrap_or_else(|| self.focus.clone()).focus(window, cx);
    }

    /// The focus handle of the view the pane shows, once it has one.
    fn content_focus(&self, cx: &App) -> Option<FocusHandle> {
        match &self.content {
            PaneContent::Editor { editor: Some(e), .. } | PaneContent::Continuous { editor: Some(e), .. } => {
                Some(e.read(cx).focus_handle(cx))
            }
            PaneContent::Cards { view, .. } => Some(view.read(cx).focus_handle(cx)),
            PaneContent::Outline { view, .. } => Some(view.read(cx).focus_handle(cx)),
            PaneContent::Compare { view, .. } => Some(view.read(cx).focus_handle(cx)),
            PaneContent::Viewer { view, .. } => Some(view.focus_handle(cx)),
            _ => None,
        }
    }

    pub fn editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor().is_some_and(|e| e.read(cx).focus_handle(cx).contains_focused(window, cx))
    }

    pub fn pane_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor_focused(window, cx)
            || self.cards().is_some_and(|v| v.read(cx).focus_handle(cx).contains_focused(window, cx))
            || self.outline().is_some_and(|v| v.read(cx).focus_handle(cx).contains_focused(window, cx))
            || self.compare().is_some_and(|v| v.read(cx).contains_focused(window, cx))
            || matches!(&self.content, PaneContent::Viewer { view, .. } if view.focus_handle(cx).contains_focused(window, cx))
    }

    pub fn arrange(&mut self, marked: bool, can_split: bool, can_close: bool, cx: &mut Context<Self>) {
        if (self.marked, self.can_split, self.can_close) != (marked, can_split, can_close) {
            (self.marked, self.can_split, self.can_close) = (marked, can_split, can_close);
            cx.notify();
        }
    }

    pub(crate) fn set_detached(&mut self) {
        self.detached = true;
        self.can_split = false;
    }

    pub(crate) fn movable(&self) -> bool {
        !matches!(self.content, PaneContent::Empty | PaneContent::Compare { .. })
    }

    /// Shows the pane in focus mode with `look`, or with none as usual.
    pub fn set_look(&mut self, look: Option<Look>, cx: &mut Context<Self>) {
        if self.look == look {
            return;
        }
        self.look = look.clone();
        if let Some(e) = self.editor().cloned() {
            e.update(cx, |e, cx| e.set_look(look, cx));
        }
        cx.notify();
    }

    pub fn toggle_mode_lock(&mut self, cx: &mut Context<Self>) {
        let PaneContent::Editor { item, editor: Some(editor) } = &self.content else { return };
        let editor = editor.read(cx);
        let lock = (!editor.mode_locked()).then_some(editor.mode());
        if let Err(e) = self.project.update(cx, |p, cx| {
            p.command(cx, |s| s.set_meta(std::slice::from_ref(item), MetaChange::ModeLock(lock)))
        }) {
            self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
        }
    }

    pub fn toggle_mode(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.shown_editor(cx) {
            e.update(cx, |e, cx| {
                let m = e.mode().toggled();
                e.set_mode(m, cx);
            });
        }
    }

    /// Moves the caret to a place in a document the pane shows, now or once
    /// it is read.
    pub fn jump_to(&mut self, id: &ItemId, pos: Pos, cx: &mut Context<Self>) {
        self.select_in(id, pos..pos, cx);
    }

    /// Selects a range of a document the pane shows, now or once it is
    /// read, and scrolls it into view. False when the pane does not
    /// show it.
    pub fn select_in(&mut self, id: &ItemId, range: Range<Pos>, cx: &mut Context<Self>) -> bool {
        if let (Some(src), Some(e)) = (self.source_of(id, cx), self.editor().cloned()) {
            e.update(cx, |e, cx| {
                if range.is_empty() {
                    e.jump_to(DocPos::new(src, range.start), cx);
                } else {
                    e.select_range(src, range, cx);
                }
            });
            return true;
        }
        if !self.pending.is_empty() && self.shows(id) {
            self.pending_jump = Some((id.clone(), range));
            return true;
        }
        false
    }

    /// Jumps to a revision note's anchored phrase and highlights it.
    pub fn jump_to_comment(&mut self, id: &ItemId, comment_id: String, range: Range<Pos>, cx: &mut Context<Self>) -> bool {
        let ok = self.select_in(id, range, cx);
        if let Some(e) = self.editor().cloned() {
            self.last_active_comment = Some(comment_id.clone());
            e.update(cx, |e, cx| e.set_active_comment(Some(comment_id), cx));
        } else if ok {
            self.pending_comment = Some(comment_id);
        }
        ok
    }

    /// Selects note `note` of `id` where it stands now, once the document
    /// is shown. A note no longer there leaves the document where it opened.
    pub fn go_to_note(&mut self, id: &ItemId, note: String, cx: &mut Context<Self>) -> bool {
        if let (Some(src), Some(e)) = (self.source_of(id, cx), self.editor().cloned()) {
            let range = e.read(cx).source(src).read(cx).comments().iter().find(|c| c.id == note).map(|c| c.range());
            return range.is_some_and(|range| self.jump_to_comment(id, note, range, cx));
        }
        if !self.pending.is_empty() && self.shows(id) {
            self.pending_note = Some((id.clone(), note));
            return true;
        }
        false
    }

    /// Opens the inline revision-note popover in the editor (or queues it while
    /// the document finishes loading).
    pub fn open_comment_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor().cloned() {
            e.update(cx, |e, cx| e.open_comment_popover(window, cx));
        } else if !self.pending.is_empty() {
            self.pending_add_comment = true;
        }
    }

    pub fn comment_at_caret(&self, cx: &App) -> Option<(ItemId, String)> {
        self.editor()?.read(cx).comment_at_caret(cx)
    }

    pub fn reveal(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.jump_to(id, Pos::default(), cx);
    }

    pub fn next_warning(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.editor() {
            e.update(cx, |e, cx| e.goto_next_warning(cx));
        }
    }

    pub fn caret_anchor(&mut self, cx: &mut Context<Self>) -> Option<Point<Pixels>> {
        self.editor()?.update(cx, |e, cx| e.caret_anchor(cx))
    }

    /// Full statistics for the pane's active document/continuous subject and its
    /// current text selection.
    pub fn active_stats(&self, cx: &mut Context<Self>) -> (Option<Stats>, Option<Stats>) {
        let Some(editor) = self.editor().cloned() else { return (None, None) };
        let items = self.source_items(cx);
        let mut counts = Counts::default();
        for id in &items {
            if let Some(c) = self.project.update(cx, |p, cx| p.counts(id, cx)) {
                counts.add(&c);
            }
        }
        let doc_stats = (!items.is_empty()).then_some(Stats { counts, documents: items.len() });
        let sel_stats = if editor.read(cx).selection().is_empty() {
            None
        } else {
            let e = editor.read(cx);
            let mut c = Counts::default();
            let mut srcs = HashSet::new();
            for (src, r) in e.selected_ranges(cx) {
                srcs.insert(src);
                c.add(&count::count_range(e.source(src).read(cx).doc(), r.start, r.end));
            }
            Some(Stats { counts: c, documents: srcs.len().max(1) })
        };
        (doc_stats, sel_stats)
    }

    /// The characters of the text the pane shows, and the document's target;
    /// a Continuous view has none.
    pub fn count(&self, cx: &mut App) -> (usize, Option<DocumentTarget>) {
        if !self.is_continuous() {
            return self.item_count(cx);
        }
        let basis = self.project.read(cx).project().manifest().primary_count;
        let mut total = 0;
        for id in self.source_items(cx) {
            total += self.project.update(cx, |p, cx| p.counts(&id, cx)).unwrap_or_default().primary(basis);
        }
        (total, None)
    }

    /// The count and target of the document at the caret, in either view.
    pub fn item_count(&self, cx: &mut App) -> (usize, Option<DocumentTarget>) {
        let Some(id) = self.item().cloned() else { return (0, None) };
        let basis = self.project.read(cx).project().manifest().primary_count;
        let count = self.project.update(cx, |p, cx| p.counts(&id, cx)).unwrap_or_default().primary(basis);
        (count, self.project.read(cx).project().item(&id).and_then(|it| it.target))
    }

    /// What the status bar says of this pane while it is the active one:
    /// the pieces that lead the bar, and the text zoom it ends
    /// with when the pane holds an editor. One bar serves every pane, so a
    /// split never stacks a footer under each pane.
    pub fn status_readout(&mut self, c: &crate::theme::Chrome, cx: &mut Context<Self>) -> (Vec<AnyElement>, Option<AnyElement>) {
        let lang = cx.lang();
        match &self.content {
            PaneContent::Cards { view, .. } => {
                let (cards, chars, selected) = view.update(cx, |v, cx| v.footer_stats(cx));
                let mut out = vec![
                    div().child(lang.t_args("cards.n_cards", &[("n", &i18n::format_int(cards))])).into_any_element(),
                    div().child(lang.format_chars(chars)).into_any_element(),
                ];
                if selected > 1 {
                    out.push(
                        div()
                            .child(lang.t_args("cards.n_selected", &[("n", &i18n::format_int(selected))]))
                            .into_any_element(),
                    );
                }
                return (out, None);
            }
            PaneContent::Viewer { view, .. } => {
                let out = view.summary(cx).into_iter().map(|s| div().child(s).into_any_element()).collect();
                return (out, None);
            }
            _ => {}
        }
        let Some(editor) = self.editor().cloned() else { return (Vec::new(), None) };
        let mut out = vec![self.render_footer_count(c, cx)];
        if self.is_continuous() {
            let n = editor.read(cx).source_count();
            let p = self.project.read(cx).project();
            let title = self.item().and_then(|id| p.item(id)).map(|it| display_title(it, lang)).unwrap_or_default();
            out.push(
                div()
                    .min_w_0()
                    .truncate()
                    .child(format!(
                        "{}　{}",
                        lang.t_args("pane.n_documents", &[("n", &i18n::format_int(n))]),
                        lang.t_args("pane.in_document", &[("title", &title)])
                    ))
                    .into_any_element(),
            );
        }
        // Only a zoom away from 100% is news, and the click that
        // resets it is wanted only then.
        let percent = (editor.read(cx).zoom() * 100.0).round() as i32;
        if percent == 100 {
            return (out, None);
        }
        let zoom_label = format!("{percent}%");
        let zoom = div()
            .id("pane-zoom")
            .debug_selector(|| "pane-zoom".into())
            .role(Role::Button)
            .aria_label(zoom_label.clone())
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_1()
            .hover_pill(c)
            .child(Icon::from(AssetIcon::ZoomIn).small())
            .child(zoom_label)
            .aria_description(cx.t("cmd.zoom_reset"))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(e) = this.editor() {
                    e.update(cx, |e, cx| e.set_zoom(1.0, cx));
                }
            }))
            .into_any_element();
        (out, Some(zoom))
    }

    fn render_footer_count(&self, c: &crate::theme::Chrome, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.editor().cloned() else { return div().into_any_element() };
        let lang = cx.lang();
        if let Some(t) = &self.target_edit {
            return div()
                .w(px(110.0))
                .on_action(|_: &text_input::Enter, _, _| {})
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_target(window, cx)))
                .child(Input::new(&t.input).small().aria_label(lang.t("target.document")))
                .into_any_element();
        }
        if !editor.read(cx).selection().is_empty() {
            let basis = self.project.read(cx).project().manifest().primary_count;
            let e = editor.read(cx);
            let mut counts = Counts::default();
            for (src, r) in e.selected_ranges(cx) {
                counts.add(&count::count_range(e.source(src).read(cx).doc(), r.start, r.end));
            }
            let text = lang.t_args("count.selection_of", &[("n", &lang.format_chars(counts.primary(basis)))]);
            return div().child(text).into_any_element();
        }
        let (total, doc_target) = self.count(cx);
        if self.is_continuous() {
            return div().child(lang.format_chars(total)).into_any_element();
        }
        match doc_target {
            Some(target) => {
                let status = TargetStatus::progress(total, target.chars(), target.max_chars());
                let percent = status.percent();
                let tone = widgets::target_tone(status, c);
                let counts_label = format!("{} / {}", i18n::format_int(total), lang.format_chars(target.chars()));
                let pct_label = match status {
                    TargetStatus::Over { .. } => {
                        format!("{percent}% ({})", lang.t("target.over_short"))
                    }
                    _ => format!("{percent}%"),
                };
                div()
                    .id("pane-target")
                    .role(Role::Button)
                    .aria_label(format!("{counts_label} {pct_label}"))
                    .aria_description(lang.t("target.set_document"))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .hover_pill(c)
                    .child(counts_label)
                    .child(widgets::target_bar(status, Some(96.0), 4.0, c))
                    .child(div().text_color(tone).child(pct_label))
                    .on_click(cx.listener(|this, _, window, cx| this.edit_target(window, cx)))
                    .into_any_element()
            }
            None => widgets::text_button("pane-target", lang.format_chars(total))
                .aria_description(lang.t("target.set_document"))
                .hover_pill(c)
                .on_click(cx.listener(|this, _, window, cx| this.edit_target(window, cx)))
                .into_any_element(),
        }
    }

    fn crumb_path(&self, cx: &App) -> (Vec<(ItemId, String)>, String) {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        // The item and the folders above it, outermost first.
        let chain_of = |id: &ItemId| {
            let mut chain = Vec::new();
            let mut seen = HashSet::new();
            let mut cur = p.item(id);
            while let Some(it) = cur {
                if !seen.insert(it.id.clone()) {
                    break;
                }
                chain.push((it.id.clone(), display_title(it, lang)));
                cur = it.parent.as_ref().and_then(|pid| p.item(pid));
            }
            chain.reverse();
            chain
        };
        let single = match &self.content {
            PaneContent::Empty => return (Vec::new(), String::new()),
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } | PaneContent::Viewer { item, .. } => item,
            PaneContent::Continuous { subject, .. }
            | PaneContent::Cards { subject, .. }
            | PaneContent::Outline { subject, .. } => match subject {
                Subject::Collection(col) => return (Vec::new(), collection_name(col, p, lang).unwrap_or_default()),
                Subject::Items(items) => match items.as_slice() {
                    [one] => one,
                    // Several items: the folders they all sit in lead to them.
                    many => {
                        let mut common: Vec<(ItemId, String)> = Vec::new();
                        for (k, id) in many.iter().enumerate() {
                            let mut chain = chain_of(id);
                            chain.pop();
                            if k == 0 {
                                common = chain;
                            } else {
                                let shared = common.iter().zip(&chain).take_while(|(a, b)| a.0 == b.0).count();
                                common.truncate(shared);
                            }
                        }
                        // Titled by the count alone: called the selected
                        // items, they read as the cards chosen in the pane.
                        return (common, lang.t_args("pane.n_gathered", &[("n", &i18n::format_int(many.len()))]));
                    }
                },
            },
        };
        let mut chain = chain_of(single);
        let last = chain.pop().map(|(_, t)| t).unwrap_or_default();
        (chain, last)
    }

    fn click_crumb(&mut self, anc: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_continuous() {
            self.open_continuous(vec![anc.clone()], window, cx);
        } else {
            let kind = if self.is_outline() { ViewKind::Outline } else { ViewKind::Cards };
            let current_single = self.subject_view().map(|(id, _)| id);
            let select = current_single.filter(|c| self.project.read(cx).project().children(anc).contains(c));
            self.open_board(kind, vec![anc.clone()], select, window, cx);
        }
        self.focus(window, cx);
    }

    fn confirm_rewrite_utf8(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let model = editor.read(cx).caret_source().clone();
        if !model.read(cx).buffer().is_read_only() {
            return;
        }
        let id = model.read(cx).item().clone();
        let lang = cx.lang();
        let confirmed = widgets::confirm(
            &lang.t("doc.rewrite_utf8_confirm"),
            Some(&lang.t("doc.rewrite_utf8_detail")),
            "doc.rewrite_utf8",
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this: &mut Pane, cx| {
                    model.update(cx, |m, cx| {
                        m.edit(cx, |b| b.set_read_only(false));
                        cx.notify();
                    });
                    this.project.read(cx).queue_text(&id, cx);
                    this.project.read(cx).queue().flush_soon();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Unlocks the document the caret is in, as its lock in the header offers.
    fn unlock(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let id = editor.read(cx).caret_source().read(cx).item().clone();
        if let Err(e) = self.project.update(cx, |p, cx| {
            p.command(cx, |s| s.set_meta(std::slice::from_ref(&id), MetaChange::Locked(false)))
        }) {
            self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
        }
    }

    fn render_title(
        &self,
        read_only: bool,
        locked: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let drag = DraggedPane(cx.entity_id());
        let tip = lang.t("pane.drag");
        let factor = window.scale_factor();
        let (before, after) = path_insets(PATH_GAP, factor);
        let slot = |name| path_icon_width(name, factor);
        let path_icon = |name| {
            let (left, right) = path_icon_blanks(name, PATH_ICON, factor);
            Icon::from(name).with_size(PATH_ICON).flex_none().ml(before - left).mr(after - right)
        };
        let grip = div()
            .id("pane-grip")
            .debug_selector(|| "pane-grip".into())
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .h(scale::CONTROL)
            .rounded(px(widgets::CONTROL_RADIUS))
            .text_color(c.muted)
            .hover(move |d| d.bg(c.hover).text_color(c.accent_text))
            .cursor_grab()
            .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
            .on_drag(drag, |d, _, _, cx| cx.new(|_| *d))
            .child(path_icon(AssetIcon::GripVertical));
        let nav = |id: &'static str, icon: AssetIcon, tip: &str, cmd_id: &str, forward: bool, cx: &mut Context<Self>| {
            let enabled = if forward { self.can_go_forward() } else { self.can_go_back() };
            widgets::bar_icon(id)
                .w(slot(icon))
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Buttons don't take focus, so the pane takes it.
                    this.focus(window, cx);
                    this.go(forward, window, cx);
                }))
                .icon_key_tip(icon, cx.t(tip), cmd_id, cx)
        };
        let back = nav("pane-back", AssetIcon::ArrowLeft, "pane.back", "ruqoku::GoBack", false, cx);
        let forward = nav("pane-forward", AssetIcon::ArrowRight, "pane.forward", "ruqoku::GoForward", true, cx);
        let p = self.project.read(cx).project();
        let item_icon = |id: &ItemId| {
            let it = p.item(id)?;
            let name = widgets::item_icon(p, it, false);
            Some(path_icon(name).text_color(widgets::item_icon_color(p, it, &c).unwrap_or(c.muted)))
        };
        let (dot, icon) = match &self.content {
            PaneContent::Empty => (None, None),
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } | PaneContent::Viewer { item, .. } => {
                (None, item_icon(item))
            }
            PaneContent::Continuous { subject, .. }
            | PaneContent::Cards { subject, .. }
            | PaneContent::Outline { subject, .. } => match subject {
                Subject::Collection(col) => match col {
                    CollectionRef::RecentlyEdited => (None, Some(path_icon(AssetIcon::Calendar))),
                    CollectionRef::SearchResults => (None, Some(path_icon(AssetIcon::Search))),
                    CollectionRef::User(id) => {
                        let col = p.collection(id);
                        let dot = col.and_then(|c| c.color.as_deref()).and_then(parse_hex);
                        let icon = if col.is_some_and(|c| matches!(c.kind, CollectionKind::Rules { .. })) {
                            AssetIcon::Settings2
                        } else {
                            AssetIcon::BookOpen
                        };
                        (dot, Some(path_icon(icon)))
                    }
                },
                // The icon belongs to the named subject, not the document
                // under the caret or a selected card within it.
                Subject::Items(items) => match items.as_slice() {
                    [one] => (None, item_icon(one)),
                    _ => (None, Some(path_icon(AssetIcon::ListChecks))),
                },
            },
        };
        let (ancestors, last) = self.crumb_path(cx);
        let space = self.path_space.clone();
        let mut room = space.get();
        // The item has first claim on the space, then its nearest folder,
        // and so on out towards the root.
        let title = match &self.title_edit {
            Some(t) => {
                let width = px(200.0);
                room -= width + before + after;
                div()
                    .ml(before)
                    .mr(after)
                    .w(width)
                    .min_w_0()
                    // Enter and Esc end the edit, and go no further.
                    .on_action(|_: &text_input::Enter, _, _| {})
                    .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_title(window, cx)))
                    .child(Input::new(&t.input).small().aria_label(lang.t("cmd.tree_rename")))
                    .into_any_element()
            }
            None => {
                let editable = self.titled_item(cx).is_some();
                let name = SharedString::from(last);
                let label = path_label(name.clone(), scale::TITLE, room.min(px(320.0)), window, cx);
                room -= label.width;
                label.element()
                    .id("pane-title")
                    .debug_selector(|| "pane-title".into())
                    .when(!self.detached, |d| d.on_drag(drag, |d, _, _, cx| cx.new(|_| *d)))
                    .ui_title()
                    // Beside the active pane, the others' titles sit back
                    // with their headers.
                    .text_color(if self.can_close && !self.marked { c.muted } else { c.accent_text })
                    .when(editable, |d| {
                        d.role(Role::Button)
                            .aria_label(name)
                            .aria_description(lang.t("cmd.tree_rename"))
                            .cursor_text()
                            .on_click(cx.listener(|this, _, window, cx| this.edit_title(window, cx)))
                    })
                    .into_any_element()
            }
        };
        let mut crumbs = Vec::new();
        for (depth, (id, name)) in ancestors.into_iter().rev().enumerate() {
            room -= slot(AssetIcon::ChevronRight);
            if room <= before + after {
                break;
            }
            let name = SharedString::from(name);
            let label = path_label(name.clone(), scale::BODY, room, window, cx);
            if label.width > room || (label.text == "…" && label.text != name) {
                break;
            }
            room -= label.width;
            let crumb = label
                .element()
                .id(SharedString::from(format!("crumb-{id}")))
                .debug_selector(|| format!("pane-ancestor-{depth}"))
                .role(Role::Button)
                .aria_label(name)
                .cursor_pointer()
                .text_color(c.muted)
                .hover_pill(&c)
                .mx_0()
                .px_0()
                .on_click(cx.listener(move |this, _, window, cx| this.click_crumb(&id, window, cx)));
            let chevron = path_icon(AssetIcon::ChevronRight).text_color(c.muted.opacity(0.7));
            crumbs.push(div().flex().items_center().child(crumb).child(chevron));
        }
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .text_color(c.muted)
            .when_some(dot, |d, color| {
                d.child(div().size(px(8.0)).ml(before).mr(after).flex_none().rounded_full().bg(color))
            })
            .children(icon);
        let badges = div()
            .flex()
            .flex_none()
            .items_center()
            // The lock stands by the title, as the tree's does, and opens it.
            .when(locked, |d| {
                d.child(
                    div().flex_none().debug_selector(|| "doc-locked".into()).child(
                        widgets::button("doc-locked")
                            .ghost()
                            .small()
                            .w(slot(AssetIcon::Lock))
                            .on_click(cx.listener(|this, _, _, cx| this.unlock(cx)))
                            .icon_tip(AssetIcon::Lock, lang.t("doc.unlock_tip")),
                    ),
                )
            })
            .when(read_only, |d| {
                d.child(
                    widgets::text_button("doc-read-only", lang.t("doc.read_only"))
                        .debug_selector(|| "doc-read-only".into())
                        .ml(before)
                        .mr(after)
                        .ui_small()
                        .text_color(c.warning)
                        .aria_description(lang.t("doc.rewrite_utf8"))
                        .on_click(cx.listener(|this, _, window, cx| this.confirm_rewrite_utf8(window, cx))),
                )
            })
            .when(self.locked, |d| {
                d.child(div().ml(before).mr(after).ui_small().text_color(c.accent_text).child(lang.t("pane.locked")))
            });
        let view = cx.entity_id();
        let path = div()
            .debug_selector(|| "pane-path".into())
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .overflow_hidden()
            .child(div().flex().min_w_0().overflow_hidden().children(crumbs.into_iter().rev()))
            .child(mark)
            .child(title)
            .child(badges)
            .on_children_prepainted(move |children, window, _| {
                let [_, mark, _, badges] = children.as_slice() else { return };
                let room = window.content_mask().bounds.size.width - mark.size.width - badges.size.width;
                if space.replace(room) != room {
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            });
        div()
            .flex_1()
            .flex()
            .items_center()
            .min_w(px(20.0))
            .overflow_hidden()
            .ui_body()
            .when(!self.detached, |d| d.child(grip))
            .when(self.bounds().size.width >= px(NAV_WIDTH), |d| d.child(back).child(forward))
            .child(path)
    }

    fn pane_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let weak = cx.entity().downgrade();
        let (can_split, can_close, locked) = (self.can_split, self.can_close, self.locked);
        let detached = self.detached;
        let movable = self.movable() && (can_split || can_close);
        let labels =
            [lang.t("pane.split_right"), lang.t("pane.split_down"), lang.t("pane.lock"), lang.t("pane.close")];
        // "Open selection in other pane", for the views whose selection can drive another pane.
        let open_other = match &self.content {
            PaneContent::Cards { .. } => Some(lang.t("cards.open_in_other")),
            PaneContent::Outline { .. } => Some(lang.t("outline.open_in_other")),
            _ => None,
        }
        .map(|label| (label, self.open_in_other));
        let tip = lang.t("pane.menu");
        let button = if self.is_cards() || self.is_outline() {
            board_tools::icon("pane-menu", cx)
        } else {
            widgets::bar_icon("pane-menu")
        };
        let button = button.icon(IconName::Ellipsis).accessibility_label(tip.clone());
        widgets::tip(
            "pane-menu",
            button.dropdown_menu(
                move |menu, _, cx| {
                    let emit = |ev: PaneEvent| {
                        let w = weak.clone();
                        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                            let _ = w.update(cx, |_, cx| cx.emit(ev.clone()));
                        }
                    };
                    let w = weak.clone();
                    let menu = match &open_other {
                        Some((label, on)) => {
                            let (w, on) = (weak.clone(), *on);
                            menu.item(PopupMenuItem::new(label.clone()).checked(on).on_click(move |_, window, cx| {
                                let _ = w.update(cx, |p, cx| {
                                    p.set_open_in_other(!on, cx);
                                    p.focus(window, cx);
                                });
                            }))
                            .separator()
                        }
                        None => menu,
                    };
                    if detached {
                        return menu
                            .item(
                                widgets::menu_item(lang.t("cmd.return_pane_to_main"), "ruqoku::ReturnPaneToMain", cx)
                                    .on_click(emit(PaneEvent::ToggleWindow)),
                            )
                            .item(
                                widgets::menu_item(lang.t("cmd.close_window"), "ruqoku::ClosePane", cx)
                                    .on_click(emit(PaneEvent::Close)),
                            );
                    }
                    menu.item(
                        widgets::menu_item(labels[0].clone(), "ruqoku::SplitRight", cx)
                            .disabled(!can_split)
                            .on_click(emit(PaneEvent::SplitRight)),
                    )
                    .item(
                        widgets::menu_item(labels[1].clone(), "ruqoku::SplitDown", cx)
                            .disabled(!can_split)
                            .on_click(emit(PaneEvent::SplitDown)),
                    )
                    .item(
                        widgets::menu_item(lang.t("cmd.move_pane_to_window"), "ruqoku::MovePaneToWindow", cx)
                            .disabled(!movable)
                            .on_click(emit(PaneEvent::ToggleWindow)),
                    )
                    .item(
                        widgets::menu_item(labels[2].clone(), "ruqoku::ToggleLockPane", cx)
                            .checked(locked)
                            .on_click(move |_, window, cx| {
                                let _ = w.update(cx, |p, cx| {
                                    p.set_locked(!p.locked, cx);
                                    p.focus(window, cx);
                                });
                            }),
                    )
                    .separator()
                    .item(
                        widgets::menu_item(labels[3].clone(), "ruqoku::ClosePane", cx)
                            .disabled(!can_close)
                            .on_click(emit(PaneEvent::Close)),
                    )
                },
            ),
            tip,
        )
    }

    /// The writing-mode toggle, as a pair whose current half is raised.
    fn mode_button(&self, mode: WritingMode, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let tip = lang.t("mode.toggle");
        let locked = self.editor().is_some_and(|e| e.read(cx).mode_locked());
        let mut group = widgets::segment_track(&chrome(cx)).id("pane-mode").role(Role::RadioGroup);
        // Inked only in the active pane, so the accent marks which that is.
        let inked = !(self.can_close && !self.marked);
        for (m, id, label, name) in [
            (WritingMode::Vertical, "pane-mode-v", "mode.toggle_v", "mode.vertical"),
            (WritingMode::Horizontal, "pane-mode-h", "mode.toggle_h", "mode.horizontal"),
        ] {
            let chosen = m == mode;
            group = group.child(
                widgets::segment_inked(widgets::button(id).small().px_2(), chosen, inked, cx)
                    .disabled(locked && !chosen)
                    .label(lang.t(label))
                    .accessibility_label(lang.t(name))
                    .role(Role::RadioButton)
                    .toggled(chosen)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // Buttons don't take focus, so the pane takes it.
                        this.focus(window, cx);
                        if !chosen {
                            this.toggle_mode(cx);
                        }
                    }))
                    .key_tip(tip.clone(), "rq_editor::ToggleWritingMode", cx),
            );
        }
        group
    }

    /// The view switch: the current view by name, opening a menu of
    /// all four. Every view keeps its place in the menu; one the subject
    /// can't show is disabled rather than removed.
    fn view_switch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let current = self.view_kind();
        let editor_target: Option<ItemId> = match &self.content {
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } => Some(item.clone()),
            PaneContent::Continuous { item, .. } => item.clone(),
            PaneContent::Cards { subject: Subject::Items(items), .. }
            | PaneContent::Outline { subject: Subject::Items(items), .. } => match items.as_slice() {
                [one] if self.project.read(cx).project().item(one).is_some_and(|it| it.kind == ItemKind::Text) => {
                    Some(one.clone())
                }
                _ => None,
            },
            PaneContent::Cards { subject: Subject::Collection(_), .. }
            | PaneContent::Outline { subject: Subject::Collection(_), .. }
            | PaneContent::Viewer { .. }
            | PaneContent::Empty => None,
        };
        // A page, as the tree draws a document: a pen would read as a tool.
        // Continuous is the same page stacked, so the two text views pair.
        let views = [
            (ViewKind::Editor, Icon::from(IconName::FileText), lang.t("pane.view_editor")),
            (ViewKind::Continuous, Icon::from(AssetIcon::Files), lang.t("pane.view_continuous")),
            (ViewKind::Cards, Icon::from(AssetIcon::LayoutGrid), lang.t("pane.view_cards")),
            (ViewKind::Outline, Icon::from(AssetIcon::ListTree), lang.t("pane.view_outline")),
        ];
        let shown = views.iter().find(|(kind, ..)| Some(*kind) == current).unwrap_or(&views[0]);
        let (shown_kind, icon, name) = (shown.0, shown.1.clone(), shown.2.clone());
        // Every view's name, the others folded to no height, so the switch is
        // as wide as its longest name whatever it shows, and the controls
        // before it line up down a column of panes.
        let names = div().flex().flex_col().children(views.iter().map(|(kind, _, label)| {
            div().whitespace_nowrap().child(label.clone()).when(*kind != shown_kind, |d| d.h_0().overflow_hidden())
        }));
        let weak = cx.entity().downgrade();
        let c = chrome(cx);
        let show_name = self.bounds().size.width >= px(VIEW_NAME_WIDTH);
        let trigger = if self.is_cards() || self.is_outline() {
            // Without a label the kit gives the icon and caret a single icon's square.
            board_tools::accent(board_tools::tool("pane-view", cx), cx)
                .when(!show_name, |b| b.w(px(46.0)).px_1p5())
        } else {
            // Match the writing direction's track, including on hover.
            let fill = if c.dark { c.track } else { c.track.opacity(0.7) };
            let lit = crate::theme::over(widgets::segment_hover(&c), fill);
            let look = ButtonCustomVariant::new(cx).foreground(c.fg).hover_foreground(c.fg).hover(lit).active(lit);
            widgets::tool("pane-view").custom(look).rounded(px(widgets::CONTROL_RADIUS)).bg(fill)
        };
        let trigger = trigger
            .icon(icon)
            .when(show_name, |b| b.child(names))
            .accessibility_label(name)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.check_side(gpui_kit::component::Side::Right);
                for (kind, icon, name) in &views {
                    let (kind, w, target) = (*kind, weak.clone(), editor_target.clone());
                    let enabled = target.is_some() || kind != ViewKind::Editor;
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .icon(icon.clone())
                            .checked(Some(kind) == current)
                            .disabled(!enabled)
                            .on_click(move |_, window, cx| {
                                let _ = w.update(cx, |this, cx| this.choose_view(kind, target.as_ref(), window, cx));
                            }),
                    );
                }
                menu
            });
        widgets::tip("pane-view", trigger, lang.t("pane.view"))
    }

    /// What picking `kind` in the view switch does from the current view;
    /// `target` is the document the editor would show.
    fn choose_view(&mut self, kind: ViewKind, target: Option<&ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        match (kind, self.view_kind()) {
            (_, None) => {}
            (ViewKind::Editor, Some(ViewKind::Editor)) if self.compare().is_some() => self.close_compare(window, cx),
            (ViewKind::Editor, Some(ViewKind::Editor)) | (ViewKind::Continuous, Some(ViewKind::Continuous)) => {
                self.focus(window, cx)
            }
            (ViewKind::Editor, Some(ViewKind::Continuous)) | (ViewKind::Continuous, Some(_)) => {
                self.toggle_view(window, cx)
            }
            (ViewKind::Editor, Some(ViewKind::Cards | ViewKind::Outline)) => {
                if let Some(target) = target {
                    self.open(target, window, cx);
                    self.focus(window, cx);
                }
            }
            (ViewKind::Cards | ViewKind::Outline, Some(_)) => self.view_board(kind, window, cx),
        }
    }

    /// The outline's tools, set in the pane header before the view switch.
    fn outline_controls(&self, view: Entity<OutlineView>, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let manifest = self.project.read(cx).project().manifest().clone();
        let config = self.outline_config.sanitized_for(&manifest.custom_fields);
        let weak = cx.entity().downgrade();
        let builtin_cols: Vec<(ruqoku_core::outline::OutlineColumn, String, bool)> = config
            .columns
            .iter()
            .filter(|spec| !spec.column.is_required() && spec.column.custom_id().is_none())
            .map(|spec| (spec.column.clone(), outline::column_title(&spec.column, &manifest, lang), spec.visible))
            .collect();
        let custom_cols: Vec<(ruqoku_core::outline::OutlineColumn, String, bool)> = config
            .columns
            .iter()
            .filter(|spec| spec.column.custom_id().is_some())
            .map(|spec| (spec.column.clone(), outline::column_title(&spec.column, &manifest, lang), spec.visible))
            .collect();
        let show_synopsis = config.show_synopsis;
        let show_syn_label = lang.t("outline.show_synopsis");
        let reset_label = lang.t("outline.reset_columns");

        let columns_menu = board_tools::tool("outline-columns", cx)
            .icon(AssetIcon::Columns3)
            .label(lang.t("outline.columns"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (col, label, visible) in &builtin_cols {
                    let col = col.clone();
                    let w = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(*visible)
                            .on_click(move |_, _, cx| {
                                let col = col.clone();
                                let _ = w.update(cx, |p, cx| p.update_outline_config(|cfg| cfg.toggle_column(col), cx));
                            }),
                    );
                }
                if !custom_cols.is_empty() {
                    menu = menu.separator();
                    for (col, label, visible) in &custom_cols {
                        let col = col.clone();
                        let w = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(*visible)
                                .on_click(move |_, _, cx| {
                                    let col = col.clone();
                                    let _ = w.update(cx, |p, cx| {
                                        p.update_outline_config(|cfg| cfg.toggle_column(col), cx)
                                    });
                                }),
                        );
                    }
                }
                let w_syn = weak.clone();
                let w_reset = weak.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new(show_syn_label.clone())
                            .checked(show_synopsis)
                            .on_click(move |_, _, cx| {
                                let _ = w_syn.update(cx, |p, cx| {
                                    p.update_outline_config(|cfg| cfg.set_show_synopsis(!show_synopsis), cx)
                                });
                            }),
                    )
                    .separator()
                    .item(PopupMenuItem::new(reset_label.clone()).on_click(move |_, _, cx| {
                        let _ = w_reset.update(cx, |p, cx| p.update_outline_config(|cfg| cfg.reset(), cx));
                    }))
            });

        let filtering = view.read(cx).filter_counts().is_some();
        let view_exp = view.clone();
        let view_col = view;
        let expand_all = board_tools::tool("outline-expand-all", cx)
            .icon(AssetIcon::ListChevronsUpDown)
            .label(lang.t("outline.expand_all"))
            .disabled(filtering)
            .on_click(cx.listener(move |this, _, window, cx| {
                view_exp.update(cx, |v, cx| v.expand_all(cx));
                this.focus(window, cx);
            }));
        let collapse_all = board_tools::tool("outline-collapse-all", cx)
            .icon(AssetIcon::ListChevronsDownUp)
            .label(lang.t("outline.collapse_all"))
            .disabled(filtering)
            .on_click(cx.listener(move |this, _, window, cx| {
                view_col.update(cx, |v, cx| v.collapse_all(cx));
                this.focus(window, cx);
            }));

        board_tools::row()
            .when(self.collection().is_none(), |d| d.child(board_tools::pair(expand_all, collapse_all, &chrome(cx))))
            .child(columns_menu)
    }

    /// The cards' tools, set in the pane header before the view switch:
    /// the new card, then what sets how the cards lie, the arrangement with
    /// its own tools and the card width, beside the view switch they go with.
    fn cards_controls(&self, view: Entity<CardsView>, c: &crate::theme::Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let layout = self.cards_layout.clamped();
        let (min_w, max_w) = CARD_WIDTH;
        let frac = ((layout.width - min_w) / (max_w - min_w)).clamp(0.0, 1.0);
        let sb = self.slider_bounds.clone();
        let sb_click = self.slider_bounds.clone();
        let width_label = lang.t("cards.width");
        let width_value = format!("{}px", layout.width.round() as i32);
        let tip = format!("{width_label}: {width_value}");

        let slider_probe = canvas(
            move |bounds, _, _| {
                sb.set(bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let width_from_x = move |x: Pixels, bounds: Bounds<Pixels>| {
            let f = ((x - bounds.left()).as_f32() / bounds.size.width.as_f32().max(1.0)).clamp(0.0, 1.0);
            (min_w + f * (max_w - min_w)).round()
        };

        let filled = c.fg.opacity(0.6);
        let slider = div()
            .id("cards-width-slider")
            .role(Role::Slider)
            .aria_label(width_label)
            .aria_value(width_value)
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
            .relative()
            .w(px(84.0))
            .h(scale::CONTROL)
            .flex()
            .items_center()
            .cursor_pointer()
            .child(slider_probe)
            // In the header's ink, as its other tools are: the accent is for
            // what is chosen, and a width is a setting, not a choice. The
            // rest of the track is a film of that ink, firm enough to find
            // on either header, where a hairline's tone sank into it; the
            // knob stands a clear step past the filled part, in the text's
            // own light on the dark browns and as paper with an edge on the
            // light ones.
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.0))
                    .rounded_full()
                    .bg(c.fg.opacity(if c.dark { 0.24 } else { 0.3 }))
                    .child(div().h_full().rounded_full().bg(filled).w(relative(frac))),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(frac))
                    .ml(px(-6.0))
                    .size(px(12.0))
                    .rounded_full()
                    .bg(if c.dark { c.fg } else { c.raised })
                    .border_1()
                    .border_color(c.fg.opacity(if c.dark { 0.0 } else { 0.6 }))
                    .shadow_sm(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let bounds = sb_click.get();
                    if bounds.size.width.as_f32() > 0.0 {
                        let w = width_from_x(ev.position.x, bounds);
                        this.update_cards_layout(|l| l.width = w, cx);
                    }
                }),
            )
            .on_drag(DragCardWidth(cx.entity_id()), |d, _, _, cx| cx.new(|_| d.clone()))
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DragCardWidth>, _, cx| {
                if ev.drag(cx).0 != cx.entity_id() {
                    return;
                }
                let w = width_from_x(ev.event.position.x, ev.bounds);
                this.update_cards_layout(|l| l.width = w, cx);
            }));

        let weak = cx.entity().downgrade();
        let current_arr = self.cards_board.arrangement;
        let arr_labels: Vec<(CardArrangement, String)> =
            CardArrangement::ALL.into_iter().map(|a| (a, lang.t(a.key()))).collect();
        let aspect_heading = lang.t("cards.aspect");
        let spacing_heading = lang.t("cards.spacing");
        let spacing_labels: Vec<(CardSpacing, String)> =
            CardSpacing::ALL.into_iter().map(|s| (s, lang.t(s.key()))).collect();

        let arrangement_icon = match current_arr {
            CardArrangement::Grid => AssetIcon::Grid2x2,
            CardArrangement::Lanes => AssetIcon::Columns3,
            CardArrangement::Freeform => AssetIcon::LayoutFreeform,
        };
        let arrangement = lang.t(current_arr.key());
        let layout_name = lang.t_args(
            "cards.field_value",
            &[("field", &lang.t("cards.arrangement_short")), ("value", &arrangement)],
        );
        let options = widgets::tip(
            "cards-options",
            board_tools::tool("cards-options", cx)
                .icon(arrangement_icon)
                .accessibility_label(layout_name)
                .label(arrangement)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, window, cx| {
                    for (arr, label) in &arr_labels {
                        let arr = *arr;
                        let w = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(current_arr == arr)
                                .on_click(move |_, _, cx| {
                                    let _ = w.update(cx, |p, cx| p.set_cards_arrangement(arr, cx));
                                }),
                        );
                    }
                    let pane = weak.clone();
                    menu = menu.separator().submenu(lang.t("cards.fields"), window, cx, move |mut sub, _, cx| {
                        use ruqoku_core::outline::OutlineColumn;
                        let Some(view) = pane.upgrade() else { return sub };
                        let p = view.read(cx);
                        let m = p.project.read(cx).project().manifest();
                        let item = |field: CardField, label: String| {
                            PopupMenuItem::new(label)
                                .checked(p.card_face.shows(&field))
                                .on_click(widgets::act(&pane, move |_, _, cx| {
                                    cx.emit(PaneEvent::ToggleCardField(field.clone()));
                                }))
                        };
                        sub = sub
                            .item(item(CardField::Label, outline::column_title(&OutlineColumn::Label, m, lang)))
                            .item(item(CardField::Keywords, lang.t("field.keywords")))
                            .item(item(CardField::Status, outline::column_title(&OutlineColumn::Status, m, lang)))
                            .item(item(CardField::Count, lang.t("inspector.chars_own")));
                        if !m.custom_fields.is_empty() {
                            sub = sub.separator();
                            for field in &m.custom_fields {
                                sub = sub.item(item(CardField::Custom(field.id.clone()), field.name.clone()));
                            }
                        }
                        sub.scrollable(true)
                    });
                    menu = menu.separator().label(aspect_heading.clone());
                    for aspect in CardAspect::ALL {
                        let w = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(aspect.label())
                                .checked(layout.aspect == aspect)
                                .on_click(move |_, _, cx| {
                                    let _ = w.update(cx, |p, cx| p.update_cards_layout(|l| l.aspect = aspect, cx));
                                }),
                        );
                    }
                    menu = menu.separator().label(spacing_heading.clone());
                    for (spacing, label) in &spacing_labels {
                        let sp = *spacing;
                        let w = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(layout.spacing == sp)
                                .on_click(move |_, _, cx| {
                                    let _ = w.update(cx, |p, cx| p.update_cards_layout(|l| l.spacing = sp, cx));
                                }),
                        );
                    }
                    menu
                }),
            lang.t("cards.options"),
        );

        let new_card = view.read(cx).is_single_container().then(|| {
            let view = view.clone();
            board_tools::accent(board_tools::tool("cards-new", cx), cx)
                .icon(IconName::Plus)
                .label(lang.t("cards.new_card"))
                .on_click(move |_, window, cx| {
                    view.update(cx, |v, cx| v.new_card(window, cx));
                })
        });
        let mut tools = board_tools::row().children(new_card).child(options);
        let mut sizing = board_tools::row();

        match current_arr {
            CardArrangement::Grid => {}
            CardArrangement::Lanes => {
                let manifest = self.project.read(cx).project().manifest().clone();
                let sanitized = self.cards_board.lanes.sanitized(&manifest);
                let active_field_title = match &sanitized.field {
                    LaneField::Label => manifest.label_title.clone(),
                    LaneField::Status => manifest.status_title.clone(),
                    LaneField::Keywords => lang.t("field.keywords"),
                    LaneField::Custom { id } => manifest
                        .custom_field(id)
                        .map(|cf| cf.name.clone())
                        .unwrap_or_else(|| manifest.label_title.clone()),
                };
                let choice_fields: Vec<(String, String)> = manifest
                    .custom_fields
                    .iter()
                    .filter(|cf| matches!(cf.kind, CustomFieldKind::Choice(_)))
                    .map(|cf| (cf.id.clone(), cf.name.clone()))
                    .collect();
                let label_title = manifest.label_title.clone();
                let status_title = manifest.status_title.clone();
                let keywords_title = lang.t("field.keywords");
                let all_kw_ids: Vec<String> = manifest.keywords.iter().map(|k| k.id.clone()).collect();
                let active_field = sanitized.field.clone();
                let weak_field = cx.entity().downgrade();

                let field_name = lang.t_args(
                    "cards.field_value",
                    &[("field", &lang.t("cards.lane_field")), ("value", &active_field_title)],
                );
                let field_menu = widgets::tip(
                    "cards-lane-field",
                    board_tools::tool("cards-lane-field", cx)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .ui_body()
                                .child(div().text_color(c.muted).child(lang.t("cards.lane_field_short")))
                                .child(div().max_w(px(140.0)).truncate().child(active_field_title)),
                        )
                        .dropdown_caret(true)
                        .accessibility_label(field_name.clone())
                        .dropdown_menu(move |mut menu, _, _| {
                            let w1 = weak_field.clone();
                            let w2 = weak_field.clone();
                            let w3 = weak_field.clone();
                            let seed_kws = all_kw_ids.clone();
                            menu = menu
                                .item(
                                    PopupMenuItem::new(label_title.clone())
                                        .checked(active_field == LaneField::Label)
                                        .on_click(move |_, _, cx| {
                                            let _ = w1.update(cx, |p, cx| {
                                                p.update_cards_lanes(|l| l.field = LaneField::Label, cx);
                                            });
                                        }),
                                )
                                .item(
                                    PopupMenuItem::new(status_title.clone())
                                        .checked(active_field == LaneField::Status)
                                        .on_click(move |_, _, cx| {
                                            let _ = w2.update(cx, |p, cx| {
                                                p.update_cards_lanes(|l| l.field = LaneField::Status, cx);
                                            });
                                        }),
                                )
                                .item(
                                    PopupMenuItem::new(keywords_title.clone())
                                        .checked(active_field == LaneField::Keywords)
                                        .on_click(move |_, _, cx| {
                                            let seed = seed_kws.clone();
                                            let _ = w3.update(cx, |p, cx| {
                                                p.update_cards_lanes(
                                                    |l| {
                                                        l.field = LaneField::Keywords;
                                                        if l.keywords.is_empty() {
                                                            l.keywords = seed;
                                                        }
                                                    },
                                                    cx,
                                                );
                                            });
                                        }),
                                );
                            if !choice_fields.is_empty() {
                                menu = menu.separator();
                                for (cf_id, cf_name) in &choice_fields {
                                    let id = cf_id.clone();
                                    let w = weak_field.clone();
                                    let is_active =
                                        matches!(&active_field, LaneField::Custom { id: cur } if cur == cf_id);
                                    menu = menu.item(
                                        PopupMenuItem::new(cf_name.clone()).checked(is_active).on_click(
                                            move |_, _, cx| {
                                                let id = id.clone();
                                                let _ = w.update(cx, |p, cx| {
                                                    p.update_cards_lanes(|l| l.field = LaneField::Custom { id }, cx);
                                                });
                                            },
                                        ),
                                    );
                                }
                            }
                            menu
                        }),
                    field_name,
                );
                tools = tools.child(field_menu);

                if sanitized.field == LaneField::Keywords {
                    let kw_list: Vec<(String, String, bool)> = manifest
                        .keywords
                        .iter()
                        .map(|kw| (kw.id.clone(), kw.name.clone(), sanitized.keywords.contains(&kw.id)))
                        .collect();
                    let no_kw_label = lang.t("cards.no_keywords");
                    let weak_kw = cx.entity().downgrade();
                    let kw_menu = board_tools::tool("cards-lane-keywords", cx)
                        .label(lang.t("cards.lane_keywords"))
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            if kw_list.is_empty() {
                                menu = menu.item(PopupMenuItem::new(no_kw_label.clone()).disabled(true));
                            } else {
                                for (kw_id, kw_name, checked) in &kw_list {
                                    let id = kw_id.clone();
                                    let w = weak_kw.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(kw_name.clone()).checked(*checked).on_click(
                                            move |_, _, cx| {
                                                let id = id.clone();
                                                let _ = w.update(cx, |p, cx| {
                                                    p.update_cards_lanes(
                                                        |l| {
                                                            if let Some(pos) =
                                                                l.keywords.iter().position(|k| k == &id)
                                                            {
                                                                l.keywords.remove(pos);
                                                            } else {
                                                                l.keywords.push(id);
                                                            }
                                                        },
                                                        cx,
                                                    );
                                                });
                                            },
                                        ),
                                    );
                                }
                            }
                            menu
                        });
                    tools = tools.child(kw_menu);
                }
            }
            CardArrangement::Freeform => {
                let cards = view.read(cx);
                let can_tidy = !cards.cards().is_empty() && cards.filter_counts().is_none();
                let can_apply = cards.can_apply_order(cx);
                let v_tidy = view.clone();
                let v_apply = view.clone();
                let tidy = board_tools::tool("cards-tidy", cx)
                    .icon(AssetIcon::Grid2x2)
                    .label(lang.t("cards.tidy"))
                    .disabled(!can_tidy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        v_tidy.update(cx, |v, cx| v.tidy_freeform(cx));
                        this.focus(window, cx);
                    }));
                let apply = board_tools::tool("cards-apply-order", cx)
                    .label(lang.t("cards.apply_order"))
                    .disabled(!can_apply)
                    .on_click(move |_, window, cx| {
                        v_apply.update(cx, |v, cx| v.open_apply_order_preview(window, cx));
                    });
                let zoom = board_tools::zoom(view.clone(), c, cx);
                let fit = board_tools::icon("cards-zoom-fit", cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        view.update(cx, |v, cx| v.fit_freeform(cx));
                        this.focus(window, cx);
                    }))
                    .icon_tip(AssetIcon::Maximize, lang.t("cards.zoom_fit"));
                tools = tools.child(board_tools::pair(tidy, apply, c).mr_3());
                sizing = sizing.child(zoom).child(fit);
            }
        }

        // Leave room for the knob to overhang either end of its track.
        let slider = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .pr_1p5()
            .child(div().ui_body().text_color(c.fg).child(lang.t("cards.width_short")))
            .child(slider);
        tools.child(sizing.child(board_tools::rule(c)).child(slider))
    }
}

const PATH_GAP: Pixels = px(12.0);
const PATH_ICON: Pixels = px(16.0);

/// At 125% the gap is 15 device pixels. Split it 7 before, 8 after,
/// as for a centred button, rather than rounding both halves down.
fn path_insets(width: Pixels, scale: f32) -> (Pixels, Pixels) {
    let device = (width * scale).round();
    let left = (device * 0.5).floor();
    (left / scale, (device - left) / scale)
}

struct PathLabel {
    text: SharedString,
    family: &'static str,
    left: Pixels,
    width: Pixels,
}

impl PathLabel {
    fn element(self) -> Div {
        // Opening brackets can have more white than the whole inset. Move
        // the text inside the button, never the hit area over its neighbour.
        div()
            .font_family(self.family)
            .w(self.width)
            .min_w_0()
            .overflow_hidden()
            .child(div().ml(self.left).whitespace_nowrap().child(self.text))
    }
}

/// Fit the text before laying out its button. Letting flex shrink the
/// button leaves up to a whole character of air after the ellipsis.
fn path_label(text: SharedString, size: Pixels, room: Pixels, window: &Window, cx: &mut App) -> PathLabel {
    let mut style = window.text_style();
    let family = ruqoku_editor::Typeface::Gothic.family(cx);
    style.font_family = family.into();
    let system = window.text_system();
    let scale = window.scale_factor();
    let (before, after) = path_insets(PATH_GAP, scale);
    let mut measure = |text: SharedString| {
        let advance = system.layout_line(text.clone(), size, &[style.to_run(text.len())], None).width;
        // A kana like あ has more white inside its em than a kanji like 第.
        // Count whole blank columns at the edges, never between characters.
        let mut bearings = |ch| crate::app::interface_bearings(ch, cx).unwrap_or_default();
        let start = text.chars().next().map_or(0.0, |ch| bearings(ch).0);
        let end = text.chars().next_back().map_or(0.0, |ch| bearings(ch).1);
        let left = before - (size * start * scale).floor() / scale;
        let width = left + ((advance - size * end) * scale).ceil() / scale + after;
        PathLabel { text, family, left, width }
    };
    let label = measure(text);
    if label.width <= room {
        return label;
    }
    let mut wrapper = system.line_wrapper(style.font(), size);
    let runs = [style.to_run(label.text.len())];
    let available = (room - label.left - after).max(px(0.0));
    let (short, _) = wrapper.truncate_line(label.text, available, "…", &runs, gpui_kit::TruncateFrom::End);
    measure(short)
}

fn path_icon_width(name: AssetIcon, scale: f32) -> Pixels {
    // The lock is a small button; the other icons are medium.
    let size = if name == AssetIcon::Lock { px(14.0) } else { PATH_ICON };
    let (left, right) = path_icon_blanks(name, size, scale);
    size + PATH_GAP - left - right
}

fn path_icon_blanks(name: AssetIcon, size: Pixels, scale: f32) -> (Pixels, Pixels) {
    use AssetIcon::*;
    // From the edge of the SVG's 24-unit viewBox to the outside of its
    // stroke. Only whole empty device pixels count towards the gap.
    let (left, right) = match name {
        ChevronRight => (8., 8.),
        GripVertical => (7., 7.),
        Lightbulb => (5., 5.),
        ArrowLeft | ArrowRight | Bookmark | User => (4., 4.),
        FileText | Settings2 | MapPin | Flag => (3., 3.),
        Notebook => (1., 3.),
        Key => (1., 2.),
        Folder | Globe | BookOpen | Feather | Users | MessageCircle | Drama | Heart | Crown | Castle | Compass
        | Waypoints | Clock | Puzzle | Star | CircleCheck => (1., 1.),
        _ => (2., 2.),
    };
    let blank = |inset: f32| (size * scale * inset / 24.0).floor() / scale;
    (blank(left), blank(right))
}

/// The line under the active pane's header, in the accent: thick
/// enough to find at a glance beside its neighbours. It lies over the
/// header's hairline and the top of the view below, taking no room, so the
/// header is a band of the sidebars' height ([`widgets::BAND`]), its text
/// level with their tabs and its controls as far from its top as from the
/// line. A chosen sidebar tab is underlined on the same edge.
const MARK: f32 = 3.0;

pub(crate) fn is_container(p: &Project, id: &ItemId) -> bool {
    p.item(id).is_some_and(|it| it.kind != ItemKind::Text || !p.children(id).is_empty())
}

/// What a collection is called, or `None` for a user collection that is gone.
pub(crate) fn collection_name(col: &CollectionRef, p: &Project, lang: i18n::Lang) -> Option<String> {
    match col {
        CollectionRef::RecentlyEdited => Some(lang.t("collection.recently_edited")),
        CollectionRef::SearchResults => Some(lang.t("collection.search_results")),
        CollectionRef::User(id) => p.collection(id).map(|c| c.name.clone()),
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = chrome(cx).accent;
        let marked = self.marked;
        // Focus travels in the header, never by moving text under the caret.
        self.render_pane(window, cx).when(self.can_close && self.look.is_none(), |d| {
            let spring = motion::selection(if marked { 1.0 } else { 0.0 });
            d.child(
                div().absolute().top(px(widgets::BAND - 1.0)).h(px(MARK)).bg(accent)
                    .with_spring("active-pane", spring, |line, t| {
                        let inset = relative(0.5 * (1.0 - t));
                        line.left(inset).right(inset).opacity(t)
                    }),
            )
        })
    }
}

impl Pane {
    fn render_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // A continuous editor stays the same view as its caret crosses
        // documents. An asynchronously loaded editor enters when ready.
        let view = match &self.content {
            PaneContent::Empty => None,
            PaneContent::Editor { editor, .. } | PaneContent::Continuous { editor, .. } => {
                editor.as_ref().map(Entity::entity_id)
            }
            PaneContent::Cards { view, .. } => Some(view.entity_id()),
            PaneContent::Outline { view, .. } => Some(view.entity_id()),
            PaneContent::Compare { view, .. } => Some(view.entity_id()),
            PaneContent::Viewer { view: Viewer::Image(view), .. } => Some(view.entity_id()),
            PaneContent::Viewer { view: Viewer::Page(view), .. } => Some(view.entity_id()),
            PaneContent::Viewer { view: Viewer::Pdf(view), .. } => Some(view.entity_id()),
        };
        let remaining = motion::change("pane-view", view, motion::PAGE, window, cx);
        let body = || motion::rise(div().flex_1().min_h_0(), remaining);
        let lang = cx.lang();
        let c = chrome(cx);
        let accent = c.accent;
        let root = div()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.focus.contains_focused(window, cx) {
                        this.focus(window, cx);
                    }
                }),
            )
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .relative()
            .when(remaining > 0.0, |d| d.overflow_hidden())
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| {
                if this.find_open() {
                    this.close_find(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &LookUpName, _, cx| {
                if let Some(at) = this.meant_at_caret(cx) {
                    this.name_card.update(cx, |card, cx| card.show_at_caret(at, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &OpenNamePage, _, cx| {
                if let Some(at) = this.meant_at_caret(cx) {
                    Self::open_meant(&at, cx);
                }
            }))
            .when(!self.detached, |d| {
                d.on_drop(cx.listener(|this, d: &ExternalPaths, window, cx| {
                    this.focus(window, cx);
                    cx.emit(PaneEvent::DroppedFiles(d.paths().to_vec()));
                }))
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_2().border_color(accent))
            });
        if self.look.is_some() {
            // The text alone, with the find bar floating over it.
            let Some(editor) = self.editor().cloned() else { return root };
            let find = self.render_find(cx).map(|bar| {
                div().absolute().top(px(16.0)).left_0().right_0().flex().justify_center().child(
                    div()
                        .debug_selector(|| "focus-find".into())
                        .occlude()
                        .w(px(640.0))
                        .max_w(relative(0.9))
                        .rounded_md()
                        .border_1()
                        .border_color(c.border)
                        .shadow_lg()
                        .overflow_hidden()
                        .child(bar),
                )
            });
            let card = self.name_card.read(cx).is_shown().then(|| self.name_card.clone());
            return root.child(body().child(editor)).children(find).children(card);
        }
        let menu = self.pane_menu(cx);
        // Beside the active pane, the others' headers sit back.
        let behind = self.can_close && !self.marked;
        // A band as the sidebar's and the inspector's are, so its hairline
        // and its text run level with theirs.
        let header = div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            // The whole of an inactive pane's header sits back, its
            // controls with its title, and comes forward under the pointer.
            // A step back, not so far that it reads as disabled.
            .when(behind, |d| d.opacity(0.9).hover(|d| d.opacity(1.0)));
        let bounds = self.bounds.clone();
        let view = cx.entity_id();
        let planning = self.is_cards() || self.is_outline();
        let root = root.overflow_hidden().child(
            canvas(
                move |b, window, _| {
                    // In a narrow window the inspector overlays the pane.
                    // Keep the board tools and filter inside its visible part.
                    let b = if planning { b.intersect(&window.content_mask().bounds) } else { b };
                    let previous = bounds.replace(b);
                    let widths = [MODE_WIDTH, NAV_WIDTH, VIEW_NAME_WIDTH, INLINE_TOOLS_WIDTH];
                    if (planning && previous.size.width != b.size.width)
                        || widths.iter().any(|&w| (previous.size.width < px(w)) != (b.size.width < px(w)))
                    {
                        window.on_next_frame(move |_, cx| cx.notify(view));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        let narrow = self.bounds().size.width < px(MODE_WIDTH);
        let (edge, band_bg) = (c.border, if behind { c.sidebar } else { c.bg });
        let band = move |header: Div| {
            div()
                .relative()
                .h(px(widgets::BAND))
                .flex_none()
                .px_1()
                .when(planning, |d| d.pr_1p5())
                .border_b_1()
                .border_color(edge)
                .bg(band_bg)
                .child(header)
        };

        // In a narrow tile keep the view tools available below the title
        // instead of letting them push the grip and menu out of reach.
        let tool_row = |tools: AnyElement| {
            div()
                .id("pane-tools")
                .flex_none()
                .min_h(px(widgets::BAND))
                .flex()
                .items_center()
                .overflow_x_scroll()
                .bg(band_bg)
                .border_b_1()
                .border_color(edge)
                .child(tools)
        };
        let board = match &self.content {
            PaneContent::Cards { view, .. } => {
                Some((self.cards_controls(view.clone(), &c, cx), view.clone().into_any_element()))
            }
            PaneContent::Outline { view, .. } => {
                Some((self.outline_controls(view.clone(), cx), view.clone().into_any_element()))
            }
            _ => None,
        };
        if let Some((controls, view)) = board {
            // Reserve room for the subject and filter even with the lane
            // pickers or the Freeform order and zoom controls on screen.
            let mut inline_width = INLINE_TOOLS_WIDTH;
            if self.is_cards() {
                inline_width += match self.cards_board.arrangement {
                    CardArrangement::Grid => 0.0,
                    CardArrangement::Lanes => 210.0,
                    CardArrangement::Freeform => 400.0,
                };
            }
            let (inline, below) = if self.bounds().size.width < px(inline_width) {
                // Wrap between groups, never through the zoom controls or a pair of commands.
                let inset = (px(widgets::BAND - 1.0) - scale::CONTROL) / 2.0;
                let tools = controls.w_full().flex_wrap().px_1p5().py(inset);
                (None, Some(tool_row(tools.into_any_element())))
            } else {
                (Some(controls), None)
            };
            let header = header.child(self.render_title(false, false, window, cx)).child(
                board_tools::row()
                    .when_some(inline, |d, tools| d.child(tools).child(board_tools::rule(&c)))
                    .child(self.board_filter_button(cx))
                    .child(self.view_switch(cx))
                    .child(menu),
            );
            let visible = self.bounds().size.width;
            return root.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .when(visible > px(0.0), |d| d.max_w(visible))
                    .child(band(header))
                    .children(below)
                    .children(self.render_board_filter(cx))
                    .child(body().child(view)),
            );
        }

        if let PaneContent::Compare { view, .. } = &self.content {
            let view = view.clone();
            let mode = view.read(cx).keyboard_editor(cx).map(|e| e.read(cx).mode());
            let title = self.render_title(false, false, window, cx);
            let view_switch = self.view_switch(cx);
            let mode_button = mode.map(|m| self.mode_button(m, cx));
            let c = chrome(cx);
            let header = header.child(title).child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(mode_button.filter(|_| !narrow), |d, b| d.child(b).child(widgets::group_rule(&c).mx_2()))
                    .child(view_switch)
                    .child(menu),
            );
            return root.child(band(header)).child(body().child(view));
        }

        if let PaneContent::Viewer { view, .. } = &self.content {
            let view = view.clone();
            let title = self.render_title(false, false, window, cx);
            let controls = match &view {
                Viewer::Image(v) => v.update(cx, |v, cx| v.header_controls(!behind, cx)),
                Viewer::Pdf(v) => v.update(cx, |v, cx| v.header_controls(window, cx)),
                Viewer::Page(_) => None,
            };
            let below_title =
                narrow || (matches!(view, Viewer::Pdf(_)) && self.bounds().size.width < px(VIEW_NAME_WIDTH));
            let (inline, below) = if below_title { (None, controls.map(tool_row)) } else { (controls, None) };
            let header = header
                .child(title)
                .child(div().flex_none().flex().items_center().gap_2().children(inline).child(menu));
            return root.child(band(header)).children(below).child(body().child(view.into_any_element()));
        }

        let Some(editor) = self.editor().cloned() else {
            let p = self.project.read(cx).project();
            let blank = !self.detached
                && self.pending.is_empty()
                && !self.is_continuous()
                && p.children(&p.manifest().manuscript).is_empty();
            let message = if !self.pending.is_empty() {
                lang.t("pane.loading")
            } else if self.is_continuous() {
                if self.collection().is_some() {
                    lang.t("collection.empty_pane")
                } else {
                    lang.t("pane.no_text")
                }
            } else {
                lang.t("pane.no_document")
            };
            let title = self.render_title(false, false, window, cx);
            let view_switch = self.view_kind().is_some().then(|| self.view_switch(cx));
            return root
                .child(band(
                    header
                        .child(title)
                        .child(div().flex_none().flex().items_center().gap_2().children(view_switch).child(menu)),
                ))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(c.surround)
                        .text_color(c.muted)
                        .ui_body()
                        .when(!blank, |d| d.child(message))
                        .when(blank, |d| d.child(
                            widgets::button("first-document").outline().icon(IconName::Plus)
                                .label(lang.t("cmd.new_document"))
                                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::NewDocument), cx)),
                        )),
                );
        };
        let (mode, read_only, locked) = {
            let e = editor.read(cx);
            let b = e.caret_source().read(cx).buffer();
            (e.mode(), b.is_read_only(), b.is_locked())
        };
        let find = self.render_find(cx);
        let view_switch = self.view_switch(cx);
        let title = self.render_title(read_only, locked, window, cx);
        // The writing direction leads the view switch, so the switch keeps
        // its place by the menu in views that have no direction. A rule
        // parts the two, which are alike in shape but not in kind.
        let in_workspace = !self.detached;
        let header = header.child(title).child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .when(!narrow, |d| d.child(self.mode_button(mode, cx)))
                .when(!self.is_continuous(), |d| {
                    d.child(
                        widgets::bar_icon("mode-lock")
                            .selected(editor.read(cx).mode_locked())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus(window, cx);
                                this.toggle_mode_lock(cx);
                            }))
                            .icon_key_tip(AssetIcon::Lock, lang.t("cmd.toggle_mode_lock"), "ruqoku::ToggleModeLock", cx),
                    )
                })
                .when(!narrow, |d| d.child(widgets::group_rule(&chrome(cx)).mx_2()))
                .when(in_workspace && self.item().is_some_and(|id| self.project.read(cx).project().in_manuscript(id)), |d| {
                    d.child(
                        widgets::bar_icon("print-preview")
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::PrintPreview), cx))
                            .icon_key_tip(IconName::BookOpen, lang.t("cmd.print_preview"), "ruqoku::PrintPreview", cx),
                    )
                })
                .child(view_switch)
                .child(menu),
        );
        let editor_for_menu = editor.clone();
        let editor_wrap = body()
            .id("pane-editor-body")
            .debug_selector(|| "pane-editor-body".into())
            .child(editor)
            .context_menu(move |menu, _, cx| {
                use ruqoku_editor::actions as ed;
                let lang = cx.lang();
                let focus = editor_for_menu.read(cx).focus_handle(cx);
                let has_sel = !editor_for_menu.read(cx).selection().is_empty();
                let menu = menu.action_context(focus.clone());
                menu.item(
                    widgets::menu_item(lang.t("cmd.add_comment"), "rq_editor::AddComment", cx)
                        .on_click(run_in_editor(&focus, ed::AddComment)),
                )
                .when(in_workspace, |menu| {
                    menu.item(
                        widgets::menu_item(lang.t("cmd.add_link"), "ruqoku::AddLink", cx)
                            .on_click(run_in_editor(&focus, crate::actions::AddLink)),
                    )
                    .item(
                        widgets::menu_item(lang.t("cmd.insert_illustration"), "ruqoku::InsertIllustration", cx)
                            .on_click(run_in_editor(&focus, crate::actions::InsertIllustration)),
                    )
                    .item(
                        widgets::menu_item(lang.t("cmd.open_comments"), "ruqoku::OpenComments", cx)
                            .on_click(run_in_editor(&focus, crate::actions::OpenComments)),
                    )
                })
                .separator()
                .item(widgets::menu_item(lang.t("cmd.ruby"), "rq_editor::Ruby", cx).on_click(run_in_editor(&focus, ed::Ruby)))
                .item(
                    widgets::menu_item(lang.t("cmd.emphasis"), "rq_editor::Emphasis", cx)
                        .on_click(run_in_editor(&focus, ed::Emphasis)),
                )
                .when(in_workspace, |menu| {
                    menu.item(
                        widgets::menu_item(lang.t("cmd.add_name_page"), "ruqoku::AddNamePage", cx)
                            .disabled(!has_sel)
                            .on_click(run_in_editor(&focus, crate::actions::AddNamePage)),
                    )
                })
                .separator()
                .item(
                    widgets::menu_item(lang.t("cmd.cut"), "rq_editor::Cut", cx)
                        .disabled(!has_sel)
                        .on_click(run_in_editor(&focus, ed::Cut)),
                )
                .item(
                    widgets::menu_item(lang.t("cmd.copy"), "rq_editor::Copy", cx)
                        .disabled(!has_sel)
                        .on_click(run_in_editor(&focus, ed::Copy)),
                )
                .item(widgets::menu_item(lang.t("cmd.paste"), "rq_editor::Paste", cx).on_click(run_in_editor(&focus, ed::Paste)))
            });
        let card = self.name_card.read(cx).is_shown().then(|| self.name_card.clone());
        root.child(band(header)).children(find).child(editor_wrap).children(card)
    }
}

/// A context menu click that runs `action` as if pressed in the editor. The
/// open menu holds the focus and stands beside the editor, not inside it, so
/// an action sent from there would never reach the editor's handlers.
fn run_in_editor<A: gpui_kit::Action + Clone>(
    focus: &FocusHandle,
    action: A,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let focus = focus.clone();
    move |_, window, cx| {
        focus.focus(window, cx);
        window.dispatch_action(Box::new(action.clone()), cx);
    }
}

fn retain_existing(e: &mut NavEntry, p: &Project) -> bool {
    match &mut e.subject {
        Subject::Collection(col) => {
            if e.item.as_ref().is_some_and(|id| p.item(id).is_none()) {
                e.item = None;
                e.caret = None;
            }
            match col {
                CollectionRef::User(id) => p.collection(id).is_some(),
                CollectionRef::RecentlyEdited | CollectionRef::SearchResults => true,
            }
        }
        Subject::Items(ids) => match e.view {
            ViewKind::Editor => {
                ids.retain(|id| p.item(id).is_some());
                e.item.as_ref().is_some_and(|id| p.item(id).is_some())
            }
            ViewKind::Continuous | ViewKind::Cards | ViewKind::Outline => {
                ids.retain(|id| p.item(id).is_some());
                if e.item.as_ref().is_some_and(|id| p.item(id).is_none()) {
                    e.item = None;
                    e.caret = None;
                }
                !ids.is_empty()
            }
        },
    }
}
