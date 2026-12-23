//! How the jacket is laid out in a window, and what it has no room for.

use gpui_kit::{Pixels, Size, px};

/// The spine's width, and the height of the strip at the obi's foot.
pub(super) const SPINE: f32 = 74.0;
pub(super) const STRIP: f32 = 40.0;

/// The room the jacket has. Its measures are those of a window of ordinary
/// size: on a large screen all of it is drawn larger, like the poster it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    /// How much larger.
    pub k: f32,
    pub w: f32,
    pub h: f32,
    /// How tall the obi is, its strip included.
    pub obi: f32,
    /// Whether a new book is being named on it.
    naming: bool,
}

impl Room {
    pub fn new(window: Size<Pixels>, naming: bool) -> Room {
        let (w, h) = (window.width.as_f32(), window.height.as_f32());
        let k = (w / 1640.0).min(h / 1040.0).min(1.7);
        let k = if k > 1.08 { (k * 100.0).round() / 100.0 } else { 1.0 };
        let (w, h) = (w / k, h / k);
        // The form is as tall as the obi gets, as long as a label of some
        // size stands above it.
        let obi = if naming { (h - 200.0).clamp(276.0, 356.0) } else { (h * 0.37).clamp(276.0, 356.0) };
        Room { k, w, h, obi: obi.round(), naming }
    }

    /// A measure on the screen, in whole pixels.
    pub fn px(&self, v: f32) -> Pixels {
        px((v * self.k).round())
    }

    /// A size of type, which needn't be whole.
    pub fn em(&self, v: f32) -> Pixels {
        px(v * self.k)
    }

    /// The height above the obi.
    pub fn open(&self) -> f32 {
        self.h - self.obi
    }

    /// Only the front, across the window: half of one narrower than the
    /// window's own least width, as a tiling desktop makes it, holds nothing.
    pub fn front_only(&self) -> bool {
        self.w < 860.0
    }

    /// The width of the front, and of the back.
    pub fn half(&self) -> f32 {
        if self.front_only() { self.w } else { ((self.w - SPINE) / 2.0).floor() }
    }

    /// The form takes the whole obi where half of it is too narrow.
    pub fn form_across(&self) -> bool {
        self.naming && self.w <= 1120.0
    }

    /// The scene the last line is from.
    pub fn cite(&self) -> bool {
        self.w > 1360.0
    }

    pub fn quotation(&self) -> bool {
        self.w > 1240.0
    }

    /// The names of the obi's two halves, and what the label says beside its
    /// barcodes.
    pub fn small_print(&self) -> bool {
        self.w > 980.0
    }

    /// A window with little height.
    pub fn low(&self) -> bool {
        self.h <= 840.0
    }

    /// The room round what stands on the obi, and between its parts.
    pub fn margin(&self) -> f32 {
        if self.quotation() { 34.0 } else { 26.0 }
    }

    pub fn gap(&self) -> f32 {
        if self.quotation() { 26.0 } else { 20.0 }
    }

    pub fn obi_top(&self) -> f32 {
        if self.low() { 18.0 } else { 22.0 }
    }

    pub fn obi_foot(&self) -> f32 {
        if self.low() { 16.0 } else { 20.0 }
    }

    /// The height of what stands on the obi above its strip.
    pub fn copy(&self) -> f32 {
        self.obi - STRIP - self.obi_top() - self.obi_foot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn room(w: f32, h: f32) -> Room {
        Room::new(size(px(w), px(h)), false)
    }

    #[test]
    fn a_large_screen_shows_the_same_jacket_larger() {
        let ordinary = room(1520.0, 990.0);
        assert_eq!((ordinary.k, ordinary.obi), (1.0, 356.0));
        assert_eq!(ordinary.half() * 2.0 + SPINE, 1520.0);
        assert_eq!(room(1760.0, 1130.0).k, 1.0, "not for a few pixels");
        let large = room(2560.0, 1440.0);
        assert_eq!(large.k, 1.38);
        assert_eq!(large.px(100.0), px(138.0));
        assert!((large.w * large.k - 2560.0).abs() < 0.01);
        assert_eq!(room(6000.0, 4000.0).k, 1.7);
    }

    #[test]
    fn parts_go_one_after_another_as_a_window_narrows() {
        let shown = |w: f32| {
            let r = room(w, 990.0);
            [r.cite(), r.quotation(), r.small_print(), !r.front_only()].into_iter().filter(|s| *s).count()
        };
        assert_eq!([1520.0, 1300.0, 1100.0, 960.0, 700.0].map(shown), [4, 3, 2, 1, 0]);
        assert_eq!(room(700.0, 990.0).half(), 700.0);
        let least = room(960.0, 600.0);
        assert_eq!((least.obi, least.copy()), (276.0, 202.0));
        let form = |w: f32, h: f32| Room::new(size(px(w), px(h)), true);
        assert_eq!((form(1520.0, 720.0).obi, form(960.0, 600.0).obi), (356.0, 356.0));
        assert!(form(1100.0, 990.0).form_across() && !form(1300.0, 990.0).form_across());
    }
}
