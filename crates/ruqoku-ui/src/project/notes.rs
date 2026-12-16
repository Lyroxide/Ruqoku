//! Every document's notes, read in the background once something asks for
//! them and read again as they change: links seen from the far end and the
//! project's foreshadowing are worked out from them. Nothing here is saved.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AppContext, Context, Task};
use ruqoku_core::comments::{Comment, Target};
use ruqoku_core::links::{self, Reach};
use ruqoku_core::project::{CommentsFile, ItemId};

use super::{ProjectModel, par_map};

/// How long a document's notes rest unchanged before they are read again.
/// Typing shifts the notes after the caret, so they change at every key.
const QUIET: Duration = Duration::from_millis(400);

/// How many documents' notes are read between updates of what is shown.
const BATCH: usize = 64;

#[derive(Default)]
pub(super) struct NoteIndex {
    found: HashMap<ItemId, Arc<[Comment]>>,
    /// How many times each document's notes changed; one never changed is at 0.
    edits: HashMap<ItemId, u64>,
    /// Documents whose notes changed since they were read, read again once
    /// they rest.
    changed: HashSet<ItemId>,
    queue: VecDeque<ItemId>,
    queued: HashSet<ItemId>,
    rest: Option<Task<()>>,
    read: Option<Task<()>>,
    /// Whether the documents being read include one never read before.
    filling: bool,
    /// Moves on whenever a document's notes read differ from before.
    version: u64,
    /// `project.revision()` for which every non-trash document was already asked.
    asked_all: Option<u64>,
    /// Derived link & foreshadowing views cached per `(project.revision(), version)`.
    derived: Option<((u64, u64), DerivedNotes)>,
}

#[derive(Default)]
struct DerivedNotes {
    arriving: HashMap<ItemId, Arc<[LinkFrom]>>,
    foreshadowing: Arc<[Planted]>,
}

/// A document's notes to read on any thread: an open one's as they are
/// now, another's from its file.
enum Source {
    Open(Vec<Comment>),
    File(CommentsFile),
}

/// A link, and the document it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkFrom {
    pub doc: ItemId,
    pub link: Comment,
}

/// A foreshadowing note, the document it is planted in, and how many links
/// point at it.
#[derive(Clone, Debug, PartialEq)]
pub struct Planted {
    pub doc: ItemId,
    pub note: Comment,
    pub payoffs: usize,
}

impl ProjectModel {
    /// The notes of `doc` as last read, asking for them when they never were.
    /// An open document's are read from memory, a moment after they change.
    pub fn notes_of(&mut self, doc: &ItemId, cx: &mut Context<Self>) -> Option<Arc<[Comment]>> {
        self.ask_notes(std::slice::from_ref(doc), cx);
        self.notes.found.get(doc).cloned()
    }

    /// The links in documents outside the Trash that point at `doc` or at a
    /// note in it, in the binder's order.
    pub fn links_arriving(&mut self, doc: &ItemId, cx: &mut Context<Self>) -> Arc<[LinkFrom]> {
        self.ensure_derived_notes(cx);
        self.notes
            .derived
            .as_ref()
            .and_then(|(_, d)| d.arriving.get(doc).cloned())
            .unwrap_or_else(|| Arc::from([]))
    }

    /// The links that point at note `note` of `doc`: its payoffs.
    pub fn payoffs_of(&mut self, doc: &ItemId, note: &str, cx: &mut Context<Self>) -> Vec<LinkFrom> {
        let arriving = self.links_arriving(doc, cx);
        arriving
            .iter()
            .filter(|t| t.link.target().and_then(Target::note) == Some(note))
            .cloned()
            .collect()
    }

    /// Every foreshadowing note outside the Trash, the Manuscript's first.
    pub fn foreshadowing(&mut self, cx: &mut Context<Self>) -> Arc<[Planted]> {
        self.ensure_derived_notes(cx);
        self.notes.derived.as_ref().map(|(_, d)| d.foreshadowing.clone()).unwrap_or_else(|| Arc::from([]))
    }

    /// Whether there is something at the end of a link to `target`. A note
    /// in a document whose notes are not read yet counts as there until
    /// they are.
    pub fn reach(&mut self, target: &Target, cx: &mut Context<Self>) -> Reach {
        let notes = self.project.is_document(target.doc()).then(|| self.notes_of(target.doc(), cx)).flatten();
        links::reach(&self.project, notes.as_deref(), target)
    }

    /// What a link to `target` reaches, with the note it points at once the
    /// notes of its document are read.
    pub fn end_of(&mut self, target: &Target, cx: &mut Context<Self>) -> (Reach, Option<Comment>) {
        let reach = self.reach(target, cx);
        let note = target.note().and_then(|id| {
            let notes = self.notes.found.get(target.doc())?;
            notes.iter().find(|c| c.id == id).cloned()
        });
        (reach, note)
    }

    /// Whether notes asked for are being read from documents never read before.
    pub fn reading_notes(&self) -> bool {
        self.notes.filling
    }

    /// Moves on whenever the notes of a document read differ from before.
    pub fn notes_version(&self) -> u64 {
        self.notes.version
    }

    /// Removes note `note` from `doc`: from the open document, or from its
    /// file, read in the background first.
    pub fn remove_note(&mut self, doc: &ItemId, note: &str, cx: &mut Context<Self>) {
        if let Some(m) = self.docs.get(doc).cloned() {
            m.update(cx, |m, cx| m.remove_comment(note, cx));
            return;
        }
        if !self.project.is_document(doc) {
            return;
        }
        let file = self.project.comments_file(doc);
        let read = cx.background_spawn(async move { file.read() });
        let (doc, note) = (doc.clone(), note.to_string());
        cx.spawn(async move |this, cx| {
            let Ok(mut list) = read.await else { return };
            let _ = this.update(cx, |m, cx| {
                let before = list.len();
                list.retain(|c| c.id != note);
                if list.len() != before && m.project.is_document(&doc) && !m.docs.contains_key(&doc) {
                    m.save_comments(&doc, &list, cx);
                }
            });
        })
        .detach();
    }

    /// Notes that the notes of `id` changed: if read, they are read again
    /// once they rest for [`QUIET`].
    pub(super) fn notes_changed(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let n = &mut self.notes;
        if !n.found.contains_key(id) && !n.queued.contains(id) && n.read.is_none() {
            return;
        }
        *n.edits.entry(id.clone()).or_default() += 1;
        n.changed.insert(id.clone());
        n.rest = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUIET).await;
            let _ = this.update(cx, |m, cx| m.notes_rested(cx));
        }));
    }

    pub(super) fn forget_notes(&mut self, id: &ItemId) {
        let n = &mut self.notes;
        n.changed.remove(id);
        n.asked_all = None;
        if n.found.remove(id).is_some() {
            n.version += 1;
            n.derived = None;
        }
    }

    fn ensure_derived_notes(&mut self, cx: &mut Context<Self>) {
        let order = self.documents_in_order();
        let rev = self.project.revision();
        if self.notes.asked_all != Some(rev) {
            self.ask_notes(&order, cx);
            self.notes.asked_all = Some(rev);
        }
        let key = (rev, self.notes.version);
        if self.notes.derived.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let found = &self.notes.found;
        let notes = links::Notes::new(&order, |id| found.get(id).map(|n| &n[..]));
        let mut by_doc: HashMap<ItemId, Vec<LinkFrom>> = HashMap::new();
        for id in order.iter() {
            let Some(list) = found.get(id) else { continue };
            for c in list.iter() {
                if let Some(target) = c.target() {
                    by_doc
                        .entry(target.doc().clone())
                        .or_default()
                        .push(LinkFrom { doc: id.clone(), link: c.clone() });
                }
            }
        }
        let arriving = by_doc.into_iter().map(|(k, v)| (k, Arc::from(v))).collect();
        let foreshadowing: Arc<[Planted]> = notes
            .foreshadowing()
            .into_iter()
            .map(|p| Planted { doc: p.doc.clone(), note: p.note.clone(), payoffs: p.payoffs })
            .collect();
        self.notes.derived = Some((key, DerivedNotes { arriving, foreshadowing }));
    }

    fn notes_rested(&mut self, cx: &mut Context<Self>) {
        let n = &mut self.notes;
        n.rest = None;
        let changed: Vec<ItemId> = n.changed.drain().collect();
        for id in changed {
            if n.queued.insert(id.clone()) {
                n.queue.push_back(id);
            }
        }
        self.read_notes(cx);
    }

    /// Reads those of `docs` never read.
    fn ask_notes(&mut self, docs: &[ItemId], cx: &mut Context<Self>) {
        let n = &mut self.notes;
        for id in docs {
            if !n.found.contains_key(id) && n.queued.insert(id.clone()) {
                n.queue.push_back(id.clone());
                n.filling = true;
            }
        }
        self.read_notes(cx);
    }

    fn read_notes(&mut self, cx: &mut Context<Self>) {
        if self.notes.read.is_some() || self.notes.queue.is_empty() {
            return;
        }
        self.notes.read = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(jobs)) = this.update(cx, |m, cx| m.next_notes(cx)) else { break };
                let read = cx
                    .background_spawn(async move {
                        par_map(jobs, |(id, edit, source): (ItemId, u64, Source)| {
                            // Notes that cannot be read are none until they change.
                            let notes = match source {
                                Source::Open(notes) => notes,
                                Source::File(file) => file.read().unwrap_or_default(),
                            };
                            (id, edit, notes)
                        })
                    })
                    .await;
                if this.update(cx, |m, cx| m.take_notes(read, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// The next documents to read, each with the change its notes are at and
    /// where to read them. `None`, ending the reading, when none is left.
    fn next_notes(&mut self, cx: &mut Context<Self>) -> Option<Vec<(ItemId, u64, Source)>> {
        let mut jobs = Vec::new();
        while jobs.len() < BATCH {
            let Some(id) = self.notes.queue.pop_front() else { break };
            self.notes.queued.remove(&id);
            if !self.project.is_document(&id) {
                continue;
            }
            let edit = self.notes.edits.get(&id).copied().unwrap_or(0);
            let source = match self.docs.get(&id) {
                Some(m) => Source::Open(m.read(cx).comments().to_vec()),
                None => Source::File(self.project.comments_file(&id)),
            };
            jobs.push((id, edit, source));
        }
        if jobs.is_empty() {
            let n = &mut self.notes;
            n.read = None;
            if std::mem::take(&mut n.filling) {
                cx.notify();
            }
            return None;
        }
        Some(jobs)
    }

    /// Keeps the notes read for each document whose notes have not changed
    /// since. Another's are dropped: what changed is read again.
    fn take_notes(&mut self, read: Vec<(ItemId, u64, Vec<Comment>)>, cx: &mut Context<Self>) {
        let n = &mut self.notes;
        let mut changed = false;
        for (id, edit, notes) in read {
            if n.edits.get(&id).copied().unwrap_or(0) != edit || !self.project.is_document(&id) {
                continue;
            }
            changed |= n.found.get(&id).is_none_or(|f| **f != *notes);
            n.found.insert(id, notes.into());
        }
        if changed {
            n.version += 1;
            n.derived = None;
            cx.notify();
        }
    }
}
