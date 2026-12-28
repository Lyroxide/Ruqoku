use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::path::{Path, PathBuf};

use read_fonts::{FileRef, FontRef};

use ruqoku_core::font::FamilyId;

use super::face::{face_info_of, has_outlines};
use super::jis;
use super::mmap::MappedFile;
use super::{FaceSource, Family, FontClass, FontError};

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
    pub has_jp_coverage: bool,
    pub readable: Result<(), FontError>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFontFamily {
    pub family: String,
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
    pub fn unusable(&self) -> Option<FontError> {
        if self.styles.iter().any(SystemFontEntry::is_readable) {
            return None;
        }
        self.styles.iter().find_map(|e| e.readable.clone().err())
    }
}

pub(super) fn is_slanted(style: &str) -> bool {
    let style = style.to_lowercase();
    style.contains("italic") || style.contains("oblique")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemFontCatalogue {
    pub entries: Vec<SystemFontEntry>,
}

/// Cache before deduplicating styles: if one copy is uninstalled, the other
/// must appear on the next scan.
#[derive(Default)]
pub struct SystemFontScanner {
    files: HashMap<PathBuf, (Metadata, Vec<SystemFontEntry>)>,
    complete: bool,
}

impl SystemFontScanner {
    /// Return a new catalogue on the first scan and when a file changes.
    /// Re-registering even an identical family evicts its loaded faces.
    pub fn scan(&mut self) -> Option<SystemFontCatalogue> {
        self.scan_dirs(&system_font_dirs(), MappedFile::open)
    }

    pub(super) fn scan_dirs(
        &mut self,
        dirs: &[PathBuf],
        mut read: impl FnMut(&Path) -> std::io::Result<MappedFile>,
    ) -> Option<SystemFontCatalogue> {
        let mut previous = std::mem::take(&mut self.files);
        let mut changed = !self.complete;
        let mut probe = |path: PathBuf, meta: Metadata, errors: &mut Vec<SystemFontEntry>| {
            let faces = if let Some((old, faces)) = previous.remove(&path)
                && unchanged(&old, &meta)
            {
                faces
            } else {
                changed = true;
                match read(&path) {
                    Ok(bytes) => probe_font_file(&path, &bytes),
                    Err(e) => {
                        errors.push(unreadable_entry(path, FontError::Unreadable(e.kind())));
                        return;
                    }
                }
            };
            self.files.insert(path, (meta, faces));
        };
        let mut read_errors = Vec::new();
        let mut visited = HashSet::new();
        for dir in dirs {
            scan_dir(dir, &mut visited, &mut read_errors, &mut probe);
        }
        self.complete = read_errors.is_empty();
        if self.complete && !changed && previous.is_empty() {
            return None;
        }
        let mut entries = read_errors;
        entries.extend(self.files.values().flat_map(|(_, faces)| faces.iter().cloned()));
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
        let mut seen = HashSet::new();
        entries.retain(|e| seen.insert((e.family.to_lowercase(), e.style.to_lowercase(), e.readable.is_ok())));
        Some(SystemFontCatalogue { entries })
    }
}

impl SystemFontCatalogue {
    /// Families grouped with their styles. When `include_all` is false (the
    /// default), only families covering hiragana, katakana, and JIS level-1
    /// kanji are returned.
    pub fn families(&self, include_all: bool) -> Vec<SystemFontFamily> {
        self.entries
            .chunk_by(|a, b| a.family.to_lowercase() == b.family.to_lowercase())
            .filter_map(|styles| {
                let has_jp_coverage = styles.iter().any(|e| e.has_jp_coverage);
                (include_all || has_jp_coverage).then(|| SystemFontFamily {
                    family: styles[0].family.clone(),
                    has_jp_coverage,
                    styles: styles.to_vec(),
                })
            })
            .collect()
    }

    /// Builds a [`Family`] for a [`FamilyId::System`] from its stored
    /// `(family, style)`, pointing directly at the installed system font files
    /// (never copied, as system fonts are often licensed for one computer
    /// only). With a style, the family pins to the readable entry of that
    /// style, or else to the one nearest 400; without one, it holds every
    /// readable style. Returns `None` for non-system IDs or if the family is
    /// not installed/readable.
    pub fn family_for_id(&self, id: &FamilyId) -> Option<Family> {
        let (family, style) = id.system_family()?;
        let matches: Vec<&SystemFontEntry> =
            self.entries.iter().filter(|e| e.is_readable() && e.family.eq_ignore_ascii_case(family)).collect();
        let first = *matches.first()?;
        if let Some(style) = style.map(str::trim).filter(|s| !s.is_empty()) {
            let entry = matches.iter().find(|e| e.style.eq_ignore_ascii_case(style)).or_else(|| {
                matches.iter().min_by_key(|e| {
                    (e.weight.abs_diff(400), is_slanted(&e.style), !e.style.eq_ignore_ascii_case("Regular"))
                })
            })?;
            return Some(Family {
                id: id.clone(),
                name: entry.family.clone(),
                class: entry.class,
                faces: vec![entry.to_face_source()],
            });
        }
        Some(Family {
            id: id.clone(),
            name: first.family.clone(),
            class: first.class,
            faces: matches.into_iter().map(SystemFontEntry::to_face_source).collect(),
        })
    }
}

pub fn is_font_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc"))
}

fn unchanged(old: &Metadata, new: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let identity = |m: &Metadata| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec());
        if identity(old) != identity(new) {
            return false;
        }
    }
    old.len() == new.len() && old.modified().is_ok_and(|time| new.modified().ok() == Some(time))
}

fn scan_dir(
    dir: &Path,
    visited: &mut HashSet<PathBuf>,
    out: &mut Vec<SystemFontEntry>,
    probe: &mut impl FnMut(PathBuf, Metadata, &mut Vec<SystemFontEntry>),
) {
    let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(key) {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(e) => {
                if is_font_extension(&path) {
                    out.push(unreadable_entry(path, FontError::Unreadable(e.kind())));
                }
                continue;
            }
        };
        if meta.is_dir() {
            scan_dir(&path, visited, out, probe);
        } else if meta.is_file() && is_font_extension(&path) {
            probe(path, meta, out);
        }
    }
}

fn unreadable_entry(path: PathBuf, err: FontError) -> SystemFontEntry {
    let family = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Unknown").to_string();
    SystemFontEntry {
        family,
        style: String::new(),
        weight: 400,
        class: FontClass::Serif,
        path,
        face_index: 0,
        named_instance: None,
        has_jp_coverage: false,
        readable: Err(err),
    }
}

fn probe_font_file(path: &Path, bytes: &[u8]) -> Vec<SystemFontEntry> {
    let Ok(file_ref) = FileRef::new(bytes) else {
        return vec![unreadable_entry(path.to_path_buf(), FontError::NotAFont)];
    };
    let mut out = Vec::new();
    for (font, index) in file_ref.fonts().zip(0..) {
        if let Ok(font) = font {
            probe_face(path, &font, index, &mut out);
        }
    }
    out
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
            has_jp_coverage: false,
            readable: Err(FontError::NoOutlines),
        });
        return;
    }
    let has_jp = jis::has_japanese_coverage(fref);
    out.extend(info.sources(path, fref).map(|source| SystemFontEntry {
        family: info.family.clone(),
        style: source.style,
        weight: source.weight,
        class: info.class,
        path: source.path,
        face_index,
        named_instance: source.named_instance,
        has_jp_coverage: has_jp,
        readable: Ok(()),
    }));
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
    let mut out: Vec<PathBuf> = fc.dirs.into_iter().map(|d| d.path).collect();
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
    use std::io::ErrorKind;

    fn entry(style: &str, weight: u16, readable: Result<(), FontError>) -> SystemFontEntry {
        SystemFontEntry {
            family: "Test Sans".into(),
            style: style.into(),
            weight,
            class: FontClass::Sans,
            path: PathBuf::from("/fonts/test.otf"),
            face_index: 0,
            named_instance: None,
            has_jp_coverage: true,
            readable,
        }
    }

    fn family(styles: Vec<SystemFontEntry>) -> SystemFontFamily {
        SystemFontFamily { family: "Test Sans".into(), has_jp_coverage: true, styles }
    }

    #[test]
    fn a_familys_regular_style_is_upright_readable_and_nearest_400() {
        let fam = family(vec![
            entry("Thin", 100, Ok(())),
            entry("Italic", 400, Ok(())),
            entry("Regular", 400, Err(FontError::NotAFont)),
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
        let fam = family(vec![entry("", 400, Err(FontError::Unreadable(ErrorKind::PermissionDenied)))]);
        assert_eq!(fam.regular(), None);
        assert!(fam.weights().is_empty());
        assert_eq!(fam.unusable(), Some(FontError::Unreadable(ErrorKind::PermissionDenied)));
        assert_eq!(family(vec![entry("Regular", 400, Ok(()))]).unusable(), None);
    }
}
