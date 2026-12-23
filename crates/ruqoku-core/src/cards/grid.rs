//! The grid a board lays its cards out in, and which cards lie under a point,
//! inside a rubber band or in sight, however they are arranged.

/// A card's place on its board: left, top, width and height.
pub type Rect = (f32, f32, f32, f32);

/// The height of a run's heading in a grid whose cards fall into runs,
/// and the room that parts one run from the next.
pub const RUN_HEADING: f32 = 40.0;
pub const RUN_SPACE: f32 = 16.0;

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

/// Cards of one size in rows of `cols`, the cards of a book bound at the
/// right running from the right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardGrid {
    pub cols: usize,
    /// A card's width and height.
    pub card: (f32, f32),
    /// The room between two cards side by side, and between two rows.
    pub gap: (f32, f32),
    /// The room at the grid's sides, and over and under it.
    pub pad: (f32, f32),
    /// Whether a row starts at its right end.
    pub rtl: bool,
}

impl CardGrid {
    /// The width of the columns with the room at their sides.
    pub fn width(&self) -> f32 {
        let cols = self.cols.max(1) as f32;
        2.0 * self.pad.0 + cols * self.card.0 + (cols - 1.0) * self.gap.0
    }

    /// How far in from the left the grid starts on a board `width` wide.
    /// Wide cards share the room left over between both sides. Slips stand
    /// where a page would start, so a last short row lines up with the rest.
    pub fn inset(&self, width: f32, slips: bool) -> f32 {
        let spare = (width - self.width()).max(0.0);
        match (slips, self.rtl) {
            (true, true) => spare,
            (true, false) => 0.0,
            (false, _) => (spare / 2.0).floor(),
        }
    }

    fn block(&self, cards: usize) -> f32 {
        let rows = cards.div_ceil(self.cols.max(1));
        rows as f32 * self.card.1 + rows.saturating_sub(1) as f32 * self.gap.1
    }

    /// Where the card at `index` lies in a grid without runs.
    pub fn rect(&self, index: usize) -> Rect {
        let cols = self.cols.max(1);
        let (row, col) = (index / cols, index % cols);
        let col = if self.rtl { cols - 1 - col } else { col };
        let x = self.pad.0 + col as f32 * (self.card.0 + self.gap.0);
        let y = self.pad.1 + row as f32 * (self.card.1 + self.gap.1);
        (x, y, self.card.0, self.card.1)
    }

    /// The top of each run's heading in a grid whose cards fall into `runs`,
    /// each a number of cards in order.
    pub fn run_tops(&self, runs: &[usize]) -> Vec<f32> {
        let mut y = self.pad.1;
        runs.iter()
            .map(|&n| {
                let top = y;
                y += RUN_HEADING + self.block(n) + self.gap.1 + RUN_SPACE;
                top
            })
            .collect()
    }

    /// Where each of `count` cards lies. A grid of fewer than two runs has no
    /// headings.
    pub fn rects(&self, runs: &[usize], count: usize) -> Vec<Rect> {
        if runs.len() < 2 {
            return (0..count).map(|i| self.rect(i)).collect();
        }
        let mut out = Vec::with_capacity(count);
        for (&n, top) in runs.iter().zip(self.run_tops(runs)) {
            out.extend((0..n).map(|i| {
                let (x, y, w, h) = self.rect(i);
                (x, y - self.pad.1 + top + RUN_HEADING, w, h)
            }));
        }
        out
    }

    /// The height of a grid of `count` cards that fall into `runs`, with the
    /// room over and under them.
    pub fn height(&self, runs: &[usize], count: usize) -> f32 {
        match (runs, self.run_tops(runs).last()) {
            ([_, .., last], Some(top)) => top + RUN_HEADING + self.block(*last) + self.pad.1,
            _ => self.pad.1 * 2.0 + self.block(count),
        }
    }

    /// The middle of the gap a card dropped before the one at `rect` would
    /// open, or after it.
    pub fn gap_beside(&self, (x, _, w, _): Rect, after: bool) -> f32 {
        if after == self.rtl { x - self.gap.0 / 2.0 } else { x + w + self.gap.0 / 2.0 }
    }

    /// The card a drag at `p` drops beside or into, with half the gap on
    /// either side counting as part of the card, and how far across the card
    /// `p` is (0..1, left to right).
    pub fn drag_target(&self, count: usize, p: (f32, f32)) -> Option<(usize, f32)> {
        let half = self.gap.0 / 2.0;
        (0..count).find_map(|i| {
            let (x, y, w, h) = self.rect(i);
            let inside = p.0 >= x - half && p.0 <= x + w + half && p.1 >= y && p.1 <= y + h;
            inside.then(|| (i, ((p.0 - x) / w).clamp(0.0, 1.0)))
        })
    }
}

/// Whether `p` lies in the rect `(x, y, w, h)`, its edges included.
pub fn contains_point((x, y, w, h): Rect, p: (f32, f32)) -> bool {
    p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h
}

/// Whether the rect `(x, y, w, h)` overlaps the band spanned by `a` and `b`,
/// edges that only touch not counting.
pub(super) fn overlaps_band((x, y, w, h): Rect, a: (f32, f32), b: (f32, f32)) -> bool {
    x < a.0.max(b.0) && x + w > a.0.min(b.0) && y < a.1.max(b.1) && y + h > a.1.min(b.1)
}

/// The card at `p`: the last of them where cards overlap, as it lies on top.
pub fn card_at(rects: &[Rect], p: (f32, f32)) -> Option<usize> {
    rects.iter().rposition(|&r| contains_point(r, p))
}

/// The cards a rubber band between the corners `a` and `b` touches, in order.
pub fn cards_within(rects: &[Rect], a: (f32, f32), b: (f32, f32)) -> Vec<usize> {
    (0..rects.len()).filter(|&i| overlaps_band(rects[i], a, b)).collect()
}

/// The cards to draw on a board scrolled down by `scrolled` in a window
/// `height` high: those in sight and half a window more on either side, so a
/// quick scroll doesn't run into empty board.
pub fn cards_in_sight(rects: &[Rect], scrolled: f32, height: f32) -> Vec<usize> {
    let spare = height * 0.5;
    let (top, bottom) = (scrolled - spare, scrolled + height + spare);
    (0..rects.len()).filter(|&i| rects[i].1 < bottom && rects[i].1 + rects[i].3 > top).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rtl: bool) -> CardGrid {
        CardGrid { cols: 3, card: (200.0, 120.0), gap: (10.0, 20.0), pad: (30.0, 26.0), rtl }
    }

    #[test]
    fn a_grid_has_as_many_columns_as_fit() {
        assert_eq!(columns(100.0, 220.0, 16.0, 20.0), 1);
        assert_eq!(columns(495.0, 220.0, 16.0, 20.0), 1);
        assert_eq!(columns(496.0, 220.0, 16.0, 20.0), 2);
        assert_eq!(columns(732.0, 220.0, 16.0, 20.0), 3);
        assert_eq!(columns(f32::NAN, 220.0, 16.0, 20.0), 1);
        assert_eq!(columns(800.0, 0.0, 16.0, 20.0), 1);
    }

    #[test]
    fn rows_run_from_the_side_the_book_is_bound_on() {
        let (ltr, rtl) = (grid(false), grid(true));
        assert_eq!(ltr.width(), 680.0);
        assert_eq!(ltr.rect(0), (30.0, 26.0, 200.0, 120.0));
        assert_eq!(ltr.rect(1), (240.0, 26.0, 200.0, 120.0));
        assert_eq!(ltr.rect(3), (30.0, 166.0, 200.0, 120.0));
        assert_eq!(rtl.rect(0), (450.0, 26.0, 200.0, 120.0));
        assert_eq!(rtl.rect(2), (30.0, 26.0, 200.0, 120.0));
        assert_eq!(rtl.rect(3), (450.0, 166.0, 200.0, 120.0));
        // The gap a card is dropped into is on the side a reader comes from.
        assert_eq!((ltr.gap_beside(ltr.rect(1), false), ltr.gap_beside(ltr.rect(1), true)), (235.0, 445.0));
        assert_eq!((rtl.gap_beside(rtl.rect(1), false), rtl.gap_beside(rtl.rect(1), true)), (445.0, 235.0));
        // Room left over is shared by wide cards and left behind by slips.
        assert_eq!((ltr.inset(701.0, false), rtl.inset(701.0, false)), (10.0, 10.0));
        assert_eq!((ltr.inset(701.0, true), rtl.inset(701.0, true)), (0.0, 21.0));
        assert_eq!(rtl.inset(500.0, true), 0.0);
    }

    #[test]
    fn runs_lay_out_under_headings() {
        let g = grid(false);
        let runs = [3, 2];
        let second = 26.0 + RUN_HEADING + 120.0 + 20.0 + RUN_SPACE;
        assert_eq!(g.run_tops(&runs), [26.0, second]);
        let rects = g.rects(&runs, 5);
        assert_eq!(rects[0], (30.0, 26.0 + RUN_HEADING, 200.0, 120.0));
        assert_eq!(rects[3], (30.0, second + RUN_HEADING, 200.0, 120.0));
        assert_eq!(grid(true).rects(&runs, 5)[4], (240.0, second + RUN_HEADING, 200.0, 120.0));
        assert_eq!(g.height(&runs, 5), second + RUN_HEADING + 120.0 + 26.0);
        // One run lays out as a plain grid.
        assert_eq!(g.rects(&[5], 5)[4], g.rect(4));
        assert_eq!(g.height(&[], 5), 2.0 * 26.0 + 2.0 * 120.0 + 20.0);
        assert_eq!(g.height(&[5], 5), g.height(&[], 5));
        assert_eq!(g.height(&[], 0), 2.0 * 26.0);
    }

    #[test]
    fn a_point_and_a_band_find_their_cards() {
        let (ltr, rtl) = (grid(false).rects(&[], 5), grid(true).rects(&[], 5));
        assert_eq!(card_at(&ltr, (29.9, 26.0)), None);
        assert_eq!(card_at(&ltr, (30.0, 26.0)), Some(0));
        assert_eq!(card_at(&ltr, (235.0, 50.0)), None);
        assert_eq!(card_at(&ltr, (240.0, 180.0)), Some(4));
        assert_eq!(card_at(&rtl, (50.0, 50.0)), Some(2));
        assert_eq!(card_at(&[(0.0, 0.0, 50.0, 50.0), (20.0, 20.0, 50.0, 50.0)], (30.0, 30.0)), Some(1));

        assert_eq!(cards_within(&ltr, (10.0, 10.0), (250.0, 200.0)), [0, 1, 3, 4]);
        assert_eq!(cards_within(&ltr, (250.0, 200.0), (10.0, 10.0)), [0, 1, 3, 4]);
        assert_eq!(cards_within(&ltr, (231.0, 20.0), (239.0, 300.0)), [0usize; 0]);
        assert_eq!(cards_within(&rtl, (10.0, 10.0), (210.0, 300.0)), [2]);
        assert_eq!(cards_within(&rtl, (460.0, 10.0), (650.0, 300.0)), [0, 3]);
    }

    #[test]
    fn a_drag_in_the_gap_between_cards_lands_beside_them() {
        let (ltr, rtl) = (grid(false), grid(true));
        assert_eq!(ltr.drag_target(5, (130.0, 50.0)), Some((0, 0.5)));
        assert_eq!(ltr.drag_target(5, (234.0, 50.0)), Some((0, 1.0)), "left half of the gap");
        assert_eq!(ltr.drag_target(5, (236.0, 50.0)), Some((1, 0.0)), "right half of the gap");
        assert_eq!(rtl.drag_target(5, (234.0, 50.0)), Some((2, 1.0)));
        assert_eq!(ltr.drag_target(5, (130.0, 156.0)), None, "the gap between rows");
        assert_eq!(ltr.drag_target(5, (610.0, 200.0)), None, "empty space after the last card");
    }

    #[test]
    fn only_the_cards_in_sight_and_a_few_more_are_drawn() {
        let rects = grid(false).rects(&[], 300);
        let shown = cards_in_sight(&rects, 0.0, 600.0);
        assert_eq!(shown, (0..21).collect::<Vec<_>>());
        let shown = cards_in_sight(&rects, 7000.0, 600.0);
        assert!(shown.len() <= 30 && !shown.contains(&0), "{shown:?}");
        assert!((150..159).all(|i| shown.contains(&i)), "{shown:?}");
        assert!(cards_in_sight(&[], 0.0, 600.0).is_empty());
    }
}
