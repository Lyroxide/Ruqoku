//! A character stamped on a filled square, as an icon. An icon is drawn in
//! one colour, so the character is cut out of the square and shows whatever
//! is behind it.

use std::sync::LazyLock;

use gpui_kit::SharedString;

use ruqoku_core::font::FamilyId;
use ruqoku_text::FontRegistry;

const FOLDER: &str = "ruqoku/stamp/";
/// The size and the baseline of the character in the 24-unit square.
const EM: f32 = 18.5;
const BASELINE: f32 = 18.6;
/// Stands for a character no bundled font has.
const UNKNOWN: char = '？';

/// Where the app's assets have the stamp of `c`.
pub(crate) fn path(c: char) -> SharedString {
    format!("{FOLDER}{:x}.svg", u32::from(c)).into()
}

/// The picture at `path`, when that is a stamp's.
pub(crate) fn load(path: &str) -> Option<Vec<u8>> {
    let code = path.strip_prefix(FOLDER)?.strip_suffix(".svg")?;
    let c = char::from_u32(u32::from_str_radix(code, 16).ok()?)?;
    let letter = letter(c).or_else(|| letter(UNKNOWN)).unwrap_or_default();
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\">\
         <mask id=\"cut\"><rect width=\"24\" height=\"24\" fill=\"#fff\"/>{letter}</mask>\
         <rect width=\"24\" height=\"24\" rx=\"4\" mask=\"url(#cut)\"/></svg>"
    );
    Some(svg.into_bytes())
}

/// The character in black, centred in the square.
fn letter(c: char) -> Option<String> {
    static FONTS: LazyLock<Option<FontRegistry>> = LazyLock::new(FontRegistry::bundled);
    let fonts = FONTS.as_ref()?;
    let chain = fonts.chain(&FamilyId::Bundled("biz-udgothic".into()), None, 400);
    let (face, glyph) = chain.into_iter().find_map(|id| {
        let face = fonts.face(id);
        let glyph = face.glyph_for(c)?;
        Some((face, glyph))
    })?;
    let outline = face.svg_path(glyph)?;
    let scale = EM / face.upem;
    let left = 12.0 - face.h_advance(glyph) * scale / 2.0;
    Some(format!(
        "<path d=\"{outline}\" transform=\"matrix({scale} 0 0 {} {left} {BASELINE})\" fill=\"#000\"/>",
        -scale
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_has_a_picture_and_other_paths_none() {
        for c in ['春', 'A', '\u{10FFFF}'] {
            let svg = String::from_utf8(load(&path(c)).unwrap()).unwrap();
            assert!(svg.contains("<path d=\"M"), "{c:?}: {svg}");
        }
        assert_ne!(load(&path('春')), load(&path('夏')));
        for other in ["icons/key.svg", "ruqoku/stamp/", "ruqoku/stamp/zz.svg", "ruqoku/stamp/d800.svg"] {
            assert_eq!(load(other), None, "{other}");
        }
    }
}
