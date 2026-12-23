//! The lines of the page itself: the two that frame it at both ends of its
//! lines of text, and the ruled ones between them.

use std::ops::{Range, RangeInclusive};

use gpui_kit::{Bounds, Hsla, Pixels, px};

use ruqoku_core::project::WritingMode;
use ruqoku_text::layout::{Layer, ParagraphLayout};

use super::EditorView;
use super::geom::{Geom, HAIR};
use super::rows::RowRef;

/// How a page is ruled.
pub(super) struct Ruling {
    /// `None` without ruled lines.
    pub ink: Option<Hsla>,
    /// The two lines round the page, which a look has none of.
    pub edge: Hsla,
    /// The page goes on before the text and after it, as far as the view
    /// does: over a look's paper, and where typewriter scrolling shows blank
    /// page on either side of the text.
    pub endless: bool,
    /// Whether the empty line between two documents stays without a rule at
    /// its end, for more space before the title.
    pub spaced: bool,
}

impl EditorView {
    pub(super) fn rule_page(
        &self,
        g: &Geom,
        ruling: &Ruling,
        visible: Range<usize>,
        scroll: f32,
    ) -> Vec<(Bounds<Pixels>, Hsla)> {
        let pitch = g.style.pitch;
        let (top, bottom) = (scroll - g.lead, scroll - g.lead + g.viewport);
        let flow = g.page.as_ref().map_or(0.0, |p| self.rows.total().max(p.least()));
        let mut out = Vec::new();
        if let Some(ink) = ruling.ink {
            // One more at either end, which the view cuts off.
            let mut shown = (top / pitch).floor() as i64 - 1..=(bottom / pitch).ceil() as i64;
            if !ruling.endless {
                shown = 1i64.max(*shown.start())..=((flow / pitch).round() as i64).min(*shown.end());
            }
            let ends = match &g.page {
                Some(p) => (-p.pad(), p.frame.1 - p.border - p.start),
                None => (-g.style.size * 0.35, g.style.line_length + g.style.size * 0.35),
            };
            self.rules(g, shown, ends, ruling.spaced, visible, |n, (i0, i1)| {
                out.push((rule_rect(g, n, i0, i1, scroll), ink));
            });
        }
        if let Some(p) = &g.page {
            let (first, end) = (g.box_start(0), flow + g.box_start(0));
            let (b0, b1) = if ruling.endless { (top, bottom) } else { (first.max(top), end.min(bottom)) };
            for i0 in [p.frame.0 - p.start, p.frame.1 - p.border - p.start] {
                if b0 < b1 {
                    out.push((g.rect(i0, i0 + p.border, b0, b1, scroll), ruling.edge));
                }
            }
        }
        out
    }

    /// Gives `draw` what there is of each ruled line in `shown`: none inside
    /// a title, and nothing beside a reading that would touch it.
    fn rules(
        &self,
        g: &Geom,
        shown: RangeInclusive<i64>,
        ends: (f32, f32),
        spaced: bool,
        visible: Range<usize>,
        mut draw: impl FnMut(i64, (f32, f32)),
    ) {
        let number = |block: f32| (block / g.style.pitch).round() as i64;
        let mut left_out = Vec::new();
        let mut gaps: Vec<(i64, (f32, f32))> = Vec::new();
        for row in visible {
            let start = self.rows.start(row);
            match self.rows.locate(row) {
                RowRef::Heading(src) => {
                    let band = g.band_before(src);
                    // A title's lines are two of the text's each, and an
                    // empty one follows them.
                    let lines = number(self.rows.extent(row) - band) - 1;
                    let first = number(start + band);
                    left_out.extend((first + 1..first + lines).step_by(2));
                    if spaced && src > 0 && lines > 0 {
                        left_out.push(first);
                    }
                }
                RowRef::Para(src, para) if g.breaks_beside_ruby => {
                    let composed = self.composing.as_ref().is_some_and(|c| c.src == src && c.comp.para == para);
                    let l = if composed {
                        self.comp_layout.as_ref().map(|(_, _, l)| l)
                    } else {
                        self.rows.row(row).layout.as_ref()
                    };
                    if let Some(l) = l {
                        let first = number(start);
                        gaps.extend(beside_lines(l).map(|(line, ends)| (first + i64::from(line), ends)));
                    }
                }
                RowRef::Para(..) => {}
            }
        }
        for n in shown.filter(|n| !left_out.contains(n)) {
            let here = gaps.iter().filter(|(line, _)| *line == n).map(|(_, ends)| *ends);
            for part in segments(ends, here.collect()) {
                draw(n, part);
            }
        }
    }
}

/// The readings and the emphasis marks of a paragraph: the line each stands
/// beside, and from where to where along it.
fn beside_lines(l: &ParagraphLayout) -> impl Iterator<Item = (u32, (f32, f32))> {
    let clear = |i0: f32, i1: f32| (i0 - HAIR, i1 + HAIR);
    let readings = l.rubies.iter().map(move |rb| (rb.line, clear(rb.inline0, rb.inline1)));
    let marks = l.glyphs.iter().filter(|m| m.layer == Layer::Mark);
    let marked = marks.filter_map(move |m| l.clusters.get(m.cluster as usize));
    readings.chain(marked.map(move |c| (c.line, clear(c.inline0, c.inline1))))
}

fn rule_rect(g: &Geom, n: i64, i0: f32, i1: f32, scroll: f32) -> Bounds<Pixels> {
    let (b0, b1) = g.rule(n);
    let mut r = g.rect(i0, i1, b0, b1, scroll);
    // It is a whole pixel already, but for the rounding of its place in a
    // long text.
    match g.mode {
        WritingMode::Horizontal => {
            r.origin.y = px(g.snap(r.origin.y.as_f32()));
            r.size.height = px(g.hair());
        }
        WritingMode::Vertical => {
            r.origin.x = px(g.snap(r.origin.x.as_f32()));
            r.size.width = px(g.hair());
        }
    }
    r
}

/// What is left of a line from `i0` to `i1` without `gaps`.
fn segments((i0, i1): (f32, f32), mut gaps: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut left = Vec::with_capacity(gaps.len() + 1);
    let mut from = i0;
    for (a, b) in gaps {
        if a.min(i1) > from {
            left.push((from, a.min(i1)));
        }
        from = from.max(b);
    }
    if from < i1 {
        left.push((from, i1));
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_whole_where_nothing_stands_beside_it() {
        assert_eq!(segments((-9.0, 100.0), Vec::new()), [(-9.0, 100.0)]);
    }

    #[test]
    fn a_line_breaks_off_beside_each_reading() {
        let gaps = vec![(60.0, 80.0), (20.0, 40.0), (30.0, 45.0)];
        assert_eq!(segments((-9.0, 100.0), gaps), [(-9.0, 20.0), (45.0, 60.0), (80.0, 100.0)]);
    }

    #[test]
    fn a_reading_past_the_end_leaves_no_scrap_of_line() {
        assert_eq!(segments((0.0, 100.0), vec![(-5.0, 10.0), (90.0, 120.0)]), [(10.0, 90.0)]);
        assert!(segments((0.0, 100.0), vec![(0.0, 100.0), (110.0, 120.0)]).is_empty());
        assert!(segments((0.0, 100.0), vec![(-5.0, 130.0)]).is_empty());
    }
}
