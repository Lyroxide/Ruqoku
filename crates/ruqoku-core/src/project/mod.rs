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
#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use commands::{CommandKind, MetaChange, Nudge, Outcome, Place, StoreError};
pub use item::{IndentAssist, Item, ItemId, ItemKind, TrashInfo, display_title};
pub use manifest::{Keyword, Label, Manifest, ManifestError, Status};

use crate::doc::Document;
use crate::fsx;
use crate::history::Sequence;
use crate::i18n::Lang;
use crate::lock::{self, LockError, ProjectLock};
use crate::notation;
use crate::order;
use crate::save_queue::{Folder, SaveQueue};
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

/// An item's body file. The project resolves it; any thread can read it
/// (AR-21, AR-22).
#[derive(Clone, Debug)]
pub struct BodyFile {
    dir: PathBuf,
    path: PathBuf,
}

impl BodyFile {
    /// Reads the body. A missing file is an empty body (PF-2); a redirected
    /// file or folder is refused (PF-17, SP-6).
    pub fn read(&self) -> Result<Body, ReadError> {
        if fsx::is_redirection(&self.dir) || fsx::is_redirection(&self.path) {
            return Err(ReadError::Redirected);
        }
        match fs::read(&self.path) {
            Ok(bytes) => Ok(match String::from_utf8(bytes) {
                Ok(s) => Body { doc: notation::read_document(&s), invalid_utf8: false },
                Err(e) => {
                    Body { doc: notation::read_document(&String::from_utf8_lossy(e.as_bytes())), invalid_utf8: true }
                }
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Body { doc: Document::new(), invalid_utf8: false }),
            Err(e) => Err(e.into()),
        }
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
    /// Bumped by every transaction that changed items.
    revision: u64,
    /// Undo step numbers for every document of the project (ED-53).
    sequence: Sequence,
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
        let manifest = Manifest::from_toml(&fs::read_to_string(root.join(MANIFEST))?, lang)?;
        let lock = lock::acquire(&root.join(".ruqoku").join("lock"), force_lock)?;
        let mut p = Self::load(root, manifest, SaveQueue::new(), lang);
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
        let manifest = Manifest::from_toml(&fs::read_to_string(root.join(MANIFEST))?, lang)?;
        Ok(Self::load(root, manifest, queue, lang))
    }

    fn load(root: PathBuf, manifest: Manifest, queue: SaveQueue, lang: Lang) -> Project {
        let mut items: HashMap<ItemId, Item> = HashMap::new();
        let mut repairs = Vec::new();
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
                    fs::read_to_string(&meta).map_err(|e| e.to_string()).and_then(|s| Item::from_toml(id.clone(), &s))
                };
                match parsed {
                    Ok(it) => {
                        if it.toml.get("id").and_then(|v| v.as_str()).is_some_and(|written| written != name) {
                            repairs.push(Repair { item: name, kind: RepairKind::IdMismatch });
                        }
                        items.insert(id, it);
                    }
                    Err(_) => {
                        if path.join("text.txt").is_file()
                            || path.join("notes.txt").is_file()
                            || path.join("synopsis.txt").is_file()
                        {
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
            queue: Arc::new(queue),
            _lock: None,
        };
        p.repair_structure(unreadable, lang);
        p.rebuild_children();
        p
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
                let mut it = Item::new(ItemKind::Root, &lang.t(key), None, "V".into());
                it.id = id.clone();
                self.items.insert(id.clone(), it);
                self.repairs.push(Repair { item: id.to_string(), kind: RepairKind::RootRecreated });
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
            self.repairs.push(Repair { item: id.to_string(), kind: RepairKind::RootParent });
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
            self.repairs.push(Repair { item: id.to_string(), kind });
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
        if let Some(r) = &self.recovered {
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

    pub fn item_dir(&self, id: &ItemId) -> PathBuf {
        self.root.join("items").join(id)
    }

    pub fn text_path(&self, id: &ItemId) -> PathBuf {
        self.item_dir(id).join("text.txt")
    }

    pub fn workspace_path(&self) -> PathBuf {
        self.root.join(".ruqoku").join("workspace.json")
    }

    /// Whether `id` is a text-bearing item that is not a root.
    pub fn is_document(&self, id: &ItemId) -> bool {
        self.items.get(id).is_some_and(|i| i.kind.has_text())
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

    // ------------------------------------------------------------ bodies

    /// An item's body file, to read here or on a background thread.
    pub fn body_file(&self, id: &ItemId) -> BodyFile {
        BodyFile { dir: self.item_dir(id), path: self.text_path(id) }
    }

    pub fn read_body(&self, id: &ItemId) -> Result<Body, ReadError> {
        self.body_file(id).read()
    }

    /// Notes a body that was read, here or on a background thread: one that
    /// is not valid UTF-8 ([`Body::invalid_utf8`]) is reported once (PF-14,
    /// PF-15).
    pub fn body_loaded(&mut self, id: &ItemId, invalid_utf8: bool) {
        let r = Repair { item: id.to_string(), kind: RepairKind::InvalidUtf8 };
        if invalid_utf8 && !self.repairs.contains(&r) {
            self.repairs.push(r);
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

    /// Queues an item's metadata (AS-3), after any memory-only ancestors so
    /// that a repaired chain is saved with it (AS-20).
    fn queue_item(&mut self, id: &ItemId) {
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
        for a in chain.iter().rev() {
            self.queue_item_only(a);
        }
        self.queue_item_only(id);
    }

    fn queue_item_only(&mut self, id: &ItemId) {
        let path = self.item_dir(id).join("item.toml");
        let Some(it) = self.items.get_mut(id) else { return };
        self.queue.write_now(&path, Folder::Item { create: it.memory_only }, it.to_toml().into_bytes());
        it.memory_only = false;
    }
}
