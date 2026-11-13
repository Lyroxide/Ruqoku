//! Commands and their keys (§16, AR-17, AR-18).
//!
//! [`COMMANDS`] is the one table of every command: its id, which is the name
//! of the framework action that runs it, its label in the catalogue, whether
//! the command palette lists it, and its default keys in each scope on each
//! platform. The palette, menus, tooltips and the shortcut editor all read it.
//!
//! A [`Keymap`] is that table with the user's [`Overrides`] from
//! `keymap.toml` applied on top (SH-23). The UI installs it as key bindings;
//! nothing here knows the UI framework (AR-3).

mod commands;
mod keys;
mod overrides;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;

pub use commands::{COMMANDS, Command, command};
pub use keys::{BadKeys, Keys, Keystroke};
pub use overrides::Overrides;

/// The platform whose conventions the defaults follow (§16.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    Mac,
    /// Windows and Linux.
    Other,
}

/// Where a binding applies (§16.1). The UI gives each scope a key context;
/// the same keys may do different things in different scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// Everywhere, the start screen included.
    Global,
    /// The project window.
    Workspace,
    /// The editor in either writing mode, outside a composition (IM-5).
    Editor,
    /// The editor in horizontal writing.
    EditorHorizontal,
    /// The editor in vertical writing, where the arrow keys turn (§5.5).
    EditorVertical,
    Tree,
    /// A list to choose from, such as the posting profiles.
    Chooser,
    Settings,
    RubyPopover,
}

impl Scope {
    pub const ALL: [Scope; 9] = [
        Scope::Global,
        Scope::Workspace,
        Scope::Editor,
        Scope::EditorHorizontal,
        Scope::EditorVertical,
        Scope::Tree,
        Scope::Chooser,
        Scope::Settings,
        Scope::RubyPopover,
    ];

    /// The table name in `keymap.toml`.
    pub fn id(self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::Workspace => "workspace",
            Scope::Editor => "editor",
            Scope::EditorHorizontal => "editor-horizontal",
            Scope::EditorVertical => "editor-vertical",
            Scope::Tree => "tree",
            Scope::Chooser => "chooser",
            Scope::Settings => "settings",
            Scope::RubyPopover => "ruby-popover",
        }
    }

    pub fn from_id(id: &str) -> Option<Scope> {
        Scope::ALL.into_iter().find(|s| s.id() == id)
    }

    /// The catalogue key of its name, for the shortcut editor (SH-20).
    pub fn label(self) -> &'static str {
        match self {
            Scope::Global => "scope.global",
            Scope::Workspace => "scope.workspace",
            Scope::Editor => "scope.editor",
            Scope::EditorHorizontal => "scope.editor_horizontal",
            Scope::EditorVertical => "scope.editor_vertical",
            Scope::Tree => "scope.tree",
            Scope::Chooser => "scope.chooser",
            Scope::Settings => "scope.settings",
            Scope::RubyPopover => "scope.ruby_popover",
        }
    }

    /// Whether the same keys bound in both scopes compete for one key press,
    /// which the shortcut editor reports as a conflict (SH-21).
    ///
    /// A global binding wins over every other, so it competes with all of
    /// them; the editor and its two writing modes match on the same view.
    /// A scope nested in another, such as the tree in the project window,
    /// does not compete: the inner binding applies where it can, and the
    /// outer one everywhere else.
    pub fn overlaps(self, other: Scope) -> bool {
        use Scope::{Editor, EditorHorizontal, EditorVertical, Global};
        self == other
            || self == Global
            || other == Global
            || matches!(
                (self, other),
                (Editor, EditorHorizontal | EditorVertical) | (EditorHorizontal | EditorVertical, Editor)
            )
    }
}

/// Keys that run a command in a scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub command: &'static Command,
    pub scope: Scope,
    pub keys: Keys,
    /// Whether it comes from `keymap.toml` rather than the defaults.
    pub user: bool,
}

impl Binding {
    fn competes(&self, scope: Scope, keys: &Keys) -> bool {
        self.scope.overlaps(scope) && (self.keys.starts_with(keys) || keys.starts_with(&self.keys))
    }
}

/// Something in `keymap.toml`, or in the application's own table, that was
/// not applied. None of them removes a default (AR-18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file could not be read or is not TOML, so none of it applies.
    Unreadable(String),
    /// A table whose name is not a scope.
    UnknownScope(String),
    /// A scope given a value that is not a table of commands.
    NotATable(Scope),
    /// An entry naming no command.
    UnknownCommand { scope: Scope, command: String },
    /// An entry that is not a list of keys, or has keys that do not parse.
    /// The command keeps its defaults in that scope.
    BadKeys { scope: Scope, command: String, keys: String },
    /// A command the application has no action for. This is a bug.
    NoAction(&'static str),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unreadable(e) => write!(f, "keymap.toml could not be read: {e}"),
            Problem::UnknownScope(s) => write!(f, "[{s}] is not a scope"),
            Problem::NotATable(s) => write!(f, "{} should be a table of commands", s.id()),
            Problem::UnknownCommand { scope, command } => {
                write!(f, "[{}] {command} is not a command", scope.id())
            }
            Problem::BadKeys { scope, command, keys } => {
                write!(f, "[{}] {command}: {keys} are not keys", scope.id())
            }
            Problem::NoAction(id) => write!(f, "{id} has no action"),
        }
    }
}

/// The defaults with the user's overrides applied: every binding the UI
/// installs, the defaults in table order and then the user's.
#[derive(Clone, Debug)]
pub struct Keymap {
    platform: Platform,
    bindings: Vec<Binding>,
    problems: Vec<Problem>,
}

impl Keymap {
    pub fn defaults(platform: Platform) -> Keymap {
        Keymap::new(platform, &Overrides::default())
    }

    /// An entry in `overrides` replaces the command's defaults in its scope;
    /// an entry that cannot be applied is reported and leaves them (AR-18).
    pub fn new(platform: Platform, overrides: &Overrides) -> Keymap {
        let mut problems = Vec::new();
        let user = overrides.entries(platform, &mut problems);
        let mut bindings = Vec::new();
        for command in COMMANDS {
            for (scope, source) in command.defaults(platform) {
                if user.contains_key(&(scope, command.id)) {
                    continue;
                }
                match Keys::parse(source, platform) {
                    Ok(keys) => bindings.push(Binding { command, scope, keys, user: false }),
                    Err(_) => problems.push(Problem::BadKeys {
                        scope,
                        command: command.id.to_string(),
                        keys: source.to_string(),
                    }),
                }
            }
        }
        // The user's keys go last: of two bindings that match equally, the
        // framework runs the one added later, so they win over any default
        // they clash with.
        for command in COMMANDS {
            for ((scope, _), keys) in user.iter().filter(|((_, id), _)| *id == command.id) {
                bindings.extend(keys.iter().map(|k| Binding { command, scope: *scope, keys: k.clone(), user: true }));
            }
        }
        Keymap { platform, bindings, problems }
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The bindings of one command, in every scope.
    pub fn bindings_for<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Binding> + 'a {
        self.bindings.iter().filter(move |b| b.command.id == id)
    }

    /// The bindings that `keys` in `scope` would compete with (SH-21). A
    /// sequence that begins with the other also competes, since the shorter
    /// one would wait for the rest.
    pub fn clashes<'a>(&'a self, scope: Scope, keys: &'a Keys) -> impl Iterator<Item = &'a Binding> + 'a {
        self.bindings.iter().filter(move |b| b.competes(scope, keys))
    }

    /// Every pair of bindings of different commands that compete.
    pub fn conflicts(&self) -> Vec<(&Binding, &Binding)> {
        let mut out = Vec::new();
        for (i, a) in self.bindings.iter().enumerate() {
            for b in &self.bindings[i + 1..] {
                if a.command.id != b.command.id && b.competes(a.scope, &a.keys) {
                    out.push((a, b));
                }
            }
        }
        out
    }

    /// What was not applied, for Settings (AR-18).
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn report(&mut self, problem: Problem) {
        self.problems.push(problem);
    }
}

/// Keys from `keymap.toml` by scope and command id.
type UserKeys = BTreeMap<(Scope, &'static str), Vec<Keys>>;
