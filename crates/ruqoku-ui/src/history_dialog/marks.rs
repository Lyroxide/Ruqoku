//! How a square and a bar are filled: deeper in the theme's dye the more was
//! written, or by texture on e-paper.

use gpui_kit::{
    Background, BorderStyle, Bounds, Canvas, Corners, Hsla, Pixels, Styled, Window, canvas, pattern_slash, px, quad,
    transparent_black,
};

use ruqoku_core::writing_history::MET;

use crate::theme::Chrome;

/// The side of a square of the key.
const KEY: f32 = 12.0;

/// How thick the lines of e-paper's textures are and how far apart, for a day
/// in the first, the second and the last third of its target.
const HATCHES: [(f32, f32); 3] = [(1.0, 5.0), (1.5, 3.0), (3.0, 2.0)];

/// The texture of a bar short of its target on e-paper.
const SHORT: (f32, f32) = HATCHES[1];

fn hatch((line, gap): (f32, f32), ink: Hsla, window: &Window) -> Background {
    // The pattern is drawn in the screen's own pixels.
    let scale = window.scale_factor();
    pattern_slash(ink, line * scale, gap * scale)
}

/// Paints the square of a day that is coloured `depth` deep.
pub(super) fn paint_square(bounds: Bounds<Pixels>, depth: u8, c: &Chrome, window: &mut Window) {
    let tone = c.depths[usize::from(depth).min(c.depths.len() - 1)];
    let (ground, edge) = match depth {
        _ if !c.eink => (Background::from(tone), None),
        0 => (Background::from(c.raised), Some(c.border)),
        d if d < MET => (hatch(HATCHES[usize::from(d) - 1], c.fg, window), Some(c.muted)),
        _ => (Background::from(tone), None),
    };
    let width = if edge.is_some() { 1.0 } else { 0.0 };
    let edge = edge.unwrap_or(transparent_black());
    let corner = px(if c.eink { 1.0 } else { 2.5 });
    window.paint_quad(quad(bounds, corner, ground, px(width), edge, BorderStyle::Solid));
}

/// A square of the key beside the year.
pub(super) fn key_square(depth: u8, c: &Chrome) -> Canvas<()> {
    let c = c.clone();
    canvas(|_, _, _| (), move |bounds, _, window, _| paint_square(bounds, depth, &c, window))
        .size(px(KEY))
        .flex_none()
}

/// What a bar's days came to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Bar {
    Met,
    Short,
    /// More was cut than written, so it hangs under the line.
    Cut,
}

pub(super) fn paint_bar(bounds: Bounds<Pixels>, bar: Bar, c: &Chrome, window: &mut Window) {
    let (ground, edge) = match bar {
        Bar::Met => (Background::from(c.chart), 0.0),
        Bar::Short if c.eink => (hatch(SHORT, c.fg, window), 1.0),
        Bar::Short => (Background::from(c.depths[2]), 0.0),
        Bar::Cut => (Background::from(c.faint), 0.0),
    };
    let (round, flat) = (px(if c.eink { 0.0 } else { 3.0 }), px(0.0));
    let (top, bottom) = if bar == Bar::Cut { (flat, round) } else { (round, flat) };
    let corners = Corners { top_left: top, top_right: top, bottom_right: bottom, bottom_left: bottom };
    window.paint_quad(quad(bounds, corners, ground, px(edge), c.fg, BorderStyle::Solid));
}
