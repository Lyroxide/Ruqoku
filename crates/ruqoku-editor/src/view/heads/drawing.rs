//! Drawing the margin: threads and dots on whole pixels of the screen, round
//! marks, and the writing over them.

use gpui_kit::{App, BorderStyle, Bounds, ContentMask, Hsla, PaintQuad, Pixels, Window, fill, point, px, quad};

use super::leaders::Piece;
use super::writing::Paper;
use crate::glyphs::{self, Draw};
use crate::view::geom::whole;

/// How wide a dot at the end of a thread is, and one with a number in it.
pub const DOT: f32 = 7.0;
pub const NUMBERED: f32 = 17.0;
/// How wide the thread of a lit note is.
const LIT: f32 = 1.5;

/// The margin of one frame, from the bottom up.
#[derive(Default)]
pub struct Margin {
    quads: Vec<PaintQuad>,
    writing: Vec<(Option<Bounds<Pixels>>, Vec<Draw>)>,
}

impl Margin {
    pub fn push(&mut self, q: PaintQuad) {
        self.quads.push(q);
    }

    /// Writing, of which only what is `within` shows.
    pub fn write(&mut self, within: Option<Bounds<Pixels>>, draws: Vec<Draw>) {
        self.writing.push((within, draws));
    }

    pub fn paint(&self, window: &mut Window, cx: &mut App) {
        for q in &self.quads {
            window.paint_quad(q.clone());
        }
        for (within, draws) in &self.writing {
            let mask = within.map(|bounds| ContentMask { bounds });
            window.with_content_mask(mask, |window| glyphs::paint(draws, window, cx));
        }
    }
}

/// How a thread is drawn where there are no colours to tell kinds apart: so
/// much of it, and so much left out.
pub type Dash = Option<(f32, f32)>;

/// What threads are drawn with.
pub struct Thread {
    pub paper: Paper,
    /// The screen's pixels to one of the view's.
    pub scale: f32,
    /// How thick a thread is, in whole pixels of the screen.
    pub hair: f32,
}

impl Thread {
    /// The two edges of a thread whose middle is about at `middle`.
    fn edges(&self, middle: f32) -> (f32, f32) {
        let from = whole(middle - self.hair / 2.0, self.scale);
        (from, from + self.hair)
    }

    /// The middle of the thread that is drawn for one about at `middle`.
    pub fn middle(&self, middle: f32) -> f32 {
        self.edges(middle).0 + self.hair / 2.0
    }

    /// A size with its middle on the middle of a thread when its edges are on
    /// whole pixels.
    pub fn round(&self, size: f32) -> f32 {
        let (size, hair) = ((size * self.scale).round(), (self.hair * self.scale).round());
        (if (size - hair) % 2.0 == 0.0 { size } else { size + 1.0 }) / self.scale
    }

    /// The pieces of the screen that `piece` covers, as thick as a thread and
    /// `more` on either side.
    fn strokes<K>(&self, piece: &Piece<K>, dash: Dash, more: f32) -> Vec<Bounds<Pixels>> {
        let ((a0, v0), (a1, v1)) = (piece.a, piece.b);
        let half = self.hair / 2.0;
        let along_the_line = a0 == a1;
        let (at, from, to) = if along_the_line { (a0, v0.min(v1), v0.max(v1)) } else { (v0, a0.min(a1), a0.max(a1)) };
        let (e0, e1) = self.edges(at);
        let thick = (e0 - more, e1 + more);
        // Past the corners by half a thread, so that they are filled.
        let (from, to) = (from - half, to + half);
        let rect = |run: (f32, f32)| {
            if along_the_line { self.paper.rect(thick, run) } else { self.paper.rect(run, thick) }
        };
        match dash {
            None => vec![rect((from, to))],
            Some((on, off)) => dashes(from, to, on, off).map(rect).collect(),
        }
    }

    pub fn draw<K>(&self, out: &mut Margin, piece: &Piece<K>, ink: Hsla, dash: Dash) {
        for b in self.strokes(piece, dash, 0.0) {
            out.push(fill(b, ink));
        }
    }

    /// Draws it half as thick again. What that takes of a pixel on either
    /// side is drawn as faint as it is thin, so the thread stays where it is.
    pub fn draw_lit<K>(&self, out: &mut Margin, piece: &Piece<K>, ink: Hsla, dash: Dash) {
        let pixel = 1.0 / self.scale;
        let share = ((LIT - self.hair) / 2.0 * self.scale).clamp(0.0, 1.0);
        for b in self.strokes(piece, dash, pixel) {
            out.push(fill(b, ink.opacity(share)));
        }
        self.draw(out, piece, ink, dash);
    }

    fn circle(&self, size: f32, (across, along): (f32, f32)) -> Bounds<Pixels> {
        let half = self.round(size) / 2.0;
        let (across, along) = (self.middle(across), self.middle(along));
        self.paper.rect((across - half, across + half), (along - half, along + half))
    }

    /// The dot where a thread ends. `hollow` shows the page in it.
    pub fn dot(&self, out: &mut Margin, at: (f32, f32), ink: Hsla, hollow: Option<Hsla>) {
        let b = self.circle(DOT, at);
        out.push(ring(b, hollow.unwrap_or(ink), px(1.0), ink, BorderStyle::Solid));
    }

    /// A dot large enough for a number, and where the number goes.
    pub fn numbered(&self, out: &mut Margin, at: (f32, f32), ink: Hsla, page: Hsla) -> Bounds<Pixels> {
        let b = self.circle(NUMBERED, at);
        out.push(ring(b, page, px(1.0), ink, BorderStyle::Solid));
        b
    }
}

/// How far back from the words a numbered dot stands, so that its foot ends
/// where a small one's does.
pub const NUMBER_BACK: f32 = 6.0;

/// A round shape as wide as `b`.
pub fn ring(b: Bounds<Pixels>, ground: Hsla, edge: Pixels, ink: Hsla, style: BorderStyle) -> PaintQuad {
    quad(b, b.size.width / 2.0, ground, edge, ink, style)
}

fn dashes(from: f32, to: f32, on: f32, off: f32) -> impl Iterator<Item = (f32, f32)> {
    let count = ((to - from) / (on + off)).ceil().max(0.0) as usize;
    (0..count).map(move |n| {
        let start = from + n as f32 * (on + off);
        (start, (start + on).min(to))
    })
}

/// `b` moved by whole pixels until it is inside `room`, or as far as its
/// leading corner allows where it is larger.
pub fn moved_into(b: Bounds<Pixels>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    let into = |from: Pixels, size: Pixels, start: Pixels, end: Pixels| from.min(end - size).max(start);
    let x = into(b.left(), b.size.width, room.left(), room.right());
    let y = into(b.top(), b.size.height, room.top(), room.bottom());
    Bounds::new(point(x, y), b.size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;
    use ruqoku_core::project::WritingMode;

    fn thread(scale: f32) -> Thread {
        let paper = Paper { mode: WritingMode::Vertical, across: 900.0, along: 40.0 };
        Thread { paper, scale, hair: scale.floor().max(1.0) / scale }
    }

    #[test]
    fn threads_and_dots_cover_whole_pixels_with_one_middle() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let t = thread(scale);
            for middle in [100.5, 100.2, 133.0, 71.75] {
                let (from, to) = t.edges(middle);
                let on_a_pixel = |v: f32| ((v * scale).round() - v * scale).abs() < 1e-2;
                assert!(on_a_pixel(from) && on_a_pixel(to), "{scale}: {from} to {to}");
                assert!((t.middle(middle) - middle).abs() <= 1.0 / scale, "{scale}: {middle}");
                for size in [DOT, NUMBERED, 24.0] {
                    let half = t.round(size) / 2.0;
                    assert!(on_a_pixel(t.middle(middle) - half), "{scale}: a dot {size} wide at {middle}");
                }
            }
        }
    }

    #[test]
    fn a_thread_turns_without_a_gap() {
        let t = thread(1.0);
        let down = Piece { a: (100.5, 60.0), b: (100.5, 149.0), kind: Some(1) };
        let over = Piece { a: (100.5, 149.0), b: (60.5, 149.0), kind: Some(1) };
        let (down, over) = (t.strokes(&down, None, 0.0)[0], t.strokes(&over, None, 0.0)[0]);
        assert_eq!(down.size.width, px(1.0));
        assert_eq!(over.size.height, px(1.0));
        assert!(down.bottom() >= over.bottom(), "{down:?} {over:?}");
        assert_eq!(over.left(), down.left(), "the corner is filled and no more");
    }

    #[test]
    fn a_dashed_thread_is_as_long_as_a_whole_one() {
        let parts: Vec<(f32, f32)> = dashes(10.0, 31.0, 5.0, 3.0).collect();
        assert_eq!(parts, [(10.0, 15.0), (18.0, 23.0), (26.0, 31.0)]);
        assert_eq!(dashes(10.0, 10.0, 5.0, 3.0).count(), 0);
    }

    #[test]
    fn a_slip_past_the_edge_moves_in() {
        let room = Bounds::new(point(px(0.0), px(0.0)), size(px(300.0), px(200.0)));
        let slip = |x: f32, y: f32, w: f32| Bounds::new(point(px(x), px(y)), size(px(w), px(80.0)));
        assert_eq!(moved_into(slip(-20.0, 150.0, 90.0), room), slip(0.0, 120.0, 90.0));
        assert_eq!(moved_into(slip(20.0, 15.0, 90.0), room), slip(20.0, 15.0, 90.0));
        assert_eq!(moved_into(slip(50.0, 15.0, 400.0), room), slip(0.0, 15.0, 400.0));
    }
}
