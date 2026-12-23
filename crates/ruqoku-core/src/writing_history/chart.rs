//! The arithmetic of the chart: the scale its bars stand on, the figures
//! beside it and the names under it.

use super::{Bucket, Period};

/// The scale the bars stand on, from the most that was cut in one of them to
/// the most that was written. It always holds zero and the target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scale {
    pub top: i64,
    /// How far below zero it goes.
    pub low: i64,
}

impl Scale {
    pub fn new(buckets: &[Bucket], target: Option<usize>) -> Scale {
        let most = buckets.iter().map(|b| b.manuscript_net).max().unwrap_or(0);
        let least = buckets.iter().map(|b| b.manuscript_net).min().unwrap_or(0);
        Scale { top: most.max(target.unwrap_or(0) as i64).max(0), low: least.min(0).saturating_neg() }
    }

    /// `n` as a share of the chart's height.
    pub fn share(&self, n: i64) -> f32 {
        let whole = self.top as f64 + self.low as f64;
        if whole > 0.0 { (n as f64 / whole) as f32 } else { 0.0 }
    }

    /// How high `n` stands over the chart's foot, as a share of its height.
    pub fn height(&self, n: i64) -> f32 {
        self.share(self.low) + self.share(n)
    }

    /// The figures beside the chart and how high each stands: the target, the
    /// most and the least. One nearer than `apart` to one before it is left
    /// out, so no two are set over each other.
    pub fn figures(&self, target: Option<usize>, apart: f32) -> Vec<(i64, f32)> {
        let target = target.map(|t| t as i64);
        let most = (self.top > 0).then_some(self.top);
        let least = (self.low > 0).then_some(-self.low);
        let mut out: Vec<(i64, f32)> = Vec::new();
        for n in [target, most, least].into_iter().flatten() {
            let at = self.height(n);
            if out.iter().all(|(_, other)| (at - other).abs() >= apart) {
                out.push((n, at));
            }
        }
        out
    }
}

/// The target drawn across the bars of single days: the one the last of them
/// had. Weeks and months get none, since a target is a day's.
pub fn target_line(period: Period, buckets: &[Bucket]) -> Option<usize> {
    let last = buckets.iter().rev().find(|b| b.days > 0)?;
    last.target.filter(|_| period == Period::Day)
}

/// The bars with their date under them, few enough that no two run into each
/// other: each Monday, the first week of each month, or every month. The first
/// bar always has one.
pub fn ticks(period: Period, buckets: &[Bucket]) -> Vec<usize> {
    let named = |i: usize| match period {
        Period::Day => i > 2 && buckets[i].start.weekday() == time::Weekday::Monday,
        Period::Week => i > 1 && buckets[i].start.month() != buckets[i - 1].start.month(),
        Period::Month => true,
    };
    (0..buckets.len()).filter(|&i| i == 0 || named(i)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::WritingHistory;
    use super::*;
    use crate::count::CountBasis;
    use crate::timestamp::parse_day;

    fn bars(nets: &[i64]) -> Vec<Bucket> {
        let start = parse_day("2027-01-04").unwrap();
        nets.iter().map(|&manuscript_net| Bucket { manuscript_net, ..Bucket::empty(start) }).collect()
    }

    #[test]
    fn a_scale_holds_every_bar_zero_and_the_target() {
        let s = Scale::new(&bars(&[300, 0, -100]), None);
        assert_eq!(s, Scale { top: 300, low: 100 });
        assert_eq!([s.height(-100), s.height(0), s.height(300)], [0.0, 0.25, 1.0]);
        assert_eq!(s.share(150), 0.375);

        assert_eq!(Scale::new(&bars(&[300]), Some(800)), Scale { top: 800, low: 0 });
        assert_eq!(Scale::new(&bars(&[-300, -20]), None), Scale { top: 0, low: 300 }, "nothing but cutting");
        assert_eq!(Scale::new(&bars(&[-300, -20]), None).height(0), 1.0, "hangs from the top");

        let still = Scale::new(&bars(&[0, 0]), None);
        assert_eq!((still, still.height(0), still.share(5)), (Scale::default(), 0.0, 0.0));
        assert_eq!(Scale::new(&[], None), Scale::default());
    }

    #[test]
    fn figures_never_stand_over_each_other() {
        let values = |s: Scale, target| s.figures(target, 0.14).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(values(Scale { top: 1550, low: 0 }, Some(800)), [800, 1550]);
        assert_eq!(values(Scale { top: 900, low: 0 }, Some(800)), [800], "the most is right over the target");
        assert_eq!(values(Scale { top: 800, low: 0 }, Some(800)), [800]);
        assert_eq!(values(Scale { top: 19_527, low: 3_078 }, None), [19_527, -3_078]);
        assert_eq!(values(Scale { top: 5000, low: 50 }, Some(100)), [100, 5000], "the least is right under it");
        assert_eq!(values(Scale { top: 0, low: 300 }, None), [-300]);
        assert_eq!(values(Scale::default(), None), Vec::<i64>::new());
    }

    #[test]
    fn the_target_line_is_the_last_days() {
        let day = |days, target| Bucket { days, target, ..Bucket::empty(parse_day("2027-01-04").unwrap()) };
        let shown = [day(1, Some(500)), day(1, Some(800)), day(0, None)];
        assert_eq!(target_line(Period::Day, &shown), Some(800), "nothing is written today yet");
        assert_eq!(target_line(Period::Week, &shown), None);
        assert_eq!(target_line(Period::Day, &[day(1, Some(500)), day(1, None)]), None, "the target was given up");
        assert_eq!(target_line(Period::Day, &[day(0, None)]), None);
    }

    #[test]
    fn dates_stand_under_mondays_and_the_first_week_of_a_month() {
        let h = WritingHistory::default();
        let at = |period, end: &str| {
            let buckets = h.buckets(period, parse_day(end).unwrap(), CountBasis::All);
            let of = |i: usize| (u8::from(buckets[i].start.month()), buckets[i].start.day());
            ticks(period, &buckets).into_iter().map(of).collect::<Vec<_>>()
        };
        assert_eq!(at(Period::Day, "2027-12-31"), [(12, 2), (12, 6), (12, 13), (12, 20), (12, 27)]);
        assert_eq!(
            at(Period::Day, "2028-01-03"),
            [(12, 5), (12, 13), (12, 20), (12, 27), (1, 3)],
            "a Monday right beside the first bar has no room, and the new year is no gap"
        );
        assert_eq!(at(Period::Week, "2027-12-31"), [(7, 5), (8, 2), (9, 6), (10, 4), (11, 1), (12, 6)]);
        let months = at(Period::Month, "2027-03-15");
        assert_eq!((months.len(), months[0], months[9], months[11]), (12, (4, 1), (1, 1), (3, 1)));
    }
}
