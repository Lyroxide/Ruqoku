use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

const EXACT_EDIT_BUDGET: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    pub a_start: usize,
    pub b_start: usize,
    pub len: usize,
}

pub(super) fn push_or_extend(runs: &mut Vec<Run>, run: Run) {
    match runs.last_mut() {
        Some(last) if last.a_start + last.len == run.a_start && last.b_start + last.len == run.b_start => {
            last.len += run.len;
        }
        _ => runs.push(run),
    }
}

#[derive(Clone, Copy, Default)]
struct Held {
    count: usize,
    last_at: usize,
}

pub(super) fn patience_anchors<K: Hash + Eq>(
    a: impl Iterator<Item = Option<K>>,
    b: impl Iterator<Item = Option<K>>,
) -> Vec<(usize, usize)> {
    let mut held: HashMap<K, [Held; 2]> = HashMap::new();
    let keys = a.enumerate().map(|(at, key)| (0, at, key)).chain(b.enumerate().map(|(at, key)| (1, at, key)));
    for (side, at, key) in keys {
        if let Some(key) = key {
            let by_side = &mut held.entry(key).or_default()[side];
            *by_side = Held { count: by_side.count + 1, last_at: at };
        }
    }
    let held_once_by_both = |[a, b]: [Held; 2]| (a.count == 1 && b.count == 1).then_some((a.last_at, b.last_at));
    let mut unique: Vec<(usize, usize)> = held.into_values().filter_map(held_once_by_both).collect();
    unique.sort_unstable();
    longest_rising_in_b(&unique)
}

fn longest_rising_in_b(sorted_by_a: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut pile_tops: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = Vec::with_capacity(sorted_by_a.len());
    for (pair, &(_, b)) in sorted_by_a.iter().enumerate() {
        let pile = pile_tops.partition_point(|&top| sorted_by_a[top].1 < b);
        previous.push(pile.checked_sub(1).map(|left| pile_tops[left]));
        if pile == pile_tops.len() {
            pile_tops.push(pair);
        } else {
            pile_tops[pile] = pair;
        }
    }
    let mut longest = Vec::with_capacity(pile_tops.len());
    let mut at = pile_tops.last().copied();
    while let Some(pair) = at {
        longest.push(sorted_by_a[pair]);
        at = previous[pair];
    }
    longest.reverse();
    longest
}

pub(super) struct Stretch {
    pub a: Range<usize>,
    pub b: Range<usize>,
    pub anchor_after: Option<(usize, usize)>,
}

pub(super) fn stretches_between(
    anchors: Vec<(usize, usize)>,
    a: Range<usize>,
    b: Range<usize>,
) -> impl Iterator<Item = Stretch> {
    let mut from = (a.start, b.start);
    anchors.into_iter().map(Some).chain([None]).map(move |anchor_after| {
        let until = anchor_after.unwrap_or((a.end, b.end));
        let stretch = Stretch { a: from.0..until.0, b: from.1..until.1, anchor_after };
        from = (until.0 + 1, until.1 + 1);
        stretch
    })
}

pub(super) fn myers_common(a: Range<usize>, b: Range<usize>, eq: impl Fn(usize, usize) -> bool, runs: &mut Vec<Run>) {
    let mut search = MyersSearch::default();
    let (mut i, mut j) = (a.start, b.start);
    while i < a.end && j < b.end {
        let (x, y) = search.cover_within_budget(a.end - i, b.end - j, |x, y| eq(i + x, j + y));
        for run in search.path_runs_reversed.drain(..).rev() {
            push_or_extend(runs, Run { a_start: i + run.a_start, b_start: j + run.b_start, len: run.len });
        }
        (i, j) = (i + x, j + y);
    }
}

struct Level {
    lowest_diagonal: isize,
    first: usize,
}

struct PathEnd {
    edits: isize,
    diagonal: isize,
    x: isize,
}

#[derive(Default)]
struct MyersSearch {
    furthest_x: Vec<Option<isize>>,
    levels: Vec<Level>,
    path_runs_reversed: Vec<Run>,
}

impl MyersSearch {
    fn cover_within_budget(&mut self, n: usize, m: usize, eq: impl Fn(usize, usize) -> bool) -> (usize, usize) {
        self.furthest_x.clear();
        self.levels.clear();
        let (n, m) = (n as isize, m as isize);
        let mut whole = None;
        'search: for edits in 0..=EXACT_EDIT_BUDGET as isize {
            let (lowest, highest) = diagonal_bounds(edits, n, m);
            self.levels.push(Level { lowest_diagonal: lowest, first: self.furthest_x.len() });
            for diagonal in (lowest..=highest).step_by(2) {
                let (entered, _) = self.entry(edits, diagonal, n, m);
                let x = entered.map(|mut x| {
                    while x < n && x - diagonal < m && eq(x as usize, (x - diagonal) as usize) {
                        x += 1;
                    }
                    x
                });
                self.furthest_x.push(x);
                if x == Some(n) && n - diagonal == m {
                    whole = Some(PathEnd { edits, diagonal, x: n });
                    break 'search;
                }
            }
        }
        let end = whole.unwrap_or_else(|| self.furthest_in_last_level());
        let mut diagonal = end.diagonal;
        for edits in (0..=end.edits).rev() {
            let (entered, from_diagonal) = self.entry(edits, diagonal, n, m);
            if let Some((entered, x)) = entered.zip(self.furthest_x_at(edits, diagonal))
                && x > entered
            {
                let (a_start, b_start) = (entered as usize, (entered - diagonal) as usize);
                self.path_runs_reversed.push(Run { a_start, b_start, len: (x - entered) as usize });
            }
            diagonal = from_diagonal;
        }
        (end.x as usize, (end.x - end.diagonal) as usize)
    }

    fn furthest_in_last_level(&self) -> PathEnd {
        let level = &self.levels[self.levels.len() - 1];
        let edits = self.levels.len() as isize - 1;
        let reached = self.furthest_x[level.first..].iter().zip((level.lowest_diagonal..).step_by(2));
        let reached = reached.filter_map(|(&x, diagonal)| Some(PathEnd { edits, diagonal, x: x? }));
        reached
            .max_by_key(|end| end.x + (end.x - end.diagonal))
            .expect("each unfinished edit path can advance at least one step")
    }

    fn furthest_x_at(&self, edits: isize, diagonal: isize) -> Option<isize> {
        let level = &self.levels[edits as usize];
        let until = self.levels.get(edits as usize + 1).map_or(self.furthest_x.len(), |next| next.first);
        let nth = usize::try_from(diagonal - level.lowest_diagonal).ok()? / 2;
        self.furthest_x[level.first..until].get(nth).copied().flatten()
    }

    fn entry(&self, edits: isize, diagonal: isize, n: isize, m: isize) -> (Option<isize>, isize) {
        if edits == 0 {
            return (Some(0), 0);
        }
        let after_removing = self.furthest_x_at(edits - 1, diagonal - 1).filter(|&x| x < n).map(|x| x + 1);
        let after_inserting = self.furthest_x_at(edits - 1, diagonal + 1).filter(|&x| x - (diagonal + 1) < m);
        if after_removing >= after_inserting { (after_removing, diagonal - 1) } else { (after_inserting, diagonal + 1) }
    }
}

fn diagonal_bounds(edits: isize, n: isize, m: isize) -> (isize, isize) {
    let diagonal_after = |removals: isize| removals - (edits - removals);
    (diagonal_after((edits - m).max(0)), diagonal_after(edits.min(n)))
}
