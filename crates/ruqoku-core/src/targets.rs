//! Targets, live session ledger and statistics.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::buffer::{Cause, Delta};
use crate::count::{CountBasis, Counts};
use crate::edit::Change;
use crate::project::ItemId;
use crate::text;
use crate::timestamp::{self, Day, Timestamp};
use crate::writing_history::Segment;

/// Active writing time counts gaps up to two minutes between edits.
pub const ACTIVE_IDLE_SECS: i64 = 120;

/// Per-document character target and optional upper limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentTarget {
    chars: NonZeroUsize,
    max_chars: Option<NonZeroUsize>,
}

impl DocumentTarget {
    /// Returns `None` when `chars` is zero; drops `max_chars` when it is below `chars`.
    pub fn new(chars: usize, max_chars: Option<usize>) -> Option<Self> {
        let chars = NonZeroUsize::new(chars)?;
        let max_chars = max_chars.filter(|&m| m >= chars.get()).and_then(NonZeroUsize::new);
        Some(DocumentTarget { chars, max_chars })
    }

    pub fn chars(self) -> usize {
        self.chars.get()
    }

    pub fn max_chars(self) -> Option<usize> {
        self.max_chars.map(NonZeroUsize::get)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ];

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }

    pub fn toml_name(self) -> &'static str {
        match self {
            Weekday::Mon => "mon",
            Weekday::Tue => "tue",
            Weekday::Wed => "wed",
            Weekday::Thu => "thu",
            Weekday::Fri => "fri",
            Weekday::Sat => "sat",
            Weekday::Sun => "sun",
        }
    }

    pub fn from_toml_name(s: &str) -> Option<Self> {
        match s {
            "mon" => Some(Weekday::Mon),
            "tue" => Some(Weekday::Tue),
            "wed" => Some(Weekday::Wed),
            "thu" => Some(Weekday::Thu),
            "fri" => Some(Weekday::Fri),
            "sat" => Some(Weekday::Sat),
            "sun" => Some(Weekday::Sun),
            _ => None,
        }
    }

    pub fn from_time(w: time::Weekday) -> Self {
        match w {
            time::Weekday::Monday => Weekday::Mon,
            time::Weekday::Tuesday => Weekday::Tue,
            time::Weekday::Wednesday => Weekday::Wed,
            time::Weekday::Thursday => Weekday::Thu,
            time::Weekday::Friday => Weekday::Fri,
            time::Weekday::Saturday => Weekday::Sat,
            time::Weekday::Sunday => Weekday::Sun,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Weekday::Mon => "weekday.mon",
            Weekday::Tue => "weekday.tue",
            Weekday::Wed => "weekday.wed",
            Weekday::Thu => "weekday.thu",
            Weekday::Fri => "weekday.fri",
            Weekday::Sat => "weekday.sat",
            Weekday::Sun => "weekday.sun",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WeekdaySet(u8);

impl Default for WeekdaySet {
    fn default() -> Self {
        Self::ALL
    }
}

impl WeekdaySet {
    pub const EMPTY: Self = WeekdaySet(0);
    pub const ALL: Self = WeekdaySet(0b0111_1111);

    pub const fn contains(self, day: Weekday) -> bool {
        (self.0 & day.bit()) != 0
    }

    pub const fn with(self, day: Weekday, on: bool) -> Self {
        if on { WeekdaySet(self.0 | day.bit()) } else { WeekdaySet(self.0 & !day.bit()) }
    }

    pub fn toggle(&mut self, day: Weekday) {
        self.0 ^= day.bit();
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Weekday> {
        Weekday::ALL.into_iter().filter(move |&d| self.contains(d))
    }

    pub fn from_toml_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut set = Self::EMPTY;
        for name in names {
            if let Some(day) = Weekday::from_toml_name(name) {
                set = set.with(day, true);
            }
        }
        set
    }

    pub fn to_toml_names(self) -> Vec<&'static str> {
        self.iter().map(Weekday::toml_name).collect()
    }
}

/// Session target configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionTarget {
    Fixed(NonZeroUsize),
    Daily,
}

impl SessionTarget {
    pub fn fixed(chars: usize) -> Option<Self> {
        NonZeroUsize::new(chars).map(SessionTarget::Fixed)
    }
}

/// Project-wide manuscript and session targets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectTargets {
    pub manuscript: Option<NonZeroUsize>,
    pub deadline: Option<Day>,
    pub writing_days: WeekdaySet,
    pub session: Option<SessionTarget>,
}

impl Default for ProjectTargets {
    fn default() -> Self {
        ProjectTargets { manuscript: None, deadline: None, writing_days: WeekdaySet::ALL, session: None }
    }
}

impl ProjectTargets {
    /// Writing days in `today..=deadline`, or `None` when no deadline is set or it has passed.
    pub fn remaining_writing_days(&self, today: Day) -> Option<usize> {
        let deadline = self.deadline?;
        if today > deadline {
            return None;
        }
        let total_days = (deadline.to_julian_day() - today.to_julian_day() + 1) as usize;
        let full_weeks = total_days / 7;
        let rem = total_days % 7;
        let mut count = full_weeks * (self.writing_days.0.count_ones() as usize);
        let mut w = today.weekday();
        for _ in 0..rem {
            if self.writing_days.contains(Weekday::from_time(w)) {
                count += 1;
            }
            w = w.next();
        }
        Some(count)
    }

    /// Daily characters needed to meet the manuscript target by the deadline.
    pub fn daily_needed(&self, manuscript_current: usize, today: Day) -> Option<usize> {
        let goal = self.manuscript?.get();
        let days = self.remaining_writing_days(today)?;
        if manuscript_current >= goal {
            Some(0)
        } else if days > 0 {
            Some((goal - manuscript_current).div_ceil(days))
        } else {
            None
        }
    }

    /// Effective session target in characters, resolving `Daily` against the deadline.
    pub fn effective_session(&self, manuscript_current: usize, today: Day) -> Option<usize> {
        match self.session? {
            SessionTarget::Fixed(n) => Some(n.get()),
            SessionTarget::Daily => self.daily_needed(manuscript_current, today),
        }
    }
}

/// Progress state of a target bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TargetStatus {
    Progress { ratio: f32, percent: u32 },
    Met { percent: u32 },
    Over { percent: u32, max: usize },
}

impl TargetStatus {
    /// The percentage never rounds up to 100 before the target is met,
    /// and never down to 0 once a draft is begun, so a started document
    /// never reads as an untouched one.
    pub fn progress(current: usize, target: usize, max: Option<usize>) -> TargetStatus {
        if current < target {
            let denom = target.max(1);
            let percent = ((current as u128 * 100) / denom as u128).clamp(u128::from(current > 0), 99) as u32;
            let ratio = (current as f32 / denom as f32).clamp(0.0, 1.0);
            return TargetStatus::Progress { ratio, percent };
        }
        let percent = if target == 0 {
            100
        } else {
            ((current as u128 * 100) / target as u128).min(u32::MAX as u128) as u32
        };
        if let Some(max) = max
            && current > max
        {
            TargetStatus::Over { percent, max }
        } else {
            TargetStatus::Met { percent }
        }
    }

    pub fn percent(self) -> u32 {
        match self {
            TargetStatus::Progress { percent, .. }
            | TargetStatus::Met { percent }
            | TargetStatus::Over { percent, .. } => percent,
        }
    }
}

/// Signed count in both count bases, stored as
/// `[excluding whitespace, including whitespace]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "[i64; 2]", into = "[i64; 2]")]
pub struct DualCount {
    pub no_whitespace: i64,
    pub all: i64,
}

impl DualCount {
    pub const ZERO: Self = DualCount { no_whitespace: 0, all: 0 };

    pub fn primary(self, basis: CountBasis) -> i64 {
        match basis {
            CountBasis::NoWhitespace => self.no_whitespace,
            CountBasis::All => self.all,
        }
    }

    pub fn add(&mut self, other: DualCount) {
        self.no_whitespace += other.no_whitespace;
        self.all += other.all;
    }

    pub fn add_diff(&mut self, inserted: DualUnsigned, removed: DualUnsigned) {
        self.no_whitespace += inserted.no_whitespace as i64 - removed.no_whitespace as i64;
        self.all += inserted.all as i64 - removed.all as i64;
    }

    pub fn sub_diff(&mut self, inserted: DualUnsigned, removed: DualUnsigned) {
        self.no_whitespace -= inserted.no_whitespace as i64 - removed.no_whitespace as i64;
        self.all -= inserted.all as i64 - removed.all as i64;
    }
}

/// Unsigned count in both count bases, stored as
/// `[excluding whitespace, including whitespace]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "[usize; 2]", into = "[usize; 2]")]
pub struct DualUnsigned {
    pub no_whitespace: usize,
    pub all: usize,
}

impl DualUnsigned {
    pub const ZERO: Self = DualUnsigned { no_whitespace: 0, all: 0 };

    pub fn primary(self, basis: CountBasis) -> usize {
        match basis {
            CountBasis::NoWhitespace => self.no_whitespace,
            CountBasis::All => self.all,
        }
    }

    pub fn add(&mut self, other: DualUnsigned) {
        self.no_whitespace += other.no_whitespace;
        self.all += other.all;
    }

    pub fn saturating_sub(&mut self, other: DualUnsigned) {
        self.no_whitespace = self.no_whitespace.saturating_sub(other.no_whitespace);
        self.all = self.all.saturating_sub(other.all);
    }
}

impl From<[i64; 2]> for DualCount {
    fn from([no_whitespace, all]: [i64; 2]) -> Self {
        DualCount { no_whitespace, all }
    }
}

impl From<DualCount> for [i64; 2] {
    fn from(c: DualCount) -> Self {
        [c.no_whitespace, c.all]
    }
}

impl From<[usize; 2]> for DualUnsigned {
    fn from([no_whitespace, all]: [usize; 2]) -> Self {
        DualUnsigned { no_whitespace, all }
    }
}

impl From<DualUnsigned> for [usize; 2] {
    fn from(c: DualUnsigned) -> Self {
        [c.no_whitespace, c.all]
    }
}

fn count_clusters(clusters: &[&str]) -> DualUnsigned {
    let all = clusters.len();
    let no_whitespace = clusters.iter().filter(|g| !text::is_whitespace_cluster(g)).count();
    DualUnsigned { no_whitespace, all }
}

/// Counts of characters inserted and removed by one or more changes in both count bases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffCounts {
    pub inserted: DualUnsigned,
    pub removed: DualUnsigned,
}

impl DiffCounts {
    pub const ZERO: Self = DiffCounts { inserted: DualUnsigned::ZERO, removed: DualUnsigned::ZERO };

    pub fn add(&mut self, other: DiffCounts) {
        self.inserted.add(other.inserted);
        self.removed.add(other.removed);
    }
}

/// Counts characters inserted and removed for one [`Change`] in both count bases,
/// ignoring line breaks and span-only changes.
pub fn change_diff_counts(change: &Change) -> DiffCounts {
    let mut start = 0;
    let min_len = change.old.len().min(change.new.len());
    while start < min_len
        && (Arc::ptr_eq(&change.old[start], &change.new[start]) || change.old[start].text == change.new[start].text)
    {
        start += 1;
    }
    let mut old_end = change.old.len();
    let mut new_end = change.new.len();
    while old_end > start
        && new_end > start
        && (Arc::ptr_eq(&change.old[old_end - 1], &change.new[new_end - 1])
            || change.old[old_end - 1].text == change.new[new_end - 1].text)
    {
        old_end -= 1;
        new_end -= 1;
    }
    let old_slice = &change.old[start..old_end];
    let new_slice = &change.new[start..new_end];
    if old_slice.is_empty() && new_slice.is_empty() {
        return DiffCounts::ZERO;
    }
    // An edit in a long paragraph leaves most of it as it was: only what is
    // left between the shared ends is taken apart.
    let mut old: Vec<&str> = old_slice.iter().map(|p| p.text.as_str()).collect();
    let mut new: Vec<&str> = new_slice.iter().map(|p| p.text.as_str()).collect();
    if let (Some(a), Some(b)) = (old.first_mut(), new.first_mut()) {
        text::cut_shared_start(a, b);
    }
    if let (Some(a), Some(b)) = (old.last_mut(), new.last_mut()) {
        text::cut_shared_end(a, b);
    }
    let old_g: Vec<&str> = old.iter().flat_map(|s| text::graphemes(s).map(|(_, g)| g)).collect();
    let new_g: Vec<&str> = new.iter().flat_map(|s| text::graphemes(s).map(|(_, g)| g)).collect();
    let prefix = old_g.iter().zip(&new_g).take_while(|(a, b)| a == b).count();
    let old_rem = &old_g[prefix..];
    let new_rem = &new_g[prefix..];
    let suffix = old_rem.iter().rev().zip(new_rem.iter().rev()).take_while(|(a, b)| a == b).count();
    let removed = count_clusters(&old_rem[..old_rem.len() - suffix]);
    let inserted = count_clusters(&new_rem[..new_rem.len() - suffix]);
    DiffCounts { inserted, removed }
}

fn sum_changes(changes: &[Change]) -> DiffCounts {
    let mut total = DiffCounts::ZERO;
    for c in changes {
        total.add(change_diff_counts(c));
    }
    total
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StepEntry {
    in_manuscript: bool,
    /// First seen as an undo: a step made before this session, whose undo
    /// counts as a new edit here and whose redo takes that back.
    inverted: bool,
    /// The step's figures in the direction it first took here.
    counts: DiffCounts,
    /// Whether that direction is in effect.
    applied: bool,
    /// What the step contributed when the open segment began. Taking it back
    /// is an edit of the segment's own day: undoing on day 2 a step typed on
    /// day 1 deletes on day 2.
    carried: DiffCounts,
}

impl StepEntry {
    fn in_session(&self) -> DiffCounts {
        if self.applied { self.counts } else { DiffCounts::ZERO }
    }

    fn in_segment(&self) -> DiffCounts {
        if self.applied {
            let mut own = self.counts;
            own.inserted.saturating_sub(self.carried.inserted);
            own.removed.saturating_sub(self.carried.removed);
            own
        } else {
            DiffCounts { inserted: self.carried.removed, removed: self.carried.inserted }
        }
    }
}

/// The figures of a session or of one of its segments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tally {
    manuscript_net: DualCount,
    other_net: DualCount,
    added: DualUnsigned,
    deleted: DualUnsigned,
    active_secs: u64,
    last_edit_at: Option<i64>,
}

impl Tally {
    /// Replaces one step's contribution `before` with `after`.
    fn shift(&mut self, in_manuscript: bool, before: DiffCounts, after: DiffCounts) {
        self.added.saturating_sub(before.inserted);
        self.added.add(after.inserted);
        self.deleted.saturating_sub(before.removed);
        self.deleted.add(after.removed);
        let net = if in_manuscript { &mut self.manuscript_net } else { &mut self.other_net };
        net.sub_diff(before.inserted, before.removed);
        net.add_diff(after.inserted, after.removed);
    }

    fn note_active(&mut self, now_unix: i64) {
        if let Some(prev) = self.last_edit_at
            && now_unix > prev
            && now_unix - prev <= ACTIVE_IDLE_SECS
        {
            self.active_secs += (now_unix - prev) as u64;
        }
        self.last_edit_at = Some(now_unix);
    }
}

/// Live writing session ledger built from buffer deltas.
/// It keeps the open **segment** too: the part of the session within the
/// current history day, which the writing history records.
#[derive(Clone, Debug)]
pub struct SessionLedger {
    session_id: String,
    day: Day,
    session: Tally,
    /// The manuscript net since the current writing day began.
    day_net: DualCount,
    segment: Tally,
    segment_start: i64,
    revision: u64,
    steps: HashMap<u64, StepEntry>,
}

impl SessionLedger {
    /// A session opened at `now_unix` on history day `day`.
    pub fn new(day: Day, now_unix: i64) -> Self {
        SessionLedger {
            session_id: format!("session-{}", crate::timestamp::file_stamp()),
            day,
            session: Tally::default(),
            day_net: DualCount::ZERO,
            segment: Tally::default(),
            segment_start: now_unix,
            revision: 0,
            steps: HashMap::new(),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn manuscript_net(&self) -> DualCount {
        self.session.manuscript_net
    }

    pub fn day_net(&self) -> DualCount {
        self.day_net
    }

    /// Counts `net`, what earlier sessions wrote in the manuscript on history
    /// day `day`, toward the day's figure, unless this session has moved on
    /// from that day.
    pub fn add_day_net(&mut self, day: Day, net: DualCount) {
        if day == self.day {
            self.day_net.add(net);
        }
    }

    pub fn other_net(&self) -> DualCount {
        self.session.other_net
    }

    pub fn added(&self) -> DualUnsigned {
        self.session.added
    }

    pub fn deleted(&self) -> DualUnsigned {
        self.session.deleted
    }

    pub fn active_secs(&self) -> u64 {
        self.session.active_secs
    }

    pub fn last_edit_at(&self) -> Option<i64> {
        self.session.last_edit_at
    }

    /// Moves on with every counted edit, undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn record_delta(&mut self, delta: &Delta, in_manuscript: bool, now_unix: i64) {
        for applied in &delta.applied {
            match applied.cause {
                Cause::Edit { kind, seq } if kind.counts_as_writing() => {
                    let diff = sum_changes(&applied.changes);
                    let new = || StepEntry {
                        in_manuscript,
                        inverted: false,
                        counts: DiffCounts::ZERO,
                        applied: true,
                        carried: DiffCounts::ZERO,
                    };
                    self.step(seq, now_unix, new, |e| e.counts.add(diff));
                }
                Cause::Undo { kind, seq } | Cause::Redo { kind, seq } if kind.counts_as_writing() => {
                    let undo = matches!(applied.cause, Cause::Undo { .. });
                    let new = || StepEntry {
                        in_manuscript,
                        inverted: undo,
                        counts: sum_changes(&applied.changes),
                        applied: false,
                        carried: DiffCounts::ZERO,
                    };
                    self.step(seq, now_unix, new, |e| e.applied = undo == e.inverted);
                }
                _ => {}
            }
        }
    }

    fn step(&mut self, seq: u64, now_unix: i64, new: impl FnOnce() -> StepEntry, change: impl FnOnce(&mut StepEntry)) {
        let entry = self.steps.entry(seq).or_insert_with(new);
        let (session, segment) = (entry.in_session(), entry.in_segment());
        change(entry);
        let e = *entry;
        self.session.shift(e.in_manuscript, session, e.in_session());
        self.segment.shift(e.in_manuscript, segment, e.in_segment());
        if e.in_manuscript {
            self.day_net.sub_diff(session.inserted, session.removed);
            self.day_net.add_diff(e.in_session().inserted, e.in_session().removed);
        }
        self.session.note_active(now_unix);
        self.segment.note_active(now_unix);
        self.revision += 1;
    }

    /// Restarts the session at `now_unix` on history day `day`.
    pub fn reset(&mut self, day: Day, now_unix: i64) {
        self.session_id = format!("session-{}", crate::timestamp::file_stamp());
        if day != self.day {
            self.day_net = DualCount::ZERO;
        }
        self.day = day;
        self.session = Tally::default();
        self.steps.clear();
        self.open_segment(now_unix);
    }

    fn open_segment(&mut self, start_unix: i64) {
        self.segment = Tally::default();
        self.segment_start = start_unix;
        for e in self.steps.values_mut() {
            e.carried = e.in_session();
        }
    }

    /// Handles a change in the current history day, which began at
    /// `day_start_unix`: the open segment ends there and the
    /// next one starts. Returns `true` if the session was restarted.
    pub fn maybe_rollover(&mut self, current_day: Day, restart_on_day_change: bool, day_start_unix: i64) -> bool {
        if current_day == self.day {
            return false;
        }
        if restart_on_day_change {
            self.reset(current_day, day_start_unix);
            true
        } else {
            self.day = current_day;
            self.day_net = DualCount::ZERO;
            self.open_segment(day_start_unix);
            false
        }
    }

    /// The open segment as a history line, or `None` while it has no
    /// counted edit. It ends at its last edit, so the same state always gives
    /// the same line.
    pub fn segment(&self, manuscript_total: Option<DualUnsigned>, day_target: Option<usize>) -> Option<Segment> {
        let end = self.segment.last_edit_at?;
        Some(Segment {
            session: self.session_id.clone(),
            day: self.day,
            start: Timestamp::from_unix(self.segment_start)?,
            end: Timestamp::from_unix(end)?,
            active_s: self.segment.active_secs,
            manuscript_net: self.segment.manuscript_net,
            other_net: self.segment.other_net,
            added: self.segment.added,
            deleted: self.segment.deleted,
            manuscript_total,
            day_target,
        })
    }
}

/// Summary statistics for the manuscript, a document or a selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub counts: Counts,
    pub documents: usize,
}

impl Stats {
    pub fn avg_doc_length(&self, basis: CountBasis) -> usize {
        if self.documents == 0 { 0 } else { self.counts.primary(basis) / self.documents }
    }

    /// Estimated reading time in minutes, rounded up.
    pub fn reading_minutes(&self, cpm: u32) -> usize {
        if self.counts.no_whitespace == 0 {
            0
        } else {
            self.counts.no_whitespace.div_ceil(cpm.max(1) as usize)
        }
    }
}

/// The writing day `now` belongs to in `offset`, given `day_start_hour`.
pub fn history_day_at(now: Timestamp, offset: time::UtcOffset, day_start_hour: u8) -> Day {
    let local = now.at_offset(offset);
    let cutoff = day_start_hour.min(23);
    let date = local.date();
    if local.hour() < cutoff { date.previous_day().unwrap_or(date) } else { date }
}

/// The writing day `now` belongs to in the writer's local offset.
pub fn history_day(now: Timestamp, day_start_hour: u8) -> Day {
    history_day_at(now, timestamp::local_offset(), day_start_hour)
}

/// The Unix second writing day `day` begins at in `offset`.
pub fn history_day_start_at(day: Day, offset: time::UtcOffset, day_start_hour: u8) -> i64 {
    let local = day.midnight() + time::Duration::hours(i64::from(day_start_hour.min(23)));
    local.assume_offset(offset).unix_timestamp()
}

/// The Unix second writing day `day` begins at in the writer's local offset.
pub fn history_day_start(day: Day, day_start_hour: u8) -> i64 {
    history_day_start_at(day, timestamp::local_offset(), day_start_hour)
}

/// Tracks which targets have already fired their one-time reached notice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TargetNoticeTracker {
    manuscript: Option<usize>,
    session: Option<usize>,
    docs: HashMap<ItemId, usize>,
}

impl TargetNoticeTracker {
    pub fn seed_manuscript(&mut self, current: usize, target: Option<usize>) {
        seed_slot(&mut self.manuscript, current, target);
    }

    pub fn check_manuscript(&mut self, current: usize, target: Option<usize>) -> bool {
        check_slot(&mut self.manuscript, current, target)
    }

    pub fn seed_session(&mut self, current: i64, target: Option<usize>) {
        seed_slot(&mut self.session, current.max(0) as usize, target);
    }

    pub fn check_session(&mut self, current: i64, target: Option<usize>) -> bool {
        check_slot(&mut self.session, current.max(0) as usize, target)
    }

    pub fn reset_session(&mut self) {
        self.session = None;
    }

    pub fn seed_doc(&mut self, id: &ItemId, current: usize, target: Option<usize>) {
        self.doc_slot(id, |s| seed_slot(s, current, target));
    }

    pub fn check_doc(&mut self, id: &ItemId, current: usize, target: Option<usize>) -> bool {
        self.doc_slot(id, |s| check_slot(s, current, target))
    }

    /// Runs `f` on the document's entry in `docs` as a slot.
    fn doc_slot<R>(&mut self, id: &ItemId, f: impl FnOnce(&mut Option<usize>) -> R) -> R {
        let mut slot = self.docs.get(id).copied();
        let r = f(&mut slot);
        match slot {
            Some(t) => _ = self.docs.insert(id.clone(), t),
            None => _ = self.docs.remove(id),
        }
        r
    }
}

/// Marks a target already met as notified, keeping the mark of one that has
/// fired while it stays the same.
fn seed_slot(slot: &mut Option<usize>, current: usize, target: Option<usize>) {
    match target {
        Some(t) if t > 0 && (current >= t || *slot == Some(t)) => *slot = Some(t),
        _ => *slot = None,
    }
}

fn check_slot(slot: &mut Option<usize>, current: usize, target: Option<usize>) -> bool {
    let Some(t) = target.filter(|&t| t > 0) else {
        *slot = None;
        return false;
    };
    if *slot == Some(t) {
        return false;
    }
    if current >= t {
        *slot = Some(t);
        true
    } else {
        *slot = None;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::doc::{Document, Paragraph, Pos};
    use crate::edit::{self, InsertMode};
    use crate::history::{Selection, Sequence, StepKind};
    use crate::notation;

    fn day(y: i32, m: u8, d: u8) -> Day {
        Day::from_calendar_date(y, time::Month::try_from(m).unwrap(), d).unwrap()
    }

    #[test]
    fn document_target_invariants() {
        assert_eq!(DocumentTarget::new(0, None), None);
        assert_eq!(DocumentTarget::new(0, Some(100)), None);
        let t = DocumentTarget::new(3000, None).unwrap();
        assert_eq!((t.chars(), t.max_chars()), (3000, None));
        let t = DocumentTarget::new(3000, Some(6000)).unwrap();
        assert_eq!((t.chars(), t.max_chars()), (3000, Some(6000)));
        let t = DocumentTarget::new(3000, Some(3000)).unwrap();
        assert_eq!((t.chars(), t.max_chars()), (3000, Some(3000)));
        let t = DocumentTarget::new(3000, Some(2999)).unwrap();
        assert_eq!((t.chars(), t.max_chars()), (3000, None));
        let t = DocumentTarget::new(3000, Some(0)).unwrap();
        assert_eq!((t.chars(), t.max_chars()), (3000, None));
    }

    /// The figures of a change with every cluster of it compared.
    fn plain_diff_counts(old: &[&str], new: &[&str]) -> DiffCounts {
        let clusters = |texts: &[&str]| -> Vec<String> {
            texts.iter().flat_map(|s| text::graphemes(s).map(|(_, g)| g.to_string())).collect()
        };
        let (old, new) = (clusters(old), clusters(new));
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let (old, new) = (&old[start..], &new[start..]);
        let end = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
        let count = |rest: &[String]| count_clusters(&rest.iter().map(String::as_str).collect::<Vec<_>>());
        DiffCounts { inserted: count(&new[..new.len() - end]), removed: count(&old[..old.len() - end]) }
    }

    #[test]
    fn a_change_counts_the_same_without_reading_what_it_leaves_alone() {
        // Characters that join with their neighbours: marks, a joiner, a skin
        // tone, flags, Hangul, and a conjunct.
        let pieces = ["雪", "か", "\u{3099}", " ", "\u{3000}", "a", "\u{301}", "👩", "\u{200d}", "🏽", "🇯", "🇵"];
        let more = ["\u{1100}", "\u{1161}", "क", "\u{94d}", "ष", "\u{fe0f}", "\u{600}"];
        let pieces: Vec<&str> = pieces.into_iter().chain(more).collect();
        let mut seed = 7u64;
        let mut below = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..20_000 {
            // Few kinds of characters repeat more, and so share more.
            let kinds = 1 + below(pieces.len());
            let from = below(pieces.len());
            let mut paras: Vec<Vec<&str>> = (0..1 + below(3))
                .map(|_| (0..below(12)).map(|_| pieces[(from + below(kinds)) % pieces.len()]).collect())
                .collect();
            let old: Vec<String> = paras.iter().map(|p| p.concat()).collect();
            for _ in 0..1 + below(2) {
                let i = below(paras.len());
                let at = below(paras[i].len() + 1);
                match below(4) {
                    0 => paras[i].insert(at, pieces[(from + below(kinds)) % pieces.len()]),
                    1 => drop(paras[i].drain(at..)),
                    2 => {
                        let rest = paras[i].split_off(at);
                        paras.insert(i + 1, rest);
                    }
                    _ if i + 1 < paras.len() => {
                        let next = paras.remove(i + 1);
                        paras[i].extend(next);
                    }
                    _ => {}
                }
            }
            let new: Vec<String> = paras.iter().map(|p| p.concat()).collect();
            let of = |texts: &[String]| texts.iter().map(|s| Arc::new(Paragraph::new(s))).collect::<Vec<_>>();
            let change = Change { start: 0, old: of(&old), new: of(&new) };
            let plain = plain_diff_counts(
                &old.iter().map(String::as_str).collect::<Vec<_>>(),
                &new.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            assert_eq!(change_diff_counts(&change), plain, "{old:?} to {new:?}");
        }
    }

    #[test]
    fn weekday_set_round_trips_and_toggles() {
        assert_eq!(WeekdaySet::default(), WeekdaySet::ALL);
        assert!(!WeekdaySet::ALL.is_empty());
        assert!(WeekdaySet::EMPTY.is_empty());
        let mut set = WeekdaySet::from_toml_names(["mon", "wed", "fri", "bogus"]);
        assert_eq!(set.to_toml_names(), vec!["mon", "wed", "fri"]);
        set.toggle(Weekday::Wed);
        set.toggle(Weekday::Sun);
        assert_eq!(set.to_toml_names(), vec!["mon", "fri", "sun"]);
        for d in Weekday::ALL {
            assert_eq!(Weekday::from_toml_name(d.toml_name()), Some(d));
            assert!(d.key().starts_with("weekday."));
        }
        assert_eq!(Weekday::from_toml_name("monday"), None);
    }

    #[test]
    fn project_targets_daily_needed_and_effective_session() {
        let mon = day(2026, 11, 2);
        let sun = day(2026, 11, 8);
        let next_mon = day(2026, 11, 9);
        let no_sun = WeekdaySet::ALL.with(Weekday::Sun, false);

        let mut pt = ProjectTargets {
            manuscript: NonZeroUsize::new(10_000),
            deadline: Some(sun),
            writing_days: no_sun,
            session: Some(SessionTarget::Daily),
        };
        assert_ne!(pt, ProjectTargets::default());
        assert_eq!(pt.remaining_writing_days(mon), Some(6));
        assert_eq!(pt.daily_needed(0, mon), Some(1667));
        assert_eq!(pt.effective_session(0, mon), Some(1667));
        assert_eq!(pt.daily_needed(10_000, mon), Some(0));
        assert_eq!(pt.daily_needed(12_000, mon), Some(0));
        assert_eq!(pt.remaining_writing_days(sun), Some(0));
        assert_eq!(pt.daily_needed(5_000, sun), None);
        assert_eq!(pt.daily_needed(10_000, sun), Some(0));
        let sat = day(2026, 11, 7);
        pt.deadline = Some(sat);
        assert_eq!(pt.remaining_writing_days(sat), Some(1));
        assert_eq!(pt.daily_needed(7_500, sat), Some(2_500));
        assert_eq!(pt.remaining_writing_days(next_mon), None);
        assert_eq!(pt.daily_needed(0, next_mon), None);
        assert_eq!(pt.effective_session(0, next_mon), None);
        pt.session = SessionTarget::fixed(2000);
        assert_eq!(pt.effective_session(0, next_mon), Some(2000));
        assert_eq!(SessionTarget::fixed(0), None);
        pt.deadline = None;
        pt.session = Some(SessionTarget::Daily);
        assert_eq!(pt.daily_needed(0, mon), None);
        assert_eq!(pt.effective_session(0, mon), None);
    }

    #[test]
    fn target_status_progress_never_rounds_up_to_100_early() {
        assert_eq!(TargetStatus::progress(0, 3000, None), TargetStatus::Progress { ratio: 0.0, percent: 0 });
        // A begun draft shows as begun, however little is written.
        match TargetStatus::progress(19, 3000, None) {
            TargetStatus::Progress { percent, .. } => assert_eq!(percent, 1),
            other => panic!("expected Progress, got {other:?}"),
        }
        match TargetStatus::progress(2999, 3000, None) {
            TargetStatus::Progress { ratio, percent } => {
                assert_eq!(percent, 99);
                assert!(ratio > 0.99 && ratio < 1.0);
            }
            other => panic!("expected Progress, got {other:?}"),
        }
        match TargetStatus::progress(999_999, 1_000_000, None) {
            TargetStatus::Progress { percent, .. } => assert_eq!(percent, 99),
            other => panic!("expected Progress, got {other:?}"),
        }
        assert_eq!(TargetStatus::progress(3000, 3000, None), TargetStatus::Met { percent: 100 });
        assert_eq!(TargetStatus::progress(6000, 3000, Some(6000)), TargetStatus::Met { percent: 200 });
        assert_eq!(TargetStatus::progress(6001, 3000, Some(6000)), TargetStatus::Over { percent: 200, max: 6000 });
    }

    #[test]
    fn session_ledger_typing_ime_delete_cut_paste_and_whitespace() {
        let mut buf = Buffer::new(Document::new(), false, Sequence::new());
        let mut ledger = SessionLedger::new(day(2026, 11, 11), 0);
        let mut t = 1_000i64;

        let sel = Selection::caret(Pos::new(0, 0));
        let e = buf.replace(StepKind::Typing, sel.range(), &[Paragraph::new("\u{3000}あいう")], InsertMode::Typed, sel).unwrap();
        ledger.record_delta(&buf.take_delta().unwrap(), true, t);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 3, all: 4 });
        assert_eq!(ledger.added(), DualUnsigned { no_whitespace: 3, all: 4 });
        assert_eq!(ledger.deleted(), DualUnsigned::ZERO);

        t += 30;
        let at = Selection::caret(e.inserted_end);
        let e = buf.replace(StepKind::Ime, at.range(), &[Paragraph::new("👍🏽e\u{301}")], InsertMode::Typed, at).unwrap();
        ledger.record_delta(&buf.take_delta().unwrap(), true, t);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 5, all: 6 });
        assert_eq!(ledger.active_secs(), 30);

        t += 120;
        let del_range = Pos::new(0, "\u{3000}あ".len())..Pos::new(0, "\u{3000}あいう".len());
        buf.replace(StepKind::Delete, del_range, &[Paragraph::default()], InsertMode::Typed, Selection::caret(e.inserted_end));
        ledger.record_delta(&buf.take_delta().unwrap(), true, t);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 3, all: 4 });
        assert_eq!(ledger.added(), DualUnsigned { no_whitespace: 5, all: 6 });
        assert_eq!(ledger.deleted(), DualUnsigned { no_whitespace: 2, all: 2 });
        assert_eq!(ledger.active_secs(), 150);

        t += 121;
        let cut_range = Pos::new(0, 0)..Pos::new(0, "\u{3000}あ".len());
        buf.replace(StepKind::Cut, cut_range, &[Paragraph::default()], InsertMode::Typed, Selection::default());
        ledger.record_delta(&buf.take_delta().unwrap(), true, t);
        let end = Pos::new(0, buf.doc().para(0).len());
        buf.replace(StepKind::Paste, end..end, &[Paragraph::new("\u{3000}あ")], InsertMode::Paste, Selection::caret(end));
        ledger.record_delta(&buf.take_delta().unwrap(), true, t + 5);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 3, all: 4 });
        assert_eq!(ledger.added(), DualUnsigned { no_whitespace: 6, all: 8 });
        assert_eq!(ledger.deleted(), DualUnsigned { no_whitespace: 3, all: 4 });
        assert_eq!(ledger.active_secs(), 155);
    }

    #[test]
    fn session_ledger_merged_typing_undo_redo_and_bucket_preservation() {
        let mut buf = Buffer::new(Document::new(), false, Sequence::new());
        let mut ledger = SessionLedger::new(day(2026, 11, 11), 0);
        let cfg = crate::assists::AssistConfig {
            bracket_pairing: false,
            wrap_selection: false,
            pairs: vec![],
            convert_notation: false,
            indent: false,
            indent_suppressing: vec![],
            ..Default::default()
        };
        let mut caret = Pos::new(0, 0);
        for ch in ["a", "b", "c"] {
            let sel = Selection::caret(caret);
            let plan = crate::assists::on_insert(buf.doc(), sel, ch, false, buf.assist_state(), &cfg);
            let after = buf.run(plan, sel);
            caret = after.head;
            ledger.record_delta(&buf.take_delta().unwrap(), true, 100);
        }
        assert_eq!(buf.history().undo_len(), 1);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 3, all: 3 });
        assert_eq!(ledger.added(), DualUnsigned { no_whitespace: 3, all: 3 });

        buf.undo();
        ledger.record_delta(&buf.take_delta().unwrap(), false, 110);
        assert_eq!(ledger.manuscript_net(), DualCount::ZERO);
        assert_eq!(ledger.other_net(), DualCount::ZERO);
        assert_eq!(ledger.added(), DualUnsigned::ZERO);
        assert_eq!(ledger.deleted(), DualUnsigned::ZERO);

        buf.redo();
        ledger.record_delta(&buf.take_delta().unwrap(), false, 120);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 3, all: 3 });
        assert_eq!(ledger.other_net(), DualCount::ZERO);
        assert_eq!(ledger.added(), DualUnsigned { no_whitespace: 3, all: 3 });
    }

    #[test]
    fn session_ledger_replace_undo_redo_and_ignored_causes() {
        let mut buf = Buffer::new(notation::read_document("あいう"), false, Sequence::new());
        let mut ledger = SessionLedger::new(day(2026, 11, 11), 0);

        let r = Pos::new(0, "あ".len())..Pos::new(0, "あい".len());
        buf.replace(StepKind::Paste, r, &[Paragraph::new("えお")], InsertMode::Paste, Selection::default());
        ledger.record_delta(&buf.take_delta().unwrap(), false, 1000);
        assert_eq!(ledger.other_net(), DualCount { no_whitespace: 1, all: 1 });
        assert_eq!(ledger.added(), DualUnsigned { no_whitespace: 2, all: 2 });
        assert_eq!(ledger.deleted(), DualUnsigned { no_whitespace: 1, all: 1 });

        buf.undo();
        ledger.record_delta(&buf.take_delta().unwrap(), false, 1010);
        assert_eq!(ledger.other_net(), DualCount::ZERO);
        assert_eq!(ledger.added(), DualUnsigned::ZERO);
        assert_eq!(ledger.deleted(), DualUnsigned::ZERO);

        buf.redo();
        ledger.record_delta(&buf.take_delta().unwrap(), false, 1020);
        assert_eq!(ledger.other_net(), DualCount { no_whitespace: 1, all: 1 });
        assert_eq!(ledger.added(), DualUnsigned { no_whitespace: 2, all: 2 });
        assert_eq!(ledger.deleted(), DualUnsigned { no_whitespace: 1, all: 1 });

        buf.command(StepKind::Command, Selection::default(), |d| {
            let (ch, sel) = edit::format_indentation(d, 0..1, &[], Selection::default());
            (ch, sel, ())
        });
        ledger.record_delta(&buf.take_delta().unwrap(), true, 1030);
        assert_eq!(ledger.manuscript_net(), DualCount::ZERO);
        assert_eq!(ledger.active_secs(), 20);

        buf.reset(notation::read_document("まったく別の本文"));
        ledger.record_delta(&buf.take_delta().unwrap(), true, 1040);
        assert_eq!(ledger.manuscript_net(), DualCount::ZERO);
        assert_eq!(ledger.other_net(), DualCount { no_whitespace: 1, all: 1 });
        assert_eq!(ledger.active_secs(), 20);
    }

    #[test]
    fn session_ledger_reset_and_day_rollover() {
        let d1 = day(2026, 11, 11);
        let d2 = day(2026, 11, 12);
        let mut ledger = SessionLedger::new(d1, 0);
        let id1 = ledger.session_id().to_string();

        let sequence = Sequence::new();
        let mut buf = Buffer::new(Document::new(), false, sequence.clone());
        buf.replace(StepKind::Paste, Pos::new(0, 0)..Pos::new(0, 0), &[Paragraph::new("物語")], InsertMode::Paste, Selection::default());
        ledger.record_delta(&buf.take_delta().unwrap(), true, 500);
        assert_eq!(ledger.manuscript_net().no_whitespace, 2);
        assert_eq!(ledger.day_net().no_whitespace, 2);

        assert!(!ledger.maybe_rollover(d1, true, 520));
        assert!(!ledger.maybe_rollover(d2, false, 520));
        assert_eq!(ledger.day(), d2);
        assert_eq!(ledger.session_id(), id1);
        assert_eq!(ledger.manuscript_net().no_whitespace, 2);
        assert_eq!(ledger.day_net(), DualCount::ZERO);

        let d3 = day(2026, 11, 13);
        assert!(ledger.maybe_rollover(d3, true, 530));
        assert_eq!(ledger.day(), d3);
        assert_ne!(ledger.session_id(), id1);
        assert_eq!(ledger.manuscript_net(), DualCount::ZERO);
        assert_eq!(ledger.added(), DualUnsigned::ZERO);
        assert_eq!(ledger.active_secs(), 0);
        assert_eq!(ledger.last_edit_at(), None);

        let mut other = Buffer::new(Document::new(), false, sequence);
        other.replace(StepKind::Paste, Pos::new(0, 0)..Pos::new(0, 0), &[Paragraph::new("あいう")], InsertMode::Paste, Selection::default());
        ledger.record_delta(&other.take_delta().unwrap(), true, 550);
        let three = DualUnsigned { no_whitespace: 3, all: 3 };
        assert_eq!(ledger.added(), three);

        buf.undo();
        ledger.record_delta(&buf.take_delta().unwrap(), true, 600);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 1, all: 1 });
        assert_eq!(ledger.added(), three);
        assert_eq!(ledger.deleted(), DualUnsigned { no_whitespace: 2, all: 2 });

        buf.redo();
        ledger.record_delta(&buf.take_delta().unwrap(), true, 610);
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 3, all: 3 });
        assert_eq!(ledger.added(), three);
        assert_eq!(ledger.deleted(), DualUnsigned::ZERO);

        ledger.reset(d3, 700);
        assert_eq!(ledger.manuscript_net(), DualCount::ZERO);
        assert_eq!(ledger.day_net().no_whitespace, 3, "a same-day reset keeps the day's tally");
        assert!(ledger.maybe_rollover(day(2026, 11, 14), true, 800));
        assert_eq!(ledger.day_net(), DualCount::ZERO);
    }

    #[test]
    fn earlier_sessions_of_the_day_count_toward_its_net() {
        let (d1, d2) = (day(2026, 11, 11), day(2026, 11, 12));
        let mut ledger = SessionLedger::new(d1, 0);
        let mut buf = Buffer::new(Document::new(), false, Sequence::new());
        buf.replace(StepKind::Paste, Pos::new(0, 0)..Pos::new(0, 0), &[Paragraph::new("物語")], InsertMode::Paste, Selection::default());
        ledger.record_delta(&buf.take_delta().unwrap(), true, 500);
        let earlier = DualCount { no_whitespace: 40, all: 42 };

        ledger.add_day_net(d2, earlier);
        assert_eq!(ledger.day_net().no_whitespace, 2, "another day's sessions are not this day's");
        ledger.add_day_net(d1, earlier);
        assert_eq!(ledger.day_net(), DualCount { no_whitespace: 42, all: 44 });
        assert_eq!(ledger.manuscript_net(), DualCount { no_whitespace: 2, all: 2 }, "the session counts only its own");
        ledger.reset(d1, 600);
        assert_eq!(ledger.day_net().no_whitespace, 42, "a same-day reset keeps them");
        assert!(!ledger.maybe_rollover(d2, false, 700));
        assert_eq!(ledger.day_net(), DualCount::ZERO);
    }

    #[test]
    fn a_session_across_the_day_boundary_records_one_segment_per_day() {
        let (d1, d2) = (day(2026, 11, 11), day(2026, 11, 12));
        let boundary = history_day_start_at(d2, time::UtcOffset::UTC, 4);
        assert_eq!(Timestamp::from_unix(boundary).unwrap(), Timestamp::parse("2026-11-12T04:00:00Z").unwrap());
        let mut buf = Buffer::new(Document::new(), false, Sequence::new());
        let mut ledger = SessionLedger::new(d1, boundary - 3600);
        assert_eq!(ledger.segment(None, None), None, "nothing written yet");
        let paste = |buf: &mut Buffer, text: &str| {
            let end = Pos::new(0, buf.doc().para(0).len());
            buf.replace(StepKind::Paste, end..end, &[Paragraph::new(text)], InsertMode::Paste, Selection::caret(end));
            buf.take_delta().unwrap()
        };
        let both = |n: i64| DualCount { no_whitespace: n, all: n };
        let both_u = |n: usize| DualUnsigned { no_whitespace: n, all: n };
        let unix = |t: Timestamp| t.datetime().unix_timestamp();

        ledger.record_delta(&paste(&mut buf, "あいう"), true, boundary - 100);
        ledger.record_delta(&paste(&mut buf, "えお"), true, boundary - 50);
        let total = Some(both_u(5));
        let first = ledger.segment(total, Some(2000)).unwrap();
        assert_eq!((first.day, unix(first.start), unix(first.end)), (d1, boundary - 3600, boundary - 50));
        assert_eq!((first.manuscript_net, first.added, first.deleted), (both(5), both_u(5), DualUnsigned::ZERO));
        assert_eq!((first.active_s, first.manuscript_total, first.day_target), (50, total, Some(2000)));
        assert_eq!(ledger.segment(total, Some(2000)), Some(first.clone()), "the same state gives the same line");
        assert_eq!(ledger.revision(), 2);

        assert!(!ledger.maybe_rollover(d2, false, boundary));
        assert_eq!(ledger.segment(None, None), None, "the new day has no edit yet");
        assert_eq!(ledger.revision(), 2);

        buf.undo();
        ledger.record_delta(&buf.take_delta().unwrap(), true, boundary + 100);
        let undone = ledger.segment(None, None).unwrap();
        assert_eq!(
            (undone.manuscript_net, undone.added, undone.deleted),
            (both(-2), DualUnsigned::ZERO, both_u(2)),
            "undoing a step of day 1 deletes on day 2"
        );
        buf.redo();
        ledger.record_delta(&buf.take_delta().unwrap(), true, boundary + 110);
        let redone = ledger.segment(None, None).unwrap();
        assert_eq!(
            (redone.manuscript_net, redone.added, redone.deleted),
            (both(0), DualUnsigned::ZERO, DualUnsigned::ZERO)
        );
        buf.undo();
        ledger.record_delta(&buf.take_delta().unwrap(), true, boundary + 120);
        ledger.record_delta(&paste(&mut buf, "か"), false, boundary + 130);

        let second = ledger.segment(None, None).unwrap();
        assert_eq!((second.session.as_str(), second.day), (first.session.as_str(), d2));
        assert_eq!((unix(second.start), unix(second.end), second.active_s), (boundary, boundary + 130, 30));
        assert_eq!((second.manuscript_net, second.other_net), (both(-2), both(1)));
        assert_eq!((second.added, second.deleted), (both_u(1), both_u(2)));
        assert_eq!(ledger.revision(), 6);

        assert_eq!((ledger.manuscript_net(), ledger.other_net()), (both(3), both(1)), "the session spans both days");
        assert_eq!((ledger.added(), ledger.deleted()), (both_u(4), DualUnsigned::ZERO));
        assert_eq!(ledger.day_net(), both(-2));
    }

    #[test]
    fn typing_merged_across_the_day_boundary_counts_on_each_day() {
        let (d1, d2) = (day(2026, 11, 11), day(2026, 11, 12));
        let mut buf = Buffer::new(Document::new(), false, Sequence::new());
        let mut ledger = SessionLedger::new(d1, 0);
        let cfg = crate::assists::AssistConfig {
            bracket_pairing: false,
            wrap_selection: false,
            pairs: vec![],
            convert_notation: false,
            indent: false,
            indent_suppressing: vec![],
            ..Default::default()
        };
        let mut caret = Pos::new(0, 0);
        let mut type_at = |buf: &mut Buffer, ledger: &mut SessionLedger, ch: &str, t: i64| {
            let sel = Selection::caret(caret);
            let plan = crate::assists::on_insert(buf.doc(), sel, ch, false, buf.assist_state(), &cfg);
            caret = buf.run(plan, sel).head;
            ledger.record_delta(&buf.take_delta().unwrap(), true, t);
        };
        type_at(&mut buf, &mut ledger, "a", 100);
        type_at(&mut buf, &mut ledger, "b", 110);
        assert!(!ledger.maybe_rollover(d2, false, 115));
        type_at(&mut buf, &mut ledger, "c", 120);
        assert_eq!(buf.history().undo_len(), 1, "one undo step across the boundary");
        let one = DualUnsigned { no_whitespace: 1, all: 1 };
        let s = ledger.segment(None, None).unwrap();
        assert_eq!((s.manuscript_net.all, s.added, s.deleted), (1, one, DualUnsigned::ZERO));

        buf.undo();
        ledger.record_delta(&buf.take_delta().unwrap(), true, 130);
        let s = ledger.segment(None, None).unwrap();
        let two = DualUnsigned { no_whitespace: 2, all: 2 };
        assert_eq!(
            (s.manuscript_net.all, s.added, s.deleted),
            (-2, DualUnsigned::ZERO, two),
            "day 2 takes back its own c and deletes the ab of day 1"
        );
        assert_eq!((ledger.manuscript_net(), ledger.added()), (DualCount::ZERO, DualUnsigned::ZERO));
    }

    #[test]
    fn history_day_boundaries() {
        let jst = time::UtcOffset::from_hms(9, 0, 0).unwrap();
        let before = Timestamp::parse("2026-11-12T03:59:59+09:00").unwrap();
        let at = Timestamp::parse("2026-11-12T04:00:00+09:00").unwrap();
        let after = Timestamp::parse("2026-11-12T04:00:01+09:00").unwrap();
        assert_eq!(history_day_at(before, jst, 4), day(2026, 11, 11));
        assert_eq!(history_day_at(at, jst, 4), day(2026, 11, 12));
        assert_eq!(history_day_at(after, jst, 4), day(2026, 11, 12));
        let midnight = Timestamp::parse("2026-11-12T00:00:00+09:00").unwrap();
        assert_eq!(history_day_at(midnight, jst, 0), day(2026, 11, 12));
        let new_year_late = Timestamp::parse("2026-01-01T02:00:00+09:00").unwrap();
        assert_eq!(history_day_at(new_year_late, jst, 4), day(2025, 12, 31));
    }

    #[test]
    fn stats_averages_and_reading_time() {
        let empty = Stats::default();
        assert_eq!(empty.avg_doc_length(CountBasis::NoWhitespace), 0);
        assert_eq!(empty.reading_minutes(500), 0);

        let stats = Stats {
            counts: Counts { no_whitespace: 1001, all: 1200, paragraphs: 10, paper_lines: 60 },
            documents: 4,
        };
        assert_eq!(stats.avg_doc_length(CountBasis::NoWhitespace), 250);
        assert_eq!(stats.avg_doc_length(CountBasis::All), 300);
        assert_eq!(stats.reading_minutes(500), 3);
        assert_eq!(stats.reading_minutes(1001), 1);
        assert_eq!(stats.reading_minutes(0), 1001);
    }

    #[test]
    fn target_notice_tracker_fires_once_and_resets_when_raised() {
        let mut tracker = TargetNoticeTracker::default();
        tracker.seed_manuscript(5000, Some(3000));
        assert!(!tracker.check_manuscript(5000, Some(3000)));
        assert!(!tracker.check_manuscript(5500, Some(3000)));
        assert!(!tracker.check_manuscript(5500, Some(6000)));
        assert!(tracker.check_manuscript(6000, Some(6000)));
        assert!(!tracker.check_manuscript(6000, Some(6000)));
        assert!(!tracker.check_manuscript(5900, Some(6000)));
        assert!(!tracker.check_manuscript(6100, Some(6000)));

        assert!(!tracker.check_session(-50, Some(500)));
        assert!(!tracker.check_session(499, Some(500)));
        assert!(tracker.check_session(500, Some(500)));
        assert!(!tracker.check_session(600, Some(500)));
        tracker.seed_session(400, Some(500));
        assert!(!tracker.check_session(500, Some(500)));
        tracker.reset_session();
        assert!(tracker.check_session(500, Some(500)));

        let id = ItemId::generate();
        tracker.seed_doc(&id, 3000, Some(3000));
        assert!(!tracker.check_doc(&id, 3000, Some(3000)));
        assert!(!tracker.check_doc(&id, 3000, Some(4000)));
        assert!(tracker.check_doc(&id, 4000, Some(4000)));
        assert!(!tracker.check_doc(&id, 4000, Some(4000)));
        tracker.seed_doc(&id, 3900, Some(4000));
        assert!(!tracker.check_doc(&id, 4000, Some(4000)));
        assert!(!tracker.check_doc(&id, 4000, None));
        assert!(tracker.check_doc(&id, 4000, Some(4000)));
    }
}
