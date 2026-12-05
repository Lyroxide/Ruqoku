use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use super::{Hunk, seq, shares_a_fifth};
use crate::doc::{Mark as Emphasis, Paragraph, SpanKind};
use crate::text;

const ANCHOR_WINDOW: usize = 3;

const LONGEST_COINCIDENCE: usize = 3;

type UnitChange = (Range<usize>, Range<usize>);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Annotation<'a> {
    Plain,
    Emphasis(Emphasis),
    Ruby(&'a str),
}

pub(super) struct Unit<'a> {
    start: usize,
    text: &'a str,
    annotation: Annotation<'a>,
    pub hash: u64,
}

impl PartialEq for Unit<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.annotation == other.annotation && self.text == other.text
    }
}

pub(super) fn units(p: &Paragraph) -> Vec<Unit<'_>> {
    let mut out: Vec<Unit<'_>> = Vec::new();
    let mut next_span = 0;
    let mut open_ruby_span = None;
    for (start, cluster) in text::graphemes(&p.text) {
        let end = start + cluster.len();
        while p.spans.get(next_span).is_some_and(|s| s.end <= start) {
            next_span += 1;
        }
        let span = p.spans.get(next_span).filter(|s| s.start <= start && end <= s.end);
        let annotation = match span.map(|s| &s.kind) {
            Some(SpanKind::Ruby(reading)) => Annotation::Ruby(reading),
            Some(SpanKind::Emphasis(mark)) => Annotation::Emphasis(*mark),
            None => Annotation::Plain,
        };
        let ruby_span = matches!(annotation, Annotation::Ruby(_)).then_some(next_span);
        let continues_ruby = ruby_span.is_some() && ruby_span == open_ruby_span;
        open_ruby_span = ruby_span;
        match out.last_mut() {
            Some(whole_ruby) if continues_ruby => whole_ruby.text = &p.text[whole_ruby.start..end],
            _ => out.push(Unit { start, text: cluster, annotation, hash: 0 }),
        }
    }
    for unit in &mut out {
        let mut h = DefaultHasher::new();
        (unit.text, unit.annotation).hash(&mut h);
        unit.hash = h.finish();
    }
    out
}

pub(super) fn hunks_if_edit(old: &Paragraph, new: &Paragraph) -> Option<Vec<Hunk>> {
    let (a, b) = (units(old), units(new));
    let changed = if old.text == new.text {
        changes_by_position(&a, &b)
    } else {
        let changed = changes_by_alignment(&a, &b);
        let kept = a.len() - changed.iter().map(|(a, _)| a.len()).sum::<usize>();
        if !shares_a_fifth(kept, a.len().min(b.len()).max(1)) {
            return None;
        }
        changed
    };
    let byte_at = |units: &[Unit<'_>], i: usize, p: &Paragraph| units.get(i).map_or(p.len(), |u| u.start);
    let mut out = Vec::with_capacity(changed.len());
    for (ca, cb) in changed {
        let hunk = Hunk {
            old: byte_at(&a, ca.start, old)..byte_at(&a, ca.end, old),
            new: byte_at(&b, cb.start, new)..byte_at(&b, cb.end, new),
        };
        // The inline text lays the old run and the new one end to end. Where
        // the two would join into one cluster, as a kana and a voicing mark
        // do, neither could be marked without the other.
        if !ca.is_empty() && !cb.is_empty() {
            let joined = [&old.text[hunk.old.clone()], b[cb.start].text].concat();
            if !text::is_boundary(&joined, hunk.old.len()) {
                return None;
            }
        }
        out.push(hunk);
    }
    Some(out)
}

fn changes_by_alignment(a: &[Unit<'_>], b: &[Unit<'_>]) -> Vec<UnitChange> {
    let mut changed = Vec::new();
    let (mut i, mut j) = (0, 0);
    let end = seq::Run { a_start: a.len(), b_start: b.len(), len: 0 };
    for run in common_runs(a, b).iter().chain([&end]) {
        if run.a_start > i || run.b_start > j {
            push_absorbing_coincidences(&mut changed, (i..run.a_start, j..run.b_start));
        }
        (i, j) = (run.a_start + run.len, run.b_start + run.len);
    }
    changed
}

fn changes_by_position(a: &[Unit<'_>], b: &[Unit<'_>]) -> Vec<UnitChange> {
    let end = |unit: &Unit<'_>| unit.start + unit.text.len();
    let mut changed = Vec::new();
    let (mut i, mut j) = (0, 0);
    let mut change_start = None;
    while i < a.len() && j < b.len() {
        if a[i].start == b[j].start && a[i] == b[j] {
            if let Some((si, sj)) = change_start.take() {
                changed.push((si..i, sj..j));
            }
            (i, j) = (i + 1, j + 1);
            continue;
        }
        change_start.get_or_insert((i, j));
        let (old_end, new_end) = (end(&a[i]), end(&b[j]));
        i += usize::from(old_end <= new_end);
        j += usize::from(new_end <= old_end);
    }
    if let Some((si, sj)) = change_start {
        changed.push((si..a.len(), sj..b.len()));
    }
    changed
}

fn common_runs(a: &[Unit<'_>], b: &[Unit<'_>]) -> Vec<seq::Run> {
    let window_hash = |window: &[Unit<'_>]| Some(window.iter().fold(0u64, |h, unit| h.rotate_left(21) ^ unit.hash));
    let windows_a = a.windows(ANCHOR_WINDOW).map(window_hash);
    let windows_b = b.windows(ANCHOR_WINDOW).map(window_hash);
    let mut anchors = seq::patience_anchors(windows_a, windows_b);
    anchors.retain(|&(i, j)| a[i] == b[j]);
    let mut runs = Vec::new();
    for stretch in seq::stretches_between(anchors, 0..a.len(), 0..b.len()) {
        seq::myers_common(stretch.a, stretch.b, |i, j| a[i] == b[j], &mut runs);
        if let Some((i, j)) = stretch.anchor_after {
            seq::push_or_extend(&mut runs, seq::Run { a_start: i, b_start: j, len: 1 });
        }
    }
    runs
}

fn push_absorbing_coincidences(changed: &mut Vec<UnitChange>, mut change: UnitChange) {
    let size = |(a, b): &UnitChange| a.len().max(b.len());
    while let Some(before) = changed.last() {
        let kept_between = change.0.start - before.0.end;
        let coincidence = kept_between <= LONGEST_COINCIDENCE && kept_between <= size(before).min(size(&change));
        if !coincidence {
            break;
        }
        change = (before.0.start..change.0.end, before.1.start..change.1.end);
        changed.pop();
    }
    changed.push(change);
}
