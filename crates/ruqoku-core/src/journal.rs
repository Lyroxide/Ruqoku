//! Operations that change several files, and their journal.
//!
//! An [`Operation`] is a list of steps run in order by the save queue's
//! worker. A journaled operation runs in two phases:
//!
//! 1. **Prepare.** A record naming the operation and its steps is
//!    written to `.ruqoku/journal/`. Every file the operation writes is then
//!    written in full to a staged file beside its target. Nothing the writer
//!    has is shortened or removed yet.
//! 2. **Commit.** The record is rewritten to say the new content is complete.
//!    Each staged file is then renamed over its target, files and folders to
//!    go are removed, and finally the record is removed.
//!
//! New content is therefore durable before any existing content is
//! destroyed, so a crash can duplicate text but never lose it, and every
//! commit step can be repeated. A record left by a crash is finished on the next open when it
//! says the content was complete, and rolled back otherwise ([`recover`]).
//! The record holds paths, never document text.
//!
//! An operation without a record only keeps its steps in order: a
//! snapshot's body is written before its description.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::fsx::{self, Committer};
use crate::project::originals;
use crate::save_queue::{Content, Fingerprints, Folder, WriteError};
use crate::timestamp;

pub type Tidy = Arc<dyn Fn() -> io::Result<()> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingSource {
    Required,
    Skip,
    EmptyDocument,
}

impl MissingSource {
    fn apply(self, from: &Path, to: &Path, c: &dyn Committer) -> io::Result<()> {
        match fsx::move_file(from, to, c) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && !from.try_exists()? => match self {
                Self::Required => Err(e),
                Self::Skip => Ok(()),
                Self::EmptyDocument => fsx::create_empty(to),
            },
            result => result,
        }
    }
}

pub enum OpStep {
    Write {
        path: PathBuf,
        folder: Folder,
        content: Content,
        new: bool,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
        missing: MissingSource,
    },
    MoveDirectory {
        from: PathBuf,
        to: PathBuf,
    },
    MakeDir {
        path: PathBuf,
    },
    RemoveEmpty {
        path: PathBuf,
    },
    Remove {
        path: PathBuf,
    },
    RemoveDir {
        path: PathBuf,
    },
    /// Housekeeping once the content is in place, such as pruning old
    /// automatic snapshots. It is not recorded: recovery skips it,
    /// and its failure is logged, not reported.
    Tidy(Tidy),
}

impl OpStep {
    pub fn path(&self) -> Option<&Path> {
        match self {
            OpStep::Write { path, .. }
            | OpStep::Remove { path }
            | OpStep::RemoveDir { path }
            | OpStep::MakeDir { path }
            | OpStep::RemoveEmpty { path } => Some(path),
            OpStep::Move { to, .. } | OpStep::MoveDirectory { to, .. } => Some(to),
            OpStep::Tidy(_) => None,
        }
    }
}

pub struct Operation {
    id: String,
    name: &'static str,
    root: Option<PathBuf>,
    steps: Vec<OpStep>,
    carried: Vec<(PathBuf, PathBuf)>,
    commit: Option<Record>,
    pub(crate) kept_outside: bool,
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
        Operation { root: Some(root.to_path_buf()), ..Operation::ordered(name) }
    }

    /// Steps kept in order, with no record.
    pub fn ordered(name: &'static str) -> Operation {
        Operation {
            id: timestamp::file_stamp(),
            name,
            root: None,
            steps: Vec::new(),
            carried: Vec::new(),
            commit: None,
            kept_outside: false,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn write(&mut self, path: PathBuf, folder: Folder, content: Content) {
        self.steps.push(OpStep::Write { path, folder, content, new: false });
    }

    /// Never replace a file that appeared after a tree name was allocated.
    pub(crate) fn create_file(&mut self, path: PathBuf, content: Content) {
        assert!(self.root.is_some());
        self.steps.push(OpStep::Write { path, folder: Folder::Item { create: true }, content, new: true });
    }

    pub(crate) fn move_file(&mut self, from: PathBuf, to: PathBuf, missing: MissingSource) {
        if from != to {
            self.steps.push(OpStep::Move { from, to, missing });
        }
    }

    /// One filesystem rename carries the entire directory. Only the save
    /// queue needs the individual paths of its open and pending documents.
    pub(crate) fn move_directory(&mut self, from: PathBuf, to: PathBuf, carried: Vec<(PathBuf, PathBuf)>) {
        self.steps.push(OpStep::MoveDirectory { from, to });
        self.carried.extend(carried);
    }

    pub(crate) fn moves(&self) -> impl DoubleEndedIterator<Item = (&Path, &Path)> {
        self.steps
            .iter()
            .filter_map(|s| match s {
                OpStep::Move { from, to, .. } | OpStep::MoveDirectory { from, to } => {
                    Some((from.as_path(), to.as_path()))
                }
                _ => None,
            })
            .chain(self.carried.iter().map(|(a, b)| (a.as_path(), b.as_path())))
    }

    pub(crate) fn make_dir(&mut self, path: PathBuf) {
        self.steps.push(OpStep::MakeDir { path });
    }

    pub(crate) fn remove_empty(&mut self, path: PathBuf) {
        self.steps.push(OpStep::RemoveEmpty { path });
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

    pub(crate) fn committed(&self) -> bool {
        self.commit.is_some()
    }

    pub(crate) fn drop_path(&mut self, path: &Path) {
        assert!(!self.committed(), "cannot drop path from a committed operation");
        self.steps.retain(|s| !matches!(s, OpStep::Write { path: p, .. } | OpStep::Remove { path: p } if p == path));
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.steps.iter().filter_map(OpStep::path)
    }

    /// Whether the operation changes `p` or something inside it.
    pub fn touches(&self, p: &Path) -> bool {
        self.steps.iter().any(|s| match s {
            OpStep::RemoveDir { path } => p.starts_with(path),
            // A move carries pending edits along; it doesn't supersede them.
            OpStep::Move { .. }
            | OpStep::MoveDirectory { .. }
            | OpStep::MakeDir { .. }
            | OpStep::RemoveEmpty { .. } => false,
            s => s.path() == Some(p),
        })
    }

    fn record_path(&self) -> Option<PathBuf> {
        self.root.as_ref().map(|r| journal_dir(r).join(format!("{}.json", self.id)))
    }

    fn staged(&self, target: &Path) -> PathBuf {
        staged_path(target, &self.id)
    }

    fn validate(&self, root: &Path) -> Result<(), WriteError> {
        let dirs = journal_dir(root);
        for path in self.paths().chain(self.moves().map(|(src, _)| src)).chain([dirs.as_path()]) {
            if fsx::redirected_in(root, path)
                || relative(root, path).and_then(|name| resolve(root, &name)).as_deref() != Some(path)
            {
                return Err(WriteError::Redirected);
            }
        }
        let mut destinations = std::collections::HashSet::new();
        let mut writes = std::collections::HashSet::new();
        for step in &self.steps {
            let to = match step {
                OpStep::Write { path, new, .. } => {
                    writes.insert(path);
                    if !new {
                        continue;
                    }
                    path
                }
                OpStep::Move { from, to, missing } => {
                    if !writes.contains(from) {
                        match fs::symlink_metadata(from) {
                            Ok(m) if m.is_file() => {}
                            Err(e) if *missing != MissingSource::Required && e.kind() == io::ErrorKind::NotFound => {}
                            Err(e) => return Err(e.into()),
                            _ => return Err(io::Error::other(format!("not a file: {}", from.display())).into()),
                        }
                    }
                    to
                }
                OpStep::MoveDirectory { from, to } => {
                    if !fs::symlink_metadata(from)?.is_dir() || to.starts_with(from) {
                        return Err(io::Error::other(format!("invalid folder move: {}", from.display())).into());
                    }
                    to
                }
                _ => continue,
            };
            let same_entry = || match step {
                OpStep::Move { from, .. } | OpStep::MoveDirectory { from, .. } => fsx::case_alias(from, to),
                _ => false,
            };
            if !destinations.insert(to) || (to.try_exists()? && !same_entry()) {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, to.display().to_string()).into());
            }
        }
        Ok(())
    }

    fn prepare(&self, root: &Path, seen: &Fingerprints) -> io::Result<Record> {
        let steps = self
            .steps
            .iter()
            .filter_map(|s| match s {
                OpStep::Write { path, new, .. } => Some(RecordStep::Write { file: relative(root, path)?, new: *new }),
                OpStep::Remove { path } => Some(RecordStep::Remove { file: relative(root, path)? }),
                OpStep::RemoveDir { path } => Some(RecordStep::RemoveDir { dir: relative(root, path)? }),
                OpStep::Move { from, to, missing } => {
                    Some(RecordStep::Move { from: relative(root, from)?, to: relative(root, to)?, missing: *missing })
                }
                OpStep::MoveDirectory { from, to } => {
                    Some(RecordStep::MoveDirectory { from: relative(root, from)?, to: relative(root, to)? })
                }
                OpStep::MakeDir { path } => Some(RecordStep::MakeDir { dir: relative(root, path)? }),
                OpStep::RemoveEmpty { path } => Some(RecordStep::RemoveEmpty { dir: relative(root, path)? }),
                OpStep::Tidy(_) => None,
            })
            .collect();
        let mut dirs = Vec::new();
        let mut before = BTreeMap::new();
        for step in &self.steps {
            if let OpStep::Write { path, folder, .. } = step
                && folder.creates()
            {
                for p in path.ancestors().skip(1).take_while(|p| *p != root && !p.exists()) {
                    if let Some(dir) = relative(root, p) {
                        dirs.push(dir);
                    }
                }
            }
            if let OpStep::Write { path, new: false, .. } | OpStep::Remove { path } = step
                && let Some(stamp) = seen.baseline(path)?
            {
                before.insert(relative(root, path).expect("validated path"), stamp);
            }
        }
        dirs.sort_unstable();
        dirs.dedup();
        Ok(Record { id: self.id.clone(), op: self.name.to_string(), phase: Phase::Prepare, steps, dirs, before })
    }
}

pub(crate) fn journal_dir(root: &Path) -> PathBuf {
    root.join(".ruqoku").join("journal")
}

fn staged_path(target: &Path, op: &str) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}.{op}.next"))
}

pub(crate) fn relative(root: &Path, path: &Path) -> Option<String> {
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
    Prepare,
    Commit,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum RecordStep {
    Write { file: String, new: bool },
    Remove { file: String },
    RemoveDir { dir: String },
    Move { from: String, to: String, missing: MissingSource },
    MoveDirectory { from: String, to: String },
    MakeDir { dir: String },
    RemoveEmpty { dir: String },
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    id: String,
    op: String,
    phase: Phase,
    steps: Vec<RecordStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    before: BTreeMap<String, Stamp>,
}

pub(crate) type Stamp = (u64, [u8; 32]);

fn stamp(bytes: &[u8]) -> Stamp {
    (bytes.len() as u64, *blake3::hash(bytes).as_bytes())
}

fn read_existing(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fsx::read_with_meta(path) {
        Ok((bytes, _)) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Record {
    fn keep_changed(&self, root: &Path, path: &Path, c: &dyn Committer) -> io::Result<bool> {
        if fsx::redirected_in(root, path) {
            return Err(io::Error::other("link in a committed operation"));
        }
        let Some(bytes) = read_existing(path)? else { return Ok(false) };
        let file = relative(root, path).ok_or_else(|| io::Error::other("invalid journal path"))?;
        if self.before.get(&file) == Some(&stamp(&bytes)) {
            return Ok(false);
        }
        originals::keep(root, path, &bytes, c).map_err(io::Error::other)?;
        // A sync client can write again while the first copy is being flushed.
        if fsx::redirected_in(root, path) || read_existing(path)?.as_deref() != Some(bytes.as_slice()) {
            return Err(io::Error::other("file changed again while keeping an outside edit"));
        }
        Ok(true)
    }

    // On volumes without an exclusive rename a crash can strand the empty
    // reservation. Only committed replays may reclaim it, never a live move.
    fn replay_move(&self, root: &Path, from: &Path, to: &Path, apply: impl Fn() -> io::Result<()>) -> io::Result<bool> {
        let Err(e) = apply() else { return Ok(false) };
        if !cfg!(unix) || e.kind() != io::ErrorKind::AlreadyExists || from == to || fsx::case_alias(from, to) {
            return Err(e);
        }
        let source = fs::symlink_metadata(from)?;
        let reserved = fs::symlink_metadata(to)?;
        let kept = if source.is_dir() && reserved.is_dir() {
            fsx::remove_empty(to)?;
            false
        } else if source.is_file() && reserved.is_file() && reserved.len() == 0 {
            // This could also be a new, empty document. Keep it and recheck
            // that the name still refers to the same empty file.
            let kept = self.keep_changed(root, to, &fsx::Real)?;
            let current = fs::symlink_metadata(to)?;
            if current.len() != 0 || !current.is_file() || fsx::identity(to, &current) != fsx::identity(to, &reserved) {
                return Err(e);
            }
            fsx::remove_durable(to)?;
            kept
        } else {
            return Err(e);
        };
        apply()?;
        Ok(kept)
    }
}

#[derive(Debug)]
pub(crate) enum OpError {
    Conflicts(Vec<PathBuf>),
    Failed(WriteError),
    Crashed,
}

pub(crate) fn run(op: &mut Operation, c: &dyn Committer, seen: &Fingerprints) -> Result<(), OpError> {
    let mut point = 0usize;
    let step = |point: &mut usize| -> Result<(), OpError> {
        let r = c.before_op_step(*point).map_err(|_| OpError::Crashed);
        *point += 1;
        r
    };
    let journaled = op.root.is_some();
    if journaled && !op.committed() {
        let root = op.root.as_deref().expect("journaled");
        op.validate(root).map_err(OpError::Failed)?;
        let record = op.record_path().expect("a journaled operation has a record");
        step(&mut point)?;
        let mut plan = op.prepare(root, seen).map_err(|e| OpError::Failed(e.into()))?;
        write_record(&record, &plan, c).map_err(OpError::Failed)?;
        for s in &op.steps {
            let OpStep::Write { path, folder, content, .. } = s else { continue };
            step(&mut point)?;
            let r = ensure_folder(path, *folder)
                .and_then(|()| fsx::write_atomic_with(&op.staged(path), &content.bytes(), c).map_err(WriteError::from));
            if let Err(e) = r {
                roll_back(root, &plan);
                let _ = fsx::remove_durable(&record);
                return Err(OpError::Failed(e));
            }
        }
        step(&mut point)?;
        plan.phase = Phase::Commit;
        plan.dirs.clear();
        write_record(&record, &plan, c).map_err(OpError::Failed)?;
        op.commit = Some(plan);
    }
    let mut keep_changed = |path: &Path| -> io::Result<()> {
        if let (Some(root), Some(record)) = (&op.root, &op.commit) {
            op.kept_outside |= record.keep_changed(root, path, c)?;
        }
        Ok(())
    };
    for i in 0..op.steps.len() {
        step(&mut point)?;
        let s = &op.steps[i];
        let r: Result<(), WriteError> = match s {
            OpStep::Write { path, folder, content, new } => {
                if journaled {
                    let staged = staged_path(path, &op.id);
                    match fs::symlink_metadata(&staged) {
                        // On a retry this step may already have committed.
                        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(e) => Err(e.into()),
                        Ok(m) if !m.is_file() || fsx::is_redirection(&staged) => Err(WriteError::Redirected),
                        Ok(_) => fsx::read_with_meta(&staged)
                            .and_then(|(bytes, _)| {
                                if *new {
                                    fsx::move_file(&staged, path, c)?;
                                } else {
                                    fsx::commit_checked(&staged, path, || keep_changed(path))?;
                                }
                                seen.note_written(path, Some(&bytes));
                                Ok(())
                            })
                            .map_err(WriteError::from),
                    }
                } else {
                    let bytes = content.bytes();
                    ensure_folder(path, *folder)
                        .and_then(|()| {
                            fsx::write_file(path, &bytes, fsx::Publish::Replace, c, || seen.ensure_unchanged(path))
                        })
                        .map(|()| seen.note_written(path, Some(&bytes)))
                }
            }
            OpStep::Remove { path } => {
                let checked =
                    if journaled { keep_changed(path).map_err(WriteError::from) } else { seen.ensure_unchanged(path) };
                checked
                    .and_then(|()| fsx::remove_durable(path).map_err(WriteError::from))
                    .map(|()| seen.note_written(path, None))
            }
            OpStep::RemoveDir { path } => fsx::remove_dir_durable(path).map_err(WriteError::from),
            OpStep::Move { from, to, missing } => missing.apply(from, to, c).map_err(WriteError::from),
            OpStep::MoveDirectory { from, to } => fsx::move_directory(from, to, c).map_err(WriteError::from),
            OpStep::MakeDir { path } => fsx::create_dir_durable(path).map_err(WriteError::from),
            OpStep::RemoveEmpty { path } => fsx::remove_empty(path).map_err(WriteError::from),
            OpStep::Tidy(f) => {
                if let Err(e) = f() {
                    tracing::warn!(op = op.name, error = %e, "housekeeping after an operation failed");
                }
                Ok(())
            }
        };
        r.map_err(|e| match (e, s.path()) {
            (WriteError::Conflict, Some(path)) => OpError::Conflicts(vec![path.to_owned()]),
            (WriteError::Io { kind, message }, Some(path)) => {
                let target = match s {
                    OpStep::Move { from, .. } | OpStep::MoveDirectory { from, .. } => {
                        format!("{} -> {}", from.display(), path.display())
                    }
                    _ => path.display().to_string(),
                };
                OpError::Failed(WriteError::Io {
                    kind,
                    message: format!("{} ({}/{}): {target}: {message}", op.name, i + 1, op.steps.len()),
                })
            }
            (e, _) => OpError::Failed(e),
        })?;
    }
    if let Some(record) = op.record_path() {
        step(&mut point)?;
        fsx::remove_durable(&record).map_err(|e| OpError::Failed(e.into()))?;
    }
    Ok(())
}

fn ensure_folder(path: &Path, folder: Folder) -> Result<(), WriteError> {
    let dir = fsx::parent_dir(path);
    if folder.redirected(dir) {
        return Err(WriteError::Redirected);
    }
    if !dir.is_dir() {
        folder.create(dir)?;
    }
    Ok(())
}

fn write_record(path: &Path, record: &Record, c: &dyn Committer) -> Result<(), WriteError> {
    fsx::create_dir_durable(fsx::parent_dir(path))?;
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
    KeptOutside,
    /// The new content was incomplete; what it had staged was removed and
    /// the project is as it was before.
    RolledBack,
    /// The record could not be read and was set aside untouched.
    Unreadable,
}

/// Finishes or rolls back the operations a crash interrupted. Runs
/// on open, before the items are read. Records are handled oldest first.
pub(crate) fn recover(root: &Path) -> io::Result<Vec<Recovered>> {
    let dir = journal_dir(root);
    if fsx::redirected_in(root, &dir) {
        return Err(io::Error::other("the project journal is a link"));
    }
    let rd = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in rd {
        let path = entry?.path();
        if path.extension().is_some_and(|x| x == "json") {
            names.push(path);
        }
    }
    names.sort();
    let mut out = Vec::new();
    for path in names {
        if fsx::is_redirection(&path) {
            return Err(io::Error::other("the operation record is a link"));
        }
        let record: Option<Record> = serde_json::from_slice(&fsx::read_with_meta(&path)?.0).ok();
        let Some(record) = record.filter(|r| !r.id.is_empty() && !r.id.contains(['/', '\\', ':'])) else {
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
                // Never load a half-moved tree. The record stays for a retry.
                if finish(root, &record)? { RecoveryOutcome::KeptOutside } else { RecoveryOutcome::Completed }
            }
        };
        tracing::info!(op = %record.op, ?outcome, "an interrupted operation was recovered");
        fsx::remove_durable(&path)?;
        out.push(Recovered { op: record.op, outcome });
    }
    Ok(out)
}

fn roll_back(root: &Path, r: &Record) {
    for s in &r.steps {
        let RecordStep::Write { file, .. } = s else { continue };
        let Some(target) = resolve(root, file).filter(|p| !fsx::redirected_in(root, fsx::parent_dir(p))) else {
            continue;
        };
        let _ = fsx::remove_durable(&staged_path(&target, &r.id));
    }
    for dir in r.dirs.iter().rev().filter_map(|dir| resolve(root, dir)) {
        if !fsx::redirected_in(root, &dir) {
            let _ = fs::remove_dir(dir);
        }
    }
}

fn finish(root: &Path, r: &Record) -> io::Result<bool> {
    let mut kept = false;
    // A link substituted during a crash must block the whole replay.
    // Skipping just the destination could then delete the only source.
    let checked = |rel: &str| -> io::Result<Option<PathBuf>> {
        let path = resolve(root, rel);
        if path.as_ref().is_some_and(|p| fsx::redirected_in(root, p)) {
            return Err(io::Error::other(format!("link in an interrupted operation: {rel}")));
        }
        Ok(path)
    };
    for s in &r.steps {
        let in_step = |e: io::Error| {
            let context = match s {
                RecordStep::Write { file, .. } => format!("write {file}"),
                RecordStep::Move { from, to, .. } | RecordStep::MoveDirectory { from, to } => {
                    format!("move {from} -> {to}")
                }
                RecordStep::Remove { file: path }
                | RecordStep::RemoveDir { dir: path }
                | RecordStep::RemoveEmpty { dir: path } => format!("remove {path}"),
                RecordStep::MakeDir { dir } => format!("create {dir}"),
            };
            io::Error::new(e.kind(), format!("{}: {context}: {e}", r.op))
        };
        match s {
            RecordStep::Write { file, new } => {
                let Some(target) = checked(file)? else { continue };
                let staged = staged_path(&target, &r.id);
                if fsx::is_redirection(&staged) {
                    return Err(in_step(io::Error::other("a staged project file is a link")));
                }
                if staged.try_exists().map_err(in_step)? {
                    if *new {
                        kept |= r
                            .replay_move(root, &staged, &target, || fsx::move_file(&staged, &target, &fsx::Real))
                            .map_err(in_step)?;
                    } else {
                        fsx::commit_checked(&staged, &target, || {
                            kept |= r.keep_changed(root, &target, &fsx::Real)?;
                            Ok(())
                        })
                        .map_err(in_step)?;
                    }
                }
            }
            RecordStep::Remove { file } => {
                if let Some(p) = checked(file)? {
                    kept |= r.keep_changed(root, &p, &fsx::Real).map_err(in_step)?;
                    fsx::remove_durable(&p).map_err(in_step)?;
                }
            }
            RecordStep::RemoveDir { dir } => {
                if let Some(p) = checked(dir)? {
                    fsx::remove_dir_durable(&p).map_err(in_step)?;
                }
            }
            RecordStep::Move { from, to, missing } => {
                if let (Some(from), Some(to)) = (checked(from)?, checked(to)?) {
                    kept |=
                        r.replay_move(root, &from, &to, || missing.apply(&from, &to, &fsx::Real)).map_err(in_step)?;
                }
            }
            RecordStep::MoveDirectory { from, to } => {
                if let (Some(from), Some(to)) = (checked(from)?, checked(to)?) {
                    kept |= r
                        .replay_move(root, &from, &to, || fsx::move_directory(&from, &to, &fsx::Real))
                        .map_err(in_step)?;
                }
            }
            RecordStep::MakeDir { dir } => {
                if let Some(p) = checked(dir)? {
                    fsx::create_dir_durable(&p).map_err(in_step)?;
                }
            }
            RecordStep::RemoveEmpty { dir } => {
                if let Some(p) = checked(dir)? {
                    fsx::remove_empty(&p).map_err(in_step)?;
                }
            }
        }
    }
    Ok(kept)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures directly")]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn bytes(s: &str) -> Content {
        Content::Bytes(Arc::new(s.as_bytes().to_vec()))
    }

    use crate::fsx::CrashAt;

    fn split_op(root: &Path) -> Operation {
        let mut op = Operation::journaled(root, "split");
        op.write(root.join("Draft/Two/Scene.txt"), Folder::Item { create: true }, bytes("tail\n"));
        op.write(root.join("project.toml"), Folder::Existing, bytes("new index"));
        op.write(root.join("Draft/One/Scene.txt"), Folder::Item { create: false }, bytes("head\n"));
        op.remove(root.join("Draft/One/obsolete.txt"));
        op
    }

    fn setup() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("Draft/One")).unwrap();
        fs::write(d.path().join("Draft/One/Scene.txt"), "head\ntail\n").unwrap();
        fs::write(d.path().join("Draft/One/obsolete.txt"), "x").unwrap();
        d
    }

    fn state(root: &Path) -> (Option<String>, Option<String>, bool, Vec<String>) {
        let read = |p: &str| fs::read_to_string(root.join(p)).ok();
        let mut leftovers: Vec<String> = Vec::new();
        for dir in ["", "Draft/One", "Draft/Two", ".ruqoku/journal"] {
            if let Ok(rd) = fs::read_dir(root.join(dir)) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.ends_with(".next") || n.ends_with(".json") || n.ends_with(".tmp") {
                        leftovers.push(n);
                    }
                }
            }
        }
        (
            read("Draft/One/Scene.txt"),
            read("Draft/Two/Scene.txt"),
            root.join("Draft/One/obsolete.txt").exists(),
            leftovers,
        )
    }

    #[test]
    fn a_crash_at_any_step_recovers_to_before_or_after() {
        let total = 1 + 3 + 1 + 4 + 1;
        for k in 0..=total {
            let d = setup();
            let mut op = split_op(d.path());
            let r = run(&mut op, &CrashAt::new(k), &Default::default());
            if k == total {
                assert!(r.is_ok());
            } else {
                assert!(matches!(r, Err(OpError::Crashed)), "{k}");
            }
            let (a, b, ..) = state(d.path());
            assert!([a, b].iter().flatten().any(|s| s.contains("tail")), "{k}");
            let rec = recover(d.path()).unwrap();
            let (a, b, obsolete, left) = state(d.path());
            assert!(left.is_empty(), "{k}: {left:?}");
            let before = (a.as_deref(), b.as_deref(), obsolete) == (Some("head\ntail\n"), None, true);
            let after = (a.as_deref(), b.as_deref(), obsolete) == (Some("head\n"), Some("tail\n"), false);
            assert!(after || before && k < total, "{k}: {a:?} {b:?} {obsolete}");
            if before {
                assert!(!d.path().join("Draft/Two").exists(), "{k}: the new item's folder stays");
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

    #[test]
    fn replay_and_live_retry_both_keep_newer_files_before_replacing_or_removing_them() {
        for reopen in [false, true] {
            let d = setup();
            let root = d.path();
            let mut op = split_op(root);
            assert!(matches!(run(&mut op, &CrashAt::new(6), &Default::default()), Err(OpError::Crashed)));
            fs::write(root.join("Draft/One/Scene.txt"), "new words\n").unwrap();
            fs::write(root.join("Draft/One/obsolete.txt"), "changed").unwrap();
            if reopen {
                assert_eq!(recover(root).unwrap()[0].outcome, RecoveryOutcome::KeptOutside);
            } else {
                run(&mut op, &fsx::Real, &Default::default()).unwrap();
                assert!(op.kept_outside);
            }
            let copies = root.join(originals::DIR);
            assert_eq!(fs::read(copies.join("Scene.txt")).unwrap(), b"new words\n");
            assert_eq!(fs::read(copies.join("obsolete.txt")).unwrap(), b"changed");
            assert_eq!(state(root).0.as_deref(), Some("head\n"));
            assert!(!state(root).2);
        }
    }

    #[test]
    fn another_outside_edit_during_save_of_the_first_copy_waits_for_a_retry() {
        struct EditDuringBackup(PathBuf);
        impl Committer for EditDuringBackup {
            fn before(&self, step: fsx::Step) -> io::Result<()> {
                if step == fsx::Step::FlushTemp {
                    fs::write(&self.0, "second")?;
                }
                Ok(())
            }
        }

        let d = setup();
        let root = d.path();
        let path = root.join("Draft/One/Scene.txt");
        let mut op = Operation::journaled(root, "restore");
        op.write(path.clone(), Folder::Existing, bytes("restored"));
        let seen = Fingerprints::default();
        assert!(matches!(run(&mut op, &CrashAt::new(3), &seen), Err(OpError::Crashed)));
        fs::write(&path, "first").unwrap();
        assert!(matches!(run(&mut op, &EditDuringBackup(path.clone()), &seen), Err(OpError::Failed(_))));
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(recover(root).unwrap()[0].outcome, RecoveryOutcome::KeptOutside);
        assert_eq!(fs::read(path).unwrap(), b"restored");
        let mut copies: Vec<_> = fs::read_dir(root.join(originals::DIR))
            .unwrap()
            .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
            .collect();
        copies.sort();
        assert_eq!(copies, ["first", "second"]);
    }

    #[test]
    fn a_failed_staging_pass_removes_every_new_ancestor_but_not_existing_content() {
        let d = setup();
        let root = d.path();
        let mut op = Operation::journaled(root, "nested");
        op.write(root.join("Draft/Two/Sub/Detail/Scene.txt"), Folder::Item { create: true }, bytes("tail"));
        op.write(root.join("Missing/File.txt"), Folder::Existing, bytes("no folder"));
        assert!(matches!(run(&mut op, &fsx::Real, &Default::default()), Err(OpError::Failed(_))));
        assert!(!root.join("Draft/Two").exists());
        assert_eq!(state(root).0.as_deref(), Some("head\ntail\n"));
    }

    #[test]
    fn failures_before_and_after_the_commit_point() {
        let d = setup();
        let mut op = split_op(d.path());
        assert!(matches!(run(&mut op, &fsx::FailAt(fsx::Step::Rename), &Default::default()), Err(OpError::Failed(_))));
        let (a, b, _, left) = state(d.path());
        assert_eq!((a.as_deref(), b), (Some("head\ntail\n"), None));
        assert!(left.is_empty(), "{left:?}");
        assert!(!d.path().join("Draft/Two").exists());
        run(&mut op, &fsx::Real, &Default::default()).unwrap();
        assert_eq!(state(d.path()).1.as_deref(), Some("tail\n"));
    }

    #[test]
    fn a_new_destination_appearing_during_commit_is_never_overwritten() {
        let d = setup();
        let target = d.path().join("Scene.txt");
        let mut op = Operation::journaled(d.path(), "new_scene");
        op.create_file(target.clone(), bytes("mine"));
        // Prepare record, stage the new file, commit record, then stop
        // immediately before publishing the file.
        assert!(matches!(run(&mut op, &CrashAt::new(3), &Default::default()), Err(OpError::Crashed)));
        assert!(op.committed());
        fs::write(&target, "outside").unwrap();
        let Err(OpError::Failed(WriteError::Io { kind, message })) = run(&mut op, &fsx::Real, &Default::default())
        else {
            panic!("a collision must stop the running operation");
        };
        assert_eq!(kind, io::ErrorKind::AlreadyExists);
        assert!(message.contains("new_scene (1/1)") && message.contains("Scene.txt"), "{message}");
        let err = recover(d.path()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(err.to_string().contains("write Scene.txt"), "{err}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "outside");
        assert!(op.record_path().unwrap().is_file());
        let other = d.path().join("Other.txt");
        fs::rename(&target, &other).unwrap();
        assert_eq!(recover(d.path()).unwrap()[0].outcome, RecoveryOutcome::Completed);
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
        assert_eq!(fs::read_to_string(&other).unwrap(), "outside");
    }

    #[test]
    fn a_missing_source_does_not_publish_a_phantom_move() {
        let d = setup();
        let mut op = Operation::journaled(d.path(), "move_scene");
        op.move_file(d.path().join("Missing.txt"), d.path().join("Scene.txt"), MissingSource::Required);
        op.write(d.path().join("project.toml"), Folder::Existing, bytes("new index"));
        assert!(matches!(run(&mut op, &fsx::Real, &Default::default()), Err(OpError::Failed(_))));
        assert!(!op.committed() && !op.record_path().unwrap().exists());
        assert!(!d.path().join("project.toml").exists());
    }

    #[cfg(unix)]
    #[test]
    fn publishing_and_moving_without_exclusive_rename_preserves_collisions_and_replays_links() {
        let d = setup();
        let root = d.path();
        let folder = root.join("Draft/One");
        let moved = root.join("October");
        let file = root.join("Page.txt");
        let mut op = Operation::journaled(root, "new_and_rename");
        op.create_file(file.clone(), bytes("new"));
        op.move_directory(folder.clone(), moved.clone(), vec![]);
        run(&mut op, &fsx::NoExclusiveRename, &Default::default()).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read(moved.join("Scene.txt")).unwrap(), b"head\ntail\n");
        assert!(!folder.exists());
        let other = root.join("Occupied.txt");
        fs::write(&other, b"someone else").unwrap();
        let e = fsx::move_file(&file, &other, &fsx::NoExclusiveRename).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&other).unwrap(), b"someone else");
        assert_eq!(fs::read(&file).unwrap(), b"new");
        let other = root.join("Other.txt");
        let mut op = Operation::journaled(root, "rename");
        op.move_file(file.clone(), other.clone(), MissingSource::Required);
        assert!(matches!(run(&mut op, &CrashAt::new(2), &Default::default()), Err(OpError::Crashed)));
        fs::hard_link(&file, &other).unwrap();
        recover(root).unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"new");
        assert!(!file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn replay_reclaims_empty_reservations_but_stops_at_unrelated_contents() {
        for directory in [true, false] {
            let d = setup();
            let root = d.path();
            let from = root.join(if directory { "Draft/One" } else { "Draft/One/Scene.txt" });
            let to = root.join("Two");
            let mut op = Operation::journaled(root, "rename");
            if directory {
                op.move_directory(from.clone(), to.clone(), vec![]);
            } else {
                op.move_file(from.clone(), to.clone(), MissingSource::Required);
            }
            assert!(matches!(run(&mut op, &CrashAt::new(2), &Default::default()), Err(OpError::Crashed)));
            let (other, moved) = if directory {
                fs::create_dir(&to).unwrap();
                (to.join("watch.txt"), to.join("Scene.txt"))
            } else {
                (to.clone(), to.clone())
            };
            fs::write(&other, "neighbor").unwrap();
            assert_eq!(recover(root).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(&other).unwrap(), b"neighbor");
            if directory {
                fs::remove_file(other).unwrap();
            } else {
                fs::write(other, "").unwrap();
            }
            assert!(run(&mut op, &fsx::NoExclusiveRename, &Default::default()).is_err(), "live moves stay exclusive");
            recover(root).unwrap();
            assert_eq!(fs::read(moved).unwrap(), b"head\ntail\n");
            assert!(!from.exists());
            assert!(recover(root).unwrap().is_empty());
        }
    }

    #[test]
    fn records_cannot_reach_outside_the_project() {
        let d = setup();
        let outside = d.path().join("outside.txt");
        fs::write(&outside, "keep").unwrap();
        let journal = journal_dir(&d.path().join("p"));
        fs::create_dir_all(&journal).unwrap();
        fs::write(
            journal.join("01.json"),
            r#"{"id":"x","op":"evil","phase":"commit","steps":[{"step":"remove","file":"../outside.txt"}]}"#,
        )
        .unwrap();
        fs::write(journal.join("02.json"), "{not json").unwrap();
        let r = recover(&d.path().join("p")).unwrap();
        assert_eq!(r.iter().map(|r| r.outcome).collect::<Vec<_>>(), [RecoveryOutcome::Completed, RecoveryOutcome::Unreadable]);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
        assert!(journal.join("02.unreadable").exists());
    }

    #[cfg(unix)]
    #[test]
    fn records_are_not_finished_through_a_link() {
        let d = setup();
        let (root, outside) = (d.path().join("p"), d.path().join("outside"));
        fs::create_dir_all(root.join("Draft/One")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("kept.txt"), "keep").unwrap();
        fs::write(staged_path(&outside.join("new.txt"), "x"), "planted").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("Draft/One/assets")).unwrap();
        let journal = journal_dir(&root);
        fs::create_dir_all(&journal).unwrap();
        let remove = r#"{"step":"remove","file":"Draft/One/assets/kept.txt"}"#;
        let write = r#"{"step":"write","file":"Draft/One/assets/new.txt","new":false}"#;
        let record = format!(r#"{{"id":"x","op":"evil","phase":"commit","steps":[{remove},{write}]}}"#);
        fs::write(journal.join("01.json"), record).unwrap();
        recover(&root).unwrap_err();
        assert_eq!(fs::read_to_string(outside.join("kept.txt")).unwrap(), "keep");
        assert!(!outside.join("new.txt").exists());
    }

    #[test]
    fn ordered_operations_write_in_order() {
        let d = TempDir::new().unwrap();
        let mut op = Operation::ordered("snapshot");
        op.write(d.path().join("s/1.txt"), Folder::Create, bytes("body"));
        op.write(d.path().join("s/1.toml"), Folder::Create, bytes("kind = \"manual\""));
        assert!(matches!(run(&mut op, &CrashAt::new(1), &Default::default()), Err(OpError::Crashed)));
        assert!(d.path().join("s/1.txt").exists() && !d.path().join("s/1.toml").exists());
        run(&mut op, &fsx::Real, &Default::default()).unwrap();
        assert!(d.path().join("s/1.toml").exists());
        assert!(!journal_dir(d.path()).exists());
    }
}
