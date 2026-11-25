use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Subscription};

use ruqoku_core::count::{self, Counts};
use ruqoku_core::doc::{Document, ParaKey, Paragraph};
use ruqoku_core::project::{
    BodyFile, ItemId, Manifest, Outcome, Project, ReadError, Reason, Repair, Scan, Scanner, SnapshotInfo, SnapshotKind,
    StoreError, Text, TextKind, ValueKind, display_title,
};
use ruqoku_core::save_queue::SaveQueue;
use ruqoku_core::timestamp::{Day, Timestamp};
use ruqoku_core::warnings;
use ruqoku_core::watch::{Batch, FolderWatcher};
use ruqoku_editor::{DocConfig, DocEvent, DocModel, EditorConfig, FirstEditWatch, Translate};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectEvent {
    TextChanged(ItemId),
    Counted,
    Repaired,
    /// A document read in the background is open (SH-8): panes waiting for
    /// it show it. The error says why it could not be read.
    Loaded(ItemId, Option<String>),
    PlainChanged(ItemId, TextKind, String),
    PlainSaved(ItemId),
    SnapshotTaken(ItemId, SnapshotInfo),
}

pub enum DocState {
    Ready(Entity<DocModel>),
    /// Being read in the background; [`ProjectEvent::Loaded`] follows.
    Loading,
}

const KEEP_HIDDEN: usize = 8;

pub struct ProjectModel {
    project: Project,
    docs: HashMap<ItemId, Entity<DocModel>>,
    counts: CountCache,
    doc_subs: HashMap<ItemId, Subscription>,
    loading: HashMap<ItemId, u64>,
    next_load: u64,
    hidden: Vec<ItemId>,
    daily: Daily,
    watcher: Option<FolderWatcher>,
    scanning: bool,
    again: Batch,
    _subs: Vec<Subscription>,
}

struct Daily {
    day: Day,
    ends: i64,
    done: HashSet<ItemId>,
}

impl Daily {
    fn today() -> Daily {
        let (day, ends) = Timestamp::local_day();
        Daily { day, ends, done: HashSet::new() }
    }
}

impl EventEmitter<ProjectEvent> for ProjectModel {}

impl ProjectModel {
    pub fn new(project: Project, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe_global::<EditorConfig>(|this: &mut Self, cx| {
            this.sync_docs(cx);
            this.snapshot_settings(cx);
        })];
        let mut project = project;
        project.set_snapshot_limit(cx.global::<EditorConfig>().settings().snapshot_limit as usize);
        let root = project.root().to_path_buf();
        let start = cx.background_spawn(async move { FolderWatcher::start(&root) });
        cx.spawn(async move |this, cx| {
            let watcher = start.await;
            let watcher = watcher.inspect_err(|e| tracing::warn!(error = %e, "changes made outside Ruqoku will not be seen"));
            let _ = this.update(cx, |m, _| m.watcher = watcher.ok());
        })
        .detach();
        let mut m = ProjectModel {
            project,
            docs: HashMap::new(),
            counts: CountCache::default(),
            doc_subs: HashMap::new(),
            loading: HashMap::new(),
            next_load: 0,
            hidden: Vec::new(),
            daily: Daily::today(),
            watcher: None,
            scanning: false,
            again: Batch::default(),
            _subs: subs,
        };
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
    /// their new titles and configuration and every observer re-renders.
    /// Project settings change through [`Self::update_manifest`] instead.
    pub fn command<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        let before = self.project.revision();
        let r = f(&mut self.project);
        if self.project.revision() != before {
            self.sync_docs(cx);
            self.counts.manuscript = None;
            self.count_on_disk(cx);
            cx.notify();
        }
        r
    }

    /// Runs a command that writes texts, as [`Self::command`] does, and gives
    /// open documents the texts it wrote.
    pub fn command_with_texts(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Project) -> Result<Outcome, StoreError>,
    ) -> Result<Outcome, StoreError> {
        let r = self.command(cx, f);
        if let Ok(o) = &r {
            self.apply_texts(&o.texts, cx);
        }
        r
    }

    pub fn add_value(&mut self, kind: ValueKind, name: &str, color: &str, cx: &mut Context<Self>) -> String {
        self.values(cx, |p| p.add_value(kind, name, color))
    }

    /// Changes the project's labels, statuses or keywords (§7): those that
    /// change only the manifest leave the item revision as it was, so
    /// whoever shows them is told here.
    pub fn values<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        let r = self.command(cx, f);
        cx.notify();
        r
    }

    /// Deletes everything in the trash for good (TR-10), after the writer
    /// confirmed. Documents open from it are closed first, so that nothing
    /// writes their files again. Returns how many items went.
    pub fn empty_trash(&mut self, cx: &mut Context<Self>) -> usize {
        let trash = self.project.manifest().trash.clone();
        self.close_for_good(&[trash]);
        self.command(cx, |p| p.empty_trash())
    }

    /// Deletes items in the trash for good (§4.3), after the writer
    /// confirmed, closing documents open from them first as
    /// [`Self::empty_trash`] does. Returns how many items went.
    pub fn delete_from_trash(&mut self, ids: &[ItemId], cx: &mut Context<Self>) -> Result<usize, StoreError> {
        let trash = self.project.manifest().trash.clone();
        if ids.iter().any(|id| *id == trash || !self.project.in_trash(id)) {
            return Err(StoreError::NotInTrash);
        }
        self.close_for_good(ids);
        self.command(cx, |p| p.delete_from_trash(ids))
    }

    fn close_for_good(&mut self, ids: &[ItemId]) {
        for id in ids.iter().flat_map(|i| self.project.subtree(i)).collect::<Vec<_>>() {
            self.forget(&id);
        }
    }

    fn forget(&mut self, id: &ItemId) {
        self.docs.remove(id);
        self.doc_subs.remove(id);
        self.counts.open.remove(id);
        self.counts.disk.remove(id);
        self.hidden.retain(|h| h != id);
    }

    pub fn update_manifest(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Manifest)) {
        self.project.update_manifest(f);
        self.counts.manuscript = None;
        self.sync_docs(cx);
        cx.notify();
    }

    /// The document's buffer when it is open; otherwise it is read on the
    /// background executor and [`ProjectEvent::Loaded`] tells when it is,
    /// so a manuscript of hundreds of documents never stalls the interface.
    pub fn load_doc(&mut self, id: &ItemId, cx: &mut Context<Self>) -> DocState {
        if let Some(m) = self.docs.get(id) {
            return DocState::Ready(m.clone());
        }
        if !self.loading.contains_key(id) {
            self.next_load += 1;
            let token = self.next_load;
            self.loading.insert(id.clone(), token);
            let file = self.project.body_file(id);
            let read = cx.background_spawn(async move { file.read() });
            let item = id.clone();
            cx.spawn(async move |this, cx| {
                let r = read.await;
                let _ = this.update(cx, |this, cx| {
                    if this.loading.get(&item).copied() != Some(token) {
                        return;
                    }
                    this.loading.remove(&item);
                    let error = match r {
                        Ok(body) => {
                            if !this.docs.contains_key(&item) {
                                this.insert_doc(&item, body.doc, body.invalid_utf8, cx);
                            }
                            None
                        }
                        Err(e) => Some(e.message(cx.lang())),
                    };
                    cx.emit(ProjectEvent::Loaded(item, error));
                });
            })
            .detach();
        }
        DocState::Loading
    }

    fn insert_doc(&mut self, id: &ItemId, doc: Document, invalid_utf8: bool, cx: &mut Context<Self>) -> Entity<DocModel> {
        self.project.body_loaded(id, invalid_utf8);
        let config = self.config_for(id, cx);
        let title = self.title_of(id, cx);
        let sequence = self.project.sequence().clone();
        let model = cx.new(|_| DocModel::new(id.clone(), title, doc, invalid_utf8, config, sequence));
        let item = id.clone();
        let sub = cx.subscribe(&model, move |this: &mut Self, _, ev: &DocEvent, cx| match ev {
            DocEvent::FirstEdit(before) => this.first_edit(&item, before.clone(), cx),
            DocEvent::Edited(_) => {
                this.queue_text(&item, cx);
                this.counts.manuscript = None;
                cx.emit(ProjectEvent::TextChanged(item.clone()));
            }
            DocEvent::Reset(_) => {
                this.counts.manuscript = None;
                cx.emit(ProjectEvent::TextChanged(item.clone()));
            }
            DocEvent::Flush => this.project.queue().flush_soon(),
        });
        self.doc_subs.insert(id.clone(), sub);
        self.docs.insert(id.clone(), model.clone());
        self.watch_daily(id, &model, cx);
        model
    }

    /// The batch of outside changes gathered since the last (AS-11), with
    /// what scanning it needs, unless a scan is under way.
    pub fn take_batch(&mut self) -> Option<(Scanner, Batch)> {
        if self.scanning {
            return None;
        }
        let mut batch = std::mem::take(&mut self.again);
        if let Some(b) = self.watcher.as_ref().and_then(|w| w.take()) {
            batch.merge(b);
        }
        if batch.paths.is_empty() && !batch.everything {
            return None;
        }
        self.scanning = true;
        Some((self.project.scanner(), batch))
    }

    /// Looks at `path` with the next batch, changed or not.
    pub fn look_again(&mut self, path: std::path::PathBuf) {
        self.again.paths.insert(path);
    }

    /// Takes what a scan of a batch found. Items follow at once (AS-13).
    /// An open document with nothing pending reloads, its caret kept on the
    /// text both versions share; one in `composing` keeps its text, and its
    /// write is held as a conflict instead (AS-18, IM-10). Returns the
    /// repairs not reported before (AS-20).
    pub fn apply_scan(&mut self, scan: Scan, composing: &HashSet<ItemId>, cx: &mut Context<Self>) -> Vec<Repair> {
        self.scanning = false;
        let reported = self.project.repairs().len();
        let r = self.project.apply_scan(scan, cx.lang());
        for id in &r.removed {
            self.forget(id);
        }
        for t in &r.texts {
            match (&t.text, self.docs.get(&t.id).cloned()) {
                (Text::Body(doc), Some(m)) => {
                    if composing.contains(&t.id) {
                        continue;
                    }
                    self.project.take_reload(t);
                    self.project.body_loaded(&t.id, t.invalid_utf8);
                    let doc = doc.clone();
                    m.update(cx, |m, cx| m.reload(doc, t.invalid_utf8, cx));
                    tracing::info!(item = %t.id, "a document changed outside Ruqoku was reloaded");
                }
                (Text::Body(_), None) => {
                    self.counts.disk.remove(&t.id);
                }
                (Text::Plain(text), _) => {
                    self.project.take_reload(t);
                    cx.emit(ProjectEvent::PlainChanged(t.id.clone(), t.kind, text.clone()));
                }
            }
            self.counts.manuscript = None;
            cx.emit(ProjectEvent::TextChanged(t.id.clone()));
        }
        if r.tree {
            self.sync_docs(cx);
            self.counts.manuscript = None;
            cx.notify();
        }
        self.count_on_disk(cx);
        self.project.repairs()[reported..].to_vec()
    }

    pub fn has_unsaved_repairs(&self) -> bool {
        self.project.has_unsaved_repairs()
    }

    pub fn save_repairs(&mut self, cx: &mut Context<Self>) -> usize {
        let n = self.project.save_repairs();
        cx.notify();
        n
    }

    pub fn auto_snapshot(
        &mut self,
        id: &ItemId,
        before: &Document,
        reason: Reason,
        cx: &mut Context<Self>,
    ) -> SnapshotInfo {
        let title = self.project.item(id).map(|it| it.title.clone()).unwrap_or_default();
        let info = self.project.take_snapshot(id, before, SnapshotKind::Auto, &title, Some(reason));
        cx.emit(ProjectEvent::SnapshotTaken(id.clone(), info.clone()));
        info
    }

    fn snapshot_settings(&mut self, cx: &mut Context<Self>) {
        let limit = cx.global::<EditorConfig>().settings().snapshot_limit as usize;
        self.project.set_snapshot_limit(limit);
        let docs: Vec<_> = self.docs.iter().map(|(id, m)| (id.clone(), m.clone())).collect();
        for (id, m) in docs {
            self.watch_daily(&id, &m, cx);
        }
    }

    fn watch_daily(&self, id: &ItemId, m: &Entity<DocModel>, cx: &mut Context<Self>) {
        let on = cx.global::<EditorConfig>().settings().snapshot_daily;
        let watch = on.then(|| {
            if self.daily.done.contains(id) {
                FirstEditWatch::After(self.daily.ends)
            } else {
                FirstEditWatch::Immediately
            }
        });
        if m.read(cx).watching_first_edit() != watch {
            m.update(cx, |m, _| m.watch_first_edit(watch));
        }
    }

    fn new_day(&mut self, cx: &mut Context<Self>) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        if now >= self.daily.ends {
            self.daily = Daily::today();
            self.snapshot_settings(cx);
        }
    }

    fn first_edit(&mut self, id: &ItemId, before: Document, cx: &mut Context<Self>) {
        self.new_day(cx);
        let first = cx.global::<EditorConfig>().settings().snapshot_daily && self.daily.done.insert(id.clone());
        if let Some(m) = self.docs.get(id).cloned() {
            self.watch_daily(id, &m, cx);
        }
        if !first {
            return;
        }
        let (snaps, day) = (self.project.snapshots(id), self.daily.day);
        let taken = cx.background_spawn(async move { snaps.has_daily_on(day) });
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            if !taken.await {
                let _ = this.update(cx, |this, cx| this.auto_snapshot(&id, &before, Reason::Daily, cx));
            }
        })
        .detach();
    }

    /// Closes documents no pane shows, beyond the few most recently hidden
    /// (§20.6). Their text is already queued, and a later read sees it; their
    /// count moves to the counts of closed documents.
    pub fn retain_docs(&mut self, shown: &HashSet<ItemId>, cx: &mut Context<Self>) {
        self.hidden.retain(|id| !shown.contains(id) && self.docs.contains_key(id));
        let mut newly: Vec<ItemId> =
            self.docs.keys().filter(|id| !shown.contains(*id) && !self.hidden.contains(id)).cloned().collect();
        newly.sort();
        self.hidden.extend(newly);
        while self.hidden.len() > KEEP_HIDDEN {
            let id = self.hidden.remove(0);
            self.queue_text(&id, cx);
            if let Some(c) = self.counts(&id, cx) {
                self.counts.disk.insert(id.clone(), c);
            }
            self.counts.open.remove(&id);
            self.docs.remove(&id);
            self.doc_subs.remove(&id);
        }
    }

    fn open_texts(&self, cx: &App) -> HashMap<ItemId, Document> {
        self.docs.iter().map(|(id, m)| (id.clone(), m.read(cx).doc().clone())).collect()
    }

    /// Undoes or redoes the last tree command, comparing texts with the
    /// open documents rather than their files, and gives open documents the
    /// texts it wrote.
    pub fn undo_tree(&mut self, redo: bool, cx: &mut Context<Self>) -> Option<Result<Outcome, StoreError>> {
        let open = self.open_texts(cx);
        let current = move |id: &ItemId, kind: TextKind| match kind {
            TextKind::Body => open.get(id).map(|d| Text::Body(d.clone())),
            _ => None,
        };
        let r = self.command(cx, |p| if redo { p.redo_with(&current) } else { p.undo_with(&current) });
        if let Some(Ok(o)) = &r {
            self.apply_texts(&o.texts, cx);
        }
        r
    }

    /// Gives open documents the texts a command wrote: each starts a fresh
    /// history from it (ED-54). The files hold them already.
    pub fn apply_texts(&mut self, texts: &[(ItemId, TextKind, Text)], cx: &mut Context<Self>) {
        for (id, kind, text) in texts {
            if let Text::Plain(t) = text {
                cx.emit(ProjectEvent::PlainChanged(id.clone(), *kind, t.clone()));
            }
            if let (TextKind::Body, Text::Body(doc)) = (kind, text) {
                match self.docs.get(id) {
                    Some(m) => {
                        let doc = doc.clone();
                        m.update(cx, |m, cx| m.reset(doc, cx));
                    }
                    None if self.loading.remove(id).is_some() => {
                        self.insert_doc(id, doc.clone(), false, cx);
                        cx.emit(ProjectEvent::Loaded(id.clone(), None));
                    }
                    None => {}
                }
            }
            cx.emit(ProjectEvent::TextChanged(id.clone()));
        }
        cx.notify();
    }

    pub fn save_plain(&mut self, id: &ItemId, kind: TextKind, text: &str, cx: &mut Context<Self>) {
        self.project.save_plain(id, kind, text);
        cx.emit(ProjectEvent::PlainSaved(id.clone()));
    }

    /// The current text of a document: the open buffer, or its file.
    pub fn current_body(&self, id: &ItemId, cx: &App) -> Result<Document, ReadError> {
        match self.docs.get(id) {
            Some(m) => Ok(m.read(cx).doc().clone()),
            None => self.project.read_body(id).map(|b| b.doc),
        }
    }

    pub fn open_doc(&self, id: &ItemId) -> Option<&Entity<DocModel>> {
        self.docs.get(id)
    }

    pub fn open_items(&self) -> impl Iterator<Item = &ItemId> {
        self.docs.keys()
    }

    /// Queues an open document's text (AS-2). Its edit event does this too,
    /// but only once the current update ends: a composition committed just
    /// before a flush is queued here so that the flush includes it (AS-8).
    pub fn queue_text(&self, id: &ItemId, cx: &App) {
        let Some(m) = self.docs.get(id) else { return };
        let m = m.read(cx);
        if !m.buffer().is_read_only() {
            self.project.save_text(id, m.doc().clone(), m.buffer().blank_on_save());
        }
    }

    fn config_for(&self, id: &ItemId, cx: &App) -> DocConfig {
        let s = &cx.global::<EditorConfig>().settings().assists;
        let m = self.project.manifest();
        let indent = self.project.indent_enabled(id, s.indent_manuscript, s.indent_elsewhere);
        DocConfig {
            assist: s.config(indent),
            warn_closing: if s.warn_period && m.warn_period { s.closing_watched() } else { Vec::new() },
            indent_pasted: s.indent_pasted,
            sites: m.sites.clone(),
        }
    }

    fn title_of(&self, id: &ItemId, cx: &App) -> String {
        self.project.item(id).map(|it| display_title(it, cx.lang())).unwrap_or_default()
    }

    fn sync_docs(&mut self, cx: &mut Context<Self>) {
        let updates: Vec<_> =
            self.docs.iter().map(|(id, m)| (m.clone(), self.title_of(id, cx), self.config_for(id, cx))).collect();
        for (m, title, config) in updates {
            m.update(cx, |m, cx| {
                m.set_title(title, cx);
                m.set_config(config, cx);
            });
        }
    }

    fn count_on_disk(&mut self, cx: &mut Context<Self>) {
        let ids = self.project.manuscript_documents();
        self.count_files(ids, cx);
    }

    /// Counts documents that are not open in the background, beyond the
    /// manuscript: the inspector's counts with descendants (§4.6).
    pub fn ensure_counted(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let ids = ids.iter().filter(|id| self.project.is_document(id)).cloned().collect();
        self.count_files(ids, cx);
    }

    fn count_files(&mut self, ids: Vec<ItemId>, cx: &mut Context<Self>) {
        let mut files: Vec<(ItemId, BodyFile)> = Vec::new();
        for id in ids {
            if self.docs.contains_key(&id) || self.counts.disk.contains_key(&id) || self.counts.reading.contains(&id) {
                continue;
            }
            let file = self.project.body_file(&id);
            files.push((id, file));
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

    fn counted(&mut self, counted: Vec<(ItemId, Result<(Counts, bool), ReadError>)>, cx: &mut Context<Self>) {
        let repairs = self.project.repairs().len();
        for (id, r) in counted {
            self.counts.reading.remove(&id);
            let c = match r {
                Ok((c, invalid_utf8)) => {
                    self.project.body_loaded(&id, invalid_utf8);
                    c
                }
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
    pub fn counts(&mut self, id: &ItemId, cx: &App) -> Option<Counts> {
        if let Some(m) = self.docs.get(id) {
            let b = m.read(cx).buffer();
            let slot = self.counts.open.entry(id.clone()).or_default();
            if slot.version != Some(b.version()) {
                slot.recount(b.doc());
                slot.version = Some(b.version());
            }
            return Some(slot.total);
        }
        self.counts.disk.get(id).copied()
    }

    /// The convention warnings in an open document (TA-13).
    pub fn warnings(&mut self, id: &ItemId, cx: &App) -> usize {
        let Some(m) = self.docs.get(id) else { return 0 };
        let m = m.read(cx);
        let closing = &m.config().warn_closing;
        if closing.is_empty() {
            return 0;
        }
        if let Some(((v, c), n)) = self.counts.warnings.get(id)
            && *v == m.buffer().version()
            && c == closing
        {
            return *n;
        }
        let n = warnings::document_warnings(m.doc(), closing).len();
        self.counts.warnings.insert(id.clone(), ((m.buffer().version(), closing.clone()), n));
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

    /// The documents of a subject to convert, in tree order (§3.4): each
    /// subject item, then its descendants that are included in export. Open
    /// documents are taken as they are now. Fails on the first one that cannot
    /// be read: a partial manuscript must not pass for a complete one.
    pub fn documents_of(
        &self,
        subject: &[ItemId],
        cx: &App,
    ) -> Result<Vec<(ItemId, Document)>, (ItemId, ReadError)> {
        let mut out = Vec::new();
        for s in subject {
            for id in self.project.subtree(s) {
                let Some(it) = self.project.item(&id) else { continue };
                if !it.kind.has_text() || (&id != s && !it.include_in_export) {
                    continue;
                }
                match self.export_text(&id, cx).read() {
                    Ok(doc) => out.push((id, doc)),
                    Err(e) => return Err((id, e)),
                }
            }
        }
        Ok(out)
    }

    /// A document's text as export takes it, to read on any thread: an open
    /// one's as it is now, another's from its file.
    pub fn export_text(&self, id: &ItemId, cx: &App) -> ExportText {
        let Some(m) = self.docs.get(id) else { return ExportText::File(self.project.body_file(id)) };
        let m = m.read(cx);
        let mut paras: Vec<Paragraph> = m.doc().paragraphs().iter().map(|p| (**p).clone()).collect();
        for b in m.buffer().blank_on_save() {
            if let Some(p) = paras.get_mut(b) {
                *p = Paragraph::default();
            }
        }
        ExportText::Open(Document::from_paragraphs(paras))
    }
}

pub enum ExportText {
    Open(Document),
    File(BodyFile),
}

impl ExportText {
    pub fn read(self) -> Result<Document, ReadError> {
        match self {
            ExportText::Open(d) => Ok(d),
            ExportText::File(f) => f.read().map(|b| b.doc),
        }
    }
}

#[derive(Default)]
struct CountCache {
    disk: HashMap<ItemId, Counts>,
    reading: HashSet<ItemId>,
    open: HashMap<ItemId, OpenCounts>,
    manuscript: Option<usize>,
    last_manuscript: Option<usize>,
    warnings: HashMap<ItemId, ((u64, Vec<char>), usize)>,
}

#[derive(Default)]
struct OpenCounts {
    version: Option<u64>,
    total: Counts,
    paras: HashMap<ParaKey, Counts>,
}

impl OpenCounts {
    fn recount(&mut self, doc: &Document) {
        let mut old = std::mem::take(&mut self.paras);
        let mut total = Counts::default();
        for p in doc.paragraphs() {
            let k = ParaKey::new(p);
            let c = match old.remove(&k) {
                Some(c) => c,
                None => count::count_paragraph(p),
            };
            total.add(&c);
            self.paras.insert(k, c);
        }
        self.total = total;
    }
}
