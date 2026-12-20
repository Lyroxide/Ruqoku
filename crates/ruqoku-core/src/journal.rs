//! Operations that change several files, and their journal.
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
//! destroyed, so a crash can duplicate text but never lose it, and every
//! commit step can be repeated. A record left by a crash is finished on the next open when it
//! says the content was complete, and rolled back otherwise ([`recover`]).
//! The record holds item IDs and step names only, never text.
//!
//! An operation without a record only keeps its steps in order: a
//! snapshot's body is written before its description.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::fsx::{self, Committer};
use crate::save_queue::{Content, Folder, WriteError};
use crate::timestamp;

/// Housekeeping run after an operation's content is in place.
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
    /// The file or folder the step changes.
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

/// A change to several files, made as one.
pub struct Operation {
    id: String,
    name: &'static str,
    items: Vec<String>,
    root: Option<PathBuf>,
    steps: Vec<OpStep>,
    carried: Vec<(PathBuf, PathBuf)>,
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
        Operation { root: Some(root.to_path_buf()), ..Operation::ordered(name) }
    }

    /// Steps kept in order, with no record.
    pub fn ordered(name: &'static str) -> Operation {
        Operation {
            id: timestamp::file_stamp(),
            name,
            items: Vec::new(),
            root: None,
            steps: Vec::new(),
            carried: Vec::new(),
            committed: false,
        }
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
        self.committed
    }

    pub(crate) fn drop_path(&mut self, path: &Path) {
        assert!(!self.committed, "cannot drop path from a committed operation");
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

    fn record(&self, phase: Phase) -> Option<Record> {
        let root = self.root.as_ref()?;
        let steps = self
            .steps
            .iter()
            .filter_map(|s| match s {
                OpStep::Write { path, folder, new, .. } => Some(RecordStep::Write {
                    file: relative(root, path)?,
                    new: *new,
                    creates: (folder.creates() && !fsx::parent_dir(path).is_dir())
                        .then(|| path.parent().and_then(|d| relative(root, d)))
                        .flatten(),
                }),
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
        if matches!(phase, Phase::Prepare) {
            for step in &self.steps {
                let OpStep::Write { path, folder, .. } = step else { continue };
                if folder.creates() {
                    for p in path.ancestors().skip(1).take_while(|p| *p != root && !p.exists()) {
                        if let Some(dir) = relative(root, p) {
                            dirs.push(dir);
                        }
                    }
                }
            }
            dirs.sort_unstable();
            dirs.dedup();
        }
        Some(Record { id: self.id.clone(), op: self.name.to_string(), items: self.items.clone(), phase, steps, dirs })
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
    Write {
        file: String,
        #[serde(default)]
        new: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creates: Option<String>,
    },
    Remove {
        file: String,
    },
    RemoveDir {
        dir: String,
    },
    Move {
        from: String,
        to: String,
        missing: MissingSource,
    },
    MoveDirectory {
        from: String,
        to: String,
    },
    MakeDir {
        dir: String,
    },
    RemoveEmpty {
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dirs: Vec<String>,
}

#[derive(Debug)]
pub(crate) enum OpError {
    Failed(WriteError),
    Crashed,
}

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
        let root = op.root.as_deref().expect("journaled");
        op.validate(root).map_err(OpError::Failed)?;
        let record = op.record_path().expect("a journaled operation has a record");
        step(&mut point)?;
        write_record(&record, &op.record(Phase::Prepare).expect("journaled"), c).map_err(OpError::Failed)?;
        let mut staged: Vec<PathBuf> = Vec::new();
        let mut created: Vec<PathBuf> = Vec::new();
        for s in &op.steps {
            let OpStep::Write { path, folder, content, .. } = s else { continue };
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
        step(&mut point)?;
        write_record(&record, &op.record(Phase::Commit).expect("journaled"), c).map_err(OpError::Failed)?;
        op.committed = true;
    }
    for i in 0..op.steps.len() {
        step(&mut point)?;
        let s = &op.steps[i];
        let r: Result<(), WriteError> = match s {
            OpStep::Write { path, folder, content, new } => {
                if journaled {
                    let staged = op.staged(path);
                    match fs::symlink_metadata(&staged) {
                        // On a retry this step may already have committed.
                        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(e) => Err(e.into()),
                        Ok(m) if !m.is_file() || fsx::is_redirection(&staged) => Err(WriteError::Redirected),
                        Ok(_) => fs::read(&staged)
                            .and_then(|bytes| publish(&staged, path, *new, c).map(|()| bytes))
                            .map(|bytes| written.push((path.clone(), Some(bytes))))
                            .map_err(WriteError::from),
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
        r.map_err(|e| {
            OpError::Failed(match (e, s.path()) {
                (WriteError::Io { kind, message }, Some(path)) => {
                    let target = match s {
                        OpStep::Move { from, .. } | OpStep::MoveDirectory { from, .. } => {
                            format!("{} -> {}", from.display(), path.display())
                        }
                        _ => path.display().to_string(),
                    };
                    WriteError::Io {
                        kind,
                        message: format!("{} ({}/{}): {target}: {message}", op.name, i + 1, op.steps.len()),
                    }
                }
                (e, _) => e,
            })
        })?;
    }
    if let Some(record) = op.record_path() {
        step(&mut point)?;
        fsx::remove_durable(&record).map_err(|e| OpError::Failed(e.into()))?;
    }
    Ok(())
}

fn publish(staged: &Path, target: &Path, new: bool, c: &dyn Committer) -> io::Result<()> {
    if new { fsx::move_file(staged, target, c) } else { fsx::commit_staged(staged, target) }
}

fn ensure_folder(path: &Path, folder: Folder) -> Result<Option<PathBuf>, WriteError> {
    let dir = fsx::parent_dir(path);
    if folder.redirected(dir) {
        return Err(WriteError::Redirected);
    }
    if dir.is_dir() {
        return Ok(None);
    }
    folder.create(dir)?;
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

/// Finishes or rolls back the operations a crash interrupted. Runs
/// on open, before the items are read. Records are handled oldest first.
pub fn recover(root: &Path) -> Vec<Recovered> {
    recover_checked(root).unwrap_or_default()
}

pub(crate) fn recover_checked(root: &Path) -> io::Result<Vec<Recovered>> {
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
        let record: Option<Record> = serde_json::from_slice(&fs::read(&path)?).ok();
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
                finish(root, &record)?;
                RecoveryOutcome::Completed
            }
        };
        tracing::info!(op = %record.op, ?outcome, "an interrupted operation was recovered");
        fsx::remove_durable(&path)?;
        out.push(Recovered { op: record.op, outcome });
    }
    Ok(out)
}

fn roll_back(root: &Path, r: &Record) {
    let mut created = Vec::new();
    for s in &r.steps {
        let RecordStep::Write { file, creates, .. } = s else { continue };
        let Some(target) = resolve(root, file).filter(|p| !through_link(root, p)) else { continue };
        let _ = fsx::remove_durable(&staged_path(&target, &r.id));
        created.extend(creates.as_deref().and_then(|d| resolve(root, d)));
    }
    created.extend(r.dirs.iter().rev().filter_map(|dir| resolve(root, dir)));
    for dir in created {
        if !fsx::redirected_in(root, &dir) {
            let _ = fs::remove_dir(dir);
        }
    }
}

fn finish(root: &Path, r: &Record) -> io::Result<()> {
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
            RecordStep::Write { file, new, .. } => {
                let Some(target) = checked(file)? else { continue };
                let staged = staged_path(&target, &r.id);
                if fsx::is_redirection(&staged) {
                    return Err(in_step(io::Error::other("a staged project file is a link")));
                }
                if staged.try_exists().map_err(in_step)? {
                    publish(&staged, &target, *new, &fsx::Real).map_err(in_step)?;
                }
            }
            RecordStep::Remove { file } => {
                if let Some(p) = checked(file)? {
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
                    missing.apply(&from, &to, &fsx::Real).map_err(in_step)?;
                }
            }
            RecordStep::MoveDirectory { from, to } => {
                if let (Some(from), Some(to)) = (checked(from)?, checked(to)?) {
                    fsx::move_directory(&from, &to, &fsx::Real).map_err(in_step)?;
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
    Ok(())
}

/// Whether `path` is reached through a link inside `root`. Recovery never
/// writes or removes through one: a record may have come
/// with someone else's project.
fn through_link(root: &Path, path: &Path) -> bool {
    path.ancestors().skip(1).take_while(|d| *d != root).any(fsx::is_redirection)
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

    #[test]
    fn a_crash_at_any_step_recovers_to_before_or_after() {
        let total = 1 + 3 + 1 + 4 + 1;
        for k in 0..=total {
            let d = setup();
            let mut op = split_op(d.path());
            let r = run(&mut op, &CrashAt::new(k), &mut Vec::new());
            if k == total {
                assert!(r.is_ok());
            } else {
                assert!(matches!(r, Err(OpError::Crashed)), "{k}");
            }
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

    #[test]
    fn failures_before_and_after_the_commit_point() {
        let d = setup();
        let mut op = split_op(d.path());
        assert!(matches!(run(&mut op, &fsx::FailAt(fsx::Step::Rename), &mut Vec::new()), Err(OpError::Failed(_))));
        let (a, b, _, left) = state(d.path());
        assert_eq!((a.as_deref(), b), (Some("head\ntail\n"), None));
        assert!(left.is_empty(), "{left:?}");
        assert!(!d.path().join("items/B").exists());
        run(&mut op, &fsx::Real, &mut Vec::new()).unwrap();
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
        assert!(matches!(run(&mut op, &CrashAt::new(3), &mut vec![]), Err(OpError::Crashed)));
        assert!(op.committed());
        fs::write(&target, "outside").unwrap();
        let Err(OpError::Failed(WriteError::Io { kind, message })) = run(&mut op, &fsx::Real, &mut vec![]) else {
            panic!("a collision must stop the running operation");
        };
        assert_eq!(kind, io::ErrorKind::AlreadyExists);
        assert!(message.contains("new_scene (1/1)") && message.contains("Scene.txt"), "{message}");
        let err = recover_checked(d.path()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(err.to_string().contains("write Scene.txt"), "{err}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "outside");
        assert!(op.record_path().unwrap().is_file());
        let other = d.path().join("Other.txt");
        fs::rename(&target, &other).unwrap();
        assert_eq!(recover_checked(d.path()).unwrap()[0].outcome, RecoveryOutcome::Completed);
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
        assert_eq!(fs::read_to_string(&other).unwrap(), "outside");
    }

    #[test]
    fn a_missing_source_does_not_publish_a_phantom_move() {
        let d = setup();
        let mut op = Operation::journaled(d.path(), "move_scene");
        op.move_file(d.path().join("Missing.txt"), d.path().join("Scene.txt"), MissingSource::Required);
        op.write(d.path().join("project.toml"), Folder::Existing, bytes("new index"));
        assert!(matches!(run(&mut op, &fsx::Real, &mut vec![]), Err(OpError::Failed(_))));
        assert!(!op.committed() && !op.record_path().unwrap().exists());
        assert!(!d.path().join("project.toml").exists());
    }

    #[cfg(unix)]
    #[test]
    fn publishing_and_moving_without_exclusive_rename_preserves_collisions_and_replays_links() {
        let d = setup();
        let root = d.path();
        let folder = root.join("items/A");
        let moved = root.join("October");
        let file = root.join("Page.txt");
        let mut op = Operation::journaled(root, "new_and_rename");
        op.create_file(file.clone(), bytes("new"));
        op.move_directory(folder.clone(), moved.clone(), vec![]);
        run(&mut op, &fsx::NoExclusiveRename, &mut vec![]).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read(moved.join("text.txt")).unwrap(), b"head\ntail\n");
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
        assert!(matches!(run(&mut op, &CrashAt::new(2), &mut vec![]), Err(OpError::Crashed)));
        fs::hard_link(&file, &other).unwrap();
        recover_checked(root).unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"new");
        assert!(!file.exists());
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
            r#"{"id":"x","op":"evil","items":[],"phase":"commit","steps":[{"step":"remove","file":"../outside.txt"}]}"#,
        )
        .unwrap();
        fs::write(journal.join("02.json"), "{not json").unwrap();
        let r = recover(&d.path().join("p"));
        assert_eq!(r.iter().map(|r| r.outcome).collect::<Vec<_>>(), [RecoveryOutcome::Completed, RecoveryOutcome::Unreadable]);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
        assert!(journal.join("02.unreadable").exists());
    }

    #[cfg(unix)]
    #[test]
    fn records_are_not_finished_through_a_link() {
        let d = setup();
        let (root, outside) = (d.path().join("p"), d.path().join("outside"));
        fs::create_dir_all(root.join("items/A")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("kept.txt"), "keep").unwrap();
        fs::write(staged_path(&outside.join("new.txt"), "x"), "planted").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("items/A/assets")).unwrap();
        let journal = journal_dir(&root);
        fs::create_dir_all(&journal).unwrap();
        let remove = r#"{"step":"remove","file":"items/A/assets/kept.txt"}"#;
        let write = r#"{"step":"write","file":"items/A/assets/new.txt"}"#;
        let record = format!(r#"{{"id":"x","op":"evil","items":[],"phase":"commit","steps":[{remove},{write}]}}"#);
        fs::write(journal.join("01.json"), record).unwrap();
        recover(&root);
        assert_eq!(fs::read_to_string(outside.join("kept.txt")).unwrap(), "keep");
        assert!(!outside.join("new.txt").exists());
    }

    #[test]
    fn ordered_operations_write_in_order() {
        let d = TempDir::new().unwrap();
        let mut op = Operation::ordered("snapshot");
        op.write(d.path().join("s/1.txt"), Folder::Create, bytes("body"));
        op.write(d.path().join("s/1.toml"), Folder::Create, bytes("kind = \"manual\""));
        assert!(matches!(run(&mut op, &CrashAt::new(1), &mut Vec::new()), Err(OpError::Crashed)));
        assert!(d.path().join("s/1.txt").exists() && !d.path().join("s/1.toml").exists());
        run(&mut op, &fsx::Real, &mut Vec::new()).unwrap();
        assert!(d.path().join("s/1.toml").exists());
        assert!(!journal_dir(d.path()).exists());
    }
}
