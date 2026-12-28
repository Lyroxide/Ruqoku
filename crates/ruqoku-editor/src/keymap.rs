use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::{App, Global, KeyBinding, KeyBindingContextPredicate};
use ruqoku_core::keymap::{COMMANDS, Keymap, Platform, Problem, Scope, command};

pub mod context {
    pub const WORKSPACE: &str = "RqWorkspace";
    pub const TREE: &str = "RqTree";
    pub const CARDS: &str = "RqCards";
    pub const OUTLINE: &str = "RqOutline";
    pub const CHOOSER: &str = "RqChooser";
    pub const SETTINGS: &str = "RqSettings";
    pub const EDITOR: &str = "RqEditor";
    pub const RUBY_POPOVER: &str = "RqRubyPopover";
    pub const COMPARE: &str = "RqCompare";
    /// Set beside [`EDITOR`] in vertical writing, where the arrow keys turn.
    pub const VERTICAL: &str = "vertical";
    /// Set beside [`EDITOR`] while a composition is active; no editor
    /// shortcut is dispatched then.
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
        Scope::Cards => CARDS.to_string(),
        Scope::Outline => OUTLINE.to_string(),
        Scope::Chooser => CHOOSER.to_string(),
        Scope::Settings => SETTINGS.to_string(),
        Scope::RubyPopover => RUBY_POPOVER.to_string(),
        Scope::Compare => COMPARE.to_string(),
    })
}

/// The installed keymap, for the command palette, menus, tooltips and the
/// shortcut editor, and the problems to show in Settings.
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

pub fn install_defaults(cx: &mut App) {
    install(Keymap::defaults(platform(cx)), cx);
}

/// Makes `keymap` the application's key bindings. The bindings installed
/// before are replaced, so a changed shortcut reaches menus, tooltips and the
/// palette at once; the component library's own bindings stay.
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
    // GPUI's debug inspector takes Ctrl+Shift+I even when the writer
    // rebinds or removes Ruqoku's Details shortcut.
    let theirs: Vec<KeyBinding> = cx
        .key_bindings()
        .borrow()
        .bindings()
        .filter(|k| {
            let name = k.action().name();
            name != "inspector::ToggleInspector" && command(name).is_none()
        })
        .cloned()
        .collect();
    cx.clear_key_bindings();
    cx.bind_keys(theirs.into_iter().chain(ours));
    cx.set_global(ActiveKeymap(keymap));
}
