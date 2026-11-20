//! Watching the project folder for changes made outside Ruqoku (AS-11).
//!
//! Events are not acted on one at a time. The paths they name are gathered
//! until the folder has been quiet for [`QUIET`] and, in a git repository,
//! no git lock file is present; then they are handed over as one [`Batch`].
//! A checkout that rewrites hundreds of files is therefore seen once, in its
//! final state.
//!
//! Ruqoku's own writes are seen too. Whoever rescans a batch compares each
//! file with what Ruqoku last read or wrote there ([`crate::save_queue::Fingerprints`]),
//! so they come to nothing.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify::{Config, PollWatcher, RecommendedWatcher, RecursiveMode, Watcher};

/// How long the folder stays quiet before a batch is handed over (AS-11).
pub const QUIET: Duration = Duration::from_secs(1);

/// How often a batch held by a git lock looks again.
const LOCK_RECHECK: Duration = Duration::from_millis(250);

/// How often a watcher that cannot use the system's notifications looks at
/// the folder itself.
const POLL: Duration = Duration::from_secs(2);

/// What changed in the project folder since the last batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// The paths events named, files and folders alike.
    pub paths: BTreeSet<PathBuf>,
    /// Events may have been missed: everything is to be looked at again.
    pub everything: bool,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.everything
    }

    pub fn merge(&mut self, other: Batch) {
        self.paths.extend(other.paths);
        self.everything |= other.everything;
    }
}

/// Gathers events into batches. It takes the time as an argument and does
/// no I/O, so its timing is tested with made-up instants.
#[derive(Default)]
struct Debounce {
    batch: Batch,
    /// When the gathered batch may be handed over; None while there is none.
    due: Option<Instant>,
}

impl Debounce {
    /// Paths changed, or `everything` may have.
    fn event(&mut self, paths: impl IntoIterator<Item = PathBuf>, everything: bool, now: Instant) {
        self.batch.paths.extend(paths);
        self.batch.everything |= everything;
        if !self.batch.is_empty() {
            self.due = Some(now + QUIET);
        }
    }

    /// Something happened that is not itself a change to look at, such as
    /// git at work: a gathered batch waits for quiet again.
    fn activity(&mut self, now: Instant) {
        if self.due.is_some() {
            self.due = Some(now + QUIET);
        }
    }

    /// When to look again; None waits for the next event.
    fn wake_at(&self) -> Option<Instant> {
        self.due
    }

    /// The gathered batch, once the folder has been quiet long enough and
    /// no git lock file is present (`locked` is asked only then).
    fn take(&mut self, now: Instant, locked: impl FnOnce() -> bool) -> Option<Batch> {
        let due = self.due?;
        if now < due {
            return None;
        }
        if locked() {
            self.due = Some(now + LOCK_RECHECK);
            return None;
        }
        self.due = None;
        Some(std::mem::take(&mut self.batch))
    }
}

/// What an event's path is to the watcher.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// A change to look at.
    Change,
    /// Git at work: not a change, but no batch is handed over meanwhile.
    Activity,
    Ignored,
}

/// `path` as seen by a watcher of `root`, whose git folder is `git`.
fn classify(root: &Path, git: Option<&Path>, path: &Path) -> Seen {
    if git.is_some_and(|g| path.starts_with(g)) {
        return Seen::Activity;
    }
    let Ok(rel) = path.strip_prefix(root) else { return Seen::Ignored };
    match rel.iter().next().and_then(|c| c.to_str()) {
        // Machine-local state: the lock, the journal, recovery files, the workspace.
        Some(".ruqoku") => return Seen::Ignored,
        Some(".git") => return Seen::Activity,
        _ => {}
    }
    // The temporary file of an atomic write; its rename names the file itself.
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    if name.starts_with('.') && name.ends_with(".tmp") {
        return Seen::Ignored;
    }
    Seen::Change
}

/// The git folder of the repository `root` is in, if any: a `.git` folder
/// in it or above it, or the folder a `.git` file names (a linked worktree
/// or a submodule).
pub fn git_dir(root: &Path) -> Option<PathBuf> {
    for dir in root.ancestors() {
        let dot = dir.join(".git");
        let Ok(meta) = fs::symlink_metadata(&dot) else { continue };
        if meta.is_dir() {
            return Some(dot);
        }
        let text = fs::read_to_string(&dot).ok()?;
        let named = text.lines().next()?.strip_prefix("gitdir:")?.trim();
        return Some(dir.join(named));
    }
    None
}

/// Whether git holds a lock in `git`: an `index.lock`, `HEAD.lock` or the
/// like, while a checkout, a merge or a commit is under way.
fn git_locked(git: Option<&Path>) -> bool {
    let Some(rd) = git.and_then(|g| fs::read_dir(g).ok()) else { return false };
    rd.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".lock"))
}

/// Watches a project folder on a thread of its own and keeps the batches it
/// gathers until they are taken. Dropping it stops the watching.
pub struct FolderWatcher {
    ready: Arc<Mutex<Option<Batch>>>,
    stop: Arc<AtomicBool>,
    _watcher: Box<dyn Watcher + Send>,
}

impl std::fmt::Debug for FolderWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FolderWatcher").finish_non_exhaustive()
    }
}

impl FolderWatcher {
    /// Starts watching `root` and everything in it. When the system's
    /// notifications cannot be had (too many folders watched, a network
    /// share), the folder is looked at every few seconds instead.
    pub fn start(root: &Path) -> notify::Result<FolderWatcher> {
        let (tx, rx) = mpsc::channel();
        // A redirection inside the project is not followed (PF-17).
        let config = Config::default().with_follow_symlinks(false);
        let watcher: Box<dyn Watcher + Send> = match RecommendedWatcher::new(tx.clone(), config)
            .and_then(|mut w| w.watch(root, RecursiveMode::Recursive).map(|()| w))
        {
            Ok(w) => {
                drop(tx);
                Box::new(w)
            }
            Err(e) => {
                tracing::warn!(error = %e, "the project folder cannot be watched; it is looked at every few seconds");
                let mut w = PollWatcher::new(tx, config.with_poll_interval(POLL))?;
                w.watch(root, RecursiveMode::Recursive)?;
                Box::new(w)
            }
        };
        let ready: Arc<Mutex<Option<Batch>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (root, git) = (root.to_path_buf(), git_dir(root));
        let (r, s) = (ready.clone(), stop.clone());
        std::thread::Builder::new()
            .name("ruqoku-watch".into())
            .spawn(move || gather(&root, git.as_deref(), &rx, &r, &s))
            .map_err(notify::Error::io)?;
        Ok(FolderWatcher { ready, stop, _watcher: watcher })
    }

    /// The batch gathered since the last call, once it is due.
    pub fn take(&self) -> Option<Batch> {
        self.ready.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Drop for FolderWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The watcher's thread: gathers events until the watcher is dropped.
fn gather(
    root: &Path,
    git: Option<&Path>,
    rx: &mpsc::Receiver<notify::Result<notify::Event>>,
    ready: &Mutex<Option<Batch>>,
    stop: &AtomicBool,
) {
    let mut d = Debounce::default();
    // Looks at the stop flag at least this often, should the channel stay open.
    let longest = Duration::from_secs(1);
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let wait = d.wake_at().map_or(longest, |at| at.saturating_duration_since(now).min(longest));
        match rx.recv_timeout(wait) {
            // Opening or reading a file changes nothing; a scan's own reads would
            // otherwise start the next scan.
            Ok(Ok(event)) if event.kind.is_access() => {}
            Ok(Ok(event)) => {
                let now = Instant::now();
                let mut changes = Vec::new();
                let mut active = false;
                for p in event.paths.iter() {
                    match classify(root, git, p) {
                        Seen::Change => changes.push(p.clone()),
                        Seen::Activity => active = true,
                        Seen::Ignored => {}
                    }
                }
                if event.need_rescan() || !changes.is_empty() {
                    d.event(changes, event.need_rescan(), now);
                } else if active {
                    d.activity(now);
                }
            }
            // Events may have been lost.
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "watching the project folder");
                d.event([], true, Instant::now());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(b) = d.take(Instant::now(), || git_locked(git)) {
            ready.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().merge(b);
        }
    }
}

#[cfg(test)]
mod debounce_tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    /// AS-11: a batch is handed over once the folder has been quiet for a
    /// second, with every path named meanwhile, once.
    #[test]
    fn a_batch_waits_for_quiet() {
        let t0 = Instant::now();
        let mut d = Debounce::default();
        assert_eq!(d.wake_at(), None);
        d.event([p("a")], false, t0);
        d.event([p("b"), p("a")], false, t0 + 600 * MS);
        assert_eq!(d.wake_at(), Some(t0 + 1600 * MS));
        assert_eq!(d.take(t0 + 1599 * MS, || false), None);
        let b = d.take(t0 + 1600 * MS, || false).unwrap();
        assert_eq!(b.paths.into_iter().collect::<Vec<_>>(), [p("a"), p("b")]);
        assert!(!b.everything);
        assert_eq!(d.wake_at(), None);
        assert_eq!(d.take(t0 + 5000 * MS, || false), None);
    }

    /// AS-11: a checkout that rewrites many files over a long time is seen
    /// once, after its last change.
    #[test]
    fn a_long_checkout_is_one_batch() {
        let t0 = Instant::now();
        let mut d = Debounce::default();
        for i in 0..300 {
            let now = t0 + 50 * i * MS;
            d.event([p(&format!("items/{i}/text.txt"))], false, now);
            assert_eq!(d.take(now, || false), None);
        }
        let last = t0 + 50 * 299 * MS;
        assert_eq!(d.take(last + 999 * MS, || false), None);
        assert_eq!(d.take(last + QUIET, || false).unwrap().paths.len(), 300);
    }

    /// AS-11: while git holds a lock file, the batch waits, and git's own
    /// activity counts against the quiet.
    #[test]
    fn a_git_lock_holds_the_batch() {
        let t0 = Instant::now();
        let mut d = Debounce::default();
        d.event([p("a")], false, t0);
        assert_eq!(d.take(t0 + QUIET, || true), None);
        assert_eq!(d.wake_at(), Some(t0 + QUIET + LOCK_RECHECK));
        d.activity(t0 + 1100 * MS);
        assert_eq!(d.take(t0 + 1250 * MS, || false), None);
        assert!(d.take(t0 + 2100 * MS, || false).is_some());
        // Activity with nothing gathered starts no batch.
        d.activity(t0 + 3000 * MS);
        assert_eq!(d.wake_at(), None);
    }

    /// Events that may have been lost ask for everything to be looked at.
    #[test]
    fn lost_events_ask_for_everything() {
        let t0 = Instant::now();
        let mut d = Debounce::default();
        d.event([], true, t0);
        let b = d.take(t0 + QUIET, || false).unwrap();
        assert!(b.everything && b.paths.is_empty() && !b.is_empty());
    }

    #[test]
    fn paths_are_classified() {
        let root = Path::new("/p/novel");
        let git = Some(Path::new("/p/.git"));
        assert_eq!(classify(root, git, Path::new("/p/novel/items/A/text.txt")), Seen::Change);
        assert_eq!(classify(root, git, Path::new("/p/novel/project.ruqoku")), Seen::Change);
        assert_eq!(classify(root, git, Path::new("/p/novel/items/A")), Seen::Change);
        assert_eq!(classify(root, git, Path::new("/p/novel/.ruqoku/lock")), Seen::Ignored);
        assert_eq!(classify(root, git, Path::new("/p/novel/items/A/.text.txt.12.0000abcd.tmp")), Seen::Ignored);
        assert_eq!(classify(root, git, Path::new("/p/.git/index.lock")), Seen::Activity);
        assert_eq!(classify(root, None, Path::new("/p/novel/.git/index")), Seen::Activity);
        assert_eq!(classify(root, None, Path::new("/elsewhere")), Seen::Ignored);
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and other programs' changes directly")]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// The git folder is found in the folder or above it, or through a
    /// `.git` file.
    #[test]
    fn git_folders_are_found() {
        let d = TempDir::new().unwrap();
        let project = d.path().join("repo").join("novel");
        fs::create_dir_all(&project).unwrap();
        // Whatever repository the temporary folder itself is in.
        assert_eq!(git_dir(&project), git_dir(d.path()));
        fs::create_dir_all(d.path().join("repo").join(".git")).unwrap();
        assert_eq!(git_dir(&project), Some(d.path().join("repo").join(".git")));
        let wt = d.path().join("wt");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join(".git"), "gitdir: ../repo/.git/worktrees/wt\n").unwrap();
        assert_eq!(git_dir(&wt), Some(wt.join("../repo/.git/worktrees/wt")));
        let g = d.path().join("repo").join(".git");
        assert!(!git_locked(Some(&g)));
        fs::write(g.join("index.lock"), "").unwrap();
        assert!(git_locked(Some(&g)));
    }

    /// A change made by another program reaches the watcher as a batch.
    #[test]
    fn changes_are_seen() {
        let d = TempDir::new().unwrap();
        let root = d.path().canonicalize().unwrap();
        let items = root.join("items").join("A");
        fs::create_dir_all(&items).unwrap();
        let w = FolderWatcher::start(&root).unwrap();
        // The watch is in place once start returns; give a slow machine a moment.
        std::thread::sleep(Duration::from_millis(100));
        fs::write(items.join("text.txt"), "外から\n").unwrap();
        fs::create_dir_all(root.join(".ruqoku")).unwrap();
        fs::write(root.join(".ruqoku").join("workspace.json"), "{}").unwrap();
        let t = Instant::now();
        let batch = loop {
            if let Some(b) = w.take() {
                break b;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "no batch arrived");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(t.elapsed() >= QUIET - Duration::from_millis(150), "handed over before the folder was quiet");
        assert!(batch.everything || batch.paths.contains(&items.join("text.txt")), "{batch:?}");
        assert!(!batch.paths.iter().any(|p| p.starts_with(root.join(".ruqoku"))), "{batch:?}");
        // Reading what changed, as a scan does, is no change.
        fs::read(items.join("text.txt")).unwrap();
        std::thread::sleep(QUIET + Duration::from_millis(500));
        assert_eq!(w.take(), None);
    }
}
