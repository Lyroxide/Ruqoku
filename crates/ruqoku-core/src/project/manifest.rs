use std::str::FromStr;

use toml_edit::{ArrayOfTables, DocumentMut, Item as TItem, Table, value};

use super::item::ItemId;
use super::{APP_VERSION, FORMAT, ValueKind, WritingMode};
use crate::count::CountBasis;
use crate::export::{ExportOptions, Site};
use crate::i18n::Lang;
use crate::settings::AssistSettings;
use crate::timestamp::Timestamp;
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
}

/// A label (MD-1). Items refer to it by `id`, so a rename touches no item file.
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

/// The colours new labels and keywords are given in turn (MD-1, MD-4).
pub const VALUE_COLORS: [&str; 8] =
    ["#5B8DEF", "#4FA36B", "#D9534F", "#E8893A", "#8E6FD8", "#D4B23A", "#3AA7B8", "#C2649A"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyword {
    pub id: String,
    pub name: String,
    /// `#RRGGBB`, or empty before one is assigned.
    pub color: String,
}

/// The manifest, with unknown keys preserved (PF-8).
#[derive(Clone, Debug)]
pub struct Manifest {
    toml: DocumentMut,
    pub id: String,
    pub title: String,
    pub author: String,
    /// None when the file names no moment; what it holds is kept (PF-8).
    pub created: Option<Timestamp>,
    pub default_mode: WritingMode,
    pub primary_count: CountBasis,
    pub sites: Vec<Site>,
    pub keep_explicit_marks: bool,
    pub narou_emphasis: char,
    pub separator_blank_lines: usize,
    pub separator_line: String,
    pub manuscript: ItemId,
    pub research: ItemId,
    pub trash: ItemId,
    /// Whether the `。」` warning is on for this project (TA-13 "Ignore in this project").
    pub warn_period: bool,
    /// Whether the project uses the application's typing-assist defaults (§15).
    pub use_app_assists: bool,
    /// Project-level typing-assist overrides, applied when `use_app_assists` is false (§15).
    pub assists: Option<AssistSettings>,
    /// The renamable titles of the label and status fields (MD-2).
    pub label_title: String,
    pub status_title: String,
    pub labels: Vec<Label>,
    pub statuses: Vec<Status>,
    pub keywords: Vec<Keyword>,
}

impl Manifest {
    pub(super) fn new(title: &str, mode: WritingMode, roots: [ItemId; 3], lang: Lang) -> Manifest {
        const LABELS: [(&str, &str); 6] = [
            ("label.red", "#D9534F"),
            ("label.orange", "#E8893A"),
            ("label.yellow", "#D4B23A"),
            ("label.green", "#4FA36B"),
            ("label.blue", "#4A7FD6"),
            ("label.purple", "#8E6FD8"),
        ];
        const STATUSES: [&str; 4] = ["status.todo", "status.draft", "status.revising", "status.done"];
        let [manuscript, research, trash] = roots;
        Manifest {
            toml: DocumentMut::new(),
            id: util::new_ulid(),
            title: title.to_string(),
            author: String::new(),
            created: Some(Timestamp::now()),
            default_mode: mode,
            primary_count: CountBasis::NoWhitespace,
            sites: Vec::new(),
            keep_explicit_marks: false,
            narou_emphasis: '・',
            separator_blank_lines: 1,
            separator_line: String::new(),
            manuscript,
            research,
            trash,
            warn_period: true,
            use_app_assists: true,
            assists: None,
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
        }
    }

    pub fn export_options(&self) -> ExportOptions {
        ExportOptions {
            keep_explicit_marks: self.keep_explicit_marks,
            narou_emphasis: self.narou_emphasis,
            separator_blank_lines: self.separator_blank_lines,
            separator_line: self.separator_line.clone(),
            crlf: false,
            bom: false,
        }
    }

    /// The effective typing-assist settings for this project (§15): the
    /// application's when `use_app_assists` is on, otherwise the project's
    /// overrides. Project-wide `warn_period == false` (TA-13) suppresses
    /// the period-before-bracket warning in either case.
    pub fn effective_assists(&self, app: &AssistSettings) -> AssistSettings {
        let mut a = if self.use_app_assists {
            app.clone()
        } else {
            self.assists.clone().unwrap_or_else(|| app.clone())
        };
        if !self.warn_period {
            a.warn_period = false;
        }
        a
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
        (1..)
            .map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") })
            .find(|name| self.value_named(kind, name).is_none())
            .expect("a free name")
    }

    /// The colour a new label or keyword takes (MD-1, MD-4): the first of
    /// [`VALUE_COLORS`] that no value of `kind` has, else the next in turn.
    pub fn fresh_color(&self, kind: ValueKind) -> &'static str {
        let values = self.values(kind);
        let taken = |c: &str| values.iter().any(|(_, _, v)| v.is_some_and(|v| v.eq_ignore_ascii_case(c)));
        VALUE_COLORS.iter().find(|c| !taken(c)).copied().unwrap_or(VALUE_COLORS[values.len() % VALUE_COLORS.len()])
    }

    pub(super) fn to_toml(&self) -> String {
        let mut d = self.toml.clone();
        d["format"] = value(FORMAT);
        d["id"] = value(&self.id);
        d["title"] = value(&self.title);
        d["author"] = value(&self.author);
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
        d["writing"]["default_mode"] = value(util::name_of(&self.default_mode));
        d["writing"]["primary_count"] = value(util::name_of(&self.primary_count));
        tbl(&mut d, "posting");
        d["posting"]["sites"] = value(self.sites.iter().map(util::name_of).collect::<toml_edit::Array>());
        d["posting"]["keep_explicit_marks"] = value(self.keep_explicit_marks);
        d["posting"]["narou_emphasis"] = value(self.narou_emphasis.to_string());
        tbl(&mut d, "export");
        d["export"]["separator_blank_lines"] = value(self.separator_blank_lines as i64);
        d["export"]["separator_line"] = value(&self.separator_line);
        tbl(&mut d, "assists");
        d["assists"]["use_app_defaults"] = value(self.use_app_assists);
        d["assists"]["warn_period_before_bracket"] = value(self.warn_period);
        if let Some(t) = d.get_mut("assists").and_then(|v| v.as_table_mut()) {
            write_assists(t, self.assists.as_ref());
        }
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
        tbl(&mut d, "roots");
        d["roots"]["manuscript"] = value(self.manuscript.as_str());
        d["roots"]["research"] = value(self.research.as_str());
        d["roots"]["trash"] = value(self.trash.as_str());
        d.to_string()
    }

    pub(super) fn from_toml(s: &str, lang: Lang) -> Result<Manifest, ManifestError> {
        let d = DocumentMut::from_str(s)?;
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
            id: s_of(d.get("id")).unwrap_or_else(util::new_ulid),
            title: s_of(d.get("title")).unwrap_or_default(),
            author: s_of(d.get("author")).unwrap_or_default(),
            created: Timestamp::from_toml(d.get("created")),
            default_mode: named(get("writing", "default_mode")).unwrap_or_default(),
            primary_count: named(get("writing", "primary_count")).unwrap_or_default(),
            sites: get("posting", "sites")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().and_then(util::from_name)).collect())
                .unwrap_or_default(),
            keep_explicit_marks: get("posting", "keep_explicit_marks").and_then(|v| v.as_bool()).unwrap_or(false),
            narou_emphasis: s_of(get("posting", "narou_emphasis")).and_then(|s| s.chars().next()).unwrap_or('・'),
            separator_blank_lines: get("export", "separator_blank_lines")
                .and_then(|v| v.as_integer())
                .unwrap_or(1)
                .clamp(0, 20) as usize,
            separator_line: s_of(get("export", "separator_line")).unwrap_or_default(),
            warn_period: get("assists", "warn_period_before_bracket").and_then(|v| v.as_bool()).unwrap_or(true),
            use_app_assists: get("assists", "use_app_defaults").and_then(|v| v.as_bool()).unwrap_or(true),
            assists: d.get("assists").and_then(|v| v.as_table_like()).and_then(read_assists),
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
            toml: d,
        })
    }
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
fn place(t: &mut Table, at: Option<isize>) {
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
    // when the rows were reordered (MD-1).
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

const ASSIST_KEYS: [&str; 11] = [
    "bracket_pairing",
    "pairs",
    "wrap_selection",
    "convert_notation",
    "indent_manuscript",
    "indent_elsewhere",
    "indent_suppressing",
    "indent_pasted",
    "warn_period",
    "warn_closing",
    "tab_inserts",
];

fn write_assists(t: &mut Table, assists: Option<&AssistSettings>) {
    let Some(a) = assists else {
        for k in ASSIST_KEYS {
            t.remove(k);
        }
        return;
    };
    t["bracket_pairing"] = value(a.bracket_pairing);
    t["pairs"] = value(&a.pairs);
    t["wrap_selection"] = value(a.wrap_selection);
    t["convert_notation"] = value(a.convert_notation);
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
        indent_manuscript: b("indent_manuscript", d.indent_manuscript),
        indent_elsewhere: b("indent_elsewhere", d.indent_elsewhere),
        indent_suppressing: t.get("indent_suppressing").and_then(|v| v.as_str()).map(str::to_string),
        indent_pasted: b("indent_pasted", d.indent_pasted),
        warn_period: b("warn_period", d.warn_period),
        warn_closing: s("warn_closing", d.warn_closing),
        tab_inserts: named(t.get("tab_inserts")).unwrap_or(d.tab_inserts),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::TabInserts;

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
        assert!(back.use_app_assists && back.assists.is_none() && back.warn_period);

        // Legacy manifest with only warn_period_before_bracket = false still works.
        let legacy = toml.replace("use_app_defaults = true\n", "").replace(
            "warn_period_before_bracket = true",
            "warn_period_before_bracket = false",
        );
        let back = Manifest::from_toml(&legacy, Lang::Ja).unwrap();
        assert!(back.use_app_assists && back.assists.is_none() && !back.warn_period);
        assert!(!back.effective_assists(&app).warn_period);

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
            tab_inserts: TabInserts::Tab,
            ..AssistSettings::default()
        });
        let back = Manifest::from_toml(&m.to_toml(), Lang::Ja).unwrap();
        assert!(!back.use_app_assists);
        assert_eq!(back.assists, m.assists);
        assert_eq!(back.effective_assists(&app), m.assists.clone().unwrap());
    }
}
