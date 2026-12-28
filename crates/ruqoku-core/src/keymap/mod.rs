//! Commands and their keys.
//!
//! [`COMMANDS`] is the one table of every command: its id, which is the name
//! of the framework action that runs it, its label in the catalogue, whether
//! the command palette lists it, and its default keys in each scope on each
//! platform. The palette, menus, tooltips and the shortcut editor all read it.
//!
//! A [`Keymap`] is that table with the user's [`Overrides`] from
//! `keymap.toml` applied on top. The UI installs it as key bindings;
//! nothing here knows the UI framework.

mod commands;
mod keys;
mod overrides;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

pub use commands::{COMMANDS, Command, command};
pub use keys::Keys;
pub use overrides::Overrides;

/// The platform whose conventions the defaults follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    Mac,
    /// Windows and Linux.
    Other,
}

/// Where a binding applies. The UI gives each scope a key context;
/// the same keys may do different things in different scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// Everywhere, the start screen included.
    Global,
    /// The project window.
    Workspace,
    /// The editor in either writing mode, outside a composition.
    Editor,
    EditorHorizontal,
    /// The editor in vertical writing, where the arrow keys turn.
    EditorVertical,
    Tree,
    Cards,
    Outline,
    /// A list to choose from, such as the posting profiles.
    Chooser,
    Settings,
    RubyPopover,
    /// The compare view of a snapshot.
    Compare,
}

impl Scope {
    pub const ALL: [Scope; 12] = [
        Scope::Global,
        Scope::Workspace,
        Scope::Editor,
        Scope::EditorHorizontal,
        Scope::EditorVertical,
        Scope::Tree,
        Scope::Cards,
        Scope::Outline,
        Scope::Chooser,
        Scope::Settings,
        Scope::RubyPopover,
        Scope::Compare,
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
            Scope::Cards => "cards",
            Scope::Outline => "outline",
            Scope::Chooser => "chooser",
            Scope::Settings => "settings",
            Scope::RubyPopover => "ruby-popover",
            Scope::Compare => "compare",
        }
    }

    pub fn from_id(id: &str) -> Option<Scope> {
        Scope::ALL.into_iter().find(|s| s.id() == id)
    }

    /// The catalogue key of its name, for the shortcut editor.
    pub fn label(self) -> &'static str {
        match self {
            Scope::Global => "scope.global",
            Scope::Workspace => "scope.workspace",
            Scope::Editor => "scope.editor",
            Scope::EditorHorizontal => "scope.editor_horizontal",
            Scope::EditorVertical => "scope.editor_vertical",
            Scope::Tree => "scope.tree",
            Scope::Cards => "scope.cards",
            Scope::Outline => "scope.outline",
            Scope::Chooser => "scope.chooser",
            Scope::Settings => "scope.settings",
            Scope::RubyPopover => "scope.ruby_popover",
            Scope::Compare => "scope.compare",
        }
    }

    /// Whether the same keys bound in both scopes compete for one key press,
    /// which the shortcut editor reports as a conflict.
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
/// not applied. None of them removes a default.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    /// The file could not be read or is not TOML, so none of it applies.
    #[error("keymap.toml could not be read: {0}")]
    Unreadable(String),
    #[error("[{0}] is not a scope")]
    UnknownScope(String),
    #[error("{} should be a table of commands", .0.id())]
    NotATable(Scope),
    #[error("[{}] {command} is not a command", scope.id())]
    UnknownCommand { scope: Scope, command: String },
    /// An entry that is not a list of keys, or has keys that do not parse.
    /// The command keeps its defaults in that scope.
    #[error("[{}] {command}: {keys} are not keys", scope.id())]
    BadKeys { scope: Scope, command: String, keys: String },
    /// A command the application has no action for. This is a bug.
    #[error("{0} has no action")]
    NoAction(&'static str),
}

/// The defaults with the user's overrides applied: every binding the UI
/// installs, the defaults in table order and then the user's.
#[derive(Clone, Debug)]
pub struct Keymap {
    platform: Platform,
    bindings: Vec<Binding>,
    problems: Vec<Problem>,
    overrides: Overrides,
}

impl Keymap {
    pub fn defaults(platform: Platform) -> Keymap {
        Keymap::new(platform, &Overrides::default())
    }

    /// An entry in `overrides` replaces the command's defaults in its scope;
    /// an entry that cannot be applied is reported and leaves them.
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
        for command in COMMANDS.iter().filter(|c| c.available(platform)) {
            for ((scope, _), keys) in user.iter().filter(|((_, id), _)| *id == command.id) {
                bindings.extend(keys.iter().map(|k| Binding { command, scope: *scope, keys: k.clone(), user: true }));
            }
        }
        Keymap { platform, bindings, problems, overrides: overrides.clone() }
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn overrides(&self) -> &Overrides {
        &self.overrides
    }

    /// The scopes the shortcut editor lists `command` in: those its
    /// default keys are in and those the user gave it keys in, or its own
    /// scope when there are none.
    pub fn scopes_of(&self, command: &Command) -> Vec<Scope> {
        let listed: Vec<Scope> = Scope::ALL
            .into_iter()
            .filter(|&s| command.defaults(self.platform).any(|(d, _)| d == s) || self.overrides.has(s, command))
            .collect();
        if listed.is_empty() { vec![command.scope] } else { listed }
    }

    pub fn keys_of(&self, command: &Command, scope: Scope) -> Vec<Keys> {
        self.bindings_for(command.id).filter(|b| b.scope == scope).map(|b| b.keys.clone()).collect()
    }

    /// The bindings of other commands that `keys` for `command` in `scope`
    /// would compete with, shown before the keys are accepted.
    pub fn rivals<'a>(&'a self, command: &'a Command, scope: Scope, keys: &'a Keys) -> Vec<&'a Binding> {
        self.clashes(scope, keys).filter(|b| b.command.id != command.id).collect()
    }

    /// The overrides that give `command` `keys` in `scope` beside the keys
    /// it has there, taking them from its [`rivals`](Self::rivals): the
    /// shortcut editor's "Reassign".
    pub fn adding(&self, command: &Command, scope: Scope, keys: &Keys) -> Overrides {
        let mut o = self.without(&self.rivals(command, scope, keys));
        let mut mine = self.keys_of(command, scope);
        if !mine.contains(keys) {
            mine.push(keys.clone());
        }
        o.set(scope, command, &mine);
        o
    }

    /// The bindings of other commands that compete with any of `command`'s,
    /// as a reset can leave them.
    pub fn rivals_of<'a>(&'a self, command: &'a Command) -> Vec<&'a Binding> {
        let mut out: Vec<&Binding> = Vec::new();
        for b in self.bindings_for(command.id) {
            for r in self.rivals(command, b.scope, &b.keys) {
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
        out
    }

    /// The overrides with each of `taken` gone from its command's keys in
    /// its scope.
    pub fn without(&self, taken: &[&Binding]) -> Overrides {
        let mut o = self.overrides.clone();
        for r in taken {
            let gone =
                |k: &Keys| taken.iter().any(|x| x.command.id == r.command.id && x.scope == r.scope && x.keys == *k);
            let rest: Vec<Keys> = self.keys_of(r.command, r.scope).into_iter().filter(|k| !gone(k)).collect();
            o.set(r.scope, r.command, &rest);
        }
        o
    }

    /// The overrides that take `keys` from `command` in `scope`.
    pub fn removing(&self, command: &Command, scope: Scope, keys: &Keys) -> Overrides {
        let rest: Vec<Keys> = self.keys_of(command, scope).into_iter().filter(|k| k != keys).collect();
        let mut o = self.overrides.clone();
        o.set(scope, command, &rest);
        o
    }

    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The bindings of one command, in every scope.
    pub fn bindings_for<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Binding> + 'a {
        self.bindings.iter().filter(move |b| b.command.id == id)
    }

    /// The keys to show for a command, the first that run it. A default whose
    /// keys the user reassigned everywhere that default applies does not.
    pub fn shown<'a>(&'a self, id: &'a str) -> Option<&'a Keys> {
        let taken = |b: &Binding| {
            !b.user
                && self.bindings.iter().any(|other| {
                    other.user
                        && other.keys == b.keys
                        && (other.scope == b.scope
                            || other.scope == Scope::Global
                            || (other.scope == Scope::Editor
                                && matches!(b.scope, Scope::EditorHorizontal | Scope::EditorVertical)))
                })
        };
        self.bindings_for(id).find(|b| !taken(b)).map(|b| &b.keys)
    }

    /// The bindings that `keys` in `scope` would compete with. A
    /// sequence that begins with the other also competes, since the shorter
    /// one would wait for the rest.
    pub fn clashes<'a>(&'a self, scope: Scope, keys: &'a Keys) -> impl Iterator<Item = &'a Binding> + 'a {
        self.bindings.iter().filter(move |b| b.competes(scope, keys))
    }

    #[cfg(test)]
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

    /// What was not applied, for Settings.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn report(&mut self, problem: Problem) {
        self.problems.push(problem);
    }
}

type UserKeys = BTreeMap<(Scope, &'static str), Vec<Keys>>;
