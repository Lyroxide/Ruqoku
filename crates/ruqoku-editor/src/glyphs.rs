//! Drawing laid-out text: the editor's, and the vertical text of the
//! interface.

use std::collections::HashMap;
use std::ops::Range;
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

    /// What `cull` takes in across the lines. `None` where that isn't known.
    fn block_range(&self, _cull: Bounds<Pixels>) -> Option<(f32, f32)> {
        None
    }
}

pub(crate) struct GlyphCtx<'a, P> {
    pub place: P,
    pub cull: Bounds<Pixels>,
    pub fonts: &'a HashMap<FaceId, FontId>,
}

impl<P: Place> GlyphCtx<'_, P> {
    /// The lines that may show of a paragraph that starts at `pb`, with some
    /// to spare for what stands beside a line.
    pub fn lines_in_view(&self, l: &ParagraphLayout, pb: f32) -> Range<usize> {
        let Some((from, to)) = self.place.block_range(self.cull) else { return 0..l.lines.len() };
        let down = |block: f32| ((block - pb) / l.pitch.max(1.0)).max(0.0);
        let last = (down(to + self.place.lift()).ceil() as usize + 2).min(l.lines.len());
        (down(from) as usize).saturating_sub(2).min(last)..last
    }

    /// The clusters on [`Self::lines_in_view`].
    pub fn clusters_in_view(&self, l: &ParagraphLayout, pb: f32) -> Range<usize> {
        let lines = self.lines_in_view(l, pb);
        let first = |line: usize| l.lines.get(line).map_or(l.clusters.len(), |x| x.first_cluster);
        first(lines.start)..first(lines.end)
    }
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
    let mut emit_slice = |glyphs: &[PGlyph]| {
        for g in glyphs {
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
                    if !c.cull.intersects(&b) {
                        continue;
                    }
                    out.push(Draw::Tofu { bounds: b, ch: *ch, color: color(g) });
                }
            }
        }
    };
    // The layout has them by layer, and in the order of the text within each,
    // so a long paragraph is not gone through for the few lines in view.
    let seen = c.clusters_in_view(l, pb);
    for layer in l.glyphs.chunk_by(|a, b| a.layer == b.layer) {
        let from = layer.partition_point(|g| (g.cluster as usize) < seen.start);
        let to = layer.partition_point(|g| (g.cluster as usize) < seen.end);
        emit_slice(&layer[from..to]);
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

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::doc::ExplicitMark;
    use ruqoku_core::notation;
    use ruqoku_core::project::WritingMode;
    use ruqoku_core::settings::Tcy;
    use ruqoku_core::text::Strictness;
    use ruqoku_text::{Engine, FontRegistry, Style};

    struct TestPlace {
        vertical: bool,
        lift: f32,
        cull_block: Option<(f32, f32)>,
    }

    impl Place for TestPlace {
        fn point(&self, inline: f32, block: f32) -> Point<Pixels> {
            if self.vertical {
                point(px(1000.0 - block), px(inline))
            } else {
                point(px(inline), px(block))
            }
        }

        fn lift(&self) -> f32 {
            self.lift
        }

        fn block_range(&self, _cull: Bounds<Pixels>) -> Option<(f32, f32)> {
            self.cull_block
        }
    }

    fn draw_sig(d: &Draw) -> (u8, i32, i32, u32) {
        match d {
            Draw::Glyph { origin, glyph, .. } => (0, (origin.x.as_f32() * 10.0) as i32, (origin.y.as_f32() * 10.0) as i32, *glyph),
            Draw::Svg { bounds, .. } => (1, (bounds.origin.x.as_f32() * 10.0) as i32, (bounds.origin.y.as_f32() * 10.0) as i32, 0),
            Draw::EmojiText { bounds, .. } => (2, (bounds.origin.x.as_f32() * 10.0) as i32, (bounds.origin.y.as_f32() * 10.0) as i32, 0),
            Draw::Tofu { bounds, ch, .. } => (3, (bounds.origin.x.as_f32() * 10.0) as i32, (bounds.origin.y.as_f32() * 10.0) as i32, *ch as u32),
        }
    }

    #[gpui_kit::test]
    fn culled_emit_glyphs_matches_full_scan(cx: &mut gpui_kit::TestAppContext) {
        let reg = Arc::new(FontRegistry::bundled().unwrap());
        let engine = Engine::new(reg.clone());
        cx.update(|cx| {
            cx.set_global(EditorConfig::new(ruqoku_core::settings::AppSettings::default(), reg));
        });
        let chunk = "｜漢字《かんじ》と《《強調》》と😀👍🏽と𠮷野とabcと\u{E000}とcombining e\u{0301}。";
        let long = notation::read_paragraph(&chunk.repeat(20));
        let empty = notation::read_paragraph("");
        let chain = engine.fonts.chain(&ruqoku_core::font::FamilyId::default(), None, 400);
        for mode in [WritingMode::Vertical, WritingMode::Horizontal] {
            let st = Style {
                mode,
                chain: chain.clone(),
                size: 16.0,
                pitch: 28.0,
                letter_spacing: 0.0,
                line_length: 160.0,
                strictness: Strictness::Strict,
                hanging: true,
                tcy: Tcy::TwoDigits,
                standard_mark: ExplicitMark::SesameFilled,
            };
            for para in [&long, &empty] {
                let layout = engine.layout(para, &st);
                let pb = 40.0;
                for (b0, b1) in [(0.0f32, 160.0), (220.0, 420.0), (600.0, 820.0)] {
                    let cull = if mode == WritingMode::Vertical {
                        Bounds::from_corners(point(px(1000.0 - b1), px(-40.0)), point(px(1000.0 - b0), px(300.0)))
                    } else {
                        Bounds::from_corners(point(px(-40.0), px(b0)), point(px(300.0), px(b1)))
                    };
                    let fonts = HashMap::new();
                    let (mut culled, mut plain) = (Vec::new(), Vec::new());
                    cx.update(|cx| {
                        let ctx_culled = GlyphCtx {
                            place: TestPlace { vertical: mode == WritingMode::Vertical, lift: 2.0, cull_block: Some((b0, b1)) },
                            cull,
                            fonts: &fonts,
                        };
                        let ctx_plain = GlyphCtx {
                            place: TestPlace { vertical: mode == WritingMode::Vertical, lift: 2.0, cull_block: None },
                            cull,
                            fonts: &fonts,
                        };
                        emit_glyphs(&mut culled, &layout, pb, |_| Hsla::default(), &ctx_culled, cx);
                        emit_glyphs(&mut plain, &layout, pb, |_| Hsla::default(), &ctx_plain, cx);
                    });
                    let a: Vec<_> = culled.iter().map(draw_sig).collect();
                    let b: Vec<_> = plain.iter().map(draw_sig).collect();
                    assert_eq!(a, b, "mode={mode:?} lines={} range=({b0},{b1})", layout.lines.len());
                }
            }
        }
    }
}
