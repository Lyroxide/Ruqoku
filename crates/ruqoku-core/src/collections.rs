//! Collections: manual lists, rule-based queries, built-in dynamic views and
//! persistence in the project's collection tables.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item as TItem, Table, Value, value};

use crate::appearances::Cast;
use crate::project::{CustomFieldKind, CustomNumber, CustomValue, Item, ItemId, ItemKind, Project, ordered_toml, rows};
use crate::search::{Field, Matcher, Query, QueryOptions};
use crate::timestamp::{self, Day, Timestamp};
use crate::util;

const RECENTLY_EDITED_LIMIT: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionRef {
    User(String),
    RecentlyEdited,
    SearchResults,
}

/// What a pane shows: items from the tree or a collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    Items(Vec<ItemId>),
    Collection(CollectionRef),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub kind: CollectionKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionKind {
    Manual { items: Vec<ItemId> },
    Rules { match_mode: MatchMode, rules: Vec<Rule> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextRuleField {
    Title,
    Text,
    Synopsis,
    Notes,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeRuleField {
    Created,
    Modified,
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
    /// The text names the name page `page`. Nothing matches while `page`
    /// is gone or no name page.
    Names { page: ItemId },
}

/// The collection tables, retaining unrecognised settings.
#[derive(Clone, Debug, Default)]
pub struct CollectionsFile {
    toml: DocumentMut,
    pub collections: Vec<Collection>,
    retired: HashSet<String>,
}

impl CollectionsFile {
    pub fn new(collections: Vec<Collection>) -> Self {
        CollectionsFile { toml: DocumentMut::new(), collections, retired: HashSet::new() }
    }

    pub fn from_toml(s: &str) -> Result<Self, toml_edit::TomlError> {
        Ok(Self::from_document(DocumentMut::from_str(s)?))
    }

    pub(crate) fn from_document(d: DocumentMut) -> Self {
        let collections = existing_collection_tables(&d).iter().filter_map(|(id, t)| read_collection(id, t)).collect();
        CollectionsFile { toml: d, collections, retired: HashSet::new() }
    }

    pub fn to_toml(&self) -> String {
        ordered_toml(self.to_document())
    }

    pub(crate) fn to_document(&self) -> DocumentMut {
        let mut d = self.toml.clone();
        let old = existing_collection_tables(&d);
        let mut out = ArrayOfTables::new();

        for col in &self.collections {
            let mut t = old.iter().find(|(id, _)| id == &col.id).map(|(_, t)| t.clone()).unwrap_or_default();
            write_collection_table(&mut t, col);
            out.push(t);
        }

        for (id, t) in old {
            let unknown_type = t
                .get("type")
                .and_then(|v| v.as_str())
                .is_some_and(|ty| ty != "manual" && ty != "rules");
            if unknown_type && !self.collections.iter().any(|c| c.id == id) {
                out.push(t);
            }
        }

        if out.is_empty() {
            d.remove("collection");
        } else {
            d["collection"] = TItem::ArrayOfTables(out);
        }
        d
    }

    /// Removes collection `idx`. Its ID isn't given out again this session,
    /// so undo history that names it can't reach a new collection.
    pub fn remove(&mut self, idx: usize) {
        self.retired.insert(self.collections.remove(idx).id);
    }

    /// Takes `next`, read back from disk, and keeps every ID in use or
    /// retired until now out of [`Self::next_id`] for the session.
    pub fn reload(&mut self, next: CollectionsFile) {
        let mut retired = std::mem::take(&mut self.retired);
        retired.extend(self.collections.drain(..).map(|c| c.id));
        *self = CollectionsFile { retired, ..next };
    }

    /// Generates the next unused `col-01`, `col-02`, ... ID.
    pub fn next_id(&self) -> String {
        let mut used: HashSet<&str> = self.collections.iter().map(|c| c.id.as_str()).collect();
        used.extend(self.retired.iter().map(String::as_str));
        let held: Vec<_> = rows(&self.toml, "collection").map(|(id, _)| id).collect();
        used.extend(held.iter().map(String::as_str));
        (1usize..)
            .map(|n| format!("col-{n:02}"))
            .find(|id| !used.contains(id.as_str()))
            .expect("a free collection id")
    }

    /// Strips `gone` from every manual collection.
    pub fn remove_items(&mut self, gone: &HashSet<&ItemId>) {
        for col in &mut self.collections {
            if let CollectionKind::Manual { items } = &mut col.kind {
                items.retain(|id| !gone.contains(id));
            }
        }
    }
}

fn existing_collection_tables(d: &DocumentMut) -> Vec<(String, Table)> {
    rows(d, "collection").filter(|(id, _)| !id.is_empty()).map(|(id, t)| (id, t.clone())).collect()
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
                t.get("match").and_then(|v| v.as_str()).and_then(util::from_name).unwrap_or(MatchMode::All);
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
            let tf = util::from_name(field)?;
            let ops = [TextRuleOp::Contains, TextRuleOp::NotContains, TextRuleOp::Matches];
            let top = ops.into_iter().find(|o| o.toml_name() == op)?;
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
            let value = int_from_toml(val?)?;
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
            let tf = util::from_name(field)?;
            let top = match op {
                "before" => TimeRuleOp::Before(day_val()?),
                "after" => TimeRuleOp::After(day_val()?),
                "within_days" => TimeRuleOp::WithinDays(int_from_toml(val?)?),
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
        "names" if op == "includes" => Some(Rule::Names { page: ItemId::parse(val?.as_str()?)? }),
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

fn int_from_toml<T: TryFrom<i64> + FromStr>(v: &TItem) -> Option<T> {
    if let Some(i) = v.as_integer() {
        T::try_from(i).ok()
    } else if let Some(s) = v.as_str() {
        s.trim().parse().ok()
    } else {
        None
    }
}

fn write_collection_table(t: &mut Table, col: &Collection) {
    t["id"] = value(&col.id);
    t["name"] = value(&col.name);
    util::set_opt(t, "color", col.color.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(value));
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
            t["match"] = value(util::name_of(match_mode));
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
    let text = |v: &str| Some(Value::from(v));
    let day = |d: &Day| Some(Value::from(timestamp::format_day(*d)));
    let (field, (op, value)): (String, (&str, Option<Value>)) = match rule {
        Rule::Text { field, op, value } => (util::name_of(field), (op.toml_name(), text(value))),
        Rule::Label(op) => ("label".into(), ref_op(op)),
        Rule::Status(op) => ("status".into(), ref_op(op)),
        Rule::Keywords(op) => (
            "keywords".into(),
            match op {
                KeywordsRuleOp::Includes(v) => ("includes", text(v)),
                KeywordsRuleOp::NotIncludes(v) => ("not_includes", text(v)),
                KeywordsRuleOp::IsEmpty => ("is_empty", None),
            },
        ),
        Rule::CustomField { field_id, op } => (
            format!("custom:{field_id}"),
            match op {
                CustomRuleOp::Contains(v) => ("contains", text(v)),
                CustomRuleOp::NotContains(v) => ("not_contains", text(v)),
                CustomRuleOp::Equals(v) => ("equals", text(v)),
                CustomRuleOp::Gt(v) => ("gt", text(v)),
                CustomRuleOp::Lt(v) => ("lt", text(v)),
                CustomRuleOp::Before(d) => ("before", day(d)),
                CustomRuleOp::After(d) => ("after", day(d)),
                CustomRuleOp::IsChecked => ("is_checked", None),
                CustomRuleOp::IsNotChecked => ("is_not_checked", None),
                CustomRuleOp::Is(v) => ("is", text(v)),
                CustomRuleOp::IsNot(v) => ("is_not", text(v)),
                CustomRuleOp::IsEmpty => ("is_empty", None),
            },
        ),
        Rule::Kind { op, kind } => {
            let op = match op {
                KindRuleOp::Is => "is",
                KindRuleOp::IsNot => "is_not",
            };
            ("kind".into(), (op, Some(Value::from(util::name_of(kind)))))
        }
        Rule::Characters { op, value } => {
            let op = match op {
                NumCompareOp::Gt => "gt",
                NumCompareOp::Lt => "lt",
            };
            ("characters".into(), (op, Some(Value::from(i64::try_from(*value).unwrap_or(i64::MAX)))))
        }
        Rule::Target(op) => {
            let op = match op {
                TargetRuleOp::IsSet => "is_set",
                TargetRuleOp::IsMet => "is_met",
                TargetRuleOp::IsNotMet => "is_not_met",
            };
            ("target".into(), (op, None))
        }
        Rule::Timestamp { field, op } => (
            util::name_of(field),
            match op {
                TimeRuleOp::Before(d) => ("before", day(d)),
                TimeRuleOp::After(d) => ("after", day(d)),
                TimeRuleOp::WithinDays(days) => ("within_days", Some(Value::from(i64::from(*days)))),
            },
        ),
        Rule::Location { op, container } => {
            let op = match op {
                LocationRuleOp::Inside => "inside",
                LocationRuleOp::NotInside => "not_inside",
            };
            ("location".into(), (op, text(container.as_str())))
        }
        Rule::IncludeInExport(on) => ("include_in_export".into(), (if *on { "is_on" } else { "is_off" }, None)),
        Rule::Names { page } => ("names".into(), ("includes", text(page.as_str()))),
    };
    let mut inline = InlineTable::new();
    inline.insert("field", Value::from(field));
    inline.insert("op", Value::from(op));
    if let Some(value) = value {
        inline.insert("value", value);
    }
    inline.fmt();
    inline
}

fn ref_op(op: &RefRuleOp) -> (&'static str, Option<Value>) {
    match op {
        RefRuleOp::Is(v) => ("is", Some(Value::from(v.as_str()))),
        RefRuleOp::IsNot(v) => ("is_not", Some(Value::from(v.as_str()))),
        RefRuleOp::IsEmpty => ("is_empty", None),
    }
}

/// Which disk-backed fields a set of rules needs before evaluation, and
/// whether it needs the documents' casts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalNeeds {
    pub text: bool,
    pub synopsis: bool,
    pub notes: bool,
    pub chars: bool,
    pub modified: bool,
    pub casts: bool,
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
                Rule::Names { .. } => needs.casts = true,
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
    pub casts: HashMap<ItemId, Arc<Cast>>,
}

pub fn non_trash_items(project: &Project) -> impl Iterator<Item = ItemId> {
    project.roots_without_trash().into_iter().flat_map(|r| project.subtree(&r).into_iter().skip(1))
}

enum CompiledRule<'a> {
    TextContains { field: TextRuleField, negate: bool, matcher: Option<Matcher> },
    CustomContains { field_id: &'a str, negate: bool, matcher: Option<Matcher> },
    Direct(&'a Rule),
}

impl<'a> CompiledRule<'a> {
    fn compile(rule: &'a Rule) -> Self {
        match rule {
            Rule::Text { field, op, value } => {
                let query = match op {
                    TextRuleOp::Contains | TextRuleOp::NotContains => Query::literal(value),
                    TextRuleOp::Matches => {
                        Query { text: value.clone(), opts: QueryOptions { regex: true, ..Default::default() } }
                    }
                };
                CompiledRule::TextContains {
                    field: *field,
                    negate: *op == TextRuleOp::NotContains,
                    matcher: Matcher::new(&query).ok(),
                }
            }
            Rule::CustomField {
                field_id,
                op: op @ (CustomRuleOp::Contains(value) | CustomRuleOp::NotContains(value)),
            } => CompiledRule::CustomContains {
                field_id,
                negate: matches!(op, CustomRuleOp::NotContains(_)),
                matcher: Matcher::new(&Query::literal(value)).ok(),
            },
            other => CompiledRule::Direct(other),
        }
    }

    fn matches(&self, project: &Project, item: &Item, data: &EvalData, now: Timestamp) -> bool {
        match self {
            CompiledRule::TextContains { field, negate, matcher } => {
                let haystack = text_field_value(item, *field, data);
                let found = matcher.as_ref().is_some_and(|m| m.is_match(haystack));
                if *negate { !found } else { found }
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
                let found = matcher.as_ref().is_some_and(|m| m.first_in(&text).is_some());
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
    let chars = || data.chars.get(&item.id).copied().unwrap_or(0);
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
        Rule::Characters { op, value } => match op {
            NumCompareOp::Gt => chars() > *value,
            NumCompareOp::Lt => chars() < *value,
        },
        Rule::Target(op) => match op {
            TargetRuleOp::IsSet => item.target.is_some(),
            TargetRuleOp::IsMet => item.target.is_some_and(|t| chars() >= t.chars()),
            TargetRuleOp::IsNotMet => item.target.is_some_and(|t| chars() < t.chars()),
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
                TimeRuleOp::WithinDays(days) => active_seconds(t, *days).contains(&now.datetime().unix_timestamp()),
            }
        }
        Rule::Location { op, container } => {
            let inside = project.ancestors(&item.id).any(|p| p == container);
            match op {
                LocationRuleOp::Inside => inside,
                LocationRuleOp::NotInside => !inside,
            }
        }
        Rule::IncludeInExport(expected) => item.include_in_export == *expected,
        Rule::Names { page } => project.is_name_page(page) && data.casts.get(&item.id).is_some_and(|c| c.names(page)),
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

fn active_seconds(at: Timestamp, days: u32) -> std::ops::RangeInclusive<i64> {
    let start = at.datetime().unix_timestamp();
    start..=start + i64::from(days) * 86_400
}

/// The next second when a time window can change membership without an edit.
pub fn next_rule_change(
    project: &Project,
    rules: &[Rule],
    modified: &HashMap<ItemId, Timestamp>,
    now: Timestamp,
) -> Option<i64> {
    let now = now.datetime().unix_timestamp();
    let mut next = None;
    for rule in rules {
        let Rule::Timestamp { field, op: TimeRuleOp::WithinDays(days) } = rule else { continue };
        for id in non_trash_items(project) {
            let at = match field {
                TimeRuleField::Created => project.item(&id).and_then(|i| i.created),
                TimeRuleField::Modified => modified.get(&id).copied(),
            };
            let Some(at) = at else { continue };
            let when = active_seconds(at, *days);
            let change = if now < *when.start() { *when.start() } else { when.end() + 1 };
            if change > now && next.is_none_or(|t| change < t) {
                next = Some(change);
            }
        }
    }
    next
}

/// Evaluates in tree order. With an unchanged tree and rules, only the
/// changed items need their fields read; the rest keep their membership.
pub fn evaluate_rules(
    project: &Project,
    match_mode: MatchMode,
    rules: &[Rule],
    data: &EvalData,
    now: Timestamp,
    previous: Option<(&[ItemId], &HashSet<ItemId>)>,
) -> Vec<ItemId> {
    if rules.is_empty() {
        return Vec::new();
    }
    let mut members = previous.map_or(&[][..], |(items, _)| items).iter().peekable();
    let compiled: Vec<CompiledRule<'_>> = rules.iter().map(CompiledRule::compile).collect();
    non_trash_items(project)
        .filter(|id| {
            let was_member = members.next_if(|old| *old == id).is_some();
            if previous.is_some_and(|(_, dirty)| !dirty.contains(id)) {
                return was_member;
            }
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

/// Recently edited documents outside the trash, newest first, breaking ties by descending ID.
pub fn recently_edited(project: &Project, modified: &HashMap<ItemId, Timestamp>) -> Vec<ItemId> {
    let mut entries: Vec<(&ItemId, Timestamp)> = modified
        .iter()
        .filter(|(id, _)| project.is_document(id) && !project.in_trash(id))
        .map(|(id, &ts)| (id, ts))
        .collect();
    entries.sort_by(|(a_id, a_ts), (b_id, b_ts)| b_ts.cmp(a_ts).then_with(|| b_id.cmp(a_id)));
    entries.truncate(RECENTLY_EDITED_LIMIT);
    entries.into_iter().map(|(id, _)| id.clone()).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchRules {
    pub match_mode: MatchMode,
    pub rules: Vec<Rule>,
    pub root_scope_omitted: bool,
}

pub fn rules_from_search(
    query: &Query,
    fields: &[Field],
    skip_roots: &HashSet<ItemId>,
    project: &Project,
) -> SearchRules {
    let text_op = if query.opts.regex { TextRuleOp::Matches } else { TextRuleOp::Contains };
    let mut field_rules = Vec::new();

    if !query.text.is_empty() {
        for &field in fields {
            let field = match field {
                Field::Title => TextRuleField::Title,
                Field::Text => TextRuleField::Text,
                Field::Synopsis => TextRuleField::Synopsis,
                Field::Notes => TextRuleField::Notes,
                Field::Keywords => {
                    if let Ok(matcher) = Matcher::new(query) {
                        for kw in &project.manifest().keywords {
                            if matcher.first_in(&kw.name).is_some() {
                                field_rules.push(Rule::Keywords(KeywordsRuleOp::Includes(kw.id.clone())));
                            }
                        }
                    }
                    continue;
                }
            };
            let value = if query.opts.regex { query.text.clone() } else { crate::search::decode_breaks(&query.text) };
            field_rules.push(Rule::Text { field, op: text_op, value });
        }
    }

    let (excluded, included): (Vec<_>, Vec<_>) =
        project.roots_without_trash().into_iter().partition(|r| skip_roots.contains(r));
    let several = field_rules.len() > 1;
    let root_scope_omitted = several && !excluded.is_empty();
    if field_rules.len() == 1 && !excluded.is_empty() {
        if let [root] = included.as_slice() {
            field_rules.push(Rule::Location { op: LocationRuleOp::Inside, container: root.clone() });
        } else {
            field_rules.extend(
                excluded.into_iter().map(|container| Rule::Location { op: LocationRuleOp::NotInside, container }),
            );
        }
    }
    let match_mode = if several { MatchMode::Any } else { MatchMode::All };
    SearchRules { match_mode, rules: field_rules, root_scope_omitted }
}

/// The visible order of a manual collection after `items` are dropped into
/// it, for [`Project::place_in_collection`]. `current` is its visible
/// members; `insert_at` places the dropped items among the rest of them.
/// Dropped members keep their collection order and the others follow in
/// drop order. Empty, which keeps the order, when `insert_at` finds no place.
pub fn drop_order(
    current: &[ItemId],
    items: &[ItemId],
    insert_at: impl FnOnce(&[ItemId]) -> Option<usize>,
) -> Vec<ItemId> {
    let dropped: HashSet<&ItemId> = items.iter().collect();
    let (mut moving, mut rest): (Vec<ItemId>, Vec<ItemId>) =
        current.iter().cloned().partition(|id| dropped.contains(id));
    let mut seen: HashSet<&ItemId> = current.iter().collect();
    moving.extend(items.iter().filter(|id| seen.insert(id)).cloned());
    let Some(at) = insert_at(&rest) else { return Vec::new() };
    let at = at.min(rest.len());
    rest.splice(at..at, moving);
    rest
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use time::Month;

    use super::*;
    use crate::i18n::Lang;
    use crate::project::tests::new_project;
    use crate::project::{CustomFieldType, MANIFEST, MetaChange, Place, StoreError, Template, ValueKind, WritingMode};
    use crate::targets::DocumentTarget;
    use crate::watch::Batch;

    fn flush(p: &Project) {
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }

    fn day(y: i32, m: Month, d: u8) -> Day {
        Day::from_calendar_date(y, m, d).unwrap()
    }

    fn ts_on_local_day(d: Day, hour: u8) -> Timestamp {
        let dt = d.with_hms(hour, 0, 0).unwrap().assume_offset(Timestamp::now().to_local().offset());
        Timestamp::from_unix(dt.unix_timestamp()).unwrap()
    }

    #[test]
    fn collection_ref_serde_spelling() {
        assert_eq!(serde_json::to_string(&CollectionRef::RecentlyEdited).unwrap(), "\"recently_edited\"");
        assert_eq!(serde_json::to_string(&CollectionRef::SearchResults).unwrap(), "\"search_results\"");
    }

    #[test]
    fn toml_round_trip_covers_all_rules_and_preserves_unknown_keys() {
        let id_a = ItemId::parse("scene-1").unwrap();
        let id_b = ItemId::parse("scene-2").unwrap();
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
            Rule::Names { page: id_a.clone() },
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
        loaded.collections.reverse();
        let rewritten = loaded.to_toml();
        assert_eq!(CollectionsFile::from_toml(&rewritten).unwrap().collections, loaded.collections);
        assert!(rewritten.contains("future_top = \"keep-me\""), "{rewritten}");
        assert!(rewritten.contains("future_badge = \"star\""), "{rewritten}");
        assert!(rewritten.contains("回想シーン改"), "{rewritten}");
        assert!(rewritten.contains("future_metric"), "{rewritten}");
        assert!(rewritten.contains("type = \"smart_v2\""), "{rewritten}");
        assert!(rewritten.contains("query = \"x > 1\""), "{rewritten}");
    }

    #[test]
    fn evaluate_rules_covers_all_fields_operators_match_modes_and_trash() {
        let (_dir, mut p) = new_project(Template::Blank);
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
        p.set_meta(std::slice::from_ref(&ep1), MetaChange::AddKeyword(kw_a.clone())).unwrap();
        for key in [kw_a.clone(), kw_b.clone()] {
            p.set_meta(std::slice::from_ref(&ep2), MetaChange::AddKeyword(key)).unwrap();
        }
        p.set_meta(std::slice::from_ref(&ep1), MetaChange::Target(DocumentTarget::new(1000, None))).unwrap();
        p.set_meta(std::slice::from_ref(&ep2), MetaChange::Target(DocumentTarget::new(1000, None))).unwrap();
        p.set_meta(std::slice::from_ref(&note), MetaChange::IncludeInExport(false)).unwrap();

        let d_early = day(2025, Month::March, 10);
        let d_late = day(2026, Month::August, 20);
        for (id, field, value) in [
            (&ep1, &cf_text, CustomValue::Text("東京駅 ＡＢＣ".into())),
            (&ep1, &cf_num, CustomValue::Number(CustomNumber::new(10.0).unwrap())),
            (&ep2, &cf_num, CustomValue::Number(CustomNumber::new(25.5).unwrap())),
            (&ep1, &cf_date, CustomValue::Date(d_early)),
            (&ep2, &cf_date, CustomValue::Date(d_late)),
            (&ep1, &cf_check, CustomValue::Checkbox(true)),
            (&ep1, &cf_choice, CustomValue::Choice(opt_1.clone())),
            (&ep2, &cf_choice, CustomValue::Choice(opt_2.clone())),
        ] {
            let change = MetaChange::Custom { field: field.clone(), value: Some(value) };
            p.set_meta(std::slice::from_ref(id), change).unwrap();
        }

        let now = ts_on_local_day(day(2026, Month::June, 15), 12);
        let mod_recent = ts_on_local_day(day(2026, Month::June, 12), 12);
        let mod_old = ts_on_local_day(day(2026, Month::May, 1), 12);
        let mod_future = ts_on_local_day(day(2026, Month::June, 20), 12);

        let mut data = EvalData::default();
        data.texts.insert(ep1.clone(), "雨が降る夜、Ｈｅｌｌｏの世界".into());
        data.texts.insert(ep2.clone(), "晴れた朝\n第一の鐘".into());
        data.synopses.insert(ep1.clone(), "主人公が旅立つ\n\n続き\n".into());
        data.notes.insert(note.clone(), "重要メモ: 42".into());
        data.chars.insert(ep1.clone(), 1200);
        data.chars.insert(ep2.clone(), 400);
        data.modified.insert(ep1.clone(), mod_recent);
        data.modified.insert(ep2.clone(), mod_old);
        data.modified.insert(note.clone(), mod_future);

        let eval = |mode, rules: &[Rule]| evaluate_rules(&p, mode, rules, &data, now, None);

        assert!(eval(MatchMode::All, &[]).is_empty());
        assert!(eval(MatchMode::Any, &[]).is_empty());

        let is = |rules: &[Rule], want: &[&ItemId]| {
            let found = eval(MatchMode::All, rules);
            assert_eq!(found.iter().collect::<Vec<_>>(), want, "{rules:?}");
        };
        let text = |field, op, value: &str| Rule::Text { field, op, value: value.into() };
        let custom = |field: &str, op| Rule::CustomField { field_id: field.into(), op };
        let inside = |container: &ItemId| Rule::Location { op: LocationRuleOp::Inside, container: container.clone() };
        let kind = |op, kind| Rule::Kind { op, kind };
        let modified = |op| Rule::Timestamp { field: TimeRuleField::Modified, op };

        is(&[text(TextRuleField::Title, TextRuleOp::Contains, "ｅｐｉｓｏｄｅ")], &[&ep1, &ep2]);
        is(&[text(TextRuleField::Text, TextRuleOp::Contains, "hello")], &[&ep1]);
        is(&[text(TextRuleField::Text, TextRuleOp::Matches, "^第")], &[&ep2]);
        is(&[text(TextRuleField::Synopsis, TextRuleOp::Contains, "旅立つ")], &[&ep1]);
        is(&[text(TextRuleField::Notes, TextRuleOp::Matches, r":\s*\d+$")], &[&note]);
        is(&[text(TextRuleField::Title, TextRuleOp::Matches, "[invalid")], &[]);
        is(&[text(TextRuleField::Title, TextRuleOp::Matches, r"^episode \d$")], &[&ep1, &ep2]);
        is(&[text(TextRuleField::Synopsis, TextRuleOp::Matches, "^$")], &[&ch1, &ep2, &note, &img]);
        is(&[inside(&ch1), text(TextRuleField::Text, TextRuleOp::NotContains, "雨")], &[&ep2]);

        is(&[Rule::Label(RefRuleOp::Is("lbl-01".into()))], &[&ep1]);
        is(&[Rule::Label(RefRuleOp::IsEmpty)], &[&ch1, &ep2, &note, &img]);
        is(&[inside(&ms), Rule::Status(RefRuleOp::IsNot("st-04".into()))], &[&ch1, &ep2]);

        let has = |keyword: &str| Rule::Keywords(KeywordsRuleOp::Includes(keyword.into()));
        is(&[has(&kw_a)], &[&ep1, &ep2]);
        is(&[has(&kw_a), Rule::Keywords(KeywordsRuleOp::NotIncludes(kw_b.clone()))], &[&ep1]);
        is(&[Rule::Keywords(KeywordsRuleOp::IsEmpty)], &[&ch1, &note, &img]);

        is(&[custom(&cf_text, CustomRuleOp::Contains("abc".into()))], &[&ep1]);
        is(&[custom(&cf_text, CustomRuleOp::Equals("東京駅 ＡＢＣ".into()))], &[&ep1]);
        is(&[custom(&cf_num, CustomRuleOp::Gt("１５".into()))], &[&ep2]);
        is(&[custom(&cf_num, CustomRuleOp::Lt("20".into()))], &[&ep1]);
        is(&[custom(&cf_num, CustomRuleOp::Equals("25.5".into()))], &[&ep2]);
        is(&[custom(&cf_date, CustomRuleOp::Before(day(2026, Month::January, 1)))], &[&ep1]);
        is(&[custom(&cf_date, CustomRuleOp::After(day(2026, Month::January, 1)))], &[&ep2]);
        is(&[custom(&cf_check, CustomRuleOp::IsChecked)], &[&ep1]);
        is(&[custom(&cf_check, CustomRuleOp::IsNotChecked)], &[&ch1, &ep2, &note, &img]);
        is(&[custom(&cf_choice, CustomRuleOp::Is(opt_1.clone()))], &[&ep1]);
        is(&[inside(&ch1), custom(&cf_choice, CustomRuleOp::IsNot(opt_1.clone()))], &[&ep2]);
        is(&[custom(&cf_choice, CustomRuleOp::IsEmpty)], &[&ch1, &note, &img]);
        is(&[custom("missing-cf", CustomRuleOp::IsEmpty)], &[]);

        is(&[kind(KindRuleOp::Is, ItemKind::Image)], &[&img]);
        is(&[kind(KindRuleOp::Is, ItemKind::Folder)], &[&ch1]);
        is(&[kind(KindRuleOp::IsNot, ItemKind::Text)], &[&ch1, &img]);

        is(&[Rule::Characters { op: NumCompareOp::Gt, value: 500 }], &[&ep1]);
        is(&[inside(&ch1), Rule::Characters { op: NumCompareOp::Lt, value: 500 }], &[&ep2]);
        is(&[Rule::Target(TargetRuleOp::IsSet)], &[&ep1, &ep2]);
        is(&[Rule::Target(TargetRuleOp::IsMet)], &[&ep1]);
        is(&[Rule::Target(TargetRuleOp::IsNotMet)], &[&ep2]);

        is(&[modified(TimeRuleOp::WithinDays(7))], &[&ep1]);
        let rolling = [modified(TimeRuleOp::WithinDays(7))];
        let expires = next_rule_change(&p, &rolling, &data.modified, now);
        assert_eq!(expires, Some(mod_recent.datetime().unix_timestamp() + 7 * 86_400 + 1));
        let later = ts_on_local_day(day(2026, Month::June, 19), 13);
        assert_eq!(next_rule_change(&p, &rolling, &data.modified, later), Some(mod_future.datetime().unix_timestamp()));
        assert!(evaluate_rules(&p, MatchMode::All, &rolling, &data, later, None).is_empty());
        is(&[modified(TimeRuleOp::Before(day(2026, Month::June, 1)))], &[&ep2]);
        is(&[modified(TimeRuleOp::After(day(2026, Month::June, 15)))], &[&note]);

        is(&[inside(&ch1)], &[&ep1, &ep2]);
        is(&[Rule::Location { op: LocationRuleOp::NotInside, container: ms.clone() }], &[&note, &img]);

        is(&[Rule::IncludeInExport(false)], &[&note]);

        let any = [
            Rule::IncludeInExport(false),
            Rule::Label(RefRuleOp::Is("lbl-01".into())),
            kind(KindRuleOp::Is, ItemKind::Image),
        ];
        assert_eq!(eval(MatchMode::Any, &any), vec![ep1, note, img]);
    }

    #[test]
    fn a_names_rule_lists_the_documents_that_name_its_page_while_it_is_one() {
        use crate::names::NameIndex;
        use crate::notation;
        let (_dir, mut p) = new_project(Template::Blank);
        let ms = p.manifest().manuscript.clone();
        let rs = p.manifest().research.clone();
        let people = p.create_item(ItemKind::Folder, "登場人物", Place::LastIn(rs)).unwrap();
        p.set_meta(std::slice::from_ref(&people), MetaChange::RecogniseNames(true)).unwrap();
        let girl = p.create_item(ItemKind::Text, "転校生", Place::LastIn(people.clone())).unwrap();
        let boy = p.create_item(ItemKind::Text, "僕", Place::LastIn(people.clone())).unwrap();
        let ep1 = p.create_item(ItemKind::Text, "第一話", Place::LastIn(ms.clone())).unwrap();
        let ep2 = p.create_item(ItemKind::Text, "第二話", Place::LastIn(ms.clone())).unwrap();
        let ep3 = p.create_item(ItemKind::Text, "第三話", Place::LastIn(ms)).unwrap();
        let texts =
            [(&ep1, "転校生が来た。"), (&ep2, "僕は待った。"), (&ep3, "僕と転校生。"), (&boy, "転校生は隣の席。")];
        let index = NameIndex::build(&p);
        let casts = texts
            .into_iter()
            .map(|(id, text)| (id.clone(), Arc::new(Cast::find(&index, id, &notation::read_document(text)))))
            .collect();
        let data = EvalData { casts, ..EvalData::default() };
        let rule = Rule::Names { page: girl.clone() };
        let eval =
            |p: &Project| evaluate_rules(p, MatchMode::All, std::slice::from_ref(&rule), &data, Timestamp::now(), None);
        assert_eq!(eval(&p), [ep1.clone(), ep3.clone(), boy.clone()], "in tree order, name pages too");
        assert_eq!(
            EvalNeeds::for_rules(std::slice::from_ref(&rule)),
            EvalNeeds { casts: true, ..EvalNeeds::default() }
        );

        p.rename(&girl, "美緒").unwrap();
        assert_eq!(eval(&p), [ep1.clone(), ep3.clone(), boy.clone()], "the rule follows the page, not its title");
        let off = crate::project::PageNames { off: true, ..Default::default() };
        p.set_meta(std::slice::from_ref(&girl), MetaChange::Names(off)).unwrap();
        assert!(eval(&p).is_empty(), "a page switched off is no name page");
        p.undo().unwrap().unwrap();
        p.move_to_trash(std::slice::from_ref(&girl)).unwrap();
        assert!(eval(&p).is_empty(), "nor is a page in the trash");
        p.undo().unwrap().unwrap();
        p.set_meta(std::slice::from_ref(&people), MetaChange::RecogniseNames(false)).unwrap();
        assert!(eval(&p).is_empty(), "nor one under a folder no longer marked");
        p.undo().unwrap().unwrap();
        assert_eq!(eval(&p), [ep1, ep3, boy]);
        p.move_to_trash(std::slice::from_ref(&girl)).unwrap();
        p.empty_trash();
        assert!(eval(&p).is_empty(), "nor a page deleted");
    }

    #[test]
    fn recently_edited_orders_descending_tie_breaks_by_id_and_caps_at_limit() {
        let (_dir, mut p) = new_project(Template::Blank);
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

        let top = recently_edited(&p, &modified);
        assert_eq!(top.len(), 30);
        let mut tied = [docs[33].clone(), docs[34].clone()];
        tied.sort();
        assert_eq!(top[0], tied[1]);
        assert_eq!(top[1], tied[0]);
        assert_eq!(top[2], docs[32]);
        assert_eq!(top[29], docs[5]);
    }

    #[test]
    fn contains_rules_store_literal_paths_and_real_breaks() {
        let (_dir, p) = new_project(Template::Blank);
        for text in [r"C:\new", r"\\server\notes", "一\n二"] {
            let query = Query::literal(text);
            let result = rules_from_search(&query, &[Field::Text], &HashSet::new(), &p);
            let stored = Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: text.into() };
            assert_eq!(result.rules, [stored.clone()]);
            let CompiledRule::TextContains { matcher: Some(m), .. } = CompiledRule::compile(&stored) else {
                panic!("literal rule must compile");
            };
            assert!(m.is_match(text));
        }
    }

    #[test]
    fn rules_from_search_handles_fields_keywords_regex_and_excluded_roots() {
        let (_dir, mut p) = new_project(Template::Blank);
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

        let no_keyword = rules_from_search(&Query::new("該当なし"), &[Field::Keywords], &skip_rs, &p);
        assert!(no_keyword.rules.is_empty(), "a scope alone would match every item in it");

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

        let (_wn_dir, wn) = new_project(Template::WebNovel);
        let wn_rs = wn.manifest().research.clone();
        let mut skip_wn_rs = HashSet::new();
        skip_wn_rs.insert(wn_rs.clone());
        let rq = Query { text: "第[0-9]+話".into(), opts: QueryOptions { regex: true, ..Default::default() } };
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
    fn web_novel_template_creates_unfinished_collection() {
        for (lang, expected_name) in [(Lang::Ja, "未完成"), (Lang::En, "Unfinished")] {
            let dir = tempfile::tempdir().unwrap();
            let root =
                Project::create(dir.path(), "WebNovel", Template::WebNovel, WritingMode::Vertical, lang).unwrap();
            assert!(fs::read_to_string(root.join(MANIFEST)).unwrap().contains("[[collection]]"));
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
            let got = evaluate_rules(&p, *match_mode, rules, &EvalData::default(), Timestamp::now(), None);
            assert_eq!(got, vec![ch1.clone(), ep1.clone()]);

            p.set_meta(std::slice::from_ref(&ep1), MetaChange::Status(Some("st-04".into()))).unwrap();
            let CollectionKind::Rules { match_mode, rules } = &p.collections()[0].kind else { unreachable!() };
            let got = evaluate_rules(&p, *match_mode, rules, &EvalData::default(), Timestamp::now(), None);
            assert_eq!(got, vec![ch1]);
        }

        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "Blank", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        assert!(!fs::read_to_string(root.join(MANIFEST)).unwrap().contains("[[collection]]"));
        let p = Project::open_unlocked(&root, Lang::En).unwrap();
        assert!(p.collections().is_empty());
    }

    #[test]
    fn manual_collections_crud_trash_restore_and_permanent_delete() {
        let (root, mut p) = new_project(Template::Blank);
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

        p.move_to_trash(std::slice::from_ref(&b)).unwrap();
        assert_eq!(p.manual_collection_members(&c1), vec![a.clone(), c.clone()]);
        p.reorder_collection_items(&c1, &[c.clone(), a.clone()]).unwrap();
        assert_eq!(p.manual_collection_members(&c1), vec![c.clone(), a.clone()]);

        p.restore_from_trash(std::slice::from_ref(&b)).unwrap();
        assert_eq!(p.manual_collection_members(&c1), vec![c.clone(), b.clone(), a.clone()]);

        p.move_to_trash(std::slice::from_ref(&b)).unwrap();
        assert_eq!(p.delete_planned(Some(std::slice::from_ref(&b)), std::slice::from_ref(&b)).unwrap(), 1);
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
    fn rescan_reloads_external_collections_and_keeps_good_state_on_corruption() {
        let (root, mut p) = new_project(Template::Blank);
        let cpath = root.join(MANIFEST);
        let original = fs::read_to_string(&cpath).unwrap();

        let external = r#"
[[collection]]
id = "col-01"
name = "External"
type = "manual"
items = []
"#;
        fs::write(&cpath, format!("{original}{external}")).unwrap();
        let mut batch = Batch::default();
        batch.paths.insert(cpath.clone());
        let scan = p.scanner().scan(&batch);
        let res = p.apply_scan(scan);
        assert!(res.tree);
        assert_eq!(p.collections().len(), 1);
        assert_eq!(p.collections()[0].name, "External");

        fs::write(&cpath, "[[collection\nbroken = [").unwrap();
        let scan = p.scanner().scan(&batch);
        let res = p.apply_scan(scan);
        assert!(!res.tree);
        assert_eq!(p.collections().len(), 1);

        assert!(Project::open_unlocked(&root, Lang::En).is_err());
        // A partial index must never replace the last valid set of collections.
        fs::write(&cpath, original).unwrap();
        let scan = p.scanner().scan(&batch);
        let res = p.apply_scan(scan);
        assert!(res.tree);
        assert!(p.collections().is_empty());
    }
}
