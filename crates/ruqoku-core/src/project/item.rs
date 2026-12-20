use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use toml_edit::{Array, DocumentMut, InlineTable, Item as TItem, Table, Value, value};

use super::custom::{CustomField, CustomFieldKind, CustomScalar, CustomValue};

use crate::i18n::Lang;
use crate::images::ImageFormat;
use crate::order;
use crate::targets::DocumentTarget;
use crate::timestamp::Timestamp;
use crate::util;
use crate::web::WebUrl;

/// A stable, project-local key for links, independent of the item's path.
/// Also safe as a single component for the item's supplementary files.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(Arc<str>);

impl ItemId {
    /// An ephemeral key for detached documents (previews, tests). Persistent
    /// items get a name from their project's own namespace.
    pub fn generate() -> ItemId {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        ItemId(format!("draft-{}", NEXT.fetch_add(1, Ordering::Relaxed)).into())
    }

    pub(super) fn numbered(kind: ItemKind, number: u64) -> ItemId {
        let prefix = match kind {
            ItemKind::Root => "root",
            ItemKind::Folder => "folder",
            ItemKind::Text => "document",
            ItemKind::Image => "image",
            ItemKind::Webpage => "page",
            ItemKind::Pdf => "pdf",
        };
        ItemId(format!("{prefix}-{number}").into())
    }

    /// `s` as an ID, if it can name an item folder: one plain path component
    /// that the loader would read back.
    pub fn parse(s: &str) -> Option<ItemId> {
        plain_name(s).then(|| ItemId(s.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `s` is one plain path component that is not hidden.
fn plain_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('.')
        && !s.chars().any(|c| matches!(c, '/' | '\\' | ':') || c.is_control())
}

impl AsRef<std::path::Path> for ItemId {
    fn as_ref(&self) -> &std::path::Path {
        std::path::Path::new(&*self.0)
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

impl Serialize for ItemId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ItemId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        ItemId::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("not an item ID: {s:?}")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Root,
    Folder,
    Text,
    Image,
    Webpage,
    Pdf,
}

/// The extra folders supplied by the Web novel template. Their identity
/// survives a rename, a different default sheet and a change in tree order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootRole {
    Characters,
    World,
    Plot,
}

impl ItemKind {
    pub fn has_text(self) -> bool {
        matches!(self, ItemKind::Folder | ItemKind::Text)
    }
    pub fn can_have_children(self) -> bool {
        matches!(self, ItemKind::Root | ItemKind::Folder | ItemKind::Text)
    }
    pub fn is_reference(self) -> bool {
        matches!(self, ItemKind::Image | ItemKind::Webpage | ItemKind::Pdf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndentAssist {
    #[default]
    Default,
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashInfo {
    pub from_parent: ItemId,
    pub from_order: String,
    /// None when the file names no moment; what it holds is kept.
    pub deleted: Option<Timestamp>,
}

/// A plain file name inside the item's own folder: one path
/// component, not hidden, not empty. Holding one means the name was checked.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetName(String);

impl AssetName {
    pub fn parse(s: &str) -> Option<AssetName> {
        plain_name(s).then(|| AssetName(s.to_string()))
    }

    /// The name a picture copied into the project is kept under.
    pub(super) fn copied(format: ImageFormat) -> AssetName {
        AssetName(format!("asset.{}", format.extension()))
    }

    /// The name the `n`th picture of a saved page is kept under in its
    /// `assets/`: a plain number, whatever the page called it.
    pub(crate) fn numbered(n: usize, format: ImageFormat) -> AssetName {
        AssetName(format!("{n:03}.{}", format.extension()))
    }

    /// Whether this is a name [`AssetName::numbered`] gives, so that a new
    /// saved copy replaces only pictures an earlier one left.
    pub(crate) fn is_numbered(&self) -> bool {
        let (n, ext) = self.0.split_once('.').unwrap_or_default();
        n.len() >= 3
            && n.bytes().all(|b| b.is_ascii_digit())
            && !ext.is_empty()
            && ext.bytes().all(|b| b.is_ascii_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where an image item's picture is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageRef {
    /// A copy in the item's own folder.
    File(AssetName),
    /// A file outside the project, by its absolute path.
    Link(PathBuf),
}

impl ImageRef {
    /// The `[image]` table's reference. A `file` that is not a plain name,
    /// or a `link` that is not absolute, is none.
    fn from_toml(t: &dyn toml_edit::TableLike) -> Option<ImageRef> {
        match t.get("file") {
            Some(file) => AssetName::parse(file.as_str()?).map(ImageRef::File),
            None => {
                let link = PathBuf::from(t.get("link")?.as_str()?);
                link.is_absolute().then_some(ImageRef::Link(link))
            }
        }
    }
}

/// A web-page item's `[webpage]` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebPageRef {
    /// The page's address; none when the file's is not an absolute `http`
    /// or `https` one, and the item then has no address to use.
    pub url: Option<WebUrl>,
    /// The title the page gave when it was last fetched.
    pub page_title: Option<String>,
    /// When the saved copy in `page.html` was made.
    pub captured: Option<Timestamp>,
    /// The item holds the address only, with no saved copy.
    pub bookmark_only: bool,
}

impl WebPageRef {
    /// A page not fetched yet.
    pub fn bookmark(url: WebUrl) -> WebPageRef {
        WebPageRef { url: Some(url), page_title: None, captured: None, bookmark_only: true }
    }

    fn from_toml(t: &dyn toml_edit::TableLike) -> WebPageRef {
        let captured = Timestamp::from_toml(t.get("captured"));
        WebPageRef {
            url: t.get("url").and_then(|v| v.as_str()).and_then(WebUrl::parse),
            page_title: t.get("page_title").and_then(|v| v.as_str()).map(str::to_string),
            captured,
            bookmark_only: t.get("bookmark_only").and_then(|v| v.as_bool()).unwrap_or(captured.is_none()),
        }
    }

    /// Writes the table's known keys into `tbl`, keeping the rest.
    /// An address that could not be read is left as it was.
    fn write(&self, tbl: &mut Table) {
        if let Some(url) = &self.url {
            tbl["url"] = value(url.as_str());
        }
        match &self.page_title {
            Some(t) => tbl["page_title"] = value(t),
            None => {
                tbl.remove("page_title");
            }
        }
        match self.captured {
            Some(at) => tbl["captured"] = at.to_toml(),
            None => {
                tbl.remove("captured");
            }
        }
        tbl["bookmark_only"] = value(self.bookmark_only);
    }
}

/// What a document says about the names it stands for, when it is a name
/// page: its title is always one. Kept whatever the item's kind or place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PageNames {
    /// The writer switched the page off: it is no name page wherever it is.
    pub off: bool,
    /// How the title reads.
    pub reading: Option<String>,
    /// The title's reading is written over it as ruby in the prose.
    pub ruby: bool,
    pub aliases: Vec<Alias>,
}

/// Another name a page stands for, with how it reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Alias {
    pub text: String,
    pub reading: Option<String>,
    /// The reading is written over the alias as ruby in the prose.
    pub ruby: bool,
}

impl PageNames {
    /// Trims the reading and every alias and its reading, then drops those
    /// left empty and each alias written before.
    pub fn tidy(self) -> PageNames {
        let mut aliases: Vec<Alias> = Vec::with_capacity(self.aliases.len());
        for a in self.aliases {
            let text = a.text.trim();
            if !text.is_empty() && !aliases.iter().any(|b| b.text == text) {
                aliases.push(Alias { text: text.to_string(), reading: trimmed(a.reading), ruby: a.ruby });
            }
        }
        PageNames { off: self.off, reading: trimmed(self.reading), ruby: self.ruby, aliases }
    }

    fn from_toml(t: &dyn toml_edit::TableLike) -> PageNames {
        let ruby = |t: &dyn toml_edit::TableLike| t.get("ruby").and_then(|v| v.as_bool()).unwrap_or(false);
        let alias = |t: &dyn toml_edit::TableLike| {
            let text = t.get("text")?.as_str()?.to_string();
            let reading = t.get("reading").and_then(|v| v.as_str()).map(str::to_string);
            Some(Alias { text, reading, ruby: ruby(t) })
        };
        let aliases = match t.get("aliases") {
            Some(TItem::ArrayOfTables(a)) => a.iter().filter_map(|t| alias(t)).collect(),
            Some(v) => v
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| match v {
                    toml_edit::Value::String(s) => Some(Alias { text: s.value().clone(), ..Alias::default() }),
                    toml_edit::Value::InlineTable(t) => alias(t),
                    _ => None,
                })
                .collect(),
            None => Vec::new(),
        };
        PageNames {
            off: t.get("off").and_then(|v| v.as_bool()).unwrap_or(false),
            reading: t.get("reading").and_then(|v| v.as_str()).map(str::to_string),
            ruby: ruby(t),
            aliases,
        }
        .tidy()
    }

    fn write(&self, d: &mut DocumentMut) {
        let mut tbl = d.get("names").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
        if self.off {
            tbl["off"] = value(true);
        } else {
            tbl.remove("off");
        }
        match &self.reading {
            Some(r) => tbl["reading"] = value(r),
            None => {
                tbl.remove("reading");
            }
        }
        if self.ruby {
            tbl["ruby"] = value(true);
        } else {
            tbl.remove("ruby");
        }
        if self.aliases.is_empty() {
            tbl.remove("aliases");
        } else {
            let aliases: toml_edit::Array = self
                .aliases
                .iter()
                .map(|a| {
                    let mut t = toml_edit::InlineTable::new();
                    t.insert("text", a.text.as_str().into());
                    if let Some(r) = &a.reading {
                        t.insert("reading", r.as_str().into());
                    }
                    if a.ruby {
                        t.insert("ruby", true.into());
                    }
                    toml_edit::Value::InlineTable(t)
                })
                .collect();
            tbl["aliases"] = value(aliases);
        }
        if tbl.is_empty() {
            d.remove("names");
        } else {
            d["names"] = TItem::Table(tbl);
        }
    }
}

fn trimmed(s: Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// A finite freeform card position `(x, y)` in board logical pixels.
/// Rejects NaN and infinities, and normalises `-0.0` to `0.0`.
#[derive(Clone, Copy, Debug)]
pub struct CardPos {
    x: f64,
    y: f64,
}

impl CardPos {
    pub fn new(x: f64, y: f64) -> Option<Self> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some(CardPos {
            x: if x == 0.0 { 0.0 } else { x },
            y: if y == 0.0 { 0.0 } else { y },
        })
    }

    pub fn from_f32(x: f32, y: f32) -> Option<Self> {
        Self::new(f64::from(x), f64::from(y))
    }

    pub fn x(self) -> f64 {
        self.x
    }

    pub fn y(self) -> f64 {
        self.y
    }

    pub fn x_f32(self) -> f32 {
        self.x as f32
    }

    pub fn y_f32(self) -> f32 {
        self.y as f32
    }
}

impl PartialEq for CardPos {
    fn eq(&self, other: &Self) -> bool {
        self.x.to_bits() == other.x.to_bits() && self.y.to_bits() == other.y.to_bits()
    }
}

impl Eq for CardPos {}

/// A directional arrow on one Freeform board, stored on its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardLink {
    pub to: ItemId,
    pub label: String,
}

impl CardLink {
    pub(super) fn new(to: ItemId, label: &str) -> Self {
        Self { to, label: label.trim().replace(['\r', '\n'], " ") }
    }
}

/// A card can have arrows before it has been moved to a pinned position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardBoard {
    pub pos: Option<CardPos>,
    pub links: Vec<CardLink>,
}

impl CardBoard {
    pub(super) fn is_empty(&self) -> bool {
        self.pos.is_none() && self.links.is_empty()
    }
}

/// One item of the tree. Only the project store changes items, so that
/// every change is written and can be undone.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub kind: ItemKind,
    pub title: String,
    pub parent: Option<ItemId>,
    pub order: String,
    /// Top-level display order after the first reorder. Older projects used
    /// `order` only among the extra roots, not between those and the fixed ones.
    pub(super) root_position: Option<usize>,
    pub root_role: Option<RootRole>,
    /// An optional icon name. A newer app's unknown choice is kept intact.
    pub icon: Option<String>,
    pub portraits: bool,
    /// None when the file names no moment; what it holds is kept.
    pub created: Option<Timestamp>,
    pub include_in_export: bool,
    pub indent_assist: IndentAssist,
    /// The text can't change, by the writer's choice, until they unlock it.
    pub locked: bool,
    pub mode_lock: Option<super::WritingMode>,
    /// A label of the manifest, by ID.
    pub label: Option<String>,
    /// A status of the manifest, by ID.
    pub status: Option<String>,
    /// Keywords of the manifest, by ID.
    pub keywords: Vec<String>,
    /// Per-document character target.
    pub target: Option<DocumentTarget>,
    pub defaults: super::DocumentDefaults,
    /// Custom field values keyed by field ID.
    pub custom: BTreeMap<String, CustomScalar>,
    /// Freeform layout and outgoing arrows by container or collection key.
    pub card_boards: BTreeMap<String, CardBoard>,
    /// The documents below this root or folder are name pages, which the
    /// prose is checked for. Kept on any item; only a root's or folder's
    /// counts.
    pub recognise_names: bool,
    pub names: PageNames,
    pub trash: Option<TrashInfo>,
    /// An image item's picture; none for other kinds, and for an image item
    /// whose reference cannot be used, which shows as missing.
    pub image: Option<ImageRef>,
    /// A web-page item's address and saved copy; none for other kinds, and
    /// for a web-page item with no `[webpage]` table.
    pub webpage: Option<WebPageRef>,
    pub(super) toml: DocumentMut,
    /// Exists in memory only: new, or recreated or recovered on load, and not
    /// yet queued for writing.
    pub memory_only: bool,
}

impl Item {
    pub(super) fn new(id: ItemId, kind: ItemKind, title: &str, parent: Option<ItemId>, order: String) -> Item {
        Item {
            id,
            kind,
            title: title.to_string(),
            parent,
            order,
            root_position: None,
            root_role: None,
            icon: None,
            portraits: false,
            created: Some(Timestamp::now()),
            include_in_export: true,
            indent_assist: IndentAssist::Default,
            locked: false,
            mode_lock: None,
            label: None,
            status: None,
            keywords: Vec::new(),
            target: None,
            defaults: Default::default(),
            custom: BTreeMap::new(),
            card_boards: BTreeMap::new(),
            recognise_names: false,
            names: PageNames::default(),
            trash: None,
            image: None,
            webpage: None,
            toml: DocumentMut::new(),
            memory_only: true,
        }
    }

    /// Projects the stored scalar for `field` into a typed [`CustomValue`].
    pub fn custom_value(&self, field: &CustomField) -> Option<CustomValue> {
        let scalar = self.custom.get(&field.id)?;
        match (&field.kind, scalar) {
            (CustomFieldKind::Text, CustomScalar::Str(s)) if !s.is_empty() => Some(CustomValue::Text(s.clone())),
            (CustomFieldKind::Number, CustomScalar::Number(n)) => Some(CustomValue::Number(*n)),
            (CustomFieldKind::Date, CustomScalar::Date(d)) => Some(CustomValue::Date(*d)),
            (CustomFieldKind::Checkbox, CustomScalar::Bool(b)) => Some(CustomValue::Checkbox(*b)),
            (CustomFieldKind::Choice(opts), CustomScalar::Str(opt_id)) if opts.iter().any(|o| o.id == *opt_id) => {
                Some(CustomValue::Choice(opt_id.clone()))
            }
            _ => None,
        }
    }

    /// The value a writer sees, rather than a choice ID. A checked tag
    /// reads as its name and an unchecked one contributes no text.
    pub fn custom_value_text(&self, field: &CustomField) -> Option<String> {
        match self.custom_value(field)? {
            CustomValue::Text(text) => Some(text),
            CustomValue::Number(n) => Some(n.format_plain()),
            CustomValue::Date(day) => Some(crate::timestamp::format_day(day)),
            CustomValue::Choice(id) => Some(field.option(&id)?.name.clone()),
            CustomValue::Checkbox(checked) => checked.then(|| field.name.clone()),
        }
    }

    pub fn card_position(&self, board: &str) -> Option<CardPos> {
        self.card_boards.get(board)?.pos
    }

    pub fn card_link(&self, board: &str, to: &ItemId) -> Option<&CardLink> {
        self.card_boards.get(board)?.links.iter().find(|link| &link.to == to)
    }

    pub(super) fn set_card_link(&mut self, board: &str, to: &ItemId, label: Option<&str>) {
        if let Some(label) = label {
            let data = self.card_boards.entry(board.to_string()).or_default();
            let next = CardLink::new(to.clone(), label);
            if let Some(old) = data.links.iter_mut().find(|link| &link.to == to) {
                *old = next;
            } else {
                data.links.push(next);
            }
        } else if let Some(data) = self.card_boards.get_mut(board) {
            data.links.retain(|link| &link.to != to);
            if data.is_empty() {
                self.card_boards.remove(board);
            }
        }
    }

    pub(super) fn to_toml(&self) -> String {
        self.to_document().to_string()
    }

    pub(super) fn to_document(&self) -> DocumentMut {
        let mut d = self.toml.clone();
        self.defaults.write(&mut d);
        d["id"] = value(self.id.as_str());
        d["kind"] = value(util::name_of(&self.kind));
        d["title"] = value(&self.title);
        set_opt(&mut d, "parent", self.parent.as_ref().map(ItemId::as_str));
        d["order"] = value(&self.order);
        if let Some(position) = self.root_position {
            d["root_position"] = value(position as i64);
        } else {
            d.remove("root_position");
        }
        if let Some(role) = self.root_role {
            d["root_role"] = value(util::name_of(&role));
        }
        set_opt(&mut d, "icon", self.icon.as_deref());
        if self.portraits || self.root_role == Some(RootRole::Characters) {
            d["portraits"] = value(self.portraits);
        } else {
            d.remove("portraits");
        }
        if let Some(t) = self.created {
            d["created"] = t.to_toml();
        }
        d["include_in_export"] = value(self.include_in_export);
        set_opt(&mut d, "label", self.label.as_deref());
        set_opt(&mut d, "status", self.status.as_deref());
        if self.keywords.is_empty() {
            d.remove("keywords");
        } else {
            d["keywords"] = value(self.keywords.iter().map(String::as_str).collect::<toml_edit::Array>());
        }
        if self.kind.has_text() {
            d["indent_assist"] = value(util::name_of(&self.indent_assist));
        }
        if let Some(mode) = self.mode_lock {
            d["mode_lock"] = value(util::name_of(&mode));
        } else {
            d.remove("mode_lock");
        }
        if self.locked {
            d["locked"] = value(true);
        } else {
            d.remove("locked");
        }
        match self.target {
            Some(t) => {
                let mut tbl = d.get("target").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
                tbl["chars"] = value(t.chars() as i64);
                match t.max_chars() {
                    Some(m) => tbl["max_chars"] = value(m as i64),
                    None => {
                        tbl.remove("max_chars");
                    }
                }
                d["target"] = TItem::Table(tbl);
            }
            None => {
                d.remove("target");
            }
        }
        let mut tbl = d.get("custom").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
        let removed: Vec<String> = tbl
            .iter()
            .filter(|(k, v)| CustomScalar::from_toml(v).is_some() && !self.custom.contains_key(*k))
            .map(|(k, _)| k.to_string())
            .collect();
        for k in removed {
            tbl.remove(&k);
        }
        for (k, v) in &self.custom {
            tbl[k.as_str()] = v.to_toml();
        }
        if tbl.is_empty() {
            d.remove("custom");
        } else {
            d["custom"] = TItem::Table(tbl);
        }
        write_card_boards(&mut d, &self.id, &self.card_boards);
        if self.recognise_names {
            d["recognise_names"] = value(true);
        } else {
            d.remove("recognise_names");
        }
        self.names.write(&mut d);
        match &self.trash {
            Some(t) => {
                let mut tbl = d.get("trash").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
                tbl["from_parent"] = value(t.from_parent.as_str());
                tbl["from_order"] = value(&t.from_order);
                if let Some(at) = t.deleted {
                    tbl["deleted"] = at.to_toml();
                }
                d["trash"] = TItem::Table(tbl);
            }
            None => {
                d.remove("trash");
            }
        }
        if let Some(r) = &self.image {
            let mut tbl = d.get("image").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
            let (key, other, at) = match r {
                ImageRef::File(name) => ("file", "link", name.as_str().to_string()),
                ImageRef::Link(path) => ("link", "file", path.to_string_lossy().into_owned()),
            };
            tbl[key] = value(at);
            tbl.remove(other);
            d["image"] = TItem::Table(tbl);
        }
        if let Some(w) = &self.webpage {
            let mut tbl = d.get("webpage").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
            w.write(&mut tbl);
            d["webpage"] = TItem::Table(tbl);
        }
        d
    }

    pub(super) fn from_toml(id: ItemId, s: &str) -> Result<Item, String> {
        let d = DocumentMut::from_str(s).map_err(|e| e.to_string())?;
        Self::from_document(id, d)
    }

    pub(super) fn from_document(id: ItemId, d: DocumentMut) -> Result<Item, String> {
        let kind = d
            .get("kind")
            .and_then(|v| v.as_str())
            .and_then(util::from_name::<ItemKind>)
            .ok_or("missing or unknown kind")?;
        let str_of = |k: &str| d.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let trash = d.get("trash").and_then(|t| t.as_table_like()).and_then(|t| {
            Some(TrashInfo {
                from_parent: ItemId::parse(t.get("from_parent")?.as_str()?)?,
                from_order: t.get("from_order").and_then(|v| v.as_str()).unwrap_or("V").to_string(),
                deleted: Timestamp::from_toml(t.get("deleted")),
            })
        });
        let order = str_of("order").filter(|o| order::is_valid(o)).unwrap_or_else(|| "V".to_string());
        let keywords = d
            .get("keywords")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let target = d.get("target").and_then(|t| t.as_table_like()).and_then(|t| {
            let chars = t.get("chars").and_then(|v| v.as_integer()).and_then(|n| usize::try_from(n).ok())?;
            let max_chars = t.get("max_chars").and_then(|v| v.as_integer()).and_then(|n| usize::try_from(n).ok());
            DocumentTarget::new(chars, max_chars)
        });
        let mut custom = BTreeMap::new();
        if let Some(tbl) = d.get("custom").and_then(|t| t.as_table_like()) {
            for (k, v) in tbl.iter() {
                if let Some(scalar) = CustomScalar::from_toml(v) {
                    custom.insert(k.to_string(), scalar);
                }
            }
        }
        let image = match kind {
            ItemKind::Image => d.get("image").and_then(|t| t.as_table_like()).and_then(ImageRef::from_toml),
            _ => None,
        };
        let webpage = match kind {
            ItemKind::Webpage => d.get("webpage").and_then(|t| t.as_table_like()).map(WebPageRef::from_toml),
            _ => None,
        };
        let mut card_boards = BTreeMap::new();
        if let Some(card_tbl) = d.get("card").and_then(|t| t.as_table_like()) {
            for (k, v) in card_tbl.iter() {
                if let Some(tbl) = v.as_table_like() {
                    let board = parse_card_board(tbl, &id);
                    if !board.is_empty() {
                        card_boards.insert(k.to_string(), board);
                    }
                }
            }
        }
        let root_role = d.get("root_role").and_then(|v| v.as_str()).and_then(util::from_name);
        Ok(Item {
            id,
            kind,
            title: str_of("title").unwrap_or_default(),
            parent: str_of("parent").as_deref().and_then(ItemId::parse),
            order,
            root_position: d.get("root_position").and_then(|v| usize::try_from(v.as_integer()?).ok()),
            root_role,
            icon: str_of("icon"),
            portraits: d.get("portraits").and_then(|v| v.as_bool()).unwrap_or(root_role == Some(RootRole::Characters)),
            created: Timestamp::from_toml(d.get("created")),
            include_in_export: d.get("include_in_export").and_then(|v| v.as_bool()).unwrap_or(true),
            indent_assist: str_of("indent_assist").as_deref().and_then(util::from_name).unwrap_or_default(),
            locked: d.get("locked").and_then(|v| v.as_bool()).unwrap_or(false),
            mode_lock: str_of("mode_lock").as_deref().and_then(util::from_name),
            label: str_of("label"),
            status: str_of("status"),
            keywords,
            target,
            defaults: super::DocumentDefaults::read(&d),
            custom,
            card_boards,
            recognise_names: d.get("recognise_names").and_then(|v| v.as_bool()).unwrap_or(false),
            names: d.get("names").and_then(|t| t.as_table_like()).map(PageNames::from_toml).unwrap_or_default(),
            trash,
            image,
            webpage,
            toml: d,
            memory_only: false,
        })
    }
}

/// The title to show; an empty title falls back to a placeholder.
pub fn display_title(it: &Item, lang: Lang) -> String {
    if it.title.trim().is_empty() { lang.t("item.untitled") } else { it.title.clone() }
}

fn set_opt(d: &mut DocumentMut, key: &str, v: Option<&str>) {
    match v {
        Some(v) => d[key] = value(v),
        None => {
            d.remove(key);
        }
    }
}

fn parse_card_coord(v: &TItem) -> Option<f64> {
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64))
}

fn parse_card_pos(tbl: &dyn toml_edit::TableLike) -> Option<CardPos> {
    let x = parse_card_coord(tbl.get("x")?)?;
    let y = parse_card_coord(tbl.get("y")?)?;
    CardPos::new(x, y)
}

fn parse_card_board(tbl: &dyn toml_edit::TableLike, owner: &ItemId) -> CardBoard {
    let mut seen = BTreeSet::new();
    let mut links = Vec::new();
    if let Some(array) = tbl.get("links").and_then(TItem::as_array) {
        for entry in array.iter().filter_map(Value::as_inline_table) {
            let Some(to) = entry.get("to").and_then(Value::as_str).and_then(ItemId::parse) else { continue };
            if to != *owner && seen.insert(to.clone()) {
                let label = entry.get("label").and_then(Value::as_str).unwrap_or_default();
                links.push(CardLink::new(to, label));
            }
        }
    }
    CardBoard { pos: parse_card_pos(tbl), links }
}

fn write_card_boards(d: &mut DocumentMut, owner: &ItemId, boards: &BTreeMap<String, CardBoard>) {
    let Some(mut tbl) =
        d.get("card").cloned().and_then(|t| t.into_table().ok()).or_else(|| (!boards.is_empty()).then(Table::new))
    else {
        return;
    };
    let keys: BTreeSet<_> = tbl.iter().map(|(k, _)| k.to_owned()).chain(boards.keys().cloned()).collect();
    let empty = CardBoard::default();
    for k in keys {
        let board = boards.get(&k).unwrap_or(&empty);
        let previous = tbl.get(&k).and_then(TItem::as_table_like)
            .map(|sub| parse_card_board(sub, owner)).unwrap_or_default();
        if previous == *board {
            continue;
        }
        let mut sub = tbl.get(&k).cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
        if previous.pos != board.pos {
            if let Some(pos) = board.pos {
                sub["x"] = value(pos.x());
                sub["y"] = value(pos.y());
            } else {
                sub.remove("x");
                sub.remove("y");
            }
        }
        if previous.links != board.links {
            write_card_links(&mut sub, &board.links);
        }
        if sub.is_empty() {
            tbl.remove(&k);
        } else {
            tbl[&k] = TItem::Table(sub);
        }
    }
    if tbl.is_empty() {
        d.remove("card");
    } else {
        let all_tables = tbl.iter().all(|(_, v)| v.is_table());
        tbl.set_implicit(all_tables);
        d["card"] = TItem::Table(tbl);
    }
}

fn write_card_links(sub: &mut Table, links: &[CardLink]) {
    let old = sub.remove("links");
    if links.is_empty() {
        return;
    }
    // Preserve unknown attributes on surviving arrows, just as we preserve
    // unknown settings alongside x and y on the board.
    let mut by_target = BTreeMap::new();
    if let Some(array) = old.as_ref().and_then(TItem::as_array) {
        for entry in array.iter().filter_map(Value::as_inline_table) {
            if let Some(id) = entry.get("to").and_then(Value::as_str) {
                by_target.entry(id).or_insert(entry);
            }
        }
    }
    let mut array = Array::new();
    for link in links {
        let mut entry = by_target.get(link.to.as_str()).copied().cloned().unwrap_or_else(InlineTable::new);
        entry.insert("to", Value::from(link.to.as_str()));
        if link.label.is_empty() {
            entry.remove("label");
        } else {
            entry.insert("label", Value::from(link.label.as_str()));
        }
        array.push(entry);
    }
    sub["links"] = value(array);
}
