//! The Related tab: where a name page's names appear across the project,
//! or which name pages a document's text names; the links that leave a
//! document and those that arrive at it; and, for a root, the project's
//! foreshadowing.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, FocusHandle, KeyDownEvent, ListAlignment, ListOffset, ListState,
    ParentElement, Role, SharedString, Stateful, Styled, Task, Window, div, list, prelude::*, px,
};

use ruqoku_core::appearances::Cast;
use ruqoku_core::comments::{Comment, Kind, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::links::Reach;
use ruqoku_core::project::{ItemId, ItemKind, Project, display_title};
use ruqoku_core::search::Hit;
use ruqoku_editor::Translate;

use super::comments::quoted;
use super::{Inspector, InspectorEvent};
use crate::project::Planted;
use crate::scale::TypeScale;
use crate::search;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

pub(super) struct RelatedState {
    /// The documents whose places are listed under them.
    open: HashSet<ItemId>,
    /// Excerpts built on demand for expanded `(doc, page)` rows, each with
    /// the cast it was built from: a cast found again builds them again.
    excerpts: HashMap<(ItemId, ItemId), (Arc<Cast>, Vec<Hit>)>,
    loading: HashMap<(ItemId, ItemId), Task<()>>,
    /// Whether the project's foreshadowing is narrowed to what is open and
    /// has no payoff yet.
    unpaid: bool,
    /// Virtualised list state for the scrollable body of the Related tab.
    list_state: Option<ListState>,
    /// Lightweight row descriptors rendered on demand by [`list`].
    rows: Vec<RelatedRow>,
    /// The row the arrow keys are on, by what it lists, so that it stays
    /// on that row as rows come and go around it.
    current: Option<RowKey>,
    /// The list's one stop for the Tab key.
    focus: FocusHandle,
}

impl RelatedState {
    pub(super) fn new(focus: FocusHandle) -> RelatedState {
        RelatedState {
            open: HashSet::new(),
            excerpts: HashMap::new(),
            loading: HashMap::new(),
            unpaid: false,
            list_state: None,
            rows: Vec::new(),
            current: None,
            focus,
        }
    }
}

/// What a row of the list is: the same thing listed again is the same row.
#[derive(Clone, PartialEq)]
enum RowKey {
    Heading(SharedString),
    Section(&'static str),
    Doc(ItemId),
    Place(ItemId, usize),
    Page(ItemId),
    Link(String),
    Note(String),
    Empty,
}

enum RelatedRow {
    Heading {
        id: SharedString,
        label: String,
    },
    LinkSection {
        id: &'static str,
        label: String,
        count: usize,
    },
    AppearanceDoc {
        idx: usize,
        doc: ItemId,
        page: ItemId,
        name: String,
        count: usize,
        open: bool,
        cast: Arc<Cast>,
    },
    AppearancePlace {
        doc_idx: usize,
        place_idx: usize,
        doc: ItemId,
        hit: Hit,
    },
    CastPage {
        idx: usize,
        doc: ItemId,
        page: ItemId,
        name: String,
        count: usize,
        first: Option<Range<Pos>>,
    },
    Link {
        doc: ItemId,
        row: LinkRow,
    },
    Foreshadowing {
        idx: usize,
        doc: ItemId,
        title: String,
        note: Comment,
        payoffs: usize,
    },
    EmptyNote(String),
}

impl RelatedRow {
    fn key(&self) -> RowKey {
        match self {
            RelatedRow::Heading { id, .. } => RowKey::Heading(id.clone()),
            RelatedRow::LinkSection { id, .. } => RowKey::Section(*id),
            RelatedRow::AppearanceDoc { doc, .. } => RowKey::Doc(doc.clone()),
            RelatedRow::AppearancePlace { doc, place_idx, .. } => RowKey::Place(doc.clone(), *place_idx),
            RelatedRow::CastPage { page, .. } => RowKey::Page(page.clone()),
            RelatedRow::Link { row, .. } => RowKey::Link(row.id.clone()),
            RelatedRow::Foreshadowing { note, .. } => RowKey::Note(note.id.clone()),
            RelatedRow::EmptyNote(_) => RowKey::Empty,
        }
    }

    /// Whether `other` has the same key as this row, found without making
    /// either key: the list compares every row each time it is drawn.
    fn same(&self, other: &RelatedRow) -> bool {
        use RelatedRow::*;
        match (self, other) {
            (Heading { id: a, .. }, Heading { id: b, .. }) => a == b,
            (LinkSection { id: a, .. }, LinkSection { id: b, .. }) => a == b,
            (AppearanceDoc { doc: a, .. }, AppearanceDoc { doc: b, .. }) => a == b,
            (AppearancePlace { doc: a, place_idx: i, .. }, AppearancePlace { doc: b, place_idx: j, .. }) => {
                a == b && i == j
            }
            (CastPage { page: a, .. }, CastPage { page: b, .. }) => a == b,
            (Link { row: a, .. }, Link { row: b, .. }) => a.id == b.id,
            (Foreshadowing { note: a, .. }, Foreshadowing { note: b, .. }) => a.id == b.id,
            (EmptyNote(_), EmptyNote(_)) => true,
            _ => false,
        }
    }

    /// Whether the row does something when pressed, and so is a stop for
    /// the arrow keys.
    fn pressable(&self) -> bool {
        !matches!(self, RelatedRow::Heading { .. } | RelatedRow::LinkSection { .. } | RelatedRow::EmptyNote(_))
    }
}

/// The rows of `old` that `new` puts others in place of, and how many it
/// puts there: all but the rows the two begin and end with alike.
fn changed(old: &[RelatedRow], new: &[RelatedRow]) -> (Range<usize>, usize) {
    let head = old.iter().zip(new).take_while(|(a, b)| a.same(b)).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a.same(b)).count();
    (head..old.len() - tail, new.len() - head - tail)
}

/// Tells `state` that rows `gone` were replaced by `came` others, keeping
/// the view where it was. GPUI keeps the row at the top of the view when
/// rows are put in above it, even when the view is at the very start; a
/// view at the start stays there instead, so that rows found one after
/// another fill the list from its top. GPUI also moves a view whose top
/// row is replaced to the first row put in its place; when rows are put
/// in, the view stays on the row it showed at the top instead, or on the
/// last row put in.
fn splice_in_place(state: &ListState, gone: Range<usize>, came: usize) {
    let top = state.logical_scroll_top();
    state.splice(gone.clone(), came);
    if top == ListOffset::default() {
        if state.logical_scroll_top() != top {
            state.scroll_to(top);
        }
    } else if came > 0 && gone.contains(&top.item_ix) {
        let item_ix = top.item_ix.min(gone.start + came - 1);
        let offset_in_item = if item_ix == top.item_ix { top.offset_in_item } else { px(0.0) };
        state.scroll_to(ListOffset { item_ix, offset_in_item });
    }
}

/// Scrolls the list just far enough to show row `ix` whole. A row not
/// laid out yet is far from the view, and is brought in at the top.
fn reveal(state: &ListState, ix: usize) {
    let top = state.logical_scroll_top();
    let view = state.viewport_bounds();
    match state.bounds_for_item(ix) {
        _ if ix <= top.item_ix => state.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.0) }),
        Some(row) if row.bottom() > view.bottom() => state.scroll_by(row.bottom() - view.bottom()),
        Some(_) => {}
        None => state.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.0) }),
    }
}

/// The pressable row after row `from`, or before it.
fn step(rows: &[RelatedRow], from: usize, down: bool) -> Option<usize> {
    if down {
        (from + 1..rows.len()).find(|&j| rows[j].pressable())
    } else {
        (0..from).rev().find(|&j| rows[j].pressable())
    }
}

/// The pressable row about `page` rows after row `from`, or before it,
/// as near that as a pressable row lies; the next one past `from` when
/// none lies in that page.
fn page_from(rows: &[RelatedRow], from: usize, page: usize, down: bool) -> Option<usize> {
    let within = if down {
        let to = (from + page).min(rows.len().saturating_sub(1));
        (from + 1..=to).rev().find(|&j| rows[j].pressable())
    } else {
        (from.saturating_sub(page)..from).find(|&j| rows[j].pressable())
    };
    within.or_else(|| step(rows, from, down))
}

/// A row the arrow keys stop at, said as `label`. The current one is the
/// one a screen reader is told of, and is drawn chosen while `shown`.
fn option(id: String, label: String, current: bool, shown: bool, c: &Chrome) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .role(Role::ListBoxOption)
        .aria_label(label)
        .aria_selected(current)
        .when(current, |d| d.aria_active_descendant())
        .rounded(px(6.0))
        .when(shown, |d| d.bg(c.selected))
}

/// Whether `id` is a root the Related tab lists the project's
/// foreshadowing for: any but the Trash.
pub(super) fn lists_foreshadowing(p: &Project, id: &ItemId) -> bool {
    p.item(id).is_some_and(|it| it.kind == ItemKind::Root) && *id != p.manifest().trash
}

impl Inspector {
    pub(super) fn reset_related(&mut self) {
        self.related = RelatedState::new(self.related.focus.clone());
    }

    fn toggle_places(&mut self, doc: &ItemId, page: &ItemId, cast: Arc<Cast>, cx: &mut Context<Self>) {
        if self.related.open.remove(doc) {
            let key = (doc.clone(), page.clone());
            self.related.excerpts.remove(&key);
            self.related.loading.remove(&key);
        } else {
            self.related.open.insert(doc.clone());
            self.load_excerpts(doc, page, cast, cx);
        }
        cx.notify();
    }

    fn load_excerpts(&mut self, doc: &ItemId, page: &ItemId, cast: Arc<Cast>, cx: &mut Context<Self>) {
        let key = (doc.clone(), page.clone());
        if self.related.excerpts.get(&key).is_some_and(|(built, _)| Arc::ptr_eq(built, &cast)) {
            return;
        }
        let m = self.project.read(cx);
        if let Some(open) = m.open_doc(doc) {
            let hits = cast.excerpts(page, open.read(cx).doc());
            self.related.excerpts.insert(key.clone(), (cast, hits));
            self.related.loading.remove(&key);
            return;
        }
        if self.related.loading.contains_key(&key) {
            return;
        }
        let file = m.project().body_file(doc);
        let page = page.clone();
        let from = cast.clone();
        let read = cx.background_spawn(async move {
            file.read().ok().map(|b| from.excerpts(&page, &b.doc)).unwrap_or_default()
        });
        let task_key = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let hits = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                this.related.loading.remove(&task_key);
                if this.related.open.contains(&task_key.0) {
                    this.related.excerpts.insert(task_key, (cast, hits));
                    cx.notify();
                }
            });
        });
        self.related.loading.insert(key, task);
    }

    /// Does what a click on row `ix` does, and makes it the current row.
    fn press_related_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.related.rows.get(ix) else { return };
        let key = row.key();
        let (event, places) = match row {
            RelatedRow::AppearanceDoc { doc, page, cast, .. } => (None, Some((doc.clone(), page.clone(), cast.clone()))),
            RelatedRow::AppearancePlace { doc, hit, .. } => {
                (Some(InspectorEvent::OpenInOther { item: doc.clone(), range: search::text_range(hit) }), None)
            }
            RelatedRow::CastPage { page, .. } => (Some(InspectorEvent::OpenInOther { item: page.clone(), range: None }), None),
            RelatedRow::Link { row, .. } => (Some(InspectorEvent::Follow(row.follow.clone())), None),
            RelatedRow::Foreshadowing { doc, note, .. } => {
                (Some(InspectorEvent::Follow(Target::Note { doc: doc.clone(), note: note.id.clone() })), None)
            }
            RelatedRow::Heading { .. } | RelatedRow::LinkSection { .. } | RelatedRow::EmptyNote(_) => return,
        };
        self.related.current = Some(key);
        if let Some((doc, page, cast)) = places {
            self.toggle_places(&doc, &page, cast, cx);
        }
        if let Some(event) = event {
            cx.emit(event);
        }
        cx.notify();
    }

    /// The arrow keys, Home, End, Page Up and Page Down move the current
    /// row, and Enter and Space press it.
    fn related_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let key = ev.keystroke.key.as_str();
        let rows = &self.related.rows;
        let at = self.related.current.as_ref().and_then(|k| rows.iter().position(|r| r.key() == *k));
        if matches!(key, "enter" | "space") {
            if let Some(ix) = at {
                cx.stop_propagation();
                self.press_related_row(ix, cx);
            }
            return;
        }
        let Some(state) = self.related.list_state.clone() else { return };
        let first = rows.iter().position(RelatedRow::pressable);
        // As many rows as the view holds of the current one.
        let tall = at.and_then(|i| state.bounds_for_item(i)).map_or(px(28.0), |b| b.size.height).max(px(1.0));
        let page = ((state.viewport_bounds().size.height / tall).floor() as usize).max(1);
        let to = match (key, at) {
            ("home", _) | ("down" | "up" | "pagedown" | "pageup", None) => first,
            ("end", _) => rows.iter().rposition(RelatedRow::pressable),
            ("down", Some(i)) => step(rows, i, true),
            ("up", Some(i)) => step(rows, i, false),
            ("pagedown", Some(i)) => page_from(rows, i, page, true),
            ("pageup", Some(i)) => page_from(rows, i, page, false),
            _ => return,
        };
        cx.stop_propagation();
        let Some(to) = to else { return };
        self.related.current = Some(rows[to].key());
        reveal(&state, to);
        cx.notify();
    }

    pub(super) fn render_related(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        let Some(id) = self.one().cloned() else { return div().into_any_element() };
        let p = self.project.read(cx).project();
        let (top, rows) = if lists_foreshadowing(p, &id) {
            self.build_foreshadowing(&c, cx)
        } else {
            let (top, mut rows) = if p.is_name_page(&id) {
                self.build_appearances(&id, &c, cx)
            } else {
                self.build_cast(&id, &c, cx)
            };
            rows.extend(self.build_links(&id, cx));
            (top, rows)
        };
        let state = match &self.related.list_state {
            Some(state) => {
                let (gone, came) = changed(&self.related.rows, &rows);
                if !gone.is_empty() || came > 0 {
                    splice_in_place(state, gone, came);
                }
                state.clone()
            }
            None => {
                let state = ListState::new(rows.len(), ListAlignment::Top, px(200.0));
                self.related.list_state = Some(state.clone());
                state
            }
        };
        self.related.rows = rows;
        div()
            .id("inspector-related")
            .size_full()
            .px_3()
            .py_3()
            .flex()
            .flex_col()
            .gap_0p5()
            .children(top)
            .child(
                div()
                    .id("related-list")
                    .role(Role::ListBox)
                    .aria_label(cx.t("inspector.related"))
                    .track_focus(&self.related.focus)
                    .on_key_down(cx.listener(Self::related_key))
                    .flex_1()
                    .min_h_0()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(c.sidebar)
                    .focus_visible(|s| s.border_color(c.accent))
                    .child(
                        list(state, cx.processor(|this, ix: usize, window, cx| this.render_related_row(ix, window, cx)))
                            .size_full(),
                    ),
            )
            .into_any_element()
    }

    fn render_related_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.related.rows.get(ix) else { return div().into_any_element() };
        let c = chrome(cx);
        let lang = cx.lang();
        let current = self.related.current.as_ref().is_some_and(|k| *k == row.key());
        let shown = current && self.related.focus.is_focused(window);
        let el = match row {
            RelatedRow::Heading { id, label } => widgets::section_label(label.clone(), &c)
                .id(id.clone())
                .role(Role::Heading)
                .aria_label(label.clone())
                .pt_2()
                .pb_1()
                .into_any_element(),
            RelatedRow::LinkSection { id, label, count } => section(id, label.clone(), *count, &c),
            RelatedRow::AppearanceDoc { idx, doc, name, count, open, .. } => {
                let i = *idx;
                let open = *open;
                let count = *count;
                let name = name.clone();
                let said = format!("{name}　{}", times_text(count, lang));
                option(format!("related-doc-{doc}-row"), said, current, shown, &c)
                    .aria_expanded(open)
                    .child(
                        widgets::button(SharedString::from(format!("related-doc-{doc}")))
                            .debug_selector(move || format!("related-doc-{i}"))
                            .ghost()
                            .small()
                            .w_full()
                            .role(None::<Role>)
                            .tab_stop(false)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                                            .small()
                                            .text_color(c.muted),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().child(name))
                                    .child(widgets::count_badge(count, &c)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.press_related_row(ix, cx))),
                    )
                    .into_any_element()
            }
            RelatedRow::AppearancePlace { doc_idx, place_idx, doc, hit } => {
                let (i, k) = (*doc_idx, *place_idx);
                let (text, hl) = search::excerpt(hit);
                option(format!("related-place-{doc}-{k}-row"), text.clone(), current, shown, &c)
                    .child(
                        widgets::button(SharedString::from(format!("related-place-{doc}-{k}")))
                            .debug_selector(move || format!("related-place-{i}-{k}"))
                            .ghost()
                            .small()
                            .w_full()
                            .role(None::<Role>)
                            .tab_stop(false)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .pl(px(18.0))
                                    .ui_small()
                                    .truncate()
                                    .child(search::marked(text, hl, &c)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.press_related_row(ix, cx))),
                    )
                    .into_any_element()
            }
            RelatedRow::CastPage { idx, doc, page, name, count, first } => {
                let i = *idx;
                let count = *count;
                let name = name.clone();
                let at = doc.clone();
                let first = first.clone();
                let find = widgets::button(SharedString::from(format!("related-first-{page}")))
                    .debug_selector(move || format!("related-first-{i}"))
                    .ghost()
                    .small()
                    .tab_stop(current)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(range) = first.clone() {
                            cx.emit(InspectorEvent::Select { item: at.clone(), range });
                        }
                    }))
                    .icon_tip(gpui_kit::assets::IconName::LocateFixed, lang.t_args("related.first", &[("title", &name)]));
                let said = format!("{name}　{}", times_text(count, lang));
                let open = widgets::button(SharedString::from(format!("related-page-{page}")))
                    .debug_selector(move || format!("related-page-{i}"))
                    .ghost()
                    .small()
                    .flex_1()
                    .min_w_0()
                    .role(None::<Role>)
                    .tab_stop(false)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(IconName::FileText).small().text_color(c.accent_text))
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(widgets::count_badge(count, &c)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.press_related_row(ix, cx)));
                option(format!("related-page-{page}-row"), said, current, shown, &c)
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(open)
                    .child(find)
                    .into_any_element()
            }
            RelatedRow::Link { doc, row } => {
                let (doc, row) = (doc.clone(), row.clone());
                self.link_row(ix, row, &doc, (current, shown), &c, cx)
            }
            RelatedRow::Foreshadowing { idx, title, note, payoffs, .. } => {
                let i = *idx;
                let payoffs_n = *payoffs;
                let state = match note.kind {
                    Kind::Foreshadowing { paid_off: true } => lang.t("inspector.paid_off_badge"),
                    _ => lang.t("inspector.foreshadowing_open"),
                };
                let payoffs = lang.t_args("related.payoffs", &[("n", &i18n::format_int(payoffs_n))]);
                let phrase = quoted(&note.quote, lang);
                let said = [phrase.as_str(), note.body.as_str(), title.as_str(), state.as_str(), payoffs.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("　");
                let ink = if note.done() == Some(true) { c.muted } else { c.fg };
                let body = note.body.clone();
                let meta = format!("{title}　{state}");
                let button = widgets::button(SharedString::from(format!("planted-{}", note.id)))
                    .debug_selector(move || format!("planted-{i}"))
                    .ghost()
                    .small()
                    .h_auto()
                    .py_1()
                    .w_full()
                    .role(None::<Role>)
                    .tab_stop(false)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .child(div().w_full().truncate().text_color(ink).child(phrase))
                                    .when(!body.is_empty(), |d| {
                                        d.child(div().w_full().truncate().ui_small().child(body))
                                    })
                                    .child(div().w_full().truncate().ui_small().text_color(c.muted).child(meta)),
                            )
                            .child(widgets::count_badge(payoffs_n, &c)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.press_related_row(ix, cx)));
                option(format!("planted-{}-row", note.id), said, current, shown, &c).child(button).into_any_element()
            }
            RelatedRow::EmptyNote(msg) => div().ui_small().text_color(c.muted).py_1().child(msg.clone()).into_any_element(),
        };
        div().pb_0p5().child(el).into_any_element()
    }

    /// The documents whose text names `page`, the Manuscript's first, each
    /// opening to the places it names the page.
    fn build_appearances(
        &mut self,
        page: &ItemId,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<RelatedRow>) {
        let lang = cx.lang();
        let found = self.project.update(cx, |m, cx| m.appearances_of(page, cx));
        for (doc, cast) in found.iter() {
            if self.related.open.contains(doc) {
                self.load_excerpts(doc, page, cast.clone(), cx);
            }
        }
        let m = self.project.read(cx);
        let (p, finding) = (m.project(), m.finding_names());
        let title = |id: &ItemId| p.item(id).map(|it| display_title(it, lang)).unwrap_or_default();
        let times: usize = found.iter().map(|(_, cast)| cast.places(page).len()).sum();
        let summary = if !found.is_empty() {
            let documents = lang.t_args("related.documents", &[("n", &i18n::format_int(found.len()))]);
            let times = times_text(times, lang);
            Some(lang.t_args("related.appears", &[("documents", &documents), ("times", &times)]))
        } else {
            (!finding).then(|| lang.t_args("related.nowhere", &[("title", &title(page))]))
        };
        let top = vec![header(summary, finding, lang, c)];
        let mut rows = Vec::with_capacity(found.len() + 2);
        let manuscript = p.manifest().manuscript.clone();
        let mut section = None;
        for (i, (doc, cast)) in found.iter().enumerate() {
            let in_manuscript = p.in_manuscript(doc);
            if section != Some(in_manuscript) {
                section = Some(in_manuscript);
                let label = if in_manuscript { title(&manuscript) } else { lang.t("related.elsewhere") };
                rows.push(RelatedRow::Heading { id: SharedString::from(format!("related-in-{i}")), label });
            }
            let places = cast.places(page);
            let open = self.related.open.contains(doc);
            rows.push(RelatedRow::AppearanceDoc {
                idx: i,
                doc: doc.clone(),
                page: page.clone(),
                name: title(doc),
                count: places.len(),
                open,
                cast: cast.clone(),
            });
            if !open {
                continue;
            }
            let key = (doc.clone(), page.clone());
            if let Some((_, hits)) = self.related.excerpts.get(&key) {
                for (k, hit) in hits.iter().enumerate() {
                    rows.push(RelatedRow::AppearancePlace {
                        doc_idx: i,
                        place_idx: k,
                        doc: doc.clone(),
                        hit: hit.clone(),
                    });
                }
            }
        }
        (top, rows)
    }

    /// The name pages the text of `doc` names, in the order it first names
    /// each: each opens beside it, and finds its first place in `doc`.
    fn build_cast(
        &mut self,
        doc: &ItemId,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<RelatedRow>) {
        let lang = cx.lang();
        let cast = self.project.update(cx, |m, cx| m.cast_of(doc, cx));
        let m = self.project.read(cx);
        let (p, finding) = (m.project(), m.finding_names());
        let pages: Vec<_> =
            cast.iter().flat_map(|cast| cast.pages()).filter(|(page, _)| p.is_name_page(page)).collect();
        let summary = if !pages.is_empty() {
            Some(lang.t_args("related.names", &[("n", &i18n::format_int(pages.len()))]))
        } else {
            (!finding).then(|| lang.t("related.no_names"))
        };
        let top = vec![header(summary, finding, lang, c)];
        let mut rows = Vec::with_capacity(pages.len());
        for (i, (page, places)) in pages.into_iter().enumerate() {
            let name = p.item(page).map(|it| display_title(it, lang)).unwrap_or_default();
            rows.push(RelatedRow::CastPage {
                idx: i,
                doc: doc.clone(),
                page: page.clone(),
                name,
                count: places.len(),
                first: places.first().map(|pl| pl.text_range()),
            });
        }
        (top, rows)
    }
}

impl Inspector {
    /// The links that leave `doc`, each following its link beside, and
    /// those that arrive at it or at a note in it, each going to the
    /// phrase it stands at. A broken one says so and can be taken away.
    fn build_links(&mut self, doc: &ItemId, cx: &mut Context<Self>) -> Vec<RelatedRow> {
        let lang = cx.lang();
        let live = self.project.read(cx).open_doc(doc).map(|m| m.read(cx).comments().to_vec());
        let notes = match live {
            Some(notes) => Some(notes),
            None => self.project.update(cx, |m, cx| m.notes_of(doc, cx)).map(|n| n.to_vec()),
        };
        let leaving: Vec<Comment> = notes.iter().flatten().filter(|n| n.target().is_some()).cloned().collect();
        let arriving = self.project.update(cx, |m, cx| m.links_arriving(doc, cx));
        let mut rows = Vec::new();
        if !leaving.is_empty() {
            rows.push(RelatedRow::LinkSection {
                id: "related-leaving",
                label: lang.t("related.links_from"),
                count: leaving.len(),
            });
        }
        for (i, link) in leaving.iter().enumerate() {
            let Some(target) = link.target().cloned() else { continue };
            let (reach, note) = self.project.update(cx, |m, cx| m.end_of(&target, cx));
            let to = self.target_text(&target, reach, note.as_ref(), cx);
            let row = LinkRow {
                id: format!("related-from-{i}"),
                phrase: quoted(&link.quote, lang),
                to,
                broken: reach.is_broken(),
                follow: target,
                remove: (doc.clone(), link.id.clone()),
                find: Some(link.range()),
            };
            rows.push(RelatedRow::Link { doc: doc.clone(), row });
        }
        if !arriving.is_empty() {
            rows.push(RelatedRow::LinkSection {
                id: "related-arriving",
                label: lang.t("related.links_to"),
                count: arriving.len(),
            });
        }
        for (i, t) in arriving.iter().enumerate() {
            let Some(target) = t.link.target().cloned() else { continue };
            let (reach, note) = self.project.update(cx, |m, cx| m.end_of(&target, cx));
            let p = self.project.read(cx).project();
            let from = p.item(&t.doc).map(|it| display_title(it, lang)).unwrap_or_default();
            let to = match (&note, reach) {
                (Some(n), Reach::Whole) => format!("{from}　→ {}", quoted(&n.quote, lang)),
                (None, Reach::Whole) => from,
                _ => format!("{from}　{}", self.target_text(&target, reach, None, cx)),
            };
            let row = LinkRow {
                id: format!("related-to-{i}"),
                phrase: quoted(&t.link.quote, lang),
                to,
                broken: reach.is_broken(),
                follow: Target::Note { doc: t.doc.clone(), note: t.link.id.clone() },
                remove: (t.doc.clone(), t.link.id.clone()),
                find: None,
            };
            rows.push(RelatedRow::Link { doc: doc.clone(), row });
        }
        rows
    }

    /// What a link to `target` points at, or why it points nowhere.
    fn target_text(&self, target: &Target, reach: Reach, note: Option<&Comment>, cx: &App) -> String {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let title = p.item(target.doc()).map(|it| display_title(it, lang)).unwrap_or_default();
        match (reach, note) {
            (Reach::Trashed, _) => lang.t_args("link.trashed", &[("title", &title)]),
            (Reach::Gone, _) => lang.t("link.gone"),
            (Reach::Whole, Some(n)) => {
                let quote = quoted(&n.quote, lang);
                lang.t_args("link.to_note", &[("quote", &quote), ("title", &title)])
            }
            (Reach::Whole, None) => title,
        }
    }

    /// Row `ix`, a link, with `current` and `shown` as [`option`] takes them.
    /// Its button at the end is a stop for the Tab key while it is the
    /// current row.
    fn link_row(
        &mut self,
        ix: usize,
        row: LinkRow,
        doc: &ItemId,
        (current, shown): (bool, bool),
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        let LinkRow { id, phrase, to, broken, remove, find, .. } = row;
        let said = format!("{phrase}　{to}");
        let ink = if broken { c.warning } else { c.muted };
        let open = widgets::button(SharedString::from(id.clone()))
            .debug_selector({
                let id = id.clone();
                move || id.clone()
            })
            .ghost()
            .small()
            .h_auto()
            .py_1()
            .flex_1()
            .min_w_0()
            .role(None::<Role>)
            .tab_stop(false)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(div().w_full().truncate().child(phrase))
                    .child(div().w_full().truncate().ui_small().text_color(ink).child(to)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.press_related_row(ix, cx)));
        let row = option(format!("{id}-row"), said, current, shown, c);
        let side = if broken {
            let (from, note) = remove;
            widgets::button(SharedString::from(format!("{id}-remove")))
                .debug_selector(move || format!("{id}-remove"))
                .ghost()
                .small()
                .tab_stop(current)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.project.update(cx, |m, cx| m.remove_note(&from, &note, cx));
                    cx.notify();
                }))
                .icon_tip(gpui_kit::assets::IconName::Unlink, lang.t("related.remove_link"))
                .into_any_element()
        } else if let Some(range) = find {
            let at = doc.clone();
            widgets::button(SharedString::from(format!("{id}-find")))
                .debug_selector(move || format!("{id}-find"))
                .ghost()
                .small()
                .tab_stop(current)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(InspectorEvent::Select { item: at.clone(), range: range.clone() });
                }))
                .icon_tip(gpui_kit::assets::IconName::LocateFixed, lang.t("related.find_link"))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        row.flex().items_center().gap_0p5().child(open).child(side).into_any_element()
    }

    /// Every foreshadowing note in the project, under the root it is in,
    /// the Manuscript's first: what it says, whether it is paid off and how
    /// many links pay it off. Each goes to its phrase beside.
    fn build_foreshadowing(&mut self, c: &Chrome, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<RelatedRow>) {
        let lang = cx.lang();
        let planted = self.project.update(cx, |m, cx| m.foreshadowing(cx));
        let reading = self.project.read(cx).reading_notes();
        let unpaid = |f: &&Planted| f.note.done() == Some(false) && f.payoffs == 0;
        let waiting = planted.iter().filter(unpaid).count();
        let summary = (!planted.is_empty() || !reading).then(|| {
            let n = i18n::format_int(planted.len());
            let waiting = i18n::format_int(waiting);
            lang.t_args("related.foreshadowing", &[("n", &n), ("unpaid", &waiting)])
        });
        let mut top = vec![header(summary, reading, lang, c)];
        let only = self.related.unpaid;
        let pill = |which: bool, label: String, n: usize, cx: &mut Context<Self>| {
            widgets::button(SharedString::from(format!("related-unpaid-{which}")))
                .debug_selector(move || format!("related-unpaid-{which}"))
                .ghost()
                .small()
                .selected(only == which)
                .toggled(only == which)
                .label(format!("{label} ({})", i18n::format_int(n)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.related.unpaid = which;
                    cx.notify();
                }))
        };
        if !planted.is_empty() {
            top.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .pb_1()
                    .child(pill(false, lang.t("inspector.comments_all"), planted.len(), cx))
                    .child(pill(true, lang.t("related.unpaid"), waiting, cx))
                    .into_any_element(),
            );
        }
        let shown: Vec<&Planted> = planted.iter().filter(|f| !only || unpaid(f)).collect();
        let mut rows = Vec::with_capacity(shown.len() + 2);
        if only && shown.is_empty() && !planted.is_empty() {
            rows.push(RelatedRow::EmptyNote(lang.t("related.none_unpaid")));
            return (top, rows);
        }
        let p = self.project.read(cx).project();
        let mut section_root = None;
        for (i, f) in shown.iter().enumerate() {
            let root = p.root_of(&f.doc);
            if root != section_root {
                section_root = root.clone();
                let label = root.and_then(|r| p.item(&r)).map(|it| display_title(it, lang)).unwrap_or_default();
                rows.push(RelatedRow::Heading { id: SharedString::from(format!("planted-in-{i}")), label });
            }
            let title = p.item(&f.doc).map(|it| display_title(it, lang)).unwrap_or_default();
            rows.push(RelatedRow::Foreshadowing {
                idx: i,
                doc: f.doc.clone(),
                title,
                note: f.note.clone(),
                payoffs: f.payoffs,
            });
        }
        (top, rows)
    }
}

/// A row of the links leaving a document or arriving at it.
#[derive(Clone)]
struct LinkRow {
    id: String,
    phrase: String,
    /// Where it points, or comes from.
    to: String,
    broken: bool,
    /// Where pressing the row goes.
    follow: Target,
    /// The document and note to take away when the link is broken.
    remove: (ItemId, String),
    /// Where the link stands in the document shown, for a link that leaves it.
    find: Option<Range<Pos>>,
}

/// The heading of a list of links, with how many there are.
fn section(id: &'static str, label: String, n: usize, c: &Chrome) -> AnyElement {
    div()
        .id(id)
        .role(Role::Heading)
        .aria_label(format!("{label} {}", i18n::format_int(n)))
        .flex()
        .items_center()
        .gap_1p5()
        .pt_3()
        .pb_1()
        .child(widgets::section_label(label, c))
        .child(widgets::count_badge(n, c))
        .into_any_element()
}

/// "3 times", said of how often a name occurs.
fn times_text(n: usize, lang: Lang) -> String {
    lang.t_args("related.times", &[("n", &i18n::format_int(n))])
}

/// The line above a list: what it holds, and whether more is being looked for.
fn header(summary: Option<String>, finding: bool, lang: Lang, c: &Chrome) -> AnyElement {
    let finding = finding.then(|| lang.t("related.finding"));
    let text = summary.into_iter().chain(finding).collect::<Vec<_>>().join("　");
    widgets::readout("related-summary", text, false).ui_small().text_color(c.muted).pb_1().into_any_element()
}
