use std::sync::Arc;

use gpui_kit::{App, BorderStyle, Bounds, Hsla, Pixels, px, quad};

use ruqoku_core::project::WritingMode;
use ruqoku_core::theme::{Color, Colors};
use ruqoku_text::ParagraphLayout;

use super::Shown;
use super::drawing::{DOT, Dash, Margin, NUMBER_BACK, NUMBERED, Thread, ring};
use super::leaders::{self, Lead, Zone};
use super::placing::{LINE, MARK, Spot, TAG, same_line};
use super::plan::{Note, NoteId, Part, Plan, Topic, part};
use super::writing::{Hand, Label, Paper, Pen};
use crate::colors::hsla;
use crate::tategaki::extent;
use crate::view::geom::snap_ties_down;
use crate::view::page::Page;

const PAST_LABEL: f32 = 9.0;
const PAST_LABEL_NUMBERED: f32 = 12.0;

pub struct Stand {
    over: f32,
    stem: Option<f32>,
    across: (f32, f32),
    along: (f32, f32),
    part: Option<Part>,
    written: Option<(Label, Arc<ParagraphLayout>)>,
}

#[derive(Clone, Copy)]
pub struct Sheet<'a> {
    pub plan: &'a Plan,
    pub stands: &'a [Stand],
    pub page: &'a Page,
    pub view: f32,
    pub thread: &'a Thread,
    pub hand: &'a Hand,
    pub colors: &'a Colors,
}

pub fn draw(sheet: &Sheet, lit: &[NoteId], pointed: Option<&NoteId>, cx: &mut App) -> Margin {
    let Sheet { plan, stands, page, view, thread, hand, colors } = *sheet;
    let lit = |n: &Note| lit.contains(&n.id);
    let first = |s: &Spot| &plan.notes[s.notes[0]];
    let ground = hsla(colors.page);
    crate::config::register_pending_fonts(cx);
    let paper = thread.paper;
    let far = page.frame.1.max(page.head.foot) + page.head.length;
    let cull = paper.rect((0.0, view), (0.0, far)).dilate(px(LINE * 2.0));
    let pen = Pen { paper, cull, scale: thread.scale };
    let mut out = Margin::default();

    for (s, at) in plan.spots.iter().zip(stands) {
        let bare = pointed == Some(&first(s).id) && s.lines == first(s).line_count;
        if let Some(part) = at.part.filter(|p| bare && p.all) {
            let b = paper.rect((part.from, part.to), at.along);
            let film = hsla(colors.hover.over(colors.page));
            out.push(quad(b, px(2.0), film, px(0.0), film, BorderStyle::Solid));
        }
    }

    let zone = zone(page, paper.mode);
    let threaded: Vec<(&Spot, &Stand, f32)> =
        plan.spots.iter().zip(stands).filter_map(|(s, at)| Some((s, at, at.stem?))).collect();
    let leads: Vec<Lead<Topic>> = threaded
        .iter()
        .map(|(s, at, stem)| Lead {
            over: at.over,
            from: thread_start(first(s), at, &zone, paper.mode),
            stem: *stem,
            ends: s.notes.iter().map(|&n| (plan.notes[n].passage, plan.notes[n].topic)).collect(),
        })
        .collect();
    let turns = leaders::turns(&leads, &zone);
    for piece in leaders::pieces(&leads, &turns, &zone) {
        let dash = piece.kind.map_or(Dash::Whole, |k| k.dash(colors));
        thread.draw(&mut out, &piece, thread_ink(piece.kind, colors), dash);
    }
    let line = |t: Topic| hsla(t.colors(colors).map_or(colors.ink3, |k| k.line));
    for ((s, _, _), (lead, turn)) in threaded.iter().zip(leads.iter().zip(&turns)) {
        for n in s.notes.iter().map(|&n| &plan.notes[n]).filter(|n| lit(n)) {
            for piece in leaders::way(lead, *turn, n.passage) {
                thread.draw_lit(&mut out, &piece, line(n.topic), n.topic.dash(colors));
            }
        }
    }
    let mut writing = Vec::new();
    let mut numbered = |out: &mut Margin, at: (f32, f32), n: &Note, number: usize, cx: &mut App| {
        let b = thread.numbered(out, at, line(n.topic), ground);
        let digits = hand.mark(&number.to_string().into(), cx);
        pen.centred(&mut writing, &digits, b, n.topic.inks(colors).label, cx);
    };
    for ((s, at, _), lead) in threaded.iter().zip(&leads) {
        let n = first(s);
        if at.part.is_some_and(|p| p.tag) {
            let hollow = n.is_open_foreshadowing().then_some(ground);
            match n.number {
                Some(number) => numbered(&mut out, (at.over, lead.from), n, number, cx),
                None => thread.dot(&mut out, (at.over, lead.from), line(n.topic), hollow),
            }
        }
    }
    for on_line in threaded.chunk_by(|a, b| same_line(Some(a.2), Some(b.2))) {
        let stem = on_line[0].2;
        let mut notes: Vec<usize> = on_line.iter().flat_map(|(s, ..)| s.notes.iter().copied()).collect();
        notes.sort_unstable();
        let notes: Vec<&Note> = notes.into_iter().map(|n| &plan.notes[n]).collect();
        let dot = |n: &&Note| match n.number {
            Some(_) => (n.passage - zone.sign_towards_text * NUMBER_BACK, NUMBERED),
            None => (n.passage, DOT),
        };
        let dots: Vec<(f32, f32)> = notes.iter().map(dot).collect();
        for (&n, along) in notes.iter().zip(leaders::apart(&dots, &zone)) {
            match n.number {
                Some(number) => numbered(&mut out, (stem, along), n, number, cx),
                None => thread.dot(&mut out, (stem, along), line(n.topic), None),
            }
        }
    }

    for (s, at) in plan.spots.iter().zip(stands) {
        if let Some((label, body)) = &at.written {
            let Some(part) = at.part else { continue };
            let mut draws = Vec::new();
            let inks = first(s).topic.inks(colors);
            pen.note(&mut draws, label, body, (at.across.0, at.along.0), inks, cx);
            let past = (at.along.0 - LINE, at.along.1 + LINE);
            let within = (!part.all).then(|| paper.rect((part.from, part.to), past));
            out.write(within, draws);
        } else if in_view(at.across, view) {
            let notes: Vec<&Note> = s.notes.iter().map(|&n| &plan.notes[n]).collect();
            let b = paper.rect(at.across, at.along);
            let ink = draw_mark(&mut out, b, &notes, notes.iter().any(|n| lit(n)), colors);
            let text = match notes[..] {
                [one] => one.topic.letter(cx),
                _ => notes.len().to_string().into(),
            };
            let letters = hand.mark(&text, cx);
            pen.centred(&mut writing, &letters, b, ink, cx);
        }
    }
    out.write(None, writing);
    out
}

fn zone(page: &Page, mode: WritingMode) -> Zone {
    let (first, sign_towards_text) = if mode == WritingMode::Vertical { (9.0, 1.0) } else { (16.0, -1.0) };
    Zone { edge: page.head.foot, depth: page.head.zone, first, sign_towards_text }
}

pub fn name_mark(hand: &Hand, cx: &mut App) -> f32 {
    let name = Topic::Synopsis.letter(cx);
    (extent(&hand.mark(&name, cx)) + 14.0).ceil()
}

fn in_view(across: (f32, f32), view: f32) -> bool {
    across.0 >= -0.75 && across.1 <= view + 0.75
}

#[allow(clippy::too_many_arguments, reason = "internal helper taking the margin and its type")]
pub fn stand(
    plan: &Plan,
    spot: &Spot,
    past_the_edge: f32,
    page: &Page,
    thread: &Thread,
    hand: &Hand,
    view: f32,
    cx: &mut App,
) -> Stand {
    let note = &plan.notes[spot.notes[0]];
    let vertical = thread.paper.mode == WritingMode::Vertical;
    let foot = page.head.foot;
    let stem = note.want.stem.map(|s| thread.middle(s + past_the_edge));
    let wide = if spot.folded { note.want.folded.unwrap_or(MARK) } else { TAG };
    let over = thread.middle(spot.pos + past_the_edge + wide / 2.0);
    let over = stem.filter(|s| (over - s).abs() < 1.5).unwrap_or(over);
    if spot.folded {
        let mark = thread.size_sharing_the_middle(MARK);
        let name = if note.topic == Topic::Synopsis {
            thread.size_sharing_the_middle(name_mark(hand, cx))
        } else {
            mark
        };
        let (across, along) = if vertical { (name, mark) } else { (mark, name) };
        return Stand {
            over,
            stem,
            across: (over - across / 2.0, over + across / 2.0),
            along: if vertical { (foot - along, foot) } else { (foot, foot + along) },
            part: None,
            written: None,
        };
    }
    let from = over - TAG / 2.0;
    let length = page.head.length;
    let top = snap_ties_down(foot - length, thread.scale);
    let room = if vertical && stem.is_some() { length - past_label(note) } else { length };
    let written = (label_within(room, note, hand, cx), hand.body(&note.text, length, Some(spot.lines), cx));
    Stand {
        over,
        stem,
        across: (from, from + TAG + spot.lines as f32 * LINE),
        along: if vertical { (top, foot) } else { (foot, foot + length) },
        part: part(from, spot.lines, view),
        written: Some(written),
    }
}

fn label_within(room: f32, note: &Note, hand: &Hand, cx: &mut App) -> Label {
    // Only its label tells that a revision note is resolved.
    let word = note.state(cx).filter(|_| note.topic == Topic::Revision).unwrap_or_else(|| note.topic.name(cx));
    let mut label = hand.label(&note.label(false, cx), cx);
    for shorter in [word, note.topic.letter(cx)] {
        if label.extent <= room {
            break;
        }
        label = hand.label(&[shorter], cx);
    }
    label
}

fn past_label(note: &Note) -> f32 {
    if note.number.is_some() { PAST_LABEL_NUMBERED } else { PAST_LABEL }
}

fn thread_start(note: &Note, at: &Stand, zone: &Zone, mode: WritingMode) -> f32 {
    let Some((label, _)) = at.written.as_ref().filter(|_| at.part.is_some_and(|p| p.tag)) else {
        return zone.edge;
    };
    match mode {
        WritingMode::Vertical => (at.along.0 + label.extent + past_label(note)).min(zone.edge),
        WritingMode::Horizontal => zone.edge - PAST_LABEL,
    }
}

fn thread_ink(kind: Option<Topic>, c: &Colors) -> Hsla {
    let faint = |line: Color| line.film(0.7).over(c.page);
    hsla(match kind.and_then(|t| Some((t, t.colors(c)?.line))) {
        Some((t, line)) if t != Topic::Revision && !c.eink => faint(line),
        Some((_, line)) => line,
        None => c.ink3,
    })
}

fn draw_mark(out: &mut Margin, b: Bounds<Pixels>, notes: &[&Note], lit: bool, c: &Colors) -> Hsla {
    let topic = notes[0].topic;
    let colored = topic.colors(c).filter(|_| notes.iter().all(|n| n.topic == topic));
    let (ink, page) = (hsla(colored.map_or(c.ink2, |k| k.text)), hsla(c.page));
    let (ground, letters) = if lit { (ink, page) } else { (page, ink) };
    if topic == Topic::Synopsis {
        let edge = if lit { ink } else { hsla(c.line) };
        out.push(quad(b, px(2.0), ground, px(1.0), edge, BorderStyle::Solid));
        return letters;
    }
    let settled = notes.iter().all(|n| n.done == Some(true));
    let edge = if settled { BorderStyle::Dashed } else { BorderStyle::Solid };
    out.push(ring(b, ground, px(1.5), ink, edge));
    letters
}

pub(super) fn shown(plan: &Plan, stands: &[Stand], paper: &Paper, view: f32) -> Vec<Shown> {
    let show = |(s, at): (&Spot, &Stand)| {
        let note = &plan.notes[s.notes[0]];
        let (from, to) = match at.part {
            Some(p) => (p.from, p.to),
            None if s.folded && in_view(at.across, view) => at.across,
            None => return None,
        };
        Some(Shown {
            notes: s.notes.iter().map(|&n| plan.notes[n].id.clone()).collect(),
            folded: s.folded,
            lines: (if s.folded { 0 } else { s.lines }, note.line_count),
            more: s.folded || s.lines < note.line_count || at.part.is_some_and(|p| !p.all),
            across: at.across,
            along: at.along,
            bounds: paper.rect((from, to), at.along),
        })
    };
    plan.spots.iter().zip(stands).filter_map(show).collect()
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use ruqoku_core::i18n::Lang;
    use ruqoku_core::settings::AppSettings;

    use super::super::placing::{Folds, Want};
    use super::*;
    use crate::config::EditorConfig;

    const LOW: f32 = 92.0;
    const TALL: f32 = 130.0;
    const TALLEST: f32 = 220.0;

    fn note(topic: Topic, done: Option<bool>, number: Option<usize>) -> Note {
        Note {
            id: NoteId { src: 0, comment: None },
            topic,
            done,
            text: "傘".into(),
            passage: 0.0,
            number,
            line_count: 1,
            row: 0.0,
            want: Want { at: 0.0, stem: Some(10.0), folds: Folds::Last, lines: 1, folded: None },
        }
    }

    #[gpui::test]
    fn a_label_ends_before_its_thread_and_says_all_it_has_room_for(cx: &mut TestAppContext) {
        let kinds = [
            (Topic::Revision, None),
            (Topic::Revision, Some(true)),
            (Topic::Foreshadowing, Some(false)),
            (Topic::Foreshadowing, Some(true)),
            (Topic::Link, None),
            (Topic::Illustration, None),
        ];
        for lang in Lang::ALL {
            cx.update(|cx| {
                let fonts = ruqoku_text::FontRegistry::bundled().unwrap();
                let settings = AppSettings { language: Some(lang), ..AppSettings::default() };
                cx.set_global(EditorConfig::new(settings, fonts.into()));
                let hand = Hand::new(WritingMode::Vertical, cx);
                for (topic, done) in kinds {
                    for number in [None, Some(3)] {
                        let n = note(topic, done, number);
                        let all = n.label(false, cx);
                        for length in [LOW, TALL, TALLEST] {
                            let room = length - past_label(&n);
                            let label = label_within(room, &n, &hand, cx);
                            assert!(label.extent <= room, "{lang:?}, {topic:?}, {done:?}: {} in {room}", label.extent);
                            let whole = lang == Lang::Ja || length == TALLEST;
                            assert!(!whole || label.len() == all.len(), "{lang:?}, {topic:?}, {done:?} in {room}");
                        }
                    }
                }
                let resolved = note(Topic::Revision, Some(true), None);
                let word = hand.label(&[resolved.state(cx).unwrap()], cx);
                assert!(label_within(LOW - PAST_LABEL, &resolved, &hand, cx).extent >= word.extent, "{lang:?}");
            });
        }
    }
}
