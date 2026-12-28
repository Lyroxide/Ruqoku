use super::*;

const BOTH: [Platform; 2] = [Platform::Mac, Platform::Other];

fn keys(s: &str, p: Platform) -> Keys {
    Keys::parse(s, p).unwrap()
}

fn user(text: &str, p: Platform) -> Keymap {
    Keymap::new(p, &Overrides::parse(text).unwrap())
}

fn bound(k: &Keymap, id: &str, scope: Scope) -> Vec<String> {
    k.bindings_for(id).filter(|b| b.scope == scope).map(|b| b.keys.to_string()).collect()
}

#[test]
fn ids_are_unique_action_names() {
    let mut seen = std::collections::HashSet::new();
    for c in COMMANDS {
        assert!(seen.insert(c.id), "{} is listed twice", c.id);
        let (ns, name) = c.id.split_once("::").expect("namespace::Name");
        assert!(["rq_editor", "ruqoku"].contains(&ns), "{}", c.id);
        assert!(name.starts_with(|ch: char| ch.is_ascii_uppercase()), "{}", c.id);
        assert!(name.chars().all(|ch| ch.is_ascii_alphanumeric()), "{}", c.id);
        assert_eq!(command(c.id), Some(c));
    }
}

#[test]
fn defaults_are_in_the_command_scope() {
    for c in COMMANDS {
        for p in BOTH {
            for (scope, keys) in c.defaults(p) {
                let mode = c.scope == Scope::Editor && matches!(scope, Scope::EditorHorizontal | Scope::EditorVertical);
                assert!(scope == c.scope || mode, "{} {keys} is in {scope:?}, not {:?}", c.id, c.scope);
            }
        }
    }
}

#[test]
fn defaults_parse_and_do_not_conflict() {
    for p in BOTH {
        let k = Keymap::defaults(p);
        assert!(k.problems().is_empty(), "{p:?}: {:?}", k.problems());
        let conflicts: Vec<String> = k
            .conflicts()
            .iter()
            .map(|(a, b)| {
                format!("{} {} / {} {} on {}", a.scope.id(), a.command.id, b.scope.id(), b.command.id, a.keys)
            })
            .collect();
        assert!(conflicts.is_empty(), "{p:?}: {conflicts:#?}");
        assert!(k.bindings().iter().all(|b| !b.user));
    }
}

#[test]
fn defaults_follow_the_platform() {
    let pc = Keymap::defaults(Platform::Other);
    let mac = Keymap::defaults(Platform::Mac);
    assert_eq!(bound(&pc, "rq_editor::Undo", Scope::Editor), ["ctrl-z"]);
    assert_eq!(bound(&mac, "rq_editor::Undo", Scope::Editor), ["cmd-z"]);
    assert_eq!(bound(&pc, "rq_editor::Redo", Scope::Editor), ["ctrl-shift-z", "ctrl-y"]);
    assert_eq!(bound(&mac, "rq_editor::Redo", Scope::Editor), ["shift-cmd-z"]);
    assert_eq!(bound(&pc, "rq_editor::Emphasis", Scope::Editor), ["ctrl-shift-r", "ctrl-b"]);
    assert_eq!(bound(&pc, "rq_editor::ZoomOut", Scope::Editor), ["ctrl--"]);
    assert_eq!(bound(&pc, "ruqoku::SplitRight", Scope::Workspace), ["ctrl-\\"]);
    assert_eq!(bound(&pc, "ruqoku::GoBack", Scope::Workspace), ["alt-left"]);
    assert_eq!(bound(&mac, "ruqoku::GoForward", Scope::Workspace), ["cmd-]"]);
    assert_eq!(bound(&mac, "ruqoku::NextDocument", Scope::Workspace), ["alt-pagedown"]);
    assert_eq!(bound(&mac, "ruqoku::TreeTrash", Scope::Tree), ["cmd-backspace", "delete"]);
    assert_eq!(bound(&pc, "ruqoku::TreeTrash", Scope::Tree), ["delete"]);
    assert_eq!(bound(&pc, "rq_editor::NextChar", Scope::EditorHorizontal), ["right"]);
    assert_eq!(bound(&pc, "rq_editor::NextChar", Scope::EditorVertical), ["down"]);
    assert_eq!(bound(&pc, "rq_editor::NextLine", Scope::EditorVertical), ["left"]);
    assert_eq!(bound(&mac, "rq_editor::NextWord", Scope::EditorVertical), ["alt-down"]);
    assert_eq!(bound(&pc, "rq_editor::DocEnd", Scope::Editor), ["ctrl-end"]);
    assert!(bound(&mac, "rq_editor::DocEnd", Scope::Editor).is_empty());
    assert_eq!(bound(&mac, "rq_editor::DocEnd", Scope::EditorVertical), ["cmd-left"]);
    assert_eq!(bound(&pc, "ruqoku::Find", Scope::Workspace), ["ctrl-f"]);
    assert_eq!(bound(&pc, "ruqoku::Replace", Scope::Workspace), ["ctrl-h"]);
    assert_eq!(bound(&mac, "ruqoku::Replace", Scope::Workspace), ["alt-cmd-f"]);
    assert_eq!(bound(&pc, "ruqoku::FindNext", Scope::Workspace), ["f3"]);
    assert_eq!(bound(&mac, "ruqoku::FindPrevious", Scope::Workspace), ["shift-f3", "shift-cmd-g"]);
    assert_eq!(bound(&pc, "ruqoku::FindInProject", Scope::Workspace), ["ctrl-shift-f"]);
    assert_eq!(bound(&pc, "ruqoku::ViewCards", Scope::Workspace), ["ctrl-2"]);
    assert_eq!(bound(&mac, "ruqoku::ViewCards", Scope::Workspace), ["cmd-2"]);
    assert_eq!(bound(&mac, "ruqoku::CardsTrash", Scope::Cards), ["cmd-backspace", "delete"]);
    assert_eq!(bound(&pc, "ruqoku::CardsTrash", Scope::Cards), ["delete"]);
    assert_eq!(bound(&pc, "ruqoku::CardsRedo", Scope::Cards), ["ctrl-shift-z", "ctrl-y"]);
    assert_eq!(bound(&mac, "ruqoku::CardsRedo", Scope::Cards), ["shift-cmd-z"]);
    assert_eq!(bound(&pc, "ruqoku::ViewOutline", Scope::Workspace), ["ctrl-3"]);
    assert_eq!(bound(&mac, "ruqoku::ViewOutline", Scope::Workspace), ["cmd-3"]);
    assert_eq!(bound(&mac, "ruqoku::OutlineTrash", Scope::Outline), ["cmd-backspace", "delete"]);
    assert_eq!(bound(&pc, "ruqoku::OutlineTrash", Scope::Outline), ["delete"]);
    assert_eq!(bound(&pc, "ruqoku::OutlineRedo", Scope::Outline), ["ctrl-shift-z", "ctrl-y"]);
    assert_eq!(bound(&mac, "ruqoku::OutlineRedo", Scope::Outline), ["shift-cmd-z"]);
    assert!(command("ruqoku::OutlineExpandAll").is_some_and(|c| c.palette));
    assert_eq!(pc.bindings_for("ruqoku::OutlineExpandAll").count(), 0);
    assert!(command("ruqoku::OutlineCollapseAll").is_some_and(|c| c.palette));
    assert_eq!(pc.bindings_for("ruqoku::OutlineCollapseAll").count(), 0);
    assert!(command("ruqoku::CopyKakuyomu").is_some_and(|c| c.palette));
    assert_eq!(pc.bindings_for("ruqoku::CopyKakuyomu").count(), 0);
    for id in [
        "ruqoku::CardsArrangementGrid",
        "ruqoku::CardsArrangementLanes",
        "ruqoku::CardsArrangementFreeform",
        "ruqoku::CardsTidy",
        "ruqoku::CardsApplyOrder",
    ] {
        let cmd = command(id).expect(id);
        assert!(cmd.palette, "{id} should appear in palette");
        assert_eq!(cmd.scope, Scope::Cards, "{id} should be in Cards scope");
        assert_eq!(pc.bindings_for(id).count(), 0, "{id} should have no default binding");
        assert_eq!(mac.bindings_for(id).count(), 0, "{id} should have no default binding on mac");
    }
}

#[test]
fn keys_parse_like_the_framework() {
    let pc = Platform::Other;
    assert_eq!(keys("secondary-shift-z", pc).to_string(), "ctrl-shift-z");
    assert_eq!(keys("secondary-shift-z", Platform::Mac).to_string(), "shift-cmd-z");
    assert_eq!(keys("Shift-Ctrl-z", pc), keys("ctrl-shift-z", pc));
    assert_eq!(keys("super-a", pc), keys("cmd-a", pc));
    assert_eq!(keys("win-a", pc), keys("cmd-a", pc));
    assert_eq!(keys("ctrl-Z", pc), keys("ctrl-shift-z", pc));
    assert_eq!(keys("-", pc).strokes()[0].key, "-");
    assert_eq!(keys("F11", pc).to_string(), "f11");
    assert_eq!(keys("ctrl-k  ctrl-s", pc).to_string(), "ctrl-k ctrl-s");
    assert_eq!(keys("PageUp", pc).to_string(), "pageup");
    assert_eq!(keys("ctrl-あ", pc).to_string(), "ctrl-あ");
    for bad in ["", " ", "ctrl-", "ctrl", "hyper-a", "ctrl-esc", "ctrl-zz", "f0", "f36", "f01", "ctrl--x", "a-b"] {
        assert!(Keys::parse(bad, pc).is_err(), "{bad:?} parsed");
    }
}

#[test]
fn shortcuts_are_shown_only_where_they_still_apply() {
    let pc = Platform::Other;
    let palette = command("rq_editor::ShowCharacterPalette").unwrap();
    assert!(palette.available(Platform::Mac));
    assert!(!palette.available(pc));
    let mut o = Overrides::default();
    o.set(Scope::Global, command("ruqoku::UserGuide").unwrap(), &[keys("ctrl-r", pc)]);
    o.set(Scope::Editor, command("rq_editor::Ruby").unwrap(), &[keys("left", pc)]);
    o.set(Scope::EditorVertical, command("rq_editor::Emphasis").unwrap(), &[keys("ctrl-a", pc)]);
    let map = Keymap::new(pc, &o);
    assert_eq!(map.shown("rq_editor::PrevChar"), Some(&keys("up", pc)));
    assert_eq!(map.shown("rq_editor::SelectAll"), Some(&keys("ctrl-a", pc)));
    assert_eq!(map.shown("rq_editor::Ruby"), Some(&keys("left", pc)));
    o.reset(command("rq_editor::Ruby").unwrap());
    assert!(Keymap::new(pc, &o).shown("rq_editor::Ruby").is_none());
}

#[test]
fn overrides_replace_defaults_in_their_scope() {
    let pc = Platform::Other;
    let k = user(
        r#"
        [editor]
        "rq_editor::Ruby" = ["secondary-shift-y", "f4", "f4"]
        "rq_editor::Emphasis" = []

        [editor-vertical]
        "rq_editor::NextChar" = ["j"]

        [tree]
        "rq_editor::Ruby" = ["f9"]
        "#,
        pc,
    );
    assert!(k.problems().is_empty(), "{:?}", k.problems());
    assert_eq!(bound(&k, "rq_editor::Ruby", Scope::Editor), ["ctrl-shift-y", "f4"]);
    assert_eq!(bound(&k, "rq_editor::Ruby", Scope::Tree), ["f9"]);
    assert!(bound(&k, "rq_editor::Emphasis", Scope::Editor).is_empty());
    assert_eq!(bound(&k, "rq_editor::NextChar", Scope::EditorVertical), ["j"]);
    assert_eq!(bound(&k, "rq_editor::NextChar", Scope::EditorHorizontal), ["right"]);
    assert!(k.bindings_for("rq_editor::Ruby").all(|b| b.user));
    assert!(k.bindings_for("rq_editor::NextChar").any(|b| !b.user));
    assert!(k.bindings().iter().skip_while(|b| !b.user).all(|b| b.user));
    let defaults = Keymap::defaults(pc);
    let untouched =
        |b: &&Binding| !["rq_editor::Ruby", "rq_editor::Emphasis", "rq_editor::NextChar"].contains(&b.command.id);
    assert!(defaults.bindings().iter().filter(untouched).eq(k.bindings().iter().filter(untouched)));
}

#[test]
fn bad_entries_are_reported_and_keep_the_defaults() {
    let pc = Platform::Other;
    let k = user(
        r#"
        version = 2

        [editr]
        "rq_editor::Ruby" = ["f4"]

        [editor]
        "rq_editor::Rubby" = ["f4"]
        "rq_editor::Ruby" = ["f4", "ctrl-esc"]
        "rq_editor::Undo" = "ctrl-u"
        "rq_editor::Redo" = [1]
        "rq_editor::Copy" = ["f6"]
        "#,
        pc,
    );
    let bad = |command: &str, keys: &str| Problem::BadKeys {
        scope: Scope::Editor,
        command: command.to_string(),
        keys: keys.to_string(),
    };
    assert_eq!(
        k.problems(),
        [
            Problem::UnknownScope("version".into()),
            Problem::UnknownScope("editr".into()),
            Problem::UnknownCommand { scope: Scope::Editor, command: "rq_editor::Rubby".into() },
            bad("rq_editor::Ruby", "ctrl-esc"),
            bad("rq_editor::Undo", "\"ctrl-u\""),
            bad("rq_editor::Redo", "1"),
        ]
    );
    assert_eq!(bound(&k, "rq_editor::Ruby", Scope::Editor), ["ctrl-r"]);
    assert_eq!(bound(&k, "rq_editor::Undo", Scope::Editor), ["ctrl-z"]);
    assert_eq!(bound(&k, "rq_editor::Redo", Scope::Editor), ["ctrl-shift-z", "ctrl-y"]);
    assert_eq!(bound(&k, "rq_editor::Copy", Scope::Editor), ["f6"]);
    assert!(matches!(Overrides::parse("[editor"), Err(Problem::Unreadable(_))));
    let k = user("editor = 3", pc);
    assert_eq!(k.problems(), [Problem::NotATable(Scope::Editor)]);
    assert_eq!(bound(&k, "rq_editor::Undo", Scope::Editor), ["ctrl-z"]);
}

#[test]
fn clashes_follow_scope_overlap() {
    let pc = Platform::Other;
    let k = Keymap::defaults(pc);
    let ids = |scope, s: &str| -> Vec<&str> {
        let ks = keys(s, pc);
        k.clashes(scope, &ks).map(|b| b.command.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(Scope::Editor, "ctrl-r"), ["rq_editor::Ruby"]);
    assert_eq!(ids(Scope::Editor, "left"), ["rq_editor::PrevChar", "rq_editor::NextLine"]);
    assert_eq!(ids(Scope::EditorVertical, "left"), ["rq_editor::NextLine"]);
    assert_eq!(
        ids(Scope::Global, "ctrl-z"),
        ["rq_editor::Undo", "ruqoku::TreeUndo", "ruqoku::CardsUndo", "ruqoku::OutlineUndo"]
    );
    assert_eq!(ids(Scope::Tree, "ctrl-o"), ["ruqoku::OpenProject"]);
    assert_eq!(ids(Scope::Cards, "ctrl-o"), ["ruqoku::OpenProject"]);
    assert_eq!(ids(Scope::Outline, "ctrl-o"), ["ruqoku::OpenProject"]);
    assert!(ids(Scope::Workspace, "ctrl-z").is_empty());
    assert!(ids(Scope::Tree, "ctrl-r").is_empty());
    assert!(ids(Scope::Cards, "ctrl-r").is_empty());
    assert!(ids(Scope::Outline, "ctrl-r").is_empty());
    assert_eq!(ids(Scope::Editor, "ctrl-r ctrl-r"), ["rq_editor::Ruby"]);

    let k = user("[global]\n\"ruqoku::ToggleTree\" = [\"ctrl-z\"]\n[editor]\n\"rq_editor::Ruby\" = [\"ctrl-y\"]\n", pc);
    let mut found: Vec<(&str, &str)> = k.conflicts().iter().map(|(a, b)| (a.command.id, b.command.id)).collect();
    found.sort();
    assert_eq!(
        found,
        [
            ("rq_editor::Redo", "rq_editor::Ruby"),
            ("rq_editor::Undo", "ruqoku::ToggleTree"),
            ("ruqoku::CardsUndo", "ruqoku::ToggleTree"),
            ("ruqoku::OutlineUndo", "ruqoku::ToggleTree"),
            ("ruqoku::TreeUndo", "ruqoku::ToggleTree")
        ]
    );
}

#[test]
fn overrides_round_trip() {
    let pc = Platform::Other;
    let mut o = Overrides::parse("# mine\n[future]\n\"x::Y\" = [\"f1\"]\n").unwrap();
    let ruby = command("rq_editor::Ruby").unwrap();
    let undo = command("ruqoku::TreeUndo").unwrap();
    o.set(Scope::Editor, ruby, &[keys("secondary-shift-y", pc), keys("f4", pc)]);
    o.set(Scope::Tree, undo, &[]);
    o.set(Scope::Tree, ruby, &[keys("f9", pc)]);

    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("keymap.toml");
    std::fs::write(&path, o.text()).unwrap();
    let text = o.text();
    assert!(text.contains("# mine") && text.contains("[future]"), "{text}");
    let (mut back, p) = Overrides::load_from(&path);
    assert!(p.is_none());
    let k = Keymap::new(pc, &back);
    assert_eq!(bound(&k, "rq_editor::Ruby", Scope::Editor), ["ctrl-shift-y", "f4"]);
    assert_eq!(bound(&k, "rq_editor::Ruby", Scope::Tree), ["f9"]);
    assert!(bound(&k, "ruqoku::TreeUndo", Scope::Tree).is_empty());
    assert_eq!(k.problems(), [Problem::UnknownScope("future".into())]);

    back.reset(ruby);
    let k = Keymap::new(pc, &back);
    assert_eq!(bound(&k, "rq_editor::Ruby", Scope::Editor), ["ctrl-r"]);
    assert!(bound(&k, "rq_editor::Ruby", Scope::Tree).is_empty());
    assert!(bound(&k, "ruqoku::TreeUndo", Scope::Tree).is_empty());
    back.reset(undo);
    let text = back.text();
    assert!(!text.contains("[tree]") && !text.contains("[editor]") && text.contains("[future]"), "{text}");

    let (none, p) = Overrides::load_from(&tmp.path().join("absent.toml"));
    assert!(none.is_empty() && p.is_none());
}

#[test]
fn commands_are_listed_in_the_scopes_of_their_keys() {
    let (pc, mac) = (Platform::Other, Platform::Mac);
    let scopes = |k: &Keymap, id: &str| k.scopes_of(command(id).unwrap());
    let k = Keymap::defaults(pc);
    assert_eq!(scopes(&k, "rq_editor::Ruby"), [Scope::Editor]);
    assert_eq!(scopes(&k, "rq_editor::PrevChar"), [Scope::EditorHorizontal, Scope::EditorVertical]);
    assert_eq!(scopes(&k, "rq_editor::LineStart"), [Scope::Editor]);
    assert_eq!(
        scopes(&Keymap::defaults(mac), "rq_editor::LineStart"),
        [Scope::Editor, Scope::EditorHorizontal, Scope::EditorVertical]
    );
    assert_eq!(scopes(&k, "ruqoku::CopyKakuyomu"), [Scope::Workspace], "no keys: its own scope");
    let k = user("[editor-horizontal]\n\"rq_editor::PrevChar\" = []\n[tree]\n\"rq_editor::Ruby\" = []\n", pc);
    assert_eq!(scopes(&k, "rq_editor::PrevChar"), [Scope::EditorHorizontal, Scope::EditorVertical]);
    assert_eq!(scopes(&k, "rq_editor::Ruby"), [Scope::Editor, Scope::Tree]);
    let o = k.overrides();
    assert!(o.has(Scope::Tree, command("rq_editor::Ruby").unwrap()));
    assert!(!o.has(Scope::Editor, command("rq_editor::Ruby").unwrap()));
}

#[test]
fn keys_are_added_reassigned_and_removed() {
    let pc = Platform::Other;
    let k = Keymap::defaults(pc);
    let (split, close, ruby) = (
        command("ruqoku::SplitRight").unwrap(),
        command("ruqoku::ClosePane").unwrap(),
        command("rq_editor::Ruby").unwrap(),
    );
    let w = Scope::Workspace;

    let f12 = keys("f12", pc);
    assert!(k.rivals(split, w, &f12).is_empty());
    let k = Keymap::new(pc, &k.adding(split, w, &f12));
    assert_eq!(bound(&k, split.id, w), ["ctrl-\\", "f12"]);

    let rivals: Vec<&str> = k.rivals(close, w, &f12).iter().map(|b| b.command.id).collect();
    assert_eq!(rivals, [split.id]);
    let k = Keymap::new(pc, &k.adding(close, w, &f12));
    assert_eq!(bound(&k, split.id, w), ["ctrl-\\"]);
    assert_eq!(bound(&k, close.id, w), ["ctrl-w", "f12"]);
    assert!(k.rivals(close, w, &f12).is_empty());
    assert_eq!(Keymap::new(pc, &k.adding(close, w, &f12)).keys_of(close, w), k.keys_of(close, w));

    let o = Overrides::parse("[workspace]\n\"ruqoku::SplitDown\" = [\"f8 a\", \"f8 b\", \"f9\"]\n").unwrap();
    let k = Keymap::new(pc, &o);
    let f8 = keys("f8", pc);
    assert_eq!(k.rivals(split, w, &f8).len(), 3, "two chords and the default print preview binding");
    let k = Keymap::new(pc, &k.adding(split, w, &f8));
    assert!(bound(&k, "ruqoku::PrintPreview", w).is_empty());
    assert_eq!(bound(&k, "ruqoku::SplitDown", w), ["f9"]);
    assert_eq!(bound(&k, split.id, w), ["ctrl-\\", "f8"]);

    let k = Keymap::new(pc, &k.removing(ruby, Scope::Editor, &keys("ctrl-r", pc)));
    assert!(bound(&k, ruby.id, Scope::Editor).is_empty());
    assert!(k.overrides().has(Scope::Editor, ruby));
    assert!(k.overrides().text().contains("\"rq_editor::Ruby\" = []"), "{}", k.overrides().text());
}

#[test]
fn a_reset_can_find_its_keys_taken() {
    let pc = Platform::Other;
    let (split, close) = (command("ruqoku::SplitRight").unwrap(), command("ruqoku::ClosePane").unwrap());
    let w = Scope::Workspace;
    let k = Keymap::defaults(pc);
    let k = Keymap::new(pc, &k.adding(split, w, &keys("ctrl-w", pc)));
    assert!(k.rivals_of(close).is_empty(), "Close pane has no keys left");
    let mut o = k.overrides().clone();
    o.reset(close);
    let k = Keymap::new(pc, &o);
    let rivals: Vec<(&str, String)> = k.rivals_of(close).iter().map(|b| (b.command.id, b.keys.to_string())).collect();
    assert_eq!(rivals, [(split.id, "ctrl-w".to_string())]);
    let k = Keymap::new(pc, &k.without(&k.rivals_of(close)));
    assert_eq!(bound(&k, split.id, w), ["ctrl-\\"]);
    assert_eq!(bound(&k, close.id, w), ["ctrl-w"]);
    assert!(!k.overrides().has(w, close), "the reset command keeps its defaults");
}

#[test]
fn keys_read_as_key_caps() {
    let caps = |s: &str, p: Platform| -> Vec<Vec<String>> {
        Keys::parse(s, p).unwrap().strokes().iter().map(|k| k.caps(p)).collect()
    };
    let logo = if cfg!(target_os = "windows") { "Win" } else { "Super" };
    assert_eq!(caps("secondary-f", Platform::Other), [["Ctrl", "F"]]);
    assert_eq!(caps("secondary-shift-p", Platform::Mac), [["⇧", "⌘", "P"]]);
    assert_eq!(caps("ctrl-alt-shift-left", Platform::Other), [["Ctrl", "Alt", "Shift", "←"]]);
    assert_eq!(caps("ctrl-shift-\\", Platform::Other), [["Ctrl", "Shift", "\\"]]);
    assert_eq!(caps("alt-pageup", Platform::Other), [["Alt", "PgUp"]]);
    assert_eq!(caps("f9", Platform::Other), [["F9"]]);
    assert_eq!(caps("cmd-enter", Platform::Other), [[logo, "Enter"]]);
    assert_eq!(caps("cmd-enter", Platform::Mac), [["⌘", "↩"]]);
    assert_eq!(caps("ctrl-k ctrl-s", Platform::Other), [["Ctrl", "K"], ["Ctrl", "S"]]);
    assert_eq!(caps("ctrl--", Platform::Other), [["Ctrl", "-"]]);
}

#[test]
fn keys_have_a_readable_label() {
    let label = |s: &str, p: Platform| Keys::parse(s, p).unwrap().label(p);
    assert_eq!(label("secondary-shift-p", Platform::Other), "Ctrl+Shift+P");
    assert_eq!(label("secondary-shift-p", Platform::Mac), "⇧⌘P");
    assert_eq!(label("ctrl-k ctrl-s", Platform::Other), "Ctrl+K Ctrl+S");
    assert_eq!(label("escape", Platform::Other), "Esc");
}
