//! Imported font storage, startup scanning, import and removal.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use read_fonts::FileRef;
use serde::{Deserialize, Serialize};

use ruqoku_core::font::FamilyId;

use super::face::{FontValidation, face_info_of, validate_font_ref};
use super::mmap::MappedFile;
use super::system::is_font_extension;
use super::{FaceSource, Family, FontClass, FontError, FontRegistry};

const MANIFEST_FILE: &str = "imported.toml";

/// Summary of an imported family returned by [`import_font_file`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedFaceSummary {
    pub family: String,
    pub validation: FontValidation,
}

/// The faces imported from one file in the imported fonts folder.
#[derive(Clone, Debug, PartialEq, Eq)]
enum FaceSelection {
    All,
    Only(BTreeSet<u32>),
}

impl FaceSelection {
    /// No faces: nothing imported yet from a file just copied in, or a file
    /// whose families were removed but which could not be deleted yet.
    const NONE: FaceSelection = FaceSelection::Only(BTreeSet::new());

    fn contains(&self, index: u32) -> bool {
        match self {
            FaceSelection::All => true,
            FaceSelection::Only(indices) => indices.contains(&index),
        }
    }

    /// This selection with the faces `more` added, out of the `total` in the file.
    fn with(self, more: &BTreeSet<u32>, total: u32) -> Self {
        match self {
            FaceSelection::All => FaceSelection::All,
            FaceSelection::Only(mut indices) => {
                indices.extend(more);
                if indices.len() >= total as usize { FaceSelection::All } else { FaceSelection::Only(indices) }
            }
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ImportedManifest {
    /// The face indices imported from each collection file that was not
    /// imported whole. Read it through [`Self::selection`]: a file it does
    /// not list was imported whole, and a file listed with no faces is one
    /// a removal could not delete.
    files: BTreeMap<String, Vec<u32>>,
    // A variable font can share one face index across several styles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    preferred: Vec<String>,
}

impl ImportedManifest {
    fn selection(&self, file: &str) -> FaceSelection {
        self.files
            .get(file)
            .map_or(FaceSelection::All, |indices| FaceSelection::Only(indices.iter().copied().collect()))
    }

    fn set_selection(&mut self, file: &str, selection: FaceSelection) {
        match selection {
            FaceSelection::All => self.files.remove(file),
            FaceSelection::Only(indices) => self.files.insert(file.to_string(), indices.into_iter().collect()),
        };
    }

    fn load(dir: &Path) -> Result<Self, FontError> {
        let text = match std::fs::read_to_string(dir.join(MANIFEST_FILE)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => return Err(FontError::ImportManifest),
        };
        let manifest: Self = toml::from_str(&text).map_err(|_| FontError::ImportManifest)?;
        if manifest.files.keys().any(|name| {
            let path = Path::new(name);
            path.file_name().and_then(|s| s.to_str()) != Some(name) || !is_font_extension(path)
        }) {
            return Err(FontError::ImportManifest);
        }
        Ok(manifest)
    }

    fn save(&self, dir: &Path) -> Result<(), FontError> {
        let path = dir.join(MANIFEST_FILE);
        if self.files.is_empty() && self.preferred.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(FontError::Unwritable(e.kind())),
                _ => Ok(()),
            };
        }
        let text = toml::to_string_pretty(self).map_err(|e| FontError::Rewrite(e.to_string()))?;
        ruqoku_core::fsx::write_atomic(&path, text.as_bytes()).map_err(|e| FontError::Unwritable(e.kind()))
    }
}

/// Scans `dir` (`paths::fonts_dir()`) at startup, registers every valid
/// imported family in `registry`, and returns the paths of any unreadable or
/// invalid font files so the UI can notify the writer without blocking startup.
pub fn scan_imported_fonts(dir: &Path, registry: &FontRegistry) -> Vec<PathBuf> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(_) => return vec![dir.to_path_buf()],
    };
    let mut problems = Vec::new();
    let manifest = match ImportedManifest::load(dir) {
        Ok(m) => m,
        Err(error) => {
            tracing::warn!(path = %dir.display(), %error, "cannot determine which imported fonts are selected");
            return vec![dir.join(MANIFEST_FILE)];
        }
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_font_extension(p))
        .collect();
    files.sort();
    files.sort_by_key(|p| {
        manifest.preferred.iter().position(|name| p.file_name() == Some(name.as_ref())).unwrap_or(usize::MAX)
    });

    let mut grouped: BTreeMap<String, (FontClass, Vec<FaceSource>)> = BTreeMap::new();
    for path in files {
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        let selection = manifest.selection(file_name);
        if selection == FaceSelection::NONE {
            continue;
        }
        match collect_faces_from_file(&path, &selection) {
            Ok(items) => {
                for (name, class, sources, _) in items {
                    let entry = grouped.entry(name).or_insert_with(|| (class, Vec::new()));
                    for source in sources {
                        if !entry.1.iter().any(|old| same_style(old, &source)) {
                            entry.1.push(source);
                        }
                    }
                }
            }
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "skipping unreadable imported font");
                problems.push(path);
            }
        }
    }

    for (name, (class, faces)) in grouped {
        let family = Family { id: FamilyId::Imported(name.clone()), name, class, faces };
        if let Err(e) = registry.add_family(family) {
            tracing::warn!(error = %e, "failed to register imported family");
        }
    }
    problems
}

fn same_style(a: &FaceSource, b: &FaceSource) -> bool {
    a.weight == b.weight && a.style.eq_ignore_ascii_case(&b.style)
}

pub fn import_font_file(
    src: &Path,
    dir: &Path,
    selected_indices: Option<&[u32]>,
    registry: &FontRegistry,
) -> Result<Vec<ImportedFaceSummary>, FontError> {
    let mapped = MappedFile::open(src).map_err(|e| FontError::Unreadable(e.kind()))?;
    let total_faces = match FileRef::new(&mapped).map_err(|_| FontError::NotAFont)? {
        FileRef::Font(_) => 1u32,
        FileRef::Collection(c) => c.len(),
    };
    let chosen: BTreeSet<u32> = match selected_indices {
        Some(indices) if !indices.is_empty() => {
            if indices.iter().any(|&i| i >= total_faces) {
                return Err(FontError::NotAFont);
            }
            indices.iter().copied().collect()
        }
        _ => (0..total_faces).collect(),
    };
    let preview = collect_faces_from_bytes(src, &mapped, &FaceSelection::Only(chosen.clone()))?;
    std::fs::create_dir_all(dir).map_err(|e| FontError::Unwritable(e.kind()))?;
    let mut manifest = ImportedManifest::load(dir)?;
    let (dest, copied) = copy_into_fonts_dir(src, &mapped, dir)?;
    let dest_name = dest.file_name().and_then(|s| s.to_str()).expect("constructed UTF-8 file name");
    let before = if copied { FaceSelection::NONE } else { manifest.selection(dest_name) };
    manifest.set_selection(dest_name, before.with(&chosen, total_faces));

    let mut families = Vec::new();
    let mut summaries = Vec::new();
    let mut displaced = HashSet::new();
    for (name, class, mut faces, validation) in preview {
        let id = FamilyId::Imported(name.clone());
        for face in &mut faces {
            face.path = dest.clone();
        }
        if let Some(existing) = registry.family(&id) {
            for old in existing.faces {
                if old.path == dest && chosen.contains(&old.index) {
                    continue;
                }
                if old.path != dest && faces.iter().any(|new| same_style(new, &old)) {
                    displaced.insert(old.path);
                } else {
                    faces.push(old);
                }
            }
        }
        summaries.push(ImportedFaceSummary { family: name.clone(), validation });
        families.push(Family { id, name, class, faces });
    }
    if !displaced.is_empty() {
        let mut kept = registry.families();
        kept.retain(|old| !families.iter().any(|new| new.id == old.id));
        kept.extend(families.iter().cloned());
        manifest.reselect(dir, &displaced, &kept);
        if kept.iter().flat_map(|f| &f.faces).any(|f| displaced.contains(&f.path)) {
            manifest.preferred.retain(|name| name != dest_name);
            manifest.preferred.insert(0, dest_name.to_owned());
        }
    }
    if let Err(error) = manifest.save(dir) {
        if copied {
            let _ = std::fs::remove_file(&dest);
        }
        return Err(error);
    }
    for family in families {
        registry.add_family(family)?;
    }
    if !displaced.is_empty() {
        manifest.delete_unused(dir);
    }
    Ok(summaries)
}

/// Removes an imported family.
///
/// The removal takes effect in one write of `imported.toml` in `dir`, which
/// keeps only the faces other imported families use from each of the
/// family's files. If that write fails, the error is returned and the
/// family stays, in `registry` and after a restart. Otherwise the family
/// leaves `registry` and the files left with no faces are deleted. A file
/// that cannot be deleted stays listed with no faces, so it stays hidden,
/// and the next removal deletes it.
pub fn remove_imported_family(id: &FamilyId, dir: &Path, registry: &FontRegistry) -> Result<Family, FontError> {
    if !matches!(id, FamilyId::Imported(_)) {
        return Err(FontError::Bundled);
    }
    let family = registry.family(id).ok_or(FontError::UnknownFamily)?;
    let mut others = registry.families();
    others.retain(|other| other.id != *id);
    let mut manifest = ImportedManifest::load(dir)?;
    let paths = family.faces.into_iter().map(|s| s.path).collect();
    manifest.reselect(dir, &paths, &others);
    manifest.save(dir)?;
    let removed = registry.remove_family(id)?;
    manifest.delete_unused(dir);
    Ok(removed)
}

impl ImportedManifest {
    fn reselect(&mut self, dir: &Path, paths: &HashSet<PathBuf>, kept: &[Family]) {
        for path in paths {
            if path.parent() != Some(dir) {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue };
            let indices = kept
                .iter()
                .filter(|f| matches!(f.id, FamilyId::Imported(_)))
                .flat_map(|f| &f.faces)
                .filter(|s| s.path == *path)
                .map(|s| s.index)
                .collect::<BTreeSet<_>>();
            if indices.is_empty() {
                self.preferred.retain(|file| file != name);
            }
            self.set_selection(name, FaceSelection::Only(indices));
        }
    }

    fn delete_unused(&mut self, dir: &Path) {
        let count = self.files.len();
        self.files.retain(|name, faces| {
            if !faces.is_empty() {
                return true;
            }
            if let Err(e) = std::fs::remove_file(dir.join(name))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(file = %name, error = %e, "removed font could not be deleted; it stays hidden");
                return true;
            }
            false
        });
        if self.files.len() != count
            && let Err(error) = self.save(dir)
        {
            tracing::warn!(%error, "could not forget deleted font files in imported.toml");
        }
    }
}

/// Copies `src` into `dir` unless a file with the same bytes is there
/// already. Returns the file's path in `dir` and whether it was copied now.
fn copy_into_fonts_dir(src: &Path, src_bytes: &[u8], dir: &Path) -> Result<(PathBuf, bool), FontError> {
    let file_name = src.file_name().and_then(|s| s.to_str()).unwrap_or("font.ttf");
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("font");
    let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("ttf");

    let mut candidate = dir.join(file_name);
    for n in 1u32.. {
        if !candidate.exists() {
            ruqoku_core::fsx::write_atomic(&candidate, src_bytes).map_err(|e| FontError::Unwritable(e.kind()))?;
            return Ok((candidate, true));
        }
        if let Ok(existing) = MappedFile::open(&candidate)
            && &*existing == src_bytes
        {
            return Ok((candidate, false));
        }
        candidate = dir.join(format!("{stem}-{n}.{ext}"));
    }
    Err(FontError::Rewrite("could not allocate font file name".into()))
}

type CollectedFamily = (String, FontClass, Vec<FaceSource>, FontValidation);

fn collect_faces_from_file(path: &Path, selected: &FaceSelection) -> Result<Vec<CollectedFamily>, FontError> {
    let mapped = MappedFile::open(path).map_err(|e| FontError::Unreadable(e.kind()))?;
    collect_faces_from_bytes(path, &mapped, selected)
}

fn collect_faces_from_bytes(
    path: &Path,
    bytes: &[u8],
    selected: &FaceSelection,
) -> Result<Vec<CollectedFamily>, FontError> {
    let file_ref = FileRef::new(bytes).map_err(|_| FontError::NotAFont)?;
    let font_refs: Vec<(u32, read_fonts::FontRef<'_>)> = match file_ref {
        FileRef::Font(f) => vec![(0, f)],
        FileRef::Collection(c) => {
            let mut v = Vec::with_capacity(c.len() as usize);
            for idx in 0..c.len() {
                if !selected.contains(idx) {
                    continue;
                }
                let f = c.get(idx).map_err(|_| FontError::NotAFont)?;
                v.push((idx, f));
            }
            v
        }
    };
    if font_refs.is_empty() {
        return Err(FontError::NoFaces);
    }

    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, CollectedFamily> = HashMap::new();
    for (index, fref) in font_refs {
        let validation = validate_font_ref(&fref)?;
        let mut info = face_info_of(&fref, index);
        if info.family.is_empty() {
            info.family = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported Font").to_string();
        }
        let entry = map.entry(info.family.clone()).or_insert_with(|| {
            order.push(info.family.clone());
            (info.family.clone(), info.class, Vec::new(), Vec::new())
        });
        entry.2.extend(info.sources(path, &fref));
        entry.3.extend(validation);
        entry.3.sort_unstable();
        entry.3.dedup();
    }
    Ok(order.into_iter().filter_map(|k| map.remove(&k)).collect())
}
