//! Moments as files record them: RFC 3339, in UTC, to the second.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// A calendar day.
pub type Day = time::Date;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Timestamp(OffsetDateTime);

impl Timestamp {
    /// Now, to the second.
    pub fn now() -> Timestamp {
        let now = OffsetDateTime::now_utc();
        Timestamp(now.replace_nanosecond(0).expect("0 ns is valid"))
    }

    /// An RFC 3339 date and time with an offset; anything else is refused.
    pub fn parse(s: &str) -> Option<Timestamp> {
        OffsetDateTime::parse(s, &Rfc3339).ok().map(Timestamp)
    }

    /// Seconds since the Unix epoch, in UTC.
    pub fn from_unix(secs: i64) -> Option<Timestamp> {
        OffsetDateTime::from_unix_timestamp(secs).ok().map(Timestamp)
    }

    pub fn datetime(self) -> OffsetDateTime {
        self.0
    }

    /// The calendar day it falls on where the writer is, or in UTC when the
    /// local offset cannot be known.
    pub fn local_date(self) -> Day {
        self.0.to_offset(local_offset()).date()
    }

    /// The writer's calendar day now, and the Unix second it ends at.
    pub fn local_day() -> (Day, i64) {
        let off = local_offset();
        let day = OffsetDateTime::now_utc().to_offset(off).date();
        let ends = day.next_day().map_or(i64::MAX, |d| d.midnight().assume_offset(off).unix_timestamp());
        (day, ends)
    }

    /// As a TOML date-time.
    pub fn to_toml(self) -> toml_edit::Item {
        match toml_edit::Datetime::from_str(&self.to_string()) {
            Ok(dt) => toml_edit::value(dt),
            Err(_) => toml_edit::value(self.to_string()),
        }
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

fn local_offset() -> time::UtcOffset {
    time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC)
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let utc = self.0.to_offset(time::UtcOffset::UTC);
        match utc.format(&Rfc3339) {
            Ok(s) => f.write_str(&s),
            Err(_) => Err(fmt::Error),
        }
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
    fn round_trips_in_utc() {
        let now = Timestamp::now();
        let s = now.to_string();
        assert!(s.ends_with('Z'), "{s}");
        assert_eq!(Timestamp::parse(&s), Some(now));
        // Another offset names the same moment, and is written in UTC.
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
    fn the_local_day_holds_now() {
        let (day, ends) = Timestamp::local_day();
        let now = Timestamp::now();
        assert_eq!(now.local_date(), day);
        assert!(now.datetime().unix_timestamp() < ends && ends - now.datetime().unix_timestamp() <= 25 * 3600);
        assert_eq!(Timestamp::from_unix(ends).unwrap().local_date(), day.next_day().unwrap());
    }
}
