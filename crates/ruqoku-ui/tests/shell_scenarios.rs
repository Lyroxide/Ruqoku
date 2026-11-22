//! Scenario tests for the project window (§4): the tree, the panes and the
//! project entity between them, driven through their key bindings in a
//! headless window over a real project on disk.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Focusable, InputEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, TestAppContext, Window, WindowBounds, point, px, size,
};

use ruqoku_core::doc::Pos;
use ruqoku_core::export::Site;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{Keymap, Keys, Overrides, Scope, command};
use ruqoku_core::layout::MAX_PANES;
use ruqoku_core::notation;
use ruqoku_core::project::{
    DropAt, ItemId, ItemKind, MetaChange, Place, Project, Reason, SnapshotKind, Template, TextKind, ValueKind,
    WritingMode,
};
use ruqoku_core::save_queue::SaveQueue;
use ruqoku_core::search::{Matcher, Query};
use ruqoku_core::settings::{AppSettings, TreeBadge, TreeLabel};
use ruqoku_core::workspace::{WindowState, WorkspaceState};
use ruqoku_editor::keymap::{self, ActiveKeymap};
use ruqoku_editor::view::{DocPos, ViewSelection};
use ruqoku_editor::{DocModel, EditorConfig, EditorEvent, FindQuery, Translate};
use ruqoku_text::FontRegistry;
use gpui_kit::component::input::InputState;
use ruqoku_ui::finder::FinderKind;
use ruqoku_ui::notices::{Jump, NoticeAction, NoticeEvent};
use ruqoku_ui::pane::{Pane, PaneEvent};
use ruqoku_ui::placement;
use ruqoku_ui::search::{SearchEvent, SidebarTab};
use ruqoku_ui::settings_page::{AppFiles, SettingsEvent, SettingsPage};
use ruqoku_ui::shortcuts::{Recording, Row};
use ruqoku_ui::tree::{TreeCommand, TreeEvent};
use ruqoku_ui::workspace::Workspace;

fn setup(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        let fonts = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts"));
        cx.set_global(EditorConfig::new(AppSettings::default(), Arc::new(FontRegistry::new(fonts))));
        keymap::install_defaults(cx);
    });
}

/// A project whose manuscript holds documents A (一二三) and B (四五), in a
/// folder removed when the test ends.
struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    a: ItemId,
    b: ItemId,
}

fn fixture() -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
    let ms = p.manifest().manuscript.clone();
    let a = p.create_item(ItemKind::Text, "A", Place::LastIn(ms.clone())).unwrap();
    let b = p.create_item(ItemKind::Text, "B", Place::LastIn(ms)).unwrap();
    p.save_text(&a, notation::read_document("一二三"), Vec::new());
    p.save_text(&b, notation::read_document("四五"), Vec::new());
    p.queue().flush(Duration::from_secs(5)).unwrap();
    Fixture { _dir: dir, root, a, b }
}

fn frame(window: &mut Window, cx: &mut App) {
    window.refresh();
    window.draw(cx).clear(cx);
}

struct Win {
    window: AnyWindowHandle,
    ws: Entity<Workspace>,
}

fn open(cx: &mut TestAppContext, root: &Path) -> Win {
    let project = Project::open_unlocked(root, Lang::En).unwrap();
    let handle = cx.open_window(size(px(1280.0), px(820.0)), move |window, cx| Workspace::new(project, window, cx));
    let ws = handle.update(cx, |_, _, cx| cx.entity()).unwrap();
    let win = Win { window: handle.into(), ws };
    // Focus events reach views only in the active window.
    win.with(cx, |w, _| w.activate_window());
    cx.run_until_parked();
    win.with(cx, frame);
    win
}

impl Win {
    fn with<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        cx.update_window(self.window, |_, window, cx| f(window, cx)).unwrap()
    }

    fn ws<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> R {
        let ws = self.ws.clone();
        let r = self.with(cx, move |w, cx| ws.update(cx, |ws, cx| f(ws, w, cx)));
        // Panes read bodies in the background.
        cx.run_until_parked();
        self.with(cx, frame);
        r
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        for k in keys.split(' ') {
            self.with(cx, |w, cx| {
                let Ok(key) = Keystroke::parse_with_os(k, cx.platform_info().os) else { panic!("bad keystroke {k}") };
                frame(w, cx);
                w.dispatch_keystroke(key, cx);
                frame(w, cx);
            });
            cx.run_until_parked();
            self.with(cx, frame);
        }
    }

    /// Types characters one key at a time, as a keyboard without an IME does.
    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        for c in text.chars() {
            let s = c.to_string();
            self.with(cx, |w, cx| {
                let Ok(mut key) = Keystroke::parse_with_os(&s, cx.platform_info().os) else {
                    panic!("bad keystroke {s}")
                };
                key.key_char = Some(s);
                frame(w, cx);
                w.dispatch_keystroke(key, cx);
                frame(w, cx);
            });
        }
    }

    /// Presses the left button at `x` across the middle of the window, moves
    /// through each of `to` and lets go at the last.
    fn drag(&self, cx: &mut TestAppContext, x: f32, to: &[f32]) {
        let (y, modifiers, button) = (px(400.0), Modifiers::default(), MouseButton::Left);
        let end = to.last().copied().unwrap_or(x);
        self.with(cx, |w, cx| {
            let down =
                MouseDownEvent { button, position: point(px(x), y), modifiers, click_count: 1, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
            frame(w, cx);
            for &x in to {
                let moved = MouseMoveEvent { position: point(px(x), y), pressed_button: Some(button), modifiers };
                w.dispatch_event(moved.to_platform_input(), cx);
                frame(w, cx);
            }
            let up = MouseUpEvent { button, position: point(px(end), y), modifiers, click_count: 1 };
            w.dispatch_event(up.to_platform_input(), cx);
            frame(w, cx);
        });
    }

    fn double_click(&self, cx: &mut TestAppContext, x: f32) {
        let (position, modifiers, button) = (point(px(x), px(400.0)), Modifiers::default(), MouseButton::Left);
        self.with(cx, |w, cx| {
            for click_count in [1, 2] {
                let down = MouseDownEvent { button, position, modifiers, click_count, first_mouse: false };
                w.dispatch_event(down.to_platform_input(), cx);
                frame(w, cx);
                w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count }.to_platform_input(), cx);
                frame(w, cx);
            }
        });
    }

    fn tree_width(&self, cx: &mut TestAppContext) -> f32 {
        self.ws.read_with(cx, |ws, _| ws.tree_width())
    }

    fn panes(&self, cx: &mut TestAppContext) -> Vec<Entity<Pane>> {
        self.ws.read_with(cx, |ws, _| ws.panes())
    }

    fn pane(&self, cx: &mut TestAppContext, i: usize) -> Entity<Pane> {
        self.panes(cx).remove(i)
    }

    /// What each pane shows, left to right.
    fn items(&self, cx: &mut TestAppContext) -> Vec<Option<ItemId>> {
        self.ws.read_with(cx, |ws, cx| ws.panes().iter().map(|p| p.read(cx).item().cloned()).collect())
    }

    fn active(&self, cx: &mut TestAppContext) -> usize {
        let active = self.ws.read_with(cx, |ws, _| ws.active_pane().clone());
        self.panes(cx).iter().position(|p| *p == active).unwrap()
    }

    fn focus_tree(&self, cx: &mut TestAppContext) {
        let tree = self.ws.read_with(cx, |ws, _| ws.tree().clone());
        self.with(cx, |w, cx| {
            tree.read(cx).focus_handle(cx).focus(w, cx);
            frame(w, cx);
        });
    }

    fn focus_pane(&self, cx: &mut TestAppContext, i: usize) {
        let pane = self.pane(cx, i);
        self.with(cx, |w, cx| {
            pane.update(cx, |p, cx| p.focus(w, cx));
            frame(w, cx);
        });
    }

    /// What the inspector shows.
    fn inspected(&self, cx: &mut TestAppContext) -> Vec<ItemId> {
        let inspector = self.ws.read_with(cx, |ws, _| ws.inspector().clone());
        inspector.read_with(cx, |i, _| i.items().to_vec())
    }

    /// The number of documents a pane's editor stitches together.
    fn sources(&self, cx: &mut TestAppContext, i: usize) -> usize {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| p.editor().map_or(0, |e| e.read(cx).source_count()))
    }

    fn continuous(&self, cx: &mut TestAppContext, i: usize) -> Vec<ItemId> {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, _| p.continuous().to_vec())
    }

    fn editor_focused(&self, cx: &mut TestAppContext, i: usize) -> bool {
        let pane = self.pane(cx, i);
        self.with(cx, |w, cx| pane.read(cx).editor_focused(w, cx))
    }

    /// The buffer a pane shows.
    fn doc(&self, cx: &mut TestAppContext, i: usize) -> Entity<DocModel> {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| p.editor().expect("a document").read(cx).source(0).clone())
    }

    /// The caret of a pane as (para, off).
    fn caret(&self, cx: &mut TestAppContext, i: usize) -> (usize, usize) {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| {
            let s = p.editor().expect("a document").read(cx).selection();
            (s.head.pos.para, s.head.pos.off)
        })
    }

    /// Flushes and closes the window, so that nothing is written once the
    /// project folder is gone.
    fn close(self, cx: &mut TestAppContext) {
        let flush = self.ws(cx, |ws, w, cx| ws.prepare_close(w, cx));
        cx.foreground_executor().block_test(flush).unwrap();
        self.with(cx, |w, _| w.remove_window());
        drop(self.ws);
        cx.run_until_parked();
    }
}

fn text(cx: &mut TestAppContext, m: &Entity<DocModel>) -> String {
    m.read_with(cx, |m, _| m.doc().plain_text())
}

fn title(cx: &mut TestAppContext, m: &Entity<DocModel>) -> String {
    m.read_with(cx, |m, _| m.title().to_string())
}

/// TR-1, TR-6, PN-4: the tree opens documents in the active pane, and the
/// active pane is the one last focused.
#[gpui::test]
fn tree_opens_documents_in_the_active_pane(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    assert_eq!(win.items(cx), [None]);
    // Rows: Manuscript, A, B, Research, Trash.
    win.focus_tree(cx);
    win.press(cx, "down down enter");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert!(win.editor_focused(cx, 0), "Enter focuses the pane it opened in");

    win.press(cx, "ctrl-\\");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.a.clone())]);
    assert_eq!(win.active(cx), 1, "the new pane is active");
    assert!(win.editor_focused(cx, 1));

    // The tree follows the active pane: A is selected, so Down reaches B.
    win.focus_tree(cx);
    win.press(cx, "down enter");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())]);

    win.focus_pane(cx, 0);
    assert_eq!(win.active(cx), 0);
    win.focus_tree(cx);
    win.press(cx, "down enter");
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.b.clone())]);
    win.close(cx);
}

/// §3.4: a document in two panes is one document; each pane keeps its caret.
#[gpui::test]
fn panes_share_text_but_not_carets(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "end ctrl-\\");
    assert_eq!(win.caret(cx, 1), (0, 9), "a split starts where its source is");
    assert_eq!(win.doc(cx, 0), win.doc(cx, 1), "one buffer for both panes");

    win.press(cx, "home");
    win.type_text(cx, "甲");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "甲一二三");
    assert_eq!(win.caret(cx, 1), (0, 3));
    assert_eq!(win.caret(cx, 0), (0, 12), "the other pane's caret stays after 三");
    win.close(cx);
}

/// PN-1, PN-2, PN-7: up to four panes; the last one cannot be closed. The
/// keys act on the active pane wherever focus is (PN-4).
#[gpui::test]
fn split_and_close_panes(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.focus_tree(cx);
    for _ in 0..MAX_PANES {
        win.press(cx, "ctrl-\\");
    }
    assert_eq!(win.panes(cx).len(), MAX_PANES, "a fifth split is refused");
    assert_eq!(win.active(cx), MAX_PANES - 1);

    win.focus_pane(cx, 1);
    win.press(cx, "ctrl-w");
    assert_eq!(win.panes(cx).len(), MAX_PANES - 1);
    assert_eq!(win.active(cx), 1, "the pane that took the closed one's place is active");
    assert!(win.editor_focused(cx, 1));
    win.focus_tree(cx);
    win.press(cx, "ctrl-w");
    assert_eq!(win.panes(cx).len(), MAX_PANES - 2, "Mod+W from the tree closes the active pane");
    for _ in 0..MAX_PANES {
        win.press(cx, "ctrl-w");
    }
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

/// SH-12: quick open's `Enter` opens in the active pane and `Alt+Enter` in
/// the next one, splitting when there is only one (TR-1).
#[gpui::test]
fn quick_open_in_the_next_pane(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let quick_open = |query: &str, key: &str, cx: &mut TestAppContext| {
        win.press(cx, "ctrl-p");
        win.type_text(cx, query);
        win.press(cx, key);
        assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()), "quick open closes");
    };

    quick_open("B", "alt-enter", cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())], "a split opens beside the one pane");
    assert_eq!(win.active(cx), 1, "the next pane becomes active");

    quick_open("B", "alt-enter", cx);
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.b.clone())], "an existing next pane is reused");
    assert_eq!(win.active(cx), 0);

    quick_open("A", "enter", cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())], "Enter stays in the active pane");
    assert_eq!(win.active(cx), 0);
    win.close(cx);
}

/// SH-4: the panes, what each shows, and which is active come back, each
/// pane at its own place in a document (ED-22).
#[gpui::test]
fn layout_comes_back(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "end ctrl-\\ home");
    win.ws(cx, |ws, w, cx| ws.open_in(1, &f.b, true, w, cx));
    win.ws(cx, |ws, w, cx| ws.open_in(1, &f.a, true, w, cx));
    assert_eq!(win.caret(cx, 1), (0, 0), "a pane comes back to where it left the document");
    win.close(cx);

    let win = open(cx, &f.root);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.a.clone())]);
    assert_eq!(win.active(cx), 1);
    assert_eq!(win.caret(cx, 0), (0, 9));
    assert_eq!(win.caret(cx, 1), (0, 0));
    win.close(cx);
}

/// SH-2: the tree's edge is dragged to resize it, within limits; the width
/// comes back with the project; a double click on the edge restores the
/// first width.
#[gpui::test]
fn the_tree_is_resized_by_its_edge(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    assert_eq!(win.tree_width(cx), 240.0);
    // The edge is the tree's last few pixels.
    win.drag(cx, 238.0, &[250.0, 300.0, 330.0]);
    assert_eq!(win.tree_width(cx), 330.0);
    // Saved once the edge is let go.
    win.ws.read_with(cx, |ws, cx| ws.queue(cx)).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(WorkspaceState::load(&WorkspaceState::path_in(&f.root)).tree_width, 330.0);
    win.drag(cx, 328.0, &[400.0, 900.0]);
    assert_eq!(win.tree_width(cx), 480.0, "no wider than the limit");
    win.drag(cx, 478.0, &[300.0, 20.0]);
    assert_eq!(win.tree_width(cx), 160.0, "no narrower than the limit");
    win.drag(cx, 158.0, &[200.0, 330.0]);
    // Away from the edge, a drag does not resize the tree.
    win.drag(cx, 200.0, &[250.0, 300.0]);
    assert_eq!(win.tree_width(cx), 330.0);
    win.close(cx);

    let win = open(cx, &f.root);
    assert_eq!(win.tree_width(cx), 330.0, "the width comes back");
    win.double_click(cx, 328.0);
    assert_eq!(win.tree_width(cx), 240.0);
    win.close(cx);
    let win = open(cx, &f.root);
    assert_eq!(win.tree_width(cx), 240.0);
    win.close(cx);
}

/// SH-4: the window's size and place are kept with the project, where
/// Ruqoku reads them when it next opens the project.
#[gpui::test]
fn the_window_place_is_kept(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    cx.simulate_window_resize(win.window, size(px(1400.0), px(900.0)));
    cx.run_until_parked();
    let s = win.ws.read_with(cx, |ws, _| ws.window_state()).expect("the window's place");
    assert_eq!((s.width, s.height, s.maximized), (1400.0, 900.0, false));
    win.close(cx);
    assert_eq!(WorkspaceState::load(&WorkspaceState::path_in(&f.root)).window, Some(s));
}

/// SH-3, SH-4: the window opens where the project left it while that is on
/// a display, and centred at the project's size, fitted to the display,
/// when it is not. It is never smaller than the minimum.
#[gpui::test]
fn the_window_opens_where_the_project_left_it(cx: &mut TestAppContext) {
    let at = |x, y, width, height, maximized| Some(WindowState { x, y, width, height, maximized });
    let b = |x: f32, y: f32, w: f32, h: f32| Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) };
    cx.update(|cx| {
        let open = |s| placement::opening_bounds(s, cx);
        // The test display is 1920 × 1080.
        assert_eq!(open(None), WindowBounds::Windowed(b(320.0, 130.0, 1280.0, 820.0)));
        assert_eq!(open(at(100.0, 50.0, 1400.0, 900.0, false)), WindowBounds::Windowed(b(100.0, 50.0, 1400.0, 900.0)));
        assert_eq!(open(at(100.0, 50.0, 1400.0, 900.0, true)), WindowBounds::Maximized(b(100.0, 50.0, 1400.0, 900.0)));
        // Its display is gone.
        assert_eq!(open(at(2500.0, 50.0, 2400.0, 900.0, false)), WindowBounds::Windowed(b(0.0, 90.0, 1920.0, 900.0)));
        assert_eq!(open(at(100.0, 50.0, 300.0, 200.0, false)), WindowBounds::Windowed(b(100.0, 50.0, 960.0, 600.0)));
        assert_eq!(open(at(f32::NAN, 50.0, 1400.0, 900.0, false)), open(None), "a damaged place is not used");
    });
}

/// SH-4: a project opened in the window already open gives it its size,
/// kept on the display.
#[gpui::test]
fn an_open_window_takes_the_projects_size(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let at = |width, height| WindowState { x: 300.0, y: 200.0, width, height, maximized: false };
    win.with(cx, |w, cx| placement::restore_size(at(1400.0, 900.0), w, cx));
    assert_eq!(win.with(cx, |w, _| w.bounds().size), size(px(1400.0), px(900.0)));
    // The window is at the top left of the 1920 × 1080 display, wherever the project left it.
    win.with(cx, |w, cx| placement::restore_size(at(2400.0, 1300.0), w, cx));
    assert_eq!(win.with(cx, |w, _| w.bounds().size), size(px(1920.0), px(1080.0)));
    win.with(cx, |w, cx| placement::restore_size(at(500.0, 400.0), w, cx));
    assert_eq!(win.with(cx, |w, _| w.bounds().size), size(px(960.0), px(600.0)));
    win.close(cx);
}

/// TR-2, TR-11, AR-20: a rename typed in the tree, and its undo, reach the
/// open document without anyone telling it.
#[gpui::test]
fn renames_reach_open_documents(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let doc = win.doc(cx, 0);
    assert_eq!(title(cx, &doc), "A");

    win.focus_tree(cx);
    win.press(cx, "f2");
    win.type_text(cx, "序章");
    win.press(cx, "enter");
    assert_eq!(title(cx, &doc), "序章");
    assert!(win.editor_focused(cx, 0), "Enter returns to the text of the document renamed");

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(title(cx, &doc), "A");
    win.press(cx, "ctrl-shift-z");
    assert_eq!(title(cx, &doc), "序章");
    win.close(cx);
}

/// TR-3, TR-6: Mod+N makes a document after the one being edited, names it
/// in place and opens it; the move keys and undo act on the tree, and what
/// they did is on disk.
#[gpui::test]
fn documents_are_made_and_moved_from_the_keyboard(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "ctrl-n");
    win.type_text(cx, "幕間");
    win.press(cx, "enter");
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let titles = |cx: &mut TestAppContext| project.read_with(cx, |p, _| manuscript_titles(p.project()));
    assert_eq!(titles(cx), ["A", "幕間", "B"]);
    let new = win.items(cx)[0].clone().expect("a document");
    assert!(new != f.a && new != f.b, "the new document is open");
    assert!(win.editor_focused(cx, 0), "Enter goes on to its text");

    win.focus_tree(cx);
    win.press(cx, "ctrl-up");
    assert_eq!(titles(cx), ["幕間", "A", "B"]);
    win.press(cx, "ctrl-down ctrl-down");
    assert_eq!(titles(cx), ["A", "B", "幕間"]);
    win.press(cx, "ctrl-z");
    assert_eq!(titles(cx), ["A", "幕間", "B"]);
    win.close(cx);
    assert_eq!(manuscript_titles(&Project::open_unlocked(&f.root, Lang::En).unwrap()), ["A", "幕間", "B"]);
}

fn manuscript_titles(p: &Project) -> Vec<String> {
    p.children(&p.manifest().manuscript).iter().map(|c| p.item(c).unwrap().title.clone()).collect()
}

/// §5.8.2, AR-20: assists follow the document's place, the settings and the
/// project settings.
#[gpui::test]
fn assists_follow_moves_and_settings(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let doc = win.doc(cx, 0);
    let assist = |cx: &mut TestAppContext| doc.read_with(cx, |m, _| m.config().assist.clone());
    assert!(assist(cx).indent, "indentation is on in the manuscript");

    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let a = f.a.clone();
    project.update(cx, |p, cx| {
        let research = p.project().manifest().research.clone();
        p.command(cx, |s| s.move_items(&[a], Place::LastIn(research))).unwrap();
    });
    assert!(!assist(cx).indent, "and off elsewhere");

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.assists.bracket_pairing = false));
    assert!(!assist(cx).bracket_pairing);

    project.update(cx, |p, cx| p.update_manifest(cx, |m| m.sites = vec![Site::Kakuyomu]));
    // RB-5: the ruby advisory of an open document follows the project's sites.
    assert_eq!(doc.read_with(cx, |m, _| m.config().sites.clone()), [Site::Kakuyomu]);
    win.close(cx);
}

/// §10.1: the manuscript count follows typing.
#[gpui::test]
fn manuscript_count_follows_typing(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    assert_eq!(win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx)), Some(5));
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, true, w, cx));
    win.type_text(cx, "甲乙");
    assert_eq!(win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx)), Some(7));
    win.close(cx);
}

/// AR-21, AR-22: documents that are not open are counted in the background,
/// also when they join the manuscript after the project opened.
#[gpui::test]
fn manuscript_count_follows_the_tree(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let c = {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let research = p.manifest().research.clone();
        let c = p.create_item(ItemKind::Text, "C", Place::LastIn(research)).unwrap();
        p.save_text(&c, notation::read_document("六七八"), Vec::new());
        p.queue().flush(Duration::from_secs(5)).unwrap();
        c
    };
    let win = open(cx, &f.root);
    let count = |cx: &mut TestAppContext| win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx));
    assert_eq!(count(cx), Some(5), "C is not in the manuscript");

    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let (ms, research) = project.read_with(cx, |p, _| {
        let m = p.project().manifest();
        (m.manuscript.clone(), m.research.clone())
    });
    project.update(cx, |p, cx| p.command(cx, |s| s.move_items(&[c], Place::LastIn(ms))).unwrap());
    cx.run_until_parked();
    assert_eq!(count(cx), Some(8), "C was read and counted when it joined");

    let b = f.b.clone();
    project.update(cx, |p, cx| p.command(cx, |s| s.move_items(&[b], Place::LastIn(research))).unwrap());
    assert_eq!(count(cx), Some(6), "B left");
    win.close(cx);
}

/// PF-14, PF-15: a document that is not valid UTF-8 is in the load report,
/// also when a pane shows it as the project opens.
#[gpui::test]
fn invalid_text_in_a_restored_pane_is_reported(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.close(cx);
    fs::write(f.root.join("items").join(&f.a).join("text.txt"), b"a\xffb").unwrap();

    let win = open(cx, &f.root);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let reported = notices.read_with(cx, |n, cx| {
        let want = cx.t("repair.invalid_utf8");
        n.list().iter().any(|n| n.detail.iter().any(|(t, _)| *t == want))
    });
    assert!(reported, "the load report names the invalid text");
    win.close(cx);
}

/// EX-3: a notice's "Show" link opens the document in the active pane at the place.
#[gpui::test]
fn show_links_jump_to_the_place(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let jump = Jump { item: f.b.clone(), pos: Pos::new(0, 3) };
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Show(jump)));
    cx.run_until_parked();
    win.with(cx, frame);
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(win.caret(cx, 0), (0, 3));
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

/// SH-23, SH-24: the user's keys replace the defaults, and installing a
/// keymap again replaces the bindings rather than adding to them, keeping the
/// component library's own.
#[gpui::test]
fn user_keys_replace_the_defaults(cx: &mut TestAppContext) {
    setup(cx);
    let all = |cx: &mut TestAppContext| cx.update(|cx| cx.key_bindings().borrow().bindings().len());
    let theirs = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.key_bindings().borrow().bindings().filter(|k| command(k.action().name()).is_none()).count())
    };
    let (count, kit) = (all(cx), theirs(cx));
    assert!(kit > 0, "the component library has bindings of its own");
    cx.update(|cx| {
        let o = Overrides::parse("[workspace]\n\"ruqoku::SplitRight\" = [\"f7\"]\n").unwrap();
        keymap::install(Keymap::new(keymap::platform(cx), &o), cx);
    });
    assert_eq!((all(cx), theirs(cx)), (count, kit));

    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "ctrl-\\");
    assert_eq!(win.panes(cx).len(), 1, "the default keys no longer split");
    win.press(cx, "f7");
    assert_eq!(win.panes(cx).len(), 2);
    win.press(cx, "ctrl-w");
    assert_eq!(win.panes(cx).len(), 1, "other commands keep their defaults");

    cx.update(keymap::install_defaults);
    assert_eq!((all(cx), theirs(cx)), (count, kit));
    win.press(cx, "f7 ctrl-\\");
    assert_eq!(win.panes(cx).len(), 2);
    win.close(cx);
}

/// AR-18: every command has an action and every action is a command, so the
/// palette, menus and shortcut editor list them all.
#[gpui::test]
fn commands_and_actions_agree(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        let problems = cx.global::<ActiveKeymap>().keymap().problems();
        assert!(problems.is_empty(), "{problems:?}");
        let unlisted: Vec<&str> = cx
            .all_action_names()
            .iter()
            .copied()
            .filter(|n| (n.starts_with("ruqoku::") || n.starts_with("rq_editor::")) && command(n).is_none())
            .collect();
        assert!(unlisted.is_empty(), "actions missing from the command table: {unlisted:?}");
    });
}

/// TR-5, SH-9: Shift+arrows select several items; the inspector shows the
/// selection while the tree has focus, and the active pane's document once
/// the pane has focus again.
#[gpui::test]
fn the_tree_selects_several_items(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    assert_eq!(win.inspected(cx), [f.a.clone()]);

    win.focus_tree(cx);
    win.press(cx, "shift-down");
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.a.clone(), f.b.clone()]);
    assert_eq!(win.inspected(cx), [f.a.clone(), f.b.clone()]);

    win.focus_pane(cx, 0);
    assert_eq!(win.inspected(cx), [f.a.clone()]);
    win.close(cx);
}

/// TR-4: items dropped in the tree move together, and one undo puts them back.
#[gpui::test]
fn dropped_items_move_together(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let folder = project.update(cx, |p, cx| {
        p.command(cx, |s| s.create_item(ItemKind::Folder, "F", Place::LastIn(ms.clone()))).unwrap()
    });
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    let (a, b) = (f.a.clone(), f.b.clone());
    tree.update(cx, |t, cx| t.drop_on(&folder, DropAt::Into, &[a, b], cx));
    let titles = |cx: &mut TestAppContext| project.read_with(cx, |p, _| manuscript_titles(p.project()));
    assert_eq!(titles(cx), ["F"]);
    let inside = project.read_with(cx, |p, _| p.project().children(&folder).to_vec());
    assert_eq!(inside, [f.a.clone(), f.b.clone()]);
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.a.clone(), f.b.clone()], "the moved items stay selected");

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(titles(cx), ["A", "B", "F"]);
    win.close(cx);
}

/// CV-1, CV-9, CV-10, §6: a container opens in the Continuous view, which
/// follows the tree; a document in it is scrolled to rather than opened;
/// Mod+1 switches views; the view comes back with the project (SH-4).
#[gpui::test]
fn containers_open_in_the_continuous_view(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    assert_eq!(win.continuous(cx, 0), [ms.clone()]);
    assert_eq!(win.sources(cx, 0), 2);
    assert_eq!(win.items(cx), [Some(f.a.clone())], "the caret starts in the first document");

    let c = project.update(cx, |p, cx| {
        p.command(cx, |s| s.create_item(ItemKind::Text, "C", Place::LastIn(ms.clone()))).unwrap()
    });
    cx.run_until_parked();
    win.with(cx, frame);
    assert_eq!(win.sources(cx, 0), 3, "a new document joins the view");

    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, false, w, cx));
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the view stays");
    assert_eq!(win.items(cx), [Some(f.b.clone())], "and the caret goes to B");

    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-1");
    assert!(win.continuous(cx, 0).is_empty());
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(win.sources(cx, 0), 1);
    win.press(cx, "ctrl-1");
    assert_eq!(win.continuous(cx, 0), [f.b.clone()]);

    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    win.ws(cx, |ws, w, cx| ws.open_in(0, &c, false, w, cx));
    assert_eq!(win.items(cx), [Some(c.clone())]);
    win.close(cx);

    let win = open(cx, &f.root);
    assert_eq!(win.continuous(cx, 0), [ms.clone()]);
    assert_eq!(win.sources(cx, 0), 3);
    assert_eq!(win.items(cx), [Some(c)], "the caret comes back in the document it was in");
    win.close(cx);
}

/// TR-7: items dropped on a pane open there, one document alone and several
/// in the Continuous view; CV-8: a boundary title opens its document alone.
#[gpui::test]
fn items_dropped_on_a_pane_open_there(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let pane = win.pane(cx, 0);
    let both = vec![f.a.clone(), f.b.clone()];
    pane.update(cx, |_, cx| cx.emit(PaneEvent::Dropped(both.clone())));
    cx.run_until_parked();
    win.with(cx, frame);
    assert_eq!(win.continuous(cx, 0), both);
    assert_eq!(win.sources(cx, 0), 2);

    let b = f.b.clone();
    pane.update(cx, |_, cx| cx.emit(PaneEvent::OpenAlone(b)));
    cx.run_until_parked();
    win.with(cx, frame);
    assert!(win.continuous(cx, 0).is_empty());
    assert_eq!(win.items(cx), [Some(f.b.clone())]);

    let a = vec![f.a.clone()];
    pane.update(cx, |_, cx| cx.emit(PaneEvent::Dropped(a)));
    cx.run_until_parked();
    win.with(cx, frame);
    assert!(win.continuous(cx, 0).is_empty());
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

/// CV-8: a boundary title clicked selects its document in the tree, even
/// inside the container selected there. CV-9: with the setting off, a
/// document clicked in the tree leaves the Continuous view for the Editor
/// view; the container itself still stays where it is.
#[gpui::test]
fn boundary_titles_and_tree_clicks(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    let selected = |cx: &mut TestAppContext| tree.read_with(cx, |t, cx| t.selection(cx));
    tree.update(cx, |t, cx| t.select_only(&ms, cx));
    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert_eq!(selected(cx), [ms.clone()], "the caret's document is inside the selection");

    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().expect("the view").clone());
    let b = f.b.clone();
    editor.update(cx, |_, cx| cx.emit(EditorEvent::HeadingClicked(b)));
    cx.run_until_parked();
    win.with(cx, frame);
    assert_eq!(selected(cx), [f.b.clone()]);

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.tree_click_scrolls = false));
    let click = |cx: &mut TestAppContext, item: &ItemId| {
        tree.update(cx, |_, cx| cx.emit(TreeEvent::Open { item: item.clone(), focus: false }));
        cx.run_until_parked();
    };
    // Showing a document from elsewhere, as Split at Caret does, still scrolls.
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, false, w, cx));
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the setting is for the tree alone");
    click(cx, &ms);
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the subject itself stays");
    click(cx, &f.b);
    assert!(win.continuous(cx, 0).is_empty(), "the view is left");
    assert_eq!((win.items(cx), win.sources(cx, 0)), (vec![Some(f.b.clone())], 1));
    win.close(cx);
}

/// §6: a container opens in the view last used for it, now and when the
/// project is opened again. A document with no children always opens in
/// the Editor view, and is not remembered.
#[gpui::test]
fn containers_open_in_the_view_last_used(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let a = f.a.clone();
    project.update(cx, |p, cx| p.command(cx, |s| s.create_item(ItemKind::Text, "A1", Place::LastIn(a))).unwrap());
    cx.run_until_parked();
    let open_b_then_a = |cx: &mut TestAppContext| {
        win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, true, w, cx));
        assert!(win.continuous(cx, 0).is_empty());
        win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    };
    open_b_then_a(cx);
    assert!(win.continuous(cx, 0).is_empty(), "a document opens in the Editor view at first");
    win.press(cx, "ctrl-1");
    assert_eq!(win.continuous(cx, 0), [f.a.clone()]);
    open_b_then_a(cx);
    assert_eq!(win.continuous(cx, 0), [f.a.clone()], "the Continuous view was used last");
    assert_eq!(win.sources(cx, 0), 2);
    win.press(cx, "ctrl-1");
    assert!(win.continuous(cx, 0).is_empty());
    open_b_then_a(cx);
    assert!(win.continuous(cx, 0).is_empty(), "now the Editor view was");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.press(cx, "ctrl-1");
    win.close(cx);

    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, true, w, cx));
    win.press(cx, "ctrl-1");
    assert_eq!(win.continuous(cx, 0), [f.b.clone()]);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    assert_eq!(win.continuous(cx, 0), [f.a.clone()], "remembered with the project");
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, true, w, cx));
    assert!(win.continuous(cx, 0).is_empty(), "B has no children");
    win.close(cx);
}

/// SH-8: the synopsis shows what is on disk, and what is typed in it is saved.
#[gpui::test]
fn the_synopsis_is_saved_as_it_is_typed(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    {
        let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        p.save_plain(&f.a, TextKind::Synopsis, "雨");
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    let synopsis = inspector.read_with(cx, |i, _| i.synopsis_input().clone());
    assert_eq!(synopsis.read_with(cx, |s, _| s.value().to_string()), "雨");

    win.with(cx, |w, cx| {
        synopsis.update(cx, |s, cx| s.focus(w, cx));
        frame(w, cx);
    });
    win.type_text(cx, "駅");
    cx.run_until_parked();
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let saved = p.plain_file(&f.a, TextKind::Synopsis).read().unwrap();
    assert!(saved.contains('雨') && saved.contains('駅'), "{saved:?}");
}

/// SN-1: in the tree, Take snapshot applies to every selected document.
#[gpui::test]
fn snapshots_of_the_selected_documents(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    // Rows: Manuscript, A, B, Research, Trash.
    win.focus_tree(cx);
    win.press(cx, "down down shift-down ctrl-shift-s");
    cx.run_until_parked();
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(p.snapshots(&f.a).list().len(), 1);
    assert_eq!(p.snapshots(&f.b).list().len(), 1);
}

/// TR-10: emptying the trash asks first, then deletes for good.
#[gpui::test]
fn emptying_the_trash_asks_first(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    let b = f.b.clone();
    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&b), cx));
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let in_trash = |cx: &mut TestAppContext| {
        project.read_with(cx, |p, _| p.project().children(&p.project().manifest().trash).len())
    };
    assert_eq!(in_trash(cx), 1);
    tree.update(cx, |_, cx| cx.emit(ruqoku_ui::tree::TreeEvent::Run(ruqoku_ui::tree::TreeCommand::EmptyTrash, Vec::new())));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    let (empty, cancel) = cx.update(|cx| (cx.t("tree.empty_trash"), cx.t("common.cancel")));
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert_eq!(in_trash(cx), 1, "Cancel keeps it");

    tree.update(cx, |_, cx| cx.emit(ruqoku_ui::tree::TreeEvent::Run(ruqoku_ui::tree::TreeCommand::EmptyTrash, Vec::new())));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&empty);
    cx.run_until_parked();
    assert_eq!(in_trash(cx), 0);
    assert!(project.read_with(cx, |p, _| p.project().item(&f.b).is_none()));
    win.close(cx);
}

/// CV-10, ED-43: splitting in the Continuous view adds a boundary in place,
/// and the caret goes to the start of the new document.
#[gpui::test]
fn splitting_in_the_continuous_view_keeps_it(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    win.focus_pane(cx, 0);
    win.press(cx, "right ctrl-k");
    let children = project.read_with(cx, |p, _| p.project().children(&ms).to_vec());
    assert_eq!(children.len(), 3);
    let new = children[1].clone();
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the view stays");
    assert_eq!(win.sources(cx, 0), 3);
    assert_eq!(win.items(cx), [Some(new)]);
    win.close(cx);
}

/// ED-44, CV-5: a selection that crosses documents is no title; nothing is split.
#[gpui::test]
fn a_title_cannot_cross_documents(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    win.focus_pane(cx, 0);
    let pane = win.pane(cx, 0);
    let editor = pane.read_with(cx, |p, _| p.editor().expect("a view").clone());
    let across = ViewSelection::new(DocPos::new(0, Pos::new(0, 0)), DocPos::new(1, Pos::new(0, 3)));
    editor.update(cx, |e, cx| e.set_selection(across, cx));
    win.press(cx, "ctrl-shift-k");
    assert_eq!(project.read_with(cx, |p, _| manuscript_titles(p.project())), ["A", "B"]);
    win.close(cx);
}

// ------------------------------------------------------------ find and replace (§5.12, §8.2)

/// Gives documents A and B of the fixture these texts.
fn set_texts(f: &Fixture, a: &str, b: &str) {
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_text(&f.a, notation::read_document(a), Vec::new());
    p.save_text(&f.b, notation::read_document(b), Vec::new());
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

/// A pane's selection as ((para, off), (para, off)).
fn selected(cx: &mut TestAppContext, pane: &Entity<Pane>) -> ((usize, usize), (usize, usize)) {
    pane.read_with(cx, |p, cx| {
        let s = p.selection(cx).expect("a document");
        let (a, b) = (s.start().pos, s.end().pos);
        ((a.para, a.off), (b.para, b.off))
    })
}

fn find_count(cx: &mut TestAppContext, pane: &Entity<Pane>) -> Option<(Option<usize>, usize)> {
    pane.update(cx, |p, cx| p.find_count(cx))
}

/// ED-32: Mod+F opens the find bar; matches are found as the query is
/// typed, Enter and F3 go through them round past the end, and Esc closes
/// the bar with the current match selected.
#[gpui::test]
fn the_find_bar_goes_through_matches(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬と猫\n猫", "犬");
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-f");
    assert!(pane.read_with(cx, |p, _| p.find_open()));
    win.type_text(cx, "猫");
    cx.run_until_parked();
    assert_eq!(find_count(cx, &pane), Some((Some(0), 3)), "the first match is selected as it is typed");
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)));

    win.press(cx, "enter");
    assert_eq!(selected(cx, &pane), ((0, 12), (0, 15)));
    win.press(cx, "f3");
    assert_eq!(find_count(cx, &pane), Some((Some(2), 3)));
    assert_eq!(selected(cx, &pane), ((1, 0), (1, 3)));
    win.press(cx, "f3");
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)), "round past the end");
    win.press(cx, "shift-f3");
    assert_eq!(selected(cx, &pane), ((1, 0), (1, 3)));

    win.press(cx, "escape");
    assert!(!pane.read_with(cx, |p, _| p.find_open()));
    assert!(win.editor_focused(cx, 0));
    assert_eq!(selected(cx, &pane), ((1, 0), (1, 3)), "the caret stays at the match");

    // Esc in the text closes the bar too.
    win.press(cx, "ctrl-f");
    win.focus_pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.find_open()) && win.editor_focused(cx, 0));
    win.press(cx, "escape");
    assert!(!pane.read_with(cx, |p, _| p.find_open()));

    // Enter right after Mod+F, the query selected, keeps it.
    win.press(cx, "ctrl-f");
    win.press(cx, "enter");
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("猫".to_string()));
    assert_eq!(find_count(cx, &pane), Some((Some(0), 3)));
    win.close(cx);
}

/// ED-33, SN-3: Replace all is one undo step, after an automatic snapshot.
#[gpui::test]
fn replace_all_is_one_undo_step(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と猫\n猫", "犬");
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-h");
    win.type_text(cx, "猫");
    let with = pane.read_with(cx, |p, _| p.replace_input().expect("the replace field").clone());
    win.with(cx, |w, cx| with.update(cx, |s, cx| s.set_value("狐", w, cx)));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.replace_all(w, cx)));
    cx.run_until_parked();
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "狐と狐\n狐");

    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-z");
    assert_eq!(text(cx, &doc), "猫と猫\n猫", "one step undoes every replacement");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let snaps = p.snapshots(&f.a).list();
    assert_eq!(snaps.len(), 1);
    assert_eq!((snaps[0].kind, snaps[0].reason), (SnapshotKind::Auto, Some(Reason::Replace)));
    assert_eq!(snaps[0].title, "A");
}

/// The automatic snapshots of a document, newest first, with their texts,
/// once the writes queued so far are done.
fn auto_snapshots(cx: &mut TestAppContext, win: &Win, id: &ItemId) -> Vec<(Option<Reason>, String)> {
    win.ws.read_with(cx, |ws, cx| {
        let p = ws.project().read(cx).project();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        let s = p.snapshots(id);
        s.list()
            .into_iter()
            .filter(|i| i.kind == SnapshotKind::Auto)
            .map(|i| (i.reason, s.read(&i.id).unwrap().plain_text()))
            .collect()
    })
}

/// SN-3: Format paragraph indentation over a whole document keeps the text
/// before as an automatic snapshot; over some of its paragraphs it does not.
#[gpui::test]
fn formatting_a_whole_document_snapshots_it(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "一\n二", "犬");
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let doc = win.doc(cx, 0);
    win.focus_pane(cx, 0);
    let format = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::FormatIndentation), cx));
        cx.run_until_parked();
    };
    win.press(cx, "ctrl-home shift-right");
    format(cx);
    assert_eq!(text(cx, &doc), "　一\n二");
    assert!(auto_snapshots(cx, &win, &f.a).is_empty(), "one paragraph of two is not the whole document");
    win.press(cx, "ctrl-home");
    format(cx);
    assert_eq!(text(cx, &doc), "　一\n　二");
    assert_eq!(auto_snapshots(cx, &win, &f.a), [(Some(Reason::Format), "　一\n二".to_string())]);
    // Nothing left to change: no snapshot.
    format(cx);
    assert_eq!(auto_snapshots(cx, &win, &f.a).len(), 1);
    win.close(cx);
}

/// SN-3: with the setting on, the first edit of the day keeps the text
/// before it, once, even across a restart. Off, it keeps nothing.
#[gpui::test]
fn first_edit_of_the_day_snapshots_once(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-end");
    win.type_text(cx, "あ");
    cx.run_until_parked();
    assert!(auto_snapshots(cx, &win, &f.a).is_empty(), "off by default");

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.snapshot_daily = true));
    cx.run_until_parked();
    win.focus_pane(cx, 0);
    win.type_text(cx, "い");
    cx.run_until_parked();
    win.type_text(cx, "う");
    cx.run_until_parked();
    assert_eq!(auto_snapshots(cx, &win, &f.a), [(Some(Reason::Daily), "一二三あ".to_string())]);
    win.close(cx);

    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-end");
    win.type_text(cx, "え");
    cx.run_until_parked();
    assert_eq!(auto_snapshots(cx, &win, &f.a).len(), 1, "today's is on disk already");
    // Another document has its own first edit.
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, true, w, cx));
    win.focus_pane(cx, 0);
    win.type_text(cx, "お");
    cx.run_until_parked();
    assert_eq!(auto_snapshots(cx, &win, &f.b), [(Some(Reason::Daily), "四五".to_string())]);
    win.close(cx);
}

/// SN-4: the setting for how many automatic snapshots a document keeps
/// reaches the open project.
#[gpui::test]
fn snapshot_limit_setting_applies(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.snapshot_limit = 2));
    cx.run_until_parked();
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    for t in ["1", "2", "3"] {
        project.update(cx, |p, cx| p.auto_snapshot(&f.a, &notation::read_document(t), Reason::Replace, cx));
    }
    let kept: Vec<String> = auto_snapshots(cx, &win, &f.a).into_iter().map(|(_, t)| t).collect();
    assert_eq!(kept, ["3", "2"]);
    win.close(cx);
}

/// SN-1: Take snapshot with title asks for the title, then takes it;
/// Esc leaves without one.
#[gpui::test]
fn snapshot_with_title(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.focus_pane(cx, 0);
    let ask = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::TakeSnapshotTitled), cx));
        cx.run_until_parked();
        win.with(cx, frame);
        assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_some()), "the title is asked for");
    };
    ask(cx);
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_none()));
    ask(cx);
    // A click in the field is not one outside the panel.
    win.with(cx, |w, cx| {
        let (position, modifiers, button) = (point(px(640.0), px(116.0)), Modifiers::default(), MouseButton::Left);
        let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
        frame(w, cx);
    });
    cx.run_until_parked();
    assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_some()), "a click in the panel keeps it");
    win.type_text(cx, "初稿");
    win.press(cx, "enter");
    cx.run_until_parked();
    assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_none()));
    assert!(win.editor_focused(cx, 0), "back to the text");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "一二三", "Enter typed nothing into the text");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let snaps = p.snapshots(&f.a).list();
    assert_eq!(snaps.len(), 1);
    assert_eq!((snaps[0].kind, snaps[0].title.as_str()), (SnapshotKind::Manual, "初稿"));
}

/// SN-1: run from the palette while the tree has focus, Take snapshot with
/// title applies to the documents selected in the tree; an editor command
/// still applies to the pane's text.
#[gpui::test]
fn snapshot_with_title_from_the_palette(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    // Rows: Manuscript, A, B, Research, Trash; the tree is at A, which the pane shows.
    win.focus_tree(cx);
    win.press(cx, "up up up down shift-down ctrl-shift-p");
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().expect("the palette").clone());
    win.with(cx, |w, cx| finder.update(cx, |f, cx| f.set_query("Take snapshot with title", w, cx)));
    win.press(cx, "enter");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()), "the palette ran the command");
    assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_some()), "the title is asked for");
    win.type_text(cx, "章");
    win.press(cx, "enter");
    cx.run_until_parked();
    // An editor command run from there still goes to the pane's text.
    win.focus_tree(cx);
    win.press(cx, "ctrl-shift-p");
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().expect("the palette").clone());
    win.with(cx, |w, cx| finder.update(cx, |f, cx| f.set_query("Format paragraph indentation", w, cx)));
    win.press(cx, "enter");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "　一二三");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    for id in [&f.a, &f.b] {
        let list = p.snapshots(id).list().into_iter();
        let titles: Vec<String> = list.filter(|s| s.kind == SnapshotKind::Manual).map(|s| s.title).collect();
        assert_eq!(titles, ["章"]);
    }
}

/// ED-34: "Within selection" keeps the matches, and Replace all, to the
/// selection the bar was opened with.
#[gpui::test]
fn replace_all_within_the_selection(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と猫\n猫と猫", "犬");
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let pane = win.pane(cx, 0);
    // Across paragraphs, so the selection is not taken as the query.
    pane.update(cx, |p, cx| assert!(p.select_in(&f.a, Pos::new(0, 3)..Pos::new(1, 9), cx)));
    win.press(cx, "ctrl-h");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    assert_eq!(find_count(cx, &pane).map(|c| c.1), Some(4));
    pane.update(cx, |p, cx| p.toggle_within(cx));
    assert_eq!(find_count(cx, &pane).map(|c| c.1), Some(3), "those in the selection only");
    let with = pane.read_with(cx, |p, _| p.replace_input().expect("the replace field").clone());
    win.with(cx, |w, cx| with.update(cx, |s, cx| s.set_value("狐", w, cx)));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.replace_all(w, cx)));
    cx.run_until_parked();
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "猫と狐\n狐と狐");
    win.close(cx);
}

/// ED-37, ED-53: in the Continuous view the find bar covers every document,
/// and Replace all across them is undone at once.
#[gpui::test]
fn replace_all_across_the_continuous_view(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫一", "猫二");
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-f");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    assert_eq!(find_count(cx, &pane), Some((Some(0), 2)));
    win.press(cx, "enter");
    assert_eq!(win.items(cx), [Some(f.b.clone())], "the second match is in B");

    win.press(cx, "ctrl-h");
    let with = pane.read_with(cx, |p, _| p.replace_input().expect("the replace field").clone());
    win.with(cx, |w, cx| with.update(cx, |s, cx| s.set_value("狐", w, cx)));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.replace_all(w, cx)));
    cx.run_until_parked();
    let (a, b) = project.read_with(cx, |p, _| (p.open_doc(&f.a).unwrap().clone(), p.open_doc(&f.b).unwrap().clone()));
    assert_eq!((text(cx, &a), text(cx, &b)), ("狐一".to_string(), "狐二".to_string()));

    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("猫一".to_string(), "猫二".to_string()));
    win.close(cx);
}

/// ED-35: with "Include ruby text", a reading matches and is highlighted,
/// but Replace leaves it alone.
#[gpui::test]
fn readings_are_found_but_not_replaced(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "｜猫《ねこ》とねこ", "犬");
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().unwrap().clone());
    let query = Query { include_ruby: true, ..Query::new("ねこ") };
    let found = editor.update(cx, |e, cx| {
        e.set_find(Some(FindQuery { matcher: Matcher::new(&query).unwrap(), within: None }), cx);
        e.matches(cx).iter().map(|m| (m.start.pos.off, m.end.pos.off, m.ruby)).collect::<Vec<_>>()
    });
    assert_eq!(found, [(0, 3, Some(0)), (6, 12, None)]);
    let replaced = editor.update(cx, |e, cx| (e.replace_match(0, "狐", cx), e.replace_all("狐", cx)));
    assert_eq!(replaced, (false, 1));
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "猫と狐");
    assert!(doc.read_with(cx, |m, _| m.doc().para(0).spans.len() == 1), "the ruby stays");
    win.close(cx);
}

/// SR-1, SR-4: Mod+Shift+F searches the project as the query is typed;
/// Enter opens each match, and F3 goes on from the last match of one item
/// into the next.
#[gpui::test]
fn project_search_opens_matches(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬と猫と猫");
    let win = open(cx, &f.root);
    win.press(cx, "ctrl-shift-f");
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Search);
    win.type_text(cx, "猫");
    cx.run_until_parked();
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let found: Vec<(ItemId, usize)> =
        search.read_with(cx, |s, _| s.results().iter().map(|r| (r.id.clone(), r.hits.len())).collect());
    assert_eq!(found, [(f.a.clone(), 1), (f.b.clone(), 2)]);

    let pane = win.pane(cx, 0);
    win.press(cx, "enter");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)));
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("猫".to_string()), "the matches are highlighted");
    win.press(cx, "enter");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 9)));

    win.press(cx, "f3");
    assert_eq!(selected(cx, &pane), ((0, 12), (0, 15)));
    win.press(cx, "f3");
    assert_eq!(win.items(cx), [Some(f.a.clone())], "past the last match, the next item");
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)));
    win.press(cx, "shift-f3");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(selected(cx, &pane), ((0, 12), (0, 15)), "going back, the last match of the item before");

    // A query of the writer's own goes round in the item.
    let input = pane.read_with(cx, |p, _| p.find_input().expect("the find bar").clone());
    win.with(cx, |w, cx| {
        input.update(cx, |s, cx| s.focus(w, cx));
        frame(w, cx);
    });
    win.type_text(cx, "と");
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("猫と".to_string()));
    win.press(cx, "f3");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 12)));
    win.close(cx);
}

/// SR-1: the results follow the project. An item whose text is edited is
/// searched again on its own; one moved to the trash leaves the results.
#[gpui::test]
fn project_search_results_follow_edits(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬と猫");
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let found = |cx: &mut TestAppContext| {
        search.read_with(cx, |s, _| {
            s.results().iter().map(|r| (r.id.clone(), r.hits.iter().map(|h| h.range.clone()).collect::<Vec<_>>())).collect::<Vec<_>>()
        })
    };
    assert_eq!(found(cx), [(f.a.clone(), vec![0..3]), (f.b.clone(), vec![6..9])]);

    // Typed in front of A's match.
    win.focus_pane(cx, 0);
    win.type_text(cx, "白い");
    cx.run_until_parked();
    assert_eq!(found(cx), [(f.a.clone(), vec![6..9]), (f.b.clone(), vec![6..9])], "A's match moved");
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-shift-f");
    win.press(cx, "enter");
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 9)), "opened where the match is now");

    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    project.update(cx, |p, cx| p.command(cx, |s| s.move_to_trash(&[f.b.clone()])).unwrap());
    cx.run_until_parked();
    assert_eq!(found(cx), [(f.a.clone(), vec![6..9])], "B in the trash is not searched");
    win.close(cx);
}

/// SH-5: the title bar's field searches the project as it is typed and
/// opens the results with Enter; a leading > opens the command palette.
#[gpui::test]
fn the_title_bar_field_searches_or_runs_commands(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬");
    let win = open(cx, &f.root);
    let field = win.ws.read_with(cx, |ws, _| ws.title_search().clone());
    win.with(cx, |w, cx| {
        field.update(cx, |s, cx| s.focus(w, cx));
        frame(w, cx);
    });
    win.type_text(cx, "猫");
    cx.run_until_parked();
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Search);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let found: Vec<ItemId> = search.read_with(cx, |s, _| s.results().iter().map(|r| r.id.clone()).collect());
    assert_eq!(found, [f.a.clone()]);
    assert!(win.with(cx, |w, cx| field.read(cx).focus_handle(cx).is_focused(w)), "the focus stays in the field");
    win.press(cx, "enter");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    let pane = win.pane(cx, 0);
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)));
    // A query searched in the sidebar shows in the field too.
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.open(Some("犬".to_string()), false, w, cx)));
    cx.run_until_parked();
    assert_eq!(field.read_with(cx, |s, _| s.value().to_string()), "犬");

    win.with(cx, |w, cx| {
        field.update(cx, |s, cx| {
            s.set_value("", w, cx);
            s.focus(w, cx);
        });
        frame(w, cx);
    });
    win.type_text(cx, ">split");
    cx.run_until_parked();
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().cloned()).expect("the command palette");
    assert_eq!(finder.read_with(cx, |f, cx| (f.kind(), f.query(cx))), (FinderKind::Commands, "split".to_string()));
    assert_eq!(field.read_with(cx, |s, _| s.value().to_string()), "");
    win.close(cx);
}

/// SR-3: a match in a synopsis opens its item and is selected in the
/// inspector, once the synopsis is read, while the focus stays in the
/// search field. A folder's match is the folder's, not its child's.
#[gpui::test]
fn a_synopsis_match_is_selected_in_the_inspector(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "犬", "犬");
    let folder = {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let folder = p.create_item(ItemKind::Folder, "F", Place::LastIn(ms)).unwrap();
        p.create_item(ItemKind::Text, "C", Place::LastIn(folder.clone())).unwrap();
        p.save_plain(&f.b, TextKind::Synopsis, "犬\nと猫");
        p.save_plain(&folder, TextKind::Synopsis, &format!("{}猫", "犬\n".repeat(60)));
        p.queue().flush(Duration::from_secs(5)).unwrap();
        folder
    };
    let win = open(cx, &f.root);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    let synopsis = inspector.read_with(cx, |i, _| i.synopsis_input().clone());
    let shown = |cx: &mut TestAppContext| win.with(cx, |w, cx| synopsis.read(cx).has_selection_focus(w, cx));

    win.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(synopsis.read_with(cx, |s, _| s.selected_range()), 7..10, "the second line's 猫");
    assert!(shown(cx), "the selection shows without the synopsis's focus");

    win.press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(win.inspected(cx), [folder]);
    assert_eq!(synopsis.read_with(cx, |s, _| s.selected_range()), 240..243, "the 61st line's 猫");
    assert!(shown(cx));
    // Read just now, the long synopsis is laid out in the next frame, and
    // the match scrolled into view the frame after (test windows do not run
    // next-frame callbacks, so the second step is called here).
    win.with(cx, frame);
    inspector.update(cx, |i, cx| i.settle_reveal(cx));
    win.with(cx, frame);
    assert!(synopsis.read_with(cx, |s, _| s.scroll_offset().y) < px(0.0), "scrolled down to the match");
    win.close(cx);
}

/// SR-5: Replace in project shows every change first; the items left
/// checked change, after an automatic snapshot, as one step the tree undoes.
#[gpui::test]
fn replace_in_project_after_a_preview(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬と猫と猫");
    {
        let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        p.save_plain(&f.b, TextKind::Synopsis, "猫の話");
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, false, w, cx));
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.open(None, true, w, cx)));
    cx.run_until_parked();
    let with = search.read_with(cx, |s, _| s.replace_input().clone());
    win.with(cx, |w, cx| {
        with.update(cx, |s, cx| {
            s.set_value("狐", w, cx);
            s.focus(w, cx);
        });
        frame(w, cx);
    });
    win.press(cx, "enter");
    let preview = win.ws.read_with(cx, |ws, _| ws.replace_preview().cloned()).expect("a preview");
    let lines: Vec<(ItemId, usize)> =
        preview.read_with(cx, |p, _| p.items().iter().map(|it| (it.id.clone(), it.plan.lines.len())).collect());
    assert_eq!(lines, [(f.a.clone(), 1), (f.b.clone(), 3)], "B's synopsis too");

    preview.update(cx, |p, cx| p.set_checked(0, false, cx));
    win.press(cx, "enter");
    assert!(win.ws.read_with(cx, |ws, _| ws.replace_preview().is_none()));
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let body = |cx: &mut TestAppContext, id: &ItemId| {
        project.read_with(cx, |m, cx| m.current_body(id, cx).unwrap().plain_text())
    };
    assert_eq!(body(cx, &f.a), "猫と犬", "A was left unchecked");
    assert_eq!(body(cx, &f.b), "犬と狐と狐");
    let synopsis = project.read_with(cx, |m, _| m.project().plain_file(&f.b, TextKind::Synopsis).read().unwrap());
    assert_eq!(synopsis, "狐の話");

    // Back to the Tree tab, where Mod+Z undoes the tree's last command.
    search.update(cx, |_, cx| cx.emit(SearchEvent::ShowTree));
    cx.run_until_parked();
    win.with(cx, frame);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);
    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(body(cx, &f.b), "犬と猫と猫", "the tree undoes the replace");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(p.plain_file(&f.b, TextKind::Synopsis).read().unwrap(), "猫の話");
    assert!(p.snapshots(&f.a).list().is_empty());
    let replaced = p.snapshots(&f.b).list().into_iter().filter(|s| s.reason == Some(Reason::Replace)).count();
    assert_eq!(replaced, 1, "B was snapshotted before the replace");
}

fn tree_titles(cx: &mut TestAppContext, win: &Win) -> Vec<String> {
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    project.read_with(cx, |p, _| manuscript_titles(p.project()))
}

fn emit(cx: &mut TestAppContext, win: &Win, ev: TreeEvent) {
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    tree.update(cx, |_, cx| cx.emit(ev));
    cx.run_until_parked();
    win.with(cx, frame);
}

/// §4.3 Duplicate copies an item as it is now, open text included, right
/// after it, and selects the copy; Delete permanently asks first, then
/// deletes only what was chosen from the trash.
#[gpui::test]
fn duplicate_and_delete_permanently(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.type_text(cx, "甲");
    emit(cx, &win, TreeEvent::Run(TreeCommand::Duplicate, vec![f.a.clone()]));
    let copy_title = cx.update(|cx| cx.t_args("tree.copy_title", &[("title", "A")]));
    assert_eq!(tree_titles(cx, &win), ["A", copy_title.as_str(), "B"]);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let copy = project.read_with(cx, |p, _| p.project().children(&ms)[1].clone());
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [copy.clone()], "the copy is selected");
    let body = project.read_with(cx, |p, cx| p.current_body(&copy, cx).unwrap().plain_text());
    assert_eq!(body, "甲一二三", "the open document's text as it is now");

    // Not in the trash: refused, with nothing asked.
    emit(cx, &win, TreeEvent::Run(TreeCommand::DeletePermanently, vec![copy.clone()]));
    assert!(!cx.has_pending_prompt());
    tree.update(cx, |t, cx| t.trash(&[copy.clone(), f.b.clone()], cx));
    emit(cx, &win, TreeEvent::Run(TreeCommand::DeletePermanently, vec![copy.clone()]));
    assert!(cx.has_pending_prompt());
    let delete = cx.update(|cx| cx.t("tree.delete_permanently"));
    cx.simulate_prompt_answer(&delete);
    cx.run_until_parked();
    project.read_with(cx, |p, _| {
        let p = p.project();
        assert!(p.item(&copy).is_none());
        assert!(p.in_trash(&f.b), "the rest of the trash stays");
    });
    win.close(cx);
}

/// §4.3 "Open in ▸": a chosen pane, or a new one; several items open in
/// the Continuous view there. Each pane is offered by what it shows.
#[gpui::test]
fn open_in_a_chosen_pane(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    emit(cx, &win, TreeEvent::OpenIn { items: vec![f.b.clone()], pane: None });
    assert_eq!(win.items(cx), [None, Some(f.b.clone())]);
    assert_eq!(win.active(cx), 1);
    emit(cx, &win, TreeEvent::OpenIn { items: vec![f.a.clone()], pane: Some(0) });
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())]);
    assert_eq!(win.active(cx), 0);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.pane_titles(cx)), ["A", "B"]);

    let both = vec![f.a.clone(), f.b.clone()];
    emit(cx, &win, TreeEvent::OpenIn { items: both.clone(), pane: Some(1) });
    assert_eq!(win.continuous(cx, 1), both);
    let two = cx.update(|cx| cx.t_args("pane.n_items", &[("n", "2")]));
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.pane_titles(cx)), ["A".to_string(), two]);
    win.close(cx);
}

/// TR-9: the filter keeps matching titles and their ancestors, however the
/// tree is expanded; Down goes on to the first match and Escape empties it.
/// The rows draw with the label tint and character counts (§15).
#[gpui::test]
fn the_filter_narrows_the_tree(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let (folder, rain) = project.update(cx, |p, cx| {
        p.command(cx, |s| {
            let folder = s.create_item(ItemKind::Folder, "章", Place::LastIn(ms.clone())).unwrap();
            let rain = s.create_item(ItemKind::Text, "雨の駅", Place::LastIn(folder.clone())).unwrap();
            (folder, rain)
        })
    });
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    let rows = |cx: &mut TestAppContext| -> Vec<ItemId> {
        tree.update(cx, |t, cx| t.visible_rows(cx)).into_iter().map(|(id, _)| id).collect()
    };
    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("駅", w, cx)));
    assert_eq!(rows(cx), [ms.clone(), folder, rain]);

    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("", w, cx)));
    let input = tree.read_with(cx, |t, _| t.filter_input().clone());
    win.with(cx, |w, cx| {
        input.update(cx, |s, cx| s.focus(w, cx));
        frame(w, cx);
    });
    win.type_text(cx, "B");
    assert_eq!(rows(cx), [ms.clone(), f.b.clone()]);
    // The manuscript's first child, A, is filtered out: Right goes to B.
    win.press(cx, "down left right enter");
    assert_eq!(win.items(cx), [Some(f.b.clone())], "Down went to the match, Right came back to it, Enter opened it");

    win.with(cx, |w, cx| {
        input.update(cx, |s, cx| s.focus(w, cx));
        frame(w, cx);
    });
    win.press(cx, "escape");
    assert!(!tree.read_with(cx, |t, _| t.filtering()));
    assert!(rows(cx).len() > 3);

    // With nothing matching, Enter leaves the keys in the filter.
    win.type_text(cx, "zzz");
    win.press(cx, "enter");
    win.type_text(cx, "z");
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "zzzz");
    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("", w, cx)));

    cx.update(|cx| {
        cx.global_mut::<EditorConfig>().update_settings(|s| {
            s.tree_badge = TreeBadge::Chars;
            s.tree_label = TreeLabel::Tint;
        })
    });
    cx.run_until_parked();
    win.with(cx, frame);
    win.close(cx);
}

/// TR-8: text files dropped on the tree become documents where they land,
/// in one undo step; other files are left out.
#[gpui::test]
fn text_files_dropped_on_the_tree_become_documents(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let dir = tempfile::TempDir::new().unwrap();
    let txt = dir.path().join("第三話.TXT");
    fs::write(&txt, "雨が降る。\n｜駅《えき》\n").unwrap();
    let png = dir.path().join("map.png");
    fs::write(&png, b"not really").unwrap();
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    tree.update(cx, |t, cx| t.import_files(&f.a, DropAt::After, vec![png.clone(), txt], cx));
    cx.run_until_parked();
    win.with(cx, frame);
    assert_eq!(tree_titles(cx, &win), ["A", "第三話", "B"]);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let new = tree.read_with(cx, |t, cx| t.selection(cx));
    assert_eq!(new.len(), 1, "the new document is selected");
    let body = project.read_with(cx, |p, cx| p.current_body(&new[0], cx).unwrap());
    assert_eq!(notation::write_document(&body), "雨が降る。\n｜駅《えき》\n");

    tree.update(cx, |t, cx| t.import_files(&f.a, DropAt::After, vec![png], cx));
    cx.run_until_parked();
    assert_eq!(tree_titles(cx, &win).len(), 3, "a picture is not imported");

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);
    win.close(cx);
}

/// EX-10 to EX-12, EX-14: "Import text files…" lists the documents the
/// files become as the choices change, makes them after the selected item
/// in one undo step, and keeps the choice for the next import.
#[gpui::test]
fn text_files_are_imported_as_chosen(cx: &mut TestAppContext) {
    use ruqoku_core::import::{Choice, Source, Split};
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let dir = tempfile::TempDir::new().unwrap();
    let novel = dir.path().join("連載.txt");
    let text = "前書き\r\n第一話　出会い\r\n\r\n今日（きょう）は晴れ。\r\n\r\n第二話\r\n｜大《・》｜事《・》な話。\r\n";
    // UTF-16 with a byte order mark (EX-10).
    let bytes: Vec<u8> = "\u{FEFF}".chars().chain(text.chars()).collect::<String>().encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&novel, bytes).unwrap();
    let png = dir.path().join("map.png");
    fs::write(&png, b"not really").unwrap();
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    win.focus_tree(cx);
    tree.update(cx, |t, cx| t.select_items(std::slice::from_ref(&f.a), cx));
    // From the Search tab, the tree comes back to show what was imported.
    win.press(cx, "ctrl-shift-f");
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Search);

    let open_dialog = |cx: &mut TestAppContext| {
        let (novel, png) = (novel.clone(), png.clone());
        win.ws(cx, move |ws, w, cx| ws.open_import(vec![novel, png], None, w, cx));
        win.ws.read_with(cx, |ws, _| ws.import_dialog().cloned()).expect("the dialog is open")
    };
    let titles = |cx: &mut TestAppContext, d: &Entity<ruqoku_ui::import_dialog::ImportDialog>| {
        cx.run_until_parked();
        d.read_with(cx, |d, _| d.titles()).expect("the preview is read")
    };
    let dialog = open_dialog(cx);
    assert_eq!(titles(cx, &dialog), ["連載"], "one document per file by default; the picture is left out");
    dialog.update(cx, |d, cx| d.set_source(Source::Narou, cx));
    win.with(cx, |w, cx| dialog.update(cx, |d, cx| d.set_split(Split::Episodes, w, cx)));
    assert_eq!(titles(cx, &dialog), ["連載", "第一話　出会い", "第二話"]);
    // A pattern that is not one imports nothing, from the field or the dialog.
    win.with(cx, |w, cx| dialog.update(cx, |d, cx| d.set_split(Split::Pattern, w, cx)));
    win.type_text(cx, "第(");
    cx.run_until_parked();
    win.press(cx, "enter");
    assert_eq!(dialog.read_with(cx, |d, _| d.choice().pattern.clone()), "第(");
    assert!(dialog.read_with(cx, |d, _| d.titles()).is_none(), "nothing is read with it");
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);
    win.with(cx, |w, cx| dialog.update(cx, |d, cx| d.set_split(Split::Episodes, w, cx)));
    cx.run_until_parked();
    win.with(cx, |w, cx| dialog.read(cx).focus_handle(cx).focus(w, cx));
    win.press(cx, "enter");

    assert!(win.ws.read_with(cx, |ws, _| ws.import_dialog().is_none()), "the dialog closes");
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);
    assert_eq!(tree_titles(cx, &win), ["A", "連載", "第一話　出会い", "第二話", "B"]);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let new = tree.read_with(cx, |t, cx| t.selection(cx));
    assert_eq!(new.len(), 3, "the new documents are selected");
    let bodies: Vec<String> = new
        .iter()
        .map(|id| notation::write_document(&project.read_with(cx, |p, cx| p.current_body(id, cx).unwrap())))
        .collect();
    assert_eq!(bodies, ["前書き\n", "｜今日《きょう》は晴れ。\n", "《《大事》》な話。\n"]);
    let kept = Choice { source: Source::Narou, split: Split::Episodes, pattern: "第(".into(), ..Choice::default() };
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.last_import().cloned()), Some(kept.clone()));
    assert!(win.with(cx, |w, cx| tree.read(cx).focus_handle(cx).contains_focused(w, cx)));
    win.press(cx, "ctrl-z");
    assert_eq!(tree_titles(cx, &win), ["A", "B"], "one undo takes the import back");

    // The next import starts as this one was left; Esc leaves without one.
    let dialog = open_dialog(cx);
    assert_eq!(dialog.read_with(cx, |d, _| d.choice().clone()), kept);
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.import_dialog().is_none()));
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);

    // With no text file among them, nothing opens.
    let png = png.clone();
    win.ws(cx, move |ws, w, cx| ws.open_import(vec![png], None, w, cx));
    assert!(win.ws.read_with(cx, |ws, _| ws.import_dialog().is_none()));
    win.close(cx);
}

/// EX-5 to EX-7, EX-9: "Export…" lists the files its choice writes and
/// writes them where asked, open text as it is in memory. Research and
/// items left out of export are not written (EX-6), and nothing is written
/// into the project's folder. A file already there is replaced only when the
/// writer says so, and the notice offers the folder.
#[gpui::test]
fn the_manuscript_is_exported_to_files(cx: &mut TestAppContext) {
    use ruqoku_core::export::{Scope, Split, Titles};
    setup(cx);
    let f = fixture();
    {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
        let n = p.create_item(ItemKind::Text, "N", Place::LastIn(research)).unwrap();
        let c = p.create_item(ItemKind::Text, "C", Place::LastIn(ms)).unwrap();
        p.save_text(&n, notation::read_document("資料"), Vec::new());
        p.save_text(&c, notation::read_document("六"), Vec::new());
        p.set_meta(&[c], MetaChange::IncludeInExport(false)).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "end");
    win.type_text(cx, "四");
    win.press(cx, "ctrl-shift-e");
    let dialog = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.export_dialog().cloned());
    let names = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        dialog(cx).expect("the dialog is open").read_with(cx, |d, _| d.names()).expect("the files are made")
    };
    assert_eq!(names(cx), ["01_A.txt", "02_B.txt"], "the whole manuscript, a file per top-level item");
    dialog(cx).unwrap().update(cx, |d, cx| {
        d.choose(cx, |c| c.files.split = Split::One);
        d.choose(cx, |c| c.files.titles = Titles::Every);
        d.choose(cx, |c| c.opts.crlf = false);
    });
    assert_eq!(names(cx), ["01_t.txt"], "named after the project");
    let out = tempfile::TempDir::new().unwrap();
    let dir = out.path().to_path_buf();
    // Enter in the dialog asks for a folder.
    let export_to = |cx: &mut TestAppContext, to: &Path| {
        win.press(cx, "enter");
        let to = to.to_path_buf();
        cx.simulate_path_prompt_response(move |_| Some(vec![to]));
        cx.run_until_parked();
    };
    export_to(cx, &dir);
    assert!(dialog(cx).is_none(), "the dialog closes");
    assert_eq!(fs::read_to_string(dir.join("01_t.txt")).unwrap(), "A\n\n一二三四\n\nB\n\n四五");
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let action = notices.read_with(cx, |n, _| n.list().iter().find_map(|n| n.action.clone()));
    assert_eq!(action, Some(NoticeAction::OpenFolder(dir.clone())));

    // From the tree's menu, the items it was opened on.
    fs::write(dir.join("01_B.txt"), "old").unwrap();
    emit(cx, &win, TreeEvent::Run(TreeCommand::Export, vec![f.b.clone()]));
    assert_eq!(dialog(cx).unwrap().read_with(cx, |d, _| d.choice().scope), Scope::Selection);
    assert_eq!(names(cx), ["01_B.txt"]);
    // Not into the project's own folder (EX-9).
    export_to(cx, &f.root.join("items"));
    assert!(!f.root.join("items").join("01_B.txt").exists());
    let refused = cx.update(|cx| cx.t("export.inside_project"));
    assert!(notices.read_with(cx, |n, _| n.list().iter().any(|n| n.text == refused)));
    assert!(dialog(cx).is_some());
    let (replace, cancel) = cx.update(|cx| (cx.t("export.overwrite_go"), cx.t("common.cancel")));
    export_to(cx, &dir);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(dir.join("01_B.txt")).unwrap(), "old", "Cancel keeps it");
    assert!(dialog(cx).is_some());
    export_to(cx, &dir);
    cx.simulate_prompt_answer(&replace);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(dir.join("01_B.txt")).unwrap(), "四五");
    win.close(cx);
}

/// MD-9: "Include in export" off for a whole subtree in one step.
#[gpui::test]
fn excluding_a_subtree_from_export(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    tree.update(cx, |t, cx| t.include_with_descendants(std::slice::from_ref(&ms), false, cx));
    let included = |cx: &mut TestAppContext| {
        project.read_with(cx, |p, _| {
            [&f.a, &f.b].map(|id| p.project().item(id).unwrap().include_in_export)
        })
    };
    assert_eq!(included(cx), [false, false]);
    assert_eq!(win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx)), Some(0));
    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(included(cx), [true, true]);
    win.close(cx);
}

/// MD-1 to MD-5: in Project settings, labels and statuses are renamed,
/// reordered, added and deleted, their fields retitled, and keywords
/// merged. Taking a value off items asks first. Enter in a field whose
/// text is selected keeps the text.
#[gpui::test]
fn labels_statuses_and_keywords_in_project_settings(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let both = [f.a.clone(), f.b.clone()];
    let (red, orange, todo, night, yoru) = project.update(cx, |m, cx| {
        let night = m.add_value(ValueKind::Keyword, "夜", "#5B8DEF", cx);
        let yoru = m.add_value(ValueKind::Keyword, "よる", "#4FA36B", cx);
        let man = m.project().manifest();
        let (red, orange, todo) = (man.labels[0].id.clone(), man.labels[1].id.clone(), man.statuses[0].id.clone());
        m.command(cx, |p| {
            p.set_meta(&both[..1], MetaChange::Label(Some(red.clone()))).unwrap();
            p.set_meta(&both, MetaChange::Keywords(vec![yoru.clone()])).unwrap();
        });
        (red, orange, todo, night, yoru)
    });
    let weak = project.downgrade();
    let page = cx.open_window(size(px(900.0), px(1600.0)), move |w, cx| SettingsPage::new(Some(weak), w, cx));
    let sw = Win { window: page.into(), ws: win.ws.clone() };
    sw.with(cx, |w, _| w.activate_window());
    page.update(cx, |p, _, cx| p.show_project(cx)).unwrap();
    cx.run_until_parked();
    sw.with(cx, frame);
    let values = page.read_with(cx, |p, _| p.values().unwrap().clone()).unwrap();
    let manifest = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().manifest().clone());
    let name_field =
        |cx: &mut TestAppContext, kind, id: &str| values.read_with(cx, |v, _| v.name_field(kind, id).unwrap());
    let text = |cx: &mut TestAppContext, input: &Entity<InputState>| input.read_with(cx, |s, _| s.value().to_string());
    // Focuses a field with its text selected, as after clicking into it and
    // selecting everything, types over it and presses Enter.
    let retype = |cx: &mut TestAppContext, input: &Entity<InputState>, typed: &str| {
        sw.with(cx, |w, cx| {
            input.update(cx, |s, cx| {
                s.focus(w, cx);
                s.select_all(w, cx);
            });
            frame(w, cx);
        });
        sw.type_text(cx, typed);
        sw.press(cx, "enter");
    };

    // MD-1: renamed in place; the item keeps the label it names by ID.
    let red_field = name_field(cx, ValueKind::Label, &red);
    retype(cx, &red_field, "視点");
    assert_eq!(manifest(cx).label(&red).unwrap().name, "視点");
    let item_label =
        |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().label.clone());
    assert_eq!(item_label(cx), Some(red.clone()));
    // A name another label has is refused, and the field shows the name kept.
    let orange_field = name_field(cx, ValueKind::Label, &orange);
    retype(cx, &orange_field, "視点");
    assert_eq!(manifest(cx).label(&orange).unwrap().name, "Orange");
    assert_eq!(text(cx, &orange_field), "Orange");
    let taken = cx.update(|cx| cx.t("tree.error.name_taken"));
    assert_eq!(values.read_with(cx, |v, _| v.error().map(str::to_string)), Some(taken));

    // MD-2: the field's own title, and Enter over a selected title keeps it.
    let title = values.read_with(cx, |v, _| v.title_field(ValueKind::Label));
    retype(cx, &title, "視点人物");
    assert_eq!(manifest(cx).label_title, "視点人物");
    retype(cx, &title, "");
    assert_eq!(text(cx, &title), "視点人物", "Enter does not type over the selection");
    sw.with(cx, |w, cx| {
        title.update(cx, |s, cx| {
            s.focus(w, cx);
            s.select_all(w, cx);
        });
        frame(w, cx);
    });
    sw.press(cx, "backspace enter");
    assert_eq!(manifest(cx).label_title, "Label", "an empty title is the default again");

    // Reordered, and a new status takes a free name, selected to type over.
    values.update(cx, |v, cx| v.shift(ValueKind::Label, &red, 1, cx));
    assert_eq!(manifest(cx).labels[1].id, red);
    let added = sw.with(cx, |w, cx| values.update(cx, |v, cx| v.add(ValueKind::Status, w, cx))).unwrap();
    assert_eq!(manifest(cx).status(&added).unwrap().name, "New status");
    sw.with(cx, frame);
    sw.type_text(cx, "保留");
    sw.press(cx, "enter");
    assert_eq!(manifest(cx).status(&added).unwrap().name, "保留");

    // A status no item has goes at once; a label in use asks first.
    sw.with(cx, |w, cx| values.update(cx, |v, cx| v.delete(ValueKind::Status, todo.clone(), w, cx)));
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(manifest(cx).status(&todo).is_none());
    let (delete, cancel, merge) =
        cx.update(|cx| (cx.t("inspector.delete"), cx.t("common.cancel"), cx.t("settings.merge")));
    sw.with(cx, |w, cx| values.update(cx, |v, cx| v.delete(ValueKind::Label, red.clone(), w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert_eq!(item_label(cx), Some(red.clone()), "Cancel keeps it");
    sw.with(cx, |w, cx| values.update(cx, |v, cx| v.delete(ValueKind::Label, red.clone(), w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&delete);
    cx.run_until_parked();
    assert!(manifest(cx).label(&red).is_none());
    assert_eq!(item_label(cx), None);
    assert!(values.read_with(cx, |v, _| v.name_field(ValueKind::Label, &red).is_none()), "its row goes");

    // MD-5: a keyword given another's name is merged into it once confirmed.
    let yoru_field = name_field(cx, ValueKind::Keyword, &yoru);
    retype(cx, &yoru_field, "夜");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(&merge);
    cx.run_until_parked();
    assert!(manifest(cx).keyword(&yoru).is_none());
    let keywords = |cx: &mut TestAppContext, id: &ItemId| {
        project.read_with(cx, |m, _| m.project().item(id).unwrap().keywords.clone())
    };
    assert_eq!([keywords(cx, &f.a), keywords(cx, &f.b)], [vec![night.clone()], vec![night.clone()]]);

    sw.with(cx, |w, _| w.remove_window());
    drop(sw);
    cx.run_until_parked();
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let m = p.manifest();
    assert_eq!(m.label_title, "Label");
    assert!(m.label(&red).is_none() && m.status(&todo).is_none() && m.keyword(&yoru).is_none());
    assert_eq!(m.statuses.last().unwrap().name, "保留");
    assert_eq!(p.item(&f.b).unwrap().keywords, [night]);
}

fn mode(cx: &mut TestAppContext, pane: &Entity<Pane>) -> Option<WritingMode> {
    pane.read_with(cx, |p, cx| p.mode(cx))
}

/// PN-6: each pane goes back and forward through what it showed, each
/// place in its view and writing mode, with its caret. A new place drops
/// those ahead; one whose item is gone is passed over.
#[gpui::test]
fn panes_go_back_and_forward(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let pane = win.pane(cx, 0);
    let can = |cx: &mut TestAppContext| pane.read_with(cx, |p, _| (p.can_go_back(), p.can_go_forward()));
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    assert_eq!(can(cx), (false, false), "an empty pane is no place to go back to");
    win.press(cx, "end");
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, true, w, cx));
    win.press(cx, "ctrl-shift-t");
    assert_eq!(mode(cx, &pane), Some(WritingMode::Vertical));
    assert_eq!(can(cx), (true, false));

    win.press(cx, "alt-left");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert_eq!(win.caret(cx, 0), (0, 9), "where A was left");
    assert_eq!(mode(cx, &pane), Some(WritingMode::Horizontal), "in the mode A was shown in");
    assert!(win.editor_focused(cx, 0), "the text keeps focus");
    assert_eq!(can(cx), (false, true));
    win.press(cx, "alt-right");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(mode(cx, &pane), Some(WritingMode::Vertical));

    // A view is a place of its own.
    win.press(cx, "ctrl-1");
    assert_eq!(win.continuous(cx, 0), [f.b.clone()]);
    win.press(cx, "alt-left");
    assert!(win.continuous(cx, 0).is_empty());
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.press(cx, "alt-right");
    assert_eq!(win.continuous(cx, 0), [f.b.clone()]);

    // Going somewhere new from the middle drops what was ahead.
    win.press(cx, "alt-left alt-left");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, true, w, cx));
    assert_eq!(can(cx), (true, false));

    // B's Editor and Continuous places go with B.
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    project.update(cx, |p, cx| {
        p.command(cx, |s| {
            s.move_to_trash(std::slice::from_ref(&f.b)).unwrap();
            s.delete_from_trash(std::slice::from_ref(&f.b)).unwrap();
        })
    });
    cx.run_until_parked();
    win.press(cx, "alt-left");
    assert_eq!(win.items(cx), [Some(f.a.clone())], "nothing left to go back to but A, shown already");
    win.close(cx);
}

/// PN-5: a locked pane ignores requests from the tree, which go to the
/// next pane that is not locked, or to a new one when every pane is. It
/// stays locked when the project opens again; a split from it does not.
#[gpui::test]
fn locked_panes_keep_what_they_show(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "ctrl-\\");
    assert_eq!(win.active(cx), 1);
    assert!(!win.pane(cx, 1).read_with(cx, |p, _| p.is_locked()));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.is_locked()));

    // A click in the tree, which keeps focus.
    win.focus_tree(cx);
    emit(cx, &win, TreeEvent::Open { item: f.b.clone(), focus: false });
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())], "B went to the pane not locked");
    assert_eq!(win.active(cx), 0, "which became active");

    // The locked pane still takes the writer back to what it shows.
    win.focus_pane(cx, 1);
    emit(cx, &win, TreeEvent::Open { item: f.a.clone(), focus: true });
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())]);
    assert_eq!(win.active(cx), 1);
    // But its own keys still move it.
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.b.clone())]);
    win.press(cx, "alt-left");

    win.focus_pane(cx, 0);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    win.focus_tree(cx);
    emit(cx, &win, TreeEvent::Open { item: f.a.clone(), focus: false });
    // The new pane is to the right of the active one.
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone()), Some(f.a.clone())], "a new pane, as all were locked");
    assert!(!win.pane(cx, 1).read_with(cx, |p, _| p.is_locked()), "a split is not locked");
    win.close(cx);

    let win = open(cx, &f.root);
    let locked: Vec<bool> = win.panes(cx).iter().map(|p| p.read_with(cx, |p, _| p.is_locked())).collect();
    assert_eq!(locked, [true, false, true]);
    win.close(cx);
}

/// §16.2: `Alt+PageDown` and `Alt+PageUp` show the next and previous
/// document in the Editor view, and move the Continuous view's caret to
/// the next and previous document in it.
#[gpui::test]
fn previous_and_next_document(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert!(win.editor_focused(cx, 0));
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone())], "B is the last");
    win.press(cx, "alt-pageup");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);

    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.press(cx, "alt-pagedown");
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the view stays");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.press(cx, "alt-pageup");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

/// §4.5: the last segment of the breadcrumb is the title, edited in
/// place. Enter keeps what is typed and goes back to the text; Esc keeps
/// the old title. A fixed root keeps its name.
#[gpui::test]
fn the_title_is_edited_in_the_pane_header(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let pane = win.pane(cx, 0);
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    let title_of = |cx: &mut TestAppContext| project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().title.clone());
    let edit = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| {
            pane.update(cx, |p, cx| p.edit_title(w, cx));
            frame(w, cx);
        })
    };

    edit(cx);
    assert!(pane.read_with(cx, |p, _| p.title_input().is_some()));
    win.press(cx, "enter");
    assert_eq!(title_of(cx), "A", "Enter on the selected title leaves it as it was");
    assert!(pane.read_with(cx, |p, _| p.title_input().is_none()));
    assert!(win.editor_focused(cx, 0), "and goes back to the text");

    edit(cx);
    win.type_text(cx, "zed");
    win.press(cx, "enter");
    assert_eq!(title_of(cx), "zed");
    assert!(win.editor_focused(cx, 0));

    edit(cx);
    win.type_text(cx, "Q");
    win.press(cx, "escape");
    assert_eq!(title_of(cx), "zed");
    assert!(pane.read_with(cx, |p, _| p.title_input().is_none()));

    // Moving on from the field keeps what was typed.
    edit(cx);
    win.type_text(cx, "yo");
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(title_of(cx), "yo");

    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    win.ws(cx, |ws, w, cx| ws.open_in(0, &ms, true, w, cx));
    assert_eq!(pane.read_with(cx, |p, cx| p.titled_item(cx)), None);
    win.close(cx);
}

// ------------------------------------------------------------ changes made outside Ruqoku (§14.3)

/// Scans `paths` as a batch from the folder watcher and takes what it found,
/// as the workspace does when the folder has been quiet (AS-11).
fn outside(cx: &mut TestAppContext, win: &Win, paths: &[PathBuf]) {
    let batch = ruqoku_core::watch::Batch { paths: paths.iter().cloned().collect(), everything: false };
    let scanner = win.ws.read_with(cx, |ws, cx| ws.project().read(cx).project().scanner());
    let scan = scanner.scan(&batch);
    win.ws(cx, |ws, _, cx| ws.outside_changed(scan, cx));
}

fn text_path(f: &Fixture, id: &ItemId) -> PathBuf {
    f.root.join("items").join(id).join("text.txt")
}

fn flush(cx: &mut TestAppContext, win: &Win) {
    let q = win.ws.read_with(cx, |ws, cx| ws.queue(cx));
    let _ = q.flush(Duration::from_secs(5));
}

/// AS-18, AS-13: an open document with nothing pending reloads silently, its
/// caret on the same text and its undo history cleared (ED-54); the file is
/// not written back. Items changed outside follow in the tree.
#[gpui::test]
fn outside_changes_reload_open_documents(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "end");
    win.type_text(cx, "四");
    flush(cx, &win);
    assert_eq!(win.caret(cx, 0), (0, "一二三四".len()));
    // Another program puts a paragraph before it, with its own line endings.
    let theirs = "前置き\r\n一二三四\r\n";
    fs::write(text_path(&f, &f.a), theirs).unwrap();
    let meta = f.root.join("items").join(&f.b).join("item.toml");
    fs::write(&meta, fs::read_to_string(&meta).unwrap().replace("title = \"B\"", "title = \"B from git\"")).unwrap();
    outside(cx, &win, &[text_path(&f, &f.a), meta.clone()]);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "前置き\n一二三四");
    assert_eq!(win.caret(cx, 0), (1, "一二三四".len()), "the caret stays on its text");
    assert!(!doc.read_with(cx, |m, _| m.buffer().history().can_undo()), "ED-54");
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.b).unwrap().title.clone()), "B from git");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), theirs, "a reload writes nothing");
    // What is typed next is saved over their version.
    win.type_text(cx, "五");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), "前置き\n一二三四五\n");
    assert!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()).is_empty());
    win.close(cx);
}

/// AS-18, AS-12: a document with typing not yet saved keeps it; the write
/// is held as a conflict, and "Compare" shows both versions (AS-12).
#[gpui::test]
fn pending_typing_is_not_reloaded(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    win.press(cx, "end");
    win.type_text(cx, "四");
    fs::write(text_path(&f, &f.a), "外の版\n").unwrap();
    outside(cx, &win, &[text_path(&f, &f.a)]);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "一二三四");
    flush(cx, &win);
    let path = text_path(&f, &f.a);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [path.clone()]);
    win.ws(cx, |ws, _, cx| ws.open_compare(path.clone(), cx));
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.compare().map(|(p, n)| (p.clone(), n))), Some((path.clone(), 1)));
    win.ws(cx, |ws, _, cx| ws.resolve_conflict(path.clone(), true, cx));
    assert!(win.ws.read_with(cx, |ws, _| ws.compare().is_none()), "settling closes the comparison");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "一二三四\n");
    win.close(cx);
}

/// AS-12, AS-13: "Use theirs" on an item's metadata brings their version into
/// the tree, though the batch that saw it came and went while it was held.
#[gpui::test]
fn their_metadata_is_taken_on_use_theirs(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let meta = f.root.join("items").join(&f.a).join("item.toml");
    let theirs = fs::read_to_string(&meta).unwrap().replace("title = \"A\"", "title = \"外\"");
    assert!(theirs.contains("外"), "{theirs}");
    fs::write(&meta, &theirs).unwrap();
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let doc = win.doc(cx, 0);
    win.focus_tree(cx);
    win.press(cx, "f2");
    win.type_text(cx, "序章");
    win.press(cx, "enter");
    flush(cx, &win);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [meta.clone()]);
    win.ws(cx, |ws, _, cx| ws.resolve_conflict(meta.clone(), false, cx));
    let (scanner, batch) = win.ws.update(cx, |ws, cx| ws.project().update(cx, |m, _| m.take_batch())).unwrap();
    assert!(batch.paths.contains(&meta), "{batch:?}");
    let scan = scanner.scan(&batch);
    win.ws(cx, |ws, _, cx| ws.outside_changed(scan, cx));
    assert_eq!(title(cx, &doc), "外");
    assert_eq!(fs::read_to_string(&meta).unwrap(), theirs);
    win.close(cx);
}

/// IM-10: a document with a composition in progress is not reloaded under it.
#[gpui::test]
fn a_composition_is_not_reloaded_under(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().unwrap().clone());
    win.with(cx, |w, cx| editor.update(cx, |e, cx| e.replace_and_mark_text_in_range(None, "か", None, w, cx)));
    assert!(editor.read_with(cx, |e, _| e.is_composing()));
    fs::write(text_path(&f, &f.a), "外の版\n").unwrap();
    outside(cx, &win, &[text_path(&f, &f.a)]);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "一二三");
    assert!(editor.read_with(cx, |e, _| e.is_composing()));
    win.close(cx);
}

/// AS-20: the load report offers "Save repairs", which writes them.
#[gpui::test]
fn repairs_are_saved_from_the_report(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let orphan = ItemId::generate();
    let dir = f.root.join("items").join(&orphan);
    fs::create_dir_all(&dir).unwrap();
    let missing = ItemId::generate();
    let toml = format!("id = \"{orphan}\"\nkind = \"text\"\ntitle = \"O\"\nparent = \"{missing}\"\norder = \"V\"\n");
    fs::write(dir.join("item.toml"), &toml).unwrap();
    let win = open(cx, &f.root);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let action = notices.read_with(cx, |n, _| n.list().iter().find_map(|n| n.action.clone()));
    assert_eq!(action, Some(NoticeAction::SaveRepairs));
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(NoticeAction::SaveRepairs)));
    cx.run_until_parked();
    flush(cx, &win);
    assert_ne!(fs::read_to_string(dir.join("item.toml")).unwrap(), toml, "written into Recovered");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
    assert!(!p.has_unsaved_repairs());
}

/// AS-13, AS-20: an item that arrives from outside with its parent missing
/// is reported, with "Save repairs".
#[gpui::test]
fn outside_items_needing_repair_are_reported(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    let orphan = ItemId::generate();
    let dir = f.root.join("items").join(&orphan);
    fs::create_dir_all(&dir).unwrap();
    let toml = format!("id = \"{orphan}\"\nkind = \"text\"\ntitle = \"O\"\nparent = \"{}\"\n", ItemId::generate());
    fs::write(dir.join("item.toml"), toml).unwrap();
    outside(cx, &win, &[dir.clone()]);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let report = notices.read_with(cx, |n, cx| {
        let want = cx.t("rescan.repaired");
        n.list().iter().find(|n| n.text == want).map(|n| (n.action.clone(), n.detail.len()))
    });
    assert_eq!(report, Some((Some(NoticeAction::SaveRepairs), 1)));
    let project = win.ws.read_with(cx, |ws, _| ws.project().clone());
    assert!(project.read_with(cx, |p, _| p.project().item(&orphan).is_some()));
    win.close(cx);
}

/// AS-10: the recovery dialog sets the whole recovered text beside the text
/// on disk.
#[gpui::test]
fn recovery_shows_whole_texts(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let long: String = (0..40).map(|i| format!("第{i}段落、二百字を超える長い本文です。\n")).collect();
    std::thread::sleep(Duration::from_millis(20));
    ruqoku_core::recovery::write_unsaved(&f.root, &[(text_path(&f, &f.a), format!("一二三\n{long}").into_bytes())]);
    let win = open(cx, &f.root);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.recovery()), [(f.a.clone(), 40)]);
    win.close(cx);
}

/// SH-20 to SH-24: Settings ▸ Keyboard finds commands by name in either
/// language or by keys, takes keys by their being pressed, shows a conflict
/// before reassigning, removes and resets keys, and writes the changes to
/// keymap.toml; they apply at once.
#[gpui::test]
fn the_shortcut_editor_changes_keys(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("keymap.toml");
    let queue = Arc::new(SaveQueue::new());
    let files = AppFiles { queue: queue.clone(), settings: dir.path().join("settings.toml"), keymap: file.clone() };
    cx.update(|cx| cx.set_global(files));
    let f = fixture();
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, true, w, cx));
    let page = cx.open_window(size(px(900.0), px(1600.0)), |w, cx| SettingsPage::new(None, w, cx));
    let sw = Win { window: page.into(), ws: win.ws.clone() };
    let closed = Rc::new(Cell::new(false));
    let entity = page.update(cx, |p, _, cx| {
        p.show_keyboard(cx);
        cx.entity()
    });
    let c = closed.clone();
    cx.update(|cx| {
        cx.subscribe(&entity.unwrap(), move |_, ev: &SettingsEvent, _| {
            c.set(c.get() || matches!(ev, SettingsEvent::Close))
        })
        .detach()
    });
    let editor = page.read_with(cx, |p, _| p.shortcuts().clone()).unwrap();
    let in_settings = |cx: &mut TestAppContext| {
        sw.with(cx, |w, cx| {
            w.activate_window();
            frame(w, cx);
        })
    };
    let in_project = |cx: &mut TestAppContext| win.with(cx, |w, _| w.activate_window());
    in_settings(cx);
    let (split, close) = (command("ruqoku::SplitRight").unwrap(), command("ruqoku::ClosePane").unwrap());
    let row = |command| Row { command, scope: Scope::Workspace };
    let record = |cx: &mut TestAppContext, what| {
        sw.with(cx, |w, cx| editor.update(cx, |e, cx| e.record(what, w, cx)));
        sw.with(cx, frame);
    };
    let keys_of = |cx: &mut TestAppContext, c| {
        cx.update(|cx| {
            let k = cx.global::<ActiveKeymap>().keymap();
            k.keys_of(c, Scope::Workspace).iter().map(Keys::to_string).collect::<Vec<_>>()
        })
    };
    let shown = |cx: &mut TestAppContext| {
        editor.read_with(cx, |e, cx| e.rows(cx).iter().map(|r| r.command.id).collect::<Vec<_>>())
    };
    let query = |cx: &mut TestAppContext, q: &str| {
        let input = editor.read_with(cx, |e, _| e.query().clone());
        sw.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value(q.to_string(), w, cx)));
        sw.with(cx, frame);
    };

    // SH-20: by name in either language.
    query(cx, "ペインを右");
    assert_eq!(shown(cx), [split.id]);
    query(cx, "split pane r");
    assert_eq!(shown(cx), [split.id]);
    query(cx, "");

    // SH-21: Esc while recording cancels and leaves the page open.
    record(cx, Recording::Add(row(split)));
    sw.press(cx, "escape");
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None);
    assert!(!closed.get(), "Esc went to the recording, not to the page");
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    // Keys pressed are added, and work at once (SH-24).
    record(cx, Recording::Add(row(split)));
    sw.press(cx, "f7");
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f7"]);
    in_project(cx);
    win.press(cx, "f7");
    assert_eq!(win.panes(cx).len(), 2);

    // Keys another command has are shown first; Cancel leaves both.
    in_settings(cx);
    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f7");
    assert_eq!(editor.read_with(cx, |e, _| e.conflict().map(|c| c.with.clone())), Some(vec![row(split)]));
    editor.update(cx, |e, cx| e.cancel(cx));
    assert_eq!(keys_of(cx, close), ["ctrl-w"]);
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f7"]);
    // Reassign moves them.
    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f7");
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    assert_eq!(keys_of(cx, close), ["ctrl-w", "f7"]);
    in_project(cx);
    win.press(cx, "f7");
    assert_eq!(win.panes(cx).len(), 1);

    // SH-23: written to keymap.toml as overrides.
    queue.flush(Duration::from_secs(5)).unwrap();
    let (saved, problem) = Overrides::load_from(&file);
    assert!(problem.is_none());
    let k = Keymap::new(cx.update(|cx| keymap::platform(cx)), &saved);
    let saved_keys = |c| k.keys_of(c, Scope::Workspace).iter().map(Keys::to_string).collect::<Vec<_>>();
    assert_eq!(
        (saved_keys(split), saved_keys(close)),
        (vec!["ctrl-\\".to_string()], vec!["ctrl-w".into(), "f7".into()])
    );

    // SH-20: by keys.
    in_settings(cx);
    record(cx, Recording::Search);
    sw.press(cx, "ctrl-r");
    assert_eq!(shown(cx), ["rq_editor::Ruby"]);
    editor.update(cx, |e, cx| e.clear_search_keys(cx));
    assert!(shown(cx).len() > 100);

    // Recording ends when the focus moves, so typing in the search field
    // types there.
    record(cx, Recording::Add(row(split)));
    let input = editor.read_with(cx, |e, _| e.query().clone());
    sw.with(cx, |w, cx| {
        input.update(cx, |s, cx| s.focus(w, cx));
        frame(w, cx);
    });
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None);
    sw.type_text(cx, "z");
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "z");
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    query(cx, "");

    // A key the row has already changes nothing.
    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f7");
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None);
    assert_eq!(keys_of(cx, close), ["ctrl-w", "f7"]);
    assert!(editor.read_with(cx, |e, _| e.conflict().is_none()));

    // SH-22: a reset that would put back keys another command has been
    // given since shows them first (SH-21).
    record(cx, Recording::Add(row(split)));
    sw.press(cx, "ctrl-w");
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!(
        (keys_of(cx, split), keys_of(cx, close)),
        (vec!["ctrl-\\".to_string(), "ctrl-w".into()], vec!["f7".into()])
    );
    editor.update(cx, |e, cx| e.reset(row(close), cx));
    let conflict = editor.read_with(cx, |e, _| e.conflict().map(|c| (c.row, c.with.clone())));
    assert_eq!(conflict, Some((row(close), vec![row(split)])), "shown under the row whose reset was clicked");
    assert_eq!(keys_of(cx, close), ["f7"], "nothing changes before the choice");
    editor.update(cx, |e, cx| e.cancel(cx));
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "ctrl-w"]);
    editor.update(cx, |e, cx| e.reset(row(close), cx));
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!((keys_of(cx, split), keys_of(cx, close)), (vec!["ctrl-\\".to_string()], vec!["ctrl-w".into()]));

    // SH-21, SH-22: a key removed, then the command reset.
    let ctrl_w = Keys::parse("ctrl-w", cx.update(|cx| keymap::platform(cx))).unwrap();
    editor.update(cx, |e, cx| e.remove(row(close), &ctrl_w, cx));
    assert!(keys_of(cx, close).is_empty());
    in_project(cx);
    win.press(cx, "ctrl-\\ ctrl-w");
    assert_eq!(win.panes(cx).len(), 2, "Ctrl+W no longer closes");
    editor.update(cx, |e, cx| e.reset(row(close), cx));
    assert_eq!(keys_of(cx, close), ["ctrl-w"]);
    win.press(cx, "ctrl-w");
    assert_eq!(win.panes(cx).len(), 1);

    // SH-22: Reset all asks first.
    in_settings(cx);
    record(cx, Recording::Add(row(split)));
    sw.press(cx, "f8");
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f8"]);
    let (reset, cancel) = cx.update(|cx| (cx.t("shortcuts.reset_all"), cx.t("common.cancel")));
    sw.with(cx, |w, cx| editor.update(cx, |e, cx| e.reset_all(w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f8"]);
    sw.with(cx, |w, cx| editor.update(cx, |e, cx| e.reset_all(w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&reset);
    cx.run_until_parked();
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    assert!(cx.update(|cx| cx.global::<ActiveKeymap>().keymap().overrides().is_empty()));
    queue.flush(Duration::from_secs(5)).unwrap();
    assert!(Overrides::load_from(&file).0.is_empty());

    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

/// SH-23, AR-18: a keymap.toml that cannot be read is not overwritten from
/// the shortcut editor.
#[gpui::test]
fn an_unreadable_keymap_is_kept(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("keymap.toml");
    let queue = Arc::new(SaveQueue::new());
    let files = AppFiles { queue: queue.clone(), settings: dir.path().join("settings.toml"), keymap: file.clone() };
    cx.update(|cx| {
        cx.set_global(files);
        let mut k = Keymap::defaults(keymap::platform(cx));
        k.report(Overrides::parse("[editor").unwrap_err());
        keymap::install(k, cx);
    });
    let page = cx.open_window(size(px(900.0), px(1600.0)), |w, cx| SettingsPage::new(None, w, cx));
    page.update(cx, |p, _, cx| p.show_keyboard(cx)).unwrap();
    let window: AnyWindowHandle = page.into();
    let with = |cx: &mut TestAppContext, f: &dyn Fn(&mut Window, &mut App)| {
        cx.update_window(window, |_, w, cx| f(w, cx)).unwrap()
    };
    with(cx, &|w, cx| {
        w.activate_window();
        frame(w, cx);
    });
    let editor = page.read_with(cx, |p, _| p.shortcuts().clone()).unwrap();
    let split = command("ruqoku::SplitRight").unwrap();
    let row = Row { command: split, scope: Scope::Workspace };
    with(cx, &|w, cx| editor.update(cx, |e, cx| e.record(Recording::Add(row), w, cx)));
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None, "no keys are taken");
    editor.update(cx, |e, cx| e.reset(row, cx));
    queue.flush(Duration::from_secs(5)).unwrap();
    assert!(!file.exists());
    with(cx, &|w, _| w.remove_window());
}
