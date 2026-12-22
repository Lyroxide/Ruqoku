use std::collections::HashSet;

use gpui_kit::{App, AppContext, Context, Entity, EntityInputHandler, Focusable, Window};

use ruqoku_core::collections::CollectionRef;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, Replacement, StoreError, Text, TextKind, display_title};
use ruqoku_core::search::{self as rsearch, Field, Hit, ItemText, Matcher, Query, ReplaceLine, TextSource};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::Translate;

use super::{InspectSource, PendingReplace, Workspace};
use crate::finder::FinderKind;
use crate::pane::Pane;
use crate::replace_preview::{PreviewEvent, PreviewItem, ReplacePreview};
use crate::search::{SearchEvent, SearchPanel, SidebarTab, text_range, text_source};
use crate::viewer_find::FindTarget;

#[derive(Default)]
struct ReplacementPreview {
    items: Vec<(ItemText, Vec<ReplaceLine>)>,
    failed: usize,
}

impl Workspace {
    pub(super) fn find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        Self::find_in_pane(self.active_pane(), replace, window, cx);
    }

    pub(super) fn find_in_pane(pane: &Entity<Pane>, replace: bool, window: &mut Window, cx: &mut App) {
        if pane.read(cx).editor().is_some() {
            pane.update(cx, |p, cx| p.open_find(replace, window, cx));
        } else if let Some(page) = pane.read(cx).web_view().cloned() {
            page.update(cx, |v, cx| v.open_find(window, cx));
        } else if let Some(pdf) = pane.read(cx).pdf_view().cloned() {
            pdf.update(cx, |v, cx| v.open_find(window, cx));
        } else if !replace && (pane.read(cx).is_cards() || pane.read(cx).is_outline()) {
            pane.update(cx, |p, cx| p.open_board_filter(window, cx));
        }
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
        let text = self.active_pane().read(cx).selected_phrase(cx);
        self.show_sidebar(SidebarTab::Search, window, cx);
        self.search.update(cx, |s, cx| s.open(text, false, window, cx));
    }

    pub fn show_sidebar(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for_chrome(window, cx);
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

    pub(super) fn title_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.title_search.clone();
        let (text, composing) =
            input.update(cx, |s, cx| (s.value().to_string(), s.marked_text_range(window, cx).is_some()));
        if text == self.title_text {
            return;
        }
        if let Some(rest) = text.strip_prefix('>').or_else(|| text.strip_prefix('＞')) {
            if !composing {
                self.title_text.clear();
                input.update(cx, |s, cx| s.set_value("", window, cx));
                self.open_finder(FinderKind::Commands, window, cx);
                if let Some((f, _)) = &self.finder {
                    f.update(cx, |f, cx| f.set_query(rest, window, cx));
                }
            }
            return;
        }
        self.title_text = text.clone();
        if !self.state.tree_visible {
            self.state.tree_visible = true;
            self.save_state(cx);
        }
        self.sidebar = SidebarTab::Search;
        self.search.update(cx, |s, cx| s.set_query(&text, window, cx));
        cx.notify();
    }

    pub(super) fn on_search_event(&mut self, _: &Entity<SearchPanel>, ev: &SearchEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            SearchEvent::Reveal(item) => self.reveal_in_tree(item, window, cx),
            SearchEvent::Open { item, hit, query } => {
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                self.open_result(i, item, hit, query, window, cx);
                self.activate_pane(i, window, cx);
            }
            SearchEvent::Replace { query, fields, items, with } => {
                self.preview_replace(query, fields.clone(), items, with.clone(), window, cx)
            }
            SearchEvent::Searched(text) => {
                if self.title_search.read(cx).value().as_ref() != text.as_str() {
                    self.title_search.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                }
                self.title_text = text.clone();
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
        self.open_in(i, item, false, window, cx);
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
                pane.update(cx, |p, cx| {
                    p.find_linked(query, window, cx);
                    if let Some(r) = text_range(hit) {
                        p.select_in(item, r, cx);
                    }
                });
            }
        }
        let kind = match hit.field {
            Field::Synopsis => Some(TextKind::Synopsis),
            Field::Notes => Some(TextKind::Notes),
            _ => None,
        };
        if kind.is_some() {
            self.inspect_source = InspectSource::Pane;
            self.inspect_result = Some(item.clone());
            if !self.state.inspector_visible {
                self.state.inspector_visible = true;
                self.save_state(cx);
            }
            self.inspector.update(cx, |ins, cx| ins.set_tab(InspectorTab::Details, window, cx));
        }
        self.activated(window, cx);
        if let Some(kind) = kind {
            let (id, line, range, focus) = (item.clone(), hit.para, hit.range.clone(), self.focus.clone());
            self.inspector.update(cx, |ins, cx| ins.reveal(id, kind, line, range, focus, window, cx));
        }
    }

    pub(super) fn find_beyond(&mut self, i: usize, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_at(i) else { return };
        let from = pane.read(cx).item().cloned();
        let Some(query) = self.search.read(cx).searched().cloned() else { return };
        let next = self.search.update(cx, |s, cx| s.next_item(from.as_ref(), forward, cx));
        if let Some((item, hit)) = next {
            self.open_result(i, &item, &hit, &query, window, cx);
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
            self.notices.update(cx, |n, cx| n.post_with(msg, Vec::new(), false, true, None, cx));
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
            let (n, items) = (i18n::format_int(n), i18n::format_int(items));
            let msg = cx.t_args("replace.done", &[("n", &n), ("items", &items)]);
            self.notices.update(cx, |nt, cx| nt.text(msg, cx));
        }
        self.search.read(cx).query_input().read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}
