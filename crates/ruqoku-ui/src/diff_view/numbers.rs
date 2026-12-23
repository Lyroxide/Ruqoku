//! What lies over a compared text: the number of each change, an edge round
//! the current one, and a bar where this text has nothing of a change, so
//! that the two versions can be matched by eye. The editor paints the tints
//! and lines of the changes themselves.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, Context, Entity, EntityInputHandler, IntoElement, Pixels, Point,
    SharedString, Styled, TextAlign, TextRun, Window, canvas, fill, outline, point, px, quad, size,
};

use ruqoku_core::compare::{Extent, Marked};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::project::WritingMode;
use ruqoku_editor::ime::Utf16Index;
use ruqoku_editor::{EditorView, Typeface};

use crate::scale;
use crate::theme::Chrome;

/// The circle a number stands in.
const CIRCLE: f32 = 18.0;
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

    fn same_line(self, other: Place) -> bool {
        (self.across.0 - other.across.0).abs() < 1.0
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

    /// Where the middle of a change's number is, by its first character: at
    /// the shoulder of the line in vertical writing, over it in horizontal.
    fn number(self, mode: WritingMode) -> Point<Pixels> {
        let (along, across) = match mode {
            WritingMode::Horizontal => (self.along.0 + 5.0, self.across.0 - CIRCLE / 2.0 - 1.0),
            WritingMode::Vertical => (self.along.0 + 4.0, self.across.0 - 3.0),
        };
        Place { along: (along, along), across: (across, across) }.in_window(mode).origin
    }
}

/// The stretches of `count` characters that stand on one line each, from the
/// first line that reaches `seen.0` until one begins past `seen.1`. `line_of`
/// says how far across the page the line of a character begins. That never
/// falls from one character to the next, so a line's end is found by halving,
/// and a paragraph as long as a book costs no more than a short one.
fn lines(count: usize, seen: (f32, f32), mut line_of: impl FnMut(usize) -> f32) -> Vec<Range<usize>> {
    let (mut start, mut past) = (0, count);
    while start < past {
        let mid = start + (past - start) / 2;
        if line_of(mid) < seen.0 { start = mid + 1 } else { past = mid }
    }
    let mut lines = Vec::new();
    while start < count {
        let here = line_of(start);
        if here > seen.1 {
            break;
        }
        let (mut on, mut past) = (start, count);
        while past - on > 1 {
            let mid = on + (past - on) / 2;
            if line_of(mid) - here < 1.0 { on = mid } else { past = mid }
        }
        lines.push(start..past);
        start = past;
    }
    lines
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

/// A compared text, ready to be asked where its changes stand.
pub(crate) struct Numbered {
    text: Marked,
    index: Utf16Index,
}

/// Where the changes in view stand this frame.
#[derive(Default)]
struct Placed {
    /// Each change's number, from 0, and its first character here.
    numbers: Vec<(usize, Place)>,
    /// The changes this text has nothing of, and the character they stand
    /// before.
    gaps: Vec<(usize, Place)>,
    /// The current change, line by line.
    edges: Vec<Place>,
    pitch: Option<f32>,
}

impl Numbered {
    pub fn new(text: &Marked) -> Arc<Numbered> {
        Arc::new(Numbered { index: Utf16Index::from_doc(&text.doc), text: text.clone() })
    }

    /// A text with nothing changed in it, to be asked where a passage stands.
    pub fn plain(doc: &Document) -> Arc<Numbered> {
        Self::new(&Marked { doc: doc.clone(), marks: Vec::new(), anchors: Vec::new() })
    }

    /// What of a passage is in view, one box for the characters on each line,
    /// as the editor last laid them out. A passage with no text in it is the
    /// cell it stands before.
    pub fn boxes(
        &self,
        editor: &mut EditorView,
        passage: &Range<Pos>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Vec<Bounds<Pixels>> {
        let Some((first, last)) = editor.visible_text() else { return Vec::new() };
        let mode = editor.mode();
        let seen = Place::on_page(bounds, mode).across;
        let (start, end) = (passage.start, passage.end);
        let mut out: Vec<Place> = Vec::new();
        for para in start.para.max(first.pos.para)..=end.para.min(last.pos.para) {
            if start == end {
                out.extend(self.place(editor, start, window, cx));
                break;
            }
            let Some(text) = self.text.doc.paragraphs().get(para).map(|p| p.text.len()) else { break };
            let from = if para == start.para { start.off } else { 0 };
            let to = if para == end.para { end.off } else { text };
            if from < to {
                out.extend(self.line_by_line(editor, para, from..to, seen, window, cx));
            }
        }
        out.into_iter().map(|at| at.in_window(mode)).collect()
    }

    /// The character at `at` as the editor last laid it out.
    fn place(
        &self,
        editor: &mut EditorView,
        at: Pos,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Option<Place> {
        let before = self.text.doc.paragraphs().get(at.para)?.text.get(..at.off)?;
        let u = self.index.start(at.para) + before.chars().map(char::len_utf16).sum::<usize>();
        let mode = editor.mode();
        editor.bounds_for_range(u..u, Bounds::default(), window, cx).map(|b| Place::on_page(b, mode))
    }

    /// The changes in the paragraphs in view. No other paragraph is measured.
    fn placed(
        &self,
        editor: &mut EditorView,
        current: Option<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Placed {
        let mut out = Placed { pitch: editor.page_box().map(|b| b.pitch), ..Placed::default() };
        let Some((first, last)) = editor.visible_text() else { return out };
        let (first, last) = (first.pos.para, last.pos.para);
        let Marked { doc, marks, anchors } = &self.text;

        let mut runs = Vec::new();
        let from = marks.partition_point(|m| m.para < first);
        for (i, m) in marks.iter().enumerate().skip(from).take_while(|(_, m)| m.para <= last) {
            let Some(para) = doc.paragraphs().get(m.para) else { break };
            let bytes = match &m.extent {
                Extent::Paragraph => 0..para.text.len(),
                Extent::Range(r) => r.clone(),
            };
            let begins = i == 0 || marks[i - 1].change != m.change;
            if begins && let Some(p) = self.place(editor, Pos::new(m.para, bytes.start), window, cx) {
                out.numbers.push((m.change, p));
            }
            if current == Some(m.change) {
                join(&mut runs, m.para, bytes);
            }
        }
        let from = anchors.partition_point(|a| a.para < first);
        for (k, at) in anchors.iter().enumerate().skip(from).take_while(|(_, a)| a.para <= last) {
            let here = marks.binary_search_by_key(&k, |m| m.change).is_ok();
            if !here && let Some(p) = self.place(editor, *at, window, cx) {
                out.gaps.push((k, p));
            }
        }
        let seen = Place::on_page(bounds, editor.mode()).across;
        for (para, bytes) in runs {
            out.edges.extend(self.line_by_line(editor, para, bytes, seen, window, cx));
        }
        out
    }

    fn line_by_line(
        &self,
        editor: &mut EditorView,
        para: usize,
        bytes: Range<usize>,
        seen: (f32, f32),
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Vec<Place> {
        let Some(text) = self.text.doc.paragraphs().get(para).and_then(|p| p.text.get(bytes.clone())) else {
            return Vec::new();
        };
        let mut starts: Vec<usize> = text.char_indices().map(|(i, _)| bytes.start + i).collect();
        if starts.is_empty() {
            // A blank line that came or went shows as one empty cell.
            starts.push(bytes.start);
        }
        let mut at = |off: usize| self.place(editor, Pos::new(para, off), window, cx);
        let size = at(starts[0]).map_or(0.0, Place::size);
        let seen = (seen.0 - size, seen.1);
        let found = lines(starts.len(), seen, |i| at(starts[i]).map_or(f32::INFINITY, |p| p.across.0));
        let mut out = Vec::with_capacity(found.len());
        for line in found {
            let (Some(first), Some(last)) = (at(starts[line.start]), at(starts[line.end - 1])) else { continue };
            // What follows on the same line ends the stretch to the pixel,
            // where a half-width letter is narrower than its cell.
            let after = at(starts.get(line.end).copied().unwrap_or(bytes.end));
            let end = match after {
                Some(p) if p.same_line(first) && p.along.0 > first.along.0 => p.along.0,
                _ => last.along.1,
            };
            out.push(Place { along: (first.along.0, end), across: first.across });
        }
        out
    }
}

/// The layer over `editor`, which shows `text`. It takes no clicks.
pub(super) fn laid_over(
    editor: &Entity<EditorView>,
    text: &Arc<Numbered>,
    current: Option<usize>,
    c: &Chrome,
    cx: &App,
) -> impl IntoElement + use<> {
    let (editor, text, c) = (editor.clone(), text.clone(), c.clone());
    let mode = editor.read(cx).mode();
    let font = Typeface::Gothic.font(cx);
    canvas(
        move |bounds, window, cx| editor.update(cx, |e, cx| text.placed(e, current, bounds, window, cx)),
        move |bounds, placed, window, cx| {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let mark = |k: usize| if current == Some(k) { c.accent } else { c.faint };
                for (k, at) in &placed.gaps {
                    window.paint_quad(fill(at.bar().in_window(mode), mark(*k)));
                }
                for at in &placed.edges {
                    let pitch = placed.pitch.unwrap_or(at.size() * 1.8);
                    let edge = outline(at.edged(pitch).in_window(mode), c.accent, BorderStyle::Solid);
                    window.paint_quad(edge.border_widths(px(EDGE)).corner_radii(px(3.0)));
                }
                for (k, at) in placed.numbers.iter().chain(&placed.gaps) {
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
                    // Three digits make the circle a pill.
                    let width = (line.width + px(8.0)).max(px(CIRCLE));
                    let middle = at.number(mode);
                    let origin = point(middle.x - width / 2.0, middle.y - px(CIRCLE / 2.0));
                    let circle = Bounds::new(origin, size(width, px(CIRCLE)));
                    let round = px(CIRCLE / 2.0);
                    window.paint_quad(quad(circle, round, ground, px(1.0), mark(*k), BorderStyle::Solid));
                    let start = point(middle.x - line.width / 2.0, circle.top());
                    let _ = line.paint(start, circle.size.height, TextAlign::Left, None, window, cx);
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

    #[test]
    fn a_number_stands_at_the_shoulder_of_the_line_or_over_it() {
        let at = |mode| {
            let p = Place::on_page(cell(300.0, 40.0), mode).number(mode);
            (p.x.as_f32(), p.y.as_f32())
        };
        assert_eq!(at(WritingMode::Vertical), (323.0, 44.0), "right of the column, by its first character");
        assert_eq!(at(WritingMode::Horizontal), (305.0, 30.0), "clear above the line");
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
    fn a_stretch_is_split_where_its_lines_turn() {
        // Five characters to a line, the lines 30 apart.
        let line_of = |i: usize| (i / 5) as f32 * 30.0;
        let all = (f32::NEG_INFINITY, f32::INFINITY);
        assert_eq!(lines(12, all, line_of), [0..5, 5..10, 10..12]);
        assert_eq!(lines(4, all, line_of), [0..4]);
        assert!(lines(0, all, line_of).is_empty());
        assert_eq!(lines(12, all, |_| 0.0), [0..12], "one line");
    }

    #[test]
    fn only_the_lines_in_view_are_looked_for() {
        let mut asked = 0;
        let found = lines(1_000_000, (3000.0, 3065.0), |i| {
            asked += 1;
            (i / 40) as f32 * 30.0
        });
        assert_eq!(found, [4000..4040, 4040..4080, 4080..4120]);
        assert!(asked < 200, "{asked} characters measured");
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
