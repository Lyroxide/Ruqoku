//! The font registry: the families the editor can use, the
//! faces loaded from them, and the fallback chain.
//!
//! A [`Family`] lists faces in font files. The bundled families come from
//! the asset folder; imported and system families are added and removed
//! while the application runs. A face is loaded when a chain
//! first needs it: extracted from its collection,
//! pinned to its named instance if variable, given a private name,
//! and kept under a [`FaceId`] that is never reused. Removing a family takes
//! it out of every later chain, while layouts that still name its faces keep
//! working, and so do the caches keyed by face.

mod face;
mod imported;
mod jis;
mod mmap;
mod outline;
mod system;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};

use ruqoku_core::font::FamilyId;

use face::{ContentKey, resolve_named_instance};
use mmap::BundledAsset;
pub use mmap::MappedFile;

pub use face::{
    Face, FaceInfo, FontIssue, FontValidation, IssueSeverity, NamedInstanceInfo, faces_in, faces_in_file, is_ignorable,
    validate_face, validate_file_face,
};
pub use imported::{ImportedFaceSummary, import_font_file, remove_imported_family, scan_imported_fonts};
pub use system::{SystemFontCatalogue, SystemFontEntry, SystemFontFamily, SystemFontScanner, is_font_extension};

/// A loaded face. Ids are never reused, so caches may key on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub u32);

/// Mincho or Gothic, for the fallback chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontClass {
    Serif,
    Sans,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FontError {
    #[error("no such font family")]
    UnknownFamily,
    #[error("bundled families cannot be added or removed")]
    Bundled,
    #[error("the family has no faces")]
    NoFaces,
    #[error("the font file cannot be read ({0})")]
    Unreadable(std::io::ErrorKind),
    #[error("cannot write to the imported fonts folder ({0})")]
    Unwritable(std::io::ErrorKind),
    #[error("cannot read imported.toml")]
    ImportManifest,
    #[error("not a font file, or no face at that index")]
    NotAFont,
    #[error("the font has no glyph outlines")]
    NoOutlines,
    #[error("the font cannot be rewritten ({0})")]
    Rewrite(String),
}

#[derive(PartialEq, Eq, Hash)]
enum Instance {
    Index(u32),
    Style(String),
    Weight(u16),
}

type SourceKey = (PathBuf, u32, Instance);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FaceSource {
    pub path: PathBuf,
    /// Its place in a collection file; 0 in a single-face file.
    pub index: u32,
    pub weight: u16,
    /// Style name (e.g. "Regular", "Bold"), used when matching a requested style.
    pub style: String,
    /// Named instance index in a variable font's `fvar` table, if pinned to one.
    pub named_instance: Option<u32>,
}

impl FaceSource {
    pub fn static_face(path: PathBuf, index: u32, weight: u16) -> Self {
        FaceSource {
            path,
            index,
            weight,
            style: if weight == 700 { "Bold".into() } else { "Regular".into() },
            named_instance: None,
        }
    }

    fn key(&self, requested_style: Option<&str>) -> SourceKey {
        let style = requested_style.unwrap_or(&self.style).trim();
        let instance = match self.named_instance {
            Some(i) => Instance::Index(i),
            None if style.is_empty() => Instance::Weight(self.weight),
            None => Instance::Style(style.to_ascii_lowercase()),
        };
        (self.path.clone(), self.index, instance)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    pub id: FamilyId,
    /// The name font menus show.
    pub name: String,
    pub class: FontClass,
    pub faces: Vec<FaceSource>,
}

impl Family {
    fn nearest(&self, weight: u16) -> Option<&FaceSource> {
        self.faces.iter().min_by_key(|f| {
            (f.weight.abs_diff(weight), system::is_slanted(&f.style), !f.style.eq_ignore_ascii_case("Regular"))
        })
    }

    fn select(&self, style: Option<&str>, weight: u16) -> Option<&FaceSource> {
        if let Some(style) = style.map(str::trim).filter(|s| !s.is_empty())
            && let Some(found) = self.faces.iter().find(|f| f.style.eq_ignore_ascii_case(style))
        {
            return Some(found);
        }
        self.nearest(weight)
    }
}

#[derive(Debug)]
pub struct BundledFamily {
    pub id: &'static str,
    pub name: &'static str,
    pub class: FontClass,
    /// (weight, file name within `fonts/<id>/`).
    pub files: &'static [(u16, &'static str)],
}

impl BundledFamily {
    fn family(&self, dir: &Path) -> Family {
        Family {
            id: FamilyId::Bundled(self.id.into()),
            name: self.name.into(),
            class: self.class,
            faces: self
                .files
                .iter()
                .map(|&(weight, file)| FaceSource::static_face(dir.join(self.id).join(file), 0, weight))
                .collect(),
        }
    }
}

pub const BUNDLED: &[BundledFamily] = &[
    BundledFamily {
        id: "noto-serif-jp",
        name: "Noto Serif JP",
        class: FontClass::Serif,
        files: &[(400, "NotoSerifJP-Regular.otf"), (700, "NotoSerifJP-Bold.otf")],
    },
    BundledFamily {
        id: "noto-sans-jp",
        name: "Noto Sans JP",
        class: FontClass::Sans,
        files: &[(400, "NotoSansJP-Regular.otf"), (700, "NotoSansJP-Bold.otf")],
    },
    BundledFamily {
        id: "shippori-mincho",
        name: "Shippori Mincho",
        class: FontClass::Serif,
        files: &[(400, "ShipporiMincho-Regular.ttf")],
    },
    BundledFamily {
        id: "zen-old-mincho",
        name: "Zen Old Mincho",
        class: FontClass::Serif,
        files: &[(400, "ZenOldMincho-Regular.ttf")],
    },
    BundledFamily {
        id: "biz-udmincho",
        name: "BIZ UDMincho",
        class: FontClass::Serif,
        files: &[(400, "BIZUDMincho-Regular.ttf")],
    },
    BundledFamily {
        id: "biz-udgothic",
        name: "BIZ UDGothic",
        class: FontClass::Sans,
        files: &[(400, "BIZUDGothic-Regular.ttf")],
    },
    BundledFamily {
        id: "zen-maru-gothic",
        name: "Zen Maru Gothic",
        class: FontClass::Sans,
        files: &[(400, "ZenMaruGothic-Regular.ttf")],
    },
    BundledFamily { id: "klee-one", name: "Klee One", class: FontClass::Serif, files: &[(400, "KleeOne-Regular.ttf")] },
];

const SERIF_FALLBACK: &str = "noto-serif-jp";
const SANS_FALLBACK: &str = "noto-sans-jp";

/// A bitmap face for the platform renderer, not a manuscript outline face.
#[cfg(target_os = "linux")]
pub const EMOJI_FILE: &str = "fonts/noto-color-emoji/NotoColorEmoji.ttf";

/// A bundled face with its OS/2 `USE_TYPO_METRICS` flag set, so text engines
/// take its line box from the typographic metrics instead of `hhea`. In the
/// bundled Japanese faces the typographic box is the ideographic em box (880
/// above the baseline, 120 below), while `hhea` reaches 1160 above and 288
/// below, a box whose middle is 56 units above the kanji's. Text centred in a
/// row by its line box would then hang about a pixel below the icons beside
/// it. A face without an OS/2 table comes back unchanged.
pub fn with_typo_line_metrics(path: &Path) -> std::io::Result<MappedFile> {
    MappedFile::bundled_with_tables(path, |font| Some([typo_os2(font)?])).map_or_else(|| MappedFile::open(path), Ok)
}

fn typo_os2(font: &[u8]) -> Option<(Tag, Vec<u8>)> {
    const FS_SELECTION: std::ops::Range<usize> = 62..64;
    const USE_TYPO_METRICS: u16 = 1 << 7;
    let tag = Tag::new(b"OS/2");
    let mut os2 = FontRef::new(font).ok()?.table_data(tag)?.as_bytes().to_vec();
    let field = os2.get_mut(FS_SELECTION)?;
    let flags = u16::from_be_bytes([field[0], field[1]]) | USE_TYPO_METRICS;
    field.copy_from_slice(&flags.to_be_bytes());
    Some((tag, os2))
}

pub const LATIN_FAMILY: &str = "Ruqoku UI Latin";

/// A bundled face with only its Latin letters, figures and punctuation left to
/// be found, named [`LATIN_FAMILY`], its line box as in
/// [`with_typo_line_metrics`]. Set before a Japanese face whose Latin is all
/// one width, it lends its own and leaves every other character to that one.
pub fn latin_face(path: &Path) -> Option<MappedFile> {
    use write_fonts::dump_table;
    use write_fonts::tables::cmap::Cmap;
    MappedFile::bundled_with_tables(path, |font| {
        let map = FontRef::new(font).ok()?.cmap().ok()?;
        let latin = ('\u{20}'..='\u{7e}').chain('\u{a0}'..='\u{17f}').chain('\u{2010}'..='\u{203a}');
        let kept: Vec<_> = latin.filter_map(|c| map.map_codepoint(c).map(|glyph| (c, glyph))).collect();
        let name = dump_table(&face::private_name_table(LATIN_FAMILY)).ok()?;
        let cmap = dump_table(&Cmap::from_mappings(kept).ok()?).ok()?;
        Some([(Tag::new(b"name"), name), (Tag::new(b"cmap"), cmap), typo_os2(font)?])
    })
}

pub fn assets_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RUQOKU_ASSETS") {
        let path = PathBuf::from(p);
        return path.join("fonts").is_dir().then_some(path);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for rel in ["assets", "../Resources/assets", "../share/ruqoku/assets"] {
        let path = dir.join(rel);
        if path.join("fonts").is_dir() {
            return Some(path);
        }
    }
    // Cargo's app, test and benchmark binaries live at different depths.
    // An installed binary must never go looking in the builder's home.
    let target = dir.ancestors().find(|p| p.file_name().is_some_and(|f| f == "target"))?;
    let path = target.parent()?.join("assets");
    path.join("fonts").is_dir().then_some(path)
}

#[derive(Default)]
struct Inner {
    families: Vec<Family>,
    faces: HashMap<FaceId, Arc<Face>>,
    by_content: HashMap<ContentKey, FaceId>,
    sources: HashMap<SourceKey, Result<FaceId, FontError>>,
    unregistered: Vec<FaceId>,
    ascii: HashMap<FaceId, FaceId>,
}

impl Inner {
    fn family(&self, id: &FamilyId) -> Option<&Family> {
        self.families.iter().find(|f| &f.id == id)
    }

    fn invalidate_source_cache(&mut self, family: &Family) {
        self.sources.retain(|(path, index, ..), _| !family.faces.iter().any(|s| s.path == *path && s.index == *index));
    }
}

pub struct FontRegistry {
    inner: RwLock<Inner>,
}

impl FontRegistry {
    /// A registry holding the bundled families, whose files are in
    /// `bundled_dir` (the asset folder's `fonts`).
    pub fn new(bundled_dir: PathBuf) -> Self {
        let families = BUNDLED.iter().map(|b| b.family(&bundled_dir)).collect();
        FontRegistry { inner: RwLock::new(Inner { families, ..Inner::default() }) }
    }

    /// The registry over the bundled fonts in the asset folder, if the folder can be found.
    pub fn bundled() -> Option<Self> {
        let dir = assets_dir()?.join("fonts");
        BUNDLED.iter().all(|f| f.files.iter().all(|(_, name)| dir.join(f.id).join(name).is_file()))
            .then(|| Self::new(dir))
    }

    fn read(&self) -> RwLockReadGuard<'_, Inner> {
        self.inner.read().unwrap()
    }

    fn write(&self) -> RwLockWriteGuard<'_, Inner> {
        self.inner.write().unwrap()
    }

    /// Every family: the bundled ones first, then the others in the order added.
    pub fn families(&self) -> Vec<Family> {
        self.read().families.clone()
    }

    pub fn family(&self, id: &FamilyId) -> Option<Family> {
        self.read().family(id).cloned()
    }

    /// Adds or replaces a non-bundled family. Existing layouts keep their loaded faces.
    pub fn add_family(&self, family: Family) -> Result<(), FontError> {
        if matches!(family.id, FamilyId::Bundled(_)) {
            return Err(FontError::Bundled);
        }
        if family.faces.is_empty() {
            return Err(FontError::NoFaces);
        }
        let mut inner = self.write();
        inner.invalidate_source_cache(&family);
        if let Some(i) = inner.families.iter().position(|f| f.id == family.id) {
            let old = std::mem::replace(&mut inner.families[i], family);
            inner.invalidate_source_cache(&old);
        } else {
            inner.families.push(family);
        }
        Ok(())
    }

    /// Removes an imported or system family. Chains stop using it;
    /// its loaded faces stay valid for the layouts that still name them.
    pub fn remove_family(&self, id: &FamilyId) -> Result<Family, FontError> {
        if matches!(id, FamilyId::Bundled(_)) {
            return Err(FontError::Bundled);
        }
        let mut inner = self.write();
        let i = inner.families.iter().position(|f| &f.id == id).ok_or(FontError::UnknownFamily)?;
        let old = inner.families.remove(i);
        inner.invalidate_source_cache(&old);
        Ok(old)
    }

    /// A loaded face. Face ids come only from this registry and stay valid
    /// for as long as it lives.
    pub fn face(&self, id: FaceId) -> Arc<Face> {
        self.read().faces.get(&id).cloned().expect("face ids come from this registry")
    }

    pub fn faces(&self) -> Vec<Arc<Face>> {
        self.read().faces.values().cloned().collect()
    }

    /// Loads the family's named style, or its face closest to `weight`.
    /// Failures are cached too, until the family is added again.
    pub fn load(&self, family: &FamilyId, weight: u16) -> Result<FaceId, FontError> {
        let style = family.system_family().and_then(|(_, style)| style);
        self.load_style(family, style, weight)
    }

    /// Loads the face of a family matching `style` if given, else closest to
    /// `weight`.
    pub fn load_style(&self, family: &FamilyId, style: Option<&str>, weight: u16) -> Result<FaceId, FontError> {
        let (source, cache_key) = {
            let inner = self.read();
            let source =
                inner.family(family).and_then(|f| f.select(style, weight)).ok_or(FontError::UnknownFamily)?;
            let cache_key = source.key(style);
            if let Some(r) = inner.sources.get(&cache_key) {
                return r.clone();
            }
            (source.clone(), cache_key)
        };
        let result = self.load_source(family, &cache_key);
        if let Err(e) = &result {
            tracing::warn!(%family, path = %source.path.display(), error = %e, "font failed to load");
        }
        let mut inner = self.write();
        if inner.family(family).is_some_and(|f| f.faces.contains(&source)) {
            inner.sources.insert(cache_key, result.clone());
        }
        result
    }

    fn load_source(&self, family: &FamilyId, (path, index, choice): &SourceKey) -> Result<FaceId, FontError> {
        let asset = if matches!(family, FamilyId::Bundled(_)) { BundledAsset::open(path) } else { None };
        let mapped = asset
            .as_ref()
            .and_then(BundledAsset::original)
            .map_or_else(|| MappedFile::open(path), Ok)
            .map_err(|e| FontError::Unreadable(e.kind()))?;
        let fref = FontRef::from_index(&mapped, *index).map_err(|_| FontError::NotAFont)?;
        let key = ContentKey::of(&mapped, *index, resolve_named_instance(&fref, choice));
        if let Some(&id) = self.read().by_content.get(&key) {
            return Ok(id);
        }
        let parsed = Face::parse(&mapped, asset.as_ref(), key, family.clone())?;
        let mut inner = self.write();
        if let Some(&id) = inner.by_content.get(&key) {
            return Ok(id);
        }
        let id = FaceId(inner.faces.len() as u32);
        inner.faces.insert(id, Arc::new(parsed(id)));
        inner.by_content.insert(key, id);
        inner.unregistered.push(id);
        Ok(id)
    }

    /// Faces waiting to be registered with the framework.
    pub fn take_unregistered(&self) -> Vec<Arc<Face>> {
        let mut inner = self.write();
        let ids = std::mem::take(&mut inner.unregistered);
        ids.into_iter().map(|id| inner.faces[&id].clone()).collect()
    }

    /// The face of a family closest to `weight`, for its ASCII alone: set before
    /// a face whose own is all one width, it leaves it every other character.
    pub fn load_ascii(&self, family: &FamilyId, weight: u16) -> Result<FaceId, FontError> {
        let whole = self.load(family, weight)?;
        if let Some(&id) = self.read().ascii.get(&whole) {
            return Ok(id);
        }
        let mut inner = self.write();
        if let Some(&id) = inner.ascii.get(&whole) {
            return Ok(id);
        }
        let id = FaceId(inner.faces.len() as u32);
        let face = inner.faces[&whole].ascii(id);
        inner.faces.insert(id, Arc::new(face));
        inner.ascii.insert(whole, id);
        inner.unregistered.push(id);
        Ok(id)
    }

    /// The selected face, then bundled Noto of the same class and the other Noto face.
    /// A missing or unreadable family starts with the default instead.
    pub fn chain(&self, family: &FamilyId, weight: u16) -> Vec<FaceId> {
        let primary = self.load(family, weight).ok();
        let class = primary.and_then(|_| self.read().family(family).map(|f| f.class)).unwrap_or(FontClass::Serif);
        let (same, other) = match class {
            FontClass::Serif => (SERIF_FALLBACK, SANS_FALLBACK),
            FontClass::Sans => (SANS_FALLBACK, SERIF_FALLBACK),
        };
        let mut out: Vec<FaceId> = primary.into_iter().collect();
        for f in [same, other] {
            if let Ok(id) = self.load(&FamilyId::Bundled(f.into()), weight)
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
        out
    }
}
