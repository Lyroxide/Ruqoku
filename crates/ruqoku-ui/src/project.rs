//! The open project as an entity (§20.6, AR-20): the item store, the
//! documents open for editing — one buffer each, shared by every pane that
//! shows the document — and their counts. Views observe it and re-render; none
//! of them owns project data.
//!
//! It notifies its observers when items or project settings change, so the
//! tree, pane headers and the title follow a rename, a move or an undo without
//! being told. Text changes are reported by [`ProjectEvent::TextChanged`]
//! instead, so that views showing only the tree are not woken by typing.
//!
//! Counting stays off the UI thread (AR-21, AR-22): documents that are not
//! open are read and counted on the background executor, and the manuscript
//! total is summed again only when something it depends on changed.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Subscription};

use ruqoku_core::assists::AssistConfig;
use ruqoku_core::count::{self, Counts};
use ruqoku_core::doc::{Document, Paragraph};
use ruqoku_core::project::{BodyFile, ItemId, Manifest, Project, display_title};
use ruqoku_core::save_queue::SaveQueue;
use ruqoku_core::warnings;
use ruqoku_editor::{DocEvent, DocModel, EditorConfig};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectEvent {
    /// A document's text changed (and is queued for saving).
    TextChanged(ItemId),
    /// Counts of documents read in the background arrived (AR-22).
    Counted,
    /// Reading documents in the background found something to repair, for
    /// the load report (PF-15).
    Repaired,
}

pub struct ProjectModel {
    project: Project,
    /// Documents open for editing (the buffer store of §20.6).
    docs: HashMap<ItemId, Entity<DocModel>>,
    counts: CountCache,
    /// The settings generation the open documents' assists were taken from.
    cfg_gen: u64,
    doc_subs: Vec<Subscription>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ProjectEvent> for ProjectModel {}

impl ProjectModel {
    pub fn new(project: Project, cx: &mut Context<Self>) -> Self {
        // Settings changes reach open documents without the settings page knowing them.
        let subs = vec![cx.observe_global::<EditorConfig>(|this: &mut Self, cx| {
            let g = cx.global::<EditorConfig>().generation;
            if g != this.cfg_gen {
                this.cfg_gen = g;
                this.sync_docs(cx);
            }
        })];
        let mut m = ProjectModel {
            project,
            docs: HashMap::new(),
            counts: CountCache::default(),
            cfg_gen: cx.global::<EditorConfig>().generation,
            doc_subs: Vec::new(),
            _subs: subs,
        };
        m.publish_sites(cx);
        m.count_on_disk(cx);
        m
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn queue(&self) -> &Arc<SaveQueue> {
        self.project.queue()
    }

    /// Runs commands on the item store (§4.3: create, rename, move, trash,
    /// restore, metadata, undo, redo). When items changed, open documents take
    /// their new titles and assist settings and every observer re-renders.
    /// Project settings change through [`Self::update_manifest`] instead.
    pub fn command<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        let before = self.project.revision();
        let r = f(&mut self.project);
        if self.project.revision() != before {
            self.sync_docs(cx);
            // Documents may have entered or left the manuscript.
            self.counts.manuscript = None;
            self.count_on_disk(cx);
            cx.notify();
        }
        r
    }

    /// Changes project settings (§15) and queues the manifest.
    pub fn update_manifest(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Manifest)) {
        self.project.update_manifest(f);
        // The primary basis may have changed (TG-4).
        self.counts.manuscript = None;
        self.publish_sites(cx);
        self.sync_docs(cx);
        cx.notify();
    }

    /// The project's posting sites, for the ruby advisory (RB-5).
    fn publish_sites(&self, cx: &mut App) {
        let sites = &self.project.manifest().sites;
        if cx.global::<EditorConfig>().sites != *sites {
            cx.global_mut::<EditorConfig>().sites = sites.clone();
        }
    }

    // ------------------------------------------------------------ documents

    /// The document's buffer, read from disk the first time. Every pane that
    /// shows the document shares it (§3.4).
    pub fn doc(&mut self, id: &str, cx: &mut Context<Self>) -> io::Result<Entity<DocModel>> {
        if let Some(m) = self.docs.get(id) {
            return Ok(m.clone());
        }
        let body = self.project.read_body(id)?;
        self.project.body_loaded(id, body.invalid_utf8);
        let (assist, closing, pasted) = self.assist_for(id, cx);
        let title = self.project.item(id).map(display_title).unwrap_or_default();
        let model = cx.new(|_| {
            let mut m = DocModel::new(id.to_string(), title, body.doc, body.invalid_utf8, assist);
            m.warn_closing = closing;
            m.indent_pasted = pasted;
            m
        });
        let item = id.to_string();
        self.doc_subs.push(cx.subscribe(&model, move |this: &mut Self, _, ev: &DocEvent, cx| match ev {
            DocEvent::Edited(_) => {
                this.queue_text(&item, cx);
                this.counts.manuscript = None;
                cx.emit(ProjectEvent::TextChanged(item.clone()));
            }
            // AS-2: flush on focus loss without blocking the interface.
            DocEvent::Flush => this.project.queue().flush_soon(),
        }));
        self.docs.insert(id.to_string(), model.clone());
        Ok(model)
    }

    /// The document's buffer if it is open.
    pub fn open_doc(&self, id: &str) -> Option<&Entity<DocModel>> {
        self.docs.get(id)
    }

    /// The documents open for editing.
    pub fn open_items(&self) -> impl Iterator<Item = &ItemId> {
        self.docs.keys()
    }

    /// Queues an open document's text (AS-2). Its edit event does this too,
    /// but only once the current update ends: a composition committed just
    /// before a flush is queued here so that the flush includes it (AS-8).
    pub fn queue_text(&self, id: &str, cx: &App) {
        let Some(m) = self.docs.get(id) else { return };
        let m = m.read(cx);
        if !m.buffer.read_only {
            self.project.save_text(id, m.doc().clone(), m.buffer.blank_on_save());
        }
    }

    fn assist_for(&self, id: &str, cx: &App) -> (AssistConfig, Vec<char>, bool) {
        let s = &cx.global::<EditorConfig>().settings.assists;
        let indent = self.project.indent_enabled(id, s.indent_manuscript, s.indent_elsewhere);
        let closing =
            if s.warn_period && self.project.manifest().warn_period { s.closing_watched() } else { Vec::new() };
        (s.config(indent), closing, s.indent_pasted)
    }

    /// Brings open documents up to date with their items and the settings:
    /// titles after a rename, assists after a move, a settings change or a
    /// change to project settings.
    fn sync_docs(&mut self, cx: &mut Context<Self>) {
        let updates: Vec<_> = self
            .docs
            .iter()
            .map(|(id, m)| {
                let title = self.project.item(id).map(display_title).unwrap_or_default();
                (m.clone(), title, self.assist_for(id, cx))
            })
            .collect();
        for (m, title, (assist, closing, pasted)) in updates {
            m.update(cx, |m, cx| {
                if m.title != title || m.assist != assist || m.warn_closing != closing || m.indent_pasted != pasted {
                    m.title = title;
                    m.assist = assist;
                    m.warn_closing = closing;
                    m.indent_pasted = pasted;
                    cx.notify();
                }
            });
        }
    }

    // ------------------------------------------------------------ counts (§10.1)

    /// Reads and counts, on the background executor, the manuscript
    /// documents whose counts are not known yet (AR-21, AR-22). Open documents
    /// are counted from their buffers instead.
    fn count_on_disk(&mut self, cx: &mut Context<Self>) {
        let mut files: Vec<(ItemId, BodyFile)> = Vec::new();
        for id in self.project.manuscript_documents() {
            if self.docs.contains_key(&id) || self.counts.disk.contains_key(&id) || self.counts.reading.contains(&id) {
                continue;
            }
            match self.project.body_file(&id) {
                Ok(f) => files.push((id, f)),
                // An item whose ID cannot name a file counts as empty.
                Err(_) => {
                    self.counts.disk.insert(id, Counts::default());
                }
            }
        }
        if files.is_empty() {
            return;
        }
        self.counts.reading.extend(files.iter().map(|(id, _)| id.clone()));
        let read = cx.background_spawn(async move {
            files
                .into_iter()
                .map(|(id, f)| {
                    let r = f.read().map(|b| (count::count_document(&b.doc), b.invalid_utf8));
                    (id, r)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let counted = read.await;
            let _ = this.update(cx, |this, cx| this.counted(counted, cx));
        })
        .detach();
    }

    fn counted(&mut self, counted: Vec<(ItemId, io::Result<(Counts, bool)>)>, cx: &mut Context<Self>) {
        let repairs = self.project.repairs().len();
        for (id, r) in counted {
            self.counts.reading.remove(&id);
            let c = match r {
                Ok((c, invalid_utf8)) => {
                    self.project.body_loaded(&id, invalid_utf8);
                    c
                }
                // Unreadable now; opening it reports why.
                Err(e) => {
                    tracing::warn!(item = %id, error = %e, "could not read a document to count it");
                    Counts::default()
                }
            };
            self.counts.disk.insert(id, c);
        }
        self.counts.manuscript = None;
        if self.project.repairs().len() != repairs {
            cx.emit(ProjectEvent::Repaired);
        }
        cx.emit(ProjectEvent::Counted);
    }

    /// A document's counts: an open one's as it is now, recounting only
    /// paragraphs that changed; another's from its file once the background
    /// count has it (None until then).
    pub fn counts(&mut self, id: &str, cx: &App) -> Option<Counts> {
        if let Some(m) = self.docs.get(id) {
            let b = &m.read(cx).buffer;
            let slot = self.counts.open.entry(id.to_string()).or_default();
            if slot.version != Some(b.version) {
                slot.recount(b.doc());
                slot.version = Some(b.version);
            }
            return Some(slot.total);
        }
        self.counts.disk.get(id).copied()
    }

    /// The convention warnings in an open document (TA-13).
    pub fn warnings(&mut self, id: &str, cx: &App) -> usize {
        let Some(m) = self.docs.get(id) else { return 0 };
        let m = m.read(cx);
        if m.warn_closing.is_empty() {
            return 0;
        }
        let key = (m.buffer.version, m.warn_closing.clone());
        if let Some((k, n)) = self.counts.warnings.get(id)
            && *k == key
        {
            return *n;
        }
        let n = warnings::document_warnings(m.doc(), &m.warn_closing).len();
        self.counts.warnings.insert(id.to_string(), (key, n));
        n
    }

    /// The manuscript's count on the project's primary basis (TG-4). It is
    /// summed again only after an edit, a change to the tree or the project
    /// settings, or the arrival of background counts. While documents are
    /// still being counted it is the last complete total, or None before
    /// there is one.
    pub fn manuscript_count(&mut self, cx: &App) -> Option<usize> {
        if let Some(n) = self.counts.manuscript {
            return Some(n);
        }
        let basis = self.project.manifest().primary_count;
        let mut total = Some(0);
        for id in self.project.manuscript_documents() {
            match self.counts(&id, cx) {
                Some(c) => total = total.map(|t| t + c.primary(basis)),
                None => {
                    total = None;
                    break;
                }
            }
        }
        if total.is_some() {
            self.counts.manuscript = total;
            self.counts.last_manuscript = total;
        }
        total.or(self.counts.last_manuscript)
    }

    // ------------------------------------------------------------ export

    /// The documents of a subject to convert, in tree order (§3.4): each
    /// subject item, then its descendants that are included in export. Open
    /// documents are taken as they are now. Fails on the first one that cannot
    /// be read: a partial manuscript must not pass for a complete one.
    pub fn documents_of(&self, subject: &[ItemId], cx: &App) -> Result<Vec<(ItemId, Document)>, (ItemId, io::Error)> {
        let mut out = Vec::new();
        for s in subject {
            for id in self.project.subtree(s) {
                let Some(it) = self.project.item(&id) else { continue };
                if !it.kind.has_text() || (&id != s && !it.include_in_export) {
                    continue;
                }
                let doc = match self.docs.get(&id) {
                    Some(m) => {
                        let m = m.read(cx);
                        // TA-9: the unconfirmed indent is written blank.
                        let mut paras: Vec<Paragraph> = m.doc().paragraphs().iter().map(|p| (**p).clone()).collect();
                        for b in m.buffer.blank_on_save() {
                            if let Some(p) = paras.get_mut(b) {
                                *p = Paragraph::default();
                            }
                        }
                        Document::from_paragraphs(paras)
                    }
                    None => match self.project.read_body(&id) {
                        Ok(b) => b.doc,
                        Err(e) => return Err((id, e)),
                    },
                };
                out.push((id, doc));
            }
        }
        Ok(out)
    }
}

/// Counts kept between renders, so that a frame recounts nothing that did
/// not change.
#[derive(Default)]
struct CountCache {
    /// Documents not open, from their files.
    disk: HashMap<ItemId, Counts>,
    /// Documents being read for `disk` on the background executor.
    reading: HashSet<ItemId>,
    open: HashMap<ItemId, OpenCounts>,
    /// The manuscript total; None when it must be summed again.
    manuscript: Option<usize>,
    /// The last complete manuscript total, shown while one is being counted.
    last_manuscript: Option<usize>,
    /// Warnings by (buffer version, closing brackets watched).
    warnings: HashMap<ItemId, ((u64, Vec<char>), usize)>,
}

/// An open document's counts at a buffer version. Paragraphs are shared
/// between versions, so each is counted once per value.
#[derive(Default)]
struct OpenCounts {
    version: Option<u64>,
    total: Counts,
    paras: HashMap<usize, (Arc<Paragraph>, Counts)>,
}

impl OpenCounts {
    fn recount(&mut self, doc: &Document) {
        let mut old = std::mem::take(&mut self.paras);
        let mut total = Counts::default();
        for p in doc.paragraphs() {
            // The Arc is kept alongside, so its address is not reused while cached.
            let k = Arc::as_ptr(p) as usize;
            let c = match old.remove(&k) {
                Some((_, c)) => c,
                None => count::count_paragraph(p),
            };
            total.add(&c);
            self.paras.insert(k, (p.clone(), c));
        }
        self.total = total;
    }
}
