use std::num::NonZeroUsize;
use std::str::FromStr;

use toml_edit::{ArrayOfTables, DocumentMut, Item as TItem, Table, value};

use super::custom::{ChoiceOption, CustomField, CustomFieldKind, CustomFieldType};
use super::item::{AssetName, ItemId};
use super::{APP_VERSION, FORMAT, ValueKind, WritingMode};
use crate::export::ExportOptions;
use crate::focus::Backdrop;
use crate::i18n::Lang;
use crate::names::RubyRule;
use crate::settings::{AppSettings, AssistSettings, Palette};
use crate::targets::{ProjectTargets, SessionTarget, WeekdaySet};
use crate::timestamp::{self, Timestamp};
use crate::util;

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("{0}")]
    Syntax(#[from] toml_edit::TomlError),
    #[error("the format version is missing")]
    MissingFormat,
    #[error("format {format} written by Ruqoku {written_by}")]
    NewerFormat { format: i64, written_by: String },
    #[error("the {0} root is missing")]
    MissingRoot(&'static str),
    #[error("the {0} root is not a valid item ID")]
    InvalidRoot(&'static str),
    #[error("invalid project tree: {0}")]
    InvalidTree(String),
}

/// A label. Items refer to it by `id`, so a rename touches no item file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub id: String,
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub id: String,
    pub name: String,
}

/// The colours new labels, collections and choice options are given in
/// turn: muted mid tones, so a mark in one reads as a category
/// rather than an alarm, and holds on both the light and the dark theme.
pub const VALUE_COLORS: [&str; 8] =
    ["#577FB7", "#589367", "#B8464E", "#D9813F", "#8F73B0", "#C3A537", "#49919C", "#B36B91"];

/// The colours new keywords are given in turn: greyer tones than
/// the labels', and none a default label uses, so a keyword never reads as
/// a label.
pub const KEYWORD_COLORS: [&str; 8] =
    ["#6E7F96", "#5F8F86", "#9A7A55", "#8C6A84", "#7C8A4E", "#5D6FA0", "#7A7069", "#A3685A"];

/// The palette a new value of `kind` takes its colour from.
pub fn value_colors(kind: ValueKind) -> &'static [&'static str] {
    match kind {
        ValueKind::Keyword => &KEYWORD_COLORS,
        ValueKind::Label | ValueKind::Status => &VALUE_COLORS,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyword {
    pub id: String,
    pub name: String,
    /// `#RRGGBB`, or empty before one is assigned.
    pub color: String,
}

/// A project's regular editor, independent of the application's Focus
/// presets. A missing palette follows the application for that theme.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorAppearance {
    pub palette_light: Option<Palette>,
    pub palette_dark: Option<Palette>,
    pub backdrop: Option<Backdrop>,
    /// Only applied when a backdrop is present.
    pub paper_opacity: u8,
}

impl Default for EditorAppearance {
    fn default() -> Self {
        Self { palette_light: None, palette_dark: None, backdrop: None, paper_opacity: 90 }
    }
}

impl EditorAppearance {
    pub fn palette(&self, app: &AppSettings, dark: bool) -> Palette {
        if dark {
            self.palette_dark.unwrap_or(app.palette_dark)
        } else {
            self.palette_light.unwrap_or(app.palette_light)
        }
    }

    fn read(t: &dyn toml_edit::TableLike) -> Self {
        let percent =
            |key: &str, default| t.get(key).and_then(TItem::as_integer).map_or(default, |n| n.clamp(0, 100) as u8);
        let file = t.get("backdrop_image").and_then(TItem::as_str).and_then(AssetName::parse);
        let backdrop = if let Some(file) = file {
            Some(Backdrop::Image {
                file: file.as_str().to_owned(),
                fit: named(t.get("fit")).unwrap_or_default(),
                position: [percent("position_x", 50), percent("position_y", 50)],
                dim: f32::from(percent("darken", 0)) / 100.0,
                blur: f32::from(percent("blur", 0)),
            })
        } else {
            t.get("backdrop_color").and_then(TItem::as_str).and_then(|v| {
                let hex = v.strip_prefix('#').unwrap_or(v);
                if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                u32::from_str_radix(hex, 16).ok().map(Backdrop::Color)
            })
        };
        Self {
            palette_light: named(t.get("palette_light")),
            palette_dark: named(t.get("palette_dark")),
            paper_opacity: percent("paper_opacity", Self::default().paper_opacity),
            backdrop,
        }
    }

    fn write(&self, d: &mut DocumentMut) {
        let mut t = d.get("editor").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
        for (key, palette) in [("palette_light", self.palette_light), ("palette_dark", self.palette_dark)] {
            if let Some(palette) = palette {
                t[key] = value(util::name_of(&palette));
            } else if named::<Palette>(t.get(key)).is_some() {
                t.remove(key);
            }
        }
        for key in
            ["backdrop_color", "backdrop_image", "fit", "position_x", "position_y", "darken", "blur", "paper_opacity"]
        {
            t.remove(key);
        }
        if let Some(backdrop) = &self.backdrop {
            t["paper_opacity"] = value(i64::from(self.paper_opacity));
            match backdrop {
                Backdrop::Color(rgb) => t["backdrop_color"] = value(format!("#{rgb:06X}")),
                Backdrop::Image { file, fit, position, dim, blur } => {
                    t["backdrop_image"] = value(file);
                    t["fit"] = value(util::name_of(fit));
                    t["position_x"] = value(i64::from(position[0]));
                    t["position_y"] = value(i64::from(position[1]));
                    t["darken"] = value((dim * 100.0).round() as i64);
                    t["blur"] = value(blur.round() as i64);
                }
            }
        }
        if t.is_empty() {
            d.remove("editor");
        } else {
            d["editor"] = TItem::Table(t);
        }
    }
}

/// The manifest, with unknown keys preserved.
#[derive(Clone, Debug)]
pub struct Manifest {
    toml: DocumentMut,
    pub templates: Vec<super::DocumentTemplate>,
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover: Option<AssetName>,
    /// None when the file names no moment; what it holds is kept.
    pub created: Option<Timestamp>,
    pub primary_count: crate::count::CountBasis,
    pub default_mode: WritingMode,
    pub editor: EditorAppearance,
    pub keep_explicit_marks: bool,
    pub narou_emphasis: char,
    pub separator_blank_lines: usize,
    pub separator_line: String,
    pub manuscript: ItemId,
    pub research: ItemId,
    pub trash: ItemId,
    /// Whether the project uses the application's typing-assist defaults.
    pub use_app_assists: bool,
    /// Project-level typing-assist overrides, applied when `use_app_assists` is false.
    pub assists: Option<AssistSettings>,
    /// Manuscript and session targets.
    pub targets: ProjectTargets,
    /// Where a name written with ruby is given it.
    pub name_ruby: RubyRule,
    /// The renamable titles of the label and status fields.
    pub label_title: String,
    pub status_title: String,
    pub labels: Vec<Label>,
    pub statuses: Vec<Status>,
    pub keywords: Vec<Keyword>,
    pub custom_fields: Vec<CustomField>,
}

impl Manifest {
    pub(super) fn from_older_template(&self) -> bool {
        self.toml.get("format").and_then(|v| v.as_integer()) == Some(1)
    }

    pub(super) fn new(title: &str, mode: WritingMode, roots: [ItemId; 3], lang: Lang) -> Manifest {
        const LABELS: [(&str, &str); 6] = [
            ("label.red", "#B8464E"),
            ("label.orange", "#D9813F"),
            ("label.yellow", "#C3A537"),
            ("label.green", "#589367"),
            ("label.blue", "#577FB7"),
            ("label.purple", "#8F73B0"),
        ];
        const STATUSES: [&str; 4] = ["status.todo", "status.draft", "status.revising", "status.done"];
        let [manuscript, research, trash] = roots;
        Manifest {
            toml: DocumentMut::new(),
            templates: Vec::new(),
            id: super::naming::project_id(title),
            title: title.to_string(),
            author: String::new(),
            cover: None,
            created: Some(Timestamp::now()),
            primary_count: Default::default(),
            default_mode: mode,
            editor: EditorAppearance::default(),
            keep_explicit_marks: false,
            narou_emphasis: '・',
            separator_blank_lines: 1,
            separator_line: String::new(),
            manuscript,
            research,
            trash,
            use_app_assists: true,
            assists: None,
            targets: ProjectTargets::default(),
            name_ruby: RubyRule::First,
            label_title: lang.t("field.label"),
            status_title: lang.t("field.status"),
            labels: LABELS
                .iter()
                .enumerate()
                .map(|(i, (k, c))| Label {
                    id: format!("lbl-{:02}", i + 1),
                    name: lang.t(k),
                    color: c.to_string(),
                })
                .collect(),
            statuses: STATUSES
                .iter()
                .enumerate()
                .map(|(i, k)| Status { id: format!("st-{:02}", i + 1), name: lang.t(k) })
                .collect(),
            keywords: Vec::new(),
            custom_fields: Vec::new(),
        }
    }

    pub fn export_options(&self) -> ExportOptions {
        ExportOptions {
            primary_count: self.primary_count,
            keep_explicit_marks: self.keep_explicit_marks,
            narou_emphasis: self.narou_emphasis,
            separator_blank_lines: self.separator_blank_lines,
            separator_line: self.separator_line.clone(),
            crlf: false,
            bom: false,
            comments: crate::export::CommentExport::Omit,
        }
    }

    /// The effective typing-assist settings for this project: the
    /// application's when `use_app_assists` is on, otherwise the project's
    /// overrides.
    pub fn effective_assists(&self, app: &AssistSettings) -> AssistSettings {
        if self.use_app_assists {
            app.clone()
        } else {
            self.assists.clone().unwrap_or_else(|| app.clone())
        }
    }

    pub fn label(&self, id: &str) -> Option<&Label> {
        self.labels.iter().find(|l| l.id == id)
    }

    pub fn status(&self, id: &str) -> Option<&Status> {
        self.statuses.iter().find(|s| s.id == id)
    }

    pub fn keyword(&self, id: &str) -> Option<&Keyword> {
        self.keywords.iter().find(|k| k.id == id)
    }

    pub fn custom_field(&self, id: &str) -> Option<&CustomField> {
        self.custom_fields.iter().find(|f| f.id == id)
    }

    pub fn custom_field_named(&self, name: &str) -> Option<&str> {
        self.custom_fields.iter().find(|f| f.name == name).map(|f| f.id.as_str())
    }

    pub fn fresh_custom_field_name(&self, base: &str) -> String {
        fresh(base, |name| self.custom_field_named(name).is_some())
    }

    pub fn fresh_choice_option_name(&self, field_id: &str, base: &str) -> String {
        let opts = self.custom_field(field_id).map(|f| f.kind.options()).unwrap_or(&[]);
        fresh(base, |name| opts.iter().any(|o| o.name == name))
    }

    pub fn fresh_choice_option_color(&self, field_id: &str) -> &'static str {
        let opts = self.custom_field(field_id).map(|f| f.kind.options()).unwrap_or(&[]);
        free_color(&VALUE_COLORS, &opts.iter().map(|o| o.color.as_deref()).collect::<Vec<_>>())
    }

    /// The values of `kind` as (ID, name, colour), in order. Statuses have
    /// no colour.
    pub fn values(&self, kind: ValueKind) -> Vec<(&str, &str, Option<&str>)> {
        match kind {
            ValueKind::Label => self.labels.iter().map(|v| (&*v.id, &*v.name, Some(&*v.color))).collect(),
            ValueKind::Status => self.statuses.iter().map(|v| (&*v.id, &*v.name, None)).collect(),
            ValueKind::Keyword => self.keywords.iter().map(|v| (&*v.id, &*v.name, Some(&*v.color))).collect(),
        }
    }

    pub(super) fn value_mut(&mut self, kind: ValueKind, id: &str) -> Option<(&mut String, Option<&mut String>)> {
        match kind {
            ValueKind::Label => self.labels.iter_mut().find(|v| v.id == id).map(|v| (&mut v.name, Some(&mut v.color))),
            ValueKind::Status => self.statuses.iter_mut().find(|v| v.id == id).map(|v| (&mut v.name, None)),
            ValueKind::Keyword => {
                self.keywords.iter_mut().find(|v| v.id == id).map(|v| (&mut v.name, Some(&mut v.color)))
            }
        }
    }

    /// The ID of the value of `kind` named `name`.
    pub fn value_named(&self, kind: ValueKind, name: &str) -> Option<&str> {
        self.values(kind).into_iter().find(|(_, n, _)| *n == name).map(|(id, _, _)| id)
    }

    /// `base`, or the first of "`base` 2", "`base` 3"… that no value of
    /// `kind` is named.
    pub fn fresh_name(&self, kind: ValueKind, base: &str) -> String {
        fresh(base, |name| self.value_named(kind, name).is_some())
    }

    /// The colour a new label or keyword takes: the first of
    /// its [`value_colors`] that no value of `kind` has, else the next in turn.
    pub fn fresh_color(&self, kind: ValueKind) -> &'static str {
        free_color(value_colors(kind), &self.values(kind).iter().map(|v| v.2).collect::<Vec<_>>())
    }

    pub(super) fn to_toml(&self) -> String {
        self.to_document().to_string()
    }

    pub(super) fn to_document(&self) -> DocumentMut {
        let mut d = self.toml.clone();
        super::templates::write_templates(&self.templates, &mut d);
        d["format"] = value(FORMAT);
        d["id"] = value(&self.id);
        d["title"] = value(&self.title);
        d["author"] = value(&self.author);
        if let Some(cover) = &self.cover {
            d["cover"] = value(cover.as_str());
        } else {
            d.remove("cover");
        }
        if let Some(t) = self.created {
            d["created"] = t.to_toml();
        }
        d["app_version"] = value(APP_VERSION);
        let tbl = |d: &mut DocumentMut, k: &str| {
            if !d.contains_table(k) {
                d[k] = TItem::Table(Table::new());
            }
        };
        tbl(&mut d, "writing");
        tbl(&mut d, "posting");
        if let Some(t) = d["posting"].as_table_like_mut() {
            t.remove("sites");
        }
        d["writing"]["primary_count"] = value(util::name_of(&self.primary_count));
        d["writing"]["default_mode"] = value(util::name_of(&self.default_mode));
        self.editor.write(&mut d);
        d["posting"]["keep_explicit_marks"] = value(self.keep_explicit_marks);
        d["posting"]["narou_emphasis"] = value(self.narou_emphasis.to_string());
        tbl(&mut d, "export");
        d["export"]["separator_blank_lines"] = value(self.separator_blank_lines as i64);
        d["export"]["separator_line"] = value(&self.separator_line);
        tbl(&mut d, "assists");
        d["assists"]["use_app_defaults"] = value(self.use_app_assists);
        if let Some(t) = d.get_mut("assists").and_then(|v| v.as_table_mut()) {
            write_assists(t, self.assists.as_ref());
        }
        write_targets(&mut d, &self.targets);
        tbl(&mut d, "names");
        d["names"]["ruby"] = value(util::name_of(&self.name_ruby));
        tbl(&mut d, "fields");
        d["fields"]["label_title"] = value(&self.label_title);
        d["fields"]["status_title"] = value(&self.status_title);
        write_rows(&mut d, "labels", self.labels.iter().map(|l| (&l.id, vec![("name", &l.name), ("color", &l.color)])));
        write_rows(&mut d, "statuses", self.statuses.iter().map(|s| (&s.id, vec![("name", &s.name)])));
        write_rows(
            &mut d,
            "keywords",
            self.keywords.iter().map(|k| (&k.id, vec![("name", &k.name), ("color", &k.color)])),
        );
        write_custom_fields(&mut d, &self.custom_fields);
        tbl(&mut d, "roots");
        d["roots"]["manuscript"] = value(self.manuscript.as_str());
        d["roots"]["research"] = value(self.research.as_str());
        d["roots"]["trash"] = value(self.trash.as_str());
        d
    }

    pub(super) fn from_toml(s: &str, lang: Lang) -> Result<Manifest, ManifestError> {
        Self::from_document(DocumentMut::from_str(s)?, lang)
    }

    pub(super) fn from_document(mut d: DocumentMut, lang: Lang) -> Result<Manifest, ManifestError> {
        d.remove("items");
        d.remove("collection");
        d.remove("next_item");
        let format = d.get("format").and_then(|v| v.as_integer()).ok_or(ManifestError::MissingFormat)?;
        if format > FORMAT {
            let by = d.get("app_version").and_then(|v| v.as_str()).unwrap_or("?").to_string();
            return Err(ManifestError::NewerFormat { format, written_by: by });
        }
        let get = |t: &str, k: &str| d.get(t).and_then(|x| x.get(k));
        let s_of = |v: Option<&TItem>| v.and_then(|x| x.as_str()).map(str::to_string);
        let root = |k: &'static str| match get("roots", k).and_then(|v| v.as_str()) {
            None => Err(ManifestError::MissingRoot(k)),
            Some(id) => ItemId::parse(id).ok_or(ManifestError::InvalidRoot(k)),
        };
        let row = |t: &Table, k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        Ok(Manifest {
            id: s_of(d.get("id")).unwrap_or_else(|| s_of(d.get("title")).unwrap_or_else(|| "Project".into())),
            title: s_of(d.get("title")).unwrap_or_default(),
            author: s_of(d.get("author")).unwrap_or_default(),
            cover: d.get("cover").and_then(TItem::as_str).and_then(AssetName::parse),
            created: Timestamp::from_toml(d.get("created")),
            primary_count: named(get("writing", "primary_count")).unwrap_or_default(),
            default_mode: named(get("writing", "default_mode")).unwrap_or_default(),
            editor: d.get("editor").and_then(TItem::as_table_like).map(EditorAppearance::read).unwrap_or_default(),
            keep_explicit_marks: get("posting", "keep_explicit_marks").and_then(|v| v.as_bool()).unwrap_or(false),
            narou_emphasis: s_of(get("posting", "narou_emphasis")).and_then(|s| s.chars().next()).unwrap_or('・'),
            separator_blank_lines: get("export", "separator_blank_lines")
                .and_then(|v| v.as_integer())
                .unwrap_or(1)
                .clamp(0, 20) as usize,
            separator_line: s_of(get("export", "separator_line")).unwrap_or_default(),
            use_app_assists: get("assists", "use_app_defaults").and_then(|v| v.as_bool()).unwrap_or(true),
            assists: d.get("assists").and_then(|v| v.as_table_like()).and_then(read_assists),
            targets: d.get("targets").and_then(|v| v.as_table_like()).map(read_targets).unwrap_or_default(),
            name_ruby: named(get("names", "ruby")).unwrap_or_default(),
            manuscript: root("manuscript")?,
            research: root("research")?,
            trash: root("trash")?,
            label_title: s_of(get("fields", "label_title")).unwrap_or_else(|| lang.t("field.label")),
            status_title: s_of(get("fields", "status_title")).unwrap_or_else(|| lang.t("field.status")),
            labels: rows(&d, "labels")
                .map(|(id, t)| Label { id, name: row(t, "name"), color: row(t, "color") })
                .collect(),
            statuses: rows(&d, "statuses").map(|(id, t)| Status { id, name: row(t, "name") }).collect(),
            keywords: rows(&d, "keywords")
                .map(|(id, t)| Keyword { id, name: row(t, "name"), color: row(t, "color") })
                .collect(),
            custom_fields: read_custom_fields(&d),
            templates: super::templates::read_templates(&d),
            toml: d,
        })
    }
}

/// `base`, or the first of "`base` 2", "`base` 3"… that is not `taken`.
fn fresh(base: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") })
        .find(|name| !taken(name))
        .expect("a free name")
}

/// The first of `palette` that no colour in `used` matches, else the next in turn.
fn free_color(palette: &'static [&'static str], used: &[Option<&str>]) -> &'static str {
    let taken = |c: &str| used.iter().any(|u| u.is_some_and(|u| u.eq_ignore_ascii_case(c)));
    palette.iter().find(|c| !taken(c)).copied().unwrap_or(palette[used.len() % palette.len()])
}

fn named<T: serde::de::DeserializeOwned>(v: Option<&TItem>) -> Option<T> {
    v?.as_str().and_then(util::from_name)
}

fn rows<'a>(d: &'a DocumentMut, key: &str) -> impl Iterator<Item = (String, &'a Table)> {
    let mut seen = Vec::new();
    d.get(key).and_then(|v| v.as_array_of_tables()).into_iter().flat_map(|a| a.iter()).filter_map(move |t| {
        let id = t.get("id")?.as_str()?.to_string();
        if seen.contains(&id) {
            return None;
        }
        seen.push(id.clone());
        Some((id, t))
    })
}

/// Puts a table and every table within it at `at`, so that they are
/// written together, in the order they are held.
pub(super) fn place(t: &mut Table, at: Option<isize>) {
    t.set_position(at);
    for (_, item) in t.iter_mut() {
        match item {
            TItem::Table(t) => place(t, at),
            TItem::ArrayOfTables(a) => a.iter_mut().for_each(|t| place(t, at)),
            _ => {}
        }
    }
}

fn write_rows<'a>(
    d: &mut DocumentMut,
    key: &str,
    entries: impl Iterator<Item = (&'a String, Vec<(&'static str, &'a String)>)>,
) {
    let old: Vec<(String, Table)> = rows(d, key).map(|(id, t)| (id, t.clone())).collect();
    // Tables are written in the order of the positions they were read at, so
    // every row takes the place where the array began and keeps its turn
    // when the rows were reordered.
    let at = old.iter().filter_map(|(_, t)| t.position()).min();
    let mut out = ArrayOfTables::new();
    for (id, fields) in entries {
        let mut t = old.iter().find(|(o, _)| o == id).map(|(_, t)| t.clone()).unwrap_or_default();
        place(&mut t, at);
        t["id"] = value(id);
        for (k, v) in fields {
            t[k] = value(v);
        }
        out.push(t);
    }
    if out.is_empty() {
        d.remove(key);
    } else {
        d[key] = TItem::ArrayOfTables(out);
    }
}

fn read_custom_fields(d: &DocumentMut) -> Vec<CustomField> {
    rows(d, "custom_fields")
        .filter_map(|(id, t)| {
            let field_type = CustomFieldType::from_toml_name(t.get("type")?.as_str()?)?;
            let name = t.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let mut kind = CustomFieldKind::from_type(field_type);
            if let CustomFieldKind::Choice(opts) = &mut kind {
                *opts = read_choice_options(t);
            }
            Some(CustomField { id, name, kind })
        })
        .collect()
}

fn read_choice_options(t: &Table) -> Vec<ChoiceOption> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut push = |tbl: &dyn toml_edit::TableLike| {
        let Some(id) = tbl.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) else {
            return;
        };
        if seen.iter().any(|s| s == id) {
            return;
        }
        seen.push(id.to_string());
        let name = tbl.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let color = tbl.get("color").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
        out.push(ChoiceOption { id: id.to_string(), name, color });
    };
    if let Some(arr) = t.get("options").and_then(|v| v.as_array()) {
        for elem in arr.iter() {
            if let Some(inline) = elem.as_inline_table() {
                push(inline);
            }
        }
    } else if let Some(arr) = t.get("options").and_then(|v| v.as_array_of_tables()) {
        for tbl in arr.iter() {
            push(tbl);
        }
    }
    out
}

fn existing_option_tables(t: &Table) -> Vec<(String, toml_edit::InlineTable)> {
    let mut out = Vec::new();
    if let Some(arr) = t.get("options").and_then(|v| v.as_array()) {
        for elem in arr.iter() {
            if let Some(inline) = elem.as_inline_table()
                && let Some(id) = inline.get("id").and_then(|v| v.as_str())
            {
                out.push((id.to_string(), inline.clone()));
            }
        }
    } else if let Some(arr) = t.get("options").and_then(|v| v.as_array_of_tables()) {
        for tbl in arr.iter() {
            if let Some(id) = tbl.get("id").and_then(|v| v.as_str()) {
                let mut inline = toml_edit::InlineTable::new();
                for (k, v) in tbl.iter() {
                    if let Some(val) = v.as_value() {
                        inline.insert(k, val.clone());
                    }
                }
                out.push((id.to_string(), inline));
            }
        }
    }
    out
}

fn write_custom_fields(d: &mut DocumentMut, fields: &[CustomField]) {
    let old: Vec<(String, Table)> = rows(d, "custom_fields").map(|(id, t)| (id, t.clone())).collect();
    let at = old.iter().filter_map(|(_, t)| t.position()).min();
    let mut out = ArrayOfTables::new();
    for field in fields {
        let mut t = old.iter().find(|(o, _)| o == &field.id).map(|(_, t)| t.clone()).unwrap_or_default();
        place(&mut t, at);
        t["id"] = value(&field.id);
        t["name"] = value(&field.name);
        t["type"] = value(field.kind.field_type().toml_name());
        if let CustomFieldKind::Choice(opts) = &field.kind {
            let old_opts = existing_option_tables(&t);
            let mut arr = toml_edit::Array::new();
            for opt in opts {
                let mut inline = old_opts
                    .iter()
                    .find(|(oid, _)| oid == &opt.id)
                    .map(|(_, tbl)| tbl.clone())
                    .unwrap_or_default();
                inline.insert("id", toml_edit::Value::from(opt.id.as_str()));
                inline.insert("name", toml_edit::Value::from(opt.name.as_str()));
                match opt.color.as_deref().filter(|c| !c.is_empty()) {
                    Some(c) => {
                        inline.insert("color", toml_edit::Value::from(c));
                    }
                    None => {
                        inline.remove("color");
                    }
                }
                inline.fmt();
                arr.push(inline);
            }
            t["options"] = value(arr);
        }
        out.push(t);
    }
    for (id, mut t) in old {
        let is_unknown_type = t
            .get("type")
            .and_then(|v| v.as_str())
            .is_some_and(|s| CustomFieldType::from_toml_name(s).is_none());
        if is_unknown_type && !fields.iter().any(|f| f.id == id) {
            place(&mut t, at);
            out.push(t);
        }
    }
    if out.is_empty() {
        d.remove("custom_fields");
    } else {
        d["custom_fields"] = TItem::ArrayOfTables(out);
    }
}

const ASSIST_KEYS: &[&str] = &[
    "bracket_pairing",
    "pairs",
    "wrap_selection",
    "convert_notation",
    "substitute_marks",
    "space_after_marks",
    "indent_manuscript",
    "indent_elsewhere",
    "indent_suppressing",
    "indent_pasted",
    "warn_period",
    "warn_closing",
    "warn_paired_marks",
    "warn_spacing",
    "warn_indent",
    "warn_trailing",
    "tab_inserts",
];

fn write_assists(t: &mut Table, assists: Option<&AssistSettings>) {
    let Some(a) = assists else {
        for &k in ASSIST_KEYS {
            t.remove(k);
        }
        return;
    };
    t["bracket_pairing"] = value(a.bracket_pairing);
    t["pairs"] = value(&a.pairs);
    t["wrap_selection"] = value(a.wrap_selection);
    t["convert_notation"] = value(a.convert_notation);
    t["substitute_marks"] = value(a.substitute_marks);
    t["space_after_marks"] = value(a.space_after_marks);
    t["indent_manuscript"] = value(a.indent_manuscript);
    t["indent_elsewhere"] = value(a.indent_elsewhere);
    match &a.indent_suppressing {
        Some(s) => t["indent_suppressing"] = value(s),
        None => {
            t.remove("indent_suppressing");
        }
    }
    t["indent_pasted"] = value(a.indent_pasted);
    t["warn_period"] = value(a.warn_period);
    t["warn_closing"] = value(&a.warn_closing);
    t["warn_paired_marks"] = value(a.warn_paired_marks);
    t["warn_spacing"] = value(a.warn_spacing);
    t["warn_indent"] = value(a.warn_indent);
    t["warn_trailing"] = value(a.warn_trailing);
    t["tab_inserts"] = value(util::name_of(&a.tab_inserts));
}

fn read_assists(t: &dyn toml_edit::TableLike) -> Option<AssistSettings> {
    let use_app = t.get("use_app_defaults").and_then(|v| v.as_bool()).unwrap_or(true);
    let any = ASSIST_KEYS.iter().any(|k| t.get(k).is_some());
    if use_app && !any {
        return None;
    }
    let d = AssistSettings::default();
    let b = |k: &str, def: bool| t.get(k).and_then(|v| v.as_bool()).unwrap_or(def);
    let s = |k: &str, def: String| t.get(k).and_then(|v| v.as_str()).map(str::to_string).unwrap_or(def);
    Some(AssistSettings {
        bracket_pairing: b("bracket_pairing", d.bracket_pairing),
        pairs: s("pairs", d.pairs),
        wrap_selection: b("wrap_selection", d.wrap_selection),
        convert_notation: b("convert_notation", d.convert_notation),
        substitute_marks: b("substitute_marks", false),
        space_after_marks: b("space_after_marks", false),
        indent_manuscript: b("indent_manuscript", d.indent_manuscript),
        indent_elsewhere: b("indent_elsewhere", d.indent_elsewhere),
        indent_suppressing: t.get("indent_suppressing").and_then(|v| v.as_str()).map(str::to_string),
        indent_pasted: b("indent_pasted", d.indent_pasted),
        warn_period: b("warn_period", d.warn_period),
        warn_closing: s("warn_closing", d.warn_closing),
        warn_paired_marks: b("warn_paired_marks", d.warn_paired_marks),
        warn_spacing: b("warn_spacing", d.warn_spacing),
        warn_indent: b("warn_indent", d.warn_indent),
        warn_trailing: b("warn_trailing", d.warn_trailing),
        tab_inserts: named(t.get("tab_inserts")).unwrap_or(d.tab_inserts),
    })
}

fn write_targets(d: &mut DocumentMut, targets: &ProjectTargets) {
    let mut tbl = d.get("targets").cloned().and_then(|t| t.into_table().ok()).unwrap_or_default();
    match targets.manuscript {
        Some(n) => tbl["manuscript"] = value(n.get() as i64),
        None => {
            tbl.remove("manuscript");
        }
    }
    match targets.deadline {
        Some(day) => tbl["deadline"] = timestamp::day_to_toml(day),
        None => {
            tbl.remove("deadline");
        }
    }
    if targets.writing_days == WeekdaySet::ALL {
        tbl.remove("writing_days");
    } else {
        tbl["writing_days"] = value(targets.writing_days.to_toml_names().into_iter().collect::<toml_edit::Array>());
    }
    match targets.session {
        Some(SessionTarget::Fixed(n)) => tbl["session"] = value(n.get() as i64),
        Some(SessionTarget::Daily) => tbl["session"] = value("daily"),
        None => {
            tbl.remove("session");
        }
    }
    if tbl.is_empty() {
        d.remove("targets");
    } else {
        d["targets"] = TItem::Table(tbl);
    }
}

fn read_targets(t: &dyn toml_edit::TableLike) -> ProjectTargets {
    let manuscript =
        t.get("manuscript").and_then(|v| v.as_integer()).and_then(|n| usize::try_from(n).ok()).and_then(NonZeroUsize::new);
    let deadline = timestamp::day_from_toml(t.get("deadline"));
    let writing_days = match t.get("writing_days").and_then(|v| v.as_array()) {
        Some(arr) => WeekdaySet::from_toml_names(arr.iter().filter_map(|v| v.as_str())),
        None => WeekdaySet::ALL,
    };
    let session = t.get("session").and_then(|v| {
        if let Some(n) = v.as_integer() {
            usize::try_from(n).ok().and_then(SessionTarget::fixed)
        } else if v.as_str() == Some("daily") {
            Some(SessionTarget::Daily)
        } else {
            None
        }
    });
    ProjectTargets { manuscript, deadline, writing_days, session }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::TabInserts;

    #[test]
    fn the_regular_editor_inherits_each_palette_until_overridden_and_keeps_only_the_current_backdrop() {
        let roots = [ItemId::generate(), ItemId::generate(), ItemId::generate()];
        let mut m = Manifest::new("作品", WritingMode::Vertical, roots, Lang::Ja);
        let app = AppSettings { palette_light: Palette::White, palette_dark: Palette::Black, ..Default::default() };
        let base = m.to_toml();
        assert!(!base.contains("[editor]"));
        m = Manifest::from_toml(&base, Lang::Ja).unwrap();
        assert_eq!(m.editor.palette(&app, false), Palette::White);
        assert_eq!(m.editor.palette(&app, true), Palette::Black);
        m.editor.palette_light = Some(Palette::Sepia);
        m.editor.backdrop = Some(Backdrop::Image {
            file: "sky.png".to_owned(),
            fit: crate::focus::Fit::Contain,
            position: [20, 75],
            dim: 0.35,
            blur: 12.0,
        });
        m.editor.paper_opacity = 65;
        let mut back = Manifest::from_toml(&m.to_toml(), Lang::Ja).unwrap();
        assert_eq!(back.editor, m.editor);
        assert_eq!(back.editor.palette(&app, false), Palette::Sepia);
        assert_eq!(back.editor.palette(&app, true), Palette::Black);
        back.editor.backdrop = Some(Backdrop::Color(0x057afd));
        back.editor.palette_light = None;
        back.editor.palette_dark = Some(Palette::Dark);
        let text = back.to_toml();
        assert!(!text.contains("sky.png") && !text.contains("position_x"));
        let mut again = Manifest::from_toml(&text, Lang::Ja).unwrap();
        assert_eq!(again.editor, back.editor);
        again.editor = EditorAppearance::default();
        assert!(!again.to_toml().contains("[editor]"));
    }

    #[test]
    fn invalid_editor_values_are_bounded_or_ignored_and_unknown_settings_survive() {
        let text = r##"
            format = 1
            [roots]
            manuscript = "m"
            research = "r"
            trash = "t"
            [editor]
            future_key = true
            palette_light = "future"
            backdrop_image = "../other.png"
            backdrop_color = "#abcdef0"
            paper_opacity = -1
        "##;
        let m = Manifest::from_toml(text, Lang::En).unwrap();
        assert_eq!(m.editor.palette_light, None);
        assert_eq!(m.editor.backdrop, None);
        assert_eq!(m.editor.paper_opacity, 0);
        assert!(m.to_toml().contains("future_key = true"));
        assert!(m.to_toml().contains("palette_light = \"future\""));
    }

    #[test]
    fn project_assists_override_round_trips_and_stays_compatible() {
        let roots = [ItemId::generate(), ItemId::generate(), ItemId::generate()];
        let mut m = Manifest::new("作品", WritingMode::Vertical, roots, Lang::Ja);
        assert!(m.use_app_assists);
        assert!(m.assists.is_none());
        let app = AssistSettings { pairs: "「」".into(), ..AssistSettings::default() };
        assert_eq!(m.effective_assists(&app), app);

        let toml = m.to_toml();
        let back = Manifest::from_toml(&toml, Lang::Ja).unwrap();
        assert!(back.use_app_assists && back.assists.is_none());

        // Project overrides replace app defaults when use_app_assists is off.
        m.use_app_assists = false;
        m.assists = Some(AssistSettings {
            bracket_pairing: false,
            pairs: "「」『』".into(),
            indent_manuscript: false,
            indent_elsewhere: true,
            indent_suppressing: Some("「".into()),
            indent_pasted: true,
            warn_period: false,
            warn_closing: "」".into(),
            warn_paired_marks: false,
            warn_spacing: false,
            warn_indent: false,
            warn_trailing: false,
            tab_inserts: TabInserts::Tab,
            ..AssistSettings::default()
        });
        let back = Manifest::from_toml(&m.to_toml(), Lang::Ja).unwrap();
        assert!(!back.use_app_assists);
        assert_eq!(back.assists, m.assists);
        assert_eq!(back.effective_assists(&app), m.assists.clone().unwrap());
    }

    #[test]
    fn the_rule_for_ruby_on_names_round_trips_and_defaults_to_the_first() {
        let roots = [ItemId::generate(), ItemId::generate(), ItemId::generate()];
        let mut m = Manifest::new("作品", WritingMode::Vertical, roots, Lang::Ja);
        assert_eq!(m.name_ruby, RubyRule::First);
        let toml = m.to_toml();
        assert!(toml.contains("[names]\nruby = \"first\""), "{toml}");
        m.name_ruby = RubyRule::Every;
        let toml = m.to_toml();
        assert_eq!(Manifest::from_toml(&toml, Lang::Ja).unwrap().name_ruby, RubyRule::Every);
        for unknown in ["ruby = \"often\"", "ruby = 2", ""] {
            let old = toml.replace("ruby = \"every\"", unknown);
            assert_eq!(Manifest::from_toml(&old, Lang::Ja).unwrap().name_ruby, RubyRule::First, "{unknown}");
        }
    }

    #[test]
    fn count_basis_round_trips_and_saving_drops_old_site_choices() {
        let roots = [ItemId::generate(), ItemId::generate(), ItemId::generate()];
        let new = Manifest::new("作品", WritingMode::Vertical, roots, Lang::Ja).to_toml();
        assert!(new.contains("primary_count = \"no_whitespace\""));
        let missing = new.replace("primary_count = \"no_whitespace\"", "");
        assert_eq!(Manifest::from_toml(&missing, Lang::Ja).unwrap().primary_count, crate::count::CountBasis::NoWhitespace);
        let new = new.replace("no_whitespace", "all");
        let old = new
            .replace("keep_explicit_marks = false", "sites = [\"kakuyomu\"]\nkeep_explicit_marks = true\nfuture = 1");
        assert!(old.contains("primary_count") && old.contains("sites"), "{old}");
        let m = Manifest::from_toml(&old, Lang::Ja).unwrap();
        assert!(m.keep_explicit_marks, "the rest of [posting] still reads");
        let kept = new.replace("keep_explicit_marks = false", "keep_explicit_marks = true\nfuture = 1");
        assert_eq!(m.to_toml(), kept, "the site choices go and everything else stays");
    }

    #[test]
    fn project_targets_toml_round_trip_and_unknown_keys() {
        use crate::targets::Weekday;
        use crate::timestamp::Day;

        let roots = [ItemId::generate(), ItemId::generate(), ItemId::generate()];
        let mut m = Manifest::new("作品", WritingMode::Vertical, roots, Lang::Ja);
        assert_eq!(m.targets, ProjectTargets::default());
        let initial = m.to_toml();
        assert!(!initial.contains("[targets]"), "{initial}");

        let deadline = Day::from_calendar_date(2027, time::Month::March, 31).unwrap();
        m.targets = ProjectTargets {
            manuscript: NonZeroUsize::new(120_000),
            deadline: Some(deadline),
            writing_days: WeekdaySet::ALL.with(Weekday::Sun, false),
            session: SessionTarget::fixed(2000),
        };
        let toml = m.to_toml();
        assert!(toml.contains("manuscript = 120000"), "{toml}");
        assert!(toml.contains("deadline = 2027-03-31"), "{toml}");
        assert!(!toml.contains("\"2027-03-31\""), "deadline should be a TOML local date: {toml}");
        assert!(toml.contains("session = 2000"), "{toml}");
        let back = Manifest::from_toml(&toml, Lang::Ja).unwrap();
        assert_eq!(back.targets, m.targets);

        let with_extra = toml
            .replace("session = 2000", "session = \"daily\"\nfuture_target_key = \"keep\"")
            .replace("deadline = 2027-03-31", "deadline = \"2027-03-31\"");
        let mut back = Manifest::from_toml(&with_extra, Lang::Ja).unwrap();
        assert_eq!(back.targets.session, Some(SessionTarget::Daily));
        assert_eq!(back.targets.deadline, Some(deadline));
        let rewritten = back.to_toml();
        assert!(rewritten.contains("session = \"daily\""), "{rewritten}");
        assert!(rewritten.contains("deadline = 2027-03-31"), "{rewritten}");
        assert!(rewritten.contains("future_target_key = \"keep\""), "{rewritten}");

        back.targets = ProjectTargets::default();
        let kept_unknown = back.to_toml();
        assert!(kept_unknown.contains("[targets]") && kept_unknown.contains("future_target_key = \"keep\""), "{kept_unknown}");
        assert!(!kept_unknown.contains("manuscript = 120000"), "{kept_unknown}");
        assert!(!kept_unknown.contains("deadline"), "{kept_unknown}");
        assert!(!kept_unknown.contains("writing_days"), "{kept_unknown}");
        assert!(!kept_unknown.contains("session"), "{kept_unknown}");

        m.targets = ProjectTargets::default();
        let cleared = m.to_toml();
        assert!(!cleared.contains("[targets]"), "{cleared}");

        m.targets.writing_days = WeekdaySet::EMPTY;
        let empty_days = Manifest::from_toml(&m.to_toml(), Lang::Ja).unwrap();
        assert_eq!(empty_days.targets.writing_days, WeekdaySet::EMPTY);
    }

    #[test]
    fn custom_fields_toml_round_trip_unknown_keys_dedup_and_reordering() {
        let roots = [ItemId::generate(), ItemId::generate(), ItemId::generate()];
        let mut m = Manifest::new("作品", WritingMode::Vertical, roots, Lang::Ja);
        assert!(m.custom_fields.is_empty());
        assert!(!m.to_toml().contains("[[custom_fields]]"));

        m.custom_fields = vec![
            CustomField { id: "cf-text".into(), name: "メモ".into(), kind: CustomFieldKind::Text },
            CustomField { id: "cf-num".into(), name: "話数".into(), kind: CustomFieldKind::Number },
            CustomField { id: "cf-date".into(), name: "作中日付".into(), kind: CustomFieldKind::Date },
            CustomField { id: "cf-check".into(), name: "校正済".into(), kind: CustomFieldKind::Checkbox },
            CustomField {
                id: "cf-choice".into(),
                name: "場所".into(),
                kind: CustomFieldKind::Choice(vec![
                    ChoiceOption { id: "opt-01".into(), name: "京都".into(), color: Some("#8E6FD8".into()) },
                    ChoiceOption { id: "opt-02".into(), name: "東京".into(), color: None },
                ]),
            },
        ];

        let toml = m.to_toml();
        assert!(toml.contains("[[custom_fields]]"), "{toml}");
        assert!(toml.contains("color = \"#8E6FD8\""), "{toml}");
        assert!(!toml.contains("opt-02\", name = \"東京\", color"), "{toml}");

        let back = Manifest::from_toml(&toml, Lang::Ja).unwrap();
        assert_eq!(back.custom_fields, m.custom_fields);
        assert_eq!(back.custom_field("cf-choice").unwrap().option("opt-01").unwrap().name, "京都");
        assert_eq!(back.fresh_custom_field_name("場所"), "場所 2");
        assert_eq!(back.fresh_custom_field_name("新規"), "新規");
        assert_eq!(back.fresh_choice_option_name("cf-choice", "京都"), "京都 2");
        assert_eq!(back.fresh_choice_option_color("cf-choice"), VALUE_COLORS[0]);

        let mut doc: DocumentMut = toml.parse().unwrap();
        let arr = doc["custom_fields"].as_array_of_tables_mut().unwrap();
        arr.get_mut(0).unwrap()["future_attr"] = value("keep-me");
        let mut dup = Table::new();
        dup["id"] = value("cf-text");
        dup["name"] = value("重複");
        dup["type"] = value("text");
        arr.push(dup);
        let mut unknown_ty = Table::new();
        unknown_ty["id"] = value("cf-future");
        unknown_ty["name"] = value("URL");
        unknown_ty["type"] = value("url");
        arr.push(unknown_ty);
        let mut missing_ty = Table::new();
        missing_ty["id"] = value("cf-broken");
        missing_ty["name"] = value("壊れ");
        arr.push(missing_ty);

        let mut loaded = Manifest::from_toml(&doc.to_string(), Lang::Ja).unwrap();
        assert_eq!(loaded.custom_fields.len(), 5);
        assert_eq!(loaded.custom_fields[0].name, "メモ");

        let first = loaded.custom_fields.remove(0);
        loaded.custom_fields.push(first);
        let rewritten = loaded.to_toml();
        assert!(rewritten.contains("future_attr = \"keep-me\""), "{rewritten}");
        assert!(rewritten.contains("type = \"url\""), "{rewritten}");
        assert!(!rewritten.contains("cf-broken"), "{rewritten}");
        let reloaded = Manifest::from_toml(&rewritten, Lang::Ja).unwrap();
        assert_eq!(
            reloaded.custom_fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            vec!["cf-num", "cf-date", "cf-check", "cf-choice", "cf-text"]
        );

        let aot_toml = format!(
            "{}\n[[custom_fields]]\nid = \"cf-aot\"\nname = \"季節\"\ntype = \"choice\"\n\
             [[custom_fields.options]]\nid = \"s1\"\nname = \"春\"\ncolor = \"#4FA36B\"\n\
             [[custom_fields.options]]\nid = \"s1\"\nname = \"重複\"\n\
             [[custom_fields.options]]\nid = \"s2\"\nname = \"冬\"\ncolor = \"\"\n",
            Manifest::new("x", WritingMode::Vertical, [ItemId::generate(), ItemId::generate(), ItemId::generate()], Lang::Ja).to_toml()
        );
        let aot = Manifest::from_toml(&aot_toml, Lang::Ja).unwrap();
        assert_eq!(
            aot.custom_field("cf-aot").unwrap().kind.options(),
            &[
                ChoiceOption { id: "s1".into(), name: "春".into(), color: Some("#4FA36B".into()) },
                ChoiceOption { id: "s2".into(), name: "冬".into(), color: None },
            ]
        );
    }
}
