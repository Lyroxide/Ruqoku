//! Operations that change several files, and their journal (§14.5, AS-15,
//! AS-16).
//!
//! An [`Operation`] is a list of steps run in order by the save queue's
//! worker. A journaled operation runs in two phases:
//!
//! 1. **Prepare.** A record naming the operation, its items and its steps is
//!    written to `.ruqoku/journal/`. Every file the operation writes is then
//!    written in full to a staged file beside its target. Nothing the writer
//!    has is shortened or removed yet.
//! 2. **Commit.** The record is rewritten to say the new content is complete.
//!    Each staged file is then renamed over its target, files and folders to
//!    go are removed, and finally the record is removed.
//!
//! New content is therefore durable before any existing content is
//! destroyed (create before destroy, AS-15), and every commit step can be
//! repeated. A record left by a crash is finished on the next open when it
//! says the content was complete, and rolled back otherwise ([`recover`]).
//! The record holds item IDs and step names only, never text.
//!
//! An operation without a record only keeps its steps in order: a
//! snapshot's body is written before its description (PF-18).

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::fsx::{self, Committer};
use crate::save_queue::{Content, Folder, WriteError};
use crate::util;

/// Housekeeping run after an operation's content is in place.
pub type Tidy = Arc<dyn Fn() -> io::Result<()> + Send + Sync>;

/// One step of an [`Operation`].
pub enum OpStep {
    /// Writes a file, new or replacing one.
    Write { path: PathBuf, folder: Folder, content: Content },
    /// Removes a file.
    Remove { path: PathBuf },
    /// Removes a folder with everything in it (emptying the trash).
    RemoveDir { path: PathBuf },
    /// Housekeeping once the content is in place, such as pruning old
    /// automatic snapshots (SN-4). It is not recorded: recovery skips it,
    /// and its failure is logged, not reported.
    Tidy(Tidy),
}

impl OpStep {
    /// The file or folder the step changes.
    pub fn path(&self) -> Option<&Path> {
        match self {
            OpStep::Write { path, .. } | OpStep::Remove { path } | OpStep::RemoveDir { path } => Some(path),
            OpStep::Tidy(_) => None,
        }
    }
}

/// A change to several files, made as one (§14.5).
pub struct Operation {
    id: String,
    name: &'static str,
    items: Vec<String>,
    /// The project folder, whose `.ruqoku/journal/` holds the record; None
    /// for an operation that only keeps its steps in order.
    root: Option<PathBuf>,
    steps: Vec<OpStep>,
    /// The record says the new content is complete; what is left are commit
    /// steps, each safe to repeat.
    committed: bool,
}

impl std::fmt::Debug for Operation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Operation").field("name", &self.name).field("steps", &self.steps.len()).finish()
    }
}

impl Operation {
    /// An operation under a journal record in `root`'s `.ruqoku/journal/`.
    /// `name` is what the record and the load report call it.
    pub fn journaled(root: &Path, name: &'static str) -> Operation {
        Operation {
            id: util::new_ulid(),
            name,
            items: Vec::new(),
            root: Some(root.to_path_buf()),
            steps: Vec::new(),
            committed: false,
        }
    }

    /// Steps kept in order, with no record.
    pub fn ordered(name: &'static str) -> Operation {
        Operation { id: util::new_ulid(), name, items: Vec::new(), root: None, steps: Vec::new(), committed: false }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Names an item the operation involves, for the record.
    pub fn involve(&mut self, item: &str) {
        if !self.items.iter().any(|i| i == item) {
            self.items.push(item.to_string());
        }
    }

    pub fn write(&mut self, path: PathBuf, folder: Folder, content: Content) {
        self.steps.push(OpStep::Write { path, folder, content });
    }

    pub fn remove(&mut self, path: PathBuf) {
        self.steps.push(OpStep::Remove { path });
    }

    pub fn remove_dir(&mut self, path: PathBuf) {
        self.steps.push(OpStep::RemoveDir { path });
    }

    pub fn tidy(&mut self, f: Tidy) {
        self.steps.push(OpStep::Tidy(f));
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Makes the writes to `path` create its folder if `earlier`, the policy
    /// of a write the operation supersedes, would have.
    pub(crate) fn inherit_folder(&mut self, path: &Path, earlier: Folder) {
        for s in &mut self.steps {
            if let OpStep::Write { path: p, folder, .. } = s
                && p == path
            {
                *folder = earlier.then(*folder);
            }
        }
    }

    pub fn steps(&self) -> &[OpStep] {
        &self.steps
    }

    /// Whether a run got past the commit point: what is left only finishes it.
    pub(crate) fn committed(&self) -> bool {
        self.committed
    }

    /// Leaves out the writes and removals of `path`: the writer took the
    /// version another program wrote (AS-12). Only before a run starts.
    pub(crate) fn drop_path(&mut self, path: &Path) {
        self.steps.retain(|s| !matches!(s, OpStep::Write { path: p, .. } | OpStep::Remove { path: p } if p == path));
    }

    /// Every file and folder the operation changes.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.steps.iter().filter_map(OpStep::path)
    }

    /// Whether the operation changes `p` or something inside it.
    pub fn touches(&self, p: &Path) -> bool {
        self.steps.iter().any(|s| match s {
            OpStep::RemoveDir { path } => p.starts_with(path),
            s => s.path() == Some(p),
        })
    }

    fn record_path(&self) -> Option<PathBuf> {
        self.root.as_ref().map(|r| journal_dir(r).join(format!("{}.json", self.id)))
    }

    fn staged(&self, target: &Path) -> PathBuf {
        staged_path(target, &self.id)
    }

    fn record(&self, phase: Phase) -> Option<Record> {
        let root = self.root.as_ref()?;
        let steps = self
            .steps
            .iter()
            .filter_map(|s| match s {
                OpStep::Write { path, folder, .. } => Some(RecordStep::Write {
                    file: relative(root, path)?,
                    creates: matches!(folder, Folder::Item { create: true })
                        .then(|| path.parent().and_then(|d| relative(root, d)))
                        .flatten(),
                }),
                OpStep::Remove { path } => Some(RecordStep::Remove { file: relative(root, path)? }),
                OpStep::RemoveDir { path } => Some(RecordStep::RemoveDir { dir: relative(root, path)? }),
                OpStep::Tidy(_) => None,
            })
            .collect();
        Some(Record { id: self.id.clone(), op: self.name.to_string(), items: self.items.clone(), phase, steps })
    }
}

/// Where a project keeps its journal records.
pub fn journal_dir(root: &Path) -> PathBuf {
    root.join(".ruqoku").join("journal")
}

/// The file a staged write goes to, beside its target.
fn staged_path(target: &Path, op: &str) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}.{op}.next"))
}

/// `path` relative to `root`, with `/` between components.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| match c {
            Component::Normal(s) => s.to_str().map(str::to_string),
            _ => None,
        })
        .collect::<Option<_>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A relative path from a record, inside `root`. A record is a file anyone
/// can edit, so anything but plain names is refused (SP-6).
fn resolve(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    for part in rel.split('/') {
        let plain = !part.is_empty()
            && part != "."
            && part != ".."
            && !part.chars().any(|c| matches!(c, '\\' | ':') || c.is_control());
        if !plain {
            return None;
        }
        p.push(part);
    }
    Some(p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    /// The new content may be incomplete: recovery rolls back.
    Prepare,
    /// The new content is complete: recovery finishes the operation.
    Commit,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum RecordStep {
    Write {
        file: String,
        /// The item folder this write creates, removed on rollback.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creates: Option<String>,
    },
    Remove {
        file: String,
    },
    RemoveDir {
        dir: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    id: String,
    op: String,
    items: Vec<String>,
    phase: Phase,
    steps: Vec<RecordStep>,
}

/// How a run of an operation stopped short.
#[derive(Debug)]
pub(crate) enum OpError {
    /// A step failed. Before the commit point everything staged was tidied
    /// away; after it, the remaining steps are retried.
    Failed(WriteError),
    /// Failure injection stopped the run as a crash would, tidying nothing.
    Crashed,
}

/// Runs `op`, or what is left of it. Adds the files written, with their
/// content, to `written` as it goes, also when it stops short, so the queue
/// can remember them (AS-19).
pub(crate) fn run(
    op: &mut Operation,
    c: &dyn Committer,
    written: &mut Vec<(PathBuf, Option<Vec<u8>>)>,
) -> Result<(), OpError> {
    let mut point = 0usize;
    let step = |point: &mut usize| -> Result<(), OpError> {
        let r = c.before_op_step(*point).map_err(|_| OpError::Crashed);
        *point += 1;
        r
    };
    let journaled = op.root.is_some();
    if journaled && !op.committed {
        // Phase 1: the record, then every new file staged in full.
        let record = op.record_path().expect("a journaled operation has a record");
        step(&mut point)?;
        write_record(&record, &op.record(Phase::Prepare).expect("journaled"), c).map_err(OpError::Failed)?;
        let mut staged: Vec<PathBuf> = Vec::new();
        let mut created: Vec<PathBuf> = Vec::new();
        for s in &op.steps {
            let OpStep::Write { path, folder, content } = s else { continue };
            step(&mut point)?;
            let r = (|| -> Result<(), WriteError> {
                let dir = ensure_folder(path, *folder)?;
                if let Some(d) = dir {
                    created.push(d);
                }
                let p = op.staged(path);
                staged.push(p.clone());
                fsx::write_atomic_with(&p, &content.bytes(), c)?;
                Ok(())
            })();
            if let Err(e) = r {
                // Nothing existing was touched: tidy away what was staged.
                for p in &staged {
                    let _ = fsx::remove_durable(p);
                }
                for d in created.iter().rev() {
                    let _ = fs::remove_dir(d);
                }
                let _ = fsx::remove_durable(&record);
                return Err(OpError::Failed(e));
            }
        }
        // The commit point: from here on the operation is finished, not undone.
        step(&mut point)?;
        write_record(&record, &op.record(Phase::Commit).expect("journaled"), c).map_err(OpError::Failed)?;
        op.committed = true;
    }
    // Phase 2, or the whole run of an operation without a record.
    for i in 0..op.steps.len() {
        step(&mut point)?;
        let s = &op.steps[i];
        let r: Result<(), WriteError> = match s {
            OpStep::Write { path, folder, content } => {
                if journaled {
                    let staged = op.staged(path);
                    if staged.exists() {
                        let bytes = fs::read(&staged).ok();
                        fsx::commit_staged(&staged, path).map_err(WriteError::from).map(|()| {
                            written.push((path.clone(), bytes));
                        })
                    } else {
                        Ok(())
                    }
                } else {
                    let bytes = content.bytes();
                    ensure_folder(path, *folder)
                        .and_then(|_| fsx::write_atomic_with(path, &bytes, c).map_err(WriteError::from))
                        .map(|()| written.push((path.clone(), Some(bytes))))
                }
            }
            OpStep::Remove { path } => {
                fsx::remove_durable(path).map_err(WriteError::from).map(|()| written.push((path.clone(), None)))
            }
            OpStep::RemoveDir { path } => fsx::remove_dir_durable(path).map_err(WriteError::from),
            OpStep::Tidy(f) => {
                if let Err(e) = f() {
                    tracing::warn!(op = op.name, error = %e, "housekeeping after an operation failed");
                }
                Ok(())
            }
        };
        r.map_err(OpError::Failed)?;
    }
    if let Some(record) = op.record_path() {
        step(&mut point)?;
        fsx::remove_durable(&record).map_err(|e| OpError::Failed(e.into()))?;
    }
    Ok(())
}

/// Makes sure the folder a file goes in is there: created when the write
/// creates it, never written into through a redirection (SP-6). Returns
/// the folder when this created it.
fn ensure_folder(path: &Path, folder: Folder) -> Result<Option<PathBuf>, WriteError> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if matches!(folder, Folder::Item { .. }) && fsx::is_redirection(dir) {
        return Err(WriteError::Redirected);
    }
    if dir.is_dir() {
        return Ok(None);
    }
    if !matches!(folder, Folder::Create | Folder::Item { create: true }) {
        return Err(WriteError::FolderRemoved);
    }
    fsx::create_dir_durable(dir)?;
    Ok(Some(dir.to_path_buf()))
}

fn write_record(path: &Path, record: &Record, c: &dyn Committer) -> Result<(), WriteError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fsx::create_dir_durable(dir)?;
    let bytes = serde_json::to_vec_pretty(record).map_err(|e| WriteError::from(io::Error::other(e)))?;
    Ok(fsx::write_atomic_with(path, &bytes, c)?)
}

/// What recovery made of a record left by an interrupted operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovered {
    /// The operation's name, as [`Operation::journaled`] was given it.
    pub op: String,
    pub outcome: RecoveryOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryOutcome {
    /// The new content was complete and the operation was finished.
    Completed,
    /// The new content was incomplete; what it had staged was removed and
    /// the project is as it was before.
    RolledBack,
    /// The record could not be read and was set aside untouched.
    Unreadable,
}

/// Finishes or rolls back the operations a crash interrupted (AS-16). Runs
/// on open, before the items are read. Records are handled oldest first.
pub fn recover(root: &Path) -> Vec<Recovered> {
    let dir = journal_dir(root);
    let Ok(rd) = fs::read_dir(&dir) else { return Vec::new() };
    let mut names: Vec<PathBuf> =
        rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    names.sort();
    let mut out = Vec::new();
    for path in names {
        let record: Option<Record> = fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let Some(record) = record else {
            // Kept for whoever can read it; renamed so it is not tried again.
            let _ = fsx::commit_staged(&path, &path.with_extension("unreadable"));
            tracing::warn!("an operation record could not be read and was set aside");
            out.push(Recovered { op: String::new(), outcome: RecoveryOutcome::Unreadable });
            continue;
        };
        let outcome = match record.phase {
            Phase::Prepare => {
                roll_back(root, &record);
                RecoveryOutcome::RolledBack
            }
            Phase::Commit => {
                if let Err(e) = finish(root, &record) {
                    tracing::warn!(op = %record.op, error = %e, "an interrupted operation could not be finished");
                    // Left in place: the next open tries again, and nothing is lost meanwhile.
                    continue;
                }
                RecoveryOutcome::Completed
            }
        };
        tracing::info!(op = %record.op, ?outcome, "an interrupted operation was recovered");
        let _ = fsx::remove_durable(&path);
        out.push(Recovered { op: record.op, outcome });
    }
    out
}

fn roll_back(root: &Path, r: &Record) {
    let mut created = Vec::new();
    for s in &r.steps {
        let RecordStep::Write { file, creates } = s else { continue };
        let Some(target) = resolve(root, file) else { continue };
        let _ = fsx::remove_durable(&staged_path(&target, &r.id));
        created.extend(creates.as_deref().and_then(|d| resolve(root, d)));
    }
    // Only an empty folder goes: nothing else of the item was written.
    for dir in created {
        let _ = fs::remove_dir(dir);
    }
}

fn finish(root: &Path, r: &Record) -> io::Result<()> {
    for s in &r.steps {
        match s {
            RecordStep::Write { file, .. } => {
                let Some(target) = resolve(root, file) else { continue };
                let staged = staged_path(&target, &r.id);
                if staged.exists() && !target.parent().is_some_and(fsx::is_redirection) {
                    fsx::commit_staged(&staged, &target)?;
                }
            }
            RecordStep::Remove { file } => {
                if let Some(p) = resolve(root, file) {
                    fsx::remove_durable(&p)?;
                }
            }
            RecordStep::RemoveDir { dir } => {
                if let Some(p) = resolve(root, dir) {
                    fsx::remove_dir_durable(&p)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures directly")]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tempfile::TempDir;

    fn bytes(s: &str) -> Content {
        Content::Bytes(Arc::new(s.as_bytes().to_vec()))
    }

    use crate::fsx::CrashAt;

    /// A split-like operation: a new item with the tail, the original shortened.
    fn split_op(root: &Path) -> Operation {
        let mut op = Operation::journaled(root, "split");
        op.involve("A");
        op.involve("B");
        op.write(root.join("items/B/item.toml"), Folder::Item { create: true }, bytes("kind = \"text\"\n"));
        op.write(root.join("items/B/text.txt"), Folder::Item { create: false }, bytes("tail\n"));
        op.write(root.join("items/A/text.txt"), Folder::Item { create: false }, bytes("head\n"));
        op.remove(root.join("items/A/obsolete.txt"));
        op
    }

    fn setup() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("items/A")).unwrap();
        fs::write(d.path().join("items/A/text.txt"), "head\ntail\n").unwrap();
        fs::write(d.path().join("items/A/obsolete.txt"), "x").unwrap();
        d
    }

    fn state(root: &Path) -> (Option<String>, Option<String>, bool, Vec<String>) {
        let read = |p: &str| fs::read_to_string(root.join(p)).ok();
        let mut leftovers: Vec<String> = Vec::new();
        for dir in ["items/A", "items/B", ".ruqoku/journal"] {
            if let Ok(rd) = fs::read_dir(root.join(dir)) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.ends_with(".next") || n.ends_with(".json") || n.ends_with(".tmp") {
                        leftovers.push(n);
                    }
                }
            }
        }
        (read("items/A/text.txt"), read("items/B/text.txt"), root.join("items/A/obsolete.txt").exists(), leftovers)
    }

    #[test]
    fn a_run_writes_everything_and_leaves_no_record() {
        let d = setup();
        let mut op = split_op(d.path());
        run(&mut op, &fsx::Real, &mut Vec::new()).unwrap();
        let (a, b, obsolete, left) = state(d.path());
        assert_eq!((a.as_deref(), b.as_deref(), obsolete), (Some("head\n"), Some("tail\n"), false));
        assert!(left.is_empty(), "{left:?}");
    }

    /// AS-15, AS-16: a crash after any step leaves, once recovered, the state
    /// before or the state after, and the tail is never lost.
    #[test]
    fn a_crash_at_any_step_recovers_to_before_or_after() {
        let total = 1 + 3 + 1 + 4 + 1; // record, staging, commit point, steps, record removal
        for k in 0..=total {
            let d = setup();
            let mut op = split_op(d.path());
            let r = run(&mut op, &CrashAt::new(k), &mut Vec::new());
            if k == total {
                assert!(r.is_ok());
            } else {
                assert!(matches!(r, Err(OpError::Crashed)), "{k}");
            }
            // The tail is somewhere on disk at every point.
            let on_disk = |root: &Path| {
                let mut all = String::new();
                for p in ["items/A/text.txt", "items/B/text.txt"] {
                    all.push_str(&fs::read_to_string(root.join(p)).unwrap_or_default());
                }
                all
            };
            assert!(on_disk(d.path()).contains("tail"), "{k}");
            let rec = recover(d.path());
            let (a, b, obsolete, left) = state(d.path());
            assert!(left.is_empty(), "{k}: {left:?}");
            let before = (a.as_deref(), b.as_deref(), obsolete) == (Some("head\ntail\n"), None, true);
            let after = (a.as_deref(), b.as_deref(), obsolete) == (Some("head\n"), Some("tail\n"), false);
            assert!(before || after, "{k}: {a:?} {b:?} {obsolete}");
            if before {
                assert!(!d.path().join("items/B").exists(), "{k}: the new item's folder stays");
            }
            let outcome = rec.first().map(|r| r.outcome);
            match k {
                0 => assert_eq!(outcome, None, "no record yet"),
                k if k < 5 => assert_eq!(outcome, Some(RecoveryOutcome::RolledBack), "{k}"),
                k if k < total => assert_eq!(outcome, Some(RecoveryOutcome::Completed), "{k}"),
                _ => assert_eq!(outcome, None),
            }
        }
    }

    /// A step that fails before the commit point tidies away what was
    /// staged; one that fails after it is finished by the next run.
    #[test]
    fn failures_before_and_after_the_commit_point() {
        struct FailRename;
        impl Committer for FailRename {
            fn before(&self, step: fsx::Step) -> io::Result<()> {
                if step == fsx::Step::Rename { Err(io::Error::other("disk full")) } else { Ok(()) }
            }
        }
        let d = setup();
        let mut op = split_op(d.path());
        assert!(matches!(run(&mut op, &FailRename, &mut Vec::new()), Err(OpError::Failed(_))));
        let (a, b, _, left) = state(d.path());
        assert_eq!((a.as_deref(), b), (Some("head\ntail\n"), None));
        assert!(left.is_empty(), "{left:?}");
        assert!(!d.path().join("items/B").exists());
        // The retry goes through.
        run(&mut op, &fsx::Real, &mut Vec::new()).unwrap();
        assert_eq!(state(d.path()).1.as_deref(), Some("tail\n"));
    }

    /// Records come from a file anyone can edit: paths that leave the
    /// project are ignored, and an unreadable record is set aside.
    #[test]
    fn records_cannot_reach_outside_the_project() {
        let d = setup();
        let outside = d.path().join("outside.txt");
        fs::write(&outside, "keep").unwrap();
        let journal = journal_dir(&d.path().join("p"));
        fs::create_dir_all(&journal).unwrap();
        fs::write(
            journal.join("01.json"),
            r#"{"id":"x","op":"evil","items":[],"phase":"commit","steps":[{"step":"remove","file":"../outside.txt"}]}"#,
        )
        .unwrap();
        fs::write(journal.join("02.json"), "{not json").unwrap();
        let r = recover(&d.path().join("p"));
        assert_eq!(r.iter().map(|r| r.outcome).collect::<Vec<_>>(), [RecoveryOutcome::Completed, RecoveryOutcome::Unreadable]);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
        assert!(journal.join("02.unreadable").exists());
    }

    /// Without a record, the steps only keep their order.
    #[test]
    fn ordered_operations_write_in_order() {
        let d = TempDir::new().unwrap();
        let mut op = Operation::ordered("snapshot");
        op.write(d.path().join("s/1.txt"), Folder::Create, bytes("body"));
        op.write(d.path().join("s/1.toml"), Folder::Create, bytes("kind = \"manual\""));
        // Crash after the body: the description is not there.
        assert!(matches!(run(&mut op, &CrashAt::new(1), &mut Vec::new()), Err(OpError::Crashed)));
        assert!(d.path().join("s/1.txt").exists() && !d.path().join("s/1.toml").exists());
        run(&mut op, &fsx::Real, &mut Vec::new()).unwrap();
        assert!(d.path().join("s/1.toml").exists());
        assert!(!journal_dir(d.path()).exists());
    }
}
