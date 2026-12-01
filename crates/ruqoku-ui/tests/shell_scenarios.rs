use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, Context, ElementInputHandler, Entity, Focusable,
    InputEvent, InputHandler, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    TestAppContext, Window, WindowBounds, point, px, size,
};

use gpui_kit::component::input::InputState;
use ruqoku_core::doc::Pos;
use ruqoku_core::export::{Profile, Site};
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{Keymap, Keys, Overrides, Scope, command};
use ruqoku_core::layout::MAX_PANES;
use ruqoku_core::notation;
use ruqoku_core::project::{
    DropAt, ItemId, ItemKind, MetaChange, Place, Project, Reason, SnapshotKind, Template, TextKind, ValueKind,
    WritingMode,
};
use ruqoku_core::search::{Matcher, Query};
use ruqoku_core::settings::{AppSettings, TreeBadge, TreeLabel};
use ruqoku_core::workspace::{WindowState, WorkspaceState};
use ruqoku_editor::keymap::{self, ActiveKeymap};
use ruqoku_editor::view::{DocPos, ViewSelection};
use ruqoku_editor::{DocModel, EditorConfig, EditorEvent, FindQuery, Translate};
use ruqoku_text::FontRegistry;
use ruqoku_ui::app::toggle_language;
use ruqoku_ui::finder::FinderKind;
use ruqoku_ui::notices::{Jump, NoticeAction, NoticeEvent};
use ruqoku_ui::pane::{Pane, PaneEvent};
use ruqoku_ui::placement;
use ruqoku_ui::project::ProjectModel;
use ruqoku_ui::search::{SearchEvent, SidebarTab};
use ruqoku_ui::settings_page::{AppFiles, SettingsEvent, SettingsPage};
use ruqoku_ui::shortcuts::{Recording, Row};
use ruqoku_ui::tree::{TreeCommand, TreeEvent, TreeView};
use ruqoku_ui::workspace::Workspace;

fn setup(cx: &mut TestAppContext) {
    cx.update(|cx| install(AppSettings::default(), cx));
}

fn install(settings: AppSettings, cx: &mut App) {
    gpui_kit::init(cx);
    let fonts = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts"));
    cx.set_global(EditorConfig::new(settings, Arc::new(FontRegistry::new(fonts))));
    keymap::install_defaults(cx);
}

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

fn start(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    let win = open(cx, &f.root);
    (f, win)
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

    fn items(&self, cx: &mut TestAppContext) -> Vec<Option<ItemId>> {
        self.ws.read_with(cx, |ws, cx| ws.panes().iter().map(|p| p.read(cx).item().cloned()).collect())
    }

    fn active(&self, cx: &mut TestAppContext) -> usize {
        let active = self.ws.read_with(cx, |ws, _| ws.active_pane().clone());
        self.panes(cx).iter().position(|p| *p == active).unwrap()
    }

    fn focus_tree(&self, cx: &mut TestAppContext) {
        let tree = self.tree(cx);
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

    fn focus_input(&self, cx: &mut TestAppContext, input: &Entity<InputState>) {
        self.with(cx, |w, cx| {
            input.update(cx, |s, cx| s.focus(w, cx));
            frame(w, cx);
        });
    }

    fn open_item(&self, cx: &mut TestAppContext, id: &ItemId) {
        self.ws(cx, |ws, w, cx| ws.open_in(0, id, true, w, cx));
    }

    fn project(&self, cx: &mut TestAppContext) -> Entity<ProjectModel> {
        self.ws.read_with(cx, |ws, _| ws.project().clone())
    }

    fn tree(&self, cx: &mut TestAppContext) -> Entity<TreeView> {
        self.ws.read_with(cx, |ws, _| ws.tree().clone())
    }

    fn manuscript(&self, cx: &mut TestAppContext) -> ItemId {
        self.project(cx).read_with(cx, |p, _| p.project().manifest().manuscript.clone())
    }

    fn inspected(&self, cx: &mut TestAppContext) -> Vec<ItemId> {
        let inspector = self.ws.read_with(cx, |ws, _| ws.inspector().clone());
        inspector.read_with(cx, |i, _| i.items().to_vec())
    }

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

    fn doc(&self, cx: &mut TestAppContext, i: usize) -> Entity<DocModel> {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| p.editor().expect("a document").read(cx).source(0).clone())
    }

    fn caret(&self, cx: &mut TestAppContext, i: usize) -> (usize, usize) {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| {
            let s = p.editor().expect("a document").read(cx).selection();
            (s.head.pos.para, s.head.pos.off)
        })
    }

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

#[gpui::test]
fn tree_opens_documents_in_the_active_pane(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    assert_eq!(win.items(cx), [None]);
    win.focus_tree(cx);
    win.press(cx, "down down enter");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert!(win.editor_focused(cx, 0), "Enter focuses the pane it opened in");

    win.press(cx, "ctrl-\\");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.a.clone())]);
    assert_eq!(win.active(cx), 1, "the new pane is active");
    assert!(win.editor_focused(cx, 1));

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

#[gpui::test]
fn panes_share_text_but_not_carets(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn split_and_close_panes(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn quick_open_in_the_next_pane(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn layout_comes_back(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn the_tree_is_resized_by_its_edge(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    assert_eq!(win.tree_width(cx), 240.0);
    win.drag(cx, 238.0, &[250.0, 300.0, 330.0]);
    assert_eq!(win.tree_width(cx), 330.0);
    win.ws.read_with(cx, |ws, cx| ws.queue(cx)).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(WorkspaceState::load(&WorkspaceState::path_in(&f.root)).tree_width, 330.0);
    win.drag(cx, 328.0, &[400.0, 900.0]);
    assert_eq!(win.tree_width(cx), 480.0, "no wider than the limit");
    win.drag(cx, 478.0, &[300.0, 20.0]);
    assert_eq!(win.tree_width(cx), 160.0, "no narrower than the limit");
    win.drag(cx, 158.0, &[200.0, 330.0]);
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

#[gpui::test]
fn the_window_place_is_kept(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    cx.simulate_window_resize(win.window, size(px(1400.0), px(900.0)));
    cx.run_until_parked();
    let s = win.ws.read_with(cx, |ws, _| ws.window_state()).expect("the window's place");
    assert_eq!((s.width, s.height, s.maximized), (1400.0, 900.0, false));
    win.close(cx);
    assert_eq!(WorkspaceState::load(&WorkspaceState::path_in(&f.root)).window, Some(s));
}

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
        assert_eq!(open(at(2500.0, 50.0, 2400.0, 900.0, false)), WindowBounds::Windowed(b(0.0, 90.0, 1920.0, 900.0)));
        assert_eq!(open(at(100.0, 50.0, 300.0, 200.0, false)), WindowBounds::Windowed(b(100.0, 50.0, 960.0, 600.0)));
        assert_eq!(open(at(f32::NAN, 50.0, 1400.0, 900.0, false)), open(None), "a damaged place is not used");
    });
}

#[gpui::test]
fn an_open_window_takes_the_projects_size(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let at = |width, height| WindowState { x: 300.0, y: 200.0, width, height, maximized: false };
    win.with(cx, |w, cx| placement::restore_size(at(1400.0, 900.0), w, cx));
    assert_eq!(win.with(cx, |w, _| w.bounds().size), size(px(1400.0), px(900.0)));
    win.with(cx, |w, cx| placement::restore_size(at(2400.0, 1300.0), w, cx));
    assert_eq!(win.with(cx, |w, _| w.bounds().size), size(px(1920.0), px(1080.0)));
    win.with(cx, |w, cx| placement::restore_size(at(500.0, 400.0), w, cx));
    assert_eq!(win.with(cx, |w, _| w.bounds().size), size(px(960.0), px(600.0)));
    win.close(cx);
}

#[gpui::test]
fn renames_reach_open_documents(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn documents_are_made_and_moved_from_the_keyboard(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-n");
    win.type_text(cx, "幕間");
    win.press(cx, "enter");
    assert_eq!(tree_titles(cx, &win), ["A", "幕間", "B"]);
    let new = win.items(cx)[0].clone().expect("a document");
    assert!(new != f.a && new != f.b, "the new document is open");
    assert!(win.editor_focused(cx, 0), "Enter goes on to its text");

    win.focus_tree(cx);
    win.press(cx, "ctrl-up");
    assert_eq!(tree_titles(cx, &win), ["幕間", "A", "B"]);
    win.press(cx, "ctrl-down ctrl-down");
    assert_eq!(tree_titles(cx, &win), ["A", "B", "幕間"]);
    win.press(cx, "ctrl-z");
    assert_eq!(tree_titles(cx, &win), ["A", "幕間", "B"]);
    win.close(cx);
    assert_eq!(manuscript_titles(&Project::open_unlocked(&f.root, Lang::En).unwrap()), ["A", "幕間", "B"]);
}

fn manuscript_titles(p: &Project) -> Vec<String> {
    p.children(&p.manifest().manuscript).iter().map(|c| p.item(c).unwrap().title.clone()).collect()
}

#[gpui::test]
fn assists_follow_moves_and_settings(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let assist = |cx: &mut TestAppContext| doc.read_with(cx, |m, _| m.config().assist.clone());
    assert!(assist(cx).indent, "indentation is on in the manuscript");

    let project = win.project(cx);
    let a = f.a.clone();
    project.update(cx, |p, cx| {
        let research = p.project().manifest().research.clone();
        p.command(cx, |s| s.move_items(&[a], Place::LastIn(research))).unwrap();
    });
    assert!(!assist(cx).indent, "and off elsewhere");

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.assists.bracket_pairing = false));
    assert!(!assist(cx).bracket_pairing);

    project.update(cx, |p, cx| p.update_manifest(cx, |m| m.sites = vec![Site::Kakuyomu]));
    assert_eq!(doc.read_with(cx, |m, _| m.config().sites.clone()), [Site::Kakuyomu]);
    win.close(cx);
}

#[gpui::test]
fn manuscript_count_follows_typing(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    assert_eq!(win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx)), Some(5));
    win.open_item(cx, &f.b);
    win.type_text(cx, "甲乙");
    assert_eq!(win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx)), Some(7));
    win.close(cx);
}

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

    let project = win.project(cx);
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

#[gpui::test]
fn invalid_text_in_a_restored_pane_is_reported(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn show_links_jump_to_the_place(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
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
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn the_tree_selects_several_items(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    assert_eq!(win.inspected(cx), [f.a.clone()]);

    win.focus_tree(cx);
    win.press(cx, "shift-down");
    let tree = win.tree(cx);
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.a.clone(), f.b.clone()]);
    assert_eq!(win.inspected(cx), [f.a.clone(), f.b.clone()]);

    win.focus_pane(cx, 0);
    assert_eq!(win.inspected(cx), [f.a.clone()]);
    win.close(cx);
}

#[gpui::test]
fn dropped_items_move_together(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let folder = project.update(cx, |p, cx| {
        p.command(cx, |s| s.create_item(ItemKind::Folder, "F", Place::LastIn(ms.clone()))).unwrap()
    });
    let tree = win.tree(cx);
    let (a, b) = (f.a.clone(), f.b.clone());
    tree.update(cx, |t, cx| t.drop_on(&folder, DropAt::Into, &[a, b], cx));
    assert_eq!(tree_titles(cx, &win), ["F"]);
    let inside = project.read_with(cx, |p, _| p.project().children(&folder).to_vec());
    assert_eq!(inside, [f.a.clone(), f.b.clone()]);
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.a.clone(), f.b.clone()], "the moved items stay selected");

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(tree_titles(cx, &win), ["A", "B", "F"]);
    win.close(cx);
}

#[gpui::test]
fn containers_open_in_the_continuous_view(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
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

    win.open_item(cx, &ms);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &c, false, w, cx));
    assert_eq!(win.items(cx), [Some(c.clone())]);
    win.close(cx);

    let win = open(cx, &f.root);
    assert_eq!(win.continuous(cx, 0), [ms.clone()]);
    assert_eq!(win.sources(cx, 0), 3);
    assert_eq!(win.items(cx), [Some(c)], "the caret comes back in the document it was in");
    win.close(cx);
}

#[gpui::test]
fn items_dropped_on_a_pane_open_there(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let send = |cx: &mut TestAppContext, ev: PaneEvent| {
        pane.update(cx, |_, cx| cx.emit(ev));
        cx.run_until_parked();
        win.with(cx, frame);
    };
    let both = vec![f.a.clone(), f.b.clone()];
    send(cx, PaneEvent::Dropped(both.clone()));
    assert_eq!(win.continuous(cx, 0), both);
    assert_eq!(win.sources(cx, 0), 2);

    send(cx, PaneEvent::OpenAlone(f.b.clone()));
    assert!(win.continuous(cx, 0).is_empty());
    assert_eq!(win.items(cx), [Some(f.b.clone())]);

    send(cx, PaneEvent::Dropped(vec![f.a.clone()]));
    assert!(win.continuous(cx, 0).is_empty());
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn boundary_titles_and_tree_clicks(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let tree = win.tree(cx);
    let selected = |cx: &mut TestAppContext| tree.read_with(cx, |t, cx| t.selection(cx));
    tree.update(cx, |t, cx| t.select_only(&ms, cx));
    win.open_item(cx, &ms);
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
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, false, w, cx));
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the setting is for the tree alone");
    click(cx, &ms);
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the subject itself stays");
    click(cx, &f.b);
    assert!(win.continuous(cx, 0).is_empty(), "the view is left");
    assert_eq!((win.items(cx), win.sources(cx, 0)), (vec![Some(f.b.clone())], 1));
    win.close(cx);
}

#[gpui::test]
fn containers_open_in_the_view_last_used(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let a = f.a.clone();
    project.update(cx, |p, cx| p.command(cx, |s| s.create_item(ItemKind::Text, "A1", Place::LastIn(a))).unwrap());
    cx.run_until_parked();
    let open_b_then_a = |cx: &mut TestAppContext| {
        win.open_item(cx, &f.b);
        assert!(win.continuous(cx, 0).is_empty());
        win.open_item(cx, &f.a);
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
    win.open_item(cx, &f.b);
    win.press(cx, "ctrl-1");
    assert_eq!(win.continuous(cx, 0), [f.b.clone()]);
    win.open_item(cx, &f.a);
    assert_eq!(win.continuous(cx, 0), [f.a.clone()], "remembered with the project");
    win.open_item(cx, &f.b);
    assert!(win.continuous(cx, 0).is_empty(), "B has no children");
    win.close(cx);
}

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
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn snapshots_of_the_selected_documents(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.focus_tree(cx);
    win.press(cx, "down down shift-down ctrl-shift-s");
    cx.run_until_parked();
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(p.snapshots(&f.a).list().len(), 1);
    assert_eq!(p.snapshots(&f.b).list().len(), 1);
}

#[gpui::test]
fn emptying_the_trash_asks_first(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let tree = win.tree(cx);
    let b = f.b.clone();
    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&b), cx));
    let project = win.project(cx);
    let in_trash = |cx: &mut TestAppContext| {
        project.read_with(cx, |p, _| p.project().children(&p.project().manifest().trash).len())
    };
    assert_eq!(in_trash(cx), 1);
    tree.update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::EmptyTrash, Vec::new())));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    let (empty, cancel) = cx.update(|cx| (cx.t("tree.empty_trash"), cx.t("common.cancel")));
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert_eq!(in_trash(cx), 1, "Cancel keeps it");

    tree.update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::EmptyTrash, Vec::new())));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&empty);
    cx.run_until_parked();
    assert_eq!(in_trash(cx), 0);
    assert!(project.read_with(cx, |p, _| p.project().item(&f.b).is_none()));
    win.close(cx);
}

#[gpui::test]
fn splitting_in_the_continuous_view_keeps_it(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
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

#[gpui::test]
fn a_title_cannot_cross_documents(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    win.focus_pane(cx, 0);
    let pane = win.pane(cx, 0);
    let editor = pane.read_with(cx, |p, _| p.editor().expect("a view").clone());
    let across = ViewSelection::new(DocPos::new(0, Pos::new(0, 0)), DocPos::new(1, Pos::new(0, 3)));
    editor.update(cx, |e, cx| e.set_selection(across, cx));
    win.press(cx, "ctrl-shift-k");
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);
    win.close(cx);
}

fn set_texts(f: &Fixture, a: &str, b: &str) {
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_text(&f.a, notation::read_document(a), Vec::new());
    p.save_text(&f.b, notation::read_document(b), Vec::new());
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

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

fn replace_all(cx: &mut TestAppContext, win: &Win, pane: &Entity<Pane>, with: &'static str) {
    let input = pane.read_with(cx, |p, _| p.replace_input().expect("the replace field").clone());
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value(with, w, cx)));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.replace_all(w, cx)));
    cx.run_until_parked();
}

#[gpui::test]
fn the_find_bar_goes_through_matches(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬と猫\n猫", "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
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

    win.press(cx, "ctrl-f");
    win.focus_pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.find_open()) && win.editor_focused(cx, 0));
    win.press(cx, "escape");
    assert!(!pane.read_with(cx, |p, _| p.find_open()));

    win.press(cx, "ctrl-f");
    win.press(cx, "enter");
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("猫".to_string()));
    assert_eq!(find_count(cx, &pane), Some((Some(0), 3)));
    win.close(cx);
}

#[gpui::test]
fn replace_all_is_one_undo_step(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と猫\n猫", "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-h");
    win.type_text(cx, "猫");
    replace_all(cx, &win, &pane, "狐");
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

#[gpui::test]
fn formatting_a_whole_document_snapshots_it(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "一\n二", "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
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
    format(cx);
    assert_eq!(auto_snapshots(cx, &win, &f.a).len(), 1);
    win.close(cx);
}

#[gpui::test]
fn first_edit_of_the_day_snapshots_once(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-end");
    win.type_text(cx, "え");
    cx.run_until_parked();
    assert_eq!(auto_snapshots(cx, &win, &f.a).len(), 1, "today's is on disk already");
    win.open_item(cx, &f.b);
    win.focus_pane(cx, 0);
    win.type_text(cx, "お");
    cx.run_until_parked();
    assert_eq!(auto_snapshots(cx, &win, &f.b), [(Some(Reason::Daily), "四五".to_string())]);
    win.close(cx);
}

#[gpui::test]
fn snapshot_limit_setting_applies(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.snapshot_limit = 2));
    cx.run_until_parked();
    let project = win.project(cx);
    for t in ["1", "2", "3"] {
        project.update(cx, |p, cx| p.auto_snapshot(&f.a, &notation::read_document(t), Reason::Replace, cx));
    }
    let kept: Vec<String> = auto_snapshots(cx, &win, &f.a).into_iter().map(|(_, t)| t).collect();
    assert_eq!(kept, ["3", "2"]);
    win.close(cx);
}

#[gpui::test]
fn snapshot_with_title(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn only_the_latest_copy_for_posting_reaches_the_clipboard(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.focus_tree(cx);
    win.press(cx, "up up up down shift-down");
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.a.clone(), f.b.clone()]);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::CopyPlainText), cx));
    tree.update(cx, |t, cx| t.select_only(&f.a, cx));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::CopyKakuyomu), cx));
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert!(copied.contains("一二三") && !copied.contains("四五"), "the later copy of A alone: {copied:?}");
    let texts = notices.read_with(cx, |n, _| n.list().iter().map(|n| n.text.clone()).collect::<Vec<_>>());
    let (kakuyomu, plain) = cx.update(|cx| (cx.t(Profile::Kakuyomu.key()), cx.t(Profile::PlainText.key())));
    assert_eq!(texts.len(), 1, "only the latest copy reports: {texts:?}");
    assert!(texts[0].contains(&kakuyomu) && !texts[0].contains(&plain), "{texts:?}");
}

#[gpui::test]
fn a_copy_for_posting_with_an_unreadable_document_copies_nothing(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    fs::remove_file(text_path(&f, &f.b)).unwrap();
    fs::create_dir(text_path(&f, &f.b)).unwrap();
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    win.focus_tree(cx);
    win.press(cx, "up up up down shift-down");
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::CopyPlainText), cx));
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("before"));
    let shown = notices.read_with(cx, |n, _| n.list().iter().map(|n| (n.error, n.text.clone())).collect::<Vec<_>>());
    assert!(matches!(shown.as_slice(), [(true, text)] if text.contains('B')), "{shown:?}");
}

#[gpui::test]
fn a_notice_stays_while_the_pointer_is_over_the_notices(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    notices.update(cx, |n, cx| {
        n.text("first", cx);
        n.post_with("problems".into(), vec![("a ruby too long".into(), None)], false, true, None, cx);
    });
    let point_at = |cx: &mut TestAppContext, x: f32, y: f32| {
        win.with(cx, |w, cx| {
            frame(w, cx);
            let moved =
                MouseMoveEvent { position: point(px(x), px(y)), pressed_button: None, modifiers: Modifiers::default() };
            w.dispatch_event(moved.to_platform_input(), cx);
            frame(w, cx);
        });
    };
    let shown_after = |cx: &mut TestAppContext, secs: u64| {
        cx.executor().advance_clock(Duration::from_secs(secs));
        cx.run_until_parked();
        win.with(cx, frame);
        notices.read_with(cx, |n, _| n.list().iter().map(|n| n.text.clone()).collect::<Vec<_>>())
    };
    point_at(cx, 1100.0, 736.0);
    assert_eq!(shown_after(cx, 6), ["first", "problems"], "the pointer is on the detail list");
    notices.update(cx, |n, cx| n.text("second", cx));
    assert_eq!(shown_after(cx, 6), ["first", "problems", "second"], "a notice posted under the pointer waits too");
    point_at(cx, 400.0, 400.0);
    assert_eq!(shown_after(cx, 4), ["first", "problems", "second"]);
    assert_eq!(shown_after(cx, 2), ["problems"], "only those that go by themselves go");

    point_at(cx, 1100.0, 736.0);
    notices.update(cx, |n, cx| n.text("third", cx));
    win.press(cx, "right");
    assert_eq!(shown_after(cx, 4), ["problems", "third"]);
    assert_eq!(shown_after(cx, 2), ["problems"], "a key press lets them go");

    point_at(cx, 1100.0, 650.0);
    notices.update(cx, |n, cx| n.text("fourth", cx));
    win.with(cx, frame);
    assert_eq!(shown_after(cx, 6), ["problems"], "a pointer resting where a notice appears does not hold it");

    win.open_item(cx, &f.a);
    cx.run_until_parked();
    point_at(cx, 1100.0, 736.0);
    notices.update(cx, |n, cx| n.text("fifth", cx));
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).unwrap();
    win.with(cx, |w, cx| {
        let bounds = Bounds { origin: point(px(0.0), px(0.0)), size: size(px(1280.0), px(820.0)) };
        ElementInputHandler::new(bounds, editor).replace_text_in_range(None, "雨", w, cx);
        frame(w, cx);
    });
    assert_eq!(shown_after(cx, 6), ["problems"], "text from an input method lets them go");

    notices.update(cx, |n, cx| n.text("sixth", cx));
    win.with(cx, |w, cx| {
        let (position, modifiers, button) = (point(px(1100.0), px(737.0)), Modifiers::default(), MouseButton::Left);
        let dragged = MouseMoveEvent { position, pressed_button: Some(button), modifiers };
        w.dispatch_event(dragged.to_platform_input(), cx);
        w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
        frame(w, cx);
    });
    assert_eq!(shown_after(cx, 6), ["problems"], "a drag across the notices does not hold them");
    win.close(cx);
}

#[gpui::test]
fn snapshot_with_title_from_the_palette(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn replace_all_within_the_selection(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と猫\n猫と猫", "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    pane.update(cx, |p, cx| assert!(p.select_in(&f.a, Pos::new(0, 3)..Pos::new(1, 9), cx)));
    win.press(cx, "ctrl-h");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    assert_eq!(find_count(cx, &pane).map(|c| c.1), Some(4));
    pane.update(cx, |p, cx| p.toggle_within(cx));
    assert_eq!(find_count(cx, &pane).map(|c| c.1), Some(3), "those in the selection only");
    replace_all(cx, &win, &pane, "狐");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "猫と狐\n狐と狐");
    win.close(cx);
}

#[gpui::test]
fn replace_all_across_the_continuous_view(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫一", "猫二");
    let win = open(cx, &f.root);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-f");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    assert_eq!(find_count(cx, &pane), Some((Some(0), 2)));
    win.press(cx, "enter");
    assert_eq!(win.items(cx), [Some(f.b.clone())], "the second match is in B");

    win.press(cx, "ctrl-h");
    replace_all(cx, &win, &pane, "狐");
    let (a, b) = project.read_with(cx, |p, _| (p.open_doc(&f.a).unwrap().clone(), p.open_doc(&f.b).unwrap().clone()));
    assert_eq!((text(cx, &a), text(cx, &b)), ("狐一".to_string(), "狐二".to_string()));

    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("猫一".to_string(), "猫二".to_string()));
    win.close(cx);
}

#[gpui::test]
fn readings_are_found_but_not_replaced(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "｜猫《ねこ》とねこ", "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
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

    let input = pane.read_with(cx, |p, _| p.find_input().expect("the find bar").clone());
    win.focus_input(cx, &input);
    win.type_text(cx, "と");
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("猫と".to_string()));
    win.press(cx, "f3");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 12)));
    win.close(cx);
}

#[gpui::test]
fn project_search_keeps_the_query_with_its_rows(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-f");
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.set_query("一", w, cx)));
    cx.run_until_parked();

    win.with(cx, |w, cx| search.update(cx, |s, cx| {
        s.set_query("四", w, cx);
        assert_eq!(s.results()[0].id, f.a);
        s.step(true, cx);
    }));
    cx.run_until_parked();
    let pane = win.pane(cx, 0);
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)).as_deref(), Some("一"));
    search.read_with(cx, |s, _| {
        assert_eq!(s.results()[0].id, f.b);
        assert_eq!(s.searched().unwrap().text, "四");
    });
    win.close(cx);
}

#[gpui::test]
fn project_search_results_follow_edits(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬と猫");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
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

    win.focus_pane(cx, 0);
    win.type_text(cx, "白い");
    cx.run_until_parked();
    assert_eq!(found(cx), [(f.a.clone(), vec![6..9]), (f.b.clone(), vec![6..9])], "A's match moved");
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-shift-f");
    win.press(cx, "enter");
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 9)), "opened where the match is now");

    let project = win.project(cx);
    project.update(cx, |p, cx| p.command(cx, |s| s.move_to_trash(&[f.b.clone()])).unwrap());
    cx.run_until_parked();
    assert_eq!(found(cx), [(f.a.clone(), vec![6..9])], "B in the trash is not searched");
    win.close(cx);
}

#[gpui::test]
fn the_title_bar_field_searches_or_runs_commands(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬");
    let win = open(cx, &f.root);
    let field = win.ws.read_with(cx, |ws, _| ws.title_search().clone());
    win.focus_input(cx, &field);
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
    let project = win.project(cx);
    let body = |cx: &mut TestAppContext, id: &ItemId| {
        project.read_with(cx, |m, cx| m.current_body(id, cx).unwrap().plain_text())
    };
    assert_eq!(body(cx, &f.a), "猫と犬", "A was left unchecked");
    assert_eq!(body(cx, &f.b), "犬と狐と狐");
    let synopsis = project.read_with(cx, |m, _| m.project().plain_file(&f.b, TextKind::Synopsis).read().unwrap());
    assert_eq!(synopsis, "狐の話");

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
    let project = win.project(cx);
    project.read_with(cx, |p, _| manuscript_titles(p.project()))
}

fn emit(cx: &mut TestAppContext, win: &Win, ev: TreeEvent) {
    let tree = win.tree(cx);
    tree.update(cx, |_, cx| cx.emit(ev));
    cx.run_until_parked();
    win.with(cx, frame);
}

#[gpui::test]
fn duplicate_and_delete_permanently(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.type_text(cx, "甲");
    emit(cx, &win, TreeEvent::Run(TreeCommand::Duplicate, vec![f.a.clone()]));
    let copy_title = cx.update(|cx| cx.t_args("tree.copy_title", &[("title", "A")]));
    assert_eq!(tree_titles(cx, &win), ["A", copy_title.as_str(), "B"]);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let copy = project.read_with(cx, |p, _| p.project().children(&ms)[1].clone());
    let tree = win.tree(cx);
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [copy.clone()], "the copy is selected");
    let body = project.read_with(cx, |p, cx| p.current_body(&copy, cx).unwrap().plain_text());
    assert_eq!(body, "甲一二三", "the open document's text as it is now");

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

#[gpui::test]
fn open_in_a_chosen_pane(cx: &mut TestAppContext) {
    use ruqoku_ui::tree::PaneTarget;
    let (f, win) = start(cx);
    emit(cx, &win, TreeEvent::OpenIn { items: vec![f.b.clone()], target: PaneTarget::New });
    assert_eq!(win.items(cx), [None, Some(f.b.clone())]);
    assert_eq!(win.active(cx), 1);
    emit(cx, &win, TreeEvent::OpenIn { items: vec![f.a.clone()], target: PaneTarget::Existing(0) });
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())]);
    assert_eq!(win.active(cx), 0);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.pane_titles(cx)), ["A", "B"]);

    let both = vec![f.a.clone(), f.b.clone()];
    emit(cx, &win, TreeEvent::OpenIn { items: both.clone(), target: PaneTarget::Existing(1) });
    assert_eq!(win.continuous(cx, 1), both);
    let two = cx.update(|cx| cx.t_args("pane.n_items", &[("n", "2")]));
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.pane_titles(cx)), ["A".to_string(), two]);
    win.close(cx);
}

#[gpui::test]
fn the_filter_narrows_the_tree(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let (folder, rain) = project.update(cx, |p, cx| {
        p.command(cx, |s| {
            let folder = s.create_item(ItemKind::Folder, "章", Place::LastIn(ms.clone())).unwrap();
            let rain = s.create_item(ItemKind::Text, "雨の駅", Place::LastIn(folder.clone())).unwrap();
            (folder, rain)
        })
    });
    let tree = win.tree(cx);
    let rows = |cx: &mut TestAppContext| -> Vec<ItemId> {
        tree.update(cx, |t, cx| t.visible_rows(cx)).into_iter().map(|(id, _)| id).collect()
    };
    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("駅", w, cx)));
    assert_eq!(rows(cx), [ms.clone(), folder, rain]);

    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("", w, cx)));
    let input = tree.read_with(cx, |t, _| t.filter_input().clone());
    win.focus_input(cx, &input);
    win.type_text(cx, "B");
    assert_eq!(rows(cx), [ms.clone(), f.b.clone()]);
    win.press(cx, "down left right enter");
    assert_eq!(win.items(cx), [Some(f.b.clone())], "Down went to the match, Right came back to it, Enter opened it");

    win.focus_input(cx, &input);
    win.press(cx, "escape");
    assert!(!tree.read_with(cx, |t, _| t.filtering()));
    assert!(rows(cx).len() > 3);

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

#[gpui::test]
fn text_files_dropped_on_the_tree_become_documents(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let txt = dir.path().join("第三話.TXT");
    fs::write(&txt, "雨が降る。\n｜駅《えき》\n").unwrap();
    let png = dir.path().join("map.png");
    fs::write(&png, b"not really").unwrap();
    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.import_files(&f.a, DropAt::After, vec![png.clone(), txt], cx));
    cx.run_until_parked();
    win.with(cx, frame);
    assert_eq!(tree_titles(cx, &win), ["A", "第三話", "B"]);
    let project = win.project(cx);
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

#[gpui::test]
fn text_files_are_imported_as_chosen(cx: &mut TestAppContext) {
    use ruqoku_core::import::{Choice, Source, Split};
    let (f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let novel = dir.path().join("連載.txt");
    let text = "前書き\r\n第一話　出会い\r\n\r\n今日（きょう）は晴れ。\r\n\r\n第二話\r\n｜大《・》｜事《・》な話。\r\n";
    let bytes: Vec<u8> = "\u{FEFF}".chars().chain(text.chars()).collect::<String>().encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&novel, bytes).unwrap();
    let png = dir.path().join("map.png");
    fs::write(&png, b"not really").unwrap();
    let tree = win.tree(cx);
    win.focus_tree(cx);
    tree.update(cx, |t, cx| t.select_items(std::slice::from_ref(&f.a), cx));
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
    let project = win.project(cx);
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

    let dialog = open_dialog(cx);
    assert_eq!(dialog.read_with(cx, |d, _| d.choice().clone()), kept);
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.import_dialog().is_none()));
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);

    let png = png.clone();
    win.ws(cx, move |ws, w, cx| ws.open_import(vec![png], None, w, cx));
    assert!(win.ws.read_with(cx, |ws, _| ws.import_dialog().is_none()));
    win.close(cx);
}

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
    win.open_item(cx, &f.a);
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

    fs::write(dir.join("01_B.txt"), "old").unwrap();
    emit(cx, &win, TreeEvent::Run(TreeCommand::Export, vec![f.b.clone()]));
    assert_eq!(dialog(cx).unwrap().read_with(cx, |d, _| d.choice().scope), Scope::Selection);
    assert_eq!(names(cx), ["01_B.txt"]);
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

#[gpui::test]
fn excluding_a_subtree_from_export(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let tree = win.tree(cx);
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

#[gpui::test]
fn labels_statuses_and_keywords_in_project_settings(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let (files, _) = AppFiles::load(config.path().join("settings.toml"), config.path().join("keymap.toml"));
    cx.update(|cx| cx.set_global(files));
    let project = win.project(cx);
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

    let red_field = name_field(cx, ValueKind::Label, &red);
    retype(cx, &red_field, "視点");
    assert_eq!(manifest(cx).label(&red).unwrap().name, "視点");
    let item_label =
        |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().label.clone());
    assert_eq!(item_label(cx), Some(red.clone()));
    let orange_field = name_field(cx, ValueKind::Label, &orange);
    retype(cx, &orange_field, "視点");
    assert_eq!(manifest(cx).label(&orange).unwrap().name, "Orange");
    assert_eq!(text(cx, &orange_field), "Orange");
    let taken = cx.update(|cx| cx.t("tree.error.name_taken"));
    assert_eq!(values.read_with(cx, |v, cx| v.error(cx)), Some(taken));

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

    values.update(cx, |v, cx| v.shift(ValueKind::Label, &red, 1, cx));
    assert_eq!(manifest(cx).labels[1].id, red);
    let added = sw.with(cx, |w, cx| values.update(cx, |v, cx| v.add(ValueKind::Status, w, cx))).unwrap();
    assert_eq!(manifest(cx).status(&added).unwrap().name, "New status");
    sw.with(cx, frame);
    sw.type_text(cx, "保留");
    sw.press(cx, "enter");
    assert_eq!(manifest(cx).status(&added).unwrap().name, "保留");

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

#[gpui::test]
fn panes_go_back_and_forward(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let can = |cx: &mut TestAppContext| pane.read_with(cx, |p, _| (p.can_go_back(), p.can_go_forward()));
    win.open_item(cx, &f.a);
    assert_eq!(can(cx), (false, false), "an empty pane is no place to go back to");
    win.press(cx, "end");
    win.open_item(cx, &f.b);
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

    win.press(cx, "ctrl-1");
    assert_eq!(win.continuous(cx, 0), [f.b.clone()]);
    win.press(cx, "alt-left");
    assert!(win.continuous(cx, 0).is_empty());
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.press(cx, "alt-right");
    assert_eq!(win.continuous(cx, 0), [f.b.clone()]);

    win.press(cx, "alt-left alt-left");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.open_item(cx, &f.b);
    assert_eq!(can(cx), (true, false));

    let project = win.project(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn locked_panes_keep_what_they_show(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-\\");
    assert_eq!(win.active(cx), 1);
    assert!(!win.pane(cx, 1).read_with(cx, |p, _| p.is_locked()));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.is_locked()));

    win.focus_tree(cx);
    emit(cx, &win, TreeEvent::Open { item: f.b.clone(), focus: false });
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())], "B went to the pane not locked");
    assert_eq!(win.active(cx), 0, "which became active");

    win.focus_pane(cx, 1);
    emit(cx, &win, TreeEvent::Open { item: f.a.clone(), focus: true });
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())]);
    assert_eq!(win.active(cx), 1);
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.b.clone())]);
    win.press(cx, "alt-left");

    win.focus_pane(cx, 0);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    win.focus_tree(cx);
    emit(cx, &win, TreeEvent::Open { item: f.a.clone(), focus: false });
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone()), Some(f.a.clone())], "a new pane, as all were locked");
    assert!(!win.pane(cx, 1).read_with(cx, |p, _| p.is_locked()), "a split is not locked");
    win.close(cx);

    let win = open(cx, &f.root);
    let locked: Vec<bool> = win.panes(cx).iter().map(|p| p.read_with(cx, |p, _| p.is_locked())).collect();
    assert_eq!(locked, [true, false, true]);
    win.close(cx);
}

#[gpui::test]
fn previous_and_next_document(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert!(win.editor_focused(cx, 0));
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone())], "B is the last");
    win.press(cx, "alt-pageup");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);

    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.press(cx, "alt-pagedown");
    assert_eq!(win.continuous(cx, 0), [ms.clone()], "the view stays");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.press(cx, "alt-pageup");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn the_title_is_edited_in_the_pane_header(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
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

    edit(cx);
    win.type_text(cx, "yo");
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(title_of(cx), "yo");

    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    assert_eq!(pane.read_with(cx, |p, cx| p.titled_item(cx)), None);
    win.close(cx);
}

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

#[gpui::test]
fn outside_changes_reload_open_documents(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "四");
    flush(cx, &win);
    assert_eq!(win.caret(cx, 0), (0, "一二三四".len()));
    let theirs = "前置き\r\n一二三四\r\n";
    fs::write(text_path(&f, &f.a), theirs).unwrap();
    let meta = f.root.join("items").join(&f.b).join("item.toml");
    fs::write(&meta, fs::read_to_string(&meta).unwrap().replace("title = \"B\"", "title = \"B from git\"")).unwrap();
    outside(cx, &win, &[text_path(&f, &f.a), meta.clone()]);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "前置き\n一二三四");
    assert_eq!(win.caret(cx, 0), (1, "一二三四".len()), "the caret stays on its text");
    assert!(!doc.read_with(cx, |m, _| m.buffer().history().can_undo()), "ED-54");
    let project = win.project(cx);
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.b).unwrap().title.clone()), "B from git");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), theirs, "a reload writes nothing");
    win.type_text(cx, "五");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), "前置き\n一二三四五\n");
    assert!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()).is_empty());
    win.close(cx);
}

#[gpui::test]
fn pending_typing_is_not_reloaded(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn their_metadata_is_taken_on_use_theirs(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let meta = f.root.join("items").join(&f.a).join("item.toml");
    let theirs = fs::read_to_string(&meta).unwrap().replace("title = \"A\"", "title = \"外\"");
    assert!(theirs.contains("外"), "{theirs}");
    fs::write(&meta, &theirs).unwrap();
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn a_composition_is_not_reloaded_under(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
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

#[gpui::test]
fn outside_items_needing_repair_are_reported(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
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
    let project = win.project(cx);
    assert!(project.read_with(cx, |p, _| p.project().item(&orphan).is_some()));
    win.close(cx);
}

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

#[gpui::test]
fn the_shortcut_editor_changes_keys(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("keymap.toml");
    let (files, _) = AppFiles::load(dir.path().join("settings.toml"), file.clone());
    let queue = files.queue.clone();
    cx.update(|cx| cx.set_global(files));
    let f = fixture();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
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

    query(cx, "ペインを右");
    assert_eq!(shown(cx), [split.id]);
    query(cx, "split pane r");
    assert_eq!(shown(cx), [split.id]);
    query(cx, "");

    record(cx, Recording::Add(row(split)));
    sw.press(cx, "escape");
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None);
    assert!(!closed.get(), "Esc went to the recording, not to the page");
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    record(cx, Recording::Add(row(split)));
    sw.press(cx, "f7");
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f7"]);
    in_project(cx);
    win.press(cx, "f7");
    assert_eq!(win.panes(cx).len(), 2);

    in_settings(cx);
    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f7");
    assert_eq!(editor.read_with(cx, |e, _| e.conflict().map(|c| c.rivals.clone())), Some(vec![row(split)]));
    editor.update(cx, |e, cx| e.cancel(cx));
    assert_eq!(keys_of(cx, close), ["ctrl-w"]);
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f7"]);
    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f7");
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    assert_eq!(keys_of(cx, close), ["ctrl-w", "f7"]);
    in_project(cx);
    win.press(cx, "f7");
    assert_eq!(win.panes(cx).len(), 1);

    queue.flush(Duration::from_secs(5)).unwrap();
    let (saved, problem) = Overrides::load_from(&file);
    assert!(problem.is_none());
    let k = Keymap::new(cx.update(|cx| keymap::platform(cx)), &saved);
    let saved_keys = |c| k.keys_of(c, Scope::Workspace).iter().map(Keys::to_string).collect::<Vec<_>>();
    assert_eq!(
        (saved_keys(split), saved_keys(close)),
        (vec!["ctrl-\\".to_string()], vec!["ctrl-w".into(), "f7".into()])
    );

    in_settings(cx);
    record(cx, Recording::Search);
    sw.press(cx, "ctrl-r");
    assert_eq!(shown(cx), ["rq_editor::Ruby"]);
    editor.update(cx, |e, cx| e.clear_search_keys(cx));
    assert!(shown(cx).len() > 100);

    record(cx, Recording::Add(row(split)));
    let input = editor.read_with(cx, |e, _| e.query().clone());
    sw.focus_input(cx, &input);
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None);
    sw.type_text(cx, "z");
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "z");
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    query(cx, "");

    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f7");
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None);
    assert_eq!(keys_of(cx, close), ["ctrl-w", "f7"]);
    assert!(editor.read_with(cx, |e, _| e.conflict().is_none()));

    record(cx, Recording::Add(row(split)));
    sw.press(cx, "ctrl-w");
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!(
        (keys_of(cx, split), keys_of(cx, close)),
        (vec!["ctrl-\\".to_string(), "ctrl-w".into()], vec!["f7".into()])
    );
    editor.update(cx, |e, cx| e.reset(row(close), cx));
    let conflict = editor.read_with(cx, |e, _| e.conflict().map(|c| (c.row, c.rivals.clone())));
    assert_eq!(conflict, Some((row(close), vec![row(split)])), "shown under the row whose reset was clicked");
    assert_eq!(keys_of(cx, close), ["f7"], "nothing changes before the choice");
    editor.update(cx, |e, cx| e.cancel(cx));
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "ctrl-w"]);
    editor.update(cx, |e, cx| e.reset(row(close), cx));
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!((keys_of(cx, split), keys_of(cx, close)), (vec!["ctrl-\\".to_string()], vec!["ctrl-w".into()]));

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

#[gpui::test]
fn an_unreadable_keymap_is_kept(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("keymap.toml");
    let (files, _) = AppFiles::load(dir.path().join("settings.toml"), file.clone());
    let queue = files.queue.clone();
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

#[gpui::test]
fn an_unreadable_settings_file_is_kept(cx: &mut TestAppContext) {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("settings.toml");
    let broken = "language = \"ja\"\ntheme = [";
    std::fs::write(&file, broken).unwrap();
    let (files, settings) = AppFiles::load(file.clone(), dir.path().join("keymap.toml"));
    let queue = files.queue.clone();
    cx.update(|cx| {
        install(settings, cx);
        cx.set_global(files);
    });
    let before = cx.update(|cx| cx.lang());
    cx.update(toggle_language);
    assert_ne!(cx.update(|cx| cx.lang()), before, "the change applies");
    queue.flush(Duration::from_secs(5)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

fn stored_names(p: &Project) -> Vec<String> {
    let m = p.manifest();
    let mut names: Vec<String> =
        [&m.manuscript, &m.research, &m.trash].iter().map(|id| p.item(id).unwrap().title.clone()).collect();
    names.extend([m.label_title.clone(), m.status_title.clone()]);
    names.extend(m.labels.iter().map(|l| l.name.clone()));
    names.extend(m.statuses.iter().map(|s| s.name.clone()));
    names
}

#[gpui::test]
fn switching_language_takes_effect_at_once(cx: &mut TestAppContext) {
    let dir = tempfile::TempDir::new().unwrap();
    let settings = dir.path().join("config").join("settings.toml");
    cx.update(|cx| {
        install(AppSettings { language: Some(Lang::En), ..AppSettings::default() }, cx);
        let keymap_file = dir.path().join("config").join("keymap.toml");
        cx.set_global(AppFiles::load(settings.clone(), keymap_file).0);
    });

    let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
    let untitled = {
        let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let id = p.create_item(ItemKind::Text, "", Place::LastIn(ms)).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        id
    };
    let english = stored_names(&Project::open_unlocked(&root, Lang::En).unwrap());
    let win = open(cx, &root);
    win.open_item(cx, &untitled);
    let doc = win.ws.read_with(cx, |ws, cx| ws.project().read(cx).open_doc(&untitled).unwrap().clone());
    let title = |cx: &mut TestAppContext| doc.read_with(cx, |m, _| m.title().to_string());
    let lang = |cx: &mut TestAppContext| cx.update(|cx| cx.lang());
    let hints = |cx: &mut TestAppContext| {
        win.ws.read_with(cx, |ws, cx| {
            let search = ws.title_search().read(cx).presentation().placeholder().to_string();
            let synopsis = ws.inspector().read(cx).synopsis_input().read(cx).presentation().placeholder().to_string();
            [search, synopsis]
        })
    };
    let hints_in = |lang: Lang| [lang.t("search.title_hint"), lang.t("inspector.synopsis_hint")];
    assert_eq!(title(cx), Lang::En.t("item.untitled"));
    assert_eq!(hints(cx), hints_in(Lang::En));

    cx.update(toggle_language);
    assert_eq!(lang(cx), Lang::Ja);
    assert_eq!(title(cx), Lang::Ja.t("item.untitled"));
    assert_eq!(hints(cx), hints_in(Lang::Ja));
    win.with(cx, frame);
    assert_eq!(cx.read_global::<EditorConfig, _>(|c, _| c.settings().language), Some(Lang::Ja));
    cx.read_global::<AppFiles, _>(|f, _| f.queue.clone()).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(AppSettings::load_from(&settings).0.language, Some(Lang::Ja));
    assert_eq!(win.ws.read_with(cx, |ws, cx| stored_names(ws.project().read(cx).project())), english);

    cx.update(toggle_language);
    assert_eq!(lang(cx), Lang::En);
    assert_eq!(title(cx), Lang::En.t("item.untitled"));
    assert_eq!(hints(cx), hints_in(Lang::En));
    cx.read_global::<AppFiles, _>(|f, _| f.queue.clone()).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(AppSettings::load_from(&settings).0.language, Some(Lang::En));
    win.close(cx);
}
