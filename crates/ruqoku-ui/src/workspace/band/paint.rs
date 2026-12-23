//! What of the strip is drawn by hand: the lines of the text as bars, the
//! frames round what the panes show, the notes over them and the caret.
//! Everything is placed from the end the book is bound at, and turned round
//! here for the screen.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{
    BorderStyle, Bounds, Hsla, PathBuilder, Pixels, Point, Window, fill, point, px, quad, size, transparent_black,
};

use super::Rows;
use super::book::{Book, Notes};
use super::marks::{Arc, Drawn};
use super::strip::Mark;
use super::trace::Uses;
use crate::theme::{Chrome, over};

/// What stays of the ink of the scenes the caret isn't in.
const RESTING: f32 = 0.42;
/// What stays of the lines a name isn't in while it is shown.
const UNLIT: f32 = 0.2;

/// Draws in pixels from a corner of the window.
pub(super) struct Brush<'a> {
    pub corner: Point<Pixels>,
    pub window: &'a mut Window,
}

impl Brush<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.corner + point(px(x), px(y))
    }

    fn area(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(self.at(x, y), size(px(w), px(h)))
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, ink: Hsla) {
        let area = self.area(x, y, w, h);
        self.window.paint_quad(fill(area, ink));
    }

    /// A box with an edge inside its bounds.
    pub fn framed(&mut self, area: [f32; 4], radius: f32, ground: Hsla, edge: f32, ink: Hsla) {
        let [x, y, w, h] = area;
        let area = self.area(x, y, w, h);
        self.window.paint_quad(quad(area, px(radius), ground, px(edge), ink, BorderStyle::Solid));
    }

    pub fn disc(&mut self, x: f32, y: f32, radius: f32, ink: Hsla) {
        self.framed([x - radius, y - radius, radius * 2.0, radius * 2.0], radius, ink, 0.0, ink);
    }

    /// A circle drawn with a line `edge` thick along `radius`.
    pub fn ring(&mut self, x: f32, y: f32, radius: f32, ground: Hsla, edge: f32, ink: Hsla) {
        let r = radius + edge / 2.0;
        self.framed([x - r, y - r, r * 2.0, r * 2.0], r, ground, edge, ink);
    }

    /// From one end to the other, a note's arc over `foot`.
    pub fn arc(&mut self, arc: Arc, foot: f32, width: f32, ink: Hsla) {
        let top = foot - arc.pull();
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(self.at(arc.a, foot));
        path.cubic_bezier_to(self.at(arc.b, foot), self.at(arc.a, top), self.at(arc.b, top));
        self.finish(path, ink);
    }

    pub fn triangle(&mut self, corners: [(f32, f32); 3], ink: Hsla) {
        let mut path = PathBuilder::fill();
        path.move_to(self.at(corners[0].0, corners[0].1));
        for (x, y) in &corners[1..] {
            path.line_to(self.at(*x, *y));
        }
        path.close();
        self.finish(path, ink);
    }

    fn finish(&mut self, path: PathBuilder, ink: Hsla) {
        if let Ok(path) = path.build() {
            self.window.paint_path(path, ink);
        }
    }

    /// Dashes along `y`, from `from` towards `to`.
    pub fn dashes(&mut self, from: f32, to: f32, y: f32, ink: Hsla) {
        let (mut at, way) = (0.0, (to - from).signum());
        while at < (to - from).abs() {
            let length = 4f32.min((to - from).abs() - at);
            let x = from + way * at;
            self.rect(if way < 0.0 { x - length } else { x }, y, length, 2.0, ink);
            at += 7.0;
        }
    }

    /// A box of dots, for a pane that isn't the one written in.
    fn dotted(&mut self, area: [f32; 4], ink: Hsla) {
        let [x, y, w, h] = area;
        for i in 0..=((w - 6.0) / 3.0).max(0.0) as usize {
            let along = x + 3.0 + i as f32 * 3.0 - 0.75;
            self.rect(along, y, 1.5, 1.5, ink);
            self.rect(along, y + h - 1.5, 1.5, 1.5, ink);
        }
        for i in 0..=((h - 6.0) / 3.0).max(0.0) as usize {
            let down = y + 3.0 + i as f32 * 3.0 - 0.75;
            self.rect(x, down, 1.5, 1.5, ink);
            self.rect(x + w - 1.5, down, 1.5, 1.5, ink);
        }
    }

    /// A bar of `width`, its narration at the top and its dialogue, hollow,
    /// at the foot. One too thin to be hollow has its dialogue in a lighter
    /// tint over a line.
    pub fn bar(&mut self, at: (f32, f32), width: f32, narration: f32, dialogue: f32, c: &Chrome, ink: f32) {
        let (x, y) = at;
        if narration > 0.0 {
            self.rect(x, y, width, narration, c.obi_ink.opacity(ink));
        }
        if dialogue <= 0.0 {
            return;
        }
        let y = y + narration;
        if width > 2.0 {
            let hollow = c.obi_hollow.opacity(ink);
            self.framed([x, y, width, dialogue.max(2.0)], 0.0, hollow, 1.0, c.obi_ink.opacity(ink));
        } else {
            let tint = if c.dark && !c.eink { over(c.obi_ink.opacity(0.5), c.obi) } else { c.obi_hollow };
            self.rect(x, y, width, dialogue, tint.opacity(ink));
            self.rect(x, y + dialogue - 1.5, width, 1.5, c.obi_ink.opacity(ink));
        }
    }
}

/// Everything the strip shows in one frame.
pub(super) struct Drawing {
    pub c: Chrome,
    pub rows: Rows,
    pub slim: bool,
    /// Whether the book is bound on the right.
    pub right: bool,
    pub book: Rc<Book>,
    pub notes: Rc<Notes>,
    pub drawn: Rc<[Drawn]>,
    /// The scene the caret is in, and where in the strip it is.
    pub here: Option<usize>,
    pub caret: Option<f32>,
    /// Each part of the strip that a pane shows, and whether it is the active one.
    pub frames: Vec<(bool, Range<f32>)>,
    pub uses: Option<Rc<Uses>>,
    pub hovered: Option<Mark>,
    /// A thread is followed, which leaves the revision notes out.
    pub following: bool,
    /// How much the pointer over the band brings up what rests, from 0 to 1.
    pub lit: f32,
    /// What stays of the ink while the writer types.
    pub fade: f32,
}

impl Drawing {
    /// Where something `width` wide that begins `x` from the binding stands on
    /// the screen, from the strip's left.
    pub fn left(&self, x: f32, width: f32) -> f32 {
        if self.right { self.book.plan.width - x - width } else { x }
    }

    /// The part of the strip the chapter laid open takes, from its left.
    pub fn leaf(&self) -> Option<[f32; 2]> {
        let c = &self.book.plan.chapters[self.book.plan.laid_open()?];
        let width = c.width.round() + 4.0;
        Some([self.left(c.x.round() - 5.0, width), width])
    }

    /// What lies behind a mark at `x`.
    pub fn ground(&self, x: f32) -> Hsla {
        let open = self.leaf().is_some_and(|[left, width]| (left..left + width).contains(&x));
        if open { self.c.obi_open } else { self.c.obi }
    }

    /// How much of its ink a note's drawing has.
    pub fn mark_ink(&self, d: &Drawn) -> f32 {
        if d.on || self.hovered == Some(Mark::Thread(d.thread)) {
            return 1.0;
        }
        let rest = if d.main { 0.5 + 0.5 * self.lit } else { 0.5 };
        rest * self.calm()
    }

    /// The notes step further back than what is written while the writer types.
    pub fn calm(&self) -> f32 {
        1.0 - (1.0 - self.fade) * 2.8
    }

    /// The chapter laid open, the frames, and the lines of the text.
    pub fn paint_lines(&self, corner: Point<Pixels>, window: &mut Window) {
        let (c, rows, plan) = (&self.c, self.rows, &self.book.plan);
        let mut b = Brush { corner, window };
        if let Some([x, w]) = self.leaf() {
            b.framed([x, 4.0, w, rows.height - 8.0], 3.0, c.obi_open, 0.0, c.obi_open);
        }
        let (top, height) = rows.frame;
        for (active, shown) in self.frames.iter().rev() {
            let width = (shown.end - shown.start).max(4.0).round() + 5.0;
            let area = [self.left(shown.start.round() - 3.0, width), top, width, height];
            let ink = if c.dark && !c.eink { c.obi_ink.opacity(0.8) } else { c.obi_ink };
            if *active {
                b.framed(area, 4.0, c.obi_frame, 1.5, ink);
            } else {
                b.dotted(area, ink);
            }
        }
        let faint = if self.uses.is_some() { UNLIT } else { 1.0 };
        for (i, s) in plan.scenes.iter().enumerate() {
            let open = plan.chapters[s.chapter].open;
            self.paint_scene(i, if open { rows.tallest } else { (rows.tallest * 0.62).round() }, &mut b);
            if s.width - s.written <= 3.0 {
                continue;
            }
            let (from, to) = ((s.x + s.written).round(), (s.x + s.width).round());
            if s.scene.target > 0 {
                let ink = c.obi_ink.opacity(0.62 * faint);
                b.dashes(self.left(from, 0.0), self.left(to, 0.0), rows.top, ink);
            } else {
                let tall = if self.slim { 10.0 } else { 16.0 };
                b.rect(self.left(from, 2.0), rows.top, 2.0, tall, c.obi_ink.opacity(faint));
            }
        }
        if self.slim {
            for (i, chapter) in plan.chapters.iter().enumerate() {
                if i > 0 && self.book.chapters.get(i).is_some_and(|c| c.id.is_some()) {
                    let between = plan.chapters[i - 1].x + plan.chapters[i - 1].width;
                    let x = self.left(((between + chapter.x) / 2.0).round(), 1.0);
                    b.rect(x, 10.0, 1.0, rows.height - 20.0, c.obi_ink.opacity(0.45 * faint));
                }
            }
        }
    }

    fn paint_scene(&self, scene: usize, tallest: f32, b: &mut Brush<'_>) {
        let (c, top) = (&self.c, self.rows.top);
        let mine = self.here == Some(scene);
        for bar in self.book.bars.get(scene).into_iter().flatten() {
            let x = self.left(bar.x, bar.width);
            let ink = match &self.uses {
                Some(uses) if uses.on_bar(scene, &bar.lines) => {
                    let (rise, dot) = if self.slim { (6.0, 2.0) } else { (9.0, 2.5f32.min(bar.width * 0.45)) };
                    b.disc(x + bar.width / 2.0, top - rise, dot, c.obi_ink);
                    1.0
                }
                Some(_) => UNLIT,
                None if mine => 1.0,
                None => RESTING + (1.0 - RESTING) * self.lit,
            };
            let height = (tallest * bar.full).max(4.0);
            let dialogue = (height * bar.spoken).round();
            b.bar((x, top), bar.width, height.round() - dialogue, dialogue, c, ink);
        }
    }

    /// The notes over the lines. While a name is shown they are out of its way.
    pub fn paint_marks(&self, corner: Point<Pixels>, window: &mut Window) {
        if self.uses.is_some() {
            return;
        }
        let (c, foot) = (&self.c, self.rows.foot());
        let mut b = Brush { corner, window };
        for d in self.drawn.iter().rev() {
            let hovered = self.hovered == Some(Mark::Thread(d.thread));
            let ink = c.obi_ink.opacity(self.mark_ink(d));
            let width = if d.on || hovered { 2.5 } else { 1.5 };
            if d.open {
                let x = d.planted;
                let (from, middle, radius) = if self.slim { (8.0, 5.0, 3.0) } else { (foot - 10.0, foot - 14.0, 4.0) };
                b.rect(x - width / 2.0, from, width, foot + 2.0 - from, ink);
                b.ring(x, middle, radius, self.ground(x), 1.5, ink);
                continue;
            }
            if d.main || hovered {
                for &arc in &d.arcs {
                    b.arc(arc, foot, width, ink);
                }
            }
            b.disc(d.planted, foot, 3.0, ink);
            for arc in &d.arcs {
                b.disc(arc.b, foot, 3.0, ink);
            }
        }
        for (i, tick) in self.notes.ticks.iter().enumerate().filter(|_| !self.following) {
            let x = self.left(self.book.x(&tick.words), 0.0);
            let rest = if self.here == Some(tick.words.scene) { 0.5 + 0.5 * self.lit } else { 0.5 };
            let shown = if self.hovered == Some(Mark::Tick(i)) { 1.0 } else { rest * self.calm() };
            let ink = c.obi_ink.opacity(shown * if tick.done { 0.5 } else { 1.0 });
            let (half, y, down) = if self.slim { (3.0, foot - 4.0, 5.0) } else { (4.0, foot - 5.0, 7.0) };
            b.triangle([(x - half, y), (x + half, y), (x, y + down)], ink);
        }
    }

    /// A line in the same colour as the caret in the text, with a pale edge so
    /// that it shows on the bars too.
    pub fn paint_caret(&self, corner: Point<Pixels>, window: &mut Window) {
        let Some(x) = self.caret else { return };
        let (c, (top, height)) = (&self.c, self.rows.frame);
        let mut b = Brush { corner, window };
        let x = self.left(x.round() - 1.0, 3.0);
        let clear = transparent_black();
        b.framed([x - 1.0, top - 1.0, 5.0, height + 2.0], 0.0, c.bg, 0.0, clear);
        b.framed([x - 4.0, top - 5.0, 11.0, 11.0], 5.5, c.bg, 0.0, clear);
        b.framed([x - 3.0, top - 4.0, 9.0, 9.0], 4.5, c.accent, 0.0, clear);
        b.rect(x, top, 3.0, height, c.accent);
    }
}
