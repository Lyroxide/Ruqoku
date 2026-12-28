//! The folder project store and its index, version 2.
//!
//! [`Project`] holds the items and manifest. The writer's tree commands
//! can be undone. A background [`SaveQueue`] writes documents and the
//! index; any thread can read a body through its [`BodyFile`].

pub mod backup;
mod commands;
mod custom;
mod discovery;
mod images;
mod item;
mod manifest;
pub(crate) mod naming;
pub(crate) mod originals;
mod references;
mod rescan;
pub mod sample;
mod snapshots;
mod stamp;
mod storage;
mod templates;
mod webpages;
pub use templates::{
    CaptureOptions, DocumentDefaults, DocumentTemplate, ProjectBlueprint, TargetDefault, TemplateDefault,
    TemplateLibrary,
};
#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
pub(crate) mod tests;
#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests simulate an external editor")]
mod folder_tests;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, Weak};

pub use commands::{
    CardLinkChange, DocumentTexts, DropAt, MetaChange, Nudge, Outcome, Place, Replacement, StoreError, Text, ValueKind,
    title_from_selection,
};
pub use custom::{ChoiceOption, CustomField, CustomFieldKind, CustomFieldType, CustomNumber, CustomScalar, CustomValue};
pub use images::{ImageSource, NewImage};
pub use item::{
    Alias, AssetName, CardBoard, CardLink, CardPos, ImageRef, IndentAssist, Item, ItemId, ItemKind, PageNames,
    RootRole, TrashInfo, WebPageRef, display_title,
};
pub use manifest::{
    EditorAppearance, KEYWORD_COLORS, Keyword, Label, Manifest, ManifestError, Status, VALUE_COLORS, value_colors,
};
pub(crate) use manifest::{ordered_toml, rows};
pub use references::{NewPdf, NewReference, PageTextCache, PdfSource};
pub(crate) use references::PageSource;
pub use rescan::{CommentsReload, Reload, Rescan, Scan, Scanner};
pub use snapshots::{Reason, SnapshotId, SnapshotInfo, SnapshotKind, Snapshots};
pub use stamp::{stamp_letters, stamp_of, stamps, typed_stamp};
pub use webpages::WebPageSource;
pub use crate::targets::{DocumentTarget, ProjectTargets};

use crate::collections::{
    Collection, CollectionKind, CollectionsFile, LocationRuleOp, MatchMode, RefRuleOp, Rule,
};
use crate::comments::{self, Comment};
use crate::count;
use crate::buffer::TextLock;
use crate::doc::Document;
use crate::fsx;
use crate::history::Sequence;
use crate::i18n::Lang;
use crate::import;
use crate::journal::{self, Operation, RecoveryOutcome};
use crate::lock::{self, LockError, ProjectLock};
use crate::notation;
use crate::order;
use crate::recovery::{RecoveredText, Resolution};
use crate::save_queue::{Content, Fingerprints, Folder, SaveQueue, Version};
use crate::timestamp::Timestamp;
use crate::workspace::{SavedLayouts, WorkspaceState};

pub const FORMAT: i64 = 2;
pub const MANIFEST: &str = "project.toml";
pub(crate) const DATA: &str = ".ruqoku/data";
pub const COMMENTS_FILE: &str = "comments.toml";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const CONTENT_LANG: Lang = Lang::Ja;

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

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("not a Ruqoku project")]
    NotAProject,
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error(transparent)]
    Locked(#[from] LockError),
    #[error("could not finish the interrupted operation: {0}")]
    Recovery(io::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    #[error("the folder exists and is not empty")]
    NotEmpty,
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("the item's folder or file is a link, which is not followed")]
    Redirected,
    #[error("could not parse comments.toml")]
    MalformedComments,
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl ReadError {
    /// What to tell the writer, in `lang`.
    pub fn message(&self, lang: Lang) -> String {
        match self {
            ReadError::Redirected => lang.t("io.redirected"),
            ReadError::MalformedComments => lang.t("io.malformed_comments"),
            ReadError::Io(e) => e.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    /// The item's key, the skipped file name or the interrupted operation.
    pub item: String,
    pub kind: RepairKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepairKind {
    UnreadableMetadata,
    UnreadableEntry,
    Redirection,
    /// A file or folder with an unsupported name was skipped.
    InvalidName,
    ParentMissing,
    ParentCannotHold,
    Cycle,
    RootRecreated,
    RootParent,
    InvalidUtf8,
    /// An operation a crash interrupted was finished. `item` names
    /// the operation.
    OperationCompleted,
    KeptOutside,
    /// An operation a crash interrupted was rolled back.
    OperationRolledBack,
    /// A record of an interrupted operation could not be read and was set aside.
    OperationUnreadable,
}

impl RepairKind {
    pub fn key(&self) -> &'static str {
        match self {
            Self::UnreadableMetadata => "repair.unreadable",
            Self::UnreadableEntry => "repair.unreadable_entry",
            Self::Redirection => "repair.redirection",
            Self::InvalidName => "repair.invalid_name",
            Self::ParentMissing => "repair.parent_missing",
            Self::ParentCannotHold => "repair.parent_cannot_hold",
            Self::Cycle => "repair.cycle",
            Self::RootRecreated => "repair.root_recreated",
            Self::RootParent => "repair.root_parent",
            Self::InvalidUtf8 => "repair.invalid_utf8",
            Self::OperationCompleted => "repair.operation_completed",
            Self::KeptOutside => "repair.kept_outside",
            Self::OperationRolledBack => "repair.operation_rolled_back",
            Self::OperationUnreadable => "repair.operation_unreadable",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Blank,
    WebNovel,
    Sample,
}

const WEB_NOVEL_ROOTS: [(RootRole, &str, &str); 3] = [
    (RootRole::Characters, "template.characters", "character"),
    (RootRole::World, "template.world", "location"),
    (RootRole::Plot, "template.plot", "beats"),
];

#[derive(Clone, Debug)]
pub struct Body {
    pub doc: Document,
    /// The file is not valid UTF-8. Its text is decoded as import does it,
    /// with U+FFFD for what cannot be read, and the document opens read-only
    /// until the writer has it rewritten.
    pub invalid_utf8: bool,
}

/// What a text holds once the conflict over it is settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub id: ItemId,
    pub kind: TextKind,
    pub text: Text,
    /// As for [`Body::invalid_utf8`].
    pub invalid_utf8: bool,
}

/// The text files of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextKind {
    /// The visible text file, in canonical notation.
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
}

// Only the pointer swap needs a lock. Workers never hold it across disk I/O.
type LiveFiles = Arc<RwLock<Arc<storage::Files>>>;

/// A background reader follows the item's key, not the filename it had
/// when a search, document load or export started.
#[derive(Clone)]
pub struct BodyFile {
    dir: PathBuf,
    path: PathBuf,
    current: Option<(ItemId, LiveFiles)>,
    queue: Weak<SaveQueue>,
    seen: Fingerprints,
}

/// Searching base text can read notation a line at a time. A queued save
/// already has the document, including edits not yet written to disk.
pub(crate) enum BodyData {
    Document(Document),
    Notation { text: String, invalid_utf8: bool },
}

impl BodyData {
    pub(crate) fn from_file(bytes: Vec<u8>) -> BodyData {
        Self::from_validated(String::from_utf8(bytes))
    }

    fn from_validated(text: Result<String, std::string::FromUtf8Error>) -> BodyData {
        match text {
            Ok(text) => Self::Notation { text, invalid_utf8: false },
            Err(e) => Self::Notation { text: import::decode(e.as_bytes()).0, invalid_utf8: true },
        }
    }

    pub(crate) fn parse(self) -> Body {
        match self {
            Self::Document(doc) => Body { doc, invalid_utf8: false },
            Self::Notation { text, invalid_utf8 } => Body { doc: notation::read_document(&text), invalid_utf8 },
        }
    }
}

/// What a text file holds, read as the item it belongs to reads it.
pub fn decode_text(kind: TextKind, bytes: Vec<u8>) -> String {
    match kind {
        TextKind::Body => String::from_utf8(bytes).unwrap_or_else(|e| import::decode(e.as_bytes()).0),
        TextKind::Synopsis | TextKind::Notes => import::decode(&bytes).0,
    }
}

impl std::fmt::Debug for BodyFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BodyFile").field("path", &self.path).finish()
    }
}

impl BodyFile {
    /// A folder's body is optional. A missing document is a read error.
    pub fn read(&self) -> Result<Body, ReadError> {
        self.contents().map(BodyData::parse)
    }

    /// [`Self::read`] for a text that a view or a command will go on from,
    /// with the version it is of.
    pub fn read_version(&self) -> Result<(Body, Version), ReadError> {
        self.contents_noted(Self::noted).map(|(data, version)| (data.parse(), version))
    }

    pub(crate) fn contents(&self) -> Result<BodyData, ReadError> {
        self.contents_noted(Self::noted).map(|(data, _)| data)
    }

    pub(crate) fn contents_for_search(&self) -> Result<BodyData, ReadError> {
        self.contents_noted(|f, path, epoch, read| match read {
            Read::File(Some((bytes, meta))) if f.seen.seems_unchanged(path, &meta) => {
                let text = String::from_utf8(bytes);
                if let Err(e) = &text {
                    f.seen.look_without_accepting(path, epoch, Some((e.as_bytes(), &meta, false)));
                }
                BodyData::from_validated(text)
            }
            read => f.noted(path, epoch, read).0,
        })
    }

    fn contents_noted<T>(&self, noted: impl Fn(&Self, &Path, u64, Read) -> T) -> Result<T, ReadError> {
        let epoch = self.seen.epoch();
        let Some((id, current)) = &self.current else {
            return Ok(noted(self, &self.path, epoch, read_item(&self.dir, &self.path, &self.queue)?));
        };
        loop {
            let epoch = self.seen.epoch();
            let files = current.read().unwrap_or_else(|e| e.into_inner()).clone();
            let loc = files.get(id).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            let path = loc.primary();
            let read = read_item(&self.dir, &path, &self.queue);
            let moves_blocked = current.read().unwrap_or_else(|e| e.into_inner());
            if !Arc::ptr_eq(&files, &moves_blocked) {
                continue;
            }
            let read = read?;
            if matches!(read, Read::File(None)) && !loc.directory {
                return Err(io::Error::new(io::ErrorKind::NotFound, path.display().to_string()).into());
            }
            return Ok(noted(self, &path, epoch, read));
        }
    }

    fn noted(&self, path: &Path, epoch: u64, read: Read) -> (BodyData, Version) {
        match read {
            Read::Pending(content) => {
                let version = Version::queued(path, epoch, content.clone());
                let data = match content {
                    Content::Text { doc, blank } => BodyData::Document(doc.with_blank_paragraphs(&blank)),
                    c => BodyData::from_file(c.bytes()),
                };
                (data, version)
            }
            Read::File(None) => (BodyData::from_file(Vec::new()), self.seen.look_without_accepting(path, epoch, None)),
            Read::File(Some((bytes, meta))) => {
                let text = String::from_utf8(bytes);
                let (bytes, utf8) = match &text {
                    Ok(text) => (text.as_bytes(), true),
                    Err(e) => (e.as_bytes(), false),
                };
                let version = self.seen.look_without_accepting(path, epoch, Some((bytes, &meta, utf8)));
                (BodyData::from_validated(text), version)
            }
        }
    }
}

/// An item's synopsis or notes: plain text, any thread can read it.
#[derive(Clone)]
pub struct PlainFile {
    dir: PathBuf,
    path: PathBuf,
    queue: Weak<SaveQueue>,
    seen: Fingerprints,
}

impl PlainFile {
    /// Reads the text; a missing file is empty. Line endings become
    /// line feeds, and a file that is not UTF-8 is decoded as import does it.
    /// Views keep notes and synopses they have read, so what
    /// another program wrote is not taken here: a rescan takes it and tells
    /// them all.
    pub fn read(&self) -> Result<String, ReadError> {
        self.read_version().map(|(text, _)| text)
    }

    /// [`Self::read`] for a text that a command will go on from, with the
    /// version it is of.
    pub fn read_version(&self) -> Result<(String, Version), ReadError> {
        let epoch = self.seen.epoch();
        let read = read_item(&self.dir, &self.path, &self.queue).inspect_err(|_| self.seen.invalidate(&self.path))?;
        let version = read.look(&self.path, epoch, &self.seen);
        Ok((import::decode(&read.bytes()).0, version))
    }
}

/// An item's anchored revision notes (`comments.toml`), readable on any thread.
#[derive(Clone)]
pub struct CommentsFile {
    dir: PathBuf,
    path: PathBuf,
    queue: Weak<SaveQueue>,
    seen: Fingerprints,
}

impl CommentsFile {
    /// Reads the revision notes; a missing file yields an empty list. So
    /// does a file that cannot be parsed, but the next notes saved over it
    /// are held as a conflict, as over a file changed outside Ruqoku, so the
    /// writer chooses before the file is replaced.
    pub fn read(&self) -> Result<Vec<Comment>, ReadError> {
        self.read_version().map(|(list, _)| list)
    }

    /// [`Self::read`] for notes that an editor will change and save, with the
    /// version they are of: none for a file that cannot be parsed.
    pub fn read_version(&self) -> Result<(Vec<Comment>, Option<Version>), ReadError> {
        match self.read_list() {
            Ok((list, version)) => Ok((list, Some(version))),
            Err(ReadError::MalformedComments) => Ok((Vec::new(), None)),
            Err(e) => Err(e),
        }
    }

    fn read_list(&self) -> Result<(Vec<Comment>, Version), ReadError> {
        let epoch = self.seen.epoch();
        let read = read_item(&self.dir, &self.path, &self.queue).inspect_err(|_| self.seen.invalidate(&self.path))?;
        match comments::from_bytes(&read.bytes()) {
            Ok(list) => Ok((list, read.look(&self.path, epoch, &self.seen))),
            Err(e) => {
                tracing::warn!(path = %self.path.display(), bytes = ?e.span(), "could not parse comments.toml");
                self.seen.invalidate(&self.path);
                Err(ReadError::MalformedComments)
            }
        }
    }

    /// Open buffers and pending notes can both be missing illustrations
    /// until a repaired file is taken or the writer chooses Keep mine.
    pub fn check_for_export(&self) -> Result<(), ReadError> {
        if self.is_damaged() {
            Err(ReadError::MalformedComments)
        } else {
            Ok(())
        }
    }

    /// Whether the file could not be read or parsed when last seen.
    pub fn is_damaged(&self) -> bool {
        self.seen.unconfirmed(&self.path)
    }

    pub fn read_checked(&self) -> Result<Vec<Comment>, ReadError> {
        let (list, version) = self.read_list()?;
        if version.is_queued() {
            self.check_for_export()?;
        }
        Ok(list)
    }
}

/// Both versions shown by Compare. A later click must not give up a
/// revision the writer has never seen, even if its size and date match.
pub struct ConflictVersion {
    held: Content,
    disk: Option<blake3::Hash>,
}

impl ConflictVersion {
    pub fn read(root: &Path, path: &Path, held: Content) -> Result<(Self, [Vec<u8>; 2]), ReadError> {
        let file = read_item(root, path, &Weak::new())?;
        let disk = file.disk_hash();
        let theirs = match file {
            Read::File(Some((bytes, _))) => bytes,
            Read::File(None) => Vec::new(),
            Read::Pending(_) => unreachable!("no queue"),
        };
        let mine = held.bytes();
        Ok((Self { held, disk }, [mine, theirs]))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConflictError {
    #[error("one of the compared versions changed")]
    Changed,
    #[error("the version on disk cannot be loaded")]
    CannotLoad,
    #[error("accepting the outside index would discard unsaved files")]
    WouldLoseFiles,
    #[error(transparent)]
    Read(#[from] ReadError),
}

enum Read {
    Pending(Content),
    File(Option<(Vec<u8>, fs::Metadata)>),
}

impl Read {
    fn disk_hash(&self) -> Option<blake3::Hash> {
        match self {
            Read::File(Some((bytes, _))) => Some(blake3::hash(bytes)),
            _ => None,
        }
    }

    fn bytes(&self) -> std::borrow::Cow<'_, [u8]> {
        match self {
            Read::Pending(Content::Bytes(bytes)) => bytes.as_slice().into(),
            Read::Pending(c) => c.bytes().into(),
            Read::File(Some((bytes, _))) => bytes.as_slice().into(),
            Read::File(None) => Default::default(),
        }
    }

    fn look(&self, path: &Path, epoch: u64, seen: &Fingerprints) -> Version {
        match self {
            Read::Pending(content) => Version::queued(path, epoch, content.clone()),
            Read::File(file) => {
                let utf8 = |bytes: &[u8]| std::str::from_utf8(bytes).is_ok();
                let read = file.as_ref().map(|(bytes, meta)| (bytes.as_slice(), meta, utf8(bytes)));
                seen.look_without_accepting(path, epoch, read)
            }
        }
    }

    /// Only a successful read from disk can acknowledge an external version.
    fn note(&self, path: &Path, seen: &Fingerprints) {
        if let Read::File(file) = self {
            seen.note_read(path, file.as_ref().map(|(bytes, meta)| (bytes.as_slice(), meta)));
        }
    }
}

fn read_path(queue: &Weak<SaveQueue>, path: &Path) -> PathBuf {
    if let Some(q) = queue.upgrade() {
        let source = q.source_path(path);
        if source != path && naming::occupied(&source) {
            return source;
        }
    }
    path.to_owned()
}

fn read_item(dir: &Path, path: &Path, queue: &Weak<SaveQueue>) -> Result<Read, ReadError> {
    if fsx::redirected_in(dir, path) {
        return Err(ReadError::Redirected);
    }
    if let Some(c) = queue.upgrade().and_then(|q| q.pending(path)) {
        return Ok(Read::Pending(c));
    }
    let source = read_path(queue, path);
    if source != path && fsx::redirected_in(dir, &source) {
        return Err(ReadError::Redirected);
    }
    let mut file = fsx::read_with_meta(&source);
    if source != path && matches!(&file, Err(e) if e.kind() == io::ErrorKind::NotFound) {
        let next = read_path(queue, path);
        if fsx::redirected_in(dir, &next) {
            return Err(ReadError::Redirected);
        }
        file = fsx::read_with_meta(&next);
    }
    match file {
        Ok(file) => Ok(Read::File(Some(file))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Read::File(None)),
        Err(e) => Err(e.into()),
    }
}

pub struct Project {
    lang: Lang,
    root: PathBuf,
    manifest: Manifest,
    collections: CollectionsFile,
    items: HashMap<ItemId, Item>,
    children: HashMap<ItemId, Vec<ItemId>>,
    repairs: Vec<Repair>,
    recovered: Option<ItemId>,
    history: commands::History,
    tx: Option<commands::Touched>,
    touched_items: HashSet<ItemId>,
    revision: u64,
    sequence: Sequence,
    snapshot_limit: usize,
    chosen_images: HashSet<PathBuf>,
    files: Arc<storage::Files>,
    missing: storage::Missing,
    live_files: LiveFiles,
    next_item: u64,
    queue: Arc<SaveQueue>,
    _lock: Option<ProjectLock>,
}

impl Drop for Project {
    fn drop(&mut self) {
        if self.queue.flush(std::time::Duration::from_secs(10)).is_ok() {
            self.remember_files();
        }
    }
}

impl std::fmt::Debug for Project {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Project").field("root", &self.root).field("items", &self.items.len()).finish()
    }
}

impl Project {
    /// Creates a project folder `<parent>/<title>/`. Metadata labels and
    /// collection names use `lang`, independently of the built-in tree titles.
    pub fn create(
        parent: &Path,
        title: &str,
        template: Template,
        mode: WritingMode,
        lang: Lang,
    ) -> Result<PathBuf, CreateError> {
        Self::create_with_target(parent, title, template, mode, lang, None)
    }

    pub fn create_with_target(
        parent: &Path,
        title: &str,
        template: Template,
        mode: WritingMode,
        lang: Lang,
        target: Option<DocumentTarget>,
    ) -> Result<PathBuf, CreateError> {
        let dir = parent.join(naming::stem(title, "Project"));
        if dir.exists() && fs::read_dir(&dir)?.next().is_some() {
            return Err(CreateError::NotEmpty);
        }
        if template == Template::Sample {
            sample::create(&dir, title, mode)?;
            return Ok(dir);
        }
        let mut items: Vec<Item> = Vec::new();
        let keys = order::spread(8);
        let mut root_item = |key: &str, k: usize, defaults: Option<(RootRole, &str)>| {
            let id = ItemId::parse(&format!("root-{}", key.split('.').next_back().unwrap())).unwrap();
            let mut it = Item::new(id, ItemKind::Root, &CONTENT_LANG.t(key), None, keys[k].clone());
            if let Some((role, sheet)) = defaults {
                it.root_role = Some(role);
                it.defaults.template = TemplateDefault::Set(sheet.into());
                it.recognise_names = matches!(role, RootRole::Characters | RootRole::World);
                it.portraits = role == RootRole::Characters;
            }
            let id = it.id.clone();
            items.push(it);
            id
        };
        let manuscript = root_item("root.manuscript", 0, None);
        let research = root_item("root.research", 1, None);
        if template == Template::WebNovel {
            for (i, (role, key, sheet)) in WEB_NOVEL_ROOTS.into_iter().enumerate() {
                root_item(key, 2 + i, Some((role, sheet)));
            }
        }
        let trash = root_item("root.trash", 7, None);
        if template == Template::WebNovel {
            if let Some(t) = target {
                items[0].defaults.target = TargetDefault::Set(t);
            }
            let first = order::spread(1).remove(0);
            let ch = Item::new(
                ItemId::parse("chapter-1").unwrap(),
                ItemKind::Folder,
                &CONTENT_LANG.t("template.chapter1"),
                Some(manuscript.clone()),
                first.clone(),
            );
            let mut ep = Item::new(
                ItemId::parse("episode-1").unwrap(),
                ItemKind::Text,
                &CONTENT_LANG.t("template.episode1"),
                Some(ch.id.clone()),
                first,
            );
            ep.target = target;
            items.push(ch);
            items.push(ep);
        }
        let manifest = Manifest::new(title, mode, [manuscript, research, trash], lang);
        let collections = if template != Template::Blank {
            let unfinished = Collection {
                id: "col-01".to_string(),
                name: lang.t("collection.unfinished"),
                color: None,
                kind: CollectionKind::Rules {
                    match_mode: MatchMode::All,
                    rules: vec![
                        Rule::Status(RefRuleOp::IsNot("st-04".to_string())),
                        Rule::Location { op: LocationRuleOp::Inside, container: manifest.manuscript.clone() },
                    ],
                },
            };
            CollectionsFile::new(vec![unfinished])
        } else {
            CollectionsFile::default()
        };
        storage::create(&dir, &manifest, &collections, &items, &[])?;
        Ok(dir)
    }

    /// Accept a project folder or its index.
    pub fn resolve(path: &Path) -> Option<PathBuf> {
        if path.ends_with(MANIFEST) && path.is_file() {
            return Some(fsx::parent_dir(path).to_owned());
        }
        path.join(MANIFEST).is_file().then(|| path.to_owned())
    }

    /// The folder a new project of this title gets in `parent`.
    pub fn folder_in(parent: &Path, title: &str) -> PathBuf {
        parent.join(naming::stem(title, "Project"))
    }

    fn checked_root(path: &Path, lang: Lang) -> Result<PathBuf, OpenError> {
        let root = Self::resolve(path).ok_or(OpenError::NotAProject)?;
        let file = root.join(MANIFEST);
        if fsx::is_redirection(&file) || fsx::is_redirection(&root.join(".ruqoku")) {
            return Err(ManifestError::InvalidTree(lang.t("open.metadata_link")).into());
        }
        Self::refuse_unreadable_format(&file, lang)?;
        Ok(root)
    }

    fn refuse_unreadable_format(manifest: &Path, lang: Lang) -> Result<(), OpenError> {
        Manifest::from_toml(&fsx::read_text(manifest)?, lang)?;
        Ok(())
    }

    pub fn open(path: &Path, force_lock: bool, lang: Lang) -> Result<Project, OpenError> {
        let root = Self::checked_root(path, lang)?;
        let lock = root.join(".ruqoku/lock");
        if fsx::redirected_in(&root, &lock) {
            return Err(ManifestError::InvalidTree(lang.t("open.metadata_link")).into());
        }
        let lock = lock::acquire(&lock, force_lock)?;
        fsx::clean_stale_temps(&root, false);
        fsx::clean_stale_temps(&root.join(".ruqoku"), true);
        let mut p = Self::load(root, SaveQueue::new(), lang, Some(lock))?;
        p.discover_on_open()?;
        Ok(p)
    }

    pub fn open_unlocked(path: &Path, lang: Lang) -> Result<Project, OpenError> {
        Self::open_unlocked_with(path, SaveQueue::new(), lang)
    }

    fn open_unlocked_with(path: &Path, queue: SaveQueue, lang: Lang) -> Result<Project, OpenError> {
        Self::load(Self::checked_root(path, lang)?, queue, lang, None)
    }

    fn load(root: PathBuf, queue: SaveQueue, lang: Lang, lock: Option<ProjectLock>) -> Result<Project, OpenError> {
        let recovered = journal::recover(&root).map_err(OpenError::Recovery)?;
        let file = root.join(MANIFEST);
        if fsx::is_redirection(&file) {
            return Err(ManifestError::InvalidTree(lang.t("open.metadata_link")).into());
        }
        let (bytes, meta) = fsx::read_with_meta(&file)?;
        let index = storage::parse(&root, &bytes, lang)?;
        queue.fingerprints().note_read(&file, Some((&bytes, &meta)));
        let mut repairs = Vec::new();
        for r in recovered {
            let kind = match r.outcome {
                RecoveryOutcome::Completed => RepairKind::OperationCompleted,
                RecoveryOutcome::KeptOutside => RepairKind::KeptOutside,
                RecoveryOutcome::RolledBack => RepairKind::OperationRolledBack,
                RecoveryOutcome::Unreadable => RepairKind::OperationUnreadable,
            };
            repairs.push(Repair { item: r.op, kind });
        }
        queue.guard_project(&root);
        let mut p = Project {
            lang,
            root,
            manifest: index.manifest,
            collections: index.collections,
            items: index.items,
            files: index.files,
            missing: index.missing,
            live_files: Arc::default(),
            next_item: index.next_item,
            children: HashMap::new(),
            repairs,
            recovered: None,
            history: commands::History::default(),
            tx: None,
            touched_items: HashSet::new(),
            revision: 0,
            sequence: Sequence::new(),
            snapshot_limit: 20,
            chosen_images: HashSet::new(),
            queue: Arc::new(queue),
            _lock: lock,
        };
        p.repair_structure();
        p.rebuild_children();
        p.fill_missing_paths();
        p.publish_files();
        Ok(p)
    }

    fn publish_files(&self) {
        *self.live_files.write().unwrap_or_else(|e| e.into_inner()) = self.files.clone();
    }

    fn fill_missing_paths(&mut self) {
        if self.files.len() == self.items.len() {
            return;
        }
        let planned =
            storage::layout(&self.root, &self.ordered_items(), &self.files, &commands::Touched::default(), None);
        for (id, loc) in planned {
            Arc::make_mut(&mut self.files).entry(id).or_insert(loc);
        }
    }

    fn repair_structure(&mut self) {
        let unreadable: Vec<_> = self.items().filter(|it| it.memory_only).map(|it| it.id.clone()).collect();
        for id in unreadable {
            let parent = self.recovered_folder();
            self.items.get_mut(&id).unwrap().parent = Some(parent);
            self.repaired(Repair { item: id.to_string(), kind: RepairKind::UnreadableMetadata });
        }
        self.recreate_missing_roots();
        self.detach_root_parents();
        self.recover_invalid_items();
        self.keep_original_rows();
    }

    fn recreate_missing_roots(&mut self) {
        for (id, key) in [
            (self.manifest.manuscript.clone(), "root.manuscript"),
            (self.manifest.research.clone(), "root.research"),
            (self.manifest.trash.clone(), "root.trash"),
        ] {
            let ok = self.items.get(&id).is_some_and(|i| i.kind == ItemKind::Root);
            if !ok {
                let it = Item::new(id.clone(), ItemKind::Root, &CONTENT_LANG.t(key), None, "V".into());
                self.items.insert(id.clone(), it);
                self.repaired(Repair { item: id.to_string(), kind: RepairKind::RootRecreated });
            }
        }
    }

    fn detach_root_parents(&mut self) {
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
    }

    fn recover_invalid_items(&mut self) {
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
            let r = self.recovered_folder();
            if let Some(it) = self.items.get_mut(&id) {
                it.parent = Some(r);
                it.memory_only = true;
            }
            self.repaired(Repair { item: id.to_string(), kind });
        }
    }

    fn is_within(&self, id: &ItemId, ancestor: &ItemId) -> bool {
        id == ancestor || self.ancestors(id).any(|a| a == ancestor)
    }

    fn recovered_folder(&mut self) -> ItemId {
        if let Some(r) = self.recovered.as_ref().filter(|r| self.items.contains_key(*r)) {
            return r.clone();
        }
        let it = Item::new(
            self.allocate_id(ItemKind::Folder),
            ItemKind::Folder,
            &self.lang.t("root.recovered"),
            Some(self.manifest.research.clone()),
            "zz".into(),
        );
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

    pub fn set_language(&mut self, lang: Lang) {
        self.lang = lang;
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn collections(&self) -> &[Collection] {
        &self.collections.collections
    }

    pub fn collection(&self, id: &str) -> Option<&Collection> {
        self.collections.collections.iter().find(|c| c.id == id)
    }

    /// Visible (existing, non-root, non-trash) members of a manual collection
    /// in the collection's own order.
    pub fn manual_collection_members(&self, id: &str) -> Vec<ItemId> {
        self.manual_items(id)
            .unwrap_or_default()
            .iter()
            .filter(|item_id| self.is_collectible(item_id))
            .cloned()
            .collect()
    }

    fn manual_items(&self, id: &str) -> Option<&[ItemId]> {
        match &self.collection(id)?.kind {
            CollectionKind::Manual { items } => Some(items),
            CollectionKind::Rules { .. } => None,
        }
    }

    /// Whether `id` can go in a collection: an item that is no root and
    /// not in the trash.
    pub fn is_collectible(&self, id: &ItemId) -> bool {
        self.items.get(id).is_some_and(|it| it.kind != ItemKind::Root) && !self.in_trash(id)
    }

    fn save_collections(&mut self) {
        self.revision += 1;
        self.save_index();
    }

    pub fn create_collection(
        &mut self,
        name: &str,
        color: Option<String>,
        kind: CollectionKind,
    ) -> Result<String, StoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        let color = item::trimmed(color.as_deref());
        let kind = match kind {
            CollectionKind::Manual { items } => {
                let mut seen = HashSet::new();
                let items = items
                    .into_iter()
                    .filter(|id| self.is_collectible(id) && seen.insert(id.clone()))
                    .collect();
                CollectionKind::Manual { items }
            }
            rules => rules,
        };
        let id = self.collections.next_id();
        self.collections.collections.push(Collection {
            id: id.clone(),
            name: name.to_string(),
            color,
            kind,
        });
        self.save_collections();
        Ok(id)
    }

    pub fn update_collection(
        &mut self,
        id: &str,
        name: &str,
        color: Option<String>,
        kind: CollectionKind,
    ) -> Result<(), StoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        let color = item::trimmed(color.as_deref());
        let col = self.collections.collections.iter_mut().find(|c| c.id == id).ok_or(StoreError::UnknownValue)?;
        col.name = name.to_string();
        col.color = color;
        col.kind = kind;
        self.save_collections();
        Ok(())
    }

    /// Deletes a user collection without affecting any of its member items.
    pub fn delete_collection(&mut self, id: &str) -> Result<(), StoreError> {
        let idx = self
            .collections
            .collections
            .iter()
            .position(|c| c.id == id)
            .ok_or(StoreError::UnknownValue)?;
        self.collections.remove(idx);
        self.save_collections();
        Ok(())
    }

    /// Appends collectible, non-duplicate items to a manual collection.
    /// Returns how many items were added. Undoable.
    pub fn add_to_collection(&mut self, id: &str, items: &[ItemId]) -> Result<usize, StoreError> {
        self.command(items.first().cloned(), |p| p.add_to_collection_in(id, items))
    }

    fn add_to_collection_in(&mut self, id: &str, items: &[ItemId]) -> Result<usize, StoreError> {
        let collectible: Vec<ItemId> = items.iter().filter(|i| self.is_collectible(i)).cloned().collect();
        let members = self.manual_members_mut(id)?;
        let mut existing: HashSet<ItemId> = members.iter().cloned().collect();
        let before = members.len();
        members.extend(collectible.into_iter().filter(|i| existing.insert(i.clone())));
        Ok(members.len() - before)
    }

    /// Removes `items` from a manual collection. Returns how many were
    /// removed. Undoable.
    pub fn remove_from_collection(&mut self, id: &str, items: &[ItemId]) -> Result<usize, StoreError> {
        self.command(items.first().cloned(), |p| {
            let gone: HashSet<&ItemId> = items.iter().collect();
            let members = p.manual_members_mut(id)?;
            let before = members.len();
            members.retain(|i| !gone.contains(i));
            Ok(before - members.len())
        })
    }

    /// Reorders the visible items of a manual collection while keeping any
    /// temporarily trashed items in place so restoring them brings them back.
    /// Undoable.
    pub fn reorder_collection_items(&mut self, id: &str, visible_order: &[ItemId]) -> Result<(), StoreError> {
        self.command(visible_order.first().cloned(), |p| p.reorder_collection_in(id, visible_order))
    }

    fn reorder_collection_in(&mut self, id: &str, visible_order: &[ItemId]) -> Result<(), StoreError> {
        let current_items = self.manual_members_mut(id)?.clone();
        let visible_set: HashSet<&ItemId> =
            current_items.iter().filter(|item_id| self.is_collectible(item_id)).collect();
        let mut placed = HashSet::with_capacity(visible_set.len());
        let mut order =
            visible_order.iter().chain(&current_items).filter(|&id| visible_set.contains(id) && placed.insert(id));
        let updated: Vec<_> = current_items
            .iter()
            .map(|id| {
                if visible_set.contains(id) { order.next().expect("all visible members are in the order") } else { id }
            })
            .cloned()
            .collect();
        *self.manual_members_mut(id)? = updated;
        Ok(())
    }

    /// Drops `items` into a manual collection as one command:
    /// adds those not in it yet, puts its visible members in
    /// `visible_order` (empty keeps their order), and applies `changes` to
    /// `items`. Returns how many were added. Undoable in one step.
    pub fn place_in_collection(
        &mut self,
        id: &str,
        items: &[ItemId],
        visible_order: &[ItemId],
        changes: &[MetaChange],
    ) -> Result<usize, StoreError> {
        self.command(items.first().cloned(), |p| {
            let added = p.add_to_collection_in(id, items)?;
            p.reorder_collection_in(id, visible_order)?;
            for change in changes {
                p.set_meta_in(items, change)?;
            }
            Ok(added)
        })
    }

    /// What loading and reading repaired, for the load report.
    pub fn repairs(&self) -> &[Repair] {
        &self.repairs
    }

    /// A number that changes whenever items change: a command, an undo or a
    /// redo that created, moved or edited any item. Views compare it to tell
    /// whether what they show of the tree is still current.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Drains and returns the items that commands changed since the last call.
    pub fn take_touched_items(&mut self) -> Vec<ItemId> {
        self.touched_items.drain().collect()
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

    /// Top-level folders in display order, with Trash last.
    pub fn roots(&self) -> Vec<ItemId> {
        let mut roots = self.roots_without_trash();
        roots.push(self.manifest.trash.clone());
        roots
    }

    /// Top-level folders in display order. Until first reordered: Manuscript, extra folders, Research.
    pub fn roots_without_trash(&self) -> Vec<ItemId> {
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
        v.sort_by_key(|id| self.items[id].root_position.unwrap_or(usize::MAX));
        v
    }

    pub fn is_fixed_root(&self, id: &ItemId) -> bool {
        *id == self.manifest.manuscript || *id == self.manifest.research || *id == self.manifest.trash
    }

    /// A folder that can recognise names or show character portraits.
    pub fn is_reference_folder(&self, id: &ItemId) -> bool {
        self.items.get(id).is_some_and(|it| matches!(it.kind, ItemKind::Folder | ItemKind::Root))
            && !self.in_manuscript(id)
            && !self.in_trash(id)
    }

    /// The parent of `id`, its parent and so on, nearest first. A parent
    /// cycle ends the walk once it is as long as there are items.
    pub fn ancestors(&self, id: &ItemId) -> impl Iterator<Item = &ItemId> {
        let parent = |id: &ItemId| self.items.get(id).and_then(|i| i.parent.as_ref());
        std::iter::successors(parent(id), move |&p| parent(p)).take(self.items.len())
    }

    pub fn root_of(&self, id: &ItemId) -> Option<ItemId> {
        let root = self.items.get(self.ancestors(id).last().unwrap_or(id))?;
        root.parent.is_none().then(|| root.id.clone())
    }

    pub fn in_manuscript(&self, id: &ItemId) -> bool {
        self.root_of(id).as_ref() == Some(&self.manifest.manuscript)
    }

    pub fn in_trash(&self, id: &ItemId) -> bool {
        self.root_of(id).as_ref() == Some(&self.manifest.trash)
    }

    /// Whether the documents below `id` are name pages: `id` is a root or
    /// folder marked to recognise names, or is inside one, and is outside
    /// the Manuscript and the Trash.
    pub fn recognises_names(&self, id: &ItemId) -> bool {
        let marked = |i: &ItemId| self.items.get(i).is_some_and(|it| it.recognise_names) && self.is_reference_folder(i);
        marked(id) || self.ancestors(id).any(marked)
    }

    /// The roots and folders marked to recognise names, outside the
    /// Manuscript and the Trash, in tree order: where name pages go.
    pub fn name_folders(&self) -> Vec<ItemId> {
        self.roots_without_trash()
            .into_iter()
            .flat_map(|r| self.subtree(&r))
            .filter(|id| self.items.get(id).is_some_and(|it| it.recognise_names) && self.is_reference_folder(id))
            .collect()
    }

    /// Whether `id` is a name page: a document below a root or folder that
    /// recognises names, and not switched off.
    pub fn is_name_page(&self, id: &ItemId) -> bool {
        self.items.get(id).is_some_and(|it| {
            it.kind == ItemKind::Text && !it.names.off && it.parent.as_ref().is_some_and(|p| self.recognises_names(p))
        })
    }

    /// The breadcrumb path from the root to the item.
    pub fn path_titles(&self, id: &ItemId, lang: Lang) -> Vec<String> {
        let path = std::iter::once(id).chain(self.ancestors(id)).map_while(|i| self.items.get(i));
        let mut v: Vec<String> = path.map(|it| display_title(it, lang)).collect();
        v.reverse();
        v
    }

    /// Depth-first tree order of an item and its descendants.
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

    /// The members of a subject that is one item or a multi-selection:
    /// each selected item with its descendants, in tree order. An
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
            self.roots_without_trash().into_iter().rev().map(|r| (r, None)).collect();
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
    /// shows.
    pub fn text_members(&self, subject: &[ItemId]) -> Vec<ItemId> {
        self.members(subject).into_iter().filter(|id| self.is_document(id)).collect()
    }

    /// What the tree's filter leaves visible: the items whose title
    /// holds `query` (folded as quick open folds it), and their ancestors.
    /// An empty query leaves everything.
    pub fn filtered(&self, query: &str) -> std::collections::HashSet<ItemId> {
        let mut out = std::collections::HashSet::new();
        for it in self.items.values().filter(|it| crate::fuzzy::contains(query, &it.title)) {
            for id in std::iter::once(&it.id).chain(self.ancestors(&it.id)) {
                if !out.insert(id.clone()) {
                    break;
                }
            }
        }
        out
    }

    /// The entry the writer sees in the file manager.
    pub fn item_path(&self, id: &ItemId) -> PathBuf {
        self.files.get(id).map_or_else(|| self.item_dir(id), |loc| loc.path.clone())
    }

    /// Supplementary files, independent of moves and renames of the visible entry.
    pub fn item_dir(&self, id: &ItemId) -> PathBuf {
        self.root.join(storage::ATTACHMENTS).join(id)
    }

    pub fn change_files(&self, id: &ItemId) -> ChangeFiles {
        ChangeFiles {
            paths: TextKind::ALL.map(|kind| self.content_path(id, kind)),
            modified: self.files.get(id).and_then(|l| l.modified),
        }
    }

    pub fn text_path(&self, id: &ItemId) -> PathBuf {
        self.content_path(id, TextKind::Body)
    }

    pub fn content_path(&self, id: &ItemId, kind: TextKind) -> PathBuf {
        if kind == TextKind::Body
            && self.item(id).is_some_and(|i| i.kind.has_text())
            && let Some(loc) = self.files.get(id)
        {
            return loc.primary();
        }
        self.item_dir(id).join(kind.file_name())
    }

    pub fn text_at(&self, path: &Path) -> Option<(ItemId, TextKind)> {
        let id = self.item_for_path(path)?;
        TextKind::ALL.into_iter().find(|&k| self.content_path(&id, k) == path).map(|k| (id, k))
    }

    pub fn item_for_path(&self, path: &Path) -> Option<ItemId> {
        if let Ok(rel) = path.strip_prefix(self.root.join(storage::ATTACHMENTS)) {
            return ItemId::parse(rel.iter().next()?.to_str()?).filter(|id| self.items.contains_key(id));
        }
        self.files.iter().find(|(_, l)| l.path == path || l.primary() == path).map(|(id, _)| id.clone())
    }

    pub fn workspace_path(&self) -> PathBuf {
        WorkspaceState::path_in(&self.root)
    }

    /// Whether `id` is a text-bearing item that is not a root.
    pub fn is_document(&self, id: &ItemId) -> bool {
        self.items.get(id).is_some_and(|i| i.kind.has_text())
    }

    pub fn is_locked(&self, id: &ItemId) -> bool {
        self.items.get(id).is_some_and(|i| i.locked)
    }

    pub fn text_lock(&self, id: &ItemId) -> Option<TextLock> {
        if self.in_trash(id) { Some(TextLock::Trash) } else { self.is_locked(id).then_some(TextLock::Manual) }
    }

    /// Whether an item's body was read from a file of another encoding, such
    /// as Shift_JIS. It stays as it is until the writer, who can see how it
    /// was read, has it rewritten.
    pub fn is_not_utf8(&self, id: &ItemId) -> bool {
        self.queue.not_utf8(&self.text_path(id))
    }

    pub fn opens_in_pane(&self, id: &ItemId) -> bool {
        *id != self.manifest.trash && self.items.contains_key(id)
    }

    /// The indentation assist for a document: on under Manuscript by default.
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

    /// Manuscript first, then other folders in display order. Includes folder bodies but not the Trash.
    pub fn documents_in_order(&self) -> impl Iterator<Item = ItemId> {
        let manuscript = &self.manifest.manuscript;
        let others = self.roots_without_trash().into_iter().filter(move |id| id != manuscript);
        std::iter::once(manuscript.clone())
            .chain(others)
            .flat_map(|root| self.subtree(&root))
            .filter(|id| self.is_document(id))
    }

    /// Documents of the manuscript in tree order with "Include in export" on.
    pub fn manuscript_documents(&self) -> Vec<ItemId> {
        self.subtree(&self.manifest.manuscript)
            .into_iter()
            .filter(|id| self.items.get(id).is_some_and(|i| i.kind.has_text() && i.include_in_export))
            .collect()
    }

    /// The document before or after one, in tree order among the documents
    /// under the same root, for "Previous / next document". None at either end.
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

    /// An item's body file, to read here or on a background thread.
    pub fn body_file(&self, id: &ItemId) -> BodyFile {
        BodyFile {
            path: self.text_path(id),
            dir: self.root.clone(),
            current: self.is_document(id).then(|| (id.clone(), self.live_files.clone())),
            queue: Arc::downgrade(&self.queue),
            seen: self.queue.fingerprints().clone(),
        }
    }

    /// An item's synopsis or notes, to read on a background thread.
    ///
    /// # Panics
    /// For [`TextKind::Body`], which is read through [`Self::body_file`].
    pub fn plain_file(&self, id: &ItemId, kind: TextKind) -> PlainFile {
        assert!(kind != TextKind::Body, "the body is read as a document");
        let dir = self.item_dir(id);
        PlainFile {
            path: dir.join(kind.file_name()),
            dir: self.root.clone(),
            queue: Arc::downgrade(&self.queue),
            seen: self.queue.fingerprints().clone(),
        }
    }

    pub fn snapshots(&self, id: &ItemId) -> Snapshots {
        Snapshots::new(self.root.clone(), self.item_dir(id), Arc::downgrade(&self.queue))
    }

    pub fn comments_file(&self, id: &ItemId) -> CommentsFile {
        let dir = self.item_dir(id);
        CommentsFile {
            path: dir.join(COMMENTS_FILE),
            dir: self.root.clone(),
            queue: Arc::downgrade(&self.queue),
            seen: self.queue.fingerprints().clone(),
        }
    }

    /// Queues an item's revision notes (`comments.toml`). An empty list removes the file.
    pub fn save_comments(&self, id: &ItemId, list: &[Comment]) {
        let serialized = comments::to_toml(list);
        self.queue.plain_changed(&self.item_dir(id).join(COMMENTS_FILE), Folder::Item { create: true }, &serialized);
    }

    fn read_text(&self, id: &ItemId, kind: TextKind) -> Result<(Text, Version), ReadError> {
        match kind {
            TextKind::Body => self.body_file(id).read_version().map(|(b, v)| (Text::Body(b.doc), v)),
            k => self.plain_file(id, k).read_version().map(|(text, v)| (Text::Plain(text), v)),
        }
    }

    /// Notes a body that was read, here or on a background thread: one that
    /// is not valid UTF-8 ([`Body::invalid_utf8`]) is reported once, in the
    /// load report.
    pub fn body_loaded(&mut self, id: &ItemId, invalid_utf8: bool) {
        if invalid_utf8 {
            self.repaired(Repair { item: id.to_string(), kind: RepairKind::InvalidUtf8 });
        }
    }

    pub fn queue(&self) -> &Arc<SaveQueue> {
        &self.queue
    }

    /// Where every document of the project numbers its undo steps.
    pub fn sequence(&self) -> &Sequence {
        &self.sequence
    }

    /// Queues an item's body text. `blank` lists paragraphs written as
    /// blank.
    pub fn save_text(&self, id: &ItemId, doc: Document, blank: Vec<usize>) {
        self.queue.text_changed(&self.text_path(id), Folder::Item { create: false }, doc, blank);
    }

    /// Queues an item's synopsis or notes, saved like body text;
    /// empty text removes the file.
    ///
    /// # Panics
    /// For [`TextKind::Body`], which is saved through [`Self::save_text`].
    pub fn save_plain(&self, id: &ItemId, kind: TextKind, text: &str) {
        assert!(kind != TextKind::Body, "the body is saved as a document");
        self.queue.plain_changed(&self.item_dir(id).join(kind.file_name()), Folder::Item { create: true }, text);
    }

    /// How many automatic snapshots each document keeps, from the settings.
    pub fn set_snapshot_limit(&mut self, n: usize) {
        self.snapshot_limit = n.max(1);
    }

    /// Takes a snapshot of `doc` as the text of `id`. It is
    /// written at once, the body before its description; an
    /// automatic one prunes the oldest beyond the limit.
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
        let info = SnapshotInfo::new(SnapshotId::next(), kind, title, reason, chars);
        let s = self.snapshots(id);
        let folder = Folder::Item { create: true };
        op.write(s.body_path(&info.id), folder, Content::Text { doc: doc.clone(), blank: Vec::new() });
        op.write(s.description_path(&info.id), folder, Content::Bytes(Arc::new(info.to_toml().into_bytes())));
        if kind == SnapshotKind::Auto {
            let (root, dir, keep) = (self.root.clone(), self.item_dir(id), self.snapshot_limit);
            op.tidy(Arc::new(move || snapshots::prune(&root, &dir, keep)));
        }
        info
    }

    /// Neither choice may give up a version that was not in the comparison.
    pub fn resolve_recovery(&self, r: &RecoveredText, use_it: bool) -> Result<Resolution, ReadError> {
        let path = self.content_path(&r.id, r.kind);
        if path != r.path
            || self.item(&r.id).is_none()
            || self.queue.pending(&path).is_some()
            || self.queue.pending(&r.file).is_some()
        {
            return Ok(Resolution::Busy);
        }
        let disk = read_item(&self.root, &path, &Weak::new())?;
        let recovered = read_item(&self.root, &r.file, &Weak::new())?;
        if r.on_disk.is_none()
            || disk.disk_hash() != r.disk_hash
            || !matches!(&recovered, Read::File(Some((bytes, _))) if bytes == r.text.as_bytes())
        {
            return Ok(Resolution::Changed);
        }
        if !use_it {
            fsx::remove_durable(&r.file)?;
            return Ok(Resolution::Discarded);
        }

        let mut op = Operation::journaled(&self.root, "use_recovered");
        let text = match r.kind {
            TextKind::Body => {
                let on_disk = BodyData::from_file(disk.bytes().into_owned()).parse().doc;
                let title = self.item(&r.id).map(|i| i.title.clone()).unwrap_or_default();
                self.snapshot_steps(&mut op, &r.id, &on_disk, SnapshotKind::Auto, &title, Some(Reason::Recovery));
                let doc = notation::read_document(&r.text);
                op.write(
                    path.clone(),
                    Folder::Item { create: false },
                    Content::Text { doc: doc.clone(), blank: Vec::new() },
                );
                Text::Body(doc)
            }
            _ => {
                if let Read::File(Some((bytes, _))) = &disk {
                    originals::keep(&self.root, &path, bytes, &fsx::Real).map_err(io::Error::other)?;
                }
                let t = notation::normalize_line_endings(&r.text);
                op.write(path.clone(), Folder::Item { create: true }, Content::Bytes(Arc::new(t.clone().into_bytes())));
                Text::Plain(t)
            }
        };
        disk.note(&path, self.queue.fingerprints());
        recovered.note(&r.file, self.queue.fingerprints());
        op.remove(r.file.clone());
        self.queue.run_op(op);
        Ok(Resolution::Used(text))
    }

    /// Re-read the destination once, and only acknowledge those bytes.
    /// A failed read or backup leaves the conflict and both versions in place.
    pub fn resolve_conflict(
        &self,
        path: &Path,
        keep_mine: bool,
        compared: Option<&ConflictVersion>,
    ) -> Result<Option<Settled>, ConflictError> {
        if !self.queue.conflicts().iter().any(|p| p == path) {
            return Ok(None);
        }
        let Some(mine) = self.queue.pending(path) else { return Ok(None) };
        let disk = read_item(&self.root, path, &Weak::new())?;
        if compared.is_some_and(|shown| !shown.held.same_text(&mine) || shown.disk != disk.disk_hash()) {
            return Err(ConflictError::Changed);
        }
        let mut first = Operation::ordered("conflict");
        let settled = match self.text_at(path) {
            Some((id, kind @ TextKind::Body)) => {
                let mine = match mine {
                    Content::Text { doc, blank } => doc.with_blank_paragraphs(&blank),
                    c => notation::read_document(&String::from_utf8_lossy(&c.bytes())),
                };
                let Body { doc, invalid_utf8 } = BodyData::from_file(disk.bytes().into_owned()).parse();
                let (keep, given_up) = if keep_mine { (mine, doc) } else { (doc, mine) };
                let title = self.item(&id).map(|i| i.title.clone()).unwrap_or_default();
                self.snapshot_steps(&mut first, &id, &given_up, SnapshotKind::Auto, &title, Some(Reason::Conflict));
                Some(Settled { id, kind, text: Text::Body(keep), invalid_utf8: !keep_mine && invalid_utf8 })
            }
            plain_or_metadata => {
                if plain_or_metadata.is_none() && !keep_mine && !self.can_reload_metadata(path, &disk) {
                    return Err(ConflictError::CannotLoad);
                }
                let mine = mine.bytes();
                let theirs = disk.bytes();
                let given_up = if keep_mine { theirs.as_ref() } else { &mine };
                if !given_up.is_empty() {
                    originals::keep(&self.root, path, given_up, &fsx::Real)
                        .map_err(|e| ReadError::Io(io::Error::other(e)))?;
                }
                plain_or_metadata.map(|(id, kind)| {
                    let text =
                        if keep_mine { String::from_utf8_lossy(&mine).into_owned() } else { import::decode(&theirs).0 };
                    Settled { id, kind, text: Text::Plain(text), invalid_utf8: false }
                })
            }
        };
        if keep_mine || settled.is_some() {
            disk.note(path, self.queue.fingerprints());
        }
        if !self.queue.settle(path, keep_mine, first) {
            return Err(ConflictError::WouldLoseFiles);
        }
        if !keep_mine && settled.is_none() {
            self.queue.fingerprints().invalidate(path);
        }
        Ok(settled)
    }

    fn can_reload_metadata(&self, path: &Path, disk: &Read) -> bool {
        if path == self.root.join(MANIFEST) {
            storage::parse(&self.root, &disk.bytes(), self.lang).is_ok()
        } else if matches!(disk, Read::File(None)) {
            true
        } else if path == self.layouts_path() {
            serde_json::from_slice::<SavedLayouts>(&disk.bytes()).is_ok()
        } else if path.ends_with(COMMENTS_FILE) {
            comments::from_bytes(&disk.bytes()).is_ok()
        } else {
            true
        }
    }

    /// Deletes a snapshot: its body first, so that a crash leaves only
    /// a description, which is ignored.
    pub fn delete_snapshot(&self, id: &ItemId, snapshot: &SnapshotId) {
        let s = self.snapshots(id);
        let mut op = Operation::ordered("delete_snapshot");
        op.remove(s.body_path(snapshot));
        op.remove(s.description_path(snapshot));
        self.queue.run_op(op);
    }

    pub fn save_workspace_state(&self, state: &WorkspaceState) {
        self.queue.write_now(&self.workspace_path(), Folder::Create, state.to_bytes());
    }

    pub fn layouts_path(&self) -> PathBuf {
        self.root.join(DATA).join("layouts.json")
    }

    pub fn load_layouts(&self) -> io::Result<SavedLayouts> {
        let path = self.layouts_path();
        let read = read_item(&self.root, &path, &Arc::downgrade(&self.queue)).map_err(io::Error::other)?;
        let layouts = match &read {
            Read::File(None) => SavedLayouts::new(),
            _ => serde_json::from_slice(&read.bytes()).map_err(io::Error::other)?,
        };
        read.note(&path, self.queue.fingerprints());
        Ok(layouts)
    }

    pub fn save_layouts(&self, layouts: &SavedLayouts) {
        let bytes = serde_json::to_vec_pretty(layouts).expect("saved layouts serialise");
        self.queue.write_now(&self.layouts_path(), Folder::Item { create: true }, bytes);
    }

    /// Changes project settings and queues the manifest.
    pub fn update_manifest(&mut self, f: impl FnOnce(&mut Manifest)) {
        f(&mut self.manifest);
        self.save_index();
    }
}

#[derive(Clone)]
pub struct ChangeFiles {
    paths: [PathBuf; 3],
    modified: Option<Timestamp>,
}

impl ChangeFiles {
    pub fn latest_change(&self) -> Option<Timestamp> {
        self.paths.iter().filter_map(|p| modified(p)).chain(self.modified).max()
    }
}

pub(crate) fn recovery_paths(root: &Path, index: &[u8]) -> HashMap<PathBuf, (ItemId, TextKind)> {
    let Ok(index) = storage::parse(root, index, Lang::En) else {
        return HashMap::new();
    };
    let mut paths = HashMap::new();
    for (id, loc) in index.files.iter() {
        if index.items[id].kind.has_text() {
            paths.insert(loc.primary(), (id.clone(), TextKind::Body));
        }
        for k in [TextKind::Notes, TextKind::Synopsis] {
            paths.insert(root.join(storage::ATTACHMENTS).join(id).join(k.file_name()), (id.clone(), k));
        }
    }
    paths
}

fn modified(path: &Path) -> Option<Timestamp> {
    let elapsed = fs::symlink_metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Timestamp::from_unix(elapsed.as_secs() as i64)
}
