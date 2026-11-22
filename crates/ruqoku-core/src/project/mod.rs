//! The project store and its storage format, version 1 (§19, §20.6).
//!
//! [`Project`] holds the items and the manifest of an open project. Items
//! change only through tree commands, which write what they change and can be
//! undone ([`commands`]). Every file of an open project is written through
//! its [`SaveQueue`] on a background thread (AR-21, AR-23), and bodies are
//! read through a [`BodyFile`], which any thread can read (AR-22).

mod commands;
mod item;
mod manifest;
mod rescan;
mod snapshots;
#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub use commands::{
    DropAt, MergeInput, MetaChange, Nudge, Outcome, Place, Replacement, StoreError, Text, ValueKind,
    title_from_selection,
};
pub use item::{IndentAssist, Item, ItemId, ItemKind, TrashInfo, display_title};
pub use manifest::{Keyword, Label, Manifest, ManifestError, Status, VALUE_COLORS};
pub use rescan::{Reload, Rescan, Scan, Scanner};
pub use snapshots::{Reason, SnapshotId, SnapshotInfo, SnapshotKind, Snapshots};

use crate::count;
use crate::doc::Document;
use crate::fsx;
use crate::history::Sequence;
use crate::i18n::Lang;
use crate::journal::{self, Operation, RecoveryOutcome};
use crate::lock::{self, LockError, ProjectLock};
use crate::notation;
use crate::order;
use crate::save_queue::{Content, Fingerprints, Folder, SaveQueue};
use crate::timestamp::Timestamp;
use crate::workspace::WorkspaceState;

pub const FORMAT: i64 = 1;
pub const MANIFEST: &str = "project.ruqoku";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Writing mode (§5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WritingMode {
    #[default]
    Vertical,
    Horizontal,
}

impl WritingMode {
    pub fn toggled(self) -> Self {
        match self {
            WritingMode::Vertical => WritingMode::Horizontal,
            WritingMode::Horizontal => WritingMode::Vertical,
        }
    }
}

/// Why a project could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("not a Ruqoku project")]
    NotAProject,
    /// The manifest is damaged or from a newer version (PF-9).
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error(transparent)]
    Locked(#[from] LockError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Why a project could not be created.
#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    /// The title's folder already holds something (SH-15).
    #[error("the folder exists and is not empty")]
    NotEmpty,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Why a body could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The item's folder or file is a redirection, which is never followed
    /// (PF-17, SP-6).
    #[error("the item's folder or file is a link, which is not followed")]
    Redirected,
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl ReadError {
    /// What to tell the writer, in `lang`.
    pub fn message(&self, lang: Lang) -> String {
        match self {
            ReadError::Redirected => lang.t("io.redirected"),
            ReadError::Io(e) => e.to_string(),
        }
    }
}

/// One repair made while loading (PF-15). Holds folder names, never titles
/// or text (SP-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    /// The item's folder name: its ID, unless the name cannot be one.
    pub item: String,
    pub kind: RepairKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepairKind {
    UnreadableMetadata,
    Redirection,
    /// A folder whose name cannot be an item ID (SP-6) was skipped.
    InvalidName,
    ParentMissing,
    ParentCannotHold,
    Cycle,
    RootRecreated,
    RootParent,
    IdMismatch,
    InvalidUtf8,
    /// An operation a crash interrupted was finished (AS-16). `item` names
    /// the operation.
    OperationCompleted,
    /// An operation a crash interrupted was rolled back (AS-16).
    OperationRolledBack,
    /// A record of an interrupted operation could not be read and was set aside.
    OperationUnreadable,
}

impl RepairKind {
    pub fn key(&self) -> &'static str {
        match self {
            Self::UnreadableMetadata => "repair.unreadable",
            Self::Redirection => "repair.redirection",
            Self::InvalidName => "repair.invalid_name",
            Self::ParentMissing => "repair.parent_missing",
            Self::ParentCannotHold => "repair.parent_cannot_hold",
            Self::Cycle => "repair.cycle",
            Self::RootRecreated => "repair.root_recreated",
            Self::RootParent => "repair.root_parent",
            Self::IdMismatch => "repair.id_mismatch",
            Self::InvalidUtf8 => "repair.invalid_utf8",
            Self::OperationCompleted => "repair.operation_completed",
            Self::OperationRolledBack => "repair.operation_rolled_back",
            Self::OperationUnreadable => "repair.operation_unreadable",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Blank,
    WebNovel,
}

/// A document body as read from disk.
#[derive(Clone, Debug)]
pub struct Body {
    pub doc: Document,
    /// The file is not valid UTF-8: invalid bytes read as U+FFFD, and the
    /// document opens read-only (PF-14).
    pub invalid_utf8: bool,
}

/// A body from a file's bytes: invalid UTF-8 reads as U+FFFD (PF-14).
fn body_from(bytes: &[u8]) -> Body {
    match std::str::from_utf8(bytes) {
        Ok(s) => Body { doc: notation::read_document(s), invalid_utf8: false },
        Err(_) => Body { doc: notation::read_document(&String::from_utf8_lossy(bytes)), invalid_utf8: true },
    }
}

/// The text files of an item (§19.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextKind {
    /// `text.txt`, in canonical notation.
    Body,
    /// `synopsis.txt`, plain text.
    Synopsis,
    /// `notes.txt`, plain text.
    Notes,
}

impl TextKind {
    pub const ALL: [TextKind; 3] = [TextKind::Body, TextKind::Synopsis, TextKind::Notes];

    pub fn file_name(self) -> &'static str {
        match self {
            TextKind::Body => "text.txt",
            TextKind::Synopsis => "synopsis.txt",
            TextKind::Notes => "notes.txt",
        }
    }

    /// The text a file of an item holds, by the file's name.
    pub fn from_file_name(name: &str) -> Option<TextKind> {
        TextKind::ALL.into_iter().find(|k| k.file_name() == name)
    }
}

/// An item's body file. The project resolves it; any thread can read it
/// (AR-21, AR-22).
#[derive(Clone)]
pub struct BodyFile {
    dir: PathBuf,
    path: PathBuf,
    queue: Weak<SaveQueue>,
    seen: Fingerprints,
}

impl std::fmt::Debug for BodyFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BodyFile").field("path", &self.path).finish()
    }
}

impl BodyFile {
    /// Reads the body. A missing file is an empty body (PF-2); a redirected
    /// file or folder is refused (PF-17, SP-6). What was read is noted for
    /// the check before the next write (AS-19).
    pub fn read(&self) -> Result<Body, ReadError> {
        let bytes = match read_noted(&self.dir, &self.path, &self.queue, &self.seen)? {
            Read::Pending(Content::Text { doc, .. }) => return Ok(Body { doc, invalid_utf8: false }),
            Read::Pending(c) => c.recoverable(),
            Read::File(b) => b,
        };
        Ok(body_from(bytes.as_deref().unwrap_or_default()))
    }

    /// Whether the file still holds what Ruqoku last read or wrote (AS-18).
    pub fn changed_on_disk(&self) -> bool {
        self.seen.check(&self.path) == crate::save_queue::OnDisk::Changed
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// An item's synopsis or notes (§19.2): plain text, any thread can read it.
#[derive(Clone)]
pub struct PlainFile {
    dir: PathBuf,
    path: PathBuf,
    queue: Weak<SaveQueue>,
    seen: Fingerprints,
}

impl PlainFile {
    /// Reads the text; a missing file is empty (PF-2). Line endings become
    /// line feeds.
    pub fn read(&self) -> Result<String, ReadError> {
        let bytes = match read_noted(&self.dir, &self.path, &self.queue, &self.seen)? {
            Read::Pending(c) => c.recoverable(),
            Read::File(b) => b,
        };
        Ok(bytes.map(|b| notation::normalize_line_endings(&String::from_utf8_lossy(&b))).unwrap_or_default())
    }
}

enum Read {
    /// A write waiting or under way: the file is about to hold this.
    Pending(Content),
    /// The file's bytes; None when there is no file.
    File(Option<Vec<u8>>),
}

/// Reads a file of an item: what the save queue is about to write there, or
/// else the file, noting what was read (AS-19).
fn read_noted(dir: &Path, path: &Path, queue: &Weak<SaveQueue>, seen: &Fingerprints) -> Result<Read, ReadError> {
    if fsx::is_redirection(dir) || fsx::is_redirection(path) {
        return Err(ReadError::Redirected);
    }
    if let Some(c) = queue.upgrade().and_then(|q| q.pending(path)) {
        return Ok(Read::Pending(c));
    }
    match fsx::read_with_meta(path) {
        Ok((bytes, meta)) => {
            seen.note_read(path, Some((&bytes, &meta)));
            Ok(Read::File(Some(bytes)))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            seen.note_read(path, None);
            Ok(Read::File(None))
        }
        Err(e) => Err(e.into()),
    }
}

/// An open project.
pub struct Project {
    root: PathBuf,
    manifest: Manifest,
    items: HashMap<ItemId, Item>,
    children: HashMap<ItemId, Vec<ItemId>>,
    repairs: Vec<Repair>,
    recovered: Option<ItemId>,
    history: commands::History,
    /// The open transaction: each touched item's state before its first change.
    tx: Option<commands::Touched>,
    /// Bumped by every transaction that changed items, and by renaming a
    /// keyword, whose name an item is found by.
    revision: u64,
    /// Undo step numbers for every document of the project (ED-53).
    sequence: Sequence,
    /// Automatic snapshots kept per document (SN-4).
    snapshot_limit: usize,
    snapshot_ids: std::sync::Mutex<ulid::Generator>,
    /// Declared before the lock: dropping the project flushes its writes
    /// before the lock is released.
    queue: Arc<SaveQueue>,
    _lock: Option<ProjectLock>,
}

impl std::fmt::Debug for Project {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Project").field("root", &self.root).field("items", &self.items.len()).finish()
    }
}

impl Project {
    /// Creates a project folder `<parent>/<title>/` (SH-15, SH-16), naming
    /// what it holds in `lang` (IN-7).
    pub fn create(
        parent: &Path,
        title: &str,
        template: Template,
        mode: WritingMode,
        lang: Lang,
    ) -> Result<PathBuf, CreateError> {
        let dir = parent.join(crate::util::sanitize_folder_name(title));
        if dir.exists() && fs::read_dir(&dir)?.next().is_some() {
            return Err(CreateError::NotEmpty);
        }
        fsx::create_dir_durable(&dir.join("items"))?;
        let mut items: Vec<Item> = Vec::new();
        let keys = order::spread(8);
        let mut root_item = |key: &str, k: usize| {
            let it = Item::new(ItemKind::Root, &lang.t(key), None, keys[k].clone());
            let id = it.id.clone();
            items.push(it);
            id
        };
        let manuscript = root_item("root.manuscript", 0);
        let research = root_item("root.research", 1);
        if template == Template::WebNovel {
            for (i, key) in ["template.characters", "template.world", "template.plot"].iter().enumerate() {
                root_item(key, 2 + i);
            }
        }
        let trash = root_item("root.trash", 7);
        if template == Template::WebNovel {
            let first = order::spread(1).remove(0);
            let ch = Item::new(ItemKind::Folder, &lang.t("template.chapter1"), Some(manuscript.clone()), first.clone());
            let ep = Item::new(ItemKind::Text, &lang.t("template.episode1"), Some(ch.id.clone()), first);
            items.push(ch);
            items.push(ep);
        }
        let manifest = Manifest::new(title, mode, [manuscript, research, trash], lang);
        fsx::write_atomic(&dir.join(MANIFEST), manifest.to_toml().as_bytes())?;
        fsx::write_atomic(&dir.join(".gitignore"), b".ruqoku/\n")?;
        for it in &items {
            let d = dir.join("items").join(&it.id);
            fsx::create_dir_durable(&d)?;
            fsx::write_atomic(&d.join("item.toml"), it.to_toml().as_bytes())?;
        }
        Ok(dir)
    }

    /// Resolves a folder or manifest path to the project folder (SH-17, PF-1).
    pub fn resolve(path: &Path) -> Option<PathBuf> {
        let dir = if path.file_name().is_some_and(|n| n == MANIFEST) {
            path.parent()?.to_path_buf()
        } else {
            path.to_path_buf()
        };
        dir.join(MANIFEST).is_file().then_some(dir)
    }

    /// Opens a project, acquiring the single-writer lock (AS-14). What
    /// loading repairs is named in `lang` (IN-7).
    pub fn open(path: &Path, force_lock: bool, lang: Lang) -> Result<Project, OpenError> {
        let root = Self::resolve(path).ok_or(OpenError::NotAProject)?;
        // The manifest is checked before the lock is taken: a newer format is refused untouched.
        Manifest::from_toml(&fs::read_to_string(root.join(MANIFEST))?, lang)?;
        let lock = lock::acquire(&root.join(".ruqoku").join("lock"), force_lock)?;
        let mut p = Self::load(root, SaveQueue::new(), lang)?;
        p._lock = Some(lock);
        Ok(p)
    }

    /// Opens without locking (tests, read-only inspection).
    pub fn open_unlocked(path: &Path, lang: Lang) -> Result<Project, OpenError> {
        Self::open_unlocked_with(path, SaveQueue::new(), lang)
    }

    /// Opens without locking, writing through `queue` (failure injection).
    fn open_unlocked_with(path: &Path, queue: SaveQueue, lang: Lang) -> Result<Project, OpenError> {
        let root = Self::resolve(path).ok_or(OpenError::NotAProject)?;
        Manifest::from_toml(&fs::read_to_string(root.join(MANIFEST))?, lang)?;
        Self::load(root, queue, lang)
    }

    fn load(root: PathBuf, queue: SaveQueue, lang: Lang) -> Result<Project, OpenError> {
        let mut items: HashMap<ItemId, Item> = HashMap::new();
        let mut repairs = Vec::new();
        // AS-16: operations a crash interrupted are finished or rolled back first.
        for r in journal::recover(&root) {
            let kind = match r.outcome {
                RecoveryOutcome::Completed => RepairKind::OperationCompleted,
                RecoveryOutcome::RolledBack => RepairKind::OperationRolledBack,
                RecoveryOutcome::Unreadable => RepairKind::OperationUnreadable,
            };
            repairs.push(Repair { item: r.op, kind });
        }
        let seen = queue.fingerprints().clone();
        let mpath = root.join(MANIFEST);
        let (mbytes, mmeta) = fsx::read_with_meta(&mpath)?;
        let manifest = Manifest::from_toml(&String::from_utf8_lossy(&mbytes), lang)?;
        seen.note_read(&mpath, Some((&mbytes, &mmeta)));
        let mut unreadable: Vec<ItemId> = Vec::new();
        let items_dir = root.join("items");
        fsx::remove_stale_temps(&root);
        if let Ok(rd) = fs::read_dir(&items_dir) {
            for e in rd.flatten() {
                let path = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                // PF-17: redirections are not followed.
                if fsx::is_redirection(&path) {
                    repairs.push(Repair { item: name.clone(), kind: RepairKind::Redirection });
                    continue;
                }
                if !path.is_dir() {
                    continue;
                }
                // SP-6: a name that cannot be an ID is never written to.
                let Some(id) = ItemId::parse(&name) else {
                    repairs.push(Repair { item: name, kind: RepairKind::InvalidName });
                    continue;
                };
                fsx::remove_stale_temps(&path);
                let meta = path.join("item.toml");
                let parsed = if fsx::is_redirection(&meta) {
                    Err("redirection".to_string())
                } else {
                    fsx::read_with_meta(&meta).map_err(|e| e.to_string()).and_then(|(bytes, m)| {
                        seen.note_read(&meta, Some((&bytes, &m)));
                        rescan::from_disk(&id, &String::from_utf8_lossy(&bytes)).map_err(|()| "unreadable".to_string())
                    })
                };
                match parsed {
                    Ok((it, mismatch)) => {
                        if mismatch {
                            repairs.push(Repair { item: name, kind: RepairKind::IdMismatch });
                        }
                        items.insert(id, it);
                    }
                    Err(_) => {
                        if TextKind::ALL.iter().any(|k| path.join(k.file_name()).is_file()) {
                            unreadable.push(id);
                        }
                        repairs.push(Repair { item: name, kind: RepairKind::UnreadableMetadata });
                    }
                }
            }
        }
        let mut p = Project {
            root,
            manifest,
            items,
            children: HashMap::new(),
            repairs,
            recovered: None,
            history: commands::History::default(),
            tx: None,
            revision: 0,
            sequence: Sequence::new(),
            snapshot_limit: 20,
            snapshot_ids: std::sync::Mutex::new(ulid::Generator::new()),
            queue: Arc::new(queue),
            _lock: None,
        };
        p.repair_structure(unreadable, lang);
        p.rebuild_children();
        Ok(p)
    }

    /// PF-12, PF-13, PF-16: recreate missing roots, move orphans, cycles and
    /// misplaced items to Recovered — in memory only (AS-20).
    fn repair_structure(&mut self, unreadable: Vec<ItemId>, lang: Lang) {
        for (id, key) in [
            (self.manifest.manuscript.clone(), "root.manuscript"),
            (self.manifest.research.clone(), "root.research"),
            (self.manifest.trash.clone(), "root.trash"),
        ] {
            let ok = self.items.get(&id).is_some_and(|i| i.kind == ItemKind::Root);
            if !ok {
                // A file arriving later is someone else's, not overwritten by
                // "Save repairs" (AS-19, AS-20).
                self.queue.fingerprints().note_absent_unless_seen(&self.item_dir(&id).join("item.toml"));
                let mut it = Item::new(ItemKind::Root, &lang.t(key), None, "V".into());
                it.id = id.clone();
                self.items.insert(id.clone(), it);
                self.repaired(Repair { item: id.to_string(), kind: RepairKind::RootRecreated });
            }
        }
        // Roots have no parent. Clear any first, so that no chain repaired below
        // (into Recovered, under Research) can lead back into a root.
        let mut parented: Vec<ItemId> = self
            .items
            .values()
            .filter(|i| i.kind == ItemKind::Root && i.parent.is_some())
            .map(|i| i.id.clone())
            .collect();
        parented.sort();
        for id in parented {
            let it = self.items.get_mut(&id).unwrap();
            it.parent = None;
            it.memory_only = true;
            self.repaired(Repair { item: id.to_string(), kind: RepairKind::RootParent });
        }
        for id in unreadable {
            let r = self.recovered_folder(lang);
            let mut it = Item::new(ItemKind::Text, id.as_str(), Some(r), "V".into());
            it.id = id.clone();
            self.items.insert(id, it);
        }
        // Non-roots need an existing parent that can hold them.
        let ids: Vec<ItemId> = self.items.keys().cloned().collect();
        let mut to_recover: Vec<(ItemId, RepairKind)> = Vec::new();
        for id in &ids {
            let it = &self.items[id];
            if it.kind == ItemKind::Root {
                continue;
            }
            match it.parent.as_ref().and_then(|p| self.items.get(p)) {
                None => to_recover.push((id.clone(), RepairKind::ParentMissing)),
                Some(parent) => {
                    let under_manuscript = self.is_within(&parent.id, &self.manifest.manuscript);
                    if !parent.kind.can_have_children() || (under_manuscript && !it.kind.has_text()) {
                        to_recover.push((id.clone(), RepairKind::ParentCannotHold));
                    }
                }
            }
        }
        // Cycles: walk parent chains; break at the newest item.
        for id in &ids {
            let mut seen: Vec<ItemId> = Vec::new();
            let mut cur = Some(id.clone());
            while let Some(c) = cur {
                if seen.contains(&c) {
                    let start = seen.iter().position(|x| *x == c).unwrap();
                    let cycle = &seen[start..];
                    let newest = cycle.iter().max().unwrap().clone();
                    if !to_recover.iter().any(|(x, _)| *x == newest) {
                        to_recover.push((newest, RepairKind::Cycle));
                    }
                    break;
                }
                seen.push(c.clone());
                cur = self.items.get(&c).and_then(|i| i.parent.clone());
                if to_recover.iter().any(|(x, _)| Some(x) == cur.as_ref()) {
                    break;
                }
            }
        }
        for (id, kind) in to_recover {
            let r = self.recovered_folder(lang);
            if let Some(it) = self.items.get_mut(&id) {
                it.parent = Some(r);
                it.memory_only = true;
            }
            self.repaired(Repair { item: id.to_string(), kind });
        }
    }

    /// Whether `id` is `ancestor` or inside it.
    fn is_within(&self, id: &ItemId, ancestor: &ItemId) -> bool {
        let mut cur = Some(id);
        let mut guard = 0;
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            guard += 1;
            if guard > self.items.len() + 1 {
                return false;
            }
            cur = self.items.get(c).and_then(|i| i.parent.as_ref());
        }
        false
    }

    /// The memory-only "Recovered" folder under Research (AS-13, PF-12).
    fn recovered_folder(&mut self, lang: Lang) -> ItemId {
        // Unless it was removed from outside since (AS-13).
        if let Some(r) = self.recovered.as_ref().filter(|r| self.items.contains_key(*r)) {
            return r.clone();
        }
        let it = Item::new(ItemKind::Folder, &lang.t("root.recovered"), Some(self.manifest.research.clone()), "zz".into());
        let id = it.id.clone();
        self.items.insert(id.clone(), it);
        self.recovered = Some(id.clone());
        id
    }

    fn rebuild_children(&mut self) {
        let mut ch: HashMap<ItemId, Vec<ItemId>> = HashMap::new();
        for it in self.items.values() {
            if let Some(p) = &it.parent {
                ch.entry(p.clone()).or_default().push(it.id.clone());
            }
        }
        for v in ch.values_mut() {
            v.sort_by(|a, b| {
                let (ia, ib) = (&self.items[a], &self.items[b]);
                ia.order.as_bytes().cmp(ib.order.as_bytes()).then(a.cmp(b))
            });
        }
        self.children = ch;
    }

    // ------------------------------------------------------------ queries

    /// The project folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// What loading and reading repaired, for the load report (PF-15).
    pub fn repairs(&self) -> &[Repair] {
        &self.repairs
    }

    /// A number that changes whenever items change: a command, an undo or a
    /// redo that created, moved or edited any item. Views compare it to tell
    /// whether what they show of the tree is still current.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn item(&self, id: &ItemId) -> Option<&Item> {
        self.items.get(id)
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.items.values()
    }

    pub fn children(&self, id: &ItemId) -> &[ItemId] {
        self.children.get(id).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// The top-level roots in display order: Manuscript, custom roots, Research, Trash.
    pub fn roots(&self) -> Vec<ItemId> {
        let m = &self.manifest;
        let mut custom: Vec<&Item> = self
            .items
            .values()
            .filter(|i| i.kind == ItemKind::Root && i.id != m.manuscript && i.id != m.research && i.id != m.trash)
            .collect();
        custom.sort_by(|a, b| a.order.cmp(&b.order).then(a.id.cmp(&b.id)));
        let mut v = vec![m.manuscript.clone()];
        v.extend(custom.into_iter().map(|i| i.id.clone()));
        v.push(m.research.clone());
        v.push(m.trash.clone());
        v
    }

    pub fn is_fixed_root(&self, id: &ItemId) -> bool {
        *id == self.manifest.manuscript || *id == self.manifest.research || *id == self.manifest.trash
    }

    /// The root an item lives under.
    pub fn root_of(&self, id: &ItemId) -> Option<ItemId> {
        let mut cur = self.items.get(id)?;
        let mut guard = 0;
        while let Some(p) = &cur.parent {
            cur = self.items.get(p)?;
            guard += 1;
            if guard > self.items.len() {
                return None;
            }
        }
        Some(cur.id.clone())
    }

    pub fn in_manuscript(&self, id: &ItemId) -> bool {
        self.root_of(id).as_ref() == Some(&self.manifest.manuscript)
    }

    pub fn in_trash(&self, id: &ItemId) -> bool {
        self.root_of(id).as_ref() == Some(&self.manifest.trash)
    }

    /// The breadcrumb path from the root to the item.
    pub fn path_titles(&self, id: &ItemId, lang: Lang) -> Vec<String> {
        let mut v = Vec::new();
        let mut cur = self.items.get(id);
        while let Some(it) = cur {
            v.push(display_title(it, lang));
            cur = it.parent.as_ref().and_then(|p| self.items.get(p));
            if v.len() > self.items.len() {
                break;
            }
        }
        v.reverse();
        v
    }

    /// Depth-first tree order of an item and its descendants (§3.4).
    pub fn subtree(&self, id: &ItemId) -> Vec<ItemId> {
        let mut out = Vec::new();
        let mut stack = vec![id.clone()];
        while let Some(c) = stack.pop() {
            out.push(c.clone());
            for ch in self.children(&c).iter().rev() {
                stack.push(ch.clone());
            }
        }
        out
    }

    /// The members of a subject that is one item or a multi-selection
    /// (§3.4): each selected item with its descendants, in tree order. An
    /// item reached through a selected ancestor is listed once, under that
    /// ancestor. Items in the trash are never members.
    pub fn members(&self, subject: &[ItemId]) -> Vec<ItemId> {
        self.members_at_depth(subject).into_iter().map(|(id, _)| id).collect()
    }

    /// [`Self::members`], each with its depth in the subject: the subject's
    /// items are its top level, at 1, and their children at 2. A root is
    /// at 0, so that its children are the top level.
    pub fn members_at_depth(&self, subject: &[ItemId]) -> Vec<(ItemId, usize)> {
        let selected: std::collections::HashSet<&ItemId> = subject.iter().collect();
        let top = |id: &ItemId| if self.items.get(id).is_some_and(|i| i.kind == ItemKind::Root) { 0 } else { 1 };
        let mut out = Vec::new();
        let mut stack: Vec<(ItemId, Option<usize>)> =
            self.roots().into_iter().rev().filter(|r| *r != self.manifest.trash).map(|r| (r, None)).collect();
        while let Some((id, depth)) = stack.pop() {
            let depth = depth.or_else(|| selected.contains(&id).then(|| top(&id)));
            if let Some(d) = depth {
                out.push((id.clone(), d));
            }
            for c in self.children(&id).iter().rev() {
                stack.push((c.clone(), depth.map(|d| d + 1)));
            }
        }
        out
    }

    /// The members of a subject that have text, which the Continuous view
    /// shows (CV-1).
    pub fn text_members(&self, subject: &[ItemId]) -> Vec<ItemId> {
        self.members(subject).into_iter().filter(|id| self.is_document(id)).collect()
    }

    /// What the tree's filter leaves visible (TR-9): the items whose title
    /// holds `query` (folded as quick open folds it), and their ancestors.
    /// An empty query leaves everything.
    pub fn filtered(&self, query: &str) -> std::collections::HashSet<ItemId> {
        let mut out = std::collections::HashSet::new();
        for it in self.items.values() {
            if !crate::fuzzy::contains(query, &it.title) || out.contains(&it.id) {
                continue;
            }
            let mut cur = Some(it);
            while let Some(i) = cur {
                if !out.insert(i.id.clone()) {
                    break;
                }
                cur = i.parent.as_ref().and_then(|p| self.items.get(p));
            }
        }
        out
    }

    pub fn item_dir(&self, id: &ItemId) -> PathBuf {
        self.root.join("items").join(id)
    }

    /// The latest modification time among the files of the item in `dir`,
    /// its [`item_dir`](Self::item_dir) (MD-10). It reads only the disk,
    /// so any thread can ask.
    pub fn latest_change(dir: &Path) -> Option<Timestamp> {
        std::iter::once("item.toml")
            .chain(TextKind::ALL.map(TextKind::file_name))
            .filter_map(|n| fs::metadata(dir.join(n)).ok()?.modified().ok())
            .max()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| Timestamp::from_unix(d.as_secs() as i64))
    }

    pub fn text_path(&self, id: &ItemId) -> PathBuf {
        self.item_dir(id).join(TextKind::Body.file_name())
    }

    /// The item and text a file of the project is, if it is a text of an item.
    pub fn text_at(&self, path: &Path) -> Option<(ItemId, TextKind)> {
        crate::recovery::text_of(&self.root, path)
    }

    pub fn workspace_path(&self) -> PathBuf {
        WorkspaceState::path_in(&self.root)
    }

    /// Whether `id` is a text-bearing item that is not a root.
    pub fn is_document(&self, id: &ItemId) -> bool {
        self.items.get(id).is_some_and(|i| i.kind.has_text())
    }

    /// Whether a pane can show an item: one with text or children, not the trash.
    pub fn opens_in_pane(&self, id: &ItemId) -> bool {
        *id != self.manifest.trash && self.items.get(id).is_some_and(|it| it.kind.can_have_children())
    }

    /// The indentation assist for a document (§5.8.2): on under Manuscript by default.
    pub fn indent_enabled(&self, id: &ItemId, default_manuscript: bool, default_elsewhere: bool) -> bool {
        match self.items.get(id).map(|i| i.indent_assist) {
            Some(IndentAssist::On) => true,
            Some(IndentAssist::Off) => false,
            _ => {
                if self.in_manuscript(id) {
                    default_manuscript
                } else {
                    default_elsewhere
                }
            }
        }
    }

    /// Documents of the manuscript in tree order with "Include in export" on (TG-4).
    pub fn manuscript_documents(&self) -> Vec<ItemId> {
        self.subtree(&self.manifest.manuscript)
            .into_iter()
            .filter(|id| self.items.get(id).is_some_and(|i| i.kind.has_text() && i.include_in_export))
            .collect()
    }

    /// The document before or after one, in tree order among the documents
    /// under the same root (§16.2 "Previous / next document"). None at
    /// either end, or for an item that is not a document.
    pub fn adjacent_document(&self, id: &ItemId, forward: bool) -> Option<ItemId> {
        let root = self.root_of(id)?;
        let docs: Vec<ItemId> = self
            .subtree(&root)
            .into_iter()
            .filter(|d| d == id || self.items.get(d).is_some_and(|i| i.kind == ItemKind::Text))
            .collect();
        let i = docs.iter().position(|d| d == id)?;
        if forward { docs.get(i + 1).cloned() } else { docs.get(i.checked_sub(1)?).cloned() }
    }

    // ------------------------------------------------------------ bodies

    /// An item's body file, to read here or on a background thread.
    pub fn body_file(&self, id: &ItemId) -> BodyFile {
        BodyFile {
            dir: self.item_dir(id),
            path: self.text_path(id),
            queue: Arc::downgrade(&self.queue),
            seen: self.queue.fingerprints().clone(),
        }
    }

    /// An item's synopsis or notes, to read on a background thread (SH-8).
    ///
    /// # Panics
    /// For [`TextKind::Body`], which is read through [`Self::body_file`].
    pub fn plain_file(&self, id: &ItemId, kind: TextKind) -> PlainFile {
        assert!(kind != TextKind::Body, "the body is read as a document");
        let dir = self.item_dir(id);
        PlainFile {
            path: dir.join(kind.file_name()),
            dir,
            queue: Arc::downgrade(&self.queue),
            seen: self.queue.fingerprints().clone(),
        }
    }

    /// An item's snapshots, to list and read on a background thread (§9).
    pub fn snapshots(&self, id: &ItemId) -> Snapshots {
        Snapshots::new(self.item_dir(id))
    }

    pub fn read_body(&self, id: &ItemId) -> Result<Body, ReadError> {
        self.body_file(id).read()
    }

    /// An item's text of `kind`, read through its [`BodyFile`] or [`PlainFile`].
    fn read_text(&self, id: &ItemId, kind: TextKind) -> Result<Text, ReadError> {
        match kind {
            TextKind::Body => self.body_file(id).read().map(|b| Text::Body(b.doc)),
            k => self.plain_file(id, k).read().map(Text::Plain),
        }
    }

    /// Notes a body that was read, here or on a background thread: one that
    /// is not valid UTF-8 ([`Body::invalid_utf8`]) is reported once (PF-14,
    /// PF-15).
    pub fn body_loaded(&mut self, id: &ItemId, invalid_utf8: bool) {
        if invalid_utf8 {
            self.repaired(Repair { item: id.to_string(), kind: RepairKind::InvalidUtf8 });
        }
    }

    // ------------------------------------------------------------ writing

    /// The queue every file of this project is written through.
    pub fn queue(&self) -> &Arc<SaveQueue> {
        &self.queue
    }

    /// Where every document of the project numbers its undo steps (ED-53).
    pub fn sequence(&self) -> &Sequence {
        &self.sequence
    }

    /// Queues an item's body text (AS-2). `blank` lists paragraphs written as
    /// blank (TA-9).
    pub fn save_text(&self, id: &ItemId, doc: Document, blank: Vec<usize>) {
        self.queue.text_changed(&self.text_path(id), Folder::Item { create: false }, doc, blank);
    }

    /// Queues an item's synopsis or notes, saved like body text (SH-8, AS-2);
    /// empty text removes the file (PF-2).
    ///
    /// # Panics
    /// For [`TextKind::Body`], which is saved through [`Self::save_text`].
    pub fn save_plain(&self, id: &ItemId, kind: TextKind, text: &str) {
        assert!(kind != TextKind::Body, "the body is saved as a document");
        self.queue.plain_changed(&self.item_dir(id).join(kind.file_name()), Folder::Item { create: false }, text);
    }

    /// How many automatic snapshots each document keeps (SN-4, a setting).
    pub fn set_snapshot_limit(&mut self, n: usize) {
        self.snapshot_limit = n.max(1);
    }

    // ------------------------------------------------------------ snapshots (§9)

    /// Takes a snapshot of `doc` as the text of `id` (SN-1, SN-3). It is
    /// written at once, the body before its description (PF-18); an
    /// automatic one prunes the oldest beyond the limit (SN-4).
    pub fn take_snapshot(
        &self,
        id: &ItemId,
        doc: &Document,
        kind: SnapshotKind,
        title: &str,
        reason: Option<Reason>,
    ) -> SnapshotInfo {
        let mut op = Operation::ordered("snapshot");
        let info = self.snapshot_steps(&mut op, id, doc, kind, title, reason);
        self.queue.run_op(op);
        info
    }

    /// Adds the steps that take a snapshot to `op`.
    pub(super) fn snapshot_steps(
        &self,
        op: &mut Operation,
        id: &ItemId,
        doc: &Document,
        kind: SnapshotKind,
        title: &str,
        reason: Option<Reason>,
    ) -> SnapshotInfo {
        let chars = count::count_document(doc).primary(self.manifest.primary_count);
        let info = SnapshotInfo::new(SnapshotId::next(&self.snapshot_ids), kind, title, reason, chars);
        let s = self.snapshots(id);
        let folder = Folder::Item { create: true };
        op.write(s.body_path(&info.id), folder, Content::Text { doc: doc.clone(), blank: Vec::new() });
        op.write(s.description_path(&info.id), folder, Content::Bytes(Arc::new(info.to_toml().into_bytes())));
        if kind == SnapshotKind::Auto {
            let (dir, keep) = (self.item_dir(id), self.snapshot_limit);
            op.tidy(Arc::new(move || snapshots::prune(&dir, keep)));
        }
        info
    }

    /// "Use recovered text" (AS-10): the text on disk is first kept as an
    /// automatic snapshot, then the recovered text replaces it and the
    /// recovery file goes. Returns the text written, for an open pane.
    pub fn use_recovered(&self, r: &crate::recovery::RecoveredText) -> Text {
        let path = self.item_dir(&r.id).join(r.kind.file_name());
        let mut op = Operation::journaled(&self.root, "use_recovered");
        op.involve(r.id.as_str());
        let text = match r.kind {
            TextKind::Body => {
                let on_disk = self.body_file(&r.id).read().map(|b| b.doc).unwrap_or_default();
                let title = self.item(&r.id).map(|i| i.title.clone()).unwrap_or_default();
                self.snapshot_steps(&mut op, &r.id, &on_disk, SnapshotKind::Auto, &title, Some(Reason::Recovery));
                let doc = notation::read_document(&r.text);
                op.write(path, Folder::Item { create: false }, Content::Text { doc: doc.clone(), blank: Vec::new() });
                Text::Body(doc)
            }
            _ => {
                let t = notation::normalize_line_endings(&r.text);
                op.write(path, Folder::Item { create: false }, Content::Bytes(Arc::new(t.clone().into_bytes())));
                Text::Plain(t)
            }
        };
        op.remove(r.file.clone());
        self.queue.run_op(op);
        text
    }

    /// Settles a write held because another program changed the file
    /// (AS-12): keep this version, or take the one on disk. The version
    /// given up is kept as an automatic snapshot when it is a body (SN-3).
    /// Returns the text the document now has, for its pane to show.
    pub fn resolve_conflict(&self, id: &ItemId, kind: TextKind, keep_mine: bool) -> Option<Text> {
        let path = self.item_dir(id).join(kind.file_name());
        let mine = self.queue.pending(&path)?;
        let theirs_bytes = fs::read(&path).unwrap_or_default();
        let theirs = String::from_utf8_lossy(&theirs_bytes).into_owned();
        let mine_doc = match &mine {
            Content::Text { doc, .. } => doc.clone(),
            c => notation::read_document(&String::from_utf8_lossy(&c.bytes())),
        };
        // The version given up is kept before anything overwrites it (AS-15).
        let mut first = Operation::ordered("conflict");
        if kind == TextKind::Body {
            let given_up = if keep_mine { notation::read_document(&theirs) } else { mine_doc.clone() };
            let title = self.item(id).map(|i| i.title.clone()).unwrap_or_default();
            self.snapshot_steps(&mut first, id, &given_up, SnapshotKind::Auto, &title, Some(Reason::Conflict));
        }
        self.queue.settle(&path, keep_mine, first);
        let now = if keep_mine {
            match kind {
                TextKind::Body => Text::Body(mine_doc),
                _ => Text::Plain(String::from_utf8_lossy(&mine.bytes()).into_owned()),
            }
        } else {
            // What is on disk now counts as read (AS-19).
            let _ = self.read_text(id, kind);
            match kind {
                TextKind::Body => Text::Body(notation::read_document(&theirs)),
                _ => Text::Plain(notation::normalize_line_endings(&theirs)),
            }
        };
        Some(now)
    }

    /// Deletes a snapshot (§9): its body first, so that a crash leaves only
    /// a description, which is ignored (PF-18).
    pub fn delete_snapshot(&self, id: &ItemId, snapshot: &SnapshotId) {
        let s = self.snapshots(id);
        let mut op = Operation::ordered("delete_snapshot");
        op.remove(s.body_path(snapshot));
        op.remove(s.description_path(snapshot));
        self.queue.run_op(op);
    }

    /// Queues the machine-local workspace state (§15 scopes).
    pub fn save_workspace_state(&self, state: &WorkspaceState) {
        self.queue.write_now(&self.workspace_path(), Folder::Create, state.to_bytes());
    }

    /// Changes project settings and queues the manifest (AS-3). The fixed
    /// roots stay as they are.
    pub fn update_manifest(&mut self, f: impl FnOnce(&mut Manifest)) {
        let m = &self.manifest;
        let roots = (m.manuscript.clone(), m.research.clone(), m.trash.clone());
        f(&mut self.manifest);
        (self.manifest.manuscript, self.manifest.research, self.manifest.trash) = roots;
        self.queue.write_now(&self.root.join(MANIFEST), Folder::Existing, self.manifest.to_toml().into_bytes());
    }

    /// Adds the steps that save an item's metadata to `op`, after those of
    /// any memory-only ancestors so that a repaired chain is saved with it
    /// (AS-20).
    fn item_steps(&mut self, op: &mut Operation, id: &ItemId) {
        op.involve(id.as_str());
        for (path, folder, bytes) in self.item_writes(id) {
            op.write(path, folder, Content::Bytes(Arc::new(bytes)));
        }
    }

    /// The writes that save an item's metadata, after those of any
    /// memory-only ancestors (AS-20). They count as saved from here on.
    fn item_writes(&mut self, id: &ItemId) -> Vec<(PathBuf, Folder, Vec<u8>)> {
        let mut chain: Vec<ItemId> = Vec::new();
        let mut cur = self.items.get(id).and_then(|i| i.parent.clone());
        while let Some(c) = cur {
            match self.items.get(&c) {
                Some(it) if it.memory_only && !chain.contains(&c) => {
                    cur = it.parent.clone();
                    chain.push(c);
                }
                _ => break,
            }
        }
        chain.reverse();
        chain.push(id.clone());
        let mut out = Vec::new();
        for c in chain {
            let path = self.item_dir(&c).join("item.toml");
            let Some(it) = self.items.get_mut(&c) else { continue };
            out.push((path, Folder::Item { create: it.memory_only }, it.to_toml().into_bytes()));
            it.memory_only = false;
        }
        out
    }
}
