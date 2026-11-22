//! `keymap.toml`: the user's changes to the default keys (SH-23, §19.9).

use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, value};

use super::{Command, Keys, Platform, Problem, Scope, UserKeys, command};
use crate::fsx;
use crate::settings::paths;

/// The user's keys, kept apart from the defaults so that commands added in
/// later versions get their defaults (SH-23). Each table is a scope; each
/// entry is the complete list of keys for one command there, replacing its
/// defaults in that scope, and an empty list unbinds it:
///
/// ```toml
/// [editor]
/// "rq_editor::Ruby" = ["secondary-shift-y"]
/// "rq_editor::Emphasis" = []
/// ```
///
/// The document is kept as read, so comments and entries this version does
/// not know survive a save.
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    doc: DocumentMut,
}

impl Overrides {
    pub fn path() -> PathBuf {
        paths::config_dir().join("keymap.toml")
    }

    pub fn parse(text: &str) -> Result<Overrides, Problem> {
        text.parse::<DocumentMut>().map(|doc| Overrides { doc }).map_err(|e| Problem::Unreadable(e.to_string()))
    }

    /// A missing file means no overrides; one that cannot be read or parsed
    /// gives none, and the problem to report.
    pub fn load_from(path: &Path) -> (Overrides, Option<Problem>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match Overrides::parse(&text) {
                Ok(o) => (o, None),
                Err(p) => (Overrides::default(), Some(p)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Overrides::default(), None),
            Err(e) => (Overrides::default(), Some(Problem::Unreadable(e.to_string()))),
        }
    }

    pub fn load() -> (Overrides, Option<Problem>) {
        Overrides::load_from(&Overrides::path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        fsx::write_atomic(path, self.doc.to_string().as_bytes())
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Overrides::path())
    }

    pub fn is_empty(&self) -> bool {
        self.doc.is_empty()
    }

    /// The file's text, for writing through the save queue (AR-21).
    pub fn text(&self) -> String {
        self.doc.to_string()
    }

    /// Whether `command` has an entry in `scope`, an empty one included.
    pub fn has(&self, scope: Scope, command: &Command) -> bool {
        self.doc.get(scope.id()).and_then(Item::as_table_like).is_some_and(|t| t.contains_key(command.id))
    }

    /// Gives `command` exactly `keys` in `scope`; none unbinds it there (SH-21).
    pub fn set(&mut self, scope: Scope, command: &Command, keys: &[Keys]) {
        if !self.doc.get(scope.id()).is_some_and(Item::is_table_like) {
            self.doc[scope.id()] = toml_edit::table();
        }
        let list: Array = keys.iter().map(|k| k.to_string()).collect();
        self.doc[scope.id()][command.id] = value(list);
    }

    /// Puts `command` back to its defaults in every scope (SH-22).
    pub fn reset(&mut self, command: &Command) {
        let mut emptied = Vec::new();
        for (scope, item) in self.doc.iter_mut() {
            if let Some(t) = item.as_table_like_mut() {
                t.remove(command.id);
                if t.is_empty() {
                    emptied.push(scope.get().to_string());
                }
            }
        }
        for scope in emptied {
            self.doc.remove(&scope);
        }
    }

    /// Puts every command back to its defaults (SH-22).
    pub fn reset_all(&mut self) {
        self.doc = DocumentMut::new();
    }

    /// The entries that apply on `platform`; the rest go to `problems`.
    pub(super) fn entries(&self, platform: Platform, problems: &mut Vec<Problem>) -> UserKeys {
        let mut out = UserKeys::new();
        for (name, item) in self.doc.iter() {
            let Some(scope) = Scope::from_id(name) else {
                problems.push(Problem::UnknownScope(name.to_string()));
                continue;
            };
            let Some(table) = item.as_table_like() else {
                problems.push(Problem::NotATable(scope));
                continue;
            };
            for (id, item) in table.iter() {
                let Some(c) = command(id) else {
                    problems.push(Problem::UnknownCommand { scope, command: id.to_string() });
                    continue;
                };
                match keys_of(item, platform) {
                    Ok(keys) => {
                        out.insert((scope, c.id), keys);
                    }
                    Err(keys) => problems.push(Problem::BadKeys { scope, command: id.to_string(), keys }),
                }
            }
        }
        out
    }
}

/// The keys of one entry, or the text that is not keys.
fn keys_of(item: &Item, platform: Platform) -> Result<Vec<Keys>, String> {
    let Some(list) = item.as_array() else {
        return Err(item.to_string().trim().to_string());
    };
    let mut out: Vec<Keys> = Vec::new();
    for v in list.iter() {
        let Some(s) = v.as_str() else { return Err(v.to_string().trim().to_string()) };
        let keys = Keys::parse(s, platform).map_err(|e| e.0)?;
        if !out.contains(&keys) {
            out.push(keys);
        }
    }
    Ok(out)
}
