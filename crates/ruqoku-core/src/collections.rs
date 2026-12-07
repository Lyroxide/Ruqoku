//! Collections: manual lists, rule-based queries, built-in dynamic views and
//! `collections.toml` persistence (§8.1, §19.6, CL-1 to CL-8, SR-6).

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item as TItem, Table, Value, value};

use crate::count;
use crate::project::{CustomFieldKind, CustomNumber, CustomValue, Item, ItemId, ItemKind, Project, TextKind};
use crate::search::{Field, Matcher, Query};
use crate::timestamp::{self, Day, Timestamp};
use crate::util;

/// Maximum number of documents returned by the built-in Recently edited view (CL-7).
pub const RECENTLY_EDITED_LIMIT: usize = 30;

/// A reference to a user-defined or built-in dynamic collection (§8.1, CL-7).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionRef {
    User(String),
    RecentlyEdited,
    SearchResults,
}

/// What a pane shows (§3.4): items from the tree or a collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    Items(Vec<ItemId>),
    Collection(CollectionRef),
}

/// One user-defined collection in `collections.toml` (§8.1, §19.6, CL-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub kind: CollectionKind,
}

/// Manual member list (CL-1) or live rule query (CL-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionKind {
    Manual { items: Vec<ItemId> },
    Rules { match_mode: MatchMode, rules: Vec<Rule> },
}

/// How conditions in a rule-based collection are combined (CL-3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

impl MatchMode {
    pub fn toml_name(self) -> &'static str {
        match self {
            MatchMode::All => "all",
            MatchMode::Any => "any",
        }
    }

    pub fn from_toml_name(s: &str) -> Option<Self> {
        match s {
            "all" => Some(MatchMode::All),
            "any" => Some(MatchMode::Any),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRuleField {
    Title,
    Text,
    Synopsis,
    Notes,
}

impl TextRuleField {
    fn toml_name(self) -> &'static str {
        match self {
            TextRuleField::Title => "title",
            TextRuleField::Text => "text",
            TextRuleField::Synopsis => "synopsis",
            TextRuleField::Notes => "notes",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRuleOp {
    Contains,
    NotContains,
    Matches,
}

impl TextRuleOp {
    fn toml_name(self) -> &'static str {
        match self {
            TextRuleOp::Contains => "contains",
            TextRuleOp::NotContains => "not_contains",
            TextRuleOp::Matches => "matches",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RefRuleOp {
    Is(String),
    IsNot(String),
    IsEmpty,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeywordsRuleOp {
    Includes(String),
    NotIncludes(String),
    IsEmpty,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CustomRuleOp {
    Contains(String),
    NotContains(String),
    Equals(String),
    Gt(String),
    Lt(String),
    Before(Day),
    After(Day),
    IsChecked,
    IsNotChecked,
    Is(String),
    IsNot(String),
    IsEmpty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KindRuleOp {
    Is,
    IsNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumCompareOp {
    Gt,
    Lt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetRuleOp {
    IsSet,
    IsMet,
    IsNotMet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeRuleField {
    Created,
    Modified,
}

impl TimeRuleField {
    fn toml_name(self) -> &'static str {
        match self {
            TimeRuleField::Created => "created",
            TimeRuleField::Modified => "modified",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeRuleOp {
    Before(Day),
    After(Day),
    WithinDays(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocationRuleOp {
    Inside,
    NotInside,
}

/// One typed condition of a rule-based collection (CL-3).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    Text { field: TextRuleField, op: TextRuleOp, value: String },
    Label(RefRuleOp),
    Status(RefRuleOp),
    Keywords(KeywordsRuleOp),
    CustomField { field_id: String, op: CustomRuleOp },
    Kind { op: KindRuleOp, kind: ItemKind },
    Characters { op: NumCompareOp, value: usize },
    Target(TargetRuleOp),
    Timestamp { field: TimeRuleField, op: TimeRuleOp },
    Location { op: LocationRuleOp, container: ItemId },
    IncludeInExport(bool),
}

/// Format-preserving `collections.toml` document (PF-8, §19.6).
#[derive(Clone, Debug, Default)]
pub struct CollectionsFile {
    toml: DocumentMut,
    pub collections: Vec<Collection>,
}

impl CollectionsFile {
    pub fn new(collections: Vec<Collection>) -> Self {
        CollectionsFile { toml: DocumentMut::new(), collections }
    }

    pub fn from_toml(s: &str) -> Result<Self, toml_edit::TomlError> {
        let d = DocumentMut::from_str(s)?;
        let mut collections = Vec::new();
        let mut seen = HashSet::new();
        if let Some(arr) = d.get("collection").and_then(|v| v.as_array_of_tables()) {
            for t in arr.iter() {
                let Some(id) = t.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                if !seen.insert(id.to_string()) {
                    continue;
                }
                let Some(col) = read_collection(id, t) else {
                    continue;
                };
                collections.push(col);
            }
        }
        Ok(CollectionsFile { toml: d, collections })
    }

    pub fn to_toml(&self) -> String {
        let mut d = self.toml.clone();
        let old = existing_collection_tables(&d);
        let at = old.iter().filter_map(|(_, t)| t.position()).min();
        let mut out = ArrayOfTables::new();

        for col in &self.collections {
            let mut t = old.iter().find(|(id, _)| id == &col.id).map(|(_, t)| t.clone()).unwrap_or_default();
            place(&mut t, at);
            write_collection_table(&mut t, col);
            out.push(t);
        }

        for (id, mut t) in old {
            let unknown_type = t
                .get("type")
                .and_then(|v| v.as_str())
                .is_some_and(|ty| ty != "manual" && ty != "rules");
            if unknown_type && !self.collections.iter().any(|c| c.id == id) {
                place(&mut t, at);
                out.push(t);
            }
        }

        if out.is_empty() {
            d.remove("collection");
        } else {
            d["collection"] = TItem::ArrayOfTables(out);
        }
        d.to_string()
    }

    /// Generates the next unused `col-01`, `col-02`, ... ID.
    pub fn next_id(&self) -> String {
        let mut used: HashSet<&str> = self.collections.iter().map(|c| c.id.as_str()).collect();
        if let Some(arr) = self.toml.get("collection").and_then(|v| v.as_array_of_tables()) {
            for t in arr.iter() {
                if let Some(id) = t.get("id").and_then(|v| v.as_str()) {
                    used.insert(id);
                }
            }
        }
        (1usize..)
            .map(|n| format!("col-{n:02}"))
            .find(|id| !used.contains(id.as_str()))
            .expect("a free collection id")
    }

    /// Strips `gone` from every manual collection. Returns `true` if any changed (CL-6).
    pub fn remove_items(&mut self, gone: &HashSet<&ItemId>) -> bool {
        if gone.is_empty() {
            return false;
        }
        let mut changed = false;
        for col in &mut self.collections {
            if let CollectionKind::Manual { items } = &mut col.kind {
                let before = items.len();
                items.retain(|id| !gone.contains(id));
                if items.len() != before {
                    changed = true;
                }
            }
        }
        changed
    }
}

fn existing_collection_tables(d: &DocumentMut) -> Vec<(String, Table)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    if let Some(arr) = d.get("collection").and_then(|v| v.as_array_of_tables()) {
        for t in arr.iter() {
            let Some(id) = t.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) else {
                continue;
            };
            if seen.insert(id.to_string()) {
                out.push((id.to_string(), t.clone()));
            }
        }
    }
    out
}

fn place(t: &mut Table, at: Option<isize>) {
    t.set_position(at);
    for (_, item) in t.iter_mut() {
        match item {
            TItem::Table(sub) => place(sub, at),
            TItem::ArrayOfTables(arr) => arr.iter_mut().for_each(|sub| place(sub, at)),
            _ => {}
        }
    }
}

fn read_collection(id: &str, t: &Table) -> Option<Collection> {
    let ty = t.get("type")?.as_str()?;
    let name = t.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let color = t.get("color").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let kind = match ty {
        "manual" => {
            let mut items = Vec::new();
            let mut seen = HashSet::new();
            if let Some(arr) = t.get("items").and_then(|v| v.as_array()) {
                for elem in arr.iter() {
                    if let Some(id) = elem.as_str().and_then(ItemId::parse)
                        && seen.insert(id.clone())
                    {
                        items.push(id);
                    }
                }
            }
            CollectionKind::Manual { items }
        }
        "rules" => {
            let match_mode =
                t.get("match").and_then(|v| v.as_str()).and_then(MatchMode::from_toml_name).unwrap_or(MatchMode::All);
            let rules = read_rules(t);
            CollectionKind::Rules { match_mode, rules }
        }
        _ => return None,
    };
    Some(Collection { id: id.to_string(), name, color, kind })
}

fn read_rules(t: &Table) -> Vec<Rule> {
    let mut out = Vec::new();
    if let Some(arr) = t.get("rules").and_then(|v| v.as_array()) {
        for elem in arr.iter() {
            if let Some(inline) = elem.as_inline_table()
                && let Some(rule) = read_rule(inline)
            {
                out.push(rule);
            }
        }
    } else if let Some(arr) = t.get("rules").and_then(|v| v.as_array_of_tables()) {
        for tbl in arr.iter() {
            if let Some(rule) = read_rule(tbl) {
                out.push(rule);
            }
        }
    }
    out
}

fn read_rule(tbl: &dyn toml_edit::TableLike) -> Option<Rule> {
    let field = tbl.get("field")?.as_str()?;
    let op = tbl.get("op")?.as_str()?;
    let val = tbl.get("value");

    let str_val = || val.and_then(|v| v.as_str()).map(str::to_string);
    let scalar_str = || val.and_then(item_as_string);
    let day_val = || timestamp::day_from_toml(val);

    match field {
        "title" | "text" | "synopsis" | "notes" => {
            let tf = match field {
                "title" => TextRuleField::Title,
                "text" => TextRuleField::Text,
                "synopsis" => TextRuleField::Synopsis,
                "notes" => TextRuleField::Notes,
                _ => unreachable!(),
            };
            let top = match op {
                "contains" => TextRuleOp::Contains,
                "not_contains" => TextRuleOp::NotContains,
                "matches" => TextRuleOp::Matches,
                _ => return None,
            };
            Some(Rule::Text { field: tf, op: top, value: str_val()? })
        }
        "label" => Some(Rule::Label(read_ref_op(op, str_val)?)),
        "status" => Some(Rule::Status(read_ref_op(op, str_val)?)),
        "keywords" => {
            let kop = match op {
                "includes" => KeywordsRuleOp::Includes(str_val()?),
                "not_includes" => KeywordsRuleOp::NotIncludes(str_val()?),
                "is_empty" => KeywordsRuleOp::IsEmpty,
                _ => return None,
            };
            Some(Rule::Keywords(kop))
        }
        "kind" => {
            let kop = match op {
                "is" => KindRuleOp::Is,
                "is_not" => KindRuleOp::IsNot,
                _ => return None,
            };
            let kind = util::from_name::<ItemKind>(val?.as_str()?)?;
            Some(Rule::Kind { op: kop, kind })
        }
        "characters" => {
            let nop = match op {
                "gt" => NumCompareOp::Gt,
                "lt" => NumCompareOp::Lt,
                _ => return None,
            };
            let value = usize_from_toml(val?)?;
            Some(Rule::Characters { op: nop, value })
        }
        "target" => {
            let top = match op {
                "is_set" => TargetRuleOp::IsSet,
                "is_met" => TargetRuleOp::IsMet,
                "is_not_met" => TargetRuleOp::IsNotMet,
                _ => return None,
            };
            Some(Rule::Target(top))
        }
        "created" | "modified" => {
            let tf = if field == "created" { TimeRuleField::Created } else { TimeRuleField::Modified };
            let top = match op {
                "before" => TimeRuleOp::Before(day_val()?),
                "after" => TimeRuleOp::After(day_val()?),
                "within_days" => TimeRuleOp::WithinDays(u32_from_toml(val?)?),
                _ => return None,
            };
            Some(Rule::Timestamp { field: tf, op: top })
        }
        "location" => {
            let lop = match op {
                "inside" => LocationRuleOp::Inside,
                "not_inside" => LocationRuleOp::NotInside,
                _ => return None,
            };
            let container = ItemId::parse(val?.as_str()?)?;
            Some(Rule::Location { op: lop, container })
        }
        "include_in_export" => match op {
            "is_on" => Some(Rule::IncludeInExport(true)),
            "is_off" => Some(Rule::IncludeInExport(false)),
            _ => None,
        },
        _ => {
            let field_id = field.strip_prefix("custom:").filter(|id| !id.is_empty())?;
            let cop = match op {
                "contains" => CustomRuleOp::Contains(str_val()?),
                "not_contains" => CustomRuleOp::NotContains(str_val()?),
                "equals" => CustomRuleOp::Equals(scalar_str()?),
                "gt" => CustomRuleOp::Gt(scalar_str()?),
                "lt" => CustomRuleOp::Lt(scalar_str()?),
                "before" => CustomRuleOp::Before(day_val()?),
                "after" => CustomRuleOp::After(day_val()?),
                "is_checked" => CustomRuleOp::IsChecked,
                "is_not_checked" => CustomRuleOp::IsNotChecked,
                "is" => CustomRuleOp::Is(str_val()?),
                "is_not" => CustomRuleOp::IsNot(str_val()?),
                "is_empty" => CustomRuleOp::IsEmpty,
                _ => return None,
            };
            Some(Rule::CustomField { field_id: field_id.to_string(), op: cop })
        }
    }
}

fn read_ref_op(op: &str, str_val: impl FnOnce() -> Option<String>) -> Option<RefRuleOp> {
    match op {
        "is" => Some(RefRuleOp::Is(str_val()?)),
        "is_not" => Some(RefRuleOp::IsNot(str_val()?)),
        "is_empty" => Some(RefRuleOp::IsEmpty),
        _ => None,
    }
}

fn item_as_string(v: &TItem) -> Option<String> {
    if let Some(s) = v.as_str() {
        Some(s.to_string())
    } else if let Some(i) = v.as_integer() {
        Some(i.to_string())
    } else if let Some(f) = v.as_float() {
        Some(f.to_string())
    } else if let Some(dt) = v.as_datetime() {
        Some(dt.to_string())
    } else {
        None
    }
}

fn usize_from_toml(v: &TItem) -> Option<usize> {
    if let Some(i) = v.as_integer() {
        usize::try_from(i).ok()
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<usize>().ok()
    } else {
        None
    }
}

fn u32_from_toml(v: &TItem) -> Option<u32> {
    if let Some(i) = v.as_integer() {
        u32::try_from(i).ok()
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<u32>().ok()
    } else {
        None
    }
}

fn write_collection_table(t: &mut Table, col: &Collection) {
    t["id"] = value(&col.id);
    t["name"] = value(&col.name);
    match col.color.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => t["color"] = value(c),
        None => {
            t.remove("color");
        }
    }
    match &col.kind {
        CollectionKind::Manual { items } => {
            t["type"] = value("manual");
            t.remove("match");
            t.remove("rules");
            let arr: Array = items.iter().map(ItemId::as_str).collect();
            t["items"] = value(arr);
        }
        CollectionKind::Rules { match_mode, rules } => {
            let preserve_rules = t.get("rules").is_some() && read_rules(t) == *rules;
            t["type"] = value("rules");
            t.remove("items");
            t["match"] = value(match_mode.toml_name());
            if !preserve_rules {
                let mut arr = Array::new();
                for rule in rules {
                    arr.push(rule_to_inline_table(rule));
                }
                t["rules"] = value(arr);
            }
        }
    }
}

fn rule_to_inline_table(rule: &Rule) -> InlineTable {
    let mut inline = InlineTable::new();
    match rule {
        Rule::Text { field, op, value } => {
            inline.insert("field", Value::from(field.toml_name()));
            inline.insert("op", Value::from(op.toml_name()));
            inline.insert("value", Value::from(value.as_str()));
        }
        Rule::Label(op) => {
            inline.insert("field", Value::from("label"));
            insert_ref_op(&mut inline, op);
        }
        Rule::Status(op) => {
            inline.insert("field", Value::from("status"));
            insert_ref_op(&mut inline, op);
        }
        Rule::Keywords(op) => {
            inline.insert("field", Value::from("keywords"));
            match op {
                KeywordsRuleOp::Includes(v) => {
                    inline.insert("op", Value::from("includes"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                KeywordsRuleOp::NotIncludes(v) => {
                    inline.insert("op", Value::from("not_includes"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                KeywordsRuleOp::IsEmpty => {
                    inline.insert("op", Value::from("is_empty"));
                }
            }
        }
        Rule::CustomField { field_id, op } => {
            inline.insert("field", Value::from(format!("custom:{field_id}")));
            match op {
                CustomRuleOp::Contains(v) => {
                    inline.insert("op", Value::from("contains"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                CustomRuleOp::NotContains(v) => {
                    inline.insert("op", Value::from("not_contains"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                CustomRuleOp::Equals(v) => {
                    inline.insert("op", Value::from("equals"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                CustomRuleOp::Gt(v) => {
                    inline.insert("op", Value::from("gt"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                CustomRuleOp::Lt(v) => {
                    inline.insert("op", Value::from("lt"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                CustomRuleOp::Before(day) => {
                    inline.insert("op", Value::from("before"));
                    inline.insert("value", Value::from(timestamp::format_day(*day)));
                }
                CustomRuleOp::After(day) => {
                    inline.insert("op", Value::from("after"));
                    inline.insert("value", Value::from(timestamp::format_day(*day)));
                }
                CustomRuleOp::IsChecked => {
                    inline.insert("op", Value::from("is_checked"));
                }
                CustomRuleOp::IsNotChecked => {
                    inline.insert("op", Value::from("is_not_checked"));
                }
                CustomRuleOp::Is(v) => {
                    inline.insert("op", Value::from("is"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                CustomRuleOp::IsNot(v) => {
                    inline.insert("op", Value::from("is_not"));
                    inline.insert("value", Value::from(v.as_str()));
                }
                CustomRuleOp::IsEmpty => {
                    inline.insert("op", Value::from("is_empty"));
                }
            }
        }
        Rule::Kind { op, kind } => {
            inline.insert("field", Value::from("kind"));
            inline.insert("op", Value::from(match op {
                KindRuleOp::Is => "is",
                KindRuleOp::IsNot => "is_not",
            }));
            inline.insert("value", Value::from(util::name_of(kind)));
        }
        Rule::Characters { op, value } => {
            inline.insert("field", Value::from("characters"));
            inline.insert("op", Value::from(match op {
                NumCompareOp::Gt => "gt",
                NumCompareOp::Lt => "lt",
            }));
            inline.insert("value", Value::from(i64::try_from(*value).unwrap_or(i64::MAX)));
        }
        Rule::Target(op) => {
            inline.insert("field", Value::from("target"));
            inline.insert("op", Value::from(match op {
                TargetRuleOp::IsSet => "is_set",
                TargetRuleOp::IsMet => "is_met",
                TargetRuleOp::IsNotMet => "is_not_met",
            }));
        }
        Rule::Timestamp { field, op } => {
            inline.insert("field", Value::from(field.toml_name()));
            match op {
                TimeRuleOp::Before(day) => {
                    inline.insert("op", Value::from("before"));
                    inline.insert("value", Value::from(timestamp::format_day(*day)));
                }
                TimeRuleOp::After(day) => {
                    inline.insert("op", Value::from("after"));
                    inline.insert("value", Value::from(timestamp::format_day(*day)));
                }
                TimeRuleOp::WithinDays(days) => {
                    inline.insert("op", Value::from("within_days"));
                    inline.insert("value", Value::from(i64::from(*days)));
                }
            }
        }
        Rule::Location { op, container } => {
            inline.insert("field", Value::from("location"));
            inline.insert("op", Value::from(match op {
                LocationRuleOp::Inside => "inside",
                LocationRuleOp::NotInside => "not_inside",
            }));
            inline.insert("value", Value::from(container.as_str()));
        }
        Rule::IncludeInExport(on) => {
            inline.insert("field", Value::from("include_in_export"));
            inline.insert("op", Value::from(if *on { "is_on" } else { "is_off" }));
        }
    }
    inline.fmt();
    inline
}

fn insert_ref_op(inline: &mut InlineTable, op: &RefRuleOp) {
    match op {
        RefRuleOp::Is(v) => {
            inline.insert("op", Value::from("is"));
            inline.insert("value", Value::from(v.as_str()));
        }
        RefRuleOp::IsNot(v) => {
            inline.insert("op", Value::from("is_not"));
            inline.insert("value", Value::from(v.as_str()));
        }
        RefRuleOp::IsEmpty => {
            inline.insert("op", Value::from("is_empty"));
        }
    }
}

/// Which disk-backed fields a set of rules needs before evaluation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalNeeds {
    pub text: bool,
    pub synopsis: bool,
    pub notes: bool,
    pub chars: bool,
    pub modified: bool,
}

impl EvalNeeds {
    pub fn for_rules(rules: &[Rule]) -> Self {
        let mut needs = EvalNeeds::default();
        for rule in rules {
            match rule {
                Rule::Text { field: TextRuleField::Text, .. } => needs.text = true,
                Rule::Text { field: TextRuleField::Synopsis, .. } => needs.synopsis = true,
                Rule::Text { field: TextRuleField::Notes, .. } => needs.notes = true,
                Rule::Characters { .. } => needs.chars = true,
                Rule::Target(TargetRuleOp::IsMet | TargetRuleOp::IsNotMet) => needs.chars = true,
                Rule::Timestamp { field: TimeRuleField::Modified, .. } => needs.modified = true,
                _ => {}
            }
        }
        needs
    }

    pub fn needs_disk(&self) -> bool {
        self.text || self.synopsis || self.notes || self.chars || self.modified
    }
}

/// Preloaded disk-backed values passed to [`evaluate_rules`].
#[derive(Clone, Debug, Default)]
pub struct EvalData {
    pub texts: HashMap<ItemId, String>,
    pub synopses: HashMap<ItemId, String>,
    pub notes: HashMap<ItemId, String>,
    pub chars: HashMap<ItemId, usize>,
    pub modified: HashMap<ItemId, Timestamp>,
}

impl EvalData {
    /// Reads only the fields marked in `needs` for every non-trash, non-root item.
    pub fn load_from_project(project: &Project, needs: &EvalNeeds) -> Self {
        let mut data = EvalData::default();
        if !needs.needs_disk() {
            return data;
        }
        let basis = project.manifest().primary_count;
        for id in non_trash_items(project) {
            if (needs.text || needs.chars) && project.is_document(&id)
                && let Ok(body) = project.body_file(&id).read()
            {
                if needs.text {
                    let plain = body
                        .doc
                        .paragraphs()
                        .iter()
                        .map(|p| p.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    data.texts.insert(id.clone(), plain);
                }
                if needs.chars {
                    data.chars.insert(id.clone(), count::count_document(&body.doc).primary(basis));
                }
            }
            if needs.synopsis && let Ok(s) = project.plain_file(&id, TextKind::Synopsis).read() {
                data.synopses.insert(id.clone(), s);
            }
            if needs.notes && let Ok(s) = project.plain_file(&id, TextKind::Notes).read() {
                data.notes.insert(id.clone(), s);
            }
            if needs.modified && let Some(ts) = Project::latest_change(&project.item_dir(&id)) {
                data.modified.insert(id.clone(), ts);
            }
        }
        data
    }
}

fn non_trash_items(project: &Project) -> Vec<ItemId> {
    let trash = &project.manifest().trash;
    let mut out = Vec::new();
    for root in project.roots() {
        if root == *trash {
            continue;
        }
        for id in project.subtree(&root) {
            if project.item(&id).is_some_and(|i| i.kind != ItemKind::Root) {
                out.push(id);
            }
        }
    }
    out
}

enum CompiledRule<'a> {
    TextContains { field: TextRuleField, negate: bool, matcher: Option<Matcher> },
    TextMatches { field: TextRuleField, regex: Option<Regex> },
    CustomContains { field_id: &'a str, negate: bool, matcher: Option<Matcher> },
    Direct(&'a Rule),
}

impl<'a> CompiledRule<'a> {
    fn compile(rule: &'a Rule) -> Self {
        match rule {
            Rule::Text { field, op: TextRuleOp::Contains, value } => CompiledRule::TextContains {
                field: *field,
                negate: false,
                matcher: Matcher::new(&Query::new(value)).ok(),
            },
            Rule::Text { field, op: TextRuleOp::NotContains, value } => CompiledRule::TextContains {
                field: *field,
                negate: true,
                matcher: Matcher::new(&Query::new(value)).ok(),
            },
            Rule::Text { field, op: TextRuleOp::Matches, value } => CompiledRule::TextMatches {
                field: *field,
                regex: (!value.is_empty())
                    .then(|| RegexBuilder::new(value).size_limit(1 << 22).build().ok())
                    .flatten(),
            },
            Rule::CustomField { field_id, op: CustomRuleOp::Contains(value) } => CompiledRule::CustomContains {
                field_id,
                negate: false,
                matcher: Matcher::new(&Query::new(value)).ok(),
            },
            Rule::CustomField { field_id, op: CustomRuleOp::NotContains(value) } => CompiledRule::CustomContains {
                field_id,
                negate: true,
                matcher: Matcher::new(&Query::new(value)).ok(),
            },
            other => CompiledRule::Direct(other),
        }
    }

    fn matches(&self, project: &Project, item: &Item, data: &EvalData, now: Timestamp) -> bool {
        match self {
            CompiledRule::TextContains { field, negate, matcher } => {
                let haystack = text_field_value(item, *field, data);
                let found = matcher.as_ref().is_some_and(|m| !m.find_in(haystack).is_empty());
                if *negate { !found } else { found }
            }
            CompiledRule::TextMatches { field, regex } => {
                let haystack = text_field_value(item, *field, data);
                regex.as_ref().is_some_and(|re| re.is_match(haystack))
            }
            CompiledRule::CustomContains { field_id, negate, matcher } => {
                let Some(field) = project.manifest().custom_field(field_id) else {
                    return false;
                };
                if !matches!(field.kind, CustomFieldKind::Text) {
                    return false;
                }
                let text = match item.custom_value(field) {
                    Some(CustomValue::Text(s)) => s,
                    _ => String::new(),
                };
                let found = matcher.as_ref().is_some_and(|m| !m.find_in(&text).is_empty());
                if *negate { !found } else { found }
            }
            CompiledRule::Direct(rule) => eval_direct_rule(project, item, rule, data, now),
        }
    }
}

fn text_field_value<'a>(item: &'a Item, field: TextRuleField, data: &'a EvalData) -> &'a str {
    match field {
        TextRuleField::Title => &item.title,
        TextRuleField::Text => data.texts.get(&item.id).map(String::as_str).unwrap_or(""),
        TextRuleField::Synopsis => data.synopses.get(&item.id).map(String::as_str).unwrap_or(""),
        TextRuleField::Notes => data.notes.get(&item.id).map(String::as_str).unwrap_or(""),
    }
}

fn eval_direct_rule(project: &Project, item: &Item, rule: &Rule, data: &EvalData, now: Timestamp) -> bool {
    match rule {
        Rule::Text { .. } => unreachable!("handled by CompiledRule"),
        Rule::Label(op) => eval_ref_op(item.label.as_deref(), op),
        Rule::Status(op) => eval_ref_op(item.status.as_deref(), op),
        Rule::Keywords(op) => match op {
            KeywordsRuleOp::Includes(id) => item.keywords.iter().any(|k| k == id),
            KeywordsRuleOp::NotIncludes(id) => !item.keywords.iter().any(|k| k == id),
            KeywordsRuleOp::IsEmpty => item.keywords.is_empty(),
        },
        Rule::CustomField { field_id, op } => eval_custom_rule(project, item, field_id, op),
        Rule::Kind { op, kind } => match op {
            KindRuleOp::Is => item.kind == *kind,
            KindRuleOp::IsNot => item.kind != *kind,
        },
        Rule::Characters { op, value } => {
            let chars = data.chars.get(&item.id).copied().unwrap_or(0);
            match op {
                NumCompareOp::Gt => chars > *value,
                NumCompareOp::Lt => chars < *value,
            }
        }
        Rule::Target(op) => match op {
            TargetRuleOp::IsSet => item.target.is_some(),
            TargetRuleOp::IsMet => item.target.is_some_and(|t| {
                let chars = data.chars.get(&item.id).copied().unwrap_or(0);
                chars >= t.chars()
            }),
            TargetRuleOp::IsNotMet => item.target.is_some_and(|t| {
                let chars = data.chars.get(&item.id).copied().unwrap_or(0);
                chars < t.chars()
            }),
        },
        Rule::Timestamp { field, op } => {
            let ts = match field {
                TimeRuleField::Created => item.created,
                TimeRuleField::Modified => data.modified.get(&item.id).copied(),
            };
            let Some(t) = ts else {
                return false;
            };
            match op {
                TimeRuleOp::Before(day) => t.local_date() < *day,
                TimeRuleOp::After(day) => t.local_date() > *day,
                TimeRuleOp::WithinDays(days) => {
                    let now_secs = now.datetime().unix_timestamp();
                    let t_secs = t.datetime().unix_timestamp();
                    let cutoff = now_secs.saturating_sub(i64::from(*days) * 86_400);
                    t_secs >= cutoff && t_secs <= now_secs
                }
            }
        }
        Rule::Location { op, container } => {
            let inside = is_strict_descendant_of(project, &item.id, container);
            match op {
                LocationRuleOp::Inside => inside,
                LocationRuleOp::NotInside => !inside,
            }
        }
        Rule::IncludeInExport(expected) => item.include_in_export == *expected,
    }
}

fn eval_ref_op(current: Option<&str>, op: &RefRuleOp) -> bool {
    let val = current.filter(|s| !s.is_empty());
    match op {
        RefRuleOp::Is(id) => val == Some(id.as_str()),
        RefRuleOp::IsNot(id) => val != Some(id.as_str()),
        RefRuleOp::IsEmpty => val.is_none(),
    }
}

fn eval_custom_rule(project: &Project, item: &Item, field_id: &str, op: &CustomRuleOp) -> bool {
    let Some(field) = project.manifest().custom_field(field_id) else {
        return false;
    };
    let val = item.custom_value(field);
    match &field.kind {
        CustomFieldKind::Text => match op {
            CustomRuleOp::Equals(target) => matches!(&val, Some(CustomValue::Text(s)) if s == target),
            CustomRuleOp::IsEmpty => val.is_none(),
            _ => false,
        },
        CustomFieldKind::Number => match op {
            CustomRuleOp::Equals(rhs) => CustomNumber::parse(rhs)
                .is_some_and(|r| matches!(val, Some(CustomValue::Number(n)) if n == r)),
            CustomRuleOp::Gt(rhs) => CustomNumber::parse(rhs)
                .is_some_and(|r| matches!(val, Some(CustomValue::Number(n)) if n > r)),
            CustomRuleOp::Lt(rhs) => CustomNumber::parse(rhs)
                .is_some_and(|r| matches!(val, Some(CustomValue::Number(n)) if n < r)),
            CustomRuleOp::IsEmpty => val.is_none(),
            _ => false,
        },
        CustomFieldKind::Date => match op {
            CustomRuleOp::Before(day) => matches!(val, Some(CustomValue::Date(d)) if d < *day),
            CustomRuleOp::After(day) => matches!(val, Some(CustomValue::Date(d)) if d > *day),
            CustomRuleOp::Equals(s) => timestamp::parse_day(s)
                .is_some_and(|day| matches!(val, Some(CustomValue::Date(d)) if d == day)),
            CustomRuleOp::IsEmpty => val.is_none(),
            _ => false,
        },
        CustomFieldKind::Checkbox => {
            let checked = matches!(val, Some(CustomValue::Checkbox(true)));
            match op {
                CustomRuleOp::IsChecked => checked,
                CustomRuleOp::IsNotChecked | CustomRuleOp::IsEmpty => !checked,
                _ => false,
            }
        }
        CustomFieldKind::Choice(_) => match op {
            CustomRuleOp::Is(opt_id) | CustomRuleOp::Equals(opt_id) => {
                matches!(&val, Some(CustomValue::Choice(v)) if v == opt_id)
            }
            CustomRuleOp::IsNot(opt_id) => !matches!(&val, Some(CustomValue::Choice(v)) if v == opt_id),
            CustomRuleOp::IsEmpty => val.is_none(),
            _ => false,
        },
    }
}

fn is_strict_descendant_of(project: &Project, id: &ItemId, container: &ItemId) -> bool {
    let mut cur = project.item(id).and_then(|i| i.parent.as_ref());
    let limit = project.items().count() + 1;
    for _ in 0..limit {
        let Some(p) = cur else {
            return false;
        };
        if p == container {
            return true;
        }
        cur = project.item(p).and_then(|i| i.parent.as_ref());
    }
    false
}

/// Evaluates `rules` over all non-trash, non-root items in tree order (CL-2, CL-3, CL-6).
pub fn evaluate_rules(
    project: &Project,
    match_mode: MatchMode,
    rules: &[Rule],
    data: &EvalData,
    now: Timestamp,
) -> Vec<ItemId> {
    if rules.is_empty() {
        return Vec::new();
    }
    let compiled: Vec<CompiledRule<'_>> = rules.iter().map(CompiledRule::compile).collect();
    non_trash_items(project)
        .into_iter()
        .filter(|id| {
            let Some(item) = project.item(id) else {
                return false;
            };
            match match_mode {
                MatchMode::All => compiled.iter().all(|r| r.matches(project, item, data, now)),
                MatchMode::Any => compiled.iter().any(|r| r.matches(project, item, data, now)),
            }
        })
        .collect()
}

/// Returns up to `limit` non-trash documents sorted by `modified` descending,
/// tie-breaking by [`ItemId`] descending (CL-7).
pub fn recently_edited(
    project: &Project,
    modified: &HashMap<ItemId, Timestamp>,
    limit: usize,
) -> Vec<ItemId> {
    let mut entries: Vec<(&ItemId, Timestamp)> = modified
        .iter()
        .filter(|(id, _)| project.is_document(id) && !project.in_trash(id))
        .map(|(id, &ts)| (id, ts))
        .collect();
    entries.sort_by(|(a_id, a_ts), (b_id, b_ts)| b_ts.cmp(a_ts).then_with(|| b_id.cmp(a_id)));
    entries.truncate(limit);
    entries.into_iter().map(|(id, _)| id.clone()).collect()
}

/// Result of converting a project search query and scope into rule-based
/// collection conditions (SR-6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchRules {
    pub match_mode: MatchMode,
    pub rules: Vec<Rule>,
    pub root_scope_omitted: bool,
}

/// Converts a project search query and scope switches into a rule-based
/// collection definition (SR-6).
pub fn rules_from_search(
    query: &Query,
    fields: &[Field],
    skip_roots: &HashSet<ItemId>,
    project: &Project,
) -> SearchRules {
    let text_op = if query.regex { TextRuleOp::Matches } else { TextRuleOp::Contains };
    let mut seen_fields = HashSet::new();
    let mut field_rules = Vec::new();

    if !query.text.is_empty() {
        for &field in fields {
            if !seen_fields.insert(field) {
                continue;
            }
            match field {
                Field::Title => field_rules.push(Rule::Text {
                    field: TextRuleField::Title,
                    op: text_op,
                    value: query.text.clone(),
                }),
                Field::Text => field_rules.push(Rule::Text {
                    field: TextRuleField::Text,
                    op: text_op,
                    value: query.text.clone(),
                }),
                Field::Synopsis => field_rules.push(Rule::Text {
                    field: TextRuleField::Synopsis,
                    op: text_op,
                    value: query.text.clone(),
                }),
                Field::Notes => field_rules.push(Rule::Text {
                    field: TextRuleField::Notes,
                    op: text_op,
                    value: query.text.clone(),
                }),
                Field::Keywords => {
                    if let Ok(matcher) = Matcher::new(query) {
                        for kw in &project.manifest().keywords {
                            if !matcher.find_in(&kw.name).is_empty() {
                                field_rules.push(Rule::Keywords(KeywordsRuleOp::Includes(kw.id.clone())));
                            }
                        }
                    }
                }
            }
        }
    }

    let trash = &project.manifest().trash;
    let active_roots: Vec<ItemId> = project.roots().into_iter().filter(|r| r != trash).collect();
    let excluded: Vec<ItemId> = active_roots.iter().filter(|r| skip_roots.contains(*r)).cloned().collect();
    let included: Vec<ItemId> = active_roots.iter().filter(|r| !skip_roots.contains(*r)).cloned().collect();

    if excluded.is_empty() {
        let match_mode = if field_rules.len() > 1 { MatchMode::Any } else { MatchMode::All };
        return SearchRules { match_mode, rules: field_rules, root_scope_omitted: false };
    }

    if field_rules.len() <= 1 {
        let mut rules = field_rules;
        if included.len() == 1 {
            rules.push(Rule::Location { op: LocationRuleOp::Inside, container: included[0].clone() });
        } else {
            for root in excluded {
                rules.push(Rule::Location { op: LocationRuleOp::NotInside, container: root });
            }
        }
        return SearchRules { match_mode: MatchMode::All, rules, root_scope_omitted: false };
    }

    SearchRules { match_mode: MatchMode::Any, rules: field_rules, root_scope_omitted: true }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use time::Month;

    use super::*;
    use crate::i18n::Lang;
    use crate::notation::read_document;
    use crate::project::{
        COLLECTIONS, CustomFieldType, MetaChange, Place, Repair, RepairKind, StoreError, Template, ValueKind,
        WritingMode,
    };
    use crate::targets::DocumentTarget;
    use crate::watch::Batch;

    fn flush(p: &Project) {
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }

    fn day(y: i32, m: Month, d: u8) -> Day {
        Day::from_calendar_date(y, m, d).unwrap()
    }

    fn ts_on_local_day(d: Day, hour: u8) -> Timestamp {
        let dt = d.with_hms(hour, 0, 0).unwrap().assume_offset(timestamp::local_offset());
        Timestamp::from_unix(dt.unix_timestamp()).unwrap()
    }

    #[test]
    fn collection_ref_serde_round_trip() {
        let refs = [
            CollectionRef::User("col-01".into()),
            CollectionRef::RecentlyEdited,
            CollectionRef::SearchResults,
        ];
        for r in refs {
            let json = serde_json::to_string(&r).unwrap();
            let back: CollectionRef = serde_json::from_str(&json).unwrap();
            assert_eq!(back, r);
        }
        assert_eq!(serde_json::to_string(&CollectionRef::RecentlyEdited).unwrap(), "\"recently_edited\"");
        assert_eq!(serde_json::to_string(&CollectionRef::SearchResults).unwrap(), "\"search_results\"");
    }

    #[test]
    fn toml_round_trip_covers_all_rules_and_preserves_unknown_keys() {
        let id_a = ItemId::parse("01JCG8M3E7A4QX2T9K5W6B8RZD").unwrap();
        let id_b = ItemId::parse("01JCG8K0Q4AAAAAAAAAAAAAAAA").unwrap();
        let d1 = day(2026, Month::November, 1);
        let d2 = day(2026, Month::November, 11);

        let all_rules = vec![
            Rule::Text { field: TextRuleField::Title, op: TextRuleOp::Contains, value: "夜".into() },
            Rule::Text { field: TextRuleField::Text, op: TextRuleOp::NotContains, value: "朝".into() },
            Rule::Text { field: TextRuleField::Synopsis, op: TextRuleOp::Matches, value: "^第[0-9]+話".into() },
            Rule::Text { field: TextRuleField::Notes, op: TextRuleOp::Contains, value: "伏線".into() },
            Rule::Label(RefRuleOp::Is("lbl-01".into())),
            Rule::Label(RefRuleOp::IsNot("lbl-02".into())),
            Rule::Label(RefRuleOp::IsEmpty),
            Rule::Status(RefRuleOp::Is("st-01".into())),
            Rule::Status(RefRuleOp::IsNot("st-04".into())),
            Rule::Status(RefRuleOp::IsEmpty),
            Rule::Keywords(KeywordsRuleOp::Includes("kw-01".into())),
            Rule::Keywords(KeywordsRuleOp::NotIncludes("kw-02".into())),
            Rule::Keywords(KeywordsRuleOp::IsEmpty),
            Rule::CustomField { field_id: "cf-1".into(), op: CustomRuleOp::Contains("雨".into()) },
            Rule::CustomField { field_id: "cf-1".into(), op: CustomRuleOp::NotContains("晴".into()) },
            Rule::CustomField { field_id: "cf-2".into(), op: CustomRuleOp::Equals("42".into()) },
            Rule::CustomField { field_id: "cf-2".into(), op: CustomRuleOp::Gt("10".into()) },
            Rule::CustomField { field_id: "cf-2".into(), op: CustomRuleOp::Lt("100.5".into()) },
            Rule::CustomField { field_id: "cf-3".into(), op: CustomRuleOp::Before(d1) },
            Rule::CustomField { field_id: "cf-3".into(), op: CustomRuleOp::After(d2) },
            Rule::CustomField { field_id: "cf-4".into(), op: CustomRuleOp::IsChecked },
            Rule::CustomField { field_id: "cf-4".into(), op: CustomRuleOp::IsNotChecked },
            Rule::CustomField { field_id: "cf-5".into(), op: CustomRuleOp::Is("opt-01".into()) },
            Rule::CustomField { field_id: "cf-5".into(), op: CustomRuleOp::IsNot("opt-02".into()) },
            Rule::CustomField { field_id: "cf-5".into(), op: CustomRuleOp::IsEmpty },
            Rule::Kind { op: KindRuleOp::Is, kind: ItemKind::Text },
            Rule::Kind { op: KindRuleOp::IsNot, kind: ItemKind::Folder },
            Rule::Characters { op: NumCompareOp::Gt, value: 1500 },
            Rule::Characters { op: NumCompareOp::Lt, value: 6000 },
            Rule::Target(TargetRuleOp::IsSet),
            Rule::Target(TargetRuleOp::IsMet),
            Rule::Target(TargetRuleOp::IsNotMet),
            Rule::Timestamp { field: TimeRuleField::Created, op: TimeRuleOp::Before(d1) },
            Rule::Timestamp { field: TimeRuleField::Created, op: TimeRuleOp::After(d2) },
            Rule::Timestamp { field: TimeRuleField::Modified, op: TimeRuleOp::WithinDays(7) },
            Rule::Location { op: LocationRuleOp::Inside, container: id_b.clone() },
            Rule::Location { op: LocationRuleOp::NotInside, container: id_a.clone() },
            Rule::IncludeInExport(true),
            Rule::IncludeInExport(false),
        ];

        let file = CollectionsFile::new(vec![
            Collection {
                id: "col-01".into(),
                name: "回想シーン".into(),
                color: Some("#5B8DEF".into()),
                kind: CollectionKind::Manual { items: vec![id_a.clone(), id_b.clone()] },
            },
            Collection {
                id: "col-02".into(),
                name: "全部入り".into(),
                color: None,
                kind: CollectionKind::Rules { match_mode: MatchMode::Any, rules: all_rules.clone() },
            },
        ]);

        let raw = file.to_toml();
        let parsed = CollectionsFile::from_toml(&raw).unwrap();
        assert_eq!(parsed.collections, file.collections);

        let future_toml = format!(
            r##"
future_top = "keep-me"

[[collection]]
id = "col-01"
name = "回想シーン"
color = "#5B8DEF"
future_badge = "star"
type = "manual"
items = ["{id_a}"]

[[collection]]
id = "col-02"
name = "未完成"
type = "rules"
match = "all"
rules = [
  {{ field = "status", op = "is_not", value = "st-04" }},
  {{ field = "future_metric", op = "magic", value = "yes" }},
]

[[collection]]
id = "col-03"
name = "Future Smart"
type = "smart_v2"
query = "x > 1"
"##
        );
        let mut loaded = CollectionsFile::from_toml(&future_toml).unwrap();
        assert_eq!(loaded.collections.len(), 2);
        assert_eq!(loaded.next_id(), "col-04");
        loaded.collections[0].name = "回想シーン改".into();
        let rewritten = loaded.to_toml();
        assert!(rewritten.contains("future_top = \"keep-me\""), "{rewritten}");
        assert!(rewritten.contains("future_badge = \"star\""), "{rewritten}");
        assert!(rewritten.contains("回想シーン改"), "{rewritten}");
        assert!(rewritten.contains("future_metric"), "{rewritten}");
        assert!(rewritten.contains("type = \"smart_v2\""), "{rewritten}");
        assert!(rewritten.contains("query = \"x > 1\""), "{rewritten}");
    }

    #[test]
    fn evaluate_rules_covers_all_cl3_fields_operators_match_modes_and_trash() {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "Novel", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let ms = p.manifest().manuscript.clone();
        let rs = p.manifest().research.clone();

        let kw_a = p.add_value(ValueKind::Keyword, "回想", "");
        let kw_b = p.add_value(ValueKind::Keyword, "決戦", "");
        let cf_text = p.add_custom_field("場所", CustomFieldType::Text).unwrap();
        let cf_num = p.add_custom_field("話数", CustomFieldType::Number).unwrap();
        let cf_date = p.add_custom_field("作中日付", CustomFieldType::Date).unwrap();
        let cf_check = p.add_custom_field("校正済", CustomFieldType::Checkbox).unwrap();
        let cf_choice = p.add_custom_field("視点", CustomFieldType::Choice).unwrap();
        let opt_1 = p.add_choice_option(&cf_choice, "主人公", None).unwrap();
        let opt_2 = p.add_choice_option(&cf_choice, "相棒", None).unwrap();

        let ch1 = p.create_item(ItemKind::Folder, "第一章", Place::LastIn(ms.clone())).unwrap();
        let ep1 = p.create_item(ItemKind::Text, "Episode 1", Place::LastIn(ch1.clone())).unwrap();
        let ep2 = p.create_item(ItemKind::Text, "Episode 2", Place::LastIn(ch1.clone())).unwrap();
        let note = p.create_item(ItemKind::Text, "Memo ABC", Place::LastIn(rs.clone())).unwrap();
        let img = p.create_item(ItemKind::Image, "Map", Place::LastIn(rs.clone())).unwrap();
        let trashed = p.create_item(ItemKind::Text, "Episode 1 trashed", Place::LastIn(ms.clone())).unwrap();
        p.move_to_trash(std::slice::from_ref(&trashed)).unwrap();

        p.set_meta(std::slice::from_ref(&ep1), MetaChange::Label(Some("lbl-01".into()))).unwrap();
        p.set_meta(std::slice::from_ref(&ep1), MetaChange::Status(Some("st-04".into()))).unwrap();
        p.set_meta(std::slice::from_ref(&ep2), MetaChange::Status(Some("st-02".into()))).unwrap();
        p.set_meta(std::slice::from_ref(&ep1), MetaChange::Keywords(vec![kw_a.clone()])).unwrap();
        p.set_meta(std::slice::from_ref(&ep2), MetaChange::Keywords(vec![kw_a.clone(), kw_b.clone()])).unwrap();
        p.set_meta(std::slice::from_ref(&ep1), MetaChange::Target(DocumentTarget::new(1000, None))).unwrap();
        p.set_meta(std::slice::from_ref(&ep2), MetaChange::Target(DocumentTarget::new(1000, None))).unwrap();
        p.set_meta(std::slice::from_ref(&note), MetaChange::IncludeInExport(false)).unwrap();

        let d_early = day(2025, Month::March, 10);
        let d_late = day(2026, Month::August, 20);
        p.set_meta(
            std::slice::from_ref(&ep1),
            MetaChange::Custom { field: cf_text.clone(), value: Some(CustomValue::Text("東京駅 ＡＢＣ".into())) },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&ep1),
            MetaChange::Custom {
                field: cf_num.clone(),
                value: Some(CustomValue::Number(CustomNumber::new(10.0).unwrap())),
            },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&ep2),
            MetaChange::Custom {
                field: cf_num.clone(),
                value: Some(CustomValue::Number(CustomNumber::new(25.5).unwrap())),
            },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&ep1),
            MetaChange::Custom { field: cf_date.clone(), value: Some(CustomValue::Date(d_early)) },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&ep2),
            MetaChange::Custom { field: cf_date.clone(), value: Some(CustomValue::Date(d_late)) },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&ep1),
            MetaChange::Custom { field: cf_check.clone(), value: Some(CustomValue::Checkbox(true)) },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&ep1),
            MetaChange::Custom { field: cf_choice.clone(), value: Some(CustomValue::Choice(opt_1.clone())) },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&ep2),
            MetaChange::Custom { field: cf_choice.clone(), value: Some(CustomValue::Choice(opt_2.clone())) },
        )
        .unwrap();

        let now = ts_on_local_day(day(2026, Month::June, 15), 12);
        let mod_recent = ts_on_local_day(day(2026, Month::June, 12), 12);
        let mod_old = ts_on_local_day(day(2026, Month::May, 1), 12);
        let mod_future = ts_on_local_day(day(2026, Month::June, 20), 12);

        let mut data = EvalData::default();
        data.texts.insert(ep1.clone(), "雨が降る夜、Ｈｅｌｌｏの世界".into());
        data.texts.insert(ep2.clone(), "晴れた朝".into());
        data.synopses.insert(ep1.clone(), "主人公が旅立つ".into());
        data.notes.insert(note.clone(), "重要メモ: 42".into());
        data.chars.insert(ep1.clone(), 1200);
        data.chars.insert(ep2.clone(), 400);
        data.modified.insert(ep1.clone(), mod_recent);
        data.modified.insert(ep2.clone(), mod_old);
        data.modified.insert(note.clone(), mod_future);

        let eval = |mode, rules: &[Rule]| evaluate_rules(&p, mode, rules, &data, now);

        assert!(eval(MatchMode::All, &[]).is_empty());
        assert!(eval(MatchMode::Any, &[]).is_empty());

        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::Text { field: TextRuleField::Title, op: TextRuleOp::Contains, value: "ｅｐｉｓｏｄｅ".into() }],
            ),
            vec![ep1.clone(), ep2.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: "hello".into() }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::Text { field: TextRuleField::Synopsis, op: TextRuleOp::Contains, value: "旅立つ".into() }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::Text { field: TextRuleField::Notes, op: TextRuleOp::Matches, value: r":\s*\d+$".into() }],
            ),
            vec![note.clone()]
        );
        assert!(
            eval(
                MatchMode::All,
                &[Rule::Text { field: TextRuleField::Title, op: TextRuleOp::Matches, value: "[invalid".into() }],
            )
            .is_empty()
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[
                    Rule::Location { op: LocationRuleOp::Inside, container: ch1.clone() },
                    Rule::Text { field: TextRuleField::Text, op: TextRuleOp::NotContains, value: "雨".into() },
                ],
            ),
            vec![ep2.clone()]
        );

        assert_eq!(eval(MatchMode::All, &[Rule::Label(RefRuleOp::Is("lbl-01".into()))]), vec![ep1.clone()]);
        assert_eq!(
            eval(MatchMode::All, &[Rule::Label(RefRuleOp::IsEmpty)]),
            vec![ch1.clone(), ep2.clone(), note.clone(), img.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[
                    Rule::Location { op: LocationRuleOp::Inside, container: ms.clone() },
                    Rule::Status(RefRuleOp::IsNot("st-04".into())),
                ],
            ),
            vec![ch1.clone(), ep2.clone()]
        );

        assert_eq!(
            eval(MatchMode::All, &[Rule::Keywords(KeywordsRuleOp::Includes(kw_a.clone()))]),
            vec![ep1.clone(), ep2.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[
                    Rule::Keywords(KeywordsRuleOp::Includes(kw_a.clone())),
                    Rule::Keywords(KeywordsRuleOp::NotIncludes(kw_b.clone())),
                ],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(MatchMode::All, &[Rule::Keywords(KeywordsRuleOp::IsEmpty)]),
            vec![ch1.clone(), note.clone(), img.clone()]
        );

        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField { field_id: cf_text.clone(), op: CustomRuleOp::Contains("abc".into()) }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField { field_id: cf_text.clone(), op: CustomRuleOp::Equals("東京駅 ＡＢＣ".into()) }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField { field_id: cf_num.clone(), op: CustomRuleOp::Gt("１５".into()) }],
            ),
            vec![ep2.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField { field_id: cf_num.clone(), op: CustomRuleOp::Lt("20".into()) }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField { field_id: cf_num.clone(), op: CustomRuleOp::Equals("25.5".into()) }],
            ),
            vec![ep2.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField {
                    field_id: cf_date.clone(),
                    op: CustomRuleOp::Before(day(2026, Month::January, 1)),
                }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField {
                    field_id: cf_date.clone(),
                    op: CustomRuleOp::After(day(2026, Month::January, 1)),
                }],
            ),
            vec![ep2.clone()]
        );
        assert_eq!(
            eval(MatchMode::All, &[Rule::CustomField { field_id: cf_check.clone(), op: CustomRuleOp::IsChecked }]),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField { field_id: cf_check.clone(), op: CustomRuleOp::IsNotChecked }],
            ),
            vec![ch1.clone(), ep2.clone(), note.clone(), img.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::CustomField { field_id: cf_choice.clone(), op: CustomRuleOp::Is(opt_1.clone()) }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[
                    Rule::Location { op: LocationRuleOp::Inside, container: ch1.clone() },
                    Rule::CustomField { field_id: cf_choice.clone(), op: CustomRuleOp::IsNot(opt_1.clone()) },
                ],
            ),
            vec![ep2.clone()]
        );
        assert_eq!(
            eval(MatchMode::All, &[Rule::CustomField { field_id: cf_choice.clone(), op: CustomRuleOp::IsEmpty }]),
            vec![ch1.clone(), note.clone(), img.clone()]
        );
        assert!(
            eval(MatchMode::All, &[Rule::CustomField { field_id: "missing-cf".into(), op: CustomRuleOp::IsEmpty }])
                .is_empty()
        );

        assert_eq!(eval(MatchMode::All, &[Rule::Kind { op: KindRuleOp::Is, kind: ItemKind::Image }]), vec![img.clone()]);
        assert_eq!(
            eval(MatchMode::All, &[Rule::Kind { op: KindRuleOp::Is, kind: ItemKind::Folder }]),
            vec![ch1.clone()]
        );
        assert_eq!(
            eval(MatchMode::All, &[Rule::Kind { op: KindRuleOp::IsNot, kind: ItemKind::Text }]),
            vec![ch1.clone(), img.clone()]
        );

        assert_eq!(
            eval(MatchMode::All, &[Rule::Characters { op: NumCompareOp::Gt, value: 500 }]),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[
                    Rule::Location { op: LocationRuleOp::Inside, container: ch1.clone() },
                    Rule::Characters { op: NumCompareOp::Lt, value: 500 },
                ],
            ),
            vec![ep2.clone()]
        );
        assert_eq!(eval(MatchMode::All, &[Rule::Target(TargetRuleOp::IsSet)]), vec![ep1.clone(), ep2.clone()]);
        assert_eq!(eval(MatchMode::All, &[Rule::Target(TargetRuleOp::IsMet)]), vec![ep1.clone()]);
        assert_eq!(eval(MatchMode::All, &[Rule::Target(TargetRuleOp::IsNotMet)]), vec![ep2.clone()]);

        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::Timestamp { field: TimeRuleField::Modified, op: TimeRuleOp::WithinDays(7) }],
            ),
            vec![ep1.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::Timestamp {
                    field: TimeRuleField::Modified,
                    op: TimeRuleOp::Before(day(2026, Month::June, 1)),
                }],
            ),
            vec![ep2.clone()]
        );
        assert_eq!(
            eval(
                MatchMode::All,
                &[Rule::Timestamp {
                    field: TimeRuleField::Modified,
                    op: TimeRuleOp::After(day(2026, Month::June, 15)),
                }],
            ),
            vec![note.clone()]
        );

        assert_eq!(
            eval(MatchMode::All, &[Rule::Location { op: LocationRuleOp::Inside, container: ch1.clone() }]),
            vec![ep1.clone(), ep2.clone()]
        );
        assert_eq!(
            eval(MatchMode::All, &[Rule::Location { op: LocationRuleOp::NotInside, container: ms.clone() }]),
            vec![note.clone(), img.clone()]
        );

        assert_eq!(eval(MatchMode::All, &[Rule::IncludeInExport(false)]), vec![note.clone()]);

        assert_eq!(
            eval(
                MatchMode::Any,
                &[
                    Rule::IncludeInExport(false),
                    Rule::Label(RefRuleOp::Is("lbl-01".into())),
                    Rule::Kind { op: KindRuleOp::Is, kind: ItemKind::Image },
                ],
            ),
            vec![ep1, note, img]
        );
    }

    #[test]
    fn eval_needs_and_load_from_project_read_only_requested_disk_fields() {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "DiskTest", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let ms = p.manifest().manuscript.clone();
        let ep = p.create_item(ItemKind::Text, "第一話", Place::LastIn(ms)).unwrap();
        p.save_text(&ep, read_document("｜鏤刻《るこく》の街\n静かな夜"), Vec::new());
        p.save_plain(&ep, TextKind::Synopsis, "旅の始まり");
        p.save_plain(&ep, TextKind::Notes, "確認事項");
        flush(&p);

        let mem_only = EvalNeeds::for_rules(&[
            Rule::Status(RefRuleOp::IsNot("st-04".into())),
            Rule::Target(TargetRuleOp::IsSet),
        ]);
        assert!(!mem_only.needs_disk());
        let empty = EvalData::load_from_project(&p, &mem_only);
        assert!(empty.texts.is_empty() && empty.chars.is_empty() && empty.modified.is_empty());

        let disk_rules = vec![
            Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: "鏤刻の街".into() },
            Rule::Text { field: TextRuleField::Synopsis, op: TextRuleOp::Contains, value: "旅".into() },
            Rule::Text { field: TextRuleField::Notes, op: TextRuleOp::Contains, value: "確認".into() },
            Rule::Target(TargetRuleOp::IsNotMet),
            Rule::Timestamp { field: TimeRuleField::Modified, op: TimeRuleOp::WithinDays(1) },
        ];
        let needs = EvalNeeds::for_rules(&disk_rules);
        assert!(needs.text && needs.synopsis && needs.notes && needs.chars && needs.modified);
        let data = EvalData::load_from_project(&p, &needs);
        assert_eq!(data.texts.get(&ep).map(String::as_str), Some("鏤刻の街\n静かな夜"));
        assert_eq!(data.synopses.get(&ep).map(String::as_str), Some("旅の始まり"));
        assert_eq!(data.notes.get(&ep).map(String::as_str), Some("確認事項"));
        assert_eq!(data.chars.get(&ep).copied(), Some(8));
        assert!(data.modified.contains_key(&ep));

        let matches = evaluate_rules(
            &p,
            MatchMode::All,
            &[Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: "鏤刻の街".into() }],
            &data,
            Timestamp::now(),
        );
        assert_eq!(matches, vec![ep]);
    }

    #[test]
    fn recently_edited_orders_descending_tie_breaks_by_id_and_caps_at_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "Recent", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let rs = p.manifest().research.clone();

        let mut docs = Vec::new();
        for i in 0..35 {
            docs.push(p.create_item(ItemKind::Text, &format!("Doc {i}"), Place::LastIn(ms.clone())).unwrap());
        }
        let img = p.create_item(ItemKind::Image, "Cover", Place::LastIn(rs.clone())).unwrap();
        let trashed = p.create_item(ItemKind::Text, "Deleted", Place::LastIn(ms.clone())).unwrap();
        p.move_to_trash(std::slice::from_ref(&trashed)).unwrap();

        let mut modified = HashMap::new();
        let base = 1_700_000_000i64;
        for (i, id) in docs.iter().enumerate() {
            let secs = if i >= 33 { base + 1000 } else { base + i as i64 };
            modified.insert(id.clone(), Timestamp::from_unix(secs).unwrap());
        }
        modified.insert(ms.clone(), Timestamp::from_unix(base + 5000).unwrap());
        modified.insert(img, Timestamp::from_unix(base + 5000).unwrap());
        modified.insert(trashed, Timestamp::from_unix(base + 5000).unwrap());

        let top = recently_edited(&p, &modified, RECENTLY_EDITED_LIMIT);
        assert_eq!(top.len(), 30);
        let mut tied = [docs[33].clone(), docs[34].clone()];
        tied.sort();
        assert_eq!(top[0], tied[1]);
        assert_eq!(top[1], tied[0]);
        assert_eq!(top[2], docs[32]);
        assert_eq!(top[29], docs[5]);
    }

    #[test]
    fn rules_from_search_handles_fields_keywords_regex_and_excluded_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "Search", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let ms = p.manifest().manuscript.clone();
        let rs = p.manifest().research.clone();
        let kw = p.add_value(ValueKind::Keyword, "回想シーン", "");

        let q = Query::new("回想");
        let res = rules_from_search(&q, &Field::ALL, &HashSet::new(), &p);
        assert_eq!(res.match_mode, MatchMode::Any);
        assert!(!res.root_scope_omitted);
        assert_eq!(res.rules.len(), 5);
        assert!(res.rules.contains(&Rule::Keywords(KeywordsRuleOp::Includes(kw))));

        let mut skip_rs = HashSet::new();
        skip_rs.insert(rs.clone());
        let res = rules_from_search(&q, &[Field::Text], &skip_rs, &p);
        assert_eq!(res.match_mode, MatchMode::All);
        assert!(!res.root_scope_omitted);
        assert_eq!(
            res.rules,
            vec![
                Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: "回想".into() },
                Rule::Location { op: LocationRuleOp::Inside, container: ms.clone() },
            ]
        );

        let res = rules_from_search(&q, &[Field::Title, Field::Text], &skip_rs, &p);
        assert_eq!(res.match_mode, MatchMode::Any);
        assert!(res.root_scope_omitted);
        assert_eq!(
            res.rules,
            vec![
                Rule::Text { field: TextRuleField::Title, op: TextRuleOp::Contains, value: "回想".into() },
                Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: "回想".into() },
            ]
        );

        let wn_dir = tempfile::tempdir().unwrap();
        let wn_root =
            Project::create(wn_dir.path(), "WN", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
        let wn = Project::open_unlocked(&wn_root, Lang::Ja).unwrap();
        let wn_rs = wn.manifest().research.clone();
        let mut skip_wn_rs = HashSet::new();
        skip_wn_rs.insert(wn_rs.clone());
        let rq = Query { regex: true, ..Query::new("第[0-9]+話") };
        let res = rules_from_search(&rq, &[Field::Title], &skip_wn_rs, &wn);
        assert_eq!(res.match_mode, MatchMode::All);
        assert!(!res.root_scope_omitted);
        assert_eq!(
            res.rules,
            vec![
                Rule::Text { field: TextRuleField::Title, op: TextRuleOp::Matches, value: "第[0-9]+話".into() },
                Rule::Location { op: LocationRuleOp::NotInside, container: wn_rs },
            ]
        );
    }

    #[test]
    fn web_novel_template_creates_unfinished_collection_cl8() {
        for (lang, expected_name) in [(Lang::Ja, "未完成"), (Lang::En, "Unfinished")] {
            let dir = tempfile::tempdir().unwrap();
            let root = Project::create(dir.path(), "WebNovel", Template::WebNovel, WritingMode::Vertical, lang).unwrap();
            assert!(root.join(COLLECTIONS).is_file());
            let mut p = Project::open_unlocked(&root, lang).unwrap();
            assert_eq!(p.collections().len(), 1);
            let col = &p.collections()[0];
            assert_eq!(col.id, "col-01");
            assert_eq!(col.name, expected_name);
            let ms = p.manifest().manuscript.clone();
            assert_eq!(
                col.kind,
                CollectionKind::Rules {
                    match_mode: MatchMode::All,
                    rules: vec![
                        Rule::Status(RefRuleOp::IsNot("st-04".into())),
                        Rule::Location { op: LocationRuleOp::Inside, container: ms.clone() },
                    ],
                }
            );

            let ch1 = p.children(&ms)[0].clone();
            let ep1 = p.children(&ch1)[0].clone();
            let rs = p.manifest().research.clone();
            let _note = p.create_item(ItemKind::Text, "Note", Place::LastIn(rs)).unwrap();

            let CollectionKind::Rules { match_mode, rules } = &p.collections()[0].kind else { unreachable!() };
            let got = evaluate_rules(&p, *match_mode, rules, &EvalData::default(), Timestamp::now());
            assert_eq!(got, vec![ch1.clone(), ep1.clone()]);

            p.set_meta(std::slice::from_ref(&ep1), MetaChange::Status(Some("st-04".into()))).unwrap();
            let CollectionKind::Rules { match_mode, rules } = &p.collections()[0].kind else { unreachable!() };
            let got = evaluate_rules(&p, *match_mode, rules, &EvalData::default(), Timestamp::now());
            assert_eq!(got, vec![ch1]);
        }

        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "Blank", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        assert!(!root.join(COLLECTIONS).exists());
        let p = Project::open_unlocked(&root, Lang::En).unwrap();
        assert!(p.collections().is_empty());
    }

    #[test]
    fn manual_collections_crud_trash_restore_and_permanent_delete_cl1_cl6() {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "Manual", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let ms = p.manifest().manuscript.clone();
        let a = p.create_item(ItemKind::Text, "A", Place::LastIn(ms.clone())).unwrap();
        let b = p.create_item(ItemKind::Text, "B", Place::LastIn(ms.clone())).unwrap();
        let c = p.create_item(ItemKind::Text, "C", Place::LastIn(ms.clone())).unwrap();

        assert_eq!(
            p.create_collection("   ", None, CollectionKind::Manual { items: Vec::new() }),
            Err(StoreError::EmptyName)
        );
        let c1 = p
            .create_collection(" 回想 ", Some("#5B8DEF".into()), CollectionKind::Manual { items: vec![a.clone(), a.clone(), ms.clone()] })
            .unwrap();
        assert_eq!(c1, "col-01");
        assert_eq!(p.manual_collection_members(&c1), vec![a.clone()]);

        let c2 = p
            .create_collection(
                "未完成",
                None,
                CollectionKind::Rules { match_mode: MatchMode::All, rules: Vec::new() },
            )
            .unwrap();
        assert_eq!(c2, "col-02");

        assert_eq!(p.add_to_collection(&c2, std::slice::from_ref(&b)), Err(StoreError::CannotHold));
        let missing = ItemId::parse("missing").unwrap();
        assert_eq!(p.add_to_collection(&c1, &[b.clone(), c.clone(), a.clone(), ms.clone(), missing]).unwrap(), 2);
        assert_eq!(p.manual_collection_members(&c1), vec![a.clone(), b.clone(), c.clone()]);

        p.reorder_collections(&[c2.clone(), c1.clone()]).unwrap();
        assert_eq!(p.collections().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["col-02", "col-01"]);

        p.move_to_trash(std::slice::from_ref(&b)).unwrap();
        assert_eq!(p.manual_collection_members(&c1), vec![a.clone(), c.clone()]);
        p.reorder_collection_items(&c1, &[c.clone(), a.clone()]).unwrap();
        assert_eq!(p.manual_collection_members(&c1), vec![c.clone(), a.clone()]);

        p.restore_from_trash(&b).unwrap();
        assert_eq!(p.manual_collection_members(&c1), vec![c.clone(), b.clone(), a.clone()]);

        p.move_to_trash(std::slice::from_ref(&b)).unwrap();
        assert_eq!(p.delete_from_trash(std::slice::from_ref(&b)).unwrap(), 1);
        flush(&p);
        let reopened = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let CollectionKind::Manual { items } = &reopened.collection(&c1).unwrap().kind else { panic!("expected manual") };
        assert_eq!(items, &[c.clone(), a.clone()]);

        assert_eq!(p.remove_from_collection(&c1, std::slice::from_ref(&a)).unwrap(), 1);
        assert!(p.item(&a).is_some());
        assert_eq!(p.manual_collection_members(&c1), vec![c.clone()]);

        p.update_collection(&c1, "伏線", None, CollectionKind::Manual { items: vec![c.clone()] }).unwrap();
        assert_eq!(p.collection(&c1).unwrap().name, "伏線");
        assert_eq!(p.collection(&c1).unwrap().color, None);
        p.delete_collection(&c2).unwrap();
        assert!(p.collection(&c2).is_none());
        flush(&p);
        let reopened2 = Project::open_unlocked(&root, Lang::Ja).unwrap();
        assert_eq!(reopened2.collections().len(), 1);
        assert_eq!(reopened2.collections()[0].name, "伏線");
    }

    #[test]
    fn rescan_reloads_external_collections_and_load_survives_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "Rescan", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
        let cpath = root.join(COLLECTIONS);

        let external = r#"
[[collection]]
id = "col-01"
name = "External"
type = "manual"
items = []
"#;
        fs::write(&cpath, external).unwrap();
        let mut batch = Batch::default();
        batch.paths.insert(cpath.clone());
        let scan = p.scanner().scan(&batch);
        let res = p.apply_scan(scan, Lang::En);
        assert!(res.tree);
        assert_eq!(p.collections().len(), 1);
        assert_eq!(p.collections()[0].name, "External");

        fs::write(&cpath, "[[collection\nbroken = [").unwrap();
        let scan = p.scanner().scan(&batch);
        let res = p.apply_scan(scan, Lang::En);
        assert!(!res.tree);
        assert_eq!(p.collections().len(), 1);

        let corrupt = Project::open_unlocked(&root, Lang::En).unwrap();
        assert!(corrupt.collections().is_empty());
        assert!(corrupt.repairs().contains(&Repair {
            item: COLLECTIONS.to_string(),
            kind: RepairKind::UnreadableMetadata,
        }));

        fs::remove_file(&cpath).unwrap();
        let scan = p.scanner().scan(&batch);
        let res = p.apply_scan(scan, Lang::En);
        assert!(res.tree);
        assert!(p.collections().is_empty());
    }
}
