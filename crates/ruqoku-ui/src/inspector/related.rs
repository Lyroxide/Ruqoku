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
    AnyElement, App, AppContext, Context, ListAlignment, ListState, ParentElement, Role, SharedString, Styled, Task,
    div, list, prelude::*, px,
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

#[derive(Default)]
pub(super) struct RelatedState {
    /// The documents whose places are listed under them.
    open: HashSet<ItemId>,
    /// Excerpts built on demand for expanded `(doc, page)` rows, keyed by the
    /// `Cast` pointer they were built for so edits refresh them.
    excerpts: HashMap<(ItemId, ItemId), (usize, Vec<Hit>)>,
    loading: HashMap<(ItemId, ItemId), Task<()>>,
    /// Whether the project's foreshadowing is narrowed to what is open and
    /// has no payoff yet.
    unpaid: bool,
    /// Virtualised list state for the scrollable body of the Related tab.
    list_state: Option<ListState>,
    list_count: usize,
    /// Lightweight row descriptors rendered on demand by [`list`].
    rows: Vec<RelatedRow>,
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

/// Whether `id` is a root the Related tab lists the project's
/// foreshadowing for: any but the Trash.
pub(super) fn lists_foreshadowing(p: &Project, id: &ItemId) -> bool {
    p.item(id).is_some_and(|it| it.kind == ItemKind::Root) && *id != p.manifest().trash
}

impl Inspector {
    pub(super) fn reset_related(&mut self) {
        self.related = RelatedState::default();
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
        let cast_key = Arc::as_ptr(&cast) as usize;
        let key = (doc.clone(), page.clone());
        if self.related.excerpts.get(&key).is_some_and(|(k, _)| *k == cast_key) {
            return;
        }
        let m = self.project.read(cx);
        if let Some(open) = m.open_doc(doc) {
            let hits = cast.excerpts(page, open.read(cx).doc());
            self.related.excerpts.insert(key.clone(), (cast_key, hits));
            self.related.loading.remove(&key);
            return;
        }
        if self.related.loading.contains_key(&key) {
            return;
        }
        let file = m.project().body_file(doc);
        let page = page.clone();
        let read = cx.background_spawn(async move {
            file.read().ok().map(|b| cast.excerpts(&page, &b.doc)).unwrap_or_default()
        });
        let task_key = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let hits = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                this.related.loading.remove(&task_key);
                if this.related.open.contains(&task_key.0) {
                    this.related.excerpts.insert(task_key, (cast_key, hits));
                    cx.notify();
                }
            });
        });
        self.related.loading.insert(key, task);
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
        let count = rows.len();
        self.related.rows = rows;
        let state = match &mut self.related.list_state {
            Some(state) => {
                if self.related.list_count != count {
                    state.splice(0..self.related.list_count, count);
                    self.related.list_count = count;
                }
                state.clone()
            }
            slot @ None => {
                let state = ListState::new(count, ListAlignment::Top, px(200.0));
                *slot = Some(state.clone());
                self.related.list_count = count;
                state
            }
        };
        div()
            .id("inspector-related")
            .role(Role::Group)
            .aria_label(cx.t("inspector.related"))
            .size_full()
            .px_3()
            .py_3()
            .flex()
            .flex_col()
            .gap_0p5()
            .children(top)
            .child(
                div().flex_1().min_h_0().child(
                    list(state, cx.processor(|this, ix: usize, _, cx| this.render_related_row(ix, cx))).size_full(),
                ),
            )
            .into_any_element()
    }

    fn render_related_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.related.rows.get(ix) else { return div().into_any_element() };
        let c = chrome(cx);
        let lang = cx.lang();
        let el = match row {
            RelatedRow::Heading { id, label } => widgets::section_label(label.clone(), &c)
                .id(id.clone())
                .role(Role::Heading)
                .aria_label(label.clone())
                .pt_2()
                .pb_1()
                .into_any_element(),
            RelatedRow::LinkSection { id, label, count } => section(id, label.clone(), *count, &c),
            RelatedRow::AppearanceDoc { idx, doc, page, name, count, open, cast } => {
                let i = *idx;
                let open = *open;
                let count = *count;
                let toggle = doc.clone();
                let toggle_page = page.clone();
                let toggle_cast = cast.clone();
                let name = name.clone();
                widgets::button(SharedString::from(format!("related-doc-{doc}")))
                    .debug_selector(move || format!("related-doc-{i}"))
                    .ghost()
                    .small()
                    .w_full()
                    .aria_expanded(open)
                    .accessibility_label(format!("{name}　{}", times_text(count, lang)))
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_places(&toggle, &toggle_page, toggle_cast.clone(), cx)
                    }))
                    .into_any_element()
            }
            RelatedRow::AppearancePlace { doc_idx, place_idx, doc, hit } => {
                let (i, k) = (*doc_idx, *place_idx);
                let (text, hl) = search::excerpt(hit);
                let (item, range) = (doc.clone(), search::text_range(hit));
                widgets::button(SharedString::from(format!("related-place-{doc}-{k}")))
                    .debug_selector(move || format!("related-place-{i}-{k}"))
                    .ghost()
                    .small()
                    .w_full()
                    .accessibility_label(text.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(18.0))
                            .ui_small()
                            .truncate()
                            .child(search::marked(text, hl, &c)),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(InspectorEvent::OpenInOther { item: item.clone(), range: range.clone() });
                    }))
                    .into_any_element()
            }
            RelatedRow::CastPage { idx, doc, page, name, count, first } => {
                let i = *idx;
                let count = *count;
                let name = name.clone();
                let (item, at) = (page.clone(), doc.clone());
                let first = first.clone();
                let find = widgets::button(SharedString::from(format!("related-first-{page}")))
                    .debug_selector(move || format!("related-first-{i}"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(range) = first.clone() {
                            cx.emit(InspectorEvent::Select { item: at.clone(), range });
                        }
                    }))
                    .icon_tip(gpui_kit::assets::IconName::LocateFixed, lang.t_args("related.first", &[("title", &name)]));
                let open = widgets::button(SharedString::from(format!("related-page-{page}")))
                    .debug_selector(move || format!("related-page-{i}"))
                    .ghost()
                    .small()
                    .flex_1()
                    .min_w_0()
                    .accessibility_label(format!("{name}　{}", times_text(count, lang)))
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
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(InspectorEvent::OpenInOther { item: item.clone(), range: None });
                    }));
                div().flex().items_center().gap_0p5().child(open).child(find).into_any_element()
            }
            RelatedRow::Link { doc, row } => {
                let (doc, row) = (doc.clone(), row.clone());
                self.link_row(row, &doc, &c, cx)
            }
            RelatedRow::Foreshadowing { idx, doc, title, note, payoffs } => {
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
                let target = Target::Note { doc: doc.clone(), note: note.id.clone() };
                let ink = if note.done() == Some(true) { c.muted } else { c.fg };
                let body = note.body.clone();
                let meta = format!("{title}　{state}");
                widgets::button(SharedString::from(format!("planted-{}", note.id)))
                    .debug_selector(move || format!("planted-{i}"))
                    .ghost()
                    .small()
                    .h_auto()
                    .py_1()
                    .w_full()
                    .accessibility_label(said)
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
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Follow(target.clone()))))
                    .into_any_element()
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

    fn link_row(&mut self, row: LinkRow, doc: &ItemId, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let LinkRow { id, phrase, to, broken, follow, remove, find } = row;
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
            .accessibility_label(said)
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
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Follow(follow.clone()))));
        let side = if broken {
            let (from, note) = remove;
            widgets::button(SharedString::from(format!("{id}-remove")))
                .debug_selector(move || format!("{id}-remove"))
                .ghost()
                .small()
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
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(InspectorEvent::Select { item: at.clone(), range: range.clone() });
                }))
                .icon_tip(gpui_kit::assets::IconName::LocateFixed, lang.t("related.find_link"))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        div().flex().items_center().gap_0p5().child(open).child(side).into_any_element()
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
