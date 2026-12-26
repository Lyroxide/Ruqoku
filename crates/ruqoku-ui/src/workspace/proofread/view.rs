use std::ops::Range;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::{
    AnyElement, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, uniform_list,
};
use ruqoku_core::i18n::format_int;
use ruqoku_core::search::excerpt;
use ruqoku_proofread::Counts;

use super::results::{QuoteKind, Repeats, Voice};
use super::*;
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton, Named};

impl Topic {
    fn key(self) -> &'static str {
        match self {
            Self::Spelling => "proofread.spelling",
            Self::Nearby => "proofread.nearby",
            Self::Endings => "proofread.endings",
            Self::Habits => "proofread.habits",
            Self::Words => "proofread.words",
            Self::Terms => "proofread.terms",
            Self::Quotes => "proofread.quotes",
        }
    }
}

impl Voice {
    fn key(self) -> &'static str {
        match self {
            Self::All => "proofread.all",
            Self::Narration => "proofread.narration",
            Self::Dialogue => "proofread.dialogue",
        }
    }
}

fn percent(count: usize, total: usize) -> String {
    if total == 0 { "-".into() } else { format!("{:.1}%", count as f64 / total as f64 * 100.0) }
}

impl Review {
    fn counts(&self, scene: Option<usize>, voice: Voice) -> Counts {
        let (narration, dialogue) = match scene {
            None => (self.report.narration, self.report.dialogue),
            Some(i) => {
                let scene = &self.report.scenes[i];
                (scene.narration, scene.dialogue)
            }
        };
        match voice {
            Voice::Narration => narration,
            Voice::Dialogue => dialogue,
            Voice::All => {
                let mut all = narration;
                all.add(dialogue);
                all
            }
        }
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let body = match &self.pass {
            Pass::Setup(problem) => self.setup(problem.as_ref(), &c, cx),
            Pass::Running { .. } => div()
                .flex()
                .flex_col()
                .p_3()
                .gap_3()
                .child(widgets::readout("proofread-running", cx.t("proofread.scanning"), false))
                .child(
                    widgets::button("proofread-cancel")
                        .debug_selector(|| "proofread-cancel".into())
                        .outline()
                        .named(cx.t("common.cancel"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.focus.focus(window, cx);
                            this.back(cx);
                        })),
                ),
            Pass::Ready(r) => self.review(r, &c, cx),
        };
        div()
            .id("proofread")
            .debug_selector(|| "proofread".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .ui_body()
            .text_color(c.fg)
            .child(body)
    }
}

impl Panel {
    fn setup(&self, problem: Option<&Problem>, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let scope = widgets::wide_choices(
            "proofread-scope",
            [(Scope::Document, cx.t("menu.document"), true), (Scope::Manuscript, cx.t("root.manuscript"), true)],
            self.scope,
            cx,
            |panel, scope, window, cx| {
                panel.focus.focus(window, cx);
                panel.scope = scope;
                panel.pass = Pass::Setup(None);
                cx.notify();
            },
        );
        let title = match self.scope {
            Scope::Document => self.here.as_ref().map(|id| self.title(id, cx)),
            Scope::Manuscript => {
                let n = self.project.read(cx).project().manuscript_documents().len();
                (n > 0).then(|| cx.t_args("pane.n_documents", &[("n", &format_int(n))]))
            }
        };
        let scan = widgets::button("proofread-scan")
            .debug_selector(|| "proofread-scan".into())
            .primary()
            .w_full()
            .named(cx.t("proofread.scan"))
            .disabled(title.is_none() || self.options.loading())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Request::Scan)));
        let head = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .child(scope)
            .child(div().text_color(c.muted).truncate().child(title.unwrap_or_else(|| cx.t("proofread.no_documents"))))
            .child(scan)
            .when_some(problem, |d, problem| {
                let message = match problem {
                    Problem::Changed => match widgets::shortcut_label(cx, "ruqoku::ShowProofread") {
                        Some(key) => cx.t_args("proofread.stale_key", &[("key", &key)]),
                        None => cx.t("proofread.stale"),
                    },
                    Problem::Document(id, key) => cx.t_args(key, &[("title", &self.title(id, cx))]),
                    Problem::Message(key) => cx.t(key),
                };
                let error = !matches!(problem, Problem::Changed);
                d.child(
                    widgets::readout("proofread-problem", message, error)
                        .debug_selector(|| "proofread-problem".into())
                        .text_color(if error { c.danger } else { c.muted }),
                )
            });
        let settings =
            div().id("proofread-settings").size_full().overflow_y_scroll().track_scroll(&self.setup_scroll).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_3()
                    .child(head)
                    .child(
                        div()
                            .border_t_1()
                            .border_color(c.border)
                            .pt_3()
                            .child(widgets::section_label(cx.t("proofread.options"), c)),
                    )
                    .child(self.render_options(c, cx)),
            );
        div().size_full().relative().child(settings).vertical_scrollbar(&self.setup_scroll)
    }

    fn review(&self, r: &Review, c: &Chrome, cx: &Context<Self>) -> Div {
        let title = match r.page {
            Page::Overview => match (r.filter.scene, self.scope) {
                (Some(i), _) => self.title(&r.sources.items[i], cx),
                (None, Scope::Document) => self.title(&r.sources.items[0], cx),
                (None, Scope::Manuscript) => cx.t("root.manuscript"),
            },
            Page::Documents => cx.t("proofread.documents"),
            Page::Rows(topic) => cx.t(topic.key()),
            Page::Hits { topic, row, .. } => r.index.rows(topic)[row].title(cx),
        };
        let setup = r.page == Page::Overview && r.filter.scene.is_none();
        let (icon, tip) = if setup {
            (AssetIcon::SlidersHorizontal, "proofread.options")
        } else {
            (AssetIcon::ArrowLeft, "common.back")
        };
        let mut head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_2()
            .child(
                widgets::mini_icon("proofread-back")
                    .debug_selector(|| "proofread-back".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.back(cx);
                    }))
                    .icon_tip(icon, cx.t(tip)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .ui_list()
                    .when(!matches!(r.page, Page::Rows(_)), |d| d.truncate())
                    .child(title.clone()),
            );
        if setup {
            head = head.child(
                widgets::mini_icon("proofread-rescan")
                    .debug_selector(|| "proofread-rescan".into())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Request::Scan)))
                    .icon_tip(AssetIcon::RefreshCw, cx.t("proofread.rescan")),
            );
        } else if let Page::Hits {
            topic: topic @ (Topic::Nearby | Topic::Habits | Topic::Words | Topic::Terms),
            row,
            ..
        } = r.page
        {
            let (icon, tip) = if r.index.rows(topic)[row].ignored_by.is_empty() {
                (AssetIcon::EyeOff, "proofread.ignore")
            } else {
                (AssetIcon::Eye, "proofread.restore")
            };
            head = head.child(
                widgets::mini_icon("proofread-ignore")
                    .debug_selector(|| "proofread-ignore".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Pass::Ready(r) = &this.pass else { return };
                        let Page::Hits { topic, row, .. } = r.page else { return };
                        this.focus.focus(window, cx);
                        this.options.toggle_ignore(&r.index.rows(topic)[row], window, cx);
                        if let Ok(settings) = this.options.settings(cx) {
                            cx.emit(Request::Remember(settings.into_saved()));
                        }
                        this.refilter(r.filter, Page::Rows(topic), cx);
                    }))
                    .icon_tip(icon, cx.t(tip)),
            );
        }
        let mut body = div()
            .id("proofread-ready")
            .debug_selector(|| "proofread-ready".into())
            .size_full()
            .flex()
            .flex_col()
            .child(head);
        let filtering = || widgets::readout("proofread-filtering", cx.t("proofread.filtering"), false).px_3();
        match r.page {
            Page::Overview => {
                let overview = div()
                    .id("proofread-overview")
                    .role(Role::ListBox)
                    .aria_label(title)
                    .size_full()
                    .overflow_y_scroll()
                    .px_2()
                    .track_scroll(&r.overview)
                    .child(self.summary(r, c, cx));
                let overview = if r.filtering.is_some() {
                    overview.child(filtering())
                } else {
                    overview.children(self.rows(0..r.len(), cx))
                };
                let section = div().relative().min_h_0().flex_1().child(overview).vertical_scrollbar(&r.overview);
                return div().size_full().child(body.child(section));
            }
            Page::Rows(topic) => body = body.child(self.filters(topic, r.filter, c, cx)),
            Page::Hits { topic, row, variant } => {
                let group = &r.index.rows(topic)[row];
                body = body.child(self.hit_tools(group, variant, r.cursor, r.len(), c, cx));
            }
            Page::Documents => {}
        }
        let list = if r.filtering.is_some() {
            filtering().into_any_element()
        } else if r.len() == 0 {
            widgets::readout("proofread-empty", cx.t("find.none"), false)
                .debug_selector(|| "proofread-empty".into())
                .text_color(c.muted)
                .p_3()
                .into_any_element()
        } else {
            uniform_list(
                "proofread-rows",
                r.len(),
                cx.processor(|this, range: Range<usize>, _, cx| this.rows(range, cx)),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        let rows = div()
            .id("proofread-list")
            .role(Role::ListBox)
            .aria_label(title)
            .min_h_0()
            .flex_1()
            .px(px(ROW_INSET))
            .py_1()
            .child(list);
        div().size_full().child(body.child(rows))
    }

    fn summary(&self, r: &Review, c: &Chrome, cx: &Context<Self>) -> Div {
        let all = r.counts(r.filter.scene, Voice::All);
        let dialogue = r.counts(r.filter.scene, Voice::Dialogue);
        let quoted = percent(dialogue.letters, all.letters);
        let selected = r.counts(r.filter.scene, r.filter.voice);
        let summary = cx.t_args("proofread.summary", &[("n", &format_int(selected.sentences)), ("share", &quoted)]);
        let mut table = div()
            .id("proofread-voices")
            .role(Role::RadioGroup)
            .flex_none()
            .border_b_1()
            .border_color(c.border)
            .pb_2()
            .mb_1()
            .child(
                div()
                    .flex()
                    .justify_end()
                    .px_2()
                    .ui_small()
                    .text_color(c.muted)
                    .child(cx.t(if self.columns < 10 { "proofread.chars" } else { "count.chars" }))
                    .child(div().w(px(64.)).text_right().child(cx.t("proofread.kanji"))),
            );
        let voices = [Voice::All, Voice::Narration, Voice::Dialogue];
        for (i, voice) in voices.into_iter().enumerate() {
            let counts = r.counts(r.filter.scene, voice);
            let name = cx.t(voice.key());
            let n = format_int(counts.letters);
            let ratio = percent(counts.kanji, counts.letters);
            let chosen = voice == r.filter.voice;
            let filter = Filter { voice, ..r.filter };
            table =
                table.child(
                    div()
                        .id(voice.key())
                        .debug_selector(move || voice.key().replace('.', "-"))
                        .role(Role::RadioButton)
                        .aria_label(format!("{name} {n} {ratio}"))
                        .aria_toggled(chosen.into())
                        .tab_index(0)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .min_h(px(widgets::LIST_ROW))
                        .py_1()
                        .px_2()
                        .border_1()
                        .border_color(c.accent.opacity(0.))
                        .focus_visible(|s| s.border_color(c.accent_text))
                        .rounded(px(widgets::CONTROL_RADIUS))
                        .cursor_pointer()
                        .map(|d| {
                            if chosen { d.bg(c.selected).text_color(c.chosen().fg) } else { d.hover(|d| d.bg(c.hover)) }
                        })
                        .child(div().flex_none().pr_1().child(name))
                        .child(
                            div()
                                .flex()
                                .flex_auto()
                                .min_w_0()
                                .justify_end()
                                .child(div().truncate().child(n))
                                .child(div().w(px(64.)).text_right().child(ratio)),
                        )
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                            if let Some(to) = widgets::choice_beside(event, i, &[true; 3], window, cx) {
                                this.refilter(Filter { voice: voices[to], ..filter }, Page::Overview, cx);
                            }
                        }))
                        .on_mouse_down(MouseButton::Left, widgets::keep_focus_on_press)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.focus.focus(window, cx);
                            if !chosen {
                                this.refilter(filter, Page::Overview, cx);
                            }
                        })),
                );
        }
        div().child(table.child(div().ui_small().px_2().pt_1().text_color(c.muted).child(summary)))
    }

    fn filters(&self, topic: Topic, f: Filter, c: &Chrome, cx: &Context<Self>) -> Div {
        let mut bar = div().flex().items_center().flex_wrap();
        let voice = if topic == Topic::Quotes { Voice::All } else { f.voice };
        let label = if voice == Voice::All { "proofread.both" } else { voice.key() };
        bar = bar.child(div().flex_auto().ui_small().text_color(c.muted).child(cx.t(label)));
        let toggle = |key: &'static str, icon, on, next| {
            widgets::pressed(widgets::mini_icon(key), on, cx)
                .debug_selector(move || key.replace('.', "-"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus.focus(window, cx);
                    this.refilter(next, Page::Rows(topic), cx);
                }))
                .icon_tip(icon, cx.t(key))
        };
        if topic == Topic::Words {
            bar = bar.child(toggle(
                "proofread.as_written",
                AssetIcon::CaseSensitive,
                f.as_written,
                Filter { as_written: !f.as_written, ..f },
            ));
        }
        if matches!(topic, Topic::Words | Topic::Habits) {
            bar =
                bar.child(toggle("proofread.singles", AssetIcon::Plus, f.singles, Filter { singles: !f.singles, ..f }));
        }
        if matches!(topic, Topic::Words | Topic::Habits | Topic::Terms | Topic::Nearby) {
            bar = bar.child(toggle(
                "proofread.show_hidden",
                AssetIcon::Eye,
                f.show_hidden,
                Filter { show_hidden: !f.show_hidden, ..f },
            ));
        }
        let controls = div().mx_3().pb_1().border_b_1().border_color(c.border).flex_none().child(bar);
        let modes = match topic {
            Topic::Spelling => [
                (Filter { spellings: Spellings::Mixed, ..f }, "proofread.mixed"),
                (Filter { spellings: Spellings::SameContext, ..f }, "proofread.same_context"),
                (Filter { spellings: Spellings::All, ..f }, "proofread.all_spellings"),
            ],
            Topic::Nearby => [
                (Filter { repeats: Repeats::All, ..f }, "proofread.all"),
                (Filter { repeats: Repeats::Phrases, ..f }, "proofread.phrases_only"),
                (Filter { repeats: Repeats::Habits, ..f }, "proofread.habits"),
            ],
            _ => return controls,
        };
        let choices = modes.map(|(filter, key)| (filter, cx.t(key), true));
        controls.child(div().pt_1().child(widgets::wide_choices(
            "proofread-mode",
            choices,
            f,
            cx,
            move |this, next, window, cx| {
                this.focus.focus(window, cx);
                if next != f {
                    this.refilter(next, Page::Rows(topic), cx);
                }
            },
        )))
    }

    fn hit_tools(&self, group: &Row, variant: Variant, at: usize, count: usize, c: &Chrome, cx: &Context<Self>) -> Div {
        let mut tools = div().mx_3().flex_none().border_b_1().border_color(c.border).pb_1();
        if let Detail::Spelling { source, kanji, split_by_voice, .. } = &group.detail {
            let mut details = Vec::new();
            if !group.hits.is_empty() {
                details.push(cx.t_args("proofread.kanji_share", &[("ratio", &percent(*kanji, group.hits.len()))]));
            }
            if *split_by_voice {
                details.push(cx.t("proofread.voice_split"));
            }
            if *source == "dictionary" {
                details.push(cx.t("proofread.from_pack"));
            }
            if !details.is_empty() {
                tools = tools.child(div().ui_small().text_color(c.muted).pb_1().child(details.join("  ")));
            }
        }
        if !group.forms().is_empty() || matches!(group.detail, Detail::Spelling { .. }) {
            let mut choices = Vec::new();
            if !group.hits.is_empty() {
                choices.push((Variant::All, cx.t("proofread.all")));
            }
            if let Detail::Spelling { same_context, .. } = &group.detail
                && !same_context.is_empty()
            {
                choices.push((
                    Variant::SameContext,
                    format!("{} {}", cx.t("proofread.same_context"), format_int(same_context.len())),
                ));
            }
            for (i, form) in group.forms().iter().enumerate() {
                let label = match &group.detail {
                    Detail::Ending { .. } if form.text == "た" => cx.t("proofread.other_endings"),
                    Detail::Ending { .. } => cx.t_args("proofread.ending", &[("ending", &form.text)]),
                    _ => form.text.clone(),
                };
                choices.push((Variant::Form(i), format!("{label} {}", format_int(form.hits.len()))));
            }
            if let Detail::Spelling { uncertain, .. } = &group.detail
                && !uncertain.is_empty()
            {
                choices.push((
                    Variant::Unassigned,
                    format!("{} {}", cx.t("proofread.uncertain"), format_int(uncertain.len())),
                ));
            }
            if choices.len() > 1 {
                tools = if choices.len() <= 3 && choices.iter().all(|(_, s)| s.chars().count() <= 9) {
                    let choices = choices.into_iter().map(|(v, s)| (v, s, true));
                    tools.child(widgets::wide_choices("proofread-form", choices, variant, cx, Self::variant))
                } else {
                    tools.child(widgets::menu_choice("proofread-form", choices, variant, cx, Self::variant))
                };
            }
        }
        let nav = |id, icon, tip, to: Option<usize>| {
            widgets::mini_icon(id)
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(i) = to {
                        this.choose(i, false, window, cx);
                    }
                }))
                .icon_tip(icon, cx.t(tip))
        };
        tools.child(
            div()
                .flex()
                .items_center()
                .pt_1()
                .gap_1()
                .child(div().ui_small().flex_1().truncate().text_color(c.muted).child(format!(
                    "{} / {}",
                    format_int(at + 1),
                    format_int(count)
                )))
                .child(nav("proofread-prev", AssetIcon::ChevronUp, "proofread.previous", at.checked_sub(1)))
                .child(nav(
                    "proofread-next",
                    AssetIcon::ChevronDown,
                    "proofread.next",
                    (at + 1 < count).then_some(at + 1),
                )),
        )
    }

    fn location(&self, r: &Review, hit: Hit, cx: &App) -> String {
        let voice = if hit.quoted { Voice::Dialogue } else { Voice::Narration };
        let paragraph = format_int(hit.paragraph as usize + 1);
        if self.columns < 15 && (r.sources.items.len() == 1 || r.filter.scene.is_some()) {
            return cx.t_args("proofread.paragraph", &[("paragraph", &paragraph), ("voice", &cx.t(voice.key()))]);
        }
        cx.t_args(
            "proofread.location",
            &[
                ("title", &self.title(&r.sources.items[hit.scene as usize], cx)),
                ("paragraph", &paragraph),
                ("voice", &cx.t(voice.key())),
            ],
        )
    }

    fn rows(&self, range: Range<usize>, cx: &Context<Self>) -> Vec<AnyElement> {
        let Pass::Ready(r) = &self.pass else { return Vec::new() };
        let c = chrome(cx);
        let chosen = c.chosen();
        range
            .map(|at| {
                let selected = at == r.cursor;
                let ink = if selected { &chosen } else { &c };
                let mut content = div().flex_1().min_w_0();
                let (selector, name) = match r.page {
                    Page::Overview => {
                        let (key, count) = match Topic::ALL.get(at) {
                            Some(&topic) => (topic.key(), r.index.rows(topic).len()),
                            None => ("proofread.documents", r.sources.items.len()),
                        };
                        let title = cx.t(key);
                        let n = format_int(count);
                        let name = format!("{title} {n}");
                        content = content
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().min_w_0().flex_1().child(title))
                            .child(div().flex_none().ui_body().text_color(ink.muted).child(n))
                            .child(Icon::new(AssetIcon::ChevronRight).with_size(scale::ICON).text_color(ink.muted));
                        (key.replace('.', "-topic-"), name)
                    }
                    Page::Documents => {
                        let title = self.title(&r.sources.items[at], cx);
                        let counts = r.counts(Some(at), r.filter.voice);
                        let detail = cx.t_args(
                            "proofread.document_totals",
                            &[("n", &format_int(counts.letters)), ("ratio", &percent(counts.kanji, counts.letters))],
                        );
                        let name = format!("{title} {detail}");
                        content = content
                            .child(div().truncate().child(title))
                            .child(div().ui_small().text_color(ink.muted).truncate().child(detail));
                        (format!("proofread-doc-{at}"), name)
                    }
                    Page::Rows(topic) => {
                        let row = &r.index.rows(topic)[at];
                        let title = row.title(cx);
                        let detail = row.description(self, r, cx);
                        let n = format_int(row.hits.len());
                        let name = format!("{title} {n} {detail}");
                        content = content
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().flex_1().truncate().child(title))
                                    .child(div().flex_none().ui_body().child(n)),
                            )
                            .child(div().ui_small().text_color(ink.muted).truncate().child(detail));
                        (format!("proofread-row-{at}"), name)
                    }
                    Page::Hits { .. } => {
                        let hit = r.hits()[at];
                        let scene = hit.scene as usize;
                        let para = hit.paragraph as usize;
                        let text = &r.report.scenes[scene].doc.para(para).text;
                        let (snippet, marked) = passage(text, hit.start as usize..hit.end as usize, self.columns);
                        let location = self.location(r, hit, cx);
                        let name = format!("{snippet} {location}");
                        content = content
                            .child(div().truncate().child(crate::search::marked(snippet, marked, ink)))
                            .child(div().ui_small().text_color(ink.muted).truncate().child(location));
                        (format!("proofread-hit-{at}"), name)
                    }
                };
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(selected)
                    .w_full()
                    .map(|d| {
                        if r.page == Page::Overview {
                            d.min_h(px(38.)).py_1()
                        } else {
                            d.h(px(54.)).tooltip(move |w, cx| widgets::tooltip(name.clone(), cx).build(w, cx))
                        }
                    })
                    .flex()
                    .items_center()
                    .px(px(ROW_INSET))
                    .ui_list()
                    .text_color(ink.fg)
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .cursor_pointer()
                    .map(|d| if selected { d.bg(c.selected) } else { d.hover(|d| d.bg(c.hover)) })
                    .on_mouse_down(MouseButton::Left, widgets::keep_focus_on_press)
                    .on_click(cx.listener(move |this, _, window, cx| this.choose(at, true, window, cx)))
                    .child(content)
                    .into_any_element()
            })
            .collect()
    }
}

fn passage(text: &str, hit: Range<usize>, columns: usize) -> (String, Range<usize>) {
    let matched = &text[hit.clone()];
    let context = columns.saturating_sub(matched.chars().count() + 2) / 2;
    if context == 0 { (matched.to_owned(), 0..matched.len()) } else { excerpt(text, hit, context) }
}

impl Row {
    fn title(&self, cx: &App) -> String {
        match &self.detail {
            Detail::Quote(kind) => cx.t(match kind {
                QuoteKind::Unmatched => "proofread.unmatched",
                QuoteKind::Continued => "proofread.continued",
                QuoteKind::Dash => "proofread.dash",
            }),
            Detail::Ending { .. } => cx.t_args("proofread.ending", &[("ending", &self.label)]),
            Detail::Word { surface: Some(text), .. } => text.clone(),
            _ => self.label.clone(),
        }
    }

    fn description(&self, panel: &Panel, r: &Review, cx: &App) -> String {
        let mut parts = Vec::new();
        if !self.ignored_by.is_empty() {
            parts.push(cx.t("proofread.ignored"));
        }
        match &self.detail {
            Detail::Spelling { forms, kanji, uncertain, .. } => {
                parts.extend(forms.iter().map(|f| format!("{} {}", f.text, format_int(f.hits.len()))));
                if !self.hits.is_empty() {
                    parts.push(cx.t_args("proofread.kanji_share", &[("ratio", &percent(*kanji, self.hits.len()))]));
                }
                if !uncertain.is_empty() {
                    parts.push(format!("{} {}", cx.t("proofread.uncertain"), format_int(uncertain.len())));
                }
            }
            Detail::Nearby { distance, phrase } => {
                parts.push(cx.t_args("proofread.distance", &[("n", &format_int(*distance as usize))]));
                if *phrase {
                    parts.push(cx.t("proofread.phrase"));
                }
            }
            Detail::Ending { past, .. } => {
                if *past {
                    parts.push(cx.t("proofread.past"));
                }
                parts.push(panel.location(r, self.hits[0], cx));
            }
            Detail::Word { hidden, .. } => {
                if let Some(reason @ ("common" | "name")) = *hidden {
                    parts.push(cx.t(if reason == "name" { "proofread.name" } else { "proofread.common" }));
                }
                let letters = r.counts(r.filter.scene, r.filter.voice).letters;
                if letters != 0 {
                    let rate = format!("{:.1}", self.hits.len() as f64 * 10000. / letters as f64);
                    parts.push(cx.t_args("proofread.rate", &[("rate", &rate)]));
                }
            }
            Detail::Term | Detail::Quote(_) => {
                let n = self.hits.chunk_by(|a, b| a.scene == b.scene).count();
                parts.push(cx.t_args("pane.n_documents", &[("n", &format_int(n))]));
            }
        }
        parts.join("  ")
    }
}

#[cfg(test)]
mod tests {
    use super::passage;

    #[test]
    fn narrow_snippets_show_the_match_before_spending_space_on_context() {
        let text = "ついさっきまで分かると思っていた。";
        let start = text.find("分かる").unwrap();
        for columns in 3..30 {
            let (snippet, mark) = passage(text, start..start + "分かる".len(), columns);
            assert_eq!(&snippet[mark], "分かる");
            assert!(snippet.chars().count() <= columns, "{snippet} in {columns} columns");
        }
    }
}
