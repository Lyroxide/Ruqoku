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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub path: PathBuf,
    pub error: String,
}

/// The save state shown in the status bar (AS-6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    Saved,
    Saving,
    Failed(Failure),
}

struct State {
    jobs: HashMap<PathBuf, Job>,
    /// Paths being written right now.
    in_flight: Vec<PathBuf>,
    failures: HashMap<PathBuf, String>,
    shutdown: bool,
    generation: u64,
    /// Bumped whenever the status may have changed; the UI polls it.
    version: u64,
    /// Set by `flush` to wake the worker; cleared by the worker.
    kick: bool,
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
            state: Mutex::new(State {
                jobs: HashMap::new(),
                in_flight: Vec::new(),
                failures: HashMap::new(),
                shutdown: false,
                generation: 0,
                version: 0,
                kick: false,
            }),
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
        let now = Instant::now();
        let mut st = self.shared.state.lock().unwrap();
        st.generation += 1;
        let generation = st.generation;
        match st.jobs.get_mut(path) {
            Some(j) => {
                j.content = content;
                j.folder = j.folder.then(folder);
                j.last = now;
                j.immediate |= immediate;
                j.generation = generation;
            }
            None => {
                let job = Job { content, folder, first: now, last: now, immediate, retry_at: None, generation };
                st.jobs.insert(path.to_path_buf(), job);
            }
        }
        st.version += 1;
        drop(st);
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
        let mut st = self.shared.state.lock().unwrap();
        Self::kick(&mut st);
        drop(st);
        self.shared.cv.notify_all();
    }

    fn kick(st: &mut State) {
        for j in st.jobs.values_mut() {
            j.immediate = true;
            j.retry_at = None;
        }
        st.kick = true;
        st.version += 1;
    }

    /// Writes everything pending now and waits until each write has been
    /// attempted (AS-5, AS-7). Returns the failures. It blocks for as long as
    /// the writes take, up to `timeout`: the UI thread calls it only through
    /// the background executor (AR-21), or [`Self::flush_soon`] instead.
    pub fn flush(&self, timeout: Duration) -> Result<(), Vec<Failure>> {
        let deadline = Instant::now() + timeout;
        let mut st = self.shared.state.lock().unwrap();
        Self::kick(&mut st);
        self.shared.cv.notify_all();
        loop {
            let waiting = st.jobs.values().any(|j| j.retry_at.is_none());
            if !waiting && st.in_flight.is_empty() {
                break;
            }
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
                    f.push(Failure { path: p.clone(), error: "timed out".into() });
                }
            }
            f.sort_by(|a, b| a.path.cmp(&b.path));
            Err(f)
        }
    }

    pub fn status(&self) -> SaveStatus {
        let st = self.shared.state.lock().unwrap();
        if let Some((p, e)) = st.failures.iter().min_by(|a, b| a.0.cmp(b.0)) {
            return SaveStatus::Failed(Failure { path: p.clone(), error: e.clone() });
        }
        if st.jobs.is_empty() && st.in_flight.is_empty() { SaveStatus::Saved } else { SaveStatus::Saving }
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
        let mut due: Vec<(PathBuf, Content, Folder, u64)> = Vec::new();
        let mut next: Option<Instant> = None;
        for (p, j) in st.jobs.iter() {
            let at = due_at(j, &s.timing);
            if at <= now {
                due.push((p.clone(), j.content.clone(), j.folder, j.generation));
            } else {
                next = Some(next.map_or(at, |n: Instant| n.min(at)));
            }
        }
        // A new item's folder is made before its other files are written.
        due.sort_by_key(|d| !d.2.creates());
        st.kick = false;
        if due.is_empty() {
            st = match next {
                Some(n) => s.cv.wait_timeout(st, n.saturating_duration_since(now)).unwrap().0,
                None => s.cv.wait(st).unwrap(),
            };
            continue;
        }
        for (p, ..) in &due {
            st.jobs.remove(p);
        }
        st.in_flight.extend(due.iter().map(|(p, ..)| p.clone()));
        drop(st);
        let mut results = Vec::new();
        for (p, c, folder, generation) in due {
            let bytes = c.bytes();
            let r = write(&p, folder, &bytes, s.committer.as_ref());
            results.push((p, c, folder, generation, r));
        }
        st = s.state.lock().unwrap();
        for (p, c, folder, generation, r) in results {
            if let Some(i) = st.in_flight.iter().position(|x| *x == p) {
                st.in_flight.swap_remove(i);
            }
            match r {
                Ok(()) => {
                    st.failures.remove(&p);
                }
                Err(e) => {
                    tracing::warn!(error = %e, "write failed");
                    st.failures.insert(p.clone(), e.to_string());
                    // Keep the content (AS-6) unless newer content superseded it.
                    let retry_at = Instant::now() + s.timing.retry;
                    match st.jobs.get_mut(&p) {
                        Some(newer) if newer.generation > generation => {
                            newer.retry_at = newer.retry_at.or(Some(retry_at));
                            newer.folder = folder.then(newer.folder);
                        }
                        _ => {
                            let now = Instant::now();
                            let job = Job {
                                content: c,
                                folder,
                                first: now,
                                last: now,
                                immediate: true,
                                retry_at: Some(retry_at),
                                generation,
                            };
                            st.jobs.insert(p, job);
                        }
                    }
                }
            }
        }
        st.version += 1;
        s.done.notify_all();
    }
}

fn write(path: &Path, folder: Folder, bytes: &[u8], c: &dyn Committer) -> io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if matches!(folder, Folder::Item { .. }) && fsx::is_redirection(dir) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "redirection not followed"));
    }
    if !dir.is_dir() {
        if !folder.creates() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "folder removed"));
        }
        fsx::create_dir_durable(dir)?;
    }
    fsx::write_atomic_with(path, bytes, c)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;
    use crate::fsx::Step;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ruqoku-sq-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn fast() -> Timing {
        Timing { idle: Duration::from_millis(40), max: Duration::from_millis(200), retry: Duration::from_millis(30) }
    }

    #[test]
    fn debounces_and_coalesces() {
        let d = dir("debounce");
        let p = d.join("text.txt");
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        q.text_changed(&p, Folder::Existing, notation::read_document("一"), vec![]);
        q.text_changed(&p, Folder::Existing, notation::read_document("一二"), vec![]);
        assert_eq!(q.status(), SaveStatus::Saving);
        assert!(!p.exists());
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "一二\n");
        assert_eq!(q.status(), SaveStatus::Saved);
    }

    #[test]
    fn continuous_typing_writes_by_max_delay() {
        let d = dir("max");
        let p = d.join("text.txt");
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let start = Instant::now();
        let mut s = String::new();
        while start.elapsed() < Duration::from_millis(400) {
            s.push('字');
            q.text_changed(&p, Folder::Existing, notation::read_document(&s), vec![]);
            std::thread::sleep(Duration::from_millis(10));
            if p.exists() {
                break;
            }
        }
        assert!(p.exists(), "a write must happen during continuous typing");
    }

    /// `flush_soon` returns at once and the write still lands without the
    /// idle delay.
    #[test]
    fn flush_soon_writes_without_waiting() {
        let d = dir("soon");
        let p = d.join("text.txt");
        let slow =
            Timing { idle: Duration::from_secs(60), max: Duration::from_secs(60), retry: Duration::from_secs(60) };
        let q = SaveQueue::with(slow, Box::new(fsx::Real));
        q.text_changed(&p, Folder::Existing, notation::read_document("今"), vec![]);
        q.flush_soon();
        let t = Instant::now();
        while q.status() != SaveStatus::Saved {
            assert!(t.elapsed() < Duration::from_secs(5), "the write never landed");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "今\n");
    }

    #[test]
    fn flush_and_blank_paragraphs() {
        let d = dir("flush");
        let p = d.join("text.txt");
        let q = SaveQueue::with(Timing::default(), Box::new(fsx::Real));
        q.text_changed(&p, Folder::Existing, notation::read_document("あ\n\u{3000}"), vec![1]);
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "あ\n\n");
    }

    /// Fails the first N writes at a chosen step, then succeeds.
    struct Flaky {
        left: AtomicUsize,
        step: Step,
    }
    impl Committer for Flaky {
        fn before(&self, step: Step) -> std::io::Result<()> {
            if step == self.step && self.left.load(Ordering::SeqCst) > 0 {
                self.left.fetch_sub(1, Ordering::SeqCst);
                return Err(std::io::Error::other("disk full"));
            }
            Ok(())
        }
    }

    /// No data loss under failure injection: whatever step fails, the file
    /// holds the old or the new content, the queue reports the failure, keeps
    /// the text and retries until it succeeds (AS-4, AS-6).
    #[test]
    fn failure_keeps_text_and_retries() {
        for step in fsx::STEPS {
            if step == Step::FlushDir {
                continue; // after the rename; the content is already in place
            }
            let d = dir(&format!("fail-{step:?}"));
            let p = d.join("text.txt");
            std::fs::write(&p, "old\n").unwrap();
            let q = SaveQueue::with(fast(), Box::new(Flaky { left: AtomicUsize::new(2), step }));
            q.text_changed(&p, Folder::Existing, notation::read_document("new"), vec![]);
            let r = q.flush(Duration::from_secs(5));
            assert!(r.is_err(), "{step:?}");
            assert!(matches!(q.status(), SaveStatus::Failed(_)));
            assert!(q.is_failing());
            assert_eq!(std::fs::read_to_string(&p).unwrap(), "old\n");
            assert_eq!(q.pending_bytes(&p).unwrap(), b"new\n");
            // Newer text during the failure is not lost either.
            q.text_changed(&p, Folder::Existing, notation::read_document("newer"), vec![]);
            let t = Instant::now();
            while q.is_failing() || q.status() != SaveStatus::Saved {
                assert!(t.elapsed() < Duration::from_secs(5), "{step:?}: never recovered");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(std::fs::read_to_string(&p).unwrap(), "newer\n", "{step:?}");
            let names: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(names.len(), 1, "{step:?}: {names:?}");
        }
    }

    /// A flush that times out while a write is still in progress is not a success (AS-7).
    #[test]
    fn flush_timeout_with_write_in_flight_is_an_error() {
        struct Slow;
        impl Committer for Slow {
            fn before(&self, step: Step) -> std::io::Result<()> {
                if step == Step::WriteTemp {
                    std::thread::sleep(Duration::from_millis(300));
                }
                Ok(())
            }
        }
        let d = dir("inflight");
        let p = d.join("text.txt");
        let q = SaveQueue::with(fast(), Box::new(Slow));
        q.text_changed(&p, Folder::Existing, notation::read_document("x"), vec![]);
        let r = q.flush(Duration::from_millis(50));
        assert_eq!(r.map_err(|f| f.into_iter().map(|f| f.path).collect::<Vec<_>>()), Err(vec![p.clone()]));
        q.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "x\n");
    }

    #[test]
    fn removed_folder_is_an_error() {
        let d = dir("removed");
        for folder in [Folder::Existing, Folder::Item { create: false }] {
            let p = d.join("gone").join("text.txt");
            let q = SaveQueue::with(fast(), Box::new(fsx::Real));
            q.text_changed(&p, folder, notation::read_document("x"), vec![]);
            assert!(q.flush(Duration::from_secs(2)).is_err(), "{folder:?}");
            assert!(!d.join("gone").exists());
            q.discard_failing();
            assert_eq!(q.status(), SaveStatus::Saved);
        }
    }

    /// A new item's folder and the state folder are created; the text written
    /// into a new item in the same batch lands after its folder exists.
    #[test]
    fn folders_created_when_asked() {
        let d = dir("create");
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        let state = d.join(".ruqoku").join("workspace.json");
        q.write_now(&state, Folder::Create, b"{}".to_vec());
        let item = d.join("items").join("A");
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
        let d = dir("redirect");
        let outside = d.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(d.join("items")).unwrap();
        std::os::unix::fs::symlink(&outside, d.join("items").join("A")).unwrap();
        let q = SaveQueue::with(fast(), Box::new(fsx::Real));
        for create in [false, true] {
            q.write_now(&d.join("items").join("A").join("item.toml"), Folder::Item { create }, b"x".to_vec());
            assert!(q.flush(Duration::from_secs(2)).is_err());
            q.discard_failing();
        }
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }
}
