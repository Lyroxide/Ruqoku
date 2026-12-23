//! Setting the notes in the margin out on the page, and drawing them.

use std::sync::Arc;

use gpui_kit::{App, BorderStyle, Bounds, Hsla, Pixels, px, quad};

use ruqoku_core::project::WritingMode;
use ruqoku_core::theme::{Color, Colors};
use ruqoku_text::ParagraphLayout;

use super::Shown;
use super::drawing::{DOT, Margin, NUMBER_BACK, NUMBERED, Thread, ring};
use super::leaders::{self, Lead, Zone};
use super::placing::{LINE, MARK, Spot, TAG, same_line};
use super::plan::{Note, NoteId, Part, Plan, Topic, part};
use super::writing::{Hand, Label, Paper, Pen};
use crate::colors::hsla;
use crate::tategaki::extent;
use crate::view::geom::whole;
use crate::view::page::Page;

/// How far past its label a note's thread starts, and with a number there.
const PAST_LABEL: f32 = 9.0;
const PAST_LABEL_NUMBERED: f32 = 12.0;

/// A note or a mark on its way to the screen.
pub struct Stand {
    /// The middle of its thread, or of what names its kind.
    over: f32,
    stem: Option<f32>,
    across: (f32, f32),
    along: (f32, f32),
    /// What of a written note shows.
    part: Option<Part>,
    /// A written note's label and its lines.
    written: Option<(Label, Arc<ParagraphLayout>)>,
}

/// What one frame of the margin is drawn from.
#[derive(Clone, Copy)]
pub struct Sheet<'a> {
    pub plan: &'a Plan,
    pub stands: &'a [Stand],
    pub page: &'a Page,
    /// How much of the view shows lines.
    pub view: f32,
    pub thread: &'a Thread,
    pub hand: &'a Hand,
    pub colors: &'a Colors,
}

/// Draws the notes that have their places. The ones in `lit` are lit, and
/// `pointed` is under the pointer.
pub fn draw(sheet: &Sheet, lit: &[NoteId], pointed: Option<&NoteId>, cx: &mut App) -> Margin {
    let Sheet { plan, stands, page, view, thread, hand, colors } = *sheet;
    let lit = |n: &Note| lit.contains(&n.id);
    let first = |s: &Spot| &plan.notes[s.notes[0]];
    let ground = hsla(colors.page);
    let fonts = hand.fonts(cx);
    let paper = thread.paper;
    let far = page.frame.1.max(page.head.foot) + page.head.length;
    let cull = paper.rect((0.0, view), (0.0, far)).dilate(px(LINE * 2.0));
    let pen = Pen { paper, cull, fonts: &fonts, scale: thread.scale };
    let mut out = Margin::default();

    // Under the pointer, a note that shows all there is of it.
    for (s, at) in plan.spots.iter().zip(stands) {
        let bare = pointed == Some(&first(s).id) && s.lines == first(s).whole;
        if let Some(part) = at.part.filter(|p| bare && p.all) {
            let b = paper.rect((part.from, part.to), at.along);
            let film = hsla(colors.hover.over(colors.page));
            out.push(quad(b, px(2.0), film, px(0.0), film, BorderStyle::Solid));
        }
    }

    let zone = zone(page, hand.mode());
    let threaded: Vec<(&Spot, &Stand, f32)> =
        plan.spots.iter().zip(stands).filter_map(|(s, at)| Some((s, at, at.stem?))).collect();
    let leads: Vec<Lead<Topic>> = threaded
        .iter()
        .map(|(s, at, stem)| Lead {
            over: at.over,
            from: thread_start(first(s), at, &zone, hand.mode()),
            stem: *stem,
            ends: s.notes.iter().map(|&n| (plan.notes[n].passage, plan.notes[n].topic)).collect(),
        })
        .collect();
    let turns = leaders::turns(&leads, &zone);
    for piece in leaders::pieces(&leads, &turns, &zone) {
        let dash = piece.kind.and_then(|k| k.dash(colors));
        thread.draw(&mut out, &piece, thread_ink(piece.kind, colors), dash);
    }
    let line = |t: Topic| hsla(t.colors(colors).map_or(colors.ink3, |k| k.line));
    for ((s, _, _), (lead, turn)) in threaded.iter().zip(leads.iter().zip(&turns)) {
        for n in s.notes.iter().map(|&n| &plan.notes[n]).filter(|n| lit(n)) {
            for piece in leaders::way(lead, *turn, n.passage, n.topic) {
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
            Some(_) => (n.passage - zone.towards * NUMBER_BACK, NUMBERED),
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
    let (first, towards) = if mode == WritingMode::Vertical { (9.0, 1.0) } else { (16.0, -1.0) };
    Zone { edge: page.head.foot, depth: page.head.zone, first, towards }
}

/// What the name of a folded synopsis takes across columns.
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
    let vertical = hand.mode() == WritingMode::Vertical;
    let foot = page.head.foot;
    let stem = note.want.stem.map(|s| thread.middle(s + past_the_edge));
    let wide = if spot.folded { note.want.folded.unwrap_or(MARK) } else { TAG };
    let over = thread.middle(spot.pos + past_the_edge + wide / 2.0);
    // A thread that would only just turn runs straight.
    let over = stem.filter(|s| (over - s).abs() < 1.5).unwrap_or(over);
    if spot.folded {
        let mark = thread.round(MARK);
        let name = if note.topic == Topic::Synopsis { thread.round(name_mark(hand, cx)) } else { mark };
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
    let top = whole(foot - length, thread.scale);
    let label = note.label(false, cx);
    let written = (hand.label(&label, cx), hand.body(&note.text, length, Some(spot.lines), cx));
    Stand {
        over,
        stem,
        across: (from, from + TAG + spot.lines as f32 * LINE),
        along: if vertical { (top, foot) } else { (foot, foot + length) },
        part: part(from, spot.lines, view),
        written: Some(written),
    }
}

/// Where a note's thread leaves it: past its label over columns, before it
/// beside lines. One whose label is out of view starts at the margin's edge.
fn thread_start(note: &Note, at: &Stand, zone: &Zone, mode: WritingMode) -> f32 {
    let Some((label, _)) = at.written.as_ref().filter(|_| at.part.is_some_and(|p| p.tag)) else {
        return zone.edge;
    };
    let past = if note.number.is_some() { PAST_LABEL_NUMBERED } else { PAST_LABEL };
    match mode {
        WritingMode::Vertical => (at.along.0 + label.extent + past).min(zone.edge),
        WritingMode::Horizontal => zone.edge - PAST_LABEL,
    }
}

/// A thread at rest is fainter than its note, but not one that several share.
fn thread_ink(kind: Option<Topic>, c: &Colors) -> Hsla {
    let faint = |line: Color| line.film(0.7).over(c.page);
    hsla(match kind.and_then(|t| Some((t, t.colors(c)?.line))) {
        Some((t, line)) if t != Topic::Revision && !c.eink => faint(line),
        Some((_, line)) => line,
        None => c.ink3,
    })
}

/// Draws the round mark that stands for `notes`, or the name of a synopsis,
/// and returns the ink its letters are in.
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

/// The notes and marks that show, for the pointer and for whoever can't see
/// them.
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
            lines: (if s.folded { 0 } else { s.lines }, note.whole),
            more: s.folded || s.lines < note.whole || at.part.is_some_and(|p| !p.all),
            across: at.across,
            along: at.along,
            bounds: paper.rect((from, to), at.along),
        })
    };
    plan.spots.iter().zip(stands).filter_map(show).collect()
}
