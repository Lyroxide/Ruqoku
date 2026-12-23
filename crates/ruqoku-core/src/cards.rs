//! Pure layout, geometry, navigation and selection helpers for the Cards view.

mod arrow;
mod face;
mod fit;
mod grid;
mod lanes;

pub use arrow::CardArrow;
pub use face::{CardFace, CardField};
pub use fit::*;
pub use grid::{
    CardGrid, RUN_HEADING, RUN_SPACE, Rect, card_at, cards_in_sight, cards_within, columns, contains_point,
};
pub use lanes::{LanePlace, LanesPlan, lane_slot, plan_lanes};

use grid::overlaps_band;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::collections::{CollectionRef, Subject};
use crate::doc::Document;
use crate::project::{
    CardPos, CustomFieldKind, CustomValue, DropAt, ItemId, Manifest, MetaChange, Project,
};

/// The range of card widths, in logical pixels.
pub const CARD_WIDTH: (f32, f32) = (150.0, 420.0);
/// Default card width, in logical pixels: three across a pane beside one
/// sidebar and two beside both, or about twice as many slips.
pub const DEFAULT_CARD_WIDTH: f32 = 268.0;

/// How a card is drawn: wide with its text in lines, or as a slip, tall and
/// narrow with its text in columns. A slip is a little shorter in a lane, where
/// several rows stand over each other, and smaller on the freeform board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CardForm {
    #[default]
    Wide,
    Slip,
    LaneSlip,
    FreeSlip,
}

impl CardForm {
    pub fn is_slip(self) -> bool {
        self != CardForm::Wide
    }

    /// The form cards take in `arrangement`, as slips or not.
    pub fn of(arrangement: CardArrangement, slips: bool) -> Self {
        match arrangement {
            _ if !slips => CardForm::Wide,
            CardArrangement::Grid => CardForm::Slip,
            CardArrangement::Lanes => CardForm::LaneSlip,
            CardArrangement::Freeform => CardForm::FreeSlip,
        }
    }

    /// What the setting for [`CardAspect`] is called for cards of this form:
    /// it sets a slip's height alone.
    pub fn aspect_key(self) -> &'static str {
        if self.is_slip() { "cards.height" } else { "cards.aspect" }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardAspect {
    #[default]
    ThreeTwo,
    FourThree,
    OneOne,
    FiveThree,
}

impl CardAspect {
    pub const ALL: [CardAspect; 4] = [
        CardAspect::ThreeTwo,
        CardAspect::FourThree,
        CardAspect::OneOne,
        CardAspect::FiveThree,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CardAspect::ThreeTwo => "3:2",
            CardAspect::FourThree => "4:3",
            CardAspect::OneOne => "1:1",
            CardAspect::FiveThree => "5:3",
        }
    }

    /// What a slip's height is called at this setting: a slip's proportions
    /// aren't a card's, so the setting makes it taller or lower.
    pub fn slip_key(self) -> &'static str {
        match self {
            CardAspect::FiveThree => "cards.height_low",
            CardAspect::ThreeTwo => "cards.height_normal",
            CardAspect::FourThree => "cards.height_tall",
            CardAspect::OneOne => "cards.height_tallest",
        }
    }

    pub fn height_for(self, width: f32) -> f32 {
        match self {
            CardAspect::ThreeTwo => (width * 2.0 / 3.0).round(),
            CardAspect::FourThree => (width * 3.0 / 4.0).round(),
            CardAspect::OneOne => width.round(),
            CardAspect::FiveThree => (width * 3.0 / 5.0).round(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardSpacing {
    Compact,
    #[default]
    Normal,
    Wide,
}

impl CardSpacing {
    pub const ALL: [CardSpacing; 3] = [CardSpacing::Compact, CardSpacing::Normal, CardSpacing::Wide];

    pub fn px(self) -> f32 {
        match self {
            CardSpacing::Compact => 10.0,
            CardSpacing::Normal => 16.0,
            CardSpacing::Wide => 24.0,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            CardSpacing::Compact => "cards.spacing_compact",
            CardSpacing::Normal => "cards.spacing_normal",
            CardSpacing::Wide => "cards.spacing_wide",
        }
    }
}

/// Per-project grid layout settings for the Cards view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardsLayout {
    pub width: f32,
    pub aspect: CardAspect,
    pub spacing: CardSpacing,
    /// How much wider than `width` a grid lays each card out to fill its
    /// board ([`CardsLayout::filling`]); never saved.
    #[serde(skip)]
    pub grown: f32,
    /// How the board that shows the cards draws them; never saved.
    #[serde(skip)]
    pub form: CardForm,
}

impl Default for CardsLayout {
    fn default() -> Self {
        CardsLayout {
            width: DEFAULT_CARD_WIDTH,
            aspect: CardAspect::ThreeTwo,
            spacing: CardSpacing::Normal,
            grown: 0.0,
            form: CardForm::Wide,
        }
    }
}

impl CardsLayout {
    pub fn clamped(self) -> Self {
        let width =
            if self.width.is_finite() { self.width } else { DEFAULT_CARD_WIDTH }.clamp(CARD_WIDTH.0, CARD_WIDTH.1);
        CardsLayout { width, ..self }
    }

    /// A widened card keeps the set width's height: the extra width holds
    /// more of each line, not an empty band above the footer. A slip's width
    /// follows the set one and its height the proportions alone, since the
    /// length of a column is what its text is read by.
    pub fn card_size(self) -> (f32, f32) {
        let w = self.clamped().width;
        let slip = |narrow: f32, tall: f32| ((w * narrow).round(), self.aspect.height_for(tall * 1.5));
        match self.form {
            CardForm::Wide => (w + self.grown.max(0.0), self.aspect.height_for(w)),
            CardForm::Slip => slip(0.64, 348.0),
            CardForm::LaneSlip => slip(0.64, 256.0),
            CardForm::FreeSlip => slip(0.56, 250.0),
        }
    }

    /// The room between two cards side by side, and between two rows of them.
    pub fn gaps(self) -> (f32, f32) {
        let gap = self.spacing.px();
        match self.form {
            CardForm::Wide | CardForm::FreeSlip => (gap, gap),
            CardForm::Slip => (gap - 2.0, gap + 2.0),
            CardForm::LaneSlip => (gap - 2.0, gap - 2.0),
        }
    }

    /// The room around the grid: at its sides, and over and under it.
    pub fn grid_pad(self) -> (f32, f32) {
        if self.form.is_slip() { (30.0, 26.0) } else { (22.0, 22.0) }
    }

    /// The room around the lanes.
    pub fn lanes_pad(self) -> (f32, f32) {
        if self.form.is_slip() { (24.0, 20.0) } else { (22.0, 22.0) }
    }

    /// These cards where one has `room` across. A board only scrolls up and
    /// down, so a card set wider than that is laid out as if it were set as
    /// wide as fits, but never under the narrowest setting.
    pub fn fitted(self, room: f32) -> Self {
        let set = self.card_size().0;
        if !room.is_finite() || room >= set {
            return self;
        }
        CardsLayout { width: self.clamped().width * room / set, ..self }.clamped()
    }

    /// The grid as laid out on a board `viewport_width` wide: the set
    /// width decides how many columns fit, and wide cards then share the room
    /// left over, so the board has no wide gutters while a synopsis is cut
    /// short. A card grows by half at most, never past the widest setting, and
    /// keeps its height. A slip stays as wide as its columns of text need.
    pub fn filling(self, viewport_width: f32, pad: f32) -> Self {
        let base = CardsLayout { grown: 0.0, ..self.clamped() }.fitted(viewport_width - 2.0 * pad);
        if base.form.is_slip() {
            return base;
        }
        let (w, gap) = (base.width, base.gaps().0);
        let cols = columns(viewport_width, w, gap, pad) as f32;
        let fill = (viewport_width - 2.0 * pad - (cols - 1.0) * gap) / cols;
        if !fill.is_finite() || fill <= w {
            return base;
        }
        CardsLayout { grown: fill.min(w * 1.5).min(CARD_WIDTH.1) - w, ..base }
    }

    /// The grid on a board `viewport_width` wide.
    pub fn grid(self, viewport_width: f32, rtl: bool) -> CardGrid {
        let pad = self.grid_pad();
        let layout = self.filling(viewport_width, pad.0);
        let gap = layout.gaps();
        let set = CardsLayout { grown: 0.0, ..self };
        let cols = columns(viewport_width, set.card_size().0, gap.0, pad.0);
        CardGrid { cols, card: layout.card_size(), gap, pad, rtl }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridMove {
    Left,
    Right,
    Up,
    Down,
}

/// The run card `index` falls in, and its place within that run.
fn run_of(runs: &[usize], index: usize) -> (usize, usize) {
    let mut start = 0;
    for (r, &n) in runs.iter().enumerate() {
        if index < start + n {
            return (r, index - start);
        }
        start += n;
    }
    let last = runs.len().saturating_sub(1);
    (last, index - (start - runs.get(last).copied().unwrap_or(0)))
}

/// Next selected card index for an arrow move in a grid of `len` cards and
/// `cols` columns whose cards fall into `runs`, respecting `rtl`
/// horizontal reading direction. Up and down cross from one run's rows to
/// the next run's, keeping the column where the row is long enough.
pub fn step_index(runs: &[usize], current: usize, len: usize, cols: usize, dir: GridMove, rtl: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current.min(len - 1);
    let cols = cols.max(1);
    if runs.len() >= 2 && matches!(dir, GridMove::Up | GridMove::Down) {
        let (run, i) = run_of(runs, current);
        let start = |r: usize| runs[..r].iter().sum::<usize>();
        let (row, col) = (i / cols, i % cols);
        let n = runs[run];
        return match dir {
            GridMove::Up if row > 0 => current - cols,
            GridMove::Up if run > 0 && runs[run - 1] > 0 => {
                let m = runs[run - 1];
                start(run - 1) + ((m - 1) / cols * cols + col).min(m - 1)
            }
            GridMove::Down if row < (n - 1) / cols => (current + cols).min(start(run) + n - 1),
            GridMove::Down if run + 1 < runs.len() && runs[run + 1] > 0 => start(run + 1) + col.min(runs[run + 1] - 1),
            _ => current,
        };
    }
    match dir {
        GridMove::Left => {
            if rtl {
                (current + 1).min(len - 1)
            } else {
                current.saturating_sub(1)
            }
        }
        GridMove::Right => {
            if rtl {
                current.saturating_sub(1)
            } else {
                (current + 1).min(len - 1)
            }
        }
        GridMove::Up => current.checked_sub(cols).unwrap_or(current),
        GridMove::Down => {
            let last_row = (len - 1) / cols;
            if current / cols < last_row { (current + cols).min(len - 1) } else { current }
        }
    }
}

/// Drop zone across a card's width, where `fraction_x` runs 0..1 left to right.
pub fn drop_zone(fraction_x: f32, can_hold: bool, rtl: bool) -> DropAt {
    let f = if rtl { 1.0 - fraction_x } else { fraction_x };
    DropAt::at(f, can_hold, false)
}

/// Leading non-empty paragraphs' plain text joined with `\n`, trimmed to at most
/// `max_chars` characters with `…` if truncated. Scans at most `max_chars + 1`
/// characters without copying the rest of the document.
pub fn text_standin(doc: &Document, max_chars: usize) -> String {
    if max_chars == 0 || crate::project::DocumentTemplate::is_untouched_sheet(doc) {
        return String::new();
    }
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for p in doc.paragraphs() {
        let line = p.text.trim();
        if line.is_empty() {
            continue;
        }
        if !out.is_empty() {
            if count >= max_chars {
                truncated = true;
                break;
            }
            out.push('\n');
            count += 1;
        }
        for ch in line.chars() {
            if count >= max_chars {
                truncated = true;
                break;
            }
            out.push(ch);
            count += 1;
        }
        if truncated {
            break;
        }
    }
    if truncated {
        out.pop();
        while out.ends_with('\n') {
            out.pop();
        }
        out.push('…');
    }
    out
}

/// Resolves a Cards view's subject into `(cards, reorder_parent)`.
///
/// A single non-trash item shows its children and allows reordering inside it;
/// a multi-selection shows the selected non-trash items in tree order with
/// reordering disabled.
pub fn card_items(project: &Project, subject: &[ItemId]) -> (Vec<ItemId>, Option<ItemId>) {
    match subject {
        [] => (Vec::new(), None),
        [one] => {
            if project.item(one).is_some() && !project.in_trash(one) {
                (project.children(one).to_vec(), Some(one.clone()))
            } else {
                (Vec::new(), None)
            }
        }
        many => {
            let items = project.in_tree_order(many).into_iter().filter(|id| !project.in_trash(id)).collect();
            (items, None)
        }
    }
}

/// The runs a multi-selection's cards fall into in the grid: each a
/// stretch of cards, in tree order, that share a parent, with that parent.
/// Cards of a single subject, or all of one parent, make no runs.
pub fn parent_runs(project: &Project, subject: &[ItemId], cards: &[ItemId]) -> Vec<(Option<ItemId>, usize)> {
    if subject.len() < 2 {
        return Vec::new();
    }
    let mut runs: Vec<(Option<ItemId>, usize)> = Vec::new();
    for id in cards {
        let parent = project.item(id).and_then(|it| it.parent.clone());
        match runs.last_mut() {
            Some((p, n)) if *p == parent => *n += 1,
            _ => runs.push((parent, 1)),
        }
    }
    if runs.len() < 2 {
        runs.clear();
    }
    runs
}

/// How cards are arranged on the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardArrangement {
    #[default]
    Grid,
    Lanes,
    Freeform,
}

impl CardArrangement {
    pub const ALL: [CardArrangement; 3] = [
        CardArrangement::Grid,
        CardArrangement::Lanes,
        CardArrangement::Freeform,
    ];

    pub fn key(self) -> &'static str {
        match self {
            CardArrangement::Grid => "cards.arrangement_grid",
            CardArrangement::Lanes => "cards.arrangement_lanes",
            CardArrangement::Freeform => "cards.arrangement_freeform",
        }
    }
}

/// Which metadata field defines the lanes in Lanes arrangement.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaneField {
    #[default]
    Label,
    Status,
    Keywords,
    Custom { id: String },
}

/// Per-pane configuration for the Lanes arrangement.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanesConfig {
    pub field: LaneField,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
}

impl LanesConfig {
    /// Falls back deleted or non-choice custom fields to Label and drops unknown or
    /// duplicate picked keywords against `manifest`.
    pub fn sanitized(&self, manifest: &Manifest) -> LanesConfig {
        let field = match &self.field {
            LaneField::Custom { id } => match manifest.custom_field(id) {
                Some(cf) if matches!(cf.kind, CustomFieldKind::Choice(_)) => {
                    LaneField::Custom { id: id.clone() }
                }
                _ => LaneField::Label,
            },
            other => other.clone(),
        };
        let mut keywords = Vec::new();
        for kw_id in &self.keywords {
            if manifest.keyword(kw_id).is_some() && !keywords.contains(kw_id) {
                keywords.push(kw_id.clone());
            }
        }
        LanesConfig { field, keywords }
    }
}

/// Combined arrangement and lane settings for a Cards board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardsBoardState {
    pub arrangement: CardArrangement,
    pub lanes: LanesConfig,
}

/// Identifies the board that owns Freeform card positions and arrows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BoardKey {
    Container(ItemId),
    Collection(String),
    Ephemeral,
}

impl BoardKey {
    pub fn for_subject(subject: &Subject) -> Self {
        match subject {
            Subject::Items(items) => match items.as_slice() {
                [one] => BoardKey::Container(one.clone()),
                _ => BoardKey::Ephemeral,
            },
            Subject::Collection(col) => match col {
                CollectionRef::User(id) => BoardKey::Collection(format!("user:{id}")),
                CollectionRef::RecentlyEdited => {
                    BoardKey::Collection("builtin:recently_edited".to_string())
                }
                CollectionRef::SearchResults => {
                    BoardKey::Collection("builtin:search_results".to_string())
                }
            },
        }
    }

    pub fn storage_key(&self) -> Option<String> {
        match self {
            BoardKey::Container(id) => Some(id.as_str().to_string()),
            BoardKey::Collection(k) => Some(format!("collection:{k}")),
            BoardKey::Ephemeral => None,
        }
    }
}

/// Identifies one lane in the Lanes arrangement.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LaneId {
    Value(String),
    Unassigned,
}

/// What one lane is called and the colour it is marked in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneDef {
    pub id: LaneId,
    pub name: String,
    pub color: Option<String>,
}

/// Result of assigning cards to lanes: lanes in display order and each card's lane index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneAssignment {
    pub lanes: Vec<LaneDef>,
    pub card_lanes: Vec<usize>,
}

fn non_empty_color(c: &str) -> Option<String> {
    (!c.is_empty()).then(|| c.to_string())
}

/// Builds the lane list and assigns every card in `cards` to a lane index.
pub fn build_lanes(
    project: &Project,
    cards: &[ItemId],
    config: &LanesConfig,
    unassigned_name: &str,
) -> LaneAssignment {
    let manifest = project.manifest();
    let cfg = config.sanitized(manifest);
    let mut lanes: Vec<LaneDef> = match &cfg.field {
        LaneField::Label => manifest
            .labels
            .iter()
            .map(|l| LaneDef {
                id: LaneId::Value(l.id.clone()),
                name: l.name.clone(),
                color: non_empty_color(&l.color),
            })
            .collect(),
        LaneField::Status => manifest
            .statuses
            .iter()
            .map(|s| LaneDef {
                id: LaneId::Value(s.id.clone()),
                name: s.name.clone(),
                color: None,
            })
            .collect(),
        LaneField::Keywords => cfg
            .keywords
            .iter()
            .filter_map(|kw_id| manifest.keyword(kw_id))
            .map(|kw| LaneDef {
                id: LaneId::Value(kw.id.clone()),
                name: kw.name.clone(),
                color: non_empty_color(&kw.color),
            })
            .collect(),
        LaneField::Custom { id } => manifest
            .custom_field(id)
            .map(|cf| {
                cf.kind
                    .options()
                    .iter()
                    .map(|opt| LaneDef {
                        id: LaneId::Value(opt.id.clone()),
                        name: opt.name.clone(),
                        color: opt.color.as_deref().and_then(non_empty_color),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let unassigned_idx = lanes.len();
    lanes.push(LaneDef {
        id: LaneId::Unassigned,
        name: unassigned_name.to_string(),
        color: None,
    });

    let lane_index_of = |val: &str| -> Option<usize> {
        lanes.iter().position(|l| matches!(&l.id, LaneId::Value(v) if v == val))
    };

    let custom_field = match &cfg.field {
        LaneField::Custom { id } => manifest.custom_field(id),
        _ => None,
    };

    let card_lanes = cards
        .iter()
        .map(|id| {
            let Some(it) = project.item(id) else {
                return unassigned_idx;
            };
            match &cfg.field {
                LaneField::Label => it
                    .label
                    .as_deref()
                    .and_then(&lane_index_of)
                    .unwrap_or(unassigned_idx),
                LaneField::Status => it
                    .status
                    .as_deref()
                    .and_then(&lane_index_of)
                    .unwrap_or(unassigned_idx),
                LaneField::Keywords => cfg
                    .keywords
                    .iter()
                    .position(|kw_id| it.keywords.contains(kw_id))
                    .unwrap_or(unassigned_idx),
                LaneField::Custom { .. } => custom_field
                    .and_then(|cf| it.custom_value(cf))
                    .and_then(|v| match v {
                        CustomValue::Choice(opt_id) => lane_index_of(&opt_id),
                        _ => None,
                    })
                    .unwrap_or(unassigned_idx),
            }
        })
        .collect();

    LaneAssignment { lanes, card_lanes }
}

/// Metadata changes required to move a card into `target_lane`.
pub fn lane_meta_changes(
    manifest: &Manifest,
    config: &LanesConfig,
    target_lane: &LaneId,
) -> Vec<MetaChange> {
    let cfg = config.sanitized(manifest);
    let val = match target_lane {
        LaneId::Value(v) => Some(v.clone()),
        LaneId::Unassigned => None,
    };
    match cfg.field {
        LaneField::Label => vec![MetaChange::Label(val)],
        LaneField::Status => vec![MetaChange::Status(val)],
        LaneField::Custom { id } => vec![MetaChange::Custom {
            field: id,
            value: val.map(CustomValue::Choice),
        }],
        LaneField::Keywords => {
            let target_rank = val
                .as_ref()
                .and_then(|k| cfg.keywords.iter().position(|kw| kw == k))
                .unwrap_or(cfg.keywords.len());
            let mut out: Vec<MetaChange> =
                cfg.keywords[..target_rank].iter().map(|kw| MetaChange::RemoveKeyword(kw.clone())).collect();
            if let Some(k) = val {
                out.push(MetaChange::AddKeyword(k));
            }
            out
        }
    }
}

/// Minimum and maximum zoom levels for the Freeform canvas.
pub const FREEFORM_ZOOM: (f32, f32) = (0.25, 2.0);

/// The whole group if the two cards are connected. Hidden cards can't
/// bridge two groups, and the direction of an arrow doesn't matter.
pub fn freeform_connected_group(
    project: &Project,
    board: &str,
    visible: &[ItemId],
    anchor: &ItemId,
    target: &ItemId,
) -> Option<Vec<ItemId>> {
    let mut neighbors: HashMap<_, Vec<_>> = visible.iter().map(|id| (id, Vec::new())).collect();
    for id in visible {
        let Some(data) = project.item(id).and_then(|it| it.card_boards.get(board)) else { continue };
        for link in &data.links {
            if let Some(other) = neighbors.get_mut(&link.to) {
                other.push(id);
                neighbors.entry(id).or_default().push(&link.to);
            }
        }
    }

    // Removing a visited entry also handles cycles and reciprocal arrows.
    let mut group = Vec::new();
    let mut pending = vec![anchor];
    while let Some(id) = pending.pop() {
        if let Some(adjacent) = neighbors.remove(id) {
            group.push(id.clone());
            pending.extend(adjacent);
        }
    }
    group.contains(target).then_some(group)
}

fn freeform_overlaps(existing: &[CardPos], x: f64, y: f64, cw: f64, ch: f64) -> bool {
    existing
        .iter()
        .any(|p| x < p.x() + cw && x + cw > p.x() && y < p.y() + ch && y + ch > p.y())
}

/// Finds the nearest non-overlapping grid-stepped spot near `anchor` (or `(pad, pad)`),
/// trying the adjacent slot in reading direction first and then expanding rings.
pub fn freeform_next_free_spot(
    existing: &[CardPos],
    anchor: Option<CardPos>,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
) -> CardPos {
    freeform_clear_spot(existing, &[], anchor, layout, pad, rtl)
}

/// [`freeform_next_free_spot`] that also keeps off what lies over the board
/// at `covered`.
pub fn freeform_clear_spot(
    existing: &[CardPos],
    covered: &[Rect],
    anchor: Option<CardPos>,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
) -> CardPos {
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    let cw = f64::from(card_w);
    let ch = f64::from(card_h);
    let step_x = f64::from(card_w + gap);
    let step_y = f64::from(card_h + gap);
    let pad64 = f64::from(if pad.is_finite() { pad } else { 0.0 });
    let (ax, ay) = match anchor {
        Some(a) => (a.x(), a.y()),
        None => (pad64, pad64),
    };
    let covered: Vec<_> =
        covered.iter().map(|c| (f64::from(c.0), f64::from(c.1), f64::from(c.2), f64::from(c.3))).collect();
    let taken = |x: f64, y: f64| {
        freeform_overlaps(existing, x, y, cw, ch)
            || covered.iter().any(|c| x < c.0 + c.2 && x + cw > c.0 && y < c.1 + c.3 && y + ch > c.1)
    };
    if anchor.is_none()
        && !taken(ax, ay)
        && let Some(pos) = CardPos::new(ax, ay)
    {
        return pos;
    }
    let dir: i64 = if rtl { -1 } else { 1 };
    // The rings go on past everything that could be in the way.
    let over = covered.iter().map(|c| (c.2 / step_x).max(c.3 / step_y).ceil() as i64 + 1).sum::<i64>();
    let max_ring = existing.len() as i64 + 2 + over.min(64);
    let mut ring_pts = Vec::new();
    for r in 1..=max_ring {
        ring_pts.clear();
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dy.abs()) == r {
                    ring_pts.push((dx, dy));
                }
            }
        }
        ring_pts.sort_by_key(|&(dx, dy)| {
            let is_primary = !(dy == 0 && dx == r * dir);
            let above = dy < 0;
            let dist2 = dx * dx + dy * dy;
            (is_primary, above, dist2, dy.abs(), -(dx * dir))
        });
        for &(dx, dy) in &ring_pts {
            let x = ax + dx as f64 * step_x;
            let y = ay + dy as f64 * step_y;
            if !taken(x, y)
                && let Some(pos) = CardPos::new(x, y)
            {
                return pos;
            }
        }
    }
    CardPos::new(ax + (max_ring + 1) as f64 * dir as f64 * step_x, ay)
        .unwrap_or_else(|| CardPos::new(0.0, 0.0).unwrap())
}

/// Geometry and reading direction of a Freeform board.
#[derive(Clone, Copy, Debug)]
pub struct FreeformBoard {
    pub layout: CardsLayout,
    pub pad: f32,
    pub viewport_w: f32,
    pub rtl: bool,
}

/// Resolves board positions for every card in `cards` on a Freeform canvas.
pub fn freeform_resolve_positions(
    project: &Project,
    cards: &[ItemId],
    board_key: &BoardKey,
    ephemeral: &HashMap<ItemId, CardPos>,
    board: FreeformBoard,
) -> Vec<CardPos> {
    if cards.is_empty() {
        return Vec::new();
    }
    let storage_key = board_key.storage_key();
    let stored: Vec<Option<CardPos>> = cards
        .iter()
        .map(|id| match &storage_key {
            Some(key) => project.item(id).and_then(|it| it.card_position(key)),
            None => ephemeral.get(id).copied(),
        })
        .collect();

    if stored.iter().all(Option::is_none) {
        let (card, gap) = (board.layout.card_size(), board.layout.gaps());
        let cols = columns(board.viewport_w, card.0, gap.0, board.pad);
        let grid = CardGrid { cols, card, gap, pad: (board.pad, board.pad), rtl: board.rtl };
        return (0..cards.len())
            .map(|i| {
                let (x, y, _, _) = grid.rect(i);
                CardPos::from_f32(x, y).unwrap_or_else(|| CardPos::new(0.0, 0.0).unwrap())
            })
            .collect();
    }

    let mut occupied: Vec<CardPos> = stored.iter().filter_map(|&p| p).collect();
    let mut last_pos: Option<CardPos> = None;
    let mut out = Vec::with_capacity(cards.len());
    for opt in stored {
        if let Some(pos) = opt {
            last_pos = Some(pos);
            out.push(pos);
        } else {
            let pos = freeform_next_free_spot(&occupied, last_pos, board.layout, board.pad, board.rtl);
            occupied.push(pos);
            last_pos = Some(pos);
            out.push(pos);
        }
    }
    out
}

/// Snaps card positions to a `(card_w + gap, card_h + gap)` grid anchored at `(min_x, min_y)`.
/// Each visual row gets its own grid row, and a card that lands on a taken cell moves right
/// along its row, so reading order is kept and no cards overlap. Idempotent.
pub fn freeform_tidy(positions: &[CardPos], layout: CardsLayout, pad: f32, rtl: bool) -> Vec<CardPos> {
    if positions.is_empty() {
        return Vec::new();
    }
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    let step_x = f64::from(card_w + gap);
    let step_y = f64::from(card_h + gap);
    let pad64 = f64::from(if pad.is_finite() { pad } else { 0.0 });
    let origin_x = positions.iter().map(|p| p.x()).reduce(f64::min).unwrap_or(pad64);
    let origin_y = positions.iter().map(|p| p.y()).reduce(f64::min).unwrap_or(pad64);

    let mut out = positions.to_vec();
    let mut prev_gy: Option<i64> = None;
    for mut row in freeform_rows(positions, card_h) {
        let mut gy = ((positions[row[0]].y() - origin_y) / step_y).round() as i64;
        if let Some(p) = prev_gy {
            gy = gy.max(p + 1);
        }
        prev_gy = Some(gy);
        sort_row_for_reading(&mut row, positions, rtl);
        if rtl {
            row.reverse();
        }
        let mut prev_gx: Option<i64> = None;
        for idx in row {
            let mut gx = ((positions[idx].x() - origin_x) / step_x).round() as i64;
            if let Some(p) = prev_gx {
                gx = gx.max(p + 1);
            }
            prev_gx = Some(gx);
            out[idx] = CardPos::new(origin_x + gx as f64 * step_x, origin_y + gy as f64 * step_y).unwrap_or(positions[idx]);
        }
    }
    out
}

/// Groups card indices into visual rows, top to bottom. A card joins the current row when
/// it is within `card_h * 0.5` of that row's topmost card.
fn freeform_rows(positions: &[CardPos], card_h: f32) -> Vec<Vec<usize>> {
    let mut by_y: Vec<usize> = (0..positions.len()).collect();
    by_y.sort_by(|&a, &b| positions[a].y().total_cmp(&positions[b].y()).then_with(|| a.cmp(&b)));
    let threshold = f64::from(if card_h.is_finite() { card_h.max(0.0) } else { 0.0 }) * 0.5;
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for idx in by_y {
        let y = positions[idx].y();
        match rows.last_mut() {
            Some(row) if (y - positions[row[0]].y()).abs() <= threshold => row.push(idx),
            _ => rows.push(vec![idx]),
        }
    }
    rows
}

/// Orders cards by visual row, top to bottom, and LTR or RTL within each row.
pub fn freeform_reading_order(
    cards: &[ItemId],
    positions: &[CardPos],
    card_h: f32,
    rtl: bool,
) -> Vec<ItemId> {
    let n = cards.len().min(positions.len());
    let mut out = Vec::with_capacity(n);
    for mut row in freeform_rows(&positions[..n], card_h) {
        sort_row_for_reading(&mut row, positions, rtl);
        out.extend(row.into_iter().map(|idx| cards[idx].clone()));
    }
    out
}

fn sort_row_for_reading(row: &mut [usize], positions: &[CardPos], rtl: bool) {
    row.sort_by(|&a, &b| {
        let cmp_x = if rtl {
            positions[b].x().total_cmp(&positions[a].x())
        } else {
            positions[a].x().total_cmp(&positions[b].x())
        };
        cmp_x
            .then_with(|| positions[a].y().total_cmp(&positions[b].y()))
            .then_with(|| a.cmp(&b))
    });
}

/// Topmost card containing point `p` in board coordinates on a Freeform canvas.
pub fn freeform_card_at_point(
    positions: &[CardPos],
    layout: CardsLayout,
    p: (f32, f32),
) -> Option<usize> {
    let (cw, ch) = layout.card_size();
    let rect = |i: usize| (positions[i].x_f32(), positions[i].y_f32(), cw, ch);
    (0..positions.len()).rev().find(|&i| contains_point(rect(i), p))
}

/// Indices of cards intersecting the rubber-band rectangle spanned by `a` and `b` on a Freeform canvas.
pub fn freeform_cards_in_rect(
    positions: &[CardPos],
    layout: CardsLayout,
    a: (f32, f32),
    b: (f32, f32),
) -> Vec<usize> {
    let (cw, ch) = layout.card_size();
    let rect = |i: usize| (positions[i].x_f32(), positions[i].y_f32(), cw, ch);
    (0..positions.len()).filter(|&i| overlaps_band(rect(i), a, b)).collect()
}

/// Next selected card index for spatial arrow navigation on a Freeform canvas.
pub fn freeform_step_index(current: usize, positions: &[CardPos], dir: GridMove) -> usize {
    if positions.is_empty() {
        return 0;
    }
    let current = current.min(positions.len() - 1);
    let cur = positions[current];
    let mut best: Option<(f64, usize)> = None;
    for (i, p) in positions.iter().enumerate() {
        if i == current {
            continue;
        }
        let dx = p.x() - cur.x();
        let dy = p.y() - cur.y();
        let (primary, cross) = match dir {
            GridMove::Right => (dx, dy.abs()),
            GridMove::Left => (-dx, dy.abs()),
            GridMove::Down => (dy, dx.abs()),
            GridMove::Up => (-dy, dx.abs()),
        };
        if primary <= 0.0 {
            continue;
        }
        let score = primary * primary + 4.0 * cross * cross;
        if best.is_none_or(|(b_score, b_idx)| {
            score.total_cmp(&b_score).then_with(|| i.cmp(&b_idx)).is_lt()
        }) {
            best = Some((score, i));
        }
    }
    best.map_or(current, |(_, i)| i)
}

/// Computes `(pan_x, pan_y, zoom)` to fit every card inside `viewport = (vw, vh)` with
/// `pad` logical pixels of margin under the canvas transform `screen = board * zoom + pan`.
/// Zoom is clamped to [`FREEFORM_ZOOM`] and capped at `1.0` when all cards already fit.
pub fn freeform_fit_viewport(
    positions: &[CardPos],
    layout: CardsLayout,
    viewport: (f32, f32),
    pad: f32,
) -> (f32, f32, f32) {
    let (vw, vh) = viewport;
    if positions.is_empty() || !vw.is_finite() || !vh.is_finite() || vw <= 0.0 || vh <= 0.0 {
        return (0.0, 0.0, 1.0);
    }
    let pad = if pad.is_finite() { pad.max(0.0) } else { 0.0 };
    let (cw, ch) = layout.card_size();
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in positions {
        let x = p.x_f32();
        let y = p.y_f32();
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x + cw);
        max_y = max_y.max(y + ch);
    }
    let bbox_w = (max_x - min_x).max(1.0);
    let bbox_h = (max_y - min_y).max(1.0);
    let avail_w = (vw - 2.0 * pad).max(1.0);
    let avail_h = (vh - 2.0 * pad).max(1.0);
    let zoom = (avail_w / bbox_w)
        .min(avail_h / bbox_h)
        .min(1.0)
        .clamp(FREEFORM_ZOOM.0, FREEFORM_ZOOM.1);
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let pan_x = vw * 0.5 - cx * zoom;
    let pan_y = vh * 0.5 - cy * zoom;
    (pan_x, pan_y, zoom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Paragraph, Span, SpanKind};
    use crate::i18n::Lang;
    use crate::project::{ItemKind, Place, Template, WritingMode};

    #[test]
    fn layout_clamping_and_serde_round_trip() {
        let def = CardsLayout::default();
        assert_eq!(def.width, DEFAULT_CARD_WIDTH);
        assert_eq!(def.aspect, CardAspect::ThreeTwo);
        assert_eq!(def.spacing, CardSpacing::Normal);
        assert_eq!(def.card_size(), (268.0, 179.0));

        assert_eq!(CardAspect::ThreeTwo.height_for(220.0), 147.0);
        assert_eq!(CardAspect::FourThree.height_for(200.0), 150.0);
        assert_eq!(CardAspect::OneOne.height_for(200.0), 200.0);
        assert_eq!(CardAspect::FiveThree.height_for(200.0), 120.0);
        assert_eq!(CardAspect::ALL.map(CardAspect::label), ["3:2", "4:3", "1:1", "5:3"]);

        assert_eq!(CardSpacing::ALL.map(CardSpacing::px), [10.0, 16.0, 24.0]);
        assert_eq!(
            CardSpacing::ALL.map(CardSpacing::key),
            ["cards.spacing_compact", "cards.spacing_normal", "cards.spacing_wide"]
        );

        assert_eq!(CardsLayout { width: 50.0, ..def }.clamped().width, CARD_WIDTH.0);
        assert_eq!(CardsLayout { width: 900.0, ..def }.clamped().width, CARD_WIDTH.1);
        assert_eq!(CardsLayout { width: f32::NAN, ..def }.clamped().width, DEFAULT_CARD_WIDTH);
        assert_eq!(CardsLayout { width: f32::INFINITY, ..def }.clamped().width, DEFAULT_CARD_WIDTH);
        assert_eq!(CardsLayout { width: f32::NEG_INFINITY, ..def }.clamped().width, DEFAULT_CARD_WIDTH);

        let custom = CardsLayout { width: 280.0, aspect: CardAspect::FiveThree, spacing: CardSpacing::Wide, ..def };
        let json = serde_json::to_string(&custom).unwrap();
        assert!(json.contains("\"five_three\"") && json.contains("\"wide\""), "{json}");
        assert_eq!(serde_json::from_str::<CardsLayout>(&json).unwrap(), custom);
        let partial: CardsLayout = serde_json::from_str(r#"{"aspect": "one_one"}"#).unwrap();
        assert_eq!(partial, CardsLayout { aspect: CardAspect::OneOne, ..def });
    }

    #[test]
    fn grid_cards_share_the_room_left_over() {
        let def = CardsLayout::default();
        let set = def.card_size();
        // Three columns of the set width leave room, which the cards share;
        // their height stays as set.
        let wide = def.filling(980.0, 24.0);
        assert_eq!(wide.card_size(), (300.0, set.1));
        assert_eq!(wide.grid(980.0, false).cols, def.grid(980.0, false).cols);
        // A single column stops growing at half as wide again.
        assert_eq!(def.filling(500.0, 24.0).card_size(), (402.0, set.1));
        // Never past the widest setting.
        assert_eq!(CardsLayout { width: 340.0, ..def }.filling(500.0, 24.0).card_size().0, CARD_WIDTH.1);
        assert_eq!(def.filling(f32::NAN, 24.0).card_size(), set);
        // Growth is the grid's alone and never saved, as is what the cards look like.
        let json = serde_json::to_string(&CardsLayout { form: CardForm::Slip, ..wide }).unwrap();
        assert!(!json.contains("grown") && !json.contains("form"), "{json}");
    }

    #[test]
    fn a_card_wider_than_its_board_is_laid_out_as_wide_as_fits() {
        let def = CardsLayout::default();
        assert_eq!(def.filling(200.0, 24.0).card_size(), (152.0, 101.0));
        assert_eq!(def.filling(90.0, 24.0).card_size().0, CARD_WIDTH.0, "but never under the narrowest setting");
        // All of a card can be seen between two open panels in the smallest window.
        for form in [CardForm::Wide, CardForm::Slip] {
            for width in [CARD_WIDTH.0, DEFAULT_CARD_WIDTH, CARD_WIDTH.1] {
                let grid = CardsLayout { width, form, ..def }.grid(258.0, false);
                let (left, _, w, _) = grid.rect(0);
                assert!(grid.cols == 1 && left + w <= 258.0 - grid.pad.0, "{form:?} {width}: {grid:?}");
            }
        }
    }

    #[test]
    fn slips_are_as_narrow_as_the_width_setting_makes_them_and_as_tall_as_their_proportions() {
        let of = |form| CardsLayout { form, ..CardsLayout::default() };
        assert_eq!(of(CardForm::Slip).card_size(), (172.0, 348.0));
        assert_eq!(of(CardForm::LaneSlip).card_size(), (172.0, 256.0));
        assert_eq!(of(CardForm::FreeSlip).card_size(), (150.0, 250.0));
        let slip = of(CardForm::Slip);
        let tall = |aspect| CardsLayout { aspect, ..slip }.card_size().1;
        assert_eq!(CardAspect::ALL.map(tall), [348.0, 392.0, 522.0, 313.0]);
        assert_eq!(CardsLayout { width: 150.0, ..slip }.card_size(), (96.0, 348.0));
        // Their columns of text need no more room than this, so what is left stays at the far side.
        let grid = slip.grid(980.0, true);
        assert_eq!((grid.cols, grid.card, grid.gap, grid.pad), (5, (172.0, 348.0), (14.0, 18.0), (30.0, 26.0)));

        assert_eq!(CardForm::of(CardArrangement::Lanes, true), CardForm::LaneSlip);
        assert_eq!([CardForm::Wide, CardForm::Slip].map(CardForm::aspect_key), ["cards.aspect", "cards.height"]);
        assert!(CardArrangement::ALL.iter().all(|&a| !CardForm::of(a, false).is_slip()));
    }

    #[test]
    fn step_navigation_ltr_and_rtl() {
        assert_eq!(step_index(&[], 0, 0, 3, GridMove::Right, false), 0);
        assert_eq!(step_index(&[], 5, 0, 3, GridMove::Left, true), 0);

        assert_eq!(step_index(&[], 0, 5, 3, GridMove::Left, false), 0);
        assert_eq!(step_index(&[], 0, 5, 3, GridMove::Right, false), 1);
        assert_eq!(step_index(&[], 2, 5, 3, GridMove::Right, false), 3);
        assert_eq!(step_index(&[], 4, 5, 3, GridMove::Right, false), 4);
        assert_eq!(step_index(&[], 3, 5, 3, GridMove::Left, false), 2);

        assert_eq!(step_index(&[], 0, 5, 3, GridMove::Left, true), 1);
        assert_eq!(step_index(&[], 0, 5, 3, GridMove::Right, true), 0);
        assert_eq!(step_index(&[], 2, 5, 3, GridMove::Left, true), 3);
        assert_eq!(step_index(&[], 3, 5, 3, GridMove::Right, true), 2);
        assert_eq!(step_index(&[], 4, 5, 3, GridMove::Left, true), 4);

        assert_eq!(step_index(&[], 1, 5, 3, GridMove::Up, false), 1);
        assert_eq!(step_index(&[], 3, 5, 3, GridMove::Up, false), 0);
        assert_eq!(step_index(&[], 4, 5, 3, GridMove::Up, true), 1);
        assert_eq!(step_index(&[], 0, 5, 3, GridMove::Down, false), 3);
        assert_eq!(step_index(&[], 1, 5, 3, GridMove::Down, true), 4);
        assert_eq!(step_index(&[], 2, 5, 3, GridMove::Down, false), 4, "partial last row clamps to last card");
        assert_eq!(step_index(&[], 3, 5, 3, GridMove::Down, false), 3, "already on last row");
        assert_eq!(step_index(&[], 4, 5, 3, GridMove::Down, false), 4);
    }

    #[test]
    fn drop_zones_ltr_and_rtl() {
        assert_eq!(drop_zone(0.1, true, false), DropAt::Before);
        assert_eq!(drop_zone(0.5, true, false), DropAt::Into);
        assert_eq!(drop_zone(0.9, true, false), DropAt::After);

        assert_eq!(drop_zone(0.4, false, false), DropAt::Before);
        assert_eq!(drop_zone(0.6, false, false), DropAt::After);

        assert_eq!(drop_zone(0.1, true, true), DropAt::After);
        assert_eq!(drop_zone(0.5, true, true), DropAt::Into);
        assert_eq!(drop_zone(0.9, true, true), DropAt::Before);

        assert_eq!(drop_zone(0.4, false, true), DropAt::After);
        assert_eq!(drop_zone(0.6, false, true), DropAt::Before);
    }

    #[test]
    fn text_standin_extracts_and_truncates() {
        assert_eq!(text_standin(&Document::new(), 80), "");
        assert_eq!(text_standin(&Document::from_plain("\n  \n　\n"), 80), "");
        assert_eq!(text_standin(&Document::from_plain("abc"), 0), "");

        let doc = Document::from_plain("\n　最初の段落。\n\n二つ目の段落。");
        assert_eq!(text_standin(&doc, 80), "最初の段落。\n二つ目の段落。");
        let exact = Document::from_plain("あいうえお\n");
        assert_eq!(text_standin(&exact, 5), "あいうえお");
        let over = Document::from_plain("あいうえおか");
        let s = text_standin(&over, 5);
        assert_eq!(s, "あいうえ…");
        assert!(s.chars().count() <= 5);
        let on_nl = Document::from_plain("abcd\nef");
        assert_eq!(text_standin(&on_nl, 5), "abcd…");
        let spanned = Document::from_paragraphs(vec![Paragraph::with_spans(
            "漢字の本文",
            vec![Span::new(0, 6, SpanKind::Ruby("かんじ".into()))],
        )]);
        assert_eq!(text_standin(&spanned, 20), "漢字の本文");
    }

    #[test]
    fn card_items_single_multi_and_trash() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = Project::create(tmp.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let trash = p.manifest().trash.clone();
        let ch = p.create_item(ItemKind::Folder, "Ch 1", Place::LastIn(ms.clone())).unwrap();
        let s1 = p.create_item(ItemKind::Text, "S1", Place::LastIn(ch.clone())).unwrap();
        let s2 = p.create_item(ItemKind::Text, "S2", Place::LastIn(ch.clone())).unwrap();
        let s3 = p.create_item(ItemKind::Text, "S3", Place::LastIn(ms.clone())).unwrap();
        let dead = p.create_item(ItemKind::Text, "Dead", Place::LastIn(ms.clone())).unwrap();
        p.move_to_trash(&[dead.clone()]).unwrap();

        assert_eq!(card_items(&p, &[]), (Vec::new(), None));
        assert_eq!(card_items(&p, std::slice::from_ref(&ch)), (vec![s1.clone(), s2.clone()], Some(ch.clone())));
        assert_eq!(card_items(&p, std::slice::from_ref(&s1)), (Vec::new(), Some(s1.clone())));
        assert_eq!(card_items(&p, std::slice::from_ref(&trash)), (Vec::new(), None));
        assert_eq!(card_items(&p, std::slice::from_ref(&dead)), (Vec::new(), None));
        assert_eq!(card_items(&p, &[ItemId::generate()]), (Vec::new(), None));
        assert_eq!(
            card_items(&p, &[s3.clone(), dead.clone(), s2.clone(), s1.clone()]),
            (vec![s1, s2, s3], None)
        );
    }

    #[test]
    fn a_selection_across_folders_falls_into_runs() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = Project::create(tmp.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let ch1 = p.create_item(ItemKind::Folder, "Ch 1", Place::LastIn(ms.clone())).unwrap();
        let ch2 = p.create_item(ItemKind::Folder, "Ch 2", Place::LastIn(ms.clone())).unwrap();
        let s1 = p.create_item(ItemKind::Text, "S1", Place::LastIn(ch1.clone())).unwrap();
        let s2 = p.create_item(ItemKind::Text, "S2", Place::LastIn(ch1.clone())).unwrap();
        let s3 = p.create_item(ItemKind::Text, "S3", Place::LastIn(ch2.clone())).unwrap();

        let subject = [s3.clone(), s1.clone(), s2.clone()];
        let (cards, _) = card_items(&p, &subject);
        assert_eq!(parent_runs(&p, &subject, &cards), [(Some(ch1.clone()), 2), (Some(ch2), 1)]);
        let (one_parent, _) = card_items(&p, &[s1.clone(), s2.clone()]);
        assert!(parent_runs(&p, &[s1, s2], &one_parent).is_empty());
        let (children, _) = card_items(&p, std::slice::from_ref(&ch1));
        assert!(parent_runs(&p, &[ch1], &children).is_empty());
    }

    #[test]
    fn arrows_cross_from_one_run_to_the_next() {
        let runs = [3, 2];
        assert_eq!(step_index(&runs, 2, 5, 3, GridMove::Down, false), 4, "into the next run, column kept where it can be");
        assert_eq!(step_index(&runs, 0, 5, 3, GridMove::Down, false), 3);
        assert_eq!(step_index(&runs, 4, 5, 3, GridMove::Up, false), 1);
        assert_eq!(step_index(&runs, 3, 5, 3, GridMove::Down, false), 3, "last row of the last run");
        assert_eq!(step_index(&runs, 1, 5, 3, GridMove::Up, false), 1, "first row of the first run");
        assert_eq!(step_index(&runs, 2, 5, 3, GridMove::Right, false), 3, "left and right run on through the runs");
        assert_eq!(step_index(&[1, 4], 4, 5, 3, GridMove::Up, false), 1);
        assert_eq!(step_index(&[1, 4], 1, 5, 3, GridMove::Up, false), 0);
    }

    #[test]
    fn arrangement_and_board_keys() {
        assert_eq!(
            CardArrangement::ALL.map(CardArrangement::key),
            ["cards.arrangement_grid", "cards.arrangement_lanes", "cards.arrangement_freeform"]
        );

        let a = ItemId::generate();
        let b = ItemId::generate();
        assert_eq!(BoardKey::for_subject(&Subject::Items(vec![a.clone()])).storage_key(), Some(a.as_str().to_string()));
        assert_eq!(BoardKey::for_subject(&Subject::Items(vec![a, b])), BoardKey::Ephemeral);
        assert_eq!(BoardKey::for_subject(&Subject::Items(vec![])), BoardKey::Ephemeral);
        assert_eq!(BoardKey::Ephemeral.storage_key(), None);
        assert_eq!(
            BoardKey::for_subject(&Subject::Collection(CollectionRef::User("col-01".into()))).storage_key(),
            Some("collection:user:col-01".to_string())
        );
        assert_eq!(
            BoardKey::for_subject(&Subject::Collection(CollectionRef::RecentlyEdited)).storage_key(),
            Some("collection:builtin:recently_edited".to_string())
        );
        assert_eq!(
            BoardKey::for_subject(&Subject::Collection(CollectionRef::SearchResults)).storage_key(),
            Some("collection:builtin:search_results".to_string())
        );
    }

    #[test]
    fn build_lanes_and_meta_changes_cover_all_fields() {
        use crate::project::{CustomFieldType, ValueKind};

        let tmp = tempfile::TempDir::new().unwrap();
        let dir = Project::create(tmp.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let s1 = p.create_item(ItemKind::Text, "S1", Place::LastIn(ms.clone())).unwrap();
        let s2 = p.create_item(ItemKind::Text, "S2", Place::LastIn(ms.clone())).unwrap();
        let s3 = p.create_item(ItemKind::Text, "S3", Place::LastIn(ms.clone())).unwrap();
        let cards = vec![s1.clone(), s2.clone(), s3.clone()];

        let lbl0 = p.manifest().labels[0].id.clone();
        let lbl1 = p.manifest().labels[1].id.clone();
        let st0 = p.manifest().statuses[0].id.clone();
        let st2 = p.manifest().statuses[2].id.clone();
        let kw1 = p.add_value(ValueKind::Keyword, "Akira", "#5B8DEF");
        let kw2 = p.add_value(ValueKind::Keyword, "Mio", "#4FA36B");
        let kw_extra = p.add_value(ValueKind::Keyword, "Flashback", "");
        let cf_choice = p.add_custom_field("POV", CustomFieldType::Choice).unwrap();
        let opt1 = p.add_choice_option(&cf_choice, "First", Some("#5B8DEF")).unwrap();
        let opt2 = p.add_choice_option(&cf_choice, "Third", None).unwrap();
        let cf_text = p.add_custom_field("Notes", CustomFieldType::Text).unwrap();

        p.set_meta(std::slice::from_ref(&s1), MetaChange::Label(Some(lbl0.clone()))).unwrap();
        p.set_meta(std::slice::from_ref(&s2), MetaChange::Label(Some(lbl1.clone()))).unwrap();
        p.set_meta(std::slice::from_ref(&s1), MetaChange::Status(Some(st0.clone()))).unwrap();
        p.set_meta(std::slice::from_ref(&s3), MetaChange::Status(Some(st2.clone()))).unwrap();
        p.set_meta(
            std::slice::from_ref(&s1),
            MetaChange::Keywords(vec![kw2.clone(), kw1.clone(), kw_extra.clone()]),
        )
        .unwrap();
        p.set_meta(std::slice::from_ref(&s2), MetaChange::Keywords(vec![kw2.clone()])).unwrap();
        p.set_meta(std::slice::from_ref(&s3), MetaChange::Keywords(vec![kw_extra.clone()])).unwrap();
        p.set_meta(
            std::slice::from_ref(&s1),
            MetaChange::Custom { field: cf_choice.clone(), value: Some(CustomValue::Choice(opt1.clone())) },
        )
        .unwrap();
        p.set_meta(
            std::slice::from_ref(&s2),
            MetaChange::Custom { field: cf_choice.clone(), value: Some(CustomValue::Choice(opt2.clone())) },
        )
        .unwrap();

        let label_cfg = LanesConfig { field: LaneField::Label, keywords: Vec::new() };
        let la = build_lanes(&p, &cards, &label_cfg, "Unassigned");
        assert_eq!(la.lanes.len(), p.manifest().labels.len() + 1);
        assert_eq!(la.lanes.last().unwrap().id, LaneId::Unassigned);
        assert!(la.lanes[0].color.is_some());
        assert_eq!(la.card_lanes, vec![0, 1, p.manifest().labels.len()]);

        let status_cfg = LanesConfig { field: LaneField::Status, keywords: Vec::new() };
        let sa = build_lanes(&p, &cards, &status_cfg, "Unassigned");
        assert_eq!(sa.lanes.len(), p.manifest().statuses.len() + 1);
        assert!(sa.lanes.iter().all(|l| l.color.is_none()));
        assert_eq!(sa.card_lanes, vec![0, p.manifest().statuses.len(), 2]);

        let kw_cfg = LanesConfig {
            field: LaneField::Keywords,
            keywords: vec![kw1.clone(), kw1.clone(), "missing-kw".into(), kw2.clone()],
        };
        let ka = build_lanes(&p, &cards, &kw_cfg, "Unassigned");
        assert_eq!(ka.lanes.len(), 3);
        assert_eq!(ka.lanes[0].id, LaneId::Value(kw1.clone()));
        assert_eq!(ka.lanes[1].id, LaneId::Value(kw2.clone()));
        assert_eq!(ka.lanes[2].id, LaneId::Unassigned);
        assert_eq!(ka.card_lanes, vec![0, 1, 2]);

        let choice_cfg = LanesConfig { field: LaneField::Custom { id: cf_choice.clone() }, keywords: Vec::new() };
        let ca = build_lanes(&p, &cards, &choice_cfg, "Unassigned");
        assert_eq!(ca.lanes.len(), 3);
        assert_eq!(ca.lanes[0].color.as_deref(), Some("#5B8DEF"));
        assert_eq!(ca.lanes[1].color, None);
        assert_eq!(ca.card_lanes, vec![0, 1, 2]);

        let text_cfg = LanesConfig { field: LaneField::Custom { id: cf_text }, keywords: Vec::new() };
        assert_eq!(text_cfg.sanitized(p.manifest()).field, LaneField::Label);
        let gone_cfg = LanesConfig { field: LaneField::Custom { id: "cf-gone".into() }, keywords: Vec::new() };
        assert_eq!(build_lanes(&p, &cards, &gone_cfg, "Unassigned"), la);

        assert_eq!(
            lane_meta_changes(p.manifest(), &label_cfg, &LaneId::Value(lbl1.clone())),
            vec![MetaChange::Label(Some(lbl1))]
        );
        assert_eq!(
            lane_meta_changes(p.manifest(), &label_cfg, &LaneId::Unassigned),
            vec![MetaChange::Label(None)]
        );
        assert_eq!(
            lane_meta_changes(p.manifest(), &status_cfg, &LaneId::Value(st2.clone())),
            vec![MetaChange::Status(Some(st2))]
        );
        assert_eq!(
            lane_meta_changes(p.manifest(), &choice_cfg, &LaneId::Value(opt2.clone())),
            vec![MetaChange::Custom { field: cf_choice.clone(), value: Some(CustomValue::Choice(opt2)) }]
        );
        assert_eq!(
            lane_meta_changes(p.manifest(), &choice_cfg, &LaneId::Unassigned),
            vec![MetaChange::Custom { field: cf_choice, value: None }]
        );

        let to_kw2 = lane_meta_changes(p.manifest(), &kw_cfg, &LaneId::Value(kw2.clone()));
        assert_eq!(to_kw2, vec![MetaChange::RemoveKeyword(kw1.clone()), MetaChange::AddKeyword(kw2.clone())]);
        p.move_and_set_meta(std::slice::from_ref(&s1), None, &to_kw2).unwrap();
        assert_eq!(p.item(&s1).unwrap().keywords, vec![kw2.clone(), kw_extra.clone()]);
        assert_eq!(
            lane_meta_changes(p.manifest(), &kw_cfg, &LaneId::Value(kw1.clone())),
            vec![MetaChange::AddKeyword(kw1.clone())],
            "keywords ranked below the target lane stay"
        );

        let to_unassigned = lane_meta_changes(p.manifest(), &kw_cfg, &LaneId::Unassigned);
        assert_eq!(
            to_unassigned,
            vec![MetaChange::RemoveKeyword(kw1), MetaChange::RemoveKeyword(kw2)]
        );
        p.move_and_set_meta(std::slice::from_ref(&s1), None, &to_unassigned).unwrap();
        assert_eq!(p.item(&s1).unwrap().keywords, vec![kw_extra]);
    }

    #[test]
    fn freeform_groups_use_only_arrows_between_visible_cards_on_this_board() {
        use crate::project::CardLinkChange;

        let tmp = tempfile::tempdir().unwrap();
        let dir = Project::create(tmp.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let cards = ["A", "B", "C"].map(|s| p.create_item(ItemKind::Text, s, Place::LastIn(ms.clone())).unwrap());
        let [a, b, c] = &cards;
        for (board, from, to) in [("plot", b, a), ("plot", b, c), ("cast", a, c)] {
            p.change_card_link(board, from, to, CardLinkChange::Set(String::new())).unwrap();
        }
        let endpoints = vec![a.clone(), c.clone()];
        assert_eq!(freeform_connected_group(&p, "plot", &cards, a, c).unwrap(), cards);
        assert_eq!(freeform_connected_group(&p, "plot", &endpoints, a, c), None);
        assert_eq!(freeform_connected_group(&p, "cast", &cards, a, c).unwrap(), endpoints);
        assert_eq!(freeform_connected_group(&p, "cast", &cards, a, b), None);
    }

    #[test]
    fn freeform_positions_next_spot_tidy_reading_order_hit_test_and_fit() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = Project::create(tmp.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let c0 = p.create_item(ItemKind::Text, "C0", Place::LastIn(ms.clone())).unwrap();
        let c1 = p.create_item(ItemKind::Text, "C1", Place::LastIn(ms.clone())).unwrap();
        let c2 = p.create_item(ItemKind::Text, "C2", Place::LastIn(ms.clone())).unwrap();
        let cards = vec![c0.clone(), c1.clone(), c2.clone()];
        let layout = CardsLayout {
            width: 200.0,
            aspect: CardAspect::FourThree,
            spacing: CardSpacing::Compact,
            ..CardsLayout::default()
        };
        let board = FreeformBoard { layout, pad: 20.0, viewport_w: 500.0, rtl: false };
        let board_key = BoardKey::Container(ms.clone());
        let empty_eph = HashMap::new();

        let initial = freeform_resolve_positions(&p, &cards, &board_key, &empty_eph, board);
        assert_eq!(
            initial,
            vec![
                CardPos::new(20.0, 20.0).unwrap(),
                CardPos::new(230.0, 20.0).unwrap(),
                CardPos::new(20.0, 180.0).unwrap(),
            ]
        );

        let anchor = CardPos::new(100.0, 100.0).unwrap();
        p.set_card_positions(ms.as_str(), &[(c0.clone(), anchor)]).unwrap();
        let partial = freeform_resolve_positions(&p, &cards, &board_key, &empty_eph, board);
        assert_eq!(partial[0], anchor);
        assert_eq!(partial[1], CardPos::new(310.0, 100.0).unwrap());
        assert_eq!(partial[2], CardPos::new(520.0, 100.0).unwrap());

        let mut eph = HashMap::new();
        eph.insert(c1.clone(), CardPos::new(400.0, 300.0).unwrap());
        let eph_pos = freeform_resolve_positions(&p, &cards, &BoardKey::Ephemeral, &eph, board);
        assert_eq!(eph_pos[1], CardPos::new(400.0, 300.0).unwrap());
        assert_eq!(eph_pos[0], CardPos::new(20.0, 20.0).unwrap());

        assert_eq!(
            freeform_next_free_spot(&[anchor], Some(anchor), layout, 20.0, true),
            CardPos::new(100.0 - 210.0, 100.0).unwrap()
        );
        // What lies over the board is gone round too, however much it covers.
        let clear = |cards: &[CardPos], over: Rect, anchor| {
            freeform_clear_spot(cards, &[over], anchor, layout, 20.0, false)
        };
        let beside = clear(&[anchor], (305.0, 90.0, 900.0, 170.0), Some(anchor));
        assert_eq!(beside, CardPos::new(100.0 - 210.0, 100.0).unwrap(), "the place to the right is covered");
        let past = clear(&[anchor], (-5000.0, -5000.0, 10000.0, 10000.0), Some(anchor));
        assert!(past.x() >= 5000.0 || past.x() <= -5200.0 || past.y() >= 5000.0 || past.y() <= -5150.0, "{past:?}");
        let first = clear(&[], (0.0, 0.0, 50.0, 50.0), None);
        assert_eq!(first, CardPos::new(230.0, 20.0).unwrap(), "nor does a board's first card go under it");
        let blocked = [anchor, CardPos::new(310.0, 100.0).unwrap()];
        let spot = freeform_next_free_spot(&blocked, Some(anchor), layout, 20.0, false);
        for b in &blocked {
            assert!(
                !(spot.x() < b.x() + 200.0 && spot.x() + 200.0 > b.x() && spot.y() < b.y() + 150.0 && spot.y() + 150.0 > b.y()),
                "spot {spot:?} overlaps {b:?}"
            );
        }

        let messy = vec![
            CardPos::new(50.0, 40.0).unwrap(),
            CardPos::new(55.0, 45.0).unwrap(),
            CardPos::new(685.0, 42.0).unwrap(),
            CardPos::new(52.0, 205.0).unwrap(),
        ];
        let tidied = freeform_tidy(&messy, layout, 20.0, false);
        assert_eq!(tidied[0], CardPos::new(50.0, 40.0).unwrap());
        assert_eq!(tidied[1], CardPos::new(260.0, 40.0).unwrap(), "collision resolved to col 1");
        assert_eq!(tidied[2], CardPos::new(680.0, 40.0).unwrap(), "gap at col 2 preserved");
        assert_eq!(tidied[3], CardPos::new(50.0, 200.0).unwrap());
        assert_eq!(freeform_tidy(&tidied, layout, 20.0, false), tidied, "tidy must be idempotent");
        let side_by_side = [
            CardPos::new(139.0, 20.0).unwrap(),
            CardPos::new(373.0, 30.0).unwrap(),
            CardPos::new(20.0, 350.0).unwrap(),
        ];
        // Cards 220 wide, 236 apart with the gap, which the positions below assume.
        let narrow = CardsLayout { width: 220.0, ..CardsLayout::default() };
        let snapped = freeform_tidy(&side_by_side, narrow, 20.0, false);
        assert_eq!(
            (snapped[0], snapped[1]),
            (CardPos::new(256.0, 20.0).unwrap(), CardPos::new(492.0, 20.0).unwrap()),
            "a collision keeps the right-hand card on the right"
        );
        let crowded = [
            CardPos::new(139.0, 20.0).unwrap(),
            CardPos::new(373.0, 20.0).unwrap(),
            CardPos::new(492.0, 19.0).unwrap(),
            CardPos::new(20.0, 350.0).unwrap(),
        ];
        let snapped = freeform_tidy(&crowded, narrow, 20.0, false);
        assert_eq!(
            snapped[..3],
            [
                CardPos::new(256.0, 19.0).unwrap(),
                CardPos::new(492.0, 19.0).unwrap(),
                CardPos::new(728.0, 19.0).unwrap(),
            ],
            "a crowded row keeps its left-right order"
        );
        for i in 0..tidied.len() {
            for j in (i + 1)..tidied.len() {
                let (a, b) = (tidied[i], tidied[j]);
                assert!(
                    !(a.x() < b.x() + 200.0 && a.x() + 200.0 > b.x() && a.y() < b.y() + 150.0 && a.y() + 150.0 > b.y())
                );
            }
        }

        let c3 = p.create_item(ItemKind::Text, "C3", Place::LastIn(ms)).unwrap();
        let four_cards = vec![c0.clone(), c1.clone(), c2.clone(), c3.clone()];
        let jittered = vec![
            CardPos::new(300.0, 30.0).unwrap(),
            CardPos::new(50.0, 10.0).unwrap(),
            CardPos::new(280.0, 210.0).unwrap(),
            CardPos::new(40.0, 195.0).unwrap(),
        ];
        assert_eq!(
            freeform_reading_order(&four_cards, &jittered, 150.0, false),
            vec![c1.clone(), c0.clone(), c3.clone(), c2.clone()]
        );
        let split_row = [
            CardPos::new(20.0, 20.0).unwrap(),
            CardPos::new(500.0, 115.0).unwrap(),
            CardPos::new(260.0, 117.0).unwrap(),
        ];
        let (_, default_h) = CardsLayout::default().card_size();
        let tidied_row = freeform_tidy(&split_row, CardsLayout::default(), 20.0, false);
        assert_eq!(
            freeform_reading_order(&four_cards[..3], &tidied_row, default_h, false),
            freeform_reading_order(&four_cards[..3], &split_row, default_h, false),
            "Tidy keeps the order Apply order reads"
        );
        let stacked = [CardPos::new(20.0, 20.0).unwrap(), CardPos::new(20.0, 30.0).unwrap()];
        let tidied_rtl = freeform_tidy(&stacked, CardsLayout::default(), 20.0, true);
        assert_eq!(
            freeform_reading_order(&four_cards[..2], &tidied_rtl, default_h, true),
            freeform_reading_order(&four_cards[..2], &stacked, default_h, true),
            "Tidy keeps the right-to-left reading order"
        );
        assert_eq!(
            freeform_reading_order(&four_cards, &jittered, 150.0, true),
            vec![c0, c1, c2, c3]
        );

        let overlapping = [CardPos::new(10.0, 10.0).unwrap(), CardPos::new(60.0, 40.0).unwrap()];
        assert_eq!(freeform_card_at_point(&overlapping, layout, (20.0, 20.0)), Some(0));
        assert_eq!(freeform_card_at_point(&overlapping, layout, (80.0, 80.0)), Some(1));
        assert_eq!(freeform_card_at_point(&overlapping, layout, (500.0, 500.0)), None);

        assert_eq!(freeform_cards_in_rect(&overlapping, layout, (250.0, 200.0), (150.0, 100.0)), vec![0, 1]);
        assert_eq!(freeform_cards_in_rect(&overlapping, layout, (220.0, 100.0), (255.0, 150.0)), vec![1]);
        assert_eq!(freeform_cards_in_rect(&overlapping, layout, (400.0, 400.0), (450.0, 450.0)), Vec::<usize>::new());

        let grid_pos = [
            CardPos::new(0.0, 0.0).unwrap(),
            CardPos::new(240.0, 10.0).unwrap(),
            CardPos::new(5.0, 180.0).unwrap(),
            CardPos::new(240.0, 180.0).unwrap(),
        ];
        assert_eq!(freeform_step_index(0, &grid_pos, GridMove::Right), 1);
        assert_eq!(freeform_step_index(0, &grid_pos, GridMove::Down), 2);
        assert_eq!(freeform_step_index(0, &grid_pos, GridMove::Left), 0);
        assert_eq!(freeform_step_index(0, &grid_pos, GridMove::Up), 0);
        assert_eq!(freeform_step_index(3, &grid_pos, GridMove::Left), 2);
        assert_eq!(freeform_step_index(3, &grid_pos, GridMove::Up), 1);

        assert_eq!(freeform_fit_viewport(&[], layout, (800.0, 600.0), 20.0), (0.0, 0.0, 1.0));
        let (px1, py1, z1) = freeform_fit_viewport(&[CardPos::new(20.0, 20.0).unwrap()], layout, (800.0, 600.0), 20.0);
        assert_eq!(z1, 1.0);
        assert_eq!((px1, py1), (280.0, 205.0));

        let wide = [CardPos::new(100.0, 50.0).unwrap(), CardPos::new(1420.0, 1020.0).unwrap()];
        let (px2, py2, z2) = freeform_fit_viewport(&wide, layout, (800.0, 600.0), 20.0);
        assert!((z2 - 0.5).abs() < 1e-5, "{z2}");
        assert!((100.0 * z2 + px2 - 20.0).abs() < 1e-4);
        assert!((50.0 * z2 + py2 - 20.0).abs() < 1e-4);

        let huge = [CardPos::new(0.0, 0.0).unwrap(), CardPos::new(10000.0, 10000.0).unwrap()];
        let (_, _, z3) = freeform_fit_viewport(&huge, layout, (800.0, 600.0), 20.0);
        assert_eq!(z3, FREEFORM_ZOOM.0);
    }
}
