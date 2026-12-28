//! Debounced, coalesced, atomic writes on a background thread.
//!
//! Text is handed over as an immutable [`Document`] snapshot (cheap: paragraphs
//! are shared) and serialised on the background thread, so typing is never
//! blocked by a save.
//!
//! Writes to different files are independent and land in no particular order,
//! except that writes which create their folder go first. The latest content
//! submitted for a file is the one that ends up on disk.
//!
//! Operations that change several files ([`Operation`]) run on the
//! same thread, one at a time and in the order submitted. An operation
//! supersedes writes to its files submitted before it, and writes to its
//! files submitted after it wait until it is done.
//!
//! Before each write the file on disk is compared with what Ruqoku last read
//! or wrote there ([`Fingerprints`]). A file someone else changed is
//! not overwritten: the write is held as a conflict until the writer chooses.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::doc::Document;
use crate::fsx::{self, Committer};
use crate::i18n::Lang;
use crate::import;
use crate::journal::{self, OpError, OpStep, Operation};
use crate::notation;
use crate::project::originals;
use crate::timestamp::{Day, Timestamp};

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
    /// As [`Folder::Create`], for a file outside the project that holds some
    /// of the writer's text: nobody else on the computer may read it.
    Private,
    /// An item's folder. It is never written into through a redirection,
    /// and is created only for an item not yet on disk.
    Item { create: bool },
    /// A folder inside an item's folder, such as a saved page's `assets/`.
    /// It is created when missing, but the item's folder never is, and
    /// neither is written into through a redirection.
    InItem,
}

impl Folder {
    pub(crate) fn creates(self) -> bool {
        matches!(self, Folder::Create | Folder::Private | Folder::Item { create: true } | Folder::InItem)
    }

    /// Whether writing into `dir` would go through a redirection that this
    /// kind of folder refuses.
    pub(crate) fn redirected(self, dir: &Path) -> bool {
        match self {
            Folder::Item { .. } => fsx::is_redirection(dir),
            Folder::InItem => fsx::is_redirection(dir) || fsx::is_redirection(fsx::parent_dir(dir)),
            Folder::Existing | Folder::Create | Folder::Private => false,
        }
    }

    /// Creates `dir` for a write when this kind of folder may be created.
    /// Only the last folder of an [`Folder::InItem`] path is made.
    pub(crate) fn create(self, dir: &Path) -> Result<(), WriteError> {
        if !self.creates() || (self == Folder::InItem && !fsx::parent_dir(dir).is_dir()) {
            return Err(WriteError::FolderRemoved);
        }
        fsx::create_dir_durable(dir)?;
        Ok(())
    }

    pub(crate) fn then(self, newer: Folder) -> Folder {
        match (self, newer) {
            (Folder::Item { create: a }, Folder::Item { create: b }) => Folder::Item { create: a || b },
            _ => newer,
        }
    }
}

#[derive(Clone)]
pub enum Content {
    Bytes(Arc<Vec<u8>>),
    /// A document body; `blank` lists paragraphs written as blank.
    Text {
        doc: Document,
        blank: Vec<usize>,
    },
    /// No file: a file that is empty by nature is removed.
    Absent,
}

impl Content {
    pub(crate) fn bytes(&self) -> Vec<u8> {
        match self {
            Content::Bytes(b) => b.as_ref().clone(),
            Content::Text { doc, blank } => notation::write_document_with(doc, blank).into_bytes(),
            Content::Absent => Vec::new(),
        }
    }

    pub(crate) fn same_text(&self, other: &Content) -> bool {
        match (self, other) {
            (Content::Text { doc: a, blank: x }, Content::Text { doc: b, blank: y }) => a == b && x == y,
            (Content::Bytes(a), Content::Bytes(b)) => a == b,
            _ => self.bytes() == other.bytes(),
        }
    }

    pub fn recoverable(&self) -> Option<Vec<u8>> {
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
    generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("the folder is a link, which is not followed")]
    Redirected,
    #[error("the folder was removed")]
    FolderRemoved,
    #[error("the write did not finish in time")]
    TimedOut,
    #[error("it could not be read in time")]
    NotRead,
    #[error("the memo could not be put back")]
    NotRestored,
    #[error("the file was changed outside Ruqoku")]
    Conflict,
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
            WriteError::NotRead => lang.t("io.not_read"),
            WriteError::NotRestored => lang.t("memo.not_restored"),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    Saved,
    Saving,
    Failed(Failure),
    /// A file changed outside Ruqoku and the writer has to choose.
    Conflict(PathBuf),
}

/// Changes only when project content reaches disk, not when a window
/// moves, a flush is requested or a save fails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectRevision {
    version: u64,
    saved_at: Option<Timestamp>,
}

impl ProjectRevision {
    pub fn saved_on(self, day: Day) -> bool {
        self.saved_at.is_some_and(|at| at.local_date() == day)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    Absent,
    Unconfirmed,
    Present { len: u64, modified: Option<SystemTime>, hash: [u8; 32], utf8: bool },
}

impl Seen {
    fn present(bytes: &[u8], len: u64, modified: Option<SystemTime>) -> Seen {
        Self::validated(bytes, len, modified, std::str::from_utf8(bytes).is_ok())
    }

    fn validated(bytes: &[u8], len: u64, modified: Option<SystemTime>, utf8: bool) -> Seen {
        let hash = *blake3::hash(bytes).as_bytes();
        Seen::Present { len, modified, hash, utf8 }
    }

    fn same_content(&self, other: &Seen) -> bool {
        match (self, other) {
            (Seen::Absent, Seen::Absent) => true,
            (Seen::Present { hash: a, .. }, Seen::Present { hash: b, .. }) => a == b,
            _ => false,
        }
    }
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
/// read or written. Shared by the queue, which checks them
/// before each write, and by whatever reads files on any thread.
#[derive(Clone, Default)]
pub struct Fingerprints(Arc<Mutex<Book>>);

#[derive(Default)]
struct Book {
    seen: HashMap<PathBuf, Seen>,
    identities: HashMap<PathBuf, fsx::Identity>,
    noted: HashMap<PathBuf, u64>,
    epoch: u64,
    changed: HashSet<PathBuf>,
}

impl Book {
    fn note(&mut self, path: &Path, seen: Option<Seen>) {
        self.epoch += 1;
        self.noted.insert(path.to_path_buf(), self.epoch);
        match seen {
            Some(s) => self.seen.insert(path.to_path_buf(), s),
            None => self.seen.remove(path),
        };
    }
}

/// A file as found on disk, read without noting it: someone else's
/// version, until Ruqoku takes it with [`Fingerprints::take`].
#[derive(Clone, Debug)]
pub struct Found {
    pub path: PathBuf,
    /// None when there is no file.
    pub bytes: Option<Vec<u8>>,
    seen: Seen,
    identity: Option<fsx::Identity>,
}

/// Which version of a file a reader was given. The text goes on to a view, a
/// count or a command while the file can change again, so whoever keeps it
/// asks [`SaveQueue::accept`] first.
#[derive(Clone)]
pub struct Version {
    path: PathBuf,
    epoch: u64,
    held: Held,
}

#[derive(Clone)]
enum Held {
    File(Seen, Option<fsx::Identity>),
    Queued(Content),
}

/// What became of a [`Version`] by the time its text is to be kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepted {
    /// It is what Ruqoku had last seen, or is about to write.
    Known,
    /// Another program wrote it. Ruqoku has now seen it, so whatever was
    /// worked out from the text before it is out of date.
    New,
    /// Something newer was taken since. The file has to be read again.
    Stale,
}

impl Version {
    pub(crate) fn queued(path: &Path, epoch: u64, content: Content) -> Version {
        Version { path: path.to_path_buf(), epoch, held: Held::Queued(content) }
    }

    pub(crate) fn is_queued(&self) -> bool {
        matches!(self.held, Held::Queued(_))
    }

    pub(crate) fn not_utf8(&self) -> bool {
        matches!(self.held, Held::File(Seen::Present { utf8: false, .. }, _))
    }

    /// Whether the file still has the size and time it was read with, to be
    /// asked where it was read once everything else is. It tells of a change
    /// that no rescan has come across yet.
    pub fn is_current(&self) -> bool {
        let Held::File(seen, _) = &self.held else { return true };
        match (seen, std::fs::metadata(&self.path)) {
            (Seen::Present { len, modified, .. }, Ok(m)) => *len == m.len() && *modified == m.modified().ok(),
            (Seen::Absent, Err(e)) => e.kind() == io::ErrorKind::NotFound,
            _ => false,
        }
    }
}

impl std::fmt::Debug for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Version").field("path", &self.path).finish()
    }
}

/// Windows needs a handle to get the file number. Discovery, saves and
/// reloads collect it, not a second open while noting a read.
fn read_identity(path: &Path, meta: &std::fs::Metadata) -> Option<fsx::Identity> {
    cfg!(unix).then(|| fsx::identity(path, meta))
}

fn seen_of(read: Option<(&[u8], &std::fs::Metadata)>) -> Seen {
    match read {
        Some((bytes, meta)) => Seen::present(bytes, meta.len(), meta.modified().ok()),
        None => Seen::Absent,
    }
}

impl Fingerprints {
    fn lock(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn last_seen(&self, path: &Path) -> Option<Seen> {
        self.lock().seen.get(path).cloned()
    }

    fn set(&self, path: &Path, seen: Option<Seen>) {
        self.lock().note(path, seen);
    }

    /// Notes a file as it was read: its content and metadata from the same
    /// open file, or None when there was none.
    pub fn note_read(&self, path: &Path, read: Option<(&[u8], &std::fs::Metadata)>) {
        if let Some(identity) = read.and_then(|(_, meta)| read_identity(path, meta)) {
            self.identify(path, identity);
        }
        self.set(path, Some(seen_of(read)));
    }

    pub(crate) fn seems_unchanged(&self, path: &Path, meta: &std::fs::Metadata) -> bool {
        let Ok(modified) = meta.modified() else { return false };
        matches!(
            self.lock().seen.get(path),
            Some(Seen::Present { len, modified: Some(m), .. }) if *len == meta.len() && *m == modified
        )
    }

    pub(crate) fn look_without_accepting(
        &self,
        path: &Path,
        epoch: u64,
        read: Option<(&[u8], &std::fs::Metadata, bool)>,
    ) -> Version {
        let identity = read.and_then(|(_, meta, _)| read_identity(path, meta));
        let seen = match read {
            Some((bytes, meta, utf8)) => Seen::validated(bytes, meta.len(), meta.modified().ok(), utf8),
            None => Seen::Absent,
        };
        self.look(path, seen.clone(), identity);
        Version { path: path.to_path_buf(), epoch, held: Held::File(seen, identity) }
    }

    fn look(&self, path: &Path, found: Seen, identity: Option<fsx::Identity>) {
        let mut b = self.lock();
        match b.seen.get_mut(path) {
            None => {
                if let Some(identity) = identity {
                    b.identities.insert(path.to_path_buf(), identity);
                }
                b.note(path, Some(found));
            }
            Some(known) if known.same_content(&found) => *known = found,
            Some(_) => {
                b.changed.insert(path.to_path_buf());
            }
        }
    }

    fn accept(&self, path: &Path, epoch: u64, seen: &Seen, identity: Option<fsx::Identity>) -> Accepted {
        let mut b = self.lock();
        if b.seen.get(path).is_some_and(|known| known.same_content(seen)) {
            return Accepted::Known;
        }
        if b.noted.get(path).is_some_and(|at| *at > epoch) {
            return Accepted::Stale;
        }
        if let Some(identity) = identity {
            b.identities.insert(path.to_path_buf(), identity);
        }
        b.note(path, Some(seen.clone()));
        Accepted::New
    }

    pub(crate) fn look_again(&self, found: &Found) {
        let mut b = self.lock();
        if !b.seen.get(&found.path).is_some_and(|known| known.same_content(&found.seen)) {
            b.changed.insert(found.path.clone());
        }
    }

    /// The files found changed since the last call, for a rescan to look at.
    pub fn take_changed(&self) -> HashSet<PathBuf> {
        std::mem::take(&mut self.lock().changed)
    }

    pub(crate) fn identify(&self, path: &Path, id: fsx::Identity) {
        self.lock().identities.insert(path.to_owned(), id);
    }

    pub(crate) fn identity(&self, path: &Path) -> Option<fsx::Identity> {
        self.lock().identities.get(path).copied()
    }

    pub(crate) fn invalidate(&self, path: &Path) {
        self.set(path, Some(Seen::Unconfirmed));
    }

    pub(crate) fn unconfirmed(&self, path: &Path) -> bool {
        matches!(self.lock().seen.get(path), Some(Seen::Unconfirmed))
    }

    fn holds(&self, path: &Path, bytes: &[u8]) -> bool {
        match self.lock().seen.get(path) {
            Some(Seen::Present { len, hash, .. }) => {
                *len == bytes.len() as u64 && blake3::hash(bytes).as_bytes() == hash
            }
            Some(Seen::Absent) => bytes.is_empty(),
            Some(Seen::Unconfirmed) | None => false,
        }
    }

    /// Whether the file held text of another encoding when last seen.
    fn not_utf8(&self, path: &Path) -> bool {
        matches!(self.lock().seen.get(path), Some(Seen::Present { utf8: false, .. }))
    }

    /// Whether the file is known to hold UTF-8, or not to exist.
    fn is_utf8(&self, path: &Path) -> bool {
        matches!(self.lock().seen.get(path), Some(Seen::Absent | Seen::Present { utf8: true, .. }))
    }

    pub(crate) fn baseline(&self, path: &Path) -> io::Result<Option<journal::Stamp>> {
        let seen = match self.last_seen(path) {
            Some(known) => known,
            None => self.peek(path)?.map_or(Seen::Absent, |f| f.seen),
        };
        Ok(match seen {
            Seen::Present { len, hash, .. } => Some((len, hash)),
            Seen::Absent | Seen::Unconfirmed => None,
        })
    }

    pub(crate) fn note_written(&self, path: &Path, bytes: Option<&[u8]>) {
        let seen = match bytes {
            Some(b) => {
                let meta = std::fs::metadata(path).ok();
                if let Some(m) = &meta {
                    self.identify(path, fsx::identity(path, m));
                }
                Seen::present(b, b.len() as u64, meta.and_then(|m| m.modified().ok()))
            }
            None => Seen::Absent,
        };
        self.set(path, Some(seen));
    }

    pub(crate) fn moved(&self, from: &Path, to: &Path) {
        {
            let mut b = self.lock();
            if let Some(id) = b.identities.remove(from) {
                b.identities.insert(to.to_owned(), id);
            }
        }
        let old = self.last_seen(from);
        self.set(from, Some(Seen::Absent));
        self.set(to, old);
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
    /// look at a file and leave it to the writer to take what it found.
    /// Its content decides.
    pub fn peek(&self, path: &Path) -> io::Result<Option<Found>> {
        self.peek_at(path, path)
    }

    pub(crate) fn peek_quickly(&self, path: &Path) -> io::Result<Option<Found>> {
        if std::fs::metadata(path).is_ok_and(|meta| self.seems_unchanged(path, &meta)) {
            return Ok(None);
        }
        self.peek(path)
    }

    /// Compare a file moved by another program with the content last
    /// read at its old location, without accepting either change yet.
    pub(crate) fn peek_at(&self, previous: &Path, path: &Path) -> io::Result<Option<Found>> {
        let known = self.last_seen(previous);
        let read = match fsx::read_with_meta(path) {
            Ok(r) => Some(r),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let seen = seen_of(read.as_ref().map(|(b, m)| (b.as_slice(), m)));
        match (&known, &seen) {
            (Some(Seen::Absent) | None, Seen::Absent) => return Ok(None),
            (Some(Seen::Present { hash: a, .. }), Seen::Present { hash: b, .. }) if a == b => return Ok(None),
            _ => {}
        }
        let identity = read.as_ref().map(|(_, meta)| fsx::identity(path, meta));
        Ok(Some(Found { path: path.to_path_buf(), bytes: read.map(|(b, _)| b), seen, identity }))
    }

    pub fn is_tracked(&self, path: &Path) -> bool {
        self.lock().seen.contains_key(path)
    }

    /// Takes what [`Self::peek`] found as what Ruqoku has read.
    pub fn take(&self, found: &Found) {
        if let Some(identity) = found.identity {
            self.identify(&found.path, identity);
        }
        self.set(&found.path, Some(found.seen.clone()));
    }

    pub(crate) fn ensure_unchanged(&self, path: &Path) -> Result<(), WriteError> {
        match self.check(path)? {
            OnDisk::Unchanged => Ok(()),
            OnDisk::Changed => Err(WriteError::Conflict),
        }
    }

    /// Whether the file is as Ruqoku last saw it. A file never seen counts
    /// as unchanged. The content decides: a tool that rewrites a file as it
    /// was is not taken for an edit, and an edit that leaves the size and
    /// the time as they were still is one.
    pub fn check(&self, path: &Path) -> io::Result<OnDisk> {
        let Some(seen) = self.last_seen(path) else { return Ok(OnDisk::Unchanged) };
        let meta = match std::fs::metadata(path) {
            Ok(m) => Some(m),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok(match (&seen, meta) {
            (Seen::Absent | Seen::Unconfirmed, None) => OnDisk::Unchanged,
            (Seen::Absent | Seen::Unconfirmed, Some(_)) | (Seen::Present { .. }, None) => OnDisk::Changed,
            (Seen::Present { len, .. }, Some(m)) if *len != m.len() => OnDisk::Changed,
            (Seen::Present { .. }, Some(_)) => {
                let (bytes, meta) = match fsx::read_with_meta(path) {
                    Ok(r) => r,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(OnDisk::Changed),
                    Err(e) => return Err(e),
                };
                let found = seen_of(Some((&bytes, &meta)));
                if !seen.same_content(&found) {
                    return Ok(OnDisk::Changed);
                }
                if seen != found
                    && let Some(known) = self.lock().seen.get_mut(path).filter(|known| known.same_content(&found))
                {
                    *known = found;
                }
                OnDisk::Unchanged
            }
        })
    }
}

struct OpJob {
    op: Operation,
    retry_at: Option<Instant>,
    held: Vec<PathBuf>,
}

#[derive(Default)]
struct State {
    jobs: HashMap<PathBuf, Job>,
    writing: HashMap<PathBuf, Content>,
    failures: HashMap<PathBuf, WriteError>,
    conflicts: HashMap<PathBuf, Job>,
    ops: VecDeque<OpJob>,
    op_running: Option<PathBuf>,
    kept_outside: bool,
    moving: Vec<(PathBuf, PathBuf)>,
    vacating_dirs: Vec<PathBuf>,
    shutdown: bool,
    generation: u64,
    version: u64,
    project_revision: ProjectRevision,
}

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

    fn submit_op(&mut self, mut op: Operation) {
        self.generation += 1;
        for (p, j) in &self.jobs {
            if op.touches(p) {
                op.inherit_folder(p, j.folder);
            }
        }
        self.jobs.retain(|p, _| !op.touches(p));
        self.conflicts.retain(|p, _| !op.touches(p));
        self.failures.retain(|p, _| !op.touches(p));
        // The editor has already switched to the new paths. Pending edits
        // follow their files, but cannot run until the move has committed.
        for (from, to) in op.moves() {
            for jobs in [&mut self.jobs, &mut self.conflicts] {
                if let Some(job) = jobs.remove(from) {
                    jobs.insert(to.to_owned(), job);
                    if let Some(failure) = self.failures.remove(from) {
                        self.failures.insert(to.to_owned(), failure);
                    }
                }
            }
        }
        self.ops.push_back(OpJob { op, retry_at: None, held: Vec::new() });
        self.version += 1;
    }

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

    fn held_by_op(&self, p: &Path) -> bool {
        self.ops.iter().any(|o| o.op.touches(p) || o.op.moves().any(|(_, to)| p == to))
    }

    /// An immediate flush can make a new item's notes due before the
    /// operation that creates its folder. Wait without treating the notes
    /// as part of that operation: their contents still have to be written.
    fn waits_for_item_folder(&self, path: &Path) -> bool {
        self.ops.iter().flat_map(|o| o.op.steps()).any(|step| match step {
            journal::OpStep::MakeDir { path: dir } => path.starts_with(dir),
            journal::OpStep::Write { path: creator, folder: Folder::Item { create: true }, .. } => {
                path.starts_with(fsx::parent_dir(creator))
            }
            _ => false,
        })
    }

    fn operation_path(op: &Operation) -> PathBuf {
        op.paths().next().map(Path::to_owned).unwrap_or_else(|| PathBuf::from(op.name()))
    }

    fn take_op(&mut self, now: Instant) -> Option<Operation> {
        if self.op_running.is_some() {
            return None;
        }
        let first = self.ops.front()?;
        if first.retry_at.is_some_and(|r| r > now) || !first.held.is_empty() {
            return None;
        }
        self.op_running = Some(Self::operation_path(&first.op));
        let op = self.ops.pop_front().expect("the first operation was just read").op;
        self.moving = op.moves().map(|(a, b)| (a.to_owned(), b.to_owned())).collect();
        self.vacating_dirs = op
            .steps()
            .iter()
            .filter_map(|step| match step {
                OpStep::RemoveEmpty { path } => Some(path.clone()),
                _ => None,
            })
            .collect();
        for (path, content) in op_contents(&op) {
            self.writing.insert(path, content);
        }
        Some(op)
    }

    fn held_op(&mut self, path: &Path) -> Option<&mut OpJob> {
        self.ops.front_mut().filter(|o| o.held.iter().any(|p| p == path))
    }

    // The index describes the entire visible tree. Accepting someone else's
    // version also abandons the uncommitted moves that depended on ours.
    // Typing is independent: put pending edits back on the surviving paths.
    fn abandon_tree(&mut self, index: &Path) -> bool {
        // A split, merge or import already changed the open buffers. Its
        // text and snapshots must be saved as a unit with its index.
        if self.ops.iter().any(|job| {
            !job.op.committed()
                && job.op.touches(index)
                && job.op.steps().iter().any(|step| match step {
                    OpStep::Write { path, .. } => path != index,
                    OpStep::MakeDir { path } => {
                        self.jobs.keys().chain(self.conflicts.keys()).any(|p| p.starts_with(path))
                    }
                    _ => false,
                })
        }) {
            return false;
        }
        for job in self.ops.iter().rev().filter(|o| !o.op.committed() && o.op.touches(index)) {
            for (from, to) in job.op.moves().rev() {
                for jobs in [&mut self.jobs, &mut self.conflicts] {
                    if let Some(job) = jobs.remove(to) {
                        jobs.insert(from.to_owned(), job);
                    }
                }
                self.failures.remove(to);
            }
        }
        self.ops.retain(|o| o.op.committed() || !o.op.touches(index));
        self.jobs.remove(index);
        self.conflicts.remove(index);
        self.failures.remove(index);
        self.version += 1;
        true
    }

    fn discard_writes_until_move(&mut self, path: &Path) {
        for job in &mut self.ops {
            job.op.drop_path(path);
            if job.op.moves().any(|(from, _)| from == path) {
                break;
            }
        }
        self.jobs.remove(path);
        self.failures.remove(path);
    }

    fn before_queued_moves<'a>(&'a self, mut path: &'a Path) -> &'a Path {
        for o in self.ops.iter().rev() {
            if let Some((from, _)) = o.op.moves().find(|(_, to)| *to == path) {
                path = from;
            }
        }
        path
    }

    fn pending<'a>(&'a self, mut path: &'a Path) -> Option<Content> {
        if let Some(j) = self.jobs.get(path).or_else(|| self.conflicts.get(path)) {
            return Some(j.content.clone());
        }
        for o in self.ops.iter().rev() {
            if let Some((from, _)) = o.op.moves().find(|(_, to)| *to == path) {
                path = from;
            }
            if let Some((_, c)) = op_contents(&o.op).into_iter().rev().find(|(p, _)| p == path) {
                return Some(c);
            }
        }
        if let Some((from, _)) = self.moving.iter().find(|(_, to)| to == path) {
            path = from;
        }
        self.writing.get(path).cloned()
    }

    fn take_due(&mut self, now: Instant, timing: &Timing) -> (Vec<Write>, Option<Instant>) {
        let mut due = Vec::new();
        let mut next: Option<Instant> = None;
        for o in &self.ops {
            if let Some(r) = o.retry_at {
                next = Some(next.map_or(r, |n| n.min(r)));
            }
        }
        for (path, j) in &self.jobs {
            if self.held_by_op(path) || self.waits_for_item_folder(path) {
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
        due.sort_by_key(|w| !w.folder.creates());
        for w in &due {
            self.jobs.remove(&w.path);
            self.writing.insert(w.path.clone(), w.content.clone());
        }
        (due, next)
    }

    fn finish(&mut self, mut w: Write, result: Result<(), WriteError>, now: Instant, timing: &Timing) {
        self.writing.remove(&w.path);
        self.version += 1;
        let e = match result {
            Ok(()) => {
                self.failures.remove(&w.path);
                if !matches!(w.folder, Folder::Create | Folder::Private) {
                    self.project_revision = ProjectRevision { version: self.version, saved_at: Some(Timestamp::now()) };
                }
                return;
            }
            Err(e) => e,
        };
        for o in &mut self.ops {
            if o.op.touches(&w.path) {
                o.op.inherit_folder(&w.path, w.folder);
                self.failures.remove(&w.path);
                return;
            }
            if let Some((_, to)) = o.op.moves().find(|(from, _)| *from == w.path) {
                w.path = to.to_owned();
            }
        }
        let job = Job {
            content: w.content,
            folder: w.folder,
            first: now,
            last: now,
            immediate: true,
            retry_at: None,
            generation: w.generation,
        };
        if e == WriteError::Conflict {
            tracing::warn!("a file changed outside Ruqoku; the write is held");
            let newer = self.jobs.remove(&w.path).filter(|n| n.generation > w.generation);
            self.failures.remove(&w.path);
            self.conflicts.insert(w.path, newer.unwrap_or(job));
            return;
        }
        tracing::warn!(error = %e, "write failed");
        self.failures.insert(w.path.clone(), e);
        let retry_at = now + timing.retry;
        match self.jobs.get_mut(&w.path) {
            Some(newer) if newer.generation > w.generation => {
                newer.retry_at = newer.retry_at.or(Some(retry_at));
                newer.folder = w.folder.then(newer.folder);
            }
            _ => {
                self.jobs.insert(w.path, Job { retry_at: Some(retry_at), ..job });
            }
        }
    }

    fn finish_op(&mut self, op: Operation, result: Result<(), OpError>, now: Instant, timing: &Timing) {
        self.op_running = None;
        self.moving.clear();
        self.vacating_dirs.clear();
        self.version += 1;
        self.kept_outside |= op.kept_outside;
        for p in op.paths() {
            self.writing.remove(p);
            self.failures.remove(p);
        }
        let error = match result {
            Ok(()) => {
                self.project_revision = ProjectRevision { version: self.version, saved_at: Some(Timestamp::now()) };
                return;
            }
            Err(OpError::Conflicts(held)) => {
                tracing::warn!(op = op.name(), "a file changed outside Ruqoku; the operation is held");
                self.ops.push_front(OpJob { op, retry_at: None, held });
                return;
            }
            Err(OpError::Failed(e)) => e,
            Err(OpError::Crashed) => WriteError::Io { kind: io::ErrorKind::Interrupted, message: "stopped".into() },
        };
        tracing::warn!(op = op.name(), error = %error, "an operation stopped short");
        if let Some(p) = op.paths().next() {
            self.failures.insert(p.to_owned(), error);
        }
        self.ops.push_front(OpJob { op, retry_at: Some(now + timing.retry), held: Vec::new() });
    }

    fn attempted(&self) -> bool {
        self.writing.is_empty()
            && self.op_running.is_none()
            && self.ops.front().is_none_or(|o| !o.held.is_empty() || o.retry_at.is_some())
            && self
                .jobs
                .iter()
                .all(|(path, j)| j.retry_at.is_some() || self.held_by_op(path) || self.waits_for_item_folder(path))
    }

    fn idle(&self) -> bool {
        self.jobs.is_empty() && self.writing.is_empty() && self.ops.is_empty() && self.op_running.is_none()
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
    root: OnceLock<PathBuf>,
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
            root: OnceLock::new(),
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

    /// What Ruqoku has seen of each file. Whoever reads a project
    /// file notes it here.
    pub fn fingerprints(&self) -> &Fingerprints {
        &self.shared.seen
    }

    pub(crate) fn guard_project(&self, root: &Path) {
        let _ = self.shared.root.set(root.to_owned());
    }

    /// A read made between a tree edit and its commit still sees the
    /// previous file on disk, even across several queued renames.
    pub(crate) fn source_path(&self, path: &Path) -> PathBuf {
        let (next, moving) = {
            let st = self.shared.state();
            let next = st.before_queued_moves(path);
            let moving = st.moving.iter().find(|(_, to)| to == next).map(|(from, _)| from.clone());
            (next.to_owned(), moving)
        };
        // For A -> B -> C, A may already have moved to B while the first
        // operation is publishing its index. C is not on disk yet.
        moving.filter(|p| std::fs::symlink_metadata(p).is_ok()).unwrap_or(next)
    }

    /// Take this snapshot before listing siblings: a directory entry read
    /// during a rename can still name the old path after the job finishes.
    pub(crate) fn vacating_paths(&self) -> HashSet<PathBuf> {
        let state = self.shared.state();
        let queued = state.ops.iter().flat_map(|job| job.op.steps()).filter_map(|s| match s {
            OpStep::Move { from, .. } | OpStep::MoveDirectory { from, .. } => Some(from),
            OpStep::RemoveEmpty { path } => Some(path),
            _ => None,
        });
        state.moving.iter().map(|(src, _)| src).chain(&state.vacating_dirs).chain(queued).cloned().collect()
    }

    /// A text change: written after the idle delay, or the max delay during
    /// continuous typing.
    pub fn text_changed(&self, path: &Path, folder: Folder, doc: Document, blank: Vec<usize>) {
        self.submit(path, folder, Content::Text { doc, blank }, false);
    }

    /// Plain text typed by the writer (a synopsis, notes), written like body
    /// text. Empty text removes the file.
    pub fn plain_changed(&self, path: &Path, folder: Folder, text: &str) {
        let content = if text.is_empty() { Content::Absent } else { Content::Bytes(Arc::new(text.as_bytes().to_vec())) };
        self.submit(path, folder, content, false);
    }

    /// A structure or metadata write: written immediately.
    pub fn write_now(&self, path: &Path, folder: Folder, bytes: Vec<u8>) {
        self.submit(path, folder, Content::Bytes(Arc::new(bytes)), true);
    }

    /// Runs an operation that changes several files, after the
    /// operations submitted before it.
    pub fn run_op(&self, op: Operation) {
        if op.is_empty() {
            return;
        }
        self.shared.state().submit_op(op);
        self.shared.cv.notify_all();
    }

    /// Writes everything pending now, without waiting for the writes, as when
    /// the window loses focus or a document closes. Safe to call on the UI
    /// thread.
    pub fn flush_soon(&self) {
        self.shared.state().kick();
        self.shared.cv.notify_all();
    }

    /// Writes everything pending and waits for each attempt, up to `timeout`.
    /// Use [`Self::flush_soon`] to avoid blocking. Returns the failures,
    /// including a held operation but not individual writes held as conflicts.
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
            let batch = st.writing.keys().filter(|_| st.op_running.is_none());
            let pending = st.jobs.keys().chain(batch).chain(&st.op_running).cloned();
            let ops = st.ops.iter().map(|o| State::operation_path(&o.op));
            for p in pending.chain(ops) {
                if !f.iter().any(|x| x.path == p) {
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

    pub fn take_kept_outside(&self) -> bool {
        std::mem::take(&mut self.shared.state().kept_outside)
    }

    /// Identifies the last submitted write or file operation. Unlike
    /// `version`, a background retry doesn't invalidate a user decision.
    pub fn submission_generation(&self) -> u64 {
        self.shared.state().generation
    }

    /// Announces a write whose content is still being read. A decision made
    /// before it, such as to close without saving, doesn't cover it.
    pub fn expect_write(&self) {
        self.shared.state().generation += 1;
    }

    /// The current revision, only while nothing is pending or held.
    pub fn saved_revision(&self) -> Option<ProjectRevision> {
        let state = self.shared.state();
        (state.status() == SaveStatus::Saved).then_some(state.project_revision)
    }

    /// Whether `path` has a write waiting, under way or held: its content in
    /// memory is newer than the file.
    pub fn is_pending(&self, path: &Path) -> bool {
        let st = self.shared.state();
        st.jobs.contains_key(path)
            || st.conflicts.contains_key(path)
            || st.held_by_op(path)
            || st.ops.iter().any(|o| o.op.moves().any(|(from, _)| from == path))
            || st.moving.iter().any(|(a, b)| a == path || b == path)
            || st.writing.contains_key(path)
    }

    pub fn pending_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        self.pending(path).map(|c| c.bytes())
    }

    /// What `path` will hold once the queue has written it, when a write or
    /// operation for it is waiting or under way: a read sees its own writes.
    pub fn pending(&self, path: &Path) -> Option<Content> {
        self.shared.state().pending(path)
    }

    /// Whether what was read is still what a save of it would go over. If
    /// so, that is what Ruqoku has seen of the file from now on, and a
    /// change after it is held as a conflict. Only for a text about to be
    /// kept or acted on, in place of every older one.
    pub fn accept(&self, v: &Version) -> Accepted {
        match (&v.held, self.pending(&v.path)) {
            (Held::File(seen, identity), None) => self.shared.seen.accept(&v.path, v.epoch, seen, *identity),
            (_, queued) if self.is_known(v, queued.as_ref()) => Accepted::Known,
            _ => Accepted::Stale,
        }
    }

    /// Whether what was read is what Ruqoku had last seen, or is about to
    /// write, taking nothing.
    pub fn knows(&self, v: &Version) -> bool {
        self.is_known(v, self.pending(&v.path).as_ref())
    }

    fn is_known(&self, v: &Version, queued: Option<&Content>) -> bool {
        let seen = &self.shared.seen;
        match (&v.held, queued) {
            (Held::Queued(was), Some(now)) => was.same_text(now),
            (Held::Queued(was), None) => seen.holds(&v.path, &was.bytes()),
            (Held::File(Seen::Present { hash, .. }, _), Some(now)) => blake3::hash(&now.bytes()).as_bytes() == hash,
            (Held::File(..), Some(now)) => now.bytes().is_empty(),
            (Held::File(was, _), None) => seen.lock().seen.get(&v.path).is_some_and(|known| known.same_content(was)),
        }
    }

    /// Whether `path` was last seen to hold bytes that are not UTF-8, which
    /// no text read from it can put back. False once a write is waiting:
    /// that is Ruqoku's own text.
    pub(crate) fn not_utf8(&self, path: &Path) -> bool {
        self.pending(path).is_none()
            && [path, &self.source_path(path)].into_iter().any(|p| self.shared.seen.not_utf8(p))
    }

    /// Failed writes whose content can be saved elsewhere. Moves and
    /// removals have no bytes of their own.
    pub fn copyable_failures(&self) -> Vec<(PathBuf, Content)> {
        let st = self.shared.state();
        let mut failures: Vec<_> = st
            .failures
            .keys()
            .filter_map(|path| {
                let content = st.pending(path)?;
                (!matches!(content, Content::Absent)).then(|| (path.clone(), content))
            })
            .collect();
        failures.sort_by(|a, b| a.0.cmp(&b.0));
        failures
    }

    /// Gives up on every failing write (the user chose to discard).
    pub fn discard_failing(&self) {
        let mut st = self.shared.state();
        for p in std::mem::take(&mut st.failures).into_keys() {
            st.jobs.remove(&p);
            st.ops.retain(|o| o.op.paths().next() != Some(p.as_path()));
        }
        st.version += 1;
    }

    /// Files whose write is held because someone else changed them.
    pub fn conflicts(&self) -> Vec<PathBuf> {
        let st = self.shared.state();
        let held = st.ops.front().map(|o| o.held.as_slice()).unwrap_or_default();
        let mut v: Vec<PathBuf> = st.conflicts.keys().chain(held).cloned().collect();
        v.sort();
        v
    }

    /// "Keep mine": the held content is written over the other version.
    #[cfg(test)]
    pub(crate) fn keep_mine(&self, path: &Path) {
        self.shared.seen.set(path, None);
        self.settle(path, true, Operation::ordered("keep_mine"));
    }

    /// Returns false if dropping the index would also discard unsaved files.
    #[cfg(test)]
    pub(crate) fn use_theirs(&self, path: &Path) -> bool {
        self.settle(path, false, Operation::ordered("use_theirs"))
    }

    /// Settles a file held because someone else wrote it: writes
    /// the held content over theirs (`keep_mine`) or drops it. `first`, such
    /// as the snapshot of the version given up, is written before anything
    /// else happens to the file.
    pub(crate) fn settle(&self, path: &Path, keep_mine: bool, first: Operation) -> bool {
        let mut st = self.shared.state();
        if !keep_mine
            && self.shared.root.get().is_some_and(|root| path == root.join(crate::project::MANIFEST))
            && (st.conflicts.contains_key(path) || st.held_op(path).is_some())
        {
            if !st.abandon_tree(path) {
                return false;
            }
        } else if let Some(j) = st.conflicts.remove(path) {
            let mut op = first;
            if keep_mine {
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
            if !keep_mine {
                st.discard_writes_until_move(path);
            }
            if !first.is_empty() {
                st.ops.push_front(OpJob { op: first, retry_at: None, held: Vec::new() });
            }
            st.version += 1;
        }
        drop(st);
        self.shared.cv.notify_all();
        true
    }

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

fn changed_targets(op: &Operation, s: &Shared) -> Result<Vec<PathBuf>, WriteError> {
    if s.root.get().is_some_and(|root| op.paths().any(|p| fsx::redirected_in(root, p))) {
        return Err(WriteError::Redirected);
    }
    if op.committed() {
        return Ok(Vec::new());
    }
    let mut v: Vec<PathBuf> = Vec::new();
    for step in op.steps() {
        if let OpStep::Write { path, .. } | OpStep::Remove { path } = step
            && !v.contains(path)
            && s.seen.check(path)? == OnDisk::Changed
        {
            v.push(path.clone());
        }
    }
    Ok(v)
}

enum NextWork {
    Writes(Vec<Write>),
    Op(Operation),
    Wait(Option<Instant>),
    Shutdown,
}

fn take_next_work(st: &mut State, now: Instant, timing: &Timing) -> NextWork {
    if st.shutdown {
        return NextWork::Shutdown;
    }
    let (due, next) = st.take_due(now, timing);
    if !due.is_empty() {
        return NextWork::Writes(due);
    }
    if let Some(op) = st.take_op(now) {
        return NextWork::Op(op);
    }
    NextWork::Wait(next)
}

fn worker(s: Arc<Shared>) {
    let mut st = s.state();
    loop {
        let now = Instant::now();
        match take_next_work(&mut st, now, &s.timing) {
            NextWork::Shutdown => return,
            NextWork::Wait(next) => {
                st = match next {
                    Some(n) => {
                        s.cv.wait_timeout(st, n.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0
                    }
                    None => s.cv.wait(st).unwrap_or_else(|e| e.into_inner()),
                };
            }
            NextWork::Op(mut op) => {
                drop(st);
                let r = match changed_targets(&op, &s) {
                    Err(e) => Err(OpError::Failed(e)),
                    Ok(changed) if !changed.is_empty() => Err(OpError::Conflicts(changed)),
                    Ok(_) => keep_replaced(&op, &s)
                        .map_err(OpError::Failed)
                        .and_then(|()| journal::run(&mut op, s.committer.as_ref(), &s.seen)),
                };
                if r.is_ok() {
                    for (from, to) in op.moves() {
                        s.seen.moved(from, to);
                    }
                    for step in op.steps() {
                        if let OpStep::Move { to, missing: journal::MissingSource::EmptyDocument, .. } = step
                            && matches!(s.seen.last_seen(to), Some(Seen::Absent) | None)
                        {
                            s.seen.note_written(to, Some(b""));
                        }
                        if let OpStep::MakeDir { path } = step
                            && let Ok(meta) = std::fs::symlink_metadata(path)
                        {
                            s.seen.identify(path, fsx::identity(path, &meta));
                        }
                    }
                }
                st = s.state();
                st.finish_op(op, r, Instant::now(), &s.timing);
                s.done.notify_all();
            }
            NextWork::Writes(due) => {
                drop(st);
                let results: Vec<_> = due
                    .into_iter()
                    .map(|w| {
                        let r = write(&w, &s);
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
    }
}

/// Keeps a copy of a text file that is not UTF-8, as it is, before it is
/// replaced or removed. What was read of it may lack some of its characters,
/// so only its own bytes can give them back.
fn keep_original(path: &Path, s: &Shared) -> Result<(), WriteError> {
    let Some(root) = s.root.get().filter(|root| path.starts_with(root)) else { return Ok(()) };
    if !import::is_text_file(path) || s.seen.is_utf8(path) {
        return Ok(());
    }
    let bytes = match fsx::read_with_meta(path) {
        Ok((b, _)) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if std::str::from_utf8(&bytes).is_ok() {
        return Ok(());
    }
    originals::keep(root, path, &bytes, s.committer.as_ref())
}

fn keep_replaced(op: &Operation, s: &Shared) -> Result<(), WriteError> {
    if op.committed() {
        return Ok(());
    }
    op.steps().iter().try_for_each(|step| match step {
        OpStep::Write { path, .. } | OpStep::Remove { path } => keep_original(path, s),
        _ => Ok(()),
    })
}

fn write(w: &Write, s: &Shared) -> Result<(), WriteError> {
    let (path, seen) = (w.path.as_path(), &s.seen);
    let dir = fsx::parent_dir(path);
    let redirected = || w.folder.redirected(dir) || s.root.get().is_some_and(|root| fsx::redirected_in(root, path));
    if redirected() {
        return Err(WriteError::Redirected);
    }
    let check = || {
        if redirected() {
            return Err(WriteError::Redirected);
        }
        seen.ensure_unchanged(path)
    };
    if !seen.is_utf8(path) {
        check()?;
        keep_original(path, s)?;
    }
    if let Content::Absent = w.content {
        check()?;
        fsx::remove_durable(path)?;
        seen.note_written(path, None);
        return Ok(());
    }
    if !dir.is_dir() {
        check()?;
        w.folder.create(dir)?;
    }
    let bytes = w.content.bytes();
    let publish = if w.folder == Folder::Private { fsx::Publish::Private } else { fsx::Publish::Replace };
    fsx::write_file(path, &bytes, publish, s.committer.as_ref(), check)?;
    seen.note_written(path, Some(&bytes));
    Ok(())
}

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

    #[test]
    fn immediate_writes_and_kicks() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        st.submit(&path("project.toml"), Folder::Existing, Content::Bytes(Arc::new(b"x".to_vec())), true, t0);
        st.submit(&path("text.txt"), Folder::Existing, text("あ"), false, t0);
        let (due, next) = st.take_due(t0, &t);
        assert_eq!(written(&due), [(path("project.toml"), "x".into())]);
        assert_eq!(next, Some(t0 + 40 * MS));
        st.finish(due.into_iter().next().unwrap(), Err(io::Error::other("disk full").into()), t0, &t);
        assert!(st.take_due(t0, &t).0.is_empty());
        st.kick();
        let mut paths: Vec<PathBuf> = st.take_due(t0, &t).0.into_iter().map(|w| w.path).collect();
        paths.sort();
        assert_eq!(paths, [path("project.toml"), path("text.txt")]);
    }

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

    #[test]
    fn a_failed_write_cannot_revive_a_moved_then_purged_item() {
        let (now, t) = (Instant::now(), timing());
        let mut st = State::default();
        st.submit(&path("a"), Folder::Existing, text("old"), true, now);
        let write = st.take_due(now, &t).0.pop().unwrap();
        let mut trash = Operation::ordered("trash");
        trash.move_file(path("a"), path("trash/a"), journal::MissingSource::Required);
        st.submit_op(trash);
        let mut purge = Operation::ordered("purge");
        purge.remove_dir(path("trash"));
        st.submit_op(purge);
        st.finish(write, Err(WriteError::TimedOut), now, &t);
        assert!(st.jobs.is_empty() && st.failures.is_empty());
    }

    #[test]
    fn an_operation_error_stays_with_the_operation_and_yields_to_a_conflict() {
        let (now, t) = (Instant::now(), timing());
        let mut st = State::default();
        let mut create = Operation::ordered("create");
        create.write(path("a"), Folder::Existing, text("a"));
        create.write(path("index"), Folder::Existing, text("one"));
        st.submit_op(create);
        let op = st.take_op(now).unwrap();
        st.finish_op(op, Err(OpError::Failed(WriteError::TimedOut)), now, &t);
        let mut rename = Operation::ordered("rename");
        rename.move_file(path("a"), path("b"), journal::MissingSource::Required);
        st.submit_op(rename);
        assert!(st.failures.contains_key(&path("a")));
        st.kick();
        let op = st.take_op(now).unwrap();
        st.finish_op(op, Err(OpError::Conflicts(vec![path("index")])), now, &t);
        assert!(st.failures.is_empty());
        assert!(st.held_op(&path("index")).is_some());
    }

    #[test]
    fn a_flush_waits_for_the_import_before_writing_its_memo() {
        let (now, t) = (Instant::now(), timing());
        let mut st = State::default();
        let mut op = Operation::ordered("add_references");
        op.write(path(".ruqoku/data/attachments/A/comments.toml"), Folder::Item { create: true }, text("comment"));
        st.submit_op(op);
        let notes = path(".ruqoku/data/attachments/A/notes.txt");
        let other = path(".ruqoku/data/attachments/B/notes.txt");
        for p in [&notes, &other] {
            st.submit(p, Folder::Item { create: false }, text("page 3"), false, now);
        }
        st.kick();
        let NextWork::Writes(due) = take_next_work(&mut st, now, &t) else { panic!() };
        assert_eq!(written(&due), [(other, "page 3\n".into())]);
        for w in due {
            st.finish(w, Ok(()), now, &t);
        }
        let NextWork::Op(op) = take_next_work(&mut st, now, &t) else { panic!() };
        st.finish_op(op, Ok(()), now, &t);
        let NextWork::Writes(due) = take_next_work(&mut st, now, &t) else { panic!() };
        assert_eq!(written(&due), [(notes, "page 3\n".into())]);
    }

    #[test]
    fn folders_are_created_first() {
        let (t0, t) = (Instant::now(), timing());
        let mut st = State::default();
        for (name, folder) in [
            ("Draft/Scene.txt", Folder::Item { create: false }),
            ("project.toml", Folder::Existing),
            ("Draft/Opening.txt", Folder::Item { create: true }),
        ] {
            st.submit(&path(name), folder, Content::Bytes(Arc::new(Vec::new())), true, t0);
        }
        let due = st.take_due(t0, &t).0;
        assert_eq!(due.len(), 3);
        assert_eq!(due[0].path, path("Draft/Opening.txt"));
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;
    use crate::fsx::Step;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tempfile::TempDir;

    fn fast() -> Timing {
        Timing { idle: Duration::from_millis(20), max: Duration::from_millis(100), retry: Duration::from_millis(10) }
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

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

    #[test]
    fn an_expected_write_outdates_a_decision_but_leaves_the_book_saved() {
        let d = TempDir::new().unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        q.write_now(&d.path().join("text.txt"), Folder::Existing, b"one".to_vec());
        q.flush(Duration::from_secs(5)).unwrap();
        let (decided, saved) = (q.submission_generation(), q.saved_revision());
        q.expect_write();
        assert_ne!(q.submission_generation(), decided);
        assert_eq!(q.status(), SaveStatus::Saved);
        assert!(saved.is_some() && q.saved_revision() == saved, "nothing in it changed yet");
    }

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

    #[test]
    fn failure_keeps_text_and_retries() {
        for step in fsx::STEPS {
            if step == Step::FlushDir {
                continue;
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
            assert!(!q.copyable_failures().is_empty());
            assert_eq!(std::fs::read_to_string(&p).unwrap(), "old\n");
            wait_until(&format!("{step:?}: text not kept"), || q.pending_bytes(&p).is_some_and(|b| b == b"new\n"));
            q.text_changed(&p, Folder::Existing, notation::read_document("newer"), vec![]);
            disk.failing.store(false, Ordering::SeqCst);
            wait_until(&format!("{step:?}: never recovered"), || q.status() == SaveStatus::Saved);
            assert_eq!(std::fs::read_to_string(&p).unwrap(), "newer\n", "{step:?}");
            let names: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(names.len(), 1, "{step:?}: {names:?}");
        }
    }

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

    #[test]
    fn flush_timeout_with_write_in_flight_is_an_error() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        let gate = Gate::default();
        let q = SaveQueue::with(fast(), Box::new(gate.clone()));
        q.text_changed(&p, Folder::Existing, notation::read_document("x"), vec![]);
        let (r, status) = (q.flush(Duration::from_millis(50)), q.status());
        gate.open();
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

    #[test]
    fn folders_created_when_asked() {
        let d = TempDir::new().unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let state = d.path().join(".ruqoku").join("workspace.json");
        q.write_now(&state, Folder::Create, b"{}".to_vec());
        let chapter = d.path().join("Draft/Chapter");
        q.text_changed(
            &chapter.join("Scene.txt"),
            Folder::Item { create: false },
            notation::read_document("本文"),
            vec![],
        );
        q.write_now(&chapter.join("Opening.txt"), Folder::Item { create: true }, b"first".to_vec());
        q.write_now(&chapter.join("Opening.txt"), Folder::Item { create: false }, b"second".to_vec());
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&state).unwrap(), "{}");
        assert_eq!(std::fs::read_to_string(chapter.join("Opening.txt")).unwrap(), "second");
        assert_eq!(std::fs::read_to_string(chapter.join("Scene.txt")).unwrap(), "本文\n");
    }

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
        assert_eq!(std::fs::read_dir(crate::journal::journal_dir(d.path())).unwrap().count(), 0);
    }

    #[test]
    fn a_move_with_no_pending_text_can_be_retried_but_not_copied() {
        let d = TempDir::new().unwrap();
        let from = d.path().join("a.txt");
        let to = d.path().join("b.txt");
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let mut op = Operation::ordered("rename");
        op.move_file(from.clone(), to.clone(), journal::MissingSource::Required);
        q.run_op(op);
        assert!(q.flush(Duration::from_secs(5)).is_err());
        assert!(q.copyable_failures().is_empty());
        std::fs::write(from, "story").unwrap();
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(to).unwrap(), "story");
    }

    #[test]
    fn a_running_operation_is_pending() {
        let d = TempDir::new().unwrap();
        let a = d.path().join("a.txt");
        let gate = Gate::default();
        let q = SaveQueue::with(fast(), Box::new(gate.clone()));
        let mut op = Operation::journaled(d.path(), "split");
        op.write(a.clone(), Folder::Existing, Content::Bytes(Arc::new(b"from op\n".to_vec())));
        op.write(d.path().join("b.txt"), Folder::Existing, Content::Bytes(Arc::new(vec![])));
        q.run_op(op);
        let started = Instant::now();
        while q.shared.state().ops.len() == 1 && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let taken = q.shared.state().ops.is_empty();
        let pending = q.is_pending(&a);
        let timeout = q.flush(Duration::ZERO);
        gate.open();
        assert!(matches!(timeout.unwrap_err().as_slice(),
            [Failure { path, error: WriteError::TimedOut }] if path == &a
        ));
        assert!(taken, "the operation was not started");
        assert!(pending);
        q.flush(Duration::from_secs(5)).unwrap();
        assert!(!q.is_pending(&a));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_fingerprint_read_does_not_authorize_a_write() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        std::fs::write(&p, "").unwrap();
        let fp = Fingerprints::default();
        let (bytes, meta) = fsx::read_with_meta(&p).unwrap();
        fp.note_read(&p, Some((&bytes, &meta)));
        std::fs::remove_file(&p).unwrap();
        std::os::unix::fs::symlink("/dev/null", &p).unwrap();
        assert!(fp.check(&p).is_err(), "same length, not a readable regular file");
    }

    struct OutsideEdit(Mutex<Option<PathBuf>>);

    impl OutsideEdit {
        fn inject(&self) -> io::Result<()> {
            if let Some(path) = self.0.lock().unwrap().take() {
                std::fs::write(path, "theirs\n")?;
            }
            Ok(())
        }
    }

    impl Committer for OutsideEdit {
        fn before(&self, step: Step) -> io::Result<()> {
            if step == Step::Rename {
                self.inject()?;
            }
            Ok(())
        }

        fn before_op_step(&self, _: usize) -> io::Result<()> {
            self.inject()
        }
    }

    fn racing_save(p: &Path, exists: bool) -> SaveQueue {
        let q = SaveQueue::with(fast(), Box::new(OutsideEdit(Mutex::new(Some(p.to_owned())))));
        if exists {
            std::fs::write(p, "before\n").unwrap();
            let (bytes, meta) = fsx::read_with_meta(p).unwrap();
            q.fingerprints().note_read(p, Some((&bytes, &meta)));
        } else {
            q.fingerprints().note_read(p, None);
        }
        q
    }

    #[test]
    fn outside_edit_during_save_is_held_after_the_temp_file_is_flushed() {
        for exists in [true, false] {
            let d = TempDir::new().unwrap();
            let p = d.path().join("scene.txt");
            let q = racing_save(&p, exists);
            q.write_now(&p, Folder::Existing, b"mine\n".to_vec());
            q.flush(Duration::from_secs(5)).unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), b"theirs\n");
            assert_eq!(q.pending_bytes(&p).unwrap(), b"mine\n");
            assert_eq!(q.status(), SaveStatus::Conflict(p));
            assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn outside_edit_during_save_after_compare_holds_writes_and_deletions() {
        for remove in [true, false] {
            let d = TempDir::new().unwrap();
            let p = d.path().join("scene.txt");
            let snapshot = d.path().join("snapshot.txt");
            let q = racing_save(&p, true);
            let mut op = Operation::ordered("conflict");
            op.write(snapshot.clone(), Folder::Existing, Content::Bytes(Arc::new(b"before\n".to_vec())));
            if remove {
                op.remove(p.clone());
            } else {
                op.write(p.clone(), Folder::Existing, Content::Bytes(Arc::new(b"mine\n".to_vec())));
            }
            q.run_op(op);
            assert!(q.flush(Duration::from_secs(5)).is_err());
            assert_eq!(q.status(), SaveStatus::Conflict(p.clone()));
            assert_eq!(std::fs::read(snapshot).unwrap(), b"before\n");
            assert_eq!(std::fs::read(&p).unwrap(), b"theirs\n");
            q.use_theirs(&p);
            q.flush(Duration::from_secs(5)).unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), b"theirs\n");
            assert_eq!(q.status(), SaveStatus::Saved);
        }
    }

    #[test]
    fn outside_edit_during_save_does_not_become_the_journal_baseline() {
        for exists in [true, false] {
            let d = TempDir::new().unwrap();
            let p = d.path().join("scene.txt");
            let q = racing_save(&p, exists);
            let mut op = Operation::journaled(d.path(), "split");
            op.write(p.clone(), Folder::Existing, Content::Bytes(Arc::new(b"mine\n".to_vec())));
            q.run_op(op);
            q.flush(Duration::from_secs(5)).unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), b"mine\n");
            assert!(q.take_kept_outside());
            assert_eq!(std::fs::read(d.path().join(originals::DIR).join("scene.txt")).unwrap(), b"theirs\n");
        }
    }

    #[test]
    fn a_file_changed_elsewhere_is_not_overwritten() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("text.txt");
        std::fs::write(&p, "mine\n").unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let (bytes, meta) = fsx::read_with_meta(&p).unwrap();
        q.fingerprints().note_read(&p, Some((&bytes, &meta)));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&p, "mine\n").unwrap();
        q.text_changed(&p, Folder::Existing, notation::read_document("edited"), vec![]);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "edited\n");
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
        std::fs::write(&p, "theirs again\n").unwrap();
        q.text_changed(&p, Folder::Existing, notation::read_document("dropped"), vec![]);
        q.flush(Duration::from_secs(5)).unwrap();
        q.use_theirs(&p);
        assert_eq!(q.status(), SaveStatus::Saved);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "theirs again\n");
    }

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
        later.write(a.clone(), Folder::Existing, Content::Bytes(Arc::new(b"a second version\n".to_vec())));
        later.write(d.path().join("c.txt"), Folder::Existing, Content::Bytes(Arc::new(b"c\n".to_vec())));
        q.run_op(later);
        assert!(q.flush(Duration::from_secs(5)).is_err(), "held, not written");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "their version\n");
        assert!(!b.exists() && !d.path().join("c.txt").exists());
        assert_eq!(q.status(), SaveStatus::Conflict(a.clone()));
        assert_eq!(q.conflicts(), [a.clone()]);
        q.text_changed(&a, Folder::Existing, notation::read_document("typed while held"), vec![]);
        q.use_theirs(&a);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(q.status(), SaveStatus::Saved);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "their version\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "tail\n");
        assert_eq!(std::fs::read_to_string(d.path().join("c.txt")).unwrap(), "c\n");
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

    #[cfg(unix)]
    #[test]
    fn redirected_item_folder_refused() {
        let d = TempDir::new().unwrap();
        let outside = d.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let chapter = d.path().join("Chapter");
        std::os::unix::fs::symlink(&outside, &chapter).unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        for create in [false, true] {
            q.write_now(&chapter.join("Scene.txt"), Folder::Item { create }, b"x".to_vec());
            assert!(q.flush(Duration::from_secs(2)).is_err());
            q.discard_failing();
        }
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }
}
