//! A glyph's outline as SVG path data, for an icon made of a character.

use std::fmt::Write;

use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use read_fonts::types::GlyphId;

use super::Face;

impl Face {
    /// The outline of `glyph` in font units, y growing upwards as in the
    /// font. `None` for a glyph with nothing to draw.
    pub fn svg_path(&self, glyph: u32) -> Option<String> {
        let outlines = self.font.outline_glyphs();
        let outline = outlines.get(GlyphId::new(glyph))?;
        let mut path = SvgPath(String::new());
        outline.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut path).ok()?;
        (!path.0.is_empty()).then_some(path.0)
    }
}

struct SvgPath(String);

impl SvgPath {
    fn step(&mut self, command: char, points: &[(f32, f32)]) {
        self.0.push(command);
        for (x, y) in points {
            // Writing to a string can't fail.
            let _ = write!(self.0, "{x:.1} {y:.1} ");
        }
    }
}

impl PathSink for SvgPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.step('M', &[(x, y)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.step('L', &[(x, y)]);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.step('Q', &[(cx0, cy0), (x, y)]);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.step('C', &[(cx0, cy0), (cx1, cy1), (x, y)]);
    }

    fn close(&mut self) {
        self.0.push('Z');
    }
}

#[cfg(test)]
mod tests {
    use ruqoku_core::font::FamilyId;

    use crate::FontRegistry;

    #[test]
    fn a_character_becomes_a_closed_path_and_a_space_none() {
        let fonts = FontRegistry::bundled().expect("run scripts/fetch-fonts.sh first");
        let id = fonts.load(&FamilyId::Bundled("biz-udgothic".into()), 400).unwrap();
        let face = fonts.face(id);
        let path = face.svg_path(face.glyph_for('春').unwrap()).unwrap();
        assert!(path.starts_with('M') && path.ends_with('Z'), "{path}");
        assert_eq!(face.svg_path(face.glyph_for(' ').unwrap()), None);
    }
}
