//! The command table as the framework's key bindings (AR-17, AR-18).
//!
//! `ruqoku_core::keymap` holds every command with its default keys, and the
//! user's overrides on top. This module gives each scope its key-context
//! predicate and installs a resolved keymap, building every action from its
//! command id. It lives in the lowest crate that knows the framework, so the
//! editor's own tests can install the same bindings as the application.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::{App, Global, KeyBinding, KeyBindingContextPredicate};
use ruqoku_core::keymap::{COMMANDS, Keymap, Platform, Problem, Scope, command};

/// The key contexts views declare, which scopes are matched against.
pub mod context {
    pub const WORKSPACE: &str = "RqWorkspace";
    pub const TREE: &str = "RqTree";
    pub const CHOOSER: &str = "RqChooser";
    pub const SETTINGS: &str = "RqSettings";
    pub const EDITOR: &str = "RqEditor";
    pub const RUBY_POPOVER: &str = "RqRubyPopover";
    /// Set beside [`EDITOR`] in vertical writing, where the arrow keys turn.
    pub const VERTICAL: &str = "vertical";
    /// Set beside [`EDITOR`] while a composition is active; no editor
    /// shortcut is dispatched then (IM-5).
    pub const COMPOSING: &str = "composing";
}

/// The key-context predicate of `scope`; `None` matches everywhere.
pub fn predicate(scope: Scope) -> Option<String> {
    use context::*;
    Some(match scope {
        Scope::Global => return None,
        Scope::Workspace => WORKSPACE.to_string(),
        Scope::Editor => format!("{EDITOR} && !{COMPOSING}"),
        Scope::EditorHorizontal => format!("{EDITOR} && !{VERTICAL} && !{COMPOSING}"),
        Scope::EditorVertical => format!("{EDITOR} && {VERTICAL} && !{COMPOSING}"),
        Scope::Tree => TREE.to_string(),
        Scope::Chooser => CHOOSER.to_string(),
        Scope::Settings => SETTINGS.to_string(),
        Scope::RubyPopover => RUBY_POPOVER.to_string(),
    })
}

/// The installed keymap, for the command palette, menus, tooltips and the
/// shortcut editor, and the problems to show in Settings (AR-18).
/// Only [`install`] sets it, so it always matches the bindings.
pub struct ActiveKeymap(Keymap);

impl ActiveKeymap {
    pub fn keymap(&self) -> &Keymap {
        &self.0
    }
}

impl Global for ActiveKeymap {}

/// The platform whose defaults apply, as the framework reports it, so that
/// it agrees with how the framework reads `secondary-`.
pub fn platform(cx: &App) -> Platform {
    if cx.platform_info().is_mac() { Platform::Mac } else { Platform::Other }
}

/// Installs the default keymap.
pub fn install_defaults(cx: &mut App) {
    install(Keymap::defaults(platform(cx)), cx);
}

/// Makes `keymap` the application's key bindings. The bindings installed
/// before are replaced, so a changed shortcut reaches menus, tooltips and the
/// palette at once (SH-24); the component library's own bindings stay.
pub fn install(mut keymap: Keymap, cx: &mut App) {
    for c in COMMANDS {
        if cx.build_action(c.id, None).is_err() {
            keymap.report(Problem::NoAction(c.id));
        }
    }
    let mut predicates: BTreeMap<Scope, Option<Rc<KeyBindingContextPredicate>>> = BTreeMap::new();
    for s in Scope::ALL {
        let parsed =
            predicate(s).map(|p| Rc::new(KeyBindingContextPredicate::parse(&p).expect("scope predicates parse")));
        predicates.insert(s, parsed);
    }
    let mut ours = Vec::new();
    let mut failed = Vec::new();
    for b in keymap.bindings() {
        let Ok(action) = cx.build_action(b.command.id, None) else { continue };
        let keys = b.keys.to_string();
        match KeyBinding::load(&keys, action, predicates[&b.scope].clone(), false, None, cx) {
            Ok(k) => ours.push(k),
            Err(_) => failed.push(Problem::BadKeys { scope: b.scope, command: b.command.id.to_string(), keys }),
        }
    }
    for p in failed {
        keymap.report(p);
    }
    let theirs: Vec<KeyBinding> =
        cx.key_bindings().borrow().bindings().filter(|k| command(k.action().name()).is_none()).cloned().collect();
    cx.clear_key_bindings();
    cx.bind_keys(theirs.into_iter().chain(ours));
    cx.set_global(ActiveKeymap(keymap));
}
