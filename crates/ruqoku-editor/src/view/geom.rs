use gpui_kit::{Bounds, Pixels, Point, point, px};

use ruqoku_core::project::WritingMode;
use ruqoku_text::Style;

use crate::glyphs::Place;

#[derive(Clone)]
pub(super) struct Geom {
    pub mode: WritingMode,
    pub style: Style,
    pub title_style: Style,
    pub show_title: bool,
    pub band: f32,
    pub origin_inline: f32,
    pub origin_block: f32,
    /// How far in from the view's leading edge (top, or right in vertical
    /// writing) the first line starts.
    pub lead: f32,
    pub viewport: f32,
    pub margin: f32,
}

impl Geom {
    /// The space before document `src`'s boundary title in Continuous view:
    /// a line's pitch before the first, and two before each one
    /// after, so the hairline stands a full line clear of the text above
    /// and the title a full line under it.
    pub fn band_before(&self, src: usize) -> f32 {
        if src > 0 { self.band * 2.0 } else { self.band }
    }

    pub fn point(&self, inline: f32, block: f32, scroll: f32) -> Point<Pixels> {
        match self.mode {
            WritingMode::Horizontal => point(px(self.origin_inline + inline), px(self.origin_block + block - scroll)),
            WritingMode::Vertical => point(px(self.origin_block - (block - scroll)), px(self.origin_inline + inline)),
        }
    }

    pub fn rect(&self, i0: f32, i1: f32, b0: f32, b1: f32, scroll: f32) -> Bounds<Pixels> {
        let a = self.point(i0, b0, scroll);
        let b = self.point(i1, b1, scroll);
        Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
    }

    pub fn unmap(&self, p: Point<Pixels>, scroll: f32) -> (f32, f32) {
        match self.mode {
            WritingMode::Horizontal => (p.x.as_f32() - self.origin_inline, p.y.as_f32() - self.origin_block + scroll),
            WritingMode::Vertical => (p.y.as_f32() - self.origin_inline, self.origin_block - p.x.as_f32() + scroll),
        }
    }
}

/// The view's geometry as it stands scrolled.
pub(super) struct Scrolled<'a> {
    pub geom: &'a Geom,
    pub scroll: f32,
}

impl Place for Scrolled<'_> {
    fn point(&self, inline: f32, block: f32) -> Point<Pixels> {
        self.geom.point(inline, block, self.scroll)
    }
}
