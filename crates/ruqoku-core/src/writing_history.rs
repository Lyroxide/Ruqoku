//! Writing history (TG-11–TG-14, TG-17, §19.6): the segments a project keeps
//! in `history/YYYY-MM.jsonl`, and the days, streaks and chart the Writing
//! history window shows from them.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::count::CountBasis;
use crate::fsx;
use crate::save_queue::WriteError;
use crate::targets::{DualCount, DualUnsigned, Weekday, WeekdaySet};
use crate::timestamp::{self, Day, Timestamp};

/// The project folder holding one history file per month (§19.2).
pub const DIR: &str = "history";

/// One line of a history file: the part of one session within one history
/// day (TG-12). Figures are `[excluding, including whitespace]` (TG-17).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub session: String,
    #[serde(with = "day_text")]
    pub day: Day,
    pub start: Timestamp,
    pub end: Timestamp,
    pub active_s: u64,
    pub manuscript_net: DualCount,
    pub other_net: DualCount,
    pub added: DualUnsigned,
    pub deleted: DualUnsigned,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manuscript_total: Option<DualUnsigned>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_target: Option<usize>,
}

mod day_text {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::timestamp::{self, Day};

    pub fn serialize<S: Serializer>(day: &Day, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&timestamp::format_day(*day))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Day, D::Error> {
        let s = String::deserialize(d)?;
        timestamp::parse_day(&s).ok_or_else(|| serde::de::Error::custom(format!("not a YYYY-MM-DD day: {s:?}")))
    }
}

/// The file a segment of `day` goes in, named for its month.
pub fn file_name(day: Day) -> String {
    format!("{:04}-{:02}.jsonl", day.year(), u8::from(day.month()))
}

/// Appends `segment` to its month's file with one write call, flushed
/// (§19.6). A final line a crash left incomplete or not valid JSON is cut off
/// first. A history folder or file that is a link is not written through (SP-6).
/// Appends run one at a time, so two never write at the same end of a file.
pub fn append(root: &Path, segment: &Segment) -> Result<(), WriteError> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = root.join(DIR);
    let path = dir.join(file_name(segment.day));
    if fsx::is_redirection(&dir) || fsx::is_redirection(&path) {
        return Err(WriteError::Redirected);
    }
    fsx::create_dir_durable(&dir)?;
    let mut line = serde_json::to_vec(segment).map_err(io::Error::from)?;
    line.push(b'\n');
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    let len = file.metadata()?.len();
    let complete = complete_len(&mut file)?;
    if complete < len {
        file.set_len(complete)?;
    }
    file.seek(SeekFrom::Start(complete))?;
    file.write_all(&line)?;
    Ok(file.sync_data()?)
}

/// The length of the file without a final line that is incomplete or not
/// valid JSON.
fn complete_len(file: &mut File) -> io::Result<u64> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let (body, ended) = bytes.strip_suffix(b"\n").map_or((&bytes[..], false), |b| (b, true));
    let start = body.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let whole = ended
        && std::str::from_utf8(&body[start..]).is_ok_and(|l| serde_json::from_str::<IgnoredAny>(l).is_ok());
    Ok(if whole { bytes.len() } else { start } as u64)
}

/// Every segment in the project's history files, keeping the latest line of
/// each session and day (§19.6). A final line without its line break is a
/// crashed append and is ignored; other lines that cannot be read are skipped
/// and logged. A history folder or file that is a link is not read (SP-6).
pub fn read(root: &Path) -> Vec<Segment> {
    let dir = root.join(DIR);
    if fsx::is_redirection(&dir) {
        return Vec::new();
    }
    let mut files: Vec<_> = match fs::read_dir(&dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl") && !fsx::is_redirection(p))
            .collect(),
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(error = %e, "could not read the writing history");
            }
            return Vec::new();
        }
    };
    files.sort();
    let mut lines = Vec::new();
    for path in files {
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(file = %path.display(), error = %e, "could not read a writing history file");
                continue;
            }
        };
        let complete = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        for (n, line) in bytes[..complete].split(|&b| b == b'\n').enumerate() {
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            match serde_json::from_slice::<Segment>(line) {
                Ok(s) => lines.push(s),
                Err(e) => {
                    tracing::warn!(file = %path.display(), line = n + 1, error = %e, "skipped a writing history line");
                }
            }
        }
    }
    latest(lines)
}

/// Keeps the last of the segments sharing a session and day, which
/// supersedes the earlier ones (§19.6), in the order each first appeared.
pub fn latest(segments: impl IntoIterator<Item = Segment>) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut at: HashMap<(String, Day), usize> = HashMap::new();
    for s in segments {
        match at.entry((s.session.clone(), s.day)) {
            Entry::Occupied(e) => out[*e.get()] = s,
            Entry::Vacant(e) => {
                e.insert(out.len());
                out.push(s);
            }
        }
    }
    out
}

/// One day of the history (TG-13).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DayTotals {
    pub manuscript_net: DualCount,
    pub other_net: DualCount,
    pub added: DualUnsigned,
    pub deleted: DualUnsigned,
    pub active_secs: u64,
    /// The target of the day's latest segment: the target as it stood that day.
    pub target: Option<usize>,
}

impl DayTotals {
    /// Whether the writer wrote anything that day: a writing day for streaks
    /// and averages.
    pub fn wrote(&self, basis: CountBasis) -> bool {
        self.added.primary(basis) > 0
    }

    /// Whether the day's manuscript net reached its target, when it had one.
    pub fn target_met(&self, basis: CountBasis) -> Option<bool> {
        let target = self.target.filter(|&t| t > 0)?;
        Some(self.manuscript_net.primary(basis) >= target as i64)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Streaks {
    pub current: usize,
    pub longest: usize,
}

/// Means over the days the writer wrote on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Averages {
    pub manuscript_net: i64,
    pub active_secs: u64,
}

/// What the chart adds up per bar (TG-13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    pub const ALL: [Period; 3] = [Period::Day, Period::Week, Period::Month];

    /// How many bars the chart shows: 30 days, 26 weeks or 12 months.
    pub fn span(self) -> usize {
        match self {
            Period::Day => 30,
            Period::Week => 26,
            Period::Month => 12,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Period::Day => "history.period_day",
            Period::Week => "history.period_week",
            Period::Month => "history.period_month",
        }
    }

    /// The first day of the period holding `day`. Weeks start on Monday.
    pub fn start_of(self, day: Day) -> Day {
        match self {
            Period::Day => day,
            Period::Week => {
                let back = i64::from(day.weekday().number_days_from_monday());
                day.checked_sub(time::Duration::days(back)).unwrap_or(day)
            }
            Period::Month => day.replace_day(1).expect("every month has a first day"),
        }
    }

    fn previous(self, start: Day) -> Option<Day> {
        match self {
            Period::Day => start.previous_day(),
            Period::Week => start.checked_sub(time::Duration::days(7)),
            Period::Month => start.previous_day().map(|d| Period::Month.start_of(d)),
        }
    }
}

/// How many weeks the calendar heat map shows: this one and a year before it.
pub const CALENDAR_WEEKS: usize = 53;

/// The calendar heat map's weeks, oldest first, each Monday to Sunday,
/// ending with the week of `today`. Days after `today` are `None` (TG-13).
pub fn calendar(today: Day) -> Vec<[Option<Day>; 7]> {
    let back = time::Duration::weeks(CALENDAR_WEEKS as i64 - 1);
    let mut day = Some(Period::Week.start_of(today).checked_sub(back).unwrap_or(today));
    (0..CALENDAR_WEEKS)
        .map(|_| {
            std::array::from_fn(|_| {
                let d = day.filter(|d| *d <= today);
                day = day.and_then(|d| d.next_day());
                d
            })
        })
        .collect()
}

/// One bar of the chart: a period's days added up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bucket {
    pub start: Day,
    pub manuscript_net: i64,
    /// How many of its days had a target, and how many of those met it.
    pub targeted: usize,
    pub met: usize,
}

impl Bucket {
    /// Every day in it that had a target met it.
    pub fn met_all(&self) -> bool {
        self.targeted > 0 && self.met == self.targeted
    }
}

/// The history by day, built from segments (TG-13).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WritingHistory {
    days: BTreeMap<Day, DayTotals>,
}

impl WritingHistory {
    /// Adds up `segments` by day, the latest line of each session and day
    /// standing for it.
    pub fn new(segments: impl IntoIterator<Item = Segment>) -> Self {
        let mut segments = latest(segments);
        segments.sort_by_key(|s| s.end);
        let mut days: BTreeMap<Day, DayTotals> = BTreeMap::new();
        for s in segments {
            let d = days.entry(s.day).or_default();
            d.manuscript_net.add(s.manuscript_net);
            d.other_net.add(s.other_net);
            d.added.add(s.added);
            d.deleted.add(s.deleted);
            d.active_secs += s.active_s;
            d.target = s.day_target;
        }
        WritingHistory { days }
    }

    pub fn days(&self) -> &BTreeMap<Day, DayTotals> {
        &self.days
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty()
    }

    /// Runs of writing days up to `today`. A day outside `writing_days`
    /// neither breaks a run nor counts toward it unless the writer wrote on
    /// it, and today does not break the current run before anything is written.
    pub fn streaks(&self, basis: CountBasis, writing_days: WeekdaySet, today: Day) -> Streaks {
        let mut s = Streaks::default();
        let Some((&first, _)) = self.days.first_key_value() else { return s };
        let mut day = Some(first);
        while let Some(d) = day
            && d <= today
        {
            if self.days.get(&d).is_some_and(|t| t.wrote(basis)) {
                s.current += 1;
                s.longest = s.longest.max(s.current);
            } else if d != today && writing_days.contains(Weekday::from_time(d.weekday())) {
                s.current = 0;
            }
            day = d.next_day();
        }
        s
    }

    /// The manuscript net and active time per writing day, if there was one.
    pub fn averages(&self, basis: CountBasis) -> Option<Averages> {
        let written: Vec<&DayTotals> = self.days.values().filter(|t| t.wrote(basis)).collect();
        if written.is_empty() {
            return None;
        }
        let n = written.len() as f64;
        let net: i64 = written.iter().map(|t| t.manuscript_net.primary(basis)).sum();
        let active: u64 = written.iter().map(|t| t.active_secs).sum();
        Some(Averages {
            manuscript_net: (net as f64 / n).round() as i64,
            active_secs: (active as f64 / n).round() as u64,
        })
    }

    /// The chart's bars for `period`, oldest first, the last one holding `end`.
    pub fn buckets(&self, period: Period, end: Day, basis: CountBasis) -> Vec<Bucket> {
        let mut starts = Vec::with_capacity(period.span());
        let mut start = Some(period.start_of(end));
        while let Some(s) = start
            && starts.len() < period.span()
        {
            starts.push(s);
            start = period.previous(s);
        }
        starts.reverse();
        let ends = starts.iter().skip(1).map(|s| s.previous_day().unwrap_or(*s)).chain([end]);
        starts
            .iter()
            .zip(ends)
            .map(|(&start, last)| {
                let mut b = Bucket { start, manuscript_net: 0, targeted: 0, met: 0 };
                for t in self.days.range(start..=last).map(|(_, t)| t) {
                    b.manuscript_net += t.manuscript_net.primary(basis);
                    if let Some(met) = t.target_met(basis) {
                        b.targeted += 1;
                        b.met += usize::from(met);
                    }
                }
                b
            })
            .collect()
    }

    /// One row per day, oldest first, in `basis` (TG-13).
    pub fn csv(&self, basis: CountBasis) -> String {
        let mut out =
            String::from("date,manuscript_net,outside_net,added,deleted,active_minutes,day_target,target_met\n");
        for (day, t) in &self.days {
            let target = t.target.filter(|&n| n > 0).map(|n| n.to_string()).unwrap_or_default();
            let met = t.target_met(basis).map(|m| m.to_string()).unwrap_or_default();
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{target},{met}",
                timestamp::format_day(*day),
                t.manuscript_net.primary(basis),
                t.other_net.primary(basis),
                t.added.primary(basis),
                t.deleted.primary(basis),
                t.active_secs / 60,
            );
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"{"session":"01JCH0…","day":"2026-11-11","start":"2026-11-11T12:02:10Z","end":"2026-11-11T14:40:55Z","active_s":5820,"manuscript_net":[1204,1260],"other_net":[310,322],"added":[1630,1702],"deleted":[426,442],"manuscript_total":[48220,50114],"day_target":2000}"#;

    fn day(s: &str) -> Day {
        timestamp::parse_day(s).unwrap()
    }

    fn at(s: &str) -> Timestamp {
        Timestamp::parse(s).unwrap()
    }

    fn pair(n: i64) -> DualCount {
        DualCount { no_whitespace: n, all: n + 1 }
    }

    fn upair(n: usize) -> DualUnsigned {
        DualUnsigned { no_whitespace: n, all: n + 1 }
    }

    /// A segment of `session` on `d` that wrote `added`, ended `net` and had `target`.
    fn seg(session: &str, d: &str, added: usize, net: i64, target: Option<usize>) -> Segment {
        let deleted = (added as i64 - net).max(0) as usize;
        Segment {
            session: session.into(),
            day: day(d),
            start: at(&format!("{d}T10:00:00Z")),
            end: at(&format!("{d}T11:00:00Z")),
            active_s: 600,
            manuscript_net: pair(net),
            other_net: DualCount::ZERO,
            added: if added == 0 { DualUnsigned::ZERO } else { upair(added) },
            deleted: DualUnsigned { no_whitespace: deleted, all: deleted },
            manuscript_total: None,
            day_target: target,
        }
    }

    fn file(root: &Path, d: &str) -> String {
        fs::read_to_string(root.join(DIR).join(file_name(day(d)))).unwrap()
    }

    #[test]
    fn the_spec_line_reads_and_writes_back_unchanged() {
        let s: Segment = serde_json::from_str(EXAMPLE).unwrap();
        assert_eq!(s.session, "01JCH0…");
        assert_eq!(s.day, day("2026-11-11"));
        assert_eq!(s.start, at("2026-11-11T12:02:10Z"));
        assert_eq!(s.active_s, 5820);
        assert_eq!(s.manuscript_net, DualCount { no_whitespace: 1204, all: 1260 });
        assert_eq!(s.deleted, DualUnsigned { no_whitespace: 426, all: 442 });
        assert_eq!(s.manuscript_total, Some(DualUnsigned { no_whitespace: 48220, all: 50114 }));
        assert_eq!(s.day_target, Some(2000));
        assert_eq!(serde_json::to_string(&s).unwrap(), EXAMPLE);

        let later = EXAMPLE.replacen('{', r#"{"mood":"good","#, 1);
        assert_eq!(serde_json::from_str::<Segment>(&later).unwrap(), s, "unknown fields are ignored");
        let bare = r#"{"session":"s","day":"2026-11-11","start":"2026-11-11T12:02:10Z","end":"2026-11-11T12:02:10Z","active_s":0,"manuscript_net":[1,1],"other_net":[0,0],"added":[1,1],"deleted":[0,0]}"#;
        let s: Segment = serde_json::from_str(bare).unwrap();
        assert_eq!((s.manuscript_total, s.day_target), (None, None));
        assert_eq!(serde_json::to_string(&s).unwrap(), bare, "absent figures stay absent");
        assert_eq!(file_name(day("2026-01-31")), "2026-01.jsonl");
    }

    #[test]
    fn a_crashed_final_line_is_ignored_and_cut_off_by_the_next_append() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        assert_eq!(read(root), Vec::new(), "no history folder yet");

        let a = seg("s1", "2026-11-11", 100, 80, None);
        append(root, &a).unwrap();
        let path = root.join(DIR).join("2026-11.jsonl");
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(br#"{"session":"s2","day":"2026-11-11","start":"#).unwrap();
        drop(f);
        assert_eq!(read(root), vec![a.clone()]);

        let bad_day = EXAMPLE.replace(r#""day":"2026-11-11""#, r#""day":"11/11""#);
        let b = seg("s3", "2026-11-11", 5, 5, Some(10));
        append(root, &b).unwrap();
        let lines = |s: &Segment| serde_json::to_string(s).unwrap() + "\n";
        assert_eq!(file(root, "2026-11-11"), lines(&a) + &lines(&b), "the torn line is gone");

        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(format!("not json\n{bad_day}\n").as_bytes()).unwrap();
        drop(f);
        let c = seg("s4", "2026-11-12", 7, 7, None);
        append(root, &c).unwrap();
        assert_eq!(read(root), vec![a, b, c], "unreadable complete lines are skipped, not cut");
    }

    #[test]
    fn a_final_line_that_is_not_json_is_cut_off_even_with_its_line_break() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        let a = seg("s1", "2026-11-11", 100, 80, None);
        append(root, &a).unwrap();
        let path = root.join(DIR).join("2026-11.jsonl");
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"session\":\"s2\",\"day\":\n").unwrap();
        drop(f);
        assert_eq!(read(root), vec![a.clone()]);

        let b = seg("s3", "2026-11-11", 5, 5, None);
        append(root, &b).unwrap();
        let lines = |s: &Segment| serde_json::to_string(s).unwrap() + "\n";
        assert_eq!(file(root, "2026-11-11"), lines(&a) + &lines(&b));

        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"session\":\"\xff\"}\n").unwrap();
        drop(f);
        let c = seg("s4", "2026-11-11", 3, 3, None);
        append(root, &c).unwrap();
        assert_eq!(file(root, "2026-11-11"), lines(&a) + &lines(&b) + &lines(&c), "JSON is UTF-8");
    }

    #[test]
    fn appends_at_the_same_time_keep_every_line() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        std::thread::scope(|s| {
            for t in 0..8 {
                s.spawn(move || {
                    for i in 0..25 {
                        append(root, &seg(&format!("s{t}-{i}"), "2026-11-11", 1, 1, None)).unwrap();
                    }
                });
            }
        });
        assert_eq!(read(root).len(), 200);
    }

    #[cfg(unix)]
    #[test]
    fn history_never_follows_a_link_out_of_the_project() {
        use std::os::unix::fs::symlink;

        let outside = tempfile::TempDir::new().unwrap();
        let theirs = seg("x", "2026-11-11", 9, 9, None);
        let mut held = serde_json::to_vec(&theirs).unwrap();
        held.extend_from_slice(b"\n{\"session\":");
        fs::write(outside.path().join("2026-11.jsonl"), &held).unwrap();
        let s = seg("s1", "2026-11-11", 5, 5, None);

        let linked_folder = tempfile::TempDir::new().unwrap();
        symlink(outside.path(), linked_folder.path().join(DIR)).unwrap();
        let linked_file = tempfile::TempDir::new().unwrap();
        fs::create_dir(linked_file.path().join(DIR)).unwrap();
        symlink(outside.path().join("2026-11.jsonl"), linked_file.path().join(DIR).join("2026-11.jsonl")).unwrap();
        for root in [linked_folder.path(), linked_file.path()] {
            assert_eq!(append(root, &s), Err(WriteError::Redirected));
            assert_eq!(read(root), Vec::new());
        }
        assert_eq!(fs::read(outside.path().join("2026-11.jsonl")).unwrap(), held, "the file outside is untouched");
    }

    #[test]
    fn a_later_line_of_the_same_session_and_day_supersedes() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path();
        let early = seg("s1", "2026-10-31", 10, 10, Some(500));
        let mut other = seg("s2", "2026-10-31", 5, 5, None);
        other.end = at("2026-10-31T13:00:00Z");
        let next_day = seg("s1", "2026-11-01", 7, 7, None);
        let mut late = seg("s1", "2026-10-31", 30, 25, Some(500));
        late.end = at("2026-10-31T12:00:00Z");
        for s in [&early, &other, &next_day, &late] {
            append(root, s).unwrap();
        }
        assert!(root.join(DIR).join("2026-10.jsonl").is_file());
        assert!(root.join(DIR).join("2026-11.jsonl").is_file());
        assert_eq!(read(root), vec![late.clone(), other.clone(), next_day.clone()]);

        let h = WritingHistory::new(read(root));
        let d = h.days()[&day("2026-10-31")];
        assert_eq!(d.manuscript_net, DualCount { no_whitespace: 30, all: 32 });
        assert_eq!(d.added, DualUnsigned { no_whitespace: 35, all: 37 });
        assert_eq!(d.active_secs, 1200);
        assert_eq!(d.target, None, "the day's latest segment had no target");
        assert_eq!(h.days()[&day("2026-11-01")].manuscript_net.no_whitespace, 7);
    }

    /// Writing days Monday to Saturday; 2026-11-01 and 2026-11-08 are Sundays.
    fn fixture(sunday: bool) -> WritingHistory {
        let mut segs = vec![
            seg("a", "2026-10-30", 20, 20, Some(10)),
            seg("a", "2026-10-31", 40, 30, None),
            seg("b", "2026-11-02", 100, 80, Some(50)),
            seg("b", "2026-11-03", 70, 60, Some(100)),
            seg("c", "2026-11-04", 0, -15, Some(100)),
            seg("c", "2026-11-05", 9, 9, None),
        ];
        if sunday {
            segs.push(seg("d", "2026-11-01", 3, 3, None));
        }
        WritingHistory::new(segs)
    }

    #[test]
    fn streaks_count_writing_days_and_skip_days_off() {
        let mon_to_sat = WeekdaySet::ALL.with(Weekday::Sun, false);
        let basis = CountBasis::NoWhitespace;
        let h = fixture(false);
        assert_eq!(
            h.streaks(basis, mon_to_sat, day("2026-11-06")),
            Streaks { current: 1, longest: 4 },
            "Sunday off joins Saturday to Monday; a day of deleting only ends a run; today is not over yet"
        );
        assert_eq!(h.streaks(basis, mon_to_sat, day("2026-11-07")), Streaks { current: 0, longest: 4 });
        assert_eq!(h.streaks(basis, WeekdaySet::ALL, day("2026-11-06")), Streaks { current: 1, longest: 2 });
        assert_eq!(
            fixture(true).streaks(basis, mon_to_sat, day("2026-11-06")).longest,
            5,
            "a day off written on counts"
        );
        assert_eq!(WritingHistory::default().streaks(basis, WeekdaySet::ALL, day("2026-11-06")), Streaks::default());

        let avg = h.averages(basis).unwrap();
        assert_eq!(avg, Averages { manuscript_net: 40, active_secs: 600 }, "(20+30+80+60+9)/5");
        assert_eq!(h.averages(CountBasis::All).unwrap().manuscript_net, 41);
        assert_eq!(WritingHistory::default().averages(basis), None);
    }

    #[test]
    fn buckets_add_up_days_weeks_and_months() {
        let h = fixture(false);
        let basis = CountBasis::NoWhitespace;
        let end = day("2026-11-07");

        let days = h.buckets(Period::Day, end, basis);
        assert_eq!(days.len(), 30);
        assert_eq!((days[0].start, days[29].start), (day("2026-10-09"), end));
        let nov2 = days.iter().find(|b| b.start == day("2026-11-02")).unwrap();
        assert_eq!((nov2.manuscript_net, nov2.targeted, nov2.met, nov2.met_all()), (80, 1, 1, true));
        let nov4 = days.iter().find(|b| b.start == day("2026-11-04")).unwrap();
        assert_eq!((nov4.manuscript_net, nov4.met_all()), (-15, false));

        let weeks = h.buckets(Period::Week, end, basis);
        assert_eq!(weeks.len(), 26);
        let [.., prev, last] = weeks.as_slice() else { unreachable!() };
        assert_eq!((last.start, last.manuscript_net, last.targeted, last.met), (day("2026-11-02"), 134, 3, 1));
        assert_eq!((prev.start, prev.manuscript_net, prev.met_all()), (day("2026-10-26"), 50, true));
        assert_eq!(weeks[0].start, day("2026-05-11"));

        let months = h.buckets(Period::Month, end, basis);
        assert_eq!(months.len(), 12);
        let [.., oct, nov] = months.as_slice() else { unreachable!() };
        assert_eq!((oct.start, oct.manuscript_net), (day("2026-10-01"), 50));
        assert_eq!((nov.start, nov.manuscript_net), (day("2026-11-01"), 134));
        assert_eq!(months[0].start, day("2025-12-01"));

        let all = h.buckets(Period::Week, end, CountBasis::All);
        assert_eq!(all[25].manuscript_net, 134 + 4, "each day reads its figures in the basis asked for");
    }

    #[test]
    fn the_calendar_ends_with_the_week_of_today() {
        let weeks = calendar(day("2026-11-11"));
        assert_eq!(weeks.len(), CALENDAR_WEEKS);
        assert_eq!(weeks[0][0], Some(day("2025-11-10")), "the Monday 52 weeks before this week's");
        assert_eq!(weeks[52][0], Some(day("2026-11-09")));
        assert_eq!(weeks[52][2], Some(day("2026-11-11")));
        assert_eq!(weeks[52][3], None, "tomorrow is not shown");
        assert!(weeks.windows(2).all(|w| w[1][0] == w[0][6].and_then(|d| d.next_day())));
    }

    #[test]
    fn csv_lists_days_oldest_first_in_the_primary_count() {
        let mut met_in_all_only = seg("a", "2026-11-02", 100, 80, Some(81));
        met_in_all_only.active_s = 5820;
        met_in_all_only.other_net = DualCount { no_whitespace: -3, all: -4 };
        let h = WritingHistory::new([seg("b", "2026-11-03", 5, 5, None), met_in_all_only]);
        assert_eq!(
            h.csv(CountBasis::NoWhitespace),
            "date,manuscript_net,outside_net,added,deleted,active_minutes,day_target,target_met\n\
             2026-11-02,80,-3,100,20,97,81,false\n\
             2026-11-03,5,0,5,0,10,,\n"
        );
        assert!(h.csv(CountBasis::All).contains("2026-11-02,81,-4,101,20,97,81,true\n"));
        assert_eq!(WritingHistory::default().csv(CountBasis::All).lines().count(), 1);
    }
}
