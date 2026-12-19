//! A single paper surface for the editor and its disappearing controls.

use gpui_kit::{
    AnyElement, Bounds, Hsla, IntoElement, ParentElement, PathBuilder, Pixels, Point, Size, Styled, Window, canvas,
    div, fill, point, px, rgb, size,
};
use ruqoku_core::focus::{FocusPreset, FrameStyle};

/// Logical pixels. The editor always leaves the footer clear, including
/// when the bar is hidden: revealing it must not rewrap or scroll the text.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub pad: f32,
    pub footer: f32,
    pub stacked: bool,
}

impl Layout {
    pub fn new(view: Size<Pixels>, style: FrameStyle) -> Self {
        let (w, h) = (view.width.as_f32(), view.height.as_f32());
        let fraction = match style {
            FrameStyle::Washi | FrameStyle::Veil => 0.72,
            FrameStyle::Lattice | FrameStyle::Blossom => 0.76,
            FrameStyle::Signal => 0.84,
            _ => 0.8,
        };
        // Give small laptops their width back, and keep the page near
        // book proportions on portrait and ultrawide displays.
        let width = (w * fraction).min(h * 1.62).max(970.0).min(w * 0.95).round();
        let height = (h * 0.9).min(width * 1.5).max(520.0).min(h * 0.95).round();
        let pad = (width.min(height) * 0.027).clamp(12.0, 46.0).round();
        let stacked = width < 940.0;
        let footer = if stacked {
            84.0
        } else if width >= 1400.0 {
            62.0
        } else {
            48.0
        };
        Self { x: ((w - width) / 2.0).round(), y: ((h - height) / 2.0).round(), width, height, pad, footer, stacked }
    }
}

/// Draw at the actual paper bounds, also used on the smaller settings
/// previews. There is no image layer between the artwork and the paper.
pub(crate) fn surface(p: &FocusPreset) -> impl IntoElement {
    let style = p.frame;
    let trim: Hsla = rgb(p.trim).into();
    let paper: Hsla = rgb(p.paper).into();
    let paper = paper.opacity(f32::from(p.paper_opacity) / 100.0);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            Frame { bounds, trim }.paint(style, paper, window);
        },
    )
    .absolute()
    .size_full()
}

/// The small printer's mark at the start of the title.
pub(crate) fn mark(style: FrameStyle, trim: Hsla, paper: Hsla) -> AnyElement {
    if style == FrameStyle::Washi {
        return div()
            .size(px(24.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .bg(trim)
            .text_color(paper)
            .child("文")
            .into_any_element();
    }
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let center = b.center();
            let pt = |x, y| center + point(px(x), px(y));
            let mut p = PathBuilder::fill();
            if style == FrameStyle::Signal {
                for x in [-6.0, 0.0, 6.0] {
                    p.move_to(pt(x, -6.0));
                    p.line_to(pt(x + 3.0, -6.0));
                    p.line_to(pt(x, 6.0));
                    p.line_to(pt(x - 3.0, 6.0));
                    p.close();
                }
            } else {
                p.move_to(pt(0.0, -6.0));
                p.line_to(pt(6.0, 0.0));
                p.line_to(pt(0.0, 6.0));
                p.line_to(pt(-6.0, 0.0));
                p.close();
            }
            paint(window, p, trim);
        },
    )
    .size(px(20.0))
    .flex_none()
    .into_any_element()
}

struct Frame {
    bounds: Bounds<Pixels>,
    trim: Hsla,
}

impl Frame {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.bounds.origin + point(px(x), px(y))
    }

    fn paint(&self, style: FrameStyle, paper: Hsla, window: &mut Window) {
        let (w, h) = (self.bounds.size.width.as_f32(), self.bounds.size.height.as_f32());
        let s = (w.min(h) / 780.0).clamp(0.17, 1.8);
        let thin = self.trim.opacity(0.54);
        let line = |win: &mut Window, x, y, width, height, color| {
            win.paint_quad(fill(Bounds::new(self.at(x, y), size(px(width), px(height))), color));
        };
        let border = |win: &mut Window, d: f32, color| {
            let b = Bounds::from_corners(self.at(d, d), self.at(w - d, h - d));
            win.paint_quad(fill(b, gpui_kit::transparent_black()).border_widths(px(1.0)).border_color(color));
        };
        let at = |x, y| self.at(x, y);
        // The two shaped sheets share their contour between fill and stroke.
        let contour = |d: f32, mut path: PathBuilder| {
            let (r, b, cut) = (w - d, h - d, 22.0 * s);
            path.move_to(at(d + cut, d));
            if style == FrameStyle::Signal {
                path.line_to(at(r, d));
                path.line_to(at(r, b - cut));
                path.line_to(at(r - cut, b));
                path.line_to(at(d, b));
                path.line_to(at(d, d + cut));
            } else {
                path.line_to(at(r - cut, d));
                path.curve_to(at(r, d + cut), at(r - cut, d + cut));
                path.line_to(at(r, b - cut));
                path.curve_to(at(r - cut, b), at(r - cut, b - cut));
                path.line_to(at(d + cut, b));
                path.curve_to(at(d, b - cut), at(d + cut, b - cut));
                path.line_to(at(d, d + cut));
                path.curve_to(at(d + cut, d), at(d + cut, d + cut));
            }
            path.close();
            path
        };
        if matches!(style, FrameStyle::Celestial | FrameStyle::Signal) {
            paint(window, contour(0.0, PathBuilder::fill()), paper);
            paint(window, contour(0.0, PathBuilder::stroke(px(1.4))), self.trim.opacity(0.75));
        } else {
            window.paint_quad(fill(self.bounds, paper));
        }
        match style {
            FrameStyle::Plain => {}
            FrameStyle::Celestial => {
                paint(window, contour(6.0 * s, PathBuilder::stroke(px(1.0))), thin);
                let mut stars = PathBuilder::fill();
                for (dx, r) in [(0.0, 13.0), (-33.0, 4.0), (33.0, 4.0)] {
                    let x = w * 0.5 + dx * s;
                    let y = 6.0 * s;
                    let r = r * s;
                    stars.move_to(at(x, y - r));
                    for (a, b) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
                        stars.curve_to(at(x + a * r, y + b * r), at(x, y));
                    }
                    stars.close();
                }
                paint(window, stars, self.trim);
            }
            FrameStyle::Washi => {
                border(window, 5.0 * s, self.trim.opacity(0.36));
                line(window, w - 18.0 * s, h * 0.08, 2.0 * s, h * 0.72, self.trim.opacity(0.85));
            }
            FrameStyle::Lattice => {
                border(window, 0.0, thin);
                border(window, 7.0 * s, thin);
                let mut corners = PathBuilder::stroke(px(1.6 * s));
                for (x, dx) in [(0.0, s), (w, -s)] {
                    let q = |a: f32, b: f32| at(x + a * dx, b * s);
                    corners.move_to(q(13.0, 50.0));
                    corners.line_to(q(13.0, 13.0));
                    corners.line_to(q(50.0, 13.0));
                    corners.move_to(q(19.0, 19.0));
                    corners.line_to(q(31.0, 19.0));
                    corners.line_to(q(31.0, 31.0));
                    corners.line_to(q(19.0, 31.0));
                    corners.close();
                }
                paint(window, corners, self.trim);
            }
            FrameStyle::Signal => {
                line(window, w * 0.79, 0.0, w * 0.21, 4.0 * s, self.trim);
                line(window, 17.0 * s, h * 0.12, 1.0, h * 0.68, thin);
                line(window, 16.0 * s, h * 0.08, 3.0, h * 0.04, self.trim);
            }
            FrameStyle::Blossom => {
                border(window, 6.0 * s, thin);
                for x in [0.14 * w, 0.86 * w] {
                    let mut flower = PathBuilder::fill();
                    for k in 0..5 {
                        let a = k as f32 * std::f32::consts::TAU / 5.0;
                        let petal = |t: f32, r: f32| at(x + s * r * (a + t).sin(), s * (6.0 - r * (a + t).cos()));
                        flower.move_to(petal(0.0, 1.5));
                        flower.curve_to(petal(-0.16, 12.0), petal(-0.88, 11.0));
                        flower.line_to(petal(0.0, 10.0));
                        flower.line_to(petal(0.16, 12.0));
                        flower.curve_to(petal(0.0, 1.5), petal(0.88, 11.0));
                        flower.close();
                    }
                    paint(window, flower, self.trim);
                }
            }
            FrameStyle::Hairline => border(window, 0.0, thin),
            FrameStyle::Lantern => {
                border(window, 4.0 * s, thin);
                for x in [14.0 * s, w - 14.0 * s] {
                    line(window, x, 0.0, 1.0, h * 0.18, self.trim);
                    line(window, x - 3.0 * s, h * 0.18, 6.0 * s, 24.0 * s, self.trim);
                    line(window, x, h * 0.18 + 24.0 * s, 1.0, 22.0 * s, thin);
                }
            }
            FrameStyle::Veil => {
                for y in [0.0, h - 1.0] {
                    line(window, 0.0, y, w, 1.0, thin);
                }
            }
        }
    }
}

fn paint(window: &mut Window, path: PathBuilder, color: Hsla) {
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
