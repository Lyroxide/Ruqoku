
//! What an item is related to: where a name is written, whose names a
//! document has, the links that leave and reach it, and the foreshadowing of
//! the whole project.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, FocusHandle, KeyDownEvent, ListAlignment, ListOffset,
    ListState, ParentElement, Role, SharedString, Stateful, Styled, Task, Window, div, list, prelude::*, px,
};

use ruqoku_core::appearances::Cast;
use ruqoku_core::comments::{Comment, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::links::Reach;
use ruqoku_core::project::{ItemId, ItemKind, Project, display_title};
use ruqoku_core::search::Hit;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::comments::{number, quoted};
use super::{Inspector, InspectorEvent, ink_when_picked, picked};
use crate::project::Planted;
use crate::scale::TypeScale;
use crate::search;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

pub(super) struct RelatedState {
    open: HashSet<ItemId>,
    excerpts: HashMap<(ItemId, ItemId), (Arc<Cast>, Vec<Hit>)>,
    loading: HashMap<(ItemId, ItemId), Task<()>>,
    unpaid: bool,
    list_state: Option<ListState>,
    rows: Vec<RelatedRow>,
    current: Option<RowKey>,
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

    fn pressable(&self) -> bool {
        !matches!(self, RelatedRow::Heading { .. } | RelatedRow::LinkSection { .. } | RelatedRow::EmptyNote(_))
    }
}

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

fn step(rows: &[RelatedRow], from: usize, down: bool) -> Option<usize> {
    if down {
        (from + 1..rows.len()).find(|&j| rows[j].pressable())
    } else {
        (0..from).rev().find(|&j| rows[j].pressable())
    }
}

fn page_from(rows: &[RelatedRow], from: usize, page: usize, down: bool) -> Option<usize> {
    let within = if down {
        let to = (from + page).min(rows.len().saturating_sub(1));
        (from + 1..=to).rev().find(|&j| rows[j].pressable())
    } else {
        (from.saturating_sub(page)..from).find(|&j| rows[j].pressable())
    };
    within.or_else(|| step(rows, from, down))
}

/// A row of the list. `shown` is whether it has the ground of what is chosen.
fn option(id: String, label: String, current: bool, shown: bool, c: &Chrome) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .role(Role::ListBoxOption)
        .aria_label(label)
        .aria_selected(current)
        .when(current, |d| d.aria_active_descendant())
        .rounded(px(widgets::CONTROL_RADIUS))
        .border_1()
        .border_color(c.selected.opacity(0.0))
        .when(shown, |d| picked(d, c))
}

/// What is pressed of a row. The list has the keys, so it isn't stopped at.
fn row_button(id: String, selector: String) -> Button {
    widgets::tool(SharedString::from(id))
        .debug_selector(move || selector)
        .h(px(widgets::LIST_ROW - 2.0))
        .px(px(5.0))
        .flex_1()
        .min_w_0()
        .role(None::<Role>)
        .tab_stop(false)
}

/// A row of one line: its mark, its name, and how many times at its end.
fn line(mark: Icon, name: String, times: String, c: &Chrome) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(7.0))
        .child(mark.size(px(16.0)).flex_none())
        .child(div().flex_1().min_w_0().truncate().ui_body().text_color(c.fg).child(name))
        .child(div().flex_none().ui_small().text_color(c.muted).child(times))
}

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

    fn press_related_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.related.rows.get(ix) else { return };
        let key = row.key();
        let (event, places) = match row {
            RelatedRow::AppearanceDoc { doc, page, cast, .. } => {
                (None, Some((doc.clone(), page.clone(), cast.clone())))
            }
            RelatedRow::AppearancePlace { doc, hit, .. } => {
                (Some(InspectorEvent::OpenInOther { item: doc.clone(), range: search::text_range(hit) }), None)
            }
            RelatedRow::CastPage { page, .. } => {
                (Some(InspectorEvent::OpenInOther { item: page.clone(), range: None }), None)
            }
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
            .px(px(16.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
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
                    // The marks of the rows stand under the headings, and the
                    // ground of a row reaches past them.
                    .mx(px(-7.0))
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .border_1()
                    .border_color(c.sidebar.opacity(0.0))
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
        let on = if shown { ink_when_picked(&c) } else { c.clone() };
        let press = cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx| {
            this.press_related_row(ix, cx);
        });
        let el = match row {
            RelatedRow::Heading { id, label } => div()
                .id(id.clone())
                .role(Role::Heading)
                .aria_label(label.clone())
                .px(px(6.0))
                .pt(px(8.0))
                .pb(px(4.0))
                .ui_small()
                .text_color(c.muted)
                .child(label.clone())
                .into_any_element(),
            RelatedRow::LinkSection { id, label, count } => section(id, label.clone(), *count, &c),
            RelatedRow::AppearanceDoc { idx, doc, name, count, open, .. } => {
                let times = times_text(*count, lang);
                let said = format!("{name}　{times}");
                let mark = Icon::new(if *open { IconName::ChevronDown } else { IconName::ChevronRight });
                option(format!("related-doc-{doc}-row"), said, current, shown, &c)
                    .aria_expanded(*open)
                    .flex()
                    .child(
                        row_button(format!("related-doc-{doc}"), format!("related-doc-{idx}"))
                            .child(line(mark.text_color(on.muted), name.clone(), times, &on))
                            .on_click(press),
                    )
                    .into_any_element()
            }
            RelatedRow::AppearancePlace { doc_idx, place_idx, doc, hit } => {
                let (text, hl) = search::excerpt(hit);
                let words = div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(23.0))
                    .ui_small()
                    .text_color(on.fg)
                    .truncate()
                    .child(search::marked(text.clone(), hl, &c));
                option(format!("related-place-{doc}-{place_idx}-row"), text, current, shown, &c)
                    .flex()
                    .child(
                        row_button(
                            format!("related-place-{doc}-{place_idx}"),
                            format!("related-place-{doc_idx}-{place_idx}"),
                        )
                        .child(words)
                        .on_click(press),
                    )
                    .into_any_element()
            }
            RelatedRow::CastPage { idx, doc, page, name, count, first } => {
                let i = *idx;
                let (at, first) = (doc.clone(), first.clone());
                let find = widgets::mini_icon(SharedString::from(format!("related-first-{page}")))
                    .debug_selector(move || format!("related-first-{i}"))
                    .tab_stop(current)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(range) = first.clone() {
                            cx.emit(InspectorEvent::Select { item: at.clone(), range });
                        }
                    }))
                    .icon_tip(AssetIcon::LocateFixed, lang.t_args("related.first", &[("title", name)]));
                let times = times_text(*count, lang);
                let said = format!("{name}　{times}");
                let p = self.project.read(cx).project();
                let item = p.item(page);
                let mark = match item {
                    Some(item) => Icon::new(widgets::item_icon(p, item, false)),
                    None => Icon::new(IconName::FileText),
                };
                let tint = item.and_then(|item| widgets::item_icon_color(p, item, &c)).unwrap_or(on.muted);
                option(format!("related-page-{page}-row"), said, current, shown, &c)
                    .flex()
                    .items_center()
                    .child(
                        row_button(format!("related-page-{page}"), format!("related-page-{i}"))
                            .child(line(mark.text_color(tint), name.clone(), times, &on))
                            .on_click(press),
                    )
                    .child(find)
                    .into_any_element()
            }
            RelatedRow::Link { doc, row } => {
                let (doc, row) = (doc.clone(), row.clone());
                self.link_row(ix, row, &doc, (current, shown), &c, cx)
            }
            RelatedRow::Foreshadowing { idx, title, note, payoffs, .. } => {
                let i = *idx;
                let done = note.done() == Some(true);
                let state = lang.t(if done { "inspector.paid_off_badge" } else { "inspector.foreshadowing_open" });
                let payoffs = lang.t_args("related.payoffs", &[("n", &i18n::format_int(*payoffs))]);
                let phrase = quoted(&note.quote, lang);
                let said = [phrase.as_str(), note.body.as_str(), title.as_str(), state.as_str(), payoffs.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("　");
                let ink = if done { on.muted } else { on.fg };
                let fill = if done { c.faint } else { c.foreshadowing.line };
                let id = note.id.clone();
                let follow = widgets::mini_icon(SharedString::from(format!("planted-{id}-thread")))
                    .debug_selector(move || format!("planted-{i}-thread"))
                    .tab_stop(current)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Thread(id.clone()))))
                    .icon_tip(AssetIcon::Columns2, lang.t("inspector.follow_thread_tip"));
                let words = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(div().w_full().truncate().ui_small().text_color(on.muted).child(phrase))
                    .when(!note.body.is_empty(), |d| {
                        d.child(
                            div()
                                .w_full()
                                .truncate()
                                .face(Typeface::Pencil, cx)
                                .ui_list()
                                .line_height(px(26.0))
                                .text_color(ink)
                                .child(note.body.clone()),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .ui_small()
                            .text_color(on.muted)
                            .child(format!("{title}　{state}　{payoffs}")),
                    );
                option(format!("planted-{}-row", note.id), said, current, shown, &c)
                    .flex()
                    .items_start()
                    .child(
                        row_button(format!("planted-{}", note.id), format!("planted-{i}"))
                            .h_auto()
                            .py(px(4.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_start()
                                    .gap(px(8.0))
                                    .child(number(i, fill, &c))
                                    .child(words),
                            )
                            .on_click(press),
                    )
                    .child(div().flex_none().pt(px(4.0)).child(follow))
                    .into_any_element()
            }
            RelatedRow::EmptyNote(msg) => {
                div().px(px(6.0)).py(px(4.0)).ui_body().text_color(c.muted).child(msg.clone()).into_any_element()
            }
        };
        div().pb(px(1.0)).child(el).into_any_element()
    }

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

    fn link_row(
        &self,
        ix: usize,
        row: LinkRow,
        doc: &ItemId,
        (current, shown): (bool, bool),
        c: &Chrome,
        cx: &Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        let LinkRow { id, phrase, to, broken, remove, find, .. } = row;
        let on = if shown { ink_when_picked(c) } else { c.clone() };
        let said = format!("{phrase}　{to}");
        let mark = if find.is_some() { AssetIcon::ArrowUpRight } else { AssetIcon::ArrowDownLeft };
        let open = row_button(id.clone(), id.clone())
            .h_auto()
            .py(px(4.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(7.0))
                    .child(
                        div()
                            .h(px(22.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .child(Icon::new(mark).size(px(16.0)).text_color(on.accent_text)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_start()
                            .line_height(px(22.0))
                            .child(div().w_full().truncate().ui_body().text_color(on.fg).child(phrase))
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .ui_small()
                                    .text_color(if broken { on.warning } else { on.muted })
                                    .child(to),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.press_related_row(ix, cx)));
        let row = option(format!("{id}-row"), said, current, shown, c).flex().items_center().child(open);
        if broken {
            let (from, note) = remove;
            let unlink = widgets::mini_icon(SharedString::from(format!("{id}-remove")))
                .debug_selector(move || format!("{id}-remove"))
                .tab_stop(current)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.project.update(cx, |m, cx| m.remove_note(&from, &note, cx));
                    cx.notify();
                }))
                .icon_tip(AssetIcon::Unlink, lang.t("related.remove_link"));
            row.child(unlink).into_any_element()
        } else if let Some(range) = find {
            let at = doc.clone();
            let find = widgets::mini_icon(SharedString::from(format!("{id}-find")))
                .debug_selector(move || format!("{id}-find"))
                .tab_stop(current)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(InspectorEvent::Select { item: at.clone(), range: range.clone() });
                }))
                .icon_tip(AssetIcon::LocateFixed, lang.t("related.find_link"));
            row.child(find).into_any_element()
        } else {
            row.into_any_element()
        }
    }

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
        let part = |which: bool, name: String, n: usize, cx: &mut Context<Self>| {
            let n = i18n::format_int(n);
            let button = widgets::button(SharedString::from(format!("related-unpaid-{which}")))
                .debug_selector(move || format!("related-unpaid-{which}"))
                .px(px(10.0))
                .toggled(only == which)
                .accessibility_label(format!("{name} ({n})"))
                .child(div().ui_small().child(format!("{name} {n}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.related.unpaid = which;
                    cx.notify();
                }));
            widgets::segment(button, only == which, cx).h(px(24.0))
        };
        if !planted.is_empty() {
            let track = widgets::segment_track(c)
                .child(part(false, lang.t("inspector.comments_all"), planted.len(), cx))
                .child(part(true, lang.t("related.unpaid"), waiting, cx));
            top.push(div().flex_none().flex().pt(px(2.0)).pb(px(8.0)).child(track).into_any_element());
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

#[derive(Clone)]
struct LinkRow {
    id: String,
    phrase: String,
    to: String,
    broken: bool,
    follow: Target,
    remove: (ItemId, String),
    find: Option<Range<Pos>>,
}

fn section(id: &'static str, label: String, n: usize, c: &Chrome) -> AnyElement {
    let count = i18n::format_int(n);
    div()
        .id(id)
        .role(Role::Heading)
        .aria_label(format!("{label} {count}"))
        .mx(px(6.0))
        .mt(px(12.0))
        .pt(px(12.0))
        .pb(px(6.0))
        .border_t_1()
        .border_color(c.border)
        .flex()
        .items_baseline()
        .gap(px(8.0))
        .line_height(px(24.0))
        .child(widgets::section_label(label, c))
        .child(div().ui_small().text_color(c.muted).child(count))
        .into_any_element()
}

fn times_text(n: usize, lang: Lang) -> String {
    lang.t_args("related.times", &[("n", &i18n::format_int(n))])
}

/// What the list comes to, over it as its heading.
fn header(summary: Option<String>, finding: bool, lang: Lang, c: &Chrome) -> AnyElement {
    let ink = if summary.is_some() { c.fg } else { c.muted };
    let finding = finding.then(|| lang.t("related.finding"));
    let text = summary.into_iter().chain(finding).collect::<Vec<_>>().join("　");
    widgets::readout("related-summary", text, false)
        .flex_none()
        .pt(px(12.0))
        .pb(px(6.0))
        .ui_list()
        .line_height(px(24.0))
        .text_color(ink)
        .into_any_element()
}
