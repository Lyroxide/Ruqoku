//! The font registry (§18, AR-10): the families the editor can use, the
//! faces loaded from them, and the fallback chain (§18.6).
//!
//! A [`Family`] lists faces in font files. The bundled families come from
//! the asset folder; imported and system families are added and removed
//! while the application runs (§18.3, §18.4). A face is loaded when a chain
//! first needs it (FN-17): extracted from its collection, given a private
//! name and kept under a [`FaceId`] that is never reused. Removing a family
//! takes it out of every later chain, while layouts that still name its
//! faces keep working, and so do the caches keyed by face.

mod face;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use ruqoku_core::font::FamilyId;
use ruqoku_core::project::WritingMode;

use face::ContentKey;
pub use face::{Face, FaceInfo, faces_in, is_ignorable};

/// A loaded face. Ids are never reused, so caches may key on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub u32);

/// Mincho or Gothic, for the fallback chain (§18.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontClass {
    Serif,
    Sans,
}

/// Why a family or a face cannot be used, to show beside the font (FN-6, FN-15).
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
    #[error("not a font file, or no face at that index")]
    NotAFont,
    #[error("the font has no glyph outlines")]
    NoOutlines,
    #[error("the font cannot be rewritten ({0})")]
    Rewrite(String),
}

/// One face of a family: a face in a font file (§18.3, FN-14).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FaceSource {
    pub path: PathBuf,
    /// Its place in a collection file; 0 in a single-face file.
    pub index: u32,
    /// The weight the face is chosen by.
    pub weight: u16,
}

impl FaceSource {
    fn key(&self) -> (PathBuf, u32) {
        (self.path.clone(), self.index)
    }
}

/// A family the editor can use (§18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    pub id: FamilyId,
    /// The name font menus show.
    pub name: String,
    /// For the fallback chain (§18.6).
    pub class: FontClass,
    pub faces: Vec<FaceSource>,
}

impl Family {
    /// The face closest to `weight`.
    fn nearest(&self, weight: u16) -> Option<&FaceSource> {
        self.faces.iter().min_by_key(|f| f.weight.abs_diff(weight))
    }
}

/// A family that ships with the application (§18.2).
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
                .map(|&(weight, file)| FaceSource { path: dir.join(self.id).join(file), index: 0, weight })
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

/// The bundled faces every chain falls back to (§18.6).
const SERIF_FALLBACK: &str = "noto-serif-jp";
const SANS_FALLBACK: &str = "noto-sans-jp";

/// Finds the application's asset folder.
pub fn assets_dir() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("RUQOKU_ASSETS") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("assets"));
        candidates.push(dir.join("../Resources/assets"));
        candidates.push(dir.join("../share/ruqoku/assets"));
        candidates.push(dir.join("../../assets"));
        candidates.push(dir.join("../../../assets"));
    }
    candidates.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")));
    candidates.into_iter().find(|p| p.join("fonts").is_dir())
}

#[derive(Default)]
struct Inner {
    /// The bundled families in the order of §18.2, then the others in the order added.
    families: Vec<Family>,
    faces: HashMap<FaceId, Arc<Face>>,
    /// Loaded faces by file content and index, so a face is loaded once
    /// however many paths lead to it.
    by_content: HashMap<ContentKey, FaceId>,
    /// What each (path, index) of the current families loaded as, failures included.
    sources: HashMap<(PathBuf, u32), Result<FaceId, FontError>>,
    /// Faces loaded but not yet given to the framework's text system.
    unregistered: Vec<FaceId>,
}

impl Inner {
    fn family(&self, id: &FamilyId) -> Option<&Family> {
        self.families.iter().find(|f| &f.id == id)
    }

    /// Forgets what a family's sources loaded as, so the files are read
    /// again next time. Unchanged files lead back to the faces already loaded.
    fn forget(&mut self, family: &Family) {
        for s in &family.faces {
            self.sources.remove(&s.key());
        }
    }
}

/// The families and faces in use, shared by the text engine and the painter.
pub struct FontRegistry {
    next_face: AtomicU32,
    inner: RwLock<Inner>,
}

impl FontRegistry {
    /// A registry holding the bundled families, whose files are in
    /// `bundled_dir` (the asset folder's `fonts`).
    pub fn new(bundled_dir: PathBuf) -> Self {
        let families = BUNDLED.iter().map(|b| b.family(&bundled_dir)).collect();
        FontRegistry { next_face: AtomicU32::new(0), inner: RwLock::new(Inner { families, ..Inner::default() }) }
    }

    /// The registry over the bundled fonts in the asset folder, if the folder can be found.
    pub fn bundled() -> Option<Self> {
        assets_dir().map(|d| Self::new(d.join("fonts")))
    }

    fn read(&self) -> RwLockReadGuard<'_, Inner> {
        self.inner.read().unwrap()
    }

    fn write(&self) -> RwLockWriteGuard<'_, Inner> {
        self.inner.write().unwrap()
    }

    /// Every family: the bundled ones first (§18.2), then the others in the order added.
    pub fn families(&self) -> Vec<Family> {
        self.read().families.clone()
    }

    pub fn family(&self, id: &FamilyId) -> Option<Family> {
        self.read().family(id).cloned()
    }

    /// Adds an imported or system family, or replaces the family with its
    /// id and returns that one. Faces load when a chain first needs them
    /// (FN-7, FN-17).
    pub fn add_family(&self, family: Family) -> Result<Option<Family>, FontError> {
        if matches!(family.id, FamilyId::Bundled(_)) {
            return Err(FontError::Bundled);
        }
        if family.faces.is_empty() {
            return Err(FontError::NoFaces);
        }
        let mut inner = self.write();
        // Its files may have changed since they were last read.
        inner.forget(&family);
        Ok(match inner.families.iter().position(|f| f.id == family.id) {
            Some(i) => {
                let old = std::mem::replace(&mut inner.families[i], family);
                inner.forget(&old);
                Some(old)
            }
            None => {
                inner.families.push(family);
                None
            }
        })
    }

    /// Removes an imported or system family (FN-5). Chains stop using it;
    /// its loaded faces stay valid for the layouts that still name them.
    pub fn remove_family(&self, id: &FamilyId) -> Result<Family, FontError> {
        if matches!(id, FamilyId::Bundled(_)) {
            return Err(FontError::Bundled);
        }
        let mut inner = self.write();
        let i = inner.families.iter().position(|f| &f.id == id).ok_or(FontError::UnknownFamily)?;
        let old = inner.families.remove(i);
        inner.forget(&old);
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

    /// Loads the face of a family closest to `weight`, reading its file the
    /// first time only (FN-17). A failure is remembered too, until the
    /// family is added again.
    pub fn load(&self, family: &FamilyId, weight: u16) -> Result<FaceId, FontError> {
        let source = {
            let inner = self.read();
            let source = inner.family(family).and_then(|f| f.nearest(weight)).ok_or(FontError::UnknownFamily)?;
            if let Some(r) = inner.sources.get(&source.key()) {
                return r.clone();
            }
            source.clone()
        };
        let result = self.load_source(family, &source);
        if let Err(e) = &result {
            tracing::warn!(%family, path = %source.path.display(), error = %e, "font failed to load");
        }
        let mut inner = self.write();
        // Only while the family still lists the source: it may have been removed meanwhile.
        if inner.family(family).is_some_and(|f| f.faces.contains(&source)) {
            inner.sources.insert(source.key(), result.clone());
        }
        result
    }

    fn load_source(&self, family: &FamilyId, source: &FaceSource) -> Result<FaceId, FontError> {
        let file = std::fs::read(&source.path).map_err(|e| FontError::Unreadable(e.kind()))?;
        let key = ContentKey::of(&file, source.index);
        if let Some(&id) = self.read().by_content.get(&key) {
            return Ok(id);
        }
        // Parsed without the lock held; a number lost to a failure or a race is skipped.
        let id = FaceId(self.next_face.fetch_add(1, Ordering::Relaxed));
        let face = Face::parse(&file, key, id, family.clone())?;
        let mut inner = self.write();
        if let Some(&id) = inner.by_content.get(&key) {
            return Ok(id);
        }
        inner.faces.insert(id, Arc::new(face));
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

    /// The primary face and the fallback chain for a family (§18.6): the
    /// family's face, the bundled Noto face of its class, then the other
    /// Noto face. A family that is missing or cannot be loaded is replaced
    /// by the default for the writing mode (FN-5, FN-16).
    pub fn chain(&self, family: &FamilyId, mode: WritingMode, weight: u16) -> Vec<FaceId> {
        let default = FamilyId::default_for(mode);
        let primary = [family, &default].into_iter().find_map(|f| Some((f, self.load(f, weight).ok()?)));
        let class = primary.and_then(|(f, _)| self.read().family(f).map(|f| f.class)).unwrap_or(FontClass::Serif);
        let (same, other) = match class {
            FontClass::Serif => (SERIF_FALLBACK, SANS_FALLBACK),
            FontClass::Sans => (SANS_FALLBACK, SERIF_FALLBACK),
        };
        let mut out: Vec<FaceId> = primary.map(|(_, id)| id).into_iter().collect();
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
