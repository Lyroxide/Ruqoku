//! OS system-font discovery and catalogue.
//!
//! Discovers installed font directories per platform (fontconfig on Linux,
//! standard system/user font directories on macOS and Windows), memory-maps
//! each font file to inspect only its metadata and `cmap` tables, and builds a
//! lightweight catalogue without loading glyph outlines into memory.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use read_fonts::types::Tag;
use read_fonts::{FileRef, FontRef};

use ruqoku_core::font::FamilyId;

use super::face::{face_info_of, has_outlines, named_instances_of};
use super::jis;
use super::mmap::MappedFile;
use super::{FaceSource, Family, FontClass};

/// Why a system font file cannot be selected.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SystemFontError {
    #[error("permission denied")]
    PermissionDenied,
    #[error("cannot be read ({0})")]
    Unreadable(ErrorKind),
    #[error("not a supported font file")]
    NotAFont,
    #[error("font has no glyph outlines")]
    NoOutlines,
}

impl SystemFontError {
    /// Localization key for the reason shown beside greyed entries.
    pub fn key(&self) -> &'static str {
        match self {
            SystemFontError::PermissionDenied => "fonts.error.permission_denied",
            SystemFontError::Unreadable(_) => "fonts.error.unreadable",
            SystemFontError::NotAFont => "fonts.error.not_a_font",
            SystemFontError::NoOutlines => "fonts.error.no_outlines",
        }
    }
}

/// One style entry in the OS system-font catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFontEntry {
    pub family: String,
    pub style: String,
    pub weight: u16,
    pub class: FontClass,
    pub path: PathBuf,
    pub face_index: u32,
    /// Named instance index in `fvar` when this style comes from a variable font.
    pub named_instance: Option<u32>,
    pub is_variable: bool,
    pub has_jp_coverage: bool,
    pub readable: Result<(), SystemFontError>,
}

impl SystemFontEntry {
    pub fn is_readable(&self) -> bool {
        self.readable.is_ok()
    }

    pub fn to_face_source(&self) -> FaceSource {
        FaceSource {
            path: self.path.clone(),
            index: self.face_index,
            weight: self.weight,
            style: self.style.clone(),
            named_instance: self.named_instance,
        }
    }
}

/// A system font family grouped with its discovered styles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFontFamily {
    pub family: String,
    pub class: FontClass,
    pub has_jp_coverage: bool,
    pub styles: Vec<SystemFontEntry>,
}

impl SystemFontFamily {
    /// The styles a writer can choose between by weight: the readable
    /// upright ones, or every readable one where none is upright, lightest
    /// first.
    pub fn weights(&self) -> Vec<&SystemFontEntry> {
        let readable = || self.styles.iter().filter(|e| e.is_readable());
        let mut out: Vec<&SystemFontEntry> = readable().filter(|e| !is_slanted(&e.style)).collect();
        if out.is_empty() {
            out = readable().collect();
        }
        out.sort_by_key(|e| e.weight);
        out
    }

    /// The style the family's name alone stands for: of its
    /// [`weights`](Self::weights), the one nearest 400, "Regular" winning a
    /// tie. `None` when no style can be read.
    pub fn regular(&self) -> Option<&SystemFontEntry> {
        self.weights()
            .into_iter()
            .min_by_key(|e| (e.weight.abs_diff(400), !e.style.eq_ignore_ascii_case("Regular")))
    }

    /// Why the family can't be used, when none of its styles can be read.
    pub fn unusable(&self) -> Option<SystemFontError> {
        if self.styles.iter().any(SystemFontEntry::is_readable) {
            return None;
        }
        self.styles.iter().find_map(|e| e.readable.clone().err())
    }
}

/// Whether a style's name says it leans.
fn is_slanted(style: &str) -> bool {
    let style = style.to_lowercase();
    style.contains("italic") || style.contains("oblique")
}

/// The discovered system-font catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemFontCatalogue {
    pub entries: Vec<SystemFontEntry>,
}

impl SystemFontCatalogue {
    /// Scans the operating system's installed font locations.
    pub fn scan() -> Self {
        let dirs = system_font_dirs();
        Self::scan_dirs(&dirs)
    }

    /// Scans the given directories recursively and builds a catalogue.
    pub fn scan_dirs(dirs: &[PathBuf]) -> Self {
        let mut entries = Vec::new();
        let mut visited = HashSet::new();
        for dir in dirs {
            scan_dir(dir, &mut visited, &mut entries);
        }
        entries.sort_by(|a, b| {
            a.family
                .to_lowercase()
                .cmp(&b.family.to_lowercase())
                .then_with(|| a.family.cmp(&b.family))
                .then_with(|| a.weight.cmp(&b.weight))
                .then_with(|| a.style.to_lowercase().cmp(&b.style.to_lowercase()))
                .then_with(|| a.readable.is_err().cmp(&b.readable.is_err()))
                .then_with(|| a.path.cmp(&b.path))
        });
        let mut seen: HashSet<(String, String)> = HashSet::new();
        let mut seen_unreadable: HashSet<PathBuf> = HashSet::new();
        entries.retain(|e| {
            if e.readable.is_err() && e.style.is_empty() {
                seen_unreadable.insert(e.path.clone())
            } else {
                seen.insert((e.family.to_lowercase(), e.style.to_lowercase()))
            }
        });
        SystemFontCatalogue { entries }
    }

    /// Families grouped with their styles. When `include_all` is false (the
    /// default), only families covering hiragana, katakana, and JIS level-1
    /// kanji are returned.
    pub fn families(&self, include_all: bool) -> Vec<SystemFontFamily> {
        let mut order: Vec<String> = Vec::new();
        let mut groups: HashMap<String, SystemFontFamily> = HashMap::new();
        for e in &self.entries {
            let key = e.family.to_lowercase();
            let fam = groups.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                SystemFontFamily {
                    family: e.family.clone(),
                    class: e.class,
                    has_jp_coverage: false,
                    styles: Vec::new(),
                }
            });
            fam.has_jp_coverage |= e.has_jp_coverage;
            fam.styles.push(e.clone());
        }
        order
            .into_iter()
            .filter_map(|k| groups.remove(&k))
            .filter(|f| include_all || f.has_jp_coverage)
            .collect()
    }

    /// Finds a readable entry matching `family` and (optionally) `style`.
    pub fn find(&self, family: &str, style: Option<&str>) -> Option<&SystemFontEntry> {
        let matches: Vec<&SystemFontEntry> =
            self.entries.iter().filter(|e| e.is_readable() && e.family.eq_ignore_ascii_case(family)).collect();
        if matches.is_empty() {
            return None;
        }
        if let Some(style) = style.map(str::trim).filter(|s| !s.is_empty())
            && let Some(exact) = matches.iter().find(|e| e.style.eq_ignore_ascii_case(style))
        {
            return Some(*exact);
        }
        matches
            .into_iter()
            .min_by_key(|e| (e.weight.abs_diff(400), !e.style.eq_ignore_ascii_case("Regular")))
    }

    /// Builds a [`Family`] for a [`FamilyId::System`] directly from its stored
    /// `(family, style)`. Returns `None` for non-system IDs or if the
    /// family is not installed/readable.
    pub fn family_for_id(&self, id: &FamilyId) -> Option<Family> {
        let (family, style) = id.system_family()?;
        self.family_for(id.clone(), family, style)
    }

    /// Builds a [`Family`] pointing directly at the installed system font files
    /// (never copied, as system fonts are often licensed for one computer
    /// only). When `style` is given and found, the family pins
    /// directly to that chosen style; otherwise all readable styles of the
    /// family are included.
    pub fn family_for(&self, id: FamilyId, family: &str, style: Option<&str>) -> Option<Family> {
        let style = style.map(str::trim).filter(|s| !s.is_empty());
        if let Some(style) = style {
            let entry = self.find(family, Some(style))?;
            return Some(Family {
                id,
                name: entry.family.clone(),
                class: entry.class,
                faces: vec![entry.to_face_source()],
            });
        }
        let matches: Vec<&SystemFontEntry> =
            self.entries.iter().filter(|e| e.is_readable() && e.family.eq_ignore_ascii_case(family)).collect();
        let first = *matches.first()?;
        Some(Family {
            id,
            name: first.family.clone(),
            class: first.class,
            faces: matches.into_iter().map(SystemFontEntry::to_face_source).collect(),
        })
    }
}

pub(super) fn is_font_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc"))
}

fn scan_dir(dir: &Path, visited: &mut HashSet<PathBuf>, out: &mut Vec<SystemFontEntry>) {
    let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(key) {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            if is_font_extension(&path) {
                let err = match std::fs::File::open(&path) {
                    Err(e) if e.kind() == ErrorKind::PermissionDenied => SystemFontError::PermissionDenied,
                    Err(e) => SystemFontError::Unreadable(e.kind()),
                    Ok(_) => SystemFontError::Unreadable(ErrorKind::Other),
                };
                out.push(unreadable_entry(path, err));
            }
            continue;
        };
        if meta.is_dir() {
            scan_dir(&path, visited, out);
        } else if meta.is_file() && is_font_extension(&path) {
            probe_font_file(&path, out);
        }
    }
}

fn unreadable_entry(path: PathBuf, err: SystemFontError) -> SystemFontEntry {
    let family = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Unknown").to_string();
    SystemFontEntry {
        family,
        style: String::new(),
        weight: 400,
        class: FontClass::Serif,
        path,
        face_index: 0,
        named_instance: None,
        is_variable: false,
        has_jp_coverage: false,
        readable: Err(err),
    }
}

fn probe_font_file(path: &Path, out: &mut Vec<SystemFontEntry>) {
    let mapped = match MappedFile::open(path) {
        Ok(m) => m,
        Err(e) => {
            let err = if e.kind() == ErrorKind::PermissionDenied {
                SystemFontError::PermissionDenied
            } else {
                SystemFontError::Unreadable(e.kind())
            };
            out.push(unreadable_entry(path.to_path_buf(), err));
            return;
        }
    };
    let file_ref = match FileRef::new(&mapped) {
        Ok(f) => f,
        Err(_) => {
            out.push(unreadable_entry(path.to_path_buf(), SystemFontError::NotAFont));
            return;
        }
    };
    match file_ref {
        FileRef::Font(f) => probe_face(path, &f, 0, out),
        FileRef::Collection(c) => {
            for idx in 0..c.len() {
                if let Ok(f) = c.get(idx) {
                    probe_face(path, &f, idx, out);
                }
            }
        }
    }
}

fn probe_face(path: &Path, fref: &FontRef<'_>, face_index: u32, out: &mut Vec<SystemFontEntry>) {
    let mut info = face_info_of(fref, face_index);
    if info.family.is_empty() {
        info.family = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Unknown").to_string();
    }
    if !has_outlines(fref) {
        out.push(SystemFontEntry {
            family: info.family,
            style: info.style,
            weight: info.weight,
            class: info.class,
            path: path.to_path_buf(),
            face_index,
            named_instance: None,
            is_variable: false,
            has_jp_coverage: false,
            readable: Err(SystemFontError::NoOutlines),
        });
        return;
    }
    let has_jp = jis::has_japanese_coverage(fref);
    let is_variable = fref.table_data(Tag::new(b"fvar")).is_some();
    let instances = named_instances_of(fref);
    if !instances.is_empty() {
        for inst in instances {
            let style = if inst.style.is_empty() {
                if info.style.is_empty() { "Regular".to_string() } else { info.style.clone() }
            } else {
                inst.style
            };
            out.push(SystemFontEntry {
                family: info.family.clone(),
                style,
                weight: inst.weight,
                class: info.class,
                path: path.to_path_buf(),
                face_index,
                named_instance: Some(inst.index),
                is_variable: true,
                has_jp_coverage: has_jp,
                readable: Ok(()),
            });
        }
    } else {
        let style = if info.style.is_empty() { "Regular".to_string() } else { info.style };
        out.push(SystemFontEntry {
            family: info.family,
            style,
            weight: info.weight,
            class: info.class,
            path: path.to_path_buf(),
            face_index,
            named_instance: None,
            is_variable,
            has_jp_coverage: has_jp,
            readable: Ok(()),
        });
    }
}

fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(root) = std::env::var_os("SYSTEMROOT") {
            dirs.push(PathBuf::from(root).join("Fonts"));
        } else {
            dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            let h = PathBuf::from(home);
            dirs.push(h.join(r"AppData\Local\Microsoft\Windows\Fonts"));
            dirs.push(h.join(r"AppData\Roaming\Microsoft\Windows\Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/Library/Fonts"));
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        if let Ok(rd) = std::fs::read_dir("/System/Library/AssetsV2") {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("com_apple_MobileAsset_Font") {
                    dirs.push(e.path());
                }
            }
        }
        dirs.push(PathBuf::from("/Network/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    {
        dirs.extend(fontconfig_dirs());
    }
    dirs
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn fontconfig_dirs() -> Vec<PathBuf> {
    let mut fc = fontconfig_parser::FontConfig::default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(file) = std::env::var_os("FONTCONFIG_FILE") {
        let _ = fc.merge_config(Path::new(&file));
    } else {
        let xdg = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".config")));
        let read_global = match xdg {
            Some(p) => fc.merge_config(&p.join("fontconfig/fonts.conf")).is_err(),
            None => true,
        };
        if read_global {
            let _ = fc.merge_config(Path::new("/etc/fonts/local.conf"));
        }
        let _ = fc.merge_config(Path::new("/etc/fonts/fonts.conf"));
    }
    let mut out = Vec::new();
    for dir in fc.dirs {
        if let Ok(rest) = dir.path.strip_prefix("~") {
            if let Some(h) = &home {
                out.push(h.join(rest));
            }
        } else {
            out.push(dir.path);
        }
    }
    if out.is_empty() {
        out.push(PathBuf::from("/usr/share/fonts"));
        out.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(h) = &home {
            out.push(h.join(".fonts"));
            out.push(h.join(".local/share/fonts"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(style: &str, weight: u16, readable: Result<(), SystemFontError>) -> SystemFontEntry {
        SystemFontEntry {
            family: "Test Sans".into(),
            style: style.into(),
            weight,
            class: FontClass::Sans,
            path: PathBuf::from("/fonts/test.otf"),
            face_index: 0,
            named_instance: None,
            is_variable: false,
            has_jp_coverage: true,
            readable,
        }
    }

    fn family(styles: Vec<SystemFontEntry>) -> SystemFontFamily {
        SystemFontFamily { family: "Test Sans".into(), class: FontClass::Sans, has_jp_coverage: true, styles }
    }

    #[test]
    fn a_familys_regular_style_is_upright_readable_and_nearest_400() {
        let fam = family(vec![
            entry("Thin", 100, Ok(())),
            entry("Italic", 400, Ok(())),
            entry("Regular", 400, Err(SystemFontError::NotAFont)),
            entry("Medium", 500, Ok(())),
            entry("Light", 300, Ok(())),
            entry("Bold Oblique", 700, Ok(())),
        ]);
        assert_eq!(fam.regular().map(|e| e.style.as_str()), Some("Light"), "Light and Medium tie; the lighter wins");
        let names: Vec<&str> = fam.weights().iter().map(|e| e.style.as_str()).collect();
        assert_eq!(names, ["Thin", "Light", "Medium"], "upright and readable, lightest first");

        let named = family(vec![entry("Book", 400, Ok(())), entry("Regular", 400, Ok(())), entry("Bold", 700, Ok(()))]);
        assert_eq!(named.regular().map(|e| e.style.as_str()), Some("Regular"), "Regular wins a tie at 400");
    }

    #[test]
    fn a_family_with_only_slanted_styles_still_has_a_regular_one() {
        let fam = family(vec![entry("Bold Italic", 700, Ok(())), entry("Italic", 400, Ok(()))]);
        assert_eq!(fam.regular().map(|e| e.style.as_str()), Some("Italic"));
        assert_eq!(fam.weights().len(), 2);
    }

    #[test]
    fn a_family_none_of_whose_styles_can_be_read_says_why() {
        let fam = family(vec![entry("", 400, Err(SystemFontError::PermissionDenied))]);
        assert_eq!(fam.regular(), None);
        assert!(fam.weights().is_empty());
        assert_eq!(fam.unusable(), Some(SystemFontError::PermissionDenied));
        assert_eq!(family(vec![entry("Regular", 400, Ok(()))]).unusable(), None);
    }
}
