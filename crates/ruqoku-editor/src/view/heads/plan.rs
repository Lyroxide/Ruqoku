//! What the margin holds from one frame to the next: the notes near the view
//! and their places. What is in view stays where it is while the view moves
//! and more notes come near. An edit that moves the notes against each other
//! finds them all new places.

use std::collections::HashMap;

use gpui_kit::SharedString;

use ruqoku_core::comments::Kind;
use ruqoku_core::project::WritingMode;

use super::placing::{Bounds, LINE, Spot, TAG, Want, place, same_line};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Synopsis,
    Revision,
    Foreshadowing,
    Link,
    Illustration,
}

impl Topic {
    pub fn of(kind: &Kind) -> Topic {
        match kind {
            Kind::Revision { .. } => Topic::Revision,
            Kind::Foreshadowing { .. } => Topic::Foreshadowing,
            Kind::Link(_) => Topic::Link,
            Kind::Illustration(_) => Topic::Illustration,
        }
    }
}

/// A comment of one of the documents shown, or the synopsis of one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteId {
    pub src: usize,
    pub comment: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub id: NoteId,
    pub topic: Topic,
    /// Whether it is resolved or paid off, for the kinds that can be.
    pub done: Option<bool>,
    pub text: SharedString,
    /// Where along the line its passage starts.
    pub passage: f32,
    /// Which it is of the several of its kind on one line.
    pub number: Option<usize>,
    /// How many lines all of it takes.
    pub whole: usize,
    /// Where the line it belongs to starts, or the title.
    pub row: f32,
    pub want: Want,
}

/// Places in it are across the lines from `base`.
#[derive(Clone, Debug)]
pub struct Plan {
    pub mode: WritingMode,
    /// How long a line of a note is.
    pub length: f32,
    pub bounds: Bounds,
    /// Where the first of the lines that were looked through starts, and
    /// where the last one ends.
    pub base: f32,
    pub end: f32,
    pub notes: Vec<Note>,
    pub spots: Vec<Spot>,
}

/// What rounding may move a place by in a long text.
const NUDGE: f32 = 0.2;

fn about(a: f32, b: f32) -> bool {
    a == b || (a - b).abs() < NUDGE
}

impl Plan {
    fn wants(&self) -> Vec<Want> {
        self.notes.iter().map(|n| n.want).collect()
    }

    /// Finds the notes their places. `view` is the part of the text that is
    /// on the screen.
    pub fn settled(mut self, before: Option<&Plan>, view: (f32, f32)) -> Plan {
        let wants = self.wants();
        self.spots = match before.and_then(|b| self.held(b, &wants, view)) {
            Some((spots, true)) => spots,
            Some((spots, false)) => place(&wants, &self.bounds, spots),
            None => place(&wants, &self.bounds, Vec::new()),
        };
        self
    }

    /// The places from `before` that still hold: all of them, or those in
    /// view if the view moved on to other notes. `None` if the notes both
    /// know changed or moved against each other.
    fn held(&self, before: &Plan, wants: &[Want], view: (f32, f32)) -> Option<(Vec<Spot>, bool)> {
        let (new, old) = (&self.bounds, &before.bounds);
        if (self.mode, self.length, new.marks, new.pitch) != (before.mode, before.length, old.marks, old.pitch) {
            return None;
        }
        // The text before them may have grown.
        let known_then: HashMap<&NoteId, &Note> = before.notes.iter().map(|o| (&o.id, o)).collect();
        let grown = self.notes.iter().find_map(|n| {
            let o = known_then.get(&n.id)?;
            Some(self.base + n.want.at - before.base - o.want.at)
        })?;
        let both = (self.base.max(before.base + grown) - 0.5)..(self.end.min(before.end + grown) - 0.5);
        let known = |p: &Plan, by: f32| -> Vec<usize> {
            (0..p.notes.len()).filter(|&i| both.contains(&(p.base + p.notes[i].row + by))).collect()
        };
        let (now, then) = (known(self, 0.0), known(before, grown));
        let same = |i: usize, j: usize| {
            let (n, o) = (&self.notes[i], &before.notes[j]);
            let as_much = (n.want.rank, n.want.lines, n.want.folded) == (o.want.rank, o.want.lines, o.want.folded);
            n.id == o.id && as_much && about(self.base + n.want.at, before.base + o.want.at + grown)
        };
        if now.len() != then.len() || !now.iter().zip(&then).all(|(&i, &j)| same(i, j)) {
            return None;
        }
        let edge = |a: f32, b: f32| about(self.base + a, before.base + b + grown);
        let all = now.len() == self.notes.len()
            && then.len() == before.notes.len()
            && edge(new.from, old.from)
            && edge(new.to, old.to);
        let spots = before.spots.iter().filter_map(|s| {
            let is_now = |j: &usize| Some(now[then.binary_search(j).ok()?]);
            let notes = s.notes.iter().map(is_now).collect::<Option<Vec<usize>>>()?;
            let strayed = s.pos - before.notes[s.notes[0]].want.at;
            let spot = Spot { pos: wants[notes[0]].at + strayed, notes, kept: !all, ..s.clone() };
            let from = self.base + spot.pos;
            let in_view = from < view.1 && from + spot.length(wants) > view.0;
            (all || in_view).then_some(spot)
        });
        Some((spots.collect(), all))
    }

    pub fn note(&self, id: &NoteId) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == *id)
    }
}

/// Numbers the notes of one kind that belong to one line, so that each can be
/// found at its words.
pub fn number(notes: &mut [Note]) {
    const TOPICS: usize = Topic::Illustration as usize + 1;
    // In the order of the text, so those of one line follow each other.
    for line in notes.chunk_by_mut(|a, b| same_line(a.want.stem, b.want.stem)) {
        let (mut all, mut before) = ([0; TOPICS], [0; TOPICS]);
        for n in line.iter() {
            all[n.topic as usize] += 1;
        }
        for n in line {
            let topic = n.topic as usize;
            before[topic] += 1;
            n.number = (all[topic] > 1).then_some(before[topic]);
        }
    }
}

/// What of a written note shows: whole lines, or nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub from: f32,
    pub to: f32,
    /// Whether the line that names its kind shows.
    pub tag: bool,
    pub all: bool,
}

/// What shows of a note that starts at `from` in a view as wide as `view`.
pub fn part(from: f32, lines: usize, view: f32) -> Option<Part> {
    let shows = |a: f32, b: f32| a >= -0.75 && b <= view + 0.75;
    let line = |k: usize| from + TAG + k as f32 * LINE;
    let first = (0..lines).find(|&k| shows(line(k), line(k + 1)))?;
    let last = (first..lines).take_while(|&k| shows(line(k), line(k + 1))).last()?;
    let tag = first == 0 && shows(from, from + TAG);
    let start = if tag { from } else { line(first) };
    Some(Part { from: start, to: line(last + 1), tag, all: tag && last + 1 == lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PITCH: f32 = 44.0;

    /// The notes of the lines `from..to`, two to every third line.
    fn plan(from: usize, to: usize, first_line: f32) -> Plan {
        let notes = (from..to).filter(|l| l % 3 == 0).flat_map(|l| {
            let row = (l - from) as f32 * PITCH;
            (0..2).map(move |k| {
                let stem = row + 12.0;
                let want = Want { at: stem - TAG / 2.0, stem: Some(stem), rank: 1, lines: 3, folded: None };
                Note {
                    id: NoteId { src: 0, comment: Some(format!("{l}-{k}")) },
                    topic: Topic::Revision,
                    done: Some(false),
                    text: "".into(),
                    passage: 0.0,
                    number: None,
                    whole: 3,
                    row,
                    want,
                }
            })
        });
        let bounds = Bounds { marks: false, pitch: PITCH, from: f32::NEG_INFINITY, to: f32::INFINITY };
        let base = first_line + from as f32 * PITCH;
        let end = first_line + to as f32 * PITCH;
        let mode = WritingMode::Vertical;
        Plan { mode, length: 130.0, bounds, base, end, notes: notes.collect(), spots: Vec::new() }
    }

    fn places(p: &Plan, view: (f32, f32)) -> Vec<(NoteId, f32, usize, bool)> {
        let wants = p.wants();
        let seen = |s: &&Spot| p.base + s.pos < view.1 && p.base + s.pos + s.length(&wants) > view.0;
        let place = |s: &Spot| (p.notes[s.notes[0]].id.clone(), p.base + s.pos, s.lines, s.folded);
        p.spots.iter().filter(seen).map(place).collect()
    }

    #[test]
    fn notes_in_view_stay_while_the_view_moves() {
        let line = |l: usize| l as f32 * PITCH;
        let mut last = plan(40, 100, 0.0).settled(None, (line(60), line(80)));
        for step in 1..30 {
            let view = (line(60 + step), line(80 + step));
            let next = plan(40 + step, 100 + step, 0.0).settled(Some(&last), view);
            let (before, now) = (places(&last, view), places(&next, view));
            assert!(!before.is_empty());
            for b in &before {
                assert!(now.iter().any(|n| (&n.0, n.2, n.3) == (&b.0, b.2, b.3) && about(n.1, b.1)), "{step}: {b:?}");
            }
            last = next;
        }
    }

    #[test]
    fn notes_move_with_the_text_when_it_grows_before_them() {
        let view = (60.0 * PITCH, 80.0 * PITCH);
        let before = plan(40, 100, 0.0).settled(None, view);
        let after = plan(40, 100, 3.0 * PITCH).settled(Some(&before), view);
        let grown: Vec<f32> = after.spots.iter().zip(&before.spots).map(|(a, b)| a.pos - b.pos).collect();
        assert!(grown.iter().all(|g| g.abs() < 0.01), "as far from where the text starts: {grown:?}");
        assert!(after.spots.iter().all(|s| !s.kept), "nothing was placed anew");
    }

    #[test]
    fn a_note_gone_or_changed_gives_the_others_new_places() {
        let view = (60.0 * PITCH, 80.0 * PITCH);
        let before = plan(40, 100, 0.0).settled(None, view);
        let fresh = |change: &dyn Fn(&mut Plan)| {
            let make = || {
                let mut p = plan(40, 100, 0.0);
                change(&mut p);
                p
            };
            (make().settled(Some(&before), view).spots, make().settled(None, view).spots)
        };
        let (after, anew) = fresh(&|p| drop(p.notes.remove(20)));
        assert_eq!(after, anew);
        let (after, anew) = fresh(&|p| p.notes[20].want.lines = 1);
        assert_eq!(after, anew);
        let (after, anew) = fresh(&|p| p.notes.iter_mut().skip(20).for_each(|n| n.want.at += PITCH));
        assert_eq!(after, anew);
        let (after, _) = fresh(&|_| {});
        assert_eq!(after, before.spots);
    }

    #[test]
    fn several_of_one_kind_on_one_line_are_numbered() {
        let mut p = plan(0, 7, 0.0);
        p.notes[1].topic = Topic::Link;
        p.notes[3].topic = Topic::Link;
        p.notes[2].topic = Topic::Link;
        number(&mut p.notes);
        let numbers: Vec<Option<usize>> = p.notes.iter().map(|n| n.number).collect();
        assert_eq!(numbers, [None, None, Some(1), Some(2), Some(1), Some(2)]);
    }

    #[test]
    fn a_note_half_out_of_view_shows_whole_lines_or_nothing() {
        let shown = |from: f32| part(from, 3, 200.0).map(|p| (p.from, p.to, p.tag, p.all));
        assert_eq!(shown(40.0), Some((40.0, 135.0, true, true)));
        assert_eq!(shown(-5.0), Some((15.0, 90.0, false, false)), "without its name");
        assert_eq!(shown(-30.0), Some((15.0, 65.0, false, false)));
        assert_eq!(shown(-80.0), None);
        assert_eq!(shown(120.0), Some((120.0, 190.0, true, false)));
        assert_eq!(shown(160.0), None, "a name alone says nothing");
        assert_eq!(shown(-0.5), Some((-0.5, 94.5, true, true)));
    }
}
