//! Debounced, coalesced, atomic writes on a background thread (AS-1 to AS-8, AR-23, AR-25).
//!
//! Text is handed over as an immutable [`Document`] snapshot (cheap: paragraphs
//! are shared) and serialised on the background thread, so typing is never
//! blocked by a save. Every write goes through [`fsx::write_atomic_with`].
//!
//! Writes to different files are independent and land in no particular order,
//! except that writes which create their folder go first. The latest content
//! submitted for a file is the one that ends up on disk.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::doc::Document;
use crate::fsx::{self, Committer};
use crate::i18n::Lang;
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
    fn then(self, newer: Folder) -> Folder {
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
}

impl Content {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Content::Bytes(b) => b.as_ref().clone(),
            Content::Text { doc, blank } => notation::write_document_with(doc, blank).into_bytes(),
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
}

/// The queue's bookkeeping. It takes the time as an argument and does no
/// I/O, so its timing is tested with made-up instants; the worker thread
/// does the writing.
#[derive(Default)]
struct State {
    jobs: HashMap<PathBuf, Job>,
    /// Paths being written right now.
    in_flight: Vec<PathBuf>,
    failures: HashMap<PathBuf, WriteError>,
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
        self.version += 1;
    }

    /// Makes every pending write due now, failing ones included.
    fn kick(&mut self) {
        for j in self.jobs.values_mut() {
            j.immediate = true;
            j.retry_at = None;
        }
        self.version += 1;
    }

    /// Takes the writes due at `now`, those that create their folder first,
    /// and marks them in flight. Also returns when the next write falls due.
    fn take_due(&mut self, now: Instant, timing: &Timing) -> (Vec<Write>, Option<Instant>) {
        let mut due = Vec::new();
        let mut next: Option<Instant> = None;
        for (path, j) in &self.jobs {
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
        }
        (due, next)
    }

    /// Records how a write taken by [`State::take_due`] went.
    fn finish(&mut self, w: Write, result: Result<(), WriteError>, now: Instant, timing: &Timing) {
        if let Some(i) = self.in_flight.iter().position(|p| *p == w.path) {
            self.in_flight.swap_remove(i);
        }
        self.version += 1;
        let e = match result {
            Ok(()) => {
                self.failures.remove(&w.path);
                return;
            }
            Err(e) => e,
        };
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

    /// Whether every write has been attempted: nothing is in flight, and
    /// whatever is pending waits only to be retried.
    fn attempted(&self) -> bool {
        self.in_flight.is_empty() && self.jobs.values().all(|j| j.retry_at.is_some())
    }

    fn status(&self) -> SaveStatus {
        if let Some((p, e)) = self.failures.iter().min_by(|a, b| a.0.cmp(b.0)) {
            return SaveStatus::Failed(Failure { path: p.clone(), error: e.clone() });
        }
        if self.jobs.is_empty() && self.in_flight.is_empty() { SaveStatus::Saved } else { SaveStatus::Saving }
    }
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    done: Condvar,
    timing: Timing,
    committer: Box<dyn Committer>,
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
        });
        let s = shared.clone();
        let worker =
            std::thread::Builder::new().name("ruqoku-save".into()).spawn(move || worker(s)).expect("spawn save thread");
        SaveQueue { shared, worker: Some(worker) }
    }

    fn submit(&self, path: &Path, folder: Folder, content: Content, immediate: bool) {
        self.shared.state.lock().unwrap().submit(path, folder, content, immediate, Instant::now());
        self.shared.cv.notify_all();
    }

    /// A text change: written after the idle delay, or the max delay during
    /// continuous typing (AS-2).
    pub fn text_changed(&self, path: &Path, folder: Folder, doc: Document, blank: Vec<usize>) {
        self.submit(path, folder, Content::Text { doc, blank }, false);
    }

    /// A structure or metadata write: written immediately (AS-3).
    pub fn write_now(&self, path: &Path, folder: Folder, bytes: Vec<u8>) {
        self.submit(path, folder, Content::Bytes(Arc::new(bytes)), true);
    }

    /// Writes everything pending now, without waiting for the writes (the AS-2
    /// flush triggers). Safe to call on the UI thread.
    pub fn flush_soon(&self) {
        self.shared.state.lock().unwrap().kick();
        self.shared.cv.notify_all();
    }

    /// Writes everything pending now and waits until each write has been
    /// attempted (AS-5, AS-7). Returns the failures. It blocks for as long as
    /// the writes take, up to `timeout`: the UI thread calls it only through
    /// the background executor (AR-21), or [`Self::flush_soon`] instead.
    pub fn flush(&self, timeout: Duration) -> Result<(), Vec<Failure>> {
        let deadline = Instant::now() + timeout;
        let mut st = self.shared.state.lock().unwrap();
        st.kick();
        self.shared.cv.notify_all();
        while !st.attempted() {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            st = self.shared.done.wait_timeout(st, deadline - now).unwrap().0;
        }
        if st.failures.is_empty() && st.jobs.is_empty() && st.in_flight.is_empty() {
            Ok(())
        } else {
            let mut f: Vec<Failure> =
                st.failures.iter().map(|(p, e)| Failure { path: p.clone(), error: e.clone() }).collect();
            for p in st.jobs.keys().chain(st.in_flight.iter()) {
                if !st.failures.contains_key(p) && !f.iter().any(|x| &x.path == p) {
                    f.push(Failure { path: p.clone(), error: WriteError::TimedOut });
                }
            }
            f.sort_by(|a, b| a.path.cmp(&b.path));
            Err(f)
        }
    }

    pub fn status(&self) -> SaveStatus {
        self.shared.state.lock().unwrap().status()
    }

    /// A counter that changes whenever the status may have changed.
    pub fn version(&self) -> u64 {
        self.shared.state.lock().unwrap().version
    }

    /// Whether any write is failing (AS-7).
    pub fn is_failing(&self) -> bool {
        !self.shared.state.lock().unwrap().failures.is_empty()
    }

    /// The pending content for a failing path, for "Save a copy elsewhere…" (AS-6).
    pub fn pending_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        let st = self.shared.state.lock().unwrap();
        st.jobs.get(path).map(|j| j.content.bytes())
    }

    pub fn failing_paths(&self) -> Vec<PathBuf> {
        let st = self.shared.state.lock().unwrap();
        let mut v: Vec<PathBuf> = st.failures.keys().cloned().collect();
        v.sort();
        v
    }

    /// Gives up on every failing write (the user chose to discard, AS-7).
    pub fn discard_failing(&self) {
        let mut st = self.shared.state.lock().unwrap();
        let failing: Vec<PathBuf> = st.failures.keys().cloned().collect();
        for p in failing {
            st.jobs.remove(&p);
        }
        st.failures.clear();
        st.version += 1;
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
        self.shared.state.lock().unwrap().shutdown = true;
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

fn worker(s: Arc<Shared>) {
    let mut st = s.state.lock().unwrap();
    loop {
        if st.shutdown {
            return;
        }
        let now = Instant::now();
        let (due, next) = st.take_due(now, &s.timing);
        if due.is_empty() {
            st = match next {
                Some(n) => s.cv.wait_timeout(st, n.saturating_duration_since(now)).unwrap().0,
                None => s.cv.wait(st).unwrap(),
            };
            continue;
        }
        drop(st);
        let results: Vec<_> = due
            .into_iter()
            .map(|w| {
                let r = write(&w.path, w.folder, &w.content.bytes(), s.committer.as_ref());
                (w, r)
            })
            .collect();
        st = s.state.lock().unwrap();
        let now = Instant::now();
        for (w, r) in results {
            st.finish(w, r, now, &s.timing);
        }
        s.done.notify_all();
    }
}

fn write(path: &Path, folder: Folder, bytes: &[u8], c: &dyn Committer) -> Result<(), WriteError> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if matches!(folder, Folder::Item { .. }) && fsx::is_redirection(dir) {
        return Err(WriteError::Redirected);
    }
    if !dir.is_dir() {
        if !folder.creates() {
            return Err(WriteError::FolderRemoved);
        }
        fsx::create_dir_durable(dir)?;
    }
    Ok(fsx::write_atomic_with(path, bytes, c)?)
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
