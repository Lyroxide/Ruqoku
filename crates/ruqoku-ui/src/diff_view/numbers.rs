//! What lies over a compared text: the number of each change, an edge round
//! the current one, and a bar where this text has nothing of a change, so
//! that the two versions can be matched by eye. The editor paints the tints
//! and lines of the changes themselves.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, Entity, IntoElement, Pixels, SharedString, Styled, TextAlign, TextRun,
    canvas, fill, outline, point, px, quad,
};

use ruqoku_core::compare::{Extent, Marked};
use ruqoku_core::doc::Pos;
use ruqoku_core::project::WritingMode;
use ruqoku_editor::{DocPos, EditorView, Typeface};

use crate::scale;
use crate::theme::Chrome;

/// The circle a number stands in, and the smallest that still holds one,
/// where the lines are close.
const CIRCLE: f32 = 18.0;
const LEAST_CIRCLE: f32 = 14.0;
/// How far a number keeps from the characters and the readings beside it.
const CLEAR: f32 = 1.0;
/// How thick the edge round the current change is.
const EDGE: f32 = 1.5;
/// How thick the bar is that stands for text only the other version has.
const BAR: f32 = 2.0;

/// A box on the page, measured along the lines and across them in the
/// direction they are read, so that one rule places a mark in both writing
/// modes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    along: (f32, f32),
    across: (f32, f32),
}

impl Place {
    fn on_page(b: Bounds<Pixels>, mode: WritingMode) -> Place {
        let (x, y) = ((b.left().as_f32(), b.right().as_f32()), (b.top().as_f32(), b.bottom().as_f32()));
        match mode {
            WritingMode::Horizontal => Place { along: x, across: y },
            WritingMode::Vertical => Place { along: y, across: (-x.1, -x.0) },
        }
    }

    fn in_window(self, mode: WritingMode) -> Bounds<Pixels> {
        let (a, b) = (self.along, self.across);
        let (x, y) = match mode {
            WritingMode::Horizontal => (a, b),
            WritingMode::Vertical => ((-b.1, -b.0), a),
        };
        Bounds::from_corners(point(px(x.0), px(y.0)), point(px(x.1), px(y.1)))
    }

    fn size(self) -> f32 {
        self.across.1 - self.across.0
    }

    /// The edge round a stretch of one line. It stands clear of the tint, and
    /// never reaches the lines beside it, `pitch` away.
    fn edged(self, pitch: f32) -> Place {
        let room = ((pitch - self.size()) / 2.0 - 0.5).max(EDGE);
        let out = (self.size() * 0.22 + 3.0 + EDGE).min(room);
        let along = 3.0 + EDGE;
        Place {
            along: (self.along.0 - along, self.along.1 + along),
            across: (self.across.0 - out, self.across.1 + out),
        }
    }

    /// The bar across the line in front of this character.
    fn bar(self) -> Place {
        let out = self.size() * 0.175;
        Place {
            along: (self.along.0 - BAR / 2.0, self.along.0 + BAR / 2.0),
            across: (self.across.0 - out, self.across.1 + out),
        }
    }

    /// The circle round a change's number, by its first character: in the gap
    /// before the line, at the shoulder of a column or over horizontal words,
    /// and past none of `beside`, which stands in the same gap. `pitch` is
    /// from one line to the next, `digits` how wide the number is, and `start`
    /// where the view starts along the lines.
    fn number(self, digits: f32, beside: &[(f32, f32)], pitch: f32, start: f32, mode: WritingMode) -> Place {
        let gap = pitch - self.size();
        let circle = (gap - 2.0 * CLEAR).clamp(LEAST_CIRCLE, CIRCLE);
        // Several digits make the circle a pill.
        let wide = (digits + circle - 10.0).max(circle);
        let (middle, long, deep) = match mode {
            WritingMode::Horizontal => (self.along.0 + 5.0, wide, circle),
            WritingMode::Vertical => (self.along.0 + 4.0, circle, wide),
        };
        let from = clear_of(beside, middle - long / 2.0, long, start);
        // Where the gap is too small for it, it takes as much of either line.
        let middle = self.across.0 - (deep / 2.0 + CLEAR).min(gap / 2.0);
        Place { along: (from, from + long), across: (middle - deep / 2.0, middle + deep / 2.0) }
    }
}

/// Where something `long` along a line starts so that it covers none of
/// `beside`: as near to `wanted` as it can, and not before `start`.
fn clear_of(beside: &[(f32, f32)], wanted: f32, long: f32, start: f32) -> f32 {
    let free = |at: &f32| *at >= start && beside.iter().all(|b| at + long <= b.0 || *at >= b.1);
    let next_to = beside.iter().flat_map(|b| [b.0 - CLEAR - long, b.1 + CLEAR]);
    let nearest = |a: &f32, b: &f32| (a - wanted).abs().total_cmp(&(b - wanted).abs());
    [wanted].into_iter().chain(next_to).filter(free).min_by(nearest).unwrap_or(wanted)
}

/// Adds a stretch of `para` to `runs`, as one with the last where it goes on
/// from it: what was removed and what came in its place stand side by side in
/// the inline text.
fn join(runs: &mut Vec<(usize, Range<usize>)>, para: usize, bytes: Range<usize>) {
    match runs.last_mut() {
        Some((p, last)) if *p == para && last.end == bytes.start => last.end = bytes.end,
        _ => runs.push((para, bytes)),
    }
}

/// The character a change begins at or is missing before, and from where to
/// where along its line the readings and marks of emphasis beside it stand.
struct Cell {
    at: Place,
    beside: Vec<(f32, f32)>,
}

/// Where the changes in view stand this frame.
#[derive(Default)]
struct Placed {
    /// Each change's number, from 0, and its first character here.
    numbers: Vec<(usize, Cell)>,
    /// The changes this text has nothing of, and the character they stand
    /// before.
    gaps: Vec<(usize, Cell)>,
    /// The current change, line by line.
    edges: Vec<Place>,
    pitch: Option<f32>,
}

/// The changes in the paragraphs in view. No other paragraph is measured.
fn placed(text: &Marked, editor: &mut EditorView, current: Option<usize>, cx: &App) -> Placed {
    let mode = editor.mode();
    let mut out = Placed { pitch: editor.page_box().map(|b| b.pitch), ..Placed::default() };
    let Some((first, last)) = editor.visible_text() else { return out };
    let (first, last) = (first.pos.para, last.pos.para);
    let Marked { doc, marks, anchors } = text;
    let cell = |editor: &mut EditorView, at: Pos| {
        let (at, beside) = editor.cell_in_view(DocPos::new(0, at), cx)?;
        let along = |b: Bounds<Pixels>| Place::on_page(b, mode).along;
        Some(Cell { at: Place::on_page(at, mode), beside: beside.into_iter().map(along).collect() })
    };

    let mut runs = Vec::new();
    let from = marks.partition_point(|m| m.para < first);
    for (i, m) in marks.iter().enumerate().skip(from).take_while(|(_, m)| m.para <= last) {
        let Some(para) = doc.paragraphs().get(m.para) else { break };
        let bytes = match &m.extent {
            Extent::Paragraph => 0..para.text.len(),
            Extent::Range(r) => r.clone(),
        };
        let begins = i == 0 || marks[i - 1].change != m.change;
        if begins && let Some(c) = cell(editor, Pos::new(m.para, bytes.start)) {
            out.numbers.push((m.change, c));
        }
        if current == Some(m.change) {
            join(&mut runs, m.para, bytes);
        }
    }
    let from = anchors.partition_point(|a| a.para < first);
    for (k, at) in anchors.iter().enumerate().skip(from).take_while(|(_, a)| a.para <= last) {
        let here = marks.binary_search_by_key(&k, |m| m.change).is_ok();
        if !here && let Some(c) = cell(editor, *at) {
            out.gaps.push((k, c));
        }
    }
    for (para, bytes) in runs {
        let run = Pos::new(para, bytes.start)..Pos::new(para, bytes.end);
        out.edges.extend(editor.boxes_in_view(0, &run, cx).into_iter().map(|b| Place::on_page(b, mode)));
    }
    out
}

/// The layer over `editor`, which shows `text`. It takes no clicks.
pub(super) fn laid_over(
    editor: &Entity<EditorView>,
    text: &Arc<Marked>,
    current: Option<usize>,
    c: &Chrome,
    cx: &App,
) -> impl IntoElement + use<> {
    let (editor, text, c) = (editor.clone(), text.clone(), c.clone());
    let mode = editor.read(cx).mode();
    let font = Typeface::Gothic.font(cx);
    canvas(
        move |_, _, cx| editor.update(cx, |e, cx| placed(&text, e, current, cx)),
        move |bounds, placed, window, cx| {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let mark = |k: usize| if current == Some(k) { c.accent } else { c.faint };
                for (k, before) in &placed.gaps {
                    window.paint_quad(fill(before.at.bar().in_window(mode), mark(*k)));
                }
                let pitch = |at: &Place| placed.pitch.unwrap_or(at.size() * 1.8);
                for at in &placed.edges {
                    let edge = outline(at.edged(pitch(at)).in_window(mode), c.accent, BorderStyle::Solid);
                    window.paint_quad(edge.border_widths(px(EDGE)).corner_radii(px(3.0)));
                }
                let start = Place::on_page(bounds, mode).along.0;
                for (k, Cell { at, beside }) in placed.numbers.iter().chain(&placed.gaps) {
                    let chosen = current == Some(*k);
                    let (ground, ink) = if chosen { (c.accent, c.bg) } else { (c.bg, c.muted) };
                    let digits = SharedString::from((k + 1).to_string());
                    let run = TextRun {
                        len: digits.len(),
                        font: font.clone(),
                        color: ink,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = window.text_system().shape_line(digits, scale::COUNT, &[run], None);
                    let circle = at.number(line.width.as_f32(), beside, pitch(at), start, mode).in_window(mode);
                    let round = circle.size.width.min(circle.size.height) / 2.0;
                    window.paint_quad(quad(circle, round, ground, px(1.0), mark(*k), BorderStyle::Solid));
                    let origin = point(circle.center().x - line.width / 2.0, circle.top());
                    let _ = line.paint(origin, circle.size.height, TextAlign::Left, None, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    const MODES: [WritingMode; 2] = [WritingMode::Horizontal, WritingMode::Vertical];

    fn cell(x: f32, y: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(20.0), px(20.0)))
    }

    #[test]
    fn a_place_goes_to_the_page_and_back() {
        for mode in MODES {
            assert_eq!(Place::on_page(cell(300.0, 40.0), mode).in_window(mode), cell(300.0, 40.0), "{mode:?}");
        }
    }

    /// The circle of a one-digit number by the character at (300, 40), by the
    /// left, the top, the right and the bottom.
    fn circle(mode: WritingMode, beside: &[(f32, f32)], pitch: f32, start: f32) -> [f32; 4] {
        let b = Place::on_page(cell(300.0, 40.0), mode).number(7.0, beside, pitch, start, mode).in_window(mode);
        [b.left(), b.top(), b.right(), b.bottom()].map(|v| v.as_f32())
    }

    #[test]
    fn a_number_stands_in_the_gap_by_the_first_character() {
        let at = |mode| circle(mode, &[], 44.0, 0.0);
        assert_eq!(at(WritingMode::Vertical), [321.0, 35.0, 339.0, 53.0], "right of the column");
        assert_eq!(at(WritingMode::Horizontal), [296.0, 21.0, 314.0, 39.0], "over the line");
    }

    #[test]
    fn a_number_keeps_off_the_readings_in_its_gap() {
        let (across, down) = (WritingMode::Horizontal, WritingMode::Vertical);
        // The reading of the word the change begins with.
        assert_eq!(circle(across, &[(300.0, 340.0)], 44.0, 0.0), [281.0, 21.0, 299.0, 39.0], "it is before it");
        assert_eq!(circle(down, &[(40.0, 80.0)], 44.0, 0.0), [321.0, 21.0, 339.0, 39.0]);
        // One that starts where the view does, or right after another.
        for (start, before) in [(295.0, None), (0.0, Some((250.0, 295.0)))] {
            let beside: Vec<(f32, f32)> = before.into_iter().chain([(300.0, 340.0)]).collect();
            assert_eq!(circle(across, &beside, 44.0, start), [341.0, 21.0, 359.0, 39.0], "then after it");
        }
        assert_eq!(circle(across, &[(200.0, 290.0), (320.0, 360.0)], 44.0, 0.0), circle(across, &[], 44.0, 0.0));
    }

    #[test]
    fn a_number_is_smaller_where_the_lines_are_close() {
        for (pitch, across) in [(44.0, 18.0), (38.0, 16.0), (32.0, 14.0), (30.0, 14.0)] {
            for mode in MODES {
                let [left, top, right, bottom] = circle(mode, &[], pitch, 0.0);
                assert_eq!((right - left, bottom - top), (across, across), "{mode:?} at {pitch}");
                let into = if mode == WritingMode::Vertical { 320.0 - left } else { bottom - 40.0 };
                assert!(into <= 2.0 && (into < 0.0 || pitch < 36.0), "{mode:?} at {pitch}: {into} into the text");
            }
        }
    }

    #[test]
    fn a_bar_crosses_the_line_where_text_is_missing() {
        let bar = |mode| Place::on_page(cell(300.0, 40.0), mode).bar().in_window(mode);
        let across = bar(WritingMode::Vertical);
        assert_eq!((across.size.width, across.size.height), (px(27.0), px(BAR)));
        let down = bar(WritingMode::Horizontal);
        assert_eq!((down.size.width, down.size.height), (px(BAR), px(27.0)));
    }

    #[test]
    fn the_edge_keeps_off_the_lines_beside_it() {
        let one = Place::on_page(cell(0.0, 0.0), WritingMode::Horizontal);
        assert!((one.edged(44.0).across.1 - 28.9).abs() < 0.01, "clear of the tint where the lines are far apart");
        for pitch in [24.0, 30.0, 36.0] {
            let edge = one.edged(pitch);
            assert!(edge.across.1 - 20.0 <= (pitch - 20.0) / 2.0, "{pitch}: {edge:?}");
            assert!(edge.across.1 > 20.0, "{pitch}: {edge:?}");
        }
    }

    #[test]
    fn what_was_removed_and_what_replaced_it_are_edged_as_one() {
        let mut runs = Vec::new();
        for (para, bytes) in [(0, 3..6), (0, 6..12), (0, 15..18), (1, 18..21)] {
            join(&mut runs, para, bytes);
        }
        assert_eq!(runs, [(0, 3..12), (0, 15..18), (1, 18..21)]);
    }
}
