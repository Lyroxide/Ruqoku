//! Moments as files record them: RFC 3339, in UTC, to the second. Only the one
//! a book was begun at keeps the offset of the place, since its number is read
//! from the clock there.

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicI64, Ordering};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;

pub type Day = time::Date;
pub use time::Month;

/// Shifts `(year, month)` by `delta` months, clamping to `0001-01..=9999-12`.
pub fn shift_month(year: i32, month: Month, delta: i32) -> (i32, Month) {
    let total = year as i64 * 12 + (u8::from(month) as i64 - 1) + delta as i64;
    let clamped = total.clamp(12, 9999 * 12 + 11);
    let next_year = (clamped / 12) as i32;
    let next_month = Month::try_from((clamped % 12) as u8 + 1).expect("month in 1..=12");
    (next_year, next_month)
}

/// Monday-first 7-column calendar rows covering every day of `(year, month)`.
pub fn month_grid(year: i32, month: Month) -> Vec<[Option<Day>; 7]> {
    let Ok(first) = Day::from_calendar_date(year, month, 1) else {
        return Vec::new();
    };
    let start_col = first.weekday().number_days_from_monday() as usize;
    let days = month.length(year);
    let mut weeks = Vec::new();
    let mut row = [None; 7];
    let mut col = start_col;
    for d in 1..=days {
        row[col] = Day::from_calendar_date(year, month, d).ok();
        col += 1;
        if col == 7 {
            weeks.push(row);
            row = [None; 7];
            col = 0;
        }
    }
    if col > 0 {
        weeks.push(row);
    }
    weeks
}

const DAY_FMT: &[time::format_description::FormatItem<'static>] = format_description!("[year]-[month]-[day]");

const FILE_FMT: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]_[hour]-[minute]-[second].[subsecond digits:6]Z");

/// A sortable, filename-safe UTC time for events. Several can be recorded
/// in one clock tick, even on different threads.
pub(crate) fn file_stamp() -> String {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let now = (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1000) as i64;
    let next = |last: i64| now.max(last + 1);
    let last = LAST.try_update(Ordering::Relaxed, Ordering::Relaxed, |last| Some(next(last))).unwrap();
    stamp_at(next(last)).expect("current UTC time fits in a file name")
}

fn stamp_at(micros: i64) -> Option<String> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros) * 1000).ok()?.format(FILE_FMT).ok()
}

pub(crate) fn stamp_micros(s: &str) -> Option<i64> {
    let t = time::PrimitiveDateTime::parse(s, FILE_FMT).ok()?.assume_utc();
    Some((t.unix_timestamp_nanos() / 1000) as i64)
}

pub fn format_day(day: Day) -> String {
    day.to_string()
}

pub fn parse_day(s: &str) -> Option<Day> {
    Day::parse(s, DAY_FMT).ok()
}

pub fn day_to_toml(day: Day) -> toml_edit::Item {
    datetime_to_toml(format_day(day))
}

/// Reads a TOML local date (`YYYY-MM-DD`) or a string holding one.
pub fn day_from_toml(item: Option<&toml_edit::Item>) -> Option<Day> {
    let v = item?;
    match v.as_datetime() {
        Some(dt) => parse_day(&dt.to_string()),
        None => parse_day(v.as_str()?),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Timestamp(OffsetDateTime);

impl Timestamp {
    /// Now, to the second.
    pub fn now() -> Timestamp {
        let now = OffsetDateTime::now_utc();
        Timestamp(now.replace_nanosecond(0).expect("0 ns is valid"))
    }

    /// Now, to the second, by the clock where the writer is.
    pub fn here() -> Timestamp {
        Timestamp(Timestamp::now().to_local())
    }

    /// An RFC 3339 date and time with an offset; anything else is refused.
    pub fn parse(s: &str) -> Option<Timestamp> {
        OffsetDateTime::parse(s, &Rfc3339).ok().map(Timestamp)
    }

    pub fn from_unix(secs: i64) -> Option<Timestamp> {
        OffsetDateTime::from_unix_timestamp(secs).ok().map(Timestamp)
    }

    pub fn datetime(self) -> OffsetDateTime {
        self.0
    }

    pub fn at_offset(self, offset: time::UtcOffset) -> OffsetDateTime {
        self.0.checked_to_offset(offset).unwrap_or(self.0)
    }

    pub fn to_local(self) -> OffsetDateTime {
        self.at_offset(local_offset_at(self.0))
    }

    /// The calendar day it falls on where the writer is, or in UTC when the
    /// local offset cannot be known.
    pub fn local_date(self) -> Day {
        self.to_local().date()
    }

    /// The writer's calendar day now, and the Unix second it ends at.
    pub fn local_day() -> (Day, i64) {
        let day = Self::now().local_date();
        let ends = day.next_day().map_or(i64::MAX, |d| local_hour_start(d, 0));
        (day, ends)
    }

    /// The moment in the offset it was made or read with, where `Display` has
    /// it in UTC.
    pub fn with_offset(self) -> String {
        self.0.format(&Rfc3339).unwrap_or_else(|_| self.to_string())
    }

    pub fn to_toml(self) -> toml_edit::Item {
        datetime_to_toml(self.to_string())
    }

    /// As [`Timestamp::to_toml`], keeping the offset.
    pub fn to_toml_with_offset(self) -> toml_edit::Item {
        datetime_to_toml(self.with_offset())
    }

    /// A TOML date-time, or a string holding one. Local date-times and
    /// dates name no moment, so they are not read.
    pub fn from_toml(item: Option<&toml_edit::Item>) -> Option<Timestamp> {
        let v = item?;
        match v.as_datetime() {
            Some(dt) => Self::parse(&dt.to_string()),
            None => Self::parse(v.as_str()?),
        }
    }
}

fn datetime_to_toml(s: String) -> toml_edit::Item {
    match toml_edit::Datetime::from_str(&s) {
        Ok(dt) => toml_edit::value(dt),
        Err(_) => toml_edit::value(s),
    }
}

pub(crate) fn local_offset_at(t: OffsetDateTime) -> time::UtcOffset {
    time::UtcOffset::local_offset_at(t).unwrap_or(time::UtcOffset::UTC)
}

pub(crate) fn local_hour_start(day: Day, hour: u8) -> i64 {
    let wall = day.midnight() + time::Duration::hours(i64::from(hour));
    let before = local_offset_at(wall.assume_utc().saturating_sub(time::Duration::DAY));
    let mut end = wall.assume_offset(before);
    let after = local_offset_at(end);
    if after == before {
        return end.unix_timestamp();
    }
    let mut start = wall.assume_offset(after);
    if local_offset_at(start) == after {
        return start.unix_timestamp();
    }
    while end.unix_timestamp() - start.unix_timestamp() > 1 {
        let mid = start + (end - start) / 2;
        if local_offset_at(mid) == before {
            start = mid;
        } else {
            end = mid;
        }
    }
    end.unix_timestamp()
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let utc = self.at_offset(time::UtcOffset::UTC);
        f.write_str(&utc.format(&Rfc3339).map_err(|_| fmt::Error)?)
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Timestamp::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("not an RFC 3339 time: {s:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_times_are_sortable_and_round_trip() {
        let a = file_stamp();
        let b = file_stamp();
        assert!(a < b);
        assert_eq!(stamp_at(stamp_micros(&a).unwrap()).unwrap(), a);
        assert_eq!(stamp_at(123456).as_deref(), Some("1970-01-01_00-00-00.123456Z"));
        assert!(stamp_micros("../1970-01-01_00-00-00.123456Z").is_none());
    }

    #[test]
    fn round_trips_in_utc() {
        let now = Timestamp::now();
        let s = now.to_string();
        assert!(s.ends_with('Z'), "{s}");
        assert_eq!(Timestamp::parse(&s), Some(now));
        let t = Timestamp::parse("2026-11-11T18:00:00+09:00").unwrap();
        assert_eq!(t.to_string(), "2026-11-11T09:00:00Z");
        assert_eq!(serde_json::to_string(&t).unwrap(), "\"2026-11-11T09:00:00Z\"");
        assert_eq!(serde_json::from_str::<Timestamp>("\"2026-11-11T09:00:00Z\"").unwrap(), t);
        assert!(serde_json::from_str::<Timestamp>("\"yesterday\"").is_err());
    }

    #[test]
    fn toml_values() {
        let t = Timestamp::parse("2026-11-11T09:00:00Z").unwrap();
        let item = t.to_toml();
        assert!(item.as_datetime().is_some());
        assert_eq!(Timestamp::from_toml(Some(&item)), Some(t));
        assert_eq!(Timestamp::from_toml(Some(&toml_edit::value("2026-11-11T09:00:00Z"))), Some(t));
        let local: toml_edit::Datetime = "2026-11-11T09:00:00".parse().unwrap();
        assert_eq!(Timestamp::from_toml(Some(&toml_edit::value(local))), None);
        assert_eq!(Timestamp::from_toml(None), None);
    }

    #[test]
    fn a_moment_can_keep_the_clock_it_was_read_from() {
        let t = Timestamp::parse("2026-12-20T21:21:08+09:00").unwrap();
        let item = t.to_toml_with_offset();
        assert_eq!(item.as_datetime().unwrap().to_string(), "2026-12-20T21:21:08+09:00");
        let read = Timestamp::from_toml(Some(&item)).unwrap();
        assert_eq!((read, read.with_offset()), (t, t.with_offset()));
        assert_eq!(Timestamp::parse("2026-12-20T12:21:08Z").unwrap().with_offset(), "2026-12-20T12:21:08Z");
        let here = Timestamp::here();
        assert_eq!((here.datetime().offset(), here.datetime().nanosecond()), (local_offset_at(here.datetime()), 0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn local_times_follow_the_offset_at_each_instant() {
        // Do not change TZ under the other test threads.
        const ZONE: &str = "EST5EDT,M3.2.0/2,M11.1.0/2";
        if std::env::var("TZ").as_deref() != Ok(ZONE) {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .env("TZ", ZONE)
                .args(["--exact", "timestamp::tests::local_times_follow_the_offset_at_each_instant"])
                .output()
                .unwrap();
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
            return;
        }
        let at = |s| Timestamp::parse(s).unwrap().to_local();
        assert_eq!(at("2026-01-15T04:30:00Z").day(), 14);
        assert_eq!(at("2026-07-15T04:30:00Z").day(), 15);
        let spring = parse_day("2026-03-08").unwrap();
        let fall = parse_day("2026-11-01").unwrap();
        assert_eq!(local_hour_start(spring, 2), local_hour_start(spring, 3));
        assert_eq!(local_hour_start(spring, 4) - local_hour_start(spring, 0), 3 * 3600);
        assert_eq!(local_hour_start(fall, 1) - local_hour_start(fall, 0), 3600);
        assert_eq!(local_hour_start(fall, 4) - local_hour_start(fall, 0), 5 * 3600);
    }

    #[test]
    fn the_local_day_holds_now() {
        let (day, ends) = Timestamp::local_day();
        let now = Timestamp::now();
        assert_eq!(now.local_date(), day);
        assert!(now.datetime().unix_timestamp() < ends && ends - now.datetime().unix_timestamp() <= 25 * 3600);
        assert_eq!(Timestamp::from_unix(ends).unwrap().local_date(), day.next_day().unwrap());
    }

    #[test]
    fn day_toml_round_trip() {
        let day = Day::from_calendar_date(2027, time::Month::March, 31).unwrap();
        assert_eq!(format_day(day), "2027-03-31");
        for year in [-12, 0, 1, 9999] {
            let date = Day::from_calendar_date(year, Month::January, 5).unwrap();
            assert_eq!(parse_day(&format_day(date)), Some(date));
        }
        assert_eq!(parse_day("2027-03-31"), Some(day));
        assert_eq!(parse_day("2027-02-29"), None);
        assert_eq!(parse_day("2027/03/31"), None);
        let item = day_to_toml(day);
        let dt = item.as_datetime().unwrap();
        assert!(dt.date.is_some() && dt.time.is_none() && dt.offset.is_none());
        assert_eq!(day_from_toml(Some(&item)), Some(day));
        assert_eq!(day_from_toml(Some(&toml_edit::value("2027-03-31"))), Some(day));
        let full: toml_edit::Datetime = "2027-03-31T09:00:00Z".parse().unwrap();
        assert_eq!(day_from_toml(Some(&toml_edit::value(full))), None);
        assert_eq!(day_from_toml(None), None);
    }

    #[test]
    fn shift_month_handles_year_boundaries_and_clamping() {
        assert_eq!(shift_month(2026, Month::January, -1), (2025, Month::December));
        assert_eq!(shift_month(2026, Month::December, 1), (2027, Month::January));
        assert_eq!(shift_month(2026, Month::March, 14), (2027, Month::May));
        assert_eq!(shift_month(2026, Month::March, -15), (2024, Month::December));
        assert_eq!(shift_month(1, Month::January, -1), (1, Month::January));
        assert_eq!(shift_month(9999, Month::December, 1), (9999, Month::December));
    }

    #[test]
    fn month_grid_covers_every_day_monday_first() {
        let grid = month_grid(2024, Month::February);
        assert_eq!(grid.len(), 5);
        assert_eq!(grid[0][0], None);
        assert_eq!(grid[0][2], None);
        assert_eq!(grid[0][3], Day::from_calendar_date(2024, Month::February, 1).ok());
        let days: Vec<Day> = grid.iter().flatten().copied().flatten().collect();
        assert_eq!(days.len(), 29);
        assert_eq!(days.last().copied(), Day::from_calendar_date(2024, Month::February, 29).ok());

        let june = month_grid(2026, Month::June);
        assert_eq!(june[0][0], Day::from_calendar_date(2026, Month::June, 1).ok());
        assert_eq!(june.iter().flatten().flatten().count(), 30);
    }
}
