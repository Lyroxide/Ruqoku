use gpui_kit::{Context, Hsla};

use ruqoku_core::compare::{Extent, Mark, MarkKind};
use ruqoku_core::doc::Paragraph;
use ruqoku_text::layout::{ParagraphLayout, RubyBox};

use super::EditorView;
use super::element::{Frame, Stroke};
use super::geom::Scrolled;
use crate::glyphs::GlyphCtx;

#[derive(Default)]
pub(super) struct Changes {
    marks: Vec<Mark>,
    current: Option<usize>,
}

impl EditorView {
    /// Marks what changed in the first document: inserted text tinted
    /// green and underlined, deleted text tinted red and struck through. The
    /// marks are in paragraph order, as `Marked::marks` gives them. One that
    /// points outside the text paints nothing. No change is current.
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
        let (g, scroll, pitch) = (c.place.geom, c.place.scroll, c.place.geom.style.pitch);
        let first = self.marks.partition_point(|m| m.para < para);
        for m in self.marks[first..].iter().take_while(|m| m.para == para) {
            let Some(covered) = covered(&m.extent, p, l, g.style.line_length) else { continue };
            let current = self.current == Some(m.change);
            let ink = match m.kind {
                MarkKind::Inserted => f.inserted,
                MarkKind::Deleted => f.deleted,
            };
            let tint = Hsla { a: if current { 0.4 } else { 0.15 }, ..ink };
            let thickness = if current { 2.0 } else { 1.0 };
            let stroke = |i0: f32, i1: f32, b: f32| Stroke {
                from: g.point(i0, b, scroll),
                to: g.point(i1, b, scroll),
                thickness,
                color: ink,
                wavy: false,
            };
            for &(line, i0, i1) in &covered.tinted {
                // A paragraph's lines whole, from one ruled line to the next.
                // Words like any other mark on them, and their readings apart.
                let (b0, b1) = if covered.whole_lines {
                    let b0 = line as f32 * pitch + g.box_start(0);
                    (b0, b0 + pitch - g.hair())
                } else {
                    g.marked(l.line_em(line))
                };
                f.fill(g.rect(i0, i1, pb + b0, pb + b1, scroll), tint);
            }
            let over = pb - g.lift;
            if !covered.whole_lines {
                for rb in &covered.readings {
                    f.fill(g.rect(rb.inline0, rb.inline1, over + rb.block0, over + rb.block1, scroll), tint);
                }
            }
            for &(line, i0, i1) in &covered.lined {
                let (e0, e1) = l.line_em(line);
                let b = match m.kind {
                    MarkKind::Inserted => pb + e1 + 1.5,
                    MarkKind::Deleted => pb + (e0 + e1) / 2.0,
                };
                f.lines.push(stroke(i0, i1, b));
            }
            if m.kind == MarkKind::Deleted {
                let through = |rb: &&RubyBox| stroke(rb.inline0, rb.inline1, over + (rb.block0 + rb.block1) / 2.0);
                f.lines.extend(covered.readings.iter().map(through));
            }
        }
    }
}

struct Covered<'l> {
    tinted: Vec<(usize, f32, f32)>,
    lined: Vec<(usize, f32, f32)>,
    readings: Vec<&'l RubyBox>,
    whole_lines: bool,
}

fn covered<'l>(extent: &Extent, p: &Paragraph, l: &'l ParagraphLayout, measure: f32) -> Option<Covered<'l>> {
    match extent {
        Extent::Paragraph => {
            let whole_line = |line: usize| l.lines.get(line).map_or(0.0, |x| x.extent).max(measure);
            let tinted: Vec<_> = (0..l.line_count()).map(|line| (line, 0.0, whole_line(line))).collect();
            let text = l.range_rects(0..p.text.len());
            let lined = if text.is_empty() { tinted.clone() } else { text };
            Some(Covered { tinted, lined, readings: l.rubies.iter().collect(), whole_lines: true })
        }
        Extent::Range(r) => {
            p.text.get(r.clone())?;
            let inside = |rb: &&RubyBox| p.spans.get(rb.span).is_some_and(|s| r.start <= s.start && s.end <= r.end);
            let readings: Vec<&RubyBox> = l.rubies.iter().filter(inside).collect();
            let mut lines = l.range_rects(r.clone());
            for rb in &readings {
                if let Some(at) = lines.iter_mut().find(|(line, ..)| *line == rb.line as usize) {
                    (at.1, at.2) = (at.1.min(rb.inline0), at.2.max(rb.inline1));
                }
            }
            Some(Covered { tinted: lines.clone(), lined: lines, readings, whole_lines: false })
        }
    }
}
