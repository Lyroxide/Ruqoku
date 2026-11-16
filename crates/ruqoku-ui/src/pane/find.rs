//! The find bar (§5.12): a query with its options and the count of matches,
//! and with `Mod+H` a replace field. It searches what the pane's view shows —
//! in the Continuous view the whole stitched text (ED-37) — through the
//! editor, which highlights the matches and replaces them.

use std::ops::Range;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Styled, Subscription,
    Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{Reason, SnapshotKind};
use ruqoku_core::search::{Matcher, Query, QueryError};
use ruqoku_editor::{DocPos, FindQuery, Translate};

use super::{Pane, PaneEvent};
use crate::theme::chrome;

pub(super) struct FindBar {
    query: Entity<InputState>,
    with: Entity<InputState>,
    /// The replace field is shown (ED-33).
    replacing: bool,
    /// The options (ED-34, ED-35); its text is unused.
    opts: Query,
    /// Search within `scope` only (ED-34).
    within: bool,
    /// The selection when the bar opened, which "Within selection" keeps to.
    scope: Option<Range<DocPos>>,
    /// The query came from project search: past the last match, F3 goes on
    /// into the next item with results (SR-4).
    linked: bool,
    /// Where the search being typed looks from: the selection when the bar
    /// opened, or the match last moved to.
    origin: Option<DocPos>,
    /// Why the query does not run: an invalid regular expression.
    error: Option<String>,
    /// The query text last given to the editor.
    applied: String,
    _subs: Vec<Subscription>,
}

impl FindBar {
    fn new(window: &mut Window, cx: &mut Context<Pane>) -> Self {
        let lang = cx.lang();
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(lang.t("find.placeholder")));
        let with = cx.new(|cx| InputState::new(window, cx).placeholder(lang.t("find.with")));
        let subs = vec![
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
            opts: Query::default(),
            within: false,
            scope: None,
            linked: false,
            origin: None,
            error: None,
            applied: String::new(),
            _subs: subs,
        }
    }

    /// Forgets the places it kept, which belong to a text no longer shown.
    pub(super) fn forget_scope(&mut self) {
        self.within = false;
        self.scope = None;
        self.origin = None;
    }
}

impl Pane {
    pub fn find_open(&self) -> bool {
        self.find.is_some()
    }

    /// The query typed in the find bar.
    pub fn find_text(&self, cx: &App) -> Option<String> {
        self.find.as_ref().map(|b| b.query.read(cx).value().to_string())
    }

    /// The find bar's query field, which has focus once the bar opens.
    pub fn find_input(&self) -> Option<&Entity<InputState>> {
        self.find.as_ref().map(|b| &b.query)
    }

    /// The replace field (ED-33).
    pub fn replace_input(&self) -> Option<&Entity<InputState>> {
        self.find.as_ref().filter(|b| b.replacing).map(|b| &b.with)
    }

    /// "3 / 17" (ED-32): the current match, if the selection is one, and how
    /// many there are.
    pub fn find_count(&self, cx: &mut App) -> Option<(Option<usize>, usize)> {
        self.find.as_ref()?;
        let e = self.editor.clone()?;
        Some(e.update(cx, |e, cx| (e.current_match(cx), e.matches(cx).len())))
    }

    /// The selected text when it lies within one paragraph (ED-32, SR-1).
    pub fn selected_phrase(&self, cx: &App) -> Option<String> {
        let e = self.editor.as_ref()?.read(cx);
        let (src, sel) = e.selection().in_one()?;
        let (a, b) = (sel.start(), sel.end());
        (a != b && a.para == b.para).then(|| e.source(src).read(cx).doc().para(a.para).text[a.off..b.off].to_string())
    }

    /// `Mod+F` (ED-32), or `Mod+H` with the replace field (ED-33). The bar
    /// takes the selection as its query when it lies within one paragraph,
    /// and its field takes focus with the query selected.
    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(window, cx);
        if self.find.is_none() {
            self.find = Some(FindBar::new(window, cx));
        }
        let phrase = self.selected_phrase(cx);
        let sel = self.selection(cx);
        let Some(bar) = &mut self.find else { return };
        bar.replacing |= replace;
        bar.linked = false;
        bar.origin = sel.map(|s| s.start());
        bar.scope = sel.filter(|s| !s.is_empty()).map(|s| s.start()..s.end());
        let (query, with) = (bar.query.clone(), bar.with.clone());
        if let Some(t) = &phrase {
            query.update(cx, |q, cx| q.set_value(t.clone(), window, cx));
        }
        // Mod+H with a query already there goes to the replacement.
        let field = if replace && !query.read(cx).value().is_empty() { with } else { query };
        field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.select_all(window, cx);
        });
        self.find_changed(phrase.is_some(), cx);
    }

    /// Shows a project search's query here (SR-4): its matches are
    /// highlighted, and F3 goes on past the last match into the next item.
    pub fn find_linked(&mut self, query: &Query, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            self.find = Some(FindBar::new(window, cx));
        }
        let Some(bar) = &mut self.find else { return };
        bar.linked = true;
        bar.opts = Query { text: String::new(), ..query.clone() };
        bar.within = false;
        bar.scope = None;
        let q = bar.query.clone();
        q.update(cx, |q, cx| q.set_value(query.text.clone(), window, cx));
        self.find_changed(false, cx);
    }

    /// The query was typed. The field reports a change also when its text
    /// stays the same (on Enter, or as a composition ends), which must not
    /// move the selection back to the first match. A query of the writer's
    /// own no longer goes on into project search's results.
    fn query_typed(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else { return };
        if bar.query.read(cx).value().as_ref() != bar.applied {
            bar.linked = false;
            self.find_changed(true, cx);
        }
    }

    /// Gives the editor the bar's query, whose matches it highlights
    /// (ED-32). While the query is typed, `select` selects the first match
    /// from where the search began.
    pub(super) fn find_changed(&mut self, select: bool, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        let Some(bar) = &mut self.find else { return };
        let text = bar.query.read(cx).value().to_string();
        bar.applied = text.clone();
        let built = Matcher::new(&Query { text, ..bar.opts.clone() });
        bar.error = match &built {
            Err(e @ QueryError::Invalid(_)) => Some(cx.t(e.key())),
            _ => None,
        };
        let Some(e) = editor else {
            cx.notify();
            return;
        };
        // "Within selection" keeps the range the editor has moved with the text.
        let within = bar.within.then(|| e.read(cx).find_query().and_then(|q| q.within.clone())).flatten();
        let within = within.or_else(|| bar.within.then(|| bar.scope.clone()).flatten());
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

    /// Enter, Shift+Enter, F3 and Shift+F3 (ED-32): the next or previous
    /// match, round past the end. With no query, the bar opens instead.
    /// From project search, past the last match goes on into the next item
    /// (SR-4).
    pub fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &self.find else { return self.open_find(false, window, cx) };
        if bar.query.read(cx).value().is_empty() {
            return self.open_find(false, window, cx);
        }
        let linked = bar.linked;
        let Some(e) = self.editor.clone() else {
            if linked {
                cx.emit(PaneEvent::FindBeyond { forward });
            }
            return;
        };
        match e.update(cx, |e, cx| e.next_match(forward, cx)) {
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

    /// Esc (ED-32): the bar closes, and the caret stays at the current match.
    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_none() {
            return;
        }
        if let Some(e) = &self.editor {
            e.update(cx, |e, cx| e.set_find(None, cx));
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// "Replace" (ED-33): the current match is replaced, as one undo step,
    /// and the next one selected. A match in ruby text is skipped (ED-35).
    pub fn replace_one(&mut self, cx: &mut Context<Self>) {
        let (Some(bar), Some(e)) = (&self.find, self.editor.clone()) else { return };
        let with = bar.with.read(cx).value().to_string();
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

    /// "Replace all" (ED-33): one undo step in each document, after an
    /// automatic snapshot of every document it changes (SN-3).
    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(window, cx);
        let (Some(bar), Some(e)) = (&self.find, self.editor.clone()) else { return };
        let with = bar.with.read(cx).value().to_string();
        let docs = e.update(cx, |e, cx| e.replaceable(cx));
        for (src, _) in &docs {
            let (id, doc) = {
                let m = e.read(cx).source(*src).read(cx);
                (m.item().clone(), m.doc().clone())
            };
            let p = self.project.read(cx).project();
            let title = p.item(&id).map(|it| it.title.clone()).unwrap_or_default();
            let info = p.take_snapshot(&id, &doc, SnapshotKind::Auto, &title, Some(Reason::Replace));
            cx.emit(PaneEvent::SnapshotTaken(id, info));
        }
        let n = e.update(cx, |e, cx| e.replace_all(&with, cx));
        let msg = cx.t_args("find.replaced", &[("n", &i18n::format_int(n))]);
        self.notices.update(cx, |nt, cx| nt.text(msg, cx));
        cx.notify();
    }

    fn toggle_option(&mut self, f: fn(&mut Query), cx: &mut Context<Self>) {
        if let Some(bar) = &mut self.find {
            f(&mut bar.opts);
            bar.linked = false;
        }
        self.find_changed(false, cx);
    }

    /// "Within selection" (ED-34) keeps to the selection the bar was opened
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
        if let Some(e) = &self.editor {
            // A fresh range from the scope, not the one kept before.
            e.update(cx, |e, cx| e.set_find(None, cx));
        }
        self.find_changed(false, cx);
    }

    /// The bar, under the pane's header.
    pub(super) fn render_find(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let count = self.find_count(cx);
        let bar = self.find.as_ref()?;
        let lang = cx.lang();
        let c = chrome(cx);
        let empty = bar.query.read(cx).value().is_empty();
        let status = match (&bar.error, count) {
            (Some(e), _) => Some((e.clone(), c.danger)),
            _ if empty => None,
            (None, Some((_, 0)) | None) => Some((lang.t("find.none"), c.danger)),
            (None, Some((Some(i), n))) => Some((
                lang.t_args("find.count", &[("n", &i18n::format_int(i + 1)), ("total", &i18n::format_int(n))]),
                c.muted,
            )),
            (None, Some((None, n))) => Some((lang.t_args("find.total", &[("total", &i18n::format_int(n))]), c.muted)),
        };
        let o = &bar.opts;
        let toggle =
            |id: &'static str, label: &'static str, tip: &str, on: bool, f: fn(&mut Query), cx: &mut Context<Self>| {
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .label(label)
                    .selected(on)
                    .tooltip(lang.t(tip))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(f, cx)))
            };
        let options = div()
            .flex()
            .flex_none()
            .items_center()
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
                Button::new("find-within")
                    .ghost()
                    .xsmall()
                    .label("[ ]")
                    .selected(bar.within)
                    .tooltip(lang.t("find.within"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_within(cx))),
            );
        let nav = |id: &'static str, icon: IconName, tip: &str, forward: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .disabled(empty)
                .tooltip(lang.t(tip))
                .on_click(cx.listener(move |this, _, window, cx| this.find_step(forward, window, cx)))
        };
        let replacing = bar.replacing;
        let first = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("find-toggle-replace")
                    .ghost()
                    .xsmall()
                    .icon(if replacing { IconName::ChevronDown } else { IconName::ChevronRight })
                    .tooltip(lang.t("find.show_replace"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(b) = &mut this.find {
                            b.replacing = !b.replacing;
                        }
                        cx.notify();
                    })),
            )
            .child(div().flex_1().min_w_0().child(Input::new(&bar.query).xsmall()))
            .child(options)
            .child(
                div()
                    .flex_none()
                    .min_w(px(64.0))
                    .text_xs()
                    .when_some(status, |d, (s, color)| d.text_color(color).child(s)),
            )
            .child(nav("find-prev", IconName::ArrowUp, "find.previous", false, cx))
            .child(nav("find-next", IconName::ArrowDown, "find.next", true, cx))
            .child(
                Button::new("find-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip(lang.t("find.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        let second = replacing.then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .pl(px(26.0))
                .child(div().flex_1().min_w_0().child(Input::new(&bar.with).xsmall()))
                .child(
                    Button::new("find-replace")
                        .ghost()
                        .xsmall()
                        .label(lang.t("find.replace"))
                        .disabled(empty)
                        .on_click(cx.listener(|this, _, _, cx| this.replace_one(cx))),
                )
                .child(
                    Button::new("find-replace-all")
                        .ghost()
                        .xsmall()
                        .label(lang.t("find.replace_all"))
                        .disabled(empty)
                        .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                )
        });
        Some(
            div()
                .id("find-bar")
                .flex_none()
                .flex()
                .flex_col()
                .gap_1()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(c.border)
                .bg(c.bg)
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
                // The fields report Enter and pass it on; taken here, so that
                // it is not typed as text over a selected query.
                .on_action(|_: &Enter, _, _| {})
                .child(first)
                .when_some(second, |d, s| d.child(s))
                .into_any_element(),
        )
    }
}
