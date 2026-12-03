//! Imported font storage, startup scanning, import and removal (FN-4, FN-5, FN-6, FN-7).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use read_fonts::FileRef;
use serde::{Deserialize, Serialize};

use ruqoku_core::font::FamilyId;

use super::face::{FontValidation, face_info_of, named_instances_of, validate_font_ref};
use super::mmap::MappedFile;
use super::system::is_font_extension;
use super::{FaceSource, Family, FontClass, FontError, FontRegistry};

const MANIFEST_FILE: &str = "imported.toml";

/// A font file in the imported fonts folder that could not be loaded (FN-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontProblem {
    pub path: PathBuf,
    pub error: FontError,
}

/// Summary of an imported family returned by [`import_font_file`] (FN-4, FN-6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedFaceSummary {
    pub id: FamilyId,
    pub family: String,
    pub path: PathBuf,
    pub face_count: usize,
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
#[serde(default)]
struct ImportedManifest {
    /// The face indices imported from each collection file that was not
    /// imported whole. Read it through [`Self::selection`]: a file it does
    /// not list was imported whole, and a file listed with no faces is one
    /// a removal could not delete.
    files: BTreeMap<String, Vec<u32>>,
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

    fn load(dir: &Path) -> Self {
        let path = dir.join(MANIFEST_FILE);
        match std::fs::read_to_string(&path) {
            Ok(s) => toml::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    fn save(&self, dir: &Path) -> Result<(), FontError> {
        let path = dir.join(MANIFEST_FILE);
        if self.files.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(FontError::Unreadable(e.kind())),
                _ => Ok(()),
            };
        }
        let text = toml::to_string_pretty(self).map_err(|e| FontError::Rewrite(e.to_string()))?;
        ruqoku_core::fsx::write_atomic(&path, text.as_bytes()).map_err(|e| FontError::Unreadable(e.kind()))
    }
}

/// Scans `dir` (`paths::fonts_dir()`) at startup (FN-7), registers every valid
/// imported family in `registry`, and returns any unreadable or invalid font
/// files so the UI can notify the writer without blocking startup.
pub fn scan_imported_fonts(dir: &Path, registry: &FontRegistry) -> Vec<FontProblem> {
    let mut problems = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return problems,
        Err(e) => {
            problems.push(FontProblem { path: dir.to_path_buf(), error: FontError::Unreadable(e.kind()) });
            return problems;
        }
    };
    let manifest = ImportedManifest::load(dir);
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_font_extension(p))
        .collect();
    files.sort();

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
                    entry.1.extend(sources);
                }
            }
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "skipping unreadable imported font");
                problems.push(FontProblem { path, error });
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

/// Imports a font or collection file `src` into `dir` (`paths::fonts_dir()`)
/// (FN-4, FN-6, FN-7).
///
/// Validates all selected faces first (refusing files that fail to parse or
/// contain no outlines), copies the file into `dir`, records collection face
/// selection in `imported.toml` when a subset of faces is chosen, and
/// registers the family in `registry` immediately without restarting.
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
    let chosen_faces = FaceSelection::Only(chosen.clone());

    // Validate before touching the destination folder.
    let preview = collect_faces_from_bytes(src, &mapped, &chosen_faces)?;
    if preview.is_empty() {
        return Err(FontError::NoFaces);
    }

    std::fs::create_dir_all(dir).map_err(|e| FontError::Unreadable(e.kind()))?;
    let (dest, copied) = copy_into_fonts_dir(src, &mapped, dir)?;
    let dest_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| FontError::Rewrite("invalid destination file name".into()))?
        .to_string();

    let mut manifest = ImportedManifest::load(dir);
    let before = if copied { FaceSelection::NONE } else { manifest.selection(&dest_name) };
    manifest.set_selection(&dest_name, before.with(&chosen, total_faces));
    manifest.save(dir)?;

    let collected = collect_faces_from_file(&dest, &chosen_faces)?;
    let mut summaries = Vec::with_capacity(collected.len());
    for (name, class, mut new_faces, validation) in collected {
        let id = FamilyId::Imported(name.clone());
        let face_count = new_faces.len();
        // Merge with any existing faces for the same imported family from other files.
        if let Some(existing) = registry.family(&id) {
            let mut merged: Vec<FaceSource> = existing
                .faces
                .into_iter()
                .filter(|f| !(f.path == dest && chosen.contains(&f.index)))
                .collect();
            merged.append(&mut new_faces);
            new_faces = merged;
        }
        let family = Family { id: id.clone(), name: name.clone(), class, faces: new_faces };
        registry.add_family(family)?;
        summaries.push(ImportedFaceSummary { id, family: name, path: dest.clone(), face_count, validation });
    }
    Ok(summaries)
}

/// Removes an imported family (FN-5).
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
    let others: Vec<FaceSource> = registry
        .families()
        .into_iter()
        .filter(|f| matches!(f.id, FamilyId::Imported(_)) && f.id != *id)
        .flat_map(|f| f.faces)
        .collect();
    let mut manifest = ImportedManifest::load(dir);
    let paths: HashSet<&Path> = family.faces.iter().map(|s| s.path.as_path()).collect();
    for path in paths {
        if path.parent() != Some(dir) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue };
        let kept = others.iter().filter(|s| s.path == path).map(|s| s.index).collect();
        manifest.set_selection(name, FaceSelection::Only(kept));
    }
    manifest.save(dir)?;
    let removed = registry.remove_family(id)?;

    let unused: Vec<String> =
        manifest.files.iter().filter(|(_, faces)| faces.is_empty()).map(|(name, _)| name.clone()).collect();
    if unused.is_empty() {
        return Ok(removed);
    }
    for name in unused {
        match std::fs::remove_file(dir.join(&name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(file = %name, error = %e, "removed font file could not be deleted; it stays hidden");
            }
            _ => {
                manifest.files.remove(&name);
            }
        }
    }
    if let Err(error) = manifest.save(dir) {
        tracing::warn!(%error, "could not forget deleted font files in imported.toml");
    }
    Ok(removed)
}

/// Copies `src` into `dir` unless a file with the same bytes is there
/// already. Returns the file's path in `dir` and whether it was copied now.
fn copy_into_fonts_dir(src: &Path, src_bytes: &[u8], dir: &Path) -> Result<(PathBuf, bool), FontError> {
    let src_hash = blake3::hash(src_bytes);
    let file_name = src.file_name().and_then(|s| s.to_str()).unwrap_or("font.ttf");
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("font");
    let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("ttf");

    let mut candidate = dir.join(file_name);
    for n in 1u32.. {
        if !candidate.exists() {
            ruqoku_core::fsx::write_atomic(&candidate, src_bytes).map_err(|e| FontError::Unreadable(e.kind()))?;
            return Ok((candidate, true));
        }
        if let Ok(existing) = MappedFile::open(&candidate)
            && blake3::hash(&existing) == src_hash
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
        let instances = named_instances_of(&fref);
        let sources: Vec<FaceSource> = if !instances.is_empty() {
            instances
                .into_iter()
                .map(|inst| FaceSource {
                    path: path.to_path_buf(),
                    index,
                    weight: inst.weight,
                    style: if inst.style.is_empty() { info.style.clone() } else { inst.style },
                    named_instance: Some(inst.index),
                })
                .collect()
        } else {
            vec![FaceSource {
                path: path.to_path_buf(),
                index,
                weight: info.weight,
                style: if info.style.is_empty() { "Regular".to_string() } else { info.style },
                named_instance: None,
            }]
        };
        let entry = map.entry(info.family.clone()).or_insert_with(|| {
            order.push(info.family.clone());
            (info.family.clone(), info.class, Vec::new(), validation.clone())
        });
        entry.2.extend(sources);
        entry.3 = combine_validations(&entry.3, &validation);
    }
    Ok(order.into_iter().filter_map(|k| map.remove(&k)).collect())
}

fn combine_validations(a: &FontValidation, b: &FontValidation) -> FontValidation {
    FontValidation {
        has_jp_coverage: a.has_jp_coverage && b.has_jp_coverage,
        missing_jp_count: a.missing_jp_count.max(b.missing_jp_count),
        has_vert: a.has_vert && b.has_vert,
        has_vmtx: a.has_vmtx && b.has_vmtx,
        is_variable: a.is_variable || b.is_variable,
    }
}
