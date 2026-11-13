//! Items and their `item.toml` (§3.2, §19.5).

use std::str::FromStr;

use toml_edit::{DocumentMut, Item as TItem, Table, value};

use crate::i18n;
use crate::order;
use crate::util;

pub type ItemId = String;

/// Whether `id` can name an item folder: one plain path component that the
/// loader would read back (SP-6). IDs are ULIDs (PF-4), but an item loads under
/// whatever its folder is called (PF-16), so only confinement is checked here.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && !id.starts_with('.')
        && !id.chars().any(|c| matches!(c, '/' | '\\' | ':') || c.is_control())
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
    fn parse(s: &str) -> Self {
        match s {
            "on" => IndentAssist::On,
            "off" => IndentAssist::Off,
            _ => IndentAssist::Default,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashInfo {
    pub from_parent: ItemId,
    pub from_order: String,
    pub deleted: String,
}

/// One item of the tree (§19.5). Only the project store changes items, so that
/// every change is written and can be undone (TR-11).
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
    /// A label of the manifest, by ID (MD-1).
    pub label: Option<String>,
    /// A status of the manifest, by ID (MD-3).
    pub status: Option<String>,
    /// Keywords of the manifest, by ID (MD-4).
    pub keywords: Vec<String>,
    pub trash: Option<TrashInfo>,
    /// The file as read, so that unknown keys survive a rewrite (PF-8).
    pub(super) toml: DocumentMut,
    /// Exists in memory only: new, or recreated or recovered on load, and not
    /// yet queued for writing (AS-20).
    pub memory_only: bool,
}

impl Item {
    pub(super) fn new(kind: ItemKind, title: &str, parent: Option<ItemId>, order: String) -> Item {
        Item {
            id: util::new_ulid(),
            kind,
            title: title.to_string(),
            parent,
            order,
            created: util::now_rfc3339(),
            include_in_export: true,
            indent_assist: IndentAssist::Default,
            label: None,
            status: None,
            keywords: Vec::new(),
            trash: None,
            toml: DocumentMut::new(),
            memory_only: true,
        }
    }

    pub(super) fn to_toml(&self) -> String {
        let mut d = self.toml.clone();
        d["id"] = value(&self.id);
        d["kind"] = value(self.kind.as_str());
        d["title"] = value(&self.title);
        set_opt(&mut d, "parent", self.parent.as_deref());
        d["order"] = value(&self.order);
        d["created"] = datetime_value(&self.created);
        d["include_in_export"] = value(self.include_in_export);
        set_opt(&mut d, "label", self.label.as_deref());
        set_opt(&mut d, "status", self.status.as_deref());
        if self.keywords.is_empty() {
            d.remove("keywords");
        } else {
            d["keywords"] = value(self.keywords.iter().map(String::as_str).collect::<toml_edit::Array>());
        }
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

    pub(super) fn from_toml(folder_id: &str, s: &str) -> Result<Item, String> {
        let d = DocumentMut::from_str(s).map_err(|e| e.to_string())?;
        let kind = d.get("kind").and_then(|v| v.as_str()).and_then(ItemKind::parse).ok_or("missing or unknown kind")?;
        let str_of = |k: &str| d.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let trash = d.get("trash").and_then(|t| t.as_table_like()).and_then(|t| {
            Some(TrashInfo {
                from_parent: t.get("from_parent")?.as_str()?.to_string(),
                from_order: t.get("from_order").and_then(|v| v.as_str()).unwrap_or("V").to_string(),
                deleted: datetime_of(t.get("deleted")).unwrap_or_default(),
            })
        });
        let order = str_of("order").filter(|o| order::is_valid(o)).unwrap_or_else(|| "V".to_string());
        let keywords = d
            .get("keywords")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        Ok(Item {
            // PF-16: an item is loaded under its folder name.
            id: folder_id.to_string(),
            kind,
            title: str_of("title").unwrap_or_default(),
            parent: str_of("parent"),
            order,
            created: datetime_of(d.get("created")).unwrap_or_else(util::now_rfc3339),
            include_in_export: d.get("include_in_export").and_then(|v| v.as_bool()).unwrap_or(true),
            indent_assist: IndentAssist::parse(str_of("indent_assist").as_deref().unwrap_or("")),
            label: str_of("label"),
            status: str_of("status"),
            keywords,
            trash,
            toml: d,
            memory_only: false,
        })
    }
}

/// The title to show; an empty title falls back to a placeholder (TR-2).
pub fn display_title(it: &Item) -> String {
    if it.title.trim().is_empty() { i18n::t("item.untitled") } else { it.title.clone() }
}

fn set_opt(d: &mut DocumentMut, key: &str, v: Option<&str>) {
    match v {
        Some(v) => d[key] = value(v),
        None => {
            d.remove(key);
        }
    }
}

/// A TOML date-time where `s` is one, a string otherwise.
pub(super) fn datetime_value(s: &str) -> TItem {
    match toml_edit::Datetime::from_str(s) {
        Ok(dt) => value(dt),
        Err(_) => value(s),
    }
}

pub(super) fn datetime_of(item: Option<&TItem>) -> Option<String> {
    let v = item?;
    v.as_datetime().map(|x| x.to_string()).or_else(|| v.as_str().map(str::to_string))
}
