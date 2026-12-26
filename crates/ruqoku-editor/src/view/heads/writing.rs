use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Bounds, FontId, Hsla, Pixels, Point, SharedString, point, px};

use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_text::{FaceId, ParagraphLayout, Style};

use super::placing::{LINE, TAG};
use crate::config::{self, EditorConfig};
use crate::glyphs::{Draw, GlyphCtx, Place, emit_glyphs};
use crate::scale;
use crate::tategaki::{ROUNDED_DOWN, extent, set};
use crate::typeface::Typeface;
use crate::view::geom::snap_ties_down;

const APART: f32 = 0.6;
const MARK_LETTER_SPACING: f32 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    pub mode: WritingMode,
    pub across: f32,
    pub along: f32,
}

impl Paper {
    pub const WINDOW: Paper = Paper { mode: WritingMode::Horizontal, across: 0.0, along: 0.0 };

    pub fn point(&self, across: f32, along: f32) -> Point<Pixels> {
        match self.mode {
            WritingMode::Vertical => point(px(self.across - across), px(self.along + along)),
            WritingMode::Horizontal => point(px(self.along + along), px(self.across + across)),
        }
    }

    pub fn rect(&self, across: (f32, f32), along: (f32, f32)) -> Bounds<Pixels> {
        let (a, b) = (self.point(across.0, along.0), self.point(across.1, along.1));
        Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
    }
}

pub struct Hand {
    mode: WritingMode,
    body: Style,
    label: Style,
    mark: Style,
}

#[derive(Clone)]
pub struct Label {
    parts: Vec<(Arc<ParagraphLayout>, f32)>,
    pub extent: f32,
}

impl Hand {
    pub fn new(mode: WritingMode, cx: &App) -> Hand {
        let settings = cx.global::<EditorConfig>().settings();
        let style = |mode: WritingMode, face: Typeface, size: Pixels, pitch: f32, letter_spacing: f32| Style {
            mode,
            chain: face.chain(cx),
            size: size.as_f32(),
            pitch,
            letter_spacing,
            line_length: 1e6,
            strictness: settings.strictness,
            hanging: false,
            tcy: Tcy::TwoDigits,
            standard_mark: settings.standard_mark(mode),
        };
        Hand {
            mode,
            body: style(mode, Typeface::Pencil, scale::BODY, LINE, 0.0),
            label: style(mode, Typeface::Gothic, scale::COUNT, TAG, 0.04),
            mark: style(WritingMode::Horizontal, Typeface::Gothic, scale::COUNT, TAG, MARK_LETTER_SPACING),
        }
    }

    pub fn mode(&self) -> WritingMode {
        self.mode
    }

    pub fn body(
        &self,
        text: &SharedString,
        length: f32,
        lines: Option<usize>,
        cx: &mut App,
    ) -> Arc<ParagraphLayout> {
        let style = Style { line_length: length + ROUNDED_DOWN, ..self.body.clone() };
        set(text, &style, lines, cx)
    }

    pub fn label(&self, parts: &[SharedString], cx: &mut App) -> Label {
        let mut label = Label { parts: Vec::with_capacity(parts.len()), extent: 0.0 };
        for part in parts {
            if !label.parts.is_empty() {
                label.extent += APART * self.label.size;
            }
            let l = set(part, &self.label, None, cx);
            let taken = extent(&l);
            label.parts.push((l, label.extent));
            label.extent += taken;
        }
        label
    }

    pub fn mark(&self, text: &SharedString, cx: &mut App) -> Arc<ParagraphLayout> {
        set(text, &self.mark, None, cx)
    }

    pub fn fonts(&self, cx: &mut App) -> HashMap<FaceId, FontId> {
        config::register_pending_fonts(cx);
        let faces = [&self.body, &self.label, &self.mark].into_iter().flat_map(|s| &s.chain);
        faces.filter_map(|&f| Some((f, config::font_id(cx, f)?))).collect()
    }
}

struct Lines {
    paper: Paper,
    across: f32,
    along: f32,
}

impl Place for Lines {
    fn point(&self, inline: f32, block: f32) -> Point<Pixels> {
        self.paper.point(self.across + block, self.along + inline)
    }
}

pub struct Pen<'a> {
    pub paper: Paper,
    pub cull: Bounds<Pixels>,
    pub fonts: &'a HashMap<FaceId, FontId>,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    pub label: Hsla,
    pub body: Hsla,
}

impl Pen<'_> {
    fn write(&self, out: &mut Vec<Draw>, l: &ParagraphLayout, (across, along): (f32, f32), ink: Hsla, cx: &mut App) {
        let place = Lines { paper: self.paper, across: across - (l.pitch - l.size), along };
        let ctx = GlyphCtx { place, cull: self.cull, fonts: self.fonts };
        emit_glyphs(out, l, 0.0, |_| ink, &ctx, cx);
    }

    pub fn note(
        &self,
        out: &mut Vec<Draw>,
        label: &Label,
        body: &ParagraphLayout,
        (across, along): (f32, f32),
        inks: Inks,
        cx: &mut App,
    ) {
        for (part, at) in &label.parts {
            let middle = snap_ties_down(across + (TAG - part.size) / 2.0, self.scale);
            self.write(out, part, (middle, along + at), inks.label, cx);
        }
        let middle = snap_ties_down(across + TAG + (LINE - body.size) / 2.0, self.scale);
        self.write(out, body, (middle, along), inks.body, cx);
    }

    pub fn centred(
        &self,
        out: &mut Vec<Draw>,
        l: &ParagraphLayout,
        within: Bounds<Pixels>,
        ink: Hsla,
        cx: &mut App,
    ) {
        let middle = within.center();
        let wide = extent(l) - MARK_LETTER_SPACING * l.size;
        let at = (middle.y.as_f32() - l.size / 2.0, middle.x.as_f32() - wide / 2.0);
        Pen { paper: Paper::WINDOW, ..*self }.write(out, l, at, ink, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_margin_is_read_from_the_right_over_columns_and_from_the_top_beside_lines() {
        let columns = Paper { mode: WritingMode::Vertical, across: 900.0, along: 40.0 };
        assert_eq!(columns.point(100.0, 7.0), point(px(800.0), px(47.0)));
        let b = columns.rect((100.0, 120.0), (0.0, 130.0));
        assert_eq!((b.left(), b.right(), b.top(), b.bottom()), (px(780.0), px(800.0), px(40.0), px(170.0)));
        let lines = Paper { mode: WritingMode::Horizontal, across: 40.0, along: 10.0 };
        assert_eq!(lines.point(100.0, 7.0), point(px(17.0), px(140.0)));
    }
}
