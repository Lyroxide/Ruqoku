pub const LINE: f32 = 25.0;
pub const TAG: f32 = 20.0;
pub const MARK: f32 = 24.0;
pub const GAP: f32 = 16.0;
const BETWEEN_MARKS: f32 = 6.0;
pub const REACH: f32 = 7.5;
pub const MOST: usize = 12;
const CUT_FIRST: usize = 4;
const CUT_LAST: usize = 2;
const SLACK: f32 = 0.05;
const STRAY_WEIGHT_WITHOUT_THREAD: f32 = 2.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Folds {
    Last,
    Second,
    First,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub at: f32,
    pub stem: Option<f32>,
    pub folds: Folds,
    pub lines: usize,
    pub folded: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub notes: Vec<usize>,
    pub pos: f32,
    pub lines: usize,
    pub folded: bool,
    pub kept: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub marks: bool,
    pub pitch: f32,
    pub from: f32,
    pub to: f32,
}

pub fn same_line(a: Option<f32>, b: Option<f32>) -> bool {
    a.zip(b).is_some_and(|(a, b)| (a - b).abs() < 1.0)
}

impl Spot {
    pub fn length(&self, wants: &[Want]) -> f32 {
        if self.folded {
            wants[self.notes[0]].folded.unwrap_or(MARK)
        } else {
            TAG + self.lines as f32 * LINE
        }
    }

    fn gap(&self, next: &Spot) -> f32 {
        if self.folded && next.folded { BETWEEN_MARKS } else { GAP }
    }

    fn room(&self, next: &Spot, wants: &[Want]) -> f32 {
        next.pos - self.pos - self.length(wants) - self.gap(next)
    }

    fn aim(&self, wants: &[Want]) -> f32 {
        let want = &wants[self.notes[0]];
        let round = self.folded && want.stem.is_some();
        want.at + if round { (TAG - MARK) / 2.0 } else { 0.0 }
    }

    fn strayed(&self, wants: &[Want]) -> f32 {
        let want = &wants[self.notes[0]];
        (self.pos - want.at).abs() * if want.stem.is_none() { STRAY_WEIGHT_WITHOUT_THREAD } else { 1.0 }
    }
}

pub fn place(wants: &[Want], bounds: &Bounds, kept: Vec<Spot>) -> Vec<Spot> {
    let around = !kept.is_empty();
    let list = attempt(wants, bounds, kept);
    if around && !fits(&list, wants, bounds) { attempt(wants, bounds, Vec::new()) } else { list }
}

fn fits(list: &[Spot], wants: &[Want], bounds: &Bounds) -> bool {
    apart(list, wants) && on_the_page(list, wants, bounds)
}

fn apart(list: &[Spot], wants: &[Want]) -> bool {
    list.windows(2).all(|w| w[0].room(&w[1], wants) >= -SLACK)
}

fn on_the_page(list: &[Spot], wants: &[Want], bounds: &Bounds) -> bool {
    list.iter().all(|s| s.pos >= bounds.from - SLACK && s.pos + s.length(wants) <= bounds.to + SLACK)
}

fn attempt(wants: &[Want], bounds: &Bounds, kept: Vec<Spot>) -> Vec<Spot> {
    let mut stays = vec![false; wants.len()];
    for &n in kept.iter().flat_map(|s| &s.notes) {
        stays[n] = true;
    }
    let mut list = kept;
    for (i, w) in wants.iter().enumerate().filter(|(i, _)| !stays[*i]) {
        list.push(Spot { notes: vec![i], pos: w.at, lines: w.lines, folded: false, kept: false });
    }
    list.sort_by_key(|s| s.notes[0]);
    if bounds.marks {
        for i in (0..wants.len()).filter(|&i| !stays[i]) {
            fold(&mut list, wants, i);
        }
    }
    for _ in 0..4 * wants.len() + 4 {
        settle_between_kept(&mut list, wants, bounds);
        if bounds.marks || !relieve_crowds(&mut list, wants, bounds) {
            break;
        }
    }
    list
}

fn fold(list: &mut Vec<Spot>, wants: &[Want], k: usize) {
    let Some(i) = list.iter().position(|s| s.notes[0] == k && !s.folded) else { return };
    let mark = |s: &Spot| s.folded && !s.kept && same_line(wants[s.notes[0]].stem, wants[k].stem);
    if let Some(j) = list.iter().position(mark) {
        let mut notes = std::mem::take(&mut list[i].notes);
        notes.append(&mut list[j].notes);
        notes.sort_unstable();
        list[j].notes = notes;
        list.remove(i);
        list.sort_by_key(|s| s.notes[0]);
    } else {
        list[i].folded = true;
    }
}

fn settle_between_kept(list: &mut [Spot], wants: &[Want], bounds: &Bounds) {
    let mut i = 0;
    while i < list.len() {
        if list[i].kept {
            i += 1;
            continue;
        }
        let end = (i..list.len()).find(|&j| list[j].kept).unwrap_or(list.len());
        let from = match i.checked_sub(1).map(|p| &list[p]) {
            Some(before) => before.pos + before.length(wants) + before.gap(&list[i]),
            None => bounds.from,
        };
        let to = match list.get(end) {
            Some(after) => after.pos - list[end - 1].gap(after),
            None => bounds.to,
        };
        settle(&mut list[i..end], wants, from, to);
        i = end;
    }
}

fn median(sorted: &[f32]) -> f32 {
    sorted[sorted.len() / 2]
}

fn settle(list: &mut [Spot], wants: &[Want], from: f32, to: f32) {
    let mut offsets = Vec::with_capacity(list.len());
    let mut end = 0.0;
    for (i, s) in list.iter().enumerate() {
        if i > 0 {
            end += list[i - 1].gap(s);
        }
        offsets.push(end);
        end += s.length(wants);
    }
    let mut blocks: Vec<Vec<f32>> = Vec::new();
    for (s, offset) in list.iter().zip(&offsets) {
        blocks.push(vec![s.aim(wants) - offset]);
        while blocks.len() > 1 && median(&blocks[blocks.len() - 2]) > median(&blocks[blocks.len() - 1]) {
            let next = blocks.pop().unwrap_or_default();
            if let Some(block) = blocks.last_mut() {
                block.extend(next);
                block.sort_by(f32::total_cmp);
            }
        }
    }
    let last = from.max(to - end);
    let mut least = from;
    let mut spots = list.iter_mut().zip(&offsets);
    for block in &blocks {
        let wanted = median(block);
        let mut at = wanted.min(last).max(least);
        if at > wanted {
            let straight = block.iter().copied().find(|&b| b >= at);
            at = straight.filter(|&b| b - at < TAG && b <= last).unwrap_or(at);
        }
        least = at;
        for (s, offset) in spots.by_ref().take(block.len()) {
            s.pos = at + offset;
        }
    }
}

fn relieve_crowds(list: &mut Vec<Spot>, wants: &[Want], bounds: &Bounds) -> bool {
    let mut relieved = false;
    let mut folding = Vec::new();
    let mut i = 0;
    while i < list.len() {
        let apart = (i + 1..list.len()).find(|&j| list[j - 1].room(&list[j], wants) >= 0.5);
        let end = apart.unwrap_or(list.len());
        match relieve(&mut list[i..end], wants, bounds) {
            Some(Relief::Cut) => relieved = true,
            Some(Relief::Fold(k)) => folding.push(k),
            None => {}
        }
        i = end;
    }
    relieved |= !folding.is_empty();
    for k in folding {
        fold(list, wants, k);
    }
    relieved
}

enum Relief {
    Cut,
    Fold(usize),
}

fn relieve(crowd: &mut [Spot], wants: &[Want], bounds: &Bounds) -> Option<Relief> {
    // From the last, since `max_by` takes the last of equals and the first
    // is to give way.
    let written: Vec<usize> = (0..crowd.len()).rev().filter(|&i| !crowd[i].kept && !crowd[i].folded).collect();
    let folds = |i: usize| wants[crowd[i].notes[0]].folds;
    let longest = written.iter().copied().max_by_key(|&i| (crowd[i].lines, folds(i)))?;
    let least_urgent = written.iter().copied().max_by(|&a, &b| {
        let strayed = |i: usize| crowd[i].strayed(wants);
        folds(a).cmp(&folds(b)).then(strayed(a).total_cmp(&strayed(b)))
    })?;
    let worst = crowd.iter().filter(|s| !s.kept).map(|s| s.strayed(wants)).fold(0.0, f32::max);
    let near = |lines: f32| worst <= lines * bounds.pitch;
    let settled = near(0.6) || (near(REACH) && crowd[longest].lines <= CUT_FIRST);
    if settled && fits(crowd, wants, bounds) {
        return None;
    }
    let folding = crowd[least_urgent].notes[0];
    let lines = &mut crowd[longest].lines;
    if *lines > CUT_FIRST {
        *lines = CUT_FIRST;
    } else if *lines > CUT_LAST {
        *lines -= 1;
    } else {
        return Some(Relief::Fold(folding));
    }
    Some(Relief::Cut)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub struct Dice(u64);

    impl Dice {
        pub fn new(seed: u64) -> Dice {
            Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
        }

        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 >> 11
        }

        pub fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        pub fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
            of[self.below(of.len())]
        }
    }

    const PITCH: f32 = 44.0;
    const ENDLESS: Bounds = Bounds { marks: false, pitch: PITCH, from: f32::NEG_INFINITY, to: f32::INFINITY };

    fn on_line(line: usize, lines: usize) -> Want {
        let stem = line as f32 * PITCH + 11.5;
        Want { at: stem - TAG / 2.0, stem: Some(stem), folds: Folds::Last, lines, folded: None }
    }

    fn synopsis(line: usize, lines: usize) -> Want {
        Want { at: line as f32 * PITCH + 16.0, stem: None, folds: Folds::Second, lines, folded: Some(66.0) }
    }

    pub fn made_up(dice: &mut Dice, pitch: f32) -> Vec<Want> {
        let (notes, span) = (1 + dice.below(30), dice.one_of(&[5, 15, 30, 60]));
        let mut wants: Vec<Want> = (0..notes)
            .map(|_| {
                let line = dice.below(span) as f32 * pitch;
                if dice.below(7) == 0 {
                    let (at, lines) = (line + 16.0, 1 + dice.below(MOST));
                    return Want { at, stem: None, folds: Folds::Second, lines, folded: Some(66.0) };
                }
                let stem = line + 11.5;
                let (folds, lines) = (dice.one_of(&[Folds::Last, Folds::Last, Folds::First]), 1 + dice.below(8));
                Want { at: stem - TAG / 2.0, stem: Some(stem), folds, lines, folded: None }
            })
            .collect();
        wants.sort_by(|a, b| a.at.total_cmp(&b.at));
        wants
    }

    fn check(list: &[Spot], wants: &[Want], bounds: &Bounds, case: &str) {
        let mut all: Vec<usize> = list.iter().flat_map(|s| s.notes.clone()).collect();
        assert!(list.windows(2).all(|w| w[0].notes[0] < w[1].notes[0]), "{case}: out of order: {list:?}");
        all.sort_unstable();
        assert!(all.into_iter().eq(0..wants.len()), "{case}: a note is lost: {list:?}");
        assert!(apart(list, wants), "{case}: two notes overlap: {list:?}");
        let folded = list.iter().all(|s| s.folded);
        assert!(folded || on_the_page(list, wants, bounds), "{case}: one is out of reach: {list:?}");
        for s in list {
            assert!(s.pos >= bounds.from - SLACK, "{case}: before the start: {s:?}");
            let whole = wants[s.notes[0]].lines;
            let written = s.notes.len() == 1 && s.lines <= whole && (s.lines == whole || s.lines >= CUT_LAST);
            assert!(s.folded || written, "{case}: {s:?}");
        }
    }

    #[test]
    fn a_note_alone_stands_straight_over_its_line_as_long_as_it_is() {
        let wants = [on_line(3, 9), synopsis(20, MOST), on_line(40, 1)];
        let list = place(&wants, &ENDLESS, Vec::new());
        for (s, w) in list.iter().zip(&wants) {
            assert_eq!((s.pos, s.lines, s.folded), (w.at, w.lines, false));
        }
    }

    #[test]
    fn notes_on_one_line_fan_out_round_it() {
        let wants = [on_line(10, 2), on_line(10, 2), on_line(10, 2)];
        let list = place(&wants, &ENDLESS, Vec::new());
        assert_eq!(list[1].pos, wants[1].at, "the one in the middle is over the line");
        let step = TAG + 2.0 * LINE + GAP;
        assert_eq!((list[0].pos, list[2].pos), (wants[0].at - step, wants[2].at + step));
        assert!(list.iter().all(|s| !s.folded && s.lines == 2));
    }

    #[test]
    fn a_crowd_is_cut_before_it_is_folded() {
        let long = |n: usize| -> Vec<Want> { (0..n).map(|_| on_line(30, 8)).collect() };
        let few = place(&long(3), &ENDLESS, Vec::new());
        assert!(few.iter().all(|s| !s.folded && s.lines == CUT_FIRST), "{few:?}");
        let more = place(&long(8), &ENDLESS, Vec::new());
        assert!(more.iter().any(|s| s.lines < CUT_FIRST), "{more:?}");
        let many = place(&long(16), &ENDLESS, Vec::new());
        let marks: Vec<&Spot> = many.iter().filter(|s| s.folded).collect();
        assert_eq!(marks.len(), 1, "one line has one mark: {many:?}");
        assert!(marks[0].notes.len() > 1 && many.len() > 1, "{many:?}");
    }

    #[test]
    fn the_least_urgent_note_folds_first() {
        let mut wants: Vec<Want> = (0..12).map(|_| on_line(30, 2)).collect();
        for k in [3, 7] {
            wants[k].folds = Folds::First;
        }
        let list = place(&wants, &ENDLESS, Vec::new());
        let folded: Vec<usize> = list.iter().filter(|s| s.folded).flat_map(|s| s.notes.clone()).collect();
        assert!(folded.contains(&3) && folded.contains(&7), "{list:?}");
    }

    #[test]
    fn a_low_margin_has_one_round_mark_for_each_line() {
        let wants = [synopsis(0, 5), on_line(2, 3), on_line(2, 1), on_line(9, 8)];
        let list = place(&wants, &Bounds { marks: true, ..ENDLESS }, Vec::new());
        assert!(list.iter().all(|s| s.folded));
        assert_eq!(list.iter().map(|s| s.notes.len()).collect::<Vec<_>>(), [1, 2, 1]);
        assert_eq!(list[0].length(&wants), 66.0, "a synopsis keeps its name");
        assert_eq!(Some(list[2].pos + MARK / 2.0), wants[3].stem, "over the middle of the ruled line");
    }

    #[test]
    fn a_note_at_an_edge_moves_in() {
        let end = 40.0 * PITCH;
        let wants = [on_line(0, 2), on_line(39, 4)];
        let list = place(&wants, &Bounds { from: 6.0, to: end, ..ENDLESS }, Vec::new());
        assert_eq!(list[0].pos, 6.0);
        assert_eq!(list[1].pos + list[1].length(&wants), end);
    }

    #[test]
    fn a_short_page_has_all_its_notes_on_it() {
        let wants: Vec<Want> = (3..23).map(|line| on_line(line, 1)).collect();
        let bounds = Bounds { from: -25.5, to: 1058.5, ..ENDLESS };
        let list = place(&wants, &bounds, Vec::new());
        check(&list, &wants, &bounds, "a short page");
        assert!(on_the_page(&list, &wants, &bounds), "{list:?}");
        let folded = list.iter().filter(|s| s.folded).count();
        assert!((1..=8).contains(&folded), "no more than it takes: {folded} of {list:?}");
    }

    #[test]
    fn made_up_notes_keep_their_order_and_never_overlap() {
        for seed in 0..3000 {
            let dice = &mut Dice::new(seed);
            let pitch = dice.one_of(&[24.0, 29.0, 40.0, 44.0, 52.0]);
            let wants = made_up(dice, pitch);
            let last = wants.last().map_or(0.0, |w| w.at);
            let bounds = Bounds {
                marks: dice.below(5) == 0,
                pitch,
                from: -6.0,
                to: dice.one_of(&[f32::INFINITY, last + 30.0, last + 200.0, last + 900.0]),
            };
            let list = place(&wants, &bounds, Vec::new());
            check(&list, &wants, &bounds, &format!("{seed}"));
            if bounds.marks {
                continue;
            }
            for s in list.iter().filter(|s| !s.folded) {
                let strayed = s.strayed(&wants) / pitch;
                assert!(strayed <= REACH + 0.01, "{seed}: {strayed} lines from its own: {s:?}");
            }
        }
    }

    #[test]
    fn what_is_in_view_stays_when_more_notes_come_near() {
        let (mut stayed, mut moved) = (0, 0);
        for seed in 0..400 {
            let dice = &mut Dice::new(seed);
            let wants = made_up(dice, PITCH);
            let bounds = Bounds { from: -6.0, ..ENDLESS };
            let known = wants.len() / 2;
            let before = place(&wants[..known], &ENDLESS, Vec::new());
            let sure = before.len().saturating_sub(3);
            let kept: Vec<Spot> = before[..sure].iter().map(|s| Spot { kept: true, ..s.clone() }).collect();
            let from = kept.first().map_or(-6.0, |s| s.pos.min(-6.0));
            let bounds = Bounds { from, ..bounds };
            let list = place(&wants, &bounds, kept.clone());
            check(&list, &wants, &bounds, &format!("{seed}"));
            for s in &kept {
                if list.contains(s) { stayed += 1 } else { moved += 1 }
            }
        }
        assert!(moved * 50 < stayed, "{moved} moved, {stayed} stayed");
    }
}
