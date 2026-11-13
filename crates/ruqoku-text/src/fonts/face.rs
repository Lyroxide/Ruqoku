//! One face: read from a font file, made standalone, given a private name
//! and measured (AR-10, FN-14).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use read_fonts::model::Font;
use read_fonts::{FileRef, FontRef, TableProvider, types::Tag};

use ruqoku_core::font::FamilyId;

use super::{FaceId, FontClass, FontError};

/// A face's identity: the content of its file and its index there (AR-10).
/// The same bytes reached by two paths are one face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ContentKey {
    hash: blake3::Hash,
    index: u32,
}

impl ContentKey {
    pub(super) fn of(file: &[u8], index: u32) -> Self {
        ContentKey { hash: blake3::hash(file), index }
    }

    /// The family name the face is registered under, which no installed
    /// font can share (AR-10).
    fn private_name(&self) -> String {
        format!("Rq{}i{}", &self.hash.to_hex()[..16], self.index)
    }
}

/// One loaded face.
pub struct Face {
    pub id: FaceId,
    /// The family it was first loaded for.
    pub family: FamilyId,
    /// The weight class the face declares.
    pub weight: u16,
    /// The private family name it is registered under (AR-10).
    pub private_name: String,
    /// The standalone, renamed font. The engine reads these bytes and the
    /// framework is given the same ones (AR-10).
    pub data: Arc<Vec<u8>>,
    pub font: Font,
    pub upem: f32,
    /// Ascender and descender of the em box as fractions of the em (descender negative).
    pub ascender: f32,
    pub descender: f32,
    pub has_vert: bool,
    pub has_vmtx: bool,
    /// Set once the framework's text system has the face and it passed verification.
    pub verified: AtomicBool,
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face")
            .field("id", &self.id)
            .field("family", &self.family)
            .field("weight", &self.weight)
            .finish()
    }
}

impl Face {
    /// Reads face `key.index` of `file`, a font or a collection, and turns
    /// it into a standalone font under its private name (AR-10, FN-14).
    pub(super) fn parse(file: &[u8], key: ContentKey, id: FaceId, family: FamilyId) -> Result<Face, FontError> {
        let original = FontRef::from_index(file, key.index).map_err(|_| FontError::NotAFont)?;
        if !has_outlines(&original) {
            return Err(FontError::NoOutlines);
        }
        let private_name = key.private_name();
        let data = Arc::new(standalone(&original, &private_name)?);
        let fref = FontRef::new(data.as_slice()).map_err(|_| FontError::NotAFont)?;
        let has_vert = has_feature(&fref, &[b"vert", b"vrt2"]);
        let has_vmtx = fref.table_data(Tag::new(b"vmtx")).is_some();
        let weight = fref.os2().map_or(400, |t| t.us_weight_class());
        let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = data.clone();
        let font = Font::new(shared, 0).ok_or(FontError::NotAFont)?;
        let upem = font.units_per_em() as f32;
        let m = font.metrics();
        let line = if m.use_typo_metrics || m.typo_line.is_some() { m.typo_line.or(m.hhea_line) } else { m.hhea_line };
        let (asc, desc) =
            line.map(|l| (l.ascender.to_f32(), l.descender.to_f32())).unwrap_or((upem * 0.88, -upem * 0.12));
        Ok(Face {
            id,
            family,
            weight,
            private_name,
            data,
            font,
            upem,
            ascender: asc / upem,
            descender: desc / upem,
            has_vert,
            has_vmtx,
            verified: AtomicBool::new(false),
        })
    }

    pub fn glyph_for(&self, c: char) -> Option<u32> {
        self.font.charmap().map_unicode(c).map(|g| g.to_u32()).filter(|&g| g != 0)
    }

    pub fn covers(&self, cluster: &str) -> bool {
        cluster.chars().filter(|&c| !is_ignorable(c)).all(|c| self.glyph_for(c).is_some())
    }

    /// Horizontal advance of a glyph in font units.
    pub fn h_advance(&self, glyph: u32) -> f32 {
        self.font.glyph_metrics().h_advance(read_fonts::types::GlyphId::new(glyph))
    }

    /// The advance of a character at `size`, for verification against the framework (AR-10).
    pub fn char_advance(&self, c: char, size: f32) -> Option<f32> {
        self.glyph_for(c).map(|g| self.h_advance(g) * size / self.upem)
    }

    /// The baseline position within a one-em box, from its top, as a fraction of the em.
    pub fn baseline_in_em(&self) -> f32 {
        let total = self.ascender - self.descender;
        if total > 0.0 { self.ascender / total } else { 0.88 }
    }

    pub fn is_verified(&self) -> bool {
        self.verified.load(Ordering::Relaxed)
    }
}

/// Characters that do not need a glyph of their own for coverage.
pub fn is_ignorable(c: char) -> bool {
    matches!(c as u32, 0xFE00..=0xFE0F | 0xE0100..=0xE01EF | 0x200B..=0x200D | 0x2060 | 0xFEFF)
}

/// A standalone font with `font`'s tables and a name table that holds only
/// the private name (AR-10). For a face in a collection this is also the
/// extraction (FN-14).
fn standalone(font: &FontRef, name: &str) -> Result<Vec<u8>, FontError> {
    use write_fonts::FontBuilder;
    use write_fonts::tables::name::{Name, NameRecord};
    use write_fonts::types::NameId;
    let mut records = Vec::new();
    for (id, s) in [(1u16, name), (2, "Regular"), (3, name), (4, name), (6, name)] {
        records.push(NameRecord::new(3, 1, 0x409, NameId::new(id), String::from(s).into()));
    }
    records.sort_by_key(|r| (r.platform_id, r.encoding_id, r.language_id, r.name_id));
    let table = Name::new(records);
    let mut b = FontBuilder::new();
    b.add_table(&table).map_err(|e| FontError::Rewrite(e.to_string()))?;
    b.copy_missing_tables(font.clone());
    Ok(b.build())
}

fn has_outlines(f: &FontRef) -> bool {
    [b"glyf", b"CFF ", b"CFF2"].iter().any(|t| f.table_data(Tag::new(t)).is_some())
}

fn has_feature(f: &FontRef, tags: &[&[u8; 4]]) -> bool {
    let Ok(gsub) = f.gsub() else { return false };
    let Ok(list) = gsub.feature_list() else { return false };
    list.feature_records().iter().any(|r| tags.iter().any(|t| r.feature_tag() == Tag::new(t)))
}

/// A face in a font file, as listed before it is loaded: for choosing the
/// faces of a collection (FN-4) and for describing an imported or system
/// family to the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceInfo {
    /// Its place in a collection file; 0 in a single-face file.
    pub index: u32,
    /// The typographic family and style names where the font has them, in
    /// English where it has that.
    pub family: String,
    pub style: String,
    pub weight: u16,
    pub class: FontClass,
}

/// The faces in a font or collection file. Only the tables that name and
/// classify a face are read.
pub fn faces_in(file: &[u8]) -> Result<Vec<FaceInfo>, FontError> {
    let fonts: Vec<FontRef> = match FileRef::new(file).map_err(|_| FontError::NotAFont)? {
        FileRef::Font(f) => vec![f],
        FileRef::Collection(c) => {
            (0..c.len()).map(|i| c.get(i)).collect::<Result<_, _>>().map_err(|_| FontError::NotAFont)?
        }
    };
    Ok(fonts
        .iter()
        .zip(0..)
        .map(|(f, index)| {
            let family = name_string(f, &[16, 1]).unwrap_or_default();
            FaceInfo {
                index,
                style: name_string(f, &[17, 2]).unwrap_or_default(),
                weight: f.os2().map_or(400, |t| t.us_weight_class()),
                class: guess_class(f, &family),
                family,
            }
        })
        .collect())
}

/// The first of `ids` the name table has: its Windows English record, else
/// another Windows record, else any.
fn name_string(font: &FontRef, ids: &[u16]) -> Option<String> {
    let name = font.name().ok()?;
    ids.iter().find_map(|&id| {
        let mut best: Option<(u8, String)> = None;
        for r in name.name_record().iter().filter(|r| r.name_id().to_u16() == id) {
            let rank = match (r.platform_id(), r.language_id()) {
                (3, 0x409) => 0,
                (3, _) => 1,
                _ => 2,
            };
            if best.as_ref().is_none_or(|(b, _)| rank < *b)
                && let Ok(s) = r.string(name.string_data())
            {
                best = Some((rank, s.to_string()));
            }
        }
        best.map(|(_, s)| s)
    })
}

/// Mincho or Gothic (§18.6): from the font's PANOSE serif style where it
/// gives one, otherwise from the family name.
fn guess_class(font: &FontRef, family: &str) -> FontClass {
    if let Ok(os2) = font.os2() {
        let panose = os2.panose_10();
        // Kind 2 is Latin text; serif styles 11 to 15 are the sans ones.
        if panose.first() == Some(&2) {
            match panose.get(1) {
                Some(11..=15) => return FontClass::Sans,
                Some(2..=10) => return FontClass::Serif,
                _ => {}
            }
        }
    }
    let family = family.to_lowercase();
    if ["gothic", "sans", "ゴシック"].iter().any(|w| family.contains(w)) {
        FontClass::Sans
    } else {
        FontClass::Serif
    }
}
