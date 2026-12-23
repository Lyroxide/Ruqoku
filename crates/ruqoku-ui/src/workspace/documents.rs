use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::{AppContext, Context, Window};

use ruqoku_core::i18n;
use ruqoku_core::memos::MemoRef;
use ruqoku_core::project::{
    DocumentTexts, ItemId, ItemKind, MetaChange, SnapshotKind, StoreError, Text, TextKind, display_title,
    title_from_selection,
};
use ruqoku_editor::Translate;

use super::Workspace;
use crate::inspector::InspectorEvent;
use crate::inspector::paper::MemoAct;
use crate::notices::NoticeKind;
use crate::project::ProjectEvent;
use crate::search::SidebarTab;
use crate::snapshot_prompt::{SnapshotPrompt, SnapshotPromptEvent};
use crate::widgets;

impl Workspace {
    /// Lays a memo on the page, as its card in the details does.
    pub(super) fn take_memo(&mut self, at: &MemoRef, cx: &mut Context<Self>) {
        self.inspector.update(cx, |_, cx| cx.emit(InspectorEvent::Memo(at.clone(), MemoAct::Out)));
    }

    pub(super) fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        let msg = cx.t(e.key());
        self.notices.update(cx, |n, cx| n.error(msg, cx));
    }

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
                    let active = self.active;
                    pane.update(cx, |p, cx| p.sync_members(window, cx));
                    self.open_in(active, &new, false, window, cx);
                    if self.in_focus_mode() {
                        // The tree is hidden, so the new document keeps its title.
                        let pane = self.active_pane().clone();
                        pane.update(cx, |p, cx| p.focus(window, cx));
                    } else {
                        self.show_sidebar(SidebarTab::Tree, window, cx);
                        self.tree.update(cx, |t, cx| t.rename_new(&new, window, cx));
                    }
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    pub(super) fn merge_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(false, window, cx);
        self.merge_items(subject, window, cx);
    }

    pub(super) fn merge_items(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let plan = match self.project.read(cx).project().merge_plan(&subject) {
            Ok(p) => p,
            Err(e) => return self.refused(e, cx),
        };
        self.with_texts(plan, window, cx, Self::finish_merge);
    }

    /// Runs `then` with what is written on `items`. The files are read in the
    /// background, which can take a while, and what is written meanwhile in
    /// an open document, in a synopsis or on a memo goes before them.
    fn with_texts(
        &mut self,
        items: Vec<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<(ItemId, DocumentTexts)>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let written = Rc::new(RefCell::new(HashMap::new()));
        let heard = written.clone();
        let listening = cx.subscribe(&self.project, move |_, _, ev: &ProjectEvent, _| {
            if let ProjectEvent::PlainChanged(id, kind, text) = ev {
                heard.borrow_mut().insert((id.clone(), *kind), text.clone());
            }
        });
        let m = self.project.read(cx);
        let p = m.project();
        let files: Vec<_> = items
            .into_iter()
            .map(|id| {
                let body = m.open_doc(&id).is_none().then(|| p.body_file(&id));
                let plain = [TextKind::Synopsis, TextKind::Notes].map(|kind| p.plain_file(&id, kind));
                (id, body, plain)
            })
            .collect();
        let read = cx.background_spawn(async move {
            let mut texts = Vec::new();
            for (id, body, [synopsis, notes]) in files {
                let body = match body {
                    Some(f) => Some(f.read().ok()?.doc),
                    None => None,
                };
                texts.push((id, body, synopsis.read().ok()?, notes.read().ok()?));
            }
            Some(texts)
        });
        cx.spawn_in(window, async move |ws, cx| {
            let read = read.await;
            // A field tells of a composition settled here once this update is
            // over, and saves its text again. That has to come before `then`,
            // or it would go over what `then` writes.
            let _ = ws.update_in(cx, |ws, window, cx| ws.commit_compositions(window, cx));
            let _ = ws.update_in(cx, |ws, window, cx| {
                drop(listening);
                let Some(read) = read else { return ws.refused(StoreError::TextUnavailable, cx) };
                let mut written = written.take();
                let mut texts = Vec::new();
                for (id, body, synopsis, notes) in read {
                    let open = ws.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone());
                    let Some(body) = open.or(body) else { return ws.refused(StoreError::TextUnavailable, cx) };
                    let synopsis = written.remove(&(id.clone(), TextKind::Synopsis)).unwrap_or(synopsis);
                    let notes = written.remove(&(id.clone(), TextKind::Notes)).unwrap_or(notes);
                    texts.push((id, DocumentTexts { body, synopsis, notes }));
                }
                then(ws, texts, window, cx);
            });
        })
        .detach();
    }

    fn finish_merge(&mut self, read: Vec<(ItemId, DocumentTexts)>, window: &mut Window, cx: &mut Context<Self>) {
        let (plan, texts): (Vec<_>, Vec<_>) = read.into_iter().unzip();
        let r = self.project.update(cx, |m, cx| m.command_with_texts(cx, |p| p.merge_with(&plan, texts)));
        match r {
            Ok(o) => {
                if let Some(s) = o.subject {
                    self.open_in(self.active, &s, true, window, cx);
                }
                let n = i18n::format_int(plan.len());
                self.notices.update(cx, |nt, cx| nt.done(cx.t_args("merge.done", &[("n", &n)]), cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    pub(super) fn ask_snapshot_title(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn take_snapshots(&mut self, items: Vec<ItemId>, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let m = self.project.read(cx);
        m.queue().flush_soon();
        let p = m.project();
        let (mut open, mut files) = (Vec::new(), Vec::new());
        for id in items.into_iter().filter(|id| p.is_document(id)) {
            match m.open_doc(&id) {
                Some(d) => open.push((id, Ok(d.read(cx).doc().clone()))),
                None => files.push((id.clone(), p.body_file(&id))),
            }
        }
        if open.is_empty() && files.is_empty() {
            return;
        }
        let title = title.to_string();
        let first = files.first().map(|(id, _)| id).or(open.first().map(|(id, _)| id));
        let reads = first.map(|id| p.text_path(id)).unwrap_or_default();
        m.queue().expect_write();
        let read = cx.background_spawn(async move {
            files.into_iter().map(|(id, f)| (id, f.read().map(|b| b.doc))).collect::<Vec<_>>()
        });
        let earlier = self.snapshots.waits();
        let work = cx.spawn(async move |ws, cx| {
            for over in earlier {
                let _ = over.recv().await;
            }
            let read = read.await;
            let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                let lang = cx.lang();
                let mut skipped = Vec::new();
                let mut taken = 0;
                for (id, result) in open.into_iter().chain(read) {
                    let p = ws.project.read(cx).project();
                    let Some(item) = p.item(&id).filter(|it| it.kind.has_text()) else {
                        skipped.push((lang.t(StoreError::NoSuchItem.key()), None));
                        continue;
                    };
                    let doc = match result {
                        Ok(doc) => doc,
                        Err(error) => {
                            let name = display_title(item, lang);
                            skipped.push((format!("{name}: {}", error.message(lang)), None));
                            continue;
                        }
                    };
                    let info = p.take_snapshot(&id, &doc, SnapshotKind::Manual, &title, None);
                    ws.inspector.update(cx, |i, cx| i.snapshot_taken(&id, info, cx));
                    taken += 1;
                }
                ws.notices.update(cx, |nt, cx| {
                    let n = i18n::format_int(taken);
                    if !skipped.is_empty() {
                        let count = i18n::format_int(skipped.len());
                        let text = lang.t_args("snapshot.skipped", &[("taken", &n), ("skipped", &count)]);
                        nt.post_with(text, skipped, NoticeKind::Error, true, None, cx);
                    } else if taken == 1 {
                        nt.done(lang.t("snapshot.taken"), cx);
                    } else {
                        nt.done(lang.t_args("snapshot.taken_n", &[("n", &n)]), cx);
                    }
                });
            });
        });
        self.snapshots.add(reads, work, cx);
    }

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
                            ws.notices.update(cx, |nt, cx| nt.done(msg, cx));
                        }
                        Err(e) => ws.refused(e, cx),
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn duplicate_items(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let plan = match self.project.read(cx).project().duplicate_plan(&items) {
            Ok(p) => p,
            Err(e) => return self.refused(e, cx),
        };
        self.with_texts(plan, window, cx, move |ws, read, _, cx| ws.finish_duplicate(&items, read, cx));
    }

    fn finish_duplicate(&mut self, items: &[ItemId], read: Vec<(ItemId, DocumentTexts)>, cx: &mut Context<Self>) {
        let mut texts = Vec::new();
        for (id, DocumentTexts { body, synopsis, notes }) in read {
            texts.push((id.clone(), TextKind::Body, Text::Body(body)));
            texts.push((id.clone(), TextKind::Synopsis, Text::Plain(synopsis)));
            texts.push((id, TextKind::Notes, Text::Plain(notes)));
        }
        let lang = cx.lang();
        let copy_title = |it: &ruqoku_core::project::Item| {
            lang.t_args("tree.copy_title", &[("title", &display_title(it, lang))])
        };
        let r = self.project.update(cx, |m, cx| m.command(cx, |p| p.duplicate(items, &texts, copy_title)));
        match r {
            Ok(o) => {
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

    pub(super) fn convert_items(&mut self, items: Vec<ItemId>, cx: &mut Context<Self>) {
        let next = {
            let p = self.project.read(cx).project();
            if items.is_empty() || items.iter().any(|id| p.item(id).is_none_or(|i| i.kind == ItemKind::Root)) {
                return;
            }
            if items.iter().all(|id| p.item(id).is_some_and(|i| i.kind == ItemKind::Text)) {
                ItemKind::Folder
            } else if items.iter().all(|id| p.item(id).is_some_and(|i| i.kind == ItemKind::Folder)) {
                ItemKind::Text
            } else {
                return;
            }
        };
        let r = self.project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(&items, MetaChange::Kind(next))));
        if let Err(e) = r {
            self.refused(e, cx);
        }
        cx.notify();
    }

    /// Locks the documents and folders among `items`, or unlocks them when
    /// every one is locked already.
    pub(super) fn toggle_lock(&mut self, items: &[ItemId], cx: &mut Context<Self>) {
        let Some((texts, lock)) = crate::tree::lock_change(self.project.read(cx).project(), items) else { return };
        let r = self.project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(&texts, MetaChange::Locked(lock))));
        if let Err(e) = r {
            self.refused(e, cx);
        }
        cx.notify();
    }
}
