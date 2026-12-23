//! The threads that join the notes in the margin to the words they are
//! about: down from the note, across to the ruled line before its line of
//! text, and along that all the way to the head of the passage. Notes on one
//! line share its thread and part in the margin.
//!
//! A place is given as (across, along): across the lines the way they are
//! read, and along a line.

use super::placing::same_line;

/// The space between the notes and the frame, where threads turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    /// The edge of the notes that is nearest the text.
    pub edge: f32,
    pub depth: f32,
    /// How far from the edge the first thread turns, where there is room.
    pub first: f32,
    /// 1 where the text is past the notes along a line, -1 where it is
    /// before them.
    pub towards: f32,
}

/// The way from a note, or from a round mark that stands for several, to
/// its line.
#[derive(Clone, Debug, PartialEq)]
pub struct Lead<K> {
    /// Where it leaves the note.
    pub over: f32,
    pub from: f32,
    /// The middle of the ruled line it comes down on.
    pub stem: f32,
    /// Where along the line each of its passages starts, and what kind of
    /// note is about it.
    pub ends: Vec<(f32, K)>,
}

/// A straight piece of thread. One that notes of different kinds share has
/// no kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece<K> {
    pub a: (f32, f32),
    pub b: (f32, f32),
    pub kind: Option<K>,
}

/// Threads this close would look like one.
const NEAR: f32 = 4.0;

/// How far along each lead turns towards its line. Neighbours that lean the
/// same way turn one after the other, so that they pass without crossing.
/// `leads` come in the order of the text.
pub fn turns<K>(leads: &[Lead<K>], zone: &Zone) -> Vec<f32> {
    let shared = |a: &Lead<K>, b: &Lead<K>| same_line(Some(a.stem), Some(b.stem));
    let mut levels = vec![0_usize; leads.len()];
    let mut linked = vec![false; leads.len()];
    for i in 1..leads.len() {
        let (a, b) = (&leads[i - 1], &leads[i]);
        if b.over > b.stem && a.over > b.stem - NEAR {
            levels[i] = levels[i - 1] + usize::from(!shared(a, b));
            linked[i] = true;
        }
    }
    for i in (1..leads.len()).rev() {
        let (a, b) = (&leads[i - 1], &leads[i]);
        if a.over < a.stem && b.over < a.stem + NEAR {
            levels[i - 1] = levels[i] + usize::from(!shared(a, b));
            linked[i] = true;
        }
    }
    let first = zone.first.min(zone.depth * 0.4);
    let mut turns = Vec::with_capacity(leads.len());
    let mut i = 0;
    while i < leads.len() {
        let end = (i + 1..leads.len()).find(|&j| !linked[j]).unwrap_or(leads.len());
        let most = levels[i..end].iter().copied().max().unwrap_or(0).max(1);
        let step = ((zone.depth - first - 4.0) / most as f32).min(6.0);
        turns.extend(levels[i..end].iter().map(|&n| zone.edge + zone.towards * (first + step * n as f32)));
        i = end;
    }
    turns
}

fn one_kind<K: Copy + PartialEq>(kinds: impl IntoIterator<Item = K>) -> Option<K> {
    let mut kinds = kinds.into_iter();
    let first = kinds.next()?;
    kinds.all(|k| k == first).then_some(first)
}

/// The whole way of `lead` to the passage that starts at `end`.
pub fn way<K: Copy>(lead: &Lead<K>, turn: f32, end: f32, kind: K) -> Vec<Piece<K>> {
    let points = [(lead.over, lead.from), (lead.over, turn), (lead.stem, turn), (lead.stem, end)];
    let kind = Some(kind);
    points.windows(2).filter(|p| p[0] != p[1]).map(|p| Piece { a: p[0], b: p[1], kind }).collect()
}

/// Everything there is to draw of `leads`, each piece once.
pub fn pieces<K: Copy + PartialEq>(leads: &[Lead<K>], turns: &[f32], zone: &Zone) -> Vec<Piece<K>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < leads.len() {
        let stem = leads[i].stem;
        let end = (i..leads.len()).find(|&j| !same_line(Some(leads[j].stem), Some(stem))).unwrap_or(leads.len());
        let line: Vec<(&Lead<K>, f32)> = leads[i..end].iter().zip(turns[i..end].iter().copied()).collect();
        for (lead, turn) in &line {
            let kind = one_kind(lead.ends.iter().map(|e| e.1));
            out.push(Piece { a: (lead.over, lead.from), b: (lead.over, *turn), kind });
        }
        for side in [-1.0, 1.0] {
            across(&line, side, stem, &mut out);
        }
        along(&line, stem, zone.towards, &mut out);
        i = end;
    }
    out
}

/// From the leads on one side of their line to it. The furthest passes over
/// the others, which join it.
fn across<K: Copy + PartialEq>(line: &[(&Lead<K>, f32)], side: f32, stem: f32, out: &mut Vec<Piece<K>>) {
    let mut beside: Vec<&(&Lead<K>, f32)> = line.iter().filter(|(l, _)| (l.over - stem) * side > 0.0).collect();
    beside.sort_by(|a, b| ((b.0.over - stem) * side).total_cmp(&((a.0.over - stem) * side)));
    for (k, (lead, turn)) in beside.iter().enumerate() {
        let next = beside.get(k + 1).map_or(stem, |(l, _)| l.over);
        let kind = one_kind(beside[..=k].iter().flat_map(|(l, _)| l.ends.iter().map(|e| e.1)));
        out.push(Piece { a: (lead.over, *turn), b: (next, *turn), kind });
    }
}

/// Along the ruled line, from where the first lead comes down on it to the
/// last passage.
fn along<K: Copy + PartialEq>(line: &[(&Lead<K>, f32)], stem: f32, towards: f32, out: &mut Vec<Piece<K>>) {
    let mut stops: Vec<f32> = line.iter().flat_map(|(l, turn)| l.ends.iter().map(|e| e.0).chain([*turn])).collect();
    stops.sort_by(|a, b| (a * towards).total_cmp(&(b * towards)));
    stops.dedup();
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        let passes = |turn: f32, end: f32| turn * towards <= a * towards && end * towards >= b * towards;
        let ways = line.iter().flat_map(|&(l, turn)| l.ends.iter().map(move |&(end, kind)| (turn, end, kind)));
        let mut using = ways.filter(|&(turn, end, _)| passes(turn, end)).map(|(_, _, kind)| kind).peekable();
        if using.peek().is_some() {
            out.push(Piece { a: (stem, a), b: (stem, b), kind: one_kind(using) });
        }
    }
}

/// What is left between two dots on one line.
const BETWEEN_DOTS: f32 = 1.0;

/// Where along a line the dots at the heads of its passages stand, so that
/// all of them show. `dots` says where each would stand if it were the only
/// one and how wide it is, in the order of the text. One that would be under
/// another stands further back on their thread, and those of one passage
/// follow each other the way the text is read. None goes back over the notes:
/// what finds no room before them stands past the head of its passage.
pub fn apart(dots: &[(f32, f32)], zone: &Zone) -> Vec<f32> {
    // How far past the notes each is.
    let mut at: Vec<f32> = dots.iter().map(|d| (d.0 - zone.edge) * zone.towards).collect();
    let mut order: Vec<usize> = (0..dots.len()).collect();
    if zone.towards > 0.0 {
        order.reverse();
    }
    // From the furthest. The sort keeps those of one passage as they are.
    order.sort_by(|&a, &b| at[b].total_cmp(&at[a]));
    let step = |a: usize, b: usize| (dots[a].1 + dots[b].1) / 2.0 + BETWEEN_DOTS;
    for w in order.windows(2) {
        at[w[1]] = at[w[1]].min(at[w[0]] - step(w[0], w[1]));
    }
    if let Some(&first) = order.last() {
        at[first] = at[first].max(dots[first].1 / 2.0);
    }
    for w in order.windows(2).rev() {
        at[w[0]] = at[w[0]].max(at[w[1]] + step(w[0], w[1]));
    }
    at.into_iter().map(|v| zone.edge + zone.towards * v).collect()
}

#[cfg(test)]
mod tests {
    use super::super::placing::tests::{Dice, made_up};
    use super::super::placing::{self, MARK, TAG};
    use super::*;

    const OVER_COLUMNS: Zone = Zone { edge: 140.0, depth: 30.0, first: 9.0, towards: 1.0 };
    const BESIDE_LINES: Zone = Zone { edge: 800.0, depth: 42.0, first: 16.0, towards: -1.0 };

    fn lead(over: f32, stem: f32, ends: &[(f32, char)]) -> Lead<char> {
        Lead { over, from: 60.0, stem, ends: ends.to_vec() }
    }

    fn drawn(leads: &[Lead<char>], zone: &Zone) -> Vec<Piece<char>> {
        pieces(leads, &turns(leads, zone), zone)
    }

    #[test]
    fn a_note_over_its_line_has_one_straight_thread_to_its_passage() {
        let found = drawn(&[lead(100.5, 100.5, &[(400.0, 'r')])], &OVER_COLUMNS);
        let joined: Vec<_> = found.iter().map(|p| (p.a, p.b, p.kind)).collect();
        let turn = 149.0;
        assert_eq!(
            joined,
            [
                ((100.5, 60.0), (100.5, turn), Some('r')),
                ((100.5, turn), (100.5, 400.0), Some('r')),
            ]
        );
    }

    #[test]
    fn notes_on_one_line_share_its_thread_and_part_in_the_margin() {
        let leads = [
            lead(20.0, 100.5, &[(200.0, 'r')]),
            lead(60.0, 100.5, &[(300.0, 'r')]),
            lead(140.0, 100.5, &[(400.0, 'f')]),
        ];
        let turns = turns(&leads, &OVER_COLUMNS);
        assert!(turns.iter().all(|&t| t == turns[0]), "at one level: {turns:?}");
        let found = pieces(&leads, &turns, &OVER_COLUMNS);
        let t = turns[0];
        let kind = |a: (f32, f32), b: (f32, f32)| {
            found.iter().find(|p| p.a == a && p.b == b).unwrap_or_else(|| panic!("{a:?} to {b:?}: {found:?}")).kind
        };
        assert_eq!(kind((20.0, t), (60.0, t)), Some('r'));
        assert_eq!(kind((60.0, t), (100.5, t)), Some('r'));
        assert_eq!(kind((140.0, t), (100.5, t)), Some('f'));
        // Down the line: shared as far as notes of both kinds go.
        assert_eq!(kind((100.5, t), (100.5, 200.0)), None);
        assert_eq!(kind((100.5, 200.0), (100.5, 300.0)), None);
        assert_eq!(kind((100.5, 300.0), (100.5, 400.0)), Some('f'));
        assert_eq!(found.len(), 9);
    }

    #[test]
    fn beside_lines_threads_run_back_towards_the_text() {
        let zone = &BESIDE_LINES;
        let leads = [Lead { over: 80.0, from: 791.0, stem: 60.5, ends: vec![(300.0, 'r'), (500.0, 'l')] }];
        let found = drawn(&leads, zone);
        let t = 784.0;
        assert!(found.contains(&Piece { a: (60.5, t), b: (60.5, 500.0), kind: None }), "{found:?}");
        assert!(found.contains(&Piece { a: (60.5, 500.0), b: (60.5, 300.0), kind: Some('r') }), "{found:?}");
    }

    #[test]
    fn neighbours_that_lean_the_same_way_turn_one_after_the_other() {
        let leads = [
            lead(200.0, 100.5, &[(300.0, 'r')]),
            lead(260.0, 144.5, &[(300.0, 'r')]),
            lead(320.0, 188.5, &[(300.0, 'r')]),
        ];
        let right = turns(&leads, &OVER_COLUMNS);
        assert!(right[0] < right[1] && right[1] < right[2], "{right:?}");
        assert!(right[2] <= OVER_COLUMNS.edge + OVER_COLUMNS.depth - 4.0, "{right:?}");
        let leads: Vec<_> = leads.iter().map(|l| lead(l.over - 300.0, l.stem, &l.ends)).collect();
        let left = turns(&leads, &OVER_COLUMNS);
        assert!(left[0] > left[1] && left[1] > left[2], "{left:?}");
    }

    #[test]
    fn dots_of_one_passage_stand_side_by_side_on_their_thread() {
        // A number is 17 wide, and a dot without one 7.
        let numbers = |places: &[f32]| places.iter().map(|&at| (at, 17.0)).collect::<Vec<_>>();
        let columns = |dots: &[(f32, f32)]| apart(dots, &OVER_COLUMNS);
        assert_eq!(columns(&numbers(&[300.0, 400.0])), [300.0, 400.0], "with room, each where it was");
        assert_eq!(columns(&numbers(&[400.0, 400.0])), [382.0, 400.0], "read down the column");
        assert_eq!(columns(&numbers(&[400.0, 390.0, 300.0])), [400.0, 382.0, 300.0]);
        assert_eq!(columns(&[(400.0, 17.0), (406.0, 7.0)]), [393.0, 406.0]);
        assert_eq!(apart(&numbers(&[400.0, 400.0]), &BESIDE_LINES), [400.0, 418.0], "read along the line");
        assert!(columns(&[]).is_empty());
    }

    #[test]
    fn dots_never_go_back_over_the_notes() {
        for zone in [OVER_COLUMNS, BESIDE_LINES] {
            let head = zone.edge + zone.towards * 20.0;
            let mut into: Vec<f32> =
                apart(&[(head, 17.0); 4], &zone).iter().map(|v| (v - zone.edge) * zone.towards).collect();
            into.sort_by(f32::total_cmp);
            assert_eq!(into, [8.5, 26.5, 44.5, 62.5], "{zone:?}");
        }
    }

    /// Whether two straight pieces, along the axes, have a point in common.
    fn meet(p: &Piece<usize>, q: &Piece<usize>) -> bool {
        let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| a0.min(a1).max(b0.min(b1)) <= a0.max(a1).min(b0.max(b1));
        overlap(p.a.0, p.b.0, q.a.0, q.b.0) && overlap(p.a.1, p.b.1, q.a.1, q.b.1)
    }

    #[test]
    fn threads_of_different_lines_never_touch() {
        for seed in 0..2000 {
            let dice = &mut Dice::new(seed);
            let pitch = dice.one_of(&[24.0, 29.0, 40.0, 44.0, 52.0]);
            let wants = made_up(dice, pitch);
            let marks = dice.below(4) == 0;
            let bounds = placing::Bounds { marks, pitch, from: -6.0, to: f32::INFINITY };
            let spots = placing::place(&wants, &bounds, Vec::new());
            let zone = dice.one_of(&[OVER_COLUMNS, BESIDE_LINES, Zone { depth: 9.0, ..OVER_COLUMNS }]);
            let leads: Vec<Lead<usize>> = spots
                .iter()
                .filter_map(|s| {
                    let stem = wants[s.notes[0]].stem?;
                    let wide = if s.folded { MARK } else { TAG };
                    let over = s.pos + wide / 2.0;
                    let over = if (over - stem).abs() < 1.5 { stem } else { over };
                    let passage = |_: &usize| zone.edge + zone.towards * (zone.depth + 5.0 + dice.below(500) as f32);
                    let ends = s.notes.iter().map(passage).zip(s.notes.iter().copied()).collect();
                    Some(Lead { over, from: zone.edge - zone.towards * 9.0, stem, ends })
                })
                .collect();
            let turns = turns(&leads, &zone);
            let ways: Vec<Vec<Piece<usize>>> = leads
                .iter()
                .zip(&turns)
                .map(|(l, &turn)| l.ends.iter().flat_map(|&(end, kind)| way(l, turn, end, kind)).collect())
                .collect();
            for (i, a) in leads.iter().enumerate() {
                for (j, b) in leads.iter().enumerate().skip(i + 1) {
                    if same_line(Some(a.stem), Some(b.stem)) {
                        continue;
                    }
                    let touching = ways[i].iter().any(|p| ways[j].iter().any(|q| meet(p, q)));
                    assert!(!touching, "{seed}: {a:?} and {b:?}, which turn at {} and {}", turns[i], turns[j]);
                }
            }
            for t in &turns {
                let into = (t - zone.edge) * zone.towards;
                assert!(into > 0.0 && into < zone.depth, "{seed}: turns at {into} of {}", zone.depth);
            }
        }
    }
}
