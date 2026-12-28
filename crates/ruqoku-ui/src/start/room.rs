use gpui_kit::{Pixels, Size, px};

pub(super) const SPINE: f32 = 74.0;
pub(super) const STRIP: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    pub scale: f32,
    pub w: f32,
    pub h: f32,
    pub obi: f32,
    naming: bool,
}

impl Room {
    pub fn new(window: Size<Pixels>, form_height: Option<f32>) -> Room {
        let (w, h) = (window.width.as_f32(), window.height.as_f32());
        let scale = (w / 1640.0).min(h / 1040.0).min(1.7);
        let scale = if scale > 1.08 { (scale * 100.0).round() / 100.0 } else { 1.0 };
        let (w, h) = (w / scale, h / scale);
        let naming = form_height.is_some();
        let obi = match form_height {
            Some(height) => (h - 200.0).clamp(276.0, height),
            None => (h * 0.37).clamp(276.0, 356.0),
        };
        Room { scale, w, h, obi: obi.round(), naming }
    }

    pub fn px(&self, v: f32) -> Pixels {
        px((v * self.scale).round())
    }

    pub fn type_size(&self, v: f32) -> Pixels {
        px(v * self.scale)
    }

    pub fn open(&self) -> f32 {
        self.h - self.obi
    }

    pub fn front_only(&self) -> bool {
        self.w < 860.0
    }

    pub fn half(&self) -> f32 {
        if self.front_only() { self.w } else { ((self.w - SPINE) / 2.0).floor() }
    }

    pub fn form_across(&self) -> bool {
        self.naming && self.w <= 1120.0
    }

    pub fn shows_cite(&self) -> bool {
        self.w > 1360.0
    }

    pub fn shows_quotation(&self) -> bool {
        self.w > 1240.0
    }

    pub fn shows_small_print(&self) -> bool {
        self.w > 980.0
    }

    pub fn low(&self) -> bool {
        self.h <= 840.0
    }

    pub fn margin(&self) -> f32 {
        if self.shows_quotation() { 34.0 } else { 26.0 }
    }

    pub fn gap(&self) -> f32 {
        if self.shows_quotation() { 26.0 } else { 20.0 }
    }

    pub fn obi_top(&self) -> f32 {
        if self.low() { 18.0 } else { 22.0 }
    }

    pub fn obi_foot(&self) -> f32 {
        if self.low() { 16.0 } else { 20.0 }
    }

    pub fn copy(&self) -> f32 {
        self.obi - STRIP - self.obi_top() - self.obi_foot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn room(w: f32, h: f32) -> Room {
        Room::new(size(px(w), px(h)), None)
    }

    #[test]
    fn a_large_screen_shows_the_same_jacket_larger() {
        let ordinary = room(1520.0, 990.0);
        assert_eq!((ordinary.scale, ordinary.obi), (1.0, 356.0));
        assert_eq!(ordinary.half() * 2.0 + SPINE, 1520.0);
        assert_eq!(room(1760.0, 1130.0).scale, 1.0, "not for a few pixels");
        let large = room(2560.0, 1440.0);
        assert_eq!(large.scale, 1.38);
        assert_eq!(large.px(100.0), px(138.0));
        assert!((large.w * large.scale - 2560.0).abs() < 0.01);
        assert_eq!(room(6000.0, 4000.0).scale, 1.7);
    }

    #[test]
    fn parts_go_one_after_another_as_a_window_narrows() {
        let shown = |w: f32| {
            let r = room(w, 990.0);
            let parts = [r.shows_cite(), r.shows_quotation(), r.shows_small_print(), !r.front_only()];
            parts.into_iter().filter(|shown| *shown).count()
        };
        assert_eq!([1520.0, 1300.0, 1100.0, 960.0, 700.0].map(shown), [4, 3, 2, 1, 0]);
        assert_eq!(room(700.0, 990.0).half(), 700.0);
        let least = room(960.0, 600.0);
        assert_eq!((least.obi, least.copy()), (276.0, 202.0));
        let form = |w: f32, h: f32| Room::new(size(px(w), px(h)), Some(356.0));
        assert_eq!((form(1520.0, 720.0).obi, form(960.0, 600.0).obi), (356.0, 356.0));
        assert!(form(1100.0, 990.0).form_across() && !form(1300.0, 990.0).form_across());
    }
}
