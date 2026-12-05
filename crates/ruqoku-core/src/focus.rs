//! Focus-mode appearance presets (§11, FM-4, FM-5, FM-7).
//!
//! Four presets are built in. The user's own are kept in `focus/presets.toml`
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
//! blur = 12.0
//! ```
//!
//! A field left out takes Paper's value.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::font::FamilyId;
use crate::i18n::Lang;
use crate::settings::paths;

/// The id of the preset used when the chosen one is unknown (§15).
pub const PAPER: &str = "paper";

/// What stays at full ink around the caret; the rest is dimmed (FM-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimming {
    #[default]
    None,
    Paragraph,
    Sentence,
    Line,
}

/// How a backdrop image fills the screen (FM-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Tile,
}

/// What surrounds the paper (FM-4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    Color(#[serde(with = "hex")] u32),
    /// A file in the `focus` folder (FM-7), darkened by `dim` (0–1) and
    /// blurred by `blur` pixels.
    Image {
        file: String,
        #[serde(default)]
        fit: Fit,
        #[serde(default)]
        dim: f32,
        #[serde(default)]
        blur: f32,
    },
}

/// The range of the paper's width in characters per line (FM-4).
pub const PAPER_WIDTH: (u16, u16) = (10, 80);
/// The range of the margin beside the text, in characters.
pub const MARGIN: (f32, f32) = (0.0, 10.0);
/// The range of a backdrop's blur in pixels.
pub const BLUR: (f32, f32) = (0.0, 100.0);

/// A named focus-mode appearance (FM-4).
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
    pub backdrop: Backdrop,
    /// Characters per line.
    pub paper_width: u16,
    /// 0–100.
    pub paper_opacity: u8,
    /// Paper beside the text on either side, in characters.
    pub margin: f32,
    /// `None`: the editor's (§5.13).
    pub font: Option<FamilyId>,
    pub size: Option<f32>,
    pub line_spacing: Option<f32>,
    /// ED-21, on by default in focus mode.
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

impl FocusPreset {
    /// Kept within the ranges of FM-4 and §5.13.
    pub fn sanitized(mut self) -> Self {
        self.paper_width = self.paper_width.clamp(PAPER_WIDTH.0, PAPER_WIDTH.1);
        self.paper_opacity = self.paper_opacity.min(100);
        self.margin = finite_in(self.margin, MARGIN, 2.0);
        self.size = self.size.map(|s| finite_in(s, (10.0, 48.0), 18.0));
        self.line_spacing = self.line_spacing.map(|s| finite_in(s, (1.5, 3.0), 1.8));
        if let Backdrop::Image { dim, blur, .. } = &mut self.backdrop {
            *dim = finite_in(*dim, (0.0, 1.0), 0.0);
            *blur = finite_in(*blur, BLUR, 0.0);
        }
        self
    }

    pub fn is_built_in(&self) -> bool {
        BUILT_IN.iter().any(|b| b.id == self.id)
    }

    /// The name to show: a built-in preset's in the interface language (FM-5).
    pub fn display_name(&self, lang: Lang) -> String {
        let key = match self.id.as_str() {
            "paper" => "focus.paper",
            "night" => "focus.night",
            "terminal" => "focus.terminal",
            "mist" => "focus.mist",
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
        backdrop,
        paper_width: 40,
        paper_opacity: 100,
        margin: 2.0,
        font: None,
        size: None,
        line_spacing: None,
        typewriter: true,
        dimming: Dimming::None,
    }
}

/// FM-5: 紙 Paper, 夜 Night, 端末 Terminal and 霞 Mist, whose backdrop ships
/// with the application.
pub static BUILT_IN: LazyLock<[FocusPreset; 4]> = LazyLock::new(|| {
    [
        built_in(PAPER, 0x2A2622, 0xF7F3E8, Backdrop::Color(0xD8D2C4)),
        built_in("night", 0xD4D0C8, 0x17181B, Backdrop::Color(0x0B0C0E)),
        FocusPreset {
            font: Some(FamilyId::Bundled("biz-udgothic".into())),
            ..built_in("terminal", 0x4BE37A, 0x000000, Backdrop::Color(0x000000))
        },
        FocusPreset {
            paper_opacity: 72,
            ..built_in(
                "mist",
                0x23272E,
                0xF5F7FA,
                Backdrop::Image { file: "mist.jpg".into(), fit: Fit::Cover, dim: 0.0, blur: 24.0 },
            )
        },
    ]
});

/// The folder holding the user's presets and backdrop images (§19.9, FM-7).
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

/// The built-in presets, then the user's (FM-5).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FocusPresets {
    user: Vec<FocusPreset>,
}

impl FocusPresets {
    pub fn path() -> PathBuf {
        focus_dir().join("presets.toml")
    }

    /// The user's presets, sanitized; one whose id is empty or already
    /// taken is left out.
    pub fn new(user: Vec<FocusPreset>) -> Self {
        let mut out = FocusPresets::default();
        for p in user {
            let _ = out.add(p);
        }
        out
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

    pub fn load() -> (FocusPresets, Option<PresetsError>) {
        FocusPresets::load_from(&FocusPresets::path())
    }

    /// The text of `presets.toml`, for writing through the save queue (AR-21).
    pub fn to_toml(&self) -> Result<String, PresetsError> {
        Ok(toml::to_string_pretty(&File { preset: &self.user })?)
    }

    pub fn user(&self) -> &[FocusPreset] {
        &self.user
    }

    pub fn all(&self) -> impl Iterator<Item = &FocusPreset> {
        BUILT_IN.iter().chain(&self.user)
    }

    pub fn get(&self, id: &str) -> Option<&FocusPreset> {
        self.all().find(|p| p.id == id)
    }

    /// The preset `id`, or Paper when there is none (§15).
    pub fn resolve(&self, id: &str) -> &FocusPreset {
        self.get(id).unwrap_or(&BUILT_IN[0])
    }

    /// The preset after `id` in [`Self::all`], round to the first.
    pub fn next_after(&self, id: &str) -> &FocusPreset {
        let all: Vec<&FocusPreset> = self.all().collect();
        let at = all.iter().position(|p| p.id == id);
        all[at.map_or(0, |i| (i + 1) % all.len())]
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
        assert_eq!(ids, ["paper", "night", "terminal", "mist"]);
        let names: Vec<String> = ps.all().map(|p| p.display_name(Lang::Ja)).collect();
        assert_eq!(names, ["紙", "夜", "端末", "霞"]);
        let lum = |c: u32| (c >> 16 & 0xFF) + (c >> 8 & 0xFF) + (c & 0xFF);
        let paper = ps.resolve("paper");
        assert!(lum(paper.text) < 150 && lum(paper.paper) > 650, "dark ink on cream");
        let night = ps.resolve("night");
        assert!(lum(night.text) > 550 && lum(night.paper) < 100, "soft white on near-black");
        let terminal = ps.resolve("terminal");
        assert_eq!(terminal.paper, 0);
        assert!(terminal.text >> 8 & 0xFF > 2 * (terminal.text >> 16 & 0xFF), "green on black");
        let mist = ps.resolve("mist");
        assert!(matches!(&mist.backdrop, Backdrop::Image { blur, .. } if *blur > 0.0), "a blurred image");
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
        assert_eq!(ps.next_after("night").id, "terminal");
        assert_eq!(ps.next_after("mist").id, "paper");
        assert_eq!(ps.next_after("gone").id, "paper");
    }

    #[test]
    fn user_presets_round_trip() {
        let mine = FocusPreset {
            id: "evening".into(),
            name: "夕方".into(),
            text: 0xE8E2D6,
            paper: 0x2B2622,
            backdrop: Backdrop::Image { file: "lamp.jpg".into(), fit: Fit::Tile, dim: 0.25, blur: 12.0 },
            paper_width: 36,
            paper_opacity: 80,
            margin: 3.0,
            font: Some(FamilyId::Bundled("klee-one".into())),
            size: Some(20.0),
            line_spacing: Some(2.0),
            typewriter: false,
            dimming: Dimming::Sentence,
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
        assert_eq!(back.next_after("mist").id, "evening");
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
    fn a_missing_file_means_none() {
        let d = tempfile::TempDir::new().unwrap();
        let (ps, err) = FocusPresets::load_from(&d.path().join("focus").join("presets.toml"));
        assert!(err.is_none());
        assert_eq!(ps.all().count(), BUILT_IN.len());
    }
}
