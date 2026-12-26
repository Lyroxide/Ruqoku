use gpui_kit::{App, BorderStyle, Bounds, ContentMask, Hsla, PaintQuad, Pixels, Window, fill, point, px, quad};

use super::leaders::Piece;
use super::writing::Paper;
use crate::glyphs::{self, Draw};
use crate::view::geom::snap_ties_down;

pub const DOT: f32 = 7.0;
pub const NUMBERED: f32 = 17.0;
const LIT: f32 = 1.5;

#[derive(Default)]
pub struct Margin {
    quads: Vec<PaintQuad>,
    writing: Vec<(Option<Bounds<Pixels>>, Vec<Draw>)>,
}

impl Margin {
    pub fn push(&mut self, q: PaintQuad) {
        self.quads.push(q);
    }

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dash {
    Whole,
    Broken { on: f32, off: f32 },
}

pub struct Thread {
    pub paper: Paper,
    pub scale: f32,
    pub hair: f32,
}

impl Thread {
    fn edges(&self, middle: f32) -> (f32, f32) {
        let from = snap_ties_down(middle - self.hair / 2.0, self.scale);
        (from, from + self.hair)
    }

    pub fn middle(&self, middle: f32) -> f32 {
        self.edges(middle).0 + self.hair / 2.0
    }

    pub fn size_sharing_the_middle(&self, size: f32) -> f32 {
        let (size, hair) = ((size * self.scale).round(), (self.hair * self.scale).round());
        (if (size - hair) % 2.0 == 0.0 { size } else { size + 1.0 }) / self.scale
    }

    fn strokes<K>(&self, piece: &Piece<K>, dash: Dash, more: f32) -> Vec<Bounds<Pixels>> {
        let ((a0, v0), (a1, v1)) = (piece.a, piece.b);
        let half = self.hair / 2.0;
        let along_the_line = a0 == a1;
        let (at, from, to) = if along_the_line { (a0, v0.min(v1), v0.max(v1)) } else { (v0, a0.min(a1), a0.max(a1)) };
        let (e0, e1) = self.edges(at);
        let thick = (e0 - more, e1 + more);
        let (from, to) = (from - half, to + half);
        let rect = |run: (f32, f32)| {
            if along_the_line { self.paper.rect(thick, run) } else { self.paper.rect(run, thick) }
        };
        match dash {
            Dash::Whole => vec![rect((from, to))],
            Dash::Broken { on, off } => dashes(from, to, on, off).map(rect).collect(),
        }
    }

    pub fn draw<K>(&self, out: &mut Margin, piece: &Piece<K>, ink: Hsla, dash: Dash) {
        for b in self.strokes(piece, dash, 0.0) {
            out.push(fill(b, ink));
        }
    }

    pub fn draw_lit<K>(&self, out: &mut Margin, piece: &Piece<K>, ink: Hsla, dash: Dash) {
        let pixel = 1.0 / self.scale;
        let share = ((LIT - self.hair) / 2.0 * self.scale).clamp(0.0, 1.0);
        for b in self.strokes(piece, dash, pixel) {
            out.push(fill(b, ink.opacity(share)));
        }
        self.draw(out, piece, ink, dash);
    }

    fn circle(&self, size: f32, (across, along): (f32, f32)) -> Bounds<Pixels> {
        let half = self.size_sharing_the_middle(size) / 2.0;
        let (across, along) = (self.middle(across), self.middle(along));
        self.paper.rect((across - half, across + half), (along - half, along + half))
    }

    pub fn dot(&self, out: &mut Margin, at: (f32, f32), ink: Hsla, hollow: Option<Hsla>) {
        let b = self.circle(DOT, at);
        out.push(ring(b, hollow.unwrap_or(ink), px(1.0), ink, BorderStyle::Solid));
    }

    pub fn numbered(&self, out: &mut Margin, at: (f32, f32), ink: Hsla, page: Hsla) -> Bounds<Pixels> {
        let b = self.circle(NUMBERED, at);
        out.push(ring(b, page, px(1.0), ink, BorderStyle::Solid));
        b
    }
}

pub const NUMBER_BACK: f32 = 6.0;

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
                    let half = t.size_sharing_the_middle(size) / 2.0;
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
        let (down, over) = (t.strokes(&down, Dash::Whole, 0.0)[0], t.strokes(&over, Dash::Whole, 0.0)[0]);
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
