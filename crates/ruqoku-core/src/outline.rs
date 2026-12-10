//! Pure column configuration, sorting and tree projection for the Outline view (§6.3).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::project::{CustomField, CustomFieldKind, CustomFieldType, CustomNumber, CustomValue, ItemId, Project};
use crate::timestamp::{Day, Timestamp};

/// A column of the Outline table (§6.3, OL-1, MD-7).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OutlineColumn {
    Title,
    Label,
    Status,
    Keywords,
    Chars,
    TotalChars,
    Target,
    Progress,
    IncludeInExport,
    Created,
    Modified,
    Custom(Arc<str>),
}

impl Serialize for OutlineColumn {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            OutlineColumn::Title => s.serialize_str("title"),
            OutlineColumn::Label => s.serialize_str("label"),
            OutlineColumn::Status => s.serialize_str("status"),
            OutlineColumn::Keywords => s.serialize_str("keywords"),
            OutlineColumn::Chars => s.serialize_str("chars"),
            OutlineColumn::TotalChars => s.serialize_str("total_chars"),
            OutlineColumn::Target => s.serialize_str("target"),
            OutlineColumn::Progress => s.serialize_str("progress"),
            OutlineColumn::IncludeInExport => s.serialize_str("include_in_export"),
            OutlineColumn::Created => s.serialize_str("created"),
            OutlineColumn::Modified => s.serialize_str("modified"),
            OutlineColumn::Custom(id) => s.collect_str(&format_args!("custom:{id}")),
        }
    }
}

impl<'de> Deserialize<'de> for OutlineColumn {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "title" => Ok(OutlineColumn::Title),
            "label" => Ok(OutlineColumn::Label),
            "status" => Ok(OutlineColumn::Status),
            "keywords" => Ok(OutlineColumn::Keywords),
            "chars" => Ok(OutlineColumn::Chars),
            "total_chars" => Ok(OutlineColumn::TotalChars),
            "target" => Ok(OutlineColumn::Target),
            "progress" => Ok(OutlineColumn::Progress),
            "include_in_export" => Ok(OutlineColumn::IncludeInExport),
            "created" => Ok(OutlineColumn::Created),
            "modified" => Ok(OutlineColumn::Modified),
            _ => match s.strip_prefix("custom:") {
                Some(id) if !id.is_empty() => Ok(OutlineColumn::Custom(Arc::from(id))),
                _ => Err(serde::de::Error::custom(format!("unknown outline column: {s:?}"))),
            },
        }
    }
}

impl OutlineColumn {
    pub const ALL: [OutlineColumn; 11] = [
        OutlineColumn::Title,
        OutlineColumn::Label,
        OutlineColumn::Status,
        OutlineColumn::Keywords,
        OutlineColumn::Chars,
        OutlineColumn::TotalChars,
        OutlineColumn::Target,
        OutlineColumn::Progress,
        OutlineColumn::IncludeInExport,
        OutlineColumn::Created,
        OutlineColumn::Modified,
    ];

    pub fn custom_id(&self) -> Option<&str> {
        match self {
            OutlineColumn::Custom(id) => Some(id),
            _ => None,
        }
    }

    pub fn default_visible(&self) -> bool {
        matches!(
            self,
            OutlineColumn::Title
                | OutlineColumn::Label
                | OutlineColumn::Status
                | OutlineColumn::Chars
                | OutlineColumn::Target
                | OutlineColumn::Progress
        )
    }

    pub fn default_width(&self) -> f32 {
        match self {
            OutlineColumn::Title => 280.0,
            OutlineColumn::Label => 120.0,
            OutlineColumn::Status => 100.0,
            OutlineColumn::Keywords => 160.0,
            OutlineColumn::Chars => 88.0,
            OutlineColumn::TotalChars => 100.0,
            OutlineColumn::Target => 88.0,
            OutlineColumn::Progress => 120.0,
            OutlineColumn::IncludeInExport => 68.0,
            OutlineColumn::Created => 140.0,
            OutlineColumn::Modified => 140.0,
            OutlineColumn::Custom(_) => 120.0,
        }
    }

    pub fn default_width_for(&self, custom_fields: &[CustomField]) -> f32 {
        match self {
            OutlineColumn::Custom(id) => {
                match custom_fields.iter().find(|f| f.id == id.as_ref()).map(|f| f.kind.field_type()) {
                    Some(CustomFieldType::Text) => 140.0,
                    Some(CustomFieldType::Number) => 88.0,
                    Some(CustomFieldType::Date) => 110.0,
                    Some(CustomFieldType::Checkbox) => 68.0,
                    Some(CustomFieldType::Choice) => 120.0,
                    None => self.default_width(),
                }
            }
            _ => self.default_width(),
        }
    }

    pub fn min_width(&self) -> f32 {
        match self {
            OutlineColumn::Title => 140.0,
            OutlineColumn::Label => 70.0,
            OutlineColumn::Status => 70.0,
            OutlineColumn::Keywords => 90.0,
            OutlineColumn::Chars => 64.0,
            OutlineColumn::TotalChars => 64.0,
            OutlineColumn::Target => 64.0,
            OutlineColumn::Progress => 84.0,
            OutlineColumn::IncludeInExport => 52.0,
            OutlineColumn::Created => 100.0,
            OutlineColumn::Modified => 100.0,
            OutlineColumn::Custom(_) => 60.0,
        }
    }

    pub fn max_width(&self) -> f32 {
        match self {
            OutlineColumn::Title => 720.0,
            _ => 420.0,
        }
    }

    pub fn is_required(&self) -> bool {
        matches!(self, OutlineColumn::Title)
    }

    pub fn is_right_aligned(&self) -> bool {
        matches!(self, OutlineColumn::Chars | OutlineColumn::TotalChars | OutlineColumn::Target)
    }

    pub fn is_right_aligned_for(&self, custom_fields: &[CustomField]) -> bool {
        match self {
            OutlineColumn::Chars | OutlineColumn::TotalChars | OutlineColumn::Target => true,
            OutlineColumn::Custom(id) => custom_fields
                .iter()
                .find(|f| f.id == id.as_ref())
                .is_some_and(|f| f.kind.field_type() == CustomFieldType::Number),
            _ => false,
        }
    }

    pub fn label_key(&self) -> &'static str {
        match self {
            OutlineColumn::Title => "outline.col.title",
            OutlineColumn::Label => "outline.col.label",
            OutlineColumn::Status => "outline.col.status",
            OutlineColumn::Keywords => "outline.col.keywords",
            OutlineColumn::Chars => "outline.col.chars",
            OutlineColumn::TotalChars => "outline.col.total_chars",
            OutlineColumn::Target => "outline.col.target",
            OutlineColumn::Progress => "outline.col.progress",
            OutlineColumn::IncludeInExport => "outline.col.include_in_export",
            OutlineColumn::Created => "outline.col.created",
            OutlineColumn::Modified => "outline.col.modified",
            OutlineColumn::Custom(_) => "",
        }
    }

    fn clamp_width(&self, width: f32) -> f32 {
        let w = if width.is_finite() { width } else { self.default_width() };
        w.clamp(self.min_width(), self.max_width())
    }

    fn clamp_width_for(&self, width: f32, custom_fields: &[CustomField]) -> f32 {
        let w = if width.is_finite() { width } else { self.default_width_for(custom_fields) };
        w.clamp(self.min_width(), self.max_width())
    }
}

/// Visibility and width of one column in [`OutlineConfig`] (OL-1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColumnSpec {
    pub column: OutlineColumn,
    pub visible: bool,
    pub width: f32,
}

impl ColumnSpec {
    pub fn default_for(column: OutlineColumn) -> Self {
        let visible = column.default_visible();
        let width = column.default_width();
        ColumnSpec { column, visible, width }
    }
}

fn default_columns() -> Vec<ColumnSpec> {
    OutlineColumn::ALL.into_iter().map(ColumnSpec::default_for).collect()
}

#[derive(Deserialize)]
struct RawColumnSpec {
    column: OutlineColumn,
    visible: Option<bool>,
    width: Option<f32>,
}

fn deserialize_columns<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ColumnSpec>, D::Error> {
    let val = serde_json::Value::deserialize(d)?;
    let Some(arr) = val.as_array() else {
        return Ok(default_columns());
    };
    let cols = arr
        .iter()
        .filter_map(|entry| {
            let raw: RawColumnSpec = serde_json::from_value(entry.clone()).ok()?;
            let visible = raw.visible.unwrap_or_else(|| raw.column.default_visible());
            let width = raw.width.unwrap_or_else(|| raw.column.default_width());
            Some(ColumnSpec { column: raw.column, visible, width })
        })
        .collect();
    Ok(cols)
}

/// Per-project column configuration for the Outline view (OL-1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineConfig {
    #[serde(deserialize_with = "deserialize_columns")]
    pub columns: Vec<ColumnSpec>,
    pub show_synopsis: bool,
}

impl Default for OutlineConfig {
    fn default() -> Self {
        OutlineConfig { columns: default_columns(), show_synopsis: true }
    }
}

impl OutlineConfig {
    /// Returns a normalized configuration: duplicates dropped (keeping first),
    /// widths clamped (non-finite replaced by defaults), required columns forced
    /// visible, valid custom columns preserved, and missing built-in columns
    /// appended in canonical order.
    pub fn sanitized(&self) -> OutlineConfig {
        let mut seen = HashSet::with_capacity(OutlineColumn::ALL.len() + self.columns.len());
        let mut columns = Vec::with_capacity(OutlineColumn::ALL.len() + self.columns.len());
        for spec in &self.columns {
            if matches!(&spec.column, OutlineColumn::Custom(id) if id.is_empty()) {
                continue;
            }
            if !seen.insert(spec.column.clone()) {
                continue;
            }
            columns.push(ColumnSpec {
                column: spec.column.clone(),
                visible: if spec.column.is_required() { true } else { spec.visible },
                width: spec.column.clamp_width(spec.width),
            });
        }
        for col in OutlineColumn::ALL {
            if seen.insert(col.clone()) {
                columns.push(ColumnSpec::default_for(col));
            }
        }
        OutlineConfig { columns, show_synopsis: self.show_synopsis }
    }

    /// Returns a normalized configuration reconciled against `custom_fields`:
    /// deleted custom fields are dropped, and missing custom fields are
    /// appended hidden with type-appropriate default widths.
    pub fn sanitized_for(&self, custom_fields: &[CustomField]) -> OutlineConfig {
        let valid_custom: HashSet<&str> = custom_fields.iter().map(|f| f.id.as_str()).collect();
        let mut seen = HashSet::with_capacity(OutlineColumn::ALL.len() + custom_fields.len());
        let mut columns = Vec::with_capacity(OutlineColumn::ALL.len() + custom_fields.len());
        for spec in &self.columns {
            if let OutlineColumn::Custom(id) = &spec.column
                && !valid_custom.contains(id.as_ref())
            {
                continue;
            }
            if !seen.insert(spec.column.clone()) {
                continue;
            }
            columns.push(ColumnSpec {
                column: spec.column.clone(),
                visible: if spec.column.is_required() { true } else { spec.visible },
                width: spec.column.clamp_width_for(spec.width, custom_fields),
            });
        }
        for col in OutlineColumn::ALL {
            if seen.insert(col.clone()) {
                columns.push(ColumnSpec::default_for(col));
            }
        }
        for field in custom_fields {
            let col = OutlineColumn::Custom(Arc::from(field.id.as_str()));
            if seen.insert(col.clone()) {
                let width = col.default_width_for(custom_fields);
                columns.push(ColumnSpec { column: col, visible: false, width });
            }
        }
        OutlineConfig { columns, show_synopsis: self.show_synopsis }
    }

    pub fn visible_columns(&self) -> Vec<ColumnSpec> {
        self.sanitized().columns.into_iter().filter(|c| c.visible).collect()
    }

    pub fn visible_columns_for(&self, custom_fields: &[CustomField]) -> Vec<ColumnSpec> {
        self.sanitized_for(custom_fields).columns.into_iter().filter(|c| c.visible).collect()
    }

    pub fn total_width(&self) -> f32 {
        self.visible_columns().iter().map(|c| c.width).sum()
    }

    pub fn toggle_column(&mut self, col: OutlineColumn) {
        *self = self.sanitized();
        if col.is_required() {
            return;
        }
        if let Some(spec) = self.columns.iter_mut().find(|c| c.column == col) {
            spec.visible = !spec.visible;
        } else if let OutlineColumn::Custom(id) = &col
            && !id.is_empty()
        {
            let width = col.default_width();
            self.columns.push(ColumnSpec { column: col, visible: true, width });
        }
    }

    pub fn set_width(&mut self, col: OutlineColumn, width: f32) {
        *self = self.sanitized();
        if let Some(spec) = self.columns.iter_mut().find(|c| c.column == col) {
            spec.width = col.clamp_width(width);
        }
    }

    pub fn move_column(&mut self, from: OutlineColumn, to: OutlineColumn) {
        *self = self.sanitized();
        if from == to {
            return;
        }
        let Some(from_idx) = self.columns.iter().position(|c| c.column == from) else {
            return;
        };
        let Some(to_idx) = self.columns.iter().position(|c| c.column == to) else {
            return;
        };
        let spec = self.columns.remove(from_idx);
        self.columns.insert(to_idx, spec);
    }

    pub fn set_show_synopsis(&mut self, show: bool) {
        self.show_synopsis = show;
    }

    pub fn reset(&mut self) {
        *self = OutlineConfig::default();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortDirection {
    Ascending,
    Descending,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OutlineSort {
    pub column: OutlineColumn,
    pub direction: SortDirection,
}

impl OutlineSort {
    /// Cycles click-to-sort state on `clicked`: none or other column -> ascending ->
    /// descending -> none (manuscript order, OL-4).
    pub fn cycle(current: Option<OutlineSort>, clicked: OutlineColumn) -> Option<OutlineSort> {
        match current {
            Some(s) if s.column == clicked => match s.direction {
                SortDirection::Ascending => Some(OutlineSort { column: clicked, direction: SortDirection::Descending }),
                SortDirection::Descending => None,
            },
            _ => Some(OutlineSort { column: clicked, direction: SortDirection::Ascending }),
        }
    }
}

/// Per-item body metrics supplied to [`build_projection`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowMetrics {
    pub chars: usize,
    pub modified: Option<Timestamp>,
}

/// One visible row in the flattened Outline table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineRow {
    pub id: ItemId,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
    pub own_chars: usize,
    pub total_chars: usize,
    /// The item's document target plus its descendants', as `total_chars`
    /// adds up their text: what a chapter's progress is measured against.
    pub total_target: usize,
}

/// Footer totals across every item in the subject, counted once each (OL-6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutlineTotals {
    pub item_count: usize,
    pub total_chars: usize,
    pub total_target: usize,
    pub custom_sums: BTreeMap<String, CustomNumber>,
}

/// Projected Outline view: visible rows, subject-wide totals and tree metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutlineProjection {
    pub rows: Vec<OutlineRow>,
    pub totals: OutlineTotals,
    pub all_items: Vec<ItemId>,
    pub containers: Vec<ItemId>,
    pub reorder_parent: Option<ItemId>,
}

struct Node {
    id: ItemId,
    own_chars: usize,
    total_chars: usize,
    total_target: usize,
    modified: Option<Timestamp>,
    children: Vec<Node>,
}

struct ProjectionAcc<'a> {
    number_fields: Vec<&'a CustomField>,
    num_values: Vec<Vec<CustomNumber>>,
    totals: OutlineTotals,
    all_items: Vec<ItemId>,
    containers: Vec<ItemId>,
}

impl<'a> ProjectionAcc<'a> {
    fn new(project: &'a Project) -> Self {
        let number_fields: Vec<&CustomField> = project
            .manifest()
            .custom_fields
            .iter()
            .filter(|f| f.kind.field_type() == CustomFieldType::Number)
            .collect();
        let num_values = vec![Vec::new(); number_fields.len()];
        ProjectionAcc {
            number_fields,
            num_values,
            totals: OutlineTotals::default(),
            all_items: Vec::new(),
            containers: Vec::new(),
        }
    }

    fn accumulate_custom_numbers(&mut self, project: &Project, id: &ItemId) {
        let Some(item) = project.item(id) else {
            return;
        };
        for (i, field) in self.number_fields.iter().enumerate() {
            if let Some(CustomValue::Number(n)) = item.custom_value(field) {
                self.num_values[i].push(n);
            }
        }
    }

    fn finalize_custom_sums(&mut self) {
        for (field, values) in self.number_fields.iter().zip(&self.num_values) {
            if let Some(n) = CustomNumber::sum(values.iter().copied()) {
                self.totals.custom_sums.insert(field.id.clone(), n);
            }
        }
    }
}

/// Projects `subject` into visible rows, totals, item inventory and reorder target (§6.3).
pub fn build_projection(
    project: &Project,
    subject: &[ItemId],
    collapsed: &HashSet<ItemId>,
    sort: Option<OutlineSort>,
    metrics: &impl Fn(&ItemId) -> RowMetrics,
) -> OutlineProjection {
    let (top_ids, reorder_parent) = resolve_subject(project, subject);
    let mut acc = ProjectionAcc::new(project);
    if let Some(subject_item) = &reorder_parent {
        acc.totals.total_chars = metrics(subject_item).chars;
        acc.totals.total_target = project.item(subject_item).and_then(|i| i.target).map_or(0, |t| t.chars());
        acc.accumulate_custom_numbers(project, subject_item);
    }
    if top_ids.is_empty() {
        acc.finalize_custom_sums();
        return OutlineProjection { totals: acc.totals, reorder_parent, ..OutlineProjection::default() };
    }

    let mut roots: Vec<Node> = top_ids.iter().map(|id| build_node(project, id, metrics, &mut acc)).collect();
    acc.finalize_custom_sums();

    if let Some(s) = sort {
        let ctx = SortContext::new(project, s);
        sort_nodes(&mut roots, &ctx);
    }

    let mut rows = Vec::with_capacity(acc.all_items.len());
    flatten(&roots, 0, collapsed, &mut rows);

    OutlineProjection {
        rows,
        totals: acc.totals,
        all_items: acc.all_items,
        containers: acc.containers,
        reorder_parent,
    }
}

/// Projects a flat list of collection members into Outline rows and totals (§3.4, CL-5, OL-6).
/// Every row has `depth = 0`, `has_children = false`, `expanded = false`, and
/// `total_chars == own_chars` because collection subjects do not pull in descendants.
pub fn build_flat_projection(
    project: &Project,
    items: &[ItemId],
    metrics: &HashMap<ItemId, RowMetrics>,
    sort: Option<&OutlineSort>,
) -> OutlineProjection {
    let mut acc = ProjectionAcc::new(project);
    let mut seen = HashSet::with_capacity(items.len());
    let mut nodes = Vec::with_capacity(items.len());

    for id in items {
        if project.item(id).is_none() || project.in_trash(id) || !seen.insert(id) {
            continue;
        }
        let m = metrics.get(id).copied().unwrap_or_default();
        let target = project.item(id).and_then(|i| i.target).map_or(0, |t| t.chars());
        acc.totals.item_count += 1;
        acc.totals.total_chars += m.chars;
        acc.totals.total_target += target;
        acc.accumulate_custom_numbers(project, id);
        acc.all_items.push(id.clone());
        nodes.push(Node {
            id: id.clone(),
            own_chars: m.chars,
            total_chars: m.chars,
            total_target: target,
            modified: m.modified,
            children: Vec::new(),
        });
    }
    acc.finalize_custom_sums();

    if let Some(s) = sort {
        let ctx = SortContext::new(project, s.clone());
        sort_nodes(&mut nodes, &ctx);
    }

    let rows = nodes
        .into_iter()
        .map(|n| OutlineRow {
            id: n.id,
            depth: 0,
            has_children: false,
            expanded: false,
            own_chars: n.own_chars,
            total_chars: n.total_chars,
            total_target: n.total_target,
        })
        .collect();

    OutlineProjection {
        rows,
        totals: acc.totals,
        all_items: acc.all_items,
        containers: Vec::new(),
        reorder_parent: None,
    }
}

fn resolve_subject(project: &Project, subject: &[ItemId]) -> (Vec<ItemId>, Option<ItemId>) {
    match subject {
        [] => (Vec::new(), None),
        [one] => {
            if project.item(one).is_some() && !project.in_trash(one) {
                let kids = project.children(one).iter().filter(|id| !project.in_trash(id)).cloned().collect();
                (kids, Some(one.clone()))
            } else {
                (Vec::new(), None)
            }
        }
        many => {
            let ordered: Vec<ItemId> =
                project.in_tree_order(many).into_iter().filter(|id| !project.in_trash(id)).collect();
            let selected: HashSet<&ItemId> = ordered.iter().collect();
            let roots = ordered.iter().filter(|id| !has_ancestor_in(project, id, &selected)).cloned().collect();
            (roots, None)
        }
    }
}

fn has_ancestor_in(project: &Project, id: &ItemId, selected: &HashSet<&ItemId>) -> bool {
    let mut cur = project.item(id).and_then(|i| i.parent.as_ref());
    let mut steps = 0usize;
    let limit = project.items().count() + 1;
    while let Some(p) = cur {
        if selected.contains(p) {
            return true;
        }
        steps += 1;
        if steps > limit {
            return false;
        }
        cur = project.item(p).and_then(|i| i.parent.as_ref());
    }
    false
}

fn build_node(
    project: &Project,
    id: &ItemId,
    metrics: &impl Fn(&ItemId) -> RowMetrics,
    acc: &mut ProjectionAcc<'_>,
) -> Node {
    let m = metrics(id);
    let target = project.item(id).and_then(|i| i.target).map_or(0, |t| t.chars());
    acc.totals.item_count += 1;
    acc.totals.total_chars += m.chars;
    acc.totals.total_target += target;
    acc.accumulate_custom_numbers(project, id);
    acc.all_items.push(id.clone());

    let trash = &project.manifest().trash;
    let mut children = Vec::new();
    let (mut sub_chars, mut sub_target) = (0usize, 0usize);
    for child_id in project.children(id) {
        if child_id == trash {
            continue;
        }
        let child = build_node(project, child_id, metrics, acc);
        sub_chars += child.total_chars;
        sub_target += child.total_target;
        children.push(child);
    }
    if !children.is_empty() {
        acc.containers.push(id.clone());
    }
    Node {
        id: id.clone(),
        own_chars: m.chars,
        total_chars: m.chars + sub_chars,
        total_target: target + sub_target,
        modified: m.modified,
        children,
    }
}

struct SortContext<'a> {
    project: &'a Project,
    sort: OutlineSort,
    label_idx: HashMap<&'a str, usize>,
    status_idx: HashMap<&'a str, usize>,
    keyword_info: HashMap<&'a str, (usize, &'a str)>,
    custom_field: Option<&'a CustomField>,
    choice_idx: HashMap<&'a str, usize>,
}

impl<'a> SortContext<'a> {
    fn new(project: &'a Project, sort: OutlineSort) -> Self {
        let m = project.manifest();
        let label_idx = if sort.column == OutlineColumn::Label {
            m.labels.iter().enumerate().map(|(i, l)| (l.id.as_str(), i)).collect()
        } else {
            HashMap::new()
        };
        let status_idx = if sort.column == OutlineColumn::Status {
            m.statuses.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect()
        } else {
            HashMap::new()
        };
        let keyword_info = if sort.column == OutlineColumn::Keywords {
            m.keywords.iter().enumerate().map(|(i, k)| (k.id.as_str(), (i, k.name.as_str()))).collect()
        } else {
            HashMap::new()
        };
        let custom_field = sort.column.custom_id().and_then(|id| m.custom_field(id));
        let choice_idx = match custom_field {
            Some(CustomField { kind: CustomFieldKind::Choice(opts), .. }) => {
                opts.iter().enumerate().map(|(i, o)| (o.id.as_str(), i)).collect()
            }
            _ => HashMap::new(),
        };
        SortContext { project, sort, label_idx, status_idx, keyword_info, custom_field, choice_idx }
    }

    fn key(&self, node: &Node) -> SortKey<'a> {
        let item = self.project.item(&node.id);
        match &self.sort.column {
            OutlineColumn::Title => {
                let raw = item.map_or("", |i| i.title.as_str());
                SortKey::Title(raw.to_lowercase(), raw)
            }
            OutlineColumn::Label => {
                let idx = item.and_then(|i| i.label.as_deref()).and_then(|id| self.label_idx.get(id).copied());
                SortKey::OptUsize(idx)
            }
            OutlineColumn::Status => {
                let idx = item.and_then(|i| i.status.as_deref()).and_then(|id| self.status_idx.get(id).copied());
                SortKey::OptUsize(idx)
            }
            OutlineColumn::Keywords => {
                let mut pairs: Vec<(usize, &str)> = item
                    .into_iter()
                    .flat_map(|i| i.keywords.iter())
                    .filter_map(|id| self.keyword_info.get(id.as_str()).copied())
                    .collect();
                if pairs.is_empty() {
                    SortKey::OptText(None)
                } else {
                    pairs.sort_by_key(|&(i, _)| i);
                    pairs.dedup_by_key(|(i, _)| *i);
                    let joined: String = pairs.into_iter().map(|(_, n)| n).collect::<Vec<_>>().join(", ");
                    SortKey::OptText(Some((joined.to_lowercase(), joined)))
                }
            }
            OutlineColumn::Chars => SortKey::Usize(node.own_chars),
            OutlineColumn::TotalChars => SortKey::Usize(node.total_chars),
            OutlineColumn::Target => SortKey::OptUsize(item.and_then(|i| i.target).map(|t| t.chars())),
            OutlineColumn::Progress => {
                let ratio = item
                    .and_then(|i| i.target)
                    .map(|t| t.chars())
                    .filter(|&t| t > 0)
                    .map(|t| node.own_chars as f64 / t as f64);
                SortKey::OptF64(ratio)
            }
            OutlineColumn::IncludeInExport => SortKey::Bool(item.is_some_and(|i| i.include_in_export)),
            OutlineColumn::Created => SortKey::OptTimestamp(item.and_then(|i| i.created)),
            OutlineColumn::Modified => SortKey::OptTimestamp(node.modified),
            OutlineColumn::Custom(_) => match self.custom_field {
                None => SortKey::Equal,
                Some(field) => match &field.kind {
                    CustomFieldKind::Text => match item.and_then(|i| i.custom_value(field)) {
                        Some(CustomValue::Text(s)) => SortKey::OptText(Some((s.to_lowercase(), s))),
                        _ => SortKey::OptText(None),
                    },
                    CustomFieldKind::Number => match item.and_then(|i| i.custom_value(field)) {
                        Some(CustomValue::Number(n)) => SortKey::OptNumber(Some(n)),
                        _ => SortKey::OptNumber(None),
                    },
                    CustomFieldKind::Date => match item.and_then(|i| i.custom_value(field)) {
                        Some(CustomValue::Date(d)) => SortKey::OptDay(Some(d)),
                        _ => SortKey::OptDay(None),
                    },
                    CustomFieldKind::Checkbox => {
                        let checked = matches!(
                            item.and_then(|i| i.custom_value(field)),
                            Some(CustomValue::Checkbox(true))
                        );
                        SortKey::Bool(checked)
                    }
                    CustomFieldKind::Choice(_) => {
                        let idx = match item.and_then(|i| i.custom_value(field)) {
                            Some(CustomValue::Choice(opt_id)) => self.choice_idx.get(opt_id.as_str()).copied(),
                            _ => None,
                        };
                        SortKey::OptUsize(idx)
                    }
                },
            },
        }
    }
}

enum SortKey<'a> {
    Title(String, &'a str),
    Usize(usize),
    OptUsize(Option<usize>),
    OptF64(Option<f64>),
    OptNumber(Option<CustomNumber>),
    OptDay(Option<Day>),
    Bool(bool),
    OptTimestamp(Option<Timestamp>),
    OptText(Option<(String, String)>),
    Equal,
}

impl SortKey<'_> {
    fn cmp_dir(&self, other: &Self, dir: SortDirection) -> Ordering {
        match (self, other) {
            (SortKey::Title(al, ar), SortKey::Title(bl, br)) => {
                apply_dir(al.cmp(bl).then_with(|| ar.cmp(br)), dir)
            }
            (SortKey::Usize(a), SortKey::Usize(b)) => apply_dir(a.cmp(b), dir),
            (SortKey::OptUsize(a), SortKey::OptUsize(b)) => cmp_opt(*a, *b, dir, |x, y| x.cmp(&y)),
            (SortKey::OptF64(a), SortKey::OptF64(b)) => cmp_opt(*a, *b, dir, |x, y| x.total_cmp(&y)),
            (SortKey::OptNumber(a), SortKey::OptNumber(b)) => cmp_opt(*a, *b, dir, |x, y| x.cmp(&y)),
            (SortKey::OptDay(a), SortKey::OptDay(b)) => cmp_opt(*a, *b, dir, |x, y| x.cmp(&y)),
            (SortKey::Bool(a), SortKey::Bool(b)) => apply_dir(a.cmp(b), dir),
            (SortKey::OptTimestamp(a), SortKey::OptTimestamp(b)) => cmp_opt(*a, *b, dir, |x, y| x.cmp(&y)),
            (SortKey::OptText(a), SortKey::OptText(b)) => {
                cmp_opt(a.as_ref(), b.as_ref(), dir, |(al, ar), (bl, br)| al.cmp(bl).then_with(|| ar.cmp(br)))
            }
            (SortKey::Equal, SortKey::Equal) => Ordering::Equal,
            _ => Ordering::Equal,
        }
    }
}

fn apply_dir(ord: Ordering, dir: SortDirection) -> Ordering {
    match dir {
        SortDirection::Ascending => ord,
        SortDirection::Descending => ord.reverse(),
    }
}

fn cmp_opt<T>(a: Option<T>, b: Option<T>, dir: SortDirection, cmp_val: impl FnOnce(T, T) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => apply_dir(cmp_val(a, b), dir),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn sort_nodes(nodes: &mut Vec<Node>, ctx: &SortContext<'_>) {
    if nodes.len() > 1 {
        let mut keyed: Vec<(SortKey<'_>, Node)> = nodes.drain(..).map(|n| (ctx.key(&n), n)).collect();
        keyed.sort_by(|(a, _), (b, _)| a.cmp_dir(b, ctx.sort.direction));
        nodes.extend(keyed.into_iter().map(|(_, n)| n));
    }
    for node in nodes {
        sort_nodes(&mut node.children, ctx);
    }
}

fn flatten(nodes: &[Node], depth: usize, collapsed: &HashSet<ItemId>, out: &mut Vec<OutlineRow>) {
    for node in nodes {
        let has_children = !node.children.is_empty();
        let expanded = !collapsed.contains(&node.id);
        out.push(OutlineRow {
            id: node.id.clone(),
            depth,
            has_children,
            expanded,
            own_chars: node.own_chars,
            total_chars: node.total_chars,
            total_target: node.total_target,
        });
        if has_children && expanded {
            flatten(&node.children, depth + 1, collapsed, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::project::{DocumentTarget, ItemKind, MetaChange, Place, Template, ValueKind, WritingMode};

    fn test_project() -> (tempfile::TempDir, Project) {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = Project::create(tmp.path(), "outline", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let p = Project::open_unlocked(&dir, Lang::En).unwrap();
        (tmp, p)
    }

    fn ts(s: &str) -> Timestamp {
        Timestamp::parse(s).unwrap()
    }

    #[test]
    fn column_config_defaults_sanitization_and_mutations() {
        let def = OutlineConfig::default();
        assert!(def.show_synopsis);
        assert_eq!(def.columns.len(), OutlineColumn::ALL.len());
        let visible: Vec<OutlineColumn> = def.visible_columns().into_iter().map(|c| c.column).collect();
        assert_eq!(
            visible,
            vec![
                OutlineColumn::Title,
                OutlineColumn::Label,
                OutlineColumn::Status,
                OutlineColumn::Chars,
                OutlineColumn::Target,
                OutlineColumn::Progress,
            ]
        );
        assert_eq!(def.total_width(), 280.0 + 120.0 + 100.0 + 88.0 + 88.0 + 120.0);
        for col in OutlineColumn::ALL {
            assert!(col.label_key().starts_with("outline.col."));
            assert!(col.default_width() >= col.min_width() && col.default_width() <= col.max_width());
            assert_eq!(col.is_required(), col == OutlineColumn::Title);
            assert_eq!(
                col.is_right_aligned(),
                matches!(col, OutlineColumn::Chars | OutlineColumn::TotalChars | OutlineColumn::Target)
            );
        }

        let json = r#"{
            "columns": [
                {"column": "future_custom", "visible": true, "width": 150.0},
                {"column": "title", "visible": false, "width": 9999.0},
                {"column": "chars", "visible": true, "width": 10.0},
                {"column": "chars", "visible": false, "width": 200.0}
            ],
            "show_synopsis": false
        }"#;
        let parsed: OutlineConfig = serde_json::from_str(json).unwrap();
        assert!(!parsed.show_synopsis);
        let clean = parsed.sanitized();
        assert_eq!(clean.columns.len(), OutlineColumn::ALL.len());
        assert_eq!(clean.columns[0], ColumnSpec { column: OutlineColumn::Title, visible: true, width: 720.0 });
        assert_eq!(clean.columns[1], ColumnSpec { column: OutlineColumn::Chars, visible: true, width: 64.0 });
        assert_eq!(clean.columns[2], ColumnSpec::default_for(OutlineColumn::Label));
        assert_eq!(clean.sanitized(), clean);

        let mut bad = OutlineConfig::default();
        bad.columns[0].width = f32::NAN;
        bad.columns[1].width = f32::INFINITY;
        bad.columns[2].width = f32::NEG_INFINITY;
        let bad_clean = bad.sanitized();
        assert_eq!(bad_clean.columns[0].width, OutlineColumn::Title.default_width());
        assert_eq!(bad_clean.columns[1].width, OutlineColumn::Label.default_width());
        assert_eq!(bad_clean.columns[2].width, OutlineColumn::Status.default_width());

        let mut cfg = OutlineConfig::default();
        cfg.toggle_column(OutlineColumn::Title);
        assert!(cfg.visible_columns().iter().any(|c| c.column == OutlineColumn::Title), "Title cannot be hidden");
        cfg.toggle_column(OutlineColumn::Label);
        assert!(!cfg.visible_columns().iter().any(|c| c.column == OutlineColumn::Label));
        cfg.toggle_column(OutlineColumn::Keywords);
        assert!(cfg.visible_columns().iter().any(|c| c.column == OutlineColumn::Keywords));

        cfg.set_width(OutlineColumn::Title, 50.0);
        assert_eq!(cfg.columns[0].width, 140.0);
        cfg.set_width(OutlineColumn::Title, f32::NAN);
        assert_eq!(cfg.columns[0].width, 280.0);
        cfg.set_width(OutlineColumn::Label, 999.0);
        assert_eq!(cfg.columns.iter().find(|c| c.column == OutlineColumn::Label).unwrap().width, 420.0);

        cfg.move_column(OutlineColumn::Status, OutlineColumn::Title);
        assert_eq!(cfg.columns[0].column, OutlineColumn::Status);
        assert_eq!(cfg.columns[1].column, OutlineColumn::Title);
        cfg.move_column(OutlineColumn::Status, OutlineColumn::Chars);
        assert_eq!(cfg.columns[0].column, OutlineColumn::Title);
        assert_eq!(cfg.columns[4].column, OutlineColumn::Status);

        cfg.set_show_synopsis(false);
        assert!(!cfg.show_synopsis);
        cfg.reset();
        assert_eq!(cfg, OutlineConfig::default());
    }

    #[test]
    fn sort_cycles_and_resets_on_column_switch() {
        let s = OutlineSort::cycle(None, OutlineColumn::Title);
        assert_eq!(s, Some(OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Ascending }));
        let s = OutlineSort::cycle(s, OutlineColumn::Title);
        assert_eq!(s, Some(OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Descending }));
        let s = OutlineSort::cycle(s, OutlineColumn::Title);
        assert_eq!(s, None);

        let s = OutlineSort::cycle(None, OutlineColumn::Chars);
        let s = OutlineSort::cycle(s, OutlineColumn::Chars);
        assert_eq!(s.as_ref().unwrap().direction, SortDirection::Descending);
        let switched = OutlineSort::cycle(s, OutlineColumn::Target);
        assert_eq!(switched, Some(OutlineSort { column: OutlineColumn::Target, direction: SortDirection::Ascending }));
    }

    #[test]
    fn projection_subjects_expand_collapse_and_totals_invariant() {
        let (_tmp, mut p) = test_project();
        let ms = p.manifest().manuscript.clone();
        let trash = p.manifest().trash.clone();

        let ch1 = p.create_item(ItemKind::Folder, "Chapter 1", Place::LastIn(ms.clone())).unwrap();
        let s1 = p.create_item(ItemKind::Text, "Scene 1", Place::LastIn(ch1.clone())).unwrap();
        let sub = p.create_item(ItemKind::Folder, "Subfolder", Place::LastIn(ch1.clone())).unwrap();
        let s2 = p.create_item(ItemKind::Text, "Scene 2", Place::LastIn(sub.clone())).unwrap();
        let ch2 = p.create_item(ItemKind::Folder, "Chapter 2", Place::LastIn(ms.clone())).unwrap();
        let dead = p.create_item(ItemKind::Text, "Deleted", Place::LastIn(ms.clone())).unwrap();
        p.move_to_trash(&[dead.clone()]).unwrap();

        p.set_meta(&[ch1.clone()], MetaChange::Target(DocumentTarget::new(500, None))).unwrap();
        p.set_meta(&[s1.clone()], MetaChange::Target(DocumentTarget::new(1000, None))).unwrap();
        p.set_meta(&[s2.clone()], MetaChange::Target(DocumentTarget::new(2000, None))).unwrap();

        let counts: HashMap<ItemId, usize> =
            [(ch1.clone(), 100), (s1.clone(), 400), (sub.clone(), 50), (s2.clone(), 600), (ch2.clone(), 200)]
                .into_iter()
                .collect();
        let metrics = |id: &ItemId| RowMetrics { chars: counts.get(id).copied().unwrap_or(0), modified: None };

        assert_eq!(build_projection(&p, &[], &HashSet::new(), None, &metrics), OutlineProjection::default());
        assert_eq!(
            build_projection(&p, std::slice::from_ref(&trash), &HashSet::new(), None, &metrics),
            OutlineProjection::default()
        );
        assert_eq!(
            build_projection(&p, std::slice::from_ref(&dead), &HashSet::new(), None, &metrics),
            OutlineProjection::default()
        );

        let expanded = build_projection(&p, std::slice::from_ref(&ms), &HashSet::new(), None, &metrics);
        assert_eq!(expanded.reorder_parent, Some(ms.clone()));
        assert_eq!(
            expanded.rows,
            vec![
                OutlineRow { id: ch1.clone(), depth: 0, has_children: true, expanded: true, own_chars: 100, total_chars: 1150, total_target: 3500 },
                OutlineRow { id: s1.clone(), depth: 1, has_children: false, expanded: true, own_chars: 400, total_chars: 400, total_target: 1000 },
                OutlineRow { id: sub.clone(), depth: 1, has_children: true, expanded: true, own_chars: 50, total_chars: 650, total_target: 2000 },
                OutlineRow { id: s2.clone(), depth: 2, has_children: false, expanded: true, own_chars: 600, total_chars: 600, total_target: 2000 },
                OutlineRow { id: ch2.clone(), depth: 0, has_children: false, expanded: true, own_chars: 200, total_chars: 200, total_target: 0 },
            ]
        );
        let expected_totals =
            OutlineTotals { item_count: 5, total_chars: 1350, total_target: 3500, custom_sums: BTreeMap::new() };
        assert_eq!(expanded.totals, expected_totals);
        assert_eq!(expanded.all_items, vec![ch1.clone(), s1.clone(), sub.clone(), s2.clone(), ch2.clone()]);
        assert_eq!(expanded.containers, vec![sub.clone(), ch1.clone()]);

        let collapsed_set: HashSet<ItemId> = [ch1.clone()].into_iter().collect();
        let collapsed = build_projection(&p, std::slice::from_ref(&ms), &collapsed_set, None, &metrics);
        assert_eq!(
            collapsed.rows,
            vec![
                OutlineRow { id: ch1.clone(), depth: 0, has_children: true, expanded: false, own_chars: 100, total_chars: 1150, total_target: 3500 },
                OutlineRow { id: ch2.clone(), depth: 0, has_children: false, expanded: true, own_chars: 200, total_chars: 200, total_target: 0 },
            ]
        );
        assert_eq!(collapsed.totals, expected_totals);
        assert_eq!(collapsed.all_items, expanded.all_items);
        assert_eq!(collapsed.containers, expanded.containers);

        let folder_proj = build_projection(&p, std::slice::from_ref(&ch1), &HashSet::new(), None, &metrics);
        assert_eq!(folder_proj.reorder_parent, Some(ch1.clone()));
        assert_eq!(
            folder_proj.rows.iter().map(|r| (&r.id, r.depth)).collect::<Vec<_>>(),
            vec![(&s1, 0), (&sub, 0), (&s2, 1)]
        );
        assert_eq!(
            folder_proj.totals,
            OutlineTotals { item_count: 3, total_chars: 1150, total_target: 3500, custom_sums: BTreeMap::new() }
        );
        let leaf_proj = build_projection(&p, std::slice::from_ref(&ch2), &HashSet::new(), None, &metrics);
        assert!(leaf_proj.rows.is_empty());
        assert_eq!(
            leaf_proj.totals,
            OutlineTotals { item_count: 0, total_chars: 200, total_target: 0, custom_sums: BTreeMap::new() }
        );

        let multi = build_projection(
            &p,
            &[ch2.clone(), s2.clone(), dead.clone(), ch1.clone()],
            &HashSet::new(),
            None,
            &metrics,
        );
        assert_eq!(multi.reorder_parent, None);
        assert_eq!(multi.rows, expanded.rows);
        assert_eq!(multi.totals, expected_totals);
    }

    #[test]
    fn sorting_across_columns_none_last_and_stable_ties() {
        let (_tmp, mut p) = test_project();
        let ms = p.manifest().manuscript.clone();

        let kw_a = p.add_value(ValueKind::Keyword, "Alpha", "#5B8DEF");
        let kw_b = p.add_value(ValueKind::Keyword, "Beta", "#4FA36B");
        let lbl_0 = p.manifest().labels[0].id.clone();
        let lbl_2 = p.manifest().labels[2].id.clone();
        let st_0 = p.manifest().statuses[0].id.clone();
        let st_3 = p.manifest().statuses[3].id.clone();

        let a = p.create_item(ItemKind::Folder, "beta", Place::LastIn(ms.clone())).unwrap();
        let a_child = p.create_item(ItemKind::Text, "Child", Place::LastIn(a.clone())).unwrap();
        let b = p.create_item(ItemKind::Text, "Alpha", Place::LastIn(ms.clone())).unwrap();
        let c = p.create_item(ItemKind::Text, "alpha", Place::LastIn(ms.clone())).unwrap();
        let d = p.create_item(ItemKind::Text, "Gamma", Place::LastIn(ms.clone())).unwrap();

        p.set_meta(&[a.clone()], MetaChange::Label(Some(lbl_2))).unwrap();
        p.set_meta(&[b.clone()], MetaChange::Label(Some(lbl_0))).unwrap();

        p.set_meta(&[a.clone()], MetaChange::Status(Some(st_3))).unwrap();
        p.set_meta(&[c.clone()], MetaChange::Status(Some(st_0))).unwrap();

        p.set_meta(&[a.clone()], MetaChange::Keywords(vec![kw_b.clone()])).unwrap();
        p.set_meta(&[b.clone()], MetaChange::Keywords(vec![kw_b.clone(), kw_a.clone()])).unwrap();

        p.set_meta(&[a.clone()], MetaChange::Target(DocumentTarget::new(1000, None))).unwrap();
        p.set_meta(&[b.clone()], MetaChange::Target(DocumentTarget::new(400, None))).unwrap();

        p.set_meta(&[a.clone()], MetaChange::IncludeInExport(false)).unwrap();
        p.set_meta(&[c.clone()], MetaChange::IncludeInExport(false)).unwrap();

        let metrics_map: HashMap<ItemId, RowMetrics> = [
            (a.clone(), RowMetrics { chars: 200, modified: Some(ts("2026-01-02T00:00:00Z")) }),
            (a_child.clone(), RowMetrics { chars: 500, modified: None }),
            (b.clone(), RowMetrics { chars: 300, modified: Some(ts("2026-01-01T00:00:00Z")) }),
            (c.clone(), RowMetrics { chars: 200, modified: None }),
            (d.clone(), RowMetrics { chars: 100, modified: Some(ts("2026-01-03T00:00:00Z")) }),
        ]
        .into_iter()
        .collect();
        let metrics = |id: &ItemId| metrics_map.get(id).copied().unwrap_or_default();

        let collapsed: HashSet<ItemId> = [a.clone()].into_iter().collect();
        let top_ids = |col, dir| {
            let proj = build_projection(
                &p,
                std::slice::from_ref(&ms),
                &collapsed,
                Some(OutlineSort { column: col, direction: dir }),
                &metrics,
            );
            proj.rows.into_iter().map(|r| r.id).collect::<Vec<_>>()
        };

        assert_eq!(top_ids(OutlineColumn::Title, SortDirection::Ascending), vec![b.clone(), c.clone(), a.clone(), d.clone()]);
        assert_eq!(top_ids(OutlineColumn::Title, SortDirection::Descending), vec![d.clone(), a.clone(), c.clone(), b.clone()]);

        assert_eq!(top_ids(OutlineColumn::Label, SortDirection::Ascending), vec![b.clone(), a.clone(), c.clone(), d.clone()]);
        assert_eq!(top_ids(OutlineColumn::Label, SortDirection::Descending), vec![a.clone(), b.clone(), c.clone(), d.clone()]);

        assert_eq!(top_ids(OutlineColumn::Status, SortDirection::Ascending), vec![c.clone(), a.clone(), b.clone(), d.clone()]);
        assert_eq!(top_ids(OutlineColumn::Status, SortDirection::Descending), vec![a.clone(), c.clone(), b.clone(), d.clone()]);

        assert_eq!(top_ids(OutlineColumn::Keywords, SortDirection::Ascending), vec![b.clone(), a.clone(), c.clone(), d.clone()]);
        assert_eq!(top_ids(OutlineColumn::Keywords, SortDirection::Descending), vec![a.clone(), b.clone(), c.clone(), d.clone()]);

        assert_eq!(top_ids(OutlineColumn::Chars, SortDirection::Ascending), vec![d.clone(), a.clone(), c.clone(), b.clone()]);
        assert_eq!(top_ids(OutlineColumn::Chars, SortDirection::Descending), vec![b.clone(), a.clone(), c.clone(), d.clone()]);

        assert_eq!(top_ids(OutlineColumn::TotalChars, SortDirection::Ascending), vec![d.clone(), c.clone(), b.clone(), a.clone()]);
        assert_eq!(top_ids(OutlineColumn::TotalChars, SortDirection::Descending), vec![a.clone(), b.clone(), c.clone(), d.clone()]);

        assert_eq!(top_ids(OutlineColumn::Target, SortDirection::Ascending), vec![b.clone(), a.clone(), c.clone(), d.clone()]);
        assert_eq!(top_ids(OutlineColumn::Target, SortDirection::Descending), vec![a.clone(), b.clone(), c.clone(), d.clone()]);

        assert_eq!(top_ids(OutlineColumn::Progress, SortDirection::Ascending), vec![a.clone(), b.clone(), c.clone(), d.clone()]);
        assert_eq!(top_ids(OutlineColumn::Progress, SortDirection::Descending), vec![b.clone(), a.clone(), c.clone(), d.clone()]);

        assert_eq!(
            top_ids(OutlineColumn::IncludeInExport, SortDirection::Ascending),
            vec![a.clone(), c.clone(), b.clone(), d.clone()]
        );
        assert_eq!(
            top_ids(OutlineColumn::IncludeInExport, SortDirection::Descending),
            vec![b.clone(), d.clone(), a.clone(), c.clone()]
        );

        assert_eq!(top_ids(OutlineColumn::Modified, SortDirection::Ascending), vec![b.clone(), a.clone(), d.clone(), c.clone()]);
        assert_eq!(top_ids(OutlineColumn::Modified, SortDirection::Descending), vec![d.clone(), a.clone(), b.clone(), c.clone()]);

        let s_z = p.create_item(ItemKind::Text, "Zeta", Place::LastIn(a.clone())).unwrap();
        let s_a = p.create_item(ItemKind::Text, "Alpha Child", Place::LastIn(a.clone())).unwrap();
        let expanded_sorted = build_projection(
            &p,
            std::slice::from_ref(&ms),
            &HashSet::new(),
            Some(OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Ascending }),
            &metrics,
        );
        let a_children: Vec<ItemId> =
            expanded_sorted.rows.into_iter().filter(|r| r.depth == 1).map(|r| r.id).collect();
        assert_eq!(a_children, vec![s_a, a_child, s_z]);
    }

    #[test]
    fn sorting_by_created_places_missing_last_in_both_directions() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = Project::create(tmp.path(), "created", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let (ms, id_late, id_early, id_none) = {
            let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
            let ms = p.manifest().manuscript.clone();
            let late = p.create_item(ItemKind::Text, "Late", Place::LastIn(ms.clone())).unwrap();
            let early = p.create_item(ItemKind::Text, "Early", Place::LastIn(ms.clone())).unwrap();
            let none = p.create_item(ItemKind::Text, "None", Place::LastIn(ms.clone())).unwrap();
            (ms, late, early, none)
        };

        let set_created = |id: &ItemId, val: Option<&str>| {
            let path = dir.join("items").join(id).join("item.toml");
            let text = std::fs::read_to_string(&path).unwrap();
            let mut doc: toml_edit::DocumentMut = text.parse().unwrap();
            match val {
                Some(s) => doc["created"] = toml_edit::value(s),
                None => {
                    doc.remove("created");
                }
            }
            std::fs::write(&path, doc.to_string()).unwrap();
        };
        set_created(&id_late, Some("2026-05-01T00:00:00Z"));
        set_created(&id_early, Some("2025-01-01T00:00:00Z"));
        set_created(&id_none, None);

        let p = Project::open_unlocked(&dir, Lang::En).unwrap();
        let metrics = |_: &ItemId| RowMetrics::default();
        let asc = build_projection(
            &p,
            std::slice::from_ref(&ms),
            &HashSet::new(),
            Some(OutlineSort { column: OutlineColumn::Created, direction: SortDirection::Ascending }),
            &metrics,
        );
        assert_eq!(
            asc.rows.into_iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![id_early.clone(), id_late.clone(), id_none.clone()]
        );

        let desc = build_projection(
            &p,
            std::slice::from_ref(&ms),
            &HashSet::new(),
            Some(OutlineSort { column: OutlineColumn::Created, direction: SortDirection::Descending }),
            &metrics,
        );
        assert_eq!(desc.rows.into_iter().map(|r| r.id).collect::<Vec<_>>(), vec![id_late, id_early, id_none]);
    }

    #[test]
    fn scale_two_thousand_items_builds_and_sorts_accurately() {
        let (_tmp, mut p) = test_project();
        let ms = p.manifest().manuscript.clone();

        let mut chapters = Vec::with_capacity(40);
        let mut counts = HashMap::with_capacity(2000);
        for c in 0..40 {
            let ch = p.create_item(ItemKind::Folder, &format!("Chapter {:02}", 40 - c), Place::LastIn(ms.clone())).unwrap();
            counts.insert(ch.clone(), 10);
            for s in 0..49 {
                let sc = p.create_item(ItemKind::Text, &format!("Scene {:02}", 49 - s), Place::LastIn(ch.clone())).unwrap();
                counts.insert(sc, 100 + s);
            }
            chapters.push(ch);
        }

        let metrics = |id: &ItemId| RowMetrics { chars: counts.get(id).copied().unwrap_or(0), modified: None };
        let expected_chars: usize = counts.values().sum();

        let proj = build_projection(
            &p,
            std::slice::from_ref(&ms),
            &HashSet::new(),
            Some(OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Ascending }),
            &metrics,
        );
        assert_eq!(proj.rows.len(), 2000);
        assert_eq!(proj.all_items.len(), 2000);
        assert_eq!(proj.containers.len(), 40);
        assert_eq!(proj.totals.item_count, 2000);
        assert_eq!(proj.totals.total_chars, expected_chars);

        assert_eq!(p.item(&proj.rows[0].id).unwrap().title, "Chapter 01");
        assert_eq!(proj.rows[0].depth, 0);
        assert_eq!(p.item(&proj.rows[1].id).unwrap().title, "Scene 01");
        assert_eq!(proj.rows[1].depth, 1);
        assert_eq!(p.item(&proj.rows[49].id).unwrap().title, "Scene 49");

        let collapsed: HashSet<ItemId> = proj.containers.iter().cloned().collect();
        let proj_collapsed = build_projection(
            &p,
            std::slice::from_ref(&ms),
            &collapsed,
            Some(OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Ascending }),
            &metrics,
        );
        assert_eq!(proj_collapsed.rows.len(), 40);
        assert_eq!(proj_collapsed.totals, proj.totals);
    }

    #[test]
    fn outline_config_custom_columns_serialization_sanitization_and_interleaving() {
        let fields = vec![
            CustomField { id: "cf-text".into(), name: "Memo".into(), kind: CustomFieldKind::Text },
            CustomField { id: "cf-num".into(), name: "Order".into(), kind: CustomFieldKind::Number },
            CustomField { id: "cf-date".into(), name: "Date".into(), kind: CustomFieldKind::Date },
            CustomField { id: "cf-check".into(), name: "Done".into(), kind: CustomFieldKind::Checkbox },
            CustomField { id: "cf-choice".into(), name: "Place".into(), kind: CustomFieldKind::Choice(vec![]) },
        ];

        assert_eq!(OutlineColumn::Custom(Arc::from("cf-num")).custom_id(), Some("cf-num"));
        assert_eq!(OutlineColumn::Title.custom_id(), None);
        assert_eq!(OutlineColumn::Custom(Arc::from("cf-num")).label_key(), "");
        assert!(OutlineColumn::Custom(Arc::from("cf-num")).is_right_aligned_for(&fields));
        assert!(!OutlineColumn::Custom(Arc::from("cf-text")).is_right_aligned_for(&fields));

        let json = r#"{
            "columns": [
                {"column": "title", "visible": true, "width": 260.0},
                {"column": "custom:cf-num", "visible": true, "width": 100.0},
                {"column": "custom:deleted-field", "visible": true, "width": 120.0},
                {"column": "custom:", "visible": true, "width": 120.0},
                {"column": "future_custom", "visible": true, "width": 150.0},
                {"column": "label", "visible": true, "width": 120.0}
            ],
            "show_synopsis": true
        }"#;
        let parsed: OutlineConfig = serde_json::from_str(json).unwrap();
        let san = parsed.sanitized();
        assert!(san.columns.iter().any(|c| c.column == OutlineColumn::Custom(Arc::from("cf-num"))));
        assert!(san.columns.iter().any(|c| c.column == OutlineColumn::Custom(Arc::from("deleted-field"))));
        assert!(!san.columns.iter().any(|c| c.column.custom_id() == Some("")));

        let reconciled = parsed.sanitized_for(&fields);
        assert!(!reconciled.columns.iter().any(|c| c.column.custom_id() == Some("deleted-field")));
        assert_eq!(reconciled.columns[0].column, OutlineColumn::Title);
        assert_eq!(reconciled.columns[1].column, OutlineColumn::Custom(Arc::from("cf-num")));
        assert!(reconciled.columns[1].visible);
        assert_eq!(reconciled.columns[2].column, OutlineColumn::Label);

        let width_of = |id: &str| {
            let spec = reconciled.columns.iter().find(|c| c.column.custom_id() == Some(id)).unwrap();
            (spec.visible, spec.width)
        };
        assert_eq!(width_of("cf-text"), (false, 140.0));
        assert_eq!(width_of("cf-num"), (true, 100.0));
        assert_eq!(width_of("cf-date"), (false, 110.0));
        assert_eq!(width_of("cf-check"), (false, 68.0));
        assert_eq!(width_of("cf-choice"), (false, 120.0));

        let serialized = serde_json::to_string(&reconciled).unwrap();
        assert!(serialized.contains("\"custom:cf-num\""), "{serialized}");
        let back: OutlineConfig = serde_json::from_str(&serialized).unwrap();
        assert_eq!(back.sanitized_for(&fields), reconciled);

        let visible: Vec<OutlineColumn> = reconciled.visible_columns_for(&fields).into_iter().map(|c| c.column).collect();
        assert!(visible.contains(&OutlineColumn::Custom(Arc::from("cf-num"))));
        assert!(!visible.contains(&OutlineColumn::Custom(Arc::from("cf-text"))));
    }

    #[test]
    fn outline_projection_sorts_all_custom_field_types_and_sums_numbers() {
        let (_tmp, mut p) = test_project();
        let ms = p.manifest().manuscript.clone();

        let f_text = p.add_custom_field("Memo", CustomFieldType::Text).unwrap();
        let f_num = p.add_custom_field("Score", CustomFieldType::Number).unwrap();
        let f_num_empty = p.add_custom_field("UnusedNum", CustomFieldType::Number).unwrap();
        let f_date = p.add_custom_field("Date", CustomFieldType::Date).unwrap();
        let f_check = p.add_custom_field("Done", CustomFieldType::Checkbox).unwrap();
        let f_choice = p.add_custom_field("Place", CustomFieldType::Choice).unwrap();
        let opt_0 = p.add_choice_option(&f_choice, "Kyoto", None).unwrap();
        let opt_1 = p.add_choice_option(&f_choice, "Tokyo", None).unwrap();
        let opt_2 = p.add_choice_option(&f_choice, "Osaka", None).unwrap();

        let a = p.create_item(ItemKind::Folder, "A", Place::LastIn(ms.clone())).unwrap();
        let a_child = p.create_item(ItemKind::Text, "A1", Place::LastIn(a.clone())).unwrap();
        let b = p.create_item(ItemKind::Text, "B", Place::LastIn(ms.clone())).unwrap();
        let c = p.create_item(ItemKind::Text, "C", Place::LastIn(ms.clone())).unwrap();
        let d = p.create_item(ItemKind::Text, "D", Place::LastIn(ms.clone())).unwrap();

        p.set_meta(std::slice::from_ref(&a), MetaChange::Custom { field: f_text.clone(), value: Some(CustomValue::Text("beta".into())) }).unwrap();
        p.set_meta(std::slice::from_ref(&b), MetaChange::Custom { field: f_text.clone(), value: Some(CustomValue::Text("Alpha".into())) }).unwrap();
        p.set_meta(std::slice::from_ref(&c), MetaChange::Custom { field: f_text.clone(), value: Some(CustomValue::Text("alpha".into())) }).unwrap();

        p.set_meta(std::slice::from_ref(&a), MetaChange::Custom { field: f_num.clone(), value: Some(CustomValue::Number(CustomNumber::new(10.5).unwrap())) }).unwrap();
        p.set_meta(std::slice::from_ref(&a_child), MetaChange::Custom { field: f_num.clone(), value: Some(CustomValue::Number(CustomNumber::new(20.0).unwrap())) }).unwrap();
        p.set_meta(std::slice::from_ref(&b), MetaChange::Custom { field: f_num.clone(), value: Some(CustomValue::Number(CustomNumber::new(-2.5).unwrap())) }).unwrap();
        p.set_meta(std::slice::from_ref(&c), MetaChange::Custom { field: f_num.clone(), value: Some(CustomValue::Number(CustomNumber::new(0.0).unwrap())) }).unwrap();

        let d1 = Day::from_calendar_date(2024, time::Month::January, 1).unwrap();
        let d2 = Day::from_calendar_date(2025, time::Month::May, 1).unwrap();
        let d3 = Day::from_calendar_date(2026, time::Month::January, 1).unwrap();
        p.set_meta(std::slice::from_ref(&a), MetaChange::Custom { field: f_date.clone(), value: Some(CustomValue::Date(d2)) }).unwrap();
        p.set_meta(std::slice::from_ref(&b), MetaChange::Custom { field: f_date.clone(), value: Some(CustomValue::Date(d1)) }).unwrap();
        p.set_meta(std::slice::from_ref(&d), MetaChange::Custom { field: f_date.clone(), value: Some(CustomValue::Date(d3)) }).unwrap();

        p.set_meta(std::slice::from_ref(&b), MetaChange::Custom { field: f_check.clone(), value: Some(CustomValue::Checkbox(true)) }).unwrap();
        p.set_meta(std::slice::from_ref(&d), MetaChange::Custom { field: f_check.clone(), value: Some(CustomValue::Checkbox(true)) }).unwrap();

        p.set_meta(std::slice::from_ref(&a), MetaChange::Custom { field: f_choice.clone(), value: Some(CustomValue::Choice(opt_2)) }).unwrap();
        p.set_meta(std::slice::from_ref(&b), MetaChange::Custom { field: f_choice.clone(), value: Some(CustomValue::Choice(opt_0)) }).unwrap();
        p.set_meta(std::slice::from_ref(&c), MetaChange::Custom { field: f_choice.clone(), value: Some(CustomValue::Choice(opt_1)) }).unwrap();

        let metrics = |_: &ItemId| RowMetrics::default();
        let collapsed: HashSet<ItemId> = [a.clone()].into_iter().collect();

        let exp = build_projection(&p, std::slice::from_ref(&ms), &HashSet::new(), None, &metrics);
        let col = build_projection(&p, std::slice::from_ref(&ms), &collapsed, None, &metrics);
        assert_eq!(exp.totals.custom_sums.get(&f_num), Some(&CustomNumber::new(28.0).unwrap()));
        assert_eq!(exp.totals.custom_sums.get(&f_num_empty), None);
        assert_eq!(col.totals.custom_sums, exp.totals.custom_sums);

        let folder_proj = build_projection(&p, std::slice::from_ref(&a), &HashSet::new(), None, &metrics);
        assert_eq!(folder_proj.totals.custom_sums.get(&f_num), Some(&CustomNumber::new(30.5).unwrap()));
        let leaf_proj = build_projection(&p, std::slice::from_ref(&b), &HashSet::new(), None, &metrics);
        assert_eq!(leaf_proj.totals.custom_sums.get(&f_num), Some(&CustomNumber::new(-2.5).unwrap()));

        let top_ids = |field_id: &str, dir| {
            let proj = build_projection(
                &p,
                std::slice::from_ref(&ms),
                &collapsed,
                Some(OutlineSort { column: OutlineColumn::Custom(Arc::from(field_id)), direction: dir }),
                &metrics,
            );
            proj.rows.into_iter().map(|r| r.id).collect::<Vec<_>>()
        };

        assert_eq!(top_ids(&f_text, SortDirection::Ascending), vec![b.clone(), c.clone(), a.clone(), d.clone()]);
        assert_eq!(top_ids(&f_text, SortDirection::Descending), vec![a.clone(), c.clone(), b.clone(), d.clone()]);

        assert_eq!(top_ids(&f_num, SortDirection::Ascending), vec![b.clone(), c.clone(), a.clone(), d.clone()]);
        assert_eq!(top_ids(&f_num, SortDirection::Descending), vec![a.clone(), c.clone(), b.clone(), d.clone()]);

        assert_eq!(top_ids(&f_date, SortDirection::Ascending), vec![b.clone(), a.clone(), d.clone(), c.clone()]);
        assert_eq!(top_ids(&f_date, SortDirection::Descending), vec![d.clone(), a.clone(), b.clone(), c.clone()]);

        assert_eq!(top_ids(&f_check, SortDirection::Ascending), vec![a.clone(), c.clone(), b.clone(), d.clone()]);
        assert_eq!(top_ids(&f_check, SortDirection::Descending), vec![b.clone(), d.clone(), a.clone(), c.clone()]);

        assert_eq!(top_ids(&f_choice, SortDirection::Ascending), vec![b.clone(), c.clone(), a.clone(), d.clone()]);
        assert_eq!(top_ids(&f_choice, SortDirection::Descending), vec![a.clone(), c.clone(), b.clone(), d.clone()]);

        assert_eq!(top_ids("deleted-id", SortDirection::Ascending), vec![a.clone(), b.clone(), c.clone(), d.clone()]);
        assert_eq!(top_ids("deleted-id", SortDirection::Descending), vec![a, b, c, d]);
    }

    #[test]
    fn flat_projection_keeps_members_flat_totals_once_and_sorts_all_columns() {
        let (_dir, mut p) = test_project();
        let ms = p.manifest().manuscript.clone();
        let rs = p.manifest().research.clone();

        let folder = p.create_item(ItemKind::Folder, "Beta Chapter", Place::LastIn(ms.clone())).unwrap();
        let child = p.create_item(ItemKind::Text, "Hidden Child", Place::LastIn(folder.clone())).unwrap();
        let doc = p.create_item(ItemKind::Text, "Alpha Scene", Place::LastIn(ms.clone())).unwrap();
        let note = p.create_item(ItemKind::Text, "Gamma Note", Place::LastIn(rs.clone())).unwrap();
        let trashed = p.create_item(ItemKind::Text, "Trashed", Place::LastIn(ms.clone())).unwrap();
        p.move_to_trash(std::slice::from_ref(&trashed)).unwrap();

        let f_num = p.add_custom_field("Score", CustomFieldType::Number).unwrap();
        p.set_meta(std::slice::from_ref(&folder), MetaChange::TargetChars(1000)).unwrap();
        p.set_meta(std::slice::from_ref(&doc), MetaChange::TargetChars(2000)).unwrap();
        p.set_meta(
            std::slice::from_ref(&folder),
            MetaChange::Custom {
                field: f_num.clone(),
                value: Some(CustomValue::Number(CustomNumber::new(12.5).unwrap())),
            },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&child),
            MetaChange::Custom {
                field: f_num.clone(),
                value: Some(CustomValue::Number(CustomNumber::new(99.0).unwrap())),
            },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&note),
            MetaChange::Custom {
                field: f_num.clone(),
                value: Some(CustomValue::Number(CustomNumber::new(3.5).unwrap())),
            },
        )
        .unwrap();

        let metrics: HashMap<ItemId, RowMetrics> = [
            (folder.clone(), RowMetrics { chars: 100, modified: None }),
            (child.clone(), RowMetrics { chars: 5000, modified: None }),
            (doc.clone(), RowMetrics { chars: 350, modified: None }),
            (note.clone(), RowMetrics { chars: 50, modified: None }),
            (trashed.clone(), RowMetrics { chars: 999, modified: None }),
        ]
        .into_iter()
        .collect();

        let missing = ItemId::parse("missing-item").unwrap();
        let members = vec![folder.clone(), note.clone(), doc.clone(), folder.clone(), trashed, missing];
        let proj = build_flat_projection(&p, &members, &metrics, None);

        assert_eq!(proj.reorder_parent, None);
        assert!(proj.containers.is_empty());
        assert_eq!(proj.all_items, vec![folder.clone(), note.clone(), doc.clone()]);
        assert_eq!(
            proj.rows,
            vec![
                OutlineRow {
                    id: folder.clone(),
                    depth: 0,
                    has_children: false,
                    expanded: false,
                    own_chars: 100,
                    total_chars: 100,
                    total_target: 1000,
                },
                OutlineRow {
                    id: note.clone(),
                    depth: 0,
                    has_children: false,
                    expanded: false,
                    own_chars: 50,
                    total_chars: 50,
                    total_target: 0,
                },
                OutlineRow {
                    id: doc.clone(),
                    depth: 0,
                    has_children: false,
                    expanded: false,
                    own_chars: 350,
                    total_chars: 350,
                    total_target: 2000,
                },
            ]
        );
        assert_eq!(proj.totals.item_count, 3);
        assert_eq!(proj.totals.total_chars, 500);
        assert_eq!(proj.totals.total_target, 3000);
        assert_eq!(proj.totals.custom_sums.get(&f_num), Some(&CustomNumber::new(16.0).unwrap()));

        let by_title = build_flat_projection(
            &p,
            &members,
            &metrics,
            Some(&OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Ascending }),
        );
        assert_eq!(
            by_title.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
            vec![doc.clone(), folder.clone(), note.clone()]
        );

        let by_chars_desc = build_flat_projection(
            &p,
            &members,
            &metrics,
            Some(&OutlineSort { column: OutlineColumn::Chars, direction: SortDirection::Descending }),
        );
        assert_eq!(
            by_chars_desc.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
            vec![doc.clone(), folder.clone(), note.clone()]
        );

        let by_custom = build_flat_projection(
            &p,
            &members,
            &metrics,
            Some(&OutlineSort {
                column: OutlineColumn::Custom(Arc::from(f_num.as_str())),
                direction: SortDirection::Ascending,
            }),
        );
        assert_eq!(
            by_custom.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
            vec![note, folder, doc]
        );
    }
}
