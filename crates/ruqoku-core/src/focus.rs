//! Focus-mode appearance presets.
//!
//! Alongside the built-ins, `focus/collection/presets.toml` can supply a
//! read-only local collection. The user's own are kept in `focus/presets.toml`
//! in the configuration folder, beside the backdrop images copied there:
//!
//! ```toml
//! [[preset]]
//! id = "evening"
//! name = "Evening"
//! text = "#E8E2D6"
//! paper = "#2B2622"
//! paper_width = 36
//! dimming = "sentence"
//!
//! [preset.backdrop.image]
//! file = "lamp.jpg"
//! fit = "cover"
//! position = [50, 80]
//! blur = 12.0
//! ```
//!
//! A field left out takes Paper's value.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock};

use serde::{Deserialize, Serialize};

use crate::font::FamilyId;
use crate::fsx;
use crate::i18n::Lang;
use crate::journal::Operation;
use crate::save_queue::{Content, Folder};
use crate::settings::paths;

/// The id of the preset used when the chosen one is unknown.
pub const PAPER: &str = "paper";

/// What stays at full ink around the caret; the rest is dimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimming {
    #[default]
    None,
    Paragraph,
    Sentence,
    Line,
}

/// How a backdrop image fills the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Tile,
}

fn centred() -> [u8; 2] {
    [50, 50]
}

/// The frame around the manuscript and its controls. Plain keeps the
/// original edge-to-edge paper and floating toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameStyle {
    #[default]
    Plain,
    Celestial,
    Washi,
    Lattice,
    Signal,
    Blossom,
    Hairline,
    Lantern,
    Veil,
}

/// What surrounds the paper.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    Color(#[serde(with = "hex")] u32),
    /// A file in the preset or project's image store, darkened by `dim`
    /// (0–1) and blurred by `blur` pixels.
    Image {
        file: String,
        #[serde(default)]
        fit: Fit,
        /// Cover aligns this percentage of the picture with the same
        /// percentage of the screen, horizontally then vertically.
        #[serde(default = "centred")]
        position: [u8; 2],
        #[serde(default)]
        dim: f32,
        #[serde(default)]
        blur: f32,
    },
}

/// The range of the paper's width in characters per line.
pub const PAPER_WIDTH: (u16, u16) = (10, 80);
/// The range of the margin beside the text, in characters.
pub const MARGIN: (f32, f32) = (0.0, 10.0);
/// The range of a backdrop's blur in pixels.
pub const BLUR: (f32, f32) = (0.0, 100.0);

/// A named focus-mode appearance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusPreset {
    pub id: String,
    /// Shown as is; a built-in preset's name comes from the catalogue.
    pub name: String,
    #[serde(with = "hex")]
    pub text: u32,
    #[serde(with = "hex")]
    pub paper: u32,
    /// The writer chose these colours or the backdrop. A copy of a built-in
    /// preset nobody recoloured goes with the theme, as the original does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub recoloured: bool,
    pub frame: FrameStyle,
    #[serde(with = "hex")]
    pub trim: u32,
    pub ruled: bool,
    pub backdrop: Backdrop,
    /// Characters per line.
    pub paper_width: u16,
    /// 0–100.
    pub paper_opacity: u8,
    /// Paper beside the text on either side, in characters.
    pub margin: f32,
    /// `None`: the editor's.
    pub font: Option<FamilyId>,
    pub size: Option<f32>,
    pub line_spacing: Option<f32>,
    /// Typewriter scrolling, on by default in focus mode.
    pub typewriter: bool,
    pub dimming: Dimming,
}

impl Default for FocusPreset {
    fn default() -> Self {
        FocusPreset { id: String::new(), name: String::new(), ..BUILT_IN[0].clone() }
    }
}

fn finite_in(v: f32, (lo, hi): (f32, f32), d: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { d }
}

impl Backdrop {
    pub fn sanitize(&mut self) {
        if let Self::Image { position, dim, blur, .. } = self {
            *position = position.map(|v| v.min(100));
            *dim = finite_in(*dim, (0.0, 1.0), 0.0);
            *blur = finite_in(*blur, BLUR, 0.0);
        }
    }

    pub fn with_image(previous: Option<&Self>, file: String) -> Self {
        let (fit, dim, blur) = match previous {
            Some(Self::Image { fit, dim, blur, .. }) => (*fit, *dim, *blur),
            _ => (Fit::Cover, 0.0, 0.0),
        };
        Self::Image { file, fit, position: centred(), dim, blur }
    }
}

impl FocusPreset {
    /// Kept within the ranges the settings offer.
    pub fn sanitized(mut self) -> Self {
        self.paper_width = self.paper_width.clamp(PAPER_WIDTH.0, PAPER_WIDTH.1);
        self.paper_opacity = self.paper_opacity.min(100);
        self.margin = finite_in(self.margin, MARGIN, 3.0);
        self.size = self.size.map(|s| finite_in(s, (10.0, 48.0), 18.0));
        self.line_spacing = self.line_spacing.map(|s| finite_in(s, (1.5, 3.0), 1.8));
        self.backdrop.sanitize();
        self
    }

    pub fn is_built_in(&self) -> bool {
        BUILT_IN.iter().any(|b| b.id == self.id)
    }

    /// The name to show: a built-in preset's in the interface language.
    pub fn display_name(&self, lang: Lang) -> String {
        let key = match self.id.as_str() {
            "paper" => "focus.paper",
            "night" => "focus.night",
            "mishima-pond" => "focus.mishima_pond",
            _ => return self.name.clone(),
        };
        lang.t(key)
    }
}

fn built_in(id: &str, text: u32, paper: u32, backdrop: Backdrop) -> FocusPreset {
    FocusPreset {
        id: id.into(),
        name: String::new(),
        text,
        paper,
        recoloured: false,
        frame: FrameStyle::Plain,
        trim: 0xB54A32,
        ruled: false,
        backdrop,
        paper_width: 40,
        paper_opacity: 100,
        margin: 3.0,
        font: None,
        size: None,
        line_spacing: None,
        typewriter: true,
        dimming: Dimming::None,
    }
}

/// Paper comes first because it is also the fallback.
pub static BUILT_IN: LazyLock<[FocusPreset; 3]> = LazyLock::new(|| {
    [
        // Paper is cream from edge to edge: the column floats on it unframed.
        built_in(PAPER, 0x2A2622, 0xF7F3E8, Backdrop::Color(0xF7F3E8)),
        built_in("night", 0xD4D0C8, 0x17181B, Backdrop::Color(0x0B0C0E)),
        FocusPreset {
            paper_opacity: 85,
            ..built_in(
                "mishima-pond",
                0x23272E,
                0xF5F7FA,
                Backdrop::Image {
                    file: "mishima-pond.jpg".into(),
                    fit: Fit::Cover,
                    position: centred(),
                    dim: 0.0,
                    blur: 0.0,
                },
            )
        },
    ]
});

/// The folder holding the user's presets and backdrop images.
pub fn focus_dir() -> PathBuf {
    paths::config_dir().join("focus")
}

#[derive(Debug, thiserror::Error)]
pub enum PresetsError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Parse(#[from] toml::de::Error),
    #[error(transparent)]
    Write(#[from] toml::ser::Error),
    /// Presets that could not be read; the others were.
    #[error("{}", .0.join("; "))]
    Entries(Vec<String>),
}

#[derive(Serialize)]
struct File<'a> {
    preset: &'a [FocusPreset],
}

/// Only the user's presets are ever written back, changed or removed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FocusPresets {
    collection: Vec<FocusPreset>,
    user: Vec<FocusPreset>,
}

impl FocusPresets {
    /// The user's presets, sanitized; one whose id is empty or already
    /// taken is left out.
    pub fn new(user: Vec<FocusPreset>) -> Self {
        let mut out = FocusPresets::default();
        for p in user {
            let _ = out.add(p);
        }
        out
    }

    /// A bad collection must not stop the writer saving their own presets.
    /// An existing personal preset wins an id clash with an installed pack.
    pub fn load_dir(dir: &Path) -> (Self, Option<PresetsError>) {
        let (mut presets, error) = Self::load_from(&dir.join("presets.toml"));
        let (collection, problem) = Self::load_from(&dir.join("collection/presets.toml"));
        if let Some(problem) = problem {
            tracing::warn!(error = %problem, "some local focus presets could not be loaded");
        }
        presets.collection = collection.user.into_iter().filter(|p| presets.get(&p.id).is_none()).collect();
        (presets, error)
    }

    fn add(&mut self, p: FocusPreset) -> Result<(), String> {
        if p.id.trim().is_empty() {
            return Err("no id".into());
        }
        if self.get(&p.id).is_some() {
            return Err(format!("the id {:?} is taken", p.id));
        }
        self.user.push(p.sanitized());
        Ok(())
    }

    /// A missing file means no presets of the user's. Each preset that cannot
    /// be read is left out and reported, and so is a file that cannot be
    /// read at all; either way the file is not to be written over, or what
    /// was left out would be lost.
    pub fn load_from(path: &Path) -> (FocusPresets, Option<PresetsError>) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (FocusPresets::default(), None),
            Err(e) => return (FocusPresets::default(), Some(e.into())),
        };
        let table = match text.parse::<toml::Table>() {
            Ok(t) => t,
            Err(e) => return (FocusPresets::default(), Some(e.into())),
        };
        let mut out = FocusPresets::default();
        let mut problems = Vec::new();
        let entries = match table.get("preset") {
            None => &Vec::new(),
            Some(toml::Value::Array(a)) => a,
            Some(_) => {
                problems.push("`preset` is not a list of tables".to_string());
                &Vec::new()
            }
        };
        for (i, v) in entries.iter().enumerate() {
            let read = v.clone().try_into::<FocusPreset>().map_err(|e| e.to_string()).and_then(|p| out.add(p));
            if let Err(e) = read {
                problems.push(format!("preset {}: {}", i + 1, e.trim_end()));
            }
        }
        let problem = (!problems.is_empty()).then_some(PresetsError::Entries(problems));
        (out, problem)
    }

    /// The text of `presets.toml`, for writing through the save queue.
    pub fn to_toml(&self) -> Result<String, PresetsError> {
        Ok(toml::to_string_pretty(&File { preset: &self.user })?)
    }

    pub fn user(&self) -> &[FocusPreset] {
        &self.user
    }

    pub fn all(&self) -> impl Iterator<Item = &FocusPreset> {
        BUILT_IN.iter().chain(&self.collection).chain(&self.user)
    }

    pub fn is_editable(&self, id: &str) -> bool {
        self.user.iter().any(|p| p.id == id)
    }

    pub fn get(&self, id: &str) -> Option<&FocusPreset> {
        self.all().find(|p| p.id == id)
    }

    /// The preset `id`, or Paper when there is none.
    pub fn resolve(&self, id: &str) -> &FocusPreset {
        self.get(id).unwrap_or(&BUILT_IN[0])
    }

    /// Copies the preset `id` as one of the user's, named "<name> copy" in
    /// `lang`. Returns the copy's id.
    pub fn duplicate(&mut self, id: &str, lang: Lang) -> Option<String> {
        let source = self.get(id)?;
        let name = lang.t_args("focus.copy_of", &[("name", &source.display_name(lang))]);
        let copy = FocusPreset { id: self.fresh_id(&source.id), name, ..source.clone() };
        let id = copy.id.clone();
        self.user.push(copy);
        Some(id)
    }

    /// Adds a preset of the user's with Paper's look, named "New preset" in
    /// `lang`, or "New preset 2" and on when that name is taken. Returns its id.
    pub fn create(&mut self, lang: Lang) -> String {
        let base = lang.t("focus.new_preset");
        let name = (1..)
            .map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") })
            .find(|name| self.all().all(|p| p.display_name(lang) != *name))
            .expect("some number is free");
        let id = if self.get("preset").is_none() { "preset".to_string() } else { self.fresh_id("preset") };
        self.user.push(FocusPreset { id: id.clone(), name, ..FocusPreset::default() });
        id
    }

    /// An id no preset has: `base` without a number of its own, then one.
    fn fresh_id(&self, base: &str) -> String {
        let stem = base.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('-');
        let stem = if stem.is_empty() { "preset" } else { stem };
        let mut n = 2;
        while self.get(&format!("{stem}-{n}")).is_some() {
            n += 1;
        }
        format!("{stem}-{n}")
    }

    /// Changes the user's preset `id`, kept within range and under its id.
    /// False for a protected original or an unknown id.
    pub fn update(&mut self, id: &str, f: impl FnOnce(&mut FocusPreset)) -> bool {
        let Some(p) = self.user.iter_mut().find(|p| p.id == id) else { return false };
        f(p);
        *p = FocusPreset { id: id.to_string(), ..p.clone().sanitized() };
        true
    }

    /// Removes the user's preset `id`; protected originals stay.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.user.len();
        self.user.retain(|p| p.id != id);
        self.user.len() != before
    }

    fn images(&self) -> HashSet<&str> {
        self.all()
            .filter_map(|p| match &p.backdrop {
                Backdrop::Image { file, .. } => Some(file.as_str()),
                Backdrop::Color(_) => None,
            })
            .collect()
    }

    /// The images Ruqoku kept that `before` showed and these presets do
    /// not: with no preset left to show them, they can go from the focus
    /// folder. A name [`keep_image`] did not give is never one.
    pub fn unused_images(&self, before: &FocusPresets) -> Vec<String> {
        let now = self.images();
        let mut gone: Vec<String> = before
            .images()
            .into_iter()
            .filter(|f| !now.contains(f) && is_kept_name(f))
            .map(String::from)
            .collect();
        gone.sort();
        gone
    }

    /// Writes these presets to `path`, then removes from `dir` the images
    /// that `before` showed and they do not: only once `path` no longer
    /// names them.
    pub fn save(&self, before: &FocusPresets, path: &Path, dir: &Path) -> Result<Operation, PresetsError> {
        let mut op = Operation::ordered("focus_presets");
        op.write(path.to_path_buf(), Folder::Create, Content::Bytes(Arc::new(self.to_toml()?.into_bytes())));
        let unused = self.unused_images(before);
        if !unused.is_empty() {
            let dir = dir.to_path_buf();
            op.tidy(Arc::new(move || {
                remove_images(&dir, &unused);
                Ok(())
            }));
        }
        Ok(op)
    }
}

/// The extensions of the backdrop images focus mode reads.
pub const IMAGE_EXTENSIONS: [&str; 3] = ["jpg", "jpeg", "png"];

/// The file in `dir` that a backdrop names: only a bare file name names one.
pub fn image_path(dir: &Path, file: &str) -> Option<PathBuf> {
    let mut parts = Path::new(file).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(_)), None) => Some(dir.join(file)),
        _ => None,
    }
}

/// The name a backdrop image is kept under in the focus folder: made from
/// its content, so that the same image is kept once, with its extension.
pub fn image_name(bytes: &[u8], ext: &str) -> String {
    let hash = blake3::hash(bytes).to_hex();
    format!("{}.{}", &hash[..16], ext.to_ascii_lowercase())
}

/// Whether `file` is a name [`image_name`] gives.
fn is_kept_name(file: &str) -> bool {
    file.split_once('.').is_some_and(|(hash, ext)| {
        hash.len() == 16 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && IMAGE_EXTENSIONS.contains(&ext)
    })
}

/// Keeps an image in `dir` under [`image_name`], unless it is
/// there already. Returns the name.
pub fn keep_image(dir: &Path, bytes: &[u8], ext: &str) -> std::io::Result<String> {
    let name = image_name(bytes, ext);
    let path = dir.join(&name);
    if std::fs::read(&path).is_ok_and(|kept| kept == bytes) {
        return Ok(name);
    }
    fsx::create_dir_durable(dir)?;
    fsx::write_atomic(&path, bytes)?;
    Ok(name)
}

/// Removes the images `files` from `dir`; a name that is not a bare file
/// name is left alone.
pub fn remove_images(dir: &Path, files: &[String]) {
    for path in files.iter().filter_map(|f| image_path(dir, f)) {
        if let Err(e) = fsx::remove_durable(&path) {
            tracing::warn!(path = %path.display(), error = %e, "an unused backdrop image could not be removed");
        }
    }
}

/// Colours as `#RRGGBB`, as people write them.
mod hex {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &u32, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("#{:06X}", v & 0xFF_FFFF))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        let s = String::deserialize(d)?;
        let h = s.strip_prefix('#').unwrap_or(&s);
        if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(D::Error::custom(format!("{s:?} is not a colour like \"#2A2622\"")));
        }
        u32::from_str_radix(h, 16).map_err(D::Error::custom)
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;

    fn read(text: &str) -> (FocusPresets, Option<PresetsError>) {
        let d = tempfile::TempDir::new().unwrap();
        let p = d.path().join("presets.toml");
        std::fs::write(&p, text).unwrap();
        FocusPresets::load_from(&p)
    }

    #[test]
    fn the_built_in_presets() {
        let ps = FocusPresets::default();
        let ids: Vec<&str> = ps.all().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["paper", "night", "mishima-pond"]);
        let names: Vec<String> = ps.all().map(|p| p.display_name(Lang::Ja)).collect();
        assert_eq!(names, ["紙", "夜", "三島池"]);
        let lum = |c: u32| (c >> 16 & 0xFF) + (c >> 8 & 0xFF) + (c & 0xFF);
        let paper = ps.resolve("paper");
        assert!(lum(paper.text) < 150 && lum(paper.paper) > 650, "dark ink on cream");
        let night = ps.resolve("night");
        assert!(lum(night.text) > 550 && lum(night.paper) < 100, "soft white on near-black");
        assert_eq!(ps.resolve("terminal"), paper);
        assert_eq!(ps.resolve("mist"), paper);
        for p in ps.all() {
            assert!(p.typewriter, "{}: typewriter scrolling is on by default", p.id);
            assert_eq!(p.clone().sanitized(), *p, "{} is within range", p.id);
        }
    }

    #[test]
    fn unknown_ids_fall_back_to_paper() {
        let ps = FocusPresets::default();
        assert_eq!(ps.resolve("gone").id, "paper");
        assert_eq!(ps.resolve("").id, "paper");
    }

    #[test]
    fn user_presets_round_trip() {
        let mine = FocusPreset {
            id: "evening".into(),
            name: "夕方".into(),
            text: 0xE8E2D6,
            paper: 0x2B2622,
            backdrop: Backdrop::Image {
                file: "lamp.jpg".into(),
                fit: Fit::Tile,
                position: [10, 90],
                dim: 0.25,
                blur: 12.0,
            },
            paper_width: 36,
            paper_opacity: 80,
            margin: 3.0,
            font: Some(FamilyId::Bundled("klee-one".into())),
            size: Some(20.0),
            line_spacing: Some(2.0),
            typewriter: false,
            dimming: Dimming::Sentence,
            frame: FrameStyle::Lattice,
            trim: 0xE4D9AA,
            ruled: true,
            recoloured: true,
        };
        let plain = FocusPreset { id: "plain".into(), name: "Plain".into(), ..FocusPreset::default() };
        let ps = FocusPresets::new(vec![mine.clone(), plain.clone()]);
        let text = ps.to_toml().unwrap();
        assert!(text.contains("text = \"#E8E2D6\""), "{text}");
        assert!(text.contains("dimming = \"sentence\""), "{text}");
        assert!(text.contains("fit = \"tile\""), "{text}");
        let (back, err) = read(&text);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(back, ps);
        assert_eq!(back.user(), [mine, plain]);
        assert_eq!(back.resolve("evening").name, "夕方");
        assert_eq!(back.resolve("evening").display_name(Lang::En), "夕方");
    }

    #[test]
    fn missing_fields_take_papers_values() {
        let (ps, err) = read("[[preset]]\nid = \"short\"\nname = \"Short\"\npaper_width = 20\n");
        assert!(err.is_none(), "{err:?}");
        let p = ps.resolve("short");
        assert_eq!(p.paper_width, 20);
        let paper = &BUILT_IN[0];
        assert_eq!((p.text, p.paper, &p.backdrop), (paper.text, paper.paper, &paper.backdrop));
        assert!(p.typewriter);
        assert_eq!(p.font, None);
    }

    #[test]
    fn a_damaged_file_loads_what_it_can() {
        let text = "[[preset]]\nid = \"good\"\nname = \"Good\"\ntext = \"#112233\"\npaper_width = 500\n\n\
                    [[preset]]\nid = \"bad\"\ntext = \"green\"\n\n\
                    [[preset]]\nname = \"No id\"\n\n\
                    [[preset]]\nid = \"night\"\n\n\
                    [[preset]]\nid = \"good\"\n";
        let (ps, err) = read(text);
        assert_eq!(ps.user().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["good"]);
        assert_eq!(ps.resolve("good").text, 0x112233);
        assert_eq!(ps.resolve("good").paper_width, PAPER_WIDTH.1, "kept within range");
        let Some(PresetsError::Entries(problems)) = err else { panic!("the left-out presets are reported: {err:?}") };
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems[0].starts_with("preset 2:"), "{problems:?}");

        let (ps, err) = read("this = = no");
        assert!(matches!(err, Some(PresetsError::Parse(_))));
        assert_eq!(ps, FocusPresets::default());
        let (ps, err) = read("preset = 3\n");
        assert!(matches!(err, Some(PresetsError::Entries(_))));
        assert_eq!(ps, FocusPresets::default());
    }

    #[test]
    fn a_copy_has_a_new_id_and_name() {
        let mut ps = FocusPresets::default();
        let id = ps.duplicate("night", Lang::Ja).unwrap();
        let copy = ps.resolve(&id).clone();
        assert_eq!((id.as_str(), copy.name.as_str()), ("night-2", "夜 のコピー"));
        assert_eq!(FocusPreset { id: "night".into(), name: String::new(), ..copy }, BUILT_IN[1], "the same look");
        assert_eq!(ps.duplicate("night", Lang::En).unwrap(), "night-3");
        let again = ps.duplicate("night-2", Lang::En).unwrap();
        assert_eq!(again, "night-4");
        assert_eq!(ps.resolve(&again).name, "夜 のコピー copy");
        assert_eq!(ps.duplicate("gone", Lang::En), None);
        assert_eq!(ps.user().len(), 3);
    }

    #[test]
    fn a_new_preset_looks_like_paper_under_a_free_name() {
        let mut ps = FocusPresets::default();
        let id = ps.create(Lang::En);
        let new = ps.resolve(&id).clone();
        assert_eq!((id.as_str(), new.name.as_str()), ("preset", "New preset"));
        assert!(!new.is_built_in());
        assert_eq!(FocusPreset { id: "paper".into(), name: String::new(), ..new }, BUILT_IN[0], "Paper's look");
        assert!(ps.update(&id, |p| p.paper_width = 30), "it can be changed");

        let second = ps.create(Lang::En);
        assert_eq!((second.as_str(), ps.resolve(&second).name.as_str()), ("preset-2", "New preset 2"));
        let ja = ps.create(Lang::Ja);
        assert_eq!((ja.as_str(), ps.resolve(&ja).name.as_str()), ("preset-3", "新しいプリセット"));
        ps.update(&id, |p| p.name = "Mine".into());
        let fourth = ps.create(Lang::En);
        assert_eq!(ps.resolve(&fourth).name, "New preset", "a name given back is used again");
        assert_eq!(ps.user().len(), 4);
    }

    #[test]
    fn only_the_users_presets_change() {
        let mut ps = FocusPresets::default();
        assert!(!ps.update("paper", |p| p.paper_width = 30), "a built-in preset stays as it is");
        assert!(!ps.remove("paper"));
        assert_eq!(ps.resolve("paper"), &BUILT_IN[0]);

        let id = ps.duplicate("paper", Lang::En).unwrap();
        assert!(ps.update(&id, |p| {
            p.paper_width = 30;
            p.margin = 50.0;
            p.id = "other".into();
        }));
        let p = ps.resolve(&id);
        assert_eq!((p.paper_width, p.margin), (30, MARGIN.1), "kept within range, under its id");
        let text = ps.to_toml().unwrap();
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("presets.toml");
        fsx::write_atomic(&path, text.as_bytes()).unwrap();
        let (back, err) = FocusPresets::load_from(&path);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(back, ps, "the change is what is written");

        assert!(ps.remove(&id));
        assert_eq!(ps.resolve(&id).id, PAPER, "the default gone, Paper is used");
    }

    #[test]
    fn local_originals_are_read_only_and_copies_share_the_artwork() {
        let d = tempfile::TempDir::new().unwrap();
        let dir = d.path();
        let pack = dir.join("collection");
        std::fs::create_dir(&pack).unwrap();
        let file = keep_image(&pack, b"photo", "jpg").unwrap();
        let original =
            FocusPreset { name: "Grove".into(), frame: FrameStyle::Lattice, ruled: true, ..with_image("grove", &file) };
        let contents = FocusPresets::new(vec![original.clone()]).to_toml().unwrap();
        std::fs::write(pack.join("presets.toml"), &contents).unwrap();
        let (mut ps, err) = FocusPresets::load_dir(dir);
        assert!(err.is_none());
        assert_eq!(ps.get("grove"), Some(&original));
        assert!(!ps.is_editable("grove"));
        assert!(!ps.update("grove", |p| p.ruled = false));
        assert!(!ps.remove("grove"));

        let id = ps.duplicate("grove", Lang::En).unwrap();
        assert!(ps.is_editable(&id));
        assert!(ps.update(&id, |p| p.trim = 0xC0FFEE));
        let path = dir.join("presets.toml");
        std::fs::write(&path, ps.to_toml().unwrap()).unwrap();
        let (mut back, err) = FocusPresets::load_dir(dir);
        assert!(err.is_none());
        assert_eq!(back, ps);
        assert_eq!(back.user().len(), 1);
        assert_eq!(back.resolve(&id).backdrop, original.backdrop);
        assert!(back.remove(&id));
        assert!(back.unused_images(&ps).is_empty());
        assert_eq!(back.resolve("grove"), &original);
        assert_eq!(std::fs::read_to_string(pack.join("presets.toml")).unwrap(), contents);
    }

    #[test]
    fn a_broken_collection_cannot_block_or_replace_personal_presets() {
        let d = tempfile::TempDir::new().unwrap();
        let pack = d.path().join("collection");
        std::fs::create_dir(&pack).unwrap();
        std::fs::write(d.path().join("presets.toml"), "[[preset]]\nid='shared'\nname='Mine'").unwrap();
        std::fs::write(pack.join("presets.toml"), "[[preset]]\nid='shared'\n[[preset]]\nid='bad'\nframe='?'").unwrap();
        let (ps, err) = FocusPresets::load_dir(d.path());
        assert!(err.is_none());
        assert_eq!(ps.resolve("shared").name, "Mine");
        assert!(ps.is_editable("shared"));
        assert_eq!(ps.all().count(), BUILT_IN.len() + 1);
    }

    #[test]
    fn an_image_is_kept_once_under_a_name_from_its_content() {
        let d = tempfile::TempDir::new().unwrap();
        let dir = d.path().join("focus");
        let a = keep_image(&dir, b"one image", "JPG").unwrap();
        assert!(a.ends_with(".jpg") && a.len() == 20, "{a}");
        assert_eq!(std::fs::read(dir.join(&a)).unwrap(), b"one image");
        assert_eq!(keep_image(&dir, b"one image", "jpg").unwrap(), a, "the same image is the same file");
        let b = keep_image(&dir, b"another", "png").unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        assert_eq!(image_path(&dir, &a), Some(dir.join(&a)));
        for not_bare in ["", "../settings.toml", "sub/x.jpg", "/etc/passwd"] {
            assert_eq!(image_path(&dir, not_bare), None, "{not_bare:?}");
        }
    }

    fn with_image(id: &str, file: &str) -> FocusPreset {
        let backdrop = Backdrop::Image { file: file.into(), fit: Fit::Cover, position: centred(), dim: 0.0, blur: 0.0 };
        FocusPreset { id: id.into(), backdrop, ..FocusPreset::default() }
    }

    #[test]
    fn only_images_ruqoku_kept_that_no_preset_shows_are_removed() {
        let d = tempfile::TempDir::new().unwrap();
        let dir = d.path();
        let [a, b, c, loose] = [b"a".as_slice(), b"b", b"c", b"loose"].map(|bytes| keep_image(dir, bytes, "jpg").unwrap());
        for f in ["lamp.jpg", "presets.toml"] {
            fsx::write_atomic(&dir.join(f), b"x").unwrap();
        }
        let before = FocusPresets::new(vec![
            with_image("one", &a),
            with_image("two", &b),
            with_image("three", &b),
            with_image("four", &c),
            with_image("five", &c),
            with_image("lamp", "lamp.jpg"),
            with_image("odd", "presets.toml"),
        ]);
        let mut after = before.clone();
        after.remove("one");
        after.update("two", |p| p.backdrop = Backdrop::Color(0));
        after.remove("three");
        after.remove("four");
        after.remove("lamp");
        after.remove("odd");
        let mut gone = vec![a, b];
        gone.sort();
        assert_eq!(after.unused_images(&before), gone, "five still shows c; the others are not names Ruqoku gave");

        remove_images(dir, &after.unused_images(&before));
        remove_images(dir, &["../outside.jpg".to_string()]);
        let mut left: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        let mut want = vec![c, loose, "lamp.jpg".to_string(), "presets.toml".to_string()];
        want.sort();
        assert_eq!(left, want, "an image no preset ever showed stays");
    }

    #[test]
    fn an_image_goes_only_once_the_presets_that_named_it_are_written() {
        let d = tempfile::TempDir::new().unwrap();
        let (dir, path) = (d.path(), d.path().join("presets.toml"));
        let kept = keep_image(dir, b"photo", "png").unwrap();
        let before = FocusPresets::new(vec![with_image("one", &kept)]);
        fsx::write_atomic(&path, before.to_toml().unwrap().as_bytes()).unwrap();
        let mut after = before.clone();
        after.remove("one");
        let mut op = after.save(&before, &path, dir).unwrap();
        let failed = crate::journal::run(&mut op, &fsx::FailAt(fsx::Step::Rename), &mut Vec::new());
        assert!(failed.is_err());
        assert!(dir.join(&kept).is_file(), "presets.toml still names it");
        assert_eq!(FocusPresets::load_from(&path).0, before);
        crate::journal::run(&mut op, &fsx::Real, &mut Vec::new()).unwrap();
        assert_eq!(FocusPresets::load_from(&path).0, after);
        assert!(!dir.join(&kept).exists(), "written, the image goes");
    }

    #[test]
    fn a_missing_file_means_none() {
        let d = tempfile::TempDir::new().unwrap();
        let (ps, err) = FocusPresets::load_from(&d.path().join("focus").join("presets.toml"));
        assert!(err.is_none());
        assert_eq!(ps.all().count(), BUILT_IN.len());
    }
}
