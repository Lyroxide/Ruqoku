use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Subscription, Task};

use ruqoku_core::band::Lines;
use ruqoku_core::buffer::Delta;
use ruqoku_core::collections::{
    self, CollectionKind, CollectionRef, EvalData, EvalNeeds, RECENTLY_EDITED_LIMIT, Subject,
};
use ruqoku_core::comments::Comment;
use ruqoku_core::count::{self, Counts};
use ruqoku_core::doc::{Document, Paragraph};
use ruqoku_core::images::ImageError;
use ruqoku_core::names::NameIndex;
use ruqoku_core::project::backup::{BackupError, BackupSettings, Schedule, Source};
use ruqoku_core::project::{
    Body, BodyFile, CommentsFile, ImageRef, ItemId, ItemKind, Manifest, Outcome, PlainFile, Project, ReadError, Reason,
    Repair, Replacement, Scan, Scanner, Settled, SnapshotInfo, SnapshotKind, StoreError, Text, TextKind, ValueKind, WebPageRef,
    WritingMode, display_title,
};
use ruqoku_core::save_queue::{Accepted, ProjectRevision, SaveQueue, Version, WriteError};
use ruqoku_core::settings::AssistSettings;
use ruqoku_core::targets::{
    self, DocumentTarget, DualCount, DualUnsigned, ProjectTargets, SessionLedger, SessionTarget, Stats,
    TargetNoticeTracker,
};
use ruqoku_core::timestamp::{Day, Timestamp};
use ruqoku_core::warnings;
use ruqoku_core::watch::{Batch, FolderWatcher};
use ruqoku_core::web::{self, CaptureError, Captured, Fetch, FetchError, Limits, Response, Skipped, WebUrl};
use ruqoku_core::workspace::{SavedLayout, SavedLayouts};
use ruqoku_core::writing_history::{self, Segment, WritingHistory};
use ruqoku_editor::{DocConfig, DocEvent, DocModel, EditorConfig, EditorPaper, FirstEditWatch, Translate};

mod appearances;
mod notes;
mod paper;

use appearances::Appearances;
use notes::NoteIndex;
pub use notes::{LinkFrom, Planted};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReachedTarget {
    Manuscript(usize),
    Session(usize),
    Document { item: ItemId, target: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectEvent {
    TextChanged(ItemId),
    Counted,
    Repaired,
    /// A document read in the background is open: panes waiting for
    /// it show it. The error says why it could not be read.
    Loaded(ItemId, Option<String>),
    /// Several documents read in parallel finished loading in one batch.
    BatchLoaded(Vec<(ItemId, Option<String>)>),
    PlainChanged(ItemId, TextKind, String),
    PlainSaved(ItemId),
    CommentsChanged(ItemId),
    SnapshotTaken(ItemId, SnapshotInfo),
    TargetReached(ReachedTarget),
    /// A history line could not be written; it is tried again later. Sent
    /// once until an append succeeds.
    HistoryFailed(WriteError),
    BackupWarning(Option<String>),
    /// An image item's picture changed: relinked, undone, or its file changed
    /// outside Ruqoku. Viewers showing it read it again.
    PictureChanged(ItemId),
    /// A saved web page or PDF changed. Viewers showing it read it again.
    PageChanged(ItemId),
    /// A capture of a web page started.
    Capturing(ItemId),
    /// A capture of a web page ended, with what it came to. One whose item
    /// is gone by then ends with no event.
    Captured(ItemId, CaptureOutcome),
    /// A thumbnail asked for with [`ProjectModel::thumb`] is made, or could not be.
    ThumbnailDone(ItemId),
}

impl ProjectEvent {
    /// Whether it tells that the reading of document `id` is over.
    pub(crate) fn loaded(&self, id: &ItemId) -> bool {
        match self {
            ProjectEvent::Loaded(loaded, _) => loaded == id,
            ProjectEvent::BatchLoaded(items) => items.iter().any(|(loaded, _)| loaded == id),
            _ => false,
        }
    }
}

/// What a capture of a web page came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureOutcome {
    /// A copy was saved, with what was left out of it.
    Saved(Skipped),
    /// The page held too little to keep, and stays a bookmark.
    Bookmark,
    Failed(CaptureError),
}

/// Where captures and update checks fetch from. A global, so that tests
/// put a fake network in its place; without one, nothing can be reached.
#[derive(Clone)]
pub struct Network(pub Arc<dyn Fetch + Send + Sync>);

impl Global for Network {}

/// The network set as [`Network`], or one that reaches nothing.
pub fn network(cx: &App) -> Arc<dyn Fetch + Send + Sync> {
    cx.try_global::<Network>().map_or_else(|| Arc::new(Offline) as Arc<dyn Fetch + Send + Sync>, |n| n.0.clone())
}

/// The network when none is set: every page is out of reach.
struct Offline;

impl Fetch for Offline {
    fn get(&self, _: &WebUrl, _: u64, _: Instant) -> Result<Response, FetchError> {
        Err(FetchError::Connect)
    }
}

/// How many captures fetch at once; the rest wait their turn. Each holds a
/// background thread while it fetches.
const PARALLEL_CAPTURES: usize = 2;

/// The thumbnail of an image item for cards and the inspector.
#[derive(Clone, Debug, PartialEq)]
pub enum Thumb {
    /// Being made in the background.
    Pending,
    /// The cached PNG.
    Ready(PathBuf),
    /// The picture cannot be shown. Not tried again until it changes.
    Failed(ImageError),
}

/// The longer side of every thumbnail.
const THUMB_SIDE: u32 = 512;

pub enum DocState {
    Ready(Entity<DocModel>),
    /// Being read in the background; [`ProjectEvent::Loaded`] follows.
    Loading,
}

const KEEP_HIDDEN: usize = 8;
/// Soft raw-byte budget across hidden documents so switching among several
/// multi-million-character documents does not pin hundreds of megabytes.
const KEEP_HIDDEN_BYTES: usize = 8 * 1024 * 1024;
/// Always keep at least two recently hidden documents for instant back-and-forth switching.
const KEEP_HIDDEN_MIN: usize = 2;

/// How often the open segment is appended to the history while it changes.
const HISTORY_EVERY: Duration = Duration::from_secs(5 * 60);

pub struct ProjectModel {
    project: Project,
    /// The writing mode the book is bound for, as its workspace last drew it.
    binding: WritingMode,
    saved_layouts: Option<SavedLayouts>,
    pub(crate) paper: Entity<EditorPaper>,
    backdrop_load: Option<Task<()>>,
    pub(crate) backups: Source,
    daily_backup: Option<DailyBackup>,
    names: Arc<NameIndex>,
    docs: HashMap<ItemId, Entity<DocModel>>,
    /// What each open document's file has, or will once the queue is empty.
    in_file: HashMap<ItemId, InFile>,
    counts: CountCache,
    doc_subs: HashMap<ItemId, Subscription>,
    loading: HashMap<ItemId, u64>,
    next_load: u64,
    hidden: Vec<ItemId>,
    daily: Daily,
    session: SessionLedger,
    /// The manuscript total and the target as the open segment's last counted
    /// edit left them, for its history line.
    segment_figures: (Option<DualUnsigned>, Option<usize>),
    /// The session revision last handed to the history writer.
    history_revision: u64,
    /// History lines not yet known to be on disk, the newest of each session and day.
    history_unsaved: BTreeMap<(String, Day), Segment>,
    /// Whether the writer was told an append failed, since the last that succeeded.
    history_failed: bool,
    /// Appends run in order. A daily ZIP joins this same queue so it never
    /// reads half a history line, and closing waits for it too.
    history_write: Task<()>,
    notice_tracker: TargetNoticeTracker,
    manuscript_seeded: bool,
    watcher: Option<FolderWatcher>,
    scanning: bool,
    retry_tree: bool,
    again: Batch,
    search_results: Vec<ItemId>,
    pub(crate) search_history: crate::search::History,
    modified_times: HashMap<ItemId, Timestamp>,
    modified_seeded: bool,
    modified_scanning: bool,
    eval_gen: u64,
    manifest_gen: u64,
    doc_order: Option<(u64, Arc<[ItemId]>)>,
    rule_eval_cache: HashMap<String, RuleEvalEntry>,
    rule_eval_pending: HashMap<String, RuleKey>,
    appearances: Appearances,
    notes: NoteIndex,
    /// Thumbnails asked for, with the request that made each.
    thumbs: HashMap<ItemId, (u64, Thumb)>,
    /// Each image item's picture reference as last seen, to tell when it changes.
    pictures: HashMap<ItemId, Option<ImageRef>>,
    /// Saved pages as last seen. A PDF always uses the same file name.
    pages: HashMap<ItemId, Option<WebPageRef>>,
    /// Reference items whose files changed outside Ruqoku, told
    /// once the scan is applied.
    touched: HashSet<ItemId>,
    /// The captures asked for and not ended, each with the flag that
    /// cancels it.
    captures: HashMap<ItemId, Arc<AtomicBool>>,
    /// Captures waiting for one of the [`PARALLEL_CAPTURES`] turns.
    waiting: VecDeque<(ItemId, Arc<AtomicBool>)>,
    /// Captures fetching, cancelled ones included until they stop.
    fetching: usize,
    /// What the save queue had noted when the last batch was taken: a path
    /// noted later was written by Ruqoku.
    batch_epoch: u64,
    _subs: Vec<Subscription>,
}

struct RuleEvalEntry {
    key: RuleKey,
    items: Vec<ItemId>,
}

type RuleKey = (u64, u64, u64);

/// The version of an open document's text, and the paragraphs that are
/// written blank.
type InFile = (u64, Vec<usize>);

struct Daily {
    day: Day,
    ends: i64,
    done: HashSet<ItemId>,
}

enum DailyBackup {
    Writing { config: BackupSettings, cancelled: Arc<AtomicBool> },
    Saved { folder: PathBuf, day: Day },
    Failed { folder: PathBuf, revision: ProjectRevision },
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
        let subs = vec![
            cx.observe_global::<EditorConfig>(|this: &mut Self, cx| {
                this.project.set_template_language(cx.lang());
                this.sync_docs(cx);
                this.snapshot_settings(cx);
                let setting = cx.global::<EditorConfig>().settings().backups.get(this.backups.key());
                match &this.daily_backup {
                    Some(DailyBackup::Writing { config, cancelled }) if setting != Some(config) => {
                        cancelled.store(true, Ordering::Relaxed);
                        cx.emit(ProjectEvent::BackupWarning(None));
                    }
                    Some(DailyBackup::Failed { folder, .. })
                        if !setting.is_some_and(|b| b.schedule == Schedule::Daily && b.folder == *folder) =>
                    {
                        this.daily_backup = None;
                        cx.emit(ProjectEvent::BackupWarning(None));
                    }
                    _ => {}
                }
            }),
            cx.on_release(|this: &mut Self, _| this.cancel_captures()),
        ];
        let (snapshot_limit, day_start_hour) = {
            let s = cx.global::<EditorConfig>().settings();
            (s.snapshot_limit as usize, s.day_start_hour)
        };
        let mut project = project;
        project.set_template_language(cx.lang());
        project.set_snapshot_limit(snapshot_limit);
        let root = project.root().to_path_buf();
        let start = cx.background_spawn(async move { FolderWatcher::start(&root) });
        cx.spawn(async move |this, cx| {
            let watcher = start.await;
            let watcher = watcher.inspect_err(|e| tracing::warn!(error = %e, "changes made outside Ruqoku will not be seen"));
            let _ = this.update(cx, |m, _| m.watcher = watcher.ok());
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(HISTORY_EVERY).await;
                if this.update(cx, |m, cx| m.record_history(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let now = Timestamp::now();
        let today = targets::history_day(now, day_start_hour);
        let mut m = ProjectModel {
            names: Arc::new(NameIndex::build(&project)),
            binding: project.manifest().default_mode,
            saved_layouts: Self::read_layouts(&project),
            backups: Source::new(&project),
            daily_backup: None,
            project,
            paper: cx.new(paper::new),
            backdrop_load: None,
            docs: HashMap::new(),
            in_file: HashMap::new(),
            counts: CountCache::default(),
            doc_subs: HashMap::new(),
            loading: HashMap::new(),
            next_load: 0,
            hidden: Vec::new(),
            daily: Daily::today(),
            session: SessionLedger::new(today, now.datetime().unix_timestamp()),
            segment_figures: (None, None),
            history_revision: 0,
            history_unsaved: BTreeMap::new(),
            history_failed: false,
            history_write: Task::ready(()),
            notice_tracker: TargetNoticeTracker::default(),
            manuscript_seeded: false,
            watcher: None,
            scanning: false,
            retry_tree: false,
            again: Batch::default(),
            search_results: Vec::new(),
            search_history: Default::default(),
            modified_times: HashMap::new(),
            modified_seeded: false,
            modified_scanning: false,
            eval_gen: 0,
            manifest_gen: 0,
            doc_order: None,
            rule_eval_cache: HashMap::new(),
            rule_eval_pending: HashMap::new(),
            appearances: Appearances::default(),
            notes: NoteIndex::default(),
            thumbs: HashMap::new(),
            pictures: HashMap::new(),
            pages: HashMap::new(),
            touched: HashSet::new(),
            captures: HashMap::new(),
            waiting: VecDeque::new(),
            fetching: 0,
            batch_epoch: 0,
            _subs: subs,
        };
        m.sync_paper(cx);
        m.pictures = picture_refs(&m.project);
        m.pages = page_refs(&m.project);
        m.batch_epoch = m.project.queue().fingerprints().epoch();
        // Defer disk counting by one turn so Workspace::new restores panes first,
        // preventing restored documents from being read and parsed twice concurrently.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                this.count_on_disk(cx);
                if this.counts.reading.is_empty() {
                    let _ = this.manuscript_stats(cx);
                }
            });
        })
        .detach();
        m.count_earlier_sessions(today, cx);
        m
    }

    /// Adds what the day's earlier sessions wrote in the manuscript, read
    /// from the history in the background, to the day's figure, so
    /// the daily amount holds across sessions.
    fn count_earlier_sessions(&mut self, today: Day, cx: &mut Context<Self>) {
        let root = self.project.root().to_path_buf();
        let session = self.session.session_id().to_string();
        let read = cx.background_spawn(async move {
            let mut net = DualCount::ZERO;
            for s in writing_history::read(&root).into_iter().filter(|s| s.day == today && s.session != session) {
                net.add(s.manuscript_net);
            }
            net
        });
        cx.spawn(async move |this, cx| {
            let net = read.await;
            let _ = this.update(cx, |m, cx| {
                m.session.add_day_net(today, net);
                m.reseed_project_targets(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The writing mode the book is bound for: at the right for 縦, at the
    /// left for 横.
    pub(crate) fn binding(&self) -> WritingMode {
        self.binding
    }

    /// Takes the binding a workspace is about to draw. Nothing drawn in this
    /// frame can be told to draw again, so its boards are told after it.
    pub(crate) fn bind(&mut self, mode: WritingMode, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.binding, mode) != mode {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |_, cx| cx.notify()));
        }
    }

    fn read_layouts(project: &Project) -> Option<SavedLayouts> {
        project.load_layouts().inspect_err(|e| tracing::warn!(error = %e, "reading layouts")).ok()
    }

    /// An unreadable file is not an empty list: never write over it.
    pub(crate) fn saved_layouts(&self) -> Option<&SavedLayouts> {
        self.saved_layouts.as_ref()
    }

    pub(crate) fn set_layout(&mut self, name: &str, layout: Option<SavedLayout>) {
        let Some(layouts) = &mut self.saved_layouts else { return };
        if let Some(layout) = layout {
            layouts.insert(name.to_owned(), layout);
        } else {
            layouts.remove(name);
        }
        self.project.save_layouts(layouts);
    }

    pub fn queue(&self) -> &Arc<SaveQueue> {
        self.project.queue()
    }

    /// The names of the project's name pages. Observers see a new index
    /// once a change gives other names, and the same one otherwise.
    pub fn names(&self) -> &Arc<NameIndex> {
        &self.names
    }

    fn rebuild_names(&mut self) {
        if let Some(index) = self.names.rebuild_if_changed(&self.project) {
            self.names = Arc::new(index);
        }
    }

    /// Runs commands on the item store (create, rename, move, trash,
    /// restore, metadata, undo, redo). When items changed, open documents take
    /// their new titles and configuration and every observer re-renders.
    /// Project settings change through [`Self::update_manifest`] instead.
    pub fn command<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        let before = self.project.revision();
        let r = f(&mut self.project);
        if self.project.revision() != before {
            self.check_files(cx);
            self.sync_modified_after_tree_change();
            self.rebuild_names();
            self.sync_docs(cx);
            self.counts.manuscript_stats = None;
            self.count_on_disk(cx);
            self.reseed_doc_targets(cx);
            self.reseed_manuscript_if_complete(cx);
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

    /// The id of the keyword called `name`, added in a fresh colour when
    /// there is none.
    pub fn keyword_named(&mut self, name: &str, cx: &mut Context<Self>) -> String {
        let manifest = self.project.manifest();
        if let Some(id) = manifest.value_named(ValueKind::Keyword, name) {
            return id.to_string();
        }
        let color = manifest.fresh_color(ValueKind::Keyword);
        self.add_value(ValueKind::Keyword, name, color, cx)
    }

    /// Changes the project's labels, statuses or keywords: those that
    /// change only the manifest leave the item revision as it was, so
    /// whoever shows them is told here.
    pub fn values<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        let r = self.command(cx, f);
        cx.notify();
        r
    }

    /// Deletes for good what the writer confirmed: `ids` in the trash, or all
    /// of it, for which `Project::trash_plan` gave `confirmed`. It refuses
    /// when other items would go by now. Documents open from them are closed
    /// first, so that nothing writes their files again. Returns how many
    /// items went.
    pub fn delete_planned(
        &mut self,
        ids: Option<&[ItemId]>,
        confirmed: &[ItemId],
        cx: &mut Context<Self>,
    ) -> Result<usize, StoreError> {
        if self.project.trash_plan(ids)? != confirmed {
            return Err(StoreError::Changed);
        }
        for id in confirmed {
            self.forget(id);
        }
        self.command(cx, |p| p.delete_planned(ids, confirmed))
    }

    fn forget(&mut self, id: &ItemId) {
        self.docs.remove(id);
        self.in_file.remove(id);
        self.doc_subs.remove(id);
        self.counts.open.remove(id);
        self.counts.warnings.remove(id);
        self.counts.disk.remove(id);
        self.hidden.retain(|h| h != id);
        self.modified_times.remove(id);
        self.search_results.retain(|s| s != id);
        self.forget_cast(id);
        self.forget_notes(id);
        self.eval_gen += 1;
        self.manifest_gen += 1;
    }

    pub fn update_manifest(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Manifest)) {
        self.project.update_manifest(f);
        self.sync_paper(cx);
        self.counts.manuscript_stats = None;
        self.eval_gen += 1;
        self.manifest_gen += 1;
        self.sync_docs(cx);
        self.reseed_doc_targets(cx);
        self.reseed_project_targets(cx);
        cx.notify();
    }

    pub fn update_targets(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ProjectTargets)) {
        self.project.update_manifest(|m| f(&mut m.targets));
        self.reseed_project_targets(cx);
        cx.notify();
    }

    pub fn session(&self) -> &SessionLedger {
        &self.session
    }

    pub fn session_count(&self) -> i64 {
        let basis = self.project.manifest().primary_count;
        self.session.manuscript_net().primary(basis)
    }

    pub fn remaining_writing_days(&self, cx: &App) -> Option<usize> {
        let day_start = cx.global::<EditorConfig>().settings().day_start_hour;
        let today = targets::history_day(Timestamp::now(), day_start);
        self.project.manifest().targets.remaining_writing_days(today)
    }

    /// The daily amount, figured from the manuscript as the writing day
    /// began, so it holds all day.
    pub fn daily_needed(&mut self, cx: &App) -> Option<usize> {
        let day_start = cx.global::<EditorConfig>().settings().day_start_hour;
        let today = targets::history_day(Timestamp::now(), day_start);
        self.daily_needed_on(today, cx)
    }

    /// The daily amount for the session's current history day `day`.
    fn daily_needed_on(&mut self, day: Day, cx: &App) -> Option<usize> {
        let current = self.manuscript_count(cx)?;
        let basis = self.project.manifest().primary_count;
        let day_begun = (current as i64 - self.session.day_net().primary(basis)).max(0) as usize;
        self.project.manifest().targets.daily_needed(day_begun, day)
    }

    pub fn effective_session_target(&mut self, cx: &App) -> Option<usize> {
        match self.project.manifest().targets.session? {
            SessionTarget::Fixed(n) => Some(n.get()),
            SessionTarget::Daily => self.daily_needed(cx),
        }
    }

    pub fn reset_session(&mut self, cx: &mut Context<Self>) {
        self.record_history(cx);
        let day_start = cx.global::<EditorConfig>().settings().day_start_hour;
        let now = Timestamp::now();
        let today = targets::history_day(now, day_start);
        self.session.reset(today, now.datetime().unix_timestamp());
        self.notice_tracker.reset_session();
        cx.notify();
    }

    pub fn check_day_rollover(&mut self, now: Timestamp, cx: &mut Context<Self>) -> bool {
        let (day_start, restart) = {
            let s = cx.global::<EditorConfig>().settings();
            (s.day_start_hour, s.restart_session_on_day_change)
        };
        let today = targets::history_day(now, day_start);
        if today == self.session.day() {
            return false;
        }
        self.record_history(cx);
        let restarted = self.session.maybe_rollover(today, restart, targets::history_day_start(today, day_start));
        if restarted {
            self.notice_tracker.reset_session();
        } else {
            // The daily amount changed with the day: one the kept session already meets is no crossing.
            let target = self.effective_session_target(cx).filter(|&t| t > 0);
            self.notice_tracker.seed_session(self.session_count(), target);
        }
        cx.notify();
        restarted
    }

    /// The manuscript total now, and the target in force on the session's
    /// day: the session target, else the daily amount.
    fn figures_now(&mut self, cx: &App) -> (Option<DualUnsigned>, Option<usize>) {
        let day = self.session.day();
        let target = match self.project.manifest().targets.session {
            Some(SessionTarget::Fixed(n)) => Some(n.get()),
            _ => self.daily_needed_on(day, cx),
        };
        let total = self
            .manuscript_stats(cx)
            .map(|s| DualUnsigned { no_whitespace: s.counts.no_whitespace, all: s.counts.all });
        (total, target.filter(|&t| t > 0))
    }

    /// The open segment as a history line. Like its end, its figures are
    /// those of its last counted edit.
    fn history_segment(&self) -> Option<Segment> {
        let (total, target) = self.segment_figures;
        self.session.segment(total, target)
    }

    /// Appends the open segment to the history if it changed since the last
    /// append, with the lines earlier appends could not write, on
    /// the background executor.
    pub fn record_history(&mut self, cx: &mut Context<Self>) {
        let revision = self.session.revision();
        if revision != self.history_revision {
            self.history_revision = revision;
            if let Some(s) = self.history_segment() {
                self.history_unsaved.insert((s.session.clone(), s.day), s);
            }
        }
        if self.history_unsaved.is_empty() {
            return;
        }
        let root = self.project.root().to_path_buf();
        let previous = std::mem::replace(&mut self.history_write, Task::ready(()));
        self.history_write = cx.spawn(async move |this, cx| {
            previous.await;
            let Ok(lines) = this.read_with(cx, |m, _| m.history_unsaved.values().cloned().collect::<Vec<_>>()) else {
                return;
            };
            if lines.is_empty() {
                return;
            }
            let written = cx
                .background_spawn(async move {
                    lines.into_iter().map(|s| (writing_history::append(&root, &s), s)).collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |m, cx| m.history_written(written, cx));
        });
    }

    /// Forgets the lines now on disk unless a newer one replaced them, and
    /// tells the writer when lines could not be written, once until an
    /// append succeeds.
    fn history_written(&mut self, written: Vec<(Result<(), WriteError>, Segment)>, cx: &mut Context<Self>) {
        let mut failed = None;
        for (r, s) in written {
            match r {
                Ok(()) => {
                    let key = (s.session.clone(), s.day);
                    if self.history_unsaved.get(&key) == Some(&s) {
                        self.history_unsaved.remove(&key);
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "could not write the writing history");
                    failed = Some(e);
                }
            }
        }
        let told = std::mem::replace(&mut self.history_failed, failed.is_some());
        if let Some(e) = failed
            && !told
        {
            cx.emit(ProjectEvent::HistoryFailed(e));
        }
    }

    /// Appends the open segment as it is now, and resolves once the appends
    /// under way are done, for closing the project to wait for.
    /// Appends after it still follow them, should the close be called off.
    pub fn finish_history(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.record_history(cx);
        // The receiver wakes once the sender is gone: when the appends end,
        // or when they are dropped with the project.
        let (set, done) = async_channel::bounded::<()>(1);
        let previous = std::mem::replace(&mut self.history_write, Task::ready(()));
        self.history_write = cx.spawn(async move |_, _| {
            previous.await;
            drop(set);
        });
        cx.background_spawn(async move {
            let _ = done.recv().await;
        })
    }

    /// A failed attempt can be retried on the next save or on close, not
    /// every time the workspace checks the queue.
    pub(crate) fn daily_due<'a>(
        &self,
        closing: bool,
        cx: &'a App,
    ) -> Option<(&'a BackupSettings, Timestamp, ProjectRevision)> {
        let config = cx.global::<EditorConfig>().settings().backups.get(self.backups.key())?;
        if config.schedule != Schedule::Daily || matches!(self.daily_backup, Some(DailyBackup::Writing { .. })) {
            return None;
        }
        let now = Timestamp::now();
        let today = now.local_date();
        if let Some(DailyBackup::Saved { folder, day }) = &self.daily_backup
            && *day == today
            && *folder == config.folder
        {
            return None;
        }
        let saved = self.queue().saved_revision().filter(|r| r.saved_on(today))?;
        if !closing
            && let Some(DailyBackup::Failed { folder, revision }) = &self.daily_backup
            && *revision == saved
            && *folder == config.folder
        {
            return None;
        }
        Some((config, now, saved))
    }

    pub(crate) fn start_daily_backup(&mut self, cx: &mut Context<Self>) {
        let Some((config, now, revision)) = self.daily_due(false, cx) else { return };
        let config = config.clone();
        let source = self.backups.clone();
        let queue = self.queue().clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.daily_backup = Some(DailyBackup::Writing { config: config.clone(), cancelled: cancelled.clone() });
        self.record_history(cx);
        let previous = std::mem::replace(&mut self.history_write, Task::ready(()));
        self.history_write = cx.spawn(async move |this, cx| {
            previous.await;
            let folder = config.folder.clone();
            let result = cx
                .background_spawn(async move {
                    if cancelled.load(Ordering::Relaxed) || queue.saved_revision() != Some(revision) {
                        return Err(BackupError::Changed);
                    }
                    source.write_at(&config, now, || !cancelled.load(Ordering::Relaxed))
                })
                .await;
            let _ = this.update(cx, |m, cx| {
                if let Some(DailyBackup::Writing { cancelled, .. }) = &m.daily_backup
                    && cancelled.load(Ordering::Relaxed)
                {
                    m.daily_backup = None;
                    return;
                }
                let message = match result {
                    Ok(saved) => {
                        m.daily_backup = Some(DailyBackup::Saved { folder, day: now.local_date() });
                        saved.cleanup_error.map(|e| format!("{} {e}", cx.t("backup.cleanup")))
                    }
                    Err(BackupError::Changed) => {
                        m.daily_backup = None;
                        return;
                    }
                    Err(e) => {
                        m.daily_backup = Some(DailyBackup::Failed { folder, revision });
                        Some(cx.lang().t_args("backup.daily_failed", &[("error", &e.message(cx.lang()))]))
                    }
                };
                cx.emit(ProjectEvent::BackupWarning(message));
            });
        });
    }

    /// The writing history, read on the background executor, with
    /// the lines not yet on disk and the open segment as it is now in place
    /// of their last lines.
    pub fn writing_history(&mut self, cx: &mut Context<Self>) -> Task<WritingHistory> {
        let newer: Vec<Segment> = self.history_unsaved.values().cloned().chain(self.history_segment()).collect();
        let root = self.project.root().to_path_buf();
        cx.background_spawn(async move { WritingHistory::new(writing_history::read(&root).into_iter().chain(newer)) })
    }

    fn reseed_doc_target(&mut self, id: &ItemId, cx: &App) {
        let basis = self.project.manifest().primary_count;
        let target = self.project.item(id).and_then(|it| it.target).map(DocumentTarget::chars);
        if let Some(c) = self.counts(id, cx) {
            self.notice_tracker.seed_doc(id, c.primary(basis), target);
        }
    }

    fn reseed_doc_targets(&mut self, cx: &App) {
        let ids: Vec<ItemId> = self.docs.keys().cloned().collect();
        for id in ids {
            self.reseed_doc_target(&id, cx);
        }
    }

    fn reseed_manuscript_if_complete(&mut self, cx: &App) {
        if self.manuscript_seeded
            && let Some(ms_count) = self.manuscript_count(cx)
        {
            let target = self.project.manifest().targets.manuscript.map(NonZeroUsize::get);
            self.notice_tracker.seed_manuscript(ms_count, target);
        }
    }

    fn reseed_project_targets(&mut self, cx: &App) {
        self.reseed_manuscript_if_complete(cx);
        let sess_target = self.effective_session_target(cx).filter(|&t| t > 0);
        let sess_count = self.session_count();
        self.notice_tracker.seed_session(sess_count, sess_target);
    }

    /// The document's buffer when it is open; otherwise it is read on the
    /// background executor and [`ProjectEvent::Loaded`] tells when it is,
    /// so a manuscript of hundreds of documents never stalls the interface.
    pub fn load_doc(&mut self, id: &ItemId, cx: &mut Context<Self>) -> DocState {
        self.load_docs(std::slice::from_ref(id), cx).pop().map_or(DocState::Loading, |(_, state)| state)
    }

    /// Loads many documents in parallel on the background executor (used by the
    /// Continuous view), inserting all loaded models in one UI update and
    /// emitting a single [`ProjectEvent::BatchLoaded`]. A lone document read
    /// is told by [`ProjectEvent::Loaded`].
    pub fn load_docs(&mut self, ids: &[ItemId], cx: &mut Context<Self>) -> Vec<(ItemId, DocState)> {
        let mut out = Vec::with_capacity(ids.len());
        let mut to_read = Vec::new();
        for id in ids {
            if let Some(m) = self.docs.get(id) {
                out.push((id.clone(), DocState::Ready(m.clone())));
                continue;
            }
            if !self.loading.contains_key(id) {
                self.next_load += 1;
                let token = self.next_load;
                self.loading.insert(id.clone(), token);
                to_read.push(DocFiles {
                    id: id.clone(),
                    token,
                    body: self.project.body_file(id),
                    comments: self.project.comments_file(id),
                    checks: self.config_for(id, cx).checks,
                    in_manuscript: self.project.in_manuscript(id),
                });
            }
            out.push((id.clone(), DocState::Loading));
        }
        if to_read.len() == 1 {
            let files = to_read.pop().unwrap();
            let read = cx.background_spawn(async move { files.read() });
            cx.spawn(async move |this, cx| {
                let (item, token, r) = read.await;
                let _ = this.update(cx, |this, cx| {
                    let repairs = this.project.repairs().len();
                    let Some(error) = this.take_loaded(&item, token, r, cx) else { return };
                    if this.project.repairs().len() != repairs {
                        cx.emit(ProjectEvent::Repaired);
                    }
                    cx.emit(ProjectEvent::Loaded(item, error));
                });
            })
            .detach();
        } else if to_read.len() > 1 {
            let read = cx.background_spawn(async move { par_map(to_read, DocFiles::read) });
            cx.spawn(async move |this, cx| {
                let results = read.await;
                let _ = this.update(cx, |this, cx| {
                    let repairs = this.project.repairs().len();
                    let mut done = Vec::with_capacity(results.len());
                    for (item, token, r) in results {
                        if let Some(error) = this.take_loaded(&item, token, r, cx) {
                            done.push((item, error));
                        }
                    }
                    if this.project.repairs().len() != repairs {
                        cx.emit(ProjectEvent::Repaired);
                    }
                    if !done.is_empty() {
                        cx.emit(ProjectEvent::BatchLoaded(done));
                    }
                });
            })
            .detach();
        }
        out
    }

    /// Takes in a document read under `token`, unless a later read of it
    /// replaced that one: then `None`, else the read's error, if any.
    fn take_loaded(
        &mut self,
        item: &ItemId,
        token: u64,
        r: Result<LoadedDoc, ReadError>,
        cx: &mut Context<Self>,
    ) -> Option<Option<String>> {
        if self.loading.get(item).copied() != Some(token) {
            return None;
        }
        self.loading.remove(item);
        let LoadedDoc { body: (body, version), comments: (comments, of), reckoned } = match r {
            Ok(loaded) => loaded,
            Err(e) => return Some(Some(e.message(cx.lang()))),
        };
        if self.docs.contains_key(item) {
            return Some(None);
        }
        // The others of a batch take their time, and either file can be
        // another by now. A document shown as it was would be saved over it.
        let current = self.take_body(item, &version, cx)
            && match of {
                Some(of) => self.take_comments(item, &of, cx),
                // They were damaged when read, and may be whole since.
                None => self.project.comments_file(item).is_damaged(),
            };
        if !current {
            self.load_docs(std::slice::from_ref(item), cx);
            return None;
        }
        self.insert_doc(item, body.doc, body.invalid_utf8, comments, Some(reckoned), cx);
        Some(None)
    }

    /// Takes a body read in the background, to show, count or change it.
    /// False when it is out of date: then it has to be read again. One that
    /// another program wrote is told of, as a rescan would have. Of an open
    /// document only a rescan can take another version, as it shows it too.
    pub(crate) fn take_body(&mut self, id: &ItemId, version: &Version, cx: &mut Context<Self>) -> bool {
        if self.docs.contains_key(id) {
            return self.project.queue().knows(version);
        }
        let taken = self.project.queue().accept(version);
        if taken == Accepted::New {
            self.closed_body_changed(id, cx);
        }
        taken != Accepted::Stale
    }

    /// [`Self::take_body`] for a synopsis or notes.
    pub(crate) fn take_plain(
        &mut self,
        id: &ItemId,
        kind: TextKind,
        text: &str,
        version: &Version,
        cx: &mut Context<Self>,
    ) -> bool {
        let taken = self.project.queue().accept(version);
        if taken == Accepted::New {
            self.touch_modified(id);
            cx.emit(ProjectEvent::PlainChanged(id.clone(), kind, text.to_owned()));
            cx.emit(ProjectEvent::TextChanged(id.clone()));
        }
        taken != Accepted::Stale
    }

    /// [`Self::take_body`] for revision notes.
    fn take_comments(&mut self, id: &ItemId, version: &Version, cx: &mut Context<Self>) -> bool {
        let taken = self.project.queue().accept(version);
        if taken == Accepted::New {
            self.notes_changed(id, cx);
            cx.emit(ProjectEvent::CommentsChanged(id.clone()));
        }
        taken != Accepted::Stale
    }

    /// Another program changed the text of a document that is not open.
    fn closed_body_changed(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.counts.disk.remove(id);
        self.counts.manuscript_stats = None;
        self.body_changed(id, cx);
        self.touch_modified(id);
        cx.emit(ProjectEvent::TextChanged(id.clone()));
    }

    fn insert_doc(
        &mut self,
        id: &ItemId,
        doc: Document,
        invalid_utf8: bool,
        comments: Vec<Comment>,
        reckoned: Option<Reckoned>,
        cx: &mut Context<Self>,
    ) -> Entity<DocModel> {
        self.project.body_loaded(id, invalid_utf8);
        let config = self.config_for(id, cx);
        let title = self.title_of(id, cx);
        let sequence = self.project.sequence().clone();
        let checks = config.checks.clone();
        let model = cx.new(|_| DocModel::new(id.clone(), title, doc, invalid_utf8, config, sequence).with_comments(comments));
        let locked = self.project.is_locked(id);
        model.update(cx, |m, cx| m.set_locked(locked, cx));
        let version = model.read(cx).buffer().version();
        if let Some(Reckoned { counts, warnings, lines }) = reckoned {
            if counts.version == Some(version) {
                self.counts.open.insert(id.clone(), counts);
            }
            // The checks may be others by now.
            if let Some(w) = warnings.filter(|w| w.version == version && w.checks == checks) {
                self.counts.warnings.insert(id.clone(), w);
            }
            if let Some(lines) = lines {
                self.seed_open_lines(id, lines, version);
            }
        }
        // The manuscript's total may have been added up from another count.
        if self.counts.open.get(id).map(|open| open.total) != self.counts.disk.get(id).copied() {
            self.counts.manuscript_stats = None;
        }
        let item = id.clone();
        let sub = cx.subscribe(&model, move |this: &mut Self, model, ev: &DocEvent, cx| match ev {
            DocEvent::FirstEdit(before) => this.first_edit(&item, before.clone(), cx),
            DocEvent::Edited(delta) => this.on_doc_edited(&item, delta, cx),
            DocEvent::Reset(_) => {
                this.counts.manuscript_stats = None;
                this.touch_modified(&item);
                this.reseed_doc_target(&item, cx);
                this.reseed_manuscript_if_complete(cx);
                this.body_changed(&item, cx);
                cx.emit(ProjectEvent::TextChanged(item.clone()));
            }
            DocEvent::CommentsChanged => {
                this.project.save_comments(&item, model.read(cx).comments());
                this.notes_changed(&item, cx);
                cx.emit(ProjectEvent::CommentsChanged(item.clone()));
            }
            DocEvent::Flush => this.project.queue().flush_soon(),
        });
        self.doc_subs.insert(id.clone(), sub);
        self.docs.insert(id.clone(), model.clone());
        self.note_in_file(id, cx);
        self.reseed_doc_target(id, cx);
        self.watch_daily(id, &model, cx);
        model
    }

    fn on_doc_edited(&mut self, item: &ItemId, delta: &Arc<Delta>, cx: &mut Context<Self>) {
        self.queue_text(item, cx);
        let in_manuscript = self.project.in_manuscript(item)
            && self.project.item(item).is_some_and(|i| i.include_in_export);
        if let Some(m) = self.docs.get(item) {
            let m = m.read(cx);
            let version = m.buffer().version();
            let doc = m.doc();
            let slot = self.counts.open.entry(item.clone()).or_default();
            let diff = slot.sync_with_delta(doc, delta, version);
            if in_manuscript {
                if let (Some(stats), Some((old_c, new_c))) = (&mut self.counts.manuscript_stats, diff) {
                    stats.counts.no_whitespace = stats.counts.no_whitespace + new_c.no_whitespace - old_c.no_whitespace;
                    stats.counts.all = stats.counts.all + new_c.all - old_c.all;
                    stats.counts.paragraphs = stats.counts.paragraphs + new_c.paragraphs - old_c.paragraphs;
                    stats.counts.paper_lines = stats.counts.paper_lines + new_c.paper_lines - old_c.paper_lines;
                    self.counts.last_manuscript_stats = Some(*stats);
                } else {
                    self.counts.manuscript_stats = None;
                }
            }
            if let Some(w) = self.counts.warnings.get_mut(item)
                && w.version != version
                && !w.apply_delta(delta, version)
            {
                self.counts.warnings.remove(item);
            }
        } else {
            self.counts.manuscript_stats = None;
        }
        self.touch_modified(item);
        let now = Timestamp::now();
        self.check_day_rollover(now, cx);
        let revision = self.session.revision();
        self.session.record_delta(delta, in_manuscript, now.datetime().unix_timestamp());
        if self.session.revision() != revision {
            self.segment_figures = self.figures_now(cx);
        }

        let notify = cx.global::<EditorConfig>().settings().notify_target;
        let basis = self.project.manifest().primary_count;

        let doc_target = self.project.item(item).and_then(|it| it.target).map(DocumentTarget::chars);
        if let Some(c) = self.counts(item, cx)
            && self.notice_tracker.check_doc(item, c.primary(basis), doc_target)
            && notify
            && let Some(target) = doc_target
        {
            cx.emit(ProjectEvent::TargetReached(ReachedTarget::Document { item: item.clone(), target }));
        }

        let session_target = self.effective_session_target(cx).filter(|&t| t > 0);
        let session_count = self.session_count();
        if self.notice_tracker.check_session(session_count, session_target)
            && notify
            && let Some(target) = session_target
        {
            cx.emit(ProjectEvent::TargetReached(ReachedTarget::Session(target)));
        }

        if self.manuscript_seeded {
            let ms_target = self.project.manifest().targets.manuscript.map(NonZeroUsize::get);
            if let Some(ms_count) = self.manuscript_count(cx)
                && self.notice_tracker.check_manuscript(ms_count, ms_target)
                && notify
                && let Some(target) = ms_target
            {
                cx.emit(ProjectEvent::TargetReached(ReachedTarget::Manuscript(target)));
            }
        }

        self.body_edited(item, delta, cx);
        cx.emit(ProjectEvent::TextChanged(item.clone()));
    }

    /// The batch of outside changes gathered since the last, with
    /// what scanning it needs, unless a scan is under way.
    pub fn take_batch(&mut self) -> Option<(Scanner, Batch)> {
        if self.scanning {
            return None;
        }
        let mut batch = std::mem::take(&mut self.again);
        if self.retry_tree && self.queue().saved_revision().is_some() {
            batch.everything = true;
            self.retry_tree = false;
        }
        if let Some(b) = self.watcher.as_ref().and_then(|w| w.take()) {
            batch.merge(b);
        }
        batch.paths.extend(self.project.queue().fingerprints().take_changed());
        if batch.paths.is_empty() && !batch.everything {
            return None;
        }
        self.note_touched(&batch);
        self.scanning = true;
        Some((self.project.scanner(), batch))
    }

    /// Refresh imported references and saved page assets changed on disk.
    fn note_touched(&mut self, batch: &Batch) {
        let seen = self.project.queue().fingerprints().clone();
        let since = std::mem::replace(&mut self.batch_epoch, seen.epoch());
        if batch.everything {
            self.touched.extend(self.pictures.keys().chain(self.pages.keys()).cloned());
            return;
        }
        for path in &batch.paths {
            if seen.noted_since(path, since) {
                continue;
            }
            let Some(id) = self.project.item_for_path(path) else { continue };
            let changed = match self.project.item(&id).map(|it| it.kind) {
                Some(ItemKind::Image | ItemKind::Pdf) => self.project.item_path(&id) == *path,
                Some(ItemKind::Webpage) => {
                    let dir = self.project.item_dir(&id);
                    *path == dir.join(web::PAGE) || path.starts_with(dir.join(web::ASSETS))
                }
                _ => false,
            };
            if changed {
                self.touched.insert(id);
            }
        }
    }

    /// Take the disk version after "Use theirs". Layouts aren't part of
    /// the item scanner, so refresh their cached library here.
    pub fn look_again(&mut self, path: std::path::PathBuf) {
        if path == self.project.layouts_path() {
            self.saved_layouts = Self::read_layouts(&self.project);
        } else {
            self.again.paths.insert(path);
        }
    }

    /// Takes what a scan of a batch found. Items follow at once.
    /// An open document with nothing pending reloads, its caret kept on the
    /// text both versions share; one in `composing` keeps its text, and its
    /// write is held as a conflict instead. Returns the
    /// repairs not reported before.
    pub fn apply_scan(&mut self, scan: Scan, composing: &HashSet<ItemId>, cx: &mut Context<Self>) -> Vec<Repair> {
        self.scanning = false;
        let reported = self.project.repairs().len();
        let r = self.project.apply_scan(scan, cx.lang());
        self.retry_tree |= r.retry;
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
                    self.note_in_file(&t.id, cx);
                    tracing::info!(item = %t.id, "a document changed outside Ruqoku was reloaded");
                }
                (Text::Body(_), None) => {
                    self.project.take_reload(t);
                    self.closed_body_changed(&t.id, cx);
                    continue;
                }
                (Text::Plain(text), _) => {
                    self.project.take_reload(t);
                    cx.emit(ProjectEvent::PlainChanged(t.id.clone(), t.kind, text.clone()));
                }
            }
            self.counts.manuscript_stats = None;
            self.touch_modified(&t.id);
            cx.emit(ProjectEvent::TextChanged(t.id.clone()));
        }
        for c in &r.comments {
            self.project.take_comments_reload(c);
            if let Some(m) = self.docs.get(&c.id).cloned() {
                let list = c.comments.clone();
                m.update(cx, |m, cx| m.reload_comments(list, cx));
            }
            self.notes_changed(&c.id, cx);
            cx.emit(ProjectEvent::CommentsChanged(c.id.clone()));
        }
        self.check_files(cx);
        for id in std::mem::take(&mut self.touched) {
            if self.pages.contains_key(&id) {
                cx.emit(ProjectEvent::PageChanged(id));
            } else {
                self.picture_changed(id, cx);
            }
        }
        if r.tree {
            self.sync_paper(cx);
            self.modified_times.retain(|id, _| self.project.item(id).is_some());
            self.modified_seeded = false;
            self.eval_gen += 1;
            self.manifest_gen += 1;
            self.rebuild_names();
            self.sync_docs(cx);
            self.counts.manuscript_stats = None;
            self.reseed_doc_targets(cx);
            self.reseed_project_targets(cx);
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
        if n > 0 {
            self.sync_modified_after_tree_change();
        }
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

    /// Closes documents no pane shows, beyond the few most recently hidden.
    /// Their text is already queued, and a later read sees it; their
    /// count moves to the counts of closed documents.
    pub fn retain_docs(&mut self, shown: &HashSet<ItemId>, cx: &mut Context<Self>) {
        self.hidden.retain(|id| !shown.contains(id) && self.docs.contains_key(id));
        let mut newly: Vec<ItemId> =
            self.docs.keys().filter(|id| !shown.contains(*id) && !self.hidden.contains(id)).cloned().collect();
        newly.sort();
        self.hidden.extend(newly);
        let doc_bytes = |id: &ItemId, docs: &HashMap<ItemId, Entity<DocModel>>| -> usize {
            docs.get(id)
                .map_or(0, |m| m.read(cx).doc().paragraphs().iter().map(|p| p.text.len()).sum())
        };
        let mut hidden_bytes: usize = self.hidden.iter().map(|id| doc_bytes(id, &self.docs)).sum();
        while self.hidden.len() > KEEP_HIDDEN
            || (self.hidden.len() > KEEP_HIDDEN_MIN && hidden_bytes > KEEP_HIDDEN_BYTES)
        {
            let id = self.hidden.remove(0);
            hidden_bytes = hidden_bytes.saturating_sub(doc_bytes(&id, &self.docs));
            self.queue_text(&id, cx);
            if let Some(c) = self.counts(&id, cx) {
                self.counts.disk.insert(id.clone(), c);
                if self.counts.open.get(&id).is_some_and(|open| open.reported_total != Some(c)) {
                    self.counts.manuscript_stats = None;
                }
            }
            self.counts.open.remove(&id);
            self.counts.warnings.remove(&id);
            self.in_file.remove(&id);
            self.docs.remove(&id);
            self.doc_subs.remove(&id);
        }
    }

    pub(crate) fn open_texts(&self, cx: &App) -> HashMap<ItemId, Document> {
        self.docs.iter().map(|(id, m)| (id.clone(), m.read(cx).doc().clone())).collect()
    }

    fn open_bodies(&self, cx: &App) -> impl Fn(&ItemId, TextKind) -> Option<Text> + use<> {
        let open = self.open_texts(cx);
        move |id, kind| match kind {
            TextKind::Body => open.get(id).map(|d| Text::Body(d.clone())),
            _ => None,
        }
    }

    /// Replaces in the items that are still as the writer saw them, which are
    /// the outcome's, and gives open documents their new texts.
    pub fn replace(&mut self, items: &[Replacement], cx: &mut Context<Self>) -> Result<Outcome, StoreError> {
        let current = self.open_bodies(cx);
        self.command_with_texts(cx, |p| p.replace_in_project(items, &current))
    }

    /// Undoes or redoes the last tree command, comparing texts with the
    /// open documents rather than their files, and gives open documents the
    /// texts it wrote.
    pub fn undo_tree(&mut self, redo: bool, cx: &mut Context<Self>) -> Option<Result<Outcome, StoreError>> {
        let current = self.open_bodies(cx);
        let r = self.command(cx, |p| if redo { p.redo_with(&current) } else { p.undo_with(&current) });
        if let Some(Ok(o)) = &r {
            self.apply_texts(&o.texts, cx);
        }
        r
    }

    /// Gives open documents the texts a command wrote: each starts a fresh
    /// history from it. The files hold them already.
    pub fn apply_texts(&mut self, texts: &[(ItemId, TextKind, Text)], cx: &mut Context<Self>) {
        for (id, kind, text) in texts {
            self.apply_text(id, *kind, text, false, cx);
        }
        cx.notify();
    }

    fn apply_text(&mut self, id: &ItemId, kind: TextKind, text: &Text, invalid_utf8: bool, cx: &mut Context<Self>) {
        if let Text::Plain(t) = text {
            cx.emit(ProjectEvent::PlainChanged(id.clone(), kind, t.clone()));
        }
        if let (TextKind::Body, Text::Body(doc)) = (kind, text) {
            match self.docs.get(id) {
                Some(m) => {
                    let doc = doc.clone();
                    m.update(cx, |m, cx| m.reload(doc, invalid_utf8, cx));
                    self.note_in_file(id, cx);
                }
                None if self.loading.remove(id).is_some() => {
                    // The load this replaces would have read the notes;
                    // without them the next note saved would drop the rest.
                    let (comments, of) = self.project.comments_file(id).read_version().unwrap_or_default();
                    if let Some(of) = of {
                        self.take_comments(id, &of, cx);
                    }
                    self.insert_doc(id, doc.clone(), invalid_utf8, comments, None, cx);
                    self.body_changed(id, cx);
                    cx.emit(ProjectEvent::Loaded(id.clone(), None));
                }
                None => {
                    self.counts.disk.insert(id.clone(), count::count_document(doc));
                    self.counts.manuscript_stats = None;
                    self.body_changed(id, cx);
                }
            }
        }
        self.touch_modified(id);
        cx.emit(ProjectEvent::TextChanged(id.clone()));
    }

    /// Settles a text held because another program changed its file, and
    /// shows the version that was kept. Theirs opens read-only when it is not
    /// UTF-8, as it would have from the file.
    pub(crate) fn settle_conflict(&mut self, id: &ItemId, kind: TextKind, keep_mine: bool, cx: &mut Context<Self>) {
        let Some(Settled { text, invalid_utf8 }) = self.project.resolve_conflict(id, kind, keep_mine) else { return };
        let repairs = self.project.repairs().len();
        self.project.body_loaded(id, invalid_utf8);
        if self.project.repairs().len() != repairs {
            cx.emit(ProjectEvent::Repaired);
        }
        self.apply_text(id, kind, &text, invalid_utf8, cx);
        cx.notify();
    }

    pub fn save_plain(&mut self, id: &ItemId, kind: TextKind, text: &str, cx: &mut Context<Self>) {
        self.project.save_plain(id, kind, text);
        self.touch_modified(id);
        cx.emit(ProjectEvent::PlainChanged(id.clone(), kind, text.to_string()));
        cx.emit(ProjectEvent::PlainSaved(id.clone()));
        cx.notify();
    }

    /// The current text of a document: the open buffer, or its file.
    pub fn current_body(&self, id: &ItemId, cx: &App) -> Result<Document, ReadError> {
        match self.docs.get(id) {
            Some(m) => Ok(m.read(cx).doc().clone()),
            None => self.project.body_file(id).read().map(|b| b.doc),
        }
    }

    /// The thumbnail of an image item; none for another kind of item. One
    /// not made yet is made in the background, and
    /// [`ProjectEvent::ThumbnailDone`] tells when.
    pub fn thumb(&mut self, id: &ItemId, cx: &mut Context<Self>) -> Option<Thumb> {
        if self.project.item(id)?.kind != ItemKind::Image {
            return None;
        }
        if let Some((_, t)) = self.thumbs.get(id) {
            return Some(t.clone());
        }
        let Some(source) = self.project.image_source(id) else {
            let failed = Thumb::Failed(ImageError::Missing);
            self.thumbs.insert(id.clone(), (0, failed.clone()));
            return Some(failed);
        };
        self.next_load += 1;
        let token = self.next_load;
        self.thumbs.insert(id.clone(), (token, Thumb::Pending));
        let made = cx.background_spawn(async move { source.thumbnail(THUMB_SIDE) });
        let item = id.clone();
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |m, cx| {
                if let Some(entry) = m.thumbs.get_mut(&item)
                    && entry.0 == token
                {
                    entry.1 = match made {
                        Ok(path) => Thumb::Ready(path),
                        Err(e) => Thumb::Failed(e),
                    };
                    cx.emit(ProjectEvent::ThumbnailDone(item));
                }
            });
        })
        .detach();
        Some(Thumb::Pending)
    }

    /// Tells of every image item whose picture reference, and every web
    /// page whose `[webpage]`, changed since last seen, as a command, a
    /// capture, an undo or a rescan left it.
    fn check_files(&mut self, cx: &mut Context<Self>) {
        let now = picture_refs(&self.project);
        let changed = changed_since(&self.pictures, &now);
        self.thumbs.retain(|id, _| now.contains_key(id));
        self.pictures = now;
        for id in changed {
            self.picture_changed(id, cx);
        }
        let now = page_refs(&self.project);
        let changed = changed_since(&self.pages, &now);
        self.pages = now;
        for id in changed {
            cx.emit(ProjectEvent::PageChanged(id));
        }
    }

    /// Captures web page `id` in the background: at once, or once
    /// one of the captures under way ends. What it makes replaces the
    /// saved copy, even one changed outside Ruqoku before now, since the
    /// writer asked for it; [`ProjectEvent::Captured`] tells what it came
    /// to. Does nothing while a capture of the item is under way, or for an
    /// item that is not a web page with an address.
    pub fn capture(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if self.captures.contains_key(id) || self.page_url(id).is_none() {
            return;
        }
        self.project.release_copy(id);
        let cancel = Arc::new(AtomicBool::new(false));
        self.captures.insert(id.clone(), cancel.clone());
        self.waiting.push_back((id.clone(), cancel));
        cx.emit(ProjectEvent::Capturing(id.clone()));
        self.start_captures(cx);
        cx.notify();
    }

    fn page_url(&self, id: &ItemId) -> Option<WebUrl> {
        let it = self.project.item(id).filter(|it| it.kind == ItemKind::Webpage)?;
        it.webpage.as_ref()?.url.clone()
    }

    /// Starts the waiting captures that have a turn.
    fn start_captures(&mut self, cx: &mut Context<Self>) {
        while self.fetching < PARALLEL_CAPTURES {
            let Some((id, cancel)) = self.waiting.pop_front() else { return };
            if !self.captures.get(&id).is_some_and(|c| Arc::ptr_eq(c, &cancel)) {
                continue;
            }
            let Some(url) = self.page_url(&id) else {
                self.captures.remove(&id);
                cx.notify();
                continue;
            };
            let fetch = network(cx);
            self.fetching += 1;
            let flag = cancel.clone();
            let work = cx.background_spawn(async move { web::capture(&url, &*fetch, &Limits::CAPTURE, &flag) });
            cx.spawn(async move |this, cx| {
                let captured = work.await;
                let _ = this.update(cx, |m, cx| m.captured(id, cancel, captured, cx));
            })
            .detach();
        }
    }

    /// Takes what a capture made, unless it was cancelled meanwhile.
    fn captured(
        &mut self,
        id: ItemId,
        cancel: Arc<AtomicBool>,
        captured: Result<Captured, CaptureError>,
        cx: &mut Context<Self>,
    ) {
        self.fetching -= 1;
        if self.captures.get(&id).is_some_and(|c| Arc::ptr_eq(c, &cancel)) {
            self.captures.remove(&id);
            let outcome = match captured {
                Ok(captured) => {
                    let outcome = match &captured {
                        Captured::Saved(page) => CaptureOutcome::Saved(page.skipped),
                        Captured::Bookmark { .. } => CaptureOutcome::Bookmark,
                    };
                    let before = self.pages.get(&id).cloned();
                    let applied = self.command(cx, |p| p.apply_capture(&id, captured)).ok();
                    // A copy saved within the second of the one before
                    // leaves `[webpage]` as it was, over new files.
                    if applied.is_some()
                        && matches!(outcome, CaptureOutcome::Saved(_))
                        && self.pages.get(&id) == before.as_ref()
                    {
                        cx.emit(ProjectEvent::PageChanged(id.clone()));
                    }
                    applied.map(|()| outcome)
                }
                Err(e) => Some(CaptureOutcome::Failed(e)),
            };
            if let Some(outcome) = outcome {
                cx.emit(ProjectEvent::Captured(id, outcome));
            }
            cx.notify();
        }
        self.start_captures(cx);
    }

    /// Whether a capture of `id` is under way or waiting.
    pub fn is_capturing(&self, id: &ItemId) -> bool {
        self.captures.contains_key(id)
    }

    /// Stops the capture of `id`; what it fetched is dropped.
    pub fn cancel_capture(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if let Some(cancel) = self.captures.remove(id) {
            cancel.store(true, Ordering::Relaxed);
            cx.emit(ProjectEvent::Captured(id.clone(), CaptureOutcome::Failed(CaptureError::Cancelled)));
            cx.notify();
        }
    }

    /// Stops every capture, as the project closes.
    pub fn cancel_captures(&mut self) {
        for (_, cancel) in self.captures.drain() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.waiting.clear();
    }

    /// Tells that an image item's picture changed, so that it is read and
    /// its thumbnail made again.
    pub fn picture_changed(&mut self, id: ItemId, cx: &mut Context<Self>) {
        self.thumbs.remove(&id);
        cx.emit(ProjectEvent::PictureChanged(id));
    }

    pub fn open_doc(&self, id: &ItemId) -> Option<&Entity<DocModel>> {
        self.docs.get(id)
    }

    /// Whether a pane shows the document. One closed a moment ago is still
    /// loaded, but not shown.
    pub(crate) fn is_shown(&self, id: &ItemId) -> bool {
        self.docs.contains_key(id) && !self.hidden.contains(id)
    }

    /// Whether the document is being read to be opened.
    pub(crate) fn is_loading(&self, id: &ItemId) -> bool {
        self.loading.contains_key(id)
    }

    pub fn open_items(&self) -> impl Iterator<Item = &ItemId> {
        self.docs.keys()
    }

    /// Queues an open document's text, if its file has another. Its edit
    /// event does this too, but only once the current update ends: a
    /// composition committed just before a flush is queued here so that the
    /// flush includes it. A document that was only read is never written.
    pub fn queue_text(&mut self, id: &ItemId, cx: &App) {
        let now = self.docs.get(id).map(|m| in_file(m.read(cx)));
        if now.is_some() && self.in_file.get(id) != now.as_ref() {
            self.rewrite_text(id, cx);
        }
    }

    /// Queues an open document's text even as its file has it, for one the
    /// writer has converted to UTF-8.
    pub fn rewrite_text(&mut self, id: &ItemId, cx: &App) {
        let Some(m) = self.docs.get(id).map(|m| m.read(cx)) else { return };
        if m.buffer().is_read_only() {
            return;
        }
        let now = in_file(m);
        self.project.save_text(id, m.doc().clone(), now.1.clone());
        self.in_file.insert(id.clone(), now);
    }

    fn note_in_file(&mut self, id: &ItemId, cx: &App) {
        if let Some(m) = self.docs.get(id) {
            self.in_file.insert(id.clone(), in_file(m.read(cx)));
        }
    }

    /// The project's effective typing-assist settings.
    pub fn effective_assists(&self, cx: &App) -> AssistSettings {
        self.project.manifest().effective_assists(&cx.global::<EditorConfig>().settings().assists)
    }

    fn config_for(&self, id: &ItemId, cx: &App) -> DocConfig {
        let s = self.effective_assists(cx);
        let indent = self.project.indent_enabled(id, s.indent_manuscript, s.indent_elsewhere);
        let manuscript = self.project.in_manuscript(id);
        DocConfig {
            assist: s.config(indent, manuscript),
            checks: s.checks(manuscript),
            indent_pasted: s.indent_pasted,
            tab_inserts: s.tab_inserts,
        }
    }

    fn title_of(&self, id: &ItemId, cx: &App) -> String {
        self.project.item(id).map(|it| display_title(it, cx.lang())).unwrap_or_default()
    }

    fn sync_docs(&mut self, cx: &mut Context<Self>) {
        let updates: Vec<_> = self
            .docs
            .iter()
            .map(|(id, m)| (m.clone(), self.title_of(id, cx), self.config_for(id, cx), self.project.is_locked(id)))
            .collect();
        for (m, title, config, locked) in updates {
            m.update(cx, |m, cx| {
                m.set_title(title, cx);
                m.set_config(config, cx);
                m.set_locked(locked, cx);
            });
        }
    }

    fn count_on_disk(&mut self, cx: &mut Context<Self>) {
        let ids = self.project.manuscript_documents();
        self.count_files(ids, true, cx);
    }

    /// Counts documents that are not open in the background, beyond the
    /// manuscript: the inspector's counts with descendants.
    pub fn ensure_counted(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let ids = ids.iter().filter(|id| self.project.is_document(id)).cloned().collect();
        self.count_files(ids, false, cx);
    }

    /// With `seed_lines` the lines the band asks for come from the same read.
    fn count_files(&mut self, ids: Vec<ItemId>, seed_lines: bool, cx: &mut Context<Self>) {
        let mut files: Vec<(ItemId, BodyFile, bool)> = Vec::new();
        for id in ids {
            if self.docs.contains_key(&id)
                || self.loading.contains_key(&id)
                || self.counts.disk.contains_key(&id)
                || self.counts.reading.contains(&id)
            {
                continue;
            }
            let want_lines = seed_lines && self.begin_disk_lines_read(&id);
            let file = self.project.body_file(&id);
            files.push((id, file, want_lines));
        }
        if files.is_empty() {
            return;
        }
        self.counts.reading.extend(files.iter().map(|(id, _, _)| id.clone()));
        let read = cx.background_spawn(async move {
            let count_one = |(id, f, want_lines): (ItemId, BodyFile, bool)| {
                let r = f.read_version().map(|(b, version)| CountedFile {
                    version,
                    counts: count::count_document(&b.doc),
                    lines: want_lines.then(|| Lines::of(&b.doc)),
                    invalid_utf8: b.invalid_utf8,
                });
                (id, want_lines, r)
            };
            if files.len() < 8 {
                return files.into_iter().map(count_one).collect::<Vec<_>>();
            }
            par_map(files, count_one)
        });
        cx.spawn(async move |this, cx| {
            let counted = read.await;
            let _ = this.update(cx, |this, cx| this.counted(counted, cx));
        })
        .detach();
    }

    fn counted(
        &mut self,
        counted: Vec<(ItemId, bool, Result<CountedFile, ReadError>)>,
        cx: &mut Context<Self>,
    ) {
        let repairs = self.project.repairs().len();
        let mut seeded_lines = false;
        let mut out_of_date = Vec::new();
        for (id, want_lines, r) in counted {
            self.counts.reading.remove(&id);
            // One opened meanwhile has been counted as it is there.
            let closed = self.project.is_document(&id) && !self.docs.contains_key(&id);
            let read = match r {
                Ok(read) if closed && !self.take_body(&id, &read.version, cx) => {
                    if want_lines {
                        self.finish_disk_lines_read(id.clone(), None, false);
                    }
                    out_of_date.push((id, want_lines));
                    continue;
                }
                Ok(read) => Some(read),
                Err(e) => {
                    tracing::warn!(item = %id, error = %e, "could not read a document to count it");
                    None
                }
            };
            let (counts, lines) = read.map_or_else(Default::default, |read| {
                self.project.body_loaded(&id, read.invalid_utf8);
                (read.counts, read.lines)
            });
            if closed {
                self.counts.disk.insert(id.clone(), counts);
            }
            if want_lines {
                self.finish_disk_lines_read(id, lines, closed);
                seeded_lines = true;
            }
        }
        for seed_lines in [true, false] {
            let again = out_of_date.iter().filter(|(_, lines)| *lines == seed_lines);
            self.count_files(again.map(|(id, _)| id.clone()).collect(), seed_lines, cx);
        }
        self.counts.manuscript_stats = None;
        self.eval_gen += 1;
        if !self.manuscript_seeded {
            let _ = self.manuscript_stats(cx);
        }
        if self.project.repairs().len() != repairs {
            cx.emit(ProjectEvent::Repaired);
        }
        cx.emit(ProjectEvent::Counted);
        if seeded_lines {
            cx.notify();
        }
    }

    /// A document's counts: an open one's as it is now, recounting only
    /// paragraphs that changed; another's from its file once the background
    /// count has it (None until then).
    pub fn counts(&mut self, id: &ItemId, cx: &App) -> Option<Counts> {
        if let Some(m) = self.docs.get(id) {
            let m = m.read(cx);
            let b = m.buffer();
            let version = b.version();
            let slot = self.counts.open.entry(id.clone()).or_default();
            if slot.version != Some(version) {
                if let Some(delta) = m.last_delta() {
                    slot.apply_delta_only(b.doc(), delta, version);
                } else {
                    slot.recount(b.doc(), version);
                }
            }
            return Some(slot.total);
        }
        self.counts.disk.get(id).copied()
    }

    /// The convention warnings in an open document.
    pub fn warnings(&mut self, id: &ItemId, cx: &App) -> usize {
        let Some(m) = self.docs.get(id) else { return 0 };
        let m = m.read(cx);
        let checks = &m.config().checks;
        if *checks == warnings::Checks::default() {
            return 0;
        }
        let version = m.buffer().version();
        if let Some(w) = self.counts.warnings.get_mut(id)
            && w.checks == *checks
        {
            if w.version == version {
                return w.total;
            }
            if let Some(delta) = m.last_delta()
                && w.apply_delta(delta, version)
            {
                return w.total;
            }
        }
        let w = OpenWarnings::from_doc(m.doc(), checks, version);
        let n = w.total;
        self.counts.warnings.insert(id.clone(), w);
        n
    }

    /// Full manuscript statistics across all documents under Manuscript with
    /// "Include in export" on. Cached until the next edit, tree
    /// change, manifest update or background count completion.
    pub fn manuscript_stats(&mut self, cx: &App) -> Option<Stats> {
        if let Some(s) = self.counts.manuscript_stats {
            return Some(s);
        }
        let mut counts = Counts::default();
        let docs = self.project.manuscript_documents();
        let mut complete = true;
        for id in &docs {
            match self.counts(id, cx) {
                Some(c) => counts.add(&c),
                None => {
                    complete = false;
                    break;
                }
            }
        }
        if complete {
            // What an edit changes is told from what was added up here.
            for id in &docs {
                if let Some(open) = self.counts.open.get_mut(id) {
                    open.reported_total = Some(open.total);
                }
            }
            let stats = Stats { counts, documents: docs.len() };
            self.counts.manuscript_stats = Some(stats);
            self.counts.last_manuscript_stats = Some(stats);
            if !self.manuscript_seeded {
                self.manuscript_seeded = true;
                let basis = self.project.manifest().primary_count;
                let target = self.project.manifest().targets.manuscript.map(NonZeroUsize::get);
                self.notice_tracker.seed_manuscript(stats.counts.primary(basis), target);
            }
            return Some(stats);
        }
        self.counts.last_manuscript_stats
    }

    /// The manuscript's count on the project's primary basis.
    pub fn manuscript_count(&mut self, cx: &App) -> Option<usize> {
        let basis = self.project.manifest().primary_count;
        self.manuscript_stats(cx).map(|s| s.counts.primary(basis))
    }

    /// The texts of a native [`Subject`] to convert:
    /// items in tree order with descendants, or collection members in collection
    /// order without descendants (skipping non-manuscript and excluded items).
    pub fn export_texts_for_subject(&mut self, subject: &Subject, cx: &mut Context<Self>) -> Vec<(ItemId, ExportText)> {
        match subject {
            Subject::Items(ids) => self.export_texts_of(ids, cx),
            Subject::Collection(col) => {
                let members = self.collection_members(col, cx);
                self.exportable(members, cx)
            }
        }
    }

    /// The texts of a subject to convert, in tree order, keeping only
    /// items in the manuscript and included in export. Open documents are
    /// taken as they are now.
    pub fn export_texts_of(&self, subject: &[ItemId], cx: &App) -> Vec<(ItemId, ExportText)> {
        self.exportable(self.project.members(subject), cx)
    }

    /// The texts of `ids`, in their order, keeping only items in the
    /// manuscript and included in export.
    pub(crate) fn exportable(&self, ids: impl IntoIterator<Item = ItemId>, cx: &App) -> Vec<(ItemId, ExportText)> {
        let p = &self.project;
        ids.into_iter()
            .filter(|id| p.in_manuscript(id) && p.item(id).is_some_and(|it| it.kind.has_text() && it.include_in_export))
            .map(|id| {
                let text = self.export_text(&id, cx);
                (id, text)
            })
            .collect()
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

    /// A document's notes and illustrations as export takes them, readable on any thread.
    pub fn export_comments(&self, id: &ItemId, cx: &App) -> ExportComments {
        let file = self.project.comments_file(id);
        match self.docs.get(id) {
            Some(m) => ExportComments::Open(
                file.check_for_export().map(|()| m.read(cx).comments().to_vec()).map_err(|e| e.message(cx.lang())),
            ),
            None => ExportComments::File(file),
        }
    }

    /// Saves revision notes for a document (used when editing notes of a document
    /// not currently open in any editor pane).
    pub fn save_comments(&mut self, id: &ItemId, list: &[Comment], cx: &mut Context<Self>) {
        self.project.save_comments(id, list);
        self.notes_changed(id, cx);
        cx.emit(ProjectEvent::CommentsChanged(id.clone()));
    }

    pub fn set_search_results(&mut self, items: Vec<ItemId>, cx: &mut Context<Self>) {
        if self.search_results != items {
            self.search_results = items;
            cx.notify();
        }
    }

    pub fn search_results(&self) -> &[ItemId] {
        &self.search_results
    }

    pub(crate) fn modified_time(&self, id: &ItemId) -> Option<Timestamp> {
        self.modified_times.get(id).copied()
    }

    fn touch_modified(&mut self, id: &ItemId) {
        self.modified_times.insert(id.clone(), Timestamp::now());
        self.eval_gen += 1;
    }

    fn sync_modified_after_tree_change(&mut self) {
        let now = Timestamp::now();
        let touched = self.project.take_touched_items();
        self.modified_times.retain(|id, _| self.project.item(id).is_some());
        for id in touched {
            if self.project.item(&id).is_some() {
                self.modified_times.insert(id, now);
            }
        }
        self.eval_gen += 1;
    }

    fn ensure_modified_times(&mut self, cx: &mut Context<Self>) {
        if self.modified_seeded || self.modified_scanning {
            return;
        }
        let dirs: Vec<_> =
            non_trash_items(&self.project).into_iter().map(|id| (id.clone(), self.project.change_files(&id))).collect();
        self.modified_scanning = true;
        let scan = cx.background_spawn(async move {
            dirs.into_iter().map(|(id, dir)| (id, dir.latest_change())).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let scanned = scan.await;
            let _ = this.update(cx, |m, cx| {
                m.modified_scanning = false;
                m.modified_seeded = true;
                for (id, ts) in scanned {
                    if let Some(ts) = ts {
                        m.modified_times
                            .entry(id)
                            .and_modify(|cur| {
                                if ts > *cur {
                                    *cur = ts;
                                }
                            })
                            .or_insert(ts);
                    }
                }
                m.eval_gen += 1;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn collection_members(&mut self, col: &CollectionRef, cx: &mut Context<Self>) -> Vec<ItemId> {
        match col {
            CollectionRef::User(id) => {
                let Some(collection) = self.project.collection(id).cloned() else {
                    return Vec::new();
                };
                match &collection.kind {
                    CollectionKind::Manual { .. } => self.project.manual_collection_members(id),
                    CollectionKind::Rules { match_mode, rules } => {
                        self.evaluate_rule_collection(id, *match_mode, rules, cx)
                    }
                }
            }
            CollectionRef::RecentlyEdited => {
                self.ensure_modified_times(cx);
                collections::recently_edited(&self.project, &self.modified_times, RECENTLY_EDITED_LIMIT)
            }
            CollectionRef::SearchResults => self.visible_search_results(),
        }
    }

    fn visible_search_results(&self) -> Vec<ItemId> {
        self.search_results.iter().filter(|id| self.project.is_collectible(id)).cloned().collect()
    }

    fn evaluate_rule_collection(
        &mut self,
        id: &str,
        match_mode: collections::MatchMode,
        rules: &[collections::Rule],
        cx: &mut Context<Self>,
    ) -> Vec<ItemId> {
        let key = self.rule_key(rules);
        if self.rule_eval_pending.get(id) != Some(&key)
            && let Some(read) = self.read_rule_members(id, match_mode, rules, cx)
        {
            self.rule_eval_pending.insert(id.to_string(), key);
            read.detach();
        }
        self.rule_eval_cache.get(id).map(|e| e.items.clone()).unwrap_or_default()
    }

    fn rule_key(&self, rules: &[collections::Rule]) -> RuleKey {
        let needs = EvalNeeds::for_rules(rules);
        let epoch = if needs.needs_disk() { self.eval_gen } else { self.manifest_gen };
        let casts = if needs.casts { self.casts_membership_version() } else { 0 };
        (self.project.revision(), epoch, casts)
    }

    /// Reads what rule-based collections need from files, for those whose
    /// members are not cached; export waits for the tasks so that it does
    /// not take stale members.
    pub fn read_collections(&mut self, cx: &mut Context<Self>) -> Vec<Task<()>> {
        let mut rule_based = Vec::new();
        for c in self.project.collections() {
            if let CollectionKind::Rules { match_mode, rules } = &c.kind {
                rule_based.push((c.id.clone(), *match_mode, rules.clone()));
            }
        }
        rule_based.into_iter().filter_map(|(id, mode, rules)| self.read_rule_members(&id, mode, &rules, cx)).collect()
    }

    fn read_rule_members(
        &mut self,
        id: &str,
        match_mode: collections::MatchMode,
        rules: &[collections::Rule],
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        let key = self.rule_key(rules);
        if self.rule_eval_cache.get(id).is_some_and(|entry| entry.key == key) {
            return None;
        }
        let (rev, eval_gen, _) = key;
        let needs = EvalNeeds::for_rules(rules);
        let mut data = EvalData::default();
        let mut casts_found = None;
        if needs.casts {
            data.casts = self.casts(cx);
            casts_found = self.casts_found();
        }
        if !needs.needs_disk() {
            let items = collections::evaluate_rules(&self.project, match_mode, rules, &data, Timestamp::now());
            self.rule_eval_cache.insert(id.to_string(), RuleEvalEntry { key, items });
            return casts_found.map(|found| {
                cx.spawn(async move |_, _| {
                    let _ = found.recv().await;
                })
            });
        }

        let basis = self.project.manifest().primary_count;
        let all_ids = non_trash_items(&self.project);
        let mut missing_body: Vec<(ItemId, BodyFile)> = Vec::new();
        let mut missing_synopsis: Vec<(ItemId, PlainFile)> = Vec::new();
        let mut missing_notes: Vec<(ItemId, PlainFile)> = Vec::new();
        let mut missing_modified = Vec::new();

        for item_id in &all_ids {
            let is_doc = self.project.is_document(item_id);
            if needs.text && is_doc {
                if let Some(m) = self.docs.get(item_id) {
                    data.texts.insert(item_id.clone(), doc_plain_text(m.read(cx).doc()));
                } else {
                    missing_body.push((item_id.clone(), self.project.body_file(item_id)));
                }
            }
            if needs.chars && is_doc {
                if let Some(c) = self.counts(item_id, cx) {
                    data.chars.insert(item_id.clone(), c.primary(basis));
                } else if !missing_body.iter().any(|(x, _)| x == item_id) {
                    missing_body.push((item_id.clone(), self.project.body_file(item_id)));
                }
            }
            if needs.synopsis {
                missing_synopsis.push((item_id.clone(), self.project.plain_file(item_id, TextKind::Synopsis)));
            }
            if needs.notes {
                missing_notes.push((item_id.clone(), self.project.plain_file(item_id, TextKind::Notes)));
            }
            if needs.modified {
                if let Some(&ts) = self.modified_times.get(item_id) {
                    data.modified.insert(item_id.clone(), ts);
                }
                if !self.modified_seeded {
                    missing_modified.push((item_id.clone(), self.project.change_files(item_id)));
                }
            }
        }

        if missing_body.is_empty()
            && missing_synopsis.is_empty()
            && missing_notes.is_empty()
            && missing_modified.is_empty()
        {
            let items = collections::evaluate_rules(&self.project, match_mode, rules, &data, Timestamp::now());
            self.rule_eval_cache.insert(id.to_string(), RuleEvalEntry { key, items });
            return casts_found.map(|found| {
                cx.spawn(async move |_, _| {
                    let _ = found.recv().await;
                })
            });
        }

        let col_id = id.to_string();
        let scanned_all_modified = needs.modified && !self.modified_seeded;
        let read = cx.background_spawn(async move {
            let mut texts = HashMap::new();
            let mut counts = HashMap::new();
            for (item_id, file) in missing_body {
                if let Ok((body, version)) = file.read_version() {
                    if needs.text {
                        texts.insert(item_id.clone(), doc_plain_text(&body.doc));
                    }
                    if needs.chars {
                        counts.insert(item_id, (count::count_document(&body.doc), version));
                    }
                }
            }
            let mut synopses = HashMap::new();
            for (item_id, file) in missing_synopsis {
                if let Ok(s) = file.read() {
                    synopses.insert(item_id, s);
                }
            }
            let mut notes = HashMap::new();
            for (item_id, file) in missing_notes {
                if let Ok(s) = file.read() {
                    let text = s.split(ruqoku_core::memos::SEPARATOR)
                        .map(|part| ruqoku_core::memos::parse(part).text)
                        .collect::<Vec<_>>().join("\n\n");
                    notes.insert(item_id, text);
                }
            }
            let mut modified = HashMap::new();
            for (item_id, dir) in missing_modified {
                if let Some(ts) = dir.latest_change() {
                    modified.insert(item_id, ts);
                }
            }
            (texts, counts, synopses, notes, modified)
        });
        Some(cx.spawn(async move |this, cx| {
            let (texts, counts, synopses, notes, modified) = read.await;
            if let Some(found) = casts_found {
                let _ = found.recv().await;
            }
            let _ = this.update(cx, |m, cx| {
                if m.rule_eval_pending.get(&col_id) == Some(&key) {
                    m.rule_eval_pending.remove(&col_id);
                }
                for (item_id, (c, version)) in &counts {
                    if !m.docs.contains_key(item_id) && m.project.queue().knows(version) {
                        m.counts.disk.entry(item_id.clone()).or_insert(*c);
                    }
                }
                if scanned_all_modified {
                    m.modified_seeded = true;
                }
                for (item_id, ts) in modified {
                    m.modified_times
                        .entry(item_id)
                        .and_modify(|cur| {
                            if ts > *cur {
                                *cur = ts;
                            }
                        })
                        .or_insert(ts);
                }
                let Some(col) = m.project.collection(&col_id).cloned() else {
                    return;
                };
                let CollectionKind::Rules { match_mode, rules } = &col.kind else {
                    return;
                };
                let needs = EvalNeeds::for_rules(rules);
                let casts = if needs.casts { m.casts_membership_version() } else { 0 };
                let basis = m.project.manifest().primary_count;
                let mut eval_data = EvalData {
                    texts,
                    synopses,
                    notes,
                    chars: HashMap::new(),
                    modified: if needs.modified { m.modified_times.clone() } else { HashMap::new() },
                    casts: if needs.casts { m.casts(cx) } else { HashMap::new() },
                };
                if needs.text {
                    for (item_id, doc_entity) in &m.docs {
                        eval_data.texts.insert(item_id.clone(), doc_plain_text(doc_entity.read(cx).doc()));
                    }
                }
                if needs.chars {
                    for item_id in non_trash_items(&m.project) {
                        if m.project.is_document(&item_id)
                            && let Some(c) = m.counts(&item_id, cx).or_else(|| counts.get(&item_id).map(|(c, _)| *c))
                        {
                            eval_data.chars.insert(item_id, c.primary(basis));
                        }
                    }
                }
                let items = collections::evaluate_rules(&m.project, *match_mode, rules, &eval_data, Timestamp::now());
                m.rule_eval_cache.insert(col_id, RuleEvalEntry { key: (rev, eval_gen, casts), items });
                cx.notify();
            });
        }))
    }

    pub fn create_collection(
        &mut self,
        name: &str,
        color: Option<String>,
        kind: CollectionKind,
        cx: &mut Context<Self>,
    ) -> Result<String, StoreError> {
        let r = self.project.create_collection(name, color, kind);
        if r.is_ok() {
            cx.notify();
        }
        r
    }

    pub fn update_collection(
        &mut self,
        id: &str,
        name: &str,
        color: Option<String>,
        kind: CollectionKind,
        cx: &mut Context<Self>,
    ) -> Result<(), StoreError> {
        let r = self.project.update_collection(id, name, color, kind);
        if r.is_ok() {
            self.rule_eval_cache.remove(id);
            self.rule_eval_pending.remove(id);
            cx.notify();
        }
        r
    }

    pub fn delete_collection(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), StoreError> {
        let r = self.project.delete_collection(id);
        if r.is_ok() {
            self.rule_eval_cache.remove(id);
            self.rule_eval_pending.remove(id);
            cx.notify();
        }
        r
    }

    pub fn add_to_collection(&mut self, id: &str, items: &[ItemId], cx: &mut Context<Self>) -> Result<usize, StoreError> {
        self.command(cx, |p| p.add_to_collection(id, items))
    }

    pub fn remove_from_collection(
        &mut self,
        id: &str,
        items: &[ItemId],
        cx: &mut Context<Self>,
    ) -> Result<usize, StoreError> {
        self.command(cx, |p| p.remove_from_collection(id, items))
    }

    pub fn reorder_collection_items(
        &mut self,
        id: &str,
        visible_order: &[ItemId],
        cx: &mut Context<Self>,
    ) -> Result<(), StoreError> {
        self.command(cx, |p| p.reorder_collection_items(id, visible_order))
    }
}

fn in_file(m: &DocModel) -> InFile {
    (m.buffer().version(), m.buffer().blank_on_save())
}

fn picture_refs(project: &Project) -> HashMap<ItemId, Option<ImageRef>> {
    project.items().filter(|it| it.kind == ItemKind::Image).map(|it| (it.id.clone(), it.image.clone())).collect()
}

fn page_refs(project: &Project) -> HashMap<ItemId, Option<WebPageRef>> {
    project
        .items()
        .filter(|it| matches!(it.kind, ItemKind::Webpage | ItemKind::Pdf))
        .map(|it| (it.id.clone(), it.webpage.clone()))
        .collect()
}

/// The items of `now` that `before` had otherwise.
fn changed_since<T: PartialEq>(before: &HashMap<ItemId, T>, now: &HashMap<ItemId, T>) -> Vec<ItemId> {
    now.iter().filter(|(id, r)| before.get(*id).is_some_and(|b| b != *r)).map(|(id, _)| id.clone()).collect()
}

fn non_trash_items(project: &Project) -> Vec<ItemId> {
    let trash = &project.manifest().trash;
    let mut out = Vec::new();
    for root in project.roots() {
        if root == *trash {
            continue;
        }
        for id in project.subtree(&root) {
            if project.item(&id).is_some_and(|i| i.kind != ItemKind::Root) {
                out.push(id);
            }
        }
    }
    out
}

fn doc_plain_text(doc: &Document) -> String {
    doc.paragraphs().iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n")
}

pub(crate) fn par_map<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let len = items.len();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8)).min(len);
    if threads <= 1 {
        return items.into_iter().map(f).collect();
    }
    let work = std::sync::Mutex::new(items.into_iter().enumerate());
    let (work, f) = (&work, &f);
    let mut done: Vec<(usize, R)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let next = work.lock().unwrap().next();
                        let Some((i, item)) = next else { break };
                        local.push((i, f(item)));
                    }
                    local
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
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

pub enum ExportComments {
    Open(Result<Vec<Comment>, String>),
    File(CommentsFile),
}

/// A document to be read in the background.
struct DocFiles {
    id: ItemId,
    token: u64,
    body: BodyFile,
    comments: CommentsFile,
    checks: warnings::Checks,
    in_manuscript: bool,
}

struct LoadedDoc {
    body: (Body, Version),
    /// Without a version when they can't be read, and so are not to be saved.
    comments: (Vec<Comment>, Option<Version>),
    reckoned: Reckoned,
}

/// A document that is not open, as its file was when it was counted.
struct CountedFile {
    version: Version,
    counts: Counts,
    lines: Option<Lines>,
    invalid_utf8: bool,
}

/// What the views ask of a document first, worked out where it was read
/// rather than while it is being shown.
struct Reckoned {
    counts: OpenCounts,
    warnings: Option<OpenWarnings>,
    lines: Option<Arc<Lines>>,
}

impl DocFiles {
    fn read(self) -> (ItemId, u64, Result<LoadedDoc, ReadError>) {
        let DocFiles { id, token, body, comments, checks, in_manuscript } = self;
        let loaded = body.read_version().map(|(body, version)| {
            let comments = comments.read_version().unwrap_or_default();
            let mut counts = OpenCounts::default();
            counts.recount(&body.doc, 0);
            let warnings =
                (checks != warnings::Checks::default()).then(|| OpenWarnings::from_doc(&body.doc, &checks, 0));
            let lines = in_manuscript.then(|| Arc::new(Lines::of(&body.doc)));
            LoadedDoc { body: (body, version), comments, reckoned: Reckoned { counts, warnings, lines } }
        });
        (id, token, loaded)
    }
}

#[derive(Default)]
struct CountCache {
    disk: HashMap<ItemId, Counts>,
    reading: HashSet<ItemId>,
    open: HashMap<ItemId, OpenCounts>,
    manuscript_stats: Option<Stats>,
    last_manuscript_stats: Option<Stats>,
    warnings: HashMap<ItemId, OpenWarnings>,
}

#[derive(Default)]
struct OpenCounts {
    version: Option<u64>,
    total: Counts,
    /// Last total accounted for in `manuscript_stats` (so incremental updates stay
    /// exact even if `counts()` ran before `on_doc_edited`).
    reported_total: Option<Counts>,
    paras: Vec<Counts>,
}

impl OpenCounts {
    fn recount(&mut self, doc: &Document, version: u64) {
        self.paras.clear();
        self.paras.reserve(doc.len());
        let mut total = Counts::default();
        for p in doc.paragraphs() {
            let c = count::count_paragraph(p);
            total.add(&c);
            self.paras.push(c);
        }
        self.total = total;
        self.version = Some(version);
        if self.reported_total.is_none() {
            self.reported_total = Some(total);
        }
    }

    fn apply_delta_only(&mut self, doc: &Document, delta: &Delta, version: u64) {
        if self.version == Some(delta.from) && version == delta.to {
            for ch in delta.changes() {
                if ch.start + ch.old.len() > self.paras.len() {
                    self.recount(doc, version);
                    return;
                }
                for old_c in &self.paras[ch.start..ch.start + ch.old.len()] {
                    self.total.no_whitespace -= old_c.no_whitespace;
                    self.total.all -= old_c.all;
                    self.total.paragraphs -= old_c.paragraphs;
                    self.total.paper_lines -= old_c.paper_lines;
                }
                let fresh: Vec<Counts> = ch.new.iter().map(|p| count::count_paragraph(p)).collect();
                for c in &fresh {
                    self.total.add(c);
                }
                if ch.old.len() == fresh.len() {
                    for (slot, c) in self.paras[ch.start..ch.start + fresh.len()].iter_mut().zip(fresh) {
                        *slot = c;
                    }
                } else {
                    self.paras.splice(ch.start..ch.start + ch.old.len(), fresh);
                }
            }
            self.version = Some(version);
            return;
        }
        if self.version != Some(version) {
            self.recount(doc, version);
        }
    }

    fn sync_with_delta(&mut self, doc: &Document, delta: &Delta, version: u64) -> Option<(Counts, Counts)> {
        let had = self.reported_total;
        self.apply_delta_only(doc, delta, version);
        let new_total = self.total;
        self.reported_total = Some(new_total);
        had.map(|old_total| (old_total, new_total))
    }
}

struct OpenWarnings {
    version: u64,
    checks: warnings::Checks,
    total: usize,
    paras: Vec<usize>,
}

impl OpenWarnings {
    fn count_para(p: &Paragraph, checks: &warnings::Checks, scratch: &mut Vec<warnings::Warning>) -> usize {
        scratch.clear();
        warnings::paragraph_warnings(p, 0, checks, scratch);
        scratch.len()
    }

    fn from_doc(doc: &Document, checks: &warnings::Checks, version: u64) -> Self {
        let mut scratch = Vec::new();
        let mut paras = Vec::with_capacity(doc.len());
        let mut total = 0;
        for p in doc.paragraphs() {
            let n = Self::count_para(p, checks, &mut scratch);
            total += n;
            paras.push(n);
        }
        OpenWarnings { version, checks: checks.clone(), total, paras }
    }

    fn apply_delta(&mut self, delta: &Delta, version: u64) -> bool {
        if self.version != delta.from || version != delta.to {
            return false;
        }
        let mut scratch = Vec::new();
        for ch in delta.changes() {
            if ch.start + ch.old.len() > self.paras.len() {
                return false;
            }
            for &old_n in &self.paras[ch.start..ch.start + ch.old.len()] {
                self.total -= old_n;
            }
            let fresh: Vec<usize> = ch.new.iter().map(|p| Self::count_para(p, &self.checks, &mut scratch)).collect();
            for &n in &fresh {
                self.total += n;
            }
            if ch.old.len() == fresh.len() {
                for (slot, n) in self.paras[ch.start..ch.start + fresh.len()].iter_mut().zip(fresh) {
                    *slot = n;
                }
            } else {
                self.paras.splice(ch.start..ch.start + ch.old.len(), fresh);
            }
        }
        self.version = version;
        true
    }
}
