use gpui_kit::{Hsla, Rgba};
use ruqoku_core::theme::{Color, Colors};

/// A theme's colour as the framework takes one.
pub fn hsla(c: Color) -> Hsla {
    Rgba { r: c.r, g: c.g, b: c.b, a: c.a }.into()
}

#[derive(Clone, Copy)]
pub struct FindColors {
    pub ink: Hsla,
    pub fill: Hsla,
}

/// What a search found lies on gold, and the one it stands at is the other way
/// round: on paper a dark amber with light writing, in the dark the full gold
/// among dimmer ones.
pub fn find_colors(c: &Colors, current: bool) -> FindColors {
    let (ink, fill) = match (c.eink, c.dark, current) {
        (true, _, true) | (_, true, true) => (c.found_ink, c.found),
        (true, _, false) => (c.ink, c.revision.fill),
        (_, true, false) => (c.ink, c.found.mixed(0.26, c.page)),
        (_, false, true) => (c.page, Color::hex(0x793500)),
        (_, false, false) => (c.found_ink, c.found),
    };
    FindColors { ink: hsla(ink), fill: hsla(fill) }
}

/// The WCAG 2.1 contrast ratio of two opaque colours, from 1 to 21.
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let color = |c: Hsla| {
        let c = c.to_rgb();
        Color { r: c.r, g: c.g, b: c.b, a: 1.0 }
    };
    color(a).contrast(color(b))
}
