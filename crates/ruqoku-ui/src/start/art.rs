//! The patterns printed on the jacket of the start screen, one for each theme.
//! Each is drawn from a few numbers and a fixed seed, so it looks the same
//! every time. Most are old ones: needles strewn about for 松葉 (松葉散らし),
//! waves for 浅葱 (青海波), petals on the wind for 桜鼠 (桜吹雪), splashed
//! threads for 紺 (絣), plaited straw for 藁 (網代), hemp leaf for 生成り
//! (麻の葉), and linked circles for a theme somebody made (七宝).

use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;

use gpui_kit::{
    AnyElement, Bounds, FillOptions, FillRule, Hsla, InteractiveElement, IntoElement, LineCap, LineJoin, ParentElement,
    Path, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Styled, Transformation, canvas, div, fill, point, px,
    radians, size, svg,
};

use ruqoku_core::theme::BuiltIn;

use super::room::Room;
use crate::app;
use crate::theme::Jacket;

type P = (f64, f64);

/// The angle between two petals of five.
const FIFTH: f64 = TAU / 5.0;

/// A colour of the jacket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Ground,
    Lighter,
    Darker,
    Pale,
}

impl Tone {
    fn of(self, j: &Jacket) -> Hsla {
        match self {
            Tone::Ground => j.ground,
            Tone::Lighter => j.lighter,
            Tone::Darker => j.darker,
            Tone::Pale => j.pale,
        }
    }
}

/// What the pattern is printed on, in the units it is drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sheet {
    w: f64,
    h: f64,
    /// How much of it shows above the obi. The rest is seen while that moves.
    open: f64,
    /// How large a unit is on the screen, and where the first one is.
    k: f32,
    at: Point<Pixels>,
}

impl Sheet {
    /// A little more than `room` shows, in steps, so that a window being
    /// resized isn't strewn anew with every pixel.
    fn covering(room: &Room, at: Point<Pixels>) -> Sheet {
        let step = |v: f32, by: f64| (f64::from(v) / by).ceil() * by;
        Sheet { w: step(room.w, 160.0), h: step(room.h, 160.0), open: step(room.h - room.obi, 40.0), k: room.k, at }
    }

    fn exact(room: &Room, at: Point<Pixels>) -> Sheet {
        Sheet { w: room.w.into(), h: room.h.into(), open: f64::from(room.h - room.obi), k: room.k, at }
    }
}

/// Numbers that look thrown and are the same for the same seed.
struct Dice(u32);

impl Dice {
    fn of(id: &str) -> Dice {
        Dice(id.encode_utf16().fold(7, |sum, c| sum + u32::from(c)))
    }

    /// The next number, from 0 to below 1.
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let s = self.0;
        let mut t = (s ^ (s >> 15)).wrapping_mul(1 | s);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }
}

/// `p`, drawn about the origin and `s` times too small, turned by `a` and
/// set down at `at`.
fn turned(at: P, a: f64, s: f64, p: P) -> P {
    let (sin, cos) = a.sin_cos();
    let (x, y) = (p.0 * s, p.1 * s);
    (at.0 + x * cos - y * sin, at.1 + x * sin + y * cos)
}

/// Points no nearer to each other than the smaller of their gaps.
fn strew(sheet: &Sheet, dice: &mut Dice, tries: usize, gap: impl Fn(&mut Dice, P) -> f64) -> Vec<P> {
    let mut kept: Vec<(P, f64)> = Vec::new();
    for _ in 0..tries {
        let x = dice.roll() * (sheet.w + 80.0) - 40.0;
        let y = dice.roll() * (sheet.h + 80.0) - 40.0;
        let g = gap(dice, (x, y));
        if kept.iter().all(|((a, b), other)| (a - x).hypot(b - y) > g.min(*other)) {
            kept.push(((x, y), g));
        }
    }
    kept.into_iter().map(|(p, _)| p).collect()
}

/// An outline being drawn in the sheet's units.
struct Shape {
    path: PathBuilder,
    empty: bool,
}

impl Shape {
    /// Filled, wherever its parts overlap too.
    fn filled() -> Shape {
        let style = PathStyle::Fill(FillOptions { fill_rule: FillRule::NonZero });
        Shape { path: PathBuilder::fill().with_style(style), empty: true }
    }

    fn line(width: f32) -> Shape {
        let style = StrokeOptions {
            line_width: width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        Shape { path: PathBuilder::default().with_style(PathStyle::Stroke(style)), empty: true }
    }

    fn at((x, y): P) -> Point<Pixels> {
        point(px(x as f32), px(y as f32))
    }

    fn go(&mut self, p: P) {
        self.empty = false;
        self.path.move_to(Self::at(p));
    }

    fn line_to(&mut self, p: P) {
        self.path.line_to(Self::at(p));
    }

    fn bend(&mut self, by: P, to: P) {
        self.path.curve_to(Self::at(to), Self::at(by));
    }

    fn curve(&mut self, a: P, b: P, to: P) {
        self.path.cubic_bezier_to(Self::at(to), Self::at(a), Self::at(b));
    }

    /// Less than half round, or half, clockwise or not.
    fn arc(&mut self, r: f64, clockwise: bool, to: P) {
        self.path.arc_to(Self::at((r, r)), px(0.0), false, clockwise, Self::at(to));
    }

    fn close(&mut self) {
        self.path.close();
    }

    fn polygon(&mut self, points: &[P]) {
        for (i, p) in points.iter().enumerate() {
            if i == 0 { self.go(*p) } else { self.line_to(*p) }
        }
        self.close();
    }

    fn rect(&mut self, (x, y): P, w: f64, h: f64) {
        self.polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
    }

    fn circle(&mut self, (x, y): P, r: f64) {
        self.go((x - r, y));
        self.arc(r, true, (x + r, y));
        self.arc(r, true, (x - r, y));
        self.close();
    }

    /// The upper half of a circle.
    fn dome(&mut self, (x, y): P, r: f64) {
        self.go((x - r, y));
        self.arc(r, true, (x + r, y));
    }
}

/// One pass of the printer.
struct Pass {
    tone: Tone,
    opacity: f32,
    path: Path,
}

struct Print {
    sheet: Sheet,
    /// The whole pattern turned an eighth about the sheet's middle.
    diagonal: bool,
    passes: Vec<Pass>,
}

impl Print {
    fn new(sheet: Sheet) -> Print {
        Print { sheet, diagonal: false, passes: Vec::new() }
    }

    fn add(&mut self, tone: Tone, shape: Shape) {
        self.add_thin(tone, 1.0, shape);
    }

    fn add_thin(&mut self, tone: Tone, opacity: f32, shape: Shape) {
        if shape.empty {
            return;
        }
        let Shape { mut path, .. } = shape;
        let Sheet { w, h, k, at, .. } = self.sheet;
        if let PathStyle::Stroke(style) = &mut path.style {
            style.line_width *= k;
        }
        if self.diagonal {
            path.translate(Shape::at((-w / 2.0, -h / 2.0)));
            path.rotate(45.0);
            path.translate(Shape::at((w / 2.0, h / 2.0)));
        }
        path.scale(k);
        path.translate(at);
        if let Ok(path) = path.build() {
            self.passes.push(Pass { tone, opacity, path });
        }
    }
}

/// Needles strewn about, two to a sheath.
fn matsuba(p: &mut Print, dice: &mut Dice) {
    let mut kinds = [Tone::Lighter, Tone::Darker, Tone::Pale].map(|t| (t, Shape::line(2.4), Shape::line(5.0)));
    for at in strew(&p.sheet, dice, 5200, |d, _| 46.0 + d.roll() * 18.0) {
        let t = dice.roll();
        let (_, needles, knot) = &mut kinds[if t < 0.44 { 0 } else if t < 0.8 { 1 } else { 2 }];
        let a = dice.roll() * 7.0;
        let long = 74.0 + dice.roll() * 62.0;
        let open = 0.1 + dice.roll() * 0.11;
        let q = |v: P| turned(at, a, 1.0, v);
        for side in [-1.0, 1.0] {
            needles.go(q((0.0, 0.0)));
            needles.bend(q((side * long * open * 0.75, -long * 0.5)), q((side * long * open * 1.15, -long)));
        }
        knot.go(q((0.0, 9.0)));
        knot.line_to(q((0.0, -3.0)));
    }
    let [lighter, darker, pale] = kinds;
    for (tone, needles, knot) in [darker, lighter, pale] {
        p.add(tone, needles);
        p.add(tone, knot);
    }
}

/// Waves, each row over the one behind it, clearer towards the foot. Only the
/// upper half of a circle is ever seen, so only that is drawn.
fn seigaiha(p: &mut Print, dice: &mut Dice) {
    const R: f64 = 62.0;
    let Sheet { w, h, open, .. } = p.sheet;
    let mut y = 34.0;
    for row in 0.. {
        if y >= h + R {
            break;
        }
        let deep = (y / open).min(1.0);
        let [mut ground, mut darker, mut pale] = [Shape::filled(), Shape::filled(), Shape::filled()];
        let (mut rim, mut rings) = (Shape::line(3.0), Shape::line(2.2));
        let mut x = if row % 2 == 1 { 0.0 } else { R };
        while x < w + R * 2.0 {
            let t = dice.roll();
            let disc = if t >= 0.1 + deep * 0.16 {
                &mut ground
            } else if t < 0.07 {
                &mut pale
            } else {
                &mut darker
            };
            disc.dome((x, y), R);
            disc.close();
            rim.dome((x, y), R * 0.97);
            for k in [0.74, 0.5, 0.25] {
                rings.dome((x, y), R * k);
            }
            x += R * 2.0;
        }
        p.add(Tone::Ground, ground);
        p.add(Tone::Darker, darker);
        p.add(Tone::Pale, pale);
        let clear = (0.35 + deep * 0.65) as f32;
        p.add_thin(Tone::Lighter, clear, rim);
        p.add_thin(Tone::Lighter, clear, rings);
        y += R / 2.0;
    }
}

/// Petals on a wind that crosses the jacket, and here and there a whole
/// blossom.
fn sakura(p: &mut Print, dice: &mut Dice) {
    fn petal(shape: &mut Shape, at: P, a: f64, s: f64) {
        let q = |v: P| turned(at, a, s, v);
        shape.go(q((0.0, 0.0)));
        shape.curve(q((-0.62, -0.3)), q((-0.55, -1.02)), q((-0.16, -1.08)));
        shape.line_to(q((0.0, -0.9)));
        shape.line_to(q((0.16, -1.08)));
        shape.curve(q((0.55, -1.02)), q((0.62, -0.3)), q((0.0, 0.0)));
        shape.close();
    }
    let open = p.sheet.open;
    let strewn = strew(&p.sheet, dice, 2600, |d, (x, y)| {
        let wind = (y - (open * 0.16 + (x * 0.34) % (open * 1.1))).abs();
        30.0 + d.roll() * 26.0 + wind * 0.11
    });
    let [mut lighter, mut darker, mut pale] = [Shape::filled(), Shape::filled(), Shape::filled()];
    let mut stems = Shape::line(1.6);
    for at in strewn {
        let t = dice.roll();
        let shape = if t < 0.42 {
            &mut lighter
        } else if t < 0.66 {
            &mut darker
        } else {
            &mut pale
        };
        if dice.roll() > 0.88 {
            let s = 24.0 + dice.roll() * 16.0;
            let a = dice.roll() * 7.0;
            for i in 0..5 {
                let a = a + f64::from(i) * FIFTH;
                petal(shape, at, a, s);
                stems.go(at);
                stems.line_to(turned(at, a + FIFTH / 2.0, s, (0.0, -0.42)));
            }
        } else {
            let a = dice.roll() * 7.0;
            petal(shape, at, a, 11.0 + dice.roll() * 15.0);
        }
    }
    p.add(Tone::Darker, darker);
    p.add(Tone::Lighter, lighter);
    p.add(Tone::Pale, pale);
    p.add(Tone::Darker, stems);
}

/// Crosses and wells in splashed threads, whose ends never quite line up.
fn kasuri(p: &mut Print, dice: &mut Dice) {
    fn block(shape: &mut Shape, dice: &mut Dice, (x, y): P, w: f64, h: f64) {
        let mut down = 0.0;
        while down < h {
            let a = x + (dice.roll() - 0.5) * 9.0;
            let b = x + w + (dice.roll() - 0.5) * 9.0;
            shape.rect((a, y + down), b - a, 2.2);
            down += 3.4;
        }
    }
    let Sheet { w, h, .. } = p.sheet;
    let [mut lighter, mut pale] = [Shape::filled(), Shape::filled()];
    let (mut row, mut y) = (0, 30.0);
    while y < h + 60.0 {
        let (mut i, mut x) = (0, if row % 2 == 1 { 6.0 } else { -68.0 });
        while x < w + 80.0 {
            if (i + row) % 3 == 1 {
                for d in [-13.0, 13.0] {
                    block(&mut lighter, dice, (x + d - 4.0, y - 25.0), 8.0, 50.0);
                    block(&mut lighter, dice, (x - 25.0, y + d - 4.0), 50.0, 8.0);
                }
            } else {
                block(&mut pale, dice, (x - 5.0, y - 24.0), 10.0, 48.0);
                block(&mut pale, dice, (x - 28.0, y - 5.0), 56.0, 10.0);
            }
            block(&mut lighter, dice, (x + 68.0, y - 5.0), 12.0, 10.0);
            i += 1;
            x += 148.0;
        }
        row += 1;
        y += 74.0;
    }
    p.add(Tone::Lighter, lighter);
    p.add(Tone::Pale, pale);
}

/// Straw plaited on the diagonal.
fn ajiro(p: &mut Print, dice: &mut Dice) {
    const W: f64 = 30.0;
    const L: f64 = 120.0;
    /// Between two straws.
    const G: f64 = 1.5;
    p.diagonal = true;
    let Sheet { w, h, .. } = p.sheet;
    let far = w + h;
    // Once turned, what is further from the middle than the corners are
    // is never seen.
    let reach = w.hypot(h) / 2.0 + 2.0 * L;
    let [mut across, mut down] = [Shape::filled(), Shape::filled()];
    let mut hairs = Shape::line(1.3);
    for m in -8..(far / L).ceil() as i32 {
        for k in -10..(far / W).ceil() as i32 {
            let x = f64::from(k) * W + f64::from(m) * 2.0 * L - far * 0.4;
            let y = f64::from(k) * W - far * 0.35;
            if x > far || y > far || x < -far {
                continue;
            }
            let seen = (x + L - w / 2.0).hypot(y - h / 2.0) < reach;
            if seen {
                across.rect((x + G, y + G), L - 2.0 * G, W - 2.0 * G);
                down.rect((x + L + G, y - L + W + G), W - 2.0 * G, L - 2.0 * G);
            }
            for q in [0.27, 0.52, 0.75] {
                let (a, b) = (dice.roll() * 22.0, dice.roll() * 22.0);
                if seen {
                    let long = L - 8.0 - a - b;
                    hairs.go((x + 4.0 + a, y + W * q));
                    hairs.line_to((x + 4.0 + a + long, y + W * q));
                    hairs.go((x + L + W * q, y - L + W + 4.0 + a));
                    hairs.line_to((x + L + W * q, y - L + W + 4.0 + a + long));
                }
            }
        }
    }
    p.add(Tone::Lighter, across);
    p.add(Tone::Darker, down);
    p.add_thin(Tone::Darker, 0.55, hairs);
}

/// Hemp leaf, some of its faces folded into the light and some out of it.
fn asanoha(p: &mut Print, dice: &mut Dice) {
    const S: f64 = 108.0;
    let tall = S * 3f64.sqrt() / 2.0;
    let Sheet { w, h, .. } = p.sheet;
    let [mut lighter, mut darker] = [Shape::filled(), Shape::filled()];
    let mut lines = Shape::line(1.7);
    for j in -1_i32.. {
        let y = f64::from(j) * tall;
        if y >= h + tall {
            break;
        }
        for i in -1_i32.. {
            if f64::from(i) * S >= w + S {
                break;
            }
            let x = f64::from(i) * S + if j % 2 != 0 { S / 2.0 } else { 0.0 };
            for [a, b, c] in [
                [(x, y), (x + S, y), (x + S / 2.0, y + tall)],
                [(x + S / 2.0, y + tall), (x + S * 1.5, y + tall), (x + S, y)],
            ] {
                let g = ((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0);
                lines.polygon(&[a, b, c]);
                for corner in [a, b, c] {
                    lines.go(g);
                    lines.line_to(corner);
                }
                let fold = (g.0 / 260.0 + 1.0).sin() + (g.1 / 170.0 + g.0 / 520.0).cos();
                for (from, to) in [(a, b), (b, c), (c, a)] {
                    let t = fold * 0.3 + dice.roll();
                    if t > 1.02 {
                        lighter.polygon(&[from, to, g]);
                    } else if t < 0.1 {
                        darker.polygon(&[from, to, g]);
                    }
                }
            }
        }
    }
    p.add(Tone::Lighter, lighter);
    p.add(Tone::Darker, darker);
    p.add_thin(Tone::Pale, 0.62, lines);
}

/// Long sprays of yellow roses that rise from the left, bow over and hang.
fn yamabuki(p: &mut Print, dice: &mut Dice) {
    fn leaf(shape: &mut Shape, at: P, s: f64, a: f64) {
        let q = |v: P| turned(at, a, s, v);
        shape.go(q((0.0, 0.0)));
        shape.curve(q((-0.4, -0.25)), q((-0.32, -0.8)), q((0.0, -1.25)));
        shape.curve(q((0.32, -0.8)), q((0.4, -0.25)), q((0.0, 0.0)));
        shape.close();
    }
    let Sheet { w, open, .. } = p.sheet;
    let (mut stems, mut veins) = (Shape::line(3.0), Shape::line(1.6));
    let [mut leaves, mut back, mut front, mut eyes] =
        [Shape::filled(), Shape::filled(), Shape::filled(), Shape::filled()];
    let mut taken: Vec<(P, f64)> = Vec::new();
    let mut root = -160.0;
    while root < w {
        let y0 = open * (0.18 + dice.roll() * 0.5);
        let up = 90.0 + dice.roll() * 190.0;
        let reach = 330.0 + dice.roll() * 260.0;
        let fall = open * (0.4 + dice.roll() * 0.6);
        let at = |t: f64| (root + reach * t, y0 - up * (t * 2.5).sin() * (1.0 - t * 0.35) + fall * t * t * t);
        stems.go(at(0.0));
        for i in 1..=26 {
            stems.line_to(at(f64::from(i) / 26.0));
        }
        let (mut t, mut side) = (0.06, -1.0);
        while t < 1.0 {
            let (here, next) = (at(t), at(t + 0.01));
            let along = (next.1 - here.1).atan2(next.0 - here.0) + FRAC_PI_2;
            let long = 26.0 + dice.roll() * 22.0;
            leaf(&mut leaves, here, long, along + side * (0.6 + dice.roll() * 0.5));
            if dice.roll() < 0.66 {
                let s = 17.0 + dice.roll() * 15.0;
                let off = side * -s * 0.5;
                let f = (here.0 + along.cos() * off, here.1 + along.sin() * off);
                if taken.iter().all(|(o, r)| (o.0 - f.0).hypot(o.1 - f.1) >= (r + s) * 0.82) {
                    taken.push((f, s));
                    let lit = dice.roll() > 0.32;
                    let petals = if lit { &mut front } else { &mut back };
                    let a = dice.roll() * 7.0;
                    for i in 0..5 {
                        let q = |v: P| turned(f, a + f64::from(i) * FIFTH, s, v);
                        petals.go(q((0.0, 0.0)));
                        petals.curve(q((-0.74, -0.3)), q((-0.6, -1.04)), q((0.0, -1.04)));
                        petals.curve(q((0.6, -1.04)), q((0.74, -0.3)), q((0.0, 0.0)));
                        petals.close();
                        if lit {
                            veins.go(q((0.0, -0.3)));
                            veins.line_to(q((0.0, -0.62)));
                        }
                    }
                    eyes.circle(f, s * 0.17);
                }
            }
            t += 0.052 + dice.roll() * 0.026;
            side = -side;
        }
        root += 150.0 + dice.roll() * 70.0;
    }
    p.add(Tone::Darker, stems);
    p.add(Tone::Darker, leaves);
    p.add(Tone::Lighter, back);
    p.add(Tone::Pale, front);
    p.add(Tone::Lighter, veins);
    p.add(Tone::Darker, eyes);
}

/// Circles linked by the quarter, for a theme somebody made.
fn shippo(p: &mut Print, dice: &mut Dice) {
    const R: f64 = 52.0;
    let Sheet { w, h, .. } = p.sheet;
    let mut lenses = Shape::filled();
    let mut rings = Shape::line(2.2);
    for j in -1_i32.. {
        let y = f64::from(j) * R;
        if y >= h + R {
            break;
        }
        for i in -1_i32.. {
            let x = f64::from(i) * R;
            if x >= w + R {
                break;
            }
            if (i + j) % 2 != 0 {
                continue;
            }
            rings.circle((x, y), R);
            let mut lens = |to: P, clockwise| {
                lenses.go((x, y));
                lenses.arc(R, clockwise, to);
                lenses.arc(R, clockwise, (x, y));
                lenses.close();
            };
            if dice.roll() < 0.3 + 0.25 * (x / 200.0 + y / 130.0).sin() {
                lens((x + R, y + R), true);
            }
            if dice.roll() < 0.2 {
                lens((x + R, y - R), false);
            }
        }
    }
    p.add(Tone::Lighter, lenses);
    p.add(Tone::Lighter, rings);
}

/// How dark a tone each dot of eight by eight stands for.
const GRAIN: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30,
    54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23,
    61, 29, 53, 21,
];

/// A moon in a printer's dots, as rows of them side by side. They stand on
/// whole pixels, and what the obi covers isn't printed: on e-paper it never
/// moves.
fn moon(sheet: &Sheet) -> Vec<Bounds<Pixels>> {
    const DOT: f64 = 6.0;
    let Sheet { w, open, k, at, .. } = *sheet;
    let side = (DOT * f64::from(k)).round();
    // A dot in the sheet's units, once it is as large as whole pixels are.
    let dot = side / f64::from(k);
    let (mx, my, r) = (w * 0.77, open * 0.56, open * 0.4);
    let dark = |x: f64, y: f64| {
        let d = (x - mx).hypot(y - my);
        if d < r {
            return 0.02 + 0.2 * ((x - mx + y - my) / r).max(0.0);
        }
        0.2 + 0.62 * (1.0 - y / open).max(0.0) + 0.1 * (x / 190.0 + (y / 40.0).sin() * 1.4).sin()
            - 0.3 * (1.0 - (d - r) / 160.0).max(0.0)
    };
    let (columns, rows) = ((w / dot).ceil() as usize, (open / dot).ceil() as usize);
    let at_dot = |n: usize| px((n as f64 * side) as f32);
    let mut out = Vec::new();
    for j in 0..rows {
        let printed = |i: usize| {
            i < columns
                && dark(i as f64 * dot, j as f64 * dot) * 64.0 > f64::from(GRAIN[(j % 8) * 8 + i % 8]) + 0.5
        };
        let mut i = 0;
        while i < columns {
            let from = i;
            while printed(i) {
                i += 1;
            }
            if i > from {
                out.push(Bounds::new(at + point(at_dot(from), at_dot(j)), size(at_dot(i - from), at_dot(1))));
            }
            i += 1;
        }
    }
    out
}

#[derive(Default)]
struct Printed {
    passes: Vec<Pass>,
    dots: Vec<Bounds<Pixels>>,
}

fn print(id: &str, sheet: Sheet) -> Printed {
    let mut p = Print::new(sheet);
    let mut dice = Dice::of(id);
    match BuiltIn::from_id(id) {
        Some(BuiltIn::Matsuba) => matsuba(&mut p, &mut dice),
        Some(BuiltIn::Asagi) => seigaiha(&mut p, &mut dice),
        Some(BuiltIn::Sakura) => sakura(&mut p, &mut dice),
        Some(BuiltIn::Kon) => kasuri(&mut p, &mut dice),
        Some(BuiltIn::Wara) => ajiro(&mut p, &mut dice),
        Some(BuiltIn::Kinari) => asanoha(&mut p, &mut dice),
        Some(BuiltIn::Yamabuki) => yamabuki(&mut p, &mut dice),
        Some(BuiltIn::Eink) => return Printed { dots: moon(&sheet), ..Default::default() },
        // The brush is a picture, not a path.
        Some(BuiltIn::Usuzumi) => {}
        None => shippo(&mut p, &mut dice),
    }
    Printed { passes: p.passes, ..Default::default() }
}

/// The last pattern drawn, kept for as long as it fits: it takes far longer
/// to draw than to paint.
#[derive(Clone, Default)]
pub(super) struct Art(Rc<RefCell<Option<(String, Sheet, Printed)>>>);

impl Art {
    /// The pattern of the theme with this id, over all of the jacket.
    pub(super) fn element(&self, id: &str, room: Room, j: &Jacket) -> AnyElement {
        let sheet = div().debug_selector(|| "cover-art".into()).absolute().inset_0().overflow_hidden();
        if BuiltIn::from_id(id) == Some(BuiltIn::Usuzumi) {
            return sheet.children(circles(&room, j)).into_any_element();
        }
        let (kept, id, j) = (self.0.clone(), id.to_owned(), *j);
        let painted = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let sheet = match BuiltIn::from_id(&id) {
                    Some(BuiltIn::Eink) => Sheet::exact(&room, bounds.origin),
                    _ => Sheet::covering(&room, bounds.origin),
                };
                let mut kept = kept.borrow_mut();
                if !kept.as_ref().is_some_and(|(of, on, _)| *of == id && *on == sheet) {
                    let printed = print(&id, sheet);
                    *kept = Some((id, sheet, printed));
                }
                let Some((_, _, printed)) = kept.as_ref() else { return };
                for pass in &printed.passes {
                    window.paint_path(pass.path.clone(), pass.tone.of(&j).opacity(pass.opacity));
                }
                // On one layer, since no dot lies over another.
                window.paint_layer(|window| {
                    for dot in &printed.dots {
                        window.paint_quad(fill(*dot, j.darker));
                    }
                });
            },
        );
        sheet.child(painted.absolute().inset_0().size_full()).into_any_element()
    }
}

/// The app's own circle in thin ink, and a larger piece of it far behind.
fn circles(room: &Room, j: &Jacket) -> [impl IntoElement + use<>; 2] {
    /// One mask serves every size.
    const MASK: f32 = 500.0;
    let (w, open) = (room.w * room.k, (room.h - room.obi) * room.k);
    let side = (open * 1.5).max(w * 0.62);
    let brush = |x: f32, y: f32, side: f32, turn: f32, ink: Hsla| {
        let scale = side / MASK;
        svg()
            .path(app::ENSO)
            .absolute()
            .size(px(MASK))
            .left(px(x + (side - MASK) / 2.0))
            .top(px(y + (side - MASK) / 2.0))
            .with_transformation(Transformation::rotate(radians(turn.to_radians())).with_scaling(size(scale, scale)))
            .text_color(ink)
    };
    [
        brush(w * 0.235 - side / 2.0, open * 0.47 - side / 2.0, side, 0.0, j.pale),
        brush(w * 0.8 - side * 0.3, -side * 0.16, side * 0.8, 130.0, j.lighter),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dice_fall_the_same_way_every_time() {
        let mut dice = Dice::of("wara");
        assert_eq!(dice.0, 7 + 119 + 97 + 114 + 97);
        let first = [dice.roll(), dice.roll(), dice.roll()];
        assert!(first.iter().all(|v| (0.0..1.0).contains(v)));
        let mut again = Dice::of("wara");
        assert_eq!([again.roll(), again.roll(), again.roll()], first);
        // The first throws of a well known generator, seeded with 1.
        let mut known = Dice(1);
        let thrown = [known.roll(), known.roll()].map(|v| (v * 1e6).round() / 1e6);
        assert_eq!(thrown, [0.627074, 0.002736]);
    }

    #[test]
    fn every_theme_has_a_pattern_of_its_own() {
        let sheet = Sheet { w: 960.0, h: 640.0, open: 360.0, k: 1.0, at: Point::default() };
        let own = "own1";
        for id in BuiltIn::ALL.map(BuiltIn::id).into_iter().chain([own]) {
            let printed = print(id, sheet);
            let anything = !printed.passes.is_empty() || !printed.dots.is_empty();
            assert_eq!(anything, id != "usuzumi", "{id}");
            assert_eq!(printed.passes.len(), print(id, sheet).passes.len(), "{id}");
        }
        let gap = |_: &mut Dice, _: P| 50.0;
        let strewn = strew(&sheet, &mut Dice(1), 400, gap);
        assert!(strewn.len() > 40);
        for (i, a) in strewn.iter().enumerate() {
            assert!(strewn[..i].iter().all(|b| (a.0 - b.0).hypot(a.1 - b.1) > 50.0));
        }
    }

    #[test]
    fn the_moon_is_printed_above_the_obi_in_dots_of_whole_pixels() {
        let sheet = Sheet { w: 1200.0, h: 800.0, open: 500.0, k: 1.25, at: Point::default() };
        let dots = moon(&sheet);
        assert!(dots.iter().all(|d| d.size.height == px(8.0) && d.origin.y.as_f32() % 8.0 == 0.0));
        let dark = |x: f64, y: f64| {
            let near = |d: &&Bounds<Pixels>| {
                let (cx, cy) = (f64::from(d.center().x.as_f32()) / 1.25, f64::from(d.center().y.as_f32()) / 1.25);
                (cx - x).hypot(cy - y) < 90.0
            };
            dots.iter().filter(near).map(|d| d.size.width.as_f32()).sum::<f32>()
        };
        assert!(dark(1200.0 * 0.77, 500.0 * 0.5) * 3.0 < dark(200.0, 90.0), "the moon is lighter than the sky");
    }
}
