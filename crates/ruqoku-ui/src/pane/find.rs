use std::ops::Range;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::component::{Disableable, IconName, Selectable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    Styled, Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::Reason;
use ruqoku_core::search::{Matcher, Query, QueryError, QueryOptions};
use ruqoku_editor::{DocPos, FindQuery, Translate};

use super::{Pane, PaneEvent, Viewer};
use crate::scale::TypeScale;
use crate::search::{HistoryField, TextScope, history_input, remember, selection_query, track_history};
use crate::theme::chrome;
use crate::viewer_find::{BAR_COUNT, BAR_GAP, FindTarget, bar_field, bar_field_box};
use crate::widgets::{self, IconButton, Named};

/// The height of an option's toggle, between a field's and a row's icon.
const OPTION: f32 = 26.0;

pub(super) struct FindBar {
    query: Entity<InputState>,
    with: Entity<InputState>,
    replacing: bool,
    opts: QueryOptions,
    within: bool,
    scope: Option<Range<DocPos>>,
    linked: bool,
    /// The texts the project search looks in, while `linked`.
    texts: TextScope,
    /// The project search stands at a memo, which isn't in this text.
    at_memo: bool,
    origin: Option<DocPos>,
    error: Option<&'static str>,
    applied: String,
    _subs: Vec<Subscription>,
}

impl FindBar {
    fn new(project: &Entity<crate::project::ProjectModel>, window: &mut Window, cx: &mut Context<Pane>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx));
        let with = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            track_history(project, &query, false, cx),
            track_history(project, &with, true, cx),
            widgets::placeholder(&query, "find.placeholder", window, cx),
            widgets::placeholder(&with, "find.with", window, cx),
            cx.subscribe_in(&query, window, |pane: &mut Pane, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => pane.query_typed(cx),
                InputEvent::PressEnter { shift, .. } => pane.find_step(!*shift, window, cx),
                _ => {}
            }),
            cx.subscribe_in(&with, window, |pane: &mut Pane, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { secondary, .. } = ev {
                    if *secondary {
                        pane.replace_all(window, cx);
                    } else {
                        pane.replace_one(cx);
                    }
                }
            }),
        ];
        FindBar {
            query,
            with,
            replacing: false,
            opts: QueryOptions::default(),
            within: false,
            scope: None,
            linked: false,
            texts: TextScope::default(),
            at_memo: false,
            origin: None,
            error: None,
            applied: String::new(),
            _subs: subs,
        }
    }

    /// Goes on through a project search's results rather than round the text.
    pub(super) fn linked(&self) -> bool {
        self.linked
    }

    /// Another text is shown, in which nothing was chosen yet.
    pub(super) fn forget_place(&mut self) {
        self.within = false;
        self.scope = None;
        self.at_memo = false;
        self.origin = None;
    }
}

impl Pane {
    pub fn find_open(&self) -> bool {
        self.find.is_some()
    }

    pub fn find_text(&self, cx: &App) -> Option<String> {
        self.find.as_ref().map(|b| b.query.read(cx).value().to_string())
    }

    pub fn find_input(&self) -> Option<&Entity<InputState>> {
        self.find.as_ref().map(|b| &b.query)
    }

    pub fn replace_input(&self) -> Option<&Entity<InputState>> {
        self.find.as_ref().filter(|b| b.replacing).map(|b| &b.with)
    }

    /// Whether the bar only goes through the results of the project search that
    /// stands beside the page. It isn't drawn then: it would say the same again.
    /// Nor is it once that search looks for nothing.
    fn find_follows(&self) -> bool {
        self.find.as_ref().is_some_and(|b| b.linked() && (self.search_beside || b.applied.is_empty()))
    }

    /// A bar that isn't drawn can't keep the keyboard: the text takes it.
    pub(super) fn leave_hidden_find(&self, window: &mut Window, cx: &mut Context<Self>) {
        let typing = |b: &FindBar| [&b.query, &b.with].iter().any(|f| f.read(cx).focus_handle(cx).is_focused(window));
        if self.find_follows() && self.find.as_ref().is_some_and(typing) {
            self.focus(window, cx);
        }
    }

    /// The words in the bar and how they are looked for, while it is drawn.
    pub(crate) fn bar_query(&self, cx: &App) -> Option<Query> {
        let bar = self.find.as_ref().filter(|_| !self.find_follows())?;
        Some(Query { text: bar.query.read(cx).value().to_string(), opts: bar.opts })
    }

    /// "3 / 17": the current match, if the selection is one, and how
    /// many there are.
    pub fn find_count(&self, cx: &mut App) -> Option<(Option<usize>, usize)> {
        self.find.as_ref()?;
        let e = self.editor().cloned()?;
        Some(e.update(cx, |e, cx| (e.current_match(cx), e.matches(cx).len())))
    }

    /// A selection within one document, encoded for a single-line field.
    pub fn selected_phrase(&self, cx: &App) -> Option<String> {
        if let Some(pdf) = self.pdf_view() {
            return selection_query([pdf.read(cx).selected_text()?.trim()]);
        }
        let e = self.editor()?.read(cx);
        let (src, sel) = e.selection().in_one()?;
        let (a, b) = (sel.start(), sel.end());
        let doc = e.source(src).read(cx).doc();
        selection_query((a.para..=b.para).map(|i| {
            let line = &doc.para(i).text;
            let start = if i == a.para { a.off } else { 0 };
            let end = if i == b.para { b.off } else { line.len() };
            &line[start..end]
        }))
    }

    /// `Mod+F`, or `Mod+H` with the replace field. The bar
    /// takes the selection as its query when it lies within one document,
    /// and its field takes focus with the query selected.
    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find_for(None, None, replace, window, cx);
    }

    /// [`Self::open_find`] looking for `words`, brought from elsewhere, in
    /// place of the selection, and in the way they were looked for there.
    pub(crate) fn open_find_for(
        &mut self,
        words: Option<String>,
        opts: Option<QueryOptions>,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition(window, cx);
        if self.find.is_none() {
            self.find = Some(FindBar::new(&self.project, window, cx));
        }
        let sel = self.selection(cx);
        let spans_lines = sel.is_some_and(|s| s.start().pos.para != s.end().pos.para);
        let keep_query = replace && spans_lines && self.find_input().is_some_and(|q| !q.read(cx).value().is_empty());
        let phrase = match words {
            Some(words) => Some(words),
            None if keep_query => None,
            None => self.selected_phrase(cx),
        };
        let Some(bar) = &mut self.find else { return };
        bar.replacing |= replace;
        bar.linked = false;
        bar.opts = opts.unwrap_or(bar.opts);
        bar.origin = sel.map(|s| s.start());
        bar.scope = sel.filter(|s| !s.is_empty()).map(|s| s.start()..s.end());
        let (query, with) = (bar.query.clone(), bar.with.clone());
        if let Some(t) = &phrase {
            query.update(cx, |q, cx| q.set_value(t.clone(), window, cx));
        }
        // A selection spanning paragraphs also commonly sets the scope for
        // "Within selection". Keep the query selected so typing narrows it.
        let field = if replace && !spans_lines && !query.read(cx).value().is_empty() { with } else { query };
        field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.select_all(window, cx);
        });
        self.find_changed(phrase.is_some(), false, cx);
    }

    /// Shows a project search's query here: its matches are
    /// highlighted, and F3 goes on past the last match into the next item, or
    /// straight away from a text that isn't one of `texts`.
    pub(crate) fn find_linked(
        &mut self,
        query: &Query,
        texts: &TextScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.find.is_none() {
            self.find = Some(FindBar::new(&self.project, window, cx));
        }
        let Some(bar) = &mut self.find else { return };
        bar.linked = true;
        bar.texts = texts.clone();
        bar.at_memo = false;
        bar.opts = query.opts;
        bar.within = false;
        bar.scope = None;
        let q = bar.query.clone();
        q.update(cx, |q, cx| q.set_value(query.text.clone(), window, cx));
        self.find_changed(false, false, cx);
    }

    /// Whether the project search passes over the text of the item shown.
    fn left_out(&self, texts: &TextScope, cx: &App) -> bool {
        !self.item().is_some_and(|id| texts.holds(id, self.project.read(cx).project()))
    }

    /// The project's search looks for `query` now, in `texts`. A bar that goes
    /// through its results goes on with that; one with words of its own keeps
    /// them.
    pub(crate) fn follow_search(
        &mut self,
        query: &Query,
        texts: &TextScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let left_out = self.left_out(texts, cx);
        match self.viewer().cloned() {
            Some(Viewer::Page(v)) => v.update(cx, |v, cx| v.follow_search(query, left_out, window, cx)),
            Some(Viewer::Pdf(v)) => v.update(cx, |v, cx| v.follow_search(query, left_out, window, cx)),
            Some(Viewer::Image(_)) => {}
            None => {
                let same = |b: &FindBar| b.applied == query.text && b.opts == query.opts && b.texts == *texts;
                if self.find.as_ref().is_some_and(|b| b.linked && !same(b)) {
                    self.find_linked(query, texts, window, cx);
                }
            }
        }
    }

    /// The project's search went to a memo and the text shown stays. Its words
    /// are marked here, and the next step goes on from the memo.
    pub(crate) fn find_from_memo(
        &mut self,
        query: &Query,
        texts: &TextScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let left_out = self.left_out(texts, cx);
        match self.viewer().cloned() {
            Some(Viewer::Page(v)) => v.update(cx, |v, cx| v.find_from_memo(query, left_out, window, cx)),
            Some(Viewer::Pdf(v)) => v.update(cx, |v, cx| v.find_from_memo(query, left_out, window, cx)),
            None if self.editor().is_some() => {
                self.find_linked(query, texts, window, cx);
                if let Some(bar) = &mut self.find {
                    bar.at_memo = true;
                }
            }
            Some(Viewer::Image(_)) | None => {}
        }
    }

    /// The query was typed. The field reports a change also when its text
    /// stays the same (on Enter, or as a composition ends), which must not
    /// move the selection back to the first match. A query of the writer's
    /// own no longer goes on into project search's results.
    fn query_typed(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else { return };
        if bar.query.read(cx).value().as_ref() != bar.applied {
            bar.linked = false;
            self.find_changed(true, false, cx);
        }
    }

    pub(super) fn find_changed(&mut self, select: bool, reset_scope: bool, cx: &mut Context<Self>) {
        let editor = self.editor().cloned();
        let Some(bar) = &mut self.find else { return };
        let text = bar.query.read(cx).value().to_string();
        bar.applied = text.clone();
        let built = Matcher::new(&Query { text, opts: bar.opts });
        bar.error = match &built {
            Err(e @ QueryError::Invalid(_)) => Some(e.key()),
            _ => None,
        };
        let Some(e) = editor else {
            cx.notify();
            return;
        };
        let within = if !bar.within {
            None
        } else if reset_scope {
            bar.scope.clone()
        } else {
            e.read(cx).find_query().and_then(|q| q.within.clone()).or_else(|| bar.scope.clone())
        };
        let origin = bar.origin;
        let query = built.ok().map(|matcher| FindQuery { matcher, within });
        e.update(cx, |e, cx| {
            e.set_find(query, cx);
            let from = origin.unwrap_or_else(|| e.selection().start());
            if select && let Some(i) = e.match_from(from, cx) {
                e.select_match(i, cx);
            }
        });
        cx.notify();
    }

    /// Enter, Shift+Enter, F3 and Shift+F3: the next or previous
    /// match, round past the end. With no query, the bar opens instead.
    /// From project search, past the last match goes on into the next item,
    /// and from a memo, or before a text it doesn't look in, straight away.
    pub fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else { return self.open_find(false, window, cx) };
        if bar.query.read(cx).value().is_empty() {
            return self.open_find(false, window, cx);
        }
        let (linked, texts) = (bar.linked, bar.texts.clone());
        let at_memo = std::mem::take(&mut bar.at_memo);
        remember(&self.project, &bar.query, false, cx);
        if linked && at_memo {
            return cx.emit(PaneEvent::FindBeyond { forward });
        }
        let Some(e) = self.editor().cloned() else {
            if linked {
                cx.emit(PaneEvent::FindBeyond { forward });
            }
            return;
        };
        let project = self.project.clone();
        let next = e.update(cx, |e, cx| {
            let (i, round) = e.next_match(forward, cx)?;
            let src = e.matches(cx)[i].start.src;
            let found = texts.holds(e.source(src).read(cx).item(), project.read(cx).project());
            Some((i, round || !found))
        });
        match next {
            Some((_, true)) | None if linked => cx.emit(PaneEvent::FindBeyond { forward }),
            Some((i, _)) => {
                e.update(cx, |e, cx| e.select_match(i, cx));
                if let Some(bar) = &mut self.find {
                    bar.origin = Some(e.read(cx).selection().start());
                }
            }
            None => {}
        }
        cx.notify();
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.find.take() else { return };
        remember(&self.project, &bar.query, false, cx);
        remember(&self.project, &bar.with, true, cx);
        if let Some(e) = self.editor() {
            e.update(cx, |e, cx| e.set_find(None, cx));
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// "Replace": the current match is replaced, as one undo step,
    /// and the next one selected. A match in ruby text is skipped.
    pub fn replace_one(&mut self, cx: &mut Context<Self>) {
        let (Some(bar), Some(e)) = (&self.find, self.editor().cloned()) else { return };
        let with = bar.with.read(cx).value().to_string();
        remember(&self.project, &bar.query, false, cx);
        remember(&self.project, &bar.with, true, cx);
        let skipped = e.update(cx, |e, cx| {
            let skipped = match e.current_match(cx) {
                Some(i) => !e.replace_match(i, &with, cx) && e.matches(cx)[i].ruby.is_some(),
                None => false,
            };
            if let Some((i, _)) = e.next_match(true, cx) {
                e.select_match(i, cx);
            }
            skipped
        });
        if skipped {
            let msg = cx.t("find.ruby_skipped");
            self.notices.update(cx, |n, cx| n.text(msg, cx));
        }
        cx.notify();
    }

    /// "Replace all": one undo step in each document, after an
    /// automatic snapshot of every document it changes.
    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(window, cx);
        let (Some(bar), Some(e)) = (&self.find, self.editor().cloned()) else { return };
        let with = bar.with.read(cx).value().to_string();
        remember(&self.project, &bar.query, false, cx);
        remember(&self.project, &bar.with, true, cx);
        let docs = e.update(cx, |e, cx| e.replaceable(cx));
        for (src, _) in &docs {
            let (id, doc) = {
                let m = e.read(cx).source(*src).read(cx);
                (m.item().clone(), m.doc().clone())
            };
            self.project.update(cx, |p, cx| p.auto_snapshot(&id, &doc, Reason::Replace, cx));
        }
        let n = e.update(cx, |e, cx| e.replace_all(&with, cx));
        let msg = cx.t_args("find.replaced", &[("n", &i18n::format_int(n))]);
        self.notices.update(cx, |nt, cx| if n > 0 { nt.done(msg, cx) } else { nt.text(msg, cx) });
        cx.notify();
    }

    /// The range was chosen at the start of the bar. The words go on into the
    /// project's search with the options, and the bar closes; the other way
    /// round, the bar goes back to looking in this text alone.
    fn choose_find_range(&mut self, project: bool, window: &mut Window, cx: &mut Context<Self>) {
        if project {
            let Query { text, opts } = self.bar_query(cx).unwrap_or_default();
            self.close_find(window, cx);
            cx.emit(PaneEvent::SearchProject(text, Some(opts)));
        } else if let Some(bar) = &mut self.find {
            bar.linked = false;
            cx.notify();
        }
    }

    fn toggle_option(&mut self, f: fn(&mut QueryOptions), cx: &mut Context<Self>) {
        if let Some(bar) = &mut self.find {
            f(&mut bar.opts);
            bar.linked = false;
        }
        self.find_changed(false, false, cx);
    }

    /// "Within selection" keeps to the selection the bar was opened
    /// with, or the one there is now.
    pub fn toggle_within(&mut self, cx: &mut Context<Self>) {
        let sel = self.selection(cx).filter(|s| !s.is_empty()).map(|s| s.start()..s.end());
        let Some(bar) = &mut self.find else { return };
        if !bar.within {
            bar.scope = bar.scope.clone().or(sel);
            if bar.scope.is_none() {
                let msg = cx.t("find.within_none");
                self.notices.update(cx, |n, cx| n.text(msg, cx));
                return;
            }
        }
        bar.within = !bar.within;
        bar.linked = false;
        self.find_changed(false, true, cx);
    }

    pub(super) fn render_find(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.find_follows() {
            return None;
        }
        let count = self.find_count(cx);
        let bar = self.find.as_ref()?;
        let lang = cx.lang();
        let c = chrome(cx);
        let empty = bar.query.read(cx).value().is_empty();
        let alert = bar.error.is_some();
        let status = match (&bar.error, count) {
            (Some(e), _) => Some((lang.t(e), c.danger)),
            _ if empty => None,
            (None, Some((_, 0)) | None) => Some((lang.t("find.none"), c.muted)),
            (None, Some((Some(i), n))) => Some((
                lang.t_args("find.count", &[("n", &i18n::format_int(i + 1)), ("total", &i18n::format_int(n))]),
                c.muted,
            )),
            (None, Some((None, n))) => Some((lang.t_args("find.total", &[("total", &i18n::format_int(n))]), c.muted)),
        };
        let o = &bar.opts;
        // One width for all, the widest's (あア), so they stand at an even pitch.
        let option = |id: &'static str, label: &'static str, tip: &str, on: bool| {
            widgets::button(id)
                .ghost()
                .h(px(OPTION))
                .w(px(36.0))
                .px_0()
                .named(label)
                .selected(on)
                .toggled(on)
                // Inked when on and a step back when off, as segments are.
                .text_color(if on { widgets::chosen_ink(&c) } else { widgets::off_ink(&c) })
                .accessibility_label(lang.t(tip))
        };
        let toggle =
            |id: &'static str, label: &'static str, tip: &str, on: bool, f: fn(&mut QueryOptions), cx: &mut Context<Self>| {
                option(id, label, tip, on)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(f, cx)))
                    .tip(lang.t(tip))
            };
        let options = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .child(toggle("find-case", "Aa", "find.match_case", o.match_case, |q| q.match_case = !q.match_case, cx))
            .child(toggle("find-width", "Ａa", "find.fold_width", o.fold_width, |q| q.fold_width = !q.fold_width, cx))
            .child(toggle("find-kana", "あア", "find.fold_kana", o.fold_kana, |q| q.fold_kana = !q.fold_kana, cx))
            .child(toggle("find-regex", ".*", "find.regex", o.regex, |q| q.regex = !q.regex, cx))
            .child(toggle(
                "find-ruby",
                "《》",
                "find.include_ruby",
                o.include_ruby,
                |q| q.include_ruby = !q.include_ruby,
                cx,
            ))
            .child(
                option("find-within", "[ ]", "find.within", bar.within)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_within(cx)))
                    .tip(lang.t("find.within")),
            );
        let nav = |id: &'static str, icon: AssetIcon, tip: &str, cmd_id: &str, forward: bool, cx: &mut Context<Self>| {
            widgets::mini_icon(id)
                .disabled(empty)
                .on_click(cx.listener(move |this, _, window, cx| this.find_step(forward, window, cx)))
                .icon_key_tip(icon, cx.t(tip), cmd_id, cx)
        };
        let replacing = bar.replacing;
        let view = cx.entity().downgrade();
        let scope = widgets::search_scope("find-scope", bar.linked, cx, move |project, window, cx| {
            let _ = view.update(cx, |p, cx| p.choose_find_range(project, window, cx));
        });
        let line = || -> Div { div().flex().flex_wrap().items_center().gap(px(BAR_GAP)) };
        let first = line()
            .child(scope.flex_none())
            .child(bar_field_box(history_input(
                &self.project,
                &bar.query,
                HistoryField::Query { regex: o.regex },
                bar_field(&bar.query, AssetIcon::Search, &c),
                cx,
            )))
            .child(options)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(BAR_GAP))
                    .child(div().min_w(px(BAR_COUNT)).ui_small().when_some(status, |d, (s, color)| {
                        d.text_color(color).child(widgets::readout("find-status", s, alert))
                    }))
                    .child(nav("find-prev", AssetIcon::ArrowUp, "find.previous", "ruqoku::FindPrevious", false, cx))
                    .child(nav("find-next", AssetIcon::ArrowDown, "find.next", "ruqoku::FindNext", true, cx))
                    .child(
                        widgets::mini_icon("find-close")
                            .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx)))
                            .icon_key_tip(IconName::Close, cx.t("find.close"), "ruqoku::CloseFind", cx),
                    ),
            );
        let second = replacing.then(|| {
            line()
                .child(bar_field_box(history_input(
                    &self.project,
                    &bar.with,
                    HistoryField::Replacement,
                    bar_field(&bar.with, AssetIcon::Replace, &c),
                    cx,
                )))
                .child(
                    widgets::button("find-replace")
                        .outline()
                        .named(lang.t("find.replace"))
                        .disabled(empty)
                        .on_click(cx.listener(|this, _, _, cx| this.replace_one(cx))),
                )
                .child(
                    widgets::button("find-replace-all")
                        .outline()
                        .named(lang.t("find.replace_all"))
                        .disabled(empty)
                        .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                )
        });
        Some(
            div()
                .id("find-bar")
                .debug_selector(|| "find-bar".into())
                .flex_none()
                .flex()
                .items_start()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(7.0))
                .border_b_1()
                .border_color(c.border)
                .bg(c.bg)
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
                // The fields report Enter and pass it on; taken here, so that
                // it is not typed as text over a selected query.
                .on_action(|_: &Enter, _, _| {})
                .child(
                    // Level with the first line, however many the bar has.
                    div().flex_none().h(crate::scale::CONTROL).flex().items_center().child(
                        widgets::mini_icon("find-toggle-replace")
                            .toggled(replacing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(b) = &mut this.find {
                                    b.replacing = !b.replacing;
                                }
                                cx.notify();
                            }))
                            .icon_key_tip(
                                if replacing { IconName::ChevronDown } else { IconName::ChevronRight },
                                cx.t("find.show_replace"),
                                "ruqoku::Replace",
                                cx,
                            ),
                    ),
                )
                .child(
                    // Twice a focus ring's width between the lines, so a
                    // focused field's ring stands clear of the other field.
                    div().flex_1().min_w_0().flex().flex_col().gap(px(6.0)).child(first).children(second),
                )
                .into_any_element(),
        )
    }
}
