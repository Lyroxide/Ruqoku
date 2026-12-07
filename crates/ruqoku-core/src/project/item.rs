use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use toml_edit::{DocumentMut, Item as TItem, Table, value};

use super::custom::{CustomField, CustomFieldKind, CustomScalar, CustomValue};

use crate::i18n::Lang;
use crate::order;
use crate::targets::DocumentTarget;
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
    /// Per-document character target (TG-5, §19.5).
    pub target: Option<DocumentTarget>,
    /// Custom field values keyed by field ID (§7.4, §19.5).
    pub custom: BTreeMap<String, CustomScalar>,
    pub trash: Option<TrashInfo>,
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
            target: None,
            custom: BTreeMap::new(),
            trash: None,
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
        if let Some(existing) = d.get("custom").cloned() {
            let mut tbl = match existing {
                TItem::Table(t) => t,
                TItem::Value(toml_edit::Value::InlineTable(it)) => it.into_table(),
                _ => Table::new(),
            };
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
        } else if !self.custom.is_empty() {
            let mut tbl = Table::new();
            for (k, v) in &self.custom {
                tbl[k.as_str()] = v.to_toml();
            }
            d["custom"] = TItem::Table(tbl);
        }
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
        d.to_string()
    }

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
        Ok(Item {
            id,
            kind,
            title: str_of("title").unwrap_or_default(),
            parent: str_of("parent").as_deref().and_then(ItemId::parse),
            order,
            created: Timestamp::from_toml(d.get("created")),
            include_in_export: d.get("include_in_export").and_then(|v| v.as_bool()).unwrap_or(true),
            indent_assist: str_of("indent_assist").as_deref().and_then(util::from_name).unwrap_or_default(),
            label: str_of("label"),
            status: str_of("status"),
            keywords,
            target,
            custom,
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
