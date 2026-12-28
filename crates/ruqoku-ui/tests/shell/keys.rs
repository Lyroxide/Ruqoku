use gpui_kit::{KeyBinding, KeyBindingContextPredicate};

use super::*;

/// What the kit binds with Ctrl or Alt in its own parts on Linux.
const ON_LINUX: [(&str, &str, &str); 29] = [
    ("Input", "ctrl-a", "SelectAll"),
    ("Input", "ctrl-c", "Copy"),
    ("Input", "ctrl-insert", "Copy"),
    ("Input", "ctrl-x", "Cut"),
    ("Input", "ctrl-v", "Paste"),
    ("Input", "ctrl-z", "Undo"),
    ("Input", "ctrl-y", "Redo"),
    ("Input", "ctrl-f", "Search"),
    ("Input", "ctrl-h", "Replace"),
    ("Input", "ctrl-]", "Indent"),
    ("Input", "ctrl-[", "Outdent"),
    ("Input", "ctrl-.", "ToggleCodeActions"),
    ("Input", "ctrl-backspace", "DeleteToPreviousWordStart"),
    ("Input", "ctrl-delete", "DeleteToNextWordEnd"),
    ("Input", "ctrl-left", "MoveToPreviousWord"),
    ("Input", "ctrl-right", "MoveToNextWord"),
    ("Input", "ctrl-home", "MoveToStart"),
    ("Input", "ctrl-end", "MoveToEnd"),
    ("Input", "ctrl-shift-left", "SelectToPreviousWordStart"),
    ("Input", "alt-shift-left", "SelectToPreviousWordStart"),
    ("Input", "ctrl-shift-right", "SelectToNextWordEnd"),
    ("Input", "alt-shift-right", "SelectToNextWordEnd"),
    ("Input", "ctrl-shift-home", "SelectToStart"),
    ("Input", "ctrl-shift-end", "SelectToEnd"),
    ("Input", "shift-alt-up", "AddCursorAbove"),
    ("Input", "shift-alt-down", "AddCursorBelow"),
    ("Root", "ctrl-c", "Copy"),
    ("TextView", "ctrl-a", "SelectAll"),
    ("TextView", "ctrl-c", "Copy"),
];

/// The kit's fields and pages have the keys of the system it is built for.
/// This gives them the Ctrl and Alt keys of Linux.
pub(super) fn as_on_linux(cx: &mut App) {
    let given = ON_LINUX.map(|(within, keys, action)| {
        let action = cx.build_action(&format!("input::{action}"), None).unwrap();
        let within = KeyBindingContextPredicate::parse(within).unwrap();
        KeyBinding::load(keys, action, Some(within.into()), false, None, cx).unwrap()
    });
    let kept: Vec<KeyBinding> =
        cx.key_bindings().borrow().bindings().filter(|b| !is_the_systems_own(b)).cloned().collect();
    cx.clear_key_bindings();
    cx.bind_keys(kept.into_iter().chain(given));
}

fn is_the_systems_own(b: &KeyBinding) -> bool {
    let within = b.predicate().map(|p| p.to_string());
    let held = b.keystrokes()[0].modifiers();
    // The kit asks the platform the tests set for the key of this one.
    let asked = b.action().name() == "input::Enter";
    let within = matches!(within.as_deref(), Some("Input" | "Root" | "TextView"));
    within && !asked && (held.control || held.alt || held.platform)
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn the_keys_of_linux_are_the_kits_own(cx: &mut TestAppContext) {
    let bound = |cx: &App| -> std::collections::BTreeSet<String> {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap.bindings().map(|b| format!("{:?} {:?} {:?}", b.predicate(), b.keystrokes(), b.action())).collect()
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        let own = bound(cx);
        as_on_linux(cx);
        assert_eq!(bound(cx), own);
    });
}

#[gpui::test]
fn the_shortcuts_of_a_mac_reach_the_window(cx: &mut TestAppContext) {
    install_on(OperatingSystem::Mac, AppSettings::default(), cx);
    let f = fixture_texts("猫と犬と猫", "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let (pane, doc) = (win.pane(cx, 0), win.doc(cx, 0));
    win.type_text(cx, "雨");
    assert_eq!(text(cx, &doc), "雨猫と犬と猫");
    win.press(cx, "cmd-z");
    assert_eq!(text(cx, &doc), "猫と犬と猫");

    win.press(cx, "cmd-f");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    assert_eq!(find_count(cx, &pane), Some((Some(0), 2)));
    win.press(cx, "cmd-g");
    assert_eq!(find_count(cx, &pane), Some((Some(1), 2)), "from inside a field");
    assert!(pane.read_with(cx, |p, _| p.replace_input().is_none()));
    win.press(cx, "cmd-alt-f");
    assert!(pane.read_with(cx, |p, _| p.replace_input().is_some()));
    win.press(cx, "cmd-shift-f");
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Search);
    win.close(cx);
}
