//! Pure layout, geometry, navigation and selection helpers for the Cards view (§6.2).

use serde::{Deserialize, Serialize};

use crate::doc::Document;
use crate::project::{DropAt, ItemId, Project};

/// The range of card widths, in logical pixels (CD-1).
pub const CARD_WIDTH: (f32, f32) = (150.0, 360.0);
/// Default card width, in logical pixels (CD-1).
pub const DEFAULT_CARD_WIDTH: f32 = 220.0;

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

/// Per-project grid layout settings for the Cards view (CD-1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardsLayout {
    pub width: f32,
    pub aspect: CardAspect,
    pub spacing: CardSpacing,
}

impl Default for CardsLayout {
    fn default() -> Self {
        CardsLayout {
            width: DEFAULT_CARD_WIDTH,
            aspect: CardAspect::ThreeTwo,
            spacing: CardSpacing::Normal,
        }
    }
}

impl CardsLayout {
    pub fn clamped(self) -> Self {
        let width =
            if self.width.is_finite() { self.width } else { DEFAULT_CARD_WIDTH }.clamp(CARD_WIDTH.0, CARD_WIDTH.1);
        CardsLayout { width, ..self }
    }

    pub fn card_size(self) -> (f32, f32) {
        let w = self.clamped().width;
        (w, self.aspect.height_for(w))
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

/// Next selected card index for an arrow move in a grid of `len` cards and
/// `cols` columns, respecting `rtl` horizontal reading direction.
pub fn step_index(current: usize, len: usize, cols: usize, dir: GridMove, rtl: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current.min(len - 1);
    let cols = cols.max(1);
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

/// Index of the card containing point `p` in board coordinates, if any.
pub fn card_at_point(
    count: usize,
    cols: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
    p: (f32, f32),
) -> Option<usize> {
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    (0..count).find(|&i| {
        let (cx, cy, cw, ch) = card_rect(i, cols, card_w, card_h, gap, pad, rtl);
        p.0 >= cx && p.0 <= cx + cw && p.1 >= cy && p.1 <= cy + ch
    })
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
/// in ascending order. Reversed drags are handled.
pub fn cards_in_rect(
    count: usize,
    cols: usize,
    layout: CardsLayout,
    pad: f32,
    rtl: bool,
    a: (f32, f32),
    b: (f32, f32),
) -> Vec<usize> {
    let (rx0, rx1) = (a.0.min(b.0), a.0.max(b.0));
    let (ry0, ry1) = (a.1.min(b.1), a.1.max(b.1));
    let (card_w, card_h) = layout.card_size();
    let gap = layout.spacing.px();
    (0..count)
        .filter(|&i| {
            let (cx, cy, cw, ch) = card_rect(i, cols, card_w, card_h, gap, pad, rtl);
            cx < rx1 && cx + cw > rx0 && cy < ry1 && cy + ch > ry0
        })
        .collect()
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
    if max_chars == 0 {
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
/// reordering disabled (CD-9).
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
        assert_eq!(def.card_size(), (220.0, 147.0));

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

        let custom = CardsLayout { width: 280.0, aspect: CardAspect::FiveThree, spacing: CardSpacing::Wide };
        let json = serde_json::to_string(&custom).unwrap();
        assert!(json.contains("\"five_three\"") && json.contains("\"wide\""), "{json}");
        let back: CardsLayout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, custom);
        let partial: CardsLayout = serde_json::from_str(r#"{"aspect": "one_one"}"#).unwrap();
        assert_eq!(partial, CardsLayout { aspect: CardAspect::OneOne, ..def });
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
        assert_eq!(step_index(0, 0, 3, GridMove::Right, false), 0);
        assert_eq!(step_index(5, 0, 3, GridMove::Left, true), 0);

        assert_eq!(step_index(0, 5, 3, GridMove::Left, false), 0);
        assert_eq!(step_index(0, 5, 3, GridMove::Right, false), 1);
        assert_eq!(step_index(2, 5, 3, GridMove::Right, false), 3);
        assert_eq!(step_index(4, 5, 3, GridMove::Right, false), 4);
        assert_eq!(step_index(3, 5, 3, GridMove::Left, false), 2);

        assert_eq!(step_index(0, 5, 3, GridMove::Left, true), 1);
        assert_eq!(step_index(0, 5, 3, GridMove::Right, true), 0);
        assert_eq!(step_index(2, 5, 3, GridMove::Left, true), 3);
        assert_eq!(step_index(3, 5, 3, GridMove::Right, true), 2);
        assert_eq!(step_index(4, 5, 3, GridMove::Left, true), 4);

        assert_eq!(step_index(1, 5, 3, GridMove::Up, false), 1);
        assert_eq!(step_index(3, 5, 3, GridMove::Up, false), 0);
        assert_eq!(step_index(4, 5, 3, GridMove::Up, true), 1);
        assert_eq!(step_index(0, 5, 3, GridMove::Down, false), 3);
        assert_eq!(step_index(1, 5, 3, GridMove::Down, true), 4);
        assert_eq!(step_index(2, 5, 3, GridMove::Down, false), 4, "partial last row clamps to last card");
        assert_eq!(step_index(3, 5, 3, GridMove::Down, false), 3, "already on last row");
        assert_eq!(step_index(4, 5, 3, GridMove::Down, false), 4);
    }

    #[test]
    fn rubber_band_rect_intersection() {
        let layout = CardsLayout { width: 200.0, aspect: CardAspect::FourThree, spacing: CardSpacing::Compact };
        assert_eq!(cards_in_rect(5, 3, layout, 20.0, false, (10.0, 10.0), (250.0, 200.0)), vec![0, 1, 3, 4]);
        assert_eq!(cards_in_rect(5, 3, layout, 20.0, false, (250.0, 200.0), (10.0, 10.0)), vec![0, 1, 3, 4]);
        assert_eq!(cards_in_rect(5, 3, layout, 20.0, false, (221.0, 20.0), (229.0, 300.0)), Vec::<usize>::new());
        assert_eq!(cards_in_rect(5, 3, layout, 20.0, true, (10.0, 10.0), (210.0, 300.0)), vec![2]);
        assert_eq!(cards_in_rect(5, 3, layout, 20.0, true, (450.0, 10.0), (650.0, 300.0)), vec![0, 3]);

        assert_eq!(card_at_point(5, 3, layout, 20.0, false, (19.95, 20.0)), None);
        assert_eq!(card_at_point(5, 3, layout, 20.0, false, (20.0, 20.0)), Some(0));
        assert_eq!(card_at_point(5, 3, layout, 20.0, false, (225.0, 50.0)), None);
        assert_eq!(card_at_point(5, 3, layout, 20.0, false, (230.0, 180.0)), Some(4));
        assert_eq!(card_at_point(5, 3, layout, 20.0, true, (50.0, 50.0)), Some(2));
        assert_eq!(card_at_point(5, 3, layout, 20.0, true, (500.0, 50.0)), Some(0));
    }

    #[test]
    fn a_drag_in_the_gap_between_cards_lands_beside_them() {
        // Cards 200 wide with a 10 gap: card 0 spans 20..220, card 1 spans 230..430.
        let layout = CardsLayout { width: 200.0, aspect: CardAspect::FourThree, spacing: CardSpacing::Compact };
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
}
