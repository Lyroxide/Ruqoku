#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    pub stroke: f32,
    pub gap: f32,
    pub group: f32,
    pub pad: f32,
    pub strokes: bool,
    pub names: bool,
}

const fn set(stroke: f32, gap: f32, group: f32, pad: f32) -> Fit {
    Fit { stroke, gap, group, pad, strokes: true, names: true }
}

const FITS: [Fit; 6] = [
    set(3.0, 2.0, 7.0, 13.0),
    set(2.0, 2.0, 6.0, 13.0),
    set(2.0, 1.0, 4.0, 10.0),
    set(1.0, 1.0, 4.0, 10.0),
    Fit { strokes: false, ..set(1.0, 1.0, 4.0, 8.0) },
    Fit { strokes: false, names: false, ..set(1.0, 1.0, 4.0, 16.0) },
];

pub(crate) const BETWEEN: f32 = 2.0;
pub(crate) const ICON: f32 = 17.0;
pub(crate) const ICON_GAP: f32 = 7.0;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Run {
    pub lefts: Vec<f32>,
    pub width: f32,
}

impl Fit {
    pub fn run(&self, groups: &[usize]) -> Run {
        let mut lefts = Vec::with_capacity(groups.iter().sum());
        let mut end: f32 = 0.0;
        for n in groups.iter().filter(|n| **n > 0) {
            let start = if end == 0.0 { 0.0 } else { end + self.group };
            for i in 0..*n {
                let left = start + i as f32 * (self.stroke + self.gap);
                lefts.push(left);
                end = left + self.stroke;
            }
        }
        Run { lefts, width: end }
    }

    fn tab_width(&self, name: f32, groups: &[usize]) -> f32 {
        let run = if self.strokes { self.run(groups).width } else { 0.0 };
        let named = if self.names { ICON + ICON_GAP + name } else { ICON };
        2.0 * self.pad + run.max(named)
    }
}

pub(crate) fn fit(tabs: &[(f32, Vec<usize>)], room: f32) -> Fit {
    let between = BETWEEN * tabs.len().saturating_sub(1) as f32;
    let width = |f: &Fit| between + tabs.iter().map(|(name, groups)| f.tab_width(*name, groups)).sum::<f32>();
    FITS.into_iter().find(|f| width(f) <= room).unwrap_or(FITS[FITS.len() - 1])
}

pub(crate) const TALL: f32 = 18.0;

pub(crate) fn height(length: f32) -> f32 {
    (5.0 + (TALL - 5.0) * length.clamp(0.0, 1.0)).round()
}

pub(crate) fn seen(rows: &[Option<(f32, f32)>], view: (f32, f32)) -> Option<(usize, usize)> {
    let shows = |(top, bottom): (f32, f32)| {
        let overlap = bottom.min(view.1) - top.max(view.0);
        overlap > (bottom - top).min(40.0) / 2.0
    };
    let mut shown = rows.iter().enumerate().filter(|(_, row)| row.is_some_and(shows)).map(|(i, _)| i);
    let first = shown.next()?;
    Some((first, shown.next_back().unwrap_or(first)))
}

pub(crate) fn frame(lefts: &[f32], stroke: f32, first: usize, last: usize) -> (f32, f32) {
    const AIR: f32 = 5.0;
    let end = |i: usize| lefts[i] + stroke;
    let before = first.checked_sub(1).map_or(AIR, |i| (lefts[first] - end(i)).min(AIR));
    let after = lefts.get(last + 1).map_or(AIR, |next| (next - end(last)).min(AIR));
    let left = lefts[first] - before;
    (left, end(last) + after - left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strokes_stand_apart_in_their_groups() {
        let Run { lefts, width } = FITS[0].run(&[2, 0, 1]);
        assert_eq!(lefts, [0.0, 5.0, 15.0]);
        assert_eq!(width, 18.0);
        assert_eq!(FITS[0].run(&[]), Run::default());
    }

    #[test]
    fn a_narrow_window_closes_the_strokes_up_then_drops_them_then_the_names() {
        let tabs = vec![(60.0, vec![4, 9, 5]), (40.0, vec![2]), (90.0, vec![30])];
        let chosen: Vec<Fit> = (0..160).map(|i| fit(&tabs, 800.0 - 5.0 * i as f32)).collect();
        let at = |f: &Fit| FITS.iter().position(|g| g == f).unwrap();
        assert_eq!(at(&chosen[0]), 0);
        assert!(chosen.windows(2).all(|w| at(&w[0]) <= at(&w[1])), "never roomier in less room");
        let last = chosen[chosen.len() - 1];
        assert!(!last.strokes && !last.names);
        assert!(chosen.iter().any(|f| !f.strokes && f.names), "the strokes go before the names");
    }

    #[test]
    fn a_stroke_is_never_shorter_than_a_dash_or_taller_than_the_row() {
        assert_eq!(height(0.0), 5.0);
        assert_eq!(height(1.0), TALL);
        assert_eq!(height(9.0), TALL);
    }

    #[test]
    fn the_frame_goes_round_the_rows_on_the_screen() {
        let rows = [Some((0.0, 50.0)), Some((50.0, 100.0)), None, Some((100.0, 400.0)), Some((400.0, 450.0))];
        assert_eq!(seen(&rows, (0.0, 100.0)), Some((0, 1)));
        assert_eq!(seen(&rows, (40.0, 110.0)), Some((1, 1)), "a sliver of a row doesn't count");
        assert_eq!(seen(&rows, (75.0, 130.0)), Some((1, 3)), "a tall row counts once a line of it shows");
        assert_eq!(seen(&rows, (900.0, 1000.0)), None);
        assert_eq!(seen(&[], (0.0, 100.0)), None);
    }

    #[test]
    fn the_frame_never_touches_the_next_stroke() {
        let Run { lefts, .. } = FITS[0].run(&[2, 3]);
        assert_eq!(frame(&lefts, 3.0, 0, 1), (-5.0, 18.0));
        assert_eq!(frame(&lefts, 3.0, 1, 2), (3.0, 17.0));
        assert_eq!(frame(&lefts, 3.0, 4, 4), (lefts[4] - 2.0, 10.0));
    }
}
