//! The year of squares: which days it shows, where each of them stands, and
//! how deep it is coloured.

use super::{DayTotals, Period, WritingHistory};
use crate::count::CountBasis;
use crate::timestamp::{Day, Month};

/// How many weeks the past year has: this one and a year before it.
const PAST_WEEKS: i64 = 53;

/// How deep a square can be, from a day nothing was written on to one that
/// doubled its target.
pub const DEPTHS: usize = 6;

/// The depth of a day that met its target.
pub const MET: u8 = 4;

/// The days shown: the year up to today, or a whole year of the calendar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    #[default]
    PastYear,
    Year(i32),
}

impl Span {
    /// The first and the last day shown, none of them after `today`.
    pub fn days(self, today: Day) -> (Day, Day) {
        match self {
            Span::PastYear => {
                let back = time::Duration::weeks(PAST_WEEKS - 1);
                (Period::Week.start_of(today).checked_sub(back).unwrap_or(today), today)
            }
            Span::Year(year) => {
                let on = |month, day| Day::from_calendar_date(year, month, day).unwrap_or(today).min(today);
                (on(Month::January, 1), on(Month::December, 31))
            }
        }
    }

    /// The year before this one, if the history that starts on `first` has
    /// anything older than what is shown.
    pub fn earlier(self, first: Option<Day>, today: Day) -> Option<Span> {
        let first = first?;
        let (from, _) = self.days(today);
        match self {
            Span::PastYear if first < from => {
                // On the last day of a leap year the past year can start on
                // 2 January, with the day before it still in the same year.
                let before = from.previous_day().unwrap_or(from).year();
                Some(Span::Year(before.max(today.year() - 1)))
            }
            Span::Year(year) if first.year() < year => Some(Span::Year(year - 1)),
            _ => None,
        }
    }

    /// The year after this one. The current year is part of the past year, so
    /// that comes after the last whole one.
    pub fn later(self, today: Day) -> Option<Span> {
        match self {
            Span::PastYear => None,
            Span::Year(year) if year + 1 < today.year() => Some(Span::Year(year + 1)),
            Span::Year(_) => Some(Span::PastYear),
        }
    }

    /// The last day of the chart that goes with it. The week a year ends in is
    /// whole, on whichever side of the new year its days are.
    pub fn chart_end(self, period: Period, today: Day) -> Day {
        let (_, last) = self.days(today);
        if period != Period::Week {
            return last;
        }
        Period::Week.start_of(last).checked_add(time::Duration::days(6)).unwrap_or(last).min(today)
    }
}

/// Where the days of a [`Span`] stand: a column for each week, with Monday at
/// its top. A leap year that starts on a Sunday takes 54 columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Squares {
    first: Day,
    last: Day,
}

impl Squares {
    pub fn new(span: Span, today: Day) -> Squares {
        let (first, last) = span.days(today);
        Squares { first, last }
    }

    pub fn first(&self) -> Day {
        self.first
    }

    pub fn last(&self) -> Day {
        self.last
    }

    /// The days shown, oldest first.
    pub fn days(&self) -> impl Iterator<Item = Day> + use<> {
        let last = self.last;
        std::iter::successors(Some(self.first), |d| d.next_day()).take_while(move |d| *d <= last)
    }

    /// How many squares of the first column stay empty over the first day.
    fn lead(&self) -> usize {
        usize::from(self.first.weekday().number_days_from_monday())
    }

    pub fn weeks(&self) -> usize {
        self.place(self.index(self.last).unwrap_or(0)).0 + 1
    }

    /// The column and the row of the `index`th day.
    pub fn place(&self, index: usize) -> (usize, usize) {
        let n = index + self.lead();
        (n / 7, n % 7)
    }

    /// Which of the days shown `day` is.
    pub fn index(&self, day: Day) -> Option<usize> {
        let from = |d: Day| i64::from(d.to_julian_day());
        (self.first <= day && day <= self.last).then(|| (from(day) - from(self.first)) as usize)
    }

    /// The day in a column and a row, if one is shown there.
    pub fn at(&self, week: usize, row: usize) -> Option<Day> {
        let index = (week * 7 + row).checked_sub(self.lead()).filter(|_| row < 7)?;
        let day = self.first.checked_add(time::Duration::days(index as i64))?;
        (day <= self.last).then_some(day)
    }

    /// The day `by` days from `day`, or `day` itself where that isn't shown.
    pub fn step(&self, day: Day, by: i64) -> Day {
        day.checked_add(time::Duration::days(by)).filter(|d| self.first <= *d && *d <= self.last).unwrap_or(day)
    }

    /// The columns with a month's name over them: the ones its first day is in,
    /// and the first one, unless the next name is so close that they would run
    /// into each other.
    pub fn months(&self) -> Vec<(usize, Month)> {
        let mut out: Vec<(usize, Month)> = self
            .days()
            .enumerate()
            .filter(|(_, d)| d.day() == 1)
            .map(|(i, d)| (self.place(i).0, d.month()))
            .collect();
        if out.first().is_none_or(|(week, _)| *week > 2) {
            out.insert(0, (0, self.first.month()));
        }
        out
    }
}

/// How deep a day's square is that ended `net` up, against `measure`: 0 when
/// nothing was gained, then 1 to 3 by the thirds of it, [`MET`] once it is
/// reached, and one more from twice that.
pub fn depth(net: i64, measure: i64) -> u8 {
    let measure = measure.max(1);
    if net <= 0 {
        0
    } else if net >= measure.saturating_mul(2) {
        MET + 1
    } else if net >= measure {
        MET
    } else {
        1 + (net.saturating_mul(3) / measure).min(2) as u8
    }
}

/// What the days of a history are measured against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measure {
    /// Whether any day of it had a target.
    pub targeted: bool,
    /// What the writer adds on an ordinary writing day.
    pub usual: i64,
}

impl Measure {
    /// How deep a day's square is. A day is measured against the target it had.
    /// One from before there was a target is measured against an ordinary day,
    /// and never gets the depth that says a target was met, unless the project
    /// never had one and that depth means something else.
    pub fn depth(&self, day: &DayTotals, basis: CountBasis) -> u8 {
        let net = day.manuscript_net.primary(basis);
        match day.target.filter(|&t| t > 0) {
            Some(target) => depth(net, target as i64),
            None if self.targeted => depth(net, self.usual).min(MET - 1),
            None => depth(net, self.usual),
        }
    }
}

impl WritingHistory {
    /// What the days are measured against. The ordinary day is the average the
    /// window shows, or, when more was cut than written, the average of the
    /// days that added something.
    pub fn measure(&self, basis: CountBasis) -> Measure {
        let gains: Vec<i64> = self.days.values().map(|t| t.manuscript_net.primary(basis)).filter(|n| *n > 0).collect();
        let average = self.averages(basis).map(|a| a.manuscript_net).filter(|n| *n > 0);
        let usual = average.unwrap_or_else(|| gains.iter().sum::<i64>() / (gains.len() as i64).max(1)).max(1);
        Measure { targeted: self.days.values().any(|t| t.target.is_some_and(|n| n > 0)), usual }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::targets::{DualCount, DualUnsigned};
    use crate::timestamp::parse_day;

    fn day(s: &str) -> Day {
        parse_day(s).unwrap()
    }

    fn squares(year: i32) -> Squares {
        Squares::new(Span::Year(year), day("2060-06-15"))
    }

    fn totals(net: i64, target: Option<usize>) -> DayTotals {
        let written = net.unsigned_abs() as usize + 10;
        DayTotals {
            manuscript_net: DualCount { no_whitespace: net, all: net },
            added: DualUnsigned { no_whitespace: written, all: written },
            target,
            ..DayTotals::default()
        }
    }

    fn history(days: &[(&str, i64, Option<usize>)]) -> WritingHistory {
        WritingHistory { days: days.iter().map(|(d, net, target)| (day(d), totals(*net, *target))).collect() }
    }

    #[test]
    fn the_past_year_ends_today_and_starts_on_a_monday_a_year_before() {
        let s = Squares::new(Span::PastYear, day("2026-11-11"));
        assert_eq!((s.first(), s.last()), (day("2025-11-10"), day("2026-11-11")));
        assert_eq!(s.weeks(), 53);
        assert_eq!(s.at(0, 0), Some(day("2025-11-10")));
        assert_eq!(s.at(52, 2), Some(day("2026-11-11")));
        assert_eq!(s.at(52, 3), None, "tomorrow is not shown");
        assert_eq!(s.days().count(), 52 * 7 + 3);
        assert!(s.at(0, 7).is_none() && s.at(53, 0).is_none());
    }

    #[test]
    fn a_whole_year_has_a_square_for_each_of_its_days() {
        for (year, days, weeks, lead) in [
            (2026, 365, 53, 3),
            (2027, 365, 53, 4),
            // A common year from a Monday, and one from a Sunday.
            (2018, 365, 53, 0),
            (2023, 365, 53, 6),
            (2024, 366, 53, 0),
            (2028, 366, 53, 5),
            // A leap year from a Sunday ends on a Monday, in a column of its own.
            (2040, 366, 54, 6),
        ] {
            let s = squares(year);
            assert_eq!(s.days().count(), days, "{year}");
            assert_eq!(s.weeks(), weeks, "{year}");
            assert_eq!(s.place(0), (0, lead), "{year}");
            for (i, d) in s.days().enumerate() {
                let (week, row) = s.place(i);
                assert_eq!((s.at(week, row), s.index(d)), (Some(d), Some(i)), "{d}");
                assert_eq!(usize::from(d.weekday().number_days_from_monday()), row, "{d}");
            }
            assert_eq!(s.index(day(&format!("{}-12-31", year - 1))), None);
            assert_eq!(s.index(day(&format!("{}-01-01", year + 1))), None);
        }
        assert!(squares(2028).index(day("2028-02-29")).is_some());
    }

    #[test]
    fn months_are_named_over_the_week_their_first_day_is_in() {
        let s = squares(2027);
        let months = s.months();
        assert_eq!(months.len(), 12);
        assert_eq!(months[0], (0, Month::January), "1 January is a Friday");
        assert_eq!(months[1], (5, Month::February), "1 February is a Monday");
        for (week, month) in months {
            assert!((0..7).any(|r| s.at(week, r).is_some_and(|d| d.day() == 1 && d.month() == month)), "{month}");
        }

        // The past year from Monday 10 November: December starts in its fourth week.
        let s = Squares::new(Span::PastYear, day("2026-11-11"));
        assert_eq!(s.months()[..2], [(0, Month::November), (3, Month::December)]);
        assert_eq!(s.months().len(), 13, "this November and the last one");
        // From Monday 24 November, December would start on top of it.
        let s = Squares::new(Span::PastYear, day("2026-11-25"));
        assert_eq!(s.months()[..2], [(1, Month::December), (5, Month::January)]);
    }

    #[test]
    fn the_keys_move_within_the_days_shown() {
        let s = squares(2027);
        assert_eq!(s.step(day("2027-01-31"), 1), day("2027-02-01"));
        assert_eq!(s.step(day("2027-01-31"), 7), day("2027-02-07"));
        assert_eq!(s.step(day("2027-01-03"), -7), day("2027-01-03"));
        assert_eq!(s.step(day("2027-12-31"), 1), day("2027-12-31"));
    }

    #[test]
    fn years_lead_back_to_the_first_day_and_forward_to_the_past_year() {
        let today = day("2026-06-15");
        let past = Span::PastYear;
        assert_eq!(past.earlier(None, today), None);
        assert_eq!(past.earlier(Some(day("2025-07-01")), today), None, "last July is in the past year already");
        let first = Some(day("2024-12-31"));
        assert_eq!(past.earlier(first, today), Some(Span::Year(2025)));
        assert_eq!(Span::Year(2025).earlier(first, today), Some(Span::Year(2024)));
        assert_eq!(Span::Year(2024).earlier(first, today), None);
        assert_eq!(Span::Year(2024).later(today), Some(Span::Year(2025)));
        assert_eq!(Span::Year(2025).later(today), Some(past));
        assert_eq!(past.later(today), None);

        // Every day can be reached, whichever way the year ends.
        assert_eq!(past.earlier(Some(day("2026-01-01")), day("2026-12-31")), None);
        assert_eq!(past.earlier(Some(day("2025-12-28")), day("2027-01-01")), Some(Span::Year(2026)));
        let end = day("2040-12-31");
        assert_eq!(past.earlier(Some(day("2040-01-01")), end), Some(Span::Year(2040)));
        assert_eq!(Span::Year(2040).later(end), Some(past));
    }

    #[test]
    fn the_chart_of_a_year_ends_with_it_and_keeps_its_last_week_whole() {
        let today = day("2027-06-15");
        let year = Span::Year(2025);
        assert_eq!(year.chart_end(Period::Day, today), day("2025-12-31"));
        assert_eq!(year.chart_end(Period::Month, today), day("2025-12-31"));
        assert_eq!(year.chart_end(Period::Week, today), day("2026-01-04"), "31 December is a Wednesday");
        assert_eq!(year.chart_end(Period::Week, day("2026-01-02")), day("2026-01-02"), "but not past today");
        for period in Period::ALL {
            assert_eq!(Span::PastYear.chart_end(period, today), today);
        }
        let h = history(&[("2025-12-30", 100, None), ("2026-01-02", 50, None), ("2026-01-05", 7, None)]);
        let weeks = h.buckets(Period::Week, year.chart_end(Period::Week, today), CountBasis::All);
        let last = weeks.last().unwrap();
        assert_eq!((last.start, last.manuscript_net, last.days), (day("2025-12-29"), 150, 2));
    }

    #[test]
    fn a_square_deepens_by_thirds_of_its_target() {
        let at = |net| depth(net, 900);
        assert_eq!([-5, 0, 1, 299, 300, 599, 600, 899].map(at), [0, 0, 1, 1, 2, 2, 3, 3]);
        assert_eq!([900, 1799, 1800, 90_000].map(at), [4, 4, 5, 5]);
        assert_eq!([1, 2, 3, 4, 5, 8, 10].map(|n| depth(n, 4)), [1, 2, 3, 4, 4, 5, 5]);
        assert_eq!([1, 2].map(|n| depth(n, 0)), [4, 5], "never a division by nothing");
        assert_eq!(usize::from(depth(i64::MAX, 1)), DEPTHS - 1);
    }

    #[test]
    fn a_day_is_measured_against_its_own_target_or_an_ordinary_day() {
        let basis = CountBasis::NoWhitespace;
        let h = history(&[
            ("2026-01-01", 100, None),
            ("2026-01-02", 500, None),
            ("2026-01-03", 300, Some(200)),
            ("2026-01-04", 300, Some(1000)),
        ]);
        let m = h.measure(basis);
        assert_eq!(m, Measure { targeted: true, usual: 300 });
        let depths: Vec<u8> = h.days().values().map(|t| m.depth(t, basis)).collect();
        assert_eq!(depths, [2, 3, 4, 1], "without a target a day is never shown as having met one");

        let h = history(&[("2026-01-01", 100, None), ("2026-01-02", 500, Some(0)), ("2026-01-03", 1200, None)]);
        let m = h.measure(basis);
        assert_eq!(m, Measure { targeted: false, usual: 600 });
        let depths: Vec<u8> = h.days().values().map(|t| m.depth(t, basis)).collect();
        assert_eq!(depths, [1, 3, 5]);

        let cutting = history(&[("2026-01-01", -900, None), ("2026-01-02", 100, None), ("2026-01-03", 200, None)]);
        assert_eq!(cutting.measure(basis).usual, 150, "the days that added something");
        assert_eq!(WritingHistory::default().measure(basis), Measure { targeted: false, usual: 1 });
    }
}
