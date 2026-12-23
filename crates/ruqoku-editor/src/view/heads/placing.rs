//! Where each note in the margin stands along the text, and how much of it is
//! written. Notes keep the order of what they are about and never overlap.
//! Each is as near its own line as the others let it be. Where a crowd would
//! push one too far, or past the end of the page where nothing would scroll
//! to it, the longest notes are cut short, and if that isn't enough the least
//! urgent fold into round marks.
//!
//! Places run across the lines, the way they are read.

/// From one line of a note to the next.
pub const LINE: f32 = 25.0;
/// What the line that names a note's kind takes of it.
pub const TAG: f32 = 20.0;
/// How wide a round mark is.
pub const MARK: f32 = 24.0;
/// Between two notes, and between two round marks.
pub const GAP: f32 = 16.0;
const BETWEEN_MARKS: f32 = 6.0;
/// How many lines of the text a note may stray from its own.
pub const REACH: f32 = 7.5;
/// The most lines of a note that are written, however much room it has.
pub const MOST: usize = 12;
/// What a crowd's notes are cut to at first, and at last.
const CUT_FIRST: usize = 4;
const CUT_LAST: usize = 2;
/// What rounding may take of a gap.
const SLACK: f32 = 0.05;

/// A note that asks for a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    /// Where it would stand if it were the only one.
    pub at: f32,
    /// The middle of the ruled line its thread comes down on. A synopsis
    /// belongs to a whole document and has none.
    pub stem: Option<f32>,
    /// The note with the highest is the first to give way.
    pub rank: u8,
    pub lines: usize,
    /// What it takes when folded, if that is more than a round mark.
    pub folded: Option<f32>,
}

/// The place of a note, or of a round mark that stands for several notes on
/// one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// The notes, by where they are in the list of all.
    pub notes: Vec<usize>,
    pub pos: f32,
    /// How many lines are written.
    pub lines: usize,
    pub folded: bool,
    /// It was here before and is in view, so it stays.
    pub kept: bool,
}

/// How far apart the notes may stand, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// Only round marks, whatever room there is.
    pub marks: bool,
    /// From one line of the text to the next.
    pub pitch: f32,
    /// The first and the last place there is, endless where the text goes on.
    pub from: f32,
    pub to: f32,
}

pub fn same_line(a: Option<f32>, b: Option<f32>) -> bool {
    a.zip(b).is_some_and(|(a, b)| (a - b).abs() < 1.0)
}

impl Spot {
    /// What it takes across the lines.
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

    /// What is left between it and the next one past the gap they need.
    fn room(&self, next: &Spot, wants: &[Want]) -> f32 {
        next.pos - self.pos - self.length(wants) - self.gap(next)
    }

    /// Where it would stand if it were the only one. The middle of a round
    /// mark is over the line, as the middle of a written note's first is.
    fn aim(&self, wants: &[Want]) -> f32 {
        let want = &wants[self.notes[0]];
        let round = self.folded && want.stem.is_some();
        want.at + if round { (TAG - MARK) / 2.0 } else { 0.0 }
    }

    /// How far it strayed. A synopsis has no thread that would lead back to
    /// its place, so it counts for more.
    fn strayed(&self, wants: &[Want]) -> f32 {
        let want = &wants[self.notes[0]];
        (self.pos - want.at).abs() * if want.stem.is_none() { 2.2 } else { 1.0 }
    }
}

/// Finds a place for each of `wants`, which come in the order of the text.
/// `kept` are places from before, in the same order, that stay as they are if
/// the rest can go round them.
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

/// Turns note `k` into a round mark, or adds it to the one its line has.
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

/// The middle one of `sorted`, or the later of the two in the middle.
fn median(sorted: &[f32]) -> f32 {
    sorted[sorted.len() / 2]
}

/// Moves each of `list` as near to where it wants to be as the order and the
/// gaps allow. Neighbours that would collide move as one, to the median of
/// what they want.
fn settle(list: &mut [Spot], wants: &[Want], from: f32, to: f32) {
    // How far each is from the first when they stand close together.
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
            // Pushed in by the edge, it goes on to where one of its notes
            // stands straight over its line, if that is near.
            let straight = block.iter().copied().find(|&b| b >= at);
            at = straight.filter(|&b| b - at < TAG && b <= last).unwrap_or(at);
        }
        least = at;
        for (s, offset) in spots.by_ref().take(block.len()) {
            s.pos = at + offset;
        }
    }
}

/// Makes room in each crowd that pushes a note too far, by one step. Returns
/// whether there was any to make.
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
    let rank = |i: usize| wants[crowd[i].notes[0]].rank;
    let longest = written.iter().copied().max_by_key(|&i| (crowd[i].lines, rank(i)))?;
    let least_urgent = written.iter().copied().max_by(|&a, &b| {
        let strayed = |i: usize| crowd[i].strayed(wants);
        rank(a).cmp(&rank(b)).then(strayed(a).total_cmp(&strayed(b)))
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

    /// Numbers that look random and are the same on every run.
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
        Want { at: stem - TAG / 2.0, stem: Some(stem), rank: 1, lines, folded: None }
    }

    fn synopsis(line: usize, lines: usize) -> Want {
        Want { at: line as f32 * PITCH + 16.0, stem: None, rank: 2, lines, folded: Some(66.0) }
    }

    /// A made-up text's notes: a few on some lines, none on most.
    pub fn made_up(dice: &mut Dice, pitch: f32) -> Vec<Want> {
        let (notes, span) = (1 + dice.below(30), dice.one_of(&[5, 15, 30, 60]));
        let mut wants: Vec<Want> = (0..notes)
            .map(|_| {
                let line = dice.below(span) as f32 * pitch;
                if dice.below(7) == 0 {
                    let (at, lines) = (line + 16.0, 1 + dice.below(MOST));
                    return Want { at, stem: None, rank: 2, lines, folded: Some(66.0) };
                }
                let stem = line + 11.5;
                let (rank, lines) = (dice.one_of(&[1, 1, 3]), 1 + dice.below(8));
                Want { at: stem - TAG / 2.0, stem: Some(stem), rank, lines, folded: None }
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
            wants[k].rank = 3;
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
        // Twenty lines after a title, each with a short note, on a page of
        // twenty-five. Written out they take 1204 px of its 1084.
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
            // At first only the notes in the first half are known.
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
