//! Application settings, stored as `settings.toml` in the configuration
//! folder, and the application folders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::assists::AssistConfig;
use crate::doc::ExplicitMark;
use crate::font::FamilyId;
use crate::i18n::Lang;
use crate::project::WritingMode;
use crate::project::backup::BackupSettings;
use crate::text::Strictness;
use crate::theme::{BuiltIn, Color, Colors, OwnTheme, Theme};
use crate::warnings::Checks;

pub mod paths {
    use std::path::{Path, PathBuf};

    fn home() -> PathBuf {
        dirs::home_dir().unwrap_or_else(std::env::temp_dir)
    }

    pub fn config_dir() -> PathBuf {
        if let Some(p) = std::env::var_os("RUQOKU_CONFIG_DIR") {
            return PathBuf::from(p);
        }
        #[cfg(target_os = "macos")]
        return home().join("Library/Application Support/Ruqoku");
        #[cfg(target_os = "windows")]
        return dirs::config_dir().unwrap_or_else(home).join("Ruqoku");
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        return dirs::config_dir().unwrap_or_else(|| home().join(".config")).join("ruqoku");
    }

    pub fn state_dir() -> PathBuf {
        if let Some(p) = std::env::var_os("RUQOKU_STATE_DIR") {
            return PathBuf::from(p);
        }
        #[cfg(target_os = "macos")]
        return config_dir();
        #[cfg(target_os = "windows")]
        return dirs::data_local_dir().unwrap_or_else(home).join("Ruqoku");
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        return dirs::state_dir().unwrap_or_else(|| home().join(".local/state")).join("ruqoku");
    }

    pub fn log_dir() -> PathBuf {
        #[cfg(target_os = "macos")]
        return home().join("Library/Logs/Ruqoku");
        #[cfg(not(target_os = "macos"))]
        return state_dir().join("logs");
    }

    pub fn fonts_dir() -> PathBuf {
        config_dir().join("fonts")
    }

    /// The folder a new project or a saved copy is offered first: the
    /// documents folder, else the home folder, else the current one.
    pub fn documents_dir() -> PathBuf {
        if let Some(p) = std::env::var_os("RUQOKU_DOCUMENTS_DIR") {
            return PathBuf::from(p);
        }
        dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."))
    }

    /// A path for where there is little room: outside Windows, `~` stands for
    /// the home folder.
    pub fn shown(path: &Path) -> String {
        let home = dirs::home_dir().filter(|_| !cfg!(windows));
        match home.and_then(|home| path.strip_prefix(home).ok()) {
            Some(rest) => PathBuf::from("~").join(rest).display().to_string(),
            None => path.display().to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// An accent chosen over the theme's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    Blue,
    Indigo,
    Purple,
    Pink,
    Red,
    Orange,
    Green,
    Teal,
}

impl Accent {
    pub const ALL: [Accent; 8] = [
        Accent::Blue,
        Accent::Indigo,
        Accent::Purple,
        Accent::Pink,
        Accent::Red,
        Accent::Orange,
        Accent::Green,
        Accent::Teal,
    ];
    pub fn rgb(self) -> u32 {
        match self {
            Accent::Blue => 0x3A69A8,
            Accent::Indigo => 0x5B5FC7,
            Accent::Purple => 0x8B5CC6,
            Accent::Pink => 0xC8558F,
            Accent::Red => 0xB54A32,
            Accent::Orange => 0xD07A2C,
            Accent::Green => 0x3E9A5A,
            Accent::Teal => 0x2C9A97,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Accent::Blue => "accent.blue",
            Accent::Indigo => "accent.indigo",
            Accent::Purple => "accent.purple",
            Accent::Pink => "accent.pink",
            Accent::Red => "accent.red",
            Accent::Orange => "accent.orange",
            Accent::Green => "accent.green",
            Accent::Teal => "accent.teal",
        }
    }
}

/// The typeface of the interface's Japanese.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceFont {
    #[default]
    BizUdGothic,
    NotoSansJp,
}

impl InterfaceFont {
    pub const ALL: [InterfaceFont; 2] = [InterfaceFont::BizUdGothic, InterfaceFont::NotoSansJp];

    /// The name it is sold under, which is the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            InterfaceFont::BizUdGothic => "BIZ UDゴシック",
            InterfaceFont::NotoSansJp => "Noto Sans JP",
        }
    }
}

/// The notes written in the margin over the line they belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeadNotes {
    pub synopsis: bool,
    pub revisions: bool,
    pub foreshadowing: bool,
    /// Links, and the pictures set beside a passage.
    pub links: bool,
    /// `None`: in full, or as marks where the window has no room for that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin: Option<HeadMargin>,
}

impl Default for HeadNotes {
    fn default() -> Self {
        HeadNotes { synopsis: true, revisions: true, foreshadowing: true, links: true, margin: None }
    }
}

/// How much room the notes in the margin have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadMargin {
    Full,
    /// Six characters to a line, over vertical text. Beside horizontal lines
    /// it is no different.
    Low,
    /// A round mark for each line that has notes, in place of the notes.
    Marks,
}

impl HeadMargin {
    pub const ALL: [HeadMargin; 3] = [HeadMargin::Full, HeadMargin::Low, HeadMargin::Marks];

    /// What a page has while the writer chose nothing. `tight`: notes in full
    /// would leave too little for its text.
    pub fn unchosen(tight: bool) -> HeadMargin {
        if tight { HeadMargin::Marks } else { HeadMargin::Full }
    }

    pub fn key(self) -> &'static str {
        match self {
            HeadMargin::Full => "head_notes.full",
            HeadMargin::Low => "head_notes.low",
            HeadMargin::Marks => "head_notes.marks",
        }
    }
}

/// How tall the band under the text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandHeight {
    #[default]
    Full,
    Low,
    Slim,
}

impl BandHeight {
    pub const ALL: [BandHeight; 3] = [BandHeight::Full, BandHeight::Low, BandHeight::Slim];
}

/// Horizontal-in-vertical.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tcy {
    Off,
    #[default]
    TwoDigits,
    UpToThreeDigits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabInserts {
    #[default]
    FullWidthSpace,
    Tab,
    Nothing,
}

/// How a row of the side panel shows its item's label colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeLabel {
    /// The kind icon in the label's colour.
    #[default]
    Icon,
    /// A tint over the whole row.
    Tint,
}

/// What the badge at the end of a row of the side panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeBadge {
    #[default]
    None,
    /// The characters of the item and its descendants, on the project's primary count.
    Chars,
    Status,
    /// Progress toward the item's document target.
    Target,
}

/// How the Continuous view draws a boundary between documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryStyle {
    /// A hairline across the line, in the secondary ink.
    #[default]
    Line,
    /// Extra space only.
    Space,
}

/// How a card shows its item's label colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardLabel {
    /// A stripe along the card's leading edge.
    #[default]
    Stripe,
    /// A tint over the whole card.
    Tint,
}

/// Which side a row of cards starts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridDirection {
    /// The side the book is bound on. Files from before there was this choice
    /// name the default of that time, chosen or not.
    #[default]
    #[serde(alias = "left_to_right")]
    Binding,
    #[serde(rename = "from_left")]
    LeftToRight,
    RightToLeft,
}

impl GridDirection {
    /// Whether a row starts at the right in a book bound for `mode`.
    pub fn rtl(self, mode: WritingMode) -> bool {
        match self {
            GridDirection::Binding => mode == WritingMode::Vertical,
            GridDirection::LeftToRight => false,
            GridDirection::RightToLeft => true,
        }
    }
}

/// Half the space between two lines holds the ruby and some air, so a ruled
/// line can run exactly between them.
pub const DEFAULT_LINE_SPACING: f32 = 2.2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeAppearance {
    pub font: FamilyId,
    pub size: f32,
    pub line_spacing: f32,
    pub letter_spacing: f32,
    /// Fit to pane with an upper limit (`true`), or fixed (`false`).
    pub fit: bool,
    pub line_length: u32,
}

impl ModeAppearance {
    pub fn default_for(mode: WritingMode) -> Self {
        match mode {
            WritingMode::Vertical => ModeAppearance {
                font: FamilyId::default(),
                size: 20.0,
                line_spacing: DEFAULT_LINE_SPACING,
                letter_spacing: 0.0,
                fit: true,
                line_length: 40,
            },
            WritingMode::Horizontal => ModeAppearance {
                font: FamilyId::default(),
                size: 18.0,
                line_spacing: DEFAULT_LINE_SPACING,
                letter_spacing: 0.0,
                fit: true,
                line_length: 40,
            },
        }
    }
    pub fn clamped(&self) -> Self {
        ModeAppearance {
            font: self.font.clone(),
            size: finite_or(self.size, 18.0).clamp(10.0, 48.0),
            line_spacing: finite_or(self.line_spacing, DEFAULT_LINE_SPACING).clamp(1.5, 3.0),
            letter_spacing: finite_or(self.letter_spacing, 0.0).clamp(0.0, 0.2),
            fit: self.fit,
            line_length: self.line_length.clamp(10, 80),
        }
    }
}

fn finite_or(v: f32, d: f32) -> f32 {
    if v.is_finite() { v } else { d }
}

impl Default for ModeAppearance {
    fn default() -> Self {
        Self::default_for(WritingMode::Vertical)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistSettings {
    pub bracket_pairing: bool,
    /// The enabled pairs as a string of open/close characters, e.g. `「」『』`.
    pub pairs: String,
    pub wrap_selection: bool,
    pub convert_notation: bool,
    pub substitute_marks: bool,
    pub space_after_marks: bool,
    pub indent_manuscript: bool,
    pub indent_elsewhere: bool,
    /// `None`: the opening brackets of the enabled pairs.
    pub indent_suppressing: Option<String>,
    pub indent_pasted: bool,
    pub warn_period: bool,
    pub warn_closing: String,
    pub warn_paired_marks: bool,
    pub warn_spacing: bool,
    pub warn_indent: bool,
    pub warn_trailing: bool,
    pub tab_inserts: TabInserts,
}

impl Default for AssistSettings {
    fn default() -> Self {
        AssistSettings {
            bracket_pairing: true,
            pairs: "「」『』（）【】".into(),
            wrap_selection: true,
            convert_notation: true,
            substitute_marks: true,
            space_after_marks: true,
            indent_manuscript: true,
            indent_elsewhere: false,
            indent_suppressing: None,
            indent_pasted: false,
            warn_period: true,
            warn_closing: "」』".into(),
            warn_paired_marks: true,
            warn_spacing: true,
            warn_indent: true,
            warn_trailing: true,
            tab_inserts: TabInserts::FullWidthSpace,
        }
    }
}

impl AssistSettings {
    pub fn pair_list(&self) -> Vec<(char, char)> {
        let cs: Vec<char> = self.pairs.chars().filter(|c| !c.is_whitespace()).collect();
        cs.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect()
    }

    pub fn suppressing(&self) -> Vec<char> {
        match &self.indent_suppressing {
            Some(s) => s.chars().filter(|c| !c.is_whitespace()).collect(),
            None => self.pair_list().into_iter().map(|p| p.0).collect(),
        }
    }

    pub fn checks(&self, manuscript: bool) -> Checks {
        Checks {
            closing: self.warn_closing.chars().filter(|c| self.warn_period && !c.is_whitespace()).collect(),
            paired_marks: self.warn_paired_marks,
            spacing: self.warn_spacing,
            indent: (manuscript && self.warn_indent).then(|| self.suppressing()),
            trailing: self.warn_trailing,
        }
    }

    /// The assist configuration for a document; `indent` is resolved by the caller.
    pub fn config(&self, indent: bool, manuscript: bool) -> AssistConfig {
        AssistConfig {
            bracket_pairing: self.bracket_pairing,
            wrap_selection: self.wrap_selection,
            pairs: self.pair_list(),
            convert_notation: self.convert_notation,
            substitute_marks: manuscript && self.substitute_marks,
            space_after_marks: manuscript && self.space_after_marks,
            indent,
            indent_suppressing: self.suppressing(),
        }
    }
}

/// The range of automatic snapshots kept per document.
pub const SNAPSHOT_LIMIT: (u32, u32) = (1, 999);
/// The range of the hour a writing day starts at.
pub const DAY_START_HOUR: (u8, u8) = (0, 23);
/// The range of reading speed in characters per minute.
pub const READING_SPEED: (u32, u32) = (100, 5000);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// `None`: follow the system language.
    pub language: Option<Lang>,
    pub reopen_last: bool,
    /// Share the open manuscript's progress with the local Discord client.
    pub discord_presence: bool,
    pub discord_project_title: bool,
    /// `None`: the theme's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<Accent>,
    /// Whether the light side or the dark side is shown.
    pub theme: ThemeChoice,
    /// The id of the theme whose light side is worn.
    pub theme_light: String,
    /// The id of the theme whose dark side is worn. `None`: the same one's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_dark: Option<String>,
    /// The dark side lies on a page of plain black.
    pub theme_black: bool,
    /// The themes the writer made.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub own_themes: Vec<OwnTheme>,
    pub interface_font: InterfaceFont,
    pub vertical: ModeAppearance,
    pub horizontal: ModeAppearance,
    /// Draw a line between every two lines of text.
    pub ruled_lines: bool,
    pub head_notes: HeadNotes,
    /// `None`: as tall as the window has room for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band_height: Option<BandHeight>,
    /// Show the folders on the spine as icons rather than by name.
    pub spine_icons: bool,
    pub caret_blink: bool,
    pub caret_width: f32,
    pub highlight_current_line: bool,
    pub show_title: bool,
    /// The caret's line is kept at the centre of the editor.
    pub typewriter_scrolling: bool,
    /// Draw faint marks for spaces, tabs and paragraph ends.
    pub show_invisibles: bool,
    /// Draw faint boxes for full-width spaces only.
    pub show_fullwidth_spaces: bool,
    /// Underline the names of the project's name pages in the prose.
    pub underline_names: bool,
    /// Underline a name wherever it stands, not only where a document first
    /// uses it.
    pub underline_every_name: bool,
    pub strictness: Strictness,
    pub hanging: bool,
    pub tcy: Tcy,
    pub standard_mark_vertical: ExplicitMark,
    pub standard_mark_horizontal: ExplicitMark,
    pub assists: AssistSettings,
    pub tree_label: TreeLabel,
    pub tree_badge: TreeBadge,
    /// Each document's title on its boundary in the Continuous view.
    pub continuous_titles: bool,
    pub continuous_boundary: BoundaryStyle,
    /// Clicking a document in the side panel that the active pane's
    /// Continuous view shows scrolls to it rather than leaving the view.
    pub tree_click_scrolls: bool,
    /// How a card shows its item's label colour.
    pub cards_label: CardLabel,
    /// Which side a row of cards starts on.
    pub cards_direction: GridDirection,
    /// An automatic snapshot before the first edit of each day.
    pub snapshot_daily: bool,
    /// How many automatic snapshots each document keeps.
    pub snapshot_limit: u32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub backups: BTreeMap<String, BackupSettings>,
    /// Show a one-time notice when a target is reached.
    pub notify_target: bool,
    /// Local hour (0–23) when a writing day begins.
    pub day_start_hour: u8,
    /// Automatically restart the session when the writing day changes.
    pub restart_session_on_day_change: bool,
    /// Reading speed in characters per minute for reading-time estimates.
    pub reading_speed: u32,
    /// The focus-mode preset, by id; one that is gone means Paper.
    pub focus_preset: String,
    /// What a later version keeps here. This one has no use for it, and writes
    /// it back.
    #[serde(flatten)]
    pub rest: toml::Table,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            language: None,
            reopen_last: true,
            discord_presence: false,
            discord_project_title: false,
            accent: None,
            theme: ThemeChoice::System,
            theme_light: Theme::default().id().to_owned(),
            theme_dark: None,
            theme_black: false,
            own_themes: Vec::new(),
            interface_font: InterfaceFont::default(),
            vertical: ModeAppearance::default_for(WritingMode::Vertical),
            horizontal: ModeAppearance::default_for(WritingMode::Horizontal),
            ruled_lines: true,
            head_notes: HeadNotes::default(),
            band_height: None,
            spine_icons: false,
            caret_blink: true,
            caret_width: 2.0,
            highlight_current_line: false,
            show_title: true,
            typewriter_scrolling: false,
            show_invisibles: false,
            show_fullwidth_spaces: false,
            underline_names: true,
            underline_every_name: false,
            strictness: Strictness::Strict,
            hanging: true,
            tcy: Tcy::TwoDigits,
            standard_mark_vertical: ExplicitMark::SesameFilled,
            standard_mark_horizontal: ExplicitMark::DotFilled,
            assists: AssistSettings::default(),
            tree_label: TreeLabel::Icon,
            tree_badge: TreeBadge::Status,
            continuous_titles: true,
            continuous_boundary: BoundaryStyle::Line,
            tree_click_scrolls: true,
            cards_label: CardLabel::Stripe,
            cards_direction: GridDirection::Binding,
            snapshot_daily: false,
            snapshot_limit: 20,
            backups: BTreeMap::new(),
            notify_target: true,
            day_start_hour: 4,
            restart_session_on_day_change: false,
            reading_speed: 500,
            focus_preset: crate::focus::PAPER.into(),
            rest: toml::Table::new(),
        }
    }
}

/// The writer's themes, each under an id of its own, which one written by hand
/// may lack or share. `worn` are the ids the settings point at.
fn told_apart(themes: Vec<OwnTheme>, worn: [Option<&str>; 2]) -> Vec<OwnTheme> {
    let mut all: Vec<OwnTheme> = themes.into_iter().map(OwnTheme::clamped).collect();
    for i in 0..all.len() {
        let id = all[i].id.as_str();
        if id.is_empty() || BuiltIn::from_id(id).is_some() || all[..i].iter().any(|t| t.id == id) {
            all[i].id = OwnTheme::fresh_id(all.iter().map(|t| t.id.as_str()).chain(worn.into_iter().flatten()));
        }
    }
    all
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Parse(#[from] toml::de::Error),
    #[error(transparent)]
    Write(#[from] toml::ser::Error),
}

impl AppSettings {
    pub fn path() -> PathBuf {
        paths::config_dir().join("settings.toml")
    }

    /// Loads settings; a missing or unreadable file gives the defaults
    /// (and the error, so it can be reported). A value this version does not
    /// know, as one from a later version, costs only its own setting: the rest
    /// apply, so scheduled backups go on.
    pub fn load_from(path: &Path) -> (AppSettings, Option<SettingsError>) {
        match std::fs::read_to_string(path) {
            Ok(s) => match toml::from_str::<AppSettings>(&s) {
                Ok(v) => (v.from_before_themes(&s).sanitized(), None),
                Err(e) => (AppSettings::readable_part(&s).from_before_themes(&s).sanitized(), Some(e.into())),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (AppSettings::default(), None),
            Err(e) => (AppSettings::default(), Some(e.into())),
        }
    }

    /// The settings of a file in which some are not valid: each that is, and of
    /// a table or a list that is not, such as the backups or the writer's
    /// themes, each entry that is.
    fn readable_part(s: &str) -> AppSettings {
        use toml::{Table, Value};
        let Ok(table) = toml::from_str::<Table>(s) else { return AppSettings::default() };
        let valid =
            |key: &str, value: Value| Table::from_iter([(key.to_owned(), value)]).try_into::<AppSettings>().is_ok();
        let mut kept = Table::new();
        for (key, mut value) in table {
            if !valid(&key, value.clone()) {
                match &mut value {
                    Value::Table(entries) => {
                        entries.retain(|k, v| valid(&key, Value::Table(Table::from_iter([(k.to_owned(), v.clone())]))));
                    }
                    Value::Array(entries) => entries.retain(|v| valid(&key, Value::Array(vec![v.clone()]))),
                    _ => continue,
                }
                // Where none of it is valid, the setting may be of another kind.
                if !valid(&key, value.clone()) {
                    continue;
                }
            }
            kept.insert(key, value);
        }
        kept.try_into().unwrap_or_default()
    }

    /// Settings saved before there were themes hold every value, chosen or
    /// not. What is still at the default of that time follows the new one, and
    /// black paper becomes a black page. `palette_light`, which only those
    /// files have, tells them from later ones, so it isn't kept, nor is
    /// anything else that only they have.
    fn from_before_themes(mut self, s: &str) -> Self {
        let Ok(table) = toml::from_str::<toml::Table>(s) else { return self };
        let named = |key: &str| table.get(key).and_then(toml::Value::as_str);
        if named("palette_light").is_none() {
            return self;
        }
        self.rest.clear();
        self.accent = self.accent.filter(|a| *a != Accent::Red);
        self.theme_black = named("palette_dark") == Some("black");
        for (mode, was) in [(WritingMode::Vertical, 1.8), (WritingMode::Horizontal, 2.0)] {
            let spacing = &mut self.appearance_mut(mode).line_spacing;
            if (*spacing - was).abs() < 0.01 {
                *spacing = DEFAULT_LINE_SPACING;
            }
        }
        self
    }

    pub fn to_toml(&self) -> Result<String, SettingsError> {
        Ok(toml::to_string_pretty(self)?)
    }

    #[cfg(test)]
    pub fn save_to(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        Ok(crate::fsx::write_atomic(path, self.to_toml()?.as_bytes())?)
    }

    /// Keeps under `now` the backups set up under `earlier`, unless there are
    /// some under it already. Says whether there was anything to move.
    pub fn move_backups(&mut self, earlier: &str, now: &str) -> bool {
        let Some(set_up) = self.backups.remove(earlier) else { return false };
        self.backups.entry(now.to_owned()).or_insert(set_up);
        true
    }

    pub fn sanitized(mut self) -> Self {
        self.vertical = self.vertical.clamped();
        self.horizontal = self.horizontal.clamped();
        self.caret_width = finite_or(self.caret_width, 2.0).clamp(1.0, 4.0);
        self.snapshot_limit = self.snapshot_limit.clamp(SNAPSHOT_LIMIT.0, SNAPSHOT_LIMIT.1);
        for backup in self.backups.values_mut() {
            backup.keep = backup.keep.clamp(1, BackupSettings::MAX_KEEP);
        }
        let own = std::mem::take(&mut self.own_themes);
        self.own_themes = told_apart(own, [Some(self.theme_light.as_str()), self.theme_dark.as_deref()]);
        self.day_start_hour = self.day_start_hour.clamp(DAY_START_HOUR.0, DAY_START_HOUR.1);
        self.reading_speed = self.reading_speed.clamp(READING_SPEED.0, READING_SPEED.1);
        self
    }

    /// The theme worn on one side. One that is gone leaves the default, and a
    /// dark side nobody chose follows the light one.
    pub fn theme_of(&self, dark: bool) -> Theme {
        let find = |id: &str| Theme::find(id, &self.own_themes);
        let chosen = self.theme_dark.as_deref().filter(|_| dark).and_then(find);
        chosen.or_else(|| find(&self.theme_light)).unwrap_or_default()
    }

    /// Wears a theme on one side.
    pub fn wear(&mut self, id: &str, dark: bool) {
        if dark {
            self.theme_dark = Some(id.to_owned());
        } else {
            self.theme_light = id.to_owned();
        }
    }

    /// The colours of one side, as they are drawn.
    pub fn colors(&self, dark: bool) -> Colors {
        let accent = self.accent.map(|a| Color::hex(a.rgb()));
        Colors::new(&self.theme_of(dark), dark, self.theme_black, accent)
    }

    pub fn appearance(&self, mode: WritingMode) -> &ModeAppearance {
        match mode {
            WritingMode::Vertical => &self.vertical,
            WritingMode::Horizontal => &self.horizontal,
        }
    }

    pub fn appearance_mut(&mut self, mode: WritingMode) -> &mut ModeAppearance {
        match mode {
            WritingMode::Vertical => &mut self.vertical,
            WritingMode::Horizontal => &mut self.horizontal,
        }
    }

    pub fn standard_mark(&self, mode: WritingMode) -> ExplicitMark {
        match mode {
            WritingMode::Vertical => self.standard_mark_vertical,
            WritingMode::Horizontal => self.standard_mark_horizontal,
        }
    }

    pub fn effective_lang(&self) -> Lang {
        self.language.unwrap_or_else(crate::i18n::system_lang)
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;

    #[test]
    fn a_dark_side_follows_the_light_one_until_it_is_chosen() {
        let mut s = AppSettings::default();
        assert_eq!((s.theme_of(false).id(), s.theme_of(true).id()), ("wara", "wara"));
        s.wear("matsuba", false);
        assert_eq!(s.theme_of(true).id(), "matsuba");
        s.wear("kon", true);
        s.wear("sakura", false);
        assert_eq!((s.theme_of(false).id(), s.theme_of(true).id()), ("sakura", "kon"));
        s.own_themes.push(OwnTheme::draft("own1".into()));
        s.wear("own1", true);
        assert_eq!(s.theme_of(true).name(), "菖蒲");
        s.own_themes.clear();
        assert_eq!(s.theme_of(true).id(), "sakura", "a theme that is gone leaves the light one");
        s.theme_light = "gone".into();
        assert_eq!(s.theme_of(false).id(), "wara");
        assert_eq!(s.colors(true).page.to_hex(), 0x241E19);
        s.theme_black = true;
        assert_eq!(s.colors(true).page.to_hex(), 0);
    }

    #[test]
    fn rows_of_cards_start_on_the_side_the_book_is_bound_on_unless_told_otherwise() {
        let (tate, yoko) = (WritingMode::Vertical, WritingMode::Horizontal);
        let starts_right = |d: GridDirection| (d.rtl(tate), d.rtl(yoko));
        assert_eq!(starts_right(GridDirection::Binding), (true, false));
        assert_eq!(starts_right(GridDirection::LeftToRight), (false, false));
        assert_eq!(starts_right(GridDirection::RightToLeft), (true, true));
        let read = |s: &str| toml::from_str::<AppSettings>(s).unwrap().cards_direction;
        assert_eq!(read("cards_direction = \"left_to_right\""), GridDirection::Binding, "the default of old files");
        for chosen in [GridDirection::Binding, GridDirection::LeftToRight, GridDirection::RightToLeft] {
            let s = AppSettings { cards_direction: chosen, ..AppSettings::default() };
            assert_eq!(read(&s.to_toml().unwrap()), chosen);
        }
    }

    #[test]
    fn settings_from_before_themes_take_the_new_defaults_they_never_chose() {
        let d = tempfile::TempDir::new().unwrap();
        let p = d.path().join("settings.toml");
        let old = "accent = \"red\"\npalette_light = \"paper\"\npalette_dark = \"black\"\n\
                   [vertical]\nline_spacing = 1.8\n[horizontal]\nline_spacing = 1.6\n";
        std::fs::write(&p, old).unwrap();
        let (s, err) = AppSettings::load_from(&p);
        assert!(err.is_none());
        assert_eq!((s.accent, s.theme_black), (None, true));
        assert_eq!((s.vertical.line_spacing, s.horizontal.line_spacing), (DEFAULT_LINE_SPACING, 1.6));
        let chosen = AppSettings { accent: Some(Accent::Red), ..AppSettings::default() };
        chosen.save_to(&p).unwrap();
        assert_eq!(AppSettings::load_from(&p).0.accent, Some(Accent::Red), "a red chosen since stays");
    }

    #[test]
    fn settings_from_before_themes_keep_what_was_chosen() {
        let d = tempfile::TempDir::new().unwrap();
        let p = d.path().join("settings.toml");
        let old = "theme = \"dark\"\naccent = \"teal\"\npalette_light = \"sepia\"\npalette_dark = \"dark\"\n\
                   tree_badge = \"none\"\ntree_label = \"tint\"\ncards_direction = \"right_to_left\"\n\
                   [vertical]\nsize = 24.0\nline_spacing = 2.0\n[horizontal]\nline_spacing = 2.0\n";
        std::fs::write(&p, old).unwrap();
        let (s, err) = AppSettings::load_from(&p);
        assert!(err.is_none());
        assert_eq!((s.theme, s.accent, s.theme_black), (ThemeChoice::Dark, Some(Accent::Teal), false));
        assert_eq!((s.theme_light.as_str(), s.theme_dark.as_deref()), ("wara", None), "a paper is no theme");
        assert_eq!((s.tree_badge, s.tree_label), (TreeBadge::None, TreeLabel::Tint), "rows without a badge stay so");
        assert_eq!(s.cards_direction, GridDirection::RightToLeft);
        assert_eq!((s.vertical.size, s.vertical.line_spacing), (24.0, 2.0), "the other way of writing had this one");
        assert_eq!(s.horizontal.line_spacing, DEFAULT_LINE_SPACING);
        assert_eq!(s.interface_font, InterfaceFont::BizUdGothic);
        s.save_to(&p).unwrap();
        assert_eq!(AppSettings::load_from(&p).0, s, "it reads the same once it has been saved as a new file");
    }

    #[test]
    fn what_a_later_version_keeps_is_written_back() {
        let d = tempfile::TempDir::new().unwrap();
        let p = d.path().join("settings.toml");
        let later = "reading_speed = 600\nlamp = \"oil\"\nsince = 2027-01-05T06:00:00+09:00\n\
                     [[own_themes]]\nid = \"own1\"\nname = \"茜\"\nhue = 20\nstrength = 60\npaper = 35\ngrain = 3\n\
                     [desk]\nwood = \"桜\"\ndrawers = [1, 2]\n[desk.lamp]\non = true\n";
        std::fs::write(&p, later).unwrap();
        let (mut s, err) = AppSettings::load_from(&p);
        assert!(err.is_none(), "{err:?}");
        s.day_start_hour = 6;
        s.own_themes[0].hue = 30;
        s.save_to(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let (now, was): (toml::Table, toml::Table) = (toml::from_str(&text).unwrap(), toml::from_str(later).unwrap());
        for key in ["lamp", "since", "desk"] {
            assert_eq!(now.get(key), was.get(key), "{text}");
        }
        assert_eq!(now["own_themes"][0]["grain"].as_integer(), Some(3), "{text}");
        assert_eq!(AppSettings::load_from(&p).0, s);
        assert_eq!((s.reading_speed, s.day_start_hour, s.own_themes[0].hue), (600, 6, 30));

        // A value it can't read costs only its own setting, as before.
        std::fs::write(&p, "lamp = \"oil\"\ntheme = \"sepia\"\nreading_speed = 600\n").unwrap();
        let (s, err) = AppSettings::load_from(&p);
        assert!(err.is_some());
        assert_eq!((s.reading_speed, s.rest.len()), (600, 1));
    }

    #[test]
    fn round_trip_and_defaults() {
        let d = tempfile::TempDir::new().unwrap();
        let p = d.path().join("ruqoku").join("settings.toml");
        let (s, err) = AppSettings::load_from(&p);
        assert!(err.is_none());
        assert_eq!(s, AppSettings::default());
        let mut s2 = s.clone();
        s2.language = Some(Lang::Ja);
        s2.discord_presence = true;
        s2.discord_project_title = true;
        s2.vertical.size = 22.0;
        s2.standard_mark_vertical = ExplicitMark::CircleOpen;
        s2.horizontal.font = FamilyId::system("ヒラギノ角ゴシック", Some("W3"));
        s2.highlight_current_line = true;
        s2.typewriter_scrolling = true;
        s2.show_invisibles = true;
        s2.show_fullwidth_spaces = true;
        s2.underline_names = false;
        s2.accent = Some(Accent::Teal);
        s2.own_themes = vec![OwnTheme { bold: true, ..OwnTheme::draft("own1".into()) }, OwnTheme::draft("own2".into())];
        s2.wear("own1", true);
        s2.interface_font = InterfaceFont::NotoSansJp;
        s2.head_notes = HeadNotes { synopsis: false, margin: Some(HeadMargin::Marks), ..HeadNotes::default() };
        s2.band_height = Some(BandHeight::Slim);
        s2.ruled_lines = false;
        s2.spine_icons = true;
        s2.underline_every_name = true;
        s2.tree_label = TreeLabel::Tint;
        s2.tree_badge = TreeBadge::Chars;
        s2.continuous_titles = false;
        s2.continuous_boundary = BoundaryStyle::Space;
        s2.tree_click_scrolls = false;
        s2.cards_label = CardLabel::Tint;
        s2.cards_direction = GridDirection::RightToLeft;
        s2.snapshot_daily = true;
        s2.snapshot_limit = 5;
        s2.notify_target = false;
        s2.day_start_hour = 6;
        s2.restart_session_on_day_change = true;
        s2.reading_speed = 600;
        s2.focus_preset = "night".into();
        s2.save_to(&p).unwrap();
        let (s3, err) = AppSettings::load_from(&p);
        assert!(err.is_none());
        assert_eq!(s3, s2);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("font = \"noto-serif-jp\""), "{text}");
        assert!(text.contains("font = \"system:ヒラギノ角ゴシック::W3\""), "{text}");
        assert!(text.contains("show_invisibles = true"), "{text}");
        assert!(text.contains("show_fullwidth_spaces = true"), "{text}");
        assert!(text.contains("underline_names = false"), "{text}");
        assert!(text.contains("tree_badge = \"chars\""), "{text}");
        assert!(text.contains("continuous_boundary = \"space\""), "{text}");
        assert!(text.contains("cards_label = \"tint\""), "{text}");
        assert!(text.contains("cards_direction = \"right_to_left\""), "{text}");
        assert!(text.contains("notify_target = false"), "{text}");
        assert!(text.contains("day_start_hour = 6"), "{text}");
        assert!(text.contains("restart_session_on_day_change = true"), "{text}");
        assert!(text.contains("reading_speed = 600"), "{text}");
        assert!(text.contains("focus_preset = \"night\""), "{text}");
        std::fs::write(
            &p,
            "tree_badge = \"target\"\nsnapshot_limit = 0\nday_start_hour = 99\nreading_speed = 10\n[vertical]\nsize = 200.0\n",
        )
        .unwrap();
        let (s4, _) = AppSettings::load_from(&p);
        assert_eq!(s4.vertical.size, 48.0);
        assert_eq!((s4.snapshot_limit, s4.snapshot_daily), (1, false));
        assert_eq!(s4.tree_badge, TreeBadge::Target);
        assert_eq!(s4.tree_label, TreeLabel::Icon);
        assert!(s4.notify_target);
        assert_eq!(s4.day_start_hour, DAY_START_HOUR.1);
        assert!(!s4.restart_session_on_day_change);
        assert_eq!(s4.reading_speed, READING_SPEED.0);
        assert_eq!(s4.focus_preset, "paper");
        std::fs::write(&p, "reading_speed = 99999\n").unwrap();
        let (s4_hi, _) = AppSettings::load_from(&p);
        assert_eq!(s4_hi.reading_speed, READING_SPEED.1);
        assert_eq!(s4.vertical.font, FamilyId::Bundled("noto-serif-jp".into()));
        assert!(s4.reopen_last);
        assert!(!s4.discord_presence && !s4.discord_project_title, "nothing is shared with Discord by default");
        assert!(s4.continuous_titles && s4.tree_click_scrolls);
        assert_eq!(s4.continuous_boundary, BoundaryStyle::Line);
        assert_eq!(s4.cards_label, CardLabel::Stripe);
        assert_eq!(s4.cards_direction, GridDirection::Binding);
        assert!(!s4.show_invisibles && !s4.show_fullwidth_spaces);
        assert!(s4.underline_names, "names are underlined unless the writer said otherwise");
        std::fs::write(&p, "this = = no").unwrap();
        let (s5, err) = AppSettings::load_from(&p);
        assert!(err.is_some());
        assert_eq!(s5, AppSettings::default());
    }

    #[test]
    fn a_value_that_cannot_be_read_costs_only_its_own_setting() {
        use crate::project::backup::Schedule;

        let d = tempfile::TempDir::new().unwrap();
        let p = d.path().join("settings.toml");
        std::fs::write(
            &p,
            r#"language = "ja"
accent = "a colour of a later version"
snapshot_limit = "many"
reading_speed = 700
[vertical]
size = 21.0
line_spacing = "wide"
[backups."/novel"]
folder = "/backup"
schedule = "on_close"
keep = 3
[backups."/other"]
folder = "/backup"
schedule = "hourly"
keep = 3
"#,
        )
        .unwrap();
        let (s, err) = AppSettings::load_from(&p);
        assert!(err.is_some(), "it is reported all the same");
        assert_eq!((s.language, s.reading_speed), (Some(Lang::Ja), 700));
        assert_eq!((s.accent, s.snapshot_limit), (AppSettings::default().accent, AppSettings::default().snapshot_limit));
        assert_eq!(s.vertical, ModeAppearance { size: 21.0, ..ModeAppearance::default() });
        assert_eq!(s.backups.keys().collect::<Vec<_>>(), ["/novel"]);
        assert_eq!((s.backups["/novel"].schedule, s.backups["/novel"].keep), (Schedule::OnClose, 3));
    }

    #[test]
    fn a_theme_written_wrongly_by_hand_costs_none_of_the_others() {
        let d = tempfile::TempDir::new().unwrap();
        let p = d.path().join("settings.toml");
        std::fs::write(
            &p,
            r#"language = ["ja"]
theme_light = "own2"
reading_speed = 700
[[own_themes]]
id = "own1"
name = "夜明け"
hue = 700
strength = 60
paper = 35
[[own_themes]]
id = "own9"
name = "濃すぎる"
hue = 20
strength = 600
paper = 35
[[own_themes]]
id = "own1"
name = "朝/焼け"
hue = 20
strength = 101
paper = 35
[[own_themes]]
id = "wara"
name = ""
hue = 325
strength = 60
paper = 35
"#,
        )
        .unwrap();
        let (s, err) = AppSettings::load_from(&p);
        assert!(err.is_some(), "it is reported all the same");
        assert_eq!((s.language, s.reading_speed), (None, 700));
        let themes: Vec<_> = s.own_themes.iter().map(|t| (t.id.as_str(), t.name.as_str(), t.hue, t.strength)).collect();
        // Each can be found by its id, and none is worn in place of one that is gone.
        assert_eq!(themes, [("own1", "夜明け", 340, 60), ("own3", "朝焼け", 20, 100), ("own4", "菖蒲", 325, 60)]);
        assert_eq!(s.theme_of(false).id(), "wara");
        assert_eq!(s.clone().sanitized(), s, "and they keep those ids");
    }

    #[test]
    fn punctuation_assists_default_on_in_manuscripts_only() {
        let a = AssistSettings::default();
        let manuscript = a.config(false, true);
        assert!(manuscript.substitute_marks && manuscript.space_after_marks);
        let other = a.config(true, false);
        assert!(!other.substitute_marks && !other.space_after_marks);
        assert!(a.checks(false).indent.is_none());
    }

    #[test]
    fn pairs() {
        let a = AssistSettings::default();
        assert_eq!(a.pair_list().len(), 4);
        assert_eq!(a.suppressing(), vec!['「', '『', '（', '【']);
    }
}
