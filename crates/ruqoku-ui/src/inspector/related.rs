//! The Related tab: where a name page's names appear across the project,
//! or which name pages a document's text names.

use std::collections::HashSet;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{AnyElement, Context, ParentElement, Role, SharedString, Styled, div, prelude::*, px};

use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::Translate;

use super::{Inspector, InspectorEvent};
use crate::scale::TypeScale;
use crate::search;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

#[derive(Default)]
pub(super) struct RelatedState {
    /// The documents whose places are listed under them.
    open: HashSet<ItemId>,
}

impl Inspector {
    pub(super) fn reset_related(&mut self) {
        self.related = RelatedState::default();
    }

    fn toggle_places(&mut self, doc: &ItemId, cx: &mut Context<Self>) {
        if !self.related.open.remove(doc) {
            self.related.open.insert(doc.clone());
        }
        cx.notify();
    }

    pub(super) fn render_related(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        let Some(id) = self.one().cloned() else { return div().into_any_element() };
        let rows = if self.project.read(cx).project().is_name_page(&id) {
            self.render_appearances(&id, &c, cx)
        } else {
            self.render_cast(&id, &c, cx)
        };
        div()
            .id("inspector-related")
            .role(Role::Group)
            .aria_label(cx.t("inspector.related"))
            .size_full()
            .overflow_y_scroll()
            .px_3()
            .py_3()
            .flex()
            .flex_col()
            .gap_0p5()
            .children(rows)
            .into_any_element()
    }

    /// The documents whose text names `page`, the Manuscript's first, each
    /// opening to the places it names the page.
    fn render_appearances(&mut self, page: &ItemId, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let found = self.project.update(cx, |m, cx| m.appearances_of(page, cx));
        let m = self.project.read(cx);
        let (p, finding) = (m.project(), m.finding_names());
        let title = |id: &ItemId| p.item(id).map(|it| display_title(it, lang)).unwrap_or_default();
        let times: usize = found.iter().map(|(_, cast)| cast.hits(page).len()).sum();
        let summary = if !found.is_empty() {
            let documents = lang.t_args("related.documents", &[("n", &i18n::format_int(found.len()))]);
            let times = times_text(times, lang);
            Some(lang.t_args("related.appears", &[("documents", &documents), ("times", &times)]))
        } else {
            (!finding).then(|| lang.t_args("related.nowhere", &[("title", &title(page))]))
        };
        let mut rows = vec![header(summary, finding, lang, c)];
        let manuscript = p.manifest().manuscript.clone();
        let mut section = None;
        for (i, (doc, cast)) in found.iter().enumerate() {
            let in_manuscript = p.in_manuscript(doc);
            if section != Some(in_manuscript) {
                section = Some(in_manuscript);
                let label = if in_manuscript { title(&manuscript) } else { lang.t("related.elsewhere") };
                let heading =
                    widgets::section_label(label.clone(), c).id(SharedString::from(format!("related-in-{i}")));
                rows.push(heading.role(Role::Heading).aria_label(label).pt_2().pb_1().into_any_element());
            }
            let hits = cast.hits(page);
            let open = self.related.open.contains(doc);
            let name = title(doc);
            let toggle = doc.clone();
            rows.push(
                widgets::button(SharedString::from(format!("related-doc-{doc}")))
                    .debug_selector(move || format!("related-doc-{i}"))
                    .ghost()
                    .small()
                    .w_full()
                    .aria_expanded(open)
                    .accessibility_label(format!("{name}　{}", times_text(hits.len(), lang)))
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
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .child(widgets::count_badge(hits.len(), c)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_places(&toggle, cx)))
                    .into_any_element(),
            );
            if !open {
                continue;
            }
            for (k, hit) in hits.iter().enumerate() {
                let (text, hl) = search::excerpt(hit);
                let (item, range) = (doc.clone(), search::text_range(hit));
                rows.push(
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
                                .child(search::marked(text, hl, c)),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(InspectorEvent::OpenInOther { item: item.clone(), range: range.clone() });
                        }))
                        .into_any_element(),
                );
            }
        }
        rows
    }

    /// The name pages the text of `doc` names, in the order it first names
    /// each: each opens beside it, and finds its first place in `doc`.
    fn render_cast(&mut self, doc: &ItemId, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
        let mut rows = vec![header(summary, finding, lang, c)];
        for (i, (page, hits)) in pages.into_iter().enumerate() {
            let name = p.item(page).map(|it| display_title(it, lang)).unwrap_or_default();
            let (item, at) = (page.clone(), doc.clone());
            let first = hits.first().and_then(search::text_range);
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
                .accessibility_label(format!("{name}　{}", times_text(hits.len(), lang)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(IconName::FileText).small().text_color(c.accent_text))
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .child(widgets::count_badge(hits.len(), c)),
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(InspectorEvent::OpenInOther { item: item.clone(), range: None });
                }));
            rows.push(div().flex().items_center().gap_0p5().child(open).child(find).into_any_element());
        }
        rows
    }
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
