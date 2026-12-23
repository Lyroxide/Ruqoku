//! The bubble on the obi, which says how far the book has come: two lines in
//! an oval, both a little tilted. Text can't be tilted, so the letters are
//! drawn as their outlines.

use std::fmt::Write;

use gpui_kit::{
    AnyElement, App, Div, Hsla, IntoElement, ParentElement, Role, Styled, Svg, Transformation, div, prelude::*, px,
    radians, size, svg,
};

use ruqoku_core::blurb::Second;
use ruqoku_core::i18n::format_int;
use ruqoku_editor::{EditorConfig, Typeface};

use super::room::Room;
use crate::theme::Jacket;

/// How far it leans to the left, in degrees, and how much further before it
/// pops up.
const TILT: f32 = 7.0;
const TILT_BEFORE: f32 = 13.0;
/// The room round the oval, which reaches past its own box when tilted.
const EDGE: (f32, f32) = (4.0, 6.0);
/// How much of the oval's width a line may take.
const FILLED: f32 = 0.82;

/// How large the bubble is and its two lines are set.
struct Bubble {
    w: f32,
    h: f32,
    /// Two lines of words, and from the middle of the oval to that of each.
    words: f32,
    apart: f32,
    /// A line of small words over a figure, and where their middles are.
    small: f32,
    figure: f32,
    over: f32,
    under: f32,
}

const TALL: Bubble =
    Bubble { w: 176.0, h: 108.0, words: 25.0, apart: 16.0, small: 19.0, figure: 38.0, over: -19.0, under: 12.0 };
const LOW: Bubble =
    Bubble { w: 150.0, h: 78.0, words: 21.0, apart: 13.0, small: 16.0, figure: 31.0, over: -15.5, under: 9.0 };

/// The bubble, `shown` of the way up: from 0 to 1.
pub(super) fn element(first: &str, second: Second, shown: f32, room: &Room, j: &Jacket, cx: &App) -> AnyElement {
    let b = if room.low() { LOW } else { TALL };
    let (said, letters) = match second {
        Second::Words(words) => {
            let lines = line(&[(first, b.words)], -b.apart, &b, cx) + &line(&[(words, b.words)], b.apart, &b, cx);
            (format!("{first}{words}"), lines)
        }
        Second::Chars(n) => {
            let n = format_int(n);
            let lines = line(&[(first, b.small)], b.over, &b, cx)
                + &line(&[(&n, b.figure), ("字", b.small)], b.under, &b, cx);
            (format!("{first}{n}字"), lines)
        }
    };
    let oval = format!("<ellipse rx=\"{}\" ry=\"{}\"/>", b.w / 2.0, b.h / 2.0);
    let pop = |mask: Svg| {
        let back = shown - 1.0;
        // Past its size and back, like something pressed on.
        let grown = 1.0 + 2.7 * back.powi(3) + 1.7 * back.powi(2);
        let s = 0.6 + 0.4 * grown;
        let more = Transformation::rotate(radians(-(TILT_BEFORE * (1.0 - grown)).to_radians()));
        mask.with_transformation(more.with_scaling(size(s, s)).with_alpha((shown * 2.0).min(1.0)))
    };
    let print = |shapes: &str, color: Hsla| -> Div {
        let mask = svg().data(picture(shapes, &b).as_bytes()).size_full().text_color(color);
        let mask = if shown < 1.0 { pop(mask) } else { mask };
        div()
            .absolute()
            .left(room.px(-EDGE.0))
            .top(room.px(-EDGE.1))
            .w(room.px(b.w + 2.0 * EDGE.0))
            .h(room.px(b.h + 2.0 * EDGE.1))
            .child(mask)
    };
    div()
        .id("cover-burst")
        .role(Role::Label)
        .aria_value(said)
        .relative()
        .flex_none()
        .mt(px(2.0))
        .ml(room.px(-6.0))
        .w(room.px(b.w))
        .h(room.px(b.h))
        .child(print(&oval, j.burst))
        .child(print(&letters, j.burst_ink))
        .into_any_element()
}

/// Shapes about the middle of the bubble, tilted with it.
fn picture(shapes: &str, b: &Bubble) -> String {
    let (w, h) = (b.w + 2.0 * EDGE.0, b.h + 2.0 * EDGE.1);
    let (left, top) = (-w / 2.0, -h / 2.0);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"{left} {top} {w} {h}\">\
         <g transform=\"rotate(-{TILT})\">{shapes}</g></svg>"
    )
}

/// A line of runs, each in a size of its own on one baseline, whose middle is
/// `at` below that of the bubble.
fn line(runs: &[(&str, f32)], at: f32, b: &Bubble, cx: &App) -> String {
    let engine = cx.global::<EditorConfig>().engine();
    let faces: Vec<_> = Typeface::SerifBold.chain(cx).into_iter().map(|id| engine.fonts.face(id)).collect();
    let mut glyphs = Vec::new();
    let mut wide = 0.0f32;
    for (text, em) in runs {
        for c in text.chars() {
            let Some((face, glyph)) = faces.iter().find_map(|f| Some((f, f.glyph_for(c)?))) else { continue };
            let scale = em / face.upem;
            glyphs.push((wide, scale, face.svg_path(glyph).unwrap_or_default()));
            wide += face.h_advance(glyph) * scale;
        }
    }
    let fits = (FILLED * b.w / wide.max(1.0)).min(1.0);
    let tallest = runs.iter().map(|(_, em)| *em).fold(0.0, f32::max);
    // The middle of a kanji is a little over a third of an em above the
    // baseline, and so is that of a figure.
    let baseline = at + 0.37 * tallest * fits;
    let mut out = String::new();
    for (x, scale, path) in glyphs {
        let (x, scale) = ((x - wide / 2.0) * fits, scale * fits);
        // Writing to a string can't fail.
        let _ = write!(out, "<path transform=\"matrix({scale} 0 0 {} {x:.2} {baseline:.2})\" d=\"{path}\"/>", -scale);
    }
    out
}
