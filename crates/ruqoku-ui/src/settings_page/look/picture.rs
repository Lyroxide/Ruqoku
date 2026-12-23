//! Pictures of a theme, in its own colours: the window in small, and the
//! volume its cover makes.

use gpui_kit::{
    Bounds, BoxShadow, ContentMask, Div, ParentElement, Pixels, Styled, Window, canvas, div, fill, point, prelude::*,
    px, size,
};
use ruqoku_core::theme::{Color, Colors, Theme};
use ruqoku_editor::{Typeface, tategaki};

use crate::theme::{Chrome, hsla};

/// A rectangle of a picture, in the picture's own measure.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    round: f32,
    fill: Color,
    edge: Option<Color>,
}

const fn bar(x: f32, y: f32, w: f32, h: f32, fill: Color) -> Shape {
    Shape { x, y, w, h, round: 0.0, fill, edge: None }
}

const WINDOW: (f32, f32) = (240.0, 150.0);
/// How far down the page each of its lines goes.
const LINES: [f32; 16] =
    [58.0, 71.0, 71.0, 46.0, 71.0, 71.0, 30.0, 71.0, 71.0, 64.0, 71.0, 22.0, 71.0, 71.0, 52.0, 71.0];
/// The lines on the band, and which of them the frame is round.
const BAND: [f32; 28] = [
    9.0, 13.0, 7.0, 13.0, 11.0, 13.0, 5.0, 13.0, 13.0, 8.0, 12.0, 13.0, 6.0, 13.0, 10.0, 13.0, 13.0, 7.0, 13.0, 9.0,
    12.0, 13.0, 4.0, 13.0, 11.0, 13.0, 8.0, 13.0,
];
const FRAMED: std::ops::Range<usize> = 6..15;

/// The caret's line on the band. The accent is lost against a band in the dye
/// itself, where white is what shows.
fn now(c: &Colors) -> Color {
    let bold = !c.dark && !c.eink && c.obi_ink.oklch().l > 0.9;
    if bold { Color::WHITE } else { c.accent }
}

/// The window with a vertical manuscript open: the spine, notes over the text,
/// the lines of it, a passage marked, the caret and the band.
fn window_shapes(c: &Colors) -> Vec<Shape> {
    let mut shapes = vec![
        bar(0.0, 0.0, 240.0, 150.0, c.page),
        bar(221.0, 0.0, 19.0, 150.0, c.spine),
        Shape { round: 1.5, ..bar(32.0, 6.0, 66.0, 8.0, c.track) },
        Shape { round: 1.5, ..bar(168.0, 6.0, 22.0, 8.0, c.track) },
        Shape { round: 1.5, ..bar(168.0, 6.0, 11.0, 8.0, c.selected) },
        bar(228.0, 9.0, 4.0, 30.0, c.ink),
        bar(224.0, 50.0, 11.0, 2.0, c.accent),
        bar(228.7, 56.0, 2.6, 17.0, c.ink),
        bar(228.7, 80.0, 2.6, 24.0, c.ink),
    ];
    let notes = [(196.0, 13.0), (192.0, 13.0), (188.0, 8.0), (118.0, 13.0), (114.0, 13.0), (110.0, 11.0)];
    shapes.extend(notes.map(|(x, h)| bar(x, 21.0, 1.8, h, c.ink3)));
    shapes.extend([
        bar(8.0, 39.0, 208.0, 0.8, c.edge),
        bar(8.0, 114.0, 208.0, 0.8, c.edge),
        bar(116.2, 67.0, 7.6, 44.0, c.revision.active),
        bar(104.2, 42.0, 7.6, 16.0, c.revision.active),
        bar(124.6, 21.0, 1.0, 46.0, c.revision.line),
        bar(103.5, 60.0, 9.0, 1.8, c.accent),
    ]);
    shapes.extend(LINES.iter().enumerate().map(|(i, h)| {
        let x = 206.0 - i as f32 * 12.0;
        // Two of them are headings, shorter and in the full ink.
        if i == 0 || i == 6 {
            bar(x, 43.0, 5.0, h / 2.0, c.ink)
        } else {
            bar(x + 0.8, 43.0, 3.2, h - 3.0, c.ink.film(0.74))
        }
    }));
    shapes.push(bar(0.0, 122.0, 240.0, 28.0, c.obi));
    shapes.push(Shape { round: 1.5, edge: Some(c.obi_ink), ..bar(146.0, 126.0, 34.0, 17.0, c.obi_frame) });
    shapes.extend(BAND.iter().enumerate().map(|(i, h)| {
        let ink = if FRAMED.contains(&i) { c.obi_ink } else { c.obi_ink.film(0.45) };
        bar(212.0 - i as f32 * 4.4, 128.0, 1.9, *h, ink)
    }));
    shapes.push(bar(160.0, 124.0, 2.0, 20.0, now(c)));
    let words = [(8.0, 128.0, 26.0, 2.4), (8.0, 134.0, 38.0, 2.4), (8.0, 140.0, 31.0, 2.4)];
    let keys = [(226.0, 130.0, 8.0, 3.0), (225.0, 136.0, 10.0, 5.0)];
    shapes.extend(words.into_iter().chain(keys).map(|(x, y, w, h)| bar(x, y, w, h, c.obi_ink)));
    shapes
}

const COVER: (f32, f32) = (50.0, 74.0);
/// How much of the cover the band goes round.
const BELT: f32 = 19.0;

/// A volume bound on the right, with its band round the foot.
fn cover_shapes(c: &Colors) -> Vec<Shape> {
    let top = COVER.1 - BELT;
    let mut shapes = vec![
        bar(0.0, 0.0, COVER.0, COVER.1, c.page),
        bar(45.0, 0.0, 5.0, COVER.1, c.spine),
        bar(44.0, 0.0, 1.0, COVER.1, c.line),
        bar(0.0, top, COVER.0, BELT, c.obi),
    ];
    let lines = [14.0, 9.0, 14.0, 12.0, 6.0, 14.0, 14.0, 10.0, 14.0];
    shapes.extend(lines.iter().enumerate().map(|(i, h)| {
        bar(45.0 - i as f32 * 4.75, top + 2.8, 2.0, h * 0.95, c.obi_ink.film(0.8))
    }));
    shapes.push(bar(23.5, top + 1.0, 2.2, 17.0, now(c)));
    shapes
}

/// Paints `shapes`, measured in `units`, across `at`, and only within `mask`.
fn paint(shapes: &[Shape], at: Bounds<Pixels>, units: (f32, f32), mask: Bounds<Pixels>, window: &mut Window) {
    let (kx, ky) = (at.size.width.as_f32() / units.0, at.size.height.as_f32() / units.1);
    let thin = px(1.0 / window.scale_factor());
    window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
        for s in shapes {
            let corner = point(at.left() + px(s.x * kx), at.top() + px(s.y * ky));
            let corner = point(window.pixel_snap(corner.x), window.pixel_snap(corner.y));
            // Bars of one kind are equally wide, whichever pixel each starts on.
            let wide = window.pixel_snap(px(s.w * kx)).max(thin);
            let tall = window.pixel_snap(px(s.h * ky)).max(thin);
            let mut quad = fill(Bounds::new(corner, size(wide, tall)), hsla(s.fill)).corner_radii(px(s.round));
            if let Some(edge) = s.edge {
                quad = quad.border_widths(px(1.0)).border_color(hsla(edge));
            }
            window.paint_quad(quad);
        }
    });
}

/// The window in small, as wide as it is given: in `whole`'s colours, or with
/// its second half in `rest`'s.
pub(super) fn small(whole: Colors, rest: Option<Colors>, c: &Chrome) -> Div {
    let picture = canvas(
        |_, _, _| {},
        move |at, _, window, _| {
            paint(&window_shapes(&whole), at, WINDOW, at, window);
            if let Some(rest) = &rest {
                let half = at.size.width / 2.0;
                let mask = Bounds::new(point(at.left() + half, at.top()), size(half, at.size.height));
                paint(&window_shapes(rest), at, WINDOW, mask, window);
            }
        },
    );
    div()
        .relative()
        .w_full()
        .aspect_ratio(WINDOW.0 / WINDOW.1)
        .border_1()
        .border_color(c.border_faint)
        .child(picture.absolute().inset_0())
        // The seal is a picture of its own, in the colours of the theme shown.
        .child(
            div()
                .absolute()
                .left(gpui_kit::relative(7.0 / WINDOW.0))
                .top(gpui_kit::relative(6.0 / WINDOW.1))
                .size(px(8.0))
                .overflow_hidden()
                .child(crate::widgets::seal(8.0, &Chrome::new(&whole))),
        )
}

/// A name as it is set on a cover: the size of its characters, from one column
/// to the next, and the space between two characters.
fn lettering(name: &str) -> (f32, f32, f32) {
    match name.chars().count() {
        0..=2 => (16.0, 18.0, 0.04),
        3 => (14.5, 18.0, 0.0),
        _ => (11.0, 14.0, 0.0),
    }
}

/// A theme's cover on one side. `flat` draws it without its shadow.
pub(super) fn cover(theme: &Theme, colors: Colors, flat: bool) -> Div {
    let picture = canvas(
        |_, _, _| {},
        move |at, _, window, _| paint(&cover_shapes(&colors), at, COVER, at, window),
    );
    let (em, pitch, spacing) = lettering(theme.name());
    let ink = hsla(colors.ink);
    let column = |text: &str| {
        let text = tategaki(text.to_string()).face(Typeface::SerifBold).em(px(em)).pitch(px(pitch)).spacing(spacing);
        text.ink(ink)
    };
    let long = theme.name().chars().count() > 3;
    let mut name = div()
        .absolute()
        .top(px(7.0))
        .left_0()
        .right(px(5.0))
        .flex()
        .flex_row_reverse()
        .items_start()
        .justify_center();
    name = if theme.is_eink() {
        // Broken where the word is, not where the cover ends.
        name.child(column("電子").columns(1)).child(column("ペーパー").columns(1))
    } else if long {
        name.child(column(theme.name()).columns(2).h(px(47.0)))
    } else {
        name.child(column(theme.name()).columns(1))
    };
    let shadow = BoxShadow::new(px(0.0), px(2.0), gpui_kit::black().opacity(0.13)).blur_radius(px(6.0));
    div()
        .relative()
        .flex_none()
        .w(px(COVER.0 + 2.0))
        .h(px(COVER.1 + 2.0))
        .rounded(px(1.0))
        .border_1()
        .border_color(hsla(colors.ink.mixed(0.2, colors.page)))
        .when(!flat, |d| d.shadow(vec![shadow]))
        .child(picture.absolute().inset_0())
        .child(name)
}

/// A page over its band: a theme at its smallest.
pub(super) fn swatch(colors: &Colors) -> Div {
    div()
        .relative()
        .w(px(38.0))
        .h(px(30.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(hsla(colors.ink.mixed(0.2, colors.page)))
        .bg(hsla(colors.page))
        .child(div().absolute().bottom_0().left_0().right_0().h(px(10.0)).rounded_b(px(2.0)).bg(hsla(colors.obi)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::theme::BuiltIn;

    fn colors(theme: BuiltIn, dark: bool) -> Colors {
        Colors::new(&Theme::BuiltIn(theme), dark, false, None)
    }

    #[test]
    fn nothing_stands_outside_its_picture() {
        for dark in [false, true] {
            let c = colors(BuiltIn::Kon, dark);
            for (shapes, (w, h)) in [(window_shapes(&c), WINDOW), (cover_shapes(&c), COVER)] {
                for s in shapes {
                    assert!(s.x >= 0.0 && s.y >= 0.0 && s.x + s.w <= w && s.y + s.h <= h, "{s:?}");
                }
            }
        }
    }

    #[test]
    fn the_carets_line_shows_on_a_band_in_the_dye_itself() {
        assert_eq!(now(&colors(BuiltIn::Kon, false)), Color::WHITE);
        assert_eq!(now(&colors(BuiltIn::Kon, true)), colors(BuiltIn::Kon, true).accent);
        assert_eq!(now(&colors(BuiltIn::Matsuba, false)), colors(BuiltIn::Matsuba, false).accent);
        assert_eq!(now(&colors(BuiltIn::Eink, false)), colors(BuiltIn::Eink, false).accent);
    }

    #[test]
    fn a_longer_name_is_set_smaller() {
        assert_eq!(lettering("紺").0, 16.0);
        assert_eq!(lettering("生成り").0, 14.5);
        assert_eq!(lettering("江戸紫の写し").0, 11.0);
    }
}
