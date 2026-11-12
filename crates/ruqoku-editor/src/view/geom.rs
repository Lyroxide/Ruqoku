//! Mapping between the view's axis-neutral coordinates and the screen (§20.3 step 6).

use gpui_kit::{Bounds, Pixels, Point, point, px};

use ruqoku_core::project::WritingMode;
use ruqoku_text::Style;

/// Geometry of the last frame, for events and the input handler.
#[derive(Clone)]
pub(super) struct Geom {
    pub mode: WritingMode,
    pub style: Style,
    /// Style of the titles in heading rows (ED-38).
    pub title_style: Style,
    pub show_title: bool,
    /// The band a heading row gives its boundary line (CV-2); zero for one document.
    pub band: f32,
    /// Screen x (horizontal) or y (vertical) of inline 0.
    pub origin_inline: f32,
    /// Screen y (horizontal) or x (vertical) of block 0.
    pub origin_block: f32,
    pub viewport: f32,
    pub margin: f32,
}

impl Geom {
    /// The screen point of an (inline, block) position, block in view coordinates.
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

    /// (inline, view block) for a screen point.
    pub fn unmap(&self, p: Point<Pixels>, scroll: f32) -> (f32, f32) {
        match self.mode {
            WritingMode::Horizontal => (p.x.as_f32() - self.origin_inline, p.y.as_f32() - self.origin_block + scroll),
            WritingMode::Vertical => (p.y.as_f32() - self.origin_inline, self.origin_block - p.x.as_f32() + scroll),
        }
    }
}
