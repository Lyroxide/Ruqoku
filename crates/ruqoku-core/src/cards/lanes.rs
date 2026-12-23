//! Where lanes and their cards lie. A lane holds its own cards in manuscript
//! order, close together and in as many rows as they need, so a board of many
//! lanes shows them all without scrolling to the side.

use super::grid::{CardGrid, Rect, columns};
use super::{CardsLayout, GridMove};

/// A lane's name stands beside tall slips, in a column of its own, and over
/// wide cards, on a line of its own.
const NAME_COLUMN: f32 = 24.0;
const NAME_GAP: f32 = 14.0;
const NAME_LINE: f32 = 32.0;
/// The room between two lanes: a hairline has it on both sides where slips
/// need one to tell where a lane ends, and wide cards do without.
const PARTED: f32 = 16.0;
const APART: f32 = 20.0;
/// How tall a lane without cards is, so it can still be read and dropped on.
const EMPTY_BESIDE: f32 = 104.0;
const EMPTY_UNDER: f32 = 40.0;

/// One lane as it is laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct LanePlace {
    /// The stretch of the board that belongs to the lane, from the end of the
    /// one over it to its own end.
    pub top: f32,
    pub height: f32,
    /// Where its name stands.
    pub name: Rect,
    /// Where its rows of cards stand, whether it has any or not.
    pub body: Rect,
    /// Its cards by their place on the board, in manuscript order.
    pub cards: Vec<usize>,
}

/// The lanes of a board and the cards in them.
#[derive(Clone, Debug, PartialEq)]
pub struct LanesPlan {
    pub lanes: Vec<LanePlace>,
    /// Where each card lies, by its place on the board.
    pub rects: Vec<Rect>,
    pub height: f32,
    grid: CardGrid,
}

/// Lays out `lane_count` lanes across a board `width` wide, with the lane of
/// each card in `card_lanes`.
pub fn plan_lanes(card_lanes: &[usize], lane_count: usize, layout: CardsLayout, width: f32, rtl: bool) -> LanesPlan {
    let slips = layout.form.is_slip();
    let (gap, pad) = (layout.gaps(), layout.lanes_pad());
    let beside = if slips { NAME_COLUMN + NAME_GAP } else { 0.0 };
    let over = if slips { 0.0 } else { NAME_LINE };
    let width = if width.is_finite() { width } else { 0.0 };
    let room = width - 2.0 * pad.0 - beside;
    let card = layout.fitted(room).card_size();
    let room = room.max(card.0);
    let grid = CardGrid { cols: columns(room, card.0, gap.0, 0.0), card, gap, pad: (0.0, 0.0), rtl };
    let left = pad.0 + if rtl { room - grid.width() } else { beside };

    let mut rects = vec![(0.0, 0.0, card.0, card.1); card_lanes.len()];
    let mut lanes = Vec::with_capacity(lane_count);
    let mut y = 0.0;
    for lane in 0..lane_count {
        let cards: Vec<usize> = (0..card_lanes.len()).filter(|&i| card_lanes[i] == lane).collect();
        let top = y;
        let space = if lane == 0 {
            pad.1
        } else if slips {
            PARTED
        } else {
            APART
        };
        let body_top = top + space + over;
        let least = if slips { EMPTY_BESIDE } else { EMPTY_UNDER };
        let body_h = grid.height(&[], cards.len()).max(least);
        for (place, &card) in cards.iter().enumerate() {
            let (x, dy, w, h) = grid.rect(place);
            rects[card] = (left + x, body_top + dy, w, h);
        }
        let name = if !slips {
            (pad.0, top + space, room, NAME_LINE)
        } else if rtl {
            (pad.0 + room + NAME_GAP, body_top, NAME_COLUMN, body_h)
        } else {
            (pad.0, body_top, NAME_COLUMN, body_h)
        };
        y = body_top + body_h + if slips { PARTED } else { 0.0 };
        lanes.push(LanePlace {
            top,
            height: y - top,
            name,
            body: (pad.0 + if rtl { 0.0 } else { beside }, body_top, room, body_h),
            cards,
        });
    }
    LanesPlan { lanes, rects, height: y + if slips { 0.0 } else { pad.1 }, grid }
}

impl LanesPlan {
    /// The lane at `p` and the place among its cards where a card dropped
    /// there would stand.
    pub fn place_at(&self, p: (f32, f32)) -> Option<(usize, usize)> {
        let index = self.lanes.iter().position(|l| p.1 >= l.top && p.1 < l.top + l.height)?;
        let lane = &self.lanes[index];
        let cols = self.grid.cols.max(1);
        let step = self.grid.card.1 + self.grid.gap.1;
        let last_row = lane.cards.len().saturating_sub(1) / cols;
        let row = (((p.1 - lane.body.1 + self.grid.gap.1 / 2.0) / step).max(0.0) as usize).min(last_row);
        let first = row * cols;
        let passed = lane.cards.iter().skip(first).take(cols).filter(|&&card| {
            let (x, _, w, _) = self.rects[card];
            let middle = x + w / 2.0;
            if self.grid.rtl { p.0 < middle } else { p.0 > middle }
        });
        Some((index, first + passed.count()))
    }

    /// Where the mark of a drop at `place` in `lane` stands: its middle, its
    /// top and its height.
    pub fn mark(&self, lane: usize, place: usize) -> Option<(f32, f32, f32)> {
        let lane = self.lanes.get(lane)?;
        let Some(&last) = lane.cards.last() else {
            let (x, y, w, _) = lane.body;
            return Some((if self.grid.rtl { x + w - 2.0 } else { x + 2.0 }, y, lane.body.3));
        };
        let (card, after) = lane.cards.get(place).map_or((last, true), |&card| (card, false));
        let rect = self.rects[card];
        Some((self.grid.gap_beside(rect, after), rect.1, rect.3))
    }

    /// The card an arrow key moves to: along the lane for left and right, and
    /// for up and down to the nearest in the next row, in this lane or in the
    /// next that has cards.
    pub fn step(&self, current: usize, dir: GridMove) -> usize {
        let Some(&(x, y, _, _)) = self.rects.get(current) else { return 0 };
        match dir {
            GridMove::Left | GridMove::Right => {
                let forward = (dir == GridMove::Left) == self.grid.rtl;
                let Some((lane, place)) = self
                    .lanes
                    .iter()
                    .find_map(|l| Some((l, l.cards.iter().position(|&card| card == current)?)))
                else {
                    return current;
                };
                let next = if forward { Some(place + 1) } else { place.checked_sub(1) };
                next.and_then(|n| lane.cards.get(n)).copied().unwrap_or(current)
            }
            GridMove::Up | GridMove::Down => {
                let ahead = |to: f32| if dir == GridMove::Down { to - y } else { y - to };
                let rows = self.rects.iter().map(|r| ahead(r.1)).filter(|d| *d > 0.0);
                let Some(next_row) = rows.min_by(f32::total_cmp) else { return current };
                (0..self.rects.len())
                    .filter(|&i| ahead(self.rects[i].1) == next_row)
                    .min_by(|&a, &b| (self.rects[a].0 - x).abs().total_cmp(&(self.rects[b].0 - x).abs()))
                    .unwrap_or(current)
            }
        }
    }
}

/// The place in the manuscript (`0..=count` cards before it) of a card dropped
/// at `place` among the cards of `lane`. The lane settles only which two of its
/// cards it comes between. Where `from`, the dragged card's own place, is
/// between them it stays, and otherwise it goes no further than it must. A lane
/// without cards settles nothing.
pub fn lane_slot(card_lanes: &[usize], lane: usize, place: usize, from: Option<usize>) -> Option<usize> {
    let mates: Vec<usize> = (0..card_lanes.len()).filter(|&i| card_lanes[i] == lane).collect();
    if mates.is_empty() {
        return None;
    }
    let place = place.min(mates.len());
    let next = mates.get(place).copied();
    let low = place.checked_sub(1).map_or(0, |p| mates[p] + 1);
    let high = next.unwrap_or(card_lanes.len());
    Some(from.map_or(next.unwrap_or(low), |own| own.clamp(low, high)))
}

#[cfg(test)]
mod tests {
    use super::super::{CardAspect, CardForm, CardSpacing};
    use super::*;

    fn layout(form: CardForm) -> CardsLayout {
        CardsLayout {
            width: 200.0,
            aspect: CardAspect::ThreeTwo,
            spacing: CardSpacing::Normal,
            form,
            ..CardsLayout::default()
        }
    }

    #[test]
    fn slips_stand_beside_their_lane_s_name_and_wrap() {
        // Slips 128 wide and 256 high, 14 apart; 640 holds four in a row.
        let plan = plan_lanes(&[0, 0, 0, 0, 0, 2], 3, layout(CardForm::LaneSlip), 640.0, true);
        let first = &plan.lanes[0];
        assert_eq!((first.top, first.name), (0.0, (592.0, 20.0, 24.0, 526.0)));
        assert_eq!(plan.rects[0], (450.0, 20.0, 128.0, 256.0), "the first card stands at the name");
        assert_eq!(plan.rects[1].0, 308.0);
        assert_eq!(plan.rects[4], (450.0, 290.0, 128.0, 256.0), "a fifth goes on to a second row");
        assert_eq!(plan.lanes[1].body.3, EMPTY_BESIDE, "an empty lane keeps room to drop on");
        assert_eq!(plan.lanes[1].top, first.height);
        assert_eq!(plan.rects[5].1, plan.lanes[2].top + PARTED);
        assert_eq!(plan.height, plan.lanes[2].top + plan.lanes[2].height);

        let ltr = plan_lanes(&[0, 0], 1, layout(CardForm::LaneSlip), 640.0, false);
        assert_eq!((ltr.lanes[0].name.0, ltr.rects[0].0, ltr.rects[1].0), (24.0, 62.0, 204.0));
    }

    #[test]
    fn wide_cards_stand_under_their_lane_s_name() {
        let plan = plan_lanes(&[1, 0, 1], 2, layout(CardForm::Wide), 640.0, false);
        assert_eq!(plan.lanes[0].name, (22.0, 22.0, 596.0, NAME_LINE));
        assert_eq!(plan.rects[1], (22.0, 54.0, 200.0, 133.0));
        assert_eq!(plan.rects[0], (22.0, 187.0 + APART + NAME_LINE, 200.0, 133.0));
        assert_eq!(plan.rects[2].0, 238.0);
        // A board narrower than a card still lays them out, one to a row.
        let narrow = plan_lanes(&[0, 0], 1, layout(CardForm::Wide), 100.0, false);
        assert_eq!((narrow.rects[0].0, narrow.rects[1].0), (22.0, 22.0));
        assert!(narrow.rects[1].1 > narrow.rects[0].1);
    }

    #[test]
    fn a_lane_s_cards_and_name_end_on_their_board() {
        for form in [CardForm::Wide, CardForm::LaneSlip] {
            for rtl in [false, true] {
                let plan = plan_lanes(&[0, 0], 1, CardsLayout { width: 420.0, ..layout(form) }, 258.0, rtl);
                for (x, _, w, _) in [plan.rects[0], plan.rects[1], plan.lanes[0].name] {
                    assert!(x >= 22.0 && x + w <= 236.0, "{form:?}, {rtl}: {x} and {w} wide");
                }
            }
        }
    }

    #[test]
    fn a_drop_finds_its_lane_and_its_place_in_the_row() {
        let plan = plan_lanes(&[0, 0, 0, 0, 0, 2], 3, layout(CardForm::LaneSlip), 640.0, true);
        assert_eq!(plan.place_at((560.0, 100.0)), Some((0, 0)));
        assert_eq!(plan.place_at((460.0, 100.0)), Some((0, 1)));
        assert_eq!(plan.place_at((30.0, 100.0)), Some((0, 4)));
        assert_eq!(plan.place_at((460.0, 400.0)), Some((0, 5)));
        assert_eq!(plan.place_at((30.0, plan.lanes[1].top + 40.0)), Some((1, 0)));
        assert_eq!(plan.place_at((30.0, plan.height + 1.0)), None);

        assert_eq!(plan.mark(0, 0), Some((585.0, 20.0, 256.0)));
        assert_eq!(plan.mark(0, 1), Some((443.0, 20.0, 256.0)));
        assert_eq!(plan.mark(0, 5), Some((443.0, 290.0, 256.0)), "after the last");
        assert_eq!(plan.mark(1, 0).map(|m| m.0), Some(576.0), "at the head of an empty lane");
        assert_eq!(plan.mark(9, 0), None);
    }

    #[test]
    fn arrows_follow_the_lane_and_cross_to_the_next_with_cards() {
        let plan = plan_lanes(&[0, 0, 0, 0, 0, 2], 3, layout(CardForm::LaneSlip), 640.0, true);
        assert_eq!(plan.step(0, GridMove::Left), 1);
        assert_eq!(plan.step(3, GridMove::Left), 4, "on to the lane's next row");
        assert_eq!(plan.step(4, GridMove::Left), 4);
        assert_eq!(plan.step(1, GridMove::Right), 0);
        assert_eq!(plan.step(0, GridMove::Right), 0);
        assert_eq!(plan.step(2, GridMove::Down), 4, "the nearest in the next row");
        assert_eq!(plan.step(4, GridMove::Down), 5, "over the empty lane");
        assert_eq!(plan.step(5, GridMove::Up), 4);
        assert_eq!(plan.step(5, GridMove::Down), 5);
        assert_eq!(plan_lanes(&[], 2, layout(CardForm::Wide), 640.0, false).step(0, GridMove::Down), 0);
    }

    #[test]
    fn a_card_dropped_in_a_lane_moves_no_further_than_it_must() {
        let lanes = [0, 1, 0, 2, 0];
        // Cards 0, 2 and 4 share the lane.
        assert_eq!(lane_slot(&lanes, 0, 0, None), Some(0));
        assert_eq!(lane_slot(&lanes, 0, 1, None), Some(2), "before the next of the lane");
        assert_eq!(lane_slot(&lanes, 0, 3, None), Some(5), "after the last of the lane");
        assert_eq!(lane_slot(&lanes, 0, 1, Some(1)), Some(1), "already between the two");
        assert_eq!(lane_slot(&lanes, 0, 1, Some(3)), Some(2));
        assert_eq!(lane_slot(&lanes, 0, 3, Some(1)), Some(5));
        assert_eq!(lane_slot(&lanes, 0, 2, Some(2)), Some(3), "right behind itself, which is where it is");
        assert_eq!(lane_slot(&lanes, 0, 1, Some(2)), Some(2));
        assert_eq!(lane_slot(&lanes, 3, 0, Some(2)), None);
    }
}
