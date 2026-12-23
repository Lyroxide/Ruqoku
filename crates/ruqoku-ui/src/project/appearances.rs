
mod lines;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AppContext, Context, Task};
use ruqoku_core::appearances::Cast;
use ruqoku_core::band::Lines;
use ruqoku_core::buffer::Delta;
use ruqoku_core::doc::Document;
use ruqoku_core::names::NameIndex;
use ruqoku_core::project::{BodyFile, ItemId};

use super::{ProjectModel, par_map};

const QUIET: Duration = Duration::from_millis(400);

const BATCH: usize = 32;

#[derive(Default)]
pub(super) struct Appearances {
    found: HashMap<ItemId, Found>,
    edits: HashMap<ItemId, u64>,
    changed: HashSet<ItemId>,
    queue: VecDeque<ItemId>,
    queued: HashSet<ItemId>,
    rest: Option<Task<()>>,
    look: Option<Task<()>>,
    filling: bool,
    waiting: Vec<async_channel::Sender<()>>,
    version: u64,
    membership_version: u64,
    asked_all: Option<(u64, u64)>,
    by_page_at: (u64, u64),
    by_page: HashMap<ItemId, Arc<[(ItemId, Arc<Cast>)]>>,
    /// The band's own statistics of the same texts, which go stale with them.
    lines: lines::LineCache,
}

struct Found {
    stamp: u64,
    cast: Arc<Cast>,
}

enum Source {
    Open(Document),
    File(BodyFile),
}

impl ProjectModel {
    /// The documents whose text names `page`, the Manuscript's first in its
    /// order and then the rest of the binder's, each with its cast. Casts not
    /// found yet are looked for, and [`Self::finding_names`] says so.
    pub fn appearances_of(&mut self, page: &ItemId, cx: &mut Context<Self>) -> Arc<[(ItemId, Arc<Cast>)]> {
        let order = self.documents_in_order();
        self.ask_all_casts(&order, cx);
        let key = (self.project.revision(), self.appearances.version);
        if self.appearances.by_page_at != key {
            self.appearances.by_page.clear();
            self.appearances.by_page_at = key;
        }
        if let Some(cached) = self.appearances.by_page.get(page) {
            return cached.clone();
        }
        let found = &self.appearances.found;
        let list: Arc<[(ItemId, Arc<Cast>)]> = order
            .iter()
            .filter_map(|id| found.get(id).filter(|f| f.cast.names(page)).map(|f| (id.clone(), f.cast.clone())))
            .collect();
        self.appearances.by_page.insert(page.clone(), list.clone());
        list
    }

    /// The name pages the text of `doc` names, once found.
    pub fn cast_of(&mut self, doc: &ItemId, cx: &mut Context<Self>) -> Option<Arc<Cast>> {
        self.ask_casts(std::slice::from_ref(doc), cx);
        self.appearances.found.get(doc).map(|f| f.cast.clone())
    }

    /// Whether casts asked for are being looked for in texts not looked
    /// through with the current names yet.
    pub fn finding_names(&self) -> bool {
        self.appearances.filling
    }

    pub(super) fn casts(&mut self, cx: &mut Context<Self>) -> HashMap<ItemId, Arc<Cast>> {
        let order = self.documents_in_order();
        self.ask_all_casts(&order, cx);
        let found = &self.appearances.found;
        order.iter().filter_map(|id| found.get(id).map(|f| (id.clone(), f.cast.clone()))).collect()
    }

    pub(super) fn casts_membership_version(&self) -> u64 {
        self.appearances.membership_version
    }

    pub(super) fn casts_found(&mut self) -> Option<async_channel::Receiver<()>> {
        self.appearances.look.as_ref()?;
        let (tx, rx) = async_channel::bounded(1);
        self.appearances.waiting.push(tx);
        Some(rx)
    }

    pub(super) fn seed_open_lines(&mut self, id: &ItemId, lines: Arc<Lines>, version: u64) {
        self.appearances.lines.seed_open(id, lines, version);
    }

    pub(super) fn begin_disk_lines_read(&mut self, id: &ItemId) -> bool {
        self.appearances.lines.begin_disk_read(id)
    }

    pub(super) fn finish_disk_lines_read(&mut self, id: ItemId, lines: Option<Lines>, keep: bool) {
        self.appearances.lines.finish_disk_read(id, lines, keep);
    }

    /// The text of a document is another one.
    pub(super) fn body_changed(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.appearances.lines.changed(id);
        self.look_once_rested(id, cx);
    }

    /// The text of an open document was edited.
    pub(super) fn body_edited(&mut self, id: &ItemId, delta: &Delta, cx: &mut Context<Self>) {
        self.appearances.lines.edited(id, delta);
        self.look_once_rested(id, cx);
    }

    /// Looks for the names in a text again once it is left alone.
    fn look_once_rested(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let a = &mut self.appearances;
        if !a.found.contains_key(id) && !a.queued.contains(id) && a.look.is_none() {
            return;
        }
        *a.edits.entry(id.clone()).or_default() += 1;
        a.changed.insert(id.clone());
        a.rest = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUIET).await;
            let _ = this.update(cx, |m, cx| m.texts_rested(cx));
        }));
    }

    pub(super) fn forget_cast(&mut self, id: &ItemId) {
        let a = &mut self.appearances;
        a.lines.forget(id);
        a.changed.remove(id);
        a.asked_all = None;
        if a.found.remove(id).is_some() {
            a.version += 1;
            a.membership_version += 1;
        }
    }

    fn texts_rested(&mut self, cx: &mut Context<Self>) {
        let a = &mut self.appearances;
        a.rest = None;
        let changed: Vec<ItemId> = a.changed.drain().collect();
        for id in changed {
            if a.queued.insert(id.clone()) {
                a.queue.push_back(id);
            }
        }
        self.look_through(cx);
    }

    pub(super) fn documents_in_order(&mut self) -> Arc<[ItemId]> {
        let rev = self.project.revision();
        if let Some((cached_rev, order)) = &self.doc_order
            && *cached_rev == rev
        {
            return order.clone();
        }
        let p = &self.project;
        let m = p.manifest();
        let roots = std::iter::once(m.manuscript.clone())
            .chain(p.roots().into_iter().filter(|r| *r != m.manuscript && *r != m.trash));
        let order: Arc<[ItemId]> = roots.flat_map(|r| p.subtree(&r)).filter(|id| p.is_document(id)).collect();
        self.doc_order = Some((rev, order.clone()));
        order
    }

    fn ask_all_casts(&mut self, docs: &[ItemId], cx: &mut Context<Self>) {
        let key = (self.project.revision(), self.names.stamp());
        if self.appearances.asked_all == Some(key) {
            return;
        }
        self.ask_casts(docs, cx);
        self.appearances.asked_all = Some(key);
    }

    fn ask_casts(&mut self, docs: &[ItemId], cx: &mut Context<Self>) {
        let stamp = self.names.stamp();
        let a = &mut self.appearances;
        for id in docs {
            let known = a.found.get(id).is_some_and(|f| f.stamp == stamp);
            if !known && a.queued.insert(id.clone()) {
                a.queue.push_back(id.clone());
                a.filling = true;
            }
        }
        self.look_through(cx);
    }

    fn look_through(&mut self, cx: &mut Context<Self>) {
        if self.appearances.look.is_some() || self.appearances.queue.is_empty() {
            return;
        }
        self.appearances.look = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some((names, jobs))) = this.update(cx, |m, cx| m.next_batch(cx)) else { break };
                let stamp = names.stamp();
                let found = cx
                    .background_spawn(async move {
                        par_map(jobs, |(id, edit, source): (ItemId, u64, Source)| {
                            let doc = match source {
                                Source::Open(doc) => Ok(doc),
                                Source::File(file) => file.read().map(|b| b.doc),
                            };
                            let cast = doc.map(|d| Cast::find(&names, &id, &d)).unwrap_or_default();
                            (id, edit, cast)
                        })
                    })
                    .await;
                if this.update(cx, |m, cx| m.take_casts(stamp, found, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn next_batch(&mut self, cx: &mut Context<Self>) -> Option<(Arc<NameIndex>, Vec<(ItemId, u64, Source)>)> {
        let mut jobs = Vec::new();
        while jobs.len() < BATCH {
            let Some(id) = self.appearances.queue.pop_front() else { break };
            self.appearances.queued.remove(&id);
            if !self.project.is_document(&id) {
                continue;
            }
            let edit = self.appearances.edits.get(&id).copied().unwrap_or(0);
            let source = match self.docs.get(&id) {
                Some(m) => Source::Open(m.read(cx).doc().clone()),
                None => Source::File(self.project.body_file(&id)),
            };
            jobs.push((id, edit, source));
        }
        if jobs.is_empty() {
            let a = &mut self.appearances;
            a.look = None;
            a.filling = false;
            a.waiting.clear();
            cx.notify();
            return None;
        }
        Some((self.names.clone(), jobs))
    }

    fn take_casts(&mut self, stamp: u64, found: Vec<(ItemId, u64, Cast)>, cx: &mut Context<Self>) {
        let current = self.names.stamp() == stamp;
        let a = &mut self.appearances;
        let mut changed = false;
        let mut membership_changed = false;
        for (id, edit, cast) in found {
            if !current || a.edits.get(&id).copied().unwrap_or(0) != edit || !self.project.is_document(&id) {
                continue;
            }
            if let Some(prev) = a.found.get(&id) {
                if *prev.cast != cast {
                    changed = true;
                    if !same_page_set(&prev.cast, &cast) {
                        membership_changed = true;
                    }
                }
            } else {
                changed = true;
                membership_changed = true;
            }
            a.found.insert(id, Found { stamp, cast: Arc::new(cast) });
        }
        if membership_changed {
            a.membership_version += 1;
        }
        if changed {
            a.version += 1;
            cx.notify();
        }
    }
}

fn same_page_set(a: &Cast, b: &Cast) -> bool {
    let mut ap: Vec<&ItemId> = a.pages().map(|(id, _)| id).collect();
    let mut bp: Vec<&ItemId> = b.pages().map(|(id, _)| id).collect();
    if ap.len() != bp.len() {
        return false;
    }
    ap.sort_unstable();
    bp.sort_unstable();
    ap == bp
}
