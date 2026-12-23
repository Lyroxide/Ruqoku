//! Drawing laid-out text: the editor's, and the vertical text of the
//! interface.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{
    App, Bounds, FontId, Hsla, Pixels, Point, SharedString, TextAlign, TextRun, Window, font, outline, point, px,
};
use ruqoku_text::layout::{Layer, PGlyph, ParagraphLayout};
use ruqoku_text::{FaceId, GlyphKind};

use crate::config::{self, EditorConfig};

pub(crate) enum Draw {
    /// `font: None`: the face is not loaded for painting yet, so it is placed but not painted.
    Glyph { origin: Point<Pixels>, font: Option<FontId>, glyph: u32, size: f32, color: Hsla },
    Svg { bounds: Bounds<Pixels>, key: SharedString, data: Arc<[u8]>, color: Hsla },
    EmojiText { bounds: Bounds<Pixels>, size: f32, text: SharedString, color: Hsla },
    Tofu { bounds: Bounds<Pixels>, ch: char, color: Hsla },
}

/// Where on the window a place in the text is: along the line, and across the
/// lines in the order they are read.
pub(crate) trait Place {
    fn point(&self, inline: f32, block: f32) -> Point<Pixels>;

    fn rect(&self, i0: f32, i1: f32, b0: f32, b1: f32) -> Bounds<Pixels> {
        let (a, b) = (self.point(i0, b0), self.point(i1, b1));
        Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
    }

    /// How much further from their words readings and emphasis marks stand
    /// than the layout puts them.
    fn lift(&self) -> f32 {
        0.0
    }
}

pub(crate) struct GlyphCtx<'a, P> {
    pub place: P,
    pub cull: Bounds<Pixels>,
    pub fonts: &'a HashMap<FaceId, FontId>,
}

pub(crate) fn emit_glyphs<P: Place>(
    out: &mut Vec<Draw>,
    l: &ParagraphLayout,
    pb: f32,
    color: impl Fn(&PGlyph) -> Hsla,
    c: &GlyphCtx<P>,
    cx: &mut App,
) {
    let lift = c.place.lift();
    for g in &l.glyphs {
        let block = pb + g.block - if g.layer == Layer::Base { 0.0 } else { lift };
        match &g.kind {
            GlyphKind::Upright => {
                let o = c.place.point(g.inline, block);
                if !c.cull.contains(&o) {
                    continue;
                }
                let font = c.fonts.get(&g.face).copied();
                out.push(Draw::Glyph { origin: o, font, glyph: g.glyph, size: g.size, color: color(g) });
            }
            GlyphKind::Sideways => {
                let o = c.place.point(g.inline, block);
                if !c.cull.contains(&o) {
                    continue;
                }
                let color = color(g);
                if let Some(rg) = config::rotated_glyph(cx, g.face, g.glyph) {
                    let face = cx.global::<EditorConfig>().engine().fonts.face(g.face);
                    let s = g.size / face.upem;
                    let b = c.place.rect(
                        g.inline + rg.x_min * s,
                        g.inline + rg.x_max * s,
                        block - rg.y_max * s,
                        block - rg.y_min * s,
                    );
                    out.push(Draw::Svg { bounds: b, key: rg.key.clone(), data: rg.svg.clone(), color });
                }
            }
            GlyphKind::Emoji(cluster) => {
                let b = c.place.rect(g.inline, g.inline + g.size, block, block + g.size);
                if !c.cull.intersects(&b) {
                    continue;
                }
                out.push(Draw::EmojiText {
                    bounds: b,
                    size: g.size,
                    text: SharedString::from(cluster.to_string()),
                    color: color(g),
                });
            }
            GlyphKind::Tofu(ch) => {
                let b = c.place.rect(
                    g.inline + g.size * 0.08,
                    g.inline + g.size * 0.92,
                    block + g.size * 0.08,
                    block + g.size * 0.92,
                );
                out.push(Draw::Tofu { bounds: b, ch: *ch, color: color(g) });
            }
        }
    }
}

pub(crate) fn paint(draws: &[Draw], window: &mut Window, cx: &mut App) {
    for d in draws {
        match d {
            Draw::Glyph { origin, font: Some(font), glyph, size, color } => {
                let _ = window.paint_glyph(*origin, *font, gpui_kit::GlyphId(*glyph), px(*size), *color);
            }
            Draw::Glyph { font: None, .. } => {}
            Draw::Svg { bounds, key, data, color } => {
                let _ = window.paint_svg(
                    *bounds,
                    key.clone(),
                    Some(data),
                    gpui_kit::TransformationMatrix::unit(),
                    *color,
                    cx,
                );
            }
            Draw::EmojiText { bounds, size, text, color } => {
                let run = TextRun {
                    len: text.len(),
                    font: font(config::emoji_family()),
                    color: *color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(text.clone(), px(*size * 0.85), &[run], None);
                let w = line.width;
                let origin = point(bounds.left() + (bounds.size.width - w) / 2.0, bounds.top());
                let _ = line.paint(origin, bounds.size.height, TextAlign::Left, None, window, cx);
            }
            Draw::Tofu { bounds, ch, color } => {
                window.paint_quad(outline(*bounds, *color, gpui_kit::BorderStyle::Solid));
                let hex = SharedString::from(format!("{:04X}", *ch as u32));
                let fs = (bounds.size.width.as_f32() / 3.2).max(5.0);
                let run = TextRun {
                    len: hex.len(),
                    font: font(".SystemUIFont"),
                    color: *color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(hex, px(fs), &[run], None);
                let origin = point(
                    bounds.left() + (bounds.size.width - line.width) / 2.0,
                    bounds.top() + (bounds.size.height - px(fs * 1.2)) / 2.0,
                );
                let _ = line.paint(origin, px(fs * 1.2), TextAlign::Left, None, window, cx);
            }
        }
    }
}
