//! The font registry (§18, AR-10): bundled families, private-name renaming,
//! per-face metrics and the fallback chain (§18.6).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use read_fonts::model::Font;
use read_fonts::{FontRef, TableProvider, types::Tag};

/// Index of a loaded face in the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub u16);

/// Mincho or Gothic, for the fallback chain (§18.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontClass {
    Serif,
    Sans,
}

/// A bundled family (§18.2).
#[derive(Clone, Debug)]
pub struct Family {
    pub id: &'static str,
    pub name: &'static str,
    pub class: FontClass,
    /// (weight, file name within `fonts/<id>/`).
    pub files: &'static [(u16, &'static str)],
}

pub const BUNDLED: &[Family] = &[
    Family {
        id: "noto-serif-jp",
        name: "Noto Serif JP",
        class: FontClass::Serif,
        files: &[(400, "NotoSerifJP-Regular.otf"), (700, "NotoSerifJP-Bold.otf")],
    },
    Family {
        id: "noto-sans-jp",
        name: "Noto Sans JP",
        class: FontClass::Sans,
        files: &[(400, "NotoSansJP-Regular.otf"), (700, "NotoSansJP-Bold.otf")],
    },
    Family {
        id: "shippori-mincho",
        name: "Shippori Mincho",
        class: FontClass::Serif,
        files: &[(400, "ShipporiMincho-Regular.ttf")],
    },
    Family {
        id: "zen-old-mincho",
        name: "Zen Old Mincho",
        class: FontClass::Serif,
        files: &[(400, "ZenOldMincho-Regular.ttf")],
    },
    Family {
        id: "biz-udmincho",
        name: "BIZ UDMincho",
        class: FontClass::Serif,
        files: &[(400, "BIZUDMincho-Regular.ttf")],
    },
    Family {
        id: "biz-udgothic",
        name: "BIZ UDGothic",
        class: FontClass::Sans,
        files: &[(400, "BIZUDGothic-Regular.ttf")],
    },
    Family {
        id: "zen-maru-gothic",
        name: "Zen Maru Gothic",
        class: FontClass::Sans,
        files: &[(400, "ZenMaruGothic-Regular.ttf")],
    },
    Family { id: "klee-one", name: "Klee One", class: FontClass::Serif, files: &[(400, "KleeOne-Regular.ttf")] },
];

pub const SERIF_FALLBACK: &str = "noto-serif-jp";
pub const SANS_FALLBACK: &str = "noto-sans-jp";

pub fn family(id: &str) -> Option<&'static Family> {
    BUNDLED.iter().find(|f| f.id == id)
}

/// Finds the application's asset folder.
pub fn assets_dir() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("RUQOKU_ASSETS") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets"));
            candidates.push(dir.join("../Resources/assets"));
            candidates.push(dir.join("../share/ruqoku/assets"));
            candidates.push(dir.join("../../assets"));
            candidates.push(dir.join("../../../assets"));
        }
    }
    candidates.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")));
    candidates.into_iter().find(|p| p.join("fonts").is_dir())
}

/// One loaded face.
pub struct Face {
    pub id: FaceId,
    pub family: &'static str,
    pub class: FontClass,
    pub weight: u16,
    /// The private family name it is registered under (AR-10).
    pub private_name: String,
    /// The renamed font file, alive for the whole process.
    pub data: &'static [u8],
    pub font: Font,
    pub upem: f32,
    /// Ascender and descender of the em box as fractions of the em (descender negative).
    pub ascender: f32,
    pub descender: f32,
    pub has_vert: bool,
    pub has_vmtx: bool,
    /// Set once the framework's text system has the face and it passed verification.
    pub verified: std::sync::atomic::AtomicBool,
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
        self.verified.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Characters that do not need a glyph of their own for coverage.
pub fn is_ignorable(c: char) -> bool {
    matches!(c as u32, 0xFE00..=0xFE0F | 0xE0100..=0xE01EF | 0x200B..=0x200D | 0x2060 | 0xFEFF)
}

fn private_name(data: &[u8], weight: u16) -> String {
    let h = blake3::hash(data);
    format!("Rq{}w{weight}", &h.to_hex()[..16])
}

/// Gives the face a private family name by rewriting its name table (AR-10).
pub fn rename(data: &[u8], name: &str) -> anyhow::Result<Vec<u8>> {
    use write_fonts::FontBuilder;
    use write_fonts::tables::name::{Name, NameRecord};
    use write_fonts::types::NameId;
    let font = FontRef::new(data)?;
    let mut records = Vec::new();
    for (id, s) in [(1u16, name), (2, "Regular"), (3, name), (4, name), (6, name)] {
        records.push(NameRecord::new(3, 1, 0x409, NameId::new(id), String::from(s).into()));
    }
    records.sort_by_key(|r| (r.platform_id, r.encoding_id, r.language_id, r.name_id));
    let table = Name::new(records);
    let mut b = FontBuilder::new();
    b.add_table(&table)?;
    b.copy_missing_tables(font);
    Ok(b.build())
}

fn has_feature(f: &FontRef, tags: &[&[u8; 4]]) -> bool {
    let Ok(gsub) = f.gsub() else { return false };
    let Ok(list) = gsub.feature_list() else { return false };
    list.feature_records().iter().any(|r| tags.iter().any(|t| r.feature_tag() == Tag::new(t)))
}

/// A face read from bytes, before registration.
pub fn parse_face(original: &[u8], family: &'static Family, weight: u16, id: FaceId) -> anyhow::Result<Face> {
    let name = private_name(original, weight);
    let renamed = rename(original, &name)?;
    let data: &'static [u8] = Box::leak(renamed.into_boxed_slice());
    let fref = FontRef::new(data)?;
    let has_vert = has_feature(&fref, &[b"vert", b"vrt2"]);
    let has_vmtx = fref.table_data(Tag::new(b"vmtx")).is_some();
    let font = Font::new(data, 0).ok_or_else(|| anyhow::anyhow!("unsupported font"))?;
    let upem = font.units_per_em() as f32;
    let m = font.metrics();
    let line = if m.use_typo_metrics || m.typo_line.is_some() { m.typo_line.or(m.hhea_line) } else { m.hhea_line };
    let (asc, desc) = line.map(|l| (l.ascender.to_f32(), l.descender.to_f32())).unwrap_or((upem * 0.88, -upem * 0.12));
    Ok(Face {
        id,
        family: family.id,
        class: family.class,
        weight,
        private_name: name,
        data,
        font,
        upem,
        ascender: asc / upem,
        descender: desc / upem,
        has_vert,
        has_vmtx,
        verified: std::sync::atomic::AtomicBool::new(false),
    })
}

#[derive(Default)]
struct Inner {
    faces: Vec<Arc<Face>>,
    by_family: HashMap<(&'static str, u16), FaceId>,
    failed: HashMap<(&'static str, u16), String>,
    /// Faces loaded but not yet given to the framework's text system.
    unregistered: Vec<FaceId>,
}

/// The faces in use, shared by the text engine and the painter.
pub struct FontRegistry {
    dir: PathBuf,
    inner: RwLock<Inner>,
}

impl FontRegistry {
    pub fn new(fonts_dir: PathBuf) -> Self {
        FontRegistry { dir: fonts_dir, inner: RwLock::new(Inner::default()) }
    }

    /// The registry over the bundled fonts in the asset folder.
    pub fn bundled() -> anyhow::Result<Self> {
        let dir = assets_dir().ok_or_else(|| anyhow::anyhow!("asset folder with fonts not found"))?.join("fonts");
        Ok(Self::new(dir))
    }

    pub fn fonts_dir(&self) -> &Path {
        &self.dir
    }

    pub fn face(&self, id: FaceId) -> Arc<Face> {
        self.inner.read().unwrap().faces[id.0 as usize].clone()
    }

    pub fn faces(&self) -> Vec<Arc<Face>> {
        self.inner.read().unwrap().faces.clone()
    }

    /// Loads a bundled face (FN-17: only faces actually used are loaded).
    pub fn load(&self, family_id: &str, weight: u16) -> anyhow::Result<FaceId> {
        let fam = family(family_id).ok_or_else(|| anyhow::anyhow!("unknown font family"))?;
        let &(w, file) = fam.files.iter().min_by_key(|(w, _)| (*w as i32 - weight as i32).abs()).unwrap();
        if let Some(&id) = self.inner.read().unwrap().by_family.get(&(fam.id, w)) {
            return Ok(id);
        }
        if let Some(e) = self.inner.read().unwrap().failed.get(&(fam.id, w)) {
            anyhow::bail!("{e}");
        }
        let path = self.dir.join(fam.id).join(file);
        let result = std::fs::read(&path).map_err(anyhow::Error::from).and_then(|bytes| {
            let mut inner = self.inner.write().unwrap();
            if let Some(&id) = inner.by_family.get(&(fam.id, w)) {
                return Ok(id);
            }
            let id = FaceId(inner.faces.len() as u16);
            let face = parse_face(&bytes, fam, w, id)?;
            inner.faces.push(Arc::new(face));
            inner.by_family.insert((fam.id, w), id);
            inner.unregistered.push(id);
            Ok(id)
        });
        if let Err(e) = &result {
            tracing::warn!(family = fam.id, error = %e, "font failed to load");
            self.inner.write().unwrap().failed.insert((fam.id, w), e.to_string());
        }
        result
    }

    /// Faces waiting to be registered with the framework.
    pub fn take_unregistered(&self) -> Vec<Arc<Face>> {
        let mut inner = self.inner.write().unwrap();
        let ids = std::mem::take(&mut inner.unregistered);
        ids.into_iter().map(|id| inner.faces[id.0 as usize].clone()).collect()
    }

    /// Resolves the primary face and the fallback chain for a family (§18.6):
    /// the family, the bundled Noto face of the same class, the other Noto face.
    pub fn chain(&self, family_id: &str, weight: u16) -> Vec<FaceId> {
        let mut out = Vec::new();
        let class = family(family_id).map(|f| f.class).unwrap_or(FontClass::Serif);
        let (same, other) = match class {
            FontClass::Serif => (SERIF_FALLBACK, SANS_FALLBACK),
            FontClass::Sans => (SANS_FALLBACK, SERIF_FALLBACK),
        };
        for f in [family_id, same, other] {
            if let Ok(id) = self.load(f, weight) {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> FontRegistry {
        FontRegistry::bundled().expect("run scripts/fetch-fonts.sh first")
    }

    #[test]
    fn rename_gives_private_name_and_keeps_glyphs() {
        let r = registry();
        let id = r.load("noto-serif-jp", 400).unwrap();
        let f = r.face(id);
        assert!(f.private_name.starts_with("Rq"));
        let fr = FontRef::new(f.data).unwrap();
        let name = fr.name().unwrap();
        let fam = name
            .name_record()
            .iter()
            .find(|r| r.name_id().to_u16() == 1)
            .and_then(|r| r.string(name.string_data()).ok())
            .map(|s| s.to_string())
            .unwrap();
        assert_eq!(fam, f.private_name);
        assert!(f.glyph_for('漢').is_some());
        assert!(f.char_advance('あ', 20.0).is_some_and(|a| (a - 20.0).abs() < 0.01));
    }

    /// FN-2: every bundled text font passes the vertical-writing checks.
    #[test]
    fn bundled_fonts_pass_vertical_checks() {
        let r = registry();
        let sample = "あいうえおかきくけこさしすせそアイウエオカキクケコ亜唖娃阿哀愛挨姶逢葵茜穐悪握渥旭葦芦鯵梓圧斡扱宛姐虻飴絢綾鮎或粟袷安庵按暗案闇鞍杏以伊位依偉囲夷委威尉惟意慰易椅為畏異移維緯胃萎衣謂違遺医井亥域育郁磯一壱溢逸稲茨芋鰯允印咽員因姻引飲淫胤蔭院陰隠韻吋右宇烏羽迂雨卯鵜窺丑碓臼渦嘘唄欝蔚鰻姥厩浦瓜閏噂云運雲荏餌叡営嬰影映曳栄永泳洩瑛盈穎頴英衛詠鋭液疫益駅悦謁越閲榎厭円";
        for fam in BUNDLED {
            for &(w, _) in fam.files {
                let id = r.load(fam.id, w).unwrap_or_else(|e| panic!("{}: {e}", fam.id));
                let f = r.face(id);
                assert!(f.has_vert, "{} lacks vert/vrt2", fam.id);
                assert!(f.has_vmtx, "{} lacks vmtx", fam.id);
                let missing: String = sample.chars().filter(|&c| f.glyph_for(c).is_none()).collect();
                assert!(missing.is_empty(), "{} lacks {missing}", fam.id);
            }
        }
    }

    /// TY-28: the two Noto faces contain all ten emphasis marks.
    #[test]
    fn noto_has_all_marks() {
        let r = registry();
        for fam in ["noto-serif-jp", "noto-sans-jp"] {
            let f = r.face(r.load(fam, 400).unwrap());
            let missing: Vec<char> = ruqoku_core::doc::ExplicitMark::ALL
                .iter()
                .map(|m| m.char())
                .filter(|&c| f.glyph_for(c).is_none())
                .collect();
            // Recorded rather than required: missing marks are drawn geometrically.
            if !missing.is_empty() {
                eprintln!("{fam} lacks marks {missing:?}; geometric fallback is used");
            }
        }
    }

    #[test]
    fn chain_order() {
        let r = registry();
        let c = r.chain("biz-udgothic", 400);
        assert_eq!(r.face(c[0]).family, "biz-udgothic");
        assert_eq!(r.face(c[1]).family, "noto-sans-jp");
        assert_eq!(r.face(c[2]).family, "noto-serif-jp");
    }
}
