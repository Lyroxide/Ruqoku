//! Debounced, coalesced, atomic writes on a background thread (AS-1 to AS-8, AR-23, AR-25).
//!
//! Text is handed over as an immutable [`Document`] snapshot (cheap: paragraphs
//! are shared) and serialised on the background thread, so typing is never
//! blocked by a save. Every write goes through [`fsx::write_atomic_with`].
//!
//! Writes to different files are independent and land in no particular order,
//! except that writes which create their folder go first. The latest content
//! submitted for a file is the one that ends up on disk.
//!
//! Operations that change several files ([`Operation`], §14.5) run on the
//! same thread, one at a time and in the order submitted. An operation
//! supersedes writes to its files submitted before it, and writes to its
//! files submitted after it wait until it is done.
//!
//! Before each write the file on disk is compared with what Ruqoku last read
//! or wrote there ([`Fingerprints`], AS-19). A file someone else changed is
//! not overwritten: the write is held as a conflict until the writer chooses
//! (AS-12).

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::doc::Document;
use crate::fsx::{self, Committer};
use crate::i18n::Lang;
use crate::journal::{self, OpError, Operation};
use crate::notation;

/// Timing of the queue (AS-2, AS-6).
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Write after this long without changes.
    pub idle: Duration,
    /// Write at least this often during continuous changes.
    pub max: Duration,
    /// Retry a failed write after this long.
    pub retry: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { idle: Duration::from_secs(1), max: Duration::from_secs(10), retry: Duration::from_secs(5) }
    }
}

/// What a write may assume about the folder it writes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    /// The folder must exist (the project folder): one removed underneath us
    /// is an error, not silently recreated.
    Existing,
    /// The folder is created when missing (machine-local state in `.ruqoku/`).
    Create,
    /// An item's folder. It is never written into through a redirection
    /// (SP-6, PF-17), and is created only for an item not yet on disk.
    Item { create: bool },
}

impl Folder {
    fn creates(self) -> bool {
        matches!(self, Folder::Create | Folder::Item { create: true })
    }

    /// The policy for a write that replaces `self`'s content: a folder still
    /// to be created stays to be created.
    pub(crate) fn then(self, newer: Folder) -> Folder {
        match (self, newer) {
            (Folder::Item { create: a }, Folder::Item { create: b }) => Folder::Item { create: a || b },
            _ => newer,
        }
    }
}

/// What a write carries.
#[derive(Clone)]
pub enum Content {
    Bytes(Arc<Vec<u8>>),
    /// A document body; `blank` lists paragraphs written as blank (TA-9).
    Text {
        doc: Document,
        blank: Vec<usize>,
    },
    /// No file: a file that is empty by nature is removed (PF-2).
    Absent,
}

impl Content {
    /// The file's content; empty for [`Content::Absent`].
    pub(crate) fn bytes(&self) -> Vec<u8> {
        match self {
            Content::Bytes(b) => b.as_ref().clone(),
            Content::Text { doc, blank } => notation::write_document_with(doc, blank).into_bytes(),
            Content::Absent => Vec::new(),
        }
    }

    /// The text a writer would want back after a crash (AS-9): a body or
    /// plain text, not a removal.
    pub(crate) fn recoverable(&self) -> Option<Vec<u8>> {
        match self {
            Content::Absent => None,
            c => Some(c.bytes()),
        }
    }
}

struct Job {
    content: Content,
    folder: Folder,
    first: Instant,
    last: Instant,
    immediate: bool,
    retry_at: Option<Instant>,
    /// Incremented on each submit; a failed write is put back only if no newer
    /// content arrived meanwhile.
    generation: u64,
}

/// Why a write did not land.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    /// An item folder that is a redirection is never written into (SP-6, PF-17).
    #[error("the folder is a link, which is not followed")]
    Redirected,
    /// The folder the file belongs in is gone, and is not silently recreated.
    #[error("the folder was removed")]
    FolderRemoved,
    /// The write was still pending or under way when a flush stopped waiting.
    #[error("the write did not finish in time")]
    TimedOut,
    /// Someone else changed the file since Ruqoku read or wrote it, so it was
    /// not overwritten (AS-12, AS-19).
    #[error("the file was changed outside Ruqoku")]
    Conflict,
    /// What the system reported.
    #[error("{message}")]
    Io { kind: io::ErrorKind, message: String },
}

impl From<io::Error> for WriteError {
    fn from(e: io::Error) -> Self {
        WriteError::Io { kind: e.kind(), message: e.to_string() }
    }
}

impl WriteError {
    /// What to tell the writer, in `lang`. The system's own messages are
    /// shown as it words them.
    pub fn message(&self, lang: Lang) -> String {
        match self {
            WriteError::Redirected => lang.t("io.redirected"),
            WriteError::FolderRemoved => lang.t("io.folder_removed"),
            WriteError::TimedOut => lang.t("io.timed_out"),
            WriteError::Conflict => lang.t("io.conflict"),
            WriteError::Io { message, .. } => message.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub path: PathBuf,
    pub error: WriteError,
}

/// The save state shown in the status bar (AS-6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    Saved,
    Saving,
    Failed(Failure),
    /// A file changed outside Ruqoku and the writer has to choose (AS-12).
    Conflict(PathBuf),
}

// ------------------------------------------------------------------ fingerprints (AS-19)

/// What Ruqoku last saw of a file, read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    Absent,
    Present { len: u64, modified: Option<SystemTime>, hash: [u8; 32] },
}

/// How a file on disk compares with what Ruqoku last saw of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// As Ruqoku left it, or never seen.
    Unchanged,
    /// Someone else wrote, created or removed it.
    Changed,
}

/// The size, modification time and content hash of every file Ruqoku has
/// read or written (AS-19, AR-24). Shared by the queue, which checks them
/// before each write, and by whatever reads files on any thread.
#[derive(Clone, Default)]
pub struct Fingerprints(Arc<Mutex<Book>>);

#[derive(Default)]
struct Book {
    seen: HashMap<PathBuf, Seen>,
    /// When each file was last noted or forgotten, as an [`Fingerprints::epoch`].
    noted: HashMap<PathBuf, u64>,
    epoch: u64,
}

/// A file as found on disk, read without noting it (AS-18): someone else's
/// version, until Ruqoku takes it with [`Fingerprints::take`].
#[derive(Clone, Debug)]
pub struct Found {
    pub path: PathBuf,
    /// None when there is no file.
    pub bytes: Option<Vec<u8>>,
    seen: Seen,
}

fn seen_of(read: Option<(&[u8], &std::fs::Metadata)>) -> Seen {
    match read {
        Some((bytes, meta)) => {
            Seen::Present { len: meta.len(), modified: meta.modified().ok(), hash: *blake3::hash(bytes).as_bytes() }
        }
        None => Seen::Absent,
    }
}

impl Fingerprints {
    fn lock(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Records what Ruqoku now knows of a file; None forgets it.
    fn set(&self, path: &Path, seen: Option<Seen>) {
        let mut b = self.lock();
        b.epoch += 1;
        let epoch = b.epoch;
        b.noted.insert(path.to_path_buf(), epoch);
        match seen {
            Some(s) => b.seen.insert(path.to_path_buf(), s),
            None => b.seen.remove(path),
        };
    }

    /// Notes a file as it was read: its content and metadata from the same
    /// open file, or None when there was none.
    pub fn note_read(&self, path: &Path, read: Option<(&[u8], &std::fs::Metadata)>) {
        self.set(path, Some(seen_of(read)));
    }

    /// Notes a file never read as missing, as Ruqoku found it.
    pub fn note_absent_unless_seen(&self, path: &Path) {
        if !self.lock().seen.contains_key(path) {
            self.set(path, Some(Seen::Absent));
        }
    }

    /// Notes what Ruqoku just wrote, or removed (`None`).
    fn note_written(&self, path: &Path, bytes: Option<&[u8]>) {
        let seen = match bytes {
            Some(b) => {
                let meta = std::fs::metadata(path).ok();
                Seen::Present {
                    len: b.len() as u64,
                    modified: meta.and_then(|m| m.modified().ok()),
                    hash: *blake3::hash(b).as_bytes(),
                }
            }
            None => Seen::Absent,
        };
        self.set(path, Some(seen));
    }

    /// Forgets a file: the next write goes ahead whatever is on disk (the
    /// writer chose "Keep mine", AS-12).
    pub fn forget(&self, path: &Path) {
        self.set(path, None);
    }

    /// A counter that moves on whenever a file is noted or forgotten.
    pub fn epoch(&self) -> u64 {
        self.lock().epoch
    }

    /// Whether `path` was noted or forgotten after `epoch`: what was found
    /// of it before then is out of date.
    pub fn noted_since(&self, path: &Path, epoch: u64) -> bool {
        self.lock().noted.get(path).is_some_and(|e| *e > epoch)
    }

    /// The file as it is now, when it is not as Ruqoku last saw it or was
    /// never seen; None when it is. Nothing is noted, so that a rescan can
    /// look at a file and leave it to the writer to take what it found
    /// (AS-18).
    pub fn peek(&self, path: &Path) -> io::Result<Option<Found>> {
        let known = self.lock().seen.get(path).cloned();
        let meta = match std::fs::metadata(path) {
            Ok(m) => Some(m),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        match (&known, &meta) {
            // No file, and none before, or never seen: nothing to take.
            (Some(Seen::Absent) | None, None) => return Ok(None),
            (Some(Seen::Present { len, modified, .. }), Some(m)) if *len == m.len() && *modified == m.modified().ok() => {
                return Ok(None);
            }
            _ => {}
        }
        let read = match fsx::read_with_meta(path) {
            Ok(r) => Some(r),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let seen = seen_of(read.as_ref().map(|(b, m)| (b.as_slice(), m)));
        match (&known, &seen) {
            (Some(Seen::Absent) | None, Seen::Absent) => return Ok(None),
            // Touched but not changed.
            (Some(Seen::Present { hash: a, .. }), Seen::Present { hash: b, .. }) if a == b => return Ok(None),
            _ => {}
        }
        Ok(Some(Found { path: path.to_path_buf(), bytes: read.map(|(b, _)| b), seen }))
    }

    /// Takes what [`Self::peek`] found as what Ruqoku has read.
    pub fn take(&self, found: &Found) {
        self.set(&found.path, Some(found.seen.clone()));
    }

    /// Whether the file is as Ruqoku last saw it. A file never seen counts
    /// as unchanged. Only the size and time are compared until they differ;
    /// then the content decides, so a tool that rewrites a file unchanged is
    /// not taken for an edit.
    pub fn check(&self, path: &Path) -> OnDisk {
        let Some(seen) = self.lock().seen.get(path).cloned() else { return OnDisk::Unchanged };
        let now = match fsx::read_with_meta(path) {
            Ok(r) => Some(r),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            // Unreadable now: the write reports whatever is wrong.
            Err(_) => return OnDisk::Unchanged,
        };
        match (&seen, now) {
            (Seen::Absent, None) => OnDisk::Unchanged,
            (Seen::Absent, Some(_)) | (Seen::Present { .. }, None) => OnDisk::Changed,
            (Seen::Present { len, modified, hash }, Some((bytes, meta))) => {
                if *len == meta.len() && *modified == meta.modified().ok() {
                    return OnDisk::Unchanged;
                }
                if *blake3::hash(&bytes).as_bytes() == *hash {
                    // Touched but not changed: remember the new time.
                    self.note_read(path, Some((&bytes, &meta)));
                    OnDisk::Unchanged
                } else {
                    OnDisk::Changed
                }
            }
        }
    }
}

// ------------------------------------------------------------------ the queue's state

/// An operation waiting to run, or to run again.
struct OpJob {
    op: Operation,
    retry_at: Option<Instant>,
    /// Files another program changed since Ruqoku last saw them: the
    /// operation waits until the writer settles each (AS-19, AS-12).
    held: Vec<PathBuf>,
}

/// The queue's bookkeeping. It takes the time as an argument and does no
/// I/O, so its timing is tested with made-up instants; the worker thread
/// does the writing.
#[derive(Default)]
struct State {
    jobs: HashMap<PathBuf, Job>,
    /// Paths being written right now.
    in_flight: Vec<PathBuf>,
    /// What the writes and the operation under way put in each file, so that
    /// a read meanwhile sees it (AS-18).
    writing: HashMap<PathBuf, Content>,
    failures: HashMap<PathBuf, WriteError>,
    /// Writes held because someone else changed the file (AS-12). Newer
    /// content for the file replaces the held content.
    conflicts: HashMap<PathBuf, Job>,
    /// Operations in the order submitted; the first may be running.
    ops: VecDeque<OpJob>,
    op_running: bool,
    shutdown: bool,
    generation: u64,
    /// Bumped whenever the status may have changed; the UI polls it.
    version: u64,
}

/// A write taken from the queue to be done.
struct Write {
    path: PathBuf,
    content: Content,
    folder: Folder,
    generation: u64,
}

impl State {
    fn submit(&mut self, path: &Path, folder: Folder, content: Content, immediate: bool, now: Instant) {
        self.generation += 1;
        let generation = self.generation;
        self.version += 1;
        // A held write keeps the newest content for when the writer decides.
        if let Some(j) = self.conflicts.get_mut(path) {
            j.content = content;
            j.folder = j.folder.then(folder);
            j.generation = generation;
            return;
        }
        match self.jobs.get_mut(path) {
            Some(j) => {
                j.content = content;
                j.folder = j.folder.then(folder);
                j.last = now;
                j.immediate |= immediate;
                j.generation = generation;
            }
            None => {
                let job = Job { content, folder, first: now, last: now, immediate, retry_at: None, generation };
                self.jobs.insert(path.to_path_buf(), job);
            }
        }
    }

    /// Queues an operation. Pending writes to its files are superseded: the
    /// operation carries the newer content.
    fn submit_op(&mut self, mut op: Operation) {
        // A superseded write that was to create its item's folder hands
        // that on to the operation.
        for (p, j) in &self.jobs {
            if op.touches(p) {
                op.inherit_folder(p, j.folder);
            }
        }
        self.jobs.retain(|p, _| !op.touches(p));
        self.conflicts.retain(|p, _| !op.touches(p));
        self.failures.retain(|p, _| !op.touches(p));
        self.ops.push_back(OpJob { op, retry_at: None, held: Vec::new() });
        self.version += 1;
    }

    /// Makes every pending write due now, failing ones included.
    fn kick(&mut self) {
        for j in self.jobs.values_mut() {
            j.immediate = true;
            j.retry_at = None;
        }
        for o in &mut self.ops {
            o.retry_at = None;
        }
        self.version += 1;
    }

    /// Whether a pending operation changes `p`: a write to it waits.
    fn held_by_op(&self, p: &Path) -> bool {
        self.ops.iter().any(|o| o.op.touches(p))
    }

    /// Takes the operation due at `now`, if any: the first one, alone.
    fn take_op(&mut self, now: Instant) -> Option<Operation> {
        if self.op_running {
            return None;
        }
        let first = self.ops.front()?;
        if first.retry_at.is_some_and(|r| r > now) || !first.held.is_empty() {
            return None;
        }
        self.op_running = true;
        let op = self.ops.pop_front()?.op;
        for (path, content) in op_contents(&op) {
            self.writing.insert(path, content);
        }
        Some(op)
    }

    /// Puts back an operation taken by [`State::take_op`] that would write
    /// over `changed`, files someone else wrote: it waits for the writer,
    /// and the operations after it wait too.
    fn hold_op(&mut self, op: Operation, changed: Vec<PathBuf>) {
        tracing::warn!(op = op.name(), "a file changed outside Ruqoku; the operation is held");
        self.op_running = false;
        self.version += 1;
        for p in op.paths() {
            self.writing.remove(p);
        }
        self.ops.push_front(OpJob { op, retry_at: None, held: changed });
    }

    /// The operation held for a file someone else wrote, if any.
    fn held_op(&mut self, path: &Path) -> Option<&mut OpJob> {
        self.ops.front_mut().filter(|o| o.held.iter().any(|p| p == path))
    }

    /// The content `path` will have once everything queued is written, if
    /// anything queued writes it: newest first.
    fn pending(&self, path: &Path) -> Option<Content> {
        if let Some(j) = self.jobs.get(path).or_else(|| self.conflicts.get(path)) {
            return Some(j.content.clone());
        }
        for o in self.ops.iter().rev() {
            if let Some((_, c)) = op_contents(&o.op).into_iter().rev().find(|(p, _)| p == path) {
                return Some(c);
            }
        }
        self.writing.get(path).cloned()
    }

    /// Takes the writes due at `now`, those that create their folder first,
    /// and marks them in flight. Also returns when the next write falls due.
    fn take_due(&mut self, now: Instant, timing: &Timing) -> (Vec<Write>, Option<Instant>) {
        let mut due = Vec::new();
        let mut next: Option<Instant> = None;
        for o in &self.ops {
            if let Some(r) = o.retry_at {
                next = Some(next.map_or(r, |n| n.min(r)));
            }
        }
        for (path, j) in &self.jobs {
            if self.held_by_op(path) {
                continue;
            }
            let at = due_at(j, timing);
            if at <= now {
                due.push(Write {
                    path: path.clone(),
                    content: j.content.clone(),
                    folder: j.folder,
                    generation: j.generation,
                });
            } else {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
        // A new item's folder is made before its other files are written.
        due.sort_by_key(|w| !w.folder.creates());
        for w in &due {
            self.jobs.remove(&w.path);
            self.in_flight.push(w.path.clone());
            self.writing.insert(w.path.clone(), w.content.clone());
        }
        (due, next)
    }

    /// Records how a write taken by [`State::take_due`] went.
    fn finish(&mut self, w: Write, result: Result<(), WriteError>, now: Instant, timing: &Timing) {
        if let Some(i) = self.in_flight.iter().position(|p| *p == w.path) {
            self.in_flight.swap_remove(i);
        }
        self.writing.remove(&w.path);
        self.version += 1;
        let e = match result {
            Ok(()) => {
                self.failures.remove(&w.path);
                return;
            }
            Err(e) => e,
        };
        // An operation submitted meanwhile carries newer content for the
        // file, and checks it again itself.
        if let Some(o) = self.ops.iter_mut().find(|o| o.op.touches(&w.path)) {
            o.op.inherit_folder(&w.path, w.folder);
            self.failures.remove(&w.path);
            return;
        }
        if e == WriteError::Conflict {
            tracing::warn!("a file changed outside Ruqoku; the write is held");
            // Newer content submitted meanwhile is held instead.
            let newer = self.jobs.remove(&w.path).filter(|n| n.generation > w.generation);
            let held = newer.unwrap_or(Job {
                content: w.content,
                folder: w.folder,
                first: now,
                last: now,
                immediate: true,
                retry_at: None,
                generation: w.generation,
            });
            self.failures.remove(&w.path);
            self.conflicts.insert(w.path, held);
            return;
        }
        tracing::warn!(error = %e, "write failed");
        self.failures.insert(w.path.clone(), e);
        // Keep the content (AS-6) unless newer content superseded it.
        let retry_at = now + timing.retry;
        match self.jobs.get_mut(&w.path) {
            Some(newer) if newer.generation > w.generation => {
                newer.retry_at = newer.retry_at.or(Some(retry_at));
                newer.folder = w.folder.then(newer.folder);
            }
            _ => {
                let job = Job {
                    content: w.content,
                    folder: w.folder,
                    first: now,
                    last: now,
                    immediate: true,
                    retry_at: Some(retry_at),
                    generation: w.generation,
                };
                self.jobs.insert(w.path, job);
            }
        }
    }

    /// Records how an operation taken by [`State::take_op`] went. One that
    /// stopped short goes back to the front, to be tried again.
    fn finish_op(&mut self, op: Operation, result: Result<(), OpError>, now: Instant, timing: &Timing) {
        self.op_running = false;
        self.version += 1;
        let paths: Vec<PathBuf> = op.paths().map(Path::to_path_buf).collect();
        for p in &paths {
            self.writing.remove(p);
        }
        match result {
            Ok(()) => {
                for p in &paths {
                    self.failures.remove(p);
                }
            }
            Err(e) => {
                let error = match e {
                    OpError::Failed(e) => e,
                    OpError::Crashed => WriteError::Io { kind: io::ErrorKind::Interrupted, message: "stopped".into() },
                };
                tracing::warn!(op = op.name(), error = %error, "an operation stopped short");
                if let Some(p) = paths.first() {
                    self.failures.insert(p.clone(), error);
                }
                self.ops.push_front(OpJob { op, retry_at: Some(now + timing.retry), held: Vec::new() });
            }
        }
    }

    /// Whether every write has been attempted: nothing is in flight, and
    /// whatever is pending waits only to be retried.
    fn attempted(&self) -> bool {
        self.in_flight.is_empty()
            && !self.op_running
            && self.jobs.values().all(|j| j.retry_at.is_some())
            && (self.ops.front().is_some_and(|o| !o.held.is_empty()) || self.ops.iter().all(|o| o.retry_at.is_some()))
    }

    fn idle(&self) -> bool {
        self.jobs.is_empty() && self.in_flight.is_empty() && self.ops.is_empty() && !self.op_running
    }

    fn status(&self) -> SaveStatus {
        if let Some((p, e)) = self.failures.iter().min_by(|a, b| a.0.cmp(b.0)) {
            return SaveStatus::Failed(Failure { path: p.clone(), error: e.clone() });
        }
        let held = self.ops.front().and_then(|o| o.held.first());
        if let Some(p) = self.conflicts.keys().min().or(held) {
            return SaveStatus::Conflict(p.clone());
        }
        if self.idle() { SaveStatus::Saved } else { SaveStatus::Saving }
    }
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    done: Condvar,
    timing: Timing,
    committer: Box<dyn Committer>,
    seen: Fingerprints,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct SaveQueue {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl SaveQueue {
    pub fn new() -> SaveQueue {
        Self::with(Timing::default(), Box::new(fsx::Real))
    }

    pub fn with(timing: Timing, committer: Box<dyn Committer>) -> SaveQueue {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            cv: Condvar::new(),
            done: Condvar::new(),
            timing,
            committer,
            seen: Fingerprints::default(),
        });
        let s = shared.clone();
        let worker =
            std::thread::Builder::new().name("ruqoku-save".into()).spawn(move || worker(s)).expect("spawn save thread");
        SaveQueue { shared, worker: Some(worker) }
    }

    fn submit(&self, path: &Path, folder: Folder, content: Content, immediate: bool) {
        self.shared.state().submit(path, folder, content, immediate, Instant::now());
        self.shared.cv.notify_all();
    }

    /// What Ruqoku has seen of each file (AS-19). Whoever reads a project
    /// file notes it here.
    pub fn fingerprints(&self) -> &Fingerprints {
        &self.shared.seen
    }

    /// A text change: written after the idle delay, or the max delay during
    /// continuous typing (AS-2).
    pub fn text_changed(&self, path: &Path, folder: Folder, doc: Document, blank: Vec<usize>) {
        self.submit(path, folder, Content::Text { doc, blank }, false);
    }

    /// Plain text typed by the writer (a synopsis, notes), written like body
    /// text (AS-2, SH-8). Empty text removes the file (PF-2).
    pub fn plain_changed(&self, path: &Path, folder: Folder, text: &str) {
        let content = if text.is_empty() { Content::Absent } else { Content::Bytes(Arc::new(text.as_bytes().to_vec())) };
        self.submit(path, folder, content, false);
    }

    /// A structure or metadata write: written immediately (AS-3).
    pub fn write_now(&self, path: &Path, folder: Folder, bytes: Vec<u8>) {
        self.submit(path, folder, Content::Bytes(Arc::new(bytes)), true);
    }

    /// Runs an operation that changes several files (§14.5), after the
    /// operations submitted before it.
    pub fn run_op(&self, op: Operation) {
        if op.is_empty() {
            return;
        }
        self.shared.state().submit_op(op);
        self.shared.cv.notify_all();
    }

    /// Writes everything pending now, without waiting for the writes (the AS-2
    /// flush triggers). Safe to call on the UI thread.
    pub fn flush_soon(&self) {
        self.shared.state().kick();
        self.shared.cv.notify_all();
    }

    /// Writes everything pending now and waits until each write has been
    /// attempted (AS-5, AS-7). Returns the failures. It blocks for as long as
    /// the writes take, up to `timeout`: the UI thread calls it only through
    /// the background executor (AR-21), or [`Self::flush_soon`] instead.
    /// Writes held as conflicts are not failures; they wait for the writer.
    pub fn flush(&self, timeout: Duration) -> Result<(), Vec<Failure>> {
        let deadline = Instant::now() + timeout;
        let mut st = self.shared.state();
        st.kick();
        self.shared.cv.notify_all();
        while !st.attempted() {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            st = self.shared.done.wait_timeout(st, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
        if st.failures.is_empty() && st.idle() {
            Ok(())
        } else {
            let mut f: Vec<Failure> =
                st.failures.iter().map(|(p, e)| Failure { path: p.clone(), error: e.clone() }).collect();
            let pending = st.jobs.keys().chain(st.in_flight.iter()).cloned().collect::<Vec<_>>();
            let ops = st.ops.iter().filter_map(|o| o.op.paths().next().map(Path::to_path_buf));
            for p in pending.into_iter().chain(ops) {
                if !st.failures.contains_key(&p) && !f.iter().any(|x| x.path == p) {
                    f.push(Failure { path: p, error: WriteError::TimedOut });
                }
            }
            f.sort_by(|a, b| a.path.cmp(&b.path));
            Err(f)
        }
    }

    pub fn status(&self) -> SaveStatus {
        self.shared.state().status()
    }

    /// A counter that changes whenever the status may have changed.
    pub fn version(&self) -> u64 {
        self.shared.state().version
    }

    /// Whether any write is failing (AS-7).
    pub fn is_failing(&self) -> bool {
        !self.shared.state().failures.is_empty()
    }

    /// Whether `path` has a write waiting, under way or held: its content in
    /// memory is newer than the file (AS-18).
    pub fn is_pending(&self, path: &Path) -> bool {
        let st = self.shared.state();
        st.jobs.contains_key(path)
            || st.in_flight.iter().any(|p| p == path)
            || st.conflicts.contains_key(path)
            || st.held_by_op(path)
            // An operation under way, before or after its check (AS-19).
            || st.writing.contains_key(path)
    }

    /// The pending content for a failing path, for "Save a copy elsewhere…" (AS-6).
    pub fn pending_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        self.pending(path).map(|c| c.bytes())
    }

    /// What `path` will hold once the queue has written it, when a write or
    /// operation for it is waiting or under way: a read sees its own writes.
    pub fn pending(&self, path: &Path) -> Option<Content> {
        self.shared.state().pending(path)
    }

    pub fn failing_paths(&self) -> Vec<PathBuf> {
        let st = self.shared.state();
        let mut v: Vec<PathBuf> = st.failures.keys().cloned().collect();
        v.sort();
        v
    }

    /// Gives up on every failing write (the user chose to discard, AS-7).
    pub fn discard_failing(&self) {
        let mut st = self.shared.state();
        let failing: Vec<PathBuf> = st.failures.keys().cloned().collect();
        for p in failing {
            st.jobs.remove(&p);
            st.ops.retain(|o| o.op.paths().next() != Some(p.as_path()));
        }
        st.failures.clear();
        st.version += 1;
    }

    // ------------------------------------------------------------ conflicts (AS-12)

    /// Files whose write is held because someone else changed them.
    pub fn conflicts(&self) -> Vec<PathBuf> {
        let st = self.shared.state();
        let held = st.ops.front().map(|o| o.held.as_slice()).unwrap_or_default();
        let mut v: Vec<PathBuf> = st.conflicts.keys().chain(held).cloned().collect();
        v.sort();
        v
    }

    /// "Keep mine": the held content is written over the other version.
    pub fn keep_mine(&self, path: &Path) {
        self.settle(path, true, Operation::ordered("keep_mine"));
    }

    /// "Use theirs": the held content is dropped. Whoever reads the file
    /// again notes the other version.
    pub fn use_theirs(&self, path: &Path) {
        self.settle(path, false, Operation::ordered("use_theirs"));
    }

    /// Settles a file held because someone else wrote it (AS-12): writes
    /// the held content over theirs (`keep_mine`) or drops it. `first`, such
    /// as the snapshot of the version given up, is written before anything
    /// else happens to the file.
    pub fn settle(&self, path: &Path, keep_mine: bool, first: Operation) {
        let mut st = self.shared.state();
        if let Some(j) = st.conflicts.remove(path) {
            let mut op = first;
            if keep_mine {
                self.shared.seen.forget(path);
                match j.content {
                    Content::Absent => op.remove(path.to_path_buf()),
                    content => op.write(path.to_path_buf(), j.folder, content),
                }
            }
            if !op.is_empty() {
                st.submit_op(op);
            }
            st.version += 1;
        } else if let Some(o) = st.held_op(path) {
            o.held.retain(|p| p != path);
            if keep_mine {
                self.shared.seen.forget(path);
            } else {
                o.op.drop_path(path);
                // What was typed while the operation waited goes with it.
                st.jobs.remove(path);
                st.failures.remove(path);
            }
            // The held operation has not begun: `first` can go before it.
            if !first.is_empty() {
                st.ops.push_front(OpJob { op: first, retry_at: None, held: Vec::new() });
            }
            st.version += 1;
        }
        drop(st);
        self.shared.cv.notify_all();
    }

    // ------------------------------------------------------------ emergency (AS-9)

    /// Every text waiting to be written — writes pending, held as conflicts
    /// or part of an operation not yet done — for the emergency write after
    /// a crash. It must not wait on a thread that may be the one that
    /// failed: when the state stays locked it gives up.
    pub fn unsaved(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut st = None;
        for _ in 0..50 {
            match self.shared.state.try_lock() {
                Ok(g) => {
                    st = Some(g);
                    break;
                }
                Err(TryLockError::Poisoned(e)) => {
                    st = Some(e.into_inner());
                    break;
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        let Some(st) = st else { return Vec::new() };
        let mut paths: Vec<&PathBuf> = st.jobs.keys().chain(st.conflicts.keys()).chain(st.writing.keys()).collect();
        for o in &st.ops {
            paths.extend(o.op.steps().iter().filter_map(|s| match s {
                journal::OpStep::Write { path, .. } => Some(path),
                _ => None,
            }));
        }
        paths.sort();
        paths.dedup();
        // The newest content of each, as a read would see it.
        paths.into_iter().filter_map(|p| Some((p.clone(), st.pending(p)?.recoverable()?))).collect()
    }
}

impl Default for SaveQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SaveQueue {
    fn drop(&mut self) {
        let _ = self.flush(Duration::from_secs(10));
        self.shared.state().shutdown = true;
        self.shared.cv.notify_all();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn due_at(j: &Job, t: &Timing) -> Instant {
    if let Some(r) = j.retry_at {
        return r;
    }
    if j.immediate {
        return j.last;
    }
    (j.last + t.idle).min(j.first + t.max)
}

/// The content each file of an operation ends with, in step order.
fn op_contents(op: &Operation) -> Vec<(PathBuf, Content)> {
    op.steps()
        .iter()
        .filter_map(|s| match s {
            journal::OpStep::Write { path, content, .. } => Some((path.clone(), content.clone())),
            journal::OpStep::Remove { path } => Some((path.clone(), Content::Absent)),
            _ => None,
        })
        .collect()
}

/// The files an operation writes or removes that someone else changed.
fn changed_targets(op: &Operation, seen: &Fingerprints) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    for s in op.steps() {
        if let journal::OpStep::Write { path, .. } | journal::OpStep::Remove { path } = s
            && !v.contains(path)
            && seen.check(path) == OnDisk::Changed
        {
            v.push(path.clone());
        }
    }
    v
}

fn worker(s: Arc<Shared>) {
    let mut st = s.state();
    loop {
        if st.shutdown {
            return;
        }
        let now = Instant::now();
        // Writes already due go first: an operation may write into the folder
        // of an item whose metadata was queued just before it.
        let (due, next) = st.take_due(now, &s.timing);
        if due.is_empty() {
            if let Some(mut op) = st.take_op(now) {
                drop(st);
                // AS-19: an operation not begun yet never writes over someone else's version.
                let changed = if op.committed() { Vec::new() } else { changed_targets(&op, &s.seen) };
                if !changed.is_empty() {
                    st = s.state();
                    st.hold_op(op, changed);
                    s.done.notify_all();
                    continue;
                }
                let mut written = Vec::new();
                let r = journal::run(&mut op, s.committer.as_ref(), &mut written);
                for (p, bytes) in written {
                    s.seen.note_written(&p, bytes.as_deref());
                }
                st = s.state();
                st.finish_op(op, r, Instant::now(), &s.timing);
                s.done.notify_all();
                continue;
            }
            st = match next {
                Some(n) => s.cv.wait_timeout(st, n.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0,
                None => s.cv.wait(st).unwrap_or_else(|e| e.into_inner()),
            };
            continue;
        }
        drop(st);
        let results: Vec<_> = due
            .into_iter()
            .map(|w| {
                let r = write(&w.path, w.folder, &w.content, s.committer.as_ref(), &s.seen);
                (w, r)
            })
            .collect();
        st = s.state();
        let now = Instant::now();
        for (w, r) in results {
            st.finish(w, r, now, &s.timing);
        }
        s.done.notify_all();
    }
}

fn write(path: &Path, folder: Folder, content: &Content, c: &dyn Committer, seen: &Fingerprints) -> Result<(), WriteError> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if matches!(folder, Folder::Item { .. }) && fsx::is_redirection(dir) {
        return Err(WriteError::Redirected);
    }
    // AS-19: never over someone else's version.
    if seen.check(path) == OnDisk::Changed {
        return Err(WriteError::Conflict);
    }
    if let Content::Absent = content {
        fsx::remove_durable(path)?;
        seen.note_written(path, None);
        return Ok(());
    }
    if !dir.is_dir() {
        if !folder.creates() {
            return Err(WriteError::FolderRemoved);
        }
        fsx::create_dir_durable(dir)?;
    }
    let bytes = content.bytes();
    fsx::write_atomic_with(path, &bytes, c)?;
    seen.note_written(path, Some(&bytes));
    Ok(())
}

/// The queue's timing, over made-up instants.
#[cfg(test)]
mod timing_tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn timing() -> Timing {
        Timing { idle: 40 * MS, max: 200 * MS, retry: 30 * MS }
    }

    fn text(s: &str) -> Content {
        Content::Text { doc: notation::read_document(s), blank: Vec::new() }
    }

    fn written(w: &[Write]) -> Vec<(PathBuf, String)> {
        w.iter().map(|w| (w.path.clone(), String::from_utf8(w.content.bytes()).unwrap())).collect()
    }

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    /// AS-2: text is written once it has been still for the idle delay, with
    /// the latest content only.
    #[test]
    fn text_waits_for_the_idle_delay_and_coalesces() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        st.submit(&path("a"), Folder::Existing, text("一"), false, t0);
        st.submit(&path("a"), Folder::Existing, text("一二"), false, t0 + 10 * MS);
        let (due, next) = st.take_due(t0 + 49 * MS, &t);
        assert!(due.is_empty());
        assert_eq!(next, Some(t0 + 50 * MS));
        assert_eq!(st.status(), SaveStatus::Saving);
        let (due, next) = st.take_due(t0 + 50 * MS, &t);
        assert_eq!(written(&due), [(path("a"), "一二\n".into())]);
        assert_eq!(next, None);
        for w in due {
            st.finish(w, Ok(()), t0 + 51 * MS, &t);
        }
        assert_eq!(st.status(), SaveStatus::Saved);
    }

    /// AS-2: continuous typing is written at least every max delay.
    #[test]
    fn continuous_changes_are_written_by_the_max_delay() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        let mut first_write = None;
        for i in 0..30 {
            let now = t0 + 10 * i * MS;
            st.submit(&path("a"), Folder::Existing, text(&"字".repeat(i as usize + 1)), false, now);
            if !st.take_due(now, &t).0.is_empty() {
                first_write = Some(now - t0);
                break;
            }
        }
        assert_eq!(first_write, Some(200 * MS));
    }

    /// AS-3: structure and metadata are due at once; a flush makes
    /// everything due, writes waiting for a retry included.
    #[test]
    fn immediate_writes_and_kicks() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        st.submit(&path("item.toml"), Folder::Existing, Content::Bytes(Arc::new(b"x".to_vec())), true, t0);
        st.submit(&path("text.txt"), Folder::Existing, text("あ"), false, t0);
        let (due, next) = st.take_due(t0, &t);
        assert_eq!(written(&due), [(path("item.toml"), "x".into())]);
        assert_eq!(next, Some(t0 + 40 * MS));
        st.finish(due.into_iter().next().unwrap(), Err(io::Error::other("disk full").into()), t0, &t);
        assert!(st.take_due(t0, &t).0.is_empty());
        st.kick();
        let mut paths: Vec<PathBuf> = st.take_due(t0, &t).0.into_iter().map(|w| w.path).collect();
        paths.sort();
        assert_eq!(paths, [path("item.toml"), path("text.txt")]);
    }

    /// AS-6, AS-7: a failed write keeps its content, reports the failure and
    /// is tried again after the retry delay; success clears the failure.
    #[test]
    fn failed_writes_are_kept_and_retried() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        st.submit(&path("a"), Folder::Existing, text("新"), true, t0);
        let w = st.take_due(t0, &t).0.pop().unwrap();
        assert!(!st.attempted(), "in flight");
        st.finish(w, Err(io::Error::other("disk full").into()), t0 + MS, &t);
        assert!(st.attempted(), "only a retry is left");
        assert_eq!(st.status(), SaveStatus::Failed(Failure { path: path("a"), error: io::Error::other("disk full").into() }));
        let (due, next) = st.take_due(t0 + 30 * MS, &t);
        assert!(due.is_empty());
        assert_eq!(next, Some(t0 + 31 * MS));
        let (due, _) = st.take_due(t0 + 31 * MS, &t);
        assert_eq!(written(&due), [(path("a"), "新\n".into())]);
        st.finish(due.into_iter().next().unwrap(), Ok(()), t0 + 32 * MS, &t);
        assert_eq!(st.status(), SaveStatus::Saved);
    }

    /// Content submitted while a write is in flight replaces it if that write
    /// fails, and keeps the folder the failed write was to create.
    #[test]
    fn newer_content_supersedes_a_failed_write() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        st.submit(&path("a"), Folder::Item { create: true }, text("古"), true, t0);
        let w = st.take_due(t0, &t).0.pop().unwrap();
        st.submit(&path("a"), Folder::Item { create: false }, text("新"), false, t0 + MS);
        st.finish(w, Err(io::Error::other("disk full").into()), t0 + 2 * MS, &t);
        let (due, _) = st.take_due(t0 + 32 * MS, &t);
        assert_eq!(written(&due), [(path("a"), "新\n".into())]);
        assert_eq!(due[0].folder, Folder::Item { create: true });
    }

    /// A failed write that an operation superseded meanwhile is not tried
    /// again after it: the operation carries the newer content.
    #[test]
    fn an_operation_supersedes_a_failed_write() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        st.submit(&path("a"), Folder::Item { create: true }, text("古"), true, t0);
        let w = st.take_due(t0, &t).0.pop().unwrap();
        let mut op = Operation::ordered("split");
        op.write(path("a"), Folder::Item { create: false }, text("新"));
        st.submit_op(op);
        st.finish(w, Err(io::Error::other("disk full").into()), t0 + 2 * MS, &t);
        assert!(st.jobs.is_empty() && st.failures.is_empty());
        let op = st.take_op(t0 + 3 * MS).unwrap();
        assert!(matches!(op.steps(), [journal::OpStep::Write { folder: Folder::Item { create: true }, .. }]));
    }

    /// Writes that create their folder go before the files written into it.
    #[test]
    fn folders_are_created_first() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        for (name, folder) in [
            ("items/A/text.txt", Folder::Item { create: false }),
            ("project.ruqoku", Folder::Existing),
            ("items/A/item.toml", Folder::Item { create: true }),
        ] {
            st.submit(&path(name), folder, Content::Bytes(Arc::new(Vec::new())), true, t0);
        }
        let due = st.take_due(t0, &t).0;
        assert_eq!(due.len(), 3);
        assert_eq!(due[0].path, path("items/A/item.toml"));
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;
    use crate::fsx::Step;
    use crate::journal::Operation;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tempfile::TempDir;

    fn fast() -> Timing {
        Timing { idle: Duration::from_millis(20), max: Duration::from_millis(100), retry: Duration::from_millis(10) }
    }

    /// Waits for a condition the worker thread brings about; gives up after
    /// a generous time, so a slow machine does not fail the test.
    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The worker writes by itself once the text is still.
    #[test]
    fn text_is_written_without_a_flush() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        q.text_changed(&p, Folder::Existing, notation::read_document("一"), vec![]);
        q.text_changed(&p, Folder::Existing, notation::read_document("一二"), vec![]);
        wait_until("the write never landed", || q.status() == SaveStatus::Saved);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "一二\n");
    }

    /// `flush_soon` returns at once and the write still lands without the
    /// idle delay.
    #[test]
    fn flush_soon_writes_without_waiting() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        let slow =
            Timing { idle: Duration::from_secs(600), max: Duration::from_secs(600), retry: Duration::from_secs(600) };
        let q = SaveQueue::with(slow, Box::new(fsx::Real));
        q.text_changed(&p, Folder::Existing, notation::read_document("今"), vec![]);
        q.flush_soon();
        wait_until("the write never landed", || q.status() == SaveStatus::Saved);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "今\n");
    }

    #[test]
    fn flush_and_blank_paragraphs() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        let q = SaveQueue::with(Timing::default(), Box::new(fsx::Real));
        q.text_changed(&p, Folder::Existing, notation::read_document("あ\n\u{3000}"), vec![1]);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "あ\n\n");
    }

    /// Fails every write at a chosen step until told to stop.
    #[derive(Clone)]
    struct Flaky {
        failing: Arc<AtomicBool>,
        step: Step,
    }
    impl Committer for Flaky {
        fn before(&self, step: Step) -> std::io::Result<()> {
            if step == self.step && self.failing.load(Ordering::SeqCst) {
                return Err(std::io::Error::other("disk full"));
            }
            Ok(())
        }
    }

    /// No data loss under failure injection: whatever step fails, the file
    /// holds the old or the new content, the queue reports the failure, keeps
    /// the text and retries by itself until it succeeds (AS-4, AS-6).
    #[test]
    fn failure_keeps_text_and_retries() {
        for step in fsx::STEPS {
            if step == Step::FlushDir {
                continue; // after the rename; the content is already in place
            }
            let d = TempDir::new().unwrap();
            let p = d.path().join("text.txt");
            std::fs::write(&p, "old\n").unwrap();
            let disk = Flaky { failing: Arc::new(AtomicBool::new(true)), step };
            let q = SaveQueue::with(fast(), Box::new(disk.clone()));
            q.text_changed(&p, Folder::Existing, notation::read_document("new"), vec![]);
            let r = q.flush(Duration::from_secs(5));
            assert!(r.is_err(), "{step:?}");
            assert!(matches!(q.status(), SaveStatus::Failed(_)));
            assert!(q.is_failing());
            assert_eq!(std::fs::read_to_string(&p).unwrap(), "old\n");
            // The text is kept; it is out of reach only while a retry is writing it.
            wait_until(&format!("{step:?}: text not kept"), || q.pending_bytes(&p).is_some_and(|b| b == b"new\n"));
            // Newer text during the failure is not lost either.
            q.text_changed(&p, Folder::Existing, notation::read_document("newer"), vec![]);
            disk.failing.store(false, Ordering::SeqCst);
            wait_until(&format!("{step:?}: never recovered"), || q.status() == SaveStatus::Saved);
            assert_eq!(std::fs::read_to_string(&p).unwrap(), "newer\n", "{step:?}");
            let names: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(names.len(), 1, "{step:?}: {names:?}");
        }
    }

    /// Holds every write before its first step until opened.
    #[derive(Clone, Default)]
    struct Gate(Arc<(Mutex<bool>, Condvar)>);

    impl Gate {
        fn open(&self) {
            *self.0.0.lock().unwrap() = true;
            self.0.1.notify_all();
        }
    }

    impl Committer for Gate {
        fn before(&self, step: Step) -> std::io::Result<()> {
            if step == Step::CreateTemp {
                let open = self.0.0.lock().unwrap();
                drop(self.0.1.wait_while(open, |open| !*open).unwrap());
            }
            Ok(())
        }
    }

    /// A flush that times out while a write is still in progress is not a success (AS-7).
    #[test]
    fn flush_timeout_with_write_in_flight_is_an_error() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        let gate = Gate::default();
        let q = SaveQueue::with(fast(), Box::new(gate.clone()));
        q.text_changed(&p, Folder::Existing, notation::read_document("x"), vec![]);
        let (r, status) = (q.flush(Duration::from_millis(50)), q.status());
        gate.open(); // before any assert, so that a failure does not leave the worker held
        assert_eq!(r.map_err(|f| f.into_iter().map(|f| f.path).collect::<Vec<_>>()), Err(vec![p.clone()]));
        assert_eq!(status, SaveStatus::Saving);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "x\n");
    }

    #[test]
    fn removed_folder_is_an_error() {
        let d = TempDir::new().unwrap();
        for folder in [Folder::Existing, Folder::Item { create: false }] {
            let p = d.path().join("gone").join("text.txt");
            let q = SaveQueue::with(fast(), Box::new(fsx::Real));
            q.text_changed(&p, folder, notation::read_document("x"), vec![]);
            assert!(q.flush(Duration::from_secs(2)).is_err(), "{folder:?}");
            assert!(!d.path().join("gone").exists());
            q.discard_failing();
            assert_eq!(q.status(), SaveStatus::Saved);
        }
    }

    /// A new item's folder and the state folder are created; the text written
    /// into a new item in the same batch lands after its folder exists.
    #[test]
    fn folders_created_when_asked() {
        let d = TempDir::new().unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let state = d.path().join(".ruqoku").join("workspace.json");
        q.write_now(&state, Folder::Create, b"{}".to_vec());
        let item = d.path().join("items").join("A");
        q.text_changed(&item.join("text.txt"), Folder::Item { create: false }, notation::read_document("本文"), vec![]);
        q.write_now(&item.join("item.toml"), Folder::Item { create: true }, b"kind = \"text\"\n".to_vec());
        // A rename before the first write lands must not lose the folder creation.
        q.write_now(&item.join("item.toml"), Folder::Item { create: false }, b"kind = \"folder\"\n".to_vec());
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&state).unwrap(), "{}");
        assert_eq!(std::fs::read_to_string(item.join("item.toml")).unwrap(), "kind = \"folder\"\n");
        assert_eq!(std::fs::read_to_string(item.join("text.txt")).unwrap(), "本文\n");
    }

    /// An operation supersedes writes to its files submitted before it, and
    /// holds back writes to them submitted after it until it is done.
    #[test]
    fn operations_supersede_and_hold_back_writes() {
        let d = TempDir::new().unwrap();
        let a = d.path().join("a.txt");
        let b = d.path().join("b.txt");
        let gate = Gate::default();
        let q = SaveQueue::with(fast(), Box::new(gate.clone()));
        q.text_changed(&a, Folder::Existing, notation::read_document("old"), vec![]);
        let mut op = Operation::journaled(d.path(), "split");
        op.write(a.clone(), Folder::Existing, Content::Bytes(Arc::new(b"from op\n".to_vec())));
        op.write(b.clone(), Folder::Existing, Content::Bytes(Arc::new(b"tail\n".to_vec())));
        q.run_op(op);
        q.text_changed(&a, Folder::Existing, notation::read_document("newest"), vec![]);
        gate.open();
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "newest\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "tail\n");
        assert!(!crate::journal::journal_dir(d.path()).join("x").exists());
        assert_eq!(std::fs::read_dir(crate::journal::journal_dir(d.path())).unwrap().count(), 0);
    }

    /// A file an operation is writing is pending: a rescan does not take it
    /// as someone else's change (AS-18).
    #[test]
    fn a_running_operation_is_pending() {
        let d = TempDir::new().unwrap();
        let a = d.path().join("a.txt");
        let gate = Gate::default();
        let q = SaveQueue::with(fast(), Box::new(gate.clone()));
        let mut op = Operation::journaled(d.path(), "split");
        op.write(a.clone(), Folder::Existing, Content::Bytes(Arc::new(b"from op\n".to_vec())));
        q.run_op(op);
        let started = Instant::now();
        while q.shared.state().ops.len() == 1 && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let taken = q.shared.state().ops.is_empty();
        let pending = q.is_pending(&a);
        gate.open();
        assert!(taken, "the operation was not started");
        assert!(pending);
        q.flush(Duration::from_secs(5)).unwrap();
        assert!(!q.is_pending(&a));
    }

    /// AS-19, AS-12: a file changed by someone else is not overwritten; the
    /// write is held, takes newer content, and goes ahead on "Keep mine".
    #[test]
    fn a_file_changed_elsewhere_is_not_overwritten() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        std::fs::write(&p, "mine\n").unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let (bytes, meta) = fsx::read_with_meta(&p).unwrap();
        q.fingerprints().note_read(&p, Some((&bytes, &meta)));
        // Touched but unchanged is not a conflict.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&p, "mine\n").unwrap();
        q.text_changed(&p, Folder::Existing, notation::read_document("edited"), vec![]);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "edited\n");
        // Someone else writes: our next write is held.
        std::fs::write(&p, "their version\n").unwrap();
        q.text_changed(&p, Folder::Existing, notation::read_document("again"), vec![]);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "their version\n");
        assert_eq!(q.status(), SaveStatus::Conflict(p.clone()));
        assert_eq!(q.conflicts(), [p.clone()]);
        assert!(q.is_pending(&p));
        q.text_changed(&p, Folder::Existing, notation::read_document("latest"), vec![]);
        assert_eq!(q.pending_bytes(&p).unwrap(), b"latest\n");
        q.keep_mine(&p);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "latest\n");
        assert_eq!(q.status(), SaveStatus::Saved);
        // "Use theirs" drops what was held.
        std::fs::write(&p, "theirs again\n").unwrap();
        q.text_changed(&p, Folder::Existing, notation::read_document("dropped"), vec![]);
        q.flush(Duration::from_secs(5)).unwrap();
        q.use_theirs(&p);
        assert_eq!(q.status(), SaveStatus::Saved);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "theirs again\n");
    }

    /// AS-19: an operation does not write over a file someone else changed
    /// either; it waits, and the operations after it wait too.
    #[test]
    fn an_operation_waits_on_a_file_changed_elsewhere() {
        let d = TempDir::new().unwrap();
        let (a, b) = (d.path().join("a.txt"), d.path().join("b.txt"));
        std::fs::write(&a, "mine\n").unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let (bytes, meta) = fsx::read_with_meta(&a).unwrap();
        q.fingerprints().note_read(&a, Some((&bytes, &meta)));
        std::fs::write(&a, "their version\n").unwrap();
        let op = |text: &str| {
            let mut op = Operation::journaled(d.path(), "split");
            op.write(a.clone(), Folder::Existing, Content::Bytes(Arc::new(text.as_bytes().to_vec())));
            op.write(b.clone(), Folder::Existing, Content::Bytes(Arc::new(b"tail\n".to_vec())));
            op
        };
        q.run_op(op("head\n"));
        let mut later = Operation::ordered("later");
        later.write(d.path().join("c.txt"), Folder::Existing, Content::Bytes(Arc::new(b"c\n".to_vec())));
        q.run_op(later);
        assert!(q.flush(Duration::from_secs(5)).is_err(), "held, not written");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "their version\n");
        assert!(!b.exists() && !d.path().join("c.txt").exists());
        assert_eq!(q.status(), SaveStatus::Conflict(a.clone()));
        assert_eq!(q.conflicts(), [a.clone()]);
        // "Use theirs" leaves that file out, with what was typed meanwhile; the rest goes ahead.
        q.text_changed(&a, Folder::Existing, notation::read_document("typed while held"), vec![]);
        q.use_theirs(&a);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(q.status(), SaveStatus::Saved);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "their version\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "tail\n");
        assert_eq!(std::fs::read_to_string(d.path().join("c.txt")).unwrap(), "c\n");
        // "Keep mine" writes over theirs.
        let (bytes, meta) = fsx::read_with_meta(&a).unwrap();
        q.fingerprints().note_read(&a, Some((&bytes, &meta)));
        std::fs::write(&a, "theirs again\n").unwrap();
        q.run_op(op("head again\n"));
        assert!(q.flush(Duration::from_secs(5)).is_err());
        q.keep_mine(&a);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "head again\n");
        assert_eq!(q.status(), SaveStatus::Saved);
    }

    /// PF-2: empty plain text removes its file.
    #[test]
    fn empty_plain_text_removes_the_file() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("synopsis.txt");
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        q.plain_changed(&p, Folder::Existing, "あらすじ");
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "あらすじ");
        q.plain_changed(&p, Folder::Existing, "");
        q.flush(Duration::from_secs(5)).unwrap();
        assert!(!p.exists());
    }

    /// AS-9: what is still to be written is at hand for an emergency write.
    #[test]
    fn unsaved_texts_are_listed() {
        let d = TempDir::new().unwrap();
        let gate = Gate::default();
        let q = SaveQueue::with(fast(), Box::new(gate.clone()));
        let p = d.path().join("text.txt");
        q.text_changed(&p, Folder::Existing, notation::read_document("未保存"), vec![]);
        q.plain_changed(&d.path().join("notes.txt"), Folder::Existing, "");
        let u = q.unsaved();
        gate.open();
        assert_eq!(u, [(p, "未保存\n".as_bytes().to_vec())]);
    }

    /// An item folder that is a link is never written into (SP-6, PF-17).
    #[cfg(unix)]
    #[test]
    fn redirected_item_folder_refused() {
        let d = TempDir::new().unwrap();
        let outside = d.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(d.path().join("items")).unwrap();
        std::os::unix::fs::symlink(&outside, d.path().join("items").join("A")).unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        for create in [false, true] {
            q.write_now(&d.path().join("items").join("A").join("item.toml"), Folder::Item { create }, b"x".to_vec());
            assert!(q.flush(Duration::from_secs(2)).is_err());
            q.discard_failing();
        }
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }
}
