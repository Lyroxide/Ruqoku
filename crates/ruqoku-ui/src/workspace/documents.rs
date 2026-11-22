//! The document commands (§6.6, §9): split, merge, snapshots, delete for good and duplicate.

use std::collections::HashSet;

use gpui_kit::{App, AppContext, Context, Task, Window};

use ruqoku_core::doc::Document;
use ruqoku_core::i18n;
use ruqoku_core::project::{
    ItemId, MergeInput, SnapshotKind, StoreError, Text, TextKind, display_title, title_from_selection,
};
use ruqoku_editor::Translate;

use super::Workspace;
use crate::snapshot_prompt::{SnapshotPrompt, SnapshotPromptEvent};
use crate::widgets;

impl Workspace {
    pub(super) fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        let msg = cx.t(e.key());
        self.notices.update(cx, |n, cx| n.error(msg, cx));
    }

    /// ED-43, ED-44: splits the active pane's document at the caret, or at
    /// the start of the selection using it as the new title. The new
    /// document opens here with the caret at its start, and its title is
    /// ready to rename.
    pub(super) fn split_document(&mut self, with_title: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let (Some(id), Some(sel)) = (pane.read(cx).item().cloned(), pane.read(cx).selection(cx)) else { return };
        let Ok(current) = self.project.read(cx).current_body(&id, cx) else { return };
        let (at, title) = if with_title {
            if sel.is_empty() {
                self.notices.update(cx, |n, cx| n.text(lang.t("split.need_selection"), cx));
                return;
            }
            // In the Continuous view a selection may cross documents (CV-5).
            if sel.anchor.src != sel.head.src {
                self.notices.update(cx, |n, cx| n.text(lang.t("split.one_document"), cx));
                return;
            }
            let (a, b) = (sel.start().pos, sel.end().pos);
            let text: Vec<String> = current.fragment(a..b).into_iter().map(|p| p.text).collect();
            (a, title_from_selection(&text.join("\n")))
        } else {
            let p = self.project.read(cx).project();
            let original = p.item(&id).map(|it| display_title(it, lang)).unwrap_or_default();
            (sel.head.pos, lang.t_args("split.new_title", &[("title", &original)]))
        };
        let r = self.project.update(cx, |m, cx| m.command_with_texts(cx, |p| p.split(&id, &current, at, &title)));
        match r {
            Ok(o) => {
                if let Some(new) = o.subject {
                    // Once the panes have seen the new document, so that a
                    // Continuous view shows it in place (CV-10).
                    let (active, shown) = (self.active, new.clone());
                    cx.defer_in(window, move |ws, window, cx| ws.open_in(active, &shown, false, window, cx));
                    self.state.tree_visible = true;
                    self.tree.update(cx, |t, cx| t.rename_new(&new, window, cx));
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// ED-45: merges the documents selected in the tree, or the document
    /// holding the active pane's caret with the next one, into the first.
    pub(super) fn merge_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(false, window, cx);
        self.merge_items(subject, window, cx);
    }

    /// Merges `subject`; the texts are read in the background (AR-21).
    pub(super) fn merge_items(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let plan = match self.project.read(cx).project().merge_plan(&subject) {
            Ok(p) => p,
            Err(e) => return self.refused(e, cx),
        };
        let read = self.read_texts(&plan, cx);
        cx.spawn_in(window, async move |ws, cx| {
            let texts = read.await;
            let _ = ws.update_in(cx, |ws, window, cx| ws.finish_merge(plan, texts, window, cx));
        })
        .detach();
    }

    /// Reads in the background (AR-21) each item's synopsis and notes, and
    /// its body unless it is open. None when one of them cannot be read.
    fn read_texts(&self, items: &[ItemId], cx: &App) -> Task<Option<Vec<(Option<Document>, String, String)>>> {
        let m = self.project.read(cx);
        let p = m.project();
        let files: Vec<_> = items
            .iter()
            .map(|id| {
                let body = m.open_doc(id).is_none().then(|| p.body_file(id));
                (body, p.plain_file(id, TextKind::Synopsis), p.plain_file(id, TextKind::Notes))
            })
            .collect();
        cx.background_spawn(async move {
            let mut texts = Vec::new();
            for (body, synopsis, notes) in files {
                let body = match body {
                    Some(f) => Some(f.read().ok()?.doc),
                    None => None,
                };
                texts.push((body, synopsis.read().ok()?, notes.read().ok()?));
            }
            Some(texts)
        })
    }

    /// Merges once the texts are read; open documents give theirs as they
    /// are now.
    fn finish_merge(
        &mut self,
        plan: Vec<ItemId>,
        texts: Option<Vec<(Option<Document>, String, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(texts) = texts else { return self.refused(StoreError::TextUnavailable, cx) };
        // Typing went on during the read: a composition begun meanwhile is part of the text.
        self.commit_compositions(window, cx);
        let mut input = MergeInput::default();
        for (id, (body, synopsis, notes)) in plan.iter().zip(texts) {
            let open = self.project.read(cx).open_doc(id).map(|d| d.read(cx).doc().clone());
            // A document closed meanwhile was not read.
            let Some(body) = open.or(body) else { return self.refused(StoreError::TextUnavailable, cx) };
            input.bodies.push(body);
            input.synopses.push(synopsis);
            input.notes.push(notes);
        }
        let r = self.project.update(cx, |m, cx| m.command_with_texts(cx, |p| p.merge(&plan, input)));
        match r {
            Ok(o) => {
                if let Some(s) = o.subject {
                    self.open_in(self.active, &s, true, window, cx);
                }
                let n = i18n::format_int(plan.len());
                self.notices.update(cx, |nt, cx| nt.text(cx.t_args("merge.done", &[("n", &n)]), cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// SN-1: "Take snapshot with title" asks for the title first, then
    /// snapshots the documents "Take snapshot" would have, chosen when asked.
    pub(super) fn ask_snapshot_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.subject(false, window, cx);
        if !items.iter().any(|id| self.project.read(cx).project().is_document(id)) {
            return;
        }
        self.commit_compositions(window, cx);
        let prompt = cx.new(|cx| SnapshotPrompt::new(window, cx));
        let sub = cx.subscribe_in(&prompt, window, move |ws: &mut Self, _, ev: &SnapshotPromptEvent, window, cx| {
            let open = ws.snapshot_prompt.take().is_some();
            ws.overlay_closed(open, window, cx);
            if let SnapshotPromptEvent::Take(title) = ev {
                ws.take_snapshots(items.clone(), title, window, cx);
            }
        });
        self.snapshot_prompt = Some((prompt, sub));
        cx.notify();
    }

    /// SN-1: a snapshot of each document, written at once, with `title`:
    /// the documents selected in the tree, or the one holding the active
    /// pane's caret. Documents not open are read in the background first
    /// (AR-21).
    pub(super) fn take_snapshots(&mut self, items: Vec<ItemId>, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let m = self.project.read(cx);
        let p = m.project();
        let (mut open, mut files) = (Vec::new(), Vec::new());
        for id in items.into_iter().filter(|id| p.is_document(id)) {
            match m.open_doc(&id) {
                Some(d) => open.push((id, d.read(cx).doc().clone())),
                None => files.push((id.clone(), p.body_file(&id))),
            }
        }
        if open.is_empty() && files.is_empty() {
            return;
        }
        let title = title.to_string();
        let read = cx.background_spawn(async move {
            files.into_iter().map(|(id, f)| (id, f.read().map(|b| b.doc))).collect::<Vec<_>>()
        });
        cx.spawn(async move |ws, cx| {
            let read = read.await;
            let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                let lang = cx.lang();
                let mut failed = None;
                for (id, doc) in read {
                    match doc {
                        Ok(d) => open.push((id, d)),
                        Err(e) => failed = Some(e.message(lang)),
                    }
                }
                let n = open.len();
                for (id, doc) in open {
                    let info =
                        ws.project.read(cx).project().take_snapshot(&id, &doc, SnapshotKind::Manual, &title, None);
                    ws.inspector.update(cx, |i, cx| i.snapshot_taken(&id, info, cx));
                }
                ws.notices.update(cx, |nt, cx| match (n, failed) {
                    (_, Some(e)) => nt.error(lang.t_args("doc.read_failed", &[("error", &e)]), cx),
                    (1, None) => nt.text(lang.t("snapshot.taken"), cx),
                    (n, None) => nt.text(lang.t_args("snapshot.taken_n", &[("n", &i18n::format_int(n))]), cx),
                });
            });
        })
        .detach();
    }

    /// TR-10, §4.3: deletes items in the trash for good once the writer
    /// confirms, stating how many items and characters go: `items` with
    /// their descendants, or with `None` everything in the trash. Texts not
    /// open are counted in the background (AR-21).
    pub(super) fn delete_for_good(&mut self, items: Option<Vec<ItemId>>, window: &mut Window, cx: &mut Context<Self>) {
        let (all, open, files, basis) = {
            let m = self.project.read(cx);
            let p = m.project();
            let trash = p.manifest().trash.clone();
            if items.as_ref().is_some_and(|ids| ids.iter().any(|id| *id == trash || !p.in_trash(id))) {
                return self.refused(StoreError::NotInTrash, cx);
            }
            let tops = items.clone().unwrap_or_else(|| p.children(&trash).to_vec());
            let mut seen = HashSet::new();
            let all: Vec<ItemId> = tops.iter().flat_map(|t| p.subtree(t)).filter(|id| seen.insert(id.clone())).collect();
            let (open, closed): (Vec<ItemId>, Vec<ItemId>) =
                all.iter().filter(|id| p.is_document(id)).cloned().partition(|id| m.open_doc(id).is_some());
            let files: Vec<_> = closed.iter().map(|id| p.body_file(id)).collect();
            (all, open, files, p.manifest().primary_count)
        };
        let open_chars: usize = self
            .project
            .update(cx, |m, cx| open.iter().map(|id| m.counts(id, cx).map_or(0, |c| c.primary(basis))).sum());
        if all.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("trash.already_empty"), cx));
            return;
        }
        let read = cx.background_spawn(async move {
            files
                .iter()
                .filter_map(|f| Some(ruqoku_core::count::count_document(&f.read().ok()?.doc).primary(basis)))
                .sum::<usize>()
        });
        cx.spawn_in(window, async move |ws, cx| {
            let chars = open_chars + read.await;
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                ws.confirm_delete(items, all.len(), chars, window, cx)
            });
        })
        .detach();
    }

    fn confirm_delete(
        &mut self,
        items: Option<Vec<ItemId>>,
        n: usize,
        chars: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        let msg = lang.t_args("trash.confirm", &[("n", &i18n::format_int(n)), ("chars", &lang.format_chars(chars))]);
        let go = if items.is_some() { "tree.delete_permanently" } else { "tree.empty_trash" };
        let confirmed = widgets::confirm(&msg, Some(&lang.t("trash.confirm_detail")), go, window, cx);
        cx.spawn(async move |ws, cx| {
            if confirmed.await {
                let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                    let removed = ws.project.update(cx, |m, cx| match &items {
                        None => Ok(m.empty_trash(cx)),
                        Some(ids) => m.delete_from_trash(ids, cx),
                    });
                    match removed {
                        Ok(removed) => {
                            let msg = lang.t_args("trash.emptied", &[("n", &i18n::format_int(removed))]);
                            ws.notices.update(cx, |nt, cx| nt.text(msg, cx));
                        }
                        Err(e) => ws.refused(e, cx),
                    }
                });
            }
        })
        .detach();
    }

    /// §4.3 Duplicate: a copy of each item with its descendants, after it.
    /// Texts of documents not open are read in the background (AR-21);
    /// open documents give theirs as they are when the copy is made.
    pub(super) fn duplicate_items(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let plan = match self.project.read(cx).project().duplicate_plan(&items) {
            Ok(p) => p,
            Err(e) => return self.refused(e, cx),
        };
        let read = self.read_texts(&plan, cx);
        cx.spawn_in(window, async move |ws, cx| {
            let texts = read.await;
            let _ = ws.update_in(cx, |ws, window, cx| ws.finish_duplicate(items, plan, texts, window, cx));
        })
        .detach();
    }

    fn finish_duplicate(
        &mut self,
        items: Vec<ItemId>,
        plan: Vec<ItemId>,
        read: Option<Vec<(Option<Document>, String, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(read) = read else { return self.refused(StoreError::TextUnavailable, cx) };
        let mut texts = Vec::new();
        for (id, (body, synopsis, notes)) in plan.iter().zip(read) {
            if let Some(doc) = body {
                texts.push((id.clone(), TextKind::Body, Text::Body(doc)));
            }
            texts.push((id.clone(), TextKind::Synopsis, Text::Plain(synopsis)));
            texts.push((id.clone(), TextKind::Notes, Text::Plain(notes)));
        }
        // Typing went on during the read: a composition begun meanwhile is part of the text.
        self.commit_compositions(window, cx);
        for id in &plan {
            if let Some(d) = self.project.read(cx).open_doc(id) {
                texts.push((id.clone(), TextKind::Body, Text::Body(d.read(cx).doc().clone())));
            }
        }
        // A document closed meanwhile was not read.
        let has_body = |id: &ItemId| texts.iter().any(|(t, k, _)| t == id && *k == TextKind::Body);
        if !plan.iter().all(has_body) {
            return self.refused(StoreError::TextUnavailable, cx);
        }
        let lang = cx.lang();
        let copy_title = |it: &ruqoku_core::project::Item| {
            lang.t_args("tree.copy_title", &[("title", &display_title(it, lang))])
        };
        let r = self.project.update(cx, |m, cx| m.command(cx, |p| p.duplicate(&items, &texts, copy_title)));
        match r {
            Ok(o) => {
                // The copies made directly, not those of their descendants.
                let tops: Vec<ItemId> = {
                    let p = self.project.read(cx).project();
                    let inside = |c: &ItemId| p.item(c).and_then(|i| i.parent.as_ref()).is_some_and(|x| o.items.contains(x));
                    o.items.iter().filter(|c| !inside(c)).cloned().collect()
                };
                self.tree.update(cx, |t, cx| {
                    t.select_items(&tops, cx);
                    cx.notify();
                });
                self.save_state(cx);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }
}
