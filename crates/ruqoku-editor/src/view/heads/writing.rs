//! How the notes in the margin are written: a line that says what kind of
//! note it is, and the note itself in the pencil's hand, in columns beside
//! vertical text and in lines beside horizontal text.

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
use crate::tategaki::{extent, set};
use crate::typeface::Typeface;

/// Between the parts of a label, in characters.
const APART: f32 = 0.6;

/// Where the margin and its writing are in the window. Places on it run
/// across the lines from `across`, and along a line from `along`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    pub mode: WritingMode,
    pub across: f32,
    pub along: f32,
}

impl Paper {
    /// The window itself: across is down, and along is to the right.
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

/// `v` on a whole pixel of the screen. One that lies between two always goes
/// the same way, however it was rounded before.
pub fn whole(v: f32, scale: f32) -> f32 {
    (v * scale - 0.1).round() / scale
}

/// The type of the margin.
pub struct Hand {
    mode: WritingMode,
    body: Style,
    label: Style,
    mark: Style,
}

/// What a note is, in short parts.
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
            mark: style(WritingMode::Horizontal, Typeface::Gothic, scale::COUNT, TAG, 0.02),
        }
    }

    pub fn mode(&self) -> WritingMode {
        self.mode
    }

    /// The note itself, in lines at most `length` long. More than `lines` of
    /// them end in an ellipsis.
    pub fn body(
        &self,
        text: &SharedString,
        length: f32,
        lines: Option<usize>,
        cx: &mut App,
    ) -> Arc<ParagraphLayout> {
        // Half a pixel to spare, as a box measured in whole pixels has.
        let style = Style { line_length: length + 0.5, ..self.body.clone() };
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

    /// The letters in a round mark, upright in either writing mode.
    pub fn mark(&self, text: &SharedString, cx: &mut App) -> Arc<ParagraphLayout> {
        set(text, &self.mark, None, cx)
    }

    /// The faces as the framework knows them, once everything is laid out.
    pub fn fonts(&self, cx: &mut App) -> HashMap<FaceId, FontId> {
        config::register_pending_fonts(cx);
        let faces = [&self.body, &self.label, &self.mark].into_iter().flat_map(|s| &s.chain);
        faces.filter_map(|&f| Some((f, config::font_id(cx, f)?))).collect()
    }
}

/// Laid-out lines on the paper: `across` is where the band of the first one
/// starts.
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
    /// The screen's pixels to one of the view's.
    pub scale: f32,
}

/// The colours of a note's writing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    pub label: Hsla,
    pub body: Hsla,
}

impl Pen<'_> {
    /// Writes `l` with the characters of its first line starting at `across`.
    fn write(&self, out: &mut Vec<Draw>, l: &ParagraphLayout, (across, along): (f32, f32), ink: Hsla, cx: &mut App) {
        let place = Lines { paper: self.paper, across: across - (l.pitch - l.size), along };
        let ctx = GlyphCtx { place, cull: self.cull, fonts: self.fonts };
        emit_glyphs(out, l, 0.0, |_| ink, &ctx, cx);
    }

    /// Writes a note whose box starts at `(across, along)`. Its lines have
    /// their characters in the middle.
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
            let middle = whole(across + (TAG - part.size) / 2.0, self.scale);
            self.write(out, part, (middle, along + at), inks.label, cx);
        }
        let middle = whole(across + TAG + (LINE - body.size) / 2.0, self.scale);
        self.write(out, body, (middle, along), inks.body, cx);
    }

    /// Writes one line in the middle of `within`, a part of the window.
    pub fn centred(
        &self,
        out: &mut Vec<Draw>,
        l: &ParagraphLayout,
        within: Bounds<Pixels>,
        ink: Hsla,
        cx: &mut App,
    ) {
        let middle = within.center();
        // The space after the last letter isn't part of what is centred.
        let wide = extent(l) - 0.02 * l.size;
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

    #[test]
    fn what_lies_between_two_pixels_always_goes_the_same_way() {
        for noise in [-0.004, 0.0, 0.004] {
            assert_eq!(whole(20.5 + noise, 1.0), 20.0);
            assert_eq!(whole(21.0 + noise, 1.0), 21.0);
            assert_eq!(whole(20.25 + noise, 2.0), 20.0);
        }
    }
}
