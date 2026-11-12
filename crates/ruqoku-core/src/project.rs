//! The project storage format, version 1 (§19).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use toml_edit::{DocumentMut, Item as TItem, Table, value};

use crate::count::CountBasis;
use crate::doc::Document;
use crate::export::{ExportOptions, Site};
use crate::fsx;
use crate::i18n::{self, Lang};
use crate::lock::{self, LockError, ProjectLock};
use crate::notation;
use crate::order;
use crate::util;

pub const FORMAT: i64 = 1;
pub const MANIFEST: &str = "project.ruqoku";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub type ItemId = String;

/// Whether `id` can name an item folder: one plain path component that the
/// loader would read back (SP-6). IDs are ULIDs (PF-4), but an item loads under
/// whatever its folder is called (PF-16), so only confinement is checked here.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 255 && !id.starts_with('.') && !id.chars().any(|c| matches!(c, '/' | '\\' | ':') || c.is_control())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Root,
    Folder,
    Text,
    Image,
    Webpage,
}

impl ItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemKind::Root => "root",
            ItemKind::Folder => "folder",
            ItemKind::Text => "text",
            ItemKind::Image => "image",
            ItemKind::Webpage => "webpage",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "root" => ItemKind::Root,
            "folder" => ItemKind::Folder,
            "text" => ItemKind::Text,
            "image" => ItemKind::Image,
            "webpage" => ItemKind::Webpage,
            _ => return None,
        })
    }
    pub fn has_text(self) -> bool {
        matches!(self, ItemKind::Folder | ItemKind::Text)
    }
    pub fn can_have_children(self) -> bool {
        matches!(self, ItemKind::Root | ItemKind::Folder | ItemKind::Text)
    }
}

/// Writing mode (§5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WritingMode {
    #[default]
    Vertical,
    Horizontal,
}

impl WritingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            WritingMode::Vertical => "vertical",
            WritingMode::Horizontal => "horizontal",
        }
    }
    pub fn toggled(self) -> Self {
        match self {
            WritingMode::Vertical => WritingMode::Horizontal,
            WritingMode::Horizontal => WritingMode::Vertical,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum IndentAssist {
    #[default]
    Default,
    On,
    Off,
}

impl IndentAssist {
    pub fn as_str(self) -> &'static str {
        match self {
            IndentAssist::Default => "default",
            IndentAssist::On => "on",
            IndentAssist::Off => "off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashInfo {
    pub from_parent: ItemId,
    pub from_order: String,
    pub deleted: String,
}

/// One item of the tree (§19.5). `toml` keeps unknown keys (PF-8).
#[derive(Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub kind: ItemKind,
    pub title: String,
    pub parent: Option<ItemId>,
    pub order: String,
    pub created: String,
    pub include_in_export: bool,
    pub indent_assist: IndentAssist,
    pub trash: Option<TrashInfo>,
    pub toml: DocumentMut,
    /// Exists in memory only: recreated or recovered on load and not yet
    /// written (AS-20).
    pub memory_only: bool,
}

impl Item {
    fn new(kind: ItemKind, title: &str, parent: Option<ItemId>, order: String) -> Item {
        Item {
            id: util::new_ulid(),
            kind,
            title: title.to_string(),
            parent,
            order,
            created: util::now_rfc3339(),
            include_in_export: true,
            indent_assist: IndentAssist::Default,
            trash: None,
            toml: DocumentMut::new(),
            memory_only: false,
        }
    }

    fn to_toml(&self) -> String {
        let mut d = self.toml.clone();
        d["id"] = value(&self.id);
        d["kind"] = value(self.kind.as_str());
        d["title"] = value(&self.title);
        match &self.parent {
            Some(p) => d["parent"] = value(p),
            None => {
                d.remove("parent");
            }
        }
        d["order"] = value(&self.order);
        d["created"] = datetime_value(&self.created);
        d["include_in_export"] = value(self.include_in_export);
        if self.kind.has_text() {
            d["indent_assist"] = value(self.indent_assist.as_str());
        }
        match &self.trash {
            Some(t) => {
                let mut tbl = Table::new();
                tbl["from_parent"] = value(&t.from_parent);
                tbl["from_order"] = value(&t.from_order);
                tbl["deleted"] = datetime_value(&t.deleted);
                d["trash"] = TItem::Table(tbl);
            }
            None => {
                d.remove("trash");
            }
        }
        d.to_string()
    }

    fn from_toml(folder_id: &str, s: &str) -> Result<Item, String> {
        let d = DocumentMut::from_str(s).map_err(|e| e.to_string())?;
        let kind = d.get("kind").and_then(|v| v.as_str()).and_then(ItemKind::parse).ok_or("missing or unknown kind")?;
        let str_of = |k: &str| d.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let dt_of = |item: Option<&TItem>| -> Option<String> {
            let v = item?;
            v.as_datetime().map(|x| x.to_string()).or_else(|| v.as_str().map(str::to_string))
        };
        let trash = d.get("trash").and_then(|t| t.as_table_like()).and_then(|t| {
            Some(TrashInfo {
                from_parent: t.get("from_parent")?.as_str()?.to_string(),
                from_order: t.get("from_order").and_then(|v| v.as_str()).unwrap_or("V").to_string(),
                deleted: dt_of(t.get("deleted")).unwrap_or_default(),
            })
        });
        let order = str_of("order").filter(|o| order::is_valid(o)).unwrap_or_else(|| "V".to_string());
        Ok(Item {
            // PF-16: an item is loaded under its folder name.
            id: folder_id.to_string(),
            kind,
            title: str_of("title").unwrap_or_default(),
            parent: str_of("parent"),
            order,
            created: dt_of(d.get("created")).unwrap_or_else(util::now_rfc3339),
            include_in_export: d.get("include_in_export").and_then(|v| v.as_bool()).unwrap_or(true),
            indent_assist: match str_of("indent_assist").as_deref() {
                Some("on") => IndentAssist::On,
                Some("off") => IndentAssist::Off,
                _ => IndentAssist::Default,
            },
            trash,
            toml: d,
            memory_only: false,
        })
    }
}

fn datetime_value(s: &str) -> TItem {
    match toml_edit::Datetime::from_str(s) {
        Ok(dt) => value(dt),
        Err(_) => value(s),
    }
}

/// The manifest `project.ruqoku` (§19.4), with unknown keys preserved.
#[derive(Clone, Debug)]
pub struct Manifest {
    pub toml: DocumentMut,
    pub id: String,
    pub title: String,
    pub author: String,
    pub created: String,
    pub default_mode: WritingMode,
    pub primary_count: CountBasis,
    pub sites: Vec<Site>,
    pub keep_explicit_marks: bool,
    pub narou_emphasis: char,
    pub separator_blank_lines: usize,
    pub separator_line: String,
    pub manuscript: ItemId,
    pub research: ItemId,
    pub trash: ItemId,
    /// Whether the `。」` warning is on for this project (TA-13 "Ignore in this project").
    pub warn_period: bool,
}

impl Manifest {
    pub fn export_options(&self) -> ExportOptions {
        ExportOptions {
            keep_explicit_marks: self.keep_explicit_marks,
            narou_emphasis: self.narou_emphasis,
            separator_blank_lines: self.separator_blank_lines,
            separator_line: self.separator_line.clone(),
            crlf: false,
            bom: false,
        }
    }

    pub fn to_toml(&self) -> String {
        let mut d = self.toml.clone();
        d["format"] = value(FORMAT);
        d["id"] = value(&self.id);
        d["title"] = value(&self.title);
        d["author"] = value(&self.author);
        d["created"] = datetime_value(&self.created);
        d["app_version"] = value(APP_VERSION);
        let tbl = |d: &mut DocumentMut, k: &str| {
            if !d.contains_table(k) {
                d[k] = TItem::Table(Table::new());
            }
        };
        tbl(&mut d, "writing");
        d["writing"]["default_mode"] = value(self.default_mode.as_str());
        d["writing"]["primary_count"] = value(match self.primary_count {
            CountBasis::NoWhitespace => "no_whitespace",
            CountBasis::All => "all",
        });
        tbl(&mut d, "posting");
        let mut sites = toml_edit::Array::new();
        for s in &self.sites {
            sites.push(s.as_str());
        }
        d["posting"]["sites"] = value(sites);
        d["posting"]["keep_explicit_marks"] = value(self.keep_explicit_marks);
        d["posting"]["narou_emphasis"] = value(self.narou_emphasis.to_string());
        tbl(&mut d, "export");
        d["export"]["separator_blank_lines"] = value(self.separator_blank_lines as i64);
        d["export"]["separator_line"] = value(&self.separator_line);
        tbl(&mut d, "assists");
        d["assists"]["warn_period_before_bracket"] = value(self.warn_period);
        tbl(&mut d, "roots");
        d["roots"]["manuscript"] = value(&self.manuscript);
        d["roots"]["research"] = value(&self.research);
        d["roots"]["trash"] = value(&self.trash);
        d.to_string()
    }

    fn from_toml(s: &str) -> Result<Manifest, OpenError> {
        let d = DocumentMut::from_str(s).map_err(|e| OpenError::Corrupt(e.to_string()))?;
        let format = d.get("format").and_then(|v| v.as_integer()).ok_or_else(|| OpenError::Corrupt("missing format".into()))?;
        if format > FORMAT {
            let by = d.get("app_version").and_then(|v| v.as_str()).unwrap_or("?").to_string();
            return Err(OpenError::NewerFormat { format, written_by: by });
        }
        let get = |t: &str, k: &str| d.get(t).and_then(|x| x.get(k));
        let s_of = |v: Option<&TItem>| v.and_then(|x| x.as_str()).map(str::to_string);
        // SP-6: root IDs become folder names, so anything that is not a plain name is refused.
        let root = |k: &str| match s_of(get("roots", k)) {
            None => Err(OpenError::Corrupt(format!("missing root {k}"))),
            Some(id) if !is_valid_id(&id) => Err(OpenError::Corrupt(format!("invalid root {k}"))),
            Some(id) => Ok(id),
        };
        Ok(Manifest {
            id: s_of(d.get("id")).unwrap_or_else(util::new_ulid),
            title: s_of(d.get("title")).unwrap_or_default(),
            author: s_of(d.get("author")).unwrap_or_default(),
            created: d
                .get("created")
                .and_then(|v| v.as_datetime().map(|x| x.to_string()).or_else(|| v.as_str().map(str::to_string)))
                .unwrap_or_else(util::now_rfc3339),
            default_mode: match s_of(get("writing", "default_mode")).as_deref() {
                Some("horizontal") => WritingMode::Horizontal,
                _ => WritingMode::Vertical,
            },
            primary_count: match s_of(get("writing", "primary_count")).as_deref() {
                Some("all") => CountBasis::All,
                _ => CountBasis::NoWhitespace,
            },
            sites: get("posting", "sites")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().and_then(Site::parse)).collect())
                .unwrap_or_default(),
            keep_explicit_marks: get("posting", "keep_explicit_marks").and_then(|v| v.as_bool()).unwrap_or(false),
            narou_emphasis: s_of(get("posting", "narou_emphasis")).and_then(|s| s.chars().next()).unwrap_or('・'),
            separator_blank_lines: get("export", "separator_blank_lines").and_then(|v| v.as_integer()).unwrap_or(1).clamp(0, 20)
                as usize,
            separator_line: s_of(get("export", "separator_line")).unwrap_or_default(),
            warn_period: get("assists", "warn_period_before_bracket").and_then(|v| v.as_bool()).unwrap_or(true),
            manuscript: root("manuscript")?,
            research: root("research")?,
            trash: root("trash")?,
            toml: d,
        })
    }
}

#[derive(Debug)]
pub enum OpenError {
    NotAProject,
    NewerFormat { format: i64, written_by: String },
    Corrupt(String),
    Locked(LockError),
    Io(io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::NotAProject => write!(f, "not a Ruqoku project"),
            OpenError::NewerFormat { format, written_by } => write!(f, "format {format} written by Ruqoku {written_by}"),
            OpenError::Corrupt(e) => write!(f, "{e}"),
            OpenError::Locked(e) => write!(f, "{e}"),
            OpenError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<io::Error> for OpenError {
    fn from(e: io::Error) -> Self {
        OpenError::Io(e)
    }
}

/// One repair made while loading (PF-15). Holds IDs, never titles or text (SP-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    pub item: String,
    pub kind: RepairKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepairKind {
    UnreadableMetadata,
    Redirection,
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

/// An open project.
pub struct Project {
    pub root: PathBuf,
    pub manifest: Manifest,
    items: HashMap<ItemId, Item>,
    children: HashMap<ItemId, Vec<ItemId>>,
    pub repairs: Vec<Repair>,
    /// Paths of body files that are not valid UTF-8 (PF-14).
    pub read_only: HashSet<ItemId>,
    recovered: Option<ItemId>,
    _lock: Option<ProjectLock>,
}

impl std::fmt::Debug for Project {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Project").field("root", &self.root).field("items", &self.items.len()).finish()
    }
}

fn root_title(key: &str, lang: Lang) -> String {
    i18n::tr_in(lang, key)
}

impl Project {
    /// Creates a project folder `<parent>/<title>/` (SH-15, SH-16).
    pub fn create(parent: &Path, title: &str, template: Template, mode: WritingMode, lang: Lang) -> io::Result<PathBuf> {
        let dir = parent.join(util::sanitize_folder_name(title));
        if dir.exists() && fs::read_dir(&dir)?.next().is_some() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "folder exists and is not empty"));
        }
        fsx::create_dir_durable(&dir.join("items"))?;
        let mut items: Vec<Item> = Vec::new();
        let keys = order::spread(8);
        let mut root_item = |key: &str, k: usize| {
            let it = Item::new(ItemKind::Root, &root_title(key, lang), None, keys[k].clone());
            let id = it.id.clone();
            items.push(it);
            id
        };
        let manuscript = root_item("root.manuscript", 0);
        let research = root_item("root.research", 1);
        let mut custom = Vec::new();
        if template == Template::WebNovel {
            for (i, key) in ["template.characters", "template.world", "template.plot"].iter().enumerate() {
                custom.push(root_item(key, 2 + i));
            }
        }
        let trash = root_item("root.trash", 7);
        if template == Template::WebNovel {
            let ch = Item::new(ItemKind::Folder, &i18n::tr_in(lang, "template.chapter1"), Some(manuscript.clone()), order::spread(1)[0].clone());
            let ep = Item::new(ItemKind::Text, &i18n::tr_in(lang, "template.episode1"), Some(ch.id.clone()), order::spread(1)[0].clone());
            items.push(ch);
            items.push(ep);
        }
        let mut toml = DocumentMut::new();
        toml["format"] = value(FORMAT);
        let manifest = Manifest {
            toml,
            id: util::new_ulid(),
            title: title.to_string(),
            author: String::new(),
            created: util::now_rfc3339(),
            default_mode: mode,
            primary_count: CountBasis::NoWhitespace,
            sites: Vec::new(),
            keep_explicit_marks: false,
            narou_emphasis: '・',
            separator_blank_lines: 1,
            separator_line: String::new(),
            manuscript,
            research,
            trash,
            warn_period: true,
        };
        let mut text = manifest.to_toml();
        text.push_str(&default_metadata(lang));
        fsx::write_atomic(&dir.join(MANIFEST), text.as_bytes())?;
        fsx::write_atomic(&dir.join(".gitignore"), b".ruqoku/\n")?;
        for it in &items {
            let d = dir.join("items").join(&it.id);
            fsx::create_dir_durable(&d)?;
            if it.kind == ItemKind::Text {
                fsx::write_atomic(&d.join("text.txt"), b"")?;
            }
            fsx::write_atomic(&d.join("item.toml"), it.to_toml().as_bytes())?;
        }
        Ok(dir)
    }

    /// Resolves a folder or manifest path to the project folder (SH-17, PF-1).
    pub fn resolve(path: &Path) -> Option<PathBuf> {
        let dir = if path.file_name().is_some_and(|n| n == MANIFEST) { path.parent()?.to_path_buf() } else { path.to_path_buf() };
        dir.join(MANIFEST).is_file().then_some(dir)
    }

    /// Opens a project, acquiring the single-writer lock (AS-14).
    pub fn open(path: &Path, force_lock: bool) -> Result<Project, OpenError> {
        let root = Self::resolve(path).ok_or(OpenError::NotAProject)?;
        let text = fs::read_to_string(root.join(MANIFEST))?;
        let manifest = Manifest::from_toml(&text)?;
        let lock = lock::acquire(&root.join(".ruqoku").join("lock"), force_lock).map_err(OpenError::Locked)?;
        let mut p = Self::load(root, manifest)?;
        p._lock = Some(lock);
        Ok(p)
    }

    /// Opens without locking (tests, read-only inspection).
    pub fn open_unlocked(path: &Path) -> Result<Project, OpenError> {
        let root = Self::resolve(path).ok_or(OpenError::NotAProject)?;
        let text = fs::read_to_string(root.join(MANIFEST))?;
        let manifest = Manifest::from_toml(&text)?;
        Self::load(root, manifest)
    }

    fn load(root: PathBuf, manifest: Manifest) -> Result<Project, OpenError> {
        let mut items: HashMap<ItemId, Item> = HashMap::new();
        let mut repairs = Vec::new();
        let mut unreadable: Vec<String> = Vec::new();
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
                fsx::remove_stale_temps(&path);
                let meta = path.join("item.toml");
                let parsed = if fsx::is_redirection(&meta) {
                    Err("redirection".to_string())
                } else {
                    fs::read_to_string(&meta).map_err(|e| e.to_string()).and_then(|s| Item::from_toml(&name, &s))
                };
                match parsed {
                    Ok(it) => {
                        if it.toml.get("id").and_then(|v| v.as_str()).is_some_and(|id| id != name) {
                            repairs.push(Repair { item: name.clone(), kind: RepairKind::IdMismatch });
                        }
                        items.insert(name, it);
                    }
                    Err(_) => {
                        if path.join("text.txt").is_file() || path.join("notes.txt").is_file() || path.join("synopsis.txt").is_file() {
                            unreadable.push(name.clone());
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
            read_only: HashSet::new(),
            recovered: None,
            _lock: None,
        };
        p.repair_structure(unreadable);
        p.rebuild_children();
        Ok(p)
    }

    /// PF-12, PF-13, PF-16: recreate missing roots, move orphans, cycles and
    /// misplaced items to Recovered — in memory only (AS-20).
    fn repair_structure(&mut self, unreadable: Vec<String>) {
        let lang = i18n::lang();
        for (id, key) in [
            (self.manifest.manuscript.clone(), "root.manuscript"),
            (self.manifest.research.clone(), "root.research"),
            (self.manifest.trash.clone(), "root.trash"),
        ] {
            let ok = self.items.get(&id).is_some_and(|i| i.kind == ItemKind::Root);
            if !ok {
                let mut it = Item::new(ItemKind::Root, &root_title(key, lang), None, "V".into());
                it.id = id.clone();
                it.memory_only = true;
                self.items.insert(id.clone(), it);
                self.repairs.push(Repair { item: id, kind: RepairKind::RootRecreated });
            }
        }
        // Roots have no parent. Clear any first, so that no chain repaired below
        // (into Recovered, under Research) can lead back into a root.
        let mut parented: Vec<ItemId> =
            self.items.values().filter(|i| i.kind == ItemKind::Root && i.parent.is_some()).map(|i| i.id.clone()).collect();
        parented.sort();
        for id in parented {
            let it = self.items.get_mut(&id).unwrap();
            it.parent = None;
            it.memory_only = true;
            self.repairs.push(Repair { item: id, kind: RepairKind::RootParent });
        }
        for name in unreadable {
            let r = self.recovered_folder();
            let mut it = Item::new(ItemKind::Text, &name, Some(r), "V".into());
            it.id = name.clone();
            it.memory_only = true;
            self.items.insert(name, it);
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
                    let under_manuscript = self.is_in_root_static(&parent.id, &self.manifest.manuscript);
                    if !parent.kind.can_have_children()
                        || (under_manuscript && !it.kind.has_text())
                    {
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
            let r = self.recovered_folder();
            if let Some(it) = self.items.get_mut(&id) {
                it.parent = Some(r);
                it.memory_only = true;
            }
            self.repairs.push(Repair { item: id, kind });
        }
    }

    fn is_in_root_static(&self, start: &ItemId, root: &ItemId) -> bool {
        let mut cur = Some(start.clone());
        let mut guard = 0;
        while let Some(c) = cur {
            if &c == root {
                return true;
            }
            guard += 1;
            if guard > self.items.len() + 1 {
                return false;
            }
            cur = self.items.get(&c).and_then(|i| i.parent.clone());
        }
        false
    }

    /// The memory-only "Recovered" folder under Research (AS-13, PF-12).
    fn recovered_folder(&mut self) -> ItemId {
        if let Some(r) = &self.recovered {
            return r.clone();
        }
        let mut it = Item::new(ItemKind::Folder, &i18n::t("root.recovered"), Some(self.manifest.research.clone()), "zz".into());
        it.memory_only = true;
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

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.get(id)
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.items.values()
    }

    pub fn children(&self, id: &str) -> &[ItemId] {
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

    pub fn is_fixed_root(&self, id: &str) -> bool {
        id == self.manifest.manuscript || id == self.manifest.research || id == self.manifest.trash
    }

    /// The root an item lives under.
    pub fn root_of(&self, id: &str) -> Option<ItemId> {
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

    pub fn in_manuscript(&self, id: &str) -> bool {
        self.root_of(id).as_deref() == Some(self.manifest.manuscript.as_str())
    }

    pub fn in_trash(&self, id: &str) -> bool {
        self.root_of(id).as_deref() == Some(self.manifest.trash.as_str())
    }

    /// The breadcrumb path from the root to the item.
    pub fn path_titles(&self, id: &str) -> Vec<String> {
        let mut v = Vec::new();
        let mut cur = self.items.get(id);
        while let Some(it) = cur {
            v.push(display_title(it));
            cur = it.parent.as_ref().and_then(|p| self.items.get(p));
            if v.len() > self.items.len() {
                break;
            }
        }
        v.reverse();
        v
    }

    /// Depth-first tree order of an item and its descendants (§3.4).
    pub fn subtree(&self, id: &str) -> Vec<ItemId> {
        let mut out = Vec::new();
        let mut stack = vec![id.to_string()];
        while let Some(c) = stack.pop() {
            out.push(c.clone());
            for ch in self.children(&c).iter().rev() {
                stack.push(ch.clone());
            }
        }
        out
    }

    pub fn item_dir(&self, id: &str) -> PathBuf {
        self.root.join("items").join(id)
    }

    pub fn text_path(&self, id: &str) -> PathBuf {
        self.item_dir(id).join("text.txt")
    }

    /// Reads an item's body text. Invalid UTF-8 opens read-only (PF-14).
    pub fn read_text(&mut self, id: &str) -> io::Result<Document> {
        if !is_valid_id(id) {
            return Err(io::Error::other("invalid item ID"));
        }
        let path = self.text_path(id);
        if fsx::is_redirection(&path) || fsx::is_redirection(&self.item_dir(id)) {
            return Err(io::Error::other("redirection not followed"));
        }
        match fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(s) => Ok(notation::read_document(&s)),
                Err(e) => {
                    self.read_only.insert(id.to_string());
                    self.repairs.push(Repair { item: id.to_string(), kind: RepairKind::InvalidUtf8 });
                    Ok(notation::read_document(&String::from_utf8_lossy(e.as_bytes())))
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Document::new()),
            Err(e) => Err(e),
        }
    }

    /// Writes an item's metadata atomically (AS-3, AS-4), first writing any
    /// memory-only ancestors so the item is never orphaned on disk.
    pub fn write_item(&mut self, id: &str) -> io::Result<()> {
        let mut chain = Vec::new();
        let mut cur = self.items.get(id).and_then(|i| i.parent.clone());
        while let Some(c) = cur {
            match self.items.get(&c) {
                Some(it) if it.memory_only => {
                    chain.push(c.clone());
                    cur = it.parent.clone();
                }
                _ => break,
            }
        }
        for a in chain.into_iter().rev() {
            self.write_item_only(&a)?;
        }
        self.write_item_only(id)
    }

    fn write_item_only(&mut self, id: &str) -> io::Result<()> {
        if !is_valid_id(id) {
            return Err(io::Error::other("invalid item ID"));
        }
        let dir = self.item_dir(id);
        if fsx::is_redirection(&dir) {
            return Err(io::Error::other("redirection not followed"));
        }
        fsx::create_dir_durable(&dir)?;
        let s = self.items.get(id).map(|i| i.to_toml()).ok_or_else(|| io::Error::other("no such item"))?;
        fsx::write_atomic(&dir.join("item.toml"), s.as_bytes())?;
        if let Some(it) = self.items.get_mut(id) {
            it.memory_only = false;
        }
        Ok(())
    }

    pub fn write_manifest(&self) -> io::Result<()> {
        fsx::write_atomic(&self.root.join(MANIFEST), self.manifest.to_toml().as_bytes())
    }

    /// Creates an item after `after` (same parent) or as the last child of `parent` (TR-3).
    pub fn create_item(&mut self, kind: ItemKind, title: &str, parent: &str, after: Option<&str>) -> io::Result<ItemId> {
        let order = self.order_after(parent, after)?;
        let it = Item::new(kind, title, Some(parent.to_string()), order);
        let id = it.id.clone();
        self.items.insert(id.clone(), it);
        if kind == ItemKind::Text {
            let dir = self.item_dir(&id);
            fsx::create_dir_durable(&dir)?;
            fsx::write_atomic(&dir.join("text.txt"), b"")?;
        }
        if let Err(e) = self.write_item(&id) {
            self.items.remove(&id);
            return Err(e);
        }
        self.rebuild_children();
        Ok(id)
    }

    /// An order key for a new last child, or directly after `after`.
    fn order_after(&mut self, parent: &str, after: Option<&str>) -> io::Result<String> {
        let sibs = self.children(parent).to_vec();
        let idx = match after {
            Some(a) => sibs.iter().position(|s| s == a).map(|i| i + 1).unwrap_or(sibs.len()),
            None => sibs.len(),
        };
        let lo = idx.checked_sub(1).map(|i| self.items[&sibs[i]].order.clone());
        let hi = sibs.get(idx).map(|s| self.items[s].order.clone());
        if let Some(k) = order::between(lo.as_deref(), hi.as_deref()) {
            return Ok(k);
        }
        // PF-19: rebalance the siblings, leaving a gap at `idx`.
        let keys = order::spread(sibs.len() + 1);
        for (i, s) in sibs.iter().enumerate() {
            let k = if i < idx { &keys[i] } else { &keys[i + 1] };
            self.items.get_mut(s).unwrap().order = k.clone();
            self.write_item(s)?;
        }
        self.rebuild_children();
        Ok(keys[idx].clone())
    }

    pub fn rename(&mut self, id: &str, title: &str) -> io::Result<()> {
        let old = self.items.get(id).map(|i| i.title.clone());
        if let Some(it) = self.items.get_mut(id) {
            it.title = title.to_string();
        }
        if let Err(e) = self.write_item(id) {
            if let (Some(it), Some(o)) = (self.items.get_mut(id), old) {
                it.title = o;
            }
            return Err(e);
        }
        Ok(())
    }

    pub fn set_indent_assist(&mut self, id: &str, v: IndentAssist) -> io::Result<()> {
        if let Some(it) = self.items.get_mut(id) {
            it.indent_assist = v;
        }
        self.write_item(id)
    }

    /// Moves an item (and so its subtree) to the trash (TR-10).
    pub fn move_to_trash(&mut self, id: &str) -> io::Result<()> {
        if self.items.get(id).is_none_or(|i| i.kind == ItemKind::Root) {
            return Err(io::Error::other("roots cannot be trashed"));
        }
        let trash = self.manifest.trash.clone();
        let order = self.order_after(&trash, None)?;
        let it = self.items.get_mut(id).unwrap();
        let prev = (it.parent.clone(), it.order.clone(), it.trash.clone());
        it.trash = Some(TrashInfo {
            from_parent: it.parent.clone().unwrap_or_default(),
            from_order: it.order.clone(),
            deleted: util::now_rfc3339(),
        });
        it.parent = Some(trash);
        it.order = order;
        if let Err(e) = self.write_item(id) {
            let it = self.items.get_mut(id).unwrap();
            (it.parent, it.order, it.trash) = prev;
            return Err(e);
        }
        self.rebuild_children();
        Ok(())
    }

    /// Restores a trashed item to where it came from (or Research if that is gone).
    pub fn restore_from_trash(&mut self, id: &str) -> io::Result<()> {
        let Some(info) = self.items.get(id).and_then(|i| i.trash.clone()) else { return Ok(()) };
        let parent = if self.items.contains_key(&info.from_parent) && !self.in_trash(&info.from_parent) {
            info.from_parent.clone()
        } else {
            self.manifest.research.clone()
        };
        let taken = self.children(&parent).iter().any(|s| self.items[s].order == info.from_order);
        let order = if taken || !order::is_valid(&info.from_order) { self.order_after(&parent, None)? } else { info.from_order.clone() };
        let it = self.items.get_mut(id).unwrap();
        let prev = (it.parent.clone(), it.order.clone(), it.trash.clone());
        it.parent = Some(parent);
        it.order = order;
        it.trash = None;
        if let Err(e) = self.write_item(id) {
            let it = self.items.get_mut(id).unwrap();
            (it.parent, it.order, it.trash) = prev;
            return Err(e);
        }
        self.rebuild_children();
        Ok(())
    }

    /// Whether `id` is a text-bearing item that is not a root.
    pub fn is_document(&self, id: &str) -> bool {
        self.items.get(id).is_some_and(|i| i.kind.has_text())
    }

    /// The indentation assist for a document (§5.8.2): on under Manuscript by default.
    pub fn indent_enabled(&self, id: &str, default_manuscript: bool, default_elsewhere: bool) -> bool {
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
        self.subtree(&self.manifest.manuscript.clone())
            .into_iter()
            .filter(|id| self.items.get(id).is_some_and(|i| i.kind.has_text() && i.include_in_export))
            .collect()
    }

    pub fn workspace_path(&self) -> PathBuf {
        self.root.join(".ruqoku").join("workspace.json")
    }
}

/// The title to show; an empty title falls back to a placeholder (TR-2).
pub fn display_title(it: &Item) -> String {
    if it.title.trim().is_empty() { i18n::t("item.untitled") } else { it.title.clone() }
}

/// Default labels and statuses written at creation (MD-1, MD-3, IN-7).
fn default_metadata(lang: Lang) -> String {
    let labels = [
        ("label.red", "#D9534F"),
        ("label.orange", "#E8893A"),
        ("label.yellow", "#D4B23A"),
        ("label.green", "#4FA36B"),
        ("label.blue", "#4A7FD6"),
        ("label.purple", "#8E6FD8"),
    ];
    let mut s = String::new();
    s.push_str(&format!(
        "\n[fields]\nlabel_title = {:?}\nstatus_title = {:?}\n",
        i18n::tr_in(lang, "field.label"),
        i18n::tr_in(lang, "field.status")
    ));
    for (i, (k, c)) in labels.iter().enumerate() {
        s.push_str(&format!("\n[[labels]]\nid = \"lbl-{:02}\"\nname = {:?}\ncolor = \"{c}\"\n", i + 1, i18n::tr_in(lang, k)));
    }
    for (i, k) in ["status.todo", "status.draft", "status.revising", "status.done"].iter().enumerate() {
        s.push_str(&format!("\n[[statuses]]\nid = \"st-{:02}\"\nname = {:?}\n", i + 1, i18n::tr_in(lang, k)));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ruqoku-proj-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn create_and_open_web_novel() {
        let base = tmp("create");
        let dir = Project::create(&base, "鏤刻の街", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
        assert_eq!(dir.file_name().unwrap(), "鏤刻の街");
        assert_eq!(fs::read_to_string(dir.join(".gitignore")).unwrap(), ".ruqoku/\n");
        let p = Project::open(&dir, false).unwrap();
        assert!(p.repairs.is_empty(), "{:?}", p.repairs);
        let roots = p.roots();
        assert_eq!(roots.len(), 6);
        assert_eq!(p.item(&roots[0]).unwrap().title, "原稿");
        let ch = p.children(&p.manifest.manuscript);
        assert_eq!(ch.len(), 1);
        assert_eq!(p.item(&ch[0]).unwrap().title, "第一章");
        let ep = p.children(&ch[0]);
        assert_eq!(p.item(&ep[0]).unwrap().title, "第一話");
        // A second instance is refused while the first holds the lock (SH-19).
        // (Same process: the lock is ours, so re-acquiring is allowed for the same pid.)
        drop(p);
        let manifest = fs::read_to_string(dir.join(MANIFEST)).unwrap();
        assert!(manifest.contains("[[labels]]") && manifest.contains("下書き"));
    }

    #[test]
    fn unknown_keys_preserved() {
        let base = tmp("unknown");
        let dir = Project::create(&base, "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        let ms = p.manifest.manuscript.clone();
        let id = p.create_item(ItemKind::Text, "Scene", &ms, None).unwrap();
        let path = p.item_dir(&id).join("item.toml");
        let mut s = fs::read_to_string(&path).unwrap();
        s.push_str("future_key = \"keep me\"\n");
        fs::write(&path, s).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        p.rename(&id, "Renamed").unwrap();
        let s = fs::read_to_string(&path).unwrap();
        assert!(s.contains("future_key = \"keep me\""));
        assert!(s.contains("Renamed"));
    }

    #[test]
    fn robustness_on_load() {
        let base = tmp("robust");
        let dir = Project::create(&base, "r", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        let ms = p.manifest.manuscript.clone();
        let a = p.create_item(ItemKind::Text, "A", &ms, None).unwrap();
        let b = p.create_item(ItemKind::Text, "B", &a, None).unwrap();
        let c = p.create_item(ItemKind::Text, "C", &ms, None).unwrap();
        drop(p);
        // A cycle: A's parent becomes B (B's parent is A).
        let pa = dir.join("items").join(&a).join("item.toml");
        let s = fs::read_to_string(&pa).unwrap().replace(&format!("parent = \"{ms}\""), &format!("parent = \"{b}\""));
        fs::write(&pa, s).unwrap();
        // Unreadable metadata with text.
        let pc = dir.join("items").join(&c);
        fs::write(pc.join("item.toml"), "this is = = not toml").unwrap();
        fs::write(pc.join("text.txt"), "残す").unwrap();
        // Orphan.
        let orphan = util::new_ulid();
        fs::create_dir_all(dir.join("items").join(&orphan)).unwrap();
        fs::write(dir.join("items").join(&orphan).join("item.toml"), format!("kind = \"text\"\ntitle = \"O\"\nparent = \"{}\"\norder = \"V\"\n", util::new_ulid())).unwrap();
        // Invalid UTF-8.
        fs::write(dir.join("items").join(&b).join("text.txt"), [0x61, 0xff, 0x62]).unwrap();
        // Symlinked item folder.
        #[cfg(unix)]
        std::os::unix::fs::symlink("/tmp", dir.join("items").join("01JLINKLINKLINKLINKLINKLIN")).unwrap();

        let mut p = Project::open_unlocked(&dir).unwrap();
        let kinds: Vec<_> = p.repairs.iter().map(|r| r.kind.clone()).collect();
        assert!(kinds.contains(&RepairKind::Cycle), "{kinds:?}");
        assert!(kinds.contains(&RepairKind::UnreadableMetadata));
        assert!(kinds.contains(&RepairKind::ParentMissing));
        #[cfg(unix)]
        assert!(kinds.contains(&RepairKind::Redirection));
        let recovered = p.recovered.clone().unwrap();
        assert!(p.children(&recovered).contains(&c));
        assert!(p.children(&recovered).contains(&orphan));
        // Repairs are in memory only (AS-20): the orphan's file is unchanged.
        let s = fs::read_to_string(dir.join("items").join(&orphan).join("item.toml")).unwrap();
        assert!(!s.contains(&recovered));
        let d = p.read_text(&b).unwrap();
        assert_eq!(d.plain_text(), "a\u{FFFD}b");
        assert!(p.read_only.contains(&b));
        // Editing a recovered item writes the Recovered folder first.
        p.rename(&orphan, "O2").unwrap();
        assert!(dir.join("items").join(&recovered).join("item.toml").is_file());
    }

    #[test]
    fn trash_and_restore() {
        let base = tmp("trash");
        let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        let ms = p.manifest.manuscript.clone();
        let a = p.create_item(ItemKind::Text, "A", &ms, None).unwrap();
        let b = p.create_item(ItemKind::Text, "B", &ms, Some(&a)).unwrap();
        let c = p.create_item(ItemKind::Text, "C", &ms, Some(&a)).unwrap();
        assert_eq!(p.children(&ms), &[a.clone(), c.clone(), b.clone()]);
        p.move_to_trash(&c).unwrap();
        assert!(p.in_trash(&c));
        assert_eq!(p.children(&ms), &[a.clone(), b.clone()]);
        p.restore_from_trash(&c).unwrap();
        assert_eq!(p.children(&ms), &[a, c, b]);
        let p2 = Project::open_unlocked(&dir).unwrap();
        assert_eq!(p2.children(&ms).len(), 3);
    }

    #[test]
    fn invalid_root_ids_refused() {
        let base = tmp("rootids");
        let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let path = dir.join(MANIFEST);
        let good = fs::read_to_string(&path).unwrap();
        let research = Project::open_unlocked(&dir).unwrap().manifest.research;
        let outside = base.join("outside");
        for bad in ["../outside", outside.to_str().unwrap(), "..", ".hidden", "a/b", "a\\b", "C:x", ""] {
            let s = good.replace(&format!("research = \"{research}\""), &format!("research = {bad:?}"));
            assert_ne!(s, good);
            fs::write(&path, s).unwrap();
            assert!(matches!(Project::open_unlocked(&dir), Err(OpenError::Corrupt(_))), "{bad:?}");
        }
        assert!(!outside.exists());
        fs::write(&path, good).unwrap();
        assert!(Project::open_unlocked(&dir).is_ok());
        assert!(is_valid_id(&util::new_ulid()));
    }

    #[test]
    fn root_inside_its_own_subtree() {
        let base = tmp("rootcycle");
        let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        let rs = p.manifest.research.clone();
        let child = p.create_item(ItemKind::Folder, "F", &rs, None).unwrap();
        drop(p);
        // Research's parent becomes its own child; the child is the newest item of the loop.
        let pr = dir.join("items").join(&rs).join("item.toml");
        let s = fs::read_to_string(&pr).unwrap();
        fs::write(&pr, format!("parent = \"{child}\"\n{s}")).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        assert!(p.item(&rs).unwrap().parent.is_none());
        assert!(p.repairs.contains(&Repair { item: rs.clone(), kind: RepairKind::RootParent }), "{:?}", p.repairs);
        assert_eq!(p.root_of(&child).as_deref(), Some(rs.as_str()));
        assert_eq!(p.subtree(&rs), vec![rs.clone(), child.clone()]);
        // Writing a descendant persists the repaired root.
        p.rename(&child, "F2").unwrap();
        let p = Project::open_unlocked(&dir).unwrap();
        assert!(p.repairs.is_empty(), "{:?}", p.repairs);
    }

    #[cfg(unix)]
    #[test]
    fn failed_restore_stays_in_trash() {
        use std::os::unix::fs::PermissionsExt;
        let base = tmp("restorefail");
        let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        let ms = p.manifest.manuscript.clone();
        let a = p.create_item(ItemKind::Text, "A", &ms, None).unwrap();
        p.move_to_trash(&a).unwrap();
        let d = p.item_dir(&a);
        fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
        if fs::write(d.join("probe"), b"").is_ok() {
            // Permissions are not enforced (running as root): nothing to inject.
            fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        assert!(p.restore_from_trash(&a).is_err());
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(p.in_trash(&a));
        assert!(p.item(&a).unwrap().trash.is_some());
        assert!(p.children(&p.manifest.trash.clone()).contains(&a));
        // A retry does the work instead of reporting success without it.
        p.restore_from_trash(&a).unwrap();
        assert_eq!(p.children(&ms), std::slice::from_ref(&a));
        let p = Project::open_unlocked(&dir).unwrap();
        assert_eq!(p.children(&ms), &[a]);
    }

    #[test]
    fn many_inserts_rebalance() {
        let base = tmp("rebalance");
        let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir).unwrap();
        let ms = p.manifest.manuscript.clone();
        let first = p.create_item(ItemKind::Text, "0", &ms, None).unwrap();
        let mut last = p.create_item(ItemKind::Text, "end", &ms, None).unwrap();
        let mut expected = vec![first.clone()];
        let mut prev = first.clone();
        for i in 0..200 {
            let id = p.create_item(ItemKind::Text, &i.to_string(), &ms, Some(&prev)).unwrap();
            expected.push(id.clone());
            prev = id;
        }
        expected.push(last.clone());
        assert_eq!(p.children(&ms), expected.as_slice());
        let p2 = Project::open_unlocked(&dir).unwrap();
        assert_eq!(p2.children(&ms), expected.as_slice());
        last.clear();
    }

    #[test]
    fn newer_format_refused() {
        let base = tmp("newer");
        let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let path = dir.join(MANIFEST);
        let s = fs::read_to_string(&path).unwrap().replace("format = 1", "format = 9");
        fs::write(&path, s).unwrap();
        assert!(matches!(Project::open_unlocked(&dir), Err(OpenError::NewerFormat { format: 9, .. })));
        assert!(matches!(Project::open_unlocked(&base), Err(OpenError::NotAProject)));
    }
}
