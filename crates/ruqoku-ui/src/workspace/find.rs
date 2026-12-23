use std::collections::HashSet;

use gpui_kit::{App, AppContext, Context, Entity, Focusable, Window};

use ruqoku_core::collections::CollectionRef;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, Replacement, StoreError, Text, TextKind, display_title};
use ruqoku_core::search::{
    self as rsearch, Field, Hit, ItemText, Matcher, Query, QueryOptions, ReplaceLine, TextSource,
};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::Translate;

use super::{InspectSource, PendingReplace, Workspace};
use crate::notices::NoticeKind;
use crate::pane::{Pane, Viewer};
use crate::replace_preview::{PreviewEvent, PreviewItem, ReplacePreview};
use crate::search::{SearchEvent, SearchPanel, SidebarTab, text_range, text_source};
use crate::viewer_find::FindTarget;

#[derive(Default)]
struct ReplacementPreview {
    items: Vec<(ItemText, Vec<ReplaceLine>)>,
    failed: usize,
}

/// The words in the bar over the text of `pane` and how they are looked for,
/// while one is drawn there.
fn bar_query(pane: &Entity<Pane>, cx: &mut App) -> Option<Query> {
    let viewer = pane.read(cx).viewer().cloned();
    match viewer {
        Some(Viewer::Page(v)) => v.update(cx, |v, cx| v.bar_query(cx)),
        Some(Viewer::Pdf(v)) => v.update(cx, |v, cx| v.bar_query(cx)),
        Some(Viewer::Image(_)) => None,
        None => pane.read(cx).bar_query(cx),
    }
}

fn close_bar(pane: &Entity<Pane>, window: &mut Window, cx: &mut App) {
    let viewer = pane.read(cx).viewer().cloned();
    match viewer {
        Some(Viewer::Page(v)) => v.update(cx, |v, cx| v.close_find(window, cx)),
        Some(Viewer::Pdf(v)) => v.update(cx, |v, cx| v.close_find(window, cx)),
        Some(Viewer::Image(_)) => {}
        None => pane.update(cx, |p, cx| p.close_find(window, cx)),
    }
}

impl Workspace {
    pub(super) fn find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.find_in_text(replace, None, window, cx);
    }

    /// The one search, in the text shown (a bar over it) or in the project
    /// (the side panel). The words go along from one to the other with the way
    /// they are looked for, and only one of the two is open: `words`, or else
    /// what is selected in the text or was searched for last. `opts` is given
    /// with words that come from a bar this one can't see any more.
    pub(crate) fn search_in(
        &mut self,
        project: bool,
        words: Option<String>,
        opts: Option<QueryOptions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = words.filter(|w| !w.is_empty());
        let pane = self.active_pane().clone();
        if !project {
            let board = pane.read(cx).is_cards() || pane.read(cx).is_outline();
            if !self.find_in_text(false, words, window, cx) && !board {
                self.notices.update(cx, |n, cx| n.text(cx.t("find.no_text"), cx));
            }
            return;
        }
        let (own, shown) = Self::leave_bar(&pane, window, cx);
        let (words, opts) = if words.is_some() { (words, opts) } else { (own, opts.or(shown)) };
        self.show_sidebar(SidebarTab::Search, window, cx);
        self.search.update(cx, |s, cx| {
            if let Some(opts) = opts {
                s.set_query_options(opts);
            }
            s.open(words, false, window, cx)
        });
    }

    /// Puts away the bar over the text of `pane` and gives the words the
    /// project's search goes on with: those being typed in the bar, or else
    /// what is selected in the text, or else the bar's. A bar that was there
    /// hands over how it looked for them too.
    pub(super) fn leave_bar(
        pane: &Entity<Pane>,
        window: &mut Window,
        cx: &mut App,
    ) -> (Option<String>, Option<QueryOptions>) {
        let typing = pane.read(cx).find_input().is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(window));
        let bar = bar_query(pane, cx);
        let selected = pane.read(cx).selected_phrase(cx);
        if bar.is_some() {
            close_bar(pane, window, cx);
        }
        let opts = bar.as_ref().map(|q| q.opts);
        let own = bar.map(|q| q.text).filter(|w| !w.is_empty());
        (if typing { own.or(selected) } else { selected.or(own) }, opts)
    }

    fn searching_project(&self) -> bool {
        self.state.tree_visible && self.sidebar == SidebarTab::Search
    }

    /// Opens the bar over the text of the active pane and puts the project
    /// search away. Its words go into the bar when nothing else is given and
    /// nothing is selected in the text, and how it looks for them goes along
    /// in any case. False when there is no text to look in.
    fn find_in_text(
        &mut self,
        replace: bool,
        words: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.leave_thread(window, cx);
        let pane = self.active_pane().clone();
        let words = words.or_else(|| {
            if !self.searching_project() {
                return None;
            }
            let selected = pane.read(cx).selection(cx).is_some_and(|s| !s.is_empty());
            let query = self.search.read(cx).query_input().read(cx);
            let typing = query.focus_handle(cx).is_focused(window);
            let asked = query.value().to_string();
            (!asked.is_empty() && (typing || !selected)).then_some(asked)
        });
        let opts = self.searching_project().then(|| self.search.read(cx).query_options());
        if !Self::find_in_pane(&pane, replace, words, opts, window, cx) {
            return false;
        }
        if !self.searching_project() {
            return true;
        }
        match self.before_search.take() {
            Some(tab) => self.sidebar = tab,
            None => self.state.tree_visible = false,
        }
        self.save_state(cx);
        cx.notify();
        true
    }

    /// Opens the bar over the text `pane` shows, or a board's filter, with the
    /// words and options brought from the project's search. False when there is
    /// no text to look in.
    pub(super) fn find_in_pane(
        pane: &Entity<Pane>,
        replace: bool,
        words: Option<String>,
        opts: Option<QueryOptions>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let viewer = pane.read(cx).viewer().cloned();
        let query = |text: String| Query { text, opts: opts.unwrap_or_default() };
        match viewer {
            Some(Viewer::Page(page)) => page.update(cx, |v, cx| match words {
                Some(w) => v.open_find_with(Some(query(w)), window, cx),
                None => v.open_find(window, cx),
            }),
            Some(Viewer::Pdf(pdf)) => pdf.update(cx, |v, cx| match words {
                Some(w) => v.open_find_with(Some(query(w)), window, cx),
                None => v.open_find(window, cx),
            }),
            Some(Viewer::Image(_)) => return false,
            None if pane.read(cx).editor().is_some() => {
                pane.update(cx, |p, cx| p.open_find_for(words, opts, replace, window, cx))
            }
            None => {
                if !replace && (pane.read(cx).is_cards() || pane.read(cx).is_outline()) {
                    pane.update(cx, |p, cx| p.open_board_filter(window, cx));
                }
                return false;
            }
        }
        true
    }

    pub(super) fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        Self::step_in_pane(self.active_pane(), forward, window, cx);
    }

    pub(super) fn step_in_pane(pane: &Entity<Pane>, forward: bool, window: &mut Window, cx: &mut App) {
        if pane.read(cx).editor().is_some() {
            pane.update(cx, |p, cx| p.find_step(forward, window, cx));
        } else if let Some(page) = pane.read(cx).web_view().cloned() {
            page.update(cx, |v, cx| v.find_step(forward, cx));
        } else if let Some(pdf) = pane.read(cx).pdf_view().cloned() {
            pdf.update(cx, |v, cx| v.find_step(forward, cx));
        }
    }

    pub(super) fn find_in_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_in(true, None, None, window, cx);
    }

    pub fn show_sidebar(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for_chrome(window, cx);
        let standing = self.state.tree_visible.then_some(self.sidebar);
        if tab == SidebarTab::Search && standing != Some(tab) {
            self.before_search = standing;
        }
        if !self.state.tree_visible {
            self.state.tree_visible = true;
            self.save_state(cx);
        }
        if self.sidebar != tab {
            self.sidebar = tab;
            match tab {
                SidebarTab::Tree => self.tree.read(cx).focus_handle(cx).focus(window, cx),
                SidebarTab::Collections => self.collections.read(cx).focus_handle(cx).focus(window, cx),
                SidebarTab::Search => self.search.update(cx, |s, cx| s.open(None, false, window, cx)),
            }
        }
        cx.notify();
    }

    pub(super) fn on_search_event(&mut self, _: &Entity<SearchPanel>, ev: &SearchEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            SearchEvent::Reveal(item) => self.reveal_in_tree(item, window, cx),
            SearchEvent::Open { item, hit, query } if hit.field == Field::Notes => {
                let pane = self.active_pane().clone();
                self.show_memo_result(&pane, item, hit, query, window, cx);
            }
            SearchEvent::Open { item, hit, query } => {
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                self.open_result(i, item, hit, query, window, cx);
                self.activate_pane(i, window, cx);
            }
            SearchEvent::Replace { query, fields, items, with } => {
                self.preview_replace(query, fields.clone(), items, with.clone(), window, cx)
            }
            SearchEvent::LookInText(words) => self.search_in(false, Some(words.clone()), None, window, cx),
            SearchEvent::Searched(query) => {
                let texts = self.search.read(cx).text_scope();
                for pane in self.panes() {
                    pane.update(cx, |p, cx| p.follow_search(query, &texts, window, cx));
                }
            }
            SearchEvent::ResultsChanged(items) => {
                self.project.update(cx, |p, cx| p.set_search_results(items.clone(), cx));
            }
            SearchEvent::SavedCollection { id, .. } | SearchEvent::OpenCollection(id) => {
                self.collections.update(cx, |c, cx| c.select_collection(CollectionRef::User(id.clone()), cx));
                self.show_sidebar(SidebarTab::Collections, window, cx);
                if matches!(ev, SearchEvent::SavedCollection { root_scope_omitted: true, .. }) {
                    self.notices.update(cx, |n, cx| n.text(cx.t("collection.search_roots_omitted"), cx));
                }
            }
        }
    }

    fn open_result(
        &mut self,
        i: usize,
        item: &ItemId,
        hit: &Hit,
        query: &Query,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A locked pane is only given what it shows already, and keeps it.
        if hit.field == Field::Text || self.is_locked(i, cx) {
            self.open_text(i, item, window, cx);
        } else {
            self.open_in(i, item, false, window, cx);
        }
        let Some(pane) = self.pane_at(i) else { return };
        if pane.read(cx).shows(item) {
            if let Some(page) = pane.read(cx).web_view().cloned() {
                if hit.field == Field::Text {
                    page.update(cx, |v, cx| v.show_match(query, hit, window, cx));
                }
            } else if let Some(pdf) = pane.read(cx).pdf_view().cloned() {
                if hit.field == Field::Text {
                    pdf.update(cx, |v, cx| v.show_match(query, hit, window, cx));
                }
            } else {
                let texts = self.search.read(cx).text_scope();
                pane.update(cx, |p, cx| {
                    p.find_linked(query, &texts, window, cx);
                    if let Some(r) = text_range(hit) {
                        p.select_in(item, r, cx);
                    }
                });
            }
        }
        let synopsis = hit.field == Field::Synopsis;
        if synopsis {
            self.inspect_source = InspectSource::Pane;
            self.inspect_result = Some(item.clone());
            if !self.state.inspector_visible {
                self.state.inspector_visible = true;
                self.save_state(cx);
            }
            self.inspector.update(cx, |ins, cx| ins.set_tab(InspectorTab::Details, window, cx));
        }
        self.activated(window, cx);
        if synopsis {
            let (id, line, range, focus) = (item.clone(), hit.para, hit.range.clone(), self.focus.clone());
            self.inspector
                .update(cx, |ins, cx| ins.reveal(id, TextKind::Synopsis, line, range, focus, window, cx));
        }
    }

    /// Shows a memo that was found, wherever it is. `pane` keeps the text it
    /// shows, and F3 there goes on from the memo.
    fn show_memo_result(
        &mut self,
        pane: &Entity<Pane>,
        item: &ItemId,
        hit: &Hit,
        query: &Query,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let texts = self.search.read(cx).text_scope();
        pane.update(cx, |p, cx| p.find_from_memo(query, &texts, window, cx));
        let shown = pane.read(cx).item().cloned();
        self.search.update(cx, |s, _| s.stay_at(shown));
        self.show_memo_match(item, hit.para, hit.range.clone(), window, cx);
    }

    pub(super) fn find_beyond(&mut self, i: usize, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_at(i) else { return };
        let from = pane.read(cx).item().cloned();
        let Some(query) = self.search.read(cx).searched().cloned() else { return };
        let next = self.search.update(cx, |s, cx| s.next_item(from.as_ref(), forward, cx));
        let Some((item, hit)) = next else { return };
        if hit.field == Field::Notes {
            return self.show_memo_result(&pane, &item, &hit, &query, window, cx);
        }
        let keys = pane.read(cx).focus_handle(cx).contains_focused(window, cx);
        // A locked pane keeps what it shows; the search goes on in another.
        let to = if self.is_locked(i, cx) && !pane.read(cx).shows(&item) {
            self.unlocked_pane(window, cx)
        } else {
            Some(i)
        };
        let Some(i) = to else { return };
        self.open_result(i, &item, &hit, &query, window, cx);
        self.activate_pane(i, window, cx);
        // What had the keyboard is gone with the document it belonged to, or
        // was in the pane before.
        if keys
            && hit.field != Field::Synopsis
            && let Some(pane) = self.pane_at(i)
        {
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
    }

    fn preview_replace(
        &mut self,
        query: &Query,
        fields: Vec<Field>,
        items: &[ItemId],
        with: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(matcher) = Matcher::new(query) else { return };
        self.commit_compositions(window, cx);
        let sources: Vec<TextSource> = {
            let app: &App = cx;
            let m = self.project.read(app);
            items.iter().filter_map(|id| text_source(m, id, &fields, app)).collect()
        };
        let read = cx.background_spawn(async move {
            let mut preview = ReplacementPreview::default();
            for source in sources {
                let (text, failed) = source.read();
                preview.failed += usize::from(failed);
                let lines = rsearch::preview_replace(&matcher, &text.texts(), &fields, &with);
                if !lines.is_empty() {
                    preview.items.push((text, lines));
                }
            }
            (matcher, fields, with, preview)
        });
        cx.spawn_in(window, async move |ws, cx| {
            let (matcher, fields, with, read) = read.await;
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                ws.show_replace_preview(matcher, fields, with, read, window, cx)
            });
        })
        .detach();
    }

    fn show_replace_preview(
        &mut self,
        matcher: Matcher,
        fields: Vec<Field>,
        with: String,
        read: ReplacementPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        let mut items = Vec::with_capacity(read.items.len());
        let mut texts = Vec::with_capacity(read.items.len());
        // A body that cannot be rewritten is kept; the rest of its item still
        // takes its part.
        let (mut locked, mut not_utf8) = (0, 0);
        let p = self.project.read(cx).project();
        for (mut t, mut lines) in read.items {
            let Some(item) = p.item(&t.id) else { continue };
            if let Err(why) = p.can_rewrite(&t.id) {
                let found = lines.len();
                lines.retain(|l| l.field != Field::Text);
                if lines.len() != found {
                    let count = if why == StoreError::NotUtf8 { &mut not_utf8 } else { &mut locked };
                    *count += 1;
                }
                t.body = None;
            }
            if !lines.is_empty() {
                items.push(PreviewItem::whole(t.id.clone(), display_title(item, lang), lines));
                texts.push(t);
            }
        }
        self.say_kept(locked, not_utf8, cx);
        if read.failed > 0 {
            let msg = lang.t_args("search.unreadable", &[("n", &i18n::format_int(read.failed))]);
            self.notices.update(cx, |n, cx| n.error(msg, cx));
        }
        if items.is_empty() {
            self.notices.update(cx, |n, cx| n.text(lang.t("replace.nothing"), cx));
            return;
        }
        let preview = cx.new(|cx| ReplacePreview::new(items, cx));
        let sub = cx.subscribe_in(&preview, window, |ws: &mut Self, _, ev: &PreviewEvent, window, cx| match ev {
            PreviewEvent::Confirm => ws.confirm_replace(window, cx),
            PreviewEvent::Cancel => ws.close_replace(window, cx),
        });
        preview.read(cx).focus_handle(cx).focus(window, cx);
        self.replace = Some(PendingReplace { preview, matcher, fields, with, texts, _sub: sub });
        cx.notify();
    }

    /// Says how many items a replacement leaves as they are, and why.
    pub(super) fn say_kept(&mut self, locked: usize, not_utf8: usize, cx: &mut Context<Self>) {
        for (key, n) in [("replace.locked", locked), ("replace.not_utf8", not_utf8)] {
            if n > 0 {
                let msg = cx.t_args(key, &[("n", &i18n::format_int(n))]);
                self.notices.update(cx, |n, cx| n.text(msg, cx));
            }
        }
    }

    /// Makes the replacements the writer confirmed in a preview, each with its
    /// number of changes. Gives how many changes were made in how many items,
    /// and says how many items were left alone because they were no longer as
    /// the preview showed them.
    pub(super) fn replace_confirmed(
        &mut self,
        items: Vec<(Replacement, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(usize, usize)> {
        let (items, counts): (Vec<Replacement>, Vec<usize>) = items.into_iter().unzip();
        let done = match self.project.update(cx, |m, cx| m.replace(&items, cx)) {
            Ok(done) => done.items,
            Err(e) => {
                self.refused(e, cx);
                return None;
            }
        };
        let made: Vec<usize> =
            items.iter().zip(counts).filter(|(r, _)| done.contains(&r.id)).map(|(_, n)| n).collect();
        let left = items.len() - made.len();
        if left > 0 {
            let msg = cx.t_args("replace.changed", &[("n", &i18n::format_int(left))]);
            self.notices.update(cx, |n, cx| n.post_with(msg, Vec::new(), NoticeKind::Information, true, None, cx));
        }
        self.inspector.update(cx, |i, cx| i.snapshots_changed(window, cx));
        self.search.update(cx, |s, cx| s.refresh(cx));
        (!made.is_empty()).then(|| (made.iter().sum(), made.len()))
    }

    fn close_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.replace.take().is_some() {
            self.search.read(cx).query_input().read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn confirm_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.replace.take() else { return };
        self.commit_compositions(window, cx);
        let chosen: HashSet<ItemId> = r.preview.read(cx).chosen().iter().map(|it| it.id.clone()).collect();
        let mut reps = Vec::new();
        for mut t in r.texts.into_iter().filter(|t| chosen.contains(&t.id)) {
            if t.body.is_some()
                && let Some(d) = self.project.read(cx).open_doc(&t.id)
            {
                t.body = Some(d.read(cx).doc().clone());
            }
            let plan = rsearch::plan_replace(&r.matcher, &t.texts(), &r.fields, &r.with);
            let mut texts = Vec::new();
            if let (Some(before), Some(after)) = (t.body, plan.body) {
                texts.push((TextKind::Body, Text::Body(before), Text::Body(after)));
            }
            if let Some(after) = plan.synopsis {
                texts.push((TextKind::Synopsis, Text::Plain(t.synopsis), Text::Plain(after)));
            }
            if let Some(after) = plan.notes {
                texts.push((TextKind::Notes, Text::Plain(t.notes), Text::Plain(after)));
            }
            if plan.title.is_some() || !texts.is_empty() {
                let title = plan.title.map(|after| (t.title, after));
                reps.push((Replacement { id: t.id, title, texts }, plan.lines.len()));
            }
        }
        if !reps.is_empty()
            && let Some((n, items)) = self.replace_confirmed(reps, window, cx)
        {
            let items = cx.t_args("tree.n_items", &[("n", &i18n::format_int(items))]);
            let msg = cx.t_args("replace.done", &[("n", &i18n::format_int(n)), ("items", &items)]);
            self.notices.update(cx, |nt, cx| nt.done(msg, cx));
        }
        self.search.read(cx).query_input().read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}
