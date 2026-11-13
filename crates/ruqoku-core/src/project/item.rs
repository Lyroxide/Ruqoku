//! Items and their `item.toml` (§3.2, §19.5).

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use toml_edit::{DocumentMut, Item as TItem, value};

use crate::i18n::Lang;
use crate::order;
use crate::timestamp::Timestamp;
use crate::util;

/// An item's ID: the name of its folder under `items/`, and how every other
/// file refers to the item (PF-4). Items Ruqoku creates get a ULID, but an
/// item loads under whatever its folder is called (PF-16), so any name that
/// is one plain path component is an ID (SP-6). Holding one means the name
/// was checked: it can be joined to a path and written. Cheap to clone.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(Arc<str>);

impl ItemId {
    /// A new ID for a new item (PF-4).
    pub fn generate() -> ItemId {
        ItemId(util::new_ulid().into())
    }

    /// `s` as an ID, if it can name an item folder: one plain path component
    /// that the loader would read back (SP-6).
    pub fn parse(s: &str) -> Option<ItemId> {
        let ok = !s.is_empty()
            && s.len() <= 255
            && !s.starts_with('.')
            && !s.chars().any(|c| matches!(c, '/' | '\\' | ':') || c.is_control());
        ok.then(|| ItemId(s.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The folder name, to join to the `items/` folder.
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
}

impl ItemKind {
    pub fn has_text(self) -> bool {
        matches!(self, ItemKind::Folder | ItemKind::Text)
    }
    pub fn can_have_children(self) -> bool {
        matches!(self, ItemKind::Root | ItemKind::Folder | ItemKind::Text)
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
    /// None when the file names no moment; what it holds is kept (PF-8).
    pub deleted: Option<Timestamp>,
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
    /// None when the file names no moment; what it holds is kept (PF-8).
    pub created: Option<Timestamp>,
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
            id: ItemId::generate(),
            kind,
            title: title.to_string(),
            parent,
            order,
            created: Some(Timestamp::now()),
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
        d["id"] = value(self.id.as_str());
        d["kind"] = value(util::name_of(&self.kind));
        d["title"] = value(&self.title);
        set_opt(&mut d, "parent", self.parent.as_ref().map(ItemId::as_str));
        d["order"] = value(&self.order);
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
        match &self.trash {
            Some(t) => {
                // The table as read, inline or not, so that its unknown keys survive (PF-8).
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
        d.to_string()
    }

    /// Reads `item.toml` of the folder `id` (PF-16: the folder names the item).
    pub(super) fn from_toml(id: ItemId, s: &str) -> Result<Item, String> {
        let d = DocumentMut::from_str(s).map_err(|e| e.to_string())?;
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
        Ok(Item {
            id,
            kind,
            title: str_of("title").unwrap_or_default(),
            // A parent that cannot be an ID is missing (PF-16).
            parent: str_of("parent").as_deref().and_then(ItemId::parse),
            order,
            created: Timestamp::from_toml(d.get("created")),
            include_in_export: d.get("include_in_export").and_then(|v| v.as_bool()).unwrap_or(true),
            indent_assist: str_of("indent_assist").as_deref().and_then(util::from_name).unwrap_or_default(),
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
