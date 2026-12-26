use std::ops::Range;

use gpui_kit::{Context, Hsla};

use ruqoku_core::compare::{Extent, Mark, MarkKind};
use ruqoku_core::doc::Paragraph;
use ruqoku_core::project::WritingMode;
use ruqoku_text::layout::{ParagraphLayout, RubyBox};

use super::EditorView;
use super::element::Frame;
use super::geom::{Geom, Scrolled};
use super::ruling::{beside_lines, segments};
use crate::glyphs::GlyphCtx;

#[derive(Default)]
pub(super) struct Changes {
    marks: Vec<Mark>,
    current: Option<usize>,
}

impl EditorView {
    /// Marks what changed in the first document: inserted text tinted green
    /// with a line under it, or on its right in vertical writing, deleted text
    /// tinted red and struck through. The marks are in paragraph order, as
    /// `Marked::marks` gives them. One that points outside the text paints
    /// nothing. No change is current.
    pub fn set_change_marks(&mut self, marks: Vec<Mark>, cx: &mut Context<Self>) {
        self.changes = Changes { marks, current: None };
        cx.notify();
    }

    /// Paints the marks of this change, a `Mark::change`, stronger than the
    /// rest, so that the eye finds it after a jump.
    pub fn set_current_change(&mut self, change: Option<usize>, cx: &mut Context<Self>) {
        self.changes.current = change;
        cx.notify();
    }
}

impl Changes {
    pub(super) fn paint(
        &self,
        f: &mut Frame,
        para: usize,
        p: &Paragraph,
        l: &ParagraphLayout,
        pb: f32,
        c: &GlyphCtx<Scrolled>,
    ) {
        let (g, scroll) = (c.place.geom, c.place.scroll);
        let mut readings = None;
        let first = self.marks.partition_point(|m| m.para < para);
        for m in self.marks[first..].iter().take_while(|m| m.para == para) {
            let Some(covered) = covered(&m.extent, p, l) else { continue };
            let current = self.current == Some(m.change);
            let ink = match m.kind {
                MarkKind::Inserted => f.inserted,
                MarkKind::Deleted => f.deleted,
            };
            let tint = Hsla { a: if current { 0.4 } else { 0.15 }, ..ink };
            let through = g.pixels(if current { 2.0 } else { 1.5 });
            let beside = g.pixels(if current { 3.0 } else { 2.0 });
            for &(line, i0, i1) in &covered.words {
                let (e0, e1) = l.line_em(line);
                let (b0, b1) = g.marked((e0, e1));
                let on = g.band(i0, i1, (pb + b0, pb + b1), scroll);
                if !c.cull.intersects(&on) {
                    continue;
                }
                f.fill(on, tint);
                match m.kind {
                    MarkKind::Inserted => {
                        let readings = readings.get_or_insert_with(|| beside_words(p, l, c.lines_in_view(l, pb)));
                        let here = readings.iter().filter(|(at, _)| *at == line).map(|(_, ends)| *ends);
                        for (i0, i1, b, thick) in lines_beside(g, (e0, e1), (i0, i1), here.collect(), beside) {
                            f.lines.push((g.line(i0, i1, pb + b, thick, scroll), ink));
                        }
                    }
                    MarkKind::Deleted => {
                        let b = pb + (e0 + e1 - through / g.scale) / 2.0;
                        f.lines.push((g.line(i0, i1, b, through, scroll), ink));
                    }
                }
            }
            let over = pb - g.lift;
            for rb in &covered.readings {
                let on = g.band(rb.inline0, rb.inline1, (over + rb.block0, over + rb.block1), scroll);
                if !c.cull.intersects(&on) {
                    continue;
                }
                f.fill(on, tint);
                if m.kind == MarkKind::Deleted {
                    let b = over + (rb.block0 + rb.block1 - through / g.scale) / 2.0;
                    f.lines.push((g.line(rb.inline0, rb.inline1, b, through, scroll), ink));
                }
            }
        }
    }
}

struct Covered<'l> {
    /// The line, and from where to where along it.
    words: Vec<(usize, f32, f32)>,
    readings: Vec<&'l RubyBox>,
}

fn covered<'l>(extent: &Extent, p: &Paragraph, l: &'l ParagraphLayout) -> Option<Covered<'l>> {
    let r = match extent {
        // A blank line that came or went shows as one empty cell.
        Extent::Paragraph if p.text.is_empty() => {
            return Some(Covered { words: vec![(0, 0.0, l.size)], readings: Vec::new() });
        }
        Extent::Paragraph => 0..p.text.len(),
        Extent::Range(r) => r.clone(),
    };
    p.text.get(r.clone())?;
    let inside = |rb: &&RubyBox| p.spans.get(rb.span).is_some_and(|s| r.start <= s.start && s.end <= r.end);
    let readings: Vec<&RubyBox> = l.rubies.iter().filter(inside).collect();
    let mut words = l.range_rects(r.clone());
    for rb in &readings {
        if let Ok(at) = words.binary_search_by_key(&(rb.line as usize), |w| w.0) {
            let w = &mut words[at];
            (w.1, w.2) = (w.1.min(rb.inline0), w.2.max(rb.inline1));
        }
    }
    Some(Covered { words, readings })
}

/// What has a reading or marks of emphasis beside it on these lines: the line,
/// and from where to where along it, with all of the word a reading belongs to.
fn beside_words(p: &Paragraph, l: &ParagraphLayout, lines: Range<usize>) -> Vec<(usize, (f32, f32))> {
    let word = |rb: &RubyBox| {
        let span = p.spans.get(rb.span)?;
        let on = l.range_rects(span.start..span.end).into_iter().find(|w| w.0 == rb.line as usize)?;
        Some((on.0, (on.1, on.2)))
    };
    let beside = beside_lines(l, lines.clone()).map(|(line, ends)| (line as usize, ends));
    beside.chain(l.rubies_on(lines).iter().filter_map(word)).collect()
}

/// The line that marks added words, in pieces: from where to where along the
/// text, where it starts on the block axis, and how many pixels of the screen
/// thick it is. It is under horizontal text, and on the right of a column,
/// where a line beside words is set. There it goes round the outside of
/// `readings`, but never into the column before.
fn lines_beside(
    g: &Geom,
    (e0, e1): (f32, f32),
    (i0, i1): (f32, f32),
    readings: Vec<(f32, f32)>,
    thick: f32,
) -> Vec<(f32, f32, f32, f32)> {
    if g.mode == WritingMode::Horizontal {
        let thick = g.thick_after(thick);
        return vec![(i0, i1, g.after(e1, thick), thick)];
    }
    let deep = thick / g.scale;
    let on_words = g.marked((e0, e1)).0 - deep;
    let on_readings = (e0 - g.lift - g.style.ruby_size() - deep).max(e0 - g.style.gap());
    let mut out = Vec::new();
    let mut from = i0;
    for (a, b) in segments((i0, i1), readings).into_iter().chain([(i1, i1)]) {
        out.push((from, a, on_readings, thick));
        out.push((a, b, on_words, thick));
        from = b;
    }
    out.retain(|(a, b, ..)| a < b);
    out
}

#[cfg(test)]
mod tests {
    use super::super::geom::tests::geom;
    use super::*;

    #[test]
    fn a_line_beside_a_column_goes_round_its_readings() {
        let g = geom(WritingMode::Vertical, 20.0, 2.2, 1.0);
        let em = (24.0, 44.0);
        assert_eq!(lines_beside(&g, em, (0.0, 100.0), Vec::new(), 2.0), [(0.0, 100.0, 21.0, 2.0)]);
        let pieces = lines_beside(&g, em, (0.0, 100.0), vec![(38.0, 60.0), (20.0, 40.0)], 2.0);
        assert_eq!(pieces, [(0.0, 20.0, 21.0, 2.0), (20.0, 60.0, 11.0, 2.0), (60.0, 100.0, 21.0, 2.0)]);
        let all = lines_beside(&g, em, (0.0, 40.0), vec![(-1.0, 41.0)], 2.0);
        assert_eq!(all, [(0.0, 40.0, 11.0, 2.0)]);
        // Where the lines are close it stops at the column before.
        let g = geom(WritingMode::Vertical, 20.0, 1.5, 1.0);
        assert_eq!(lines_beside(&g, (10.0, 30.0), (0.0, 40.0), vec![(-1.0, 41.0)], 2.0), [(0.0, 40.0, 0.0, 2.0)]);
    }

    #[test]
    fn a_line_under_horizontal_text_is_past_its_characters() {
        let g = geom(WritingMode::Horizontal, 20.0, 2.2, 1.0);
        assert_eq!(lines_beside(&g, (24.0, 44.0), (0.0, 40.0), vec![(-1.0, 41.0)], 2.0), [(0.0, 40.0, 45.0, 2.0)]);
        // Where the lines are close it stops before the next one's readings.
        let g = geom(WritingMode::Horizontal, 20.0, 1.5, 1.0);
        let [(_, _, from, thick)] = lines_beside(&g, (10.0, 30.0), (0.0, 40.0), Vec::new(), 2.0)[..] else { panic!() };
        assert!(from + thick <= 30.0 + g.style.gap() - g.lift - g.style.ruby_size(), "{from} and {thick} more");
    }
}
