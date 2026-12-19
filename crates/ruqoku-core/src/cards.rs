//! Pure layout, geometry, navigation and selection helpers for the Cards view.

mod arrow;
mod face;

pub use arrow::CardArrow;
pub use face::{CardFace, CardField};

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::collections::{CollectionRef, Subject};
use crate::doc::Document;
use crate::project::{
    CardPos, CustomFieldKind, CustomValue, DropAt, ItemId, Manifest, MetaChange, Project,
};

/// The range of card widths, in logical pixels.
pub const CARD_WIDTH: (f32, f32) = (150.0, 360.0);
/// Default card width, in logical pixels: three across a pane
/// beside both sidebars, and still two beside an inspector overlaid on a
/// narrow window.
pub const DEFAULT_CARD_WIDTH: f32 = 230.0;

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
}

impl Default for CardsLayout {
    fn default() -> Self {
        CardsLayout {
            width: DEFAULT_CARD_WIDTH,
            aspect: CardAspect::ThreeTwo,
            spacing: CardSpacing::Normal,
            grown: 0.0,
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
    /// more of each line, not an empty band above the footer.
    pub fn card_size(self) -> (f32, f32) {
        let w = self.clamped().width;
        (w + self.grown.max(0.0), self.aspect.height_for(w))
    }

    /// The grid as laid out on a board `viewport_width` wide: the set
    /// width decides how many columns fit, and the cards then share the room
    /// left over, so the board has no wide gutters while a synopsis is cut
    /// short. A card grows by a third at most, never past the widest
    /// setting, and keeps its height.
    pub fn filling(self, viewport_width: f32, pad: f32) -> Self {
        let base = self.clamped();
        let (w, gap) = (base.width, base.spacing.px());
        let cols = columns(viewport_width, w, gap, pad) as f32;
        let fill = (viewport_width - 2.0 * pad - (cols - 1.0) * gap) / cols;
        if !fill.is_finite() || fill <= w {
            return base;
        }
        CardsLayout { grown: fill.min(w * 4.0 / 3.0).min(CARD_WIDTH.1) - w, ..base }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridMove {
    Left,
    Right,
    Up,
    Down,
}

/// How many columns fit across `viewport_width` with `pad` on each side and
/// `gap` between cards. Always at least 1.
pub fn columns(viewport_width: f32, card_width: f32, gap: f32, pad: f32) -> usize {
    if !viewport_width.is_finite()
        || !card_width.is_finite()
        || !gap.is_finite()
        || !pad.is_finite()
        || card_width <= 0.0
    {
        return 1;
    }
    let avail = viewport_width - 2.0 * pad;
    let step = card_width + gap;
    if avail < card_width || step <= 0.0 {
        return 1;
    }
    ((avail + gap) / step).floor().max(1.0) as usize
}

/// Position and size `(x, y, w, h)` of card `index` in a grid of `cols` columns.
/// When `rtl` is true, each row flows right to left.
pub fn card_rect(
    index: usize,
    cols: usize,
    card_w: f32,
    card_h: f32,
    gap: f32,
    pad: f32,
    rtl: bool,
) -> (f32, f32, f32, f32) {
    let cols = cols.max(1);
    let row = index / cols;
    let col = index % cols;
    let visual_col = if rtl { cols - 1 - col } else { col };
    let x = pad + visual_col as f32 * (card_w + gap);
    let y = pad + row as f32 * (card_h + gap);
    (x, y, card_w, card_h)
}

/// The height of a run's heading in a grid whose cards fall into runs,
/// and the room that parts one run from the next.
pub const RUN_HEADING: f32 = 36.0;
pub const RUN_SPACE: f32 = 16.0;

/// The top of each run's heading in a grid whose cards fall into `runs`,
/// each a number of cards in order. A grid of fewer than two runs has no
/// headings, and lays its cards out as one run from `pad`.
pub fn run_tops(runs: &[usize], cols: usize, card_h: f32, gap: f32, pad: f32) -> Vec<f32> {
    let cols = cols.max(1);
    let mut y = pad;
    runs.iter()
        .map(|&n| {
            let top = y;
            let rows = n.div_ceil(cols);
            y += RUN_HEADING + rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap + gap + RUN_SPACE;
            top
        })
        .collect()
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

/// Position and size `(x, y, w, h)` of card `index` in a grid of `cols`
/// columns whose cards fall into `runs` (see [`run_tops`]).
#[allow(clippy::too_many_arguments)]
pub fn grid_rect(
    runs: &[usize],
    index: usize,
    cols: usize,
    card_w: f32,
    card_h: f32,
    gap: f32,
    pad: f32,
    rtl: bool,
) -> (f32, f32, f32, f32) {
    if runs.len() < 2 {
        return card_rect(index, cols, card_w, card_h, gap, pad, rtl);
    }
    let (run, i) = run_of(runs, index);
    let top = run_tops(runs, cols, card_h, gap, pad)[run] + RUN_HEADING;
    let (x, y, w, h) = card_rect(i, cols, card_w, card_h, gap, 0.0, rtl);
    (pad + x, top + y, w, h)
}

/// The height of a grid of `count` cards in `cols` columns whose cards
/// fall into `runs`, with `pad` above and below.
pub fn grid_height(runs: &[usize], count: usize, cols: usize, card_h: f32, gap: f32, pad: f32) -> f32 {
    let cols = cols.max(1);
    let block = |n: usize| {
        let rows = n.div_ceil(cols);
        rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap
    };
    if runs.len() < 2 {
        return pad * 2.0 + block(count);
    }
    let last = runs.len() - 1;
    run_tops(runs, cols, card_h, gap, pad)[last] + RUN_HEADING + block(runs[last]) + pad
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

/// Index of the card containing point `p` in board coordinates, if any, in
/// a grid whose cards fall into `runs`.
pub fn card_at_point(
    runs: &[usize],
    count: usize,
    cols: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
    p: (f32, f32),
) -> Option<usize> {
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    (0..count).find(|&i| contains_point(grid_rect(runs, i, cols, card_w, card_h, gap, pad, rtl), p))
}

/// Whether `p` lies in the rect `(x, y, w, h)`, its edges included.
pub fn contains_point((x, y, w, h): (f32, f32, f32, f32), p: (f32, f32)) -> bool {
    p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h
}

/// Whether the rect `(x, y, w, h)` overlaps the band spanned by `a` and `b`,
/// edges that only touch not counting.
fn overlaps_band((x, y, w, h): (f32, f32, f32, f32), a: (f32, f32), b: (f32, f32)) -> bool {
    x < a.0.max(b.0) && x + w > a.0.min(b.0) && y < a.1.max(b.1) && y + h > a.1.min(b.1)
}

/// The card a drag at `p` drops beside or into, with half the gap on either
/// side counting as part of the card, and how far across the card `p` is
/// (0..1, left to right).
pub fn drag_target(
    count: usize,
    cols: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
    p: (f32, f32),
) -> Option<(usize, f32)> {
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    (0..count).find_map(|i| {
        let (cx, cy, cw, ch) = card_rect(i, cols, card_w, card_h, gap, pad, rtl);
        let inside = p.0 >= cx - gap / 2.0 && p.0 <= cx + cw + gap / 2.0 && p.1 >= cy && p.1 <= cy + ch;
        inside.then(|| (i, ((p.0 - cx) / cw).clamp(0.0, 1.0)))
    })
}

/// Indices of cards intersecting the rubber-band rectangle spanned by `a` and `b`,
/// in ascending order, in a grid whose cards fall into `runs`. Reversed
/// drags are handled.
#[allow(clippy::too_many_arguments)]
pub fn cards_in_rect(
    runs: &[usize],
    count: usize,
    cols: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
    a: (f32, f32),
    b: (f32, f32),
) -> Vec<usize> {
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    (0..count).filter(|&i| overlaps_band(grid_rect(runs, i, cols, card_w, card_h, gap, pad, rtl), a, b)).collect()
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

/// Which metadata field defines the horizontal lanes in Lanes arrangement.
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

/// Identifies one horizontal lane in the Lanes arrangement.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LaneId {
    Value(String),
    Unassigned,
}

/// Visual definition of one horizontal lane.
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

/// Vertical padding above and below cards inside each lane, in logical pixels.
pub const LANE_PAD_Y: f32 = 12.0;

/// Total height of one horizontal lane for cards of height `card_h`: the
/// cards, their padding, and the hairline that ends the lane, so the cards
/// stand as far above that line as below the one over them.
pub fn lane_height(card_h: f32) -> f32 {
    card_h + 2.0 * LANE_PAD_Y + 1.0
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

/// Position and size `(x, y, w, h)` of a card at sequence index `seq_index` in `lane_index`.
pub fn lane_card_rect(
    seq_index: usize,
    count: usize,
    lane_index: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
) -> (f32, f32, f32, f32) {
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    let visual_col = if rtl {
        count.saturating_sub(1).saturating_sub(seq_index)
    } else {
        seq_index
    };
    let x = pad + visual_col as f32 * (card_w + gap);
    let y = lane_index as f32 * lane_height(card_h) + LANE_PAD_Y;
    (x, y, card_w, card_h)
}

/// Total logical size `(width, height)` of a Lanes board.
pub fn lane_board_size(
    count: usize,
    lane_count: usize,
    layout: CardsLayout,
    pad: f32,
) -> (f32, f32) {
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    let width = if count == 0 {
        2.0 * pad
    } else {
        2.0 * pad + count as f32 * card_w + (count - 1) as f32 * gap
    };
    let height = lane_count as f32 * lane_height(card_h);
    (width, height)
}

/// Index of the card containing point `p` on a Lanes board, if any.
pub fn lane_card_at_point(
    card_lanes: &[usize],
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
    p: (f32, f32),
) -> Option<usize> {
    let count = card_lanes.len();
    (0..count).find(|&i| contains_point(lane_card_rect(i, count, card_lanes[i], layout, pad, rtl), p))
}

/// Indices of cards intersecting the rubber-band rectangle spanned by `a` and `b` on a Lanes board.
pub fn lane_cards_in_rect(
    card_lanes: &[usize],
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
    a: (f32, f32),
    b: (f32, f32),
) -> Vec<usize> {
    let count = card_lanes.len();
    (0..count).filter(|&i| overlaps_band(lane_card_rect(i, count, card_lanes[i], layout, pad, rtl), a, b)).collect()
}

/// Lane index containing board coordinate `y`, if within `0..lane_count`.
pub fn lane_at_y(y: f32, lane_count: usize, card_h: f32) -> Option<usize> {
    let lh = lane_height(card_h);
    if lane_count == 0 || !y.is_finite() || y < 0.0 || !lh.is_finite() || lh <= 0.0 {
        return None;
    }
    let idx = (y / lh).floor() as usize;
    (idx < lane_count).then_some(idx)
}

/// Manuscript-order insertion slot (`0..=count`) for a horizontal drop at `x` on a Lanes board.
pub fn lane_drop_slot(
    x: f32,
    count: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
) -> usize {
    if count == 0 || !x.is_finite() {
        return 0;
    }
    let (card_w, _) = layout.card_size();
    let gap = layout.spacing.px();
    let step = card_w + gap;
    let first_mid = pad + card_w * 0.5;
    let vis_slot = if x < first_mid || step <= 0.0 {
        0
    } else {
        (((x - first_mid) / step).floor() as usize + 1).min(count)
    };
    if rtl { count - vis_slot } else { vis_slot }
}

/// Board x coordinate for drawing the drop indicator bar for manuscript insertion `slot`.
pub fn lane_drop_bar_x(
    slot: usize,
    count: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
) -> f32 {
    if count == 0 {
        return pad;
    }
    let slot = slot.min(count);
    let vis_slot = if rtl { count - slot } else { slot };
    let (card_w, _) = layout.card_size();
    let gap = layout.spacing.px();
    let step = card_w + gap;
    if vis_slot == 0 {
        (pad - gap * 0.5).max(0.0)
    } else {
        pad + vis_slot as f32 * step - gap * 0.5
    }
}

/// Next selected card index for an arrow move on a Lanes board.
/// Left/Right steps along the current lane respecting `rtl`; Up/Down hops to the
/// nearest occupied lane above or below, picking the card closest in sequence.
pub fn lane_step_index(current: usize, card_lanes: &[usize], dir: GridMove, rtl: bool) -> usize {
    if card_lanes.is_empty() {
        return 0;
    }
    let current = current.min(card_lanes.len() - 1);
    let cur_lane = card_lanes[current];
    match dir {
        GridMove::Left | GridMove::Right => {
            let forward = matches!((dir, rtl), (GridMove::Right, false) | (GridMove::Left, true));
            if forward {
                ((current + 1)..card_lanes.len())
                    .find(|&i| card_lanes[i] == cur_lane)
                    .unwrap_or(current)
            } else {
                (0..current)
                    .rev()
                    .find(|&i| card_lanes[i] == cur_lane)
                    .unwrap_or(current)
            }
        }
        GridMove::Up => {
            let Some(target) = card_lanes.iter().copied().filter(|&l| l < cur_lane).max() else {
                return current;
            };
            (0..card_lanes.len())
                .filter(|&i| card_lanes[i] == target)
                .min_by_key(|&i| (i.abs_diff(current), i))
                .unwrap_or(current)
        }
        GridMove::Down => {
            let Some(target) = card_lanes.iter().copied().filter(|&l| l > cur_lane).min() else {
                return current;
            };
            (0..card_lanes.len())
                .filter(|&i| card_lanes[i] == target)
                .min_by_key(|&i| (i.abs_diff(current), i))
                .unwrap_or(current)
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
    if anchor.is_none()
        && !freeform_overlaps(existing, ax, ay, cw, ch)
        && let Some(pos) = CardPos::new(ax, ay)
    {
        return pos;
    }
    let dir: i64 = if rtl { -1 } else { 1 };
    let max_ring = existing.len() as i64 + 2;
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
            if !freeform_overlaps(existing, x, y, cw, ch)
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
        let (card_w, card_h) = board.layout.card_size();
        let gap = board.layout.spacing.px();
        let cols = columns(board.viewport_w, card_w, gap, board.pad);
        return (0..cards.len())
            .map(|i| {
                let (x, y, _, _) = card_rect(i, cols, card_w, card_h, gap, board.pad, board.rtl);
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
        assert_eq!(def.card_size(), (230.0, 153.0));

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

        let custom = CardsLayout { width: 280.0, aspect: CardAspect::FiveThree, spacing: CardSpacing::Wide, grown: 0.0 };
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
        // 230 wide with 16 between: three fit in 932, which leaves each 300,
        // as tall as a card of the set width.
        let wide = def.filling(980.0, 24.0);
        assert_eq!(wide.card_size(), (300.0, set.1));
        assert_eq!(columns(980.0, def.width, 16.0, 24.0), 3, "the set width still decides the columns");
        assert_eq!((wide.width, wide.aspect, wide.spacing), (def.width, def.aspect, def.spacing));
        // One column in 352 would be 352 wide; a card grows by a third at most.
        assert!((def.filling(400.0, 24.0).card_size().0 - 230.0 * 4.0 / 3.0).abs() < 1e-3);
        // Never past the widest setting, nor narrower than set.
        assert_eq!(CardsLayout { width: 340.0, ..def }.filling(500.0, 24.0).card_size().0, CARD_WIDTH.1);
        assert_eq!(def.filling(200.0, 24.0).card_size(), set);
        assert_eq!(def.filling(f32::NAN, 24.0).card_size(), set);
        // Growth is the grid's alone and never saved.
        assert!(!serde_json::to_string(&wide).unwrap().contains("grown"));
    }

    #[test]
    fn columns_and_rect_ltr_and_rtl() {
        assert_eq!(columns(100.0, 220.0, 16.0, 20.0), 1);
        assert_eq!(columns(495.0, 220.0, 16.0, 20.0), 1);
        assert_eq!(columns(496.0, 220.0, 16.0, 20.0), 2);
        assert_eq!(columns(732.0, 220.0, 16.0, 20.0), 3);
        assert_eq!(columns(f32::NAN, 220.0, 16.0, 20.0), 1);
        assert_eq!(columns(800.0, 0.0, 16.0, 20.0), 1);

        assert_eq!(card_rect(0, 3, 200.0, 120.0, 10.0, 20.0, false), (20.0, 20.0, 200.0, 120.0));
        assert_eq!(card_rect(1, 3, 200.0, 120.0, 10.0, 20.0, false), (230.0, 20.0, 200.0, 120.0));
        assert_eq!(card_rect(2, 3, 200.0, 120.0, 10.0, 20.0, false), (440.0, 20.0, 200.0, 120.0));
        assert_eq!(card_rect(3, 3, 200.0, 120.0, 10.0, 20.0, false), (20.0, 150.0, 200.0, 120.0));

        assert_eq!(card_rect(0, 3, 200.0, 120.0, 10.0, 20.0, true), (440.0, 20.0, 200.0, 120.0));
        assert_eq!(card_rect(1, 3, 200.0, 120.0, 10.0, 20.0, true), (230.0, 20.0, 200.0, 120.0));
        assert_eq!(card_rect(2, 3, 200.0, 120.0, 10.0, 20.0, true), (20.0, 20.0, 200.0, 120.0));
        assert_eq!(card_rect(3, 3, 200.0, 120.0, 10.0, 20.0, true), (440.0, 150.0, 200.0, 120.0));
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
    fn rubber_band_rect_intersection() {
        let layout = CardsLayout { width: 200.0, aspect: CardAspect::FourThree, spacing: CardSpacing::Compact, grown: 0.0 };
        assert_eq!(cards_in_rect(&[], 5, 3, layout, 20.0, false, (10.0, 10.0), (250.0, 200.0)), vec![0, 1, 3, 4]);
        assert_eq!(cards_in_rect(&[], 5, 3, layout, 20.0, false, (250.0, 200.0), (10.0, 10.0)), vec![0, 1, 3, 4]);
        assert_eq!(cards_in_rect(&[], 5, 3, layout, 20.0, false, (221.0, 20.0), (229.0, 300.0)), Vec::<usize>::new());
        assert_eq!(cards_in_rect(&[], 5, 3, layout, 20.0, true, (10.0, 10.0), (210.0, 300.0)), vec![2]);
        assert_eq!(cards_in_rect(&[], 5, 3, layout, 20.0, true, (450.0, 10.0), (650.0, 300.0)), vec![0, 3]);

        assert_eq!(card_at_point(&[], 5, 3, layout, 20.0, false, (19.95, 20.0)), None);
        assert_eq!(card_at_point(&[], 5, 3, layout, 20.0, false, (20.0, 20.0)), Some(0));
        assert_eq!(card_at_point(&[], 5, 3, layout, 20.0, false, (225.0, 50.0)), None);
        assert_eq!(card_at_point(&[], 5, 3, layout, 20.0, false, (230.0, 180.0)), Some(4));
        assert_eq!(card_at_point(&[], 5, 3, layout, 20.0, true, (50.0, 50.0)), Some(2));
        assert_eq!(card_at_point(&[], 5, 3, layout, 20.0, true, (500.0, 50.0)), Some(0));
    }

    #[test]
    fn a_drag_in_the_gap_between_cards_lands_beside_them() {
        // Cards 200 wide with a 10 gap: card 0 spans 20..220, card 1 spans 230..430.
        let layout = CardsLayout { width: 200.0, aspect: CardAspect::FourThree, spacing: CardSpacing::Compact, grown: 0.0 };
        assert_eq!(drag_target(5, 3, layout, 20.0, false, (120.0, 50.0)), Some((0, 0.5)));
        assert_eq!(drag_target(5, 3, layout, 20.0, false, (224.0, 50.0)), Some((0, 1.0)), "left half of the gap");
        assert_eq!(drag_target(5, 3, layout, 20.0, false, (226.0, 50.0)), Some((1, 0.0)), "right half of the gap");
        assert_eq!(drag_target(5, 3, layout, 20.0, true, (224.0, 50.0)), Some((2, 1.0)));
        assert_eq!(drag_target(5, 3, layout, 20.0, false, (120.0, 175.0)), None, "the gap between rows");
        assert_eq!(drag_target(5, 3, layout, 20.0, false, (600.0, 200.0)), None, "empty space after the last card");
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
    fn runs_lay_out_under_headings_and_arrows_cross_them() {
        let (w, h, gap, pad) = (200.0, 120.0, 10.0, 20.0);
        let runs = [3, 2];
        // Run 0: one full row under its heading; run 1 starts below it.
        assert_eq!(run_tops(&runs, 3, h, gap, pad), [20.0, 20.0 + RUN_HEADING + h + gap + RUN_SPACE]);
        assert_eq!(grid_rect(&runs, 0, 3, w, h, gap, pad, false), (20.0, 20.0 + RUN_HEADING, w, h));
        let second = 20.0 + RUN_HEADING + h + gap + RUN_SPACE + RUN_HEADING;
        assert_eq!(grid_rect(&runs, 3, 3, w, h, gap, pad, false), (20.0, second, w, h));
        assert_eq!(grid_rect(&runs, 4, 3, w, h, gap, pad, true), (230.0, second, w, h));
        assert_eq!(grid_height(&runs, 5, 3, h, gap, pad), second + h + pad);
        // One run lays out as a plain grid.
        assert_eq!(grid_rect(&[5], 4, 3, w, h, gap, pad, false), card_rect(4, 3, w, h, gap, pad, false));
        assert_eq!(grid_height(&[], 5, 3, h, gap, pad), pad * 2.0 + h * 2.0 + gap);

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
    fn lanes_geometry_hit_test_drop_slot_and_navigation() {
        let layout = CardsLayout { width: 200.0, aspect: CardAspect::FourThree, spacing: CardSpacing::Compact, grown: 0.0 };
        assert_eq!(lane_height(150.0), 175.0);
        assert_eq!(lane_board_size(0, 3, layout, 20.0), (40.0, 525.0));
        assert_eq!(lane_board_size(3, 2, layout, 20.0), (660.0, 350.0));

        assert_eq!(lane_card_rect(0, 3, 1, layout, 20.0, false), (20.0, 187.0, 200.0, 150.0));
        assert_eq!(lane_card_rect(2, 3, 0, layout, 20.0, false), (440.0, 12.0, 200.0, 150.0));
        assert_eq!(lane_card_rect(0, 3, 1, layout, 20.0, true), (440.0, 187.0, 200.0, 150.0));
        assert_eq!(lane_card_rect(2, 3, 0, layout, 20.0, true), (20.0, 12.0, 200.0, 150.0));

        assert_eq!(lane_at_y(-1.0, 3, 150.0), None);
        assert_eq!(lane_at_y(0.0, 3, 150.0), Some(0));
        assert_eq!(lane_at_y(174.9, 3, 150.0), Some(0));
        assert_eq!(lane_at_y(175.0, 3, 150.0), Some(1));
        assert_eq!(lane_at_y(525.0, 3, 150.0), None);
        assert_eq!(lane_at_y(10.0, 0, 150.0), None);

        let card_lanes = [0, 1, 0, 2];
        assert_eq!(lane_card_at_point(&card_lanes, layout, 20.0, false, (50.0, 50.0)), Some(0));
        assert_eq!(lane_card_at_point(&card_lanes, layout, 20.0, false, (50.0, 200.0)), None);
        assert_eq!(lane_card_at_point(&card_lanes, layout, 20.0, false, (250.0, 200.0)), Some(1));
        assert_eq!(lane_card_at_point(&card_lanes, layout, 20.0, true, (50.0, 370.0)), Some(3));
        assert_eq!(lane_card_at_point(&card_lanes, layout, 20.0, true, (680.0, 50.0)), Some(0));

        assert_eq!(lane_cards_in_rect(&card_lanes, layout, 20.0, false, (10.0, 0.0), (500.0, 170.0)), vec![0, 2]);
        assert_eq!(lane_cards_in_rect(&card_lanes, layout, 20.0, false, (500.0, 250.0), (200.0, 10.0)), vec![0, 1, 2]);
        assert_eq!(lane_cards_in_rect(&card_lanes, layout, 20.0, true, (0.0, 350.0), (230.0, 520.0)), vec![3]);

        assert_eq!(lane_drop_slot(10.0, 3, layout, 20.0, false), 0);
        assert_eq!(lane_drop_slot(119.0, 3, layout, 20.0, false), 0);
        assert_eq!(lane_drop_slot(120.0, 3, layout, 20.0, false), 1);
        assert_eq!(lane_drop_slot(225.0, 3, layout, 20.0, false), 1);
        assert_eq!(lane_drop_slot(330.0, 3, layout, 20.0, false), 2);
        assert_eq!(lane_drop_slot(540.0, 3, layout, 20.0, false), 3);

        assert_eq!(lane_drop_slot(10.0, 3, layout, 20.0, true), 3);
        assert_eq!(lane_drop_slot(225.0, 3, layout, 20.0, true), 2);
        assert_eq!(lane_drop_slot(435.0, 3, layout, 20.0, true), 1);
        assert_eq!(lane_drop_slot(600.0, 3, layout, 20.0, true), 0);

        assert_eq!(lane_drop_bar_x(0, 3, layout, 20.0, false), 15.0);
        assert_eq!(lane_drop_bar_x(1, 3, layout, 20.0, false), 225.0);
        assert_eq!(lane_drop_bar_x(2, 3, layout, 20.0, false), 435.0);
        assert_eq!(lane_drop_bar_x(3, 3, layout, 20.0, false), 645.0);
        assert_eq!(lane_drop_bar_x(0, 3, layout, 20.0, true), 645.0);
        assert_eq!(lane_drop_bar_x(3, 3, layout, 20.0, true), 15.0);

        let sparse = [0, 3, 0, 3, 1];
        assert_eq!(lane_step_index(0, &sparse, GridMove::Right, false), 2);
        assert_eq!(lane_step_index(2, &sparse, GridMove::Left, false), 0);
        assert_eq!(lane_step_index(0, &sparse, GridMove::Left, false), 0);
        assert_eq!(lane_step_index(0, &sparse, GridMove::Left, true), 2);
        assert_eq!(lane_step_index(2, &sparse, GridMove::Right, true), 0);
        assert_eq!(lane_step_index(0, &sparse, GridMove::Down, false), 4, "skips to lane 1 (nearest below lane 0)");
        assert_eq!(lane_step_index(4, &sparse, GridMove::Down, false), 3, "skips empty lane 2 to lane 3, closest to 4");
        assert_eq!(lane_step_index(1, &sparse, GridMove::Up, false), 4, "lane 1 is nearest occupied lane above 3");
        assert_eq!(lane_step_index(0, &sparse, GridMove::Up, false), 0);
        assert_eq!(lane_step_index(0, &[], GridMove::Right, false), 0);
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
        let layout = CardsLayout { width: 200.0, aspect: CardAspect::FourThree, spacing: CardSpacing::Compact, grown: 0.0 };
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
            CardPos::new(500.0, 100.0).unwrap(),
            CardPos::new(260.0, 102.0).unwrap(),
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
