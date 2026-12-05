use gpui_kit::{Context, Hsla};

use ruqoku_core::compare::{Extent, Mark, MarkKind};
use ruqoku_core::doc::Paragraph;
use ruqoku_text::layout::{ParagraphLayout, RubyBox};

use super::EditorView;
use super::element::{Frame, GlyphCtx, Stroke};

#[derive(Default)]
pub(super) struct Changes {
    marks: Vec<Mark>,
    current: Option<usize>,
}

impl EditorView {
    /// Marks what changed in the first document (SN-8): inserted text tinted
    /// green and underlined, deleted text tinted red and struck through. The
    /// marks are in paragraph order, as `Marked::marks` gives them. One that
    /// points outside the text paints nothing. No change is current.
    pub fn set_change_marks(&mut self, marks: Vec<Mark>, cx: &mut Context<Self>) {
        self.changes = Changes { marks, current: None };
        cx.notify();
    }

    /// Paints the marks of this change, a `Mark::change`, stronger than the
    /// rest, so that the eye finds it after a jump (SN-9).
    pub fn set_current_change(&mut self, change: Option<usize>, cx: &mut Context<Self>) {
        self.changes.current = change;
        cx.notify();
    }
}

impl Changes {
    pub(super) fn paint(&self, f: &mut Frame, para: usize, p: &Paragraph, l: &ParagraphLayout, pb: f32, c: &GlyphCtx) {
        let (g, scroll, pitch) = (c.geom, c.scroll, c.geom.style.pitch);
        let first = self.marks.partition_point(|m| m.para < para);
        for m in self.marks[first..].iter().take_while(|m| m.para == para) {
            let Some((lines, readings)) = covered(&m.extent, p, l, g.style.line_length) else { continue };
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
            for (line, i0, i1) in lines {
                let b0 = pb + line as f32 * pitch;
                f.quads.push((g.rect(i0, i1, b0, b0 + pitch, scroll), tint));
                let (e0, e1) = l.line_em(line);
                let b = match m.kind {
                    MarkKind::Inserted => pb + e1 + 1.5,
                    MarkKind::Deleted => pb + (e0 + e1) / 2.0,
                };
                f.lines.push(stroke(i0, i1, b));
            }
            if m.kind == MarkKind::Deleted {
                let through = |rb: &&RubyBox| stroke(rb.inline0, rb.inline1, pb + (rb.block0 + rb.block1) / 2.0);
                f.lines.extend(readings.iter().map(through));
            }
        }
    }
}

fn covered<'l>(
    extent: &Extent,
    p: &Paragraph,
    l: &'l ParagraphLayout,
    measure: f32,
) -> Option<(Vec<(usize, f32, f32)>, Vec<&'l RubyBox>)> {
    match extent {
        Extent::Paragraph => {
            let full = |line: usize| l.lines.get(line).map_or(0.0, |x| x.extent).max(measure);
            let lines = (0..l.line_count()).map(|line| (line, 0.0, full(line))).collect();
            Some((lines, l.rubies.iter().collect()))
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
            Some((lines, readings))
        }
    }
}
