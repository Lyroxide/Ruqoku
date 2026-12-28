use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, Context, ElementInputHandler, Entity, Focusable,
    InputEvent, InputHandler, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, TestAppContext, Window, WindowBounds, point, px, size,
};

use gpui_kit::component::input::InputState;
use ruqoku_core::buffer::TextLock;
use ruqoku_core::cards::CardArrangement;
use ruqoku_core::comments::Comment;
use ruqoku_core::compare::MarkKind;
use ruqoku_core::doc::{Pos, SpanKind};
use ruqoku_core::export::Profile;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{Keymap, Keys, Overrides, Scope, command};
use ruqoku_core::layout::MAX_PANES;
use ruqoku_core::notation;
use ruqoku_core::project::{
    Alias, CardPos, CustomFieldType, CustomNumber, CustomValue, DocumentTarget, DropAt, ItemId, ItemKind, MetaChange,
    PageNames, Place, Project, Reason, SnapshotId, SnapshotInfo, SnapshotKind, Template, TextKind, ValueKind,
    WritingMode,
};
use ruqoku_core::search::{Matcher, Query, QueryOptions};
use ruqoku_core::settings::{AppSettings, TreeBadge, TreeLabel};
use ruqoku_core::workspace::{ComparePresentation, InspectorTab, ViewKind, WindowState, WorkspaceState};
use ruqoku_editor::keymap::{self, ActiveKeymap};
use ruqoku_editor::view::{DocPos, ViewSelection};
use ruqoku_editor::{DocModel, EditorConfig, EditorEvent, EditorView, FindQuery, ScrollPos, Translate};
use ruqoku_text::FontRegistry;
use ruqoku_ui::app::set_language;
use ruqoku_ui::compare_view::{CompareView, Versions};
use ruqoku_ui::diff_view::{DiffView, Side};
use ruqoku_ui::finder::FinderKind;
use ruqoku_ui::notices::{Jump, NoticeAction, NoticeEvent, NoticeKind};
use ruqoku_ui::pane::{Pane, PaneEvent};
use ruqoku_ui::placement;
use ruqoku_ui::project::ProjectModel;
use ruqoku_ui::search::SidebarTab;
use ruqoku_ui::settings_page::{AppFiles, Category, SettingsEvent, SettingsPage};
use ruqoku_ui::shortcuts::{Recording, Row};
use ruqoku_ui::tree::{PaneTarget, TreeCommand, TreeEvent, TreeView};
use ruqoku_ui::web_view::{Pictures, WebView, follow_link};
use ruqoku_ui::widgets::{Confirm, confirm};
use ruqoku_ui::workspace::Workspace;

#[path = "shell/band.rs"]
mod band;
#[path = "shell/boards.rs"]
mod boards;
#[path = "shell/cover.rs"]
mod cover;
#[path = "shell/details.rs"]
mod details;
#[path = "shell/dialogs.rs"]
mod dialogs;
#[path = "shell/heads.rs"]
mod heads;
#[path = "shell/history.rs"]
mod history;
#[path = "shell/outside.rs"]
mod outside;
#[path = "shell/panels.rs"]
mod panels;
#[path = "shell/proofread.rs"]
mod proofread;
#[path = "shell/settings.rs"]
mod settings;
#[path = "shell/spine.rs"]
mod spine;
#[path = "shell/thread.rs"]
mod thread;
#[path = "shell/toolbar.rs"]
mod toolbar;
#[path = "shell/viewers.rs"]
mod viewers;

const SPINE: f32 = 62.0;

// GPUI requires static debug selectors, including those with generated IDs.
fn selector(kind: &str, id: impl std::fmt::Display) -> &'static str {
    format!("{kind}-{id}").leak()
}

fn setup(cx: &mut TestAppContext) {
    cx.update(|cx| install(AppSettings::default(), cx));
}

fn install(settings: AppSettings, cx: &mut App) {
    gpui_kit::init(cx);
    ruqoku_ui::app::install_interface_font(cx);
    let fonts = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts"));
    cx.set_global(EditorConfig::new(settings, Arc::new(FontRegistry::new(fonts))));
    keymap::install_defaults(cx);
}

#[gpui_kit::test]
fn interface_colours_read_at_aa_contrast(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    use ruqoku_core::settings::{Accent, ThemeChoice};
    use ruqoku_ui::theme::{chrome, contrast, over};
    setup(cx);
    cx.update(|cx| {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
            for accent in std::iter::once(None).chain(Accent::ALL.map(Some)) {
                cx.global_mut::<EditorConfig>().update_settings(|s| {
                    s.theme = theme;
                    s.accent = accent;
                });
                ruqoku_ui::theme::apply(None, cx);
                let c = chrome(cx);
                let t = cx.theme();
                let current = c.reading_highlight(0..1, true);
                let other = c.reading_highlight(1..2, false);
                for mark in [&current, &other] {
                    let fill = mark.background();
                    assert_eq!(fill.a, 1.0);
                    let ratio = contrast(mark.foreground().unwrap(), fill);
                    assert!(ratio >= 7.0, "{theme:?}: text on {mark:?} is {ratio:.2}:1");
                }
                assert!(contrast(current.background(), other.background()) >= 3.0, "{theme:?}: current vs other");
                assert!(contrast(current.background(), c.bg) >= 3.0, "{theme:?}: current vs page");
                assert_eq!(c.reading_style().selection(), t.selection);
                assert!(contrast(c.fg, t.selection) >= 6.0, "{accent:?}: text on selection");
                for ground in [c.bg, c.sidebar, c.raised, t.popover] {
                    let apart = contrast(t.selection, ground);
                    assert!(apart >= 1.4, "{accent:?}: a selection is {apart:.2}:1 from {ground:?}");
                }
                // A hover is a film in the dark theme, so it is judged as
                // it is seen: over the page and over a menu.
                let grounds = [
                    ("page", c.bg),
                    ("memo", c.raised),
                    ("sidebar", c.sidebar),
                    ("hover", over(c.hover, c.bg)),
                    ("hover in a menu", over(c.hover, t.popover)),
                    ("popover", t.popover),
                ];
                let inks = [
                    ("text", c.fg),
                    ("muted", c.muted),
                    ("accent text", c.accent_text),
                    ("ring", t.ring),
                    ("success", c.success),
                    ("danger", c.danger),
                    ("warning", c.warning),
                ];
                for (ground, g) in grounds {
                    for (ink, i) in inks {
                        let r = contrast(i, g);
                        assert!(r >= 4.5, "{theme:?} {accent:?}: {ink} on {ground} is {r:.2}:1");
                    }
                }
                let r = contrast(t.button_primary_foreground, t.button_primary);
                assert!(r >= 4.5, "{theme:?} {accent:?}: a primary button's label is {r:.2}:1");
            }
        }
    });
}

#[gpui_kit::test]
fn a_switch_that_is_off_is_pale_and_one_that_is_on_takes_the_dye(cx: &mut TestAppContext) {
    use ruqoku_core::settings::{Accent, ThemeChoice};
    use ruqoku_ui::theme::{chrome, over};
    use ruqoku_ui::widgets::switch_inks;
    let chroma = |c: gpui_kit::Hsla| {
        let c = c.to_rgb();
        c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b)
    };
    setup(cx);
    cx.update(|cx| {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
            for accent in std::iter::once(None).chain(Accent::ALL.map(Some)) {
                cx.global_mut::<EditorConfig>().update_settings(|s| {
                    s.theme = theme;
                    s.accent = accent;
                });
                ruqoku_ui::theme::apply(None, cx);
                let c = chrome(cx);
                let (off, on) = (over(switch_inks(false, &c).0, c.bg), switch_inks(true, &c).0);
                assert!(chroma(off) < 0.2, "{theme:?} {accent:?}: an off switch is pale, not {off:?}");
                assert!(chroma(on) > 0.3, "{theme:?} {accent:?}: an on switch takes the dye, not {on:?}");
            }
        }
    });
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    a: ItemId,
    b: ItemId,
}

fn fixture() -> Fixture {
    fixture_texts("一二三", "四五")
}

fn fixture_texts(first: &str, second: &str) -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
    let ms = p.manifest().manuscript.clone();
    let a = p.create_item(ItemKind::Text, "A", Place::LastIn(ms.clone())).unwrap();
    let b = p.create_item(ItemKind::Text, "B", Place::LastIn(ms)).unwrap();
    p.save_text(&a, notation::read_document(first), Vec::new());
    p.save_text(&b, notation::read_document(second), Vec::new());
    p.queue().flush(Duration::from_secs(5)).unwrap();
    Fixture { _dir: dir, root, a, b }
}

fn frame(window: &mut Window, cx: &mut App) {
    window.refresh();
    window.draw(cx).clear(cx);
}

fn left_down(w: &mut Window, cx: &mut App, position: Point<Pixels>, click_count: usize) {
    let event = MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count,
        first_mouse: false,
    };
    w.dispatch_event(event.to_platform_input(), cx);
    frame(w, cx);
}

fn drag_to(w: &mut Window, cx: &mut App, position: Point<Pixels>) {
    let event = MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() };
    w.dispatch_event(event.to_platform_input(), cx);
    frame(w, cx);
}

fn left_up(w: &mut Window, cx: &mut App, position: Point<Pixels>, click_count: usize) {
    let event = MouseUpEvent { button: MouseButton::Left, position, modifiers: Modifiers::default(), click_count };
    w.dispatch_event(event.to_platform_input(), cx);
    frame(w, cx);
}

struct Win {
    window: AnyWindowHandle,
    ws: Entity<Workspace>,
}

fn open(cx: &mut TestAppContext, root: &Path) -> Win {
    open_sized(cx, root, size(px(1280.0), px(820.0)))
}

fn open_sized(cx: &mut TestAppContext, root: &Path, window_size: gpui_kit::Size<gpui_kit::Pixels>) -> Win {
    let project = Project::open_unlocked(root, Lang::En).unwrap();
    if !project.workspace_path().exists() {
        let state = WorkspaceState { tree_visible: true, inspector_visible: true, ..WorkspaceState::default() };
        project.save_workspace_state(&state);
        project.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let handle = cx.open_window(window_size, move |window, cx| Workspace::new(project, window, cx));
    let ws = handle.update(cx, |_, _, cx| cx.entity()).unwrap();
    let win = Win { window: handle.into(), ws };
    // Focus events reach views only in the active window.
    win.with(cx, |w, _| w.activate_window());
    win.redraw(cx);
    win
}

fn fixture_with(cx: &mut TestAppContext, a: &str, b: &str) -> Fixture {
    setup(cx);
    fixture_texts(a, b)
}

fn keep_settings_in(cx: &mut TestAppContext, dir: &Path) {
    let (files, _) = AppFiles::load(dir.join("settings.toml"), dir.join("keymap.toml"));
    cx.update(|cx| cx.set_global(files));
}

fn story(cx: &mut TestAppContext, a: &str, b: &str) -> (Fixture, Win) {
    let f = fixture_with(cx, a, b);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    (f, win)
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
        self.redraw(cx);
        r
    }

    fn redraw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        self.with(cx, frame);
    }

    fn dispatch(&self, cx: &mut TestAppContext, action: impl gpui_kit::Action) {
        self.with(cx, |w, cx| {
            w.dispatch_action(Box::new(action), cx);
            frame(w, cx);
        });
    }

    fn dispatch_in(&self, cx: &mut TestAppContext, pane: &Entity<Pane>, action: impl gpui_kit::Action) {
        self.with(cx, |w, cx| {
            pane.update(cx, |p, cx| p.focus(w, cx));
            w.dispatch_action(Box::new(action), cx);
            frame(w, cx);
        });
    }

    fn resize(&self, cx: &mut TestAppContext, width: f32, height: f32) {
        cx.simulate_window_resize(self.window, size(px(width), px(height)));
        self.settle(cx);
    }

    fn dispatch_and_settle(&self, cx: &mut TestAppContext, action: impl gpui_kit::Action) {
        self.with(cx, |w, cx| w.dispatch_action(Box::new(action), cx));
        self.settle(cx);
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        for k in keys.split(' ') {
            press_in(cx, self.window, k);
            self.with(cx, frame);
        }
    }

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        type_in(cx, self.window, text);
    }

    fn drag(&self, cx: &mut TestAppContext, x: f32, to: &[f32]) {
        self.drag_from(cx, point(px(x), px(400.0)), to, 0.0);
    }

    fn drag_from(&self, cx: &mut TestAppContext, start: gpui_kit::Point<gpui_kit::Pixels>, to: &[f32], wheel: f32) {
        let y = px(400.0);
        let end = to.last().copied().unwrap_or(start.x.as_f32());
        self.with(cx, |w, cx| {
            left_down(w, cx, start, 1);
            for &x in to {
                drag_to(w, cx, point(px(x), y));
            }
            let position = point(px(end), y);
            if wheel != 0.0 {
                w.dispatch_event(
                    gpui_kit::ScrollEvent {
                        position,
                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(wheel))),
                        touch_phase: gpui_kit::TouchPhase::Moved,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                frame(w, cx);
            }
            left_up(w, cx, position, 1);
        });
    }

    fn double_click(&self, cx: &mut TestAppContext, x: f32) {
        let position = point(px(x), px(400.0));
        self.with(cx, |w, cx| {
            for click_count in [1, 2] {
                left_down(w, cx, position, click_count);
                left_up(w, cx, position, click_count);
            }
        });
    }

    fn show_root(&self, cx: &mut TestAppContext, id: &ItemId) {
        self.click_on(cx, selector("spine", id));
    }

    fn open_menu(&self, cx: &mut TestAppContext, index: usize) {
        self.click_on(cx, "app-menu");
        self.press(cx, &"down ".repeat(index + 1).trim_end().to_string());
        self.press(cx, "right");
    }

    fn tree_width(&self, cx: &mut TestAppContext) -> f32 {
        self.ws.read_with(cx, |ws, _| ws.tree_width())
    }

    fn panes(&self, cx: &mut TestAppContext) -> Vec<Entity<Pane>> {
        self.ws.read_with(cx, |ws, _| ws.panes())
    }

    fn detached(&self, cx: &mut TestAppContext) -> Vec<(AnyWindowHandle, Entity<Pane>)> {
        self.ws.read_with(cx, |ws, cx| ws.detached_panes(cx))
    }

    fn open_window(&self, cx: &mut TestAppContext, id: &ItemId) -> (AnyWindowHandle, Entity<Pane>) {
        emit(cx, self, TreeEvent::OpenIn { items: vec![id.clone()], target: PaneTarget::NewWindow });
        self.detached(cx).pop().expect("a detached pane")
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

    fn select(&self, cx: &mut TestAppContext, i: usize, range: std::ops::Range<Pos>) {
        let editor = self.pane(cx, i).read_with(cx, |p, _| p.editor().cloned().unwrap());
        self.with(cx, |w, cx| {
            editor.update(cx, |e, cx| e.select_range(0, range, cx));
            frame(w, cx);
        });
    }

    fn focus_input(&self, cx: &mut TestAppContext, input: &Entity<impl Focusable>) {
        self.with(cx, |w, cx| {
            input.read(cx).focus_handle(cx).focus(w, cx);
            frame(w, cx);
        });
    }

    fn commit(&self, cx: &mut TestAppContext, input: &Entity<InputState>, text: &'static str) {
        self.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value(text, w, cx)));
        self.focus_input(cx, input);
        self.press(cx, "enter");
    }

    fn select_all_in(&self, cx: &mut TestAppContext, input: &Entity<InputState>) {
        self.with(cx, |w, cx| {
            input.update(cx, |s, cx| {
                s.focus(w, cx);
                s.select_all(w, cx);
            });
            frame(w, cx);
        });
    }

    fn retype(&self, cx: &mut TestAppContext, input: &Entity<InputState>, typed: &str) {
        self.select_all_in(cx, input);
        self.type_text(cx, typed);
        self.press(cx, "enter");
    }

    fn open_export(&self, cx: &mut TestAppContext) -> Entity<ruqoku_ui::export_dialog::ExportDialog> {
        self.press(cx, "secondary-shift-e");
        self.settle(cx);
        self.ws.read_with(cx, |ws, _| ws.export_dialog().cloned().expect("export dialog open"))
    }

    fn manual_snapshot(&self, cx: &mut TestAppContext, id: &ItemId, text: &str, title: &str) -> SnapshotInfo {
        self.project(cx).read_with(cx, |m, _| {
            m.project().take_snapshot(id, &notation::read_document(text), SnapshotKind::Manual, title, None)
        })
    }

    fn written(&self, cx: &mut TestAppContext, id: &ItemId) -> String {
        let doc = self.project(cx).read_with(cx, |m, cx| m.current_body(id, cx)).unwrap();
        notation::write_document(&doc).trim_end().to_string()
    }

    fn manual_collection(
        &self,
        cx: &mut TestAppContext,
        name: &str,
        color: Option<String>,
        items: Vec<ItemId>,
    ) -> String {
        use ruqoku_core::collections::CollectionKind;
        self.project(cx)
            .update(cx, |m, cx| m.create_collection(name, color, CollectionKind::Manual { items }, cx))
            .unwrap()
    }

    fn open_collection_cards(
        &self,
        cx: &mut TestAppContext,
        pane: &Entity<Pane>,
        collection: ruqoku_core::collections::CollectionRef,
        arrangement: CardArrangement,
    ) {
        self.with(cx, |w, cx| {
            pane.update(cx, |p, cx| {
                p.open_collection(collection, ViewKind::Cards, w, cx);
                p.set_cards_arrangement(arrangement, cx);
            });
            frame(w, cx);
        });
    }

    fn show_cards(
        &self,
        cx: &mut TestAppContext,
        folder: &ItemId,
        arrangement: Option<CardArrangement>,
    ) -> Entity<ruqoku_ui::cards::CardsView> {
        let pane = self.pane(cx, 0);
        self.with(cx, |w, cx| {
            pane.update(cx, |p, cx| {
                p.open_cards(vec![folder.clone()], w, cx);
                if let Some(arrangement) = arrangement {
                    p.set_cards_arrangement(arrangement, cx);
                }
                p.focus(w, cx);
            });
            frame(w, cx);
        });
        pane.read_with(cx, |p, _| p.cards().cloned()).expect("the cards")
    }

    fn show_outline(&self, cx: &mut TestAppContext, folder: &ItemId) -> Entity<ruqoku_ui::outline::OutlineView> {
        let pane = self.pane(cx, 0);
        self.with(cx, |w, cx| {
            pane.update(cx, |p, cx| {
                p.open_outline(vec![folder.clone()], w, cx);
                p.focus(w, cx);
            });
            frame(w, cx);
        });
        pane.read_with(cx, |p, _| p.outline().cloned()).expect("the outline")
    }

    fn open_item(&self, cx: &mut TestAppContext, id: &ItemId) {
        self.ws(cx, |ws, w, cx| ws.open_in(0, id, true, w, cx));
    }

    fn choose_finder(&self, cx: &mut TestAppContext, kind: FinderKind, query: &str) {
        if kind == FinderKind::Commands {
            self.press(cx, "secondary-shift-p");
        }
        let finder = self.ws.read_with(cx, |ws, _| ws.finder().expect("a chooser").clone());
        self.with(cx, |w, cx| {
            finder.update(cx, |f, cx| {
                assert_eq!(f.kind(), kind);
                f.set_query(query, w, cx);
            })
        });
        self.press(cx, "enter");
    }

    fn project(&self, cx: &mut TestAppContext) -> Entity<ProjectModel> {
        self.ws.read_with(cx, |ws, _| ws.project().clone())
    }

    fn tree(&self, cx: &mut TestAppContext) -> Entity<TreeView> {
        self.ws.read_with(cx, |ws, _| ws.tree().clone())
    }

    fn title_of(&self, cx: &mut TestAppContext, id: &ItemId) -> String {
        self.project(cx).read_with(cx, |m, _| m.project().item(id).unwrap().title.clone())
    }

    fn custom_value(&self, cx: &mut TestAppContext, id: &ItemId, field: &str) -> Option<CustomValue> {
        self.project(cx).read_with(cx, |m, _| {
            let p = m.project();
            p.item(id).unwrap().custom_value(p.manifest().custom_field(field).unwrap())
        })
    }

    fn add_item(&self, cx: &mut TestAppContext, kind: ItemKind, title: &str, parent: &ItemId) -> ItemId {
        self.project(cx)
            .update(cx, |m, cx| m.command(cx, |p| p.create_item(kind, title, Place::LastIn(parent.clone()))))
            .unwrap()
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
        pane.read_with(cx, |p, _| if p.is_continuous() { p.subject() } else { Vec::new() })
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
fn tree_menu_opens_a_detached_reference_without_replacing_the_draft(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.tree(cx).update(cx, |t, cx| t.select_and_show(&f.b, cx));
    win.focus_tree(cx);
    win.press(cx, "shift-f10 down right");
    win.settle(cx);
    // Right has already selected Pane 1.
    win.choose_from_menu(cx, &["New pane", "New window"]);
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a)]);
    let (_, pane) = win.detached(cx).pop().unwrap();
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(f.b));
    win.close(cx);
}

#[gpui::test]
fn a_detached_project_search_does_not_take_the_main_window_selection(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let main = win.pane(cx, 0);
    main.update(cx, |p, cx| assert!(p.select_in(&f.a, Pos::new(0, 3)..Pos::new(0, 6), cx)));
    win.press(cx, "secondary-f");
    let (other, _) = win.open_window(cx, &f.b);
    press_in(cx, other, "secondary-shift-f");
    win.settle(cx);
    win.ws.read_with(cx, |ws, cx| {
        assert!(ws.search().read(cx).query_input().read(cx).value().is_empty());
        assert!(main.read(cx).find_open());
    });
    press_in(cx, other, "secondary-w");
    win.close(cx);
}

#[gpui::test]
fn detached_panes_share_edits_but_not_navigation_find_or_zoom(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.focus_tree(cx);
    win.press(cx, "down down enter end");
    let doc = win.doc(cx, 0);
    let (other, pane) = win.open_window(cx, &f.a);
    let press = |cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str| {
        cx.update_window(window, |_, w, _| w.activate_window()).unwrap();
        cx.run_until_parked();
        let active = cx.update(|cx| cx.active_window().unwrap());
        assert_eq!(active, window);
        press_in(cx, active, keys);
    };
    press(cx, other, "home delete secondary-=");
    assert_eq!(text(cx, &doc), "二三");
    assert_eq!(win.caret(cx, 0), (0, "二三".len()));
    assert_eq!(win.pane(cx, 0).read_with(cx, |p, cx| p.state(cx).zoom), 1.0);
    pane.read_with(cx, |p, cx| {
        let ed = p.editor().unwrap().read(cx);
        assert_eq!(ed.source(0), &doc);
        assert_eq!(ed.selection().head.pos.off, 0);
        assert!(ed.zoom() > 1.0);
    });
    press(cx, other, "secondary-f");
    assert!(pane.read_with(cx, |p, _| p.find_open()));
    assert!(!win.pane(cx, 0).read_with(cx, |p, _| p.find_open()));
    press(cx, other, "escape");

    press(cx, win.window, "secondary-z");
    assert_eq!(text(cx, &doc), "一二三");
    win.focus_tree(cx);
    win.press(cx, "down enter");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    let next = win.doc(cx, 0);
    press(cx, other, "end backspace");
    assert_eq!(text(cx, &doc), "一二");
    assert_eq!(text(cx, &next), "四五");
    press(cx, other, "secondary-w");
    assert!(win.detached(cx).is_empty());
    assert_eq!(cx.update(|cx| cx.windows()), [win.window]);
    win.close(cx);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap().trim_end(), "一二");
}

#[gpui::test]
fn detached_board_can_open_a_selection_in_the_main_window_and_return(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{ReturnPaneToMain, ViewCards, ViewOutline};

    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let ms = win.manuscript(cx);
    let (child, pane) = win.open_window(cx, &ms);
    let dispatch = |cx: &mut TestAppContext, action: Box<dyn gpui::Action>| {
        child.update(cx, |_, w, cx| {
            frame(w, cx);
            w.dispatch_action(action, cx);
        }).unwrap();
        cx.run_until_parked();
    };
    dispatch(cx, Box::new(ViewCards));
    let cards = pane.read_with(cx, |p, _| p.cards().unwrap().clone());
    cards.update(cx, |v, cx| v.select_only(&f.b, cx));
    assert_eq!(win.items(cx), [Some(f.a)]);
    pane.update(cx, |p, cx| p.set_open_in_other(true, cx));
    cx.run_until_parked();
    assert_eq!(win.items(cx), [Some(f.b)]);
    assert!(child.update(cx, |_, w, cx| pane.read(cx).pane_focused(w, cx)).unwrap());
    dispatch(cx, Box::new(ViewOutline));
    dispatch(cx, Box::new(ReturnPaneToMain));
    assert!(win.detached(cx).is_empty());
    let board = win.pane(cx, 1);
    assert_eq!(board.read_with(cx, |p, _| p.subject_view()), Some((ms, ViewKind::Outline)));
    assert!(board.read_with(cx, |p, _| p.open_in_other()));
    win.close(cx);
}

#[gpui::test]
fn detached_edits_still_save_after_the_hidden_document_cache_fills(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let (child, _) = win.open_window(cx, &f.a);
    win.open_item(cx, &f.b);
    let ms = win.manuscript(cx);
    let project = win.project(cx);
    for n in 1..=9 {
        let id = win.add_item(cx, ItemKind::Text, &format!("C{n}"), &ms);
        win.open_item(cx, &id);
    }
    press_in(cx, child, "end backspace");
    assert_eq!(text(cx, &doc), "一二");
    let path = text_path(&f, &f.a);
    let queued = project.read_with(cx, |m, _| m.queue().pending_bytes(&path));
    let bytes = queued.unwrap_or_else(|| fs::read(&path).unwrap());
    assert_eq!(std::str::from_utf8(&bytes).unwrap().trim_end(), "一二", "autosave without a manual save");
    press_in(cx, child, "secondary-s");
    assert_eq!(fs::read_to_string(path).unwrap().trim_end(), "一二");
    win.open_item(cx, &f.a);
    assert_eq!(win.doc(cx, 0), doc, "reopening must reuse the live buffer");
    win.press(cx, "secondary-z");
    assert_eq!(text(cx, &doc), "一二三");
    win.close(cx);
    assert!(cx.update(|cx| cx.windows().is_empty()), "no orphaned native window");
}

#[gpui::test]
fn detached_composition_joins_the_project_flush_once(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let (f, win) = start(cx);
    win.open_item(cx, &f.b);
    let (child, pane) = win.open_window(cx, &f.a);
    let editor = pane.read_with(cx, |p, _| p.editor().unwrap().clone());
    let compose = |cx: &mut TestAppContext, s: &str| {
        child.update(cx, |_, w, cx| {
            editor.update(cx, |e, cx| e.replace_and_mark_text_in_range(None, s, None, w, cx));
        }).unwrap();
        assert!(editor.read_with(cx, |e, _| e.is_composing()));
    };
    compose(cx, "あ");
    win.press(cx, "secondary-s");
    assert!(!editor.read_with(cx, |e, _| e.is_composing()));
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap().trim_end(), "あ一二三");
    compose(cx, "い");
    win.close(cx);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap().trim_end(), "あい一二三");
    assert_eq!(fs::read_to_string(text_path(&f, &f.b)).unwrap().trim_end(), "四五");
}

#[gpui::test]
fn detached_move_restore_and_return_keep_the_view_and_one_owner(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end secondary-=");
    win.choose_finder(cx, FinderKind::Commands, "Move pane to new window");
    assert_eq!(win.items(cx), [None]);
    let (child, pane) = win.detached(cx).pop().unwrap();
    assert_eq!(pane.read_with(cx, |p, cx| p.caret(cx).unwrap().1.off), 9);
    press_in(cx, child, "left secondary-shift-t");
    cx.simulate_window_resize(child, size(px(500.0), px(720.0)));
    cx.run_until_parked();
    win.close(cx);
    assert!(cx.update(|cx| cx.windows().is_empty()));
    let saved = WorkspaceState::load(&WorkspaceState::path_in(&f.root));
    let bounds = saved.detached[0].bounds.unwrap();
    assert_eq!((bounds.width, bounds.height), (500.0, 720.0));

    let win = open(cx, &f.root);
    let (child, pane) = win.detached(cx).pop().unwrap();
    let expected = pane.read_with(cx, |p, cx| p.state(cx));
    assert_eq!(expected.item.as_ref(), Some(&f.a));
    assert_eq!(expected.carets[&f.a].off, 6);
    assert!(expected.zoom > 1.0);
    assert_eq!(expected.mode, Some(WritingMode::Vertical));
    child.update(cx, |_, w, cx| {
        frame(w, cx);
        w.dispatch_action(Box::new(ruqoku_ui::actions::ReturnPaneToMain), cx);
    }).unwrap();
    cx.run_until_parked();
    assert!(win.detached(cx).is_empty());
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert_eq!(win.pane(cx, 0).read_with(cx, |p, cx| p.state(cx)), expected);
    win.close(cx);
    assert!(WorkspaceState::load(&WorkspaceState::path_in(&f.root)).detached.is_empty());
}

#[gpui::test]
fn detached_permanent_deletion_closes_only_the_empty_window(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (reference, _) = win.open_window(cx, &f.a);
    let (doomed, _) = win.open_window(cx, &f.b);
    win.tree(cx).update(cx, |tree, cx| tree.trash(std::slice::from_ref(&f.b), cx));
    cx.run_until_parked();
    assert_eq!(win.detached(cx).len(), 2, "an item in the trash can still be restored");
    emit(cx, &win, TreeEvent::Run(TreeCommand::DeletePermanently, vec![f.b]));
    let delete = cx.update(|cx| cx.t("tree.delete_permanently"));
    cx.simulate_prompt_answer(&delete);
    cx.run_until_parked();
    assert!(!cx.update(|cx| cx.windows().contains(&doomed)));
    assert_eq!(win.detached(cx).len(), 1);
    assert_eq!(win.detached(cx)[0].0, reference);
    assert_eq!(win.items(cx), [Some(f.a)]);
    win.close(cx);
    assert_eq!(WorkspaceState::load(&WorkspaceState::path_in(&f.root)).detached.len(), 1);
}

#[gpui::test]
fn detached_windows_follow_platform_removal_of_a_child_or_its_owner(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (child, _) = win.open_window(cx, &f.a);
    child.update(cx, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
    assert!(win.detached(cx).is_empty());
    assert_eq!(cx.update(|cx| cx.windows()), [win.window]);
    win.open_window(cx, &f.b);
    win.with(cx, |w, _| w.remove_window());
    cx.run_until_parked();
    assert!(win.detached(cx).is_empty());
    assert!(cx.update(|cx| cx.windows().is_empty()));
}

#[gpui::test]
fn the_details_shortcut_belongs_to_ruqoku_in_the_tree_and_on_the_page(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let was = win.shown(cx, "inspector");
    win.press(cx, "secondary-shift-i");
    assert_ne!(win.shown(cx, "inspector"), was);
    win.focus_tree(cx);
    win.press(cx, "secondary-shift-i");
    assert_eq!(win.shown(cx, "inspector"), was);
    cx.update(|cx| {
        assert!(!cx.key_bindings().borrow().bindings().any(|b| b.action().name() == "inspector::ToggleInspector"))
    });
    win.close(cx);
}

#[gpui::test]
fn a_detached_pane_handles_its_shortcuts_or_explains_where_they_work(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    use ruqoku_core::keymap::{COMMANDS, Scope};
    use ruqoku_ui::actions::Quit;
    let (f, win) = start(cx);
    let quit = Rc::new(Cell::new(false));
    let received = quit.clone();
    cx.update(|cx| {
        cx.on_action(move |_: &Quit, _| received.set(true));
    });
    win.open_item(cx, &f.a);
    let (window, pane) = win.open_window(cx, &f.b);
    let child = Win { window, ws: win.ws.clone() };
    child.with(cx, |w, _| w.activate_window());
    child.settle(cx);
    child.with(cx, |w, cx| {
        for c in COMMANDS.iter().filter(|c| matches!(c.scope, Scope::Global | Scope::Workspace)) {
            let action = cx.build_action(c.id, None).unwrap();
            assert!(w.is_action_available(&*action, cx), "{}", c.id);
        }
    });
    for (key, id) in [("alt-pageup", &f.a), ("alt-pagedown", &f.b)] {
        child.press(cx, key);
        child.settle(cx);
        assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()).as_ref(), Some(id));
    }
    child.press(cx, "secondary-shift-p");
    assert!(child.shown(cx, "finder"));
    child.press(cx, "escape");
    child.press(cx, "secondary-q");
    assert!(quit.get(), "Quit reaches the app instead of the main-window-only notice");
    assert_eq!(child.with(cx, |w, cx| w.notifications(cx).len()), 0);
    child.press(cx, "secondary-shift-i");
    child.settle(cx);
    assert_eq!(child.with(cx, |w, cx| w.notifications(cx).len()), 1);
    win.close(cx);
}

#[gpui::test]
fn a_command_a_panes_window_cannot_run_says_so(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (window, pane) = win.open_window(cx, &f.b);
    let child = Win { window, ws: win.ws.clone() };
    child.with(cx, |w, _| w.activate_window());
    child.settle(cx);
    for (command, told) in [(">Zoom in", 0), (">Statistics", 1)] {
        child.press(cx, "ctrl-p");
        child.type_text(cx, command);
        child.press(cx, "enter");
        child.settle(cx);
        assert!(!child.shown(cx, "finder"));
        assert_eq!(child.with(cx, |w, cx| w.notifications(cx).len()), told, "{command}");
    }
    assert!(pane.read_with(cx, |p, cx| p.state(cx).zoom) > 1.0);
    win.close(cx);
}

#[gpui::test]
fn detached_windows_share_the_four_pane_limit_and_can_always_return(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "secondary-\\ secondary-\\");
    win.open_window(cx, &f.b);
    win.press(cx, "secondary-\\");
    assert_eq!(win.panes(cx).len(), 3);
    emit(cx, &win, TreeEvent::OpenIn { items: vec![f.b.clone()], target: PaneTarget::NewWindow });
    assert_eq!(win.detached(cx).len(), 1);
    for _ in 0..3 {
        win.choose_finder(cx, FinderKind::Commands, "Move pane to new window");
    }
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert_eq!(win.detached(cx).len(), MAX_PANES - 1);
    win.choose_finder(cx, FinderKind::Commands, "Bring all panes back");
    assert_eq!(win.panes(cx).len(), MAX_PANES);
    assert!(win.items(cx).contains(&Some(f.b)));
    assert!(win.detached(cx).is_empty());
    assert_eq!(cx.update(|cx| cx.windows()), [win.window]);
    win.close(cx);
    let layout = WorkspaceState::load(&WorkspaceState::path_in(&f.root)).layout().unwrap();
    assert!(layout.rects().iter().all(|r| r.w == 0.5 && r.h == 0.5));
}

#[gpui::test]
fn detached_requests_in_flight_reserve_slots_and_cannot_outlive_a_return(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let tree = win.tree(cx);
    tree.update(cx, |_, cx| {
        for _ in 0..5 {
            cx.emit(TreeEvent::OpenIn { items: vec![f.b.clone()], target: PaneTarget::NewWindow });
        }
    });
    // Dispatch without running the executor between opening and returning.
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::BringAllPanesBack), cx));
    cx.run_until_parked();
    assert_eq!(win.items(cx), [Some(f.a), Some(f.b.clone()), Some(f.b.clone()), Some(f.b)]);
    assert!(win.detached(cx).is_empty());
    assert_eq!(cx.update(|cx| cx.windows()), [win.window]);
    win.close(cx);
}

#[gpui::test]
fn named_layouts_restore_detached_references_but_not_their_old_carets_or_trash(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (child, _) = win.open_window(cx, &f.b);
    press_in(cx, child, "end secondary-=");
    cx.simulate_window_resize(child, size(px(550.0), px(670.0)));
    cx.run_until_parked();
    win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
    win.choose_finder(cx, FinderKind::SaveLayout, "Two screens");
    press_in(cx, child, "backspace");
    win.press(cx, "end");
    win.choose_finder(cx, FinderKind::Commands, "Two screens");
    assert_eq!(win.caret(cx, 0), (0, 9));
    assert_eq!(cx.update(|cx| cx.windows().len()), 2, "replace rather than duplicate the old reference");
    let (other, pane) = win.detached(cx).pop().unwrap();
    assert_ne!(other, child);
    assert_eq!(pane.read_with(cx, |p, cx| p.caret(cx).unwrap().1.off), 0);
    assert!(pane.read_with(cx, |p, cx| p.state(cx).zoom > 1.0));
    let doc = pane.read_with(cx, |p, cx| p.editor().unwrap().read(cx).source(0).clone());
    assert_eq!(text(cx, &doc), "四");
    press_in(cx, other, "secondary-z secondary-w");
    assert_eq!(text(cx, &doc), "四五");
    win.project(cx).update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(std::slice::from_ref(&f.b))).unwrap());
    win.choose_finder(cx, FinderKind::Commands, "Two screens");
    assert!(win.detached(cx).is_empty());
    assert!(!cx.has_pending_prompt());
    win.close(cx);
    let project = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let saved = project.load_layouts().unwrap();
    let child = &saved["Two screens"].windows[1];
    assert_eq!(child.bounds.unwrap().width, 550.0);
    assert!(child.layout.get(0).unwrap().carets.is_empty());
}

#[gpui::test]
fn two_project_windows_undo_and_save_independently(cx: &mut TestAppContext) {
    let (f, first) = start(cx);
    first.open_item(cx, &f.a);
    first.press(cx, "end");
    first.type_text(cx, "甲");

    let g = fixture();
    let second = open(cx, &g.root);
    second.open_item(cx, &g.a);
    second.press(cx, "end");
    second.type_text(cx, "乙");

    first.with(cx, |w, _| w.activate_window());
    cx.run_until_parked();
    first.press(cx, "secondary-z");
    let (a, b) = (first.doc(cx, 0), second.doc(cx, 0));
    assert_eq!(text(cx, &a), "一二三");
    assert_eq!(text(cx, &b), "一二三乙");
    first.press(cx, "home delete");
    first.close(cx);

    second.with(cx, |w, _| w.activate_window());
    cx.run_until_parked();
    second.type_text(cx, "丙");
    second.close(cx);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap().trim_end(), "二三");
    assert_eq!(fs::read_to_string(text_path(&g, &g.a)).unwrap().trim_end(), "一二三乙丙");
}

#[gpui::test]
fn the_status_bar_shows_the_zoom_only_away_from_100(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    assert!(!win.shown(cx, "pane-zoom"), "nothing to say at 100%");
    win.press(cx, "ctrl-=");
    assert!(win.shown(cx, "pane-zoom"), "a zoomed pane says so");
    win.press(cx, "ctrl-0");
    assert!(!win.shown(cx, "pane-zoom"), "and stops once reset");
    win.close(cx);
}

#[gpui::test]
fn named_layouts_keep_the_current_manuscript_and_restore_the_reference(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.drag(cx, SPINE + 302.0, &[SPINE + 310.0, SPINE + 330.0]);
    win.ws(cx, |ws, w, cx| {
        ws.show_sidebar(SidebarTab::Collections, w, cx);
        ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx));
    });
    win.focus_pane(cx, 0);
    win.press(cx, "end secondary-= secondary-\\");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
    assert_eq!(win.active(cx), 1);
    win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
    win.choose_finder(cx, FinderKind::SaveLayout, "  推敲 / 2  ");
    assert!(!cx.has_pending_prompt());

    win.press(cx, "secondary-w");
    win.ws(cx, |ws, w, cx| {
        ws.show_sidebar(SidebarTab::Tree, w, cx);
        ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx));
    });
    win.double_click(cx, SPINE + 328.0);
    win.open_item(cx, &f.b);
    win.press(cx, "secondary-0");
    win.close(cx);

    let win = open(cx, &f.root);
    assert_eq!(win.items(cx), [Some(f.b.clone())], "reopening uses the session, not the named layout");
    assert_eq!(win.tree_width(cx), 304.0);
    let doc = win.doc(cx, 0);
    win.focus_pane(cx, 0);
    win.press(cx, "end backspace");
    assert_eq!(text(cx, &doc), "四");
    win.choose_finder(cx, FinderKind::Commands, "推敲 / 2");
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())]);
    assert_eq!(win.active(cx), 0);
    assert!(win.editor_focused(cx, 0));
    assert_eq!(win.doc(cx, 0), doc);
    assert_eq!(win.caret(cx, 0), (0, "四".len()));
    assert_eq!(win.caret(cx, 1), (0, 0), "no old caret in the saved layout");
    win.press(cx, "secondary-z");
    assert_eq!(text(cx, &doc), "四五", "undo crosses the switch");
    assert!(win.pane(cx, 0).read_with(cx, |p, cx| p.state(cx).zoom > 1.0));
    assert!(win.pane(cx, 1).read_with(cx, |p, cx| p.is_locked() && p.mode(cx) == Some(WritingMode::Vertical)));
    assert_eq!(win.tree_width(cx), 330.0);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Collections);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.inspector().read(cx).tab()), InspectorTab::Comments);
    assert_eq!(win.inspected(cx), [f.b.clone()]);
    win.close(cx);

    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let saved = p.load_layouts().unwrap();
    let panes = saved["推敲 / 2"].windows[0].layout.panes();
    assert_eq!(panes[0].subject, [f.a], "applying did not rewrite the preset");
    assert!(panes.iter().all(|p| p.carets.is_empty()));
}

#[gpui::test]
fn named_layouts_turn_back_to_the_folder_they_listed(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (manuscript, research) = (win.manuscript(cx), win.research(cx));
    let listed = |cx: &mut TestAppContext| win.tree(cx).read_with(cx, |t, _| t.root().clone());
    win.show_root(cx, &research);
    assert_eq!(listed(cx), research);
    win.focus_pane(cx, 0);
    win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
    win.choose_finder(cx, FinderKind::SaveLayout, "調べもの");
    win.show_root(cx, &manuscript);
    assert_eq!(listed(cx), manuscript);
    win.focus_pane(cx, 0);
    win.choose_finder(cx, FinderKind::Commands, "調べもの");
    assert_eq!(listed(cx), research);
    assert_eq!(win.items(cx), [Some(f.a)], "the document being written stays");
    win.close(cx);
}

#[gpui::test]
fn named_layouts_keep_the_draft_when_the_only_editor_was_detached(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
    win.choose_finder(cx, FinderKind::SaveLayout, "Drafting");
    win.open_item(cx, &f.b);
    let doc = win.doc(cx, 0);
    win.choose_finder(cx, FinderKind::Commands, "Move pane to new window");
    let (child, _) = win.detached(cx).pop().unwrap();
    assert_eq!(win.items(cx), [None]);
    press_in(cx, child, "end backspace");
    win.choose_finder(cx, FinderKind::Commands, "Drafting");
    assert!(win.detached(cx).is_empty());
    assert_eq!(win.items(cx), [Some(f.b)]);
    assert_eq!(win.doc(cx, 0), doc);
    assert_eq!(win.caret(cx, 0), (0, "四".len()));
    win.press(cx, "secondary-z");
    assert_eq!(text(cx, &doc), "四五");
    win.close(cx);
}

#[gpui::test]
fn named_layouts_find_the_live_caret_in_a_continuous_view_beside_cards(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let manuscript = win.manuscript(cx);
    win.open_item(cx, &manuscript);
    win.press(cx, "secondary-shift-l secondary-\\ secondary-2");
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.is_cards()));
    win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
    win.choose_finder(cx, FinderKind::SaveLayout, "Revising");
    win.press(cx, "secondary-w secondary-shift-l");
    win.open_item(cx, &f.b);
    win.press(cx, "secondary-1");
    assert_eq!(win.sources(cx, 0), 1);
    win.close(cx);

    let win = open(cx, &f.root);
    win.focus_pane(cx, 0);
    win.press(cx, "end secondary-shift-enter");
    assert!(win.in_focus_mode(cx));
    win.choose_finder(cx, FinderKind::Commands, "Revising");
    assert!(!win.in_focus_mode(cx));
    assert!(!win.shown(cx, "tree"));
    assert_eq!(win.active(cx), 0);
    assert_eq!(win.continuous(cx, 0), [manuscript.clone()]);
    assert_eq!(win.sources(cx, 0), 2);
    assert_eq!(win.items(cx), [Some(f.b), None]);
    assert_eq!(win.caret(cx, 0), (0, "四五".len()));
    assert!(win.editor_focused(cx, 0));
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.is_cards() && p.subject() == [manuscript.clone()]));
    win.close(cx);
}

#[gpui::test]
fn named_layouts_confirm_replace_and_delete_but_not_a_similar_name(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let save = |cx: &mut TestAppContext, name| {
        win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
        win.choose_finder(cx, FinderKind::SaveLayout, name);
    };
    let delete = |cx: &mut TestAppContext| {
        win.choose_finder(cx, FinderKind::Commands, "Delete workspace layout");
        win.choose_finder(cx, FinderKind::DeleteLayout, "Drafting");
    };
    let answer = |cx: &mut TestAppContext, key| {
        assert!(cx.has_pending_prompt());
        let label = cx.update(|cx| cx.t(key));
        cx.simulate_prompt_answer(&label);
        cx.run_until_parked();
    };
    save(cx, "  ");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_some()));
    win.press(cx, "escape");
    save(cx, "Drafting");
    win.press(cx, "secondary-shift-\\");
    save(cx, "Draft");
    assert!(!cx.has_pending_prompt());
    save(cx, "Drafting");
    answer(cx, "common.cancel");
    win.choose_finder(cx, FinderKind::Commands, "Apply workspace layout");
    win.choose_finder(cx, FinderKind::ApplyLayout, "Drafting");
    assert_eq!(win.panes(cx).len(), 1);
    win.choose_finder(cx, FinderKind::Commands, "Draft");
    assert_eq!(win.panes(cx).len(), 2);
    save(cx, "Drafting");
    answer(cx, "sheet.update");
    delete(cx);
    answer(cx, "common.cancel");
    win.press(cx, "secondary-w");
    win.choose_finder(cx, FinderKind::Commands, "Drafting");
    assert_eq!(win.panes(cx).len(), 2);
    delete(cx);
    answer(cx, "sheet.delete");
    assert_eq!(win.panes(cx).len(), 2, "deleting a preset leaves the window as it is");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(p.load_layouts().unwrap().into_keys().collect::<Vec<_>>(), ["Draft"]);
}

#[gpui::test]
fn named_layouts_leave_missing_references_empty(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "secondary-\\");
    win.ws(cx, |ws, w, cx| ws.open_in(1, &f.b, true, w, cx));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    win.open_menu(cx, 5);
    win.press(cx, "enter");
    win.choose_finder(cx, FinderKind::SaveLayout, "Reference");
    win.press(cx, "secondary-w");
    let research = win.research(cx);
    win.project(cx).update(cx, |m, cx| {
        m.command(cx, |p| p.rename(&f.b, "乙")).unwrap();
        m.command(cx, |p| p.move_items(std::slice::from_ref(&f.b), Place::LastIn(research))).unwrap();
    });
    win.choose_finder(cx, FinderKind::Commands, "Reference");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())], "the reference follows a move");
    win.focus_pane(cx, 1);
    win.press(cx, "secondary-w");
    win.project(cx).update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(std::slice::from_ref(&f.b))).unwrap());
    win.choose_finder(cx, FinderKind::Commands, "Reference");
    assert_eq!(win.items(cx), [Some(f.a), None]);
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.is_locked()));
    assert!(!cx.has_pending_prompt());
    win.close(cx);
}

#[gpui::test]
fn named_layouts_use_theirs_reloads_the_library_before_the_next_save(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let path = f.root.join(".ruqoku/data/layouts.json");
    let save = |win: &Win, name: &str, cx: &mut TestAppContext| {
        win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
        win.choose_finder(cx, FinderKind::SaveLayout, name);
        win.flush(cx);
    };
    win.open_item(cx, &f.a);
    save(&win, "External", cx);
    win.close(cx);
    let external = fs::read(&path).unwrap();
    fs::write(&path, "{}").unwrap();
    let win = open(cx, &f.root);
    fs::write(&path, &external).unwrap();
    save(&win, "Mine", cx);
    let queue = win.ws.read_with(cx, |ws, cx| ws.queue(cx));
    assert_eq!(queue.conflicts(), [path.clone()]);
    assert_eq!(fs::read(&path).unwrap(), external);
    let saved = |name: &str, cx: &mut TestAppContext| cx.update(|cx| cx.t_args("layout.saved", &[("name", name)]));
    assert!(!win.notice_texts(cx).contains(&saved("Mine", cx)));
    assert!(win.notice_texts(cx).contains(&cx.update(|cx| cx.t("save.conflict"))));
    win.press(cx, "secondary-s");
    assert!(!win.notice_texts(cx).contains(&cx.update(|cx| cx.t("save.saved"))));
    win.ws(cx, |ws, w, cx| ws.resolve_conflict(path, false, w, cx));
    assert!(!win.notice_texts(cx).contains(&cx.update(|cx| cx.t("save.conflict"))));
    save(&win, "New", cx);
    assert!(queue.conflicts().is_empty());
    assert!(win.notice_texts(cx).contains(&saved("New", cx)));
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(p.load_layouts().unwrap().into_keys().collect::<Vec<_>>(), ["External", "New"]);
}

#[gpui::test]
fn named_layouts_do_not_overwrite_an_unreadable_file(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let path = f.root.join(".ruqoku/data/layouts.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "not a layout").unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()));
    assert!(win.notice_texts(cx).contains(&cx.update(|cx| cx.t("layout.unreadable"))));
    win.close(cx);
    assert_eq!(fs::read_to_string(path).unwrap(), "not a layout");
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
    let full = cx.update(|cx| cx.t("pane.full_split"));
    assert_eq!(win.notice_texts(cx), [full], "and says why");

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
fn tile_by_dragging_then_swap_and_restore(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    let original = win.pane(cx, 0);
    assert!(!win.shown(cx, "pane-grip"), "a pane on its own has no header to drag");
    let area = win.bounds_of(cx, "tile-area");
    let at = |x, y| area.origin + point(area.size.width * x, area.size.height * y);
    let drag = |cx: &mut TestAppContext, from, to, cancel| {
        win.with(cx, |w, cx| {
            left_down(w, cx, from, 1);
            drag_to(w, cx, from + point(px(0.0), px(8.0)));
            drag_to(w, cx, to);
        });
        let preview = win.bounds_of(cx, "tile-preview");
        if cancel {
            win.press(cx, "escape");
        }
        win.with(cx, |w, cx| left_up(w, cx, to, 1));
        win.redraw(cx);
        assert!(!win.shown(cx, "tile-preview"));
        preview
    };

    let row = |cx: &mut TestAppContext, id: &ItemId| win.bounds_of(cx, selector("tr", id)).center();
    let a = row(cx, &f.a);
    drag(cx, a, at(0.5, 0.9), true);
    assert_eq!(win.panes(cx), [original.clone()]);
    let left = drag(cx, a, at(0.1, 0.5), false);
    assert!(left.contains(&at(0.25, 0.5)) && !left.contains(&at(0.75, 0.5)));
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.a.clone())]);
    assert_eq!(win.active(cx), 0);
    assert_eq!(win.pane(cx, 1), original);
    win.press(cx, "home");
    assert_eq!(win.caret(cx, 1), (0, 9));

    let copy = win.pane(cx, 0);
    let grip = area.origin + point(px(16.0), px(18.0));
    let top = drag(cx, grip, at(0.75, 0.1), false);
    assert!(top.contains(&at(0.1, 0.25)), "the preview includes space freed by the move");
    assert_eq!(win.panes(cx), [copy.clone(), original.clone()]);
    assert_eq!(win.caret(cx, 0), (0, 0));
    assert_eq!(win.caret(cx, 1), (0, 9));
    drag(cx, grip, at(0.5, 0.75), false);
    assert_eq!(win.panes(cx), [original.clone(), copy.clone()]);
    assert_eq!(win.active(cx), 1);
    win.press(cx, "ctrl-alt-shift-up");
    assert_eq!(win.panes(cx), [copy, original]);
    assert!(win.editor_focused(cx, 0));

    let row = row(cx, &f.b);
    drag(cx, row, at(0.5, 0.25), false);
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())]);
    win.press(cx, "ctrl-alt-shift-down alt-left");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.a.clone())], "history travels with the pane");
    win.press(cx, "ctrl-alt-shift-up");
    drag(cx, row, at(0.95, 0.75), false);
    let items = [Some(f.a.clone()), Some(f.a.clone()), Some(f.b.clone())];
    assert_eq!(win.items(cx), items);
    assert_eq!(win.active(cx), 2);
    drag(cx, grip, at(0.5, 0.45), false);
    assert_eq!(win.panes(cx).len(), MAX_PANES);
    let full = win.panes(cx);
    drag(cx, row, at(0.02, 0.1), false);
    assert_eq!(win.panes(cx), full, "a refused split must not replace the pane under the pointer");
    win.press(cx, "ctrl-w");
    win.close(cx);
    let win = open(cx, &f.root);
    assert_eq!(win.items(cx), items);
    assert_eq!(win.active(cx), 1);
    win.press(cx, "ctrl-alt-right");
    assert_eq!(win.active(cx), 2);
    win.press(cx, "ctrl-alt-left");
    assert_eq!(win.active(cx), 1);
    win.press(cx, "ctrl-alt-up");
    assert_eq!(win.active(cx), 0);
    win.close(cx);
}

#[gpui::test]
fn quick_open_sends_words_no_title_has_to_the_search(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "序章", "雨。\n「待って」");
    win.press(cx, "ctrl-p");
    win.type_text(cx, "待って");
    win.settle(cx);
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().unwrap().clone());
    let onward = cx.update(|cx| cx.t_args("finder.search_text", &[("words", "待って")]));
    finder.read_with(cx, |f, _| {
        assert_eq!(f.rows().iter().map(|r| r[0]).collect::<Vec<_>>(), [onward.as_str()], "no title has it");
    });
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()), "quick open closes");
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Search);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    search.read_with(cx, |s, cx| {
        assert_eq!(s.query_input().read(cx).value(), "待って");
        assert_eq!(s.results().iter().map(|r| r.id.clone()).collect::<Vec<_>>(), [f.b.clone()]);
    });

    win.open_item(cx, &f.b);
    win.focus_pane(cx, 0);
    win.choose_finder(cx, FinderKind::Commands, "Reveal in Tree");
    win.settle(cx);
    let tree = win.tree(cx);
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.b.clone()]);
    win.close(cx);
}

#[gpui::test]
fn quick_open_goes_to_a_top_level_folder_even_an_empty_one(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let research = win.project(cx).read_with(cx, |m, _| m.project().manifest().research.clone());
    win.open_item(cx, &f.a);
    win.ws(cx, |ws, w, cx| ws.show_sidebar(SidebarTab::Search, w, cx));
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-p");
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().unwrap().clone());
    let titles = finder.read_with(cx, |f, _| f.rows().iter().map(|r| r[0].to_string()).collect::<Vec<_>>());
    assert_eq!(titles, ["原稿", "A", "B", "資料"], "each folder comes before what is in it, and no trash");

    win.type_text(cx, "資料");
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())], "the draft stays open");
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);
    win.press(cx, "secondary-n");
    win.settle(cx);
    let made = win.project(cx).read_with(cx, |m, _| m.project().children(&research).len());
    assert_eq!(made, 1, "a new document goes into the folder");
    win.close(cx);
}

#[gpui::test]
fn quick_open_in_a_panes_window_turns_the_tree_to_a_top_level_folder(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let research = win.project(cx).read_with(cx, |m, _| m.project().manifest().research.clone());
    win.open_item(cx, &f.a);
    let (window, pane) = win.open_window(cx, &f.b);
    let child = Win { window, ws: win.ws.clone() };
    child.with(cx, |w, _| w.activate_window());
    child.settle(cx);
    child.press(cx, "ctrl-p");
    child.type_text(cx, "資料");
    child.press(cx, "enter");
    child.settle(cx);
    assert_eq!(win.tree(cx).read_with(cx, |t, _| t.root().clone()), research);
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(f.b.clone()), "the pane keeps its document");
    win.close(cx);
}

#[gpui::test]
fn quick_open_respects_a_detached_panes_lock(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{MovePaneToWindow, ToggleLockPane};

    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.dispatch_and_settle(cx, ToggleLockPane);
    win.dispatch_and_settle(cx, MovePaneToWindow);
    let (window, pane) = win.detached(cx).pop().unwrap();
    let child = Win { window, ws: win.ws.clone() };
    let open = |cx: &mut TestAppContext| {
        child.with(cx, |w, _| w.activate_window());
        child.settle(cx);
        child.press(cx, "secondary-p");
        child.type_text(cx, "B");
        child.press(cx, "enter");
        child.settle(cx);
    };
    assert!(pane.read_with(cx, |p, _| p.is_locked()));
    open(cx);
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(f.a));
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    child.dispatch_and_settle(cx, ToggleLockPane);
    assert!(!pane.read_with(cx, |p, _| p.is_locked()));
    open(cx);
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(f.b));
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
    assert_eq!(win.tree_width(cx), 304.0);
    win.drag(cx, SPINE + 302.0, &[SPINE + 310.0, SPINE + 320.0, SPINE + 330.0]);
    assert_eq!(win.tree_width(cx), 330.0);
    win.ws.read_with(cx, |ws, cx| ws.queue(cx)).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(WorkspaceState::load(&WorkspaceState::path_in(&f.root)).tree_width, 330.0);
    win.drag(cx, SPINE + 328.0, &[SPINE + 400.0, SPINE + 900.0]);
    assert_eq!(win.tree_width(cx), 480.0, "no wider than the limit");
    win.drag(cx, SPINE + 478.0, &[SPINE + 300.0, SPINE + 20.0]);
    assert_eq!(win.tree_width(cx), 160.0, "no narrower than the limit");
    win.drag(cx, SPINE + 158.0, &[SPINE + 200.0, SPINE + 330.0]);
    win.drag(cx, SPINE + 200.0, &[SPINE + 250.0, SPINE + 300.0]);
    assert_eq!(win.tree_width(cx), 330.0);
    win.close(cx);

    let win = open(cx, &f.root);
    assert_eq!(win.tree_width(cx), 330.0, "the width comes back");
    win.double_click(cx, SPINE + 328.0);
    assert_eq!(win.tree_width(cx), 304.0);
    win.close(cx);
    let win = open(cx, &f.root);
    assert_eq!(win.tree_width(cx), 304.0);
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
        let room = Some(b(-1280., 20., 1280., 800.));
        let pane = |s| placement::pane_bounds(s, room, 0, cx);
        assert_eq!(pane(None), WindowBounds::Windowed(b(-1000., 40., 720., 760.)));
        let second = placement::pane_bounds(None, room, 1, cx);
        assert_eq!(second, WindowBounds::Windowed(b(-954., 60., 720., 760.)));
        assert_eq!(pane(at(2200.0, 0.0, 500.0, 780.0, false)), WindowBounds::Windowed(b(710.0, 150.0, 500.0, 780.0)));
        assert_eq!(pane(at(120.0, 0.0, 500.0, 780.0, true)), WindowBounds::Maximized(b(120.0, 0.0, 500.0, 780.0)));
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

    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.select_only(&f.b, cx));
    win.focus_tree(cx);
    win.press(cx, "f2");
    win.type_text(cx, "終章");
    win.press(cx, "enter");
    assert_eq!(tree_titles(cx, &win), ["序章", "終章"]);
    assert_eq!(win.items(cx), [Some(f.a.clone())], "one that isn't open is only renamed");
    win.press(cx, "ctrl-z");
    assert_eq!(tree_titles(cx, &win), ["序章", "B"], "the list has the keys again");
    win.close(cx);
}

#[gpui::test]
fn a_rename_ends_as_the_window_goes_to_the_background(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (tree, pane) = (win.tree(cx), win.pane(cx, 0));
    tree.update(cx, |t, cx| t.select_only(&f.b, cx));
    win.focus_tree(cx);
    win.press(cx, "f2");
    win.type_text(cx, "終章");
    win.away_and_back(cx);
    assert_eq!(tree_titles(cx, &win), ["A", "終章"]);
    win.press(cx, "ctrl-z");
    assert_eq!(tree_titles(cx, &win), ["A", "B"], "the list has the keys");

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.edit_title(w, cx)));
    win.settle(cx);
    win.type_text(cx, "序章");
    win.away_and_back(cx);
    assert_eq!(tree_titles(cx, &win), ["序章", "B"]);
    assert!(win.editor_focused(cx, 0), "the text has the keys");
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
    project.update(cx, |p, cx| {
        let research = p.project().manifest().research.clone();
        p.command(cx, |s| s.move_items(std::slice::from_ref(&f.a), Place::LastIn(research))).unwrap();
    });
    assert!(!assist(cx).indent, "and off elsewhere");

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.assists.bracket_pairing = false));
    assert!(!assist(cx).bracket_pairing);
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
fn replacing_an_open_document_updates_the_total_immediately_and_reports_one_change(cx: &mut TestAppContext) {
    use ruqoku_core::project::{Replacement, Text};
    use ruqoku_ui::project::ProjectEvent;

    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let project = win.project(cx);
    let changes = Rc::new(Cell::new(0));
    let (id, seen) = (f.a.clone(), changes.clone());
    let _sub = cx.update(|cx| {
        cx.subscribe(&project, move |_, event, _| {
            if matches!(event, ProjectEvent::TextChanged(item, TextKind::Body) if *item == id) {
                seen.set(seen.get() + 1);
            }
        })
    });
    let total = project.update(cx, |m, cx| {
        assert_eq!(m.manuscript_count(cx), Some(5));
        let before = Text::Body(m.current_body(&f.a, cx).unwrap());
        let after = Text::Body(notation::read_document("一二三四五六"));
        let change = Replacement::new(f.a.clone(), None, vec![(TextKind::Body, before, after)]);
        m.replace(&[change], cx).unwrap();
        m.manuscript_count(cx)
    });
    cx.run_until_parked();
    assert_eq!((total, changes.get()), (Some(8), 1));
    let total = project.update(cx, |m, cx| {
        m.undo_tree(false, cx).unwrap().unwrap();
        m.manuscript_count(cx)
    });
    cx.run_until_parked();
    assert_eq!((total, changes.get()), (Some(5), 2));
    win.close(cx);
}

#[gpui::test]
fn an_unreadable_restored_document_does_not_block_the_manuscript_total(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let project = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let file = text_path(&f, &f.b);
    fs::remove_file(&file).unwrap();
    fs::create_dir(file).unwrap();
    let model = cx.update(|cx| {
        let model = cx.new(|cx| ProjectModel::new(project, cx));
        model.update(cx, |m, cx| m.load_doc(&f.b, cx));
        model
    });
    cx.run_until_parked();
    assert_eq!(model.update(cx, |m, cx| m.manuscript_count(cx)), Some(3));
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
    let (ms, research) = (win.manuscript(cx), win.research(cx));
    project.update(cx, |p, cx| p.update_targets(cx, |t| t.manuscript = std::num::NonZeroUsize::new(8)));
    project.update(cx, |p, cx| p.command(cx, |s| s.move_items(&[c], Place::LastIn(ms))).unwrap());
    cx.run_until_parked();
    assert_eq!(count(cx), Some(8), "C was read and counted when it joined");

    win.open_item(cx, &f.a);
    win.type_text(cx, "九");
    assert!(win.notice_texts(cx).is_empty(), "the tree change already met the target");
    project.update(cx, |p, cx| {
        p.command(cx, |s| s.move_items(std::slice::from_ref(&f.b), Place::LastIn(research))).unwrap()
    });
    assert_eq!(count(cx), Some(7), "B left");
    win.close(cx);
}

#[gpui::test]
fn invalid_text_in_a_restored_pane_is_reported(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.close(cx);
    fs::write(text_path(&f, &f.a), b"a\xffb").unwrap();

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
fn show_links_jump_to_the_place_without_replacing_a_locked_pane(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.pane(cx, 0).update(cx, |p, cx| p.set_locked(true, cx));
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let jump = Jump { item: f.b.clone(), pos: Pos::new(0, 3) };
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Show(jump)));
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a), Some(f.b)]);
    assert_eq!(win.caret(cx, 1), (0, 3));
    assert!(win.editor_focused(cx, 1));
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
    let folder = win.add_item(cx, ItemKind::Folder, "F", &ms);
    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.drop_on(&folder, DropAt::Into, &[f.a.clone(), f.b.clone()], cx));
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
fn tree_roots_move_by_keyboard(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let tree = win.tree(cx);
    let roots = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().roots());
    let [ms, rs, trash]: [ItemId; 3] = roots(cx).try_into().unwrap();
    win.focus_tree(cx);
    tree.update(cx, |t, cx| t.select_only(&rs, cx));
    win.press(cx, "ctrl-up");
    assert_eq!(roots(cx), [rs.clone(), ms.clone(), trash.clone()]);
    win.press(cx, "ctrl-z");
    assert_eq!(roots(cx), [ms.clone(), rs.clone(), trash.clone()]);
    tree.update(cx, |t, cx| t.select_only(&f.a, cx));
    win.press(cx, "delete");
    assert!(project.read_with(cx, |m, _| m.project().in_trash(&f.a)));
    win.click_on(cx, "spine-collections");
    win.settle(cx);
    let link = |id: &ItemId| selector("col-root", id);
    assert!(win.shown(cx, link(&trash)) && win.shown(cx, link(&rs)));
    assert!(!win.shown(cx, link(&ms)));
    win.close(cx);
}

#[gpui::test]
fn continuous_caret_and_inspector_note_survive_a_pending_load(cx: &mut TestAppContext) {
    use ruqoku_core::workspace::{CaretState, PaneState};
    use ruqoku_ui::inspector::InspectorEvent;

    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    let state = PaneState {
        view: Some(ViewKind::Continuous),
        subject: vec![win.manuscript(cx)],
        item: Some(f.a.clone()),
        continuous_caret: Some(CaretState { off: 3, ..Default::default() }),
        ..Default::default()
    };
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.restore(&state, w, cx));
        assert!(pane.read(cx).is_loading());
        let copy = pane.read(cx).state(cx);
        assert_eq!((&copy.item, copy.continuous_caret), (&state.item, state.continuous_caret));
        inspector.update(cx, |_, cx| cx.emit(InspectorEvent::AddComment(f.b.clone())));
    });
    win.settle(cx);
    assert!(win.shown(cx, "comment-popover"));
    win.type_text(cx, "Second");
    win.press(cx, "enter");
    let project = win.project(cx);
    let notes = |cx: &mut TestAppContext, id: &ItemId| {
        project.read_with(cx, |m, cx| {
            m.open_doc(id).unwrap().read(cx).comments().iter().map(|c| c.body.clone()).collect::<Vec<_>>()
        })
    };
    assert!(notes(cx, &f.a).is_empty());
    assert_eq!(notes(cx, &f.b), ["Second"]);
    project.update(cx, |_, cx| cx.notify());
    win.settle(cx);
    assert!(!win.shown(cx, "comment-popover"));
    win.close(cx);
}

#[gpui::test]
fn a_deleted_collection_cannot_reopen_its_pending_texts(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, CollectionRef};

    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    let manual = CollectionKind::Manual { items: vec![f.a, f.b] };
    let id = project.update(cx, |m, cx| m.create_collection("Pair", None, manual, cx).unwrap());
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.open_collection(CollectionRef::User(id.clone()), ViewKind::Continuous, w, cx));
        assert!(pane.read(cx).is_loading());
        project.update(cx, |m, cx| m.delete_collection(&id, cx).unwrap());
    });
    win.settle(cx);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), None);
    assert!(!pane.read_with(cx, |p, _| p.is_loading()));
    win.close(cx);
}

#[gpui::test]
fn continuous_subjects_lose_only_permanently_deleted_items(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_continuous(vec![f.a.clone(), f.b.clone()], w, cx)));
    win.settle(cx);
    for id in [&f.a, &f.b] {
        let ids = std::slice::from_ref(id);
        project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(ids)).unwrap());
        assert!(pane.read_with(cx, |p, _| p.subject().contains(id)));
        project.update(cx, |m, cx| m.delete_planned(Some(ids), ids, cx).unwrap());
        win.settle(cx);
        assert!(!pane.read_with(cx, |p, _| p.subject().contains(id)));
    }
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), None);
    win.close(cx);
}

#[gpui::test]
fn containers_open_in_the_continuous_view(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    assert_eq!(win.continuous(cx, 0), [ms.clone()]);
    assert_eq!(win.sources(cx, 0), 2);
    assert_eq!(win.items(cx), [Some(f.a.clone())], "the caret starts in the first document");

    let c = win.add_item(cx, ItemKind::Text, "C", &ms);
    win.settle(cx);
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
        win.settle(cx);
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
    editor.update(cx, |_, cx| cx.emit(EditorEvent::HeadingClicked(f.b.clone())));
    win.settle(cx);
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

    win.focus_input(cx, &synopsis);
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
fn snapshot_all_episodes_marks_only_the_chosen_branch(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let ms = p.manifest().manuscript.clone();
    let folder = p.create_item(ItemKind::Folder, "Second act", Place::LastIn(ms.clone())).unwrap();
    let scene = p.create_item(ItemKind::Text, "Scene", Place::LastIn(folder.clone())).unwrap();
    let nested = p.create_item(ItemKind::Text, "Aside", Place::LastIn(scene.clone())).unwrap();
    let notes = p.create_item(ItemKind::Text, "Notes", Place::LastIn(p.manifest().research.clone())).unwrap();
    p.set_meta(std::slice::from_ref(&nested), MetaChange::IncludeInExport(false)).unwrap();
    p.set_meta(std::slice::from_ref(&nested), MetaChange::Locked(true)).unwrap();
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);

    let win = open(cx, &f.root);
    win.open_item(cx, &scene);
    win.type_text(cx, "未保存");
    let draft = win.doc(cx, 0).read_with(cx, |m, _| m.doc().clone());
    assert!(draft.plain_text().contains("未保存"));
    for scope in [&folder, &ms] {
        win.focus_tree(cx);
        win.tree(cx).update(cx, |t, cx| t.select_only(scope, cx));
        win.choose_finder(cx, FinderKind::Commands, "Snapshot all episodes");
    }
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let snapshots = p.snapshots(&scene);
    let list = snapshots.list();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|s| s.title.contains("Second act")));
    for s in &list {
        assert_eq!(s.kind, SnapshotKind::Manual);
        assert_eq!(snapshots.read(&s.id).unwrap(), draft);
        assert!(p.snapshots(&nested).list().iter().any(|n| n.title == s.title));
    }
    assert_eq!(p.snapshots(&nested).list().len(), 2);
    assert_eq!(p.snapshots(&f.a).list().len(), 1);
    for id in [&notes, &folder, &ms] {
        assert!(p.snapshots(id).list().is_empty());
    }
}

#[gpui::test]
fn closing_right_after_snapshot_all_episodes_waits_for_closed_documents(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.project(cx).read_with(cx, |m, _| m.project().manifest().manuscript.clone());
    win.tree(cx).update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::SnapshotAllEpisodes, vec![ms])));
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    for id in [&f.a, &f.b] {
        assert_eq!(p.snapshots(id).list().len(), 1);
    }
}

#[gpui::test]
fn snapshot_all_episodes_reports_what_it_skipped(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (ms, path) = win.project(cx).read_with(cx, |m, _| {
        (m.project().manifest().manuscript.clone(), m.project().text_path(&f.b))
    });
    ruqoku_core::fsx::remove_durable(&path).unwrap();
    fs::create_dir(&path).unwrap();
    win.tree(cx).update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::SnapshotAllEpisodes, vec![ms])));
    cx.run_until_parked();
    win.ws.read_with(cx, |ws, cx| {
        let last = ws.notices().read(cx).list().last().unwrap();
        assert_eq!(last.kind, NoticeKind::Error);
        assert!(last.text.contains("Skipped: 1"));
        assert!(last.detail[0].0.starts_with("B:"));
    });
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(p.snapshots(&f.a).list().len(), 1);
    assert!(p.snapshots(&f.b).list().is_empty());
}

#[gpui::test]
fn the_trees_delete_notice_puts_the_item_back(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.focus_tree(cx);
    win.tree(cx).update(cx, |tree, cx| tree.select_only(&f.b, cx));
    win.press(cx, "delete");
    win.settle(cx);
    assert!(in_trash(cx, &win, &f.b));
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let undo = notices
        .read_with(cx, |n, cx| n.list().iter().find(|n| n.text == cx.t("tree.trashed")).and_then(|n| n.action.clone()));
    let Some(undo @ NoticeAction::UndoTree(_)) = undo else { panic!("no undo on the trash notice") };
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(undo)));
    win.settle(cx);
    assert!(!in_trash(cx, &win, &f.b));
    win.close(cx);
}

#[gpui::test]
fn emptying_the_trash_asks_first(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&f.b), cx));
    let project = win.project(cx);
    let in_trash = |cx: &mut TestAppContext| {
        project.read_with(cx, |p, _| p.project().children(&p.project().manifest().trash).len())
    };
    assert_eq!(in_trash(cx), 1);
    tree.update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::EmptyTrash, Vec::new())));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    let (empty, cancel) = cx.update(|cx| (cx.t("cmd.empty_trash"), cx.t("common.cancel")));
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
fn the_question_dialog_answers_to_the_keyboard(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    cx.update(ruqoku_ui::alert::install);
    let ask = |cx: &mut TestAppContext| {
        let answer = Rc::new(Cell::new(None));
        let a = answer.clone();
        win.with(cx, |w, cx| {
            let confirmed = confirm(Confirm::Destroy, "Delete it?", Some("For good."), "inspector.delete", w, cx);
            cx.spawn(async move |_| a.set(Some(confirmed.await))).detach();
        });
        win.settle(cx);
        assert!(win.with(cx, |w, _| w.has_active_prompt()), "drawn in the window");
        assert!(!cx.has_pending_prompt(), "not left to the platform");
        answer
    };
    let answered = |cx: &mut TestAppContext, answer: &Rc<Cell<Option<bool>>>| {
        assert!(!win.with(cx, |w, _| w.has_active_prompt()), "closed");
        answer.get()
    };

    let answer = ask(cx);
    win.press(cx, "escape");
    assert_eq!(answered(cx, &answer), Some(false), "Escape cancels");

    let answer = ask(cx);
    win.press(cx, "enter");
    assert_eq!(answered(cx, &answer), Some(true), "Enter confirms");

    let answer = ask(cx);
    win.press(cx, "tab enter");
    assert_eq!(answered(cx, &answer), Some(false), "the first Tab reaches Cancel, drawn first");

    let answer = ask(cx);
    win.press(cx, "tab tab enter");
    assert_eq!(answered(cx, &answer), Some(true), "the second reaches the answer beside it");

    let answer = ask(cx);
    win.press(cx, "tab tab tab enter");
    assert_eq!(answered(cx, &answer), Some(false), "Tab goes round the answers, not into the page behind");

    let answer = ask(cx);
    win.click_at(cx, 10.0, 10.0);
    assert_eq!(answered(cx, &answer), Some(false), "a click outside cancels");
    win.close(cx);
}

#[gpui::test]
fn splitting_in_the_continuous_view_keeps_it(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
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
    let pane = win.pane(cx, 0);
    let editor = pane.read_with(cx, |p, _| p.editor().expect("a view").clone());
    let across = ViewSelection::new(DocPos::new(0, Pos::new(0, 0)), DocPos::new(1, Pos::new(0, 3)));
    editor.update(cx, |e, cx| e.set_selection(across, cx));
    win.press(cx, "ctrl-shift-k");
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);
    win.close(cx);
}

fn write_comments(f: &Fixture, notes: &[(&ItemId, &[Comment])]) {
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    for (id, comments) in notes {
        p.save_comments(id, comments);
    }
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

fn source_ids(cx: &mut TestAppContext, pane: &Entity<Pane>) -> Vec<ItemId> {
    pane.read_with(cx, |p, cx| {
        let e = p.editor().expect("continuous editor").read(cx);
        (0..e.source_count()).map(|i| e.source(i).read(cx).item().clone()).collect()
    })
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

fn preview_replacing(cx: &mut TestAppContext, win: &Win, text: &'static str) {
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.open(None, true, w, cx)));
    cx.run_until_parked();
    let input = search.read_with(cx, |s, _| s.replace_input().clone());
    win.commit(cx, &input, text);
}

fn replace_all(cx: &mut TestAppContext, win: &Win, pane: &Entity<Pane>, with: &'static str) {
    let input = pane.read_with(cx, |p, _| p.replace_input().expect("the replace field").clone());
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value(with, w, cx)));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.replace_all(w, cx)));
    cx.run_until_parked();
}

#[gpui::test]
fn the_find_bar_goes_through_matches(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "猫と犬と猫\n猫", "犬");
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

fn keyboard_at(cx: &mut TestAppContext, win: &Win) -> String {
    let tree = win.a11y(cx);
    let (_, rest) = tree.split_once("\"gpui_focus\": \"").expect("something has the keyboard");
    rest.split('"').next().unwrap().to_string()
}

fn in_the_kits_root(cx: &mut TestAppContext, win: &Win) {
    win.with(cx, |w, cx| {
        w.replace_root(cx, |w, cx| gpui_kit::base::Root::new(win.ws.clone(), w, cx));
    });
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
}

fn tab_there_and_back(cx: &mut TestAppContext, win: &Win, passing: &[&str], last: &str) {
    use details::focused_is;
    let mut there = vec![keyboard_at(cx, win)];
    let mut passed = Vec::new();
    while !focused_is(cx, win.window, last) {
        win.press(cx, "tab");
        passed.extend(passing.iter().copied().filter(|label| focused_is(cx, win.window, label)));
        let at = keyboard_at(cx, win);
        assert!(!there.contains(&at), "Tab comes round before {last}, past {passed:?}");
        there.push(at);
    }
    assert_eq!(passed, passing, "on the way to {last}");
    let mut back = vec![keyboard_at(cx, win)];
    while back.len() < there.len() {
        win.press(cx, "shift-tab");
        back.push(keyboard_at(cx, win));
    }
    back.reverse();
    assert_eq!(back, there, "Shift+Tab goes back the same way");
}

#[gpui::test]
fn tab_goes_straight_between_the_search_and_replacement_fields_of_the_find_bar(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "猫と猫", "犬");
    let win = open(cx, &f.root);
    in_the_kits_root(cx, &win);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    let doc = win.doc(cx, 0);
    win.press(cx, "ctrl-h");
    win.type_text(cx, "猫");
    win.press(cx, "tab");
    win.type_text(cx, "犬");
    win.press(cx, "enter");
    assert_eq!(text(cx, &doc), "犬と猫");
    win.press(cx, "shift-tab");
    win.type_text(cx, "と");
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("猫と".to_string()), "back in the search field");
    win.press(cx, "backspace");
    let passing = ["Search history", "Match case", "Next match (F3)", "Replace history", "Replace"];
    tab_there_and_back(cx, &win, &passing, "Replace all");
    win.close(cx);
}

#[gpui::test]
fn tab_goes_straight_between_the_search_and_replacement_fields_of_the_project_search(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    in_the_kits_root(cx, &win);
    win.press(cx, "ctrl-shift-f");
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.open(None, true, w, cx)));
    let (query, with) = search.read_with(cx, |s, _| (s.query_input().clone(), s.replace_input().clone()));
    win.type_text(cx, "一");
    win.press(cx, "tab");
    win.type_text(cx, "壱");
    win.wait(cx, 1000);
    assert_eq!([&query, &with].map(|f| f.read_with(cx, |f, _| f.value().to_string())), ["一", "壱"]);
    win.press(cx, "shift-tab");
    tab_there_and_back(cx, &win, &["Search history", "Replace history", "Replace in project…"], "Match case");
    win.close(cx);
}

#[gpui::test]
fn replace_one_identical_match_keeps_its_reading(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "母《はは》と父《ちち》", "朝");
    let win = open(cx, &f.root);
    in_the_kits_root(cx, &win);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let before = doc.read_with(cx, |m, _| m.doc().clone());
    win.press(cx, if cfg!(target_os = "macos") { "cmd-alt-f" } else { "ctrl-h" });
    win.type_text(cx, "母");
    win.press(cx, "tab");
    win.type_text(cx, "母");
    win.press(cx, "enter");
    doc.read_with(cx, |m, _| {
        assert_eq!(m.doc(), &before);
        assert!(m.buffer().history().undo_top().is_none());
    });
    win.close(cx);
}

#[gpui::test]
fn replace_all_is_one_undo_step(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "猫と猫\n猫", "犬");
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
fn tidy_manuscript_respects_project_checks_and_only_snapshots_real_changes(cx: &mut TestAppContext) {
    use ruqoku_core::settings::AssistSettings;
    let original = "一…\n「え？二。」";
    let f = fixture_with(cx, original, "三");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let project = win.project(cx);
    let doc = win.doc(cx, 0);
    let count = |cx: &mut TestAppContext| project.update(cx, |p, cx| p.warnings(&f.a, cx));
    assert_eq!(count(cx), 4);
    project.update(cx, |p, cx| {
        p.update_manifest(cx, |man| {
            man.use_app_assists = false;
            man.assists = Some(AssistSettings {
                warn_period: false,
                warn_paired_marks: false,
                space_after_marks: false,
                ..AssistSettings::default()
            });
        })
    });
    assert_eq!(count(cx), 2);
    assert!(!doc.read_with(cx, |m, _| m.config().assist.space_after_marks));
    let tidy = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::TidyManuscript), cx));
        cx.run_until_parked();
    };
    tidy(cx);
    assert_eq!(text(cx, &doc), "　一…\n「え？　二。」");
    assert_eq!(count(cx), 0);
    tidy(cx);
    assert_eq!(auto_snapshots(cx, &win, &f.a), [(Some(Reason::Format), original.to_string())]);
    win.press(cx, "ctrl-z");
    assert_eq!(text(cx, &doc), original);
    assert_eq!(count(cx), 2);
    win.close(cx);
}

#[gpui::test]
fn formatting_a_whole_document_snapshots_it(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "一\n二", "犬");
    let doc = win.doc(cx, 0);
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
    win.press(cx, "ctrl-end");
    win.type_text(cx, "あ");
    cx.run_until_parked();
    assert!(auto_snapshots(cx, &win, &f.a).is_empty(), "off by default");

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.snapshot_daily = true));
    cx.run_until_parked();
    win.type_text(cx, "い");
    cx.run_until_parked();
    win.type_text(cx, "う");
    cx.run_until_parked();
    assert_eq!(auto_snapshots(cx, &win, &f.a), [(Some(Reason::Daily), "一二三あ".to_string())]);
    win.close(cx);

    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-end");
    win.type_text(cx, "え");
    cx.run_until_parked();
    assert_eq!(auto_snapshots(cx, &win, &f.a).len(), 1, "today's is on disk already");
    win.open_item(cx, &f.b);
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
    let ask = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::TakeSnapshotTitled), cx));
        win.settle(cx);
        assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_some()), "the title is asked for");
    };
    ask(cx);
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_none()));
    ask(cx);
    win.click_on(cx, "snapshot-title");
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
fn copy_for_posting_uses_the_chosen_site(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "｜東京《とうきょう》", "四五");
    let ask = |cx: &mut TestAppContext| {
        win.press(cx, "ctrl-shift-c");
        win.settle(cx);
        win.ws.read_with(cx, |ws, _| ws.chooser().expect("the dialog").clone())
    };
    ask(cx);
    win.click_at(cx, 10.0, 10.0);
    assert!(!win.shown(cx, "chooser"), "a click outside still cancels");
    assert!(cx.read_from_clipboard().is_none());

    let chooser = ask(cx);
    assert_eq!(Profile::ALL.last(), Some(&Profile::PlainText));
    win.click_on(cx, "copy-site-row");
    win.settle(cx);
    win.point_at(cx, 1.0, 1.0);
    win.press(cx, &vec!["down"; Profile::ALL.len()].join(" "));
    win.press(cx, "enter");
    win.settle(cx);
    chooser.read_with(cx, |d, _| {
        assert_eq!(d.profile(), Profile::PlainText);
        assert_eq!(d.lines().unwrap(), ["東京"], "the text is shown as it will be copied");
    });
    win.click_popup(cx, "chooser-copy");
    assert!(!win.shown(cx, "chooser"));
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert_eq!(copied.trim(), "東京", "the chosen plain text omits the reading");
    ask(cx).update(cx, |d, cx| d.choose_site(Profile::Pixiv, cx));
    win.click_popup(cx, "chooser-copy");
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap().trim(), "[[rb:東京 > とうきょう]]");
    assert_eq!(ask(cx).read_with(cx, |d, _| d.profile()), Profile::Pixiv, "the site copied for last");
    win.press(cx, "down enter");
    win.settle(cx);
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap().trim(), "｜東京《とうきょう》");
    win.close(cx);
}

#[gpui::test]
fn an_empty_posting_does_not_replace_the_clipboard(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "", "B");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    cx.write_to_clipboard(ClipboardItem::new_string("kept".into()));
    win.press(cx, "secondary-shift-c");
    win.settle(cx);
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.shown(cx, "chooser"));
    win.press(cx, "escape");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::CopyPlainText), cx));
    win.settle(cx);
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("kept"));
    win.close(cx);
}

#[gpui::test]
fn only_the_latest_copy_for_posting_reaches_the_clipboard(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.focus_tree(cx);
    win.press(cx, "up up up down shift-down");
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.a.clone(), f.b.clone()]);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::CopyPlainText), cx));
    tree.update(cx, |t, cx| t.select_only(&f.a, cx));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::CopyKakuyomu), cx));
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert!(copied.contains("一二三") && !copied.contains("四五"), "the later copy of A alone: {copied:?}");
    let texts = win.notice_texts(cx);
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
    let shown = notices.read_with(cx, |n, _| n.list().iter().map(|n| (n.kind, n.text.clone())).collect::<Vec<_>>());
    assert!(matches!(shown.as_slice(), [(NoticeKind::Error, text)] if text.contains('B')), "{shown:?}");
}

#[gpui::test]
fn a_notice_stays_while_the_pointer_is_over_the_notices(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    notices.update(cx, |n, cx| {
        n.text("first", cx);
        let detail = vec![("a ruby too long".into(), None)];
        n.post_with("problems".into(), detail, NoticeKind::Information, true, None, cx);
    });
    let problems = |cx: &mut TestAppContext| {
        win.with(cx, frame);
        win.bounds_of(cx, "notice-2")
    };
    let point_at_problems = |cx: &mut TestAppContext| {
        let at = problems(cx).center();
        win.point_at(cx, at.x.as_f32(), at.y.as_f32());
    };
    let shown_after = |cx: &mut TestAppContext, secs: u64| {
        cx.executor().advance_clock(Duration::from_secs(secs));
        win.settle(cx);
        notices.read_with(cx, |n, _| n.list().iter().map(|n| n.text.clone()).collect::<Vec<_>>())
    };
    point_at_problems(cx);
    assert_eq!(shown_after(cx, 6), ["first", "problems"], "the pointer is on the one with details");
    notices.update(cx, |n, cx| n.text("second", cx));
    assert_eq!(shown_after(cx, 6), ["first", "problems", "second"], "a notice posted under the pointer waits too");
    win.point_at(cx, 400.0, 400.0);
    assert_eq!(shown_after(cx, 4), ["first", "problems", "second"]);
    assert_eq!(shown_after(cx, 2), ["problems"], "only those that go by themselves go");

    point_at_problems(cx);
    notices.update(cx, |n, cx| n.text("third", cx));
    win.press(cx, "right");
    assert_eq!(shown_after(cx, 4), ["problems", "third"]);
    assert_eq!(shown_after(cx, 2), ["problems"], "a key press lets them go");

    let above = problems(cx);
    win.point_at(cx, above.center().x.as_f32(), above.top().as_f32() - 20.0);
    notices.update(cx, |n, cx| n.text("fourth", cx));
    win.with(cx, frame);
    assert_eq!(shown_after(cx, 6), ["problems"], "a pointer resting where a notice appears does not hold it");

    win.open_item(cx, &f.a);
    cx.run_until_parked();
    point_at_problems(cx);
    notices.update(cx, |n, cx| n.text("fifth", cx));
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).unwrap();
    win.with(cx, |w, cx| {
        let bounds = Bounds { origin: point(px(0.0), px(0.0)), size: size(px(1280.0), px(820.0)) };
        ElementInputHandler::new(bounds, editor).replace_text_in_range(None, "雨", w, cx);
        frame(w, cx);
    });
    assert_eq!(shown_after(cx, 6), ["problems"], "text from an input method lets them go");

    notices.update(cx, |n, cx| n.text("sixth", cx));
    let position = problems(cx).center();
    win.with(cx, |w, cx| {
        let (modifiers, button) = (Modifiers::default(), MouseButton::Left);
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
    win.press(cx, "up up up down shift-down");
    win.choose_finder(cx, FinderKind::Commands, "Take snapshot with title");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()), "the palette ran the command");
    assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_some()), "the title is asked for");
    win.type_text(cx, "章");
    win.press(cx, "enter");
    cx.run_until_parked();
    win.focus_tree(cx);
    win.choose_finder(cx, FinderKind::Commands, "Format paragraph indentation");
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
fn replace_one_passage_within_the_selected_paragraphs(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "前\n後\n前\n後", "別");
    let pane = win.pane(cx, 0);
    pane.update(cx, |p, cx| assert!(p.select_in(&f.a, Pos::new(2, 0)..Pos::new(3, 3), cx)));
    win.press(cx, "ctrl-h");
    assert_eq!(find_count(cx, &pane).map(|c| c.1), Some(2));
    pane.update(cx, |p, cx| p.toggle_within(cx));
    assert_eq!(find_count(cx, &pane), Some((Some(0), 1)));
    let input = pane.read_with(cx, |p, _| p.replace_input().unwrap().clone());
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value("合", w, cx)));
    pane.update(cx, |p, cx| p.replace_one(cx));
    win.settle(cx);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "前\n後\n合");
    win.close(cx);
}

#[gpui::test]
fn a_short_split_reveals_replace_all_before_changing_the_text(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "雨の雨", "晴れ");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    cx.simulate_window_resize(win.window, size(px(960.0), px(600.0)));
    win.press(cx, "secondary-\\ secondary-shift-\\");
    win.settle(cx);
    win.press(
        cx,
        if cfg!(target_os = "macos") { "cmd-up shift-right cmd-alt-f" } else { "ctrl-home shift-right ctrl-h" },
    );
    win.type_text(cx, "雪");
    win.settle(cx);
    let doc = win.doc(cx, 0);
    win.press(cx, "secondary-enter");
    assert_eq!(text(cx, &doc), "雨の雨");
    win.settle(cx);
    win.press(cx, "secondary-enter");
    assert_eq!(text(cx, &doc), "雪の雪");
    win.close(cx);
}

#[gpui::test]
fn replace_all_within_the_selection(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "猫と猫\n猫と猫", "犬");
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
fn find_passage_follows_edits_and_survives_reopening_and_an_empty_query(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "雨\n雨雨\n雨", "朝");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    pane.update(cx, |p, cx| assert!(p.select_in(&f.a, Pos::new(1, 0)..Pos::new(1, 6), cx)));
    win.press(cx, "secondary-f");
    win.type_text(cx, "雨");
    win.focus_pane(cx, 0);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-up" } else { "ctrl-home" });
    win.press(cx, "enter");
    pane.update(cx, |p, cx| p.toggle_within(cx));
    assert_eq!(find_count(cx, &pane).unwrap().1, 2);
    win.press(cx, "f3");
    assert_eq!(selected(cx, &pane).0, (2, 0));
    win.press(cx, "secondary-f");
    win.press(cx, "backspace");
    win.type_text(cx, "雨");
    assert_eq!(find_count(cx, &pane).unwrap().1, 2);
    win.close(cx);
}

#[gpui::test]
fn replace_all_skips_unchanged_matches_in_snapshots_and_undo(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "｜ガラス《がらす》", "カ\u{3099}ラス");
    let win = open(cx, &f.root);
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    let pane = win.pane(cx, 0);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-alt-f" } else { "ctrl-h" });
    win.type_text(cx, "ガラス");
    assert_eq!(find_count(cx, &pane).unwrap().1, 2);
    replace_all(cx, &win, &pane, "ガラス");
    assert_eq!(win.written(cx, &f.b), "ガラス");
    assert!(auto_snapshots(cx, &win, &f.a).is_empty(), "the annotated match was already identical");
    assert_eq!(auto_snapshots(cx, &win, &f.b), [(Some(Reason::Replace), "カ\u{3099}ラス".into())]);
    replace_all(cx, &win, &pane, "ガラス");
    assert_eq!(auto_snapshots(cx, &win, &f.b).len(), 1);
    win.focus_pane(cx, 0);
    win.press(cx, "secondary-z");
    assert_eq!(win.written(cx, &f.b), "カ\u{3099}ラス");
    win.close(cx);
}

#[gpui::test]
fn replace_all_across_the_continuous_view(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "猫一", "猫二");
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
    assert_eq!(win.items(cx), [Some(f.b.clone())], "Undo stays in the scene with the caret");
    win.close(cx);
}

#[gpui::test]
fn readings_are_found_but_not_replaced(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "｜猫《ねこ》とねこ", "犬");
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().unwrap().clone());
    let query = Query { text: "ねこ".into(), opts: QueryOptions { include_ruby: true, ..Default::default() } };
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
fn replacing_one_match_is_writing_and_replace_all_is_not(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "猫と猫と猫", "犬");
    let project = win.project(cx);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().unwrap().clone());
    let query = Query::new("猫");
    editor.update(cx, |e, cx| e.set_find(Some(FindQuery { matcher: Matcher::new(&query).unwrap(), within: None }), cx));
    assert!(editor.update(cx, |e, cx| e.replace_match(0, "犬犬", cx)));
    cx.run_until_parked();
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 1);
    assert_eq!(project.read_with(cx, |p, _| p.session().added().no_whitespace), 2);

    assert_eq!(editor.update(cx, |e, cx| e.replace_all("狐", cx)), 2);
    cx.run_until_parked();
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "犬犬と狐と狐");
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 1, "replace all is left out");
    win.close(cx);
}

#[gpui::test]
fn a_large_selection_does_not_fill_the_search_fields(cx: &mut TestAppContext) {
    let (f, win) = story(cx, &format!("先\n{}", "あ".repeat(1023)), "別");
    let pane = win.pane(cx, 0);
    win.press(cx, "ctrl-a ctrl-f");
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some(String::new()));
    win.type_text(cx, "先");
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-a ctrl-h");
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)).as_deref(), Some("先"));
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-a ctrl-shift-f");
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let asked = search.read_with(cx, |s, cx| s.query_input().read(cx).value().to_string());
    assert_eq!(asked, "先", "the bar's words go on, and not the selection");
    pane.update(cx, |p, cx| {
        assert!(p.select_in(&f.a, Pos::new(0, 0)..Pos::new(1, 1022 * 3), cx));
        assert_eq!(p.selected_phrase(cx), Some(format!("先\\n{}", "あ".repeat(1022))));
    });
    win.close(cx);
}

#[gpui::test]
fn a_passage_can_be_found_replaced_and_recalled(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "前一\n二後", "別");
    let pane = win.pane(cx, 0);
    pane.update(cx, |p, cx| assert!(p.select_in(&f.a, Pos::new(0, 3)..Pos::new(1, 3), cx)));
    win.press(cx, "ctrl-shift-f");
    win.settle(cx);
    win.press(cx, "enter");
    assert_eq!(selected(cx, &pane), ((0, 3), (1, 3)));
    assert_eq!(find_count(cx, &pane), Some((Some(0), 1)));
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-h");
    replace_all(cx, &win, &pane, "合");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "前合後");
    let replaced_selection = selected(cx, &pane);
    win.focus_pane(cx, 0);
    win.press(cx, "escape ctrl-z");
    assert_eq!(text(cx, &doc), "前一\n二後");
    win.press(cx, "ctrl-shift-z");
    win.settle(cx);
    assert_eq!(text(cx, &doc), "前合後");
    assert_eq!(selected(cx, &pane), replaced_selection);
    win.press(cx, "ctrl-z");
    win.press(cx, "ctrl-shift-f ctrl-a backspace");
    win.type_text(cx, "unfinished");
    win.settle(cx);
    win.click_on(cx, "find.history");
    win.settle(cx);
    win.press(cx, "down enter");
    win.settle(cx);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    assert_eq!(search.read_with(cx, |s, _| s.results().len()), 1);
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.open(None, true, w, cx)));
    win.settle(cx);
    win.click_on(cx, "find.replace_history");
    win.settle(cx);
    win.press(cx, "down enter");
    win.settle(cx);
    assert_eq!(search.read_with(cx, |s, cx| s.replace_input().read(cx).value().to_string()), "合");
    win.close(cx);
}

#[gpui::test]
fn reveal_falls_back_to_the_pane_and_clears_the_tree_filter(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.project(cx).update(cx, |m, cx| {
        m.command(cx, |p| p.move_items(&[f.b.clone()], Place::LastIn(f.a.clone()))).unwrap();
    });
    win.open_item(cx, &f.b);
    let tree = win.tree(cx);
    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("missing", w, cx)));
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "absent");
    win.settle(cx);
    win.choose_finder(cx, FinderKind::Commands, "Reveal in Tree");
    win.settle(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);
    tree.read_with(cx, |t, cx| {
        assert!(t.filter_input().read(cx).value().is_empty());
        assert!(t.expanded().contains(&f.a));
        assert_eq!(t.selection(cx), [f.b.clone()]);
    });
    win.close(cx);
}

#[gpui::test]
fn reveal_from_a_collection_member_menu(cx: &mut TestAppContext) {
    use ruqoku_core::collections::CollectionRef;

    let (f, win) = start(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "四五");
    win.settle(cx);
    win.click_on(cx, "spine-collections");
    let panel = win.ws.read_with(cx, |ws, _| ws.collections().clone());
    panel.update(cx, |p, cx| p.select_collection(CollectionRef::SearchResults, cx));
    win.settle(cx);
    win.right_click_on(cx, selector("col-member", &f.b));
    win.choose_from_menu(cx, &["Open item", "Open in other pane", "Reveal in Tree"]);
    win.settle(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);
    assert_eq!(win.tree(cx).read_with(cx, |t, cx| t.selection(cx)), [f.b.clone()]);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn revealing_a_result_does_not_open_it(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "四五");
    win.settle(cx);
    win.choose_finder(cx, FinderKind::Commands, "Reveal in Tree");
    win.settle(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);
    assert_eq!(win.tree(cx).read_with(cx, |t, cx| t.selection(cx)), [f.b.clone()]);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn project_search_opens_matches(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "猫と犬", "犬と猫と猫");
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

    win.press(cx, "ctrl-f");
    win.type_text(cx, "猫と");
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
    let pane = win.pane(cx, 0);
    let marked = |cx: &mut TestAppContext| pane.read_with(cx, |p, cx| p.find_text(cx));
    assert_eq!(marked(cx).as_deref(), Some("一"), "the row opens with the query it was found by");
    cx.run_until_parked();
    assert_eq!(marked(cx).as_deref(), Some("四"), "and follows the search once that has its results");
    search.read_with(cx, |s, _| {
        assert_eq!(s.results()[0].id, f.b);
        assert_eq!(s.searched().unwrap().text, "四");
    });
    win.close(cx);
}

#[gpui::test]
fn project_search_results_follow_edits(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "猫と犬", "犬と猫");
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
fn project_search_caps_edits_and_refills_after_undo(cx: &mut TestAppContext) {
    use ruqoku_ui::search::MAX_HITS;
    let last = "の".repeat(MAX_HITS - 1);
    let f = fixture_with(cx, "の", &last);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "の");
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let counts = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        search.read_with(cx, |s, _| s.results().iter().map(|r| r.hits.len()).collect::<Vec<_>>())
    };
    assert_eq!(counts(cx), [1, MAX_HITS - 1]);
    win.focus_pane(cx, 0);
    win.type_text(cx, "の");
    assert_eq!(counts(cx), [2, MAX_HITS - 2]);
    win.press(cx, "ctrl-z");
    assert_eq!(counts(cx), [1, MAX_HITS - 1]);
    win.close(cx);
}

#[gpui::test]
fn the_place_field_goes_to_titles(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.click_on(cx, "pane-title");
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().cloned()).expect("the list of titles");
    assert_eq!(finder.read_with(cx, |f, _| f.kind()), FinderKind::Items);
    win.type_text(cx, "B");
    cx.run_until_parked();
    win.press(cx, "enter");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.close(cx);
}

#[gpui::test]
fn a_synopsis_match_is_selected_in_the_inspector(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "犬", "犬");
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
fn replace_preview_wraps_both_sides_of_long_dialogue(cx: &mut TestAppContext) {
    let phrase = "「返事はいらない。この先の朝を一つ、封筒に入れてください」".repeat(3);
    let f = fixture_with(cx, &phrase, "朝");
    let win = open(cx, &f.root);
    win.press(cx, "ctrl-shift-f");
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.open(Some(phrase.clone()), true, w, cx)));
    win.settle(cx);
    let with = search.read_with(cx, |s, _| s.replace_input().clone());
    win.with(cx, |w, cx| {
        with.update(cx, |s, cx| {
            s.set_value(phrase.replace('「', "『").replace('」', "』"), w, cx);
            s.focus(w, cx);
        })
    });
    win.press(cx, "enter");
    win.settle(cx);
    let row = win.bounds_of(cx, "replace-text-0-0");
    let dialog = win.bounds_of(cx, "replace-dialog");
    assert!(row.right() <= dialog.right() && row.size.height >= px(120.), "{row:?} in {dialog:?}");
    win.close(cx);
}

fn restored_indent(cx: &mut TestAppContext) -> (Fixture, Win) {
    let (f, win) = story(cx, "雨\n　", "晴れ");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-down enter" } else { "ctrl-end enter" });
    win.type_text(cx, "雪");
    win.press(cx, "secondary-z");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "雨\n　\n　");
    assert_eq!(doc.read_with(cx, |d, _| d.buffer().blank_on_save()), [2]);
    (f, win)
}

#[gpui::test]
fn replace_in_project_joins_skip_only_the_unused_automatic_indent(cx: &mut TestAppContext) {
    let (f, win) = restored_indent(cx);
    let path = text_path(&f, &f.a);
    let doc = win.doc(cx, 0);
    win.press(cx, "secondary-shift-f");
    win.type_text(cx, r"\n");
    preview_replacing(cx, &win, "");
    win.click_popup(cx, "replace-confirm");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨　\n");
    assert_eq!(text(cx, &doc), "雨　");
    assert!(auto_snapshots(cx, &win, &f.a).contains(&(Some(Reason::Replace), "雨\n　\n".into())));

    let project = win.project(cx);
    project.update(cx, |m, cx| m.undo_tree(false, cx)).unwrap().unwrap();
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n\n");
    assert_eq!(text(cx, &doc), "雨\n　\n");
    project.update(cx, |m, cx| m.undo_tree(true, cx)).unwrap().unwrap();
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨　\n");
    win.close(cx);
}

#[gpui::test]
fn a_real_space_written_over_a_provisional_indent_invalidates_the_project_preview(cx: &mut TestAppContext) {
    let (f, win) = restored_indent(cx);
    let path = text_path(&f, &f.a);
    win.flush(cx);
    win.press(cx, "secondary-shift-f");
    win.type_text(cx, r"\n");
    preview_replacing(cx, &win, "");
    let theirs = "雨\n　\n　\n";
    fs::write(&path, theirs).unwrap();
    outside(cx, &win, std::slice::from_ref(&path));
    win.settle(cx);
    win.click_popup(cx, "replace-confirm");
    win.flush(cx);
    assert_eq!(fs::read_to_string(path).unwrap(), theirs);
    assert!(win.notice_texts(cx).contains(&cx.update(|cx| cx.t_args("replace.changed", &[("n", "1")]))));
    win.close(cx);
}

#[gpui::test]
fn a_manual_snapshot_keeps_the_typed_space_but_not_the_restored_indent(cx: &mut TestAppContext) {
    let (f, win) = restored_indent(cx);
    win.press(cx, "secondary-shift-s");
    win.flush(cx);
    win.project(cx).read_with(cx, |m, _| {
        let snapshots = m.project().snapshots(&f.a);
        let snapshot = snapshots.list().into_iter().find(|s| s.kind == SnapshotKind::Manual).unwrap();
        assert_eq!(snapshots.read(&snapshot.id).unwrap().plain_text(), "雨\n　\n");
    });
    win.press(cx, "secondary-shift-z");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "雨\n　\n　雪");
    win.close(cx);
}

#[gpui::test]
fn typing_over_a_selected_auto_indent_updates_the_file_even_when_the_glyph_matches(cx: &mut TestAppContext) {
    let (f, win) = restored_indent(cx);
    let path = text_path(&f, &f.a);
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n\n");
    win.select(cx, 0, Pos::new(2, 0)..Pos::new(2, "　".len()));
    win.press(cx, "tab");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n　\n");
    win.press(cx, "secondary-z");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n\n");
    win.press(cx, "secondary-shift-z");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n　\n");
    win.close(cx);
}

#[gpui::test]
fn redoing_formatting_saves_only_the_typed_indent(cx: &mut TestAppContext) {
    let (f, win) = restored_indent(cx);
    let path = text_path(&f, &f.a);
    win.dispatch(cx, ruqoku_editor::actions::FormatIndentation);
    win.flush(cx);
    let formatted = fs::read_to_string(&path).unwrap();
    assert_eq!(formatted, "　雨\n　\n\n");
    win.press(cx, "secondary-z");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n\n");
    win.press(cx, "secondary-shift-z");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), formatted);
    win.close(cx);
}

#[gpui::test]
fn replace_all_counts_and_saves_an_explicit_space_over_an_automatic_one(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "雨", "晴れ");
    let path = text_path(&f, &f.a);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-down enter" } else { "ctrl-end enter" });
    win.type_text(cx, "雪");
    win.press(cx, "secondary-z");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n\n");

    let pane = win.pane(cx, 0);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-alt-f" } else { "ctrl-h" });
    win.type_text(cx, r"\n");
    replace_all(cx, &win, &pane, r"\n　");
    assert!(win.notice_texts(cx).contains(&cx.update(|cx| cx.t_args("find.replaced", &[("n", "1")]))));
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n");
    assert!(auto_snapshots(cx, &win, &f.a).contains(&(Some(Reason::Replace), "雨\n".into())));
    win.focus_pane(cx, 0);
    win.press(cx, "secondary-z");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n\n");
    win.press(cx, "secondary-shift-z");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "雨\n　\n");
    win.close(cx);
}

#[gpui::test]
fn replace_all_snapshot_omits_the_provisional_indent_but_editor_undo_restores_it(cx: &mut TestAppContext) {
    let (f, win) = restored_indent(cx);
    let pane = win.pane(cx, 0);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-alt-f" } else { "ctrl-h" });
    win.type_text(cx, r"\n");
    replace_all(cx, &win, &pane, "");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "雨　");
    let saved = auto_snapshots(cx, &win, &f.a);
    assert!(saved.contains(&(Some(Reason::Replace), "雨\n　\n".into())), "{saved:?}");
    win.focus_pane(cx, 0);
    win.press(cx, "secondary-z");
    assert_eq!(doc.read_with(cx, |d, _| d.buffer().blank_on_save()), [2]);
    win.close(cx);
}

#[gpui::test]
fn replace_in_project_after_a_preview(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "猫と犬", "犬と猫と猫");
    let original = notation::read_document("犬と猫と猫");
    let range = Pos::new(0, "犬と猫と".len())..original.end();
    let note = Comment::new(&original, range, ruqoku_core::comments::Kind::REVISION, "二匹目".into());
    write_comments(&f, &[(&f.b, std::slice::from_ref(&note))]);
    {
        let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        p.save_plain(&f.b, TextKind::Synopsis, "猫の話");
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win = open(cx, &f.root);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.b, false, w, cx));
    win.press(cx, "secondary-shift-f");
    win.type_text(cx, "猫");
    cx.run_until_parked();
    preview_replacing(cx, &win, "狐");
    let preview = win.ws.read_with(cx, |ws, _| ws.replace_preview().cloned()).expect("a preview");
    let lines: Vec<(ItemId, usize)> =
        preview.read_with(cx, |p, _| p.items().iter().map(|it| (it.id.clone(), it.lines.len())).collect());
    assert_eq!(lines, [(f.a.clone(), 1), (f.b.clone(), 3)], "B's synopsis too");

    win.click_popup(cx, "replace-item-0");
    assert!(!preview.read_with(cx, |p, _| p.items()[0].checked));
    win.click_popup(cx, "replace-confirm");
    assert!(win.ws.read_with(cx, |ws, _| ws.replace_preview().is_none()));
    let project = win.project(cx);
    let body = |cx: &mut TestAppContext, id: &ItemId| {
        project.read_with(cx, |m, cx| m.current_body(id, cx).unwrap().plain_text())
    };
    assert_eq!(body(cx, &f.a), "猫と犬", "A was left unchecked");
    assert_eq!(body(cx, &f.b), "犬と狐と狐");
    let current = |cx: &mut TestAppContext| {
        project.read_with(cx, |m, cx| m.open_doc(&f.b).unwrap().read(cx).comments()[0].clone())
    };
    let updated = current(cx);
    assert_eq!(updated.range(), note.range());
    assert_eq!(updated.quote, "狐");
    let synopsis = project.read_with(cx, |m, _| m.project().plain_file(&f.b, TextKind::Synopsis).read().unwrap());
    assert_eq!(synopsis, "狐の話");

    let ms = win.manuscript(cx);
    win.show_root(cx, &ms);
    win.redraw(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);
    win.focus_tree(cx);
    win.press(cx, "secondary-z");
    assert_eq!(body(cx, &f.b), "犬と猫と猫", "the tree undoes the replace");
    assert_eq!(current(cx), note);
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(p.comments_file(&f.b).read_checked().unwrap(), [note]);
    assert_eq!(p.plain_file(&f.b, TextKind::Synopsis).read().unwrap(), "猫の話");
    assert!(p.snapshots(&f.a).list().is_empty());
    let replaced = p.snapshots(&f.b).list().into_iter().filter(|s| s.reason == Some(Reason::Replace)).count();
    assert_eq!(replaced, 1, "B was snapshotted before the replace");
}

#[gpui::test]
fn replace_in_project_reports_unreadable_notes_separately_from_stale_previews(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "abcと猫", "abcと犬");
    let path = attachments(&f, &f.a).join("comments.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[[broken").unwrap();
    let win = open(cx, &f.root);
    win.press(cx, "secondary-shift-f");
    win.type_text(cx, "abc");
    cx.run_until_parked();
    preview_replacing(cx, &win, "xyz");
    win.click_popup(cx, "replace-confirm");
    flush(cx, &win);
    let said = win.notice_texts(cx);
    let damaged = cx.update(|cx| cx.t_args("replace.unreadable_comments", &[("n", "1")]));
    assert!(said.contains(&damaged), "{said:?}");
    assert!(!said.contains(&cx.update(|cx| cx.t_args("replace.changed", &[("n", "1")]))));
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), "abcと猫\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), "[[broken");
    assert_eq!(fs::read_to_string(text_path(&f, &f.b)).unwrap(), "xyzと犬\n");
    fs::write(&path, "").unwrap();
    outside(cx, &win, &[path]);
    win.settle(cx);
    preview_replacing(cx, &win, "xyz");
    win.click_popup(cx, "replace-confirm");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), "xyzと猫\n");
    assert!(!win.notice_texts(cx).contains(&damaged), "the retry succeeded");
    win.close(cx);
}

#[gpui::test]
fn replace_in_project_leaves_a_file_of_another_encoding_alone(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "", "abcと犬");
    // abcと猫 in Shift_JIS.
    let sjis = b"abc\x82\xC6\x94\x4C\r\n";
    let path = text_path(&f, &f.a);
    fs::write(&path, sjis).unwrap();
    let win = open(cx, &f.root);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "abc");
    cx.run_until_parked();
    preview_replacing(cx, &win, "xyz");
    let preview = win.ws.read_with(cx, |ws, _| ws.replace_preview().cloned()).expect("a preview");
    let shown: Vec<ItemId> = preview.read_with(cx, |p, _| p.items().iter().map(|it| it.id.clone()).collect());
    assert_eq!(shown, std::slice::from_ref(&f.b));
    let why = cx.update(|cx| cx.t_args("replace.not_utf8", &[("n", "1")]));
    assert!(win.notice_texts(cx).contains(&why), "the preview says what it left out");
    win.click_popup(cx, "replace-confirm");
    flush(cx, &win);
    assert_eq!(fs::read(&path).unwrap(), sjis);
    assert_eq!(fs::read_to_string(text_path(&f, &f.b)).unwrap(), "xyzと犬\n");

    // Merging would join its placeholders into another document.
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::Merge), cx));
    cx.run_until_parked();
    flush(cx, &win);
    let why = cx.update(|cx| cx.t("tree.error.not_utf8"));
    let said = win.notice_texts(cx);
    assert!(said.contains(&why), "{said:?}");
    assert_eq!(fs::read(&path).unwrap(), sjis);
    win.close(cx);
}

/// A sync tool writes to a closed document while the preview is open.
#[gpui::test]
fn replace_in_project_leaves_what_changed_while_its_preview_was_open(cx: &mut TestAppContext) {
    changed_under_its_preview(cx, false);
}

#[gpui::test]
fn replace_in_project_leaves_an_open_document_reloaded_under_its_preview(cx: &mut TestAppContext) {
    changed_under_its_preview(cx, true);
}

fn changed_under_its_preview(cx: &mut TestAppContext, shown: bool) {
    let f = fixture_with(cx, "abcと猫", "abcと犬");
    let win = open(cx, &f.root);
    win.open_item(cx, if shown { &f.b } else { &f.a });
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "abc");
    cx.run_until_parked();
    preview_replacing(cx, &win, "xyz");
    assert!(win.ws.read_with(cx, |ws, _| ws.replace_preview().is_some()));
    let path = text_path(&f, &f.b);
    fs::write(&path, "abcと犬\n別の端末で書いた\n").unwrap();
    outside(cx, &win, std::slice::from_ref(&path));
    cx.run_until_parked();
    win.click_popup(cx, "replace-confirm");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "abcと犬\n別の端末で書いた\n");
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), "xyzと猫\n");
    let said = win.notice_texts(cx);
    let want = cx.update(|cx| {
        let items = cx.t_args("tree.n_items", &[("n", "1")]);
        [cx.t_args("replace.changed", &[("n", "1")]), cx.t_args("replace.done", &[("n", "1"), ("items", &items)])]
    });
    assert!(want.iter().all(|w| said.contains(w)), "{said:?}");
    win.close(cx);
}

#[gpui::test]
fn trash_text_is_marked_and_protected_until_restored_even_after_reopening(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let id = std::slice::from_ref(&f.a);
    win.focus_pane(cx, 0);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::TreeTrash), cx));
    let try_typing = |win: &Win, cx: &mut TestAppContext| {
        win.settle(cx);
        assert!(win.shown(cx, "doc-in-trash"));
        assert!(!win.shown(cx, "doc-locked"));
        win.focus_pane(cx, 0);
        win.press(cx, "end");
        win.type_text(cx, "X");
        let doc = win.doc(cx, 0);
        assert_eq!(text(cx, &doc), "一二三");
        assert!(win.notice_texts(cx).contains(&cx.update(|cx| cx.t("tree.error.in_trash"))));
    };
    try_typing(&win, cx);
    win.close(cx);
    let win = open(cx, &f.root);
    try_typing(&win, cx);
    win.tree(cx).update(cx, |t, cx| t.restore(id, cx));
    win.focus_pane(cx, 0);
    win.press(cx, "end");
    win.type_text(cx, "X");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "一二三X");
    assert!(!win.shown(cx, "doc-in-trash"));
    win.close(cx);
}

#[gpui::test]
fn a_locked_document_takes_no_edits_until_unlocked(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "猫と犬", "犬");
    let doc = win.doc(cx, 0);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockDocument), cx));
    win.redraw(cx);
    assert!(
        doc.read_with(cx, |m, _| m.buffer().lock() == Some(TextLock::Manual)),
        "the command locks the document in the pane"
    );
    assert!(win.shown(cx, selector("tree-locked", &f.a)), "the tree marks it");
    assert!(!win.shown(cx, selector("tree-locked", &f.b)));
    assert!(win.shown(cx, "doc-locked"), "so does the pane's header");

    win.press(cx, "end");
    win.type_text(cx, "X");
    win.press(cx, "backspace");
    win.press(cx, "enter");
    assert_eq!(text(cx, &doc), "猫と犬");
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let said = notices.read_with(cx, |n, cx| n.list().iter().filter(|n| n.text == cx.t("doc.locked_hint")).count());
    assert_eq!(said, 1, "each refused key says why, in one notice");
    win.press(cx, "ctrl-a");
    win.press(cx, "ctrl-c");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("猫と犬"), "copying still works");
    flush(cx, &win);
    assert!(Project::open_unlocked(&f.root, Lang::En).unwrap().is_locked(&f.a), "the lock is saved");

    win.click_on(cx, "doc-locked");
    assert!(doc.read_with(cx, |m, _| m.buffer().lock().is_none()), "the header's lock unlocks it");
    assert!(!win.shown(cx, "doc-locked"));
    win.focus_pane(cx, 0);
    win.press(cx, "end");
    win.type_text(cx, "X");
    assert_eq!(text(cx, &doc), "猫と犬X");
    win.close(cx);
}

#[gpui::test]
fn the_tree_menu_locks_and_unlocks_a_document(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.with(cx, frame);
    let row = win.bounds_of(cx, selector("tr", &f.a)).center();
    let choose_lock = |cx: &mut TestAppContext, label: &str| {
        win.right_click_at(cx, row);
        let entries = [
            "Open in",
            "New document",
            "New child document",
            "Save document as template…",
            "New document from template…",
            "New folder",
            "Import image…",
            "Link image instead of copying…",
            "Import PDF…",
            "Add web page…",
            "Rename",
            "Duplicate",
            "Convert to folder",
            label,
        ];
        win.choose_from_menu(cx, &entries);
    };
    choose_lock(cx, "Lock");
    let project = win.project(cx);
    assert!(project.read_with(cx, |m, _| m.project().is_locked(&f.a)));
    assert!(!project.read_with(cx, |m, _| m.project().is_locked(&f.b)));
    choose_lock(cx, "Unlock");
    assert!(!project.read_with(cx, |m, _| m.project().is_locked(&f.a)));
    win.close(cx);
}

fn set_custom(p: &mut Project, id: &ItemId, field: &str, value: CustomValue) {
    p.set_meta(std::slice::from_ref(id), MetaChange::Custom { field: field.into(), value: Some(value) }).unwrap();
}

fn change_pages<'a>(f: &Fixture, changes: impl IntoIterator<Item = (&'a [ItemId], MetaChange)>) {
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    for (ids, change) in changes {
        p.set_meta(ids, change).unwrap();
    }
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

fn name_pages(f: &Fixture, titles: &[&str]) -> (ItemId, Vec<ItemId>) {
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let research = p.manifest().research.clone();
    let folder = p.create_item(ItemKind::Folder, "Cast", Place::LastIn(research)).unwrap();
    p.set_meta(std::slice::from_ref(&folder), MetaChange::RecogniseNames(true)).unwrap();
    let pages = titles.iter().map(|t| p.create_item(ItemKind::Text, t, Place::LastIn(folder.clone())).unwrap()).collect();
    p.queue().flush(Duration::from_secs(5)).unwrap();
    (folder, pages)
}

fn underline_every_name(cx: &mut TestAppContext) {
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.underline_every_name = true));
}

impl Win {
    fn underlined(&self, cx: &mut TestAppContext, i: usize) -> Vec<String> {
        let editor = self.pane(cx, i).read_with(cx, |p, _| p.editor().cloned()).expect("an editor");
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(820.0)));
        let mut marks = self.with(cx, |w, cx| editor.update(cx, |e, cx| e.name_marks(bounds, w, cx)));
        marks.dedup_by(|a, b| (a.start, a.end) == (b.start, b.end));
        editor.read_with(cx, |e, cx| {
            let text = |m: &ruqoku_editor::NameMark| {
                let para = e.source(m.start.src).read(cx).doc().para(m.start.pos.para).text.clone();
                para[m.start.pos.off..m.end.pos.off].to_string()
            };
            marks.iter().map(text).collect()
        })
    }
}

#[gpui::test]
fn open_documents_underline_names_as_the_pages_change(cx: &mut TestAppContext) {
    setup(cx);
    underline_every_name(cx);
    let f = fixture_texts("東京から来た彼女", "彼女は東京へ");
    let (folder, pages) = name_pages(&f, &["東京"]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    assert_eq!(win.underlined(cx, 0), ["東京"]);

    let project = win.project(cx);
    let index = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.names().clone());
    let before = index(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.b, "乙")).unwrap());
    assert!(Arc::ptr_eq(&before, &index(cx)), "a change to no name page keeps the index, and what views found with it");

    let names = PageNames { aliases: vec![Alias { text: "彼女".into(), ..Alias::default() }], ..PageNames::default() };
    let tokyo = std::slice::from_ref(&pages[0]);
    project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(tokyo, MetaChange::Names(names))).unwrap());
    cx.run_until_parked();
    assert_eq!(win.underlined(cx, 0), ["東京", "彼女"], "an alias added is underlined in the open document");

    let cast = std::slice::from_ref(&folder);
    project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(cast, MetaChange::RecogniseNames(false))).unwrap());
    cx.run_until_parked();
    assert!(win.underlined(cx, 0).is_empty(), "a folder no longer marked takes its pages' names away");
    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(win.underlined(cx, 0), ["東京", "彼女"], "the tree's undo brings them back");

    let manuscript = win.manuscript(cx);
    emit(cx, &win, TreeEvent::OpenContinuous(vec![manuscript]));
    assert_eq!(win.sources(cx, 0), 2);
    assert_eq!(win.underlined(cx, 0), ["東京", "彼女", "彼女", "東京"], "the Continuous view underlines every document");
    win.close(cx);
}

#[gpui::test]
fn a_name_is_written_at_the_caret_by_typing_its_reading(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let f = fixture_with(cx, "", "四五");
    let (_, pages) = name_pages(&f, &["蒼穹", "宙"]);
    let names = |reading: &str, ruby: bool, aliases: Vec<Alias>| {
        MetaChange::Names(PageNames { reading: Some(reading.into()), ruby, aliases, ..PageNames::default() })
    };
    let sky = Alias { text: "空".into(), reading: Some("そら".into()), ..Alias::default() };
    change_pages(
        &f,
        [(&pages[..1], names("そうきゅう", true, vec![sky])), (&pages[1..], names("そら", false, Vec::new()))],
    );
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let written = |cx: &mut TestAppContext| doc.read_with(cx, |m, _| notation::write_document(m.doc()).trim_end().to_string());
    let finder = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.finder().cloned());
    let rows = |cx: &mut TestAppContext| {
        let f = finder(cx).expect("the names");
        f.read_with(cx, |f, _| f.rows().iter().map(|r| r.map(str::to_string)).collect::<Vec<_>>())
    };

    win.press(cx, "ctrl-j");
    assert_eq!(rows(cx).len(), 3, "every name, before anything is typed");
    win.type_text(cx, "ソ");
    assert_eq!(
        rows(cx),
        [["蒼穹", "《そうきゅう》", "蒼穹"], ["空", "そら", "蒼穹"], ["宙", "そら", "宙"]],
        "each name with its reading and page, by reading"
    );
    win.type_text(cx, "うき");
    assert_eq!(rows(cx).len(), 1);
    win.press(cx, "enter");
    assert!(finder(cx).is_none() && win.editor_focused(cx, 0));
    assert_eq!(written(cx), "　｜蒼穹《そうきゅう》", "the first time in the document, with its ruby");

    win.type_text(cx, "と");
    win.press(cx, "ctrl-j");
    win.type_text(cx, "そう");
    win.press(cx, "enter");
    assert_eq!(written(cx), "　｜蒼穹《そうきゅう》と蒼穹", "later, without");

    win.press(cx, "shift-left");
    win.press(cx, "ctrl-j");
    win.type_text(cx, "そら");
    win.press(cx, "down enter");
    assert_eq!(written(cx), "　｜蒼穹《そうきゅう》と蒼宙", "over the selection, and a name without the switch has no ruby");
    win.press(cx, "ctrl-z");
    assert_eq!(written(cx), "　｜蒼穹《そうきゅう》と蒼穹", "one step undoes it");

    win.press(cx, "ctrl-j");
    let input = finder(cx).expect("the names").read_with(cx, |f, _| f.input().clone());
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "そう", None, w, cx)));
    assert_eq!(rows(cx).len(), 1, "a reading still being composed narrows the list");
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.replace_text_in_range(None, "穹", w, cx)));
    assert_eq!(rows(cx).len(), 1, "part of a name finds it too");
    win.press(cx, "escape");
    assert!(finder(cx).is_none() && win.editor_focused(cx, 0));
    assert_eq!(written(cx), "　｜蒼穹《そうきゅう》と蒼穹", "Escape writes nothing");
    win.close(cx);
}

#[gpui::test]
fn names_get_their_ruby_after_a_review_in_open_and_closed_documents(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{RubyNamesInDocument, RubyNamesInManuscript};
    use ruqoku_ui::replace_preview::Tick;
    let f = fixture_with(cx, "蒼穹を見た。蒼穹は青い。", "天の｜蒼穹《あおぞら》。蒼穹だ。");
    let (_, pages) = name_pages(&f, &["蒼穹"]);
    let heaven = Alias { text: "天".into(), reading: Some("あま".into()), ruby: true };
    let names = PageNames { reading: Some("そら".into()), ruby: true, aliases: vec![heaven], ..PageNames::default() };
    change_pages(&f, [(pages.as_slice(), MetaChange::Names(names))]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let review = |cx: &mut TestAppContext, action: Box<dyn gpui::Action>| {
        win.with(cx, |w, cx| w.dispatch_action(action, cx));
        cx.run_until_parked();
        win.ws.read_with(cx, |ws, _| ws.ruby_review().cloned())
    };
    let listed = |cx: &mut TestAppContext, preview: &Entity<ruqoku_ui::replace_preview::ReplacePreview>| {
        preview.read_with(cx, |p, _| {
            let line = |l: &ruqoku_ui::replace_preview::PreviewLine| {
                let text = format!("{}{}{}", &l.excerpt[..l.old.end], l.with, &l.excerpt[l.old.end..]);
                (text, l.tick.clone())
            };
            p.items().iter().map(|it| (it.id.clone(), it.lines.iter().map(line).collect::<Vec<_>>())).collect::<Vec<_>>()
        })
    };
    let s = |s: &str| s.to_string();
    let other = Tick::Listed(s("Has other ruby"));

    let preview = review(cx, Box::new(RubyNamesInDocument)).expect("the places in this document");
    assert_eq!(listed(cx, &preview), [(f.a.clone(), vec![(s("蒼穹《そら》を見た。蒼穹は青い。"), Tick::Own(true))])]);
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_none()) && win.editor_focused(cx, 0));
    assert_eq!(win.written(cx, &f.a), "蒼穹を見た。蒼穹は青い。", "nothing changes until the places are taken");

    let preview = review(cx, Box::new(RubyNamesInManuscript)).expect("the places in the Manuscript");
    assert_eq!(
        listed(cx, &preview),
        [
            (f.a.clone(), vec![(s("蒼穹《そら》を見た。蒼穹は青い。"), Tick::Own(true))]),
            (
                f.b.clone(),
                vec![
                    (s("天《あま》の蒼穹。蒼穹だ。"), Tick::Own(true)),
                    (s("天の｜蒼穹《あおぞら》。蒼穹だ。"), other.clone()),
                    (s("天の蒼穹。蒼穹《そら》だ。"), Tick::Own(true)),
                ]
            ),
        ],
        "the first place of each name in each document, and one with other ruby listed"
    );
    win.click_popup(cx, "replace-line-1-2");
    assert!(preview.read_with(cx, |p, _| p.items()[1].lines[2].tick == Tick::Own(false)));
    win.click_popup(cx, "replace-confirm");
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_none()));
    assert_eq!(win.written(cx, &f.a), "｜蒼穹《そら》を見た。蒼穹は青い。", "the open document");
    assert_eq!(
        win.written(cx, &f.b),
        "｜天《あま》の｜蒼穹《あおぞら》。蒼穹だ。",
        "the closed one, but not the place left out"
    );
    assert!(win.notice_texts(cx).contains(&s("Added ruby to 2 places in 2 documents")));

    let preview = review(cx, Box::new(RubyNamesInManuscript)).expect("the place left out");
    let only_b = |(id, _): &(ItemId, Vec<(String, Tick)>)| *id == f.b;
    assert!(listed(cx, &preview).iter().all(only_b));
    win.press(cx, "enter");
    assert_eq!(win.written(cx, &f.b), "｜天《あま》の｜蒼穹《あおぞら》。｜蒼穹《そら》だ。");

    let preview = review(cx, Box::new(RubyNamesInManuscript)).expect("the place with other ruby, still listed");
    assert_eq!(listed(cx, &preview), [(f.b.clone(), vec![(s("天の｜蒼穹《あおぞら》。蒼穹だ。"), other)])]);
    win.press(cx, "enter");
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_some()), "nothing to take");
    win.press(cx, "escape");
    assert_eq!(
        win.written(cx, &f.b),
        "｜天《あま》の｜蒼穹《あおぞら》。｜蒼穹《そら》だ。",
        "the third time changes nothing"
    );

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(
        win.written(cx, &f.b),
        "｜天《あま》の｜蒼穹《あおぞら》。蒼穹だ。",
        "the tree's undo takes back one review's ruby"
    );
    win.close(cx);
}

#[gpui::test]
fn the_notice_of_ruby_added_to_names_undoes_it(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::RubyNamesInManuscript;
    let f = fixture_with(cx, "蒼穹を見た。", "蒼穹だ。");
    let (_, pages) = name_pages(&f, &["蒼穹"]);
    let names = PageNames { reading: Some("そら".into()), ruby: true, ..PageNames::default() };
    change_pages(&f, [(pages.as_slice(), MetaChange::Names(names))]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(RubyNamesInManuscript), cx));
    cx.run_until_parked();
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_some()), "the places to choose from");
    win.press(cx, "enter");
    assert_eq!(
        (win.written(cx, &f.a), win.written(cx, &f.b)),
        ("｜蒼穹《そら》を見た。".to_string(), "｜蒼穹《そら》だ。".to_string())
    );
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let done = notices.read_with(cx, |n, _| {
        n.list().iter().find(|n| n.text == "Added ruby to 2 places in 2 documents").map(|n| n.action.clone())
    });
    let Some(Some(undo @ NoticeAction::UndoTree(_))) = done else { panic!("the notice offers Undo, not {done:?}") };
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(undo)));
    cx.run_until_parked();
    assert_eq!(win.written(cx, &f.a), "蒼穹を見た。", "Undo takes the ruby back in the open document");
    assert_eq!(win.written(cx, &f.b), "蒼穹だ。", "and in the closed one");
    win.close(cx);
}

#[gpui::test]
fn the_names_listed_to_insert_follow_the_pages_while_open(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "", "四五");
    let (_, pages) = name_pages(&f, &["蒼穹", "宙"]);
    let names = |reading: &str, aliases: Vec<Alias>| {
        MetaChange::Names(PageNames { reading: Some(reading.into()), aliases, ..PageNames::default() })
    };
    let sky = || vec![Alias { text: "空".into(), reading: Some("そら".into()), ..Alias::default() }];
    change_pages(&f, [(&pages[..1], names("そうきゅう", sky())), (&pages[1..], names("そら", Vec::new()))]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let written = |cx: &mut TestAppContext| doc.read_with(cx, |m, _| notation::write_document(m.doc()).trim_end().to_string());
    let labels = |cx: &mut TestAppContext| {
        let f = win.ws.read_with(cx, |ws, _| ws.finder().cloned()).expect("the names");
        f.read_with(cx, |f, _| f.rows().iter().map(|r| r[0].to_string()).collect::<Vec<_>>())
    };
    let project = win.project(cx);
    let first_page = std::slice::from_ref(&pages[0]);
    let alias = |cx: &mut TestAppContext, aliases: Vec<Alias>| {
        project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(first_page, names("そうきゅう", aliases))).unwrap());
        cx.run_until_parked();
    };

    win.press(cx, "ctrl-j");
    assert_eq!(labels(cx), ["蒼穹", "空", "宙"]);
    win.press(cx, "down down");
    alias(cx, Vec::new());
    assert_eq!(labels(cx), ["蒼穹", "宙"], "a name taken away leaves the open list");
    win.press(cx, "enter");
    assert_eq!(written(cx), "　宙", "the name highlighted is the one written");

    win.press(cx, "ctrl-j");
    alias(cx, sky());
    win.type_text(cx, "そら");
    assert_eq!(labels(cx), ["空", "宙"], "a name added while the list is open is found");
    win.press(cx, "enter");
    assert_eq!(written(cx), "　宙空");
    win.close(cx);
}

#[gpui::test]
fn a_name_page_is_made_from_the_name_selected_in_the_prose(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::AddNamePage;
    let (f, win) = story(cx, "｜蒼穹《そら》を見た田中。", "四五");
    let project = win.project(cx);
    let pane = win.pane(cx, 0);
    let select = |cx: &mut TestAppContext, text: &str| {
        let start = "蒼穹を見た田中。".find(text).unwrap();
        let range = Pos::new(0, start)..Pos::new(0, start + text.len());
        pane.update(cx, |p, cx| assert!(p.select_in(&f.a, range, cx)));
    };
    let add = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(AddNamePage), cx));
        cx.run_until_parked();
    };
    let said = |cx: &mut TestAppContext| win.notice_texts(cx).last().cloned().unwrap_or_default();
    let pages_in = |cx: &mut TestAppContext, folder: &ItemId| {
        project.read_with(cx, |m, _| {
            let p = m.project();
            let names = |id: &ItemId| p.item(id).map(|it| (it.title.clone(), it.names.reading.clone(), it.names.ruby));
            p.children(folder).iter().filter_map(names).collect::<Vec<_>>()
        })
    };

    select(cx, "蒼穹");
    add(cx);
    assert!(said(cx).starts_with("No folder is marked for name pages."), "{}", said(cx));
    let [cast, places] = project.update(cx, |m, cx| {
        m.command(cx, |p| {
            let research = p.manifest().research.clone();
            let folder = |p: &mut Project, t: &str| p.create_item(ItemKind::Folder, t, Place::LastIn(research.clone())).unwrap();
            let folders = [folder(p, "Cast"), folder(p, "Places")];
            p.set_meta(&folders[..1], MetaChange::RecogniseNames(true)).unwrap();
            folders
        })
    });
    add(cx);
    let s = |s: &str| s.to_string();
    assert_eq!(pages_in(cx, &cast), [(s("蒼穹"), Some(s("そら")), true)], "the ruby over the name gives its reading");
    assert_eq!(said(cx), "Made the name page 蒼穹《そら》 in Cast", "the only folder marked takes it");
    assert_eq!(win.underlined(cx, 0), ["蒼穹"]);

    add(cx);
    assert_eq!(said(cx), "蒼穹 is already a name, on the page 蒼穹");
    assert_eq!(pages_in(cx, &cast).len(), 1);

    let marked = std::slice::from_ref(&places);
    project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(marked, MetaChange::RecogniseNames(true))).unwrap());
    select(cx, "田中");
    add(cx);
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().cloned()).expect("the folders to choose from");
    let rows = finder.read_with(cx, |f, _| f.rows().iter().map(|r| r[0].to_string()).collect::<Vec<_>>());
    assert_eq!(rows, ["Cast", "Places"]);
    win.press(cx, "down enter");
    assert_eq!(pages_in(cx, &places), [(s("田中"), None, false)], "a name without ruby has no reading");
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let open = notices.read_with(cx, |n, _| n.list().last().and_then(|n| n.action.clone())).expect("a button to open it");
    let page = project.read_with(cx, |m, _| m.project().children(&places)[0].clone());
    assert_eq!(open, NoticeAction::OpenPage(page.clone()));
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(open)));
    cx.run_until_parked();
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.item() == Some(&page)), "the page opens beside the text");
    assert!(win.pane(cx, 0).read_with(cx, |p, _| p.item() == Some(&f.a)));
    win.close(cx);
}

#[gpui::test]
fn clicking_a_name_folder_creates_the_page_in_that_root(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "novel", Template::WebNovel, WritingMode::Horizontal, Lang::Ja).unwrap();
    let win = open(cx, &root);
    let project = win.project(cx);
    let (episode, cast) = project.read_with(cx, |m, _| {
        let p = m.project();
        let chapter = &p.children(&p.manifest().manuscript)[0];
        (p.children(chapter)[0].clone(), p.name_folders()[0].clone())
    });
    win.open_item(cx, &episode);
    win.type_text(cx, "田中");
    win.press(cx, "ctrl-a");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::AddNamePage), cx));
    win.click_popup(cx, "finder-0");
    let page = project.read_with(cx, |m, _| {
        let p = m.project();
        let pages = p.children(&cast);
        assert_eq!(pages.len(), 1, "clicking the highlighted folder creates one page");
        assert_eq!(p.item(&pages[0]).unwrap().title, "田中");
        pages[0].clone()
    });
    assert!(win.pane(cx, 0).read_with(cx, |p, _| p.item() == Some(&episode)));
    win.open_item(cx, &page);
    let doc = win.doc(cx, 0);
    assert!(text(cx, &doc).starts_with("プロフィール"));
    win.close(cx);
}

#[gpui::test]
fn a_name_that_starts_a_paragraph_is_indented_as_typing_it_would_be(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "　「はい」", "四五");
    let (_, pages) = name_pages(&f, &["小夜"]);
    let names = PageNames { reading: Some("さよ".into()), ruby: true, ..PageNames::default() };
    change_pages(&f, [(pages.as_slice(), MetaChange::Names(names))]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let last = |cx: &mut TestAppContext| {
        doc.read_with(cx, |m, _| notation::write_paragraph(m.doc().paragraphs().last().unwrap()))
    };

    win.press(cx, "ctrl-end enter ctrl-j enter");
    assert_eq!(last(cx), "　｜小夜《さよ》");
    win.type_text(cx, "は");
    assert_eq!(last(cx), "　｜小夜《さよ》は", "the caret is after the name");

    win.press(cx, "enter backspace ctrl-j enter");
    assert_eq!(last(cx), "小夜", "an indent the writer took out stays out");
    win.close(cx);
}

#[gpui::test]
fn a_project_without_names_says_how_to_have_them(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let before = text(cx, &doc);
    win.press(cx, "ctrl-j");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()));
    let notices = win.notice_texts(cx);
    assert!(notices.iter().any(|t| t.contains("Recognise names")), "{notices:?}");
    assert_eq!(text(cx, &doc), before);
    win.close(cx);
}

#[gpui::test]
fn the_name_underlines_switch_hides_them_and_is_kept(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::ToggleNameUnderlines;
    let dir = tempfile::TempDir::new().unwrap();
    let settings_path = dir.path().join("settings.toml");
    let (files, _) = AppFiles::load(settings_path.clone(), dir.path().join("keymap.toml"));
    let queue = files.queue.clone();
    cx.update(|cx| {
        install(AppSettings::default(), cx);
        cx.set_global(files);
    });
    let f = fixture_texts("東京へ", "四五");
    name_pages(&f, &["東京"]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    assert_eq!(win.underlined(cx, 0), ["東京"]);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleNameUnderlines), cx));
    cx.run_until_parked();
    assert!(win.underlined(cx, 0).is_empty());
    queue.flush(Duration::from_secs(5)).unwrap();
    assert!(!AppSettings::load_from(&settings_path).0.underline_names, "the choice is saved");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleNameUnderlines), cx));
    cx.run_until_parked();
    assert_eq!(win.underlined(cx, 0), ["東京"]);
    win.close(cx);
}

#[gpui::test]
fn the_tree_menu_marks_a_folder_to_recognise_names(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "東京へ", "四五");
    let (folder, _) = name_pages(&f, &["東京"]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let manuscript = win.manuscript(cx);
    win.tree(cx).update(cx, |t, cx| t.select_items(std::slice::from_ref(&folder), cx));
    win.redraw(cx);
    let menu = |cx: &mut TestAppContext, id: &ItemId| {
        win.right_click_on(cx, selector("tr", id));
        win.a11y(cx)
    };
    let marked = |cx: &mut TestAppContext| win.project(cx).read_with(cx, |m, _| m.project().recognises_names(&folder));
    assert!(win.shown(cx, selector("tree-names", &folder)), "the row of a marked folder says so");
    assert!(!win.shown(cx, selector("tree-names", &manuscript)));
    win.show_root(cx, &manuscript);
    assert!(!menu(cx, &manuscript).contains("\"Recognise names\""), "the Manuscript holds no name pages");
    win.press(cx, "escape");
    let shelf = win.project(cx).read_with(cx, |m, _| m.project().root_of(&folder).unwrap());
    win.show_root(cx, &shelf);

    for on in [false, true] {
        let items = menu(cx, &folder);
        assert!(!items.contains("\"Save document as template…\""));
        let entries = [
            "Open in",
            "New document",
            "New child document",
            "New document from template…",
            "New folder",
            "Import image…",
            "Link image instead of copying…",
            "Import PDF…",
            "Add web page…",
            "Rename",
            "Duplicate",
            "Convert to document",
            "Lock",
            "Recognise names",
        ];
        win.choose_from_menu(cx, &entries);
        assert_eq!(marked(cx), on);
        assert_eq!(win.shown(cx, selector("tree-names", &folder)), on);
        let names: &[&str] = if on { &["東京"] } else { &[] };
        assert_eq!(win.underlined(cx, 0), names);
    }
    win.close(cx);
}

#[gpui::test]
fn what_the_tree_can_mark_to_recognise_names(_cx: &mut TestAppContext) {
    use ruqoku_ui::tree::names_change;
    let f = fixture();
    let (cast, pages) = name_pages(&f, &["東京"]);
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let (research, manuscript) = (p.manifest().research.clone(), p.manifest().manuscript.clone());
    let places = p.create_item(ItemKind::Folder, "Places", Place::LastIn(research.clone())).unwrap();
    let chapter = p.create_item(ItemKind::Folder, "Chapter", Place::LastIn(manuscript.clone())).unwrap();
    assert_eq!(names_change(&p, std::slice::from_ref(&cast)), Some(false), "a marked folder is unmarked");
    assert_eq!(names_change(&p, &[cast.clone(), places.clone()]), Some(true), "one unmarked among them marks all");
    assert_eq!(names_change(&p, std::slice::from_ref(&research)), Some(true), "a root outside the Manuscript");
    for none in [vec![manuscript], vec![chapter], vec![pages[0].clone()], vec![places.clone(), pages[0].clone()]] {
        assert_eq!(names_change(&p, &none), None, "{none:?}");
    }
    p.move_to_trash(std::slice::from_ref(&places)).unwrap();
    assert_eq!(names_change(&p, std::slice::from_ref(&places)), None, "a folder in the Trash");
}

#[gpui::test]
fn the_inspector_edits_a_name_pages_reading_and_aliases(cx: &mut TestAppContext) {
    setup(cx);
    underline_every_name(cx);
    let f = fixture_texts("東京から来た彼女", "四五");
    let (_, pages) = name_pages(&f, &["東京"]);
    let tokyo = pages[0].clone();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
    win.with(cx, frame);
    assert!(!win.shown(cx, "inspector-names"), "an episode has no names to edit");

    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_items(std::slice::from_ref(&tokyo), cx));
    win.redraw(cx);
    assert_eq!(win.inspected(cx), [tokyo.clone()]);
    assert!(win.shown(cx, "inspector-names"), "a page under a marked folder has its names");
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let json = win.a11y(cx);
    for label in ["Recognise this page's names", "Title reading", "Write the reading as ruby", "Aliases", "Add alias"] {
        assert!(json.contains(&format!("\"label\": \"{label}\"")), "{label} is named for assistive technology");
    }
    let project = win.project(cx);
    let names = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().item(&tokyo).unwrap().names.clone());
    let alias =
        |text: &str, reading: Option<&str>| Alias { text: text.into(), reading: reading.map(Into::into), ..Alias::default() };

    let reading = inspector.read_with(cx, |i, _| i.title_reading_input().clone());
    win.focus_input(cx, &reading);
    win.type_text(cx, "とうきょう");
    win.press(cx, "enter");
    assert_eq!(names(cx).reading.as_deref(), Some("とうきょう"));

    win.click_on(cx, "insp-names-add");
    win.type_text(cx, "彼女");
    win.press(cx, "enter");
    assert_eq!(names(cx).aliases, [alias("彼女", None)]);
    assert_eq!(win.underlined(cx, 0), ["東京", "彼女"], "the episode open beside it underlines the new alias");
    let (_, her_reading) = inspector.read_with(cx, |i, _| i.alias_inputs()).remove(0);
    win.focus_input(cx, &her_reading);
    win.type_text(cx, "かのじょ");
    win.press(cx, "enter");
    assert_eq!(names(cx).aliases, [alias("彼女", Some("かのじょ"))]);
    win.click_on(cx, "insp-alias-ruby-0");
    win.click_on(cx, "insp-names-ruby");
    let ruby = |cx: &mut TestAppContext| (names(cx).ruby, names(cx).aliases[0].ruby);
    assert_eq!(ruby(cx), (true, true), "the title and the alias each write their reading as ruby");
    win.click_on(cx, "insp-alias-ruby-0");
    assert_eq!(ruby(cx), (true, false), "and are switched apart");

    win.click_on(cx, "insp-names-add");
    assert_eq!(inspector.read_with(cx, |i, _| i.alias_inputs().len()), 2);
    let synopsis = inspector.read_with(cx, |i, _| i.synopsis_input().clone());
    win.focus_input(cx, &synopsis);
    assert_eq!(inspector.read_with(cx, |i, _| i.alias_inputs().len()), 1, "an alias left empty goes");

    win.click_on(cx, "insp-names-on");
    assert!(names(cx).off);
    assert!(win.underlined(cx, 0).is_empty(), "a page switched off is no name page");
    assert!(win.shown(cx, "inspector-names"), "and can be switched on again");
    win.click_on(cx, "insp-names-on");
    assert!(!names(cx).off);
    assert_eq!(win.underlined(cx, 0), ["東京", "彼女"]);

    win.click_on(cx, "insp-alias-x-0");
    let want = PageNames { reading: Some("とうきょう".into()), ruby: true, ..PageNames::default() };
    assert_eq!(names(cx), want);
    assert_eq!(win.underlined(cx, 0), ["東京"]);
    flush(cx, &win);
    let saved = Project::open_unlocked(&f.root, Lang::En).unwrap().item(&tokyo).unwrap().names.clone();
    assert_eq!(saved, want, "the names are saved with the page");
    win.close(cx);
}

/// Picks `id` in the tree as a click that lands between two frames does:
/// the tree takes the keyboard and the item is picked before a field that
/// had the keyboard hears that it was left.
fn pick_between_frames(cx: &mut TestAppContext, win: &Win, id: &ItemId) {
    let tree = win.tree(cx);
    win.with(cx, |w, cx| {
        tree.read(cx).focus_handle(cx).focus(w, cx);
        tree.update(cx, |t, cx| t.select_items(std::slice::from_ref(id), cx));
        frame(w, cx);
    });
    win.redraw(cx);
}

#[gpui::test]
fn a_reading_typed_for_a_page_stays_with_it_when_another_is_picked(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::TreeUndo;
    setup(cx);
    let f = fixture();
    let (_, pages) = name_pages(&f, &["灯", "湊"]);
    let (akari, minato) = (pages[0].clone(), pages[1].clone());
    let win = open(cx, &f.root);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
    pick_between_frames(cx, &win, &akari);
    let project = win.project(cx);
    let reading_of = |cx: &mut TestAppContext, page: &ItemId| {
        project.read_with(cx, |m, _| m.project().item(page).unwrap().names.reading.clone())
    };

    let reading = inspector.read_with(cx, |i, _| i.title_reading_input().clone());
    win.focus_input(cx, &reading);
    win.type_text(cx, "あかり");
    pick_between_frames(cx, &win, &minato);
    assert_eq!(win.inspected(cx), [minato.clone()]);
    assert_eq!(reading_of(cx, &akari).as_deref(), Some("あかり"), "the page it was typed for keeps it");
    assert_eq!(reading_of(cx, &minato), None, "the page picked keeps its own");
    assert_eq!(reading.read_with(cx, |s, _| s.value().to_string()), "", "the field shows the page picked");

    pick_between_frames(cx, &win, &akari);
    pick_between_frames(cx, &win, &minato);
    win.dispatch(cx, TreeUndo);
    cx.run_until_parked();
    assert_eq!(reading_of(cx, &akari), None, "one undo takes the reading back");
    win.close(cx);
}

#[gpui::test]
fn an_inspector_field_cannot_overwrite_a_newer_value(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let (_, pages) = name_pages(&f, &["灯"]);
    let win = open(cx, &f.root);
    let project = win.project(cx);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
    pick_between_frames(cx, &win, &pages[0]);
    let (reading, chars) =
        inspector.read_with(cx, |i, _| (i.title_reading_input().clone(), i.target_chars_input().clone()));
    let names = PageNames { reading: Some("ひ".to_string()), ..PageNames::default() };
    let target = DocumentTarget::new(3000, Some(3600));
    for (field, typed, change) in
        [(&reading, "あかり", MetaChange::Names(names.clone())), (&chars, "1200", MetaChange::Target(target))]
    {
        win.focus_input(cx, field);
        win.type_text(cx, typed);
        project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(&pages, change)).unwrap());
        win.press(cx, "enter");
    }
    project.read_with(cx, |m, _| {
        let item = m.project().item(&pages[0]).unwrap();
        assert_eq!(item.names, names);
        assert_eq!(item.target, target);
    });
    assert_eq!(reading.read_with(cx, |s, _| s.value().to_string()), "ひ");
    assert_eq!(chars.read_with(cx, |s, _| s.value().to_string()), "3,000");
    win.close(cx);
}

#[gpui::test]
fn a_target_typed_for_a_document_stays_with_it_when_another_is_picked(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
    pick_between_frames(cx, &win, &f.a);
    let chars = inspector.read_with(cx, |i, _| i.target_chars_input().clone());
    win.focus_input(cx, &chars);
    win.type_text(cx, "1200");
    pick_between_frames(cx, &win, &f.b);
    let project = win.project(cx);
    let target = |cx: &mut TestAppContext, id: &ItemId| project.read_with(cx, |m, _| m.project().item(id).unwrap().target);
    assert_eq!(target(cx, &f.a), DocumentTarget::new(1200, None), "the document it was typed for keeps it");
    assert_eq!(target(cx, &f.b), None, "the document picked keeps its own");
    assert_eq!(chars.read_with(cx, |s, _| s.value().to_string()), "", "the field shows the document picked");
    win.close(cx);
}

fn tree_titles(cx: &mut TestAppContext, win: &Win) -> Vec<String> {
    let project = win.project(cx);
    project.read_with(cx, |p, _| manuscript_titles(p.project()))
}

fn emit(cx: &mut TestAppContext, win: &Win, ev: TreeEvent) {
    let tree = win.tree(cx);
    tree.update(cx, |_, cx| cx.emit(ev));
    win.redraw(cx);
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
    let two = cx.update(|cx| cx.t_args("tree.n_items", &[("n", "2")]));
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
    win.redraw(cx);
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
    win.redraw(cx);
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
    win.bounds_of(cx, "import-destination");
    let research = win.project(cx).read_with(cx, |p, _| p.project().manifest().research.clone());
    tree.update(cx, |t, cx| t.select_items(&[research], cx));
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
        dialog(cx)
            .expect("the dialog is open")
            .read_with(cx, |d, cx| d.pending(cx).expect("the files are made").output.names())
    };
    assert_eq!(names(cx), ["01_A.txt", "02_B.txt"], "the whole manuscript, a file per top-level item");
    let opening = |cx: &mut TestAppContext| dialog(cx).unwrap().read_with(cx, |d, _| d.opening()).unwrap();
    assert_eq!(opening(cx), ["一二三四"], "the first file's opening as it will be written");
    win.press(cx, "down");
    assert_eq!(opening(cx), ["四五"], "the file chosen in the list");
    win.press(cx, "up");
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
    assert_eq!(dialog(cx).unwrap().read_with(cx, |d, _| d.choice().scope.clone()), Scope::Selection);
    assert_eq!(names(cx), ["01_B.txt"]);
    export_to(cx, &f.root.join("原稿"));
    assert!(!f.root.join("原稿").join("01_B.txt").exists());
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
    assert_eq!(fs::read_to_string(dir.join("01_B.txt")).unwrap(), "B\n\n四五", "the new scope keeps title insertion");
    win.close(cx);
}

#[gpui::test]
fn export_remembers_the_format_but_renumbers_the_current_manuscript(cx: &mut TestAppContext) {
    use ruqoku_core::export::{CommentExport, Heading, Scope, Split, Titles};
    let (f, win) = start(cx);
    let dialog = |win: &Win, cx: &mut TestAppContext| {
        win.settle(cx);
        win.ws.read_with(cx, |ws, _| ws.export_dialog().cloned().unwrap())
    };
    emit(cx, &win, TreeEvent::Run(TreeCommand::Export, vec![f.b.clone()]));
    dialog(&win, cx).update(cx, |d, cx| {
        d.choose(cx, |c| {
            c.profile = Profile::PlainText;
            c.files.split = Split::One;
            c.files.titles = Titles::Every;
            c.files.heading = Heading::EpisodeKanji;
            c.files.template = "{heading}.txt".into();
            c.opts.separator_line = "＊".into();
            c.opts.separator_blank_lines = 2;
            c.opts.crlf = true;
            c.opts.bom = true;
            c.opts.comments = CommentExport::InlineAll;
        });
    });
    let first = dialog(&win, cx);
    win.press(cx, "secondary-shift-e");
    assert_eq!(dialog(&win, cx), first, "the shortcut keeps the current form");
    assert_eq!(first.read_with(cx, |d, _| d.choice().opts.comments), CommentExport::InlineAll);
    win.press(cx, "escape");
    win.press(cx, "secondary-shift-e");
    dialog(&win, cx).read_with(cx, |d, cx| {
        assert_eq!(d.choice().scope, Scope::Manuscript);
        assert_eq!(d.choice().profile, Profile::PlainText);
        assert_eq!(d.choice().opts.comments, CommentExport::Omit);
        assert_eq!(d.pending(cx).unwrap().output.names(), ["第一話.txt"]);
        assert_eq!(d.opening().unwrap(), ["\u{feff}第一話", "", "一二三", "", "", "＊", "", "", "第二話", "", "四五"]);
    });
    win.press(cx, "escape");
    win.close(cx);

    {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        p.reorder_children(&ms, &[f.b.clone(), f.a.clone()]).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win = open(cx, &f.root);
    win.press(cx, "secondary-shift-e");
    let export = dialog(&win, cx);
    let preview = export.read_with(cx, |d, _| d.opening().unwrap());
    let out = tempfile::TempDir::new().unwrap();
    let dir = out.path().to_owned();
    win.press(cx, "enter");
    cx.simulate_path_prompt_response(move |_| Some(vec![dir]));
    win.settle(cx);
    let written = fs::read_to_string(out.path().join("第一話.txt")).unwrap();
    assert_eq!(written, "\u{feff}第一話\r\n\r\n四五\r\n\r\n\r\n＊\r\n\r\n\r\n第二話\r\n\r\n一二三");
    assert_eq!(preview.join("\r\n"), written);
    assert_eq!(tree_titles(cx, &win), ["B", "A"]);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), "一二三\n");
    assert_eq!(fs::read_to_string(text_path(&f, &f.b)).unwrap(), "四五\n");
    win.close(cx);
}

#[gpui::test]
fn export_keeps_pixiv_headings_when_posting_changes_the_profile(cx: &mut TestAppContext) {
    use ruqoku_core::export::{Split, Titles};
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.open_export(cx).update(cx, |d, cx| {
        d.choose(cx, |c| {
            c.profile = Profile::Pixiv;
            c.files.split = Split::One;
            c.files.titles = Titles::PixivDocuments;
        });
    });
    win.press(cx, "escape");
    win.press(cx, "ctrl-shift-c");
    win.settle(cx);
    let chooser = win.ws.read_with(cx, |ws, _| ws.chooser().unwrap().clone());
    chooser.update(cx, |d, cx| d.choose_site(Profile::Kakuyomu, cx));
    win.click_popup(cx, "chooser-copy");
    win.open_export(cx).read_with(cx, |d, _| {
        assert_eq!(d.choice().profile, Profile::Kakuyomu);
        assert_eq!(d.opening().unwrap(), ["一二三", "", "四五"]);
    });
    assert!(!win.shown(cx, "export.heading") && win.shown(cx, "export.line"));
    win.press(cx, "escape");

    let dialog = win.open_export(cx);
    dialog.update(cx, |d, cx| d.choose(cx, |c| c.profile = Profile::Pixiv));
    win.settle(cx);
    assert!(win.shown(cx, "export.heading") && !win.shown(cx, "export.line"));
    assert_eq!(
        dialog.read_with(cx, |d, _| d.opening().unwrap()),
        ["[chapter:A]", "一二三", "[newpage]", "[chapter:B]", "四五"]
    );
    dialog.update(cx, |d, cx| {
        d.choose(cx, |c| c.profile = Profile::Kakuyomu);
        d.choose(cx, |c| c.files.titles = Titles::Omit);
    });
    win.press(cx, "escape");
    let dialog = win.open_export(cx);
    dialog.update(cx, |d, cx| d.choose(cx, |c| c.profile = Profile::Pixiv));
    win.settle(cx);
    assert_eq!(dialog.read_with(cx, |d, _| d.opening().unwrap()), ["一二三", "", "四五"]);
    win.close(cx);
}

#[gpui::test]
fn export_keeps_numbering_and_encoding_in_view_on_a_short_screen(cx: &mut TestAppContext) {
    use ruqoku_core::export::Titles;
    use ruqoku_core::workspace::MIN_WINDOW;
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(MIN_WINDOW.0), px(MIN_WINDOW.1)));
    let dialog = win.open_export(cx);
    assert!(!win.shown(cx, "export.heading"));
    dialog.update(cx, |d, cx| d.choose(cx, |c| c.files.titles = Titles::Every));
    win.settle(cx);
    let options = win.bounds_of(cx, "export-options");
    for key in ["export.heading", "export.encoding"] {
        let row = win.bounds_of(cx, key);
        assert!(row.top() >= options.top() && row.bottom() <= options.bottom(), "{key}: {row:?} outside {options:?}");
    }
    win.close(cx);
}

#[gpui::test]
fn export_separators_can_return_to_project_defaults(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let project = win.project(cx);
    let set_defaults = |cx: &mut TestAppContext, n, line: &str| {
        project.update(cx, |p, cx| {
            p.update_manifest(cx, |m| {
                m.separator_blank_lines = n;
                m.separator_line = line.into();
            });
        });
    };
    set_defaults(cx, 2, "＊");
    win.open_export(cx).update(cx, |d, cx| {
        d.choose(cx, |c| {
            c.opts.separator_line.clear();
            c.files.template = "{n}.txt".into();
        });
    });
    win.press(cx, "escape");
    set_defaults(cx, 3, "◇");
    win.open_export(cx).update(cx, |d, cx| {
        assert_eq!(d.choice().opts.separator_line, "", "explicitly no separator line");
        assert_eq!(d.choice().opts.separator_blank_lines, 3, "unmodified setting still follows the project");
        d.choose(cx, |c| {
            c.opts.separator_blank_lines = 0;
            c.files.template = "  ".into();
        });
    });
    win.press(cx, "escape");
    let export = win.open_export(cx);
    assert_eq!(
        export.read_with(cx, |d, cx| d.pending(cx).unwrap().output.names()),
        ["01.txt", "02.txt"],
        "last valid template"
    );
    let presets = win.bounds_of(cx, "export-line-presets-tip");
    assert!(win.bounds_of(cx, "export-reset-line-tip").right() <= presets.left(), "it covers nothing");
    win.click_on(cx, "export-reset-line-tip");
    win.click_on(cx, "export-reset-blank-tip");
    assert_eq!(win.bounds_of(cx, "export-line-presets-tip"), presets, "the separator stays in place");
    export.read_with(cx, |d, _| {
        assert_eq!(d.choice().opts.separator_line, "◇");
        assert_eq!(d.choice().opts.separator_blank_lines, 3);
    });
    win.press(cx, "escape");
    set_defaults(cx, 1, "＊＊＊");
    win.open_export(cx).read_with(cx, |d, _| {
        assert_eq!(d.choice().opts.separator_line, "＊＊＊");
        assert_eq!(d.choice().opts.separator_blank_lines, 1);
    });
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
    let project = win.project(cx);
    let both = [f.a.clone(), f.b.clone()];
    let (red, orange, todo, night, yoru) = project.update(cx, |m, cx| {
        let night = m.add_value(ValueKind::Keyword, "夜", "#5B8DEF", cx);
        let yoru = m.add_value(ValueKind::Keyword, "よる", "#4FA36B", cx);
        let man = m.project().manifest();
        let (red, orange, todo) = (man.labels[0].id.clone(), man.labels[1].id.clone(), man.statuses[0].id.clone());
        m.command(cx, |p| {
            p.set_meta(&both[..1], MetaChange::Label(Some(red.clone()))).unwrap();
            p.set_meta(&both, MetaChange::AddKeyword(yoru.clone())).unwrap();
        });
        (red, orange, todo, night, yoru)
    });
    let (page, sw) = settings_beside(cx, &win, config.path(), Category::Project, 1600.0);
    let values = page.read_with(cx, |p, _| p.values().unwrap().clone()).unwrap();
    let manifest = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().manifest().clone());
    let name_field =
        |cx: &mut TestAppContext, kind, id: &str| values.read_with(cx, |v, _| v.name_field(kind, id).unwrap());
    let text = |cx: &mut TestAppContext, input: &Entity<InputState>| input.read_with(cx, |s, _| s.value().to_string());

    let red_field = name_field(cx, ValueKind::Label, &red);
    sw.retype(cx, &red_field, "　視点　");
    assert_eq!(text(cx, &red_field), "視点");
    assert_eq!(manifest(cx).label(&red).unwrap().name, "視点");
    let item_label =
        |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().label.clone());
    assert_eq!(item_label(cx), Some(red.clone()));
    let orange_field = name_field(cx, ValueKind::Label, &orange);
    sw.retype(cx, &orange_field, "視点");
    assert_eq!(manifest(cx).label(&orange).unwrap().name, "Orange");
    assert_eq!(text(cx, &orange_field), "Orange");
    let taken = cx.update(|cx| cx.t("tree.error.name_taken"));
    assert_eq!(values.read_with(cx, |v, cx| v.error(cx)), Some(taken));
    sw.retype(cx, &orange_field, "　Orange　");
    assert_eq!(text(cx, &orange_field), "Orange");
    assert!(values.read_with(cx, |v, cx| v.error(cx)).is_none());
    project.update(cx, |p, cx| {
        p.update_manifest(cx, |m| {
            m.label_title = "Category".into();
            m.labels.iter_mut().find(|v| v.id == orange).unwrap().name = "Amber".into();
        })
    });
    page.update(cx, |p, w, cx| p.commit_pending(w, cx)).unwrap();
    assert_eq!(manifest(cx).label_title, "Category");
    assert_eq!(manifest(cx).label(&orange).unwrap().name, "Amber");
    assert_eq!(text(cx, &orange_field), "Amber");

    let title = values.read_with(cx, |v, _| v.title_field(ValueKind::Label));
    sw.retype(cx, &title, "視点人物");
    assert_eq!(manifest(cx).label_title, "視点人物");
    sw.retype(cx, &title, "");
    assert_eq!(text(cx, &title), "視点人物", "Enter does not type over the selection");
    sw.select_all_in(cx, &title);
    sw.press(cx, "backspace enter");
    assert_eq!(manifest(cx).label_title, "Label", "an empty title is the default again");

    values.update(cx, |v, cx| v.shift(ValueKind::Label, &red, 1, cx));
    assert_eq!(manifest(cx).labels[1].id, red);
    let added = sw.with(cx, |w, cx| values.update(cx, |v, cx| v.add(ValueKind::Status, w, cx)));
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
    sw.retype(cx, &yoru_field, "夜");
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
fn writing_direction_lock_follows_only_its_document(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let toggle_lock = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleModeLock), cx));
        cx.run_until_parked();
    };
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-t");
    toggle_lock(cx);
    win.press(cx, "ctrl-shift-t");
    assert_eq!(mode(cx, &pane), Some(WritingMode::Vertical));
    win.open_item(cx, &f.b);
    win.press(cx, "ctrl-shift-t");
    assert_eq!(mode(cx, &pane), Some(WritingMode::Horizontal));
    win.open_item(cx, &f.a);
    assert_eq!(mode(cx, &pane), Some(WritingMode::Vertical));
    toggle_lock(cx);
    assert_eq!(mode(cx, &pane), Some(WritingMode::Horizontal));
    win.close(cx);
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
            s.delete_planned(Some(std::slice::from_ref(&f.b)), std::slice::from_ref(&f.b)).unwrap();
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
fn the_place_field_names_the_folders_above(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let chapter = win.project(cx).update(cx, |m, cx| {
        m.command(cx, |p| {
            let chapter = p.create_item(ItemKind::Folder, "第一章", Place::LastIn(ms)).unwrap();
            p.move_items(std::slice::from_ref(&f.a), Place::LastIn(chapter.clone())).unwrap();
            chapter
        })
    });
    win.open_item(cx, &f.b);
    assert!(!win.shown(cx, "pane-ancestor-0"), "the spine shows the top-level folder already");
    win.open_item(cx, &f.a);
    win.click_on(cx, "pane-ancestor-0");
    assert_eq!(win.pane(cx, 0).read_with(cx, |p, _| p.subject()), [chapter]);
    win.close(cx);
}

#[gpui::test]
fn the_toolbar_keeps_its_buttons_beside_a_long_name(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.project(cx).update(cx, |p, cx| {
        p.command(cx, |s| s.rename(&f.a, &"長いタイトル".repeat(10))).unwrap();
        p.command(cx, |s| s.set_meta(std::slice::from_ref(&f.a), MetaChange::Locked(true))).unwrap();
    });
    win.open_item(cx, &f.a);
    for width in [1520., 960., 1520.] {
        cx.simulate_window_resize(win.window, size(px(width), px(820.0)));
        win.settle(cx);
        let (path, lock, menu) =
            (win.bounds_of(cx, "pane-path"), win.bounds_of(cx, "doc-locked"), win.bounds_of(cx, "pane-menu-tip"));
        assert!(path.right() <= lock.left(), "the lock stands beside the field at {width}");
        assert!(menu.right() <= px(width), "the menu stays in the window at {width}");
    }
    win.close(cx);
}

#[gpui::test]
fn the_title_is_edited_in_the_place_field(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    let edit = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| pane.update(cx, |p, cx| p.edit_title(w, cx)));
        win.redraw(cx);
    };

    edit(cx);
    assert!(pane.read_with(cx, |p, _| p.title_input().is_some()));
    win.press(cx, "enter");
    assert_eq!(win.title_of(cx, &f.a), "A", "Enter on the selected title leaves it as it was");
    assert!(pane.read_with(cx, |p, _| p.title_input().is_none()));
    assert!(win.editor_focused(cx, 0), "and goes back to the text");

    edit(cx);
    win.type_text(cx, "zed");
    win.press(cx, "enter");
    assert_eq!(win.title_of(cx, &f.a), "zed");
    assert!(win.editor_focused(cx, 0));

    edit(cx);
    win.type_text(cx, "Q");
    win.press(cx, "escape");
    assert_eq!(win.title_of(cx, &f.a), "zed");
    assert!(pane.read_with(cx, |p, _| p.title_input().is_none()));

    edit(cx);
    win.type_text(cx, "yo");
    win.press(cx, "alt-pagedown");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(win.title_of(cx, &f.a), "yo");

    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    let named = win.items(cx).remove(0);
    assert!(named.is_some());
    assert_eq!(pane.read_with(cx, |p, cx| p.titled_item(cx)), named, "a continuous text goes by the caret's document");
    win.press(cx, "ctrl-2");
    win.settle(cx);
    assert!(pane.read_with(cx, |p, _| p.cards().is_some()));
    assert_eq!(pane.read_with(cx, |p, cx| p.titled_item(cx)), None, "the manuscript keeps its name");
    win.close(cx);
}

fn outside(cx: &mut TestAppContext, win: &Win, paths: &[PathBuf]) {
    let batch = ruqoku_core::watch::Batch { paths: paths.iter().cloned().collect(), everything: false };
    let scanner = win.ws.read_with(cx, |ws, cx| ws.project().read(cx).project().scanner());
    let scan = scanner.scan(&batch);
    win.ws(cx, |ws, _, cx| ws.outside_changed(scan, cx));
}

fn text_path(f: &Fixture, id: &ItemId) -> PathBuf {
    assert!(id == &f.a || id == &f.b);
    f.root.join(if id == &f.a { "原稿/A.txt" } else { "原稿/B.txt" })
}

fn attachments(f: &Fixture, id: &ItemId) -> PathBuf {
    f.root.join(".ruqoku/data/attachments").join(id)
}

fn add_orphan(f: &Fixture, id: &ItemId) -> PathBuf {
    let path = f.root.join("project.toml");
    let mut index = fs::read_to_string(&path).unwrap();
    index.push_str(&format!(
        "\n[[items]]\nid = \"{id}\"\nkind = \"text\"\ntitle = \"O\"\nparent = \"missing\"\npath = \"原稿/O.txt\"\n"
    ));
    fs::write(f.root.join("原稿/O.txt"), "orphan").unwrap();
    fs::write(&path, index).unwrap();
    path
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
    let meta = f.root.join("project.toml");
    fs::write(&meta, fs::read_to_string(&meta).unwrap().replace("title = \"B\"", "title = \"B from git\"")).unwrap();
    outside(cx, &win, &[text_path(&f, &f.a), meta.clone()]);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "前置き\n一二三四");
    assert_eq!(win.caret(cx, 0), (1, "一二三四".len()), "the caret stays on its text");
    assert!(
        doc.read_with(cx, |m, _| m.buffer().history().undo_top().is_none()),
        "a reload from outside clears the undo history"
    );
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
fn a_search_does_not_hide_notes_changed_outside_from_the_inspector(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let path = {
        let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        p.save_plain(&f.a, TextKind::Notes, "最初のメモ");
        p.queue().flush(Duration::from_secs(5)).unwrap();
        p.content_path(&f.a, TextKind::Notes)
    };
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    let shown = |cx: &mut TestAppContext| {
        inspector.read_with(cx, |i, cx| i.notes_input().expect("first memo").read(cx).value().to_string())
    };
    assert_eq!(shown(cx), "最初のメモ");

    // The search reads the new notes before any rescan does.
    fs::write(&path, "同期で届いたメモ").unwrap();
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "届いた");
    cx.run_until_parked();
    for _ in 0..3 {
        wait(cx, &win, Duration::from_millis(300));
    }
    assert_eq!(shown(cx), "同期で届いたメモ");
    let project = win.project(cx);
    project.update(cx, |m, cx| m.save_plain(&f.a, TextKind::Notes, "同期で届いたメモ、読んだ", cx));
    flush(cx, &win);
    assert!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()).is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "同期で届いたメモ、読んだ");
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
    win.ws(cx, |ws, w, cx| ws.open_compare(path.clone(), w, cx));
    let shown = win.ws.read_with(cx, |ws, cx| ws.conflict_dialog().map(|(p, d)| (p.clone(), d.read(cx).changes())));
    assert_eq!(shown, Some((path.clone(), 1)));
    win.ws(cx, |ws, w, cx| ws.resolve_conflict(path.clone(), true, w, cx));
    assert!(win.ws.read_with(cx, |ws, _| ws.conflict_dialog().is_none()), "settling closes the comparison");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "一二三四\n");
    win.close(cx);
}

#[gpui::test]
fn a_tree_scan_overtaken_by_a_save_retries_without_another_event(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let added = f.root.join("原稿/From outside.txt");
    fs::write(&added, "new\n").unwrap();
    let (scanner, batch) = project.update(cx, |m, _| {
        m.look_again(added.clone());
        m.take_batch().unwrap()
    });
    let stale = scanner.scan(&batch);
    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.b, "Renamed")).unwrap());
    flush(cx, &win);
    win.ws(cx, |ws, _, cx| ws.outside_changed(stale, cx));
    let (scanner, batch) = project.update(cx, |m, _| m.take_batch()).expect("retry after the save");
    assert!(batch.everything);
    win.ws(cx, |ws, _, cx| ws.outside_changed(scanner.scan(&batch), cx));
    flush(cx, &win);
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert!(p.item_for_path(&added).is_some());
        assert_eq!(p.text_path(&f.b), f.root.join("原稿/Renamed.txt"));
    });
    win.close(cx);
}

#[gpui::test]
fn use_theirs_on_the_index_keeps_a_split_and_explains_how_to_save_it(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let head = win.doc(cx, 0);
    let meta = f.root.join("project.toml");
    let theirs = format!("{}\n# outside\n", fs::read_to_string(&meta).unwrap());
    fs::write(&meta, &theirs).unwrap();
    win.press(cx, "home right ctrl-k");
    win.press(cx, "escape");
    flush(cx, &win);
    let q = win.ws.read_with(cx, |ws, cx| ws.queue(cx));
    assert_eq!(q.conflicts(), [meta.clone()]);
    win.press(cx, "secondary-s");
    win.settle(cx);
    assert!(win.notice_texts(cx).contains(&cx.update(|cx| cx.t("save.conflict"))));
    win.ws(cx, |ws, w, cx| ws.resolve_conflict(meta.clone(), false, w, cx));
    assert_eq!(q.conflicts(), [meta.clone()]);
    assert!(win.notice_texts(cx).contains(&cx.update(|cx| cx.t("save.tree_conflict"))));
    assert_eq!(fs::read_to_string(&meta).unwrap(), theirs);
    assert_eq!(text(cx, &head), "一");
    win.ws(cx, |ws, w, cx| ws.resolve_conflict(meta.clone(), true, w, cx));
    flush(cx, &win);
    assert!(q.conflicts().is_empty());
    assert!(!win.notice_texts(cx).contains(&cx.update(|cx| cx.t("save.tree_conflict"))));
    let project = win.project(cx);
    project.read_with(cx, |m, _| {
        let p = m.project();
        let tail = &p.children(&p.manifest().manuscript)[1];
        assert_eq!(fs::read_to_string(p.text_path(&f.a)).unwrap(), "一\n");
        assert_eq!(fs::read_to_string(p.text_path(tail)).unwrap(), "二三\n");
        assert_eq!(p.snapshots(&f.a).list().len(), 1);
    });
    win.close(cx);
}

#[gpui::test]
fn their_metadata_is_taken_on_use_theirs(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let meta = f.root.join("project.toml");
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
    win.ws(cx, |ws, w, cx| ws.resolve_conflict(meta.clone(), false, w, cx));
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
    let path = add_orphan(&f, &ItemId::generate());
    let toml = fs::read_to_string(&path).unwrap();
    let win = open(cx, &f.root);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let action = notices.read_with(cx, |n, _| n.list().iter().find_map(|n| n.action.clone()));
    assert_eq!(action, Some(NoticeAction::SaveRepairs));
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(NoticeAction::SaveRepairs)));
    cx.run_until_parked();
    flush(cx, &win);
    assert_ne!(fs::read_to_string(path).unwrap(), toml, "written into Recovered");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
    assert!(!p.has_unsaved_repairs());
}

#[gpui::test]
fn outside_items_needing_repair_are_reported(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let orphan = ItemId::generate();
    let path = add_orphan(&f, &orphan);
    outside(cx, &win, &[path]);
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
    ruqoku_core::recovery::write_unsaved(&f.root, &[(text_path(&f, &f.a), format!("一二三\n{long}").into_bytes())]);
    let win = open(cx, &f.root);
    let shown = win.ws.read_with(cx, |ws, cx| {
        ws.recovery().into_iter().map(|(id, d)| (id.clone(), d.read(cx).changes())).collect::<Vec<_>>()
    });
    assert_eq!(shown, [(f.a.clone(), 1)], "forty paragraphs added after the one on disk");
    let [diff] = recovered(cx, &win).try_into().expect("one recovered text");
    assert_eq!(side_text(cx, &diff, Side::Newer), format!("一二三\n{}", long.strip_suffix('\n').unwrap()));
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
    let entity = page.update(cx, |p, w, cx| {
        p.set_category(Category::Keyboard, w, cx);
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
    sw.press(cx, "f12");
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f12"]);
    in_project(cx);
    win.press(cx, "f12");
    assert_eq!(win.panes(cx).len(), 2);

    in_settings(cx);
    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f12");
    assert_eq!(editor.read_with(cx, |e, _| e.conflict().map(|c| c.rivals.clone())), Some(vec![row(split)]));
    editor.update(cx, |e, cx| e.cancel(cx));

    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f12");
    cx.update(|cx| {
        let k = cx.global::<ActiveKeymap>().keymap();
        let more = k.adding(split, Scope::Workspace, &Keys::parse("f11", k.platform()).unwrap());
        keymap::install(Keymap::new(k.platform(), &more), cx);
    });
    assert!(editor.read_with(cx, |e, _| e.conflict().is_none()));
    editor.update(cx, |e, cx| e.reassign(cx));
    assert!(keys_of(cx, split).iter().any(|k| k == "f11"));
    editor.update(cx, |e, cx| e.remove(row(split), &Keys::parse("f11", keymap::platform(cx)).unwrap(), cx));
    assert_eq!(keys_of(cx, close), ["ctrl-w"]);
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f12"]);
    record(cx, Recording::Add(row(close)));
    sw.press(cx, "f12");
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!(keys_of(cx, split), ["ctrl-\\"]);
    assert_eq!(keys_of(cx, close), ["ctrl-w", "f12"]);
    in_project(cx);
    win.press(cx, "f12");
    assert_eq!(win.panes(cx).len(), 1);

    queue.flush(Duration::from_secs(5)).unwrap();
    let (saved, problem) = Overrides::load_from(&file);
    assert!(problem.is_none());
    let k = Keymap::new(cx.update(|cx| keymap::platform(cx)), &saved);
    let saved_keys = |c| k.keys_of(c, Scope::Workspace).iter().map(Keys::to_string).collect::<Vec<_>>();
    assert_eq!(
        (saved_keys(split), saved_keys(close)),
        (vec!["ctrl-\\".to_string()], vec!["ctrl-w".into(), "f12".into()])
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
    sw.press(cx, "f12");
    assert_eq!(editor.read_with(cx, |e, _| e.recording()), None);
    assert_eq!(keys_of(cx, close), ["ctrl-w", "f12"]);
    assert!(editor.read_with(cx, |e, _| e.conflict().is_none()));

    record(cx, Recording::Add(row(split)));
    sw.press(cx, "ctrl-w");
    editor.update(cx, |e, cx| e.reassign(cx));
    assert_eq!(
        (keys_of(cx, split), keys_of(cx, close)),
        (vec!["ctrl-\\".to_string(), "ctrl-w".into()], vec!["f12".into()])
    );
    editor.update(cx, |e, cx| e.reset(row(close), cx));
    let conflict = editor.read_with(cx, |e, _| e.conflict().map(|c| (c.row, c.rivals.clone())));
    assert_eq!(conflict, Some((row(close), vec![row(split)])), "shown under the row whose reset was clicked");
    assert_eq!(keys_of(cx, close), ["f12"], "nothing changes before the choice");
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
    sw.press(cx, "f10");
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f10"]);
    let (reset, cancel) = cx.update(|cx| (cx.t("shortcuts.reset_all"), cx.t("common.cancel")));
    sw.with(cx, |w, cx| editor.update(cx, |e, cx| e.reset_all(w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert_eq!(keys_of(cx, split), ["ctrl-\\", "f10"]);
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
    page.update(cx, |p, w, cx| p.set_category(Category::Keyboard, w, cx)).unwrap();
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
    let other = if before == Lang::En { Lang::Ja } else { Lang::En };
    cx.update(|cx| set_language(other, cx));
    assert_ne!(cx.update(|cx| cx.lang()), before, "the change applies");
    queue.flush(Duration::from_secs(5)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

#[gpui::test]
fn settings_that_cannot_be_read_are_reported_in_the_project(cx: &mut TestAppContext) {
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    let key = {
        let p = Project::open_unlocked(&root, Lang::En).unwrap();
        ruqoku_core::project::backup::Source::new(&p).key().to_string()
    };
    let backup = format!("[backups.{key:?}]\nfolder = \"/backup\"\nschedule = \"on_close\"\nkeep = 3\n");
    for (text, notice) in [
        ("language = \"en\"\n".to_string(), None),
        ("language = \"en\"\naccent = \"later\"\n".to_string() + &backup, Some("settings.unreadable_notice")),
        ("language = \"en\"\naccent = \"later\"\n".into(), Some("settings.unreadable_no_backup")),
        (backup.clone() + "theme = [", Some("settings.unreadable_no_backup")),
    ] {
        let file = dir.path().join("settings.toml");
        std::fs::write(&file, &text).unwrap();
        let (files, settings) = AppFiles::load(file, dir.path().join("keymap.toml"));
        cx.update(|cx| {
            install(settings, cx);
            cx.set_global(files);
        });
        let win = open(cx, &root);
        let said: Vec<(String, bool)> = win.ws.read_with(cx, |ws, cx| {
            ws.notices().read(cx).list().iter().map(|n| (n.text.clone(), n.action.is_some())).collect()
        });
        let want: Vec<_> = notice.map(|key| (cx.update(|cx| cx.t(key)), true)).into_iter().collect();
        assert_eq!(said, want, "{text}");
        win.close(cx);
    }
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
    let lang = |cx: &mut TestAppContext| cx.update(|cx| cx.lang());
    let hints = |cx: &mut TestAppContext| {
        win.ws.read_with(cx, |ws, cx| {
            ws.inspector().read(cx).synopsis_input().read(cx).presentation().placeholder().to_string()
        })
    };
    assert_eq!(title(cx, &doc), Lang::En.t("item.untitled"));
    assert_eq!(hints(cx), Lang::En.t("inspector.synopsis_hint"));

    cx.update(|cx| set_language(Lang::Ja, cx));
    assert_eq!(lang(cx), Lang::Ja);
    assert_eq!(title(cx, &doc), Lang::Ja.t("item.untitled"));
    assert_eq!(hints(cx), Lang::Ja.t("inspector.synopsis_hint"));
    win.with(cx, frame);
    assert_eq!(cx.read_global::<EditorConfig, _>(|c, _| c.settings().language), Some(Lang::Ja));
    cx.read_global::<AppFiles, _>(|f, _| f.queue.clone()).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(AppSettings::load_from(&settings).0.language, Some(Lang::Ja));
    assert_eq!(win.ws.read_with(cx, |ws, cx| stored_names(ws.project().read(cx).project())), english);

    cx.update(|cx| set_language(Lang::En, cx));
    assert_eq!(lang(cx), Lang::En);
    assert_eq!(title(cx, &doc), Lang::En.t("item.untitled"));
    assert_eq!(hints(cx), Lang::En.t("inspector.synopsis_hint"));
    cx.read_global::<AppFiles, _>(|f, _| f.queue.clone()).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(AppSettings::load_from(&settings).0.language, Some(Lang::En));
    win.close(cx);
}

#[gpui::test]
fn split_merge_and_project_replace_reach_all_200_documents(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "長編", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let (chapters, episodes) = {
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let ms = p.manifest().manuscript.clone();
        let mut chapters = Vec::with_capacity(10);
        let mut episodes = Vec::with_capacity(200);
        for c in 0..10 {
            let ch = p.create_item(ItemKind::Folder, &format!("第{}章", c + 1), Place::LastIn(ms.clone())).unwrap();
            for e in 0..20 {
                let ep = p
                    .create_item(ItemKind::Text, &format!("第{}話", c * 20 + e + 1), Place::LastIn(ch.clone()))
                    .unwrap();
                episodes.push(ep);
            }
            chapters.push(ch);
        }
        p.queue().flush(Duration::from_secs(5)).unwrap();
        for (idx, ep) in episodes.iter().enumerate() {
            let (c, e) = (idx / 20, idx % 20);
            p.save_text(ep, notation::read_document(&format!("旧語・第{}章第{}話", c + 1, e + 1)), Vec::new());
        }
        p.queue().flush(Duration::from_secs(5)).unwrap();
        (chapters, episodes)
    };

    let win = open(cx, &root);
    let project = win.project(cx);
    let tree = win.tree(cx);
    let text_count = |cx: &mut TestAppContext| {
        project.read_with(cx, |m, _| {
            let p = m.project();
            p.manuscript_documents().into_iter().filter(|id| p.item(id).is_some_and(|i| i.kind == ItemKind::Text)).count()
        })
    };
    assert_eq!(text_count(cx), 200, "200-document manuscript");
    assert_eq!(project.read_with(cx, |m, _| m.project().manuscript_documents().len()), 210, "200 episodes + 10 chapters");

    let ep0 = episodes[0].clone();
    win.open_item(cx, &ep0);
    win.press(cx, "down down");
    win.press(cx, "ctrl-k");
    assert_eq!(text_count(cx), 201, "split creates a new document");
    let ch0_children: Vec<ItemId> =
        project.read_with(cx, |m, _| m.project().children(&chapters[0]).to_vec());
    let split_part = ch0_children[1].clone();
    tree.update(cx, |t, cx| t.select_items(&[ep0.clone(), split_part.clone()], cx));
    win.focus_tree(cx);
    win.press(cx, "ctrl-shift-m");
    assert_eq!(text_count(cx), 200, "merge restores 200 documents");
    assert!(
        project.read_with(cx, |m, cx| m.current_body(&ep0, cx).unwrap().plain_text()).contains("旧語"),
        "merged document preserves its text"
    );

    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.press(cx, "ctrl-shift-f");
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.set_query("旧語", w, cx)));
    cx.run_until_parked();
    assert_eq!(search.read_with(cx, |s, _| s.results().len()), 200, "all 200 documents match");
    preview_replacing(cx, &win, "新語");
    assert!(win.ws.read_with(cx, |ws, _| ws.replace_preview().is_some()));
    win.press(cx, "enter");
    assert!(win.ws.read_with(cx, |ws, _| ws.replace_preview().is_none()));
    project.read_with(cx, |m, cx| {
        for (i, id) in episodes.iter().enumerate() {
            let text = m.current_body(id, cx).unwrap().plain_text();
            assert!(text.contains("新語") && !text.contains("旧語"), "episode {}: {text}", i + 1);
        }
    });

    win.open_item(cx, &ep0);
    win.press(cx, "ctrl-\\");
    win.ws(cx, |ws, w, cx| ws.open_in(1, &chapters[0], false, w, cx));
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.is_continuous()));
    win.focus_pane(cx, 0);
    win.press(cx, "end");
    win.type_text(cx, "追記");
    let pane1_first = win.pane(cx, 1).read_with(cx, |p, cx| p.editor().unwrap().read(cx).source(0).clone());
    assert!(text(cx, &pane1_first).contains("追記"), "Continuous view reflects live edits from split pane");
    win.close(cx);
}

#[gpui::test]
fn clicking_empty_pane_activates_it(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    // Split while pane 0 is empty so both panes are empty.
    win.press(cx, "ctrl-\\");
    assert_eq!(win.panes(cx).len(), 2);
    assert_eq!(win.active(cx), 1);

    // Click inside empty pane 0's body (left half of pane area between tree and inspector).
    let tw = win.tree_width(cx);
    let iw = win.ws.read_with(cx, |ws, _| ws.inspector_width());
    let pane0_x = tw + 100.0;
    let pane1_x = 1280.0 - iw - 100.0;
    win.click_at(cx, pane0_x, 400.0);
    assert_eq!(win.active(cx), 0, "clicking empty pane body activates pane 0");

    win.click_at(cx, pane1_x, 400.0);
    assert_eq!(win.active(cx), 1, "clicking empty pane body activates pane 1");

    win.click_at(cx, pane0_x, 52.0);
    assert_eq!(win.active(cx), 0, "clicking pane header activates pane 0");
    win.close(cx);
}

#[gpui::test]
fn invalid_utf8_opens_read_only_and_rewrite_makes_it_editable(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let path = text_path(&f, &f.a);
    fs::write(&path, b"abc\xffdef\n").unwrap();

    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    assert!(doc.read_with(cx, |m, _| m.buffer().is_read_only()), "invalid UTF-8 opens read-only");
    assert_eq!(text(cx, &doc), "abc\u{FFFD}def");

    // Typing while read-only changes nothing and leaves the raw bytes intact on disk.
    win.type_text(cx, "X");
    flush(cx, &win);
    assert_eq!(text(cx, &doc), "abc\u{FFFD}def");
    assert_eq!(fs::read(&path).unwrap(), b"abc\xffdef\n");

    let rewrite = cx.update(|cx| cx.t("doc.rewrite_utf8"));
    win.click_on(cx, "doc-read-only");
    cx.simulate_prompt_answer(&rewrite);
    cx.run_until_parked();
    flush(cx, &win);
    assert!(!doc.read_with(cx, |m, _| m.buffer().is_read_only()));
    assert_eq!(fs::read_to_string(&path).unwrap(), "abc\u{FFFD}def\n");

    win.press(cx, "end");
    win.type_text(cx, "Z");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "abc\u{FFFD}defZ\n");
    win.close(cx);
}

#[gpui::test]
fn a_shift_jis_file_shows_its_text_and_rewriting_keeps_it(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let path = text_path(&f, &f.a);
    // 猫と犬 in Shift_JIS.
    let sjis = b"\x94\x4C\x82\xC6\x8C\xA2\r\n";
    fs::write(&path, sjis).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    assert!(doc.read_with(cx, |m, _| m.buffer().is_read_only()));
    assert_eq!(text(cx, &doc), "猫と犬");
    let rewrite = cx.update(|cx| cx.t("doc.rewrite_utf8"));
    win.click_on(cx, "doc-read-only");
    cx.simulate_prompt_answer(&rewrite);
    cx.run_until_parked();
    win.press(cx, "end");
    win.type_text(cx, "X");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "猫と犬X\n");
    assert_eq!(fs::read(f.root.join(".ruqoku/originals/A.txt")).unwrap(), sjis);
    win.close(cx);
}

#[gpui::test]
fn shift_jis_notes_can_be_edited_and_their_file_is_kept(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let path = attachments(&f, &f.a).join("notes.txt");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // 猫と犬 in Shift_JIS.
    let sjis = b"\x94\x4C\x82\xC6\x8C\xA2";
    fs::write(&path, sjis).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    let input = inspector.read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "猫と犬");
    win.focus_input(cx, &input);
    win.press(cx, "end");
    win.type_text(cx, "X");
    wait(cx, &win, Duration::from_secs(1));
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "猫と犬X");
    assert_eq!(fs::read(f.root.join(".ruqoku/originals/notes.txt")).unwrap(), sjis);
    win.close(cx);
}

impl Win {
    fn export_ids(&self, cx: &mut TestAppContext, items: Vec<ItemId>) -> Vec<ItemId> {
        use ruqoku_core::collections::Subject;

        self.project(cx).update(cx, |m, cx| {
            m.export_texts_for_subject(&Subject::Items(items), cx).into_iter().map(|(id, _)| id).collect()
        })
    }

    fn copy_for_posting(&self, cx: &mut TestAppContext, id: &ItemId) -> String {
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("kept".into())));
        self.tree(cx).update(cx, |t, cx| t.select_items(std::slice::from_ref(id), cx));
        self.focus_tree(cx);
        self.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::CopyPlainText), cx));
        cx.run_until_parked();
        cx.read_from_clipboard().and_then(|i| i.text()).unwrap()
    }
}

#[gpui::test]
fn copy_for_posting_respects_include_in_export_and_tree_order(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let (ch, c1, c2) = {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let ch = p.create_item(ItemKind::Folder, "Ch", Place::LastIn(ms)).unwrap();
        let c1 = p.create_item(ItemKind::Text, "C1", Place::LastIn(ch.clone())).unwrap();
        let c2 = p.create_item(ItemKind::Text, "C2", Place::LastIn(ch.clone())).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        p.save_text(&ch, notation::read_document("フォルダ本文"), Vec::new());
        p.save_text(&c1, notation::read_document("除外"), Vec::new());
        p.save_text(&c2, notation::read_document("含む"), Vec::new());
        p.set_meta(&[ch.clone(), c1.clone()], MetaChange::IncludeInExport(false)).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        (ch, c1, c2)
    };

    let win = open(cx, &f.root);
    let ids = win.export_ids(cx, vec![c2.clone(), ch, f.b.clone(), f.a.clone(), c2.clone()]);
    assert_eq!(ids, [f.a.clone(), f.b.clone(), c2.clone()], "tree order, deduplicated, excluded omitted");

    assert_eq!(win.copy_for_posting(cx, &c1), "kept", "all excluded: leave the clipboard alone");
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let expected = cx.update(|cx| cx.t("copy.nothing"));
    assert!(notices.read_with(cx, |n, _| n.list().iter().any(|n| n.text == expected)));
    win.close(cx);
}

#[gpui::test]
fn copy_for_posting_takes_only_the_manuscript_like_export(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let note = {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let research = p.manifest().research.clone();
        let note = p.create_item(ItemKind::Text, "Note", Place::LastIn(research)).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        p.save_text(&note, notation::read_document("資料"), Vec::new());
        p.queue().flush(Duration::from_secs(5)).unwrap();
        note
    };
    let win = open(cx, &f.root);
    let manuscript = win.copy_for_posting(cx, &f.a);
    assert!(manuscript.contains("一二三"), "{manuscript:?}");
    assert_eq!(win.copy_for_posting(cx, &note), "kept", "Research alone has nothing to copy");
    let taken = win.export_ids(cx, vec![f.a.clone(), note]);
    assert_eq!(taken, [f.a.clone()], "a Research note adds nothing");
    win.close(cx);
}

#[gpui::test]
fn menus_and_live_shortcuts_update_immediately(cx: &mut TestAppContext) {
    use gpui_kit::MenuItem;
    use ruqoku_ui::{menus, widgets};

    let dir = tempfile::TempDir::new().unwrap();
    let (files, _) = AppFiles::load(dir.path().join("settings.toml"), dir.path().join("keymap.toml"));
    cx.update(|cx| {
        install(AppSettings { language: Some(Lang::En), ..AppSettings::default() }, cx);
        cx.set_global(files);
        menus::install(cx);
    });

    fn collect_actions(items: &[MenuItem], out: &mut Vec<&'static str>) {
        for it in items {
            match it {
                MenuItem::Action { action, .. } => out.push(action.name()),
                MenuItem::Submenu(sub) => collect_actions(&sub.items, out),
                _ => {}
            }
        }
    }

    let en_menus = cx.update(|cx| menus::build_native_menus(cx));
    let names: Vec<String> = en_menus.iter().map(|m| m.name.to_string()).collect();
    for expected in ["File", "Edit", "View", "Document", "Project", "Window", "Help"] {
        assert!(names.contains(&expected.to_string()), "missing top-level menu {expected}: {names:?}");
    }
    let mut actions = Vec::new();
    for m in &en_menus {
        collect_actions(&m.items, &mut actions);
    }
    for required in [
        "ruqoku::CopyKakuyomu",
        "ruqoku::CopyNarou",
        "ruqoku::CopyAlphaPolis",
        "ruqoku::CopyHameln",
        "ruqoku::CopyPixiv",
        "ruqoku::CopyNovelUp",
        "ruqoku::CopyTales",
        "ruqoku::CopyNote",
        "ruqoku::CopyEverystar",
        "ruqoku::CopyPlainReadings",
        "ruqoku::CopyPlainText",
        "ruqoku::OpenKeyboardShortcuts",
        "ruqoku::About",
        "ruqoku::ToggleTypewriterScrolling",
        "ruqoku::ToggleInvisibleCharacters",
        "ruqoku::ToggleNameUnderlines",
    ] {
        assert!(actions.contains(&required), "menu missing action {required}");
    }

    let before = cx.update(|cx| widgets::shortcut_label(cx, "ruqoku::SplitRight")).expect("default binding");
    assert_eq!(before, "Ctrl+\\");
    cx.update(|cx| {
        let cmd = command("ruqoku::SplitRight").unwrap();
        let k = cx.global::<ActiveKeymap>().keymap();
        let f9 = Keys::parse("f9", k.platform()).unwrap();
        let mut o = k.adding(cmd, Scope::Workspace, &f9);
        for old in k.keys_of(cmd, Scope::Workspace) {
            let tmp = Keymap::new(k.platform(), &o);
            o = tmp.removing(cmd, Scope::Workspace, &old);
        }
        keymap::install(Keymap::new(keymap::platform(cx), &o), cx);
        menus::install(cx);
    });
    assert_eq!(cx.update(|cx| widgets::shortcut_label(cx, "ruqoku::SplitRight")).as_deref(), Some("F9"));

    cx.update(|cx| set_language(Lang::Ja, cx));
    let ja_menus = cx.update(|cx| menus::build_native_menus(cx));
    let ja_names: Vec<String> = ja_menus.iter().map(|m| m.name.to_string()).collect();
    for expected in ["ファイル", "編集", "表示", "文書", "プロジェクト", "ウィンドウ", "ヘルプ"] {
        assert!(ja_names.contains(&expected.to_string()), "missing JA menu {expected}: {ja_names:?}");
    }
}

#[gpui::test]
fn invisibles_and_project_assist_overrides(cx: &mut TestAppContext) {
    use ruqoku_core::settings::{AssistSettings, TabInserts};
    use ruqoku_ui::actions::ToggleInvisibleCharacters;
    use ruqoku_ui::settings_page::update_settings;

    let dir = tempfile::TempDir::new().unwrap();
    let settings_path = dir.path().join("settings.toml");
    let (files, _) = AppFiles::load(settings_path.clone(), dir.path().join("keymap.toml"));
    let queue = files.queue.clone();
    cx.update(|cx| {
        install(AppSettings::default(), cx);
        cx.set_global(files);
    });
    let f = fixture();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let project = win.project(cx);

    assert!(!cx.read_global::<EditorConfig, _>(|c, _| c.settings().show_invisibles));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleInvisibleCharacters), cx));
    cx.run_until_parked();
    assert!(cx.read_global::<EditorConfig, _>(|c, _| c.settings().show_invisibles));
    cx.update(|cx| update_settings(cx, |s| s.show_fullwidth_spaces = true));
    queue.flush(Duration::from_secs(5)).unwrap();
    let reloaded = AppSettings::load_from(&settings_path).0;
    assert!(reloaded.show_invisibles && reloaded.show_fullwidth_spaces);

    let doc = win.doc(cx, 0);
    assert!(doc.read_with(cx, |m, _| m.config().assist.bracket_pairing));
    assert_eq!(doc.read_with(cx, |m, _| m.config().tab_inserts), TabInserts::FullWidthSpace);
    project.update(cx, |m, cx| {
        m.update_manifest(cx, |man| {
            man.use_app_assists = false;
            man.assists = Some(AssistSettings {
                bracket_pairing: false,
                tab_inserts: TabInserts::Tab,
                ..AssistSettings::default()
            });
        })
    });
    let eff = project.read_with(cx, |m, cx| m.effective_assists(cx));
    assert!(!eff.bracket_pairing);
    assert_eq!(eff.tab_inserts, TabInserts::Tab);
    assert!(!doc.read_with(cx, |m, _| m.config().assist.bracket_pairing));
    assert_eq!(doc.read_with(cx, |m, _| m.config().tab_inserts), TabInserts::Tab);

    win.close(cx);
}

#[gpui::test]
fn palette_dispatches_tree_commands_while_editing(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let tree = win.tree(cx);
    win.open_item(cx, &f.b);
    assert!(win.editor_focused(cx, 0));

    // Hide the tree sidebar while editing.
    win.press(cx, "ctrl-shift-l");

    // Open command palette and invoke a Scope::Tree command ("Move item up").
    win.choose_finder(cx, FinderKind::Commands, "Move item up");
    draw_revealed_tree_and_dispatch(cx, &win);

    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()));
    assert_eq!(tree_titles(cx, &win), ["B", "A"], "Tree-scoped command ran from palette while editing");
    assert!(
        win.with(cx, |w, cx| tree.read(cx).focus_handle(cx).contains_focused(w, cx)),
        "tree is visible and focused"
    );
    win.close(cx);
}

fn draw_revealed_tree_and_dispatch(cx: &mut TestAppContext, win: &Win) {
    for _ in 0..2 {
        win.with(cx, |w, cx| {
            w.simulate_next_frame(cx);
            frame(w, cx);
        });
        cx.run_until_parked();
    }
}

fn choose_tree_command(cx: &mut TestAppContext, win: &Win, name: &str) {
    win.choose_finder(cx, FinderKind::Commands, name);
    draw_revealed_tree_and_dispatch(cx, win);
    win.settle(cx);
}

fn start_with_a_note_chosen_in_research(cx: &mut TestAppContext) -> (Fixture, Win, ItemId) {
    let (f, win) = start(cx);
    let research = win.research(cx);
    let note = win
        .project(cx)
        .update(cx, |m, cx| m.command(cx, |p| p.create_item(ItemKind::Text, "Note", Place::LastIn(research))))
        .unwrap();
    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_and_show(&note, cx));
    win.settle(cx);
    (f, win, note)
}

fn in_trash(cx: &mut TestAppContext, win: &Win, id: &ItemId) -> bool {
    win.project(cx).read_with(cx, |m, _| m.project().in_trash(id))
}

#[gpui::test]
fn palette_tree_commands_act_on_the_document_being_written_in(cx: &mut TestAppContext) {
    let (f, win, note) = start_with_a_note_chosen_in_research(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-l");
    assert!(!win.shown(cx, "tree") && win.editor_focused(cx, 0));
    assert_eq!(win.tree(cx).read_with(cx, |t, cx| t.selection(cx)), [note.clone()], "the hidden tree is elsewhere");

    choose_tree_command(cx, &win, "Rename");
    win.type_text(cx, "Dawn");
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!((win.title_of(cx, &f.a), win.title_of(cx, &note)), ("Dawn".into(), "Note".into()));

    win.tree(cx).update(cx, |t, cx| t.select_and_show(&note, cx));
    win.focus_pane(cx, 0);
    choose_tree_command(cx, &win, "Move to trash");
    assert!(in_trash(cx, &win, &f.a), "the document being written in goes");
    assert!(!in_trash(cx, &win, &note), "what the tree was on stays");
    win.close(cx);
}

#[gpui::test]
fn palette_tree_commands_act_on_what_has_the_keyboard(cx: &mut TestAppContext) {
    let (f, win, note) = start_with_a_note_chosen_in_research(cx);
    win.open_item(cx, &f.a);
    win.focus_tree(cx);
    choose_tree_command(cx, &win, "Move to trash");
    assert!(in_trash(cx, &win, &note) && !in_trash(cx, &win, &f.a), "from the tree, its own choice");

    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.select_and_show(&f.b, cx));
    win.focus_tree(cx);
    win.settle(cx);
    assert_eq!(win.inspected(cx), [f.b.clone()]);
    let synopsis = win.ws.read_with(cx, |ws, cx| ws.inspector().read(cx).synopsis_input().clone());
    win.with(cx, |w, cx| synopsis.update(cx, |s, cx| s.focus(w, cx)));
    win.with(cx, frame);
    choose_tree_command(cx, &win, "Move to trash");
    assert!(in_trash(cx, &win, &f.b) && !in_trash(cx, &win, &f.a), "from the inspector, the item it shows");
    win.close(cx);
}

#[gpui::test]
fn palette_tree_commands_act_on_every_row_chosen_and_on_nothing_when_none_is(cx: &mut TestAppContext) {
    let (f, win, note) = start_with_a_note_chosen_in_research(cx);
    let pane = win.pane(cx, 0);
    let both = vec![f.a.clone(), f.b.clone()];
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_outline(both.clone(), w, cx);
            p.focus(w, cx);
        })
    });
    win.press(cx, "ctrl-shift-l");
    let outline = pane.read_with(cx, |p, _| p.outline().unwrap().clone());
    assert!(outline.read_with(cx, |o, _| o.selection().is_empty()));
    let trashed = |cx: &mut TestAppContext| [&f.a, &f.b, &note].map(|id| in_trash(cx, &win, id));

    choose_tree_command(cx, &win, "Move to trash");
    assert_eq!(trashed(cx), [false; 3], "no row is chosen, and what the hidden tree is on is not taken instead");
    let tree = win.tree(cx);
    let in_tree = win.with(cx, |w, cx| tree.read(cx).focus_handle(cx).contains_focused(w, cx));
    assert!(in_tree, "the tree is there to choose in");

    win.focus_pane(cx, 0);
    win.press(cx, "down shift-down");
    assert_eq!(outline.read_with(cx, |o, _| o.selection()), both);
    choose_tree_command(cx, &win, "Move to trash");
    assert_eq!(trashed(cx), [true, true, false]);
    win.close(cx);
}

#[gpui::test]
fn hiding_a_panel_leaves_the_keyboard_in_the_other_one(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{ToggleInspector, ToggleTree};
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    if !win.shown(cx, "inspector") {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleInspector), cx));
        win.settle(cx);
    }
    let inspector = win.ws.read_with(cx, |ws, cx| ws.inspector().read(cx).focus_handle(cx));
    win.with(cx, |w, cx| inspector.focus(w, cx));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleTree), cx));
    win.settle(cx);
    assert!(!win.shown(cx, "tree"));
    assert!(win.with(cx, |w, _| inspector.is_focused(w)));
    win.press(cx, "secondary-shift-f");
    win.type_text(cx, "a");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleInspector), cx));
    win.settle(cx);
    assert!(!win.shown(cx, "inspector"));
    win.type_text(cx, "b");
    let query = win.ws.read_with(cx, |ws, cx| ws.search().read(cx).query_input().read(cx).value().to_string());
    assert_eq!(query, "ab");
    win.close(cx);
}

#[gpui::test]
fn palette_move_to_trash_takes_exactly_what_is_chosen_beside_the_page(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, CollectionRef};

    let (f, win, note) = start_with_a_note_chosen_in_research(cx);
    let manuscript = win.manuscript(cx);
    let (chapter, both) = win.project(cx).update(cx, |m, cx| {
        let chapter = m
            .command(cx, |p| p.create_item(ItemKind::Folder, "Chapter", Place::LastIn(manuscript)))
            .unwrap();
        m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(chapter.clone()))).unwrap();
        let items = vec![f.b.clone(), note.clone()];
        let both = m.command(cx, |p| p.create_collection("Both", None, CollectionKind::Manual { items })).unwrap();
        (chapter, both)
    });
    win.open_item(cx, &f.a);
    let trashed = |cx: &mut TestAppContext| [&f.a, &f.b, &note, &chapter].map(|id| in_trash(cx, &win, id));

    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "四五");
    win.settle(cx);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    assert_eq!(search.read_with(cx, |s, _| s.current_item()), Some(f.b.clone()));
    choose_tree_command(cx, &win, "Move to trash");
    assert_eq!(trashed(cx), [false; 4], "a search with results, and none of them opened");

    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![chapter.clone()], w, cx);
            p.focus(w, cx);
        })
    });
    win.settle(cx);
    choose_tree_command(cx, &win, "Move to trash");
    assert_eq!(trashed(cx), [false; 4], "a chapter's cards with none chosen");

    win.open_item(cx, &f.a);
    let collections = win.ws.read_with(cx, |ws, _| ws.collections().clone());
    collections.update(cx, |c, cx| c.select_collection(CollectionRef::User(both), cx));
    win.ws(cx, |ws, w, cx| ws.show_sidebar(SidebarTab::Collections, w, cx));
    win.settle(cx);
    choose_tree_command(cx, &win, "Move to trash");
    assert_eq!(trashed(cx), [false; 4], "a collection with nothing chosen in it");

    win.ws(cx, |ws, w, cx| ws.show_sidebar(SidebarTab::Collections, w, cx));
    win.settle(cx);
    win.press(cx, "down shift-down");
    assert_eq!(collections.read_with(cx, |c, _| c.selection()), [f.b.clone(), note.clone()]);
    choose_tree_command(cx, &win, "Move to trash");
    assert_eq!(trashed(cx), [false, true, true, false], "items chosen under two top-level folders");
    win.close(cx);
}

#[gpui::test]
fn the_palette_opened_from_quick_open_acts_on_what_had_the_keyboard_before(cx: &mut TestAppContext) {
    let (f, win, note) = start_with_a_note_chosen_in_research(cx);
    win.open_item(cx, &f.a);
    win.focus_tree(cx);
    win.press(cx, "secondary-p");
    choose_tree_command(cx, &win, "Move to trash");
    assert!(in_trash(cx, &win, &note) && !in_trash(cx, &win, &f.a));
    win.close(cx);
}

const OLDER: &str = "甲乙丙丁\n戊己庚\n辛壬癸";
const NEWER: &str = "甲丙丁\n戊己庚子\n辛壬癸丑寅";

fn start_comparing(cx: &mut TestAppContext) -> (Fixture, Win) {
    story(cx, NEWER, "犬")
}

fn compare_with(cx: &mut TestAppContext, win: &Win, id: &ItemId, older: &str) -> Entity<CompareView> {
    let snap = win.manual_snapshot(cx, id, older, "older");
    press_compare(cx, win, snap)
}

fn press_compare(cx: &mut TestAppContext, win: &Win, snap: SnapshotInfo) -> Entity<CompareView> {
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    inspector.update(cx, |i, cx| i.compare(Versions::against_current(snap), cx));
    win.redraw(cx);
    win.pane(cx, 0).read_with(cx, |p, _| p.compare().cloned()).expect("the pane shows the compare view")
}

fn changes(v: &CompareView, cx: &App) -> Option<usize> {
    v.diff().map(|d| d.read(cx).changes())
}

fn current_change(v: &CompareView, cx: &App) -> Option<usize> {
    v.diff().and_then(|d| d.read(cx).current_change())
}

fn compared_text(cx: &mut TestAppContext, view: &Entity<CompareView>) -> String {
    view.read_with(cx, |v, cx| v.keyboard_editor(cx).expect("compared").read(cx).source(0).read(cx).doc().plain_text())
}

#[gpui::test]
fn compare_view_can_step_between_changes_at_the_same_caret(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "いったいどこで生れたかとんと見当がつかぬ。", "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let view = compare_with(cx, &win, &f.a, "A\nどこで生れたかとんと見当がつかぬ。");
    toggle_side_by_side(cx, &win);
    assert_eq!(view.read_with(cx, |v, cx| changes(v, cx)), Some(2));
    for key in ["f7", "shift-f7"] {
        for k in [1, 0] {
            win.press(cx, key);
            assert_eq!(view.read_with(cx, |v, cx| current_change(v, cx)), Some(k), "{key}");
        }
    }
    win.close(cx);
}

#[gpui::test]
fn compare_view_steps_through_the_changes(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    assert_eq!(view.read_with(cx, |v, cx| (changes(v, cx), v.net_chars())), (Some(3), Some(2)), "three changes, net two characters");
    assert_eq!(compared_text(cx, &view), "甲乙丙丁\n戊己庚子\n辛壬癸丑寅", "both versions in one text");
    let at = |cx: &mut TestAppContext| {
        let caret_para = |v: &CompareView, cx: &App| v.keyboard_editor(cx).unwrap().read(cx).selection().head.pos.para;
        view.read_with(cx, |v, cx| (current_change(v, cx), caret_para(v, cx)))
    };
    assert_eq!(at(cx), (Some(0), 0), "the view opens on the first change");
    win.press(cx, "f7");
    assert_eq!(at(cx), (Some(1), 1));
    win.press(cx, "f7");
    assert_eq!(at(cx), (Some(2), 2));
    win.press(cx, "f7");
    assert_eq!(at(cx), (Some(0), 0), "past the last change, round to the first");
    win.press(cx, "shift-f7");
    assert_eq!(at(cx), (Some(2), 2), "before the first, round to the last");
    win.press(cx, "shift-f7");
    assert_eq!(at(cx), (Some(1), 1));

    let mode = |cx: &mut TestAppContext| {
        let pane = win.pane(cx, 0);
        pane.read_with(cx, |p, cx| (p.mode(cx), p.state(cx).mode))
    };
    assert_eq!(mode(cx), (Some(WritingMode::Horizontal), None), "the pane's writing mode");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
    cx.run_until_parked();
    assert_eq!(mode(cx), (Some(WritingMode::Vertical), Some(WritingMode::Vertical)), "and the pane keeps it");
    win.close(cx);
}

#[gpui::test]
fn compare_view_copies_but_takes_no_typing(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    let shown = compared_text(cx, &view);
    win.type_text(cx, "あ");
    win.press(cx, "backspace enter ctrl-v");
    assert_eq!(compared_text(cx, &view), shown, "typing and pasting leave the comparison as it was");
    win.press(cx, "ctrl-a ctrl-c");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some(shown));
    flush(cx, &win);
    let project = win.project(cx);
    assert_eq!(project.read_with(cx, |m, cx| m.current_body(&f.a, cx).unwrap().plain_text()), NEWER);
    assert!(auto_snapshots(cx, &win, &f.a).is_empty());
    win.close(cx);
}

#[gpui::test]
fn restoring_from_the_compare_view_keeps_the_current_text_first(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    view.update(cx, |v, cx| v.restore(Side::Older, cx));
    win.redraw(cx);
    assert!(win.pane(cx, 0).read_with(cx, |p, _| p.compare().is_none()), "the pane shows the document again");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), OLDER);
    assert_eq!(auto_snapshots(cx, &win, &f.a), [(Some(Reason::Restore), NEWER.to_string())], "the text restored over is kept as a snapshot");
    win.close(cx);
}

#[gpui::test]
fn compare_restore_change_leaves_the_others_and_the_undo_history(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    let (f, win) = start_comparing(cx);
    win.press(cx, "ctrl-end");
    win.type_text(cx, "終");
    let doc = win.doc(cx, 0);
    doc.update(cx, |m, cx| {
        m.add_comment(Pos::new(0, 6)..Pos::new(0, 9), Kind::REVISION, "丁".into(), cx);
    });
    let view = compare_with(cx, &win, &f.a, OLDER);
    win.press(cx, "f7");
    win.click_on(cx, "compare-restore-change");
    win.click_on(cx, "compare-restore-change");
    let partial = "甲丙丁\n戊己庚\n辛壬癸丑寅終";
    assert_eq!(text(cx, &doc), partial, "only the middle change, even on a double click");
    wait(cx, &win, still());
    assert_eq!(view.read_with(cx, |v, cx| (changes(v, cx), current_change(v, cx))), (Some(2), Some(1)));
    toggle_side_by_side(cx, &win);
    assert_eq!(version_text(cx, &view, Side::Newer), partial);
    assert_eq!(carets(cx, &view), [(2, "辛壬癸".len()); 2]);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::RestoreChange), cx));
    wait(cx, &win, still());
    assert_eq!(text(cx, &doc), "甲丙丁\n戊己庚\n辛壬癸");
    win.click_on(cx, "compare-restore-change");
    wait(cx, &win, still());
    assert_eq!(view.read_with(cx, |v, cx| (changes(v, cx), current_change(v, cx))), (Some(0), None));
    assert_eq!(text(cx, &doc), OLDER);
    assert_eq!(doc.read_with(cx, |m, _| m.comments()[0].start), Pos::new(0, 9));
    close_compare(cx, &win, &view);
    win.press(cx, "ctrl-z ctrl-z");
    assert_eq!(text(cx, &doc), partial);
    assert_eq!(doc.read_with(cx, |m, _| m.comments()[0].start), Pos::new(0, 6));
    win.press(cx, "ctrl-z");
    assert_eq!(text(cx, &doc), format!("{NEWER}終"));
    win.press(cx, "ctrl-z");
    assert_eq!(text(cx, &doc), NEWER, "undo still reaches the edit before comparing");
    assert!(!auto_snapshots(cx, &win, &f.a).iter().any(|s| s.0 == Some(Reason::Restore)));
    win.close(cx);
}

#[gpui::test]
fn compare_restore_change_opens_the_closed_draft_not_the_inline_text(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_only(&f.a, cx));
    cx.run_until_parked();
    let view = compare_with(cx, &win, &f.a, "一二");
    assert!(win.project(cx).read_with(cx, |m, _| m.open_doc(&f.a).is_none()));
    win.click_on(cx, "compare-restore-change");
    wait(cx, &win, still());
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &f.a)).unwrap(), "一二\n");
    close_compare(cx, &win, &view);
    win.press(cx, "ctrl-z");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "一二三");
    win.close(cx);
}

#[gpui::test]
fn compare_restore_change_cannot_replace_invalid_utf8(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let path = text_path(&f, &f.a);
    fs::write(&path, [0xff, b'a']).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    assert!(doc.read_with(cx, |m, _| m.buffer().is_read_only()));
    let view = compare_with(cx, &win, &f.a, "一二");
    win.click_on(cx, "compare-restore-change");
    wait(cx, &win, still());
    flush(cx, &win);
    assert_eq!(view.read_with(cx, |v, cx| changes(v, cx)), Some(1));
    assert_eq!(fs::read(path).unwrap(), [0xff, b'a']);
    win.close(cx);
}

#[gpui::test]
fn compare_restore_change_refuses_stale_locked_and_conflicting_drafts(cx: &mut TestAppContext) {
    let (f, win, _view) = comparing_beside(cx, OLDER, NEWER);
    let doc = win.doc(cx, 1);
    win.focus_pane(cx, 1);
    win.press(cx, "ctrl-home");
    win.type_text(cx, "続");
    win.click_on(cx, "compare-restore-change");
    assert_eq!(text(cx, &doc), format!("続{NEWER}"));
    wait(cx, &win, still());
    doc.update(cx, |d, cx| d.set_lock(Some(TextLock::Manual), cx));
    win.click_on(cx, "compare-restore-change");
    assert_eq!(text(cx, &doc), format!("続{NEWER}"));
    doc.update(cx, |d, cx| d.set_lock(None, cx));
    let path = text_path(&f, &f.a);
    fs::write(&path, "外の版\n").unwrap();
    outside(cx, &win, std::slice::from_ref(&path));
    flush(cx, &win);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [path]);
    win.click_on(cx, "compare-restore-change");
    assert_eq!(text(cx, &doc), format!("続{NEWER}"));
    win.close(cx);
}

#[gpui::test]
fn an_unreadable_snapshot_says_why_it_cannot_be_compared(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let snap = win.project(cx).read_with(cx, |m, _| {
        m.project().take_snapshot(&f.a, &notation::read_document(OLDER), SnapshotKind::Manual, "", None)
    });
    flush(cx, &win);
    let file = attachments(&f, &f.a).join("snapshots").join(format!("{}.txt", snap.id));
    fs::remove_file(file).unwrap();
    let view = press_compare(cx, &win, snap);
    assert!(view.read_with(cx, |v, cx| v.failure().is_some() && v.keyboard_editor(cx).is_none()));
    view.update(cx, |v, cx| v.close(cx));
    cx.run_until_parked();
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), NEWER);
    win.close(cx);
}

#[gpui::test]
fn closing_the_compare_view_returns_to_the_document(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    win.press(cx, "down end");
    let caret = win.caret(cx, 0);
    let view = compare_with(cx, &win, &f.a, OLDER);
    let pane = win.pane(cx, 0);
    let state = pane.read_with(cx, |p, cx| p.state(cx));
    assert_eq!((state.item.as_ref(), state.view), (Some(&f.a), Some(ViewKind::Editor)), "saved as the document");
    assert_eq!(state.carets.get(&f.a).map(|c| (c.para, c.off)), Some(caret));
    assert_eq!(win.inspected(cx), [f.a.clone()]);

    close_compare(cx, &win, &view);
    assert!(pane.read_with(cx, |p, _| p.compare().is_none()));
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), NEWER);
    assert_eq!(win.caret(cx, 0), caret, "the caret is where it was");
    assert!(win.editor_focused(cx, 0));

    compare_with(cx, &win, &f.a, OLDER);
    win.close(cx);
    let win = open(cx, &f.root);
    let pane = win.pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.compare().is_none()), "a restart shows the document");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

fn toggle_side_by_side(cx: &mut TestAppContext, win: &Win) {
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleSideBySide), cx));
    win.redraw(cx);
}

fn version(cx: &mut TestAppContext, view: &Entity<CompareView>, side: Side) -> Entity<EditorView> {
    view.read_with(cx, |v, cx| v.diff().expect("compared").read(cx).side(side).clone())
}

fn version_text(cx: &mut TestAppContext, view: &Entity<CompareView>, side: Side) -> String {
    version(cx, view, side).read_with(cx, |e, cx| e.source(0).read(cx).doc().plain_text())
}

fn carets(cx: &mut TestAppContext, view: &Entity<CompareView>) -> [(usize, usize); 2] {
    [Side::Older, Side::Newer].map(|side| {
        version(cx, view, side).read_with(cx, |e, _| (e.selection().head.pos.para, e.selection().head.pos.off))
    })
}

#[gpui::test]
fn side_by_side_shows_each_version_at_the_current_change(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    assert_eq!(view.read_with(cx, |v, _| v.presentation()), ComparePresentation::Inline);
    win.press(cx, "f7");
    toggle_side_by_side(cx, &win);
    let shown = |cx: &mut TestAppContext| view.read_with(cx, |v, cx| (v.presentation(), current_change(v, cx)));
    assert_eq!(shown(cx), (ComparePresentation::SideBySide, Some(1)), "switching keeps the current change");
    assert_eq!(version_text(cx, &view, Side::Older), OLDER);
    assert_eq!(version_text(cx, &view, Side::Newer), NEWER);
    assert_eq!(carets(cx, &view), [(1, "戊己庚".len()); 2], "both versions are at the change");
    win.press(cx, "f7");
    assert_eq!(shown(cx), (ComparePresentation::SideBySide, Some(2)));
    assert_eq!(carets(cx, &view), [(2, "辛壬癸".len()); 2]);
    win.press(cx, "shift-f7 shift-f7");
    assert_eq!(carets(cx, &view), [(0, "甲".len()); 2]);
    toggle_side_by_side(cx, &win);
    assert_eq!(shown(cx), (ComparePresentation::Inline, Some(0)));
    let inline_caret = view.read_with(cx, |v, cx| v.keyboard_editor(cx).unwrap().read(cx).selection().head.pos);
    assert_eq!(inline_caret, Pos::new(0, "甲".len()));
    win.close(cx);
}

type Tint = (MarkKind, [f32; 4], f32);

fn change_tints(cx: &mut TestAppContext, win: &Win) -> Vec<Tint> {
    cx.executor().advance_clock(Duration::from_millis(300));
    win.with(cx, |w, cx| {
        frame(w, cx);
        let k = w.scale_factor();
        w.painted_quads()
            .iter()
            .filter_map(|q| {
                let c = q.background.as_solid()?;
                let kind = match c.h {
                    _ if c.s < 0.3 || !(0.1..0.5).contains(&c.a) => return None,
                    h if (0.4..0.52).contains(&h) => MarkKind::Inserted,
                    h if !(0.05..0.95).contains(&h) => MarkKind::Deleted,
                    _ => return None,
                };
                let (left, top) = (q.bounds.origin.x.0 / k, q.bounds.origin.y.0 / k);
                let edges = [left, top, left + q.bounds.size.width.0 / k, top + q.bounds.size.height.0 / k];
                Some((kind, edges, c.a))
            })
            .collect()
    })
}

#[gpui::test]
fn side_by_side_marks_removals_in_the_older_version_and_additions_in_the_newer(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "甲乙丁\n同じ\n丁戊己庚", "犬");
    let win = open_sized(cx, &f.root, size(px(1700.0), px(820.0)));
    win.open_item(cx, &f.a);
    compare_with(cx, &win, &f.a, "甲乙丙\n同じ\n丁戊己");
    toggle_side_by_side(cx, &win);
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        let tints = change_tints(cx, &win);
        let (removed, added): (Vec<&Tint>, Vec<&Tint>) = tints.iter().partition(|t| t.0 == MarkKind::Deleted);
        assert_eq!((removed.len(), added.len()), (1, 2), "{mode:?}: 丙 removed, 丁 and 庚 added: {tints:?}");
        let (r, a) = (removed[0].1, added[0].1);
        let apart = match mode {
            WritingMode::Horizontal => added.iter().all(|a| r[2] <= a.1[0]),
            WritingMode::Vertical => added.iter().all(|a| a.1[2] <= r[0]),
        };
        assert!(apart, "{mode:?}: the older version comes first: {r:?} then {a:?}");
        let strong = |v: &[&Tint]| v.iter().filter(|t| t.2 > 0.3).count();
        assert_eq!((strong(&removed), strong(&added)), (1, 1), "{mode:?}: the current change is stronger on both");
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
        cx.run_until_parked();
    }
    win.close(cx);
}

fn long_versions() -> (String, String) {
    let old: Vec<String> = (0..300).map(|i| format!("{i:03}{}", "あ".repeat(30))).collect();
    let mut new: Vec<String> = old[..20].to_vec();
    new.push(format!("{}追加", old[20]));
    new.extend_from_slice(&old[21..120]);
    new.extend_from_slice(&old[150..201]);
    new.extend((0..30).map(|k| format!("新{k:02}{}", "い".repeat(30))));
    new.extend_from_slice(&old[201..]);
    (old.join("\n"), new.join("\n"))
}

fn comparing_long_versions(cx: &mut TestAppContext) -> (Fixture, Win, Entity<CompareView>) {
    let (older, newer) = long_versions();
    let f = fixture_with(cx, &newer, "犬");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let view = compare_with(cx, &win, &f.a, &older);
    toggle_side_by_side(cx, &win);
    (f, win, view)
}

fn text_sizes(cx: &mut TestAppContext, win: &Win) {
    cx.update(|cx| {
        cx.global_mut::<EditorConfig>().update_settings(|s| {
            (s.vertical.size, s.vertical.line_spacing) = (18.0, 1.8);
            (s.horizontal.size, s.horizontal.line_spacing) = (16.0, 2.0);
        })
    });
    win.redraw(cx);
}

fn wheel(cx: &mut TestAppContext, win: &Win, (x, y): (f32, f32)) {
    win.with(cx, |w, cx| {
        let ev = gpui_kit::ScrollEvent {
            position: point(px(x), px(y)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-100.0))),
            ..Default::default()
        };
        w.dispatch_event(ev.to_platform_input(), cx);
        frame(w, cx);
    });
    win.redraw(cx);
}

#[gpui::test]
fn side_by_side_versions_scroll_together(cx: &mut TestAppContext) {
    let (_f, win, view) = comparing_long_versions(cx);
    text_sizes(cx, &win);
    let edge = |cx: &mut TestAppContext, side| version(cx, &view, side).read_with(cx, |e, _| e.scroll_pos());
    let put = |cx: &mut TestAppContext, side, para, into| {
        version(cx, &view, side).update(cx, |e, cx| e.scroll_to(ScrollPos { src: 0, para, into }, cx));
        win.with(cx, frame);
    };
    let level = |o: ScrollPos, n: ScrollPos| (o.into - n.into).abs() < 0.02;
    let halves = [
        (WritingMode::Horizontal, (430.0, 450.0), (810.0, 450.0)),
        (WritingMode::Vertical, (810.0, 450.0), (430.0, 450.0)),
    ];
    for (mode, older, newer) in halves {
        assert_eq!(version(cx, &view, Side::Older).read_with(cx, |e, _| e.mode()), mode);
        put(cx, Side::Older, 50, 0.0);
        wheel(cx, &win, older);
        let (o, n) = (edge(cx, Side::Older), edge(cx, Side::Newer));
        assert!((50..60).contains(&o.para) && o != ScrollPos { src: 0, para: 50, into: 0.0 }, "{mode:?}: the wheel scrolled: {o:?}");
        assert!(n.para == o.para && level(o, n), "{mode:?}: a paragraph both have lines up: {o:?} {n:?}");

        put(cx, Side::Older, 119, 0.5);
        wheel(cx, &win, older);
        let (o, n) = (edge(cx, Side::Older), edge(cx, Side::Newer));
        assert!((120..150).contains(&o.para), "{mode:?}: into the paragraphs only the older has: {o:?}");
        assert!(n.para == 120 && n.into < 0.01, "{mode:?}: the newer waits where they were: {n:?}");

        put(cx, Side::Older, 170, 0.0);
        wheel(cx, &win, older);
        let (o, n) = (edge(cx, Side::Older), edge(cx, Side::Newer));
        assert!(n.para + 30 == o.para && level(o, n), "{mode:?}: past them the rows line up again: {o:?} {n:?}");

        put(cx, Side::Newer, 170, 0.5);
        wheel(cx, &win, newer);
        let (o, n) = (edge(cx, Side::Older), edge(cx, Side::Newer));
        assert!((171..201).contains(&n.para), "{mode:?}: into the paragraphs only the newer has: {n:?}");
        assert!(o.para == 201 && o.into < 0.01, "{mode:?}: the older waits where they will be: {o:?}");

        put(cx, Side::Newer, 250, 0.0);
        wheel(cx, &win, newer);
        let (o, n) = (edge(cx, Side::Older), edge(cx, Side::Newer));
        assert!((250..260).contains(&n.para) && n.para as f32 + n.into > 250.0 && o.para == n.para && level(o, n), "{mode:?}: {o:?} {n:?}");

        put(cx, Side::Older, 30, 0.0);
        win.redraw(cx);
        assert_eq!(edge(cx, Side::Newer), n, "{mode:?}: a scroll made from outside does not echo");
        assert_eq!(edge(cx, Side::Older).para, 30, "{mode:?}: nor comes back");

        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
        win.redraw(cx);
    }
    win.close(cx);
}

#[gpui::test]
fn next_change_shows_it_in_both_versions(cx: &mut TestAppContext) {
    let (_f, win, view) = comparing_long_versions(cx);
    let old20 = format!("020{}", "あ".repeat(30));
    let shows = |cx: &mut TestAppContext, side, para: usize| {
        let at = version(cx, &view, side).read_with(cx, |e, _| e.scroll_pos().para);
        at <= para && para < at + 20
    };
    let changes = [(1, (120, 0), (120, 0)), (2, (201, 0), (171, 0)), (0, (20, old20.len()), (20, old20.len()))];
    for (k, older, newer) in changes {
        win.press(cx, "f7");
        assert_eq!(view.read_with(cx, |v, cx| current_change(v, cx)), Some(k));
        assert_eq!(carets(cx, &view), [older, newer], "change {k}");
        assert!(shows(cx, Side::Older, older.0) && shows(cx, Side::Newer, newer.0), "change {k} is in view on both");
    }
    win.close(cx);
}

#[gpui::test]
fn either_version_is_copied_from_the_keyboard(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    toggle_side_by_side(cx, &win);
    let copied = |cx: &mut TestAppContext| {
        win.press(cx, "ctrl-a ctrl-c");
        cx.read_from_clipboard().and_then(|c| c.text())
    };
    assert_eq!(copied(cx).as_deref(), Some(NEWER), "the keyboard starts in the current text");
    win.press(cx, "f6");
    assert_eq!(copied(cx).as_deref(), Some(OLDER), "F6 moves it to the snapshot");
    win.type_text(cx, "あ");
    win.press(cx, "backspace enter ctrl-v");
    win.press(cx, "f6");
    assert_eq!(copied(cx).as_deref(), Some(NEWER), "and back");
    win.type_text(cx, "あ");
    win.press(cx, "backspace enter ctrl-v");
    assert_eq!([Side::Older, Side::Newer].map(|s| version_text(cx, &view, s)), [OLDER, NEWER], "typing and pasting change neither version");
    win.close(cx);
}

#[gpui::test]
fn writing_mode_and_zoom_apply_to_both_versions(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    toggle_side_by_side(cx, &win);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
    cx.run_until_parked();
    win.press(cx, "ctrl-=");
    let looks = |cx: &mut TestAppContext| {
        [Side::Older, Side::Newer].map(|s| version(cx, &view, s).read_with(cx, |e, _| (e.mode(), e.zoom())))
    };
    assert_eq!(looks(cx), [(WritingMode::Vertical, 1.1); 2]);
    toggle_side_by_side(cx, &win);
    let inline = view.read_with(cx, |v, cx| v.keyboard_editor(cx).map(|e| (e.read(cx).mode(), e.read(cx).zoom())));
    assert_eq!(inline, Some((WritingMode::Vertical, 1.1)), "and to the inline text");
    let pane = win.pane(cx, 0);
    assert_eq!(pane.read_with(cx, |p, cx| (p.state(cx).mode, p.state(cx).zoom)), (Some(WritingMode::Vertical), 1.1));
    win.close(cx);
}

#[gpui::test]
fn the_compare_presentation_is_remembered(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    toggle_side_by_side(cx, &win);
    view.update(cx, |v, cx| v.close(cx));
    cx.run_until_parked();
    let view = compare_with(cx, &win, &f.a, OLDER);
    assert_eq!(view.read_with(cx, |v, _| v.presentation()), ComparePresentation::SideBySide);
    win.close(cx);
    let win = open(cx, &f.root);
    let view = compare_with(cx, &win, &f.a, OLDER);
    assert_eq!(view.read_with(cx, |v, _| v.presentation()), ComparePresentation::SideBySide, "after a restart");
    win.close(cx);
}

#[gpui::test]
fn undo_restore_reverts_only_the_restore(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::TreeUndo;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    let snap = win.manual_snapshot(cx, &f.a, "初稿", "").id;
    flush(cx, &win);
    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_only(&f.a, cx));
    cx.run_until_parked();
    assert_eq!(win.inspected(cx), [f.a.clone()]);
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Snapshots, w, cx)));
    let body = |cx: &mut TestAppContext| {
        flush(cx, &win);
        project.read_with(cx, |m, cx| m.current_body(&f.a, cx).unwrap().plain_text())
    };
    let offered = |cx: &mut TestAppContext| inspector.read_with(cx, |i, cx| i.can_undo_restore(cx));

    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.b, "乙")).unwrap());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.restore_snapshot(f.a.clone(), snap, w, cx)));
    cx.run_until_parked();
    assert_eq!(body(cx), "初稿");
    assert!(offered(cx), "a restore offers Undo restore");

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(body(cx), "一二三", "the tree's undo reverted the restore");
    assert!(!offered(cx), "once the restore is undone, Undo restore is not offered");

    let synopsis = inspector.read_with(cx, |i, _| i.synopsis_input().clone());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
    win.with(cx, |w, cx| {
        frame(w, cx);
        synopsis.update(cx, |s, cx| s.focus(w, cx));
        frame(w, cx);
        w.dispatch_action(Box::new(TreeUndo), cx);
    });
    cx.run_until_parked();
    assert_eq!(win.title_of(cx, &f.b), "乙", "tree undo in the inspector leaves the rename alone");
    win.close(cx);
}

const LATEST: &str = "甲乙";
const NOW: &str = "甲";

fn three_snapshots(cx: &mut TestAppContext) -> (Fixture, Win, [SnapshotInfo; 3]) {

    let (f, win) = story(cx, NOW, "犬");
    let snaps = [(OLDER, "first"), (NEWER, "second"), (LATEST, "third")]
        .map(|(text, title)| win.manual_snapshot(cx, &f.a, text, title));
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Snapshots, w, cx)));
    win.redraw(cx);
    (f, win, snaps)
}

fn snapshot_selection(cx: &mut TestAppContext, win: &Win) -> Vec<SnapshotId> {
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    inspector.read_with(cx, |i, _| i.selected_snapshots().to_vec())
}

fn ids(snaps: &[&SnapshotInfo]) -> Vec<SnapshotId> {
    snaps.iter().map(|s| s.id.clone()).collect()
}

fn shown_compare(cx: &mut TestAppContext, win: &Win) -> Option<Entity<CompareView>> {
    win.pane(cx, 0).read_with(cx, |p, _| p.compare().cloned())
}

fn compare_selected(cx: &mut TestAppContext, win: &Win) -> Entity<CompareView> {
    win.click_on(cx, "snap-compare");
    shown_compare(cx, win).expect("the pane shows the compare view")
}

fn close_compare(cx: &mut TestAppContext, win: &Win, view: &Entity<CompareView>) {
    view.update(cx, |v, cx| v.close(cx));
    win.redraw(cx);
}

#[gpui::test]
fn the_snapshots_command_gives_the_newest_one_the_keyboard(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    win.choose_finder(cx, FinderKind::Commands, "Snapshots");
    win.type_text(cx, "初稿");
    win.press(cx, "enter");
    win.settle(cx);
    win.flush(cx);
    let taken = win.project(cx).read_with(cx, |m, _| m.project().snapshots(&f.a).list());
    assert_eq!(taken.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["初稿"], "with none yet, a title for one");

    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    for listed in ["already", "by the command"] {
        if listed == "by the command" {
            win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
            win.open_item(cx, &f.b);
            win.open_item(cx, &f.a);
        }
        win.focus_pane(cx, 0);
        win.choose_finder(cx, FinderKind::Commands, "Snapshots");
        win.settle(cx);
        win.type_text(cx, "x");
        assert_eq!(text(cx, &doc), "一二三", "typing doesn't reach the manuscript, listed {listed}");
        win.press_focused_button(cx);
        assert_eq!(snapshot_selection(cx, &win), ids(&[&taken[0]]), "Enter chooses the newest, listed {listed}");
    }
    let later = notation::read_document(NEWER);
    win.project(cx).update(cx, |m, cx| m.auto_snapshot(&f.a, &later, Reason::Replace, cx));
    win.settle(cx);
    win.tab_from_button(cx);
    win.press_focused_button(cx);
    let view = shown_compare(cx, &win).expect("Tab goes on to its buttons");
    assert_eq!(version_text(cx, &view, Side::Older), "一二三", "a newer snapshot leaves the keyboard where it is");
    win.close(cx);
}

#[gpui::test]
fn a_click_selects_a_snapshot_and_the_modifier_adds_or_takes_one_out(cx: &mut TestAppContext) {
    let (_f, win, [first, second, third]) = three_snapshots(cx);
    win.click_on(cx, "snap-row-0");
    assert_eq!(snapshot_selection(cx, &win), ids(&[&third]));
    win.click_on(cx, "snap-row-1");
    assert_eq!(snapshot_selection(cx, &win), ids(&[&second]), "a click selects the row alone");
    win.ctrl_click_on(cx, "snap-row-2");
    assert_eq!(snapshot_selection(cx, &win), ids(&[&second, &first]), "the modifier adds one");
    win.ctrl_click_on(cx, "snap-row-0");
    assert_eq!(snapshot_selection(cx, &win), ids(&[&second, &first, &third]));
    win.ctrl_click_on(cx, "snap-row-1");
    assert_eq!(snapshot_selection(cx, &win), ids(&[&first, &third]), "and takes one out");
    win.close(cx);
}

#[gpui::test]
fn comparing_snapshots_takes_exactly_two(cx: &mut TestAppContext) {
    let (f, win, _) = three_snapshots(cx);
    assert!(!win.shown(cx, "snap-compare"), "none selected");
    win.click_on(cx, "snap-row-0");
    assert!(!win.shown(cx, "snap-compare"), "one selected");
    win.ctrl_click_on(cx, "snap-row-1");
    win.ctrl_click_on(cx, "snap-row-2");
    assert!(!win.shown(cx, "snap-compare"), "three selected");
    win.ctrl_click_on(cx, "snap-row-2");
    compare_selected(cx, &win);

    win.open_item(cx, &f.b);
    assert!(!win.shown(cx, "snap-compare"), "a document without two snapshots has nothing to compare");
    win.close(cx);
}

#[gpui::test]
fn the_snapshot_taken_earlier_is_the_older_version(cx: &mut TestAppContext) {
    let (_f, win, _) = three_snapshots(cx);
    for (a, b) in [("snap-row-2", "snap-row-1"), ("snap-row-1", "snap-row-2")] {
        win.click_on(cx, a);
        win.ctrl_click_on(cx, b);
        let view = compare_selected(cx, &win);
        assert_eq!([Side::Older, Side::Newer].map(|s| version_text(cx, &view, s)), [OLDER, NEWER], "{a} first");
        assert_eq!(view.read_with(cx, |v, cx| (changes(v, cx), v.net_chars())), (Some(3), Some(2)), "three changes, net two characters");
        close_compare(cx, &win, &view);
    }
    win.click_on(cx, "snap-row-0");
    win.ctrl_click_on(cx, "snap-row-1");
    let view = compare_selected(cx, &win);
    assert_eq!([Side::Older, Side::Newer].map(|s| version_text(cx, &view, s)), [NEWER, LATEST]);
    assert_eq!(view.read_with(cx, |v, _| v.net_chars()), Some(-10), "the newer snapshot's count less the older's");
    win.close(cx);
}

#[gpui::test]
fn either_snapshot_compared_is_restored_from_the_header(cx: &mut TestAppContext) {
    let (f, win, _) = three_snapshots(cx);
    win.click_on(cx, "snap-row-2");
    win.ctrl_click_on(cx, "snap-row-1");
    compare_selected(cx, &win);
    assert!(!win.shown(cx, "compare-restore-change"), "neither side is the draft");
    win.click_on(cx, "compare-restore-older");
    assert!(shown_compare(cx, &win).is_none(), "the pane shows the document again");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), OLDER);
    assert_eq!(auto_snapshots(cx, &win, &f.a), [(Some(Reason::Restore), NOW.to_string())], "the text restored over is kept as a snapshot");

    compare_selected(cx, &win);
    win.click_on(cx, "compare-restore-newer");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), NEWER);
    let kept = [(Some(Reason::Restore), OLDER.to_string()), (Some(Reason::Restore), NOW.to_string())];
    assert_eq!(auto_snapshots(cx, &win, &f.a), kept);
    win.close(cx);
}

#[gpui::test]
fn an_unreadable_newer_snapshot_says_why_the_two_cannot_be_compared(cx: &mut TestAppContext) {
    let (f, win, [_, second, _]) = three_snapshots(cx);
    flush(cx, &win);
    let snaps = attachments(&f, &f.a).join("snapshots");
    fs::remove_file(snaps.join(format!("{}.txt", second.id))).unwrap();
    win.click_on(cx, "snap-row-2");
    win.ctrl_click_on(cx, "snap-row-1");
    let view = compare_selected(cx, &win);
    assert!(view.read_with(cx, |v, cx| v.failure().is_some() && v.keyboard_editor(cx).is_none()));
    close_compare(cx, &win, &view);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), NOW);
    win.close(cx);
}

#[gpui::test]
fn the_snapshot_selection_belongs_to_the_document_shown(cx: &mut TestAppContext) {
    let (f, win, [first, second, _]) = three_snapshots(cx);
    win.click_on(cx, "snap-row-1");
    win.ctrl_click_on(cx, "snap-row-2");
    assert_eq!(snapshot_selection(cx, &win), ids(&[&second, &first]));
    win.click_on(cx, "snap-delete-1");
    let delete = cx.update(|cx| cx.t("inspector.delete"));
    cx.simulate_prompt_answer(&delete);
    cx.run_until_parked();
    assert_eq!(snapshot_selection(cx, &win), ids(&[&first]), "the deleted snapshot leaves it");

    win.open_item(cx, &f.b);
    assert!(snapshot_selection(cx, &win).is_empty(), "another document drops it");
    win.open_item(cx, &f.a);
    assert!(snapshot_selection(cx, &win).is_empty(), "and it does not come back");
    win.close(cx);
}

#[gpui::test]
fn a_snapshots_own_compare_is_against_the_current_text(cx: &mut TestAppContext) {
    let (_f, win, [first, second, _]) = three_snapshots(cx);
    win.click_on(cx, "snap-row-1");
    win.ctrl_click_on(cx, "snap-row-2");
    win.click_on(cx, "snap-compare-0");
    let view = shown_compare(cx, &win).expect("compared");
    assert_eq!([Side::Older, Side::Newer].map(|s| version_text(cx, &view, s)), [LATEST, NOW]);
    assert_eq!(snapshot_selection(cx, &win), ids(&[&second, &first]), "the button leaves the selection");
    win.press(cx, "f11");
    close_compare(cx, &win, &view);
    assert!(!win.in_focus_mode(cx) && !win.fullscreen(cx));
    win.close(cx);
}

fn still() -> Duration {
    ruqoku_core::save_queue::Timing::default().idle
}

fn wait(cx: &mut TestAppContext, win: &Win, time: Duration) {
    cx.executor().advance_clock(time);
    win.redraw(cx);
}

fn comparing_beside(cx: &mut TestAppContext, older: &str, newer: &str) -> (Fixture, Win, Entity<CompareView>) {
    let f = fixture_with(cx, newer, "犬");
    let win = open_sized(cx, &f.root, size(px(1900.0), px(1200.0)));
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-\\");
    win.focus_pane(cx, 0);
    let view = compare_with(cx, &win, &f.a, older);
    (f, win, view)
}

fn marks_painted(cx: &mut TestAppContext, win: &Win) -> (usize, usize) {
    let tints = change_tints(cx, win);
    let deleted = tints.iter().filter(|t| t.0 == MarkKind::Deleted).count();
    (deleted, tints.len() - deleted)
}

#[gpui::test]
fn the_comparison_follows_typing_in_another_pane_once_it_stops(cx: &mut TestAppContext) {
    let (_f, win, view) = comparing_beside(cx, OLDER, NEWER);
    // Small enough that each paragraph is one line in half a pane, so each
    // change is one tint.
    text_sizes(cx, &win);
    let header = |cx: &mut TestAppContext| view.read_with(cx, |v, cx| (changes(v, cx), v.net_chars()));
    assert_eq!(header(cx), (Some(3), Some(2)));
    assert_eq!(marks_painted(cx, &win), (1, 2));
    win.focus_pane(cx, 1);
    win.press(cx, "ctrl-end home");
    win.type_text(cx, "終");
    wait(cx, &win, still() / 2);
    win.type_text(cx, "章");
    wait(cx, &win, still() * 3 / 4);
    assert_eq!(header(cx), (Some(3), Some(2)), "nothing while the writer types, and each key starts the wait again");
    assert_eq!(compared_text(cx, &view), "甲乙丙丁\n戊己庚子\n辛壬癸丑寅");
    wait(cx, &win, still() / 2);
    assert_eq!(header(cx), (Some(4), Some(4)), "once the text is still");
    assert_eq!(compared_text(cx, &view), "甲乙丙丁\n戊己庚子\n終章辛壬癸丑寅");
    assert_eq!(marks_painted(cx, &win), (1, 3));
    win.focus_pane(cx, 0);
    toggle_side_by_side(cx, &win);
    assert_eq!(version_text(cx, &view, Side::Newer), "甲丙丁\n戊己庚子\n終章辛壬癸丑寅");
    assert_eq!(marks_painted(cx, &win), (1, 3), "side by side too");
    win.close(cx);
}

fn reading(cx: &mut TestAppContext, editor: &Entity<EditorView>) -> (String, f32) {
    editor.read_with(cx, |e, cx| {
        let at = e.scroll_pos();
        (e.source(0).read(cx).doc().para(at.para).text.clone(), at.into)
    })
}

fn same_place(a: &(String, f32), b: &(String, f32)) -> bool {
    a.0 == b.0 && (a.1 - b.1).abs() < 0.02
}

fn caret_in_the_other_pane(cx: &mut TestAppContext, win: &Win, para: usize) {
    win.focus_pane(cx, 1);
    let editor = win.pane(cx, 1).read_with(cx, |p, _| p.editor().expect("a document").clone());
    let at = DocPos::new(0, Pos::new(para, 0));
    editor.update(cx, |e, cx| e.set_selection(ViewSelection::caret(at), cx));
}

fn add_a_paragraph_and_type_at_the_end(cx: &mut TestAppContext, win: &Win, before: usize) {
    caret_in_the_other_pane(cx, win, before);
    cx.write_to_clipboard(ClipboardItem::new_string("新しい段落\n".into()));
    win.press(cx, "ctrl-v ctrl-end");
    win.type_text(cx, "末");
}

#[gpui::test]
fn the_comparison_keeps_the_writers_place_as_the_text_changes(cx: &mut TestAppContext) {
    let (older, newer) = long_versions();
    let half_width = |s: String| s.replace('あ', "a ");
    let (_f, win, view) = comparing_beside(cx, &half_width(older), &half_width(newer));
    let shown =
        |cx: &mut TestAppContext| view.read_with(cx, |v, cx| (v.presentation(), changes(v, cx), current_change(v, cx)));
    toggle_side_by_side(cx, &win);
    win.press(cx, "f7 f6");
    assert_eq!(shown(cx), (ComparePresentation::SideBySide, Some(3), Some(1)));
    let sides = [Side::Older, Side::Newer].map(|s| version(cx, &view, s));
    for (e, para) in sides.iter().zip([160, 140]) {
        e.update(cx, |e, cx| e.scroll_to(ScrollPos { src: 0, para, into: 0.25 }, cx));
    }
    win.wait(cx, 600);
    let places = sides.clone().map(|e| reading(cx, &e));

    add_a_paragraph_and_type_at_the_end(cx, &win, 3);
    wait(cx, &win, still());
    assert_eq!(shown(cx), (ComparePresentation::SideBySide, Some(5), Some(2)), "the same change is current");
    for (e, place) in sides.iter().zip(&places) {
        let now = reading(cx, e);
        assert!(same_place(&now, place), "each version is where the writer was reading: {now:?} {place:?}");
    }
    win.focus_pane(cx, 0);
    assert!(win.with(cx, |w, cx| sides[0].read(cx).focus_handle(cx).is_focused(w)), "the keyboard is in the snapshot");

    toggle_side_by_side(cx, &win);
    let inline = view.read_with(cx, |v, cx| v.keyboard_editor(cx).expect("compared").clone());
    inline.update(cx, |e, cx| e.scroll_to(ScrollPos { src: 0, para: 170, into: 0.5 }, cx));
    win.wait(cx, 600);
    let place = reading(cx, &inline);
    add_a_paragraph_and_type_at_the_end(cx, &win, 10);
    wait(cx, &win, still());
    assert_eq!(shown(cx), (ComparePresentation::Inline, Some(6), Some(3)));
    let now = reading(cx, &inline);
    assert!(same_place(&now, &place), "the inline text is where the writer was reading: {now:?} {place:?}");

    let doc = win.doc(cx, 1);
    let read = doc.read_with(cx, |m, _| m.doc().paragraphs().iter().position(|p| p.text == place.0));
    caret_in_the_other_pane(cx, &win, read.expect("the current text has it") + 1);
    win.type_text(cx, "続");
    wait(cx, &win, still());
    assert_eq!(shown(cx), (ComparePresentation::Inline, Some(7), Some(3)));
    let now = reading(cx, &inline);
    assert!(same_place(&now, &place), "an edit just past the place moves nothing: {now:?} {place:?}");
    win.close(cx);
}

#[gpui::test]
fn a_restore_and_its_undo_show_in_the_comparison(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let view = compare_with(cx, &win, &f.a, OLDER);
    let latest = win.manual_snapshot(cx, &f.a, LATEST, "").id;
    flush(cx, &win);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.restore_snapshot(f.a.clone(), latest, w, cx)));
    wait(cx, &win, still());
    assert_eq!(view.read_with(cx, |v, _| v.net_chars()), Some(-8), "甲乙 against the snapshot's ten characters");
    assert!(!compared_text(cx, &view).contains('子'), "nothing of the text before the restore");

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    wait(cx, &win, still());
    assert_eq!(view.read_with(cx, |v, cx| (changes(v, cx), v.net_chars())), (Some(3), Some(2)), "nor of the restore");
    assert_eq!(compared_text(cx, &view), "甲乙丙丁\n戊己庚子\n辛壬癸丑寅");
    win.close(cx);
}

#[gpui::test]
fn a_comparison_of_two_snapshots_does_not_follow_the_text(cx: &mut TestAppContext) {
    let (f, win, [_, second, _]) = three_snapshots(cx);
    win.press(cx, "ctrl-\\");
    win.focus_pane(cx, 0);
    win.click_on(cx, "snap-row-2");
    win.ctrl_click_on(cx, "snap-row-1");
    let view = compare_selected(cx, &win);
    flush(cx, &win);
    let snaps = attachments(&f, &f.a).join("snapshots");
    fs::remove_file(snaps.join(format!("{}.txt", second.id))).unwrap();
    win.focus_pane(cx, 1);
    win.press(cx, "end");
    win.type_text(cx, "乙");
    wait(cx, &win, still() * 2);
    let doc = win.doc(cx, 1);
    assert_eq!(text(cx, &doc), "甲乙");
    assert!(view.read_with(cx, |v, _| v.failure().is_none()), "neither snapshot is read again");
    assert_eq!([Side::Older, Side::Newer].map(|s| version_text(cx, &view, s)), [OLDER, NEWER]);
    assert_eq!(view.read_with(cx, |v, _| v.net_chars()), Some(2));
    win.close(cx);
}

#[gpui::test]
fn the_comparison_follows_a_document_open_in_no_pane(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let snap = win.manual_snapshot(cx, &f.a, "一二", "");
    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_only(&f.a, cx));
    cx.run_until_parked();
    let view = press_compare(cx, &win, snap);
    let project = win.project(cx);
    assert!(project.read_with(cx, |m, _| m.open_doc(&f.a).is_none()), "the current text is the file's");
    let net = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.net_chars());
    assert_eq!(net(cx), Some(1));

    let file = text_path(&f, &f.a);
    fs::write(&file, "一二三四\n").unwrap();
    outside(cx, &win, std::slice::from_ref(&file));
    assert_eq!(net(cx), Some(1));
    wait(cx, &win, still());
    assert_eq!(net(cx), Some(2), "a change made outside Ruqoku shows once the text is still");
    assert_eq!(compared_text(cx, &view), "一二三四");

    fs::write(&file, "一二三四五\n").unwrap();
    outside(cx, &win, std::slice::from_ref(&file));
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    wait(cx, &win, still());
    assert!(view.read_with(cx, |v, cx| v.failure().is_some() && v.keyboard_editor(cx).is_none()), "says why it cannot");

    fs::remove_dir(&file).unwrap();
    fs::write(&file, "一二三四五六\n").unwrap();
    outside(cx, &win, std::slice::from_ref(&file));
    wait(cx, &win, still());
    assert_eq!(net(cx), Some(4), "and compares again once it can");
    win.close(cx);
}

#[gpui::test]
fn imported_fonts_show_in_their_own_typeface(cx: &mut TestAppContext) {
    use ruqoku_core::font::FamilyId;

    let (dir, page) = settings_alone(cx, 4400.0);
    gpui_kit::VisualTestContext::from_window(page.into(), cx).simulate_accessibility_activation();
    let fonts_dir = dir.path().join("fonts");
    fs::create_dir_all(&fonts_dir).unwrap();
    let font = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/klee-one/KleeOne-Regular.ttf"));
    let mut bytes = fs::read(font).unwrap();
    let metrics = bytes.windows(4).position(|tag| tag == b"vmtx").unwrap();
    bytes[metrics + 3] = b'z';
    let font = dir.path().join("without-metrics.ttf");
    fs::write(&font, bytes).unwrap();
    page.update(cx, |p, w, cx| {
        p.set_fonts_dir(fonts_dir);
        p.import_font_path(font, cx);
        p.set_category(Category::Editor, w, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(page.into(), |_, w, cx| frame(w, cx)).unwrap();

    let fonts = cx.read_global::<EditorConfig, _>(|c, _| c.engine().fonts.clone());
    let imported: Vec<FamilyId> =
        fonts.families().into_iter().map(|f| f.id).filter(|id| matches!(id, FamilyId::Imported(_))).collect();
    assert_eq!(imported.len(), 1, "{imported:?}");
    let face = fonts.faces().into_iter().find(|f| f.family == imported[0]).expect("settings loaded the imported face");
    let selector = selector("font-preview", &face.private_name);
    assert!(gpui_kit::VisualTestContext::from_window(page.into(), cx).debug_bounds(selector).is_some());
    let warning = |cx: &mut TestAppContext| {
        cx.update_window(page.into(), |_, w, cx| frame(w, cx)).unwrap();
        gpui_kit::VisualTestContext::from_window(page.into(), cx).debug_bounds("font-validation").is_some()
    };
    assert!(warning(cx));
    page.update(cx, |p, w, cx| p.set_category(Category::Focus, w, cx)).unwrap();
    assert!(!warning(cx));
    cx.update(|cx| {
        use ruqoku_ui::focus::{Presets, update_presets};
        cx.set_global(Presets::load(dir.path().join("focus")));
        update_presets(cx, |presets| {
            for font in [imported[0].clone(), FamilyId::default(), imported[0].clone()] {
                let id = presets.create(Lang::En);
                presets.update(&id, |p| p.font = Some(font));
            }
        });
    });
    page.update(cx, |p, w, cx| {
        p.set_category(Category::Editor, w, cx);
        p.remove_imported_font(imported[0].clone(), cx);
    })
    .unwrap();
    assert!(!warning(cx));
    let chosen =
        cx.update(|cx| ruqoku_ui::focus::presets(cx).user().iter().map(|p| p.font.clone()).collect::<Vec<_>>());
    assert_eq!(chosen, [None, Some(FamilyId::default()), None]);
    let tree = cx.update_window(page.into(), |_, w, _| w.debug_a11y_tree_json()).unwrap().unwrap();
    assert!(tree.contains("focus presets using it now follow the editor"));
}

#[gpui::test]
fn opening_a_settings_category_ends_the_search(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 900.0);
    let search = page.read_with(cx, |p, _| p.search().clone()).unwrap();
    page.update(cx, |_, w, cx| search.update(cx, |s, cx| s.set_value("不可視", w, cx))).unwrap();
    page.update(cx, |p, w, cx| p.set_category(Category::Keyboard, w, cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "", "the search box is cleared");
    assert_eq!(page.read_with(cx, |p, _| p.category()).unwrap(), Category::Keyboard);
}

/// The window's own buttons stay inside it at its narrowest, where the
/// title bar's menus, search and switches no longer all fit.
#[gpui::test]
fn the_window_buttons_stay_in_a_narrow_window(cx: &mut TestAppContext) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_dir, page) = settings_alone(cx, 700.0);
    let close = gpui_kit::VisualTestContext::from_window(page.into(), cx).debug_bounds("window-close");
    assert!(close.is_some_and(|b| b.right().as_f32() <= 900.5), "settings keeps its close button in the window");
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(960.0), px(700.0)));
    for selector in ["window-minimize", "window-zoom", "window-close"] {
        let b = win.bounds_of(cx, selector);
        assert!(b.right().as_f32() <= 960.5, "{selector} ends at {:?}, past the window's edge", b.right());
    }
    win.close(cx);
}

/// Settings in a window of its own, `height` tall, with its keys reaching it.
fn settings_alone(
    cx: &mut TestAppContext,
    height: f32,
) -> (tempfile::TempDir, gpui_kit::WindowHandle<SettingsPage>) {
    settings::settings_at(cx, Category::General, 900.0, height)
}

fn type_in(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    for c in text.chars() {
        let s = c.to_string();
        cx.update_window(window, |_, w, cx| {
            let Ok(mut key) = Keystroke::parse_with_os(&s, cx.platform_info().os) else { panic!("bad keystroke {s}") };
            key.key_char = Some(s);
            frame(w, cx);
            w.dispatch_keystroke(key, cx);
            frame(w, cx);
        })
        .unwrap();
    }
}

fn press_in(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    for k in keys.split(' ') {
        cx.update_window(window, |_, w, cx| {
            let Ok(key) = Keystroke::parse_with_os(k, cx.platform_info().os) else { panic!("bad keystroke {k}") };
            frame(w, cx);
            w.dispatch_keystroke(key, cx);
            frame(w, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// A click on `selector` in `window`, with the tasks it starts left waiting.
fn click_unparked(cx: &mut TestAppContext, window: AnyWindowHandle, selector: &'static str) {
    let at = gpui_kit::VisualTestContext::from_window(window, cx).debug_bounds(selector).unwrap().center();
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    cx.update_window(window, |_, w, cx| {
        let down = MouseDownEvent { button, position: at, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        let up = MouseUpEvent { button, position: at, modifiers, click_count: 1 };
        w.dispatch_event(up.to_platform_input(), cx);
        frame(w, cx);
    })
    .unwrap();
}

/// A click on `selector` in `window`, and what it sets off.
fn click_in(cx: &mut TestAppContext, window: AnyWindowHandle, selector: &'static str) {
    click_unparked(cx, window, selector);
    cx.run_until_parked();
    cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
}

/// The system's fonts as a scan would find them, made of bundled files.
fn system_fonts(cx: &mut TestAppContext, extra: usize) {
    use ruqoku_text::{FontClass, FontError, SystemFontCatalogue, SystemFontEntry};

    let file = |name: &str| PathBuf::from(format!("{}/../../assets/fonts/{name}", env!("CARGO_MANIFEST_DIR")));
    let entry = |family: &str, style: &str, weight: u16, path: &str| SystemFontEntry {
        family: family.into(),
        style: style.into(),
        weight,
        class: FontClass::Sans,
        path: file(path),
        face_index: 0,
        named_instance: None,
        has_jp_coverage: true,
        readable: Ok(()),
    };
    let (regular, bold) = ("noto-sans-jp/NotoSansJP-Regular.otf", "noto-sans-jp/NotoSansJP-Bold.otf");
    let mut entries = vec![
        entry("Test Sans", "Light", 300, regular),
        entry("Test Sans", "Regular", 400, regular),
        entry("Test Sans", "Italic", 400, regular),
        entry("Test Sans", "Bold", 700, bold),
        entry("Test Solo", "Book", 400, "noto-serif-jp/NotoSerifJP-Regular.otf"),
        SystemFontEntry {
            readable: Err(FontError::Unreadable(std::io::ErrorKind::PermissionDenied)),
            ..entry("Test Locked", "", 400, regular)
        },
    ];
    entries.extend((0..extra).map(|i| entry(&format!("Extra {i}"), "Regular", 400, regular)));
    cx.update(|cx| ruqoku_ui::fonts_ui::apply_system_catalogue(SystemFontCatalogue { entries }, cx));
}

fn search_fonts(cx: &mut TestAppContext, page: gpui_kit::WindowHandle<SettingsPage>, query: &str) {
    let search = page.read_with(cx, |p, _| p.font_search().clone()).unwrap();
    page.update(cx, |_, w, cx| search.update(cx, |s, cx| s.set_value(query, w, cx))).unwrap();
    cx.run_until_parked();
    cx.update_window(page.into(), |_, w, cx| frame(w, cx)).unwrap();
}

fn vertical_font(cx: &mut TestAppContext) -> ruqoku_core::font::FamilyId {
    cx.read_global::<EditorConfig, _>(|c, _| c.settings().vertical.font.clone())
}

/// A system family is one row of the font list, and choosing it takes the
/// style its name alone stands for. A family with more than one weight
/// shows them under the list; one that can't be read can't be chosen.
#[gpui::test]
fn choosing_a_system_family_takes_its_regular_style(cx: &mut TestAppContext) {
    use ruqoku_core::font::FamilyId;

    let (_dir, page) = settings_alone(cx, 2400.0);
    system_fonts(cx, 0);
    page.update(cx, |p, w, cx| p.set_category(Category::Editor, w, cx)).unwrap();
    let window: AnyWindowHandle = page.into();
    let shown = |cx: &mut TestAppContext, selector| settings::bounds(cx, window, selector).is_some();
    search_fonts(cx, page, "Test");
    assert!(!shown(cx, "row-font-weight"), "a bundled font has no weights to choose");

    click_in(cx, window, "font-family-Test Sans");
    assert_eq!(vertical_font(cx), FamilyId::system("Test Sans", Some("Regular")));
    assert!(shown(cx, "row-font-weight"), "its weights show under the list");
    // Light, Regular and Bold: the italic is not a weight.
    assert!(shown(cx, "font-weight-2") && !shown(cx, "font-weight-3"));
    click_in(cx, window, "font-weight-2");
    assert_eq!(vertical_font(cx), FamilyId::system("Test Sans", Some("Bold")));

    click_in(cx, window, "font-family-Test Solo");
    assert_eq!(vertical_font(cx), FamilyId::system("Test Solo", Some("Book")));
    assert!(!shown(cx, "row-font-weight"), "a family of one weight has none to choose");

    click_in(cx, window, "font-family-Test Locked");
    assert_eq!(vertical_font(cx), FamilyId::system("Test Solo", Some("Book")), "an unreadable family can't be chosen");
}

#[gpui::test]
fn a_font_hidden_during_a_mode_switch_scrolls_into_view_when_the_filter_clears(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 2400.0);
    cx.update(|cx| {
        cx.global_mut::<EditorConfig>().update_settings(|settings| {
            settings.horizontal.font = ruqoku_core::font::FamilyId::system("Extra 29", Some("Regular"));
        });
    });
    system_fonts(cx, 30);
    page.update(cx, |p, w, cx| p.set_category(Category::Editor, w, cx)).unwrap();
    search_fonts(cx, page, "not-a-font-name");
    click_in(cx, page.into(), "emode-1");
    search_fonts(cx, page, "");
    let mut view = gpui_kit::VisualTestContext::from_window(page.into(), cx);
    assert!(view.debug_bounds("font-family-Extra 29").is_some());
}

/// The Editor tab's sample is set out in the mode its settings are for,
/// taller for vertical writing.
#[gpui::test]
fn the_editor_preview_follows_the_mode_switch(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 2400.0);
    page.update(cx, |p, w, cx| p.set_category(Category::Editor, w, cx)).unwrap();
    cx.update_window(page.into(), |_, w, cx| frame(w, cx)).unwrap();
    let window: AnyWindowHandle = page.into();
    let preview = page.read_with(cx, |p, _| p.preview().clone()).unwrap();
    let height = |cx: &mut TestAppContext| {
        let b = gpui_kit::VisualTestContext::from_window(window, cx).debug_bounds("settings-preview").unwrap();
        b.size.height.as_f32()
    };
    assert_eq!(preview.read_with(cx, |v, _| v.mode()), WritingMode::Vertical);
    let tall = height(cx);

    click_in(cx, window, "emode-1");
    assert_eq!(preview.read_with(cx, |v, _| v.mode()), WritingMode::Horizontal);
    assert!(height(cx) < tall, "across, the sample needs less height");
    let focused = page.update(cx, |_, w, cx| preview.read(cx).focus_handle(cx).is_focused(w)).unwrap();
    assert!(!focused, "the sample takes no keys");

    click_in(cx, window, "emode-0");
    assert_eq!(preview.read_with(cx, |v, _| v.mode()), WritingMode::Vertical);
}

/// "Check for updates" asks GitHub once per press, and only then, and
/// shows what it found: a newer release with its download, no newer one,
/// or no release at all.
#[gpui::test]
fn check_for_updates_asks_github_only_when_pressed(cx: &mut TestAppContext) {
    use ruqoku_ui::updates::{self, UpdateCheck};

    const LATEST: &str = "https://api.github.com/repos/Lyroxide/Ruqoku/releases/latest";
    let release = |tag: &str| {
        format!(r#"{{"tag_name": "{tag}", "html_url": "https://github.com/Lyroxide/Ruqoku/releases/tag/{tag}"}}"#)
    };
    let (_dir, page) = settings_alone(cx, 2400.0);
    let web = Arc::new(FakeWeb::default());
    web.serve(LATEST, "application/json", release("v9.0.0"));
    cx.update(|cx| cx.set_global(ruqoku_ui::project::Network(web.clone())));
    let window: AnyWindowHandle = page.into();
    let state = |cx: &mut TestAppContext| cx.update(|cx| updates::state(cx));
    let shown = |cx: &mut TestAppContext, selector| settings::bounds(cx, window, selector).is_some();
    assert!(shown(cx, "about-check"));
    assert_eq!(state(cx), UpdateCheck::Idle);
    assert!(web.asked().is_empty(), "nothing is asked before the button is pressed");

    click_unparked(cx, window, "about-check");
    assert_eq!(state(cx), UpdateCheck::Checking);
    cx.run_until_parked();
    cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
    let UpdateCheck::Available(found) = state(cx) else { panic!("a newer release is offered") };
    assert_eq!(found.version.to_string(), "9.0.0");
    assert_eq!(found.url, "https://github.com/Lyroxide/Ruqoku/releases/tag/v9.0.0");
    assert!(shown(cx, "about-download"), "with a button to download it");
    assert_eq!(web.asked(), [LATEST], "asked once");

    web.serve(LATEST, "application/json", release(concat!("v", env!("CARGO_PKG_VERSION"))));
    click_in(cx, window, "about-check");
    cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
    assert!(matches!(state(cx), UpdateCheck::Latest { .. }), "this version is the latest");
    assert!(!shown(cx, "about-download"));

    let empty = Arc::new(FakeWeb::default());
    cx.update(|cx| cx.set_global(ruqoku_ui::project::Network(empty.clone())));
    click_in(cx, window, "about-check");
    cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
    assert_eq!(
        state(cx),
        UpdateCheck::Failed(ruqoku_core::updates::UpdateError::NoRelease),
        "GitHub found no release"
    );
    assert_eq!(empty.asked(), [LATEST]);
}

#[gpui::test]
fn ctrl_f_in_settings_selects_the_search_field(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 900.0);
    let search = page.read_with(cx, |p, _| p.search().clone()).unwrap();
    page.update(cx, |_, w, cx| search.update(cx, |s, cx| s.set_value("theme", w, cx))).unwrap();
    press_in(cx, page.into(), "ctrl-f");
    let focused = page.update(cx, |_, w, cx| search.read(cx).focus_handle(cx).is_focused(w)).unwrap();
    assert!(focused, "the search field takes the keys");
    assert_eq!(search.read_with(cx, |s, _| s.selected_range()), 0..5, "with the last search selected, to type over");
}

#[gpui::test]
fn the_tab_keys_step_through_the_settings_tabs_and_wrap(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 900.0);
    let category = |cx: &mut TestAppContext| page.read_with(cx, |p, _| p.category()).unwrap();
    assert_eq!(category(cx), Category::General);
    press_in(cx, page.into(), "ctrl-pagedown");
    assert_eq!(category(cx), Category::Look);
    press_in(cx, page.into(), "ctrl-tab");
    assert_eq!(category(cx), Category::Editor);
    press_in(cx, page.into(), "ctrl-shift-tab ctrl-pageup");
    assert_eq!(category(cx), Category::General);
    press_in(cx, page.into(), "ctrl-pageup");
    assert_eq!(category(cx), Category::Project, "back past the first tab to the last");
    press_in(cx, page.into(), "ctrl-tab");
    assert_eq!(category(cx), Category::General, "and on past the last to the first");

    // From the search field too, which a step ends, as a click on a tab does.
    let search = page.read_with(cx, |p, _| p.search().clone()).unwrap();
    page.update(cx, |_, w, cx| search.update(cx, |s, cx| s.set_value("theme", w, cx))).unwrap();
    press_in(cx, page.into(), "ctrl-f ctrl-tab");
    assert_eq!(category(cx), Category::Look);
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "");
}

#[gpui::test]
fn the_tab_keys_keep_working_after_leaving_a_field_on_the_old_tab(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 900.0);
    let category = |cx: &mut TestAppContext| page.read_with(cx, |p, _| p.category()).unwrap();
    press_in(cx, page.into(), "ctrl-tab ctrl-tab");
    assert_eq!(category(cx), Category::Editor);
    let fonts = page.read_with(cx, |p, _| p.font_search().clone()).unwrap();
    page.update(cx, |_, w, cx| fonts.update(cx, |s, cx| s.focus(w, cx))).unwrap();
    press_in(cx, page.into(), "ctrl-tab ctrl-tab");
    assert_eq!(category(cx), Category::Views, "the second step lands too, though the field it left is gone");
}

#[gpui::test]
fn a_settings_search_finds_rows_on_every_tab(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 2400.0);
    let search = page.read_with(cx, |p, _| p.search().clone()).unwrap();
    page.update(cx, |_, w, cx| search.update(cx, |s, cx| s.set_value("タイトル", w, cx))).unwrap();
    cx.run_until_parked();
    cx.update_window(page.into(), |_, w, cx| frame(w, cx)).unwrap();
    let shown = |cx: &mut TestAppContext, selector| settings::bounds(cx, page.into(), selector).is_some();
    assert!(shown(cx, "row-stitle"), "the editor's title above the text");
    assert!(shown(cx, "row-cv-titles"), "the continuous view's titles between documents");
    assert!(!shown(cx, "row-lang"), "and not a row that doesn't match");
}

#[gpui::test]
fn back_closes_settings(cx: &mut TestAppContext) {
    let (_dir, page) = settings_alone(cx, 900.0);
    let closed = Rc::new(Cell::new(false));
    let c = closed.clone();
    let entity = page.update(cx, |_, _, cx| cx.entity()).unwrap();
    cx.update(|cx| {
        cx.subscribe(&entity, move |_, ev: &SettingsEvent, _| c.set(c.get() || matches!(ev, SettingsEvent::Close)))
            .detach()
    });
    click_in(cx, page.into(), "settings-back");
    assert!(closed.get(), "Back closes settings");
}

#[gpui::test]
fn the_recovery_dialog_fits_a_short_window(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let unsaved = [(text_path(&f, &f.a), "一二三と続き\n".into()), (text_path(&f, &f.b), "四五と続き\n".into())];
    ruqoku_core::recovery::write_unsaved(&f.root, &unsaved);
    let height = px(480.0);
    let win = open_sized(cx, &f.root, size(px(1280.0), height));
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.recovery().len()), 2);
    let panel = gpui_kit::VisualTestContext::from_window(win.window, cx).debug_bounds("recovery").expect("the dialog");
    assert!(panel.bottom() <= height, "the dialog runs to {:?}, past the window's {height:?}", panel.bottom());
    win.close(cx);
}

#[gpui::test]
fn comparing_a_conflict_leaves_other_windows_typing(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let g = fixture();
    let other = open(cx, &g.root);
    other.open_item(cx, &g.a);
    assert!(other.editor_focused(cx, 0));

    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "四");
    let path = text_path(&f, &f.a);
    fs::write(&path, "外の版\n").unwrap();
    outside(cx, &win, &[path.clone()]);
    flush(cx, &win);
    win.ws(cx, |ws, w, cx| ws.open_compare(path.clone(), w, cx));
    assert!(win.ws.read_with(cx, |ws, _| ws.conflict_dialog().is_some()));
    assert!(other.editor_focused(cx, 0), "the other project's editor keeps the keyboard");
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.conflict_dialog().is_none()), "the comparison has the keyboard in its window");
    other.close(cx);
    win.close(cx);
}

#[gpui::test]
fn a_recovery_dialog_leaves_other_windows_typing(cx: &mut TestAppContext) {
    setup(cx);
    let (f, g) = (fixture(), fixture());
    ruqoku_core::recovery::write_unsaved(&f.root, &[(text_path(&f, &f.a), "一二三と続き\n".into())]);
    let first = open(cx, &f.root);
    let other = open(cx, &g.root);
    other.open_item(cx, &g.a);
    assert!(other.editor_focused(cx, 0));
    first.with(cx, frame);
    cx.run_until_parked();
    assert!(other.editor_focused(cx, 0), "the other project's editor keeps the keyboard");
    assert_eq!(first.ws.read_with(cx, |ws, _| ws.recovery().len()), 1);
    let tree = first.tree(cx);
    assert!(
        !first.with(cx, |w, cx| tree.read(cx).focus_handle(cx).contains_focused(w, cx)),
        "the dialog has the keyboard in its own window, not the tree behind it"
    );
    other.close(cx);
    first.close(cx);
}

fn recovered(cx: &mut TestAppContext, win: &Win) -> Vec<Entity<DiffView>> {
    win.ws.read_with(cx, |ws, _| ws.recovery().into_iter().map(|(_, d)| d.clone()).collect())
}

fn conflict_diff(cx: &mut TestAppContext, win: &Win) -> Entity<DiffView> {
    win.ws.read_with(cx, |ws, _| ws.conflict_dialog().map(|(_, d)| d.clone())).expect("the conflict dialog")
}

fn side_doc(cx: &mut TestAppContext, diff: &Entity<DiffView>, side: Side) -> ruqoku_core::doc::Document {
    diff.read_with(cx, |d, cx| d.side(side).read(cx).source(0).read(cx).doc().clone())
}

fn side_text(cx: &mut TestAppContext, diff: &Entity<DiffView>, side: Side) -> String {
    side_doc(cx, diff, side).plain_text()
}

fn in_conflict(cx: &mut TestAppContext, text: &str, typed: &str, theirs: &str) -> (Fixture, Win, PathBuf) {
    let (f, win) = story(cx, text, "犬");
    win.press(cx, "end");
    win.type_text(cx, typed);
    let path = text_path(&f, &f.a);
    fs::write(&path, theirs).unwrap();
    outside(cx, &win, &[path.clone()]);
    flush(cx, &win);
    win.ws(cx, |ws, w, cx| ws.open_compare(path.clone(), w, cx));
    (f, win, path)
}

impl Win {
    fn tab_from_button(&self, cx: &mut TestAppContext) {
        self.with(cx, |w, cx| {
            w.focus_next(cx);
            frame(w, cx);
        });
    }

    fn press_focused_button(&self, cx: &mut TestAppContext) {
        self.with(cx, |w, cx| {
            let keystroke = Keystroke::parse_with_os("enter", cx.platform_info().os).unwrap();
            let down =
                gpui_kit::KeyDownEvent { keystroke: keystroke.clone(), is_held: false, prefer_character_input: false };
            w.dispatch_event(down.to_platform_input(), cx);
            w.dispatch_event(gpui_kit::KeyUpEvent { keystroke }.to_platform_input(), cx);
        });
        self.redraw(cx);
    }
}

#[gpui::test]
fn the_recovery_dialog_marks_a_changed_character_on_both_sides(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    ruqoku_core::recovery::write_unsaved(&f.root, &[(text_path(&f, &f.a), "一二四\n".into())]);
    let win = open(cx, &f.root);
    let [diff] = recovered(cx, &win).try_into().expect("one recovered text");
    let sides = [Side::Older, Side::Newer].map(|s| side_text(cx, &diff, s));
    assert_eq!(sides, ["一二三", "一二四"], "the text on disk, which Discard keeps, is the older side");
    let status = diff.read_with(cx, |d, cx| (d.changes(), d.status(cx.lang())));
    let one_of_one = cx.update(|cx| cx.t_args("compare.change_of", &[("n", "1"), ("total", "1")]));
    assert_eq!(status, (1, one_of_one), "the dialog counts the changes");
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        let tints = change_tints(cx, &win);
        let (removed, added): (Vec<&Tint>, Vec<&Tint>) = tints.iter().partition(|t| t.0 == MarkKind::Deleted);
        assert_eq!((removed.len(), added.len()), (1, 1), "{mode:?}: 三 struck through, 四 underlined: {tints:?}");
        let (r, a) = (removed[0].1, added[0].1);
        let older_first = match mode {
            WritingMode::Horizontal => r[2] <= a[0],
            WritingMode::Vertical => a[2] <= r[0],
        };
        assert!(older_first, "{mode:?}: the older side is where reading begins: {r:?} then {a:?}");
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
        cx.run_until_parked();
    }
    win.close(cx);
}

#[gpui::test]
fn a_recovered_synopsis_is_compared_as_plain_text(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let synopsis = attachments(&f, &f.a).join(TextKind::Synopsis.file_name());
    fs::create_dir_all(synopsis.parent().unwrap()).unwrap();
    fs::write(&synopsis, "あらすじ\n").unwrap();
    ruqoku_core::recovery::write_unsaved(&f.root, &[(synopsis, "｜漢字《かんじ》のあらすじ\n".into())]);
    let win = open(cx, &f.root);
    let [diff] = recovered(cx, &win).try_into().expect("one recovered text");
    let newer = side_doc(cx, &diff, Side::Newer);
    assert_eq!(newer.plain_text(), "｜漢字《かんじ》のあらすじ", "the notation is shown as written");
    assert!(newer.para(0).spans.is_empty(), "nothing in it is read as ruby");
    assert_eq!(side_text(cx, &diff, Side::Older), "あらすじ");
    win.close(cx);
}

#[gpui::test]
fn a_change_while_comparing_refreshes_both_sides_before_accepting_a_choice(cx: &mut TestAppContext) {
    let (f, win, path) = in_conflict(cx, "一二三", "四", "外の版\n");
    win.press(cx, "tab");
    fs::write(&path, "別の版\n").unwrap();
    win.press_focused_button(cx);
    win.settle(cx);
    let diff = conflict_diff(cx, &win);
    assert_eq!(side_text(cx, &diff, Side::Newer), "別の版");
    assert_eq!(side_text(cx, &diff, Side::Older), "一二三四");
    assert_eq!(fs::read_to_string(&path).unwrap(), "別の版\n");
    win.project(cx).read_with(cx, |m, _| {
        assert_eq!(m.queue().conflicts(), std::slice::from_ref(&path));
        assert!(m.project().snapshots(&f.a).list().is_empty());
    });
    win.press(cx, "tab");
    win.press_focused_button(cx);
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "一二三四\n");
    win.project(cx).read_with(cx, |m, _| {
        let snapshots = m.project().snapshots(&f.a);
        assert_eq!(snapshots.read(&snapshots.list()[0].id).unwrap().plain_text(), "別の版");
    });
    win.close(cx);
}

#[gpui::test]
fn the_conflict_dialog_marks_a_change_of_ruby(cx: &mut TestAppContext) {
    let (_f, win, _) = in_conflict(cx, "一二三", "四", "｜一二《いちに》三四\n");
    let diff = conflict_diff(cx, &win);
    let sides = [Side::Older, Side::Newer].map(|s| side_text(cx, &diff, s));
    assert_eq!(sides, ["一二三四"; 2], "mine, then theirs, both read as the body they are");
    let ruby = side_doc(cx, &diff, Side::Newer).para(0).spans.clone();
    assert!(matches!(ruby.as_slice(), [s] if s.kind == SpanKind::Ruby("いちに".into())), "{ruby:?}");
    assert_eq!(diff.read_with(cx, |d, _| d.changes()), 1, "a change of ruby counts as a change");
    let tints = change_tints(cx, &win);
    let kinds: Vec<MarkKind> = tints.iter().map(|t| t.0).collect();
    assert!(kinds.contains(&MarkKind::Deleted) && kinds.contains(&MarkKind::Inserted), "{tints:?}");
    win.close(cx);
}

#[gpui::test]
fn a_conflicting_metadata_file_is_compared_as_plain_lines(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let meta = f.root.join("project.toml");
    let theirs = fs::read_to_string(&meta).unwrap().replace("title = \"A\"", "title = \"｜外《そと》\"");
    assert!(theirs.contains("《そと》"), "{theirs}");
    fs::write(&meta, &theirs).unwrap();
    win.open_item(cx, &f.a);
    win.focus_tree(cx);
    win.press(cx, "f2");
    win.type_text(cx, "序章");
    win.press(cx, "enter");
    flush(cx, &win);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [meta.clone()]);
    win.ws(cx, |ws, w, cx| ws.open_compare(meta.clone(), w, cx));
    let diff = conflict_diff(cx, &win);
    assert_eq!(side_text(cx, &diff, Side::Newer), theirs.strip_suffix('\n').unwrap(), "every line as it is");
    assert!(side_doc(cx, &diff, Side::Newer).paragraphs().iter().all(|p| p.spans.is_empty()));
    assert!(side_text(cx, &diff, Side::Older).lines().any(|l| l == "title = \"序章\""), "mine is the older side");
    fs::write(&meta, format!("{theirs}# new on disk\n")).unwrap();
    win.click_on(cx, "compare-mine");
    let refreshed = conflict_diff(cx, &win);
    assert!(side_text(cx, &refreshed, Side::Newer).ends_with("# new on disk"));
    win.click_on(cx, "compare-mine");
    win.flush(cx);
    assert!(f.root.join("原稿/序章.txt").is_file());
    assert!(!f.root.join("原稿/A.txt").exists());
    win.close(cx);
}

#[gpui::test]
fn f7_steps_through_the_changes_in_a_dialog(cx: &mut TestAppContext) {
    let (_f, win, _) = in_conflict(cx, "甲乙丙丁\n戊己庚\n辛壬癸", "子", "甲乙丙丁\n戊己\n辛壬癸丑\n");
    let diff = conflict_diff(cx, &win);
    assert_eq!(diff.read_with(cx, |d, _| d.changes()), 3, "子 removed, 庚 removed, 丑 added");
    let at = |cx: &mut TestAppContext| {
        diff.read_with(cx, |d, cx| (d.current_change(), d.keyboard_editor().read(cx).selection().head.pos))
    };
    assert_eq!(at(cx), (Some(0), Pos::new(0, "甲乙丙丁".len())), "the keyboard starts in theirs, at the first change");
    win.press(cx, "f7");
    assert_eq!(at(cx), (Some(1), Pos::new(1, "戊己".len())));
    win.press(cx, "f7");
    assert_eq!(at(cx), (Some(2), Pos::new(2, "辛壬癸".len())));
    win.press(cx, "f7");
    assert_eq!(at(cx).0, Some(0), "past the last change, round to the first");
    win.press(cx, "shift-f7");
    assert_eq!(at(cx).0, Some(2), "before the first, round to the last");

    win.tab_from_button(cx);
    win.press(cx, "f7 escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.conflict_dialog().is_none()), "a button of the dialog keeps the keyboard");
    win.close(cx);
}

#[gpui::test]
fn a_conflict_is_copied_from_either_side_and_kept_from_the_keyboard(cx: &mut TestAppContext) {
    let (_f, win, path) = in_conflict(cx, "一二三", "四", "外の版\n");
    let diff = conflict_diff(cx, &win);
    let copied = |cx: &mut TestAppContext| {
        win.press(cx, "ctrl-a ctrl-c");
        cx.read_from_clipboard().and_then(|c| c.text())
    };
    assert_eq!(copied(cx).as_deref(), Some("外の版"), "the keyboard starts in theirs");
    win.press(cx, "f6");
    assert_eq!(copied(cx).as_deref(), Some("一二三四"), "F6 moves it to mine");
    win.type_text(cx, "あ");
    win.press(cx, "backspace");
    assert_eq!(side_text(cx, &diff, Side::Older), "一二三四", "read-only");
    win.press(cx, "tab");
    win.press_focused_button(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.conflict_dialog().is_none()), "Tab reaches Keep mine, which settles it");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "一二三四\n");
    win.close(cx);
}

#[gpui::test]
fn close_and_use_theirs_are_reached_with_tab(cx: &mut TestAppContext) {
    let (f, win, path) = in_conflict(cx, "一二三", "四", "外の版\n");
    win.press(cx, "tab");
    win.tab_from_button(cx);
    win.tab_from_button(cx);
    win.press_focused_button(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.conflict_dialog().is_none()), "Close");
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [path.clone()], "and nothing is settled");
    win.ws(cx, |ws, w, cx| ws.open_compare(path.clone(), w, cx));
    win.press(cx, "tab");
    win.tab_from_button(cx);
    win.press_focused_button(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.conflict_dialog().is_none()), "Use theirs");
    flush(cx, &win);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "外の版");
    assert_eq!(auto_snapshots(cx, &win, &f.a), [(Some(Reason::Conflict), "一二三四".to_string())]);
    win.close(cx);
}

#[gpui::test]
fn recovery_refreshes_only_the_stale_comparison_and_can_leave_it_for_later(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let unsaved = [(text_path(&f, &f.a), "下書き\n".into()), (text_path(&f, &f.b), "別の原稿\n".into())];
    ruqoku_core::recovery::write_unsaved(&f.root, &unsaved);
    let win = open(cx, &f.root);
    let [first, second] = recovered(cx, &win).try_into().expect("two recovered texts");
    let id = win.ws.read_with(cx, |ws, _| ws.recovery()[0].0.clone());
    let path = text_path(&f, &id);
    let draft = side_text(cx, &first, Side::Newer);
    fs::write(&path, "差し替え\n").unwrap();
    win.press(cx, "tab");
    win.press_focused_button(cx);
    let [updated, unchanged] = recovered(cx, &win).try_into().expect("the choice must be confirmed");
    assert_ne!(updated.entity_id(), first.entity_id());
    assert_eq!(unchanged.entity_id(), second.entity_id());
    assert_eq!(side_text(cx, &updated, Side::Older), "差し替え");
    assert_eq!(fs::read_to_string(&path).unwrap(), "差し替え\n");

    win.press(cx, "tab");
    win.tab_from_button(cx);
    win.tab_from_button(cx);
    win.press_focused_button(cx);
    let [left] = recovered(cx, &win).try_into().expect("one text left");
    assert_eq!(left.entity_id(), second.entity_id());
    win.press(cx, "tab");
    win.tab_from_button(cx);
    win.press_focused_button(cx);
    assert!(recovered(cx, &win).is_empty());
    let [saved] = ruqoku_core::recovery::pending(&f.root).try_into().expect("kept for later");
    assert_eq!(saved.text.trim_end(), draft);
    win.close(cx);
}

#[gpui::test]
fn recovered_texts_are_used_and_discarded_from_the_keyboard(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let unsaved = [(text_path(&f, &f.a), "一二三と続き\n".into()), (text_path(&f, &f.b), "四五と続き\n".into())];
    ruqoku_core::recovery::write_unsaved(&f.root, &unsaved);
    let win = open(cx, &f.root);
    let offered: Vec<ItemId> =
        win.ws.read_with(cx, |ws, _| ws.recovery().into_iter().map(|(id, _)| id.clone()).collect());
    let [used, discarded] = offered.try_into().expect("two recovered texts");
    let on_disk = |id: &ItemId| if *id == f.a { "一二三" } else { "四五" };
    let recovered_text = |id: &ItemId| format!("{}と続き", on_disk(id));
    win.press(cx, "tab");
    win.press_focused_button(cx);
    assert_eq!(recovered(cx, &win).len(), 1, "Tab reaches Use recovered text");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &used)).unwrap(), format!("{}\n", recovered_text(&used)));
    assert_eq!(auto_snapshots(cx, &win, &used), [(Some(Reason::Recovery), on_disk(&used).to_string())]);
    win.press(cx, "ctrl-a ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied, Some(recovered_text(&discarded)), "the keyboard goes on to the next text");
    win.press(cx, "tab");
    win.tab_from_button(cx);
    win.press_focused_button(cx);
    assert!(recovered(cx, &win).is_empty(), "Discard");
    flush(cx, &win);
    assert_eq!(fs::read_to_string(text_path(&f, &discarded)).unwrap(), format!("{}\n", on_disk(&discarded)));
    assert!(ruqoku_core::recovery::pending(&f.root).is_empty(), "nothing is offered again");
    win.close(cx);
}

#[gpui::test]
fn the_palette_lists_every_command(cx: &mut TestAppContext) {
    use ruqoku_core::keymap::COMMANDS;
    use ruqoku_ui::finder::FinderEvent;

    let (_f, win) = start(cx);
    win.press(cx, "ctrl-shift-p");
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().expect("the palette").clone());
    let ran = Rc::new(Cell::new(None));
    let seen = ran.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&finder, move |_, ev: &FinderEvent, _| {
            if let FinderEvent::Run(id) = ev {
                seen.set(Some(*id));
            }
        })
    });
    win.press(cx, "up");
    win.press(cx, "enter");
    let last = COMMANDS.iter().rfind(|c| c.palette).unwrap().id;
    assert_eq!(ran.get(), Some(last), "Up from the first command reaches the last one");
    win.close(cx);
}

#[gpui::test]
fn open_recent_lists_the_projects_that_exist(cx: &mut TestAppContext) {
    use gpui_kit::MenuItem;
    use ruqoku_core::recent::RecentList;
    use ruqoku_ui::menus;

    setup(cx);
    let f = fixture();
    let mut recent = RecentList::default();
    recent.touch(Path::new("/nowhere/gone"), "gone", None);
    recent.touch(&f.root, "here", None);
    cx.update(|cx| menus::set_recent(&recent, cx));

    fn recent_titles(items: &[MenuItem]) -> Option<Vec<String>> {
        items.iter().find_map(|it| match it {
            MenuItem::Submenu(sub) if sub.name.as_ref() == "Open recent" => Some(
                sub.items
                    .iter()
                    .filter_map(|i| if let MenuItem::Action { name, .. } = i { Some(name.to_string()) } else { None })
                    .collect(),
            ),
            MenuItem::Submenu(sub) => recent_titles(&sub.items),
            _ => None,
        })
    }
    let menus = cx.update(|cx| menus::build_native_menus(cx));
    let titles = menus.iter().find_map(|m| recent_titles(&m.items));
    assert_eq!(titles, Some(vec!["here".to_string()]), "a project whose folder is gone is left out");
}

#[gpui::test]
fn a_short_document_shows_beside_the_inspector_in_a_narrow_window(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let episode = {
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let ms = p.manifest().manuscript.clone();
        let id = p.create_item(ItemKind::Text, "第一話", Place::LastIn(ms)).unwrap();
        let text = "\u{3000}放課後の教室は、いつもより静かだった。\n\u{3000}窓の外では夕焼けが校庭を赤く染めている。\n\
                    「明日も来る？」と彼女は訊いた。\n\u{3000}僕は答えられなかった。十二月の風が、カーテンを揺らしていた。\n\
                    「また明日。」\n\u{3000}東京から来た転校生の名前を、僕はまだ知らない。";
        p.save_text(&id, notation::read_document(text), Vec::new());
        p.queue().flush(Duration::from_secs(5)).unwrap();
        id
    };
    let width = 1170.0;
    let win = open_sized(cx, &root, size(px(width), px(820.0)));
    win.open_item(cx, &episode);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).unwrap();
    for mode in [WritingMode::Vertical, WritingMode::Horizontal] {
        win.with(cx, |w, cx| {
            editor.update(cx, |e, cx| e.set_mode(mode, cx));
            frame(w, cx);
        });
        let carets = win.with(cx, |w, cx| {
            editor.update(cx, |e, cx| {
                let n = e.text_length_utf16(w, cx).unwrap();
                (0..=n).map(|i| e.bounds_for_range(i..i, Bounds::default(), w, cx).unwrap()).collect::<Vec<_>>()
            })
        });
        let (tree, inspector) = (SPINE + win.tree_width(cx), win.ws.read_with(cx, |ws, _| ws.inspector_width()));
        let (left, right) = match mode {
            WritingMode::Vertical => (inspector, width - tree),
            WritingMode::Horizontal => (tree, width - inspector),
        };
        for b in carets {
            assert!(
                b.left() >= px(left) && b.right() <= px(right),
                "{mode:?}: text at {b:?} lies outside {left}..{right}, the part of the pane the inspector leaves"
            );
        }
    }
    win.close(cx);
}

#[gpui::test]
fn session_ledger_tracks_edits_undo_redo_non_writing_and_reset(cx: &mut TestAppContext) {
    use ruqoku_editor::actions::{FormatIndentation, Redo, Undo};
    use ruqoku_ui::actions::ResetSession;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let research_doc = project.update(cx, |p, cx| {
        let research = p.project().manifest().research.clone();
        p.command(cx, |pr| pr.create_item(ItemKind::Text, "Note", Place::LastIn(research))).unwrap()
    });

    win.open_item(cx, &f.a);
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 0);

    win.type_text(cx, "abcd");
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 4);
    assert_eq!(project.read_with(cx, |p, _| p.session().added().no_whitespace), 4);

    win.press(cx, "backspace");
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 3);
    assert_eq!(project.read_with(cx, |p, _| p.session().deleted().no_whitespace), 1);

    win.dispatch(cx, Undo);
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 4);
    win.dispatch(cx, Redo);
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 3);

    win.dispatch(cx, FormatIndentation);
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 3);

    win.open_item(cx, &research_doc);
    win.type_text(cx, "xy");
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 3);
    assert_eq!(project.read_with(cx, |p, _| p.session().other_net().no_whitespace), 2);

    win.dispatch(cx, ResetSession);
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 0);
    assert_eq!(project.read_with(cx, |p, _| p.session().added().no_whitespace), 0);
    assert_eq!(project.read_with(cx, |p, _| p.session().other_net().no_whitespace), 0);
    let notices = win.ws.read_with(cx, |ws, cx| ws.notices().read(cx).list().len());
    assert!(notices >= 1, "resetting session should post a confirmation notice");

    win.close(cx);
}

#[gpui::test]
fn template_commands_save_the_open_document_and_seed_a_new_sibling(cx: &mut TestAppContext) {
    use ruqoku_core::project::{DocumentDefaults, DocumentTarget, TargetDefault, TemplateDefault};
    use ruqoku_ui::actions::{NewFromTemplate, SaveDocumentTemplate, SaveProjectTemplate};
    let (f, win) = start(cx);
    let project = win.project(cx);
    win.open_item(cx, &f.a);
    win.dispatch(cx, SaveDocumentTemplate);
    win.settle(cx);
    assert!(win.shown(cx, "template-dialog"));
    win.press(cx, "enter");
    win.settle(cx);
    let key = project.read_with(cx, |m, _| m.project().manifest().templates[0].key.clone());
    let ms = win.manuscript(cx);
    let target = DocumentTarget::new(2500, None).unwrap();
    project
        .update(cx, |m, cx| {
            m.command(cx, |p| {
                p.set_meta(
                    &[ms],
                    MetaChange::Defaults(DocumentDefaults {
                        target: TargetDefault::Set(target),
                        template: TemplateDefault::Set(key),
                    }),
                )
            })
        })
        .unwrap();
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-n");
    win.settle(cx);
    let id = win.tree(cx).read_with(cx, |t, cx| t.selection(cx)[0].clone());
    assert_ne!(id, f.a);
    project.read_with(cx, |m, cx| {
        assert_eq!(m.project().item(&id).unwrap().target, Some(target));
        assert_eq!(m.current_body(&id, cx).unwrap(), m.current_body(&f.a, cx).unwrap());
    });
    win.press(cx, "enter");
    win.focus_pane(cx, 0);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(NewFromTemplate), cx));
    win.settle(cx);
    assert!(win.shown(cx, "template-dialog"));
    win.press(cx, "enter");
    win.settle(cx);
    let next = win.tree(cx).read_with(cx, |t, cx| t.selection(cx)[0].clone());
    project.read_with(cx, |m, cx| {
        assert_eq!(m.project().children(&m.project().manifest().manuscript)[2], next);
        assert_eq!(m.current_body(&next, cx).unwrap(), m.current_body(&f.a, cx).unwrap());
    });
    win.press(cx, "enter");
    win.focus_pane(cx, 0);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(SaveProjectTemplate), cx));
    win.settle(cx);
    assert!(win.shown(cx, "template-dialog"));
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, "template-dialog"));
    win.close(cx);
}

#[gpui::test]
fn template_picker_manages_sheets_then_creates_the_chosen_sibling(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::NewFromTemplate;
    let (f, win) = start(cx);
    let project = win.project(cx);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(NewFromTemplate), cx));
    win.settle(cx);
    win.click_on(cx, "template-1");
    win.settle(cx);
    assert!(!win.shown(cx, "sheet.rename"), "the app's own can only be copied");
    for (name, action) in [("cast", "sheet.duplicate"), ("actors", "sheet.rename")] {
        assert!(!win.shown(cx, "sheet-name"), "the name is asked for once there is one to give");
        win.click_on(cx, action);
        win.settle(cx);
        win.press(cx, "ctrl-a");
        win.type_text(cx, name);
        win.press(cx, "enter");
        win.settle(cx);
        assert!(win.shown(cx, "template-dialog"));
        project.read_with(cx, |m, _| {
            let sheets = &m.project().manifest().templates;
            assert_eq!(sheets.len(), 1);
            assert_eq!(sheets[0].name, name);
            assert!(sheets[0].body.contains("プロフィール"));
        });
    }
    win.click_on(cx, "sheet.delete");
    win.settle(cx);
    assert_eq!(project.read_with(cx, |m, _| m.project().manifest().templates.len()), 1);
    win.press(cx, "escape");
    assert!(win.shown(cx, "sheet.delete"), "Escape takes the question back and not the dialog");
    win.click_on(cx, "sheet.delete");
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.shown(cx, "template-dialog"));
    assert!(project.read_with(cx, |m, _| m.project().manifest().templates.is_empty()));
    win.click_on(cx, "template-2");
    win.settle(cx);
    win.press(cx, "enter");
    win.settle(cx);
    assert!(!win.shown(cx, "template-dialog"));
    let id = win.tree(cx).read_with(cx, |t, cx| t.selection(cx)[0].clone());
    project.read_with(cx, |m, cx| {
        assert_eq!(m.project().children(&m.project().manifest().manuscript), &[f.a.clone(), id.clone(), f.b.clone()]);
        assert!(m.current_body(&id, cx).unwrap().plain_text().contains("地理"));
    });
    win.close(cx);
}

#[gpui::test]
fn template_defaults_commit_on_selection_and_seed_cards_on_enter(cx: &mut TestAppContext) {
    use ruqoku_core::project::{DocumentTarget, TargetDefault};
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| {
        inspector.update(cx, |i, cx| {
            i.set_items(vec![ms.clone()], w, cx);
            i.set_tab(InspectorTab::Details, w, cx);
        });
        frame(w, cx);
    });
    win.settle(cx);
    win.click_on(cx, "default-sheet-field");
    win.press(cx, "down down down enter");
    win.settle(cx);
    let defaults = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().document_defaults(&ms));
    assert_eq!(defaults(cx).template.key(), Some("character"));
    win.click_on(cx, "default-inspector.target");
    win.type_text(cx, "2500");
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_items(vec![f.a.clone()], w, cx)));
    let target = DocumentTarget::new(2500, None).unwrap();
    assert_eq!(defaults(cx).target, TargetDefault::Set(target));
    let cards = win.show_cards(cx, &ms, None);
    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    win.focus_pane(cx, 0);
    win.press(cx, "enter");
    let id = cards.read_with(cx, |v, _| v.selection()[0].clone());
    project.read_with(cx, |m, cx| {
        assert_ne!(id, f.a);
        assert_eq!(m.project().item(&id).unwrap().target, Some(target));
        assert!(m.current_body(&id, cx).unwrap().plain_text().contains("プロフィール"));
    });
    win.close(cx);
}

#[gpui::test]
fn document_target_persists_undoes_and_renders_in_inspector_footer_and_tree(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{TreeRedo, TreeUndo};

    let (f, win) = start(cx);
    let project = win.project(cx);
    win.open_item(cx, &f.a);

    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| {
        inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx));
        frame(w, cx);
    });
    let chars_in = inspector.read_with(cx, |i, _| i.target_chars_input().clone());
    let max_in = inspector.read_with(cx, |i, _| i.target_max_input().clone());
    win.with(cx, |w, cx| {
        chars_in.update(cx, |s, cx| s.set_value("10", w, cx));
        max_in.update(cx, |s, cx| s.set_value("20", w, cx));
    });
    win.focus_input(cx, &max_in);
    win.press(cx, "enter");

    let expected = DocumentTarget::new(10, Some(20));
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().target), expected);

    let queue = project.read_with(cx, |p, _| p.queue().clone());
    queue.flush(Duration::from_secs(5)).unwrap();
    let reopened = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert_eq!(reopened.item(&f.a).unwrap().target, expected);
    drop(reopened);

    win.focus_tree(cx);
    win.dispatch(cx, TreeUndo);
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().target), None);
    win.dispatch(cx, TreeRedo);
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().target), expected);

    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.edit_target(w, cx));
        frame(w, cx);
    });
    let footer_in = pane.read_with(cx, |p, _| p.target_input().cloned()).expect("inline target input");
    win.commit(cx, &footer_in, "15");
    assert_eq!(
        project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().target),
        DocumentTarget::new(15, Some(20))
    );

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.tree_badge = TreeBadge::Target));
    win.redraw(cx);

    win.close(cx);
}

#[gpui::test]
fn project_targets_notices_fire_once_and_statistics_popover_reports_counts(cx: &mut TestAppContext) {
    use std::num::NonZeroUsize;
    use ruqoku_core::targets::{SessionTarget, WeekdaySet};
    use ruqoku_ui::actions::OpenStatistics;

    let (f, win) = start(cx);
    let project = win.project(cx);

    let today = today(cx);
    let tomorrow = today.next_day().unwrap();
    project.update(cx, |p, cx| {
        p.update_targets(cx, |t| {
            t.manuscript = NonZeroUsize::new(8);
            t.deadline = Some(tomorrow);
            t.writing_days = WeekdaySet::ALL;
            t.session = Some(SessionTarget::Daily);
        });
        p.command(cx, |pr| pr.set_meta(std::slice::from_ref(&f.a), MetaChange::Target(DocumentTarget::new(5, None))))
            .unwrap();
    });
    assert_eq!(project.update(cx, |p, cx| p.effective_session_target(cx)), Some(2));

    win.open_item(cx, &f.a);
    let notice_count = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, cx| ws.notices().read(cx).list().len());
    assert_eq!(notice_count(cx), 0);

    win.type_text(cx, "xy");
    assert_eq!(notice_count(cx), 2, "document and session target notices should each fire once");
    assert_eq!(
        project.update(cx, |p, cx| (p.daily_needed(cx), p.effective_session_target(cx))),
        (Some(2), Some(2)),
        "the daily amount holds for the day as the writer writes"
    );

    win.type_text(cx, "z");
    assert_eq!(notice_count(cx), 3, "only manuscript target notice should fire");

    win.type_text(cx, "w");
    assert_eq!(notice_count(cx), 3);

    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).unwrap();
    win.with(cx, |w, cx| {
        editor.update(cx, |e, cx| {
            e.set_selection(ViewSelection { anchor: DocPos::new(0, Pos::new(0, 0)), head: DocPos::new(0, Pos::new(0, 2)) }, cx);
        });
        w.dispatch_action(Box::new(OpenStatistics), cx);
        frame(w, cx);
    });
    let popover = win.ws.read_with(cx, |ws, _| ws.stats_popover().cloned()).expect("statistics popover open");
    let snap = popover.update(cx, |s, cx| s.snapshot(cx));
    let ms = snap.manuscript.expect("manuscript stats");
    let doc = snap.document.expect("document stats");
    let sel = snap.selection.expect("selection stats");
    assert_eq!(ms.counts.no_whitespace, 9);
    assert_eq!(ms.documents, 2);
    assert_eq!(doc.counts.no_whitespace, 7);
    assert_eq!(doc.documents, 1);
    assert_eq!(sel.counts.no_whitespace, 2);
    assert_eq!(ms.counts.paper_pages(), 1);

    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.stats_popover().is_none()));

    win.close(cx);
}

#[gpui::test]
fn writing_history_shows_todays_writing_and_closing_records_it(cx: &mut TestAppContext) {
    use ruqoku_core::targets::{DualCount, DualUnsigned, SessionTarget};
    use ruqoku_core::writing_history;
    use ruqoku_ui::actions::OpenWritingHistory;

    let (f, win) = start(cx);
    let today = today(cx);
    win.project(cx).update(cx, |p, cx| p.update_targets(cx, |t| t.session = SessionTarget::fixed(1)));
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "xyz");
    win.press(cx, "backspace");
    let (two, three, one) = (2, DualUnsigned { no_whitespace: 3, all: 3 }, DualUnsigned { no_whitespace: 1, all: 1 });

    win.dispatch(cx, OpenWritingHistory);
    win.redraw(cx);
    let dialog = win.ws.read_with(cx, |ws, _| ws.writing_history().cloned()).expect("writing history open");
    let day = dialog.read_with(cx, |d, _| d.history().and_then(|h| h.days().get(&today).copied()));
    let day = day.expect("today is shown before anything was written to the history");
    assert_eq!(day.manuscript_net, DualCount { no_whitespace: two, all: two });
    assert_eq!((day.added, day.deleted), (three, one));
    assert_eq!(day.target, Some(1));
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    for scale in [1.0, 2.0] {
        cx.simulate_window_scale_factor_change(win.window, scale);
        win.with(cx, frame);
        let chart = win.bounds_of(cx, "history-chart");
        let target_y = chart.center().y.as_f32() * scale;
        let dashes = win.with(cx, |w, _| {
            w.painted_quads()
                .iter()
                .filter(|q| {
                    let b = q.bounds;
                    q.background.as_solid().is_some_and(|ink| ink.a > 0.0)
                        && (b.origin.y.0 - target_y).abs() <= 1.0
                        && b.size.height.0 == scale
                        && b.size.width.0 <= 5.0 * scale
                })
                .count()
        });
        assert!(dashes > 10, "daily target at {scale}x: {dashes} dashes");
    }

    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.writing_history().is_none()));
    assert!(win.editor_focused(cx, 0), "focus returns to the editor");

    win.close(cx);
    let file = fs::read_to_string(f.root.join(writing_history::DIR).join(writing_history::file_name(today))).unwrap();
    assert_eq!(file.lines().count(), 1, "{file}");
    let lines = writing_history::read(&f.root);
    assert_eq!((lines.len(), lines[0].day), (1, today));
    assert_eq!(lines[0].manuscript_net, DualCount { no_whitespace: two, all: two });
    assert_eq!((lines[0].added, lines[0].deleted), (three, one));
    let total = DualUnsigned { no_whitespace: 7, all: 7 };
    assert_eq!(lines[0].manuscript_total, Some(total), "一二三xy and 四五");
}

fn today(cx: &mut TestAppContext) -> ruqoku_core::timestamp::Day {
    let start = cx.read(|cx| cx.global::<EditorConfig>().settings().day_start_hour);
    ruqoku_core::targets::history_day(ruqoku_core::timestamp::Timestamp::now(), start)
}

/// A manuscript target of 100 due on `day`, so the daily amount is what is
/// left of it as `day` began.
fn due_on(day: ruqoku_core::timestamp::Day, win: &Win, cx: &mut TestAppContext) {
    use ruqoku_core::targets::WeekdaySet;
    use std::num::NonZeroUsize;

    win.project(cx).update(cx, |p, cx| {
        p.update_targets(cx, |t| {
            t.manuscript = NonZeroUsize::new(100);
            t.deadline = Some(day);
            t.writing_days = WeekdaySet::ALL;
        })
    });
}

#[gpui::test]
fn a_second_session_the_same_day_keeps_the_daily_target(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    due_on(today(cx), &win, cx);
    let daily = |win: &Win, cx: &mut TestAppContext| win.project(cx).update(cx, |p, cx| p.daily_needed(cx));
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "xyz");
    assert_eq!(daily(&win, cx), Some(95), "100 less the 5 characters the day began with");
    win.close(cx);

    let win = open(cx, &f.root);
    assert_eq!(daily(&win, cx), Some(95), "the first session's xyz was written today too");
    win.close(cx);
}

#[gpui::test]
fn the_day_that_ends_keeps_its_own_total_and_target(cx: &mut TestAppContext) {
    use ruqoku_core::targets::{self, DualUnsigned};
    use ruqoku_core::timestamp::Timestamp;
    use ruqoku_core::writing_history;

    let (f, win) = start(cx);
    let now = Timestamp::now();
    let day_start = cx.read(|cx| cx.global::<EditorConfig>().settings().day_start_hour);
    let first = targets::history_day(now, day_start);
    // The test clock does not move the date, so the hour the day starts at
    // moves the day instead. From 23:00 every hour gives the same day.
    let Some(next_start) = (0..24).rev().find(|&h| targets::history_day(now, h) != first) else { return };
    due_on(first, &win, cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "xy");
    cx.update_global::<EditorConfig, _>(|c, _| c.update_settings(|s| s.day_start_hour = next_start));
    win.type_text(cx, "z");

    win.close(cx);
    let lines = writing_history::read(&f.root);
    let ended = lines.iter().find(|s| s.day == first).expect("the first day's line");
    let total = DualUnsigned { no_whitespace: 7, all: 7 };
    assert_eq!(ended.manuscript_total, Some(total), "一二三xy and 四五, without the next day's z");
    assert_eq!(ended.day_target, Some(95), "100 less the 5 characters the day began with");
}

#[gpui::test]
fn a_history_line_that_could_not_be_written_is_shown_and_written_later(cx: &mut TestAppContext) {
    use ruqoku_core::writing_history;
    use ruqoku_ui::actions::OpenWritingHistory;

    let (f, win) = start(cx);
    let today = today(cx);
    let blocker = f.root.join(writing_history::DIR);
    fs::create_dir_all(blocker.parent().unwrap()).unwrap();
    fs::write(&blocker, "").unwrap();
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "xy");
    win.project(cx).update(cx, |p, cx| p.reset_session(cx));
    cx.run_until_parked();
    win.type_text(cx, "z");
    cx.executor().advance_clock(Duration::from_secs(5 * 60));
    cx.run_until_parked();
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let errors = notices.read_with(cx, |n, _| n.list().iter().filter(|n| n.kind == NoticeKind::Error).count());
    assert_eq!(errors, 1, "the writer is told once, though both appends failed");

    win.dispatch(cx, OpenWritingHistory);
    cx.run_until_parked();
    let dialog = win.ws.read_with(cx, |ws, _| ws.writing_history().cloned()).expect("writing history open");
    let day = dialog.read_with(cx, |d, _| d.history().and_then(|h| h.days().get(&today).copied()));
    assert_eq!(day.map(|d| d.manuscript_net.no_whitespace), Some(3), "the reset session's xy and this one's z");
    win.press(cx, "escape");

    fs::remove_file(&blocker).unwrap();
    win.close(cx);
    let mut nets: Vec<i64> = writing_history::read(&f.root).iter().map(|s| s.manuscript_net.no_whitespace).collect();
    nets.sort();
    assert_eq!(nets, [1, 2], "closing writes both lines");
}

/// A close that is called off has taken the appends under way, yet a later
/// append still follows them, so the newest line is the one kept.
#[gpui::test(iterations = 20)]
fn an_append_after_a_close_request_follows_its_appends(cx: &mut TestAppContext) {
    use ruqoku_core::writing_history;

    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "xy");
    cx.run_until_parked();
    let project = win.project(cx);
    let closing = project.update(cx, |p, cx| p.finish_history(cx));
    cx.executor().tick();
    win.type_text(cx, "z");
    project.update(cx, |p, cx| p.record_history(cx));
    cx.run_until_parked();
    drop(closing);

    let nets: Vec<i64> = writing_history::read(&f.root).iter().map(|s| s.manuscript_net.no_whitespace).collect();
    assert_eq!(nets, [3], "xy, then z");
    win.close(cx);
}

#[gpui::test]
fn the_writing_history_fits_the_smallest_window(cx: &mut TestAppContext) {
    use ruqoku_core::workspace::MIN_WINDOW;
    use ruqoku_ui::actions::OpenWritingHistory;

    setup(cx);
    let f = fixture();
    let height = px(MIN_WINDOW.1);
    let win = open_sized(cx, &f.root, size(px(MIN_WINDOW.0), height));
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "xy");
    win.dispatch(cx, OpenWritingHistory);
    win.redraw(cx);
    let footer = gpui_kit::VisualTestContext::from_window(win.window, cx).debug_bounds("history-footer");
    let footer = footer.expect("the footer");
    assert!(footer.bottom() <= height, "the footer runs to {:?}, past the window's {height:?}", footer.bottom());
    win.close(cx);
}

#[gpui::test]
fn template_settings_reject_bad_limits_and_commit_valid_defaults(cx: &mut TestAppContext) {
    use ruqoku_core::project::{DocumentTarget, TargetDefault};
    let (_f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let project = win.project(cx);
    project.update(cx, |p, cx| p.update_targets(cx, |t| t.session = Some(ruqoku_core::targets::SessionTarget::Daily)));
    let (handle, sw) = settings_beside(cx, &win, dir.path(), Category::Targets, 2200.0);
    let ms = win.manuscript(cx);
    let target = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().document_defaults(&ms).target);
    sw.click_on(cx, "default-inspector.target");
    sw.type_text(cx, "2500");
    sw.press(cx, "enter");
    sw.click_on(cx, "default-inspector.target_max");
    sw.type_text(cx, "10");
    sw.press(cx, "enter");
    assert!(sw.shown(cx, "default-error"));
    assert_eq!(target(cx), TargetDefault::Set(DocumentTarget::new(2500, None).unwrap()));
    sw.press(cx, "ctrl-a");
    sw.type_text(cx, "3000");
    handle.update(cx, |p, w, cx| p.commit_pending(w, cx)).unwrap();
    assert_eq!(target(cx), TargetDefault::Set(DocumentTarget::new(2500, Some(3000)).unwrap()));
    cx.update_window(handle.into(), |_, w, _| w.remove_window()).unwrap();
    win.close(cx);
}

#[gpui::test]
fn cards_open_remember_view_and_restore_state(cx: &mut TestAppContext) {
    use ruqoku_core::cards::{CardAspect, CardSpacing, CardsLayout};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());

    let folder = win.add_item(cx, ItemKind::Folder, "Ch 1", &ms);
    let s1 = win.add_item(cx, ItemKind::Text, "S1", &folder);
    let s2 = win.add_item(cx, ItemKind::Text, "S2", &folder);
    project.update(cx, |p, _| {
        p.project().save_text(&s1, notation::read_document("あいうえ"), Vec::new());
        p.project().save_text(&s2, notation::read_document("かき"), Vec::new());
        p.queue().flush(Duration::from_secs(5)).unwrap();
    });

    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    win.with(cx, |w, cx| {
        tree.update(cx, |_, cx| cx.emit(TreeEvent::OpenCards(vec![folder.clone()])));
        frame(w, cx);
    });
    win.redraw(cx);

    let pane = win.pane(cx, 0);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).expect("cards view");
    assert_eq!(cards.read_with(cx, |c, _| c.cards().to_vec()), vec![s1.clone(), s2.clone()]);
    assert_eq!(cards.update(cx, |c, cx| c.footer_stats(cx)), (2, 6, 0));

    let custom = CardsLayout {
        width: 280.0,
        aspect: CardAspect::FourThree,
        spacing: CardSpacing::Wide,
        ..CardsLayout::default()
    };
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.set_cards_layout(custom, cx);
            cx.emit(PaneEvent::CardsLayoutChanged(custom));
            p.set_open_in_other(true, cx);
        });
        frame(w, cx);
    });

    // A root keeps the view it was last shown in, like a folder.
    win.with(cx, |w, cx| {
        tree.update(cx, |_, cx| cx.emit(TreeEvent::OpenCards(vec![ms.clone()])));
        frame(w, cx);
    });
    win.open_item(cx, &f.a);
    win.open_item(cx, &ms);
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.subject())), (Some(ViewKind::Cards), vec![ms.clone()]));

    win.open_item(cx, &f.a);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    win.with(cx, |w, cx| {
        tree.update(cx, |_, cx| cx.emit(TreeEvent::Open { item: folder.clone(), focus: true }));
        frame(w, cx);
    });
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    assert_eq!(pane.read_with(cx, |p, _| p.subject()), vec![folder.clone()]);

    win.close(cx);
    let win2 = open(cx, &f.root);
    let pane2 = win2.pane(cx, 0);
    assert_eq!(pane2.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    assert_eq!(pane2.read_with(cx, |p, _| p.subject()), vec![folder]);
    assert_eq!(pane2.read_with(cx, |p, _| p.cards_layout()), custom);
    assert!(pane2.read_with(cx, |p, _| p.open_in_other()));
    win2.close(cx);
}

#[gpui::test]
fn a_restored_view_of_several_items_has_them_chosen_in_the_tree(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());
    win.with(cx, |w, cx| {
        tree.update(cx, |_, cx| cx.emit(TreeEvent::OpenCards(vec![f.a.clone(), f.b.clone()])));
        frame(w, cx);
    });
    cx.run_until_parked();
    win.close(cx);

    let win2 = open(cx, &f.root);
    let both = vec![f.a.clone(), f.b.clone()];
    assert_eq!(win2.pane(cx, 0).read_with(cx, |p, _| p.subject()), both);
    let tree2 = win2.ws.read_with(cx, |ws, _| ws.tree().clone());
    assert_eq!(tree2.read_with(cx, |t, cx| t.selection(cx)), both, "the rows chosen are the items the header counts");
    assert_eq!(tree2.read_with(cx, |t, _| t.focal().cloned()), None, "no one card is inspected yet");

    // The card the inspector shows is set apart among the chosen rows.
    let cards = win2.pane(cx, 0).read_with(cx, |p, _| p.cards().cloned()).expect("cards view");
    win2.with(cx, |w, cx| {
        cards.update(cx, |v, cx| v.select_only(&f.b, cx));
        frame(w, cx);
    });
    cx.run_until_parked();
    assert_eq!(tree2.read_with(cx, |t, _| t.focal().cloned()), Some(f.b.clone()));
    win2.close(cx);
}

#[gpui::test]
fn cards_view_switching_and_history(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{GoBack, GoForward, ToggleContinuous, ViewCards};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let child_of_a = win.add_item(cx, ItemKind::Text, "A1", &f.a);

    let pane = win.pane(cx, 0);

    win.open_item(cx, &f.b);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    win.dispatch(cx, ViewCards);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    assert_eq!(pane.read_with(cx, |p, _| p.subject()), vec![ms.clone()]);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert_eq!(cards.read_with(cx, |c, _| c.selection()), vec![f.b.clone()]);

    win.dispatch(cx, ToggleContinuous);
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Continuous));
    assert_eq!(pane.read_with(cx, |p, _| p.subject()), vec![ms.clone()]);

    win.dispatch(cx, GoBack);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    assert_eq!(pane.read_with(cx, |p, _| p.subject()), vec![ms.clone()]);

    win.dispatch(cx, GoBack);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(f.b.clone()));

    win.dispatch(cx, GoForward);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    win.dispatch(cx, GoForward);
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Continuous));

    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open(&f.a, w, cx);
            p.focus(w, cx);
        });
        frame(w, cx);
    });
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    win.dispatch(cx, ViewCards);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    assert_eq!(pane.read_with(cx, |p, _| p.subject()), vec![f.a.clone()]);
    let cards_a = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert_eq!(cards_a.read_with(cx, |c, _| c.cards().to_vec()), vec![child_of_a]);

    win.close(cx);
}

#[gpui::test]
fn cards_back_returns_to_the_card_and_scroll_it_left(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{CardsOpen, GoBack};

    let (_f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let scenes: Vec<_> = (0..40)
        .map(|i| {
            let title = format!("S{i}");
            project.update(cx, |p, cx| {
                p.command(cx, |pr| pr.create_item(ItemKind::Text, &title, Place::LastIn(ms.clone()))).unwrap()
            })
        })
        .collect();

    let pane = win.pane(cx, 0);
    let cards = win.show_cards(cx, &ms, None);
    win.with(cx, |w, cx| {
        cards.update(cx, |v, cx| v.restore_scroll(-300.0, cx));
        frame(w, cx);
    });
    assert_eq!(cards.read_with(cx, |v, _| v.scroll_y()), -300.0);

    cards.update(cx, |v, cx| v.select_only(&scenes[20], cx));
    win.dispatch_in(cx, &pane, CardsOpen);
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));

    win.dispatch(cx, GoBack);
    win.with(cx, frame);
    let back = pane.read_with(cx, |p, _| p.cards().cloned()).expect("back on the board");
    assert_eq!(back.read_with(cx, |v, _| v.selection()), vec![scenes[20].clone()]);
    assert_eq!(back.read_with(cx, |v, _| v.scroll_y()), -300.0, "the board is where it was left");

    win.close(cx);
}

#[gpui::test]
fn board_toolbars_align_their_groups_and_keep_zoom_buttons_still(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(1600.0), px(820.0)));
    let pane = win.pane(cx, 0);
    let ms = win.manuscript(cx);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms.clone()], w, cx)));
    win.settle(cx);
    let expand = win.bounds_of(cx, "outline-expand-all-tip");
    let collapse = win.bounds_of(cx, "outline-collapse-all-tip");
    let columns = win.bounds_of(cx, "outline-columns");
    let filter = win.bounds_of(cx, "board-filter-toggle");
    let switch = win.bounds_of(cx, "pane-view");
    let gap = columns.left() - collapse.right();
    assert!(gap > px(0.0));
    assert!((collapse.left() - expand.right() - gap).abs() < px(0.5), "the tools stand evenly");
    assert!(switch.left() > filter.right());
    for b in [collapse, columns, filter, switch, win.bounds_of(cx, "pane-menu-tip")] {
        assert_eq!((b.top(), b.bottom()), (expand.top(), expand.bottom()));
    }

    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
        });
    });
    win.settle(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    let zoom = win.bounds_of(cx, "cards-zoom");
    let fit = win.bounds_of(cx, "cards-zoom-fit-tip");
    assert!(fit.left() > zoom.right() && fit.left() - zoom.right() < gap, "it belongs with the steps");
    for id in ["cards-new", "cards-options", "cards-tidy", "cards-apply-order", "cards-zoom-fit-tip"] {
        let b = win.bounds_of(cx, id);
        assert_eq!((b.top(), b.bottom()), (zoom.top(), zoom.bottom()), "{id}");
    }
    let buttons = |cx: &mut TestAppContext| {
        ["cards-zoom-out-tip", "cards-zoom-reset-tip", "cards-zoom-in-tip"].map(|id| win.bounds_of(cx, id))
    };
    let [out, reset, plus] = buttons(cx);
    assert_eq!(out.right(), reset.left());
    assert_eq!(reset.right(), plus.left());
    assert_eq!(reset.center(), zoom.center());
    for (id, expected) in [
        ("cards-zoom-out-tip", 0.8),
        ("cards-zoom-reset-tip", 1.0),
        ("cards-zoom-in-tip", 1.25),
        ("cards-zoom-fit-tip", 1.0),
    ] {
        win.click_on(cx, id);
        assert_eq!(cards.read_with(cx, |v, _| v.freeform_zoom()), expected, "{id}");
        assert_eq!(buttons(cx), [out, reset, plus], "{id}");
    }
    win.close(cx);
}

#[gpui::test]
fn cards_wrap_beside_the_inspector_in_a_narrow_window(cx: &mut TestAppContext) {
    use ruqoku_core::cards::{CardsLayout, GridMove};
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let (ms, scenes) = {
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let ms = p.manifest().manuscript.clone();
        let scenes: Vec<_> =
            (1..=3).map(|i| p.create_item(ItemKind::Text, &format!("{i}"), Place::LastIn(ms.clone())).unwrap()).collect();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        (ms, scenes)
    };
    let win = open_sized(cx, &root, size(px(1170.0), px(820.0)));
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms.clone()], w, cx);
            p.set_cards_layout(CardsLayout { width: 250.0, ..CardsLayout::default() }, cx);
            p.focus(w, cx);
        });
        frame(w, cx);
    });
    win.with(cx, frame);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    cards.update(cx, |v, cx| {
        v.select_only(&scenes[0], cx);
        v.step_selection(GridMove::Down, false, cx);
    });
    assert_eq!(
        cards.read_with(cx, |v, _| v.selection()),
        vec![scenes[2].clone()],
        "two cards fit beside the inspector, so the third wraps below the first"
    );
    let right = win.bounds_of(cx, "tree").left();
    win.click_on(cx, "board-filter-toggle");
    win.type_text(cx, "absent");
    win.settle(cx);
    assert!(win.bounds_of(cx, "board-filter").right() <= right);
    assert!(cards.read_with(cx, |v, _| v.cards().is_empty()));
    win.with(cx, |w, cx| cards.update(cx, |v, cx| v.new_card(w, cx)));
    win.settle(cx);
    assert!(!win.shown(cx, "board-filter"));
    assert_eq!(cards.read_with(cx, |v, _| v.cards().len()), 4);
    assert!(cards.read_with(cx, |v, _| v.title_input().is_some()));
    win.close(cx);
}

#[gpui::test]
fn cards_selection_navigation_and_inspector(cx: &mut TestAppContext) {
    use ruqoku_core::settings::GridDirection;
    use ruqoku_ui::actions::{CardsLeft, CardsRight, CardsSelectAll, CardsSelectRight};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let c = win.add_item(cx, ItemKind::Text, "C", &ms);

    let pane = win.pane(cx, 0);
    let cards = win.show_cards(cx, &ms, None);
    cx.run_until_parked();

    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone(), c.clone()]);
    assert_eq!(win.inspected(cx), vec![ms.clone()]);

    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    cx.run_until_parked();
    assert_eq!(win.inspected(cx), vec![f.a.clone()]);

    cards.update(cx, |v, cx| v.toggle_selected(&c, cx));
    cx.run_until_parked();
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.a.clone(), c.clone()]);
    assert_eq!(win.inspected(cx), vec![f.a.clone(), c.clone()]);

    cards.update(cx, |v, cx| v.select_range(&f.a, cx));
    cx.run_until_parked();
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.a.clone(), f.b.clone(), c.clone()]);

    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    win.dispatch_in(cx, &pane, CardsRight);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.b.clone()]);
    win.dispatch(cx, CardsSelectRight);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.b.clone(), c.clone()]);

    cx.update(|cx| {
        cx.global_mut::<EditorConfig>().update_settings(|s| s.cards_direction = GridDirection::RightToLeft);
    });
    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    win.dispatch(cx, CardsLeft);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.b.clone()]);
    win.dispatch(cx, CardsRight);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.a.clone()]);

    win.dispatch(cx, CardsSelectAll);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.a.clone(), f.b.clone(), c.clone()]);
    assert_eq!(win.inspected(cx), vec![f.a, f.b, c]);

    win.close(cx);
}

#[gpui::test]
fn cards_inline_editing_sync_and_standin(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{CardsRename, ToggleContinuous};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let pane = win.pane(cx, 0);

    let cards = win.show_cards(cx, &ms, None);
    win.redraw(cx);

    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    cx.run_until_parked();

    win.dispatch_in(cx, &pane, CardsRename);
    let title_in = cards.read_with(cx, |v, _| v.title_input().cloned()).expect("title input active");
    win.commit(cx, &title_in, "Scene One");
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().title.clone()), "Scene One");
    assert!(cards.read_with(cx, |v, _| v.synopsis_input().is_none()), "Enter ends an ordinary rename");

    win.press(cx, "f2");
    win.away_and_back(cx);
    win.press(cx, "tab");
    win.away_and_back(cx);
    let syn_in = cards.read_with(cx, |v, _| v.synopsis_input().cloned()).expect("synopsis textarea active");
    assert!(win.with(cx, |w, cx| syn_in.read(cx).focus_handle(cx).is_focused(w)));
    assert_eq!(syn_in.read_with(cx, |s, _| s.value().to_string()), "");
    win.with(cx, |w, cx| {
        cards.update(cx, |v, cx| v.cancel_edit(w, cx));
        frame(w, cx);
    });
    project.read_with(cx, |p, _| p.queue().flush(Duration::from_secs(5)).unwrap());
    assert_eq!(project.read_with(cx, |p, _| p.project().plain_file(&f.a, TextKind::Synopsis).read().unwrap()), "");

    win.with(cx, |w, cx| {
        cards.update(cx, |v, cx| v.start_synopsis_edit(&f.a, w, cx));
        frame(w, cx);
    });
    let syn_in = cards.read_with(cx, |v, _| v.synopsis_input().cloned()).unwrap();
    win.with(cx, |w, cx| {
        syn_in.update(cx, |s, cx| s.set_value("Akira forgets his umbrella.", w, cx));
        cards.update(cx, |v, cx| v.commit_edit(true, w, cx));
        frame(w, cx);
    });
    cx.run_until_parked();
    let insp_syn = inspector.read_with(cx, |i, _| i.synopsis_input().clone());
    assert_eq!(insp_syn.read_with(cx, |s, _| s.value().to_string()), "Akira forgets his umbrella.");

    project.update(cx, |p, cx| p.save_plain(&f.a, TextKind::Synopsis, "Mio offers hers.", cx));
    cx.run_until_parked();
    win.with(cx, |w, cx| {
        cards.update(cx, |v, cx| v.start_synopsis_edit(&f.a, w, cx));
        frame(w, cx);
    });
    let syn_in2 = cards.read_with(cx, |v, _| v.synopsis_input().cloned()).unwrap();
    assert_eq!(syn_in2.read_with(cx, |s, _| s.value().to_string()), "Mio offers hers.");
    win.with(cx, |w, cx| cards.update(cx, |v, cx| v.cancel_edit(w, cx)));

    // A rename still being typed is kept when the pane switches view.
    win.with(cx, |w, cx| {
        cards.update(cx, |v, cx| v.start_rename(&f.a, w, cx));
        frame(w, cx);
    });
    let title_in = cards.read_with(cx, |v, _| v.title_input().cloned()).unwrap();
    win.with(cx, |w, cx| {
        title_in.update(cx, |s, cx| s.set_value("Scene Two", w, cx));
        w.dispatch_action(Box::new(ToggleContinuous), cx);
        frame(w, cx);
    });
    assert!(pane.read_with(cx, |p, _| p.is_continuous()));
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().title.clone()), "Scene Two");

    win.close(cx);
}

#[gpui::test]
fn saving_a_card_does_not_overwrite_a_newer_title_or_strand_the_focus(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let cards = win.show_cards(cx, &ms, None);
    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    for (typed, newer) in [("", "外の変更"), ("手元の変更", "新しい題")] {
        win.press(cx, "f2");
        assert!(cards.read_with(cx, |v, _| v.title_input().is_some()));
        if !typed.is_empty() {
            win.type_text(cx, typed);
        }
        project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.a, newer)).unwrap());
        win.press(cx, if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" });
        assert_eq!(tree_titles(cx, &win), [newer, "B"]);
        assert!(cards.read_with(cx, |v, _| v.title_input().is_none()));
        assert!(win.with(cx, |w, cx| cards.read(cx).focus_handle(cx).is_focused(w)));
    }
    assert!(win.notice_texts(cx).iter().any(|n| n.contains("item has changed")));
    win.close(cx);
}

#[gpui::test]
fn cards_keyboard_create_trash_undo_and_open(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{CardsNew, CardsOpen, CardsRedo, CardsTrash, CardsUndo};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let folder = win.add_item(cx, ItemKind::Folder, "Act 2", &ms);
    let inner = win.add_item(cx, ItemKind::Text, "Inner", &folder);

    let pane = win.pane(cx, 0);
    let cards = win.show_cards(cx, &ms, None);

    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    win.dispatch_in(cx, &pane, CardsNew);
    let created = cards.read_with(cx, |v, _| v.selection()[0].clone());
    assert_eq!(
        cards.read_with(cx, |v, _| v.cards().to_vec()),
        vec![f.a.clone(), created.clone(), f.b.clone(), folder.clone()]
    );
    let title_in = cards.read_with(cx, |v, _| v.title_input().cloned()).expect("inline rename on new card");
    win.with(cx, |w, cx| title_in.update(cx, |s, cx| s.set_value("Between", w, cx)));
    win.press(cx, "enter");
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&created).unwrap().title.clone()), "Between");
    assert!(cards.read_with(cx, |v, _| v.synopsis_input().is_some()));
    win.type_text(cx, "one");
    win.press(cx, "enter");
    win.type_text(cx, "two");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" });
    assert!(cards.read_with(cx, |v, _| v.synopsis_input().is_none()));
    project.read_with(cx, |p, _| {
        p.queue().flush(Duration::from_secs(5)).unwrap();
        assert_eq!(p.project().plain_file(&created, TextKind::Synopsis).read().unwrap(), "one\ntwo");
    });

    win.dispatch_in(cx, &pane, CardsTrash);
    assert!(project.read_with(cx, |p, _| p.project().in_trash(&created)));
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone(), folder.clone()]);
    assert!(win.ws.read_with(cx, |ws, cx| {
        ws.notices().read(cx).list().iter().any(|n| matches!(n.action, Some(NoticeAction::UndoTree(_))))
    }));

    win.dispatch(cx, CardsUndo);
    assert!(!project.read_with(cx, |p, _| p.project().in_trash(&created)));
    assert_eq!(
        cards.read_with(cx, |v, _| v.cards().to_vec()),
        vec![f.a.clone(), created.clone(), f.b.clone(), folder.clone()]
    );

    win.dispatch(cx, CardsRedo);
    assert!(project.read_with(cx, |p, _| p.project().in_trash(&created)));

    cards.update(cx, |v, cx| v.select_only(&folder, cx));
    win.dispatch_in(cx, &pane, CardsOpen);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    assert_eq!(pane.read_with(cx, |p, _| p.subject()), vec![folder]);
    let inner_cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert_eq!(inner_cards.read_with(cx, |v, _| v.cards().to_vec()), vec![inner.clone()]);

    inner_cards.update(cx, |v, cx| v.select_only(&inner, cx));
    win.dispatch_in(cx, &pane, CardsOpen);
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(inner));

    win.close(cx);
}

#[gpui::test]
fn cards_drag_reorder_nest_undo_and_multi_selection_guard(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::CardsUndo;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let research = project.read_with(cx, |p, _| p.project().manifest().research.clone());
    let c = win.add_item(cx, ItemKind::Text, "C", &ms);
    let note = win.add_item(cx, ItemKind::Text, "Note", &research);

    let pane = win.pane(cx, 0);
    let cards = win.show_cards(cx, &ms, None);

    cards.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&c), cx));
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![c.clone(), f.a.clone(), f.b.clone()]);

    cards.update(cx, |v, cx| v.drop_items(Some((&f.b, DropAt::After)), std::slice::from_ref(&c), cx));
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone(), c.clone()]);

    cards.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Into)), std::slice::from_ref(&f.b), cx));
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&f.a).to_vec()), vec![f.b.clone()]);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), c.clone()]);

    win.dispatch_in(cx, &pane, CardsUndo);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone(), c.clone()]);

    cards.update(cx, |v, cx| v.drop_items(None, std::slice::from_ref(&note), cx));
    assert_eq!(
        cards.read_with(cx, |v, _| v.cards().to_vec()),
        vec![f.a.clone(), f.b.clone(), c.clone(), note.clone()]
    );

    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.open_cards(vec![f.a.clone(), c.clone()], w, cx));
        frame(w, cx);
    });
    let multi = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert!(!multi.read_with(cx, |v, _| v.is_single_container()));
    multi.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&c), cx));
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&ms).to_vec()), vec![f.a, f.b, c, note]);

    win.close(cx);
}

#[gpui::test]
fn cards_open_in_other_pane_keeps_focus(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::CardsRight;

    let (f, win) = start(cx);
    let ms = win.manuscript(cx);

    let pane0 = win.pane(cx, 0);
    let cards = win.show_cards(cx, &ms, None);

    // Turning the toggle on shows the card already selected.
    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    pane0.update(cx, |p, cx| p.set_open_in_other(true, cx));
    win.redraw(cx);

    assert_eq!(win.panes(cx).len(), 2);
    let pane1 = win.pane(cx, 1);
    assert_eq!(pane1.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    assert_eq!(pane1.read_with(cx, |p, _| p.item().cloned()), Some(f.a.clone()));
    assert!(!pane1.read_with(cx, |p, _| p.open_in_other()));
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.active_pane().entity_id()), pane0.entity_id());
    assert!(win.with(cx, |w, cx| pane0.read(cx).pane_focused(w, cx)));

    win.dispatch(cx, CardsRight);
    win.redraw(cx);

    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.b.clone()]);
    assert_eq!(pane1.read_with(cx, |p, _| p.item().cloned()), Some(f.b));
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.active_pane().entity_id()), pane0.entity_id());
    assert!(win.with(cx, |w, cx| pane0.read(cx).pane_focused(w, cx)));

    win.close(cx);
}

#[gpui::test]
fn outline_open_switch_remembered_view_and_history(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{GoBack, GoForward, OutlineOpen, ToggleContinuous, ViewCards, ViewOutline};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let folder = win.add_item(cx, ItemKind::Folder, "Act 1", &ms);
    let scenes: Vec<_> = (0..30)
        .map(|i| {
            let title = format!("Scene {i}");
            project.update(cx, |p, cx| {
                p.command(cx, |pr| pr.create_item(ItemKind::Text, &title, Place::LastIn(ms.clone()))).unwrap()
            })
        })
        .collect();

    let pane = win.pane(cx, 0);
    let tree = win.ws.read_with(cx, |ws, _| ws.tree().clone());

    // From Editor on f.b, ViewOutline opens parent Manuscript in Outline with f.b selected.
    win.open_item(cx, &f.b);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    win.dispatch(cx, ViewOutline);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Outline));
    assert_eq!(pane.read_with(cx, |p, _| p.subject()), vec![ms.clone()]);
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![f.b.clone()]);

    win.dispatch(cx, ViewCards);
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.subject())), (Some(ViewKind::Cards), vec![ms.clone()]));
    win.dispatch(cx, ToggleContinuous);
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.subject())), (Some(ViewKind::Continuous), vec![ms.clone()]));
    win.dispatch(cx, ViewOutline);
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.subject())), (Some(ViewKind::Outline), vec![ms.clone()]));

    // Scroll and select a row, open it with Enter, then GoBack restores selection and scroll.
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    win.with(cx, |w, cx| {
        outline.update(cx, |v, cx| {
            v.restore_scroll(-240.0, cx);
            v.select_only(&scenes[15], cx);
        });
        frame(w, cx);
    });
    assert_eq!(outline.read_with(cx, |v, _| v.scroll_y()), -240.0);
    win.dispatch_in(cx, &pane, OutlineOpen);
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(scenes[15].clone()));

    win.dispatch(cx, GoBack);
    win.with(cx, frame);
    let back = pane.read_with(cx, |p, _| p.outline().cloned()).expect("back in outline");
    assert_eq!(back.read_with(cx, |v, _| v.selection()), vec![scenes[15].clone()]);
    assert_eq!(back.read_with(cx, |v, _| v.scroll_y()), -240.0);

    win.dispatch(cx, GoForward);
    cx.run_until_parked();
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));

    // TreeEvent::OpenOutline opens folder in Outline and remembers Outline as that container's view.
    win.with(cx, |w, cx| {
        tree.update(cx, |_, cx| cx.emit(TreeEvent::OpenOutline(vec![folder.clone()])));
        frame(w, cx);
    });
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.subject())), (Some(ViewKind::Outline), vec![folder.clone()]));
    win.open_item(cx, &f.a);
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Editor));
    win.open_item(cx, &folder);
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.subject())), (Some(ViewKind::Outline), vec![folder]));

    win.close(cx);
}

#[gpui::test]
fn outline_gives_a_large_goal_and_the_total_room_for_all_their_digits(cx: &mut TestAppContext) {
    use ruqoku_core::outline::OutlineColumn;

    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let huge = i64::MAX as usize;
    let outline = win.show_outline(cx, &ms);
    win.with(cx, |w, cx| outline.update(cx, |v, cx| v.set_column_width(OutlineColumn::Target, 64.0, w, cx)));
    win.settle(cx);
    let before = win.bounds_of(cx, "outline-tgt").size.width;
    win.project(cx).update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(&[f.a.clone(), f.b.clone()], MetaChange::TargetChars(huge))).unwrap();
    });
    win.settle(cx);
    let total = outline.read_with(cx, |v, _| v.totals().total_target);
    assert_eq!(total, 2 * huge as u128);
    assert!(win.bounds_of(cx, "outline-tgt").size.width > before);

    win.open_item(cx, &f.a);
    win.settle(cx);
    let goal = win.bounds_of(cx, "row-target");
    let empty_limit = win.bounds_of(cx, "row-target-max");
    assert!(goal.size.height > empty_limit.size.height, "Details gives the number its own line");
    win.close(cx);
}

#[gpui::test]
fn outline_expand_collapse_and_totals_invariant(cx: &mut TestAppContext) {
    use ruqoku_core::outline::OutlineTotals;
    use ruqoku_ui::actions::{OutlineCollapse, OutlineCollapseAll, OutlineExpand, OutlineExpandAll, SplitRight};

    let (_f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());

    let (ch1, s1, sub, s2) = project.update(cx, |m, cx| {
        let ch1 = m.command(cx, |p| p.create_item(ItemKind::Folder, "Ch1", Place::LastIn(ms.clone()))).unwrap();
        let s1 = m.command(cx, |p| p.create_item(ItemKind::Text, "S1", Place::LastIn(ch1.clone()))).unwrap();
        let sub = m.command(cx, |p| p.create_item(ItemKind::Folder, "Sub", Place::LastIn(ch1.clone()))).unwrap();
        let s2 = m.command(cx, |p| p.create_item(ItemKind::Text, "S2", Place::LastIn(sub.clone()))).unwrap();
        m.command(cx, |p| p.set_meta(&[ch1.clone()], MetaChange::Target(DocumentTarget::new(500, None)))).unwrap();
        m.command(cx, |p| p.set_meta(&[s1.clone()], MetaChange::Target(DocumentTarget::new(1000, None)))).unwrap();
        m.command(cx, |p| p.set_meta(&[s2.clone()], MetaChange::Target(DocumentTarget::new(2000, None)))).unwrap();
        m.project().save_text(&s1, notation::read_document("あいうえ"), Vec::new());
        m.project().save_text(&s2, notation::read_document("かきくけこさ"), Vec::new());
        m.project().save_text(&ch1, notation::read_document("たち"), Vec::new());
        (ch1, s1, sub, s2)
    });
    project.read_with(cx, |p, _| p.queue().flush(Duration::from_secs(5)).unwrap());
    // Fixture already has A (3 chars) and B (2 chars) in ms; total chars = 3 + 2 + 2 + 4 + 6 = 17, items = 6.
    let pane = win.pane(cx, 0);
    let outline = win.show_outline(cx, &ms);
    win.redraw(cx);

    let expected_totals = OutlineTotals { item_count: 6, total_chars: 17, total_target: 3500, ..Default::default() };
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 6);
    assert_eq!(outline.read_with(cx, |v, _| v.totals()), expected_totals);
    let ch1_row = outline.read_with(cx, |v, _| v.rows().iter().find(|r| r.id == ch1).cloned()).unwrap();
    assert_eq!((ch1_row.own_chars, ch1_row.total_chars), (2, 12));

    // Collapse ch1 via Left arrow: descendants hidden, footer totals identical.
    outline.update(cx, |v, cx| v.select_only(&ch1, cx));
    win.dispatch_in(cx, &pane, OutlineCollapse);
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 3);
    assert!(!outline.read_with(cx, |v, _| v.is_expanded(&ch1)));
    assert_eq!(outline.read_with(cx, |v, _| v.totals()), expected_totals);

    // Right arrow expands ch1; a second Right arrow moves to its first child s1.
    win.dispatch(cx, OutlineExpand);
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 6);
    assert!(outline.read_with(cx, |v, _| v.is_expanded(&ch1)));
    win.dispatch(cx, OutlineExpand);
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![s1.clone()]);

    // Left arrow on leaf moves selection to parent ch1.
    win.dispatch(cx, OutlineCollapse);
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![ch1.clone()]);

    win.dispatch(cx, OutlineCollapseAll);
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 3);
    assert!(!outline.read_with(cx, |v, _| v.is_expanded(&sub)));
    assert_eq!(outline.read_with(cx, |v, _| v.totals()), expected_totals);

    win.dispatch(cx, OutlineExpandAll);
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 6);
    assert!(outline.read_with(cx, |v, _| v.rows().iter().any(|r| r.id == s2)));
    assert_eq!(outline.read_with(cx, |v, _| v.totals()), expected_totals);

    // Opened on ch1, the footer counts ch1's own text and target as well as
    // its descendants', as Continuous does for the same subject.
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.open_outline(vec![ch1.clone()], w, cx));
        frame(w, cx);
    });
    win.redraw(cx);
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 3);
    assert_eq!(
        outline.read_with(cx, |v, _| v.totals()),
        OutlineTotals { item_count: 3, total_chars: 12, total_target: 3500, ..Default::default() }
    );

    // Typing into ch1's own text in another pane updates that footer.
    win.dispatch_in(cx, &pane, SplitRight);
    cx.run_until_parked();
    let other = win.pane(cx, 1);
    win.with(cx, |w, cx| {
        other.update(cx, |p, cx| {
            p.open(&ch1, w, cx);
            p.focus(w, cx);
        });
        frame(w, cx);
    });
    cx.run_until_parked();
    win.type_text(cx, "ら");
    win.redraw(cx);
    assert_eq!(outline.read_with(cx, |v, _| v.totals().total_chars), 13);

    win.close(cx);
}

#[gpui::test]
fn outline_column_config_persists_across_reopen(cx: &mut TestAppContext) {
    use ruqoku_core::outline::{OutlineColumn, OutlineConfig};
    use ruqoku_ui::actions::SplitRight;

    let (f, win) = start(cx);
    let ms = win.manuscript(cx);

    let pane0 = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane0.update(cx, |p, cx| {
            p.open_outline(vec![ms.clone()], w, cx);
            p.focus(w, cx);
        });
        w.dispatch_action(Box::new(SplitRight), cx);
        frame(w, cx);
    });
    let pane1 = win.pane(cx, 1);
    let outline0 = pane0.read_with(cx, |p, _| p.outline().cloned()).unwrap();

    win.with(cx, |w, cx| {
        outline0.update(cx, |v, cx| {
            v.toggle_column(OutlineColumn::Keywords, cx);
            v.toggle_column(OutlineColumn::Label, cx);
            v.set_column_width(OutlineColumn::Title, 360.0, w, cx);
            v.move_column(OutlineColumn::Status, OutlineColumn::Title, cx);
            v.set_show_synopsis(false, cx);
        });
    });
    cx.run_until_parked();
    let expected = outline0.read_with(cx, |v, _| v.config().clone());
    assert!(!expected.show_synopsis);
    assert_eq!(expected.columns[0].column, OutlineColumn::Status);
    assert_eq!(expected.columns[1].column, OutlineColumn::Title);
    assert_eq!(expected.columns[1].width, 360.0);
    assert!(expected.columns.iter().any(|c| c.column == OutlineColumn::Keywords && c.visible));
    assert!(!expected.columns.iter().any(|c| c.column == OutlineColumn::Label && c.visible));
    // Synced to the other pane too.
    assert_eq!(pane1.read_with(cx, |p, _| p.outline_config().clone()), expected);

    win.close(cx);

    // Reopen project: workspace.json restores Outline view and column configuration.
    let win2 = open(cx, &f.root);
    let pane2 = win2.pane(cx, 0);
    assert_eq!(pane2.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Outline));
    assert_eq!(pane2.read_with(cx, |p, _| p.outline_config().clone()), expected);
    let outline2 = pane2.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    assert_eq!(outline2.read_with(cx, |v, _| v.config().clone()), expected);

    outline2.update(cx, |v, cx| v.reset_columns(cx));
    cx.run_until_parked();
    assert_eq!(outline2.read_with(cx, |v, _| v.config().clone()), OutlineConfig::default());

    win2.close(cx);
}

#[gpui::test]
fn outline_sort_cycles_disables_drag_and_keeps_manuscript_order(cx: &mut TestAppContext) {
    use ruqoku_core::outline::{OutlineColumn, OutlineSort, SortDirection};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());

    let c = project.update(cx, |m, cx| {
        m.command(cx, |p| p.rename(&f.a, "Charlie")).unwrap();
        m.command(cx, |p| p.rename(&f.b, "Alpha")).unwrap();
        m.command(cx, |p| p.create_item(ItemKind::Text, "Bravo", Place::LastIn(ms.clone()))).unwrap()
    });

    let outline = win.show_outline(cx, &ms);

    let row_ids = |cx: &mut TestAppContext| {
        outline.read_with(cx, |v, _| v.rows().iter().map(|r| r.id.clone()).collect::<Vec<_>>())
    };
    let manuscript_order = vec![f.a.clone(), f.b.clone(), c.clone()];
    assert_eq!(row_ids(cx), manuscript_order);

    // 1st click: Ascending (Alpha, Bravo, Charlie), manuscript order untouched.
    outline.update(cx, |v, cx| v.cycle_sort(OutlineColumn::Title, cx));
    assert_eq!(
        outline.read_with(cx, |v, _| v.sort()),
        Some(OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Ascending })
    );
    assert_eq!(row_ids(cx), vec![f.b.clone(), c.clone(), f.a.clone()]);
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&ms).to_vec()), manuscript_order);

    // Drag reordering is rejected while sorted.
    outline.update(cx, |v, cx| v.drop_items(Some((&f.b, DropAt::Before)), std::slice::from_ref(&f.a), cx));
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&ms).to_vec()), manuscript_order);

    // 2nd click: Descending (Charlie, Bravo, Alpha).
    outline.update(cx, |v, cx| v.cycle_sort(OutlineColumn::Title, cx));
    assert_eq!(
        outline.read_with(cx, |v, _| v.sort()),
        Some(OutlineSort { column: OutlineColumn::Title, direction: SortDirection::Descending })
    );
    assert_eq!(row_ids(cx), vec![f.a.clone(), c.clone(), f.b.clone()]);

    // 3rd click: restores manuscript order.
    outline.update(cx, |v, cx| v.cycle_sort(OutlineColumn::Title, cx));
    assert_eq!(outline.read_with(cx, |v, _| v.sort()), None);
    assert_eq!(row_ids(cx), manuscript_order);

    win.close(cx);
}

#[gpui::test]
fn outline_batch_metadata_edits_and_single_undo(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::OutlineUndo;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let c = win.add_item(cx, ItemKind::Text, "C", &ms);
    let (lbl, st) = project.read_with(cx, |m, _| {
        let man = m.project().manifest();
        (man.labels[0].id.clone(), man.statuses[1].id.clone())
    });

    let pane = win.pane(cx, 0);
    let outline = win.show_outline(cx, &ms);

    outline.update(cx, |v, cx| {
        v.select_only(&f.a, cx);
        v.toggle_selected(&f.b, cx);
    });
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![f.a.clone(), f.b.clone()]);

    outline.update(cx, |v, cx| v.apply_meta(&f.a, MetaChange::Label(Some(lbl.clone())), cx));
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert_eq!(p.item(&f.a).unwrap().label.as_deref(), Some(lbl.as_str()));
        assert_eq!(p.item(&f.b).unwrap().label.as_deref(), Some(lbl.as_str()));
        assert_eq!(p.item(&c).unwrap().label, None);
    });
    win.dispatch_in(cx, &pane, OutlineUndo);
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert_eq!(p.item(&f.a).unwrap().label, None);
        assert_eq!(p.item(&f.b).unwrap().label, None);
    });

    outline.update(cx, |v, cx| {
        v.select_only(&f.a, cx);
        v.toggle_selected(&f.b, cx);
    });
    outline.update(cx, |v, cx| v.apply_meta(&f.b, MetaChange::Status(Some(st.clone())), cx));
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert_eq!(p.item(&f.a).unwrap().status.as_deref(), Some(st.as_str()));
        assert_eq!(p.item(&f.b).unwrap().status.as_deref(), Some(st.as_str()));
        assert_eq!(p.item(&c).unwrap().status, None);
    });

    outline.update(cx, |v, cx| v.apply_meta(&f.a, MetaChange::IncludeInExport(false), cx));
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert!(!p.item(&f.a).unwrap().include_in_export);
        assert!(!p.item(&f.b).unwrap().include_in_export);
        assert!(p.item(&c).unwrap().include_in_export);
    });

    win.with(cx, |w, cx| {
        outline.update(cx, |v, cx| v.start_target_edit(&f.a, w, cx));
        frame(w, cx);
    });
    let tgt_in = outline.read_with(cx, |v, _| v.target_input().cloned()).expect("target input active");
    win.commit(cx, &tgt_in, "2500");
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert_eq!(p.item(&f.a).unwrap().target, DocumentTarget::new(2500, None));
        assert_eq!(p.item(&f.b).unwrap().target, DocumentTarget::new(2500, None));
        assert_eq!(p.item(&c).unwrap().target, None);
    });

    outline.update(cx, |v, cx| {
        v.select_only(&f.a, cx);
        v.toggle_selected(&f.b, cx);
    });
    win.with(cx, |w, cx| {
        outline.update(cx, |v, cx| v.start_keywords_edit(&f.a, w, cx));
        frame(w, cx);
    });
    let kw_in = outline.read_with(cx, |v, _| v.keywords_input().cloned()).expect("keywords input active");
    win.commit(cx, &kw_in, "Hero");
    let kw_id = project
        .read_with(cx, |m, _| m.project().manifest().value_named(ValueKind::Keyword, "Hero").map(str::to_string))
        .expect("keyword created");
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert!(p.item(&f.a).unwrap().keywords.contains(&kw_id));
        assert!(p.item(&f.b).unwrap().keywords.contains(&kw_id));
        assert!(!p.item(&c).unwrap().keywords.contains(&kw_id));
    });
    outline.update(cx, |v, cx| v.toggle_keyword_in_editor(&kw_id, cx));
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert!(!p.item(&f.a).unwrap().keywords.contains(&kw_id));
        assert!(!p.item(&f.b).unwrap().keywords.contains(&kw_id));
    });
    win.with(cx, |w, cx| {
        outline.update(cx, |v, cx| v.cancel_edit(w, cx));
        pane.update(cx, |p, cx| p.focus(w, cx));
        w.dispatch_action(Box::new(OutlineUndo), cx);
        frame(w, cx);
    });
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert!(p.item(&f.a).unwrap().keywords.contains(&kw_id));
        assert!(p.item(&f.b).unwrap().keywords.contains(&kw_id));
    });

    win.close(cx);
}

#[gpui::test]
fn outline_edits_the_entire_synopsis_of_one_row_even_in_a_selection(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let raw = format!("{}\n第二行", "あ".repeat(180));
    project.update(cx, |p, cx| p.save_plain(&f.a, TextKind::Synopsis, &raw, cx));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms], w, cx)));
    win.settle(cx);
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    outline.update(cx, |v, cx| {
        v.select_only(&f.b, cx);
        v.toggle_selected(&f.a, cx);
    });
    win.click_on(cx, "outline-synopsis");
    assert!(win.shown(cx, "outline-synopsis-editor"));
    win.press(cx, "down up");
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![f.a.clone()]);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-down enter" } else { "ctrl-end enter" });
    win.type_text(cx, "fin");
    win.settle(cx);
    let inspector = win.ws.read_with(cx, |ws, cx| ws.inspector().read(cx).synopsis_input().clone());
    assert_eq!(inspector.read_with(cx, |s, _| s.value().to_string()), format!("{raw}\nfin"));
    assert!(win.shown(cx, "outline-synopsis-editor"), "the inspector updates before closing the editor");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" });
    assert!(!win.shown(cx, "outline-synopsis-editor"));
    win.press(cx, "down shift-f2");
    assert!(win.shown(cx, "outline-synopsis-editor"), "an empty row can start a synopsis");
    win.type_text(cx, "駅で会う");
    win.flush(cx);
    assert_eq!(
        project.read_with(cx, |m, _| m.project().plain_file(&f.b, TextKind::Synopsis).read().unwrap()),
        "駅で会う",
        "typing saves without a commit key"
    );
    win.press(cx, "escape");
    assert!(!win.shown(cx, "outline-synopsis-editor"));
    project.read_with(cx, |m, _| {
        m.queue().flush(Duration::from_secs(5)).unwrap();
        assert_eq!(m.project().plain_file(&f.a, TextKind::Synopsis).read().unwrap(), format!("{raw}\nfin"));
        assert_eq!(m.project().plain_file(&f.b, TextKind::Synopsis).read().unwrap(), "駅で会う");
    });
    win.close(cx);
}

#[gpui::test]
fn outline_and_cards_follow_external_synopses_until_typing_starts(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    project.update(cx, |p, cx| p.save_plain(&f.a, TextKind::Synopsis, "初稿", cx));
    win.flush(cx);
    let path = attachments(&f, &f.a).join(TextKind::Synopsis.file_name());
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms.clone()], w, cx)));
    win.settle(cx);
    win.click_on(cx, "outline-synopsis");
    fs::write(&path, "第二稿").unwrap();
    win.rescan_files(cx, [path.clone()]);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" });
    win.type_text(cx, "続き");
    win.press(cx, "escape");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "第二稿続き");

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_cards(vec![ms], w, cx)));
    win.settle(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    win.with(cx, |w, cx| cards.update(cx, |v, cx| v.start_synopsis_edit(&f.a, w, cx)));
    win.settle(cx);
    let input = cards.read_with(cx, |v, _| v.synopsis_input().cloned()).unwrap();
    win.away_and_back(cx);
    fs::write(&path, "第三稿").unwrap();
    win.rescan_files(cx, [path.clone()]);
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "第三稿");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" });
    win.type_text(cx, "手元");
    win.away_and_back(cx);
    fs::write(&path, "別の版").unwrap();
    win.rescan_files(cx, [path.clone()]);
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "第三稿手元");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" });
    flush(cx, &win);
    assert_eq!(fs::read_to_string(&path).unwrap(), "別の版");
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [path.clone()]);
    win.ws(cx, |ws, w, cx| ws.open_compare(path.clone(), w, cx));
    win.click_on(cx, "compare-mine");
    win.flush(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "第三稿手元");
    assert_eq!(fs::read_to_string(f.root.join(".ruqoku/originals/synopsis.txt")).unwrap(), "別の版");
    win.close(cx);
}

#[gpui::test]
fn cards_refuse_an_unreadable_synopsis(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let path = attachments(&f, &f.a).join(TextKind::Synopsis.file_name());
    fs::create_dir_all(&path).unwrap();
    let win = open(cx, &f.root);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_cards(vec![ms], w, cx)));
    win.settle(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    win.with(cx, |w, cx| cards.update(cx, |v, cx| v.start_synopsis_edit(&f.a, w, cx)));
    assert!(cards.read_with(cx, |v, _| v.synopsis_input().is_none()));
    win.close(cx);
    assert!(path.is_dir());
}

#[gpui::test]
fn outline_autosave_keeps_a_filtered_synopsis_open_until_escape(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let project = win.project(cx);
    project.update(cx, |m, cx| m.save_plain(&f.a, TextKind::Synopsis, "雨上がり", cx));
    let outline = win.show_outline(cx, &ms);
    win.settle(cx);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" });
    win.type_text(cx, "雨");
    win.press(cx, "enter");
    win.click_on(cx, "outline-synopsis");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    win.type_text(cx, "晴れ");
    win.settle(cx);
    assert!(win.shown(cx, "outline-synopsis-editor"));
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 1);
    win.press(cx, "escape");
    win.settle(cx);
    assert!(outline.read_with(cx, |v, _| v.rows().is_empty()));
    assert!(win.shown(cx, "board-filter"));
    win.flush(cx);
    assert_eq!(project.read_with(cx, |m, _| m.project().plain_file(&f.a, TextKind::Synopsis).read().unwrap()), "晴れ");
    win.close(cx);
}

#[gpui::test]
fn outline_arrows_commit_the_same_column_and_skip_rows_without_targets(cx: &mut TestAppContext) {
    use ruqoku_core::outline::OutlineColumn;

    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(1520.0), px(820.0)));
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let last = project.update(cx, |m, cx| {
        m.command(cx, |p| {
            p.set_meta(std::slice::from_ref(&f.a), MetaChange::TargetChars(100))?;
            p.create_item(ItemKind::Text, "C", Place::LastIn(ms.clone()))
        }).unwrap()
    });
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms], w, cx)));
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    outline.update(cx, |v, cx| v.toggle_column(OutlineColumn::UpperLimit, cx));
    win.settle(cx);
    win.click_on(cx, "outline-limit");
    win.type_text(cx, "500");
    project.update(cx, |m, cx| m.command(cx, |p| {
        p.set_meta(std::slice::from_ref(&last), MetaChange::TargetChars(200))
    }).unwrap());
    win.press(cx, "down");
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![last.clone()]);
    win.type_text(cx, "700");
    win.press(cx, "up escape");
    project.read_with(cx, |m, _| {
        assert_eq!(m.project().item(&f.a).unwrap().target, DocumentTarget::new(100, Some(500)));
        assert_eq!(m.project().item(&f.b).unwrap().target, None);
        assert_eq!(m.project().item(&last).unwrap().target, DocumentTarget::new(200, Some(700)));
    });
    outline.update(cx, |v, cx| v.cycle_sort(OutlineColumn::Title, cx));
    win.press(cx, "f2");
    win.type_text(cx, "z");
    win.press(cx, "down");
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![f.b.clone()], "the next row before re-sorting");
    win.type_text(cx, "y");
    win.press(cx, "enter");
    project.read_with(cx, |m, _| {
        assert_eq!(m.project().item(&f.a).unwrap().title, "z");
        assert_eq!(m.project().item(&f.b).unwrap().title, "y");
    });
    win.close(cx);
}

#[gpui::test]
fn outline_batch_edit_applies_only_when_changed_or_entered(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::OutlineUndo;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let (ta, tb) = (DocumentTarget::new(1000, Some(5000)), DocumentTarget::new(2000, Some(3000)));
    project.update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), MetaChange::Target(ta))).unwrap();
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.b), MetaChange::Target(tb))).unwrap();
    });
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.open_outline(vec![ms.clone()], w, cx));
        frame(w, cx);
    });
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    outline.update(cx, |v, cx| {
        v.select_only(&f.a, cx);
        v.toggle_selected(&f.b, cx);
    });
    let item = |cx: &mut TestAppContext, id: &ItemId| {
        project.read_with(cx, |m, _| m.project().item(id).map(|it| (it.title.clone(), it.target)).unwrap())
    };

    // Opening the title and target editors on rows that differ, then
    // clicking away, keeps each row's own value.
    win.with(cx, |w, cx| outline.update(cx, |v, cx| v.start_title_edit(&f.a, w, cx)));
    win.with(cx, frame);
    win.focus_pane(cx, 0);
    cx.run_until_parked();
    assert!(outline.read_with(cx, |v, _| v.title_input().is_none()), "leaving the input closes the editor");
    win.with(cx, |w, cx| outline.update(cx, |v, cx| v.start_target_edit(&f.a, w, cx)));
    win.with(cx, frame);
    win.focus_pane(cx, 0);
    cx.run_until_parked();
    assert!(outline.read_with(cx, |v, _| v.target_input().is_none()), "leaving the input closes the editor");
    assert_eq!(item(cx, &f.a), ("A".to_string(), ta));
    assert_eq!(item(cx, &f.b), ("B".to_string(), tb));

    for title in [true, false] {
        win.with(cx, |w, cx| {
            outline.update(cx, |v, cx| {
                if title {
                    v.start_title_edit(&f.a, w, cx);
                } else {
                    v.start_target_edit(&f.a, w, cx);
                }
            })
        });
        win.with(cx, frame);
        win.away_and_back(cx);
        assert!(outline.read_with(cx, |v, _| v.title_input().is_some() || v.target_input().is_some()));
        win.press(cx, if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" });
        assert_eq!(item(cx, &f.b), ("B".to_string(), tb));
        assert!(outline.read_with(cx, |v, _| v.title_input().is_none() && v.target_input().is_none()));
    }

    win.with(cx, |w, cx| outline.update(cx, |v, cx| v.start_title_edit(&f.a, w, cx)));
    win.with(cx, frame);
    let title = outline.read_with(cx, |v, _| v.title_input().unwrap().clone());
    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.b, "Later")).unwrap());
    win.commit(cx, &title, "All");
    assert_eq!(item(cx, &f.a).0, "A");
    assert_eq!(item(cx, &f.b).0, "Later");

    // Enter applies the anchor's value as it stands to every selected row.
    win.with(cx, |w, cx| outline.update(cx, |v, cx| v.start_title_edit(&f.a, w, cx)));
    win.with(cx, frame);
    win.press(cx, "enter");
    assert_eq!(item(cx, &f.b).0, "A");

    // A typed target goes to both rows, and each keeps its upper limit.
    win.with(cx, |w, cx| outline.update(cx, |v, cx| v.start_target_edit(&f.b, w, cx)));
    win.with(cx, frame);
    let input = outline.read_with(cx, |v, _| v.target_input().cloned()).expect("target input");
    win.commit(cx, &input, "2500");
    assert_eq!(item(cx, &f.a).1, DocumentTarget::new(2500, Some(5000)));
    assert_eq!(item(cx, &f.b).1, DocumentTarget::new(2500, Some(3000)));

    win.dispatch_in(cx, &pane, OutlineUndo);
    assert_eq!((item(cx, &f.a).1, item(cx, &f.b).1), (ta, tb), "one undo restores both");

    win.close(cx);
}

#[gpui::test]
fn outline_scrolls_rows_only_up_and_down_and_reveals_a_renamed_row(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollEvent};
    use ruqoku_ui::actions::OutlineRename;

    let (_f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let last = project.update(cx, |m, cx| {
        let mut last = None;
        for i in 0..40 {
            let title = format!("Scene {i}");
            last = Some(m.command(cx, |p| p.create_item(ItemKind::Text, &title, Place::LastIn(ms.clone()))).unwrap());
        }
        last.unwrap()
    });
    let pane = win.pane(cx, 0);
    let outline = win.show_outline(cx, &ms);
    let wheel = |cx: &mut TestAppContext, x: f32, y: f32| {
        win.with(cx, |w, cx| {
            let ev = ScrollEvent {
                position: point(px(700.0), px(400.0)),
                delta: ScrollDelta::Pixels(point(px(x), px(y))),
                ..ScrollEvent::default()
            };
            w.dispatch_event(ev.to_platform_input(), cx);
            frame(w, cx);
        });
    };

    // A sideways swipe leaves the rows where they are; an upward one scrolls them.
    wheel(cx, -120.0, 0.0);
    assert_eq!(outline.read_with(cx, |v, _| v.scroll_y()), 0.0);
    wheel(cx, 0.0, -120.0);
    assert!(outline.read_with(cx, |v, _| v.scroll_y()) < 0.0);

    // F2 on a selected row scrolled out of view brings it back with its title input.
    win.with(cx, |w, cx| {
        outline.update(cx, |v, cx| {
            v.restore_scroll(0.0, cx);
            v.select_only(&last, cx);
        });
        frame(w, cx);
    });
    assert_eq!(outline.read_with(cx, |v, _| v.scroll_y()), 0.0);
    win.dispatch_in(cx, &pane, OutlineRename);
    win.with(cx, frame);
    assert!(outline.read_with(cx, |v, _| v.title_input().is_some()));
    assert!(outline.read_with(cx, |v, _| v.scroll_y()) < 0.0, "the renamed row is scrolled into view");

    win.close(cx);
}

#[gpui::test]
fn outline_drag_reorder_reparent_trash_and_undo(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{OutlineRedo, OutlineTrash, OutlineUndo};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let (c, ch) = project.update(cx, |m, cx| {
        let c = m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(ms.clone()))).unwrap();
        let ch = m.command(cx, |p| p.create_item(ItemKind::Folder, "Ch", Place::LastIn(ms.clone()))).unwrap();
        (c, ch)
    });

    let pane = win.pane(cx, 0);
    let outline = win.show_outline(cx, &ms);

    outline.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&c), cx));
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&ms).to_vec()), vec![c.clone(), f.a.clone(), f.b.clone(), ch.clone()]);

    outline.update(cx, |v, cx| v.drop_items(Some((&ch, DropAt::Into)), std::slice::from_ref(&f.b), cx));
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&ch).to_vec()), vec![f.b.clone()]);
    let b_row = outline.read_with(cx, |v, _| v.rows().iter().find(|r| r.id == f.b).cloned()).unwrap();
    assert_eq!(b_row.depth, 1);

    win.dispatch_in(cx, &pane, OutlineUndo);
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&ms).to_vec()), vec![c.clone(), f.a.clone(), f.b.clone(), ch.clone()]);

    outline.update(cx, |v, cx| v.drop_items(None, std::slice::from_ref(&c), cx));
    assert_eq!(project.read_with(cx, |p, _| p.project().children(&ms).to_vec()), vec![f.a.clone(), f.b.clone(), ch.clone(), c.clone()]);

    outline.update(cx, |v, cx| v.select_only(&c, cx));
    win.dispatch_in(cx, &pane, OutlineTrash);
    assert!(project.read_with(cx, |p, _| p.project().in_trash(&c)));
    assert!(win.ws.read_with(cx, |ws, cx| {
        ws.notices().read(cx).list().iter().any(|n| matches!(n.action, Some(NoticeAction::UndoTree(_))))
    }));
    win.dispatch(cx, OutlineUndo);
    assert!(!project.read_with(cx, |p, _| p.project().in_trash(&c)));
    win.dispatch(cx, OutlineRedo);
    assert!(project.read_with(cx, |p, _| p.project().in_trash(&c)));

    win.close(cx);
}

#[gpui::test]
fn outline_keyboard_rename_open_and_open_in_other_pane(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{OutlineDown, OutlineOpen, OutlineRename};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let (ch, inner) = project.update(cx, |m, cx| {
        let ch = m.command(cx, |p| p.create_item(ItemKind::Folder, "Act 2", Place::LastIn(ms.clone()))).unwrap();
        let inner = m.command(cx, |p| p.create_item(ItemKind::Text, "Inner", Place::LastIn(ch.clone()))).unwrap();
        (ch, inner)
    });

    let pane0 = win.pane(cx, 0);
    let outline = win.show_outline(cx, &ms);

    // F2 edits title inline.
    outline.update(cx, |v, cx| v.select_only(&f.a, cx));
    win.dispatch_in(cx, &pane0, OutlineRename);
    let title_in = outline.read_with(cx, |v, _| v.title_input().cloned()).expect("title input active");
    win.commit(cx, &title_in, "Renamed A");
    assert_eq!(project.read_with(cx, |p, _| p.project().item(&f.a).unwrap().title.clone()), "Renamed A");

    // Turning on open_in_other shows selected row in another pane while keeping focus.
    pane0.update(cx, |p, cx| p.set_open_in_other(true, cx));
    win.redraw(cx);
    assert_eq!(win.panes(cx).len(), 2);
    let pane1 = win.pane(cx, 1);
    assert_eq!(pane1.read_with(cx, |p, _| (p.view_kind(), p.item().cloned())), (Some(ViewKind::Editor), Some(f.a.clone())));
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.active_pane().entity_id()), pane0.entity_id());
    assert!(win.with(cx, |w, cx| pane0.read(cx).pane_focused(w, cx)));

    // Moving selection updates the other pane without taking focus.
    win.dispatch(cx, OutlineDown);
    win.redraw(cx);
    assert_eq!(outline.read_with(cx, |v, _| v.selection()), vec![f.b.clone()]);
    assert_eq!(pane1.read_with(cx, |p, _| p.item().cloned()), Some(f.b.clone()));
    assert!(win.with(cx, |w, cx| pane0.read(cx).pane_focused(w, cx)));

    // Enter with "open in other pane" on opens in the other pane and keeps pane0 in Outline.
    win.dispatch(cx, OutlineOpen);
    cx.run_until_parked();
    assert_eq!(pane0.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Outline));
    assert_eq!(pane1.read_with(cx, |p, _| p.item().cloned()), Some(f.b));
    assert!(win.with(cx, |w, cx| pane0.read(cx).pane_focused(w, cx)));

    // Turning off "open in other pane": Enter on folder drills into it in Outline; Enter on leaf opens in Editor.
    pane0.update(cx, |p, cx| p.set_open_in_other(false, cx));
    outline.update(cx, |v, cx| v.select_only(&ch, cx));
    win.dispatch_in(cx, &pane0, OutlineOpen);
    assert_eq!(pane0.read_with(cx, |p, _| (p.view_kind(), p.subject())), (Some(ViewKind::Outline), vec![ch]));
    let inner_ol = pane0.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    inner_ol.update(cx, |v, cx| v.select_only(&inner, cx));
    win.dispatch_in(cx, &pane0, OutlineOpen);
    cx.run_until_parked();
    assert_eq!(pane0.read_with(cx, |p, _| (p.view_kind(), p.item().cloned())), (Some(ViewKind::Editor), Some(inner)));

    win.close(cx);
}

impl Win {
    fn text_box(&self, cx: &mut TestAppContext, i: usize, text: &str) -> Bounds<gpui_kit::Pixels> {
        use gpui_kit::EntityInputHandler;
        let editor = self.pane(cx, i).read_with(cx, |p, _| p.editor().cloned()).expect("an editor");
        let para = editor.read_with(cx, |e, cx| e.source(0).read(cx).doc().para(0).text.clone());
        let at = para.find(text).unwrap_or_else(|| panic!("no {text} in {para}"));
        let start = para[..at].encode_utf16().count();
        let range = start..start + text.encode_utf16().count();
        let b = self.with(cx, |w, cx| editor.update(cx, |e, cx| e.bounds_for_range(range, Bounds::default(), w, cx)));
        b.expect("the text's bounds")
    }

    fn on_text(&self, cx: &mut TestAppContext, i: usize, text: &str) -> gpui_kit::Point<gpui_kit::Pixels> {
        self.text_box(cx, i, text).center()
    }

    fn point_on(&self, cx: &mut TestAppContext, text: &str) {
        let p = self.on_text(cx, 0, text);
        self.point_at(cx, p.x.as_f32(), p.y.as_f32());
    }

    fn a11y(&self, cx: &mut TestAppContext) -> String {
        self.with(cx, frame);
        self.with(cx, |w, _| w.debug_a11y_tree_json()).expect("a tree")
    }
}

fn start_with_cast(cx: &mut TestAppContext, text: &str) -> (Fixture, Vec<ItemId>, Win) {
    let f = fixture_with(cx, text, "四五");
    let pages = card_cast(&f);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    (f, pages, win)
}

fn card_cast(f: &Fixture) -> Vec<ItemId> {
    use ruqoku_core::project::{Alias, CustomFieldType, CustomNumber, CustomValue, PageNames};
    let (_, pages) = name_pages(f, &["東京", "広田", "先生"]);
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let tokyo = std::slice::from_ref(&pages[0]);
    let alias = |text: &str| vec![Alias { text: text.into(), ..Alias::default() }];
    let names = PageNames { reading: Some("とうきょう".into()), aliases: alias("トウキョウ"), ..PageNames::default() };
    p.set_meta(tokyo, MetaChange::Names(names)).unwrap();
    let names = PageNames { aliases: alias("先生"), ..PageNames::default() };
    p.set_meta(std::slice::from_ref(&pages[1]), MetaChange::Names(names)).unwrap();
    let field = p.add_custom_field("人口", CustomFieldType::Number).unwrap();
    let value = Some(CustomValue::Number(CustomNumber::new(14_000_000.0).unwrap()));
    p.set_meta(tokyo, MetaChange::Custom { field, value }).unwrap();
    p.set_meta(tokyo, MetaChange::Label(Some("lbl-05".into()))).unwrap();
    p.save_plain(&pages[0], TextKind::Synopsis, "日本の首都。");
    p.save_plain(&pages[2], TextKind::Synopsis, "担任の先生。");
    p.save_text(&pages[1], notation::read_document("広田は数学を教えている。\n二段落目。"), Vec::new());
    p.queue().flush(Duration::from_secs(5)).unwrap();
    pages
}

#[gpui::test]
fn resting_on_a_name_shows_its_card_beside_it(cx: &mut TestAppContext) {
    let (_f, _, win) = start_with_cast(cx, "東京から先生が来た");
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).expect("an editor");
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        win.with(cx, |w, cx| {
            editor.update(cx, |e, cx| e.set_mode(mode, cx));
            frame(w, cx);
        });
        let caret = win.caret(cx, 0);
        let name = win.text_box(cx, 0, "東京");
        win.point_on(cx, "東京");
        assert!(!win.shown(cx, "name-card"), "{mode:?}: not at once");
        win.wait(cx, 600);
        let card = win.bounds_of(cx, "name-card");
        let tree = win.a11y(cx);
        for said in ["About 東京", "とうきょう", "Aliases: トウキョウ", "Blue", "人口: 14,000,000", "日本の首都。"] {
            assert!(tree.contains(said), "{mode:?}: the card says {said}");
        }
        let clear = match mode {
            WritingMode::Horizontal => card.top() >= name.bottom(),
            WritingMode::Vertical => card.right() <= name.left(),
        };
        assert!(clear, "{mode:?}: the card {card:?} stands beside the name {name:?}, not over it");
        let window = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(820.0)));
        assert!(window.contains(&card.origin) && window.contains(&card.bottom_right()), "{mode:?}: {card:?}");
        assert_eq!(win.caret(cx, 0), caret, "{mode:?}: the caret stays");
        assert!(win.editor_focused(cx, 0), "{mode:?}: the editor keeps the focus");

        win.point_on(cx, "から");
        win.wait(cx, 600);
        assert!(!win.shown(cx, "name-card"), "{mode:?}: gone once the pointer has left it");
        assert!(!win.a11y(cx).contains("日本の首都。"));
    }
    win.close(cx);
}

#[gpui::test]
fn the_card_stays_while_the_pointer_crosses_into_it(cx: &mut TestAppContext) {
    let long: Vec<String> =
        std::iter::once("東京から先生が来た".to_string()).chain((0..200).map(|i| format!("{i}行目。"))).collect();
    let (_f, _, win) = start_with_cast(cx, &long.join("\n"));
    let show = |cx: &mut TestAppContext| {
        win.point_on(cx, "東京");
        win.wait(cx, 600);
        assert!(win.shown(cx, "name-card"));
    };
    show(cx);
    let card = win.bounds_of(cx, "name-card").center();
    win.point_at(cx, card.x.as_f32(), card.y.as_f32());
    win.wait(cx, 600);
    assert!(win.shown(cx, "name-card"), "the pointer moved from the name into the card");
    win.point_on(cx, "東京");
    win.wait(cx, 600);
    assert!(win.shown(cx, "name-card"), "and back");
    win.point_on(cx, "が来た");
    win.wait(cx, 600);
    assert!(!win.shown(cx, "name-card"), "off both");

    show(cx);
    let (at, card) = (win.on_text(cx, 0, "東京"), win.bounds_of(cx, "name-card"));
    wheel(cx, &win, (at.x.as_f32(), card.bottom().as_f32() + 20.0));
    assert!(!win.shown(cx, "name-card"), "scrolling closes it");

    win.point_on(cx, "から");
    win.wait(cx, 600);
    show(cx);
    win.type_text(cx, "x");
    assert!(!win.shown(cx, "name-card"), "a key closes it");
    let doc = win.doc(cx, 0);
    assert!(text(cx, &doc).starts_with("x東京"), "and goes on to the text at the caret");
    win.close(cx);
}

#[gpui::test]
fn a_card_closed_by_a_key_comes_back_once_the_pointer_moves_on_the_name(cx: &mut TestAppContext) {
    let (_f, _, win) = start_with_cast(cx, "東京から先生が来た");
    let at = win.on_text(cx, 0, "東京");
    win.point_at(cx, at.x.as_f32(), at.y.as_f32());
    win.wait(cx, 600);
    assert!(win.shown(cx, "name-card"));

    win.press(cx, "escape");
    assert!(!win.shown(cx, "name-card"), "Esc closes it");
    win.point_at(cx, at.x.as_f32(), at.y.as_f32());
    win.wait(cx, 600);
    assert!(!win.shown(cx, "name-card"), "a pointer left where it was shows nothing");

    win.point_at(cx, at.x.as_f32() + 1.0, at.y.as_f32());
    win.wait(cx, 600);
    assert!(win.shown(cx, "name-card"), "a move within the name brings it back");
    win.close(cx);
}

#[gpui::test]
fn a_name_two_pages_claim_shows_both_and_each_title_opens_its_page(cx: &mut TestAppContext) {
    let (f, pages, win) = start_with_cast(cx, "東京から先生が来た");
    win.press(cx, "end");
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.point_on(cx, "先生");
    win.wait(cx, 600);
    let tree = win.a11y(cx);
    assert!(tree.contains("担任の先生。"), "the page titled so, with its synopsis");
    assert!(tree.contains("広田は数学を教えている。"), "the page with the alias, by the start of its text");
    let (first, second) = (win.bounds_of(cx, "name-card-open-0"), win.bounds_of(cx, "name-card-open-1"));
    assert!(first.top() < second.top());

    win.click_at(cx, first.center().x.as_f32(), first.center().y.as_f32());
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(pages[2].clone())], "the page titled 先生 comes first");
    assert!(!win.shown(cx, "name-card"));
    assert_eq!(win.caret(cx, 0), (0, 27), "the caret stays");
    assert!(win.editor_focused(cx, 0), "and the editor keeps the focus");
    win.close(cx);
}

#[gpui::test]
fn a_command_shows_the_card_for_the_name_at_the_caret(cx: &mut TestAppContext) {
    let (_f, _, win) = start_with_cast(cx, "東京から先生が来た");
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let (pane, doc) = (win.pane(cx, 0), win.doc(cx, 0));
    let editor = pane.read_with(cx, |p, _| p.editor().cloned()).expect("an editor");
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        win.with(cx, |w, cx| {
            editor.update(cx, |e, cx| e.set_mode(mode, cx));
            frame(w, cx);
        });
        win.press(cx, if mode == WritingMode::Horizontal { "home right" } else { "home down" });
        win.press(cx, "ctrl-i");
        assert!(win.shown(cx, "name-card"), "{mode:?}: at once");
        let (card, name) = (win.bounds_of(cx, "name-card"), win.text_box(cx, 0, "東京"));
        let at_caret = match mode {
            WritingMode::Horizontal => card.top() >= name.bottom() && (card.left() - name.center().x).abs() < px(2.0),
            WritingMode::Vertical => card.right() <= name.left() && (card.top() - name.center().y).abs() < px(2.0),
        };
        assert!(at_caret, "{mode:?}: the card {card:?} stands beside the line at the caret, in {name:?}");
        let tree = win.a11y(cx);
        assert!(tree.contains("日本の首都。"), "{mode:?}: a screen reader finds what the card says");
        win.point_on(cx, "が来た");
        win.wait(cx, 600);
        assert!(win.shown(cx, "name-card"), "{mode:?}: the pointer leaves it be");

        win.press(cx, "ctrl-f");
        win.focus_pane(cx, 0);
        win.press(cx, "ctrl-i");
        win.press(cx, "escape");
        assert!(!win.shown(cx, "name-card"), "{mode:?}: Escape closes it");
        assert!(pane.read_with(cx, |p, _| p.find_open()), "{mode:?}: and nothing else");
        win.press(cx, "escape");
        win.type_text(cx, "x");
        assert_eq!(text(cx, &doc), "東x京から先生が来た", "{mode:?}: typing goes on at the caret");
        win.press(cx, "backspace");
    }
    win.close(cx);
}

#[gpui::test]
fn a_command_opens_the_page_of_the_name_at_the_caret(cx: &mut TestAppContext) {
    let (f, pages, win) = start_with_cast(cx, "東京から先生が来た");
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.underline_names = false));
    win.with(cx, frame);
    let hint = Lang::En.t("name_card.none_at_caret");

    win.press(cx, "home right right right");
    win.press(cx, "ctrl-i");
    win.press(cx, "ctrl-enter");
    assert!(!win.shown(cx, "name-card"));
    assert_eq!(win.items(cx).len(), 1);
    assert_eq!(win.notice_texts(cx).iter().filter(|t| **t == hint).count(), 1, "no name at the caret");

    win.press(cx, "right right");
    win.press(cx, "ctrl-i");
    assert!(win.shown(cx, "name-card"), "with the underlines hidden, the command still shows the card");
    win.press(cx, "escape");
    win.press(cx, "ctrl-enter");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(pages[2].clone())], "and opens the page titled 先生");
    assert_eq!(win.caret(cx, 0), (0, 15), "the caret stays");
    win.close(cx);
}

#[gpui::test]
fn with_the_underlines_hidden_the_pointer_shows_no_card(cx: &mut TestAppContext) {
    let (_f, _, win) = start_with_cast(cx, "東京から先生が来た");
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.underline_names = false));
    win.with(cx, frame);
    win.point_on(cx, "東京");
    win.wait(cx, 600);
    assert!(!win.shown(cx, "name-card"));
    let spot = win.on_text(cx, 0, "東京");
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    win.click_at_with(cx, spot.x.as_f32(), spot.y.as_f32(), secondary);
    assert_eq!(win.items(cx).len(), 1, "nor does a Ctrl+click open the page");
    win.close(cx);
}

#[gpui::test]
fn a_ctrl_click_on_a_name_opens_its_page_in_the_other_pane(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "東京から来た", "四五");
    let (_, pages) = name_pages(&f, &["東京"]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    let spot = win.on_text(cx, 0, "東京");
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    win.click_at_with(cx, spot.x.as_f32(), spot.y.as_f32(), secondary);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(pages[0].clone())]);
    assert_eq!(win.caret(cx, 0), (0, 18), "the caret stays where it was");

    win.click_at(cx, spot.x.as_f32(), spot.y.as_f32());
    assert_eq!(win.items(cx).len(), 2, "a plain click opens nothing");
    assert!(win.caret(cx, 0).1 <= 6, "it places the caret in the name");
    win.close(cx);
}

impl Win {
    fn shown(&self, cx: &mut TestAppContext, selector: &'static str) -> bool {
        gpui_kit::VisualTestContext::from_window(self.window, cx).debug_bounds(selector).is_some()
    }

    fn in_focus_mode(&self, cx: &mut TestAppContext) -> bool {
        self.ws.read_with(cx, |ws, _| ws.in_focus_mode())
    }

    fn fullscreen(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |w, _| w.is_fullscreen())
    }

    fn selection(&self, cx: &mut TestAppContext, i: usize) -> ViewSelection {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| p.selection(cx).expect("a document"))
    }

    fn has_look(&self, cx: &mut TestAppContext, i: usize) -> bool {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| p.editor().is_some_and(|e| e.read(cx).look().is_some()))
    }

    fn bounds_of(&self, cx: &mut TestAppContext, selector: &'static str) -> Bounds<gpui_kit::Pixels> {
        let found = gpui_kit::VisualTestContext::from_window(self.window, cx).debug_bounds(selector);
        found.unwrap_or_else(|| panic!("{selector} is not shown"))
    }

    fn point_at(&self, cx: &mut TestAppContext, x: f32, y: f32) {
        self.with(cx, |w, cx| {
            let moved =
                MouseMoveEvent { position: point(px(x), px(y)), pressed_button: None, modifiers: Modifiers::default() };
            w.dispatch_event(moved.to_platform_input(), cx);
            frame(w, cx);
        });
        self.redraw(cx);
    }

    fn click_at(&self, cx: &mut TestAppContext, x: f32, y: f32) {
        self.click_at_with(cx, x, y, Modifiers::default());
    }

    fn click_at_with(&self, cx: &mut TestAppContext, x: f32, y: f32, modifiers: Modifiers) {
        let (position, button) = (point(px(x), px(y)), MouseButton::Left);
        self.with(cx, |w, cx| {
            let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
            frame(w, cx);
            w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
            frame(w, cx);
        });
        self.redraw(cx);
    }

    fn wait(&self, cx: &mut TestAppContext, ms: u64) {
        for _ in 0..ms.div_ceil(200) {
            cx.executor().advance_clock(Duration::from_millis(200));
            cx.run_until_parked();
        }
        self.with(cx, frame);
    }
}

#[gpui::test]
fn focus_mode_shows_the_text_alone_and_leaves_it_as_it_was(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end shift-left");
    let selected = win.selection(cx, 0);
    let chrome = ["band", "tree"].map(|s| win.shown(cx, s));
    assert_eq!(chrome, [true, true], "the band and the panel to begin with");
    assert!(!win.fullscreen(cx));

    for (enter, leave) in [("ctrl-shift-enter", "escape"), ("f11", "ctrl-shift-enter"), ("ctrl-shift-enter", "f11")] {
        win.press(cx, enter);
        assert!(win.in_focus_mode(cx), "{enter} enters");
        assert!(win.fullscreen(cx), "{enter}: full screen");
        assert!(win.shown(cx, "focus-mode"));
        for s in ["band", "tree", "inspector"] {
            assert!(!win.shown(cx, s), "{enter}: {s} is hidden");
        }
        assert!(win.has_look(cx, 0), "the text is on the preset's paper");
        assert_eq!(win.selection(cx, 0), selected, "{enter} keeps the selection");
        assert!(win.editor_focused(cx, 0));

        win.press(cx, leave);
        assert!(!win.in_focus_mode(cx), "{leave} leaves");
        assert!(!win.fullscreen(cx), "{leave}: the window as it was");
        assert_eq!(["band", "tree"].map(|s| win.shown(cx, s)), chrome, "{leave}: the layout as it was");
        assert!(!win.has_look(cx, 0));
        assert_eq!(win.selection(cx, 0), selected, "{leave} keeps the selection");
        assert!(win.editor_focused(cx, 0), "{leave}: back in the editor");
    }

    win.with(cx, |w, _| w.toggle_fullscreen());
    win.press(cx, "ctrl-shift-enter escape");
    assert!(win.fullscreen(cx), "a window already full screen stays so");
    win.close(cx);
}

#[gpui::test]
fn typing_in_focus_mode_edits_and_counts(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end ctrl-shift-enter");
    win.type_text(cx, "abc");
    win.press(cx, "backspace");
    assert!(win.in_focus_mode(cx));
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "一二三ab");
    assert_eq!(project.read_with(cx, |p, _| p.session_count()), 2, "the session counts it");

    win.press(cx, "ctrl-f");
    assert!(win.in_focus_mode(cx), "find opens in focus mode");
    win.press(cx, "escape");
    assert!(win.in_focus_mode(cx), "Esc closes the find bar first");
    assert!(win.editor_focused(cx, 0));
    win.press(cx, "escape");
    assert!(!win.in_focus_mode(cx));
    win.close(cx);
}

#[gpui::test]
fn splitting_stays_in_focus_mode_and_the_sidebar_leaves_it(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end left ctrl-shift-enter ctrl-k");
    let new = project.read_with(cx, |p, _| p.project().children(&ms)[1].clone());
    assert_eq!(win.items(cx), [Some(new)], "the new document is open");
    assert!(win.in_focus_mode(cx) && win.has_look(cx, 0), "splitting works in focus mode");
    assert!(win.editor_focused(cx, 0), "the keyboard stays in the text, not in the hidden tree");
    win.type_text(cx, "x");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "x三");

    for (id, chrome) in [
        ("ruqoku::ToggleTree", "tree"),
        ("ruqoku::ToggleInspector", "inspector"),
        ("ruqoku::OpenSnapshots", "inspector"),
        ("ruqoku::FindInProject", "tree"),
    ] {
        assert!(win.in_focus_mode(cx));
        win.with(cx, |w, cx| w.dispatch_action(cx.build_action(id, None).unwrap(), cx));
        cx.run_until_parked();
        assert!(!win.in_focus_mode(cx) && !win.fullscreen(cx), "{id} leaves focus mode");
        assert!(win.shown(cx, chrome), "{id} shows the {chrome}");
        win.press(cx, "ctrl-shift-enter");
    }
    win.close(cx);
}

#[gpui::test]
fn the_palette_opens_over_focus_mode(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-enter ctrl-shift-p");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_some()), "the palette is open");
    assert!(win.in_focus_mode(cx) && win.shown(cx, "focus-mode"));
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()), "Esc closes the palette");
    assert!(win.in_focus_mode(cx), "and only the palette");
    assert!(win.editor_focused(cx, 0));

    win.press(cx, "ctrl-p");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_some()), "quick open too");
    assert!(win.in_focus_mode(cx));
    win.close(cx);
}

#[gpui::test]
fn focus_mode_from_cards_opens_the_one_selected(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let cards = win.show_cards(cx, &ms, None);
    cards.update(cx, |v, cx| {
        v.select_only(&f.a, cx);
        v.toggle_selected(&f.b, cx);
    });
    win.press(cx, "ctrl-shift-enter");
    assert!(!win.in_focus_mode(cx), "not with two cards selected");
    assert_eq!(pane.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));

    cards.update(cx, |v, cx| v.select_only(&f.b, cx));
    win.press(cx, "ctrl-shift-enter");
    assert!(win.in_focus_mode(cx));
    assert_eq!(win.items(cx), [Some(f.b.clone())], "the card is open");
    assert!(win.has_look(cx, 0));
    assert!(win.editor_focused(cx, 0));

    win.press(cx, "ctrl-2");
    assert!(!win.in_focus_mode(cx), "Cards in the pane leave focus mode");
    assert!(!win.fullscreen(cx));
    win.close(cx);
}

#[gpui::test]
fn the_focus_bar_comes_out_of_the_bottom_edge(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-enter");
    win.point_at(cx, 10.0, 400.0);
    assert!(!win.shown(cx, "focus-bar"), "not for the pointer in the middle");
    win.point_at(cx, 10.0, 819.0);
    assert!(win.shown(cx, "focus-bar"), "the bottom edge brings it out");
    cx.executor().advance_clock(Duration::from_millis(1500));
    win.point_at(cx, 10.0, 400.0);
    cx.executor().advance_clock(Duration::from_millis(1500));
    win.redraw(cx);
    assert!(win.shown(cx, "focus-bar"), "moving the pointer keeps it");
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
    }
    win.with(cx, frame);
    assert!(!win.shown(cx, "focus-bar"), "two seconds still and it fades away");

    win.choose_finder(cx, FinderKind::Commands, "Focus mode: show the bar");
    assert!(win.shown(cx, "focus-bar"), "the palette brings it out");
    cx.executor().advance_clock(Duration::from_secs(5));
    win.redraw(cx);
    assert!(win.shown(cx, "focus-bar"), "it stays while the keyboard is in it");
    win.press(cx, "escape");
    assert!(win.in_focus_mode(cx), "Esc in the bar goes back to the text");
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn the_find_bar_over_focus_mode_keeps_its_clicks(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end shift-left ctrl-shift-enter ctrl-f");
    let selected = win.selection(cx, 0);
    let bar = win.bounds_of(cx, "focus-find");
    win.click_at(cx, bar.left().as_f32() + 4.0, bar.center().y.as_f32());
    assert_eq!(win.selection(cx, 0), selected, "the click stays in the find bar, off the text under it");
    assert!(win.in_focus_mode(cx));
    win.close(cx);
}

#[gpui::test]
fn focus_mode_needs_text_to_show(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let research = project.read_with(cx, |p, _| p.project().manifest().research.clone());
    win.open_item(cx, &research);
    assert_eq!(win.continuous(cx, 0), [research.clone()]);
    assert_eq!(win.sources(cx, 0), 0);
    let pane = win.pane(cx, 0);
    assert!(win.with(cx, |w, cx| pane.read(cx).focus_handle(cx).is_focused(w)));
    win.press(cx, "ctrl-shift-enter");
    assert!(!win.in_focus_mode(cx), "an empty subject has no text to show, nor anything to take Esc");

    let doc = win.add_item(cx, ItemKind::Text, "D", &research);
    win.redraw(cx);
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-shift-enter");
    assert!(win.in_focus_mode(cx));
    project.update(cx, |p, cx| p.command(cx, |s| s.move_items(&[doc], Place::LastIn(ms))).unwrap());
    win.redraw(cx);
    assert!(!win.in_focus_mode(cx) && !win.fullscreen(cx), "the text going leaves focus mode");
    win.close(cx);
}

#[gpui::test]
fn a_pointer_resting_on_the_focus_bar_lets_it_fade(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-enter");
    win.point_at(cx, 10.0, 819.0);
    let bar = win.bounds_of(cx, "focus-bar").center();
    win.point_at(cx, bar.x.as_f32(), bar.y.as_f32());
    win.wait(cx, 2600);
    assert!(!win.shown(cx, "focus-bar"), "two seconds without moving, even over the bar");

    win.point_at(cx, 10.0, 819.0);
    win.click_on(cx, "focus-appearance");
    win.wait(cx, 5000);
    assert!(win.shown(cx, "focus-bar"), "it stays while its menu is open");
    win.close(cx);
}

#[gpui::test]
fn a_document_opened_in_focus_mode_starts_with_its_line_in_the_middle(cx: &mut TestAppContext) {
    let long: Vec<String> = (0..300).map(|i| format!("{i}行目")).collect();
    let f = fixture_with(cx, &long.join("\n"), "四五");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-end");
    win.open_item(cx, &f.b);
    win.press(cx, "ctrl-shift-enter");
    win.open_item(cx, &f.a);
    assert_eq!(win.caret(cx, 0), (299, 9), "the caret is where it was left");
    let pane = win.pane(cx, 0);
    let at = win.with(cx, |w, cx| {
        frame(w, cx);
        let editor = pane.read(cx).editor().unwrap().clone();
        editor.read(cx).page_box().unwrap().caret.unwrap().center()
    });
    let middle = 820.0 / 2.0;
    assert!((at.y.as_f32() - middle).abs() < 40.0, "typewriter scrolling centres it: {at:?}");
    win.close(cx);
}

#[gpui::test]
fn a_document_comes_back_as_it_was_left_and_opens_at_its_caret(cx: &mut TestAppContext) {
    let long: Vec<String> = (0..300).map(|i| format!("{i}行目")).collect();
    let f = fixture_with(cx, &long.join("\n"), "四五");
    let editor = |win: &Win, cx: &mut TestAppContext| {
        win.with(cx, frame);
        win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).expect("a document")
    };
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    editor(&win, cx).update(cx, |e, cx| e.jump_to(DocPos::new(0, Pos::new(150, 0)), cx));
    win.with(cx, frame);
    editor(&win, cx).update(cx, |e, cx| {
        e.set_scroll(400.0);
        cx.notify();
    });
    win.with(cx, frame);
    win.open_item(cx, &f.b);
    win.open_item(cx, &f.a);
    assert_eq!(win.caret(cx, 0), (150, 0));
    let scroll = editor(&win, cx).read_with(cx, |e, _| e.scroll());
    assert_eq!(scroll, 400.0, "the writer was reading here a moment ago");
    win.close(cx);

    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    assert_eq!(win.caret(cx, 0), (150, 0));
    let (first, last) = editor(&win, cx).read_with(cx, |e, _| e.visible_text()).expect("a painted page");
    let middle = (first.pos.para + last.pos.para) / 2;
    assert!(middle.abs_diff(150) <= 1, "another day, the caret's line is in the middle: {first:?} to {last:?}");
    win.close(cx);
}

#[gpui::test]
fn the_focus_bar_counts_the_document_at_the_caret(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    project.update(cx, |p, cx| {
        p.command(cx, |s| s.set_meta(std::slice::from_ref(&f.b), MetaChange::Target(DocumentTarget::new(10, None))))
            .unwrap()
    });
    let ms = win.manuscript(cx);
    win.open_item(cx, &ms);
    win.press(cx, "ctrl-shift-enter");
    win.point_at(cx, 10.0, 819.0);
    assert!(!win.shown(cx, "focus-target"), "A has no target");
    win.press(cx, "ctrl-end");
    win.point_at(cx, 10.0, 819.0);
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert!(win.shown(cx, "focus-target"), "B's target, as its title");
    let pane = win.pane(cx, 0);
    assert_eq!(pane.update(cx, |p, cx| p.item_count(cx)), (2, DocumentTarget::new(10, None)));
    win.close(cx);
}

/// Settings ▸ Focus mode beside `win`, with the application's files and the
/// focus folder in `config`.
fn focus_page(cx: &mut TestAppContext, win: &Win, config: &Path) -> (gpui_kit::WindowHandle<SettingsPage>, Win) {
    let (files, _) = AppFiles::load(config.join("settings.toml"), config.join("keymap.toml"));
    cx.update(|cx| {
        cx.set_global(files);
        cx.set_global(ruqoku_ui::focus::Presets::load(config.join("focus")));
    });
    let page = cx.open_window(size(px(900.0), px(3200.0)), |w, cx| SettingsPage::new(None, w, cx));
    page.update(cx, |p, w, cx| p.set_category(Category::Focus, w, cx)).unwrap();
    let sw = Win { window: page.into(), ws: win.ws.clone() };
    sw.redraw(cx);
    (page, sw)
}

fn flush_app_files(cx: &mut TestAppContext) {
    cx.read_global::<AppFiles, _>(|f, _| f.queue.clone()).flush(Duration::from_secs(5)).unwrap();
}

impl Win {
    fn click_popup(&self, cx: &mut TestAppContext, selector: &'static str) {
        self.settle(cx);
        let position = self.bounds_of(cx, selector).center();
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        self.with(cx, |w, cx| {
            let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
        });
        self.settle(cx);
        assert!(self.shown(cx, selector), "pressing {selector} dismissed the popup before mouse-up");
        self.with(cx, |w, cx| {
            w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
        });
        self.settle(cx);
    }

    fn choose_from_menu(&self, cx: &mut TestAppContext, top_to_chosen: &[&str]) {
        let json = self.a11y(cx);
        for entry in top_to_chosen {
            assert!(json.contains(&format!("\"{entry}\"")), "the menu offers {entry}");
        }
        self.press(cx, &vec!["down"; top_to_chosen.len()].join(" "));
        self.press(cx, "enter");
    }

    fn right_click_at(&self, cx: &mut TestAppContext, position: gpui_kit::Point<gpui_kit::Pixels>) {
        let (button, modifiers) = (MouseButton::Right, Modifiers::default());
        self.with(cx, |w, cx| {
            let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
            w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
            frame(w, cx);
        });
        self.settle(cx);
    }

    fn right_click_on(&self, cx: &mut TestAppContext, selector: &'static str) {
        let position = self.bounds_of(cx, selector).center();
        self.right_click_at(cx, position);
    }

    fn click_on(&self, cx: &mut TestAppContext, selector: &'static str) {
        let at = self.bounds_of(cx, selector).center();
        self.click_at(cx, at.x.as_f32(), at.y.as_f32());
    }

    fn ctrl_click_on(&self, cx: &mut TestAppContext, selector: &'static str) {
        let at = self.bounds_of(cx, selector).center();
        let secondary = self.with(cx, |_, cx| Modifiers::secondary_key(cx));
        self.click_at_with(cx, at.x.as_f32(), at.y.as_f32(), secondary);
    }

    fn line_length(&self, cx: &mut TestAppContext, i: usize) -> Option<u32> {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, cx| p.editor().and_then(|e| e.read(cx).look().map(|l| l.line_length)))
    }
}

#[gpui::test]
fn discord_preview_and_independent_sharing_choices_in_settings(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let config = tempfile::tempdir().unwrap();
    let path = config.path().join("settings.toml");
    let (page, sw) = settings_beside(cx, &win, config.path(), Category::General, 600.0);
    page.update(cx, |p, w, cx| p.search().update(cx, |s, cx| s.set_value("discord", w, cx))).unwrap();
    sw.redraw(cx);
    let read = |cx: &mut TestAppContext| {
        flush_app_files(cx);
        let s = AppSettings::load_from(&path).0;
        (s.discord_presence, s.discord_project_title)
    };
    let toggle = |cx: &mut TestAppContext, selector| {
        let row = sw.bounds_of(cx, selector);
        sw.click_at(cx, row.right().as_f32() - 32.0, row.center().y.as_f32());
    };
    assert!(sw.shown(cx, "discord-preview"), "a preview does not require sharing");
    assert_eq!(read(cx), (false, false));
    toggle(cx, "row-discord-title");
    assert_eq!(read(cx), (false, true));
    toggle(cx, "row-discord-share");
    assert_eq!(read(cx), (true, true));
    sw.click_on(cx, "discord-title-reset");
    assert_eq!(read(cx), (true, false));
    sw.click_on(cx, "discord-share-reset");
    assert_eq!(read(cx), (false, false));
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn project_backup_settings_remember_folder_schedule_and_retention(cx: &mut TestAppContext) {
    use ruqoku_core::project::backup::{Schedule, Source};
    let (f, win) = start(cx);
    let config = tempfile::tempdir().unwrap();
    let path = config.path().join("settings.toml");
    let project = win.project(cx);
    let source = project.read_with(cx, |m, _| Source::new(m.project()));
    let (_, sw) = settings_beside(cx, &win, config.path(), Category::General, 1600.0);
    let read = |cx: &mut TestAppContext| {
        flush_app_files(cx);
        AppSettings::load_from(&path).0.backups.remove(source.key())
    };
    assert!(read(cx).is_none());
    sw.click_on(cx, "backup-schedule-1");
    let inside = f.root.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![inside]));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("OK");
    cx.run_until_parked();
    assert!(read(cx).is_none());
    sw.click_on(cx, "backup-schedule-1");
    let chosen = config.path().to_path_buf();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    sw.redraw(cx);
    let initial = read(cx).unwrap();
    assert_eq!(initial.folder, config.path().canonicalize().unwrap());
    assert_eq!((initial.schedule, initial.keep), (Schedule::OnClose, 7));
    sw.click_on(cx, "backup-keep-minus");
    sw.click_on(cx, "backup-schedule-2");
    assert_eq!(read(cx).unwrap().schedule, Schedule::Daily);
    sw.click_on(cx, "backup-folder");
    sw.click_on(cx, "backup-schedule-0");
    let other = tempfile::tempdir().unwrap();
    let folder = other.path().to_path_buf();
    cx.simulate_path_prompt_response(move |_| Some(vec![folder]));
    cx.run_until_parked();
    assert_eq!(read(cx).unwrap().folder, other.path().canonicalize().unwrap());
    let changed = read(cx).unwrap();
    assert_eq!((changed.schedule, changed.keep), (Schedule::Off, 6));
    assert!(!fs::read_to_string(f.root.join("project.toml")).unwrap().contains(source.key()));
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn the_project_settings_choose_where_names_get_their_ruby(cx: &mut TestAppContext) {
    use ruqoku_core::names::RubyRule;
    let (f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let project = win.project(cx);
    let (_, sw) = settings_beside(cx, &win, config.path(), Category::Project, 1600.0);
    let rule = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().manifest().name_ruby);
    assert_eq!(rule(cx), RubyRule::First);
    sw.click_on(cx, "name-ruby-1");
    assert_eq!(rule(cx), RubyRule::Every);
    flush(cx, &win);
    assert_eq!(Project::open_unlocked(&f.root, Lang::En).unwrap().manifest().name_ruby, RubyRule::Every);
    sw.click_on(cx, "name-ruby-0");
    assert_eq!(rule(cx), RubyRule::First);
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

fn settings_beside(
    cx: &mut TestAppContext,
    win: &Win,
    config: &Path,
    category: Category,
    height: f32,
) -> (gpui_kit::WindowHandle<SettingsPage>, Win) {
    keep_settings_in(cx, config);
    let project = win.project(cx).downgrade();
    let page = cx.open_window(size(px(900.0), px(height)), move |w, cx| SettingsPage::new(Some(project), w, cx));
    page.update(cx, |p, w, cx| {
        p.set_category(category, w, cx);
        p.focus_handle(cx).focus(w, cx);
    })
    .unwrap();
    let sw = Win { window: page.into(), ws: win.ws.clone() };
    sw.with(cx, |w, _| w.activate_window());
    sw.settle(cx);
    (page, sw)
}

#[gpui::test]
fn an_editor_backdrop_belongs_to_its_project_and_not_to_the_focused_window(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-\\");
    let g = fixture();
    let other = open(cx, &g.root);
    other.open_item(cx, &g.a);
    let (_page, sw) = settings_beside(cx, &win, f._dir.path(), Category::Editor, 3000.0);
    sw.click_on(cx, "ebackdrop-1");
    sw.click_on(cx, "eopacity-minus");
    win.settle(cx);
    assert!(win.shown(cx, "editor-backdrop"));
    assert!(sw.shown(cx, "editor-backdrop"));
    assert!(!other.shown(cx, "editor-backdrop"));
    flush(cx, &win);
    let reopened = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let saved = &reopened.manifest().editor;
    assert_eq!(saved.paper_opacity, 85);
    assert!(matches!(saved.backdrop, Some(ruqoku_core::focus::Backdrop::Color(_))));
    sw.click_on(cx, "ebackdrop-0");
    win.settle(cx);
    assert!(!win.shown(cx, "editor-backdrop"));
    assert!(!sw.shown(cx, "row-eopacity"));
}

#[gpui::test]
fn editor_paper_copies_the_photo_and_focus_mode_temporarily_replaces_it(cx: &mut TestAppContext) {
    use ruqoku_core::focus::{Backdrop, Fit};
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end shift-left");
    let selection = win.selection(cx, 0);
    let (_, sw) = settings_beside(cx, &win, f._dir.path(), Category::Editor, 3000.0);
    let original = f._dir.path().join("sky.png");
    let bytes = png(180, 160);
    fs::write(&original, &bytes).unwrap();
    sw.click_on(cx, "ebackdrop-2");
    let path = original.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![path]));
    sw.settle(cx);
    assert!(sw.shown(cx, "editor-photo"));
    sw.click_on(cx, "eimgx-plus");
    sw.click_on(cx, "eimgy-minus");
    sw.click_on(cx, "eimgdim-plus");
    sw.click_on(cx, "eblur-plus");
    sw.click_on(cx, "efit-2");
    assert!(!sw.shown(cx, "row-eimgx"));
    cx.executor().advance_clock(Duration::from_millis(200));
    sw.settle(cx);
    sw.click_on(cx, "efit-1");
    // An intact header alone isn't enough to replace a working picture.
    let data = bytes.windows(4).position(|b| b == b"IDAT").unwrap();
    let truncated = &bytes[..data + 5];
    assert!(ruqoku_core::images::probe(truncated).is_ok());
    for contents in [truncated, b"not a picture"] {
        let bad = f._dir.path().join("bad.png");
        fs::write(&bad, contents).unwrap();
        sw.click_on(cx, "ebackdrop-choose");
        cx.simulate_path_prompt_response(move |_| Some(vec![bad]));
        sw.settle(cx);
        assert!(sw.shown(cx, "editor-photo-error") && sw.shown(cx, "editor-photo"));
    }
    sw.with(cx, |w, _| w.remove_window());
    win.with(cx, |w, _| w.activate_window());
    win.focus_pane(cx, 0);
    win.settle(cx);
    assert!(win.shown(cx, "editor-backdrop"));
    win.press(cx, "ctrl-shift-enter");
    assert!(win.in_focus_mode(cx) && !win.shown(cx, "editor-backdrop"));
    win.press(cx, "escape");
    assert!(win.shown(cx, "editor-backdrop"));
    assert_eq!(win.selection(cx, 0), selection);
    win.close(cx);
    fs::remove_file(original).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.settle(cx);
    assert!(win.shown(cx, "editor-backdrop"));
    let bg = win.project(cx).read_with(cx, |m, _| m.project().manifest().editor.backdrop.clone());
    let Some(Backdrop::Image { file, fit, position, dim, blur }) = bg else { panic!("saved photo") };
    assert_eq!((fit, position, dim, blur), (Fit::Contain, [55, 45], 0.05, 4.0));
    assert_eq!(fs::read(f.root.join(".ruqoku/data/memo-images").join(file)).unwrap(), bytes);
}

#[gpui::test]
fn editor_paper_missing_photo_keeps_the_editor_opaque_and_can_be_reset(cx: &mut TestAppContext) {
    use ruqoku_core::focus::Backdrop;
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.project(cx).update(cx, |m, cx| {
        m.update_manifest(cx, |m| m.editor.backdrop = Some(Backdrop::with_image(None, "missing.png".into())));
    });
    let (_, sw) = settings_beside(cx, &win, f._dir.path(), Category::Editor, 3000.0);
    win.settle(cx);
    assert!(sw.shown(cx, "editor-photo-error"));
    assert!(!win.shown(cx, "editor-backdrop"));
    sw.click_on(cx, "ebackdrop-reset");
    assert!(!sw.shown(cx, "editor-photo-error"));
    assert!(!sw.shown(cx, "row-efit"));
}

#[gpui::test]
fn a_copy_of_a_built_in_preset_is_saved_and_worn_by_focus_mode(cx: &mut TestAppContext) {
    use ruqoku_core::focus::FocusPresets;
    let (f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let (page, sw) = focus_page(cx, &win, config.path());
    let copy = page.update(cx, |p, _, cx| p.duplicate_preset("night", cx)).unwrap().expect("a copy");
    sw.with(cx, frame);
    assert_eq!(page.read_with(cx, |p, cx| p.selected_preset_id(cx)).unwrap(), copy, "shown to edit");
    sw.click_on(cx, "pwidth-plus");
    sw.click_on(cx, "pwidth-plus");
    page.update(cx, |p, _, cx| p.make_default_preset(copy.clone(), cx)).unwrap();
    flush_app_files(cx);
    let (saved, problem) = FocusPresets::load_from(&config.path().join("focus").join("presets.toml"));
    assert!(problem.is_none(), "{problem:?}");
    let p = saved.get(&copy).expect("presets.toml holds the copy");
    let night = saved.get("night").unwrap();
    assert_eq!((p.name.as_str(), p.paper_width, p.paper), ("Night copy", night.paper_width + 2, night.paper));
    assert_eq!(AppSettings::load_from(&config.path().join("settings.toml")).0.focus_preset, copy);

    win.with(cx, |w, _| w.activate_window());
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-enter");
    assert_eq!(win.line_length(cx, 0), Some(u32::from(night.paper_width) + 2), "focus mode wears it");
    sw.click_on(cx, "pwidth-minus");
    win.with(cx, frame);
    assert_eq!(win.line_length(cx, 0), Some(u32::from(night.paper_width) + 1), "and shows a change at once");
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

fn focus_photo(dir: &Path) -> PathBuf {
    let path = dir.join("lake.jpg");
    image::RgbImage::new(16, 9).save(&path).unwrap();
    path
}

fn local_focus_pack(config: &Path, count: usize) {
    let dir = config.join("focus/collection");
    fs::create_dir_all(&dir).unwrap();
    let mut text = String::new();
    for i in 0..count {
        text.push_str(&format!(
            "[[preset]]\nid='scene-{i}'\nname='Scene {i}'\nframe='lattice'\nruled=true\n\
             text='#23272E'\npaper='#F5F7FA'\npaper_opacity=72\n[preset.backdrop.image]\nfile='lake.jpg'\n"
        ));
    }
    fs::write(dir.join("presets.toml"), text).unwrap();
    focus_photo(&dir);
}

#[gpui::test]
fn a_framed_focus_page_keeps_both_directions_clear_of_the_bar(cx: &mut TestAppContext) {
    use ruqoku_core::targets::{DocumentTarget, SessionTarget};
    let (f, win) = start(cx);
    win.project(cx).update(cx, |p, cx| {
        p.update_targets(cx, |t| t.session = SessionTarget::fixed(100_000));
        p.command(cx, |s| s.rename(&f.a, &"A long chapter title ".repeat(12))).unwrap();
        let target = MetaChange::Target(DocumentTarget::new(1_000_000, None));
        p.command(cx, |s| s.set_meta(std::slice::from_ref(&f.a), target)).unwrap();
    });
    let config = tempfile::TempDir::new().unwrap();
    local_focus_pack(config.path(), 19);
    let (page, sw) = focus_page(cx, &win, config.path());
    sw.click_on(cx, "focus-preset-0");
    sw.press(cx, "end");
    assert_eq!(page.read_with(cx, |p, cx| p.selected_preset_id(cx)).unwrap(), "scene-18");
    sw.click_on(cx, "focus-make-default");
    sw.with(cx, |w, _| w.remove_window());
    win.with(cx, |w, _| w.activate_window());
    win.open_item(cx, &f.a);
    win.press(cx, "end ctrl-shift-enter");
    let pane = win.pane(cx, 0);
    let selection = win.selection(cx, 0);
    let screens = [
        (1280., 720.), (1366., 768.), (1920., 1080.), (3440., 1440.),
        (3840., 2160.), (5120., 1440.), (900., 1440.), (800., 600.),
    ];
    for (w, h) in screens {
        win.resize(cx, w, h);
        let sheet = win.bounds_of(cx, "focus-frame");
        let manuscript = win.bounds_of(cx, "focus-manuscript");
        assert!((sheet.center().x.as_f32() - w * 0.5).abs() < 1.0);
        assert!((sheet.center().y.as_f32() - h * 0.5).abs() < 1.0);
        win.point_at(cx, w * 0.5, sheet.bottom().as_f32() - 12.0);
        let bar = win.bounds_of(cx, "focus-bar");
        assert!(bar.top() > manuscript.bottom() && bar.bottom() <= sheet.bottom());
        assert!(bar.left() >= sheet.left() && bar.right() <= sheet.right());
        let title = win.bounds_of(cx, "focus-title");
        let count = win.bounds_of(cx, "focus-target");
        let session = win.bounds_of(cx, "focus-session");
        assert!(title.left() >= bar.left() && title.right() < count.left(), "{w}: title and count fit");
        assert!(count.right() < session.left() && session.right() <= bar.right(), "{w}: both targets fit");
        let first = win.bounds_of(cx, "focus-mode-v");
        assert!(session.right() < first.left() || session.bottom() < first.top(), "{w}: controls clear the targets");
        for button in ["focus-mode-v", "focus-mode-h", "focus-appearance", "focus-exit"] {
            let b = win.bounds_of(cx, button);
            assert!(b.left() >= bar.left() && b.right() <= bar.right(), "{w} {button} {b:?} in {bar:?}");
            assert!(b.top() >= bar.top() && b.bottom() <= bar.bottom(), "{h} {button} {b:?} in {bar:?}");
        }
        for (button, want) in [("focus-mode-h", WritingMode::Horizontal), ("focus-mode-v", WritingMode::Vertical)] {
            win.click_on(cx, button);
            assert_eq!(mode(cx, &pane), Some(want));
            assert_eq!(win.selection(cx, 0), selection);
            assert_eq!(win.bounds_of(cx, "focus-manuscript"), manuscript);
        }
    }
    win.click_on(cx, "focus-exit");
    assert!(!win.in_focus_mode(cx));
    win.close(cx);
}

#[gpui::test]
fn a_protected_focus_preset_shows_its_settings_but_cannot_change_them(cx: &mut TestAppContext) {
    use ruqoku_core::focus::Backdrop;
    let (_f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    local_focus_pack(config.path(), 1);
    let (page, sw) = focus_page(cx, &win, config.path());
    gpui_kit::VisualTestContext::from_window(sw.window, cx).simulate_accessibility_activation();
    assert!(!sw.shown(cx, "focus-delete"), "built-ins are protected");
    page.update(cx, |p, _, cx| p.select_preset("scene-0", cx)).unwrap();
    sw.with(cx, frame);
    assert!(!sw.shown(cx, "focus-delete"), "collection originals are protected");
    assert!(page.read_with(cx, |p, _| p.preset_name_field().is_none()).unwrap(), "no field to type a name in");
    let rows = [
        "pname", "ptext", "ppaper", "pbackdrop", "pfit", "pimgx", "pimgy", "pimgdim", "pblur", "pwidth", "popacity",
        "pmargin",
    ];
    for row in rows.into_iter().chain(["pfont", "psize", "plsp", "ptypewriter", "pdim", "pframe", "ptrim", "pruled"]) {
        let selector = selector("row", row);
        assert!(sw.shown(cx, selector), "{row} shows the preset's value");
    }
    let json = sw.with(cx, |w, _| w.debug_a11y_tree_json()).expect("a tree");
    for value in ["#23272E", "#F5F7FA", "72%", "Same as editor"] {
        assert!(json.contains(value), "the original's {value} is shown");
    }
    // A control's properties in the tree, which offer Click while it can be used.
    let clickable = |json: &str, label: &str| {
        let at = json.find(&format!("\"label\": \"{label}\"")).unwrap_or_else(|| panic!("{label} is in the tree"));
        let aria = &json[json[..at].rfind('{').unwrap()..];
        aria[..aria.find('}').unwrap()].contains("\"Click\"")
    };
    let typewriter = cx.update(|cx| cx.t("settings.typewriter"));
    for control in ["Width: increase", "Margins: decrease", "Contain", "Line", typewriter.as_str()] {
        assert!(!clickable(&json, control), "{control} is disabled");
    }
    assert!(clickable(&json, "Duplicate to edit"));
    sw.click_on(cx, "pwidth-plus");
    assert_eq!(cx.update(|cx| ruqoku_ui::focus::presets(cx).resolve("scene-0").paper_width), 40);
    assert!(!sw.shown(cx, "pbackdrop-choose") && !sw.shown(cx, "pwidth-reset"));
    let changed = cx.update(|cx| ruqoku_ui::focus::update_presets(cx, |p| p.update("scene-0", |p| p.paper_width = 60)));
    assert!(!changed);
    flush_app_files(cx);
    assert!(!config.path().join("focus").join("presets.toml").exists());

    sw.click_on(cx, "focus-duplicate-edit");
    let copy = page.read_with(cx, |p, cx| p.selected_preset_id(cx)).unwrap();
    assert_eq!(cx.update(|cx| ruqoku_ui::focus::presets(cx).resolve(&copy).name.clone()), "Scene 0 copy");
    assert!(page.read_with(cx, |p, _| p.preset_name_field().is_some()).unwrap());
    sw.click_on(cx, "pwidth-plus");
    assert_eq!(cx.update(|cx| ruqoku_ui::focus::presets(cx).resolve(&copy).paper_width), 41, "a copy can be changed");
    assert!(sw.shown(cx, "pbackdrop-choose") && sw.shown(cx, "pwidth-reset"));
    sw.click_on(cx, "pimgx-minus");
    sw.click_on(cx, "pimgy-plus");
    let photo = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| ruqoku_ui::focus::presets(cx).resolve(id).backdrop.clone())
    };
    assert!(matches!(photo(cx, &copy), Backdrop::Image { position: [45, 55], .. }));
    assert!(matches!(photo(cx, "scene-0"), Backdrop::Image { position: [50, 50], .. }));
    sw.click_on(cx, "pimgy-reset");
    assert!(matches!(photo(cx, &copy), Backdrop::Image { position: [45, 50], .. }));
    sw.click_on(cx, "focus-delete");
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    flush_app_files(cx);
    assert!(cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).is_none()));
    assert!(config.path().join("focus/collection/lake.jpg").is_file());
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn a_new_preset_starts_as_paper_and_can_be_changed(cx: &mut TestAppContext) {
    use ruqoku_core::focus::FocusPresets;
    let (_f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let (page, sw) = focus_page(cx, &win, config.path());
    let selected = |cx: &mut TestAppContext| page.read_with(cx, |p, cx| p.selected_preset_id(cx)).unwrap();
    let preset = |cx: &mut TestAppContext, id: &str| cx.update(|cx| ruqoku_ui::focus::presets(cx).resolve(id).clone());
    let preview = |cx: &mut TestAppContext| {
        page.read_with(cx, |p, cx| p.preset_preview().read(cx).look().cloned()).unwrap().expect("a look")
    };
    assert!(!sw.shown(cx, "focus-delete"), "a built-in preset can't be deleted");
    sw.click_on(cx, "focus-new");
    let new = selected(cx);
    let p = preset(cx, &new);
    assert_eq!((p.name.as_str(), p.is_built_in()), ("New preset", false), "shown to edit");
    let field = page.read_with(cx, |p, _| p.preset_name_field().cloned()).unwrap().expect("a name to type");
    assert_eq!(field.read_with(cx, |s, _| s.value().to_string()), "New preset");
    assert!(sw.shown(cx, "focus-preset-3") && sw.shown(cx, "focus-delete"), "after the built-in ones");
    let worn = cx.update(|cx| ruqoku_ui::focus::worn(&p, cx));
    assert_eq!(preview(cx).ink, ruqoku_editor::Look::from(&worn).ink, "the preview wears it");
    sw.click_on(cx, "pwidth-plus");
    assert_eq!(preset(cx, &new).paper_width, 41);
    assert_eq!(preview(cx).line_length, 41, "and shows a change at once");
    sw.click_on(cx, "focus-new");
    let second = selected(cx);
    assert_eq!(preset(cx, &second).name, "New preset 2");
    let field = page.read_with(cx, |p, _| p.preset_name_field().cloned()).unwrap().expect("its name to type");
    sw.with(cx, |w, cx| field.update(cx, |s, cx| s.set_value("夜明け", w, cx)));

    sw.click_on(cx, "focus-preset-1");
    assert_eq!(preset(cx, &second).name, "夜明け", "a name typed but not yet committed is kept");
    assert_eq!(selected(cx), "night");
    assert_eq!(preview(cx).paper, ruqoku_editor::Look::from(&preset(cx, "night")).paper);
    sw.click_on(cx, "focus-duplicate");
    let copy = selected(cx);
    assert_eq!(preset(cx, &copy).name, "Night copy", "Duplicate still copies the one shown");
    flush_app_files(cx);
    let (saved, problem) = FocusPresets::load_from(&config.path().join("focus").join("presets.toml"));
    assert!(problem.is_none(), "{problem:?}");
    let names: Vec<&str> = saved.user().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["New preset", "夜明け", "Night copy"]);
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn deleting_the_default_preset_falls_back_to_paper(cx: &mut TestAppContext) {
    use ruqoku_core::focus::{Backdrop, image_name};
    let (_f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let (page, sw) = focus_page(cx, &win, config.path());
    let copy = page.update(cx, |p, _, cx| p.duplicate_preset("night", cx)).unwrap().unwrap();
    page.update(cx, |p, _, cx| p.make_default_preset(copy.clone(), cx)).unwrap();

    let photo = config.path().join("lake.png");
    fs::rename(focus_photo(config.path()), &photo).unwrap();
    let kept = image_name(&fs::read(&photo).unwrap(), "jpg");
    page.update(cx, |p, _, cx| p.set_backdrop_image(copy.clone(), photo.clone(), cx)).unwrap();
    cx.run_until_parked();
    let backdrop = cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).unwrap().backdrop.clone());
    assert!(matches!(&backdrop, Backdrop::Image { file, .. } if *file == kept), "{backdrop:?}");
    let image = config.path().join("focus").join(&kept);
    assert!(image.is_file(), "copied into the focus folder");
    let notes = config.path().join("notes.png");
    let data = png(24, 24);
    let truncated = &data[..data.windows(4).position(|b| b == b"IDAT").unwrap() + 5];
    for contents in [truncated, b"not a picture"] {
        fs::write(&notes, contents).unwrap();
        page.update(cx, |p, _, cx| p.set_backdrop_image(copy.clone(), notes.clone(), cx)).unwrap();
        cx.run_until_parked();
        let error = page.read_with(cx, |p, _| p.preset_error().map(String::from)).unwrap();
        assert_eq!(error.as_deref(), Some("notes.png is not a JPEG or PNG image."));
    }
    let after = cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).unwrap().backdrop.clone());
    assert_eq!(after, backdrop, "the backdrop stays as it was");

    let (delete, cancel) = cx.update(|cx| (cx.t("sheet.delete"), cx.t("common.cancel")));
    page.update(cx, |p, w, cx| p.delete_preset(copy.clone(), w, cx)).unwrap();
    cx.run_until_parked();
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert!(cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).is_some()), "Cancel keeps it");
    page.update(cx, |p, w, cx| p.delete_preset(copy.clone(), w, cx)).unwrap();
    cx.run_until_parked();
    cx.simulate_prompt_answer(&delete);
    cx.run_until_parked();
    assert!(cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).is_none()));
    assert_eq!(cx.read_global::<EditorConfig, _>(|c, _| c.settings().focus_preset.clone()), "paper");
    assert_eq!(cx.update(|cx| ruqoku_ui::focus::preset(cx).id.clone()), "paper");
    assert_eq!(page.read_with(cx, |p, cx| p.selected_preset_id(cx)).unwrap(), "paper");
    assert!(page.read_with(cx, |p, _| p.preset_error().is_none()).unwrap());
    flush_app_files(cx);
    assert!(!image.exists(), "the image goes with the last preset to show it");
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn an_unreadable_presets_file_is_kept(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let file = config.path().join("focus").join("presets.toml");
    let broken = "[[preset]]\nid = \"evening\"\npaper_width = \"wide\"\n";
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, broken).unwrap();
    let (page, sw) = focus_page(cx, &win, config.path());
    assert!(sw.shown(cx, "focus-unreadable"), "the page says why");
    let copy = page.update(cx, |p, _, cx| p.duplicate_preset("paper", cx)).unwrap().unwrap();
    sw.with(cx, frame);
    sw.click_on(cx, "pwidth-plus");
    assert_eq!(cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).unwrap().paper_width), 41, "it applies");
    flush_app_files(cx);
    assert_eq!(fs::read_to_string(&file).unwrap(), broken, "and is not written over");
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn focus_mode_asked_for_while_the_text_is_read_waits_for_it(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let ws = win.ws.clone();
    win.with(cx, |w, cx| {
        ws.update(cx, |ws, cx| ws.open_in(0, &f.a, true, w, cx));
        assert!(pane.read(cx).editor().is_none(), "A is still being read");
        w.dispatch_action(cx.build_action("ruqoku::ToggleFocusMode", None).unwrap(), cx);
    });
    assert!(pane.read_with(cx, |p, _| p.editor().is_none()));
    assert!(!win.in_focus_mode(cx), "not without the text to show and to take Esc");
    win.redraw(cx);
    assert!(win.in_focus_mode(cx) && win.has_look(cx, 0), "entered once the text shows");
    assert!(win.editor_focused(cx, 0));
    win.press(cx, "escape");
    assert!(!win.in_focus_mode(cx) && !win.fullscreen(cx), "and Esc leaves it");
    win.close(cx);
}

#[gpui::test]
fn focus_mode_leaves_when_the_text_on_its_way_cannot_be_read(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-enter");
    fs::remove_file(text_path(&f, &f.b)).unwrap();
    fs::create_dir(text_path(&f, &f.b)).unwrap();
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_continuous(vec![f.b.clone()], w, cx)));
    assert!(win.in_focus_mode(cx), "text on its way keeps focus mode");
    win.redraw(cx);
    assert!(pane.read_with(cx, |p, _| p.editor().is_none()), "B cannot be read");
    assert!(!win.in_focus_mode(cx) && !win.fullscreen(cx), "with no text to show, focus mode is left");
    win.close(cx);
}

#[gpui::test]
fn same_as_editor_steps_from_the_size_the_pane_shows(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let (page, sw) = focus_page(cx, &win, config.path());
    let (h, v) = cx.read_global::<EditorConfig, _>(|c, _| {
        let s = c.settings();
        (s.appearance(WritingMode::Horizontal).size, s.appearance(WritingMode::Vertical).size)
    });
    assert!(h < v, "the modes' sizes differ: {h} {v}");
    let copy = page
        .update(cx, |p, _, cx| {
            p.set_pane_mode(Some(WritingMode::Horizontal));
            p.duplicate_preset("paper", cx)
        })
        .unwrap()
        .unwrap();
    sw.with(cx, frame);
    assert_eq!(cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).unwrap().size), None, "Same as editor");
    sw.click_on(cx, "psize-minus");
    let size = cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).unwrap().size);
    assert_eq!(size, Some(h - 1.0), "a step down from the horizontal pane's size");
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn a_typed_preset_name_is_kept_when_settings_closes(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let (page, sw) = focus_page(cx, &win, config.path());
    let copy = page.update(cx, |p, _, cx| p.duplicate_preset("night", cx)).unwrap().unwrap();
    sw.with(cx, frame);
    let name = page.read_with(cx, |p, _| p.preset_name_field().cloned()).unwrap().unwrap();
    sw.focus_input(cx, &name);
    sw.with(cx, |w, cx| name.update(cx, |s, cx| s.set_value("夕方", w, cx)));
    sw.press(cx, "escape");
    assert_eq!(cx.update(|cx| ruqoku_ui::focus::presets(cx).get(&copy).unwrap().name.clone()), "夕方");
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn presets_are_chosen_and_made_default_from_the_keyboard(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    local_focus_pack(config.path(), 2);
    let (page, sw) = focus_page(cx, &win, config.path());
    let selected = |cx: &mut TestAppContext| page.read_with(cx, |p, cx| p.selected_preset_id(cx)).unwrap();
    let default = |cx: &mut TestAppContext| cx.update(|cx| ruqoku_ui::focus::preset(cx).id.clone());
    assert!(!sw.shown(cx, "focus-default-reset"), "Paper is the default to begin with");
    let new = page.update(cx, |p, _, cx| p.new_preset(cx)).unwrap();
    sw.with(cx, frame);
    sw.click_on(cx, "focus-preset-0");
    // Four columns: the second row holds scene-1 and the new preset.
    let keys = [
        ("right", "night"),
        ("right", "mishima-pond"),
        ("end", new.as_str()),
        ("right", new.as_str()),
        ("up", "night"),
        ("down", new.as_str()),
        ("left", "scene-1"),
        ("up", "paper"),
        ("home", "paper"),
        ("right", "night"),
        ("down", new.as_str()),
        ("home right right right", "scene-0"),
    ];
    for (keys, want) in keys {
        sw.press(cx, keys);
        assert_eq!(selected(cx), want, "{keys}");
    }
    // Make default stands before the presets.
    sw.with(cx, |w, cx| w.focus_prev(cx));
    sw.press_focused_button(cx);
    assert_eq!(default(cx), "scene-0", "Make default, from the keyboard");
    assert!(sw.shown(cx, "focus-default-reset"));
    sw.click_on(cx, "focus-default-reset");
    assert_eq!(default(cx), "paper", "reset to Paper");
    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
}

#[gpui::test]
fn custom_fields_settings_crud_and_journaled_delete(cx: &mut TestAppContext) {
    use ruqoku_core::timestamp::{Day, Month};

    let (f, win) = start(cx);
    let config = tempfile::TempDir::new().unwrap();
    let project = win.project(cx);
    let (page, sw) = settings_beside(cx, &win, config.path(), Category::Project, 1600.0);

    let cf = page.read_with(cx, |p, _| p.custom_fields().unwrap().clone()).unwrap();
    let manifest = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().manifest().clone());

    let f_text = sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.add_field(CustomFieldType::Text, w, cx))).unwrap();
    let f_num = sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.add_field(CustomFieldType::Number, w, cx))).unwrap();
    let f_date = sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.add_field(CustomFieldType::Date, w, cx))).unwrap();
    let f_cb = sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.add_field(CustomFieldType::Checkbox, w, cx))).unwrap();
    let f_choice = sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.add_field(CustomFieldType::Choice, w, cx))).unwrap();
    sw.with(cx, frame);
    assert_eq!(manifest(cx).custom_fields.len(), 5);

    let rename_field = |cx: &mut TestAppContext, id: &str, name: &str| {
        let input = cf.read_with(cx, |s, _| s.field_name_input(id).unwrap());
        sw.retype(cx, &input, name);
    };
    rename_field(cx, &f_text, "場所");
    rename_field(cx, &f_num, "ページ数");
    rename_field(cx, &f_date, "作中日付");
    rename_field(cx, &f_cb, "推敲済");
    rename_field(cx, &f_choice, "視点");
    assert_eq!(manifest(cx).custom_field(&f_text).unwrap().name, "場所");
    assert_eq!(manifest(cx).custom_field(&f_choice).unwrap().name, "視点");

    rename_field(cx, &f_num, "場所");
    assert_eq!(manifest(cx).custom_field(&f_num).unwrap().name, "ページ数", "duplicate rejected");
    let taken = cx.update(|cx| cx.t("tree.error.name_taken"));
    assert_eq!(cf.read_with(cx, |s, cx| s.error(cx)), Some(taken));

    let opt1 = sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.add_option(&f_choice, w, cx))).unwrap();
    let opt2 = sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.add_option(&f_choice, w, cx))).unwrap();
    sw.with(cx, frame);
    let opt1_in = cf.read_with(cx, |s, _| s.option_name_input(&f_choice, &opt1).unwrap());
    let opt2_in = cf.read_with(cx, |s, _| s.option_name_input(&f_choice, &opt2).unwrap());
    project.update(cx, |m, cx| {
        m.values(cx, |p| {
            p.rename_custom_field(&f_choice, "視点人物").unwrap();
            p.rename_choice_option(&f_choice, &opt1, "外部").unwrap();
        })
    });
    page.update(cx, |p, w, cx| p.commit_pending(w, cx)).unwrap();
    assert_eq!(manifest(cx).custom_field(&f_choice).unwrap().name, "視点人物");
    assert_eq!(manifest(cx).custom_field(&f_choice).unwrap().option(&opt1).unwrap().name, "外部");
    assert_eq!(opt1_in.read_with(cx, |s, _| s.value().to_string()), "外部");
    sw.retype(cx, &opt1_in, "太郎");
    sw.retype(cx, &opt2_in, "花子");
    cf.update(cx, |s, cx| s.recolor_option(&f_choice, &opt1, None, cx));
    assert_eq!(manifest(cx).custom_field(&f_choice).unwrap().option(&opt1).unwrap().color, None);
    cf.update(cx, |s, cx| s.set_default_option_color(&f_choice, &opt1, cx));
    assert!(manifest(cx).custom_field(&f_choice).unwrap().option(&opt1).unwrap().color.is_some());
    cf.update(cx, |s, cx| s.shift_option(&f_choice, &opt1, 1, cx));
    let opt_ids: Vec<String> =
        manifest(cx).custom_field(&f_choice).unwrap().kind.options().iter().map(|o| o.id.clone()).collect();
    assert_eq!(opt_ids, vec![opt2.clone(), opt1.clone()]);

    cf.update(cx, |s, cx| s.shift_field(&f_text, 1, cx));
    assert_eq!(manifest(cx).custom_fields[0].id, f_num);
    assert_eq!(manifest(cx).custom_fields[1].id, f_text);

    // Assign values to item A, then rename the Text field and verify value persists by ID.
    let day = Day::from_calendar_date(2026, Month::May, 10).unwrap();
    project.update(cx, |m, cx| {
        m.command(cx, |p| {
            set_custom(p, &f.a, &f_text, CustomValue::Text("京都".into()));
            set_custom(p, &f.a, &f_num, CustomValue::Number(CustomNumber::new(12.5).unwrap()));
            set_custom(p, &f.a, &f_date, CustomValue::Date(day));
            set_custom(p, &f.a, &f_cb, CustomValue::Checkbox(true));
            set_custom(p, &f.a, &f_choice, CustomValue::Choice(opt1.clone()));
        });
    });
    rename_field(cx, &f_text, "舞台");
    let text_val = win.custom_value(cx, &f.a, &f_text);
    assert_eq!(text_val, Some(CustomValue::Text("京都".into())));

    let (delete, cancel) = cx.update(|cx| (cx.t("inspector.delete"), cx.t("common.cancel")));
    sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.delete_option(f_choice.clone(), opt1.clone(), w, cx)));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert!(manifest(cx).custom_field(&f_choice).unwrap().option(&opt1).is_some());

    sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.delete_option(f_choice.clone(), opt1.clone(), w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&delete);
    cx.run_until_parked();
    assert!(manifest(cx).custom_field(&f_choice).unwrap().option(&opt1).is_none());
    assert_eq!(
        win.custom_value(cx, &f.a, &f_choice),
        None,
        "deleted choice option is cleared from items"
    );

    // Delete unused Choice field without prompt; delete in-use Text field with confirmation prompt.
    sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.delete_field(f_choice.clone(), w, cx)));
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(manifest(cx).custom_field(&f_choice).is_none());

    sw.with(cx, |w, cx| cf.update(cx, |s, cx| s.delete_field(f_text.clone(), w, cx)));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(&delete);
    cx.run_until_parked();
    assert!(manifest(cx).custom_field(&f_text).is_none());
    assert!(!project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().custom.contains_key(&f_text)));

    sw.with(cx, |w, _| w.remove_window());
    win.close(cx);
    let reopened = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert!(reopened.manifest().custom_field(&f_text).is_none());
    assert!(reopened.manifest().custom_field(&f_choice).is_none());
    assert_eq!(reopened.manifest().custom_fields.len(), 3);
    assert!(!reopened.item(&f.a).unwrap().custom.contains_key(&f_text));
    assert_eq!(
        reopened.item(&f.a).unwrap().custom_value(reopened.manifest().custom_field(&f_num).unwrap()),
        Some(CustomValue::Number(CustomNumber::new(12.5).unwrap()))
    );
}

#[gpui::test]
fn custom_fields_inspector_editing_and_mixed_batch_updates(cx: &mut TestAppContext) {
    use ruqoku_core::timestamp::{Day, Month};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let (f_text, f_num, f_date, f_cb, f_choice, opt_a, opt_b) = project.update(cx, |m, cx| {
        let f_text = m.values(cx, |p| p.add_custom_field("Place", CustomFieldType::Text)).unwrap();
        let f_num = m.values(cx, |p| p.add_custom_field("Score", CustomFieldType::Number)).unwrap();
        let f_date = m.values(cx, |p| p.add_custom_field("StoryDate", CustomFieldType::Date)).unwrap();
        let f_cb = m.values(cx, |p| p.add_custom_field("Done", CustomFieldType::Checkbox)).unwrap();
        let f_choice = m.values(cx, |p| p.add_custom_field("POV", CustomFieldType::Choice)).unwrap();
        let opt_a = m.values(cx, |p| p.add_choice_option(&f_choice, "Alice", Some("#e5534b"))).unwrap();
        let opt_b = m.values(cx, |p| p.add_choice_option(&f_choice, "Bob", None)).unwrap();
        (f_text, f_num, f_date, f_cb, f_choice, opt_a, opt_b)
    });

    win.open_item(cx, &f.a);
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| {
        inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx));
        frame(w, cx);
    });

    let val_of = |cx: &mut TestAppContext, item: &ItemId, field: &str| win.custom_value(cx, item, field);

    let txt_in = inspector.read_with(cx, |i, _| i.custom_input(&f_text).unwrap());
    win.commit(cx, &txt_in, "Tokyo");
    assert_eq!(val_of(cx, &f.a, &f_text), Some(CustomValue::Text("Tokyo".into())));

    let num_in = inspector.read_with(cx, |i, _| i.custom_input(&f_num).unwrap());
    win.commit(cx, &num_in, "１２３．５");
    assert_eq!(val_of(cx, &f.a, &f_num), Some(CustomValue::Number(CustomNumber::new(123.5).unwrap())));
    assert_eq!(num_in.read_with(cx, |s, _| s.value().to_string()), "123.5");

    win.commit(cx, &num_in, "not-a-number");
    assert_eq!(val_of(cx, &f.a, &f_num), Some(CustomValue::Number(CustomNumber::new(123.5).unwrap())));
    assert_eq!(num_in.read_with(cx, |s, _| s.value().to_string()), "123.5", "invalid input reverts");

    let date_in = inspector.read_with(cx, |i, _| i.custom_input(&f_date).unwrap());
    win.commit(cx, &date_in, "2026-04-15");
    let d1 = Day::from_calendar_date(2026, Month::April, 15).unwrap();
    let d2 = Day::from_calendar_date(2026, Month::June, 20).unwrap();
    assert_eq!(val_of(cx, &f.a, &f_date), Some(CustomValue::Date(d1)));

    inspector.update(cx, |i, cx| i.toggle_date_picker(f_date.clone(), Some(d1), cx));
    win.with(cx, frame);
    assert_eq!(inspector.read_with(cx, |i, _| i.date_picker_open().map(str::to_string)), Some(f_date.clone()));
    inspector.update(cx, |i, cx| i.shift_date_picker(1, cx));
    win.with(cx, |w, cx| {
        inspector.update(cx, |i, cx| i.pick_date(&f_date, Some(d2), w, cx));
        frame(w, cx);
    });
    assert_eq!(inspector.read_with(cx, |i, _| i.date_picker_open().map(str::to_string)), None);
    assert_eq!(val_of(cx, &f.a, &f_date), Some(CustomValue::Date(d2)));
    assert_eq!(date_in.read_with(cx, |s, _| s.value().to_string()), "2026-06-20");

    inspector.update(cx, |i, cx| i.set_custom_meta(f_cb.clone(), Some(CustomValue::Checkbox(true)), cx));
    inspector.update(cx, |i, cx| i.set_custom_meta(f_choice.clone(), Some(CustomValue::Choice(opt_a.clone())), cx));
    win.with(cx, frame);
    assert_eq!(val_of(cx, &f.a, &f_cb), Some(CustomValue::Checkbox(true)));
    assert_eq!(val_of(cx, &f.a, &f_choice), Some(CustomValue::Choice(opt_a.clone())));

    project.update(cx, |m, cx| {
        m.command(cx, |p| {
            set_custom(p, &f.b, &f_text, CustomValue::Text("Osaka".into()));
            set_custom(p, &f.b, &f_num, CustomValue::Number(CustomNumber::new(10.0).unwrap()));
            set_custom(p, &f.b, &f_choice, CustomValue::Choice(opt_b.clone()));
        });
    });
    win.with(cx, |w, cx| {
        inspector.update(cx, |i, cx| i.set_items(vec![f.a.clone(), f.b.clone()], w, cx));
        frame(w, cx);
    });
    assert_eq!(txt_in.read_with(cx, |s, _| s.value().to_string()), "", "mixed text input is blank");
    assert_eq!(num_in.read_with(cx, |s, _| s.value().to_string()), "", "mixed number input is blank");

    win.focus_input(cx, &txt_in);
    win.type_text(cx, "Nara");
    project.update(cx, |m, cx| m.command(cx, |p| set_custom(p, &f.b, &f_text, CustomValue::Text("Kobe".into()))));
    win.press(cx, "enter");
    assert_eq!(val_of(cx, &f.a, &f_text), Some(CustomValue::Text("Tokyo".into())));
    assert_eq!(val_of(cx, &f.b, &f_text), Some(CustomValue::Text("Kobe".into())));

    win.commit(cx, &txt_in, "Kyoto");
    assert_eq!(val_of(cx, &f.a, &f_text), Some(CustomValue::Text("Kyoto".into())));
    assert_eq!(val_of(cx, &f.b, &f_text), Some(CustomValue::Text("Kyoto".into())));

    inspector.update(cx, |i, cx| i.set_custom_meta(f_choice.clone(), Some(CustomValue::Choice(opt_b.clone())), cx));
    assert_eq!(val_of(cx, &f.a, &f_choice), Some(CustomValue::Choice(opt_b.clone())));
    assert_eq!(val_of(cx, &f.b, &f_choice), Some(CustomValue::Choice(opt_b.clone())));

    let root = win.manuscript(cx);
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_items(vec![root.clone(), f.a.clone()], w, cx)));
    assert_eq!(txt_in.read_with(cx, |s, _| s.value().to_string()), "Kyoto");
    inspector.update(cx, |i, cx| i.set_custom_meta(f_text.clone(), Some(CustomValue::Text("Tokyo".into())), cx));
    assert_eq!(val_of(cx, &root, &f_text), None);
    assert_eq!(val_of(cx, &f.a, &f_text), Some(CustomValue::Text("Tokyo".into())));

    win.close(cx);
}

#[gpui::test]
fn custom_fields_outline_columns_sort_sums_inline_batch_and_delete(cx: &mut TestAppContext) {
    use ruqoku_core::outline::{OutlineColumn, OutlineSort, SortDirection};
    use ruqoku_core::timestamp::{Day, Month};
    use ruqoku_ui::actions::{OutlineCollapseAll, OutlineExpandAll, OutlineUndo};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);

    let (ch, c, f_text, f_num, f_date, f_cb, f_choice, opt1, opt2) = project.update(cx, |m, cx| {
        let ch = m.command(cx, |p| p.create_item(ItemKind::Folder, "Ch", Place::LastIn(ms.clone()))).unwrap();
        let c = m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(ch.clone()))).unwrap();
        let f_text = m.values(cx, |p| p.add_custom_field("Place", CustomFieldType::Text)).unwrap();
        let f_num = m.values(cx, |p| p.add_custom_field("Cost", CustomFieldType::Number)).unwrap();
        let f_date = m.values(cx, |p| p.add_custom_field("When", CustomFieldType::Date)).unwrap();
        let f_cb = m.values(cx, |p| p.add_custom_field("Ready", CustomFieldType::Checkbox)).unwrap();
        let f_choice = m.values(cx, |p| p.add_custom_field("POV", CustomFieldType::Choice)).unwrap();
        let opt1 = m.values(cx, |p| p.add_choice_option(&f_choice, "First", Some("#e5534b"))).unwrap();
        let opt2 = m.values(cx, |p| p.add_choice_option(&f_choice, "Second", Some("#3b82f6"))).unwrap();
        (ch, c, f_text, f_num, f_date, f_cb, f_choice, opt1, opt2)
    });

    let col_text = OutlineColumn::Custom(Arc::from(f_text.as_str()));
    let col_num = OutlineColumn::Custom(Arc::from(f_num.as_str()));
    let col_date = OutlineColumn::Custom(Arc::from(f_date.as_str()));
    let col_cb = OutlineColumn::Custom(Arc::from(f_cb.as_str()));
    let col_choice = OutlineColumn::Custom(Arc::from(f_choice.as_str()));

    let d_early = Day::from_calendar_date(2025, Month::January, 5).unwrap();
    let d_late = Day::from_calendar_date(2026, Month::December, 20).unwrap();
    project.update(cx, |m, cx| {
        m.command(cx, |p| {
            // A: 10.5, late date, opt2, checked, "Bravo"
            set_custom(p, &f.a, &f_num, CustomValue::Number(CustomNumber::new(10.5).unwrap()));
            set_custom(p, &f.a, &f_date, CustomValue::Date(d_late));
            set_custom(p, &f.a, &f_choice, CustomValue::Choice(opt2.clone()));
            set_custom(p, &f.a, &f_cb, CustomValue::Checkbox(true));
            set_custom(p, &f.a, &f_text, CustomValue::Text("Bravo".into()));
            // B: 2.25, early date, opt1, unchecked, "Alpha"
            set_custom(p, &f.b, &f_num, CustomValue::Number(CustomNumber::new(2.25).unwrap()));
            set_custom(p, &f.b, &f_date, CustomValue::Date(d_early));
            set_custom(p, &f.b, &f_choice, CustomValue::Choice(opt1.clone()));
            set_custom(p, &f.b, &f_text, CustomValue::Text("Alpha".into()));
            // Ch (folder): 100, C (child of Ch): 5.25 -> total sum = 118.0
            set_custom(p, &ch, &f_num, CustomValue::Number(CustomNumber::new(100.0).unwrap()));
            set_custom(p, &c, &f_num, CustomValue::Number(CustomNumber::new(5.25).unwrap()));
        });
    });

    let pane = win.pane(cx, 0);
    let outline = win.show_outline(cx, &ms);

    outline.update(cx, |v, cx| {
        v.toggle_column(col_text.clone(), cx);
        v.toggle_column(col_num.clone(), cx);
        v.toggle_column(col_date.clone(), cx);
        v.toggle_column(col_cb.clone(), cx);
        v.toggle_column(col_choice.clone(), cx);
        v.move_column(col_num.clone(), OutlineColumn::Label, cx);
    });
    win.with(cx, frame);

    let vis = outline.read_with(cx, |v, cx| {
        let fields = project.read(cx).project().manifest().custom_fields.clone();
        v.config().visible_columns_for(&fields)
    });
    let num_pos = vis.iter().position(|s| s.column == col_num).expect("Cost visible");
    let lbl_pos = vis.iter().position(|s| s.column == OutlineColumn::Label).expect("Label visible");
    assert!(num_pos < lbl_pos, "custom column interleaved before built-in column");

    let expected_sum = CustomNumber::new(118.0).unwrap();
    assert_eq!(outline.read_with(cx, |v, _| v.totals().custom_sums.get(&f_num).copied()), Some(expected_sum));
    win.dispatch_in(cx, &pane, OutlineCollapseAll);
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 3);
    assert_eq!(
        outline.read_with(cx, |v, _| v.totals().custom_sums.get(&f_num).copied()),
        Some(expected_sum),
        "collapsed descendants still summed once"
    );
    win.dispatch(cx, OutlineExpandAll);

    // Sort by custom Number, Date, Choice, Text, and Checkbox columns (top-level rows are a, b, ch).
    let top_order = |cx: &mut TestAppContext| {
        outline.read_with(cx, |v, _| {
            v.rows().iter().filter(|r| r.depth == 0).map(|r| r.id.clone()).collect::<Vec<_>>()
        })
    };
    outline.update(cx, |v, cx| v.cycle_sort(col_num.clone(), cx));
    assert_eq!(top_order(cx), vec![f.b.clone(), f.a.clone(), ch.clone()], "Number ascending");
    outline.update(cx, |v, cx| v.cycle_sort(col_date.clone(), cx));
    assert_eq!(top_order(cx), vec![f.b.clone(), f.a.clone(), ch.clone()], "Date ascending, unset last");
    outline.update(cx, |v, cx| v.cycle_sort(col_choice.clone(), cx));
    assert_eq!(top_order(cx), vec![f.b.clone(), f.a.clone(), ch.clone()], "Choice option order, unset last");
    outline.update(cx, |v, cx| v.cycle_sort(col_text.clone(), cx));
    assert_eq!(top_order(cx), vec![f.b.clone(), f.a.clone(), ch.clone()], "Text ascending, unset last");
    outline.update(cx, |v, cx| v.cycle_sort(col_cb.clone(), cx));
    assert_eq!(top_order(cx)[2], f.a, "Checkbox ascending puts true last");
    outline.update(cx, |v, cx| v.clear_sort(cx));

    outline.update(cx, |v, cx| {
        v.select_only(&f.a, cx);
        v.toggle_selected(&f.b, cx);
    });
    let val_of = |cx: &mut TestAppContext, item: &ItemId, field: &str| win.custom_value(cx, item, field);

    win.with(cx, |w, cx| {
        outline.update(cx, |v, cx| v.start_custom_edit(&f.a, &f_text, w, cx));
        frame(w, cx);
    });
    let (ef, inp) = outline.read_with(cx, |v, _| v.custom_input().map(|(f, i)| (f.to_string(), i.clone()))).unwrap();
    assert_eq!(ef, f_text);
    win.commit(cx, &inp, "Nara");
    assert_eq!(val_of(cx, &f.a, &f_text), Some(CustomValue::Text("Nara".into())));
    assert_eq!(val_of(cx, &f.b, &f_text), Some(CustomValue::Text("Nara".into())));
    assert_eq!(val_of(cx, &c, &f_text), None);

    win.with(cx, |w, cx| {
        outline.update(cx, |v, cx| v.start_custom_edit(&f.a, &f_num, w, cx));
        frame(w, cx);
    });
    let (_, num_inp) = outline.read_with(cx, |v, _| v.custom_input().map(|(f, i)| (f.to_string(), i.clone()))).unwrap();
    win.commit(cx, &num_inp, "20");
    assert_eq!(val_of(cx, &f.a, &f_num), Some(CustomValue::Number(CustomNumber::new(20.0).unwrap())));
    assert_eq!(val_of(cx, &f.b, &f_num), Some(CustomValue::Number(CustomNumber::new(20.0).unwrap())));
    // New sum = 20 + 20 + 100 + 5.25 = 145.25
    assert_eq!(
        outline.read_with(cx, |v, _| v.totals().custom_sums.get(&f_num).copied()),
        Some(CustomNumber::new(145.25).unwrap())
    );
    win.dispatch_in(cx, &pane, OutlineUndo);
    assert_eq!(outline.read_with(cx, |v, _| v.totals().custom_sums.get(&f_num).copied()), Some(expected_sum));

    outline.update(cx, |v, cx| {
        v.select_only(&f.a, cx);
        v.toggle_selected(&f.b, cx);
    });
    let d_pick = Day::from_calendar_date(2026, Month::August, 1).unwrap();
    for date in [Some(d_pick), None] {
        win.with(cx, |w, cx| {
            outline.update(cx, |v, cx| v.start_custom_edit(&f.a, &f_date, w, cx));
            frame(w, cx);
        });
        assert!(outline.read_with(cx, |v, _| v.custom_date_month().is_some()));
        win.with(cx, |w, cx| {
            outline.update(cx, |v, cx| v.pick_custom_date(date, w, cx));
            frame(w, cx);
        });
        assert_eq!(val_of(cx, &f.a, &f_date), date.map(CustomValue::Date));
        assert_eq!(val_of(cx, &f.b, &f_date), date.map(CustomValue::Date));
    }

    outline.update(cx, |v, cx| {
        let choice = Some(CustomValue::Choice(opt1.clone()));
        v.apply_meta(&f.a, MetaChange::Custom { field: f_choice.clone(), value: choice }, cx);
        v.apply_meta(&f.a, MetaChange::Custom { field: f_cb.clone(), value: Some(CustomValue::Checkbox(true)) }, cx);
    });
    assert_eq!(val_of(cx, &f.a, &f_choice), Some(CustomValue::Choice(opt1.clone())));
    assert_eq!(val_of(cx, &f.b, &f_choice), Some(CustomValue::Choice(opt1)));
    assert_eq!(val_of(cx, &f.a, &f_cb), Some(CustomValue::Checkbox(true)));
    assert_eq!(val_of(cx, &f.b, &f_cb), Some(CustomValue::Checkbox(true)));
    outline.update(cx, |v, cx| {
        v.apply_meta(&f.a, MetaChange::Custom { field: f_cb.clone(), value: Some(CustomValue::Checkbox(false)) }, cx);
    });
    assert_eq!(val_of(cx, &f.a, &f_cb), None);
    assert_eq!(val_of(cx, &f.b, &f_cb), None);

    // Moving to another row ends the batch. The next edit affects that row alone.
    win.with(cx, |w, cx| outline.update(cx, |v, cx| v.start_custom_edit(&f.a, &f_text, w, cx)));
    win.settle(cx);
    win.press(cx, "down");
    win.type_text(cx, "tokyo");
    win.press(cx, "up escape");
    assert_eq!(val_of(cx, &f.a, &f_text), Some(CustomValue::Text("Nara".into())));
    assert_eq!(val_of(cx, &f.b, &f_text), Some(CustomValue::Text("tokyo".into())));

    outline.update(cx, |v, cx| v.cycle_sort(col_num.clone(), cx));
    assert_eq!(
        outline.read_with(cx, |v, _| v.sort()),
        Some(OutlineSort { column: col_num.clone(), direction: SortDirection::Ascending })
    );
    project.update(cx, |m, cx| m.values(cx, |p| p.remove_custom_field(&f_num)).unwrap());
    win.redraw(cx);
    assert_eq!(outline.read_with(cx, |v, _| v.sort()), None, "deleting sorted custom field clears sort");
    let vis_after = outline.read_with(cx, |v, cx| {
        let fields = project.read(cx).project().manifest().custom_fields.clone();
        v.config().visible_columns_for(&fields)
    });
    assert!(!vis_after.iter().any(|s| s.column == col_num), "deleted custom field dropped from visible columns");
    assert!(!outline.read_with(cx, |v, _| v.totals().custom_sums.contains_key(&f_num)));

    win.close(cx);
}

#[gpui_kit::test]
fn tree_menu_icons_and_portraits_work_in_a_blank_project(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let (folder, people) = name_pages(&f, &["A", "B", "C", "D"]);
    let win = open(cx, &f.root);
    let project = win.project(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.tree(cx).update(cx, |t, cx| t.select_and_show(&folder, cx));
    win.settle(cx);
    let menu = |cx: &mut TestAppContext| {
        win.right_click_on(cx, selector("tr", &folder));
    };
    let entries = [
        "Open in",
        "New document",
        "New child document",
        "New document from template…",
        "New folder",
        "Import image…",
        "Link image instead of copying…",
        "Import PDF…",
        "Add web page…",
        "Rename",
        "Duplicate",
        "Convert to document",
        "Lock",
        "Recognise names",
        "Show character portraits",
    ];
    menu(cx);
    win.choose_from_menu(cx, &entries);
    assert!(project.read_with(cx, |m, _| m.project().item(&folder).unwrap().portraits));
    win.focus_tree(cx);
    win.press(cx, "shift-f10");
    win.settle(cx);
    assert!(win.a11y(cx).contains("\"Item icon…\""));
    win.press(cx, &vec!["down"; entries.len() + 1].join(" "));
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.shown(cx, "icon-picker"));
    assert!(win.a11y(cx).contains("\"Cast\""), "each icon is named");
    win.click_on(cx, "icon-users");
    win.settle(cx);
    assert!(!win.shown(cx, "icon-picker"));
    let icon = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().item(&folder).unwrap().icon.clone());
    assert_eq!(icon(cx).as_deref(), Some("users"));
    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    assert_eq!(icon(cx), None);
    win.press(cx, "ctrl-shift-z");
    assert_eq!(icon(cx).as_deref(), Some("users"));
    win.click_on(cx, "spine-collections");
    win.settle(cx);
    assert!(win.shown(cx, selector("portrait", &people[0])));
    assert!(!win.shown(cx, selector("portrait", &people[3])));
    win.click_on(cx, selector("collection.next_characters", &folder));
    assert!(win.shown(cx, selector("portrait", &people[3])));
    win.click_on(cx, selector("portrait", &people[3]));
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(people[3].clone())]);
    win.close(cx);
}

#[gpui_kit::test]
fn nested_portrait_folders_have_independent_pages_and_follow_tree_edits(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let (folder, inner) = name_pages(&f, &["A", "B", "C", "D"]);
    let win = open_sized(cx, &f.root, size(px(1280.0), px(1150.0)));
    let project = win.project(cx);
    let (research, outer) = project.update(cx, |m, cx| {
        m.command(cx, |p| {
            let research = p.manifest().research.clone();
            let outer = ["E", "F", "G", "H"]
                .map(|name| p.create_item(ItemKind::Text, name, Place::LastIn(research.clone())).unwrap());
            p.set_meta(&[research.clone(), folder.clone()], MetaChange::Portraits(true)).unwrap();
            (research, outer)
        })
    });
    let shown = |cx: &mut TestAppContext, id: &ItemId| win.shown(cx, selector("portrait", id));
    win.click_on(cx, "spine-collections");
    win.settle(cx);
    assert!(shown(cx, &outer[0]) && shown(cx, &inner[0]));
    win.click_on(cx, selector("collection.next_characters", &research));
    assert!(shown(cx, &outer[3]) && shown(cx, &inner[0]));
    assert!(!shown(cx, &outer[0]) && !shown(cx, &inner[3]));
    win.click_on(cx, selector("collection.next_characters", &folder));
    assert!(shown(cx, &outer[3]) && shown(cx, &inner[3]));
    project.update(cx, |m, cx| {
        m.command(cx, |p| p.move_items(std::slice::from_ref(&folder), Place::LastIn(p.manifest().manuscript.clone())))
            .unwrap();
    });
    win.settle(cx);
    assert!(shown(cx, &outer[3]));
    assert!(!win.shown(cx, selector("col-root", &folder)));
    project.update(cx, |m, cx| m.command(cx, |p| p.undo_with(&|_, _| None)).unwrap().unwrap());
    win.settle(cx);
    assert!(shown(cx, &inner[3]));
    win.close(cx);
}

#[gpui_kit::test]
fn cover_is_copied_and_character_portraits_follow_their_memos(cx: &mut TestAppContext) {
    use ruqoku_core::memos::{SEPARATOR, encode};

    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "novel", Template::WebNovel, WritingMode::Vertical, Lang::En).unwrap();
    let win = open(cx, &root);
    let project = win.project(cx);
    let person = project.update(cx, |m, cx| {
        m.command(cx, |p| {
            let characters = p.roots()[1].clone();
            p.rename(&characters, "Cast").unwrap();
            p.move_items(std::slice::from_ref(&characters), Place::Before(p.manifest().manuscript.clone())).unwrap();
            p.create_item(ItemKind::Text, "Aki", Place::LastIn(characters)).unwrap()
        })
    });
    let tab = win.bounds_of(cx, "spine-collections");
    win.click_on(cx, "spine-collections");
    win.settle(cx);
    assert_eq!(tab, win.bounds_of(cx, "spine-collections"));
    let bytes = png(40, 60);
    let path = dir.path().join("cover.png");
    fs::write(&path, &bytes).unwrap();
    win.click_on(cx, "project-cover");
    let chosen = path.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    win.settle(cx);
    let name = project.read_with(cx, |m, _| m.project().manifest().cover.clone().unwrap());
    fs::remove_file(path).unwrap();
    let bad = dir.path().join("invalid.png");
    fs::write(&bad, b"not an image").unwrap();
    win.click_on(cx, "project-cover");
    cx.simulate_path_prompt_response(move |_| Some(vec![bad]));
    win.settle(cx);
    assert_eq!(project.read_with(cx, |m, _| m.project().manifest().cover.clone()), Some(name.clone()));

    let image = selector("portrait-image", &person);
    assert!(!win.shown(cx, image));
    let notes = format!("Bio{SEPARATOR}{}", encode("Portrait", std::slice::from_ref(&name)));
    project.update(cx, |m, cx| m.save_plain(&person, TextKind::Notes, &notes, cx));
    win.settle(cx);
    assert!(win.shown(cx, image));
    project.update(cx, |m, cx| m.save_plain(&person, TextKind::Notes, "Bio", cx));
    win.settle(cx);
    assert!(!win.shown(cx, image));
    win.click_on(cx, selector("portrait", &person));
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(person)]);
    win.close(cx);

    let p = Project::open_unlocked(&root, Lang::En).unwrap();
    assert_eq!(p.manifest().cover.as_ref(), Some(&name));
    assert_eq!(p.memo_image(&name).read().unwrap(), bytes);
}

#[gpui_kit::test]
fn collections_tab_and_webnovel_unfinished(cx: &mut TestAppContext) {
    use ruqoku_core::collections::CollectionRef;
    use ruqoku_ui::collections::CollectionsEvent;

    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "wn", Template::WebNovel, WritingMode::Vertical, Lang::En).unwrap();
    let win = open(cx, &root);

    win.click_on(cx, "spine-collections");
    win.redraw(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Collections);

    let project = win.project(cx);
    let collections = win.ws.read_with(cx, |ws, _| ws.collections().clone());

    let recent = collections.update(cx, |c, cx| {
        c.select_collection(CollectionRef::RecentlyEdited, cx);
        c.members(cx)
    });
    win.redraw(cx);
    let recent_after = collections.update(cx, |c, cx| c.members(cx));
    assert!(!recent_after.is_empty(), "Recently edited populates after background scan (before: {recent:?})");

    let (unfinished_id, ep1, done_status) = project.read_with(cx, |m, _| {
        let p = m.project();
        let col = p.collections().first().expect("web novel Unfinished collection").id.clone();
        let ep = p.manuscript_documents().into_iter().next().expect("Episode 1");
        let done = p.manifest().statuses.last().expect("Done status").id.clone();
        (col, ep, done)
    });
    let unfinished_ref = CollectionRef::User(unfinished_id.clone());
    win.ws(cx, |ws, w, cx| ws.show_sidebar(SidebarTab::Search, w, cx));
    win.settle(cx);
    win.click_on(cx, selector("search-rule", &unfinished_id));
    win.settle(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Collections);
    assert_eq!(collections.read_with(cx, |c, _| c.selected_collection().clone()), unfinished_ref);
    let members = collections.update(cx, |c, cx| c.members(cx));
    assert!(members.contains(&ep1), "Episode 1 starts unfinished");
    win.click_on(cx, selector("col-member", &ep1));
    assert_eq!(collections.read_with(cx, |c, _| c.selection()), vec![ep1.clone()]);

    project.update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&ep1), MetaChange::Status(Some(done_status.clone()))))
            .unwrap()
    });
    win.redraw(cx);
    let members_after_done = collections.update(cx, |c, cx| c.members(cx));
    assert!(!members_after_done.contains(&ep1), "marking Episode 1 Done removes it from Unfinished");
    assert!(collections.read_with(cx, |c, _| c.selection()).is_empty(), "hidden members leave the selection");

    project.update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&ep1), MetaChange::Status(None))).unwrap()
    });
    win.redraw(cx);
    let members_restored = collections.update(cx, |c, cx| c.members(cx));
    assert!(members_restored.contains(&ep1));

    for view in [ViewKind::Cards, ViewKind::Outline, ViewKind::Continuous] {
        collections.update(cx, |_, cx| {
            cx.emit(CollectionsEvent::OpenCollection { collection: unfinished_ref.clone(), view });
        });
        win.settle(cx);
        assert_eq!(win.pane(cx, 0).read_with(cx, |p, _| p.view_kind()), Some(view));
    }

    win.with(cx, |w, cx| {
        collections.read(cx).focus_handle(cx).focus(w, cx);
        frame(w, cx);
    });
    win.press(cx, "down");
    assert_eq!(collections.read_with(cx, |c, _| c.selection()), vec![ep1.clone()]);
    assert_eq!(win.inspected(cx), vec![ep1]);

    win.with(cx, |w, cx| {
        collections.update(cx, |c, cx| c.start_create_rules(w, cx));
        frame(w, cx);
    });
    let rule_inp = collections.read_with(cx, |c, _| c.editor_name_input().unwrap());
    win.with(cx, |w, cx| rule_inp.update(cx, |s, cx| s.set_value("Smart List", w, cx)));
    assert!(collections.update(cx, |c, cx| c.save_edit(cx)));
    win.redraw(cx);
    let created_id = match collections.read_with(cx, |c, _| c.selected_collection().clone()) {
        CollectionRef::User(id) => id,
        other => panic!("expected User collection selected, got {other:?}"),
    };
    assert!(matches!(
        project.read_with(cx, |m, _| m.project().collection(&created_id).map(|c| &c.kind).cloned()),
        Some(ruqoku_core::collections::CollectionKind::Rules { .. })
    ));

    win.close(cx);
}

#[gpui_kit::test]
fn collections_manual_crud_reorder_trash_and_delete(cx: &mut TestAppContext) {
    use ruqoku_core::collections::CollectionRef;

    let (f, win) = start(cx);
    let tree = win.tree(cx);
    let project = win.project(cx);
    let collections = win.ws.read_with(cx, |ws, _| ws.collections().clone());

    let col_id = tree.update(cx, |t, cx| t.new_collection_with(std::slice::from_ref(&f.a), cx)).expect("created");
    win.redraw(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Collections);
    assert_eq!(collections.read_with(cx, |c, _| c.selected_collection().clone()), CollectionRef::User(col_id.clone()));
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.a.clone()]);

    let notices = win.notice_texts(cx);
    let root = win.manuscript(cx);
    collections.update(cx, |c, cx| c.drop_on_collection(&col_id, &[root], cx));
    assert_eq!(win.notice_texts(cx), notices, "a root is not an existing member");
    collections.update(cx, |c, cx| c.drop_on_collection(&col_id, std::slice::from_ref(&f.b), cx));
    win.redraw(cx);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.a.clone(), f.b.clone()]);

    win.settle(cx);
    let row_a = selector("col-member", &f.a);
    let row_b = selector("col-member", &f.b);
    let from = win.bounds_of(cx, row_b).center();
    let to = win.bounds_of(cx, row_a).center() - point(px(0.0), px(5.0));
    details::carry(cx, &win, from, to);
    details::let_go(cx, &win, to);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.b.clone(), f.a.clone()]);
    assert_eq!(tree_titles(cx, &win), vec!["A", "B"], "reordering collection leaves manuscript order intact");

    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&f.b), cx));
    win.redraw(cx);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.a.clone()]);

    tree.update(cx, |t, cx| t.restore(std::slice::from_ref(&f.b), cx));
    win.redraw(cx);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.b.clone(), f.a.clone()]);

    let c_id = project.update(cx, |m, cx| {
        let ms = m.project().manifest().manuscript.clone();
        m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(ms))).unwrap()
    });
    tree.update(cx, |t, cx| t.add_to_collection(&col_id, std::slice::from_ref(&c_id), cx));
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.b.clone(), f.a.clone(), c_id.clone()]);
    win.settle(cx);
    win.click_on(cx, row_b);
    win.ctrl_click_on(cx, row_a);
    win.ctrl_click_on(cx, row_a);
    project.update(cx, |_, cx| cx.notify());
    win.press(cx, "down");
    assert_eq!(collections.read_with(cx, |c, _| c.selection()), vec![c_id.clone()]);
    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&c_id), cx));
    let ids = std::slice::from_ref(&c_id);
    project.update(cx, |m, cx| m.delete_planned(Some(ids), ids, cx).unwrap());
    win.redraw(cx);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.b.clone(), f.a.clone()]);

    collections.update(cx, |c, cx| c.remove_members(std::slice::from_ref(&f.a), cx));
    win.redraw(cx);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.b.clone()]);
    assert!(project.read_with(cx, |m, _| m.project().item(&f.a).is_some()));

    win.with(cx, |w, cx| {
        collections.read(cx).focus_handle(cx).focus(w, cx);
        frame(w, cx);
    });
    win.press(cx, "down");
    assert_eq!(collections.read_with(cx, |c, _| c.selection()), vec![f.b.clone()]);
    win.press(cx, "delete");
    assert!(collections.update(cx, |c, cx| c.members(cx)).is_empty());
    assert!(project.read_with(cx, |m, _| m.project().item(&f.b).is_some()));

    win.with(cx, |w, cx| {
        collections.update(cx, |c, cx| c.start_create_manual(w, cx));
        frame(w, cx);
    });
    assert!(collections.read_with(cx, |c, _| c.is_editing()));
    let inp = collections.read_with(cx, |c, _| c.editor_name_input().unwrap());
    win.with(cx, |w, cx| inp.update(cx, |s, cx| s.set_value("Favourites", w, cx)));
    assert!(collections.update(cx, |c, cx| c.save_edit(cx)));
    win.redraw(cx);
    let fav_id = match collections.read_with(cx, |c, _| c.selected_collection().clone()) {
        CollectionRef::User(id) => id,
        other => panic!("expected User collection selected, got {other:?}"),
    };
    assert_eq!(project.read_with(cx, |m, _| m.project().collection(&fav_id).map(|c| c.name.as_str()).unwrap().to_string()), "Favourites");

    win.with(cx, |w, cx| collections.update(cx, |c, cx| c.start_edit(&fav_id, w, cx)));
    collections.update(cx, |c, cx| c.drop_on_collection(&fav_id, std::slice::from_ref(&f.a), cx));
    let inp = collections.read_with(cx, |c, _| c.editor_name_input().unwrap());
    win.with(cx, |w, cx| inp.update(cx, |s, cx| s.set_value("Best", w, cx)));
    assert!(collections.update(cx, |c, cx| c.save_edit(cx)));
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.a.clone()], "renaming keeps a member added meanwhile");

    let (delete, cancel) = cx.update(|cx| (cx.t("inspector.delete"), cx.t("common.cancel")));
    win.with(cx, |w, cx| collections.update(cx, |c, cx| c.delete_collection(&fav_id, w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert!(project.read_with(cx, |m, _| m.project().collection(&fav_id).is_some()), "Cancel keeps it");
    win.with(cx, |w, cx| collections.update(cx, |c, cx| c.delete_collection(&fav_id, w, cx)));
    cx.run_until_parked();
    cx.simulate_prompt_answer(&delete);
    win.redraw(cx);
    assert!(project.read_with(cx, |m, _| m.project().collection(&fav_id).is_none()));
    assert_eq!(collections.read_with(cx, |c, _| c.selected_collection().clone()), CollectionRef::RecentlyEdited);

    win.close(cx);
}

#[gpui_kit::test]
fn items_dragged_from_the_tree_drop_on_a_collection(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let col_id = win.manual_collection(cx, "Batch", None, Vec::new());
    win.redraw(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Tree);

    let from = win.bounds_of(cx, selector("tr", &f.b)).center();
    let tab = win.bounds_of(cx, "spine-collections").center();
    details::carry(cx, &win, from, tab);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Collections, "the tab opens under the drag");

    let to = win.bounds_of(cx, selector("col-user", &col_id)).center();
    win.with(cx, |w, cx| {
        drag_to(w, cx, to);
        left_up(w, cx, to, 1);
    });
    cx.run_until_parked();
    assert_eq!(project.read_with(cx, |m, _| m.project().manual_collection_members(&col_id)), vec![f.b.clone()]);

    win.close(cx);
}

#[gpui_kit::test]
fn collections_restored_folders_bring_back_the_modified_times_of_their_children(cx: &mut TestAppContext) {
    use ruqoku_core::collections::CollectionRef;

    setup(cx);
    let f = fixture();
    let folder = {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let folder = p.create_item(ItemKind::Folder, "Chapter", Place::LastIn(ms)).unwrap();
        p.move_items(std::slice::from_ref(&f.a), Place::LastIn(folder.clone())).unwrap();
        p.move_to_trash(std::slice::from_ref(&folder)).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        folder
    };
    let win = open(cx, &f.root);
    let project = win.project(cx);
    let recent = |cx: &mut TestAppContext| {
        project.update(cx, |m, cx| m.collection_members(&CollectionRef::RecentlyEdited, cx));
        cx.run_until_parked();
        project.update(cx, |m, cx| m.collection_members(&CollectionRef::RecentlyEdited, cx))
    };
    assert!(!recent(cx).contains(&f.a));
    project.update(cx, |m, cx| m.command(cx, |p| p.restore_from_trash(&[folder])).unwrap());
    assert!(recent(cx).contains(&f.a));
    win.close(cx);
}

#[gpui_kit::test]
fn collections_share_pending_reads_but_not_between_different_rules(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, CollectionRef, MatchMode, Rule, TextRuleField, TextRuleOp};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let rules = |field| CollectionKind::Rules {
        match_mode: MatchMode::All,
        rules: vec![Rule::Text { field, op: TextRuleOp::Contains, value: "一".into() }],
    };
    let col = project.update(cx, |m, cx| {
        m.save_plain(&f.b, TextKind::Synopsis, "一", cx);
        let id = m.create_collection("One", None, rules(TextRuleField::Text), cx).unwrap();
        let old = m.read_collections(cx).pop().unwrap();
        assert!(old.same_channel(&m.read_collections(cx).pop().unwrap()));
        m.update_collection(&id, "One", None, rules(TextRuleField::Synopsis), cx).unwrap();
        assert!(!old.same_channel(&m.read_collections(cx).pop().unwrap()));
        CollectionRef::User(id)
    });
    cx.run_until_parked();
    assert_eq!(project.update(cx, |m, cx| m.collection_members(&col, cx)), vec![f.b.clone()]);
    win.open_item(cx, &f.a);
    win.type_text(cx, "一");
    assert!(project.update(cx, |m, cx| m.read_collections(cx)).is_empty(), "typing does not reread synopses");
    project.update(cx, |m, cx| {
        m.save_plain(&f.a, TextKind::Synopsis, "一", cx);
        m.read_collections(cx);
    });
    cx.run_until_parked();
    assert_eq!(project.update(cx, |m, cx| m.collection_members(&col, cx)), vec![f.a, f.b]);
    win.close(cx);
}

#[gpui_kit::test]
fn collections_rule_based_live_and_disk_eval(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{
        CollectionKind, CollectionRef, MatchMode, NumCompareOp, Rule, TextRuleField, TextRuleOp,
    };
    use ruqoku_core::project::{Replacement, Text};

    let (f, win) = start(cx);
    let project = win.project(cx);
    assert!(project.read_with(cx, |m, _| m.open_doc(&f.a).is_none()), "A is closed");

    let text_col = project
        .update(cx, |m, cx| {
            m.create_collection(
                "Long or Matching",
                Some("#3b82f6".into()),
                CollectionKind::Rules {
                    match_mode: MatchMode::All,
                    rules: vec![
                        Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: "一二".into() },
                        Rule::Characters { op: NumCompareOp::Gt, value: 2 },
                    ],
                },
                cx,
            )
        })
        .unwrap();
    let col_ref = CollectionRef::User(text_col);
    let _ = project.update(cx, |m, cx| m.collection_members(&col_ref, cx));
    win.redraw(cx);
    assert_eq!(project.update(cx, |m, cx| m.collection_members(&col_ref, cx)), vec![f.a.clone()]);

    let before = project.read_with(cx, |m, cx| m.current_body(&f.a, cx)).unwrap();
    let replaced = Replacement::new(
        f.a.clone(),
        None,
        vec![(TextKind::Body, Text::Body(before), Text::Body(notation::read_document("一二")))],
    );
    project.update(cx, |m, cx| m.replace(&[replaced], cx)).unwrap();
    let _ = project.update(cx, |m, cx| m.collection_members(&col_ref, cx));
    cx.run_until_parked();
    assert!(
        project.update(cx, |m, cx| m.collection_members(&col_ref, cx)).is_empty(),
        "a closed document's count follows Replace in Project"
    );

    let syn_col = project
        .update(cx, |m, cx| {
            m.create_collection(
                "Has Mystery",
                None,
                CollectionKind::Rules {
                    match_mode: MatchMode::All,
                    rules: vec![Rule::Text {
                        field: TextRuleField::Synopsis,
                        op: TextRuleOp::Contains,
                        value: "謎".into(),
                    }],
                },
                cx,
            )
        })
        .unwrap();
    let syn_ref = CollectionRef::User(syn_col);
    let pane = win.pane(cx, 0);
    win.open_collection_cards(cx, &pane, syn_ref.clone(), CardArrangement::Grid);
    win.redraw(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().unwrap().clone());
    assert!(cards.read_with(cx, |v, _| v.cards().is_empty()));

    project.update(cx, |m, cx| m.save_plain(&f.b, TextKind::Synopsis, "深い謎がある", cx));
    win.redraw(cx);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), [f.b.clone()]);
    assert_eq!(project.update(cx, |m, cx| m.collection_members(&syn_ref, cx)), vec![f.b.clone()]);
    project.update(cx, |m, cx| m.save_plain(&f.b, TextKind::Synopsis, "解決", cx));
    win.redraw(cx);
    assert!(cards.read_with(cx, |v, _| v.cards().is_empty()));

    let recent = project.update(cx, |m, cx| m.collection_members(&CollectionRef::RecentlyEdited, cx));
    assert!(recent.contains(&f.b));

    win.close(cx);
}

fn school_story(cx: &mut TestAppContext, a: &str) -> (Fixture, ItemId, ItemId) {
    let f = fixture_with(cx, a, "四五");
    let (_, pages) = name_pages(&f, &["転校生", "僕"]);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_text(&pages[1], notation::read_document("転校生は隣の席。"), Vec::new());
    p.queue().flush(Duration::from_secs(5)).unwrap();
    (f, pages[0].clone(), pages[1].clone())
}

#[gpui_kit::test]
fn a_collection_rule_gathers_the_documents_that_name_a_page(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, Rule};
    let (f, girl, boy) = school_story(cx, "転校生が来た。");
    let win = open(cx, &f.root);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "spine-collections");
    let collections = win.ws.read_with(cx, |ws, _| ws.collections().clone());
    win.with(cx, |w, cx| collections.update(cx, |c, cx| c.start_create_rules(w, cx)));
    let name = collections.read_with(cx, |c, _| c.editor_name_input().unwrap());
    win.with(cx, |w, cx| name.update(cx, |s, cx| s.set_value("転校生の場面", w, cx)));
    win.with(cx, frame);
    win.click_on(cx, "col-rule-field-0");
    assert!(win.a11y(cx).contains("\"Names in text\""), "a rule can look at the names a text holds");
    win.point_at(cx, 1.0, 1.0);
    win.press(cx, &["down"; 8].join(" "));
    win.press(cx, "enter");
    assert!(collections.update(cx, |c, cx| c.save_edit(cx)), "the first name page is chosen to begin with");
    let project = win.project(cx);
    let rules = project.read_with(cx, |m, _| match &m.project().collections().last().unwrap().kind {
        CollectionKind::Rules { rules, .. } => rules.clone(),
        CollectionKind::Manual { .. } => panic!("a rule-based collection"),
    });
    assert_eq!(rules, [Rule::Names { page: girl.clone() }]);

    let members = |cx: &mut TestAppContext| {
        collections.update(cx, |c, cx| c.members(cx));
        win.redraw(cx);
        collections.update(cx, |c, cx| c.members(cx))
    };
    assert_eq!(members(cx), [f.a.clone(), boy.clone()], "the episode and the page whose texts name her");

    win.open_item(cx, &f.b);
    win.type_text(cx, "転校生");
    assert_eq!(members(cx), [f.a.clone(), boy.clone()], "not while the text is being typed");
    win.wait(cx, 1000);
    assert_eq!(members(cx), [f.a.clone(), f.b.clone(), boy.clone()], "once it rests");

    let aliases =
        PageNames { aliases: vec![Alias { text: "転校生".into(), ..Alias::default() }], ..PageNames::default() };
    let girl_only = std::slice::from_ref(&girl);
    project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(girl_only, MetaChange::Names(aliases))).unwrap());
    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&girl, "澪")).unwrap());
    assert_eq!(members(cx), [f.a.clone(), f.b.clone(), boy.clone()], "the rule follows the page as it is renamed");

    project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(girl_only)).unwrap());
    assert!(members(cx).is_empty(), "a page in the Trash is named nowhere");
    win.close(cx);
}

fn read_before(tree: &str, a: &str, b: &str) -> bool {
    let at = |s: &str| tree.find(&format!("\"label\": \"{s}\"")).unwrap_or_else(|| panic!("{s} is not read"));
    at(a) < at(b)
}

#[gpui_kit::test]
fn the_related_tab_lists_where_a_name_page_is_named(cx: &mut TestAppContext) {
    let (f, girl, _) = school_story(cx, "転校生が来た。\n僕と転校生。");
    let (_, tokyo) = name_pages(&f, &["東京"]);
    let win = open(cx, &f.root);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &girl);
    win.with(cx, |w, cx| w.dispatch_action(cx.build_action("ruqoku::OpenRelated", None).unwrap(), cx));
    assert!(win.a11y(cx).contains("Looking through the project…"), "it says it is looking");
    cx.run_until_parked();
    let tree = win.a11y(cx);
    assert!(!tree.contains("Looking through the project…"));
    assert!(tree.contains("\"label\": \"3 times in 2 documents\""), "how often and where");
    assert!(read_before(&tree, "原稿", "A　2 times"), "the Manuscript's documents first");
    assert!(read_before(&tree, "A　2 times", "Elsewhere") && read_before(&tree, "Elsewhere", "僕　1 time"));
    assert!(!win.shown(cx, "related-place-0-0"), "the places are folded away");

    win.click_on(cx, "related-doc-0");
    let tree = win.a11y(cx);
    assert!(tree.contains("\"expanded\": true"), "the document opens to the places it names her");
    assert!(read_before(&tree, "転校生が来た。", "僕と転校生。"));
    assert!(!win.shown(cx, "related-place-1-0"), "only under the document opened");
    win.click_on(cx, "related-place-0-1");
    assert_eq!(win.items(cx), [Some(girl.clone()), Some(f.a.clone())], "the place opens beside the page");
    let beside = win.pane(cx, 1);
    assert_eq!(selected(cx, &beside), ((1, 6), (1, 15)), "at the name");
    assert_eq!(win.active(cx), 0, "and the page stays where the writer is");

    win.open_item(cx, &tokyo[0]);
    cx.run_until_parked();
    assert!(win.a11y(cx).contains("\"label\": \"No document names 東京.\""));
    win.close(cx);
}

#[gpui_kit::test]
fn the_related_tab_lists_the_name_pages_a_document_names(cx: &mut TestAppContext) {
    let (f, girl, _) = school_story(cx, "転校生が来た。\n僕と転校生。");
    let win = open(cx, &f.root);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(cx.build_action("ruqoku::OpenRelated", None).unwrap(), cx));
    cx.run_until_parked();
    let tree = win.a11y(cx);
    assert!(tree.contains("\"label\": \"2 name pages\""));
    assert!(read_before(&tree, "転校生　2 times", "僕　1 time"), "in the order the text first names them");

    win.click_on(cx, "related-page-0");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(girl.clone())], "the page opens beside the document");
    assert_eq!(win.active(cx), 0);
    win.click_on(cx, "related-first-1");
    let pane = win.pane(cx, 0);
    assert_eq!(selected(cx, &pane), ((1, 0), (1, 3)), "where the text first names him");
    assert!(win.editor_focused(cx, 0), "ready to write there");

    win.type_text(cx, "転校生");
    assert!(win.a11y(cx).contains("\"label\": \"転校生　2 times\""), "not while the text is being typed");
    win.wait(cx, 1000);
    let tree = win.a11y(cx);
    assert!(tree.contains("\"label\": \"転校生　3 times\""), "once it rests");
    assert!(tree.contains("\"label\": \"1 name page\"") && !tree.contains("僕　"), "and he is named no more");
    win.close(cx);
}

#[gpui_kit::test]
fn the_related_tab_keeps_its_place_as_a_document_opens_and_folds(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        for i in 0..40 {
            let id = p.create_item(ItemKind::Text, &format!("第{i}話"), Place::LastIn(ms.clone())).unwrap();
            p.save_text(&id, notation::read_document("転校生が来た。\n転校生が笑った。"), Vec::new());
        }
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let (_, pages) = name_pages(&f, &["転校生"]);
    let win = open(cx, &f.root);
    win.open_item(cx, &pages[0]);
    win.with(cx, |w, cx| w.dispatch_action(cx.build_action("ruqoku::OpenRelated", None).unwrap(), cx));
    cx.run_until_parked();
    win.settle(cx);
    let doc = |i| selector("related-doc", i);
    let at = win.bounds_of(cx, doc(0)).center();
    win.point_at(cx, at.x.as_f32(), at.y.as_f32());
    for _ in 0..12 {
        wheel(cx, &win, (at.x.as_f32(), at.y.as_f32()));
    }
    assert!(!win.shown(cx, doc(0)), "the list is scrolled down");
    let k = (1..39).find(|&i| win.shown(cx, doc(i))).expect("a document in view") + 1;

    win.click_on(cx, doc(k));
    win.settle(cx);
    let place: &'static str = format!("related-place-{k}-0").leak();
    assert!(win.shown(cx, place), "the document lists its places");
    assert!(win.shown(cx, doc(k)) && !win.shown(cx, doc(0)), "and the list stays where it was");
    win.click_on(cx, doc(k));
    win.settle(cx);
    assert!(!win.shown(cx, place), "the places fold away");
    assert!(win.shown(cx, doc(k)) && !win.shown(cx, doc(0)), "and the list still stays where it was");
    win.close(cx);
}

#[gpui_kit::test]
fn the_places_under_a_document_follow_its_text(cx: &mut TestAppContext) {
    let (f, girl, _) = school_story(cx, "転校生が来た。");
    let win = open(cx, &f.root);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_items(std::slice::from_ref(&girl), cx));
    cx.run_until_parked();
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Related, w, cx)));
    win.settle(cx);
    win.click_on(cx, "related-doc-0");
    win.settle(cx);
    assert!(win.a11y(cx).contains("\"label\": \"転校生が来た。\""), "A's place, as A's text has it");

    let a = win.doc(cx, 0);
    win.with(cx, |_, cx| a.update(cx, |m, cx| m.reset(notation::read_document("昨日、転校生と話した。"), cx)));
    win.wait(cx, 1000);
    let tree = win.a11y(cx);
    assert!(tree.contains("\"label\": \"昨日、転校生と話した。\""), "the place as the text has it now");
    assert!(!tree.contains("転校生が来た。"), "and not as it had it");
    win.close(cx);
}

#[gpui::test]
fn the_related_command_gives_its_list_the_keyboard(cx: &mut TestAppContext) {
    let (f, girl, _) = school_story(cx, "転校生が来た。");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let before = text(cx, &doc);
    win.choose_finder(cx, FinderKind::Commands, "Related");
    win.settle(cx);
    win.type_text(cx, "x");
    assert_eq!(text(cx, &doc), before, "typing doesn't reach the manuscript");
    win.press(cx, "down enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(girl)], "the arrows and Enter open the first name page");
    win.close(cx);
}

#[gpui::test]
fn the_project_foreshadowing_is_walked_with_the_keyboard(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Comment, Kind, sort_comments};
    let text = (0..40).map(|i| format!("鍵{i}を拾った。")).collect::<Vec<_>>().join("\n");
    let f = fixture_with(cx, &text, "四五");
    let doc = notation::read_document(&text);
    let key = "鍵".len();
    let mut notes: Vec<Comment> = (0..40)
        .map(|i| Comment::new(&doc, Pos::new(i, 0)..Pos::new(i, key), Kind::FORESHADOWING, format!("伏線{i}")))
        .collect();
    sort_comments(&mut notes);
    write_comments(&f, &[(&f.a, &notes)]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.b);
    win.settle(cx);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ShowForeshadowing), cx));
    draw_revealed_tree_and_dispatch(cx, &win);
    win.settle(cx);
    for _ in 0..5 {
        win.tab_from_button(cx);
    }
    assert!(win.shown(cx, "planted-0") && !win.shown(cx, "planted-39"));
    win.press(cx, "end");
    win.settle(cx);
    assert!(win.shown(cx, "planted-39") && !win.shown(cx, "planted-0"), "End goes to the last note, far below");
    win.press(cx, "home");
    win.settle(cx);
    assert!(win.shown(cx, "planted-0") && !win.shown(cx, "planted-39"), "Home goes back to the first");
    win.press(cx, "end up enter");
    win.settle(cx);
    let pane = win.panes(cx).into_iter().find(|p| p.read_with(cx, |p, _| p.item() == Some(&f.a))).expect("A open");
    assert_eq!(selected(cx, &pane), ((38, 0), (38, key)), "Enter goes to the note the keys are on");
    win.close(cx);
}

#[gpui_kit::test]
fn collections_search_results_and_save_as_collection(cx: &mut TestAppContext) {
    use ruqoku_core::collections::CollectionRef;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let collections = win.ws.read_with(cx, |ws, _| ws.collections().clone());

    win.with(cx, |w, cx| search.update(cx, |s, cx| s.set_query("四五", w, cx)));
    win.redraw(cx);
    assert_eq!(
        project.update(cx, |m, cx| m.collection_members(&CollectionRef::SearchResults, cx)),
        vec![f.b.clone()]
    );

    let manual_id = search.update(cx, |s, cx| s.save_as_manual_collection(cx)).expect("manual saved");
    win.redraw(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Collections);
    assert_eq!(
        collections.read_with(cx, |c, _| c.selected_collection().clone()),
        CollectionRef::User(manual_id.clone())
    );
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.b.clone()]);

    let rule_id = search.update(cx, |s, cx| s.save_as_rule_collection(cx)).expect("rule saved");
    win.redraw(cx);
    assert_eq!(
        collections.read_with(cx, |c, _| c.selected_collection().clone()),
        CollectionRef::User(rule_id.clone())
    );
    let _ = collections.update(cx, |c, cx| c.members(cx));
    win.redraw(cx);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.b.clone()]);

    project.update(cx, |m, cx| m.save_plain(&f.a, TextKind::Synopsis, "四五の話", cx));
    let _ = collections.update(cx, |c, cx| c.members(cx));
    win.redraw(cx);
    assert_eq!(collections.update(cx, |c, cx| c.members(cx)), vec![f.a.clone(), f.b.clone()]);

    win.with(cx, |w, cx| search.update(cx, |s, cx| s.set_query("", w, cx)));
    win.redraw(cx);
    assert!(project.update(cx, |m, cx| m.collection_members(&CollectionRef::SearchResults, cx)).is_empty());

    win.close(cx);
}

#[gpui_kit::test]
fn collections_native_views_order_no_descendants_and_manual_reorder(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionRef, Subject};
    use ruqoku_core::outline::OutlineColumn;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);

    let (ch, child, c_doc) = project.update(cx, |m, cx| {
        let ch = m.command(cx, |p| p.create_item(ItemKind::Folder, "Ch", Place::LastIn(ms.clone()))).unwrap();
        let child = m.command(cx, |p| p.create_item(ItemKind::Text, "Child", Place::LastIn(ch.clone()))).unwrap();
        let c_doc = m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(ms.clone()))).unwrap();
        m.project().save_text(&ch, notation::read_document("序"), Vec::new());
        m.project().save_text(&child, notation::read_document("子文"), Vec::new());
        m.project().save_text(&c_doc, notation::read_document("六七八"), Vec::new());
        m.queue().flush(Duration::from_secs(5)).unwrap();
        m.ensure_counted(&[ch.clone(), child.clone(), c_doc.clone()], cx);
        (ch, child, c_doc)
    });
    cx.run_until_parked();

    let col_id =
        win.manual_collection(cx, "Act One", Some("#e5534b".into()), vec![f.b.clone(), ch.clone(), f.a.clone()]);
    let col_ref = CollectionRef::User(col_id.clone());
    let col_subject = Subject::Collection(col_ref.clone());

    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_collection(col_ref.clone(), ViewKind::Editor, w, cx)));
    win.redraw(cx);

    assert_eq!(
        pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())),
        (Some(ViewKind::Continuous), Some(col_subject.clone()))
    );
    assert_eq!(
        source_ids(cx, &pane),
        vec![f.b.clone(), ch.clone(), f.a.clone()],
        "exact manual order, no descendants pulled in"
    );
    assert_eq!(pane.update(cx, |p, cx| p.count(cx).0), 6, "B(2) + Ch(1) + A(3), without Child");

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.view_board(ViewKind::Cards, w, cx)));
    win.redraw(cx);
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Cards), Some(col_subject.clone())));
    let cards = pane.read_with(cx, |p, _| p.cards().expect("cards view").clone());
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.b.clone(), ch.clone(), f.a.clone()]);
    assert!(!cards.read_with(cx, |v, _| v.is_single_container()));
    assert_eq!(cards.update(cx, |v, cx| v.footer_stats(cx)), (3, 6, 0), "collection Cards footer excludes descendants");

    win.with(cx, |w, cx| cards.update(cx, |v, cx| v.new_card(w, cx)));
    assert_eq!(cards.read_with(cx, |v, _| v.cards().len()), 3);

    cards.update(cx, |v, cx| v.drop_items(Some((&f.b, DropAt::Before)), std::slice::from_ref(&f.a), cx));
    win.redraw(cx);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone(), ch.clone()]);
    assert_eq!(
        project.read_with(cx, |m, _| m.project().manual_collection_members(&col_id)),
        vec![f.a.clone(), f.b.clone(), ch.clone()]
    );
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a.clone(), f.b.clone(), ch.clone(), c_doc.clone()],
        "manuscript order untouched"
    );

    cards.update(cx, |v, cx| v.drop_items(Some((&ch, DropAt::Before)), std::slice::from_ref(&c_doc), cx));
    win.redraw(cx);
    assert_eq!(
        cards.read_with(cx, |v, _| v.cards().to_vec()),
        vec![f.a.clone(), f.b.clone(), c_doc.clone(), ch.clone()]
    );

    cards.update(cx, |v, cx| v.drop_items(Some((&ch, DropAt::Into)), std::slice::from_ref(&c_doc), cx));
    win.redraw(cx);
    assert_eq!(project.read_with(cx, |m, _| m.project().item(&c_doc).unwrap().parent.clone()), Some(ms.clone()));
    assert_eq!(
        cards.read_with(cx, |v, _| v.cards().to_vec()),
        vec![f.a.clone(), f.b.clone(), ch.clone(), c_doc.clone()]
    );

    cards.update(cx, |v, cx| v.remove_from_collection(std::slice::from_ref(&c_doc), cx));
    win.redraw(cx);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone(), ch.clone()]);
    assert!(project.read_with(cx, |m, _| m.project().item(&c_doc).is_some()));

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.view_board(ViewKind::Outline, w, cx)));
    win.redraw(cx);
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Outline), Some(col_subject.clone())));
    let outline = pane.read_with(cx, |p, _| p.outline().expect("outline view").clone());
    let rows = outline.read_with(cx, |v, _| v.rows().to_vec());
    assert_eq!(rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(), vec![f.a.clone(), f.b.clone(), ch.clone()]);
    for r in &rows {
        assert_eq!(r.depth, 0);
        assert!(!r.has_children);
        assert!(!r.expanded);
        assert_eq!(r.total_chars, r.own_chars);
    }
    let totals = outline.read_with(cx, |v, _| v.totals());
    assert_eq!((totals.item_count, totals.total_chars), (3, 6), "Outline totals exclude Child");

    outline.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&ch), cx));
    win.redraw(cx);
    assert_eq!(
        outline.read_with(cx, |v, _| v.rows().iter().map(|r| r.id.clone()).collect::<Vec<_>>()),
        vec![ch.clone(), f.a.clone(), f.b.clone()]
    );
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a.clone(), f.b.clone(), ch.clone(), c_doc.clone()],
        "manuscript order still untouched"
    );

    outline.update(cx, |v, cx| v.cycle_sort(OutlineColumn::Title, cx));
    outline.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&f.b), cx));
    outline.update(cx, |v, cx| v.clear_sort(cx));
    assert_eq!(
        project.read_with(cx, |m, _| m.project().manual_collection_members(&col_id)),
        vec![ch.clone(), f.a.clone(), f.b.clone()]
    );

    outline.update(cx, |v, cx| v.remove_from_collection(std::slice::from_ref(&ch), cx));
    win.redraw(cx);
    assert_eq!(
        outline.read_with(cx, |v, _| v.rows().iter().map(|r| r.id.clone()).collect::<Vec<_>>()),
        vec![f.a.clone(), f.b.clone()]
    );
    assert!(project.read_with(cx, |m, _| m.project().item(&ch).is_some()));

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.toggle_view(w, cx)));
    win.redraw(cx);
    assert_eq!(
        pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())),
        (Some(ViewKind::Continuous), Some(col_subject))
    );
    assert_eq!(source_ids(cx, &pane), vec![f.a.clone(), f.b.clone()]);
    assert!(project.read_with(cx, |m, _| m.project().item(&child).is_some()));

    win.close(cx);
}

#[gpui_kit::test]
fn collections_rule_based_views_readonly_and_live_updates(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, CollectionRef, MatchMode, RefRuleOp, Rule, Subject};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let draft_id = project.update(cx, |m, cx| m.add_value(ValueKind::Status, "Draft", "#3b82f6", cx));
    let done_id = project.update(cx, |m, cx| m.add_value(ValueKind::Status, "Done", "#10b981", cx));

    let rule_col_id = project
        .update(cx, |m, cx| {
            m.create_collection(
                "Drafts",
                Some("#3b82f6".into()),
                CollectionKind::Rules {
                    match_mode: MatchMode::All,
                    rules: vec![Rule::Status(RefRuleOp::Is(draft_id.clone()))],
                },
                cx,
            )
        })
        .unwrap();
    let rule_ref = CollectionRef::User(rule_col_id);

    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_collection(rule_ref.clone(), ViewKind::Continuous, w, cx)));
    win.redraw(cx);
    assert_eq!(pane.read_with(cx, |p, _| p.pane_subject()), Some(Subject::Collection(rule_ref.clone())));
    assert!(pane.read_with(cx, |p, _| p.editor().is_none()), "starts empty");

    project.update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(&[f.a.clone(), f.b.clone()], MetaChange::Status(Some(draft_id.clone())))).unwrap()
    });
    win.redraw(cx);
    assert_eq!(source_ids(cx, &pane), vec![f.a.clone(), f.b.clone()]);

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.view_board(ViewKind::Cards, w, cx)));
    win.redraw(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().expect("cards").clone());
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone()]);

    cards.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&f.b), cx));
    win.redraw(cx);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.a.clone(), f.b.clone()], "rule Cards read-only");

    project.update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), MetaChange::Status(Some(done_id.clone())))).unwrap()
    });
    win.redraw(cx);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.b.clone()], "A leaves Cards live");

    project.update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), MetaChange::Status(Some(draft_id.clone())))).unwrap()
    });
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.view_board(ViewKind::Outline, w, cx)));
    win.redraw(cx);
    let outline = pane.read_with(cx, |p, _| p.outline().expect("outline").clone());
    assert_eq!(
        outline.read_with(cx, |v, _| v.rows().iter().map(|r| r.id.clone()).collect::<Vec<_>>()),
        vec![f.a.clone(), f.b.clone()]
    );

    outline.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&f.b), cx));
    win.redraw(cx);
    assert_eq!(
        outline.read_with(cx, |v, _| v.rows().iter().map(|r| r.id.clone()).collect::<Vec<_>>()),
        vec![f.a.clone(), f.b.clone()],
        "rule Outline drag-reorder disabled"
    );

    project.update(cx, |m, cx| {
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.b), MetaChange::Status(Some(done_id)))).unwrap()
    });
    win.redraw(cx);
    assert_eq!(
        outline.read_with(cx, |v, _| v.rows().iter().map(|r| r.id.clone()).collect::<Vec<_>>()),
        vec![f.a.clone()],
        "B leaves Outline live"
    );

    win.close(cx);
}

#[gpui_kit::test]
fn collections_nav_history_deletion_and_restart_persistence(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionRef, Subject};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let col_id = win.manual_collection(cx, "Bookmarks", Some("#10b981".into()), vec![f.b.clone(), f.a.clone()]);
    let col_ref = CollectionRef::User(col_id.clone());
    let col_subject = Subject::Collection(col_ref.clone());

    let pane = win.pane(cx, 0);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_collection(col_ref.clone(), ViewKind::Continuous, w, cx)));
    cx.run_until_parked();
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.view_board(ViewKind::Cards, w, cx)));
    cx.run_until_parked();
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.view_board(ViewKind::Outline, w, cx)));
    win.redraw(cx);

    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Outline), Some(col_subject.clone())));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.go(false, w, cx)));
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Cards), Some(col_subject.clone())));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.go(false, w, cx)));
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Continuous), Some(col_subject.clone())));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.go(false, w, cx)));
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Editor), Some(Subject::Items(vec![f.a.clone()]))));

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.go(true, w, cx)));
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Continuous), Some(col_subject.clone())));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.go(true, w, cx)));
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Cards), Some(col_subject.clone())));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.go(true, w, cx)));
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (Some(ViewKind::Outline), Some(col_subject.clone())));

    project.update(cx, |m, cx| m.delete_collection(&col_id, cx).unwrap());
    win.redraw(cx);
    assert_eq!(pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (None, None));
    assert!(pane.read_with(cx, |p, _| p.can_go_back()), "Editor(A) remains in history");
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.go(false, w, cx)));
    cx.run_until_parked();
    assert_eq!(
        pane.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())),
        (Some(ViewKind::Editor), Some(Subject::Items(vec![f.a.clone()]))),
        "deleted collection entries were pruned from NavHistory"
    );

    let kept_id = win.manual_collection(cx, "Persisted", None, vec![f.b.clone(), f.a.clone()]);
    let kept_ref = CollectionRef::User(kept_id.clone());
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_collection(kept_ref.clone(), ViewKind::Cards, w, cx)));
    win.redraw(cx);
    win.close(cx);

    let win2 = open(cx, &f.root);
    let pane2 = win2.pane(cx, 0);
    assert_eq!(
        pane2.read_with(cx, |p, _| (p.view_kind(), p.pane_subject())),
        (Some(ViewKind::Cards), Some(Subject::Collection(kept_ref)))
    );
    let cards2 = pane2.read_with(cx, |p, _| p.cards().expect("restored cards").clone());
    assert_eq!(cards2.read_with(cx, |v, _| v.cards().to_vec()), vec![f.b.clone(), f.a.clone()]);
    win2.close(cx);

    {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        p.delete_collection(&kept_id).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win3 = open(cx, &f.root);
    assert_eq!(win3.pane(cx, 0).read_with(cx, |p, _| (p.view_kind(), p.pane_subject())), (None, None));
    win3.close(cx);
}

#[gpui_kit::test]
fn collections_copy_for_posting_and_export(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, CollectionRef, MatchMode, Rule, TextRuleField, TextRuleOp};
    use ruqoku_core::export::{Heading, Scope, Split, Titles};
    use ruqoku_ui::actions::CopyPlainText;

    setup(cx);
    let f = fixture();
    let (col1_id, col2_id, col3_id) = {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
        let ch = p.create_item(ItemKind::Folder, "Ch", Place::LastIn(ms.clone())).unwrap();
        let child = p.create_item(ItemKind::Text, "Child", Place::LastIn(ch.clone())).unwrap();
        let excluded = p.create_item(ItemKind::Text, "Excluded", Place::LastIn(ms.clone())).unwrap();
        let res_doc = p.create_item(ItemKind::Text, "ResearchDoc", Place::LastIn(research)).unwrap();
        p.save_text(&ch, notation::read_document("序"), Vec::new());
        p.save_text(&child, notation::read_document("子文"), Vec::new());
        p.save_text(&excluded, notation::read_document("除外"), Vec::new());
        p.save_text(&res_doc, notation::read_document("資料"), Vec::new());
        p.set_meta(std::slice::from_ref(&excluded), MetaChange::IncludeInExport(false)).unwrap();
        let col1 = p
            .create_collection(
                "Posting Batch",
                None,
                CollectionKind::Manual {
                    items: vec![f.b.clone(), res_doc.clone(), excluded.clone(), ch.clone(), f.a.clone()],
                },
            )
            .unwrap();
        let col2 = p
            .create_collection("Only A", None, CollectionKind::Manual { items: vec![f.a.clone()] })
            .unwrap();
        let text_rule = Rule::Text { field: TextRuleField::Text, op: TextRuleOp::Contains, value: "子文".into() };
        let col3 = p
            .create_collection("Has 子文", None, CollectionKind::Rules { match_mode: MatchMode::All, rules: vec![text_rule] })
            .unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        (col1, col2, col3)
    };

    let win = open(cx, &f.root);
    let pane = win.pane(cx, 0);
    let col1_ref = CollectionRef::User(col1_id.clone());

    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_collection(col1_ref.clone(), ViewKind::Continuous, w, cx);
            p.focus(w, cx);
        });
    });
    win.redraw(cx);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(CopyPlainText), cx));
    cx.run_until_parked();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("四五\n\n序\n\n一二三"),
        "manual order, skips descendants, research, and excluded items"
    );

    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(String::new())));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.view_board(ViewKind::Cards, w, cx)));
    win.redraw(cx);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(CopyPlainText), cx));
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("四五\n\n序\n\n一二三"));

    win.press(cx, "ctrl-shift-e");
    let dialog = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.export_dialog().cloned());
    let names = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        dialog(cx)
            .expect("export dialog open")
            .read_with(cx, |d, cx| d.pending(cx).expect("files ready").output.names())
    };
    assert_eq!(
        dialog(cx).unwrap().read_with(cx, |d, _| d.choice().scope.clone()),
        Scope::Collection(col1_id.clone()),
        "defaults to active pane's user collection"
    );
    assert_eq!(
        dialog(cx).unwrap().read_with(cx, |d, _| d.collections().to_vec()),
        vec![
            (col1_id.clone(), "Posting Batch".to_string()),
            (col2_id.clone(), "Only A".to_string()),
            (col3_id.clone(), "Has 子文".to_string())
        ]
    );
    assert_eq!(
        names(cx),
        vec!["01_B.txt", "02_Ch.txt", "03_A.txt"],
        "manual order, skips research, excluded, and descendants"
    );
    dialog(cx).unwrap().update(cx, |d, cx| {
        d.choose(cx, |c| {
            c.files.titles = Titles::Every;
            c.files.heading = Heading::ChapterArabic;
        });
        d.peek(1, cx);
    });
    cx.run_until_parked();
    assert_eq!(dialog(cx).unwrap().read_with(cx, |d, _| d.opening().unwrap()), ["第2章", "", "序"]);
    dialog(cx).unwrap().update(cx, |d, cx| {
        d.peek(9, cx);
        d.choose(cx, |c| c.files.titles = Titles::Omit);
    });
    win.settle(cx);
    assert_eq!(dialog(cx).unwrap().read_with(cx, |d, _| d.opening().unwrap()), ["一二三"]);

    dialog(cx).unwrap().update(cx, |d, cx| d.set_scope(Scope::Collection(col2_id.clone()), cx));
    assert_eq!(names(cx), vec!["01_A.txt"]);

    dialog(cx).unwrap().update(cx, |d, cx| d.set_scope(Scope::Collection(col3_id.clone()), cx));
    assert_eq!(names(cx), vec!["01_Child.txt"], "a rule collection never shown is read before export opens");

    dialog(cx).unwrap().update(cx, |d, cx| {
        d.set_scope(Scope::Collection(col1_id.clone()), cx);
        d.choose(cx, |c| c.files.split = Split::One);
        d.choose(cx, |c| c.opts.crlf = false);
    });
    assert_eq!(names(cx), vec!["01_B.txt"]);
    let out = tempfile::TempDir::new().unwrap();
    let dir = out.path().to_path_buf();
    win.press(cx, "enter");
    let dir_cb = dir.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![dir_cb]));
    cx.run_until_parked();
    assert!(dialog(cx).is_none(), "dialog closed after export");
    assert_eq!(
        fs::read_to_string(dir.join("01_B.txt")).unwrap(),
        "四五\n\n序\n\n一二三",
        "exported collection file preserves manual order and skips descendants/research/excluded"
    );

    win.close(cx);
}

#[gpui::test]
fn board_filter_preserves_positions_and_follows_only_the_same_subject(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    project.update(cx, |p, cx| p.save_plain(&f.b, TextKind::Synopsis, "scene\nＴｏｋｙｏ", cx));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| {
        p.open_cards(vec![ms.clone()], w, cx);
        p.set_cards_arrangement(CardArrangement::Freeform, cx);
        p.focus(w, cx);
    }));
    win.settle(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    let before = cards.read_with(cx, |v, cx| v.freeform_positions(cx));
    cards.update(cx, |v, cx| v.select_all(cx));
    win.press(cx, if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" });
    assert!(win.shown(cx, "board-filter"));
    win.type_text(cx, "tokyo");
    win.settle(cx);
    cards.update(cx, |v, cx| {
        assert_eq!(v.selection(), [f.b.clone()]);
        assert_eq!(v.freeform_positions(cx), [before[1].clone()], "the hidden first card still takes its space");
        assert_eq!(v.footer_stats(cx), (2, 5, 1));
        v.tidy_freeform(cx);
        v.drop_items(None, std::slice::from_ref(&f.a), cx);
    });
    win.press(cx, "enter");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-3" } else { "ctrl-3" });
    win.settle(cx);
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    outline.update(cx, |v, cx| {
        assert_eq!(v.rows().iter().map(|r| &r.id).collect::<Vec<_>>(), [&f.b]);
        assert_eq!(v.totals().item_count, 2);
        assert_eq!(v.totals().total_chars, 5);
        v.drop_items(None, std::slice::from_ref(&f.a), cx);
    });
    project.update(cx, |p, cx| p.save_plain(&f.a, TextKind::Synopsis, "Tokyo", cx));
    win.settle(cx);
    assert_eq!(outline.read_with(cx, |v, _| v.rows().len()), 2, "an edit can reveal a hidden row");
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_cards(vec![ms], w, cx)));
    win.settle(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert_eq!(cards.read_with(cx, |v, cx| v.freeform_positions(cx)), before);
    assert!(win.shown(cx, "board-filter"));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_cards(vec![f.a.clone()], w, cx)));
    win.settle(cx);
    assert!(!win.shown(cx, "board-filter"));
    win.close(cx);
}

#[gpui::test]
fn board_filter_keeps_the_synopsis_open_when_tab_renames_away_the_match(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let cards = win.show_cards(cx, &ms, None);
    win.settle(cx);
    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    win.press(cx, if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" });
    win.type_text(cx, "A");
    win.press(cx, "enter f2");
    win.type_text(cx, "First");
    win.press(cx, "tab");
    win.settle(cx);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), [f.a.clone()]);
    assert!(cards.read_with(cx, |v, _| v.synopsis_input().is_some()));
    win.type_text(cx, "Rain");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" });
    win.settle(cx);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), [f.a.clone()], "the synopsis now matches");
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), [f.a.clone()], "the matching card stays selected");
    win.press(cx, "f2 tab");
    let input = cards.read_with(cx, |v, _| v.synopsis_input().cloned()).unwrap();
    assert_eq!(input.read_with(cx, |t, _| t.value().to_string()), "Rain");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    win.type_text(cx, "Snow");
    assert_eq!(input.read_with(cx, |t, _| t.value().to_string()), "Snow");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" });
    win.settle(cx);
    assert!(cards.read_with(cx, |v, _| v.cards().is_empty()));
    assert!(win.shown(cx, "board-filter"));
    win.close(cx);
}

#[gpui::test]
fn board_filter_reveals_matches_beyond_collapsed_rows_without_selecting_their_parents(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    let child = project.update(cx, |m, cx| {
        let id = m.command(cx, |p| p.create_item(ItemKind::Text, "Scene", Place::LastIn(f.a.clone()))).unwrap();
        m.save_plain(&id, TextKind::Synopsis, "雨上がり", cx);
        id
    });
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms], w, cx)));
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).unwrap();
    outline.update(cx, |v, cx| {
        v.set_show_synopsis(false, cx);
        v.collapse_all(cx);
        assert_eq!(v.rows().len(), 2);
    });
    win.settle(cx);
    win.click_on(cx, "board-filter-toggle");
    win.type_text(cx, "雨");
    win.settle(cx);
    outline.update(cx, |v, cx| {
        assert_eq!(v.rows().iter().map(|r| (&r.id, r.depth)).collect::<Vec<_>>(), [(&f.a, 0), (&child, 1)]);
        v.select_all(cx);
        assert_eq!(v.selection(), [child]);
    });
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, "board-filter"));
    outline.read_with(cx, |v, _| {
        assert_eq!(v.rows().iter().map(|r| &r.id).collect::<Vec<_>>(), [&f.a, &f.b]);
        assert!(!v.is_expanded(&f.a));
    });
    win.close(cx);
}

#[gpui::test]
fn card_fields_follow_layout_across_arrangements_and_reopen(cx: &mut TestAppContext) {
    use ruqoku_core::cards::{CardArrangement, CardField};

    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let field = win.project(cx).update(cx, |m, cx| {
        let field = m.values(cx, |p| p.add_custom_field("Location", CustomFieldType::Text)).unwrap();
        let change = MetaChange::Custom { field: field.clone(), value: Some(CustomValue::Text("Tokyo".into())) };
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), change)).unwrap();
        field
    });
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_cards(vec![ms], w, cx)));
    win.settle(cx);
    assert!(!win.shown(cx, "card-custom-fields"));
    assert!(win.shown(cx, "card-count"));

    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "cards-options");
    win.press(cx, "down down down down down down right");
    assert!(win.a11y(cx).contains("Location"));
    win.press(cx, "down down down down enter");
    win.settle(cx);
    assert!(win.shown(cx, "card-custom-fields"));
    pane.update(cx, |_, cx| cx.emit(PaneEvent::ToggleCardField(CardField::Count)));
    for arrangement in [CardArrangement::Grid, CardArrangement::Lanes, CardArrangement::Freeform] {
        pane.update(cx, |p, cx| p.set_cards_arrangement(arrangement, cx));
        win.settle(cx);
        assert!(win.shown(cx, "card-custom-fields"));
        assert!(!win.shown(cx, "card-count"));
    }
    win.close(cx);
    let win = open(cx, &f.root);
    win.settle(cx);
    assert!(win.shown(cx, "card-custom-fields"));
    assert!(!win.shown(cx, "card-count"));
    let project = win.project(cx);
    project.update(cx, |m, cx| m.values(cx, |p| p.remove_custom_field(&field)).unwrap());
    win.settle(cx);
    assert!(!win.shown(cx, "card-custom-fields"));
    win.close(cx);
    let state = WorkspaceState::load(&project.read_with(cx, |m, _| m.project().workspace_path()));
    assert!(!state.card_face.shows(&CardField::Custom(field)));
}

#[gpui::test]
fn cards_arrangement_switching_and_workspace_persistence(cx: &mut TestAppContext) {
    use ruqoku_core::cards::{CardArrangement, CardsBoardState, LaneField, LanesConfig};
    use ruqoku_ui::actions::{CardsArrangementFreeform, CardsArrangementGrid, CardsArrangementLanes};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let kw1 = project.update(cx, |m, cx| m.add_value(ValueKind::Keyword, "Plot A", "#c04040", cx));

    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms.clone()], w, cx);
            p.focus(w, cx);
        });
        frame(w, cx);
    });
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert_eq!(cards.read_with(cx, |v, _| v.board_state().arrangement), CardArrangement::Grid);
    assert_eq!(pane.read_with(cx, |p, _| p.cards_board_state().arrangement), CardArrangement::Grid);

    win.dispatch(cx, CardsArrangementLanes);
    assert_eq!(cards.read_with(cx, |v, _| v.board_state().arrangement), CardArrangement::Lanes);
    assert_eq!(pane.read_with(cx, |p, _| p.cards_board_state().arrangement), CardArrangement::Lanes);

    win.dispatch(cx, CardsArrangementFreeform);
    assert_eq!(cards.read_with(cx, |v, _| v.board_state().arrangement), CardArrangement::Freeform);
    assert_eq!(pane.read_with(cx, |p, _| p.cards_board_state().arrangement), CardArrangement::Freeform);

    win.dispatch(cx, CardsArrangementGrid);
    assert_eq!(cards.read_with(cx, |v, _| v.board_state().arrangement), CardArrangement::Grid);

    let lanes_cfg = LanesConfig { field: LaneField::Keywords, keywords: vec![kw1] };
    pane.update(cx, |p, cx| {
        p.set_cards_arrangement(CardArrangement::Lanes, cx);
        p.set_cards_lanes(lanes_cfg.clone(), cx);
    });
    win.with(cx, frame);
    assert_eq!(
        cards.read_with(cx, |v, _| v.board_state().clone()),
        CardsBoardState { arrangement: CardArrangement::Lanes, lanes: lanes_cfg.clone() }
    );

    win.close(cx);
    let win2 = open(cx, &f.root);
    let pane2 = win2.pane(cx, 0);
    assert_eq!(pane2.read_with(cx, |p, _| p.view_kind()), Some(ViewKind::Cards));
    assert_eq!(
        pane2.read_with(cx, |p, _| p.cards_board_state().clone()),
        CardsBoardState { arrangement: CardArrangement::Lanes, lanes: lanes_cfg }
    );
    let cards2 = pane2.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert_eq!(cards2.read_with(cx, |v, _| v.board_state().arrangement), CardArrangement::Lanes);

    pane2.update(cx, |p, cx| p.set_cards_arrangement(CardArrangement::Freeform, cx));
    win2.with(cx, frame);
    win2.close(cx);

    let win3 = open(cx, &f.root);
    let pane3 = win3.pane(cx, 0);
    assert_eq!(pane3.read_with(cx, |p, _| p.cards_board_state().arrangement), CardArrangement::Freeform);
    win3.close(cx);
}

#[gpui::test]
fn cards_lanes_grouping_fields_and_compound_drop_undo(cx: &mut TestAppContext) {
    use ruqoku_core::cards::{self, CardArrangement, LaneField, LanesConfig};
    use ruqoku_ui::actions::{CardsDown, CardsRedo, CardsRight, CardsUndo};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let c = win.add_item(cx, ItemKind::Text, "C", &ms);

    let (lbl1, lbl2, st1, kw1, kw2, cf_pov, opt_mio) = project.update(cx, |m, cx| {
        let lbl1 = m.add_value(ValueKind::Label, "Main", "#4a80c4", cx);
        let lbl2 = m.add_value(ValueKind::Label, "Sub", "#c46a4a", cx);
        let st1 = m.add_value(ValueKind::Status, "Draft", "", cx);
        let kw1 = m.add_value(ValueKind::Keyword, "Mystery", "#6040a0", cx);
        let kw2 = m.add_value(ValueKind::Keyword, "Romance", "#c04080", cx);
        let cf_pov = m.values(cx, |p| p.add_custom_field("POV", CustomFieldType::Choice)).unwrap();
        let opt_akira = m.values(cx, |p| p.add_choice_option(&cf_pov, "Akira", Some("#308060"))).unwrap();
        let opt_mio = m.values(cx, |p| p.add_choice_option(&cf_pov, "Mio", Some("#804030"))).unwrap();
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), MetaChange::Label(Some(lbl1.clone())))).unwrap();
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.b), MetaChange::Label(Some(lbl2.clone())))).unwrap();
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), MetaChange::Status(Some(st1.clone())))).unwrap();
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), MetaChange::AddKeyword(kw1.clone()))).unwrap();
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.a), MetaChange::AddKeyword(kw2.clone()))).unwrap();
        m.command(cx, |p| p.set_meta(std::slice::from_ref(&f.b), MetaChange::AddKeyword(kw2.clone()))).unwrap();
        m.command(cx, |p| {
            set_custom(p, &f.a, &cf_pov, CustomValue::Choice(opt_akira.clone()));
        });
        (lbl1, lbl2, st1, kw1, kw2, cf_pov, opt_mio)
    });

    let pane = win.pane(cx, 0);
    let cards = win.show_cards(cx, &ms, Some(CardArrangement::Lanes));

    let label_lanes = project.read_with(cx, |m, _| {
        cards::build_lanes(m.project(), &[f.a.clone(), f.b.clone(), c.clone()], &LanesConfig::default(), "Unassigned")
    });
    let lbl1_lane = label_lanes.card_lanes[0];
    let lbl2_lane = label_lanes.card_lanes[1];
    let unassigned_lane = label_lanes.card_lanes[2];
    assert_ne!(lbl1_lane, lbl2_lane);
    assert_eq!(unassigned_lane, label_lanes.lanes.len() - 1);

    cards.update(cx, |v, cx| v.drop_in_lanes(lbl2_lane, Some(0), std::slice::from_ref(&f.b), cx));
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![f.b.clone(), f.a.clone(), c.clone()]);
    assert_eq!(
        project.read_with(cx, |m, _| m.project().item(&f.b).unwrap().label.clone()),
        Some(lbl2.clone())
    );

    cards.update(cx, |v, cx| v.drop_in_lanes(lbl1_lane, Some(0), std::slice::from_ref(&c), cx));
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![c.clone(), f.b.clone(), f.a.clone()]);
    assert_eq!(
        project.read_with(cx, |m, _| m.project().item(&c).unwrap().label.clone()),
        Some(lbl1.clone())
    );

    win.dispatch_in(cx, &pane, CardsUndo);
    assert_eq!(
        cards.read_with(cx, |v, _| v.cards().to_vec()),
        vec![f.b.clone(), f.a.clone(), c.clone()],
        "single undo restores sequence"
    );
    assert_eq!(
        project.read_with(cx, |m, _| m.project().item(&c).unwrap().label.clone()),
        None,
        "single undo restores field value too"
    );

    win.dispatch(cx, CardsRedo);
    assert_eq!(cards.read_with(cx, |v, _| v.cards().to_vec()), vec![c.clone(), f.b.clone(), f.a.clone()]);
    assert_eq!(project.read_with(cx, |m, _| m.project().item(&c).unwrap().label.clone()), Some(lbl1));

    let status_cfg = LanesConfig { field: LaneField::Status, keywords: Vec::new() };
    pane.update(cx, |p, cx| p.set_cards_lanes(status_cfg.clone(), cx));
    win.with(cx, frame);
    let status_lanes = project.read_with(cx, |m, _| {
        cards::build_lanes(m.project(), &[c.clone(), f.b.clone(), f.a.clone()], &status_cfg, "Unassigned")
    });
    let draft_lane = status_lanes.card_lanes[2];
    cards.update(cx, |v, cx| v.drop_in_lanes(draft_lane, None, std::slice::from_ref(&f.b), cx));
    assert_eq!(project.read_with(cx, |m, _| m.project().item(&f.b).unwrap().status.clone()), Some(st1));

    let kw_cfg = LanesConfig { field: LaneField::Keywords, keywords: vec![kw1.clone(), kw2.clone()] };
    pane.update(cx, |p, cx| p.set_cards_lanes(kw_cfg.clone(), cx));
    win.with(cx, frame);
    let kw_lanes = project.read_with(cx, |m, _| {
        cards::build_lanes(m.project(), &[c.clone(), f.b.clone(), f.a.clone()], &kw_cfg, "Unassigned")
    });
    assert_eq!(kw_lanes.card_lanes, vec![2, 1, 0], "c unassigned, b in kw2, a in first-match kw1");
    cards.update(cx, |v, cx| v.drop_in_lanes(1, None, std::slice::from_ref(&f.a), cx));
    assert_eq!(
        project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().keywords.clone()),
        vec![kw2.clone()],
        "moving from kw1 lane to kw2 lane drops kw1 and keeps kw2"
    );

    let cf_cfg = LanesConfig { field: LaneField::Custom { id: cf_pov.clone() }, keywords: Vec::new() };
    pane.update(cx, |p, cx| p.set_cards_lanes(cf_cfg, cx));
    win.with(cx, frame);
    cards.update(cx, |v, cx| v.drop_in_lanes(1, None, std::slice::from_ref(&f.b), cx));
    assert_eq!(
        win.custom_value(cx, &f.b, &cf_pov),
        Some(CustomValue::Choice(opt_mio))
    );

    cards.update(cx, |v, cx| v.select_only(&f.a, cx));
    win.dispatch_in(cx, &pane, CardsDown);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.b.clone()]);
    win.dispatch(cx, CardsRight);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.b]);

    win.close(cx);
}

fn manual_board(m: &mut ProjectModel, cx: &mut Context<ProjectModel>, f: &Fixture) -> (ItemId, String, String) {
    use ruqoku_core::collections::CollectionKind;

    let ms = m.project().manifest().manuscript.clone();
    let c = m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(ms))).unwrap();
    let label = m.add_value(ValueKind::Label, "Urgent", "#c04040", cx);
    let items = vec![f.a.clone(), f.b.clone(), c.clone()];
    let col = m.create_collection("Manual", None, CollectionKind::Manual { items }, cx).unwrap();
    (c, label, col)
}

fn label_lane(project: &Project, first: &ItemId, label: &str) -> usize {
    use ruqoku_core::cards::{LaneId, LanesConfig, build_lanes};

    let board = build_lanes(project, std::slice::from_ref(first), &LanesConfig::default(), "Unassigned");
    let id = LaneId::Value(label.to_owned());
    board.lanes.iter().position(|lane| lane.id == id).unwrap()
}

#[gpui::test]
fn cards_lanes_multi_selection_and_collections(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, CollectionRef, MatchMode, Rule, TextRuleField, TextRuleOp};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let (c, lbl1, manual_col, rule_col) = project.update(cx, |m, cx| {
        let (c, lbl1, manual_col) = manual_board(m, cx, &f);
        let rule_col = m
            .create_collection(
                "All Titles",
                None,
                CollectionKind::Rules {
                    match_mode: MatchMode::All,
                    rules: vec![Rule::Text {
                        field: TextRuleField::Title,
                        op: TextRuleOp::NotContains,
                        value: "NEVER_MATCH".into(),
                    }],
                },
                cx,
            )
            .unwrap();
        (c, lbl1, manual_col, rule_col)
    });

    let pane = win.pane(cx, 0);
    let lbl1_lane = project.read_with(cx, |m, _| label_lane(m.project(), &f.a, &lbl1));

    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![f.a.clone(), c.clone()], w, cx);
            p.set_cards_arrangement(CardArrangement::Lanes, cx);
        });
        frame(w, cx);
    });
    let multi = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    multi.update(cx, |v, cx| v.drop_in_lanes(lbl1_lane, Some(0), std::slice::from_ref(&c), cx));
    assert_eq!(project.read_with(cx, |m, _| m.project().item(&c).unwrap().label.clone()), Some(lbl1.clone()));
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a.clone(), f.b.clone(), c.clone()],
        "multi-selection never reorders manuscript"
    );
    multi.update(cx, |v, cx| v.drop_in_lanes(lbl1_lane, Some(0), std::slice::from_ref(&f.b), cx));
    assert_eq!(
        project.read_with(cx, |m, _| m.project().item(&f.b).unwrap().label.clone()),
        None,
        "an item dropped from outside a multi-selection board keeps its label"
    );

    win.open_collection_cards(cx, &pane, CollectionRef::User(rule_col.clone()), CardArrangement::Lanes);
    win.redraw(cx);
    let rule_view = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    rule_view.update(cx, |v, cx| v.drop_in_lanes(lbl1_lane, Some(0), std::slice::from_ref(&f.b), cx));
    assert_eq!(project.read_with(cx, |m, _| m.project().item(&f.b).unwrap().label.clone()), Some(lbl1.clone()));
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a.clone(), f.b.clone(), c.clone()]
    );

    win.open_collection_cards(cx, &pane, CollectionRef::User(manual_col.clone()), CardArrangement::Lanes);
    let manual_view = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    manual_view.update(cx, |v, cx| v.drop_in_lanes(lbl1_lane, Some(0), std::slice::from_ref(&f.a), cx));
    manual_view.update(cx, |v, cx| v.drop_in_lanes(lbl1_lane, Some(0), std::slice::from_ref(&c), cx));
    assert_eq!(manual_view.read_with(cx, |v, _| v.cards().to_vec()), vec![c.clone(), f.a.clone(), f.b.clone()]);
    assert_eq!(project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().label.clone()), Some(lbl1));
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a, f.b, c],
        "manual collection reorder does not move manuscript items"
    );

    win.close(cx);
}

#[gpui::test]
fn manual_collection_board_drops_undo_in_one_step(cx: &mut TestAppContext) {
    use ruqoku_core::collections::CollectionRef;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let (c, lbl1, col) = project.update(cx, |m, cx| manual_board(m, cx, &f));
    let lbl1_lane = project.read_with(cx, |m, _| label_lane(m.project(), &f.a, &lbl1));
    let pane = win.pane(cx, 0);
    win.open_collection_cards(cx, &pane, CollectionRef::User(col.clone()), CardArrangement::Lanes);
    let view = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    let members = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().manual_collection_members(&col));
    let label = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().item(&c).unwrap().label.clone());
    let before = vec![f.a.clone(), f.b.clone(), c.clone()];

    view.update(cx, |v, cx| v.drop_in_lanes(lbl1_lane, Some(0), std::slice::from_ref(&c), cx));
    assert_eq!(members(cx), [c.clone(), f.a.clone(), f.b.clone()]);
    assert_eq!(label(cx), Some(lbl1));
    project.update(cx, |m, cx| m.undo_tree(false, cx).unwrap().unwrap());
    assert_eq!(members(cx), before, "one undo puts the Lanes order back");
    assert_eq!(label(cx), None, "and the lane's label with it");
    win.with(cx, frame);
    assert_eq!(view.read_with(cx, |v, _| v.cards().to_vec()), before);

    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.set_cards_arrangement(CardArrangement::Grid, cx));
        frame(w, cx);
    });
    view.update(cx, |v, cx| v.drop_items(Some((&f.a, DropAt::Before)), std::slice::from_ref(&c), cx));
    assert_eq!(members(cx), [c.clone(), f.a.clone(), f.b.clone()]);
    project.update(cx, |m, cx| m.undo_tree(false, cx).unwrap().unwrap());
    assert_eq!(members(cx), before, "one undo puts the Grid order back");

    win.close(cx);
}

#[gpui::test]
fn freeform_fits_the_measured_pane_on_entry_not_after_navigation(cx: &mut TestAppContext) {
    use ruqoku_core::cards::{CardArrangement, freeform_fit_viewport};

    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let a = CardPos::new(-720.0, -230.0).unwrap();
    let b = CardPos::new(860.0, 550.0).unwrap();
    win.project(cx).update(cx, |m, cx| {
        m.command(cx, |p| p.set_card_positions(ms.as_str(), &[(f.a.clone(), a), (f.b.clone(), b)])).unwrap();
    });
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
            p.focus(w, cx);
        });
    });
    let measure = |cx: &mut TestAppContext| {
        win.settle(cx);
        win.with(cx, |w, cx| {
            w.simulate_next_frame(cx);
            frame(w, cx);
        });
        pane.read_with(cx, |p, _| p.cards().cloned()).unwrap()
    };
    let cards = measure(cx);
    let layout = cards.read_with(cx, |v, _| v.layout());
    let fit = |cx: &mut TestAppContext| {
        let canvas = win.bounds_of(cx, "cards-freeform-canvas").size;
        let viewport = (canvas.width.as_f32(), canvas.height.as_f32());
        let (x, y, zoom) = freeform_fit_viewport(&[a, b], layout, viewport, 20.0);
        ((x, y), zoom)
    };
    let transform = |v: &ruqoku_ui::cards::CardsView, _: &App| (v.freeform_pan(), v.freeform_zoom());
    let initial = fit(cx);
    assert!(initial.1 < 1.0);
    assert_eq!(cards.read_with(cx, transform), initial);

    cx.simulate_window_resize(win.window, size(px(1520.0), px(990.0)));
    let resized = measure(cx).read_with(cx, transform);
    assert_ne!(resized, initial);
    assert_eq!(resized, fit(cx));

    cards.update(cx, |v, cx| v.set_freeform_zoom(1.25, cx));
    win.press(cx, "right");
    cx.simulate_window_resize(win.window, size(px(1280.0), px(820.0)));
    assert_eq!(measure(cx).read_with(cx, |v, _| v.freeform_zoom()), 1.25);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-3 cmd-2" } else { "ctrl-3 ctrl-2" });
    assert_eq!(measure(cx).read_with(cx, transform), fit(cx));
    win.close(cx);
}

#[gpui::test]
fn freeform_space_drag_over_a_card_pans_until_release_then_drag_moves_the_card(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
            p.focus(w, cx);
        });
    });
    win.settle(cx);
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    let canvas = win.bounds_of(cx, "cards-freeform-canvas");
    let x = canvas.left().as_f32() + 100.0;
    let top = f64::from(400.0 - canvas.top().as_f32() - 60.0);
    let positions = [(f.a.clone(), CardPos::new(25.0, top).unwrap()), (f.b.clone(), CardPos::new(420.0, top).unwrap())];
    cards.update(cx, |v, cx| {
        v.move_freeform_cards(&positions, cx);
        v.select_only(&f.b, cx);
    });
    win.settle(cx);
    let space = |down, cx: &mut TestAppContext| {
        win.with(cx, |w, cx| {
            let keystroke = Keystroke::parse_with_os("space", cx.platform_info().os).unwrap();
            if down {
                let event = gpui_kit::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false };
                w.dispatch_event(event.to_platform_input(), cx);
            } else {
                w.dispatch_event(gpui_kit::KeyUpEvent { keystroke }.to_platform_input(), cx);
            }
            frame(w, cx);
        });
    };
    space(true, cx);
    win.drag(cx, x, &[x + 25.0, x + 70.0]);
    win.drag(cx, x + 70.0, &[x + 90.0, x + 120.0]);
    space(false, cx);
    cards.read_with(cx, |v, cx| {
        assert_eq!(v.freeform_pan(), (120.0, 0.0));
        assert_eq!(v.selection(), [f.b.clone()]);
        assert_eq!(v.freeform_positions(cx), positions);
    });
    win.drag(cx, x + 120.0, &[x + 135.0, x + 160.0]);
    win.settle(cx);
    cards.read_with(cx, |v, cx| {
        assert_eq!(v.freeform_pan(), (120.0, 0.0));
        assert_eq!(v.freeform_positions(cx)[0].1, CardPos::new(65.0, top).unwrap());
    });

    win.drag_from(cx, point(px(x + 160.0), px(400.0)), &[x + 180.0, x + 210.0], -60.0);
    win.settle(cx);
    cards.read_with(cx, |v, cx| {
        assert_eq!(v.freeform_pan(), (120.0, -60.0));
        assert_eq!(v.freeform_positions(cx)[0].1, CardPos::new(115.0, top + 60.0).unwrap());
    });

    let row = win.bounds_of(cx, selector("tr", &f.a));
    win.drag_from(cx, row.center(), &[x, x + 250.0], -20.0);
    win.settle(cx);
    cards.read_with(cx, |v, cx| {
        assert_eq!(v.cards(), &[f.a, f.b], "the original manuscript order must not change");
        let (width, height) = v.layout().card_size();
        let left = (350.0 - 120.0 - width * 0.5).round();
        let y = (400.0 - canvas.top().as_f32() + 80.0 - height * 0.5).round();
        assert_eq!(v.freeform_positions(cx)[0].1, CardPos::new(left.into(), y.into()).unwrap());
    });
    win.close(cx);
}

#[gpui::test]
fn freeform_shift_click_follows_the_whole_group_or_falls_back_to_a_range(cx: &mut TestAppContext) {
    use ruqoku_core::project::{CardLinkChange, CardPos};

    let (f, win) = start(cx);
    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    let [c, d, e] = project.update(cx, |m, cx| {
        ["C", "D", "E"]
            .map(|name| m.command(cx, |p| p.create_item(ItemKind::Text, name, Place::LastIn(ms.clone()))).unwrap())
    });
    // B is unrelated despite being between A and D in the manuscript.
    // C points at both endpoints; E is on a branch with a cycle.
    for (from, to) in [(&c, &f.a), (&c, &d), (&c, &e), (&e, &c)] {
        project.update(cx, |m, cx| {
            m.command(cx, |p| p.change_card_link(ms.as_str(), from, to, CardLinkChange::Set(String::new()))).unwrap();
        });
    }
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms.clone()], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
            p.focus(w, cx);
        });
    });
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    cards.update(cx, |v, cx| {
        v.move_freeform_cards(
            &[
                (f.a.clone(), CardPos::new(20.0, 20.0).unwrap()),
                (f.b.clone(), CardPos::new(310.0, 20.0).unwrap()),
                (c.clone(), CardPos::new(20.0, 220.0).unwrap()),
                (d.clone(), CardPos::new(310.0, 220.0).unwrap()),
                (e.clone(), CardPos::new(20.0, 420.0).unwrap()),
            ],
            cx,
        );
    });
    win.settle(cx);
    let origin = win.bounds_of(cx, "cards-freeform-canvas").origin;
    let (x, y) = (origin.x.as_f32() + 90.0, origin.y.as_f32() + 90.0);
    let shift = Modifiers { shift: true, ..Default::default() };
    win.click_at(cx, x, y);
    win.click_at_with(cx, x + 290.0, y + 200.0, shift);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), [f.a.clone(), c, d, e]);
    win.click_at_with(cx, x + 290.0, y, shift);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), [f.a.clone(), f.b.clone()]);
    win.close(cx);
}

#[gpui::test]
fn freeform_arrow_handle_connects_at_full_and_minimum_zoom(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms.clone()], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
            p.focus(w, cx);
        });
    });
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    let positions = [
        (f.a.clone(), CardPos::new(30.0, 80.0).unwrap()),
        (f.b.clone(), CardPos::new(440.0, 80.0).unwrap()),
    ];
    cards.update(cx, |v, cx| {
        v.move_freeform_cards(&positions, cx);
        v.select_only(&f.a, cx);
    });
    win.settle(cx);
    let drag = |dx, cx: &mut TestAppContext| {
        let start = win.bounds_of(cx, "arrow-handle").center();
        let to = point(start.x + px(dx), start.y);
        details::carry(cx, &win, start, to);
        details::let_go(cx, &win, to);
    };
    let connected = |cx: &TestAppContext| {
        project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().card_link(ms.as_str(), &f.b).is_some())
    };
    drag(90.0, cx);
    assert!(!connected(cx), "letting go over space cancels");
    for zoom in [1.0, 0.25] {
        cards.update(cx, |v, cx| {
            v.set_freeform_zoom(zoom, cx);
            v.select_only(&f.a, cx);
        });
        win.settle(cx);
        drag(250.0 * zoom, cx);
        assert!(connected(cx));
        assert_eq!(cards.read_with(cx, |v, cx| v.freeform_positions(cx)), positions);
        win.press(cx, "delete");
        assert!(!connected(cx));
    }
    win.close(cx);
}

#[gpui::test]
fn freeform_arrow_label_reverse_remove_and_undo(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{CardsConnect, CardsReverseArrow};

    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms.clone()], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
            p.focus(w, cx);
        });
    });
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    let positions = [
        (f.a.clone(), CardPos::new(30.0, 80.0).unwrap()),
        (f.b.clone(), CardPos::new(440.0, 80.0).unwrap()),
    ];
    cards.update(cx, |v, cx| v.move_freeform_cards(&positions, cx));
    win.settle(cx);
    let canvas = win.bounds_of(cx, "cards-freeform-canvas");
    let connect = |cx: &mut TestAppContext| {
        cards.update(cx, |v, cx| {
            v.select_only(&f.a, cx);
            v.toggle_selected(&f.b, cx);
        });
        win.dispatch(cx, CardsConnect);
    };
    let arrow = |from: &ItemId, to: &ItemId, cx: &mut TestAppContext| {
        project.read_with(cx, |m, _| m.project().item(from).unwrap().card_link(ms.as_str(), to).map(|l| l.label.clone()))
    };
    connect(cx);
    assert_eq!(arrow(&f.a, &f.b, cx).as_deref(), Some(""));
    assert_eq!(cards.read_with(cx, |v, cx| v.freeform_positions(cx)), positions);
    assert!(cards.read_with(cx, |v, _| v.selection().is_empty()));

    win.press(cx, "enter");
    assert!(win.shown(cx, "arrow-editor"));
    win.away_and_back(cx);
    win.type_text(cx, "幼なじみ");
    win.press(cx, "enter");
    assert_eq!(arrow(&f.a, &f.b, cx).as_deref(), Some("幼なじみ"));
    assert!(win.shown(cx, "arrow-label"));
    let normal = win.bounds_of(cx, "arrow-label").size;
    for zoom in [2.0, 0.5, 0.25, 1.0] {
        cards.update(cx, |v, cx| v.set_freeform_zoom(zoom, cx));
        win.settle(cx);
        let size = win.bounds_of(cx, "arrow-label").size;
        assert_eq!(size.height.as_f32() % 2.0, 0.0);
        if zoom > 1.0 {
            assert!(size.width > normal.width && size.height > normal.height);
        } else if zoom < 1.0 {
            assert!(size.height < normal.height);
        }
    }
    win.press(cx, "escape");
    win.click_on(cx, "arrow-label");
    win.press(cx, "enter");
    win.type_text(cx, "discard");
    win.press(cx, "escape");
    assert_eq!(arrow(&f.a, &f.b, cx).as_deref(), Some("幼なじみ"));
    win.dispatch(cx, CardsReverseArrow);
    assert_eq!(arrow(&f.b, &f.a, cx).as_deref(), Some("幼なじみ"));
    assert_eq!(arrow(&f.a, &f.b, cx), None);
    win.press(cx, "escape");
    let mid_y = canvas.top().as_f32() + 80.0 + cards.read_with(cx, |v, _| v.layout().card_size().1) * 0.5;
    let edge = 30.0 + cards.read_with(cx, |v, _| v.layout().card_size().0);
    win.click_at(cx, canvas.left().as_f32() + edge + 18.0, mid_y);
    win.press(cx, "delete");
    assert_eq!(arrow(&f.b, &f.a, cx), None);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" });
    assert_eq!(arrow(&f.b, &f.a, cx).as_deref(), Some("幼なじみ"));
    assert!(cards.read_with(cx, |v, _| v.selection().is_empty()));
    assert_eq!(project.read_with(cx, |m, _| m.project().children(&ms).to_vec()), [f.a.clone(), f.b.clone()]);
    connect(cx);
    assert_eq!(arrow(&f.a, &f.b, cx).as_deref(), Some(""));
    win.dispatch(cx, CardsReverseArrow);
    assert_eq!(arrow(&f.b, &f.a, cx).as_deref(), Some("幼なじみ"), "reverse cannot replace a label");
    win.press(cx, "delete");
    assert_eq!(arrow(&f.a, &f.b, cx), None);
    win.close(cx);
    let win = open(cx, &f.root);
    win.settle(cx);
    assert!(win.shown(cx, "arrow-label"));
    win.press(cx, if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" });
    win.type_text(cx, "a");
    win.settle(cx);
    assert!(!win.shown(cx, "arrow-label"));
    win.press(cx, "escape");
    win.settle(cx);
    assert!(win.shown(cx, "arrow-label"));
    win.close(cx);
}

#[gpui::test]
fn freeform_arrow_connect_uses_selection_order_and_only_saved_boards(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::CardsConnect;
    let (f, win) = start(cx);
    let pane = win.pane(cx, 0);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let connect = |subject: Vec<ItemId>, arrangement, cx: &mut TestAppContext| {
        win.with(cx, |w, cx| {
            pane.update(cx, |p, cx| {
                p.open_cards(subject, w, cx);
                p.set_cards_arrangement(arrangement, cx);
                p.focus(w, cx);
                p.cards().unwrap().update(cx, |v, cx| {
                    v.select_only(&f.b, cx);
                    v.toggle_selected(&f.a, cx);
                });
            });
            frame(w, cx);
            w.dispatch_action(Box::new(CardsConnect), cx);
            frame(w, cx);
        });
        win.settle(cx);
    };
    let revision = project.read_with(cx, |m, _| m.project().revision());
    connect(vec![f.a.clone(), f.b.clone()], CardArrangement::Freeform, cx);
    connect(vec![ms.clone()], CardArrangement::Grid, cx);
    assert_eq!(project.read_with(cx, |m, _| m.project().revision()), revision);
    connect(vec![ms.clone()], CardArrangement::Freeform, cx);
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert!(p.item(&f.a).unwrap().card_boards.is_empty());
        assert_eq!(p.item(&f.b).unwrap().card_position(ms.as_str()), None);
        assert!(p.item(&f.b).unwrap().card_link(ms.as_str(), &f.a).is_some());
    });
    win.press(cx, "enter");
    win.type_text(cx, "first");
    win.press(cx, "enter");
    assert!(win.shown(cx, "arrow-label"), "a selected arrow shows its label even between adjacent cards");
    connect(vec![ms.clone()], CardArrangement::Freeform, cx);
    project.read_with(cx, |m, _| {
        let b = m.project().item(&f.b).unwrap();
        assert_eq!(b.card_link(ms.as_str(), &f.a).unwrap().label, "first", "reconnecting keeps the label");
        assert_eq!(b.card_boards[ms.as_str()].links.len(), 1);
    });
    win.close(cx);
}

#[gpui::test]
fn cards_freeform_move_persist_reload_and_new_card(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{CardsNew, CardsRight};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let pane = win.pane(cx, 0);

    let cards = win.show_cards(cx, &ms, Some(CardArrangement::Freeform));

    let pos_a = CardPos::new(420.0, 120.0).unwrap();
    let pos_b = CardPos::new(80.0, 120.0).unwrap();
    cards.update(cx, |v, cx| {
        v.move_freeform_cards(&[(f.a.clone(), pos_a), (f.b.clone(), pos_b)], cx);
    });
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a.clone(), f.b.clone()],
        "freeform move leaves manuscript order untouched"
    );
    assert_eq!(cards.read_with(cx, |v, cx| v.freeform_positions(cx)), vec![(f.a.clone(), pos_a), (f.b.clone(), pos_b)]);

    cards.update(cx, |v, cx| v.select_only(&f.b, cx));
    win.dispatch_in(cx, &pane, CardsRight);
    assert_eq!(cards.read_with(cx, |v, _| v.selection()), vec![f.a.clone()]);

    win.close(cx);

    let win2 = open(cx, &f.root);
    let pane2 = win2.pane(cx, 0);
    let cards2 = pane2.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert_eq!(cards2.read_with(cx, |v, _| v.board_state().arrangement), CardArrangement::Freeform);
    assert_eq!(cards2.read_with(cx, |v, cx| v.freeform_positions(cx)), vec![(f.a.clone(), pos_a), (f.b.clone(), pos_b)]);

    cards2.update(cx, |v, cx| v.select_only(&f.a, cx));
    win2.dispatch_in(cx, &pane2, CardsNew);
    let created = cards2.read_with(cx, |v, _| v.selection()[0].clone());
    assert!(cards2.read_with(cx, |v, _| v.title_input().is_some()), "new card starts inline rename");
    let created_pos = cards2
        .read_with(cx, |v, cx| v.freeform_positions(cx))
        .into_iter()
        .find(|(id, _)| *id == created)
        .map(|(_, p)| p)
        .unwrap();
    let expected_spot = CardPos::new(704.0, 120.0).unwrap();
    assert_eq!(created_pos, expected_spot, "new card placed at next free spot near selected card");

    win2.close(cx);
}

#[gpui::test]
fn cards_freeform_first_move_leaves_other_cards_in_place(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms.clone()], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
        });
        frame(w, cx);
    });
    let cards = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    let before = cards.read_with(cx, |v, cx| v.freeform_positions(cx));

    let far = CardPos::new(900.0, 600.0).unwrap();
    cards.update(cx, |v, cx| v.move_freeform_cards(&[(f.a.clone(), far)], cx));
    assert_eq!(
        cards.read_with(cx, |v, cx| v.freeform_positions(cx)),
        vec![(f.a.clone(), far), before[1].clone()],
        "moving one card on a fresh board leaves the others where they were"
    );

    win.close(cx);
}

#[gpui::test]
fn cards_freeform_tidy_apply_order_ltr_rtl_and_undo(cx: &mut TestAppContext) {
    use ruqoku_core::settings::GridDirection;
    use ruqoku_ui::actions::{CardsApplyOrder, CardsTidy, CardsUndo, ChooserCancel, ChooserConfirm};

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = project.read_with(cx, |p, _| p.project().manifest().manuscript.clone());
    let c = win.add_item(cx, ItemKind::Text, "C", &ms);
    let pane = win.pane(cx, 0);

    let cards = win.show_cards(cx, &ms, Some(CardArrangement::Freeform));

    let messy = vec![
        (f.a.clone(), CardPos::new(53.0, 41.0).unwrap()),
        (f.b.clone(), CardPos::new(60.0, 45.0).unwrap()),
        (c.clone(), CardPos::new(300.0, 220.0).unwrap()),
    ];
    cards.update(cx, |v, cx| v.move_freeform_cards(&messy, cx));
    win.dispatch_in(cx, &pane, CardsTidy);
    let tidied = cards.read_with(cx, |v, cx| v.freeform_positions(cx));
    assert_ne!(tidied, messy);
    let (cw, ch) = cards.read_with(cx, |v, _| v.layout().card_size());
    for i in 0..tidied.len() {
        for j in (i + 1)..tidied.len() {
            let (pi, pj) = (tidied[i].1, tidied[j].1);
            let overlap = pi.x() < pj.x() + f64::from(cw)
                && pi.x() + f64::from(cw) > pj.x()
                && pi.y() < pj.y() + f64::from(ch)
                && pi.y() + f64::from(ch) > pj.y();
            assert!(!overlap, "tidied cards must not overlap: {pi:?} vs {pj:?}");
        }
    }

    win.dispatch(cx, CardsUndo);
    assert_eq!(cards.read_with(cx, |v, cx| v.freeform_positions(cx)), messy, "Tidy is undoable");

    let arranged = vec![
        (c.clone(), CardPos::new(20.0, 20.0).unwrap()),
        (f.b.clone(), CardPos::new(320.0, 24.0).unwrap()),
        (f.a.clone(), CardPos::new(20.0, 240.0).unwrap()),
    ];
    cards.update(cx, |v, cx| v.move_freeform_cards(&arranged, cx));

    win.dispatch_in(cx, &pane, CardsApplyOrder);
    assert_eq!(
        cards.read_with(cx, |v, _| v.apply_order_proposed()),
        Some(vec![c.clone(), f.b.clone(), f.a.clone()])
    );
    assert_eq!(project.read_with(cx, |m, _| m.project().children(&ms).to_vec()), vec![f.a.clone(), f.b.clone(), c.clone()]);

    win.dispatch(cx, ChooserCancel);
    assert!(cards.read_with(cx, |v, _| v.apply_order_proposed().is_none()));
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a.clone(), f.b.clone(), c.clone()]
    );

    win.dispatch(cx, CardsApplyOrder);
    win.dispatch(cx, ChooserConfirm);
    assert!(cards.read_with(cx, |v, _| v.apply_order_proposed().is_none()));
    assert_eq!(project.read_with(cx, |m, _| m.project().children(&ms).to_vec()), vec![c.clone(), f.b.clone(), f.a.clone()]);

    win.dispatch(cx, CardsUndo);
    assert_eq!(project.read_with(cx, |m, _| m.project().children(&ms).to_vec()), vec![f.a.clone(), f.b.clone(), c.clone()]);

    cx.update(|cx| {
        cx.global_mut::<EditorConfig>().update_settings(|s| s.cards_direction = GridDirection::RightToLeft);
    });
    win.dispatch(cx, CardsApplyOrder);
    assert_eq!(
        cards.read_with(cx, |v, _| v.apply_order_proposed()),
        Some(vec![f.b.clone(), c.clone(), f.a.clone()])
    );
    win.dispatch(cx, ChooserConfirm);
    assert_eq!(project.read_with(cx, |m, _| m.project().children(&ms).to_vec()), vec![f.b, c, f.a]);

    win.close(cx);
}

#[gpui::test]
fn cards_freeform_multi_selection_manual_collection_and_zoom_fit(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollEvent};
    use ruqoku_core::collections::CollectionRef;

    let (f, win) = start(cx);
    let project = win.project(cx);
    let ms = win.manuscript(cx);
    let c = win.add_item(cx, ItemKind::Text, "C", &ms);
    let manual_col = win.manual_collection(cx, "Storyboard", None, vec![f.a.clone(), f.b.clone(), c.clone()]);
    let pane = win.pane(cx, 0);

    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![f.a.clone(), c.clone()], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
        });
        frame(w, cx);
    });
    let multi = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert!(!multi.read_with(cx, |v, cx| v.can_apply_order(cx)));
    let eph_a = CardPos::new(90.0, 80.0).unwrap();
    let eph_c = CardPos::new(100.0, 85.0).unwrap();
    multi.update(cx, |v, cx| v.move_freeform_cards(&[(f.a.clone(), eph_a), (c.clone(), eph_c)], cx));
    assert_eq!(multi.read_with(cx, |v, cx| v.freeform_positions(cx)), vec![(f.a.clone(), eph_a), (c.clone(), eph_c)]);
    assert!(
        project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().card_boards.is_empty()),
        "ephemeral board does not persist positions to project.toml"
    );
    multi.update(cx, |v, cx| v.tidy_freeform(cx));
    assert_ne!(multi.read_with(cx, |v, cx| v.freeform_positions(cx)), vec![(f.a.clone(), eph_a), (c.clone(), eph_c)]);

    win.open_collection_cards(cx, &pane, CollectionRef::User(manual_col.clone()), CardArrangement::Freeform);
    let col_view = pane.read_with(cx, |p, _| p.cards().cloned()).unwrap();
    assert!(col_view.read_with(cx, |v, cx| v.can_apply_order(cx)));
    col_view.update(cx, |v, cx| {
        v.move_freeform_cards(
            &[
                (c.clone(), CardPos::new(20.0, 20.0).unwrap()),
                (f.b.clone(), CardPos::new(300.0, 20.0).unwrap()),
                (f.a.clone(), CardPos::new(600.0, 20.0).unwrap()),
            ],
            cx,
        );
    });
    win.with(cx, |w, cx| {
        col_view.update(cx, |v, cx| {
            v.open_apply_order_preview(w, cx);
            v.confirm_apply_order(w, cx);
        });
        frame(w, cx);
    });
    assert_eq!(col_view.read_with(cx, |v, _| v.cards().to_vec()), vec![c.clone(), f.b.clone(), f.a.clone()]);
    assert_eq!(
        project.read_with(cx, |m, _| m.project().children(&ms).to_vec()),
        vec![f.a.clone(), f.b.clone(), c.clone()],
        "manual collection Apply order leaves manuscript untouched"
    );

    col_view.update(cx, |v, cx| v.zoom_freeform(1.25, cx));
    assert!((col_view.read_with(cx, |v, _| v.freeform_zoom()) - 1.25).abs() < 0.01);
    col_view.update(cx, |v, cx| v.reset_freeform_zoom(cx));
    assert!((col_view.read_with(cx, |v, _| v.freeform_zoom()) - 1.0).abs() < 0.01);

    let pan_before = col_view.read_with(cx, |v, _| v.freeform_pan());
    win.with(cx, |w, cx| {
        let ev = ScrollEvent {
            position: point(px(500.0), px(350.0)),
            delta: ScrollDelta::Pixels(point(px(-40.0), px(-30.0))),
            ..ScrollEvent::default()
        };
        w.dispatch_event(ev.to_platform_input(), cx);
        frame(w, cx);
    });
    let pan_after = col_view.read_with(cx, |v, _| v.freeform_pan());
    assert!((pan_after.0 - (pan_before.0 - 40.0)).abs() < 0.5 && (pan_after.1 - (pan_before.1 - 30.0)).abs() < 0.5);

    col_view.update(cx, |v, cx| {
        v.move_freeform_cards(
            &[
                (f.a.clone(), CardPos::new(0.0, 0.0).unwrap()),
                (c.clone(), CardPos::new(2400.0, 1400.0).unwrap()),
            ],
            cx,
        );
        v.fit_freeform(cx);
    });
    win.with(cx, frame);
    let fit_zoom = col_view.read_with(cx, |v, _| v.freeform_zoom());
    assert!(fit_zoom < 1.0 && fit_zoom >= ruqoku_core::cards::FREEFORM_ZOOM.0, "fit zooms out to show spread cards: {fit_zoom}");

    win.close(cx);
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(width, height, image::Rgba([0, 128, 255, 255]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

impl Win {
    fn research(&self, cx: &mut TestAppContext) -> ItemId {
        self.project(cx).read_with(cx, |p, _| p.project().manifest().research.clone())
    }

    fn children(&self, cx: &mut TestAppContext, of: &ItemId) -> Vec<(String, ItemKind)> {
        let project = self.project(cx);
        project.read_with(cx, |m, _| {
            let p = m.project();
            p.children(of).iter().filter_map(|c| p.item(c)).map(|it| (it.title.clone(), it.kind)).collect()
        })
    }

    fn notice_texts(&self, cx: &mut TestAppContext) -> Vec<String> {
        let notices = self.ws.read_with(cx, |ws, _| ws.notices().clone());
        notices.read_with(cx, |n, _| n.list().iter().map(|n| n.text.clone()).collect())
    }

    fn flush(&self, cx: &mut TestAppContext) {
        self.ws.read_with(cx, |ws, cx| ws.queue(cx)).flush(Duration::from_secs(5)).unwrap();
    }

    fn image_view(&self, cx: &mut TestAppContext, i: usize) -> Entity<ruqoku_ui::image_view::ImageView> {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, _| p.image().cloned().expect("the image viewer"))
    }

    fn away_and_back(&self, cx: &mut TestAppContext) {
        gpui_kit::VisualTestContext::from_window(self.window, cx).deactivate_window();
        self.settle(cx);
        self.with(cx, |w, _| w.activate_window());
        self.settle(cx);
    }

    fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..3 {
            self.redraw(cx);
        }
    }

    fn import_picture(&self, cx: &mut TestAppContext, width: u32, height: u32) -> ItemId {
        let dir = tempfile::TempDir::new().unwrap();
        let map = dir.path().join("地図.png");
        fs::write(&map, png(width, height)).unwrap();
        self.import_images(cx, vec![map], false).remove(0)
    }

    fn import_images(&self, cx: &mut TestAppContext, paths: Vec<PathBuf>, link: bool) -> Vec<ItemId> {
        let task = self.ws(cx, |ws, w, cx| ws.import_images_from(paths, link, w, cx));
        cx.foreground_executor().block_test(task)
    }
}

#[gpui::test]
fn pictures_dropped_on_the_tree_become_image_items(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let map = dir.path().join("地図.png");
    let bytes = png(3, 2);
    fs::write(&map, &bytes).unwrap();
    let research = win.research(cx);
    let tree = win.tree(cx);

    tree.update(cx, |t, cx| t.import_files(&f.a, DropAt::After, vec![map.clone()], cx));
    cx.run_until_parked();
    assert_eq!(tree_titles(cx, &win), ["A", "B"], "a picture does not go in the Manuscript");
    let why = Lang::En.t(ruqoku_core::project::StoreError::NotForManuscript.key());
    assert_eq!(win.notice_texts(cx).last(), Some(&why));

    tree.update(cx, |t, cx| t.import_files(&research, DropAt::Into, vec![map], cx));
    cx.run_until_parked();
    assert_eq!(win.children(cx, &research), [("地図".to_string(), ItemKind::Image)]);
    let added = tree.read_with(cx, |t, cx| t.selection(cx));
    assert_eq!(added.len(), 1, "the new item is selected");
    win.flush(cx);
    let asset = win.project(cx).read_with(cx, |m, _| m.project().item_path(&added[0]));
    assert_eq!(fs::read(asset).unwrap(), bytes, "the picture is copied into its item");
    win.close(cx);
}

#[gpui::test]
fn text_and_pictures_dropped_together_are_both_added(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let txt = dir.path().join("取材.txt");
    fs::write(&txt, "駅前の喫茶店。\n").unwrap();
    let map = dir.path().join("地図.png");
    fs::write(&map, png(3, 2)).unwrap();
    let doc = dir.path().join("原稿.docx");
    fs::write(&doc, b"PK not a picture").unwrap();
    let research = win.research(cx);
    let tree = win.tree(cx);

    tree.update(cx, |t, cx| t.import_files(&research, DropAt::Into, vec![map, doc, txt], cx));
    cx.run_until_parked();
    assert_eq!(
        win.children(cx, &research),
        [("取材".to_string(), ItemKind::Text), ("地図".to_string(), ItemKind::Image)]
    );
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)).len(), 2, "all that was added is selected");
    let refused = win.notice_texts(cx).into_iter().find(|t| t.contains("原稿.docx"));
    let only = Lang::En.t("tree.import_files_only");
    assert!(refused.is_some_and(|t| t.contains(&only)), "{:?}", win.notice_texts(cx));
    win.close(cx);
}

#[gpui::test]
fn an_oversized_picture_is_refused_by_name(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let big = dir.path().join("巨大.png");
    fs::File::create(&big).unwrap().set_len(51 * 1024 * 1024).unwrap();
    let research = win.research(cx);
    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.import_files(&research, DropAt::Into, vec![big], cx));
    cx.run_until_parked();
    assert!(win.children(cx, &research).is_empty());
    let notice = win.notice_texts(cx).into_iter().find(|t| t.contains("巨大.png"));
    let why = ruqoku_core::images::ImageError::TooLarge { bytes: 51 * 1024 * 1024 }.message(Lang::En);
    assert!(notice.is_some_and(|t| t.contains(&why)), "{:?}", win.notice_texts(cx));
    win.close(cx);
}

#[gpui::test]
fn image_items_open_in_the_viewer_and_come_back(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let id = win.import_picture(cx, 3, 2);

    win.open_item(cx, &id);
    win.settle(cx);
    let pane = win.pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.editor().is_none() && p.image().is_some()), "the viewer, not the editor");
    assert!(win.shown(cx, "image-picture"));
    let view = win.image_view(cx, 0);
    assert_eq!(view.read_with(cx, |v, _| v.summary()), ["PNG", "3 × 2", "100%"], "a small picture is never enlarged");

    view.update(cx, |v, cx| v.rotate(true, cx));
    win.settle(cx);
    assert_eq!(view.read_with(cx, |v, _| v.summary())[1], "2 × 3", "turned a quarter");
    win.close(cx);

    let win = open(cx, &f.root);
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(id)]);
    assert!(win.shown(cx, "image-picture"), "the workspace shows the picture again");
    let view = win.image_view(cx, 0);
    assert_eq!(view.read_with(cx, |v, _| v.summary())[1], "3 × 2", "turning is for viewing only");
    win.close(cx);
}

fn reference_pdf(scan_only: bool) -> Vec<u8> {
    pdf_pages((!scan_only).then_some("取材"))
}

fn pdf_pages(first: Option<&str>) -> Vec<u8> {
    use ruqoku_core::font::FamilyId;
    use ruqoku_text::proof::{Glyph, Page, Picture, Proof};

    let fonts = Arc::new(ruqoku_text::FontRegistry::bundled().unwrap());
    let face = fonts.load(&FamilyId::Bundled("noto-serif-jp".into()), 400).unwrap();
    let text = |s: &str| Page {
        glyphs: s
            .chars()
            .enumerate()
            .map(|(i, c)| Glyph {
                id: fonts.face(face).glyph_for(c).unwrap(),
                face,
                size: 12.0,
                // The second occurrence of 海辺 straddles a column break.
                x: 80.0 - 18.0 * (i / 3) as f32,
                y: 40.0 + 12.0 * (i % 3) as f32,
                text: Some(c.to_string()),
                sideways: false,
            })
            .collect(),
        ..Page::default()
    };
    let picture = Picture { png: Arc::new(png(4, 6)), x: 20.0, y: 15.0, width: 120.0, height: 180.0 };
    let scan = Page { picture: Some(picture), ..Page::default() };
    let pages = if let Some(first) = first { vec![text(first), scan, text("海辺海辺")] } else { vec![scan] };
    ruqoku_text::pdf::encode(&Proof {
        pages,
        fonts,
        width: 160.0,
        height: 220.0,
        title: "資料".into(),
        author: String::new(),
    })
    .unwrap()
}

impl Win {
    fn import_pdf(&self, cx: &mut TestAppContext, scan_only: bool) -> ItemId {
        self.import_pdf_bytes(cx, reference_pdf(scan_only))
    }

    fn import_pdf_bytes(&self, cx: &mut TestAppContext, bytes: Vec<u8>) -> ItemId {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("旅程.PDF");
        fs::write(&path, bytes).unwrap();
        let task = self.ws(cx, |ws, w, cx| ws.import_pdfs_from(vec![path], w, cx));
        let mut ids = cx.foreground_executor().block_test(task);
        self.settle(cx);
        ids.remove(0)
    }

    fn pdf(&self, cx: &mut TestAppContext, i: usize) -> Entity<ruqoku_ui::pdf_view::PdfView> {
        self.pane(cx, i).read_with(cx, |p, _| p.pdf_view().cloned().expect("a PDF reader"))
    }

    fn rescan_files(&self, cx: &mut TestAppContext, paths: impl IntoIterator<Item = PathBuf>) {
        let project = self.project(cx);
        let (scanner, batch) = project.update(cx, |m, _| {
            for path in paths {
                m.look_again(path);
            }
            m.take_batch().unwrap()
        });
        self.ws(cx, |ws, _, cx| ws.outside_changed(scanner.scan(&batch), cx));
        self.settle(cx);
    }
}

#[gpui::test]
fn dropped_pdfs_respect_the_manuscript_and_a_locked_pane(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let pdf = dir.path().join("地図.PdF");
    let bad = dir.path().join("invalid.pdf");
    let image = dir.path().join("現地.png");
    fs::write(&pdf, reference_pdf(true)).unwrap();
    fs::write(&bad, b"not a PDF").unwrap();
    fs::write(&image, png(4, 3)).unwrap();
    let research = win.research(cx);
    win.tree(cx).update(cx, |t, cx| t.import_files(&f.a, DropAt::After, vec![pdf.clone()], cx));
    win.settle(cx);
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);
    assert!(win.children(cx, &research).is_empty(), "an explicit drop isn't redirected");
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    win.pane(cx, 0).update(cx, |_, cx| cx.emit(PaneEvent::DroppedFiles(vec![bad, pdf, image])));
    win.settle(cx);
    assert_eq!(win.children(cx, &research), [("地図".into(), ItemKind::Pdf), ("現地".into(), ItemKind::Image)]);
    assert!(win.notice_texts(cx).iter().any(|s| s.contains("invalid.pdf") && s.contains(&Lang::En.t("pdf.damaged"))));
    assert_eq!(win.items(cx)[0], Some(f.a.clone()));
    assert!(win.pane(cx, 1).read_with(cx, |p, _| p.pdf_view().is_some()));
    win.close(cx);
}

#[gpui::test]
fn pdf_import_reopens_without_the_source_and_each_pane_has_its_own_page_and_zoom(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let id = win.import_pdf(cx, false);
    let research = win.research(cx);
    assert_eq!(win.children(cx, &research), [("旅程".into(), ItemKind::Pdf)]);
    assert_eq!(win.items(cx), [Some(id.clone())]);
    win.close(cx);

    let win = open(cx, &f.root);
    win.settle(cx);
    let view = win.pdf(cx, 0);
    assert_eq!(view.read_with(cx, |v, _| v.summary()), ["PDF", "1 / 3", "100%"]);
    assert!(win.shown(cx, "pdf-page-0"));
    assert!(!win.shown(cx, "pdf-page-2"));
    win.click_on(cx, "pdf-next");
    win.settle(cx);
    assert_eq!(view.read_with(cx, |v, _| v.page()), 2);
    assert!(win.shown(cx, "pdf-page-1"));
    let center = win.bounds_of(cx, "pdf-viewport").center();
    let top = win.bounds_of(cx, "pdf-page-1").top();
    wheel(cx, &win, (center.x.as_f32(), center.y.as_f32()));
    assert!(win.bounds_of(cx, "pdf-page-1").top() < top, "the wheel scrolls the sheet rather than zooming");
    win.click_on(cx, "pdf-page-input");
    win.press(cx, "ctrl-a");
    win.type_text(cx, "３");
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.shown(cx, "pdf-page-2"));
    win.press(cx, "ctrl-=");
    win.settle(cx);
    assert_eq!(view.read_with(cx, |v, _| v.summary()), ["PDF", "3 / 3", "125%"]);
    win.press(cx, "ctrl-\\");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(id.clone()), Some(id.clone())]);
    let right = win.pdf(cx, 1);
    assert_eq!(right.read_with(cx, |v, _| v.summary()), ["PDF", "1 / 3", "100%"]);
    win.focus_pane(cx, 1);
    win.press(cx, "pagedown ctrl-= ctrl-0");
    win.settle(cx);
    assert_eq!(right.read_with(cx, |v, _| v.summary()), ["PDF", "2 / 3", "100%"]);
    assert_eq!(view.read_with(cx, |v, _| v.summary()), ["PDF", "3 / 3", "125%"]);
    win.close(cx);
}

#[gpui::test]
fn pdf_reader_keeps_its_place_and_selection_across_its_own_saves(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let id = win.import_pdf(cx, false);
    let view = win.pdf(cx, 0);
    let project = win.project(cx);
    let dir = project.read_with(cx, |m, _| m.project().root().to_owned());
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-a");
    win.settle(cx);
    let center = win.bounds_of(cx, "pdf-viewport").center();
    wheel(cx, &win, (center.x.as_f32(), center.y.as_f32()));
    let top = win.bounds_of(cx, "pdf-page-0").top();
    assert!(top < win.bounds_of(cx, "pdf-viewport").top());
    let saved = |cx: &mut TestAppContext| {
        win.flush(cx);
        let pdf = project.read_with(cx, |m, _| m.project().item_path(&id));
        win.rescan_files(cx, [dir.join("project.toml"), pdf]);
        assert_eq!(win.bounds_of(cx, "pdf-page-0").top(), top);
        assert!(view.read_with(cx, |v, _| v.selected_text().is_some()));
    };
    saved(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&id, "旅程表")).unwrap());
    saved(cx);
    win.close(cx);
}

#[gpui::test]
fn pdf_memos_survive_trash_and_stay_out_of_the_manuscript(cx: &mut TestAppContext) {
    use ruqoku_ui::export_dialog::{Format, Output};
    let (f, win) = start(cx);
    let id = win.import_pdf(cx, false);
    assert_eq!(win.inspected(cx), [id.clone()]);
    win.click_on(cx, "add-memo");
    win.type_text(cx, "第3頁の引用");
    win.settle(cx);
    win.focus_tree(cx);
    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&id), cx));
    win.settle(cx);
    tree.update(cx, |t, cx| t.restore(std::slice::from_ref(&id), cx));
    win.open_item(cx, &id);
    win.settle(cx);
    assert!(win.shown(cx, "pdf-page-0"));
    let notes = win.project(cx).read_with(cx, |m, _| m.project().plain_file(&id, TextKind::Notes).read().unwrap());
    assert_eq!(notes, "第3頁の引用");
    win.press(cx, "ctrl-\\");
    win.open_item(cx, &f.a);
    win.type_text(cx, "続き");
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(id)]);
    assert_eq!(win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx)), Some(7));
    let export = win.open_export(cx);
    export.update(cx, |d, cx| d.set_format(Format::Pdf, cx));
    win.settle(cx);
    let Output::Pdf(_, proof) = export.read_with(cx, |d, cx| d.pending(cx).unwrap().output) else { panic!() };
    let text: String = proof.pages.iter().flat_map(|p| &p.glyphs).filter_map(|g| g.text.as_deref()).collect();
    assert!(text.contains("続き") && text.contains("四五"));
    assert!(!text.contains("海辺") && !text.contains("引用") && !text.contains("旅程"));
    win.close(cx);
}

#[gpui::test]
fn double_clicking_a_pdf_word_survives_a_small_drag(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    win.import_pdf_bytes(cx, pdf_pages(Some("sea")));
    let view = win.pdf(cx, 0);
    let page = win.bounds_of(cx, "pdf-page-0");
    let position =
        point(page.left() + page.size.width * (86.0 / 160.0), page.top() + page.size.height * (36.0 / 220.0));
    win.with(cx, |w, cx| {
        left_down(w, cx, position, 2);
        let end = position + point(px(1.), px(0.));
        drag_to(w, cx, end);
        left_up(w, cx, end, 2);
    });
    assert_eq!(view.read_with(cx, |v, _| v.selected_text().map(str::to_owned)).as_deref(), Some("sea"));
    win.close(cx);
}

#[gpui::test]
fn pdf_selection_copy_and_find_follow_the_vertical_glyphs_after_zoom(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    win.import_pdf(cx, false);
    let view = win.pdf(cx, 0);
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-=");
    win.settle(cx);
    let page = win.bounds_of(cx, "pdf-page-0");
    let glyph =
        |y: f32| point(page.left() + page.size.width * (86.0 / 160.0), page.top() + page.size.height * (y / 220.0));
    win.with(cx, |w, cx| {
        left_down(w, cx, glyph(36.0), 1);
        drag_to(w, cx, glyph(48.0));
        left_up(w, cx, glyph(48.0), 1);
    });
    assert_eq!(view.read_with(cx, |v, _| v.selected_text().map(str::to_owned)).as_deref(), Some("取材"));
    win.press(cx, "ctrl-c");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("取材"));
    win.press(cx, "ctrl-f");
    win.settle(cx);
    let at = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.matches().map(|(m, i)| (m.len(), i, v.page())));
    assert_eq!(at(cx), Some((1, Some(0), 1)), "Find takes the selection");
    win.type_text(cx, "海辺");
    win.settle(cx);
    assert_eq!(at(cx), Some((2, Some(0), 3)));
    win.press(cx, "enter");
    assert_eq!(at(cx), Some((2, Some(1), 3)));
    win.press(cx, "f3");
    assert_eq!(at(cx), Some((2, Some(0), 3)));
    win.press(cx, "escape ctrl-a ctrl-c");
    assert!(!view.read_with(cx, |v, _| v.find_open()));
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("取材\n\n海辺海辺"));
    win.close(cx);
}

#[gpui::test]
fn project_search_opens_the_second_pdf_match_on_a_later_page_and_continues(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "海辺", "別");
    let win = open(cx, &f.root);
    let id = win.import_pdf(cx, false);
    win.open_item(cx, &f.b);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "海辺");
    win.settle(cx);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    search.read_with(cx, |s, _| {
        assert_eq!(s.results().len(), 2);
        assert_eq!(s.results()[1].id, id);
        assert_eq!(s.results()[1].hits.len(), 2);
    });
    win.press(cx, "enter enter enter");
    win.settle(cx);
    let view = win.pdf(cx, 0);
    assert_eq!(view.read_with(cx, |v, _| v.matches().unwrap().1), Some(1));
    assert_eq!(view.read_with(cx, |v, _| v.page()), 3);
    assert!(win.shown(cx, "pdf-page-2"));
    win.focus_pane(cx, 0);
    win.press(cx, "f3");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn pdf_search_forgets_an_edited_file_even_if_its_size_and_time_did_not_change(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let id = win.import_pdf(cx, false);
    win.flush(cx);
    let path = win.project(cx).read_with(cx, |m, _| m.project().item_path(&id));
    win.rescan_files(cx, [path.clone()]); // The import itself.
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.set_query("取材", w, cx)));
    win.settle(cx);
    let found = |cx: &mut TestAppContext| search.read_with(cx, |s, _| s.results().iter().any(|r| r.id == id));
    assert!(found(cx));
    let original = fs::read(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let replace = |cx: &mut TestAppContext, bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
        win.rescan_files(cx, [path.clone()]);
    };
    replace(cx, &vec![0; original.len()]);
    assert!(!found(cx));
    replace(cx, &original);
    assert!(found(cx));
    win.close(cx);
}

#[gpui::test]
fn a_scan_is_viewable_and_a_missing_pdf_can_be_repaired_in_place(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let id = win.import_pdf(cx, true);
    let view = win.pdf(cx, 0);
    assert!(win.shown(cx, "pdf-page-0"));
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-f");
    win.settle(cx);
    assert!(win.shown(cx, "viewer-find-status"), "a scan reports no searchable text even before typing");
    win.type_text(cx, "取材");
    win.settle(cx);
    assert!(view.read_with(cx, |v, _| v.matches().unwrap().0.is_empty()));
    win.flush(cx);
    let project = win.project(cx);
    let path = project.read_with(cx, |m, _| m.project().item_path(&id));
    let rescan = |cx: &mut TestAppContext| win.rescan_files(cx, [path.clone()]);
    rescan(cx); // The project's own write.
    fs::remove_file(&path).unwrap();
    rescan(cx);
    assert_eq!(view.read_with(cx, |v, _| v.failure()), Some(ruqoku_core::pdf::PdfError::Missing));
    fs::write(&path, reference_pdf(false)).unwrap();
    rescan(cx);
    assert!(win.shown(cx, "pdf-page-0"));
    assert_eq!(view.read_with(cx, |v, _| v.matches().unwrap().1), Some(0));
    win.close(cx);
}

fn preview_pages(cx: &mut TestAppContext, win: &Win) -> usize {
    win.press(cx, "f8");
    win.settle(cx);
    let pages = win.ws.read_with(cx, |ws, cx| ws.export_dialog().unwrap().read(cx).page_count());
    win.press(cx, "escape");
    win.settle(cx);
    pages
}

#[gpui::test]
fn a_repaired_comments_file_restores_the_plate_to_the_open_document_and_preview(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{self, Comment, Kind};
    setup(cx);
    let f = fixture();
    let path = attachments(&f, &f.a).join("comments.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[[comments").unwrap();
    let win = open(cx, &f.root);
    let image = f._dir.path().join("地図.png");
    fs::write(&image, png(3, 2)).unwrap();
    let id = win.import_images(cx, vec![image], false).remove(0);
    win.open_item(cx, &f.a);
    win.settle(cx);
    let doc = win.doc(cx, 0);
    assert_eq!(preview_pages(cx, &win), 0, "unknown illustrations block printing");
    let plate = doc.read_with(cx, |m, _| {
        let at = m.doc().end();
        Comment::new(m.doc(), at..at, Kind::Illustration(id), "地図".into())
    });
    fs::write(&path, comments::to_toml(std::slice::from_ref(&plate))).unwrap();
    outside(cx, &win, &[path]);
    assert_eq!(doc.read_with(cx, |m, _| m.comments().to_vec()), [plate]);
    assert_eq!(preview_pages(cx, &win), 2, "the repaired page and illustration both print");
    win.close(cx);
}

#[gpui::test]
fn text_export_cannot_silently_omit_unreadable_revision_notes(cx: &mut TestAppContext) {
    use ruqoku_core::export::CommentExport;

    setup(cx);
    let f = fixture();
    let path = attachments(&f, &f.a).join("comments.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[[comments").unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    win.press(cx, "secondary-shift-e");
    win.settle(cx);
    let dialog = win.ws.read_with(cx, |ws, _| ws.export_dialog().unwrap().clone());
    for comments in [CommentExport::InlineAll, CommentExport::EndnotesOpen, CommentExport::Omit] {
        dialog.update(cx, |d, cx| d.choose(cx, |c| c.opts.comments = comments));
        win.settle(cx);
        assert_eq!(dialog.read_with(cx, |d, cx| d.pending(cx).is_none()), comments.includes_any());
    }
    win.press(cx, "escape");
    win.close(cx);
}

#[gpui::test]
fn damaged_notes_warn_beside_the_last_readable_list_until_repaired(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "雨", "風");
    let d = notation::read_document("雨");
    let note = Comment::new(&d, d.start()..d.end(), ruqoku_core::comments::Kind::REVISION, "確認".into());
    write_comments(&f, &[(&f.a, std::slice::from_ref(&note))]);
    let path = attachments(&f, &f.a).join("comments.toml");
    let good = fs::read(&path).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.settle(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::OpenComments), cx));
    win.settle(cx);
    fs::write(&path, "[[comments").unwrap();
    outside(cx, &win, std::slice::from_ref(&path));
    win.settle(cx);
    assert!(win.a11y(cx).contains("Could not read comments.toml"));
    assert_eq!(win.doc(cx, 0).read_with(cx, |m, _| m.comments().to_vec()), [note]);
    assert_eq!(preview_pages(cx, &win), 0, "the cached notes may be missing illustrations");
    fs::write(&path, good).unwrap();
    outside(cx, &win, &[path]);
    win.settle(cx);
    assert!(!win.a11y(cx).contains("Could not read comments.toml"));
    assert_eq!(preview_pages(cx, &win), 1);
    win.close(cx);
}

#[gpui::test]
fn an_untyped_note_is_reported_and_cannot_be_silently_overwritten(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    setup(cx);
    let f = fixture();
    let path = attachments(&f, &f.a).join("comments.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let untyped = r#"[[comments]]
id = "note-1"
start_para = 0
start_off = 0
end_para = 0
end_off = 3
quote = "一"
body = "見直す"
created = "2026-12-15T15:00:00Z"
"#;
    fs::write(&path, untyped).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.settle(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::OpenComments), cx));
    win.settle(cx);
    assert!(win.a11y(cx).contains("Could not read comments.toml"));
    win.doc(cx, 0).update(cx, |m, cx| {
        let at = m.doc().start();
        m.add_comment(at..at, Kind::REVISION, "見直す".into(), cx);
    });
    flush(cx, &win);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [path.clone()]);
    assert_eq!(fs::read_to_string(&path).unwrap(), untyped);
    assert_eq!(preview_pages(cx, &win), 0, "the new note has not replaced the damaged file");
    win.ws(cx, |ws, w, cx| ws.resolve_conflict(path, true, w, cx));
    win.flush(cx);
    assert_eq!(preview_pages(cx, &win), 1, "Keep mine accepts the local notes for export");
    win.close(cx);
}

fn illustrated_document(cx: &mut TestAppContext) -> (Fixture, Win, ItemId) {
    use ruqoku_ui::actions::InsertIllustration;
    let (f, win) = start(cx);
    let id = win.import_picture(cx, 3, 2);
    win.open_item(cx, &f.a);
    win.settle(cx);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(InsertIllustration), cx));
    win.settle(cx);
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().cloned().unwrap());
    finder.read_with(cx, |f, _| {
        assert_eq!(f.kind(), FinderKind::Illustrations);
        assert_eq!(f.rows().len(), 1);
        assert_eq!(f.rows()[0][0], "地図");
    });
    win.press(cx, "enter");
    win.settle(cx);
    (f, win, id)
}

#[gpui::test]
fn an_illustration_can_be_placed_and_removed_without_changing_prose_or_the_image(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    let (_f, win, id) = illustrated_document(cx);
    let model = win.doc(cx, 0);
    model.read_with(cx, |m, _| {
        let note = &m.comments()[0];
        assert_eq!(note.kind, Kind::Illustration(id.clone()));
        assert_eq!(note.body, "地図");
        assert_eq!(note.start, m.doc().end());
        assert_eq!(m.doc().plain_text(), "一二三");
    });
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx)));
    win.settle(cx);
    win.click_on(cx, "kind-filter-Illustrations");
    win.settle(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "comment-menu-0");
    win.settle(cx);
    let menu = win.a11y(cx);
    for only_notes in ["Mark as resolved", "Make it foreshadowing"] {
        assert!(!menu.contains(only_notes), "an illustration can't be asked to {only_notes}");
    }
    win.choose_from_menu(cx, &["Edit alternative text"]);
    win.settle(cx);
    win.press(cx, "backspace enter");
    win.settle(cx);
    assert!(model.read_with(cx, |m, _| m.comments()[0].body.is_empty()), "decorative illustration");
    win.click_on(cx, "comment-menu-0");
    win.settle(cx);
    win.choose_from_menu(cx, &["Edit alternative text", "Remove illustration from text"]);
    win.settle(cx);
    assert!(model.read_with(cx, |m, _| m.comments().is_empty()));
    assert!(win.project(cx).read_with(cx, |m, _| m.project().image_source(&id).is_some()));
    win.close(cx);
}

#[gpui::test]
fn the_render_preview_pages_right_to_left_and_returns_to_the_same_caret(cx: &mut TestAppContext) {
    use ruqoku_core::export::Scope;
    let (_f, win, _) = illustrated_document(cx);
    let dialog = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.export_dialog().cloned());
    let caret = win.caret(cx, 0);
    win.press(cx, "f8");
    win.settle(cx);
    let preview = dialog(cx).expect("F8 shows the typeset document");
    preview.read_with(cx, |d, cx| {
        assert_eq!(d.choice().scope, Scope::Document);
        assert_eq!(d.page_count(), 2, "one page of prose and the illustration");
        assert_eq!(d.page(), 0);
        assert!(d.pending(cx).unwrap().output.names()[0].ends_with(".pdf"));
    });
    win.press(cx, "ctrl-shift-tab");
    win.settle(cx);
    win.press(cx, "end ctrl-tab");
    win.settle(cx);
    assert_eq!(preview.read_with(cx, |d, _| d.page()), 0, "Text view cannot turn a hidden PDF page");
    for (key, page) in [("left", 1), ("left", 1), ("right", 0), ("pagedown", 1), ("pageup", 0)] {
        win.press(cx, key);
        win.settle(cx);
        assert_eq!(preview.read_with(cx, |d, _| d.page()), page, "{key}");
    }
    win.press(cx, "f8");
    win.settle(cx);
    assert!(dialog(cx).is_none() && win.editor_focused(cx, 0));
    assert_eq!(win.caret(cx, 0), caret);
    win.press(cx, "enter");
    win.type_text(cx, "続き");
    win.press(cx, "f8");
    win.settle(cx);
    assert_eq!(dialog(cx).unwrap().read_with(cx, |d, _| d.page_count()), 3, "live text after the plate");
    assert_eq!(dialog(cx).unwrap().read_with(cx, |d, _| d.page()), 2, "opens at the caret after the plate");
    win.press(cx, "right");
    win.press(cx, "up");
    win.settle(cx);
    let (layout, page) = dialog(cx).unwrap().read_with(cx, |d, _| (d.layout(), d.page()));
    assert_eq!(layout, ruqoku_core::book::Layout::Manuscript);
    assert_eq!(page, 1, "changing the layout keeps the same illustration in view");
    win.press(cx, "ctrl-tab");
    win.settle(cx);
    assert!(dialog(cx).unwrap().read_with(cx, |d, cx| d.pending(cx).unwrap().output.names()[0].ends_with(".epub")));
    win.press(cx, "escape");
    win.settle(cx);
    assert!(dialog(cx).is_none() && win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn export_keeps_an_illustration_without_spending_an_episode_number(cx: &mut TestAppContext) {
    use ruqoku_core::export::{Heading, Titles};
    use ruqoku_ui::export_dialog::{Format, Output};

    let (_f, win, _) = illustrated_document(cx);
    win.press(cx, "ctrl-a backspace");
    let dialog = win.open_export(cx);
    let output = |cx: &mut TestAppContext, format| {
        dialog.update(cx, |d, cx| d.set_format(format, cx));
        win.settle(cx);
        dialog.read_with(cx, |d, cx| d.pending(cx).unwrap().output)
    };
    let Output::Epub(_, original) = output(cx, Format::Epub) else { panic!() };
    assert_eq!(original.chapters[0].title, "A");
    dialog.update(cx, |d, cx| {
        d.choose(cx, |c| {
            c.files.titles = Titles::Every;
            c.files.heading = Heading::EpisodeKanji;
        });
    });
    let Output::Text(files, _) = output(cx, Format::Text) else { panic!() };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].text.lines().collect::<Vec<_>>(), ["第一話", "", "四五"]);
    let Output::Pdf(_, proof) = output(cx, Format::Pdf) else { panic!() };
    assert_eq!(proof.pages.len(), 2);
    assert!(proof.pages[0].picture.is_some());
    let text: String = proof.pages[1].glyphs.iter().filter_map(|g| g.text.as_deref()).collect();
    assert!(text.ends_with("第一話"), "{text}");

    let dir = tempfile::tempdir().unwrap();
    for format in [Format::Epub, Format::Docx] {
        let file = output(cx, format);
        file.write(dir.path()).unwrap();
        let bytes = fs::read(dir.path().join(&file.names()[0])).unwrap();
        let contains = |s: &str| bytes.windows(s.len()).any(|w| w == s.as_bytes());
        if format == Format::Epub {
            assert!(contains(">挿絵</a>") && contains(">第一話</a>"));
            assert!(!contains(">A</a>"));
        } else {
            assert!(contains(r#"w:name="第一話""#));
            assert!(!contains(r#"w:name="挿絵""#));
        }
        assert!(!contains("第二話"));
    }
    win.close(cx);
}

#[gpui::test]
fn the_export_dialog_writes_illustrated_print_and_book_files(cx: &mut TestAppContext) {
    use ruqoku_core::book::Layout;
    use ruqoku_core::export::{Heading, Scope};
    use ruqoku_ui::export_dialog::{Format, Output};
    let (_f, win, _) = illustrated_document(cx);
    win.press(cx, "enter");
    win.type_text(cx, "続き");
    let out = tempfile::TempDir::new().unwrap();
    let dialog = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.export_dialog().cloned());
    for (format, extension) in [(Format::Pdf, ".pdf"), (Format::Epub, ".epub"), (Format::Docx, ".docx")] {
        win.press(cx, "ctrl-shift-e");
        win.settle(cx);
        let export = dialog(cx).unwrap();
        export.update(cx, |d, cx| {
            assert_eq!(d.choice().scope, Scope::Manuscript);
            assert!(d.pending(cx).unwrap().output.names().iter().all(|name| name.ends_with(".txt")));
            d.set_scope(Scope::Document, cx);
            d.set_format(format, cx);
            if format == Format::Pdf {
                d.choose(cx, |c| c.files.heading = Heading::ChapterKanji);
            }
        });
        win.settle(cx);
        if format == Format::Pdf {
            let Output::Pdf(_, proof) = export.read_with(cx, |d, cx| d.pending(cx).unwrap().output) else { panic!() };
            let text: String = proof.pages[0].glyphs.iter().filter_map(|g| g.text.as_deref()).collect();
            assert!(text.ends_with("第一章"), "the running head uses the generated title: {text}");
            export.update(cx, |d, cx| d.set_layout(Layout::Manuscript, cx));
            win.settle(cx);
        }
        let names = export.read_with(cx, |d, cx| d.pending(cx).expect("files ready").output.names());
        assert_eq!(names.len(), 1);
        assert!(names[0].ends_with(extension));
        let pages = export.read_with(cx, |d, _| d.page_count());
        assert_eq!(pages, if format == Format::Pdf { 3 } else { 0 });
        let dir = out.path().to_path_buf();
        win.press(cx, "enter");
        cx.simulate_path_prompt_response(move |_| Some(vec![dir]));
        win.settle(cx);
        assert!(dialog(cx).is_none());
        let bytes = fs::read(out.path().join(&names[0])).unwrap();
        let contains = |s: &[u8]| bytes.windows(s.len()).any(|w| w == s);
        match format {
            Format::Pdf => {
                assert!(bytes.starts_with(b"%PDF-") && contains(b"/Subtype /Image"));
                assert!(contains(format!("/Count {pages}").as_bytes()), "every preview page went to print");
            }
            Format::Epub => {
                assert!(bytes.starts_with(b"PK") && contains(b"EPUB/package.opf"));
                assert!(contains(b"EPUB/i2.png"), "the illustration comes after the first section");
                assert!(contains(">第一章</a>".as_bytes()));
            }
            Format::Docx => {
                assert!(bytes.starts_with(b"PK") && contains(b"word/document.xml"));
                assert!(contains(b"word/media/i1.png"));
                assert!(contains(r#"w:name="第一章""#.as_bytes()));
            }
            Format::Text => unreachable!(),
        }
    }
    win.close(cx);
}

#[gpui::test]
fn imported_pictures_go_after_the_selection(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let (one, two, far) = (dir.path().join("一.png"), dir.path().join("二.png"), dir.path().join("遠く.png"));
    for p in [&one, &two, &far] {
        fs::write(p, png(2, 2)).unwrap();
    }
    let research = win.research(cx);
    let project = win.project(cx);
    let [first, _] = ["資料", "後"].map(|t| {
        let at = Place::LastIn(research.clone());
        project.update(cx, |m, cx| m.command(cx, |p| p.create_item(ItemKind::Folder, t, at))).unwrap()
    });
    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.select_items(std::slice::from_ref(&first), cx));

    let added = win.import_images(cx, vec![one, two], false);
    let titles: Vec<String> = win.children(cx, &research).into_iter().map(|(t, _)| t).collect();
    assert_eq!(titles, ["資料", "一", "二", "後"]);
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), added, "the new items are selected");

    tree.update(cx, |t, cx| t.select_items(std::slice::from_ref(&f.a), cx));
    let linked = win.import_images(cx, vec![far.clone()], true).remove(0);
    assert_eq!(win.children(cx, &research).last().map(|c| c.0.as_str()), Some("遠く"), "not in the Manuscript");
    let image = project.read_with(cx, |m, _| m.project().item(&linked).and_then(|it| it.image.clone()));
    assert_eq!(image, Some(ruqoku_core::project::ImageRef::Link(far.clone())));
    win.flush(cx);
    let link = project.read_with(cx, |m, _| m.project().item_path(&linked));
    assert_eq!(link.extension().unwrap(), "link");
    assert_eq!(fs::read_to_string(link).unwrap().trim(), far.to_str().unwrap());
    win.close(cx);
}

#[gpui::test]
fn a_picture_pasted_in_the_tree_becomes_an_item(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let bytes = png(2, 2);
    cx.write_to_clipboard(ClipboardItem::from(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, bytes.clone())));
    win.focus_tree(cx);
    win.press(cx, "ctrl-v");
    let research = win.research(cx);
    assert_eq!(win.children(cx, &research), [("Pasted image".to_string(), ItemKind::Image)]);
    let id = win.tree(cx).read_with(cx, |t, cx| t.selection(cx)).remove(0);
    win.flush(cx);
    let asset = win.project(cx).read_with(cx, |m, _| m.project().item_path(&id));
    assert_eq!(fs::read(asset).unwrap(), bytes);
    win.close(cx);
}

#[gpui::test]
fn a_missing_linked_picture_can_be_located(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let gone = dir.path().join("消えた.png");
    fs::write(&gone, png(2, 2)).unwrap();
    let id = win.import_images(cx, vec![gone.clone()], true).remove(0);
    fs::remove_file(&gone).unwrap();

    win.open_item(cx, &id);
    win.settle(cx);
    let view = win.image_view(cx, 0);
    let missing = Some((ruqoku_core::images::ImageError::Missing, true));
    assert_eq!(view.read_with(cx, |v, _| v.failure()), missing);
    assert!(win.shown(cx, "image-missing") && win.shown(cx, "image-locate"));

    let found = dir.path().join("見つけた.png");
    fs::write(&found, png(4, 3)).unwrap();
    view.update(cx, |v, cx| v.relink(found, cx));
    win.settle(cx);
    assert!(win.shown(cx, "image-picture"), "the located picture is shown");
    assert_eq!(view.read_with(cx, |v, _| v.summary())[1], "4 × 3");

    win.focus_tree(cx);
    win.press(cx, "ctrl-z");
    win.settle(cx);
    assert_eq!(view.read_with(cx, |v, _| v.failure()), missing, "undo puts the old link back");
    assert!(win.shown(cx, "image-locate"));
    win.close(cx);
}

#[gpui::test]
fn image_cards_show_their_picture(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let id = win.import_picture(cx, 40, 30);
    let project = win.project(cx);
    project.update(cx, |m, cx| m.save_plain(&id, TextKind::Synopsis, "駅から北へ", cx));
    let research = win.research(cx);
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_cards(vec![research.clone()], w, cx)));
    win.settle(cx);
    assert!(win.shown(cx, "card-picture"), "the card shows the picture in place of the synopsis");

    let cards = pane.read_with(cx, |p, _| p.cards().cloned().expect("cards"));
    cards.update(cx, |v, cx| v.select_only(&id, cx));
    win.settle(cx);
    assert_eq!(win.inspected(cx), [id]);
    assert!(win.shown(cx, "inspector-picture"), "the inspector shows the picture above the synopsis");
    win.close(cx);
}

#[gpui::test]
fn pictures_dropped_on_a_pane_are_added(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let (one, two) = (dir.path().join("一.png"), dir.path().join("二.png"));
    fs::write(&one, png(2, 2)).unwrap();
    fs::write(&two, png(2, 2)).unwrap();
    let research = win.research(cx);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    pane.update(cx, |_, cx| cx.emit(PaneEvent::DroppedFiles(vec![one])));
    win.settle(cx);
    let first = win.project(cx).read_with(cx, |m, _| m.project().children(&research).to_vec());
    assert_eq!(first.len(), 1);
    assert_eq!(win.items(cx), [Some(first[0].clone())], "the picture opens where it was dropped");
    assert!(win.shown(cx, "image-picture"));

    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_cards(vec![research.clone()], w, cx)));
    win.settle(cx);
    pane.update(cx, |_, cx| cx.emit(PaneEvent::DroppedFiles(vec![two])));
    win.settle(cx);
    let titles: Vec<String> = win.children(cx, &research).into_iter().map(|(t, _)| t).collect();
    assert_eq!(titles, ["一", "二"], "last in the container the cards show");
    assert!(pane.read_with(cx, |p, _| p.is_cards()), "the cards stay");
    win.close(cx);
}

// Web pages. Captures go through a fake web set as the `Network`
// global, so that no test touches the network.

const PAGE: &str = "https://blog.example.jp/2024/rashomon.html";
const GATE: &str = "https://blog.example.jp/img/gate.png";

/// A web that answers from a table, and notes each address asked for.
#[derive(Default)]
struct FakeWeb {
    pages: std::sync::Mutex<std::collections::HashMap<String, (String, Vec<u8>)>>,
    asked: std::sync::Mutex<Vec<String>>,
}

impl FakeWeb {
    fn serve(&self, url: &str, content_type: &str, body: impl Into<Vec<u8>>) {
        self.pages.lock().unwrap().insert(url.to_string(), (content_type.to_string(), body.into()));
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl ruqoku_core::web::Fetch for FakeWeb {
    fn get(
        &self,
        url: &ruqoku_core::web::WebUrl,
        limit: u64,
        _: std::time::Instant,
    ) -> Result<ruqoku_core::web::Response, ruqoku_core::web::FetchError> {
        self.asked.lock().unwrap().push(url.as_str().to_string());
        let found = self.pages.lock().unwrap().get(url.as_str()).cloned();
        let (content_type, mut body) = found.ok_or(ruqoku_core::web::FetchError::Status(404))?;
        let over_limit = body.len() as u64 > limit;
        body.truncate(limit as usize);
        Ok(ruqoku_core::web::Response { final_url: url.clone(), content_type: Some(content_type), body, over_limit })
    }
}

/// A blog post with a picture, a link, and enough story to keep, with
/// `more` at its end.
fn story_page(more: &str) -> String {
    format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>羅生門 | 青空ブログ</title></head><body>
        <nav><a href="/">ホーム</a></nav>
        <article><h1>羅生門</h1>
        <p><img src="/img/gate.png" alt="門"></p>
        <p>ある日の暮方の事である。一人の下人が、羅生門の下で雨やみを待っていた。広い門の下には、この男のほかに誰もいない。ただ、所々丹塗の剥げた、大きな円柱に、蟋蟀が一匹とまっている。</p>
        <p>作者はさっき、「下人が雨やみを待っていた」と書いた。しかし、下人は雨がやんでも、格別どうしようと云う当てはない。ふだんなら、勿論、主人の家へ帰る可き筈である。</p>
        <p>下人は、頸をちぢめながら、山吹の汗袗に重ねた、紺の襖の肩を高くして門のまわりを見まわした。雨風の患のない、人目にかかる惧のない、一晩楽にねられそうな所があれば、そこでともかくも、夜を明かそうと思ったからである。</p>
        <p>続きは<a href="https://www.aozora.gr.jp/cards/000879/">青空文庫</a>で。</p>
        {more}
        </article></body></html>"#
    )
}

fn fake_web(cx: &mut TestAppContext) -> Arc<FakeWeb> {
    let web = Arc::new(FakeWeb::default());
    web.serve(PAGE, "text/html; charset=utf-8", story_page(""));
    web.serve(GATE, "image/png", png(4, 3));
    cx.update(|cx| cx.set_global(ruqoku_ui::project::Network(web.clone())));
    web
}

fn web_url(s: &str) -> ruqoku_core::web::WebUrl {
    ruqoku_core::web::WebUrl::parse(s).unwrap()
}

impl Win {
    /// Adds the page at `url` as the tree does, and lets its capture end.
    fn add_page(&self, cx: &mut TestAppContext, url: &str) -> ItemId {
        let tree = self.tree(cx);
        let ids = tree.update(cx, |t, cx| t.add_web_pages(vec![web_url(url)], cx));
        self.settle(cx);
        ids.into_iter().next().expect("the page is added")
    }

    fn web_view(&self, cx: &mut TestAppContext, i: usize) -> Entity<WebView> {
        let pane = self.pane(cx, i);
        pane.read_with(cx, |p, _| p.web_view().cloned().expect("the web snapshot viewer"))
    }

    /// The saved copy's text as the viewer shows it.
    fn page_text(&self, cx: &mut TestAppContext, i: usize) -> String {
        let view = self.web_view(cx, i);
        view.read_with(cx, |v, cx| v.text().map(|t| t.read(cx).rendered_text().as_str().to_string()).unwrap_or_default())
    }

    fn webpage(&self, cx: &mut TestAppContext, id: &ItemId) -> Option<ruqoku_core::project::WebPageRef> {
        self.project(cx).read_with(cx, |m, _| m.project().item(id).and_then(|it| it.webpage.clone()))
    }
}

#[gpui::test]
fn a_web_page_added_through_its_prompt_is_captured_and_read(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let web = fake_web(cx);
    let research = win.research(cx);
    win.choose_finder(cx, FinderKind::Commands, "Add web page");
    win.settle(cx);
    let prompt = win.ws.read_with(cx, |ws, _| ws.web_prompt().cloned()).expect("the command asks for an address");
    let input = prompt.read_with(cx, |p, _| p.input().clone());

    win.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value("javascript:alert(1)", w, cx)));
    win.press(cx, "enter");
    assert!(prompt.read_with(cx, |p, _| p.is_invalid()), "an address that is no web page is refused in place");
    assert!(win.ws.read_with(cx, |ws, _| ws.web_prompt().is_some()));
    assert!(win.children(cx, &research).is_empty());

    win.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value("blog.example.jp/2024/rashomon.html", w, cx)));
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.web_prompt().is_none()));
    let ids = win.project(cx).read_with(cx, |m, _| m.project().children(&research).to_vec());
    let [id] = ids.as_slice() else { panic!("one page is added in Research: {ids:?}") };
    assert_eq!(win.tree(cx).read_with(cx, |t, cx| t.selection(cx)), [id.clone()], "the new page is selected");
    assert_eq!(web.asked(), [PAGE, GATE], "the page and its picture are fetched once");
    let page = win.webpage(cx, id).unwrap();
    assert!(!page.bookmark_only && page.captured.is_some(), "{page:?}");
    assert_eq!(win.children(cx, &research), [("羅生門".to_string(), ItemKind::Webpage)], "titled by the page");

    let view = win.web_view(cx, 0);
    let text = win.page_text(cx, 0);
    assert!(text.contains("一人の下人が、羅生門の下で雨やみを待っていた"), "{text}");
    assert!(!text.contains("ホーム"), "the site's chrome is left out: {text}");
    assert_eq!(view.read_with(cx, |v, _| v.pictures().map(Pictures::len)), Some(1));
    for selector in ["web-title", "web-url", "web-page"] {
        assert!(win.shown(cx, selector), "{selector}");
    }
    let saved = Lang::En.t_args("webpage.captured", &[("title", "羅生門")]);
    assert!(win.notice_texts(cx).contains(&saved), "{:?}", win.notice_texts(cx));

    win.click_on(cx, "web-open-original");
    assert_eq!(cx.opened_url().as_deref(), Some(PAGE));
    win.click_on(cx, "web-copy-url");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some(PAGE));
    win.close(cx);
}

#[gpui::test]
fn web_addresses_pasted_in_the_tree_become_pages_that_are_captured(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let web = fake_web(cx);
    let research = win.research(cx);
    let tree = win.tree(cx);
    tree.update(cx, |t, cx| t.select_only(&research, cx));
    win.focus_tree(cx);

    cx.write_to_clipboard(ClipboardItem::new_string(format!("読みたい話\n{PAGE}")));
    win.press(cx, "ctrl-v");
    win.settle(cx);
    assert!(win.children(cx, &research).is_empty(), "text that is not all addresses adds no page");

    let gone = "https://blog.example.jp/gone";
    cx.write_to_clipboard(ClipboardItem::new_string(format!("{PAGE}\n\n  {gone}  \n")));
    win.press(cx, "ctrl-v");
    win.settle(cx);
    let ids = win.project(cx).read_with(cx, |m, _| m.project().children(&research).to_vec());
    assert_eq!(ids.len(), 2, "one page for each address");
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), ids, "both are selected");
    let mut asked = web.asked();
    asked.sort();
    assert_eq!(asked, [PAGE, gone, GATE], "each is captured");
    assert!(!win.webpage(cx, &ids[0]).unwrap().bookmark_only, "the first has a saved copy");
    assert!(win.webpage(cx, &ids[1]).unwrap().bookmark_only, "the second stays a bookmark");
    let failed = Lang::En.t_args(
        "webpage.capture_failed",
        &[("title", "blog.example.jp/gone"), ("error", &Lang::En.t_args("webpage.error.status", &[("status", "404")]))],
    );
    assert!(win.notice_texts(cx).contains(&failed), "{:?}", win.notice_texts(cx));

    win.project(cx).update(cx, |m, cx| m.undo_tree(false, cx)).unwrap().unwrap();
    win.settle(cx);
    assert!(win.children(cx, &research).is_empty(), "the paste is one step to undo");
    win.close(cx);
}

#[gpui::test]
fn a_page_is_captured_once_at_a_time_and_a_cancelled_capture_changes_nothing(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let web = fake_web(cx);
    let tree = win.tree(cx);
    let project = win.project(cx);
    let id = tree.update(cx, |t, cx| t.add_web_pages(vec![web_url(PAGE)], cx)).remove(0);
    project.update(cx, |m, cx| {
        assert!(m.is_capturing(&id));
        m.capture(&id, cx);
        m.cancel_capture(&id, cx);
        assert!(!m.is_capturing(&id));
    });
    win.settle(cx);
    assert!(web.asked().is_empty(), "a capture cancelled before it fetched fetches nothing");
    assert!(win.webpage(cx, &id).unwrap().bookmark_only);
    assert!(win.notice_texts(cx).is_empty(), "a cancel needs no word: {:?}", win.notice_texts(cx));

    win.open_item(cx, &id);
    project.update(cx, |m, cx| {
        m.capture(&id, cx);
        m.capture(&id, cx);
    });
    win.with(cx, frame);
    assert!(win.shown(cx, "web-capturing"), "the viewer shows the capture under way");
    assert!(win.shown(cx, selector("tree-capturing", id)), "and so does the tree");
    win.settle(cx);
    assert_eq!(web.asked(), [PAGE, GATE], "a second capture is not started while one runs");
    assert!(!win.shown(cx, "web-capturing"));
    assert!(win.page_text(cx, 0).contains("下人"));
    win.close(cx);
}

#[gpui::test]
fn capture_again_replaces_the_copy_once_confirmed(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let web = fake_web(cx);
    let id = win.add_page(cx, PAGE);
    win.open_item(cx, &id);
    assert!(win.page_text(cx, 0).contains("下人"));
    web.serve(PAGE, "text/html", story_page("<p>老婆の行方は、誰も知らない。</p>"));

    win.click_on(cx, "web-capture-again");
    assert!(cx.has_pending_prompt(), "the copy is replaced only once confirmed");
    let (again, cancel) = cx.update(|cx| (cx.t("webpage.capture_again"), cx.t("common.cancel")));
    cx.simulate_prompt_answer(&cancel);
    win.settle(cx);
    assert_eq!(web.asked().len(), 2, "Cancel fetches nothing");
    assert!(!win.page_text(cx, 0).contains("老婆の行方"));

    win.click_on(cx, "web-capture-again");
    cx.simulate_prompt_answer(&again);
    win.settle(cx);
    assert_eq!(web.asked().len(), 4);
    assert!(win.page_text(cx, 0).contains("老婆の行方"), "the viewer reads the new copy");
    win.close(cx);
}

#[gpui::test]
fn a_copy_changed_on_disk_is_read_again(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let _web = fake_web(cx);
    let id = win.add_page(cx, PAGE);
    win.open_item(cx, &id);
    win.flush(cx);
    let page = attachments(&f, &id).join("page.html");
    // The batch that brings Ruqoku's own write of the copy.
    win.rescan_files(cx, [page.clone()]);

    fs::write(&page, "<p>書き換えた下書き。<script>steal()</script><img src=\"https://tracker.example/p.png\"></p>")
        .unwrap();
    win.rescan_files(cx, [page.clone()]);
    let text = win.page_text(cx, 0);
    assert_eq!(text.trim(), "書き換えた下書き。", "read again, and sanitised again");
    let view = win.web_view(cx, 0);
    assert_eq!(view.read_with(cx, |v, _| v.pictures().map(Pictures::len)), Some(0));
    win.close(cx);
}

#[gpui::test]
fn a_missing_copy_says_so_and_is_captured_again_without_asking(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let web = fake_web(cx);
    let id = win.add_page(cx, PAGE);
    win.open_item(cx, &id);
    win.flush(cx);
    let page = attachments(&f, &id).join("page.html");
    // The batch that brings Ruqoku's own write of the copy.
    win.rescan_files(cx, [page.clone()]);

    fs::remove_file(&page).unwrap();
    win.rescan_files(cx, [page.clone()]);
    let view = win.web_view(cx, 0);
    assert_eq!(view.read_with(cx, |v, _| v.failure()), Some(ruqoku_core::web::PageError::Missing));
    assert!(win.shown(cx, "web-failed"), "says why there is nothing to read");
    win.click_on(cx, "web-failed-open");
    assert_eq!(cx.opened_url().as_deref(), Some(PAGE));

    let fetched = web.asked().len();
    win.click_on(cx, "web-failed-capture");
    assert!(!cx.has_pending_prompt(), "no readable copy is lost, so nothing is asked");
    win.settle(cx);
    assert!(web.asked().len() > fetched);
    assert_eq!(view.read_with(cx, |v, _| v.failure()), None);
    assert!(win.page_text(cx, 0).contains("下人"), "the new copy is read");
    win.close(cx);
}

#[gpui::test]
fn a_page_with_too_little_to_keep_stays_a_bookmark_with_its_notes(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let web = fake_web(cx);
    let app = "https://app.example.jp/";
    web.serve(app, "text/html", "<html><head><title>アプリ</title></head><body><div id=root></div><script>draw()</script></body></html>");
    let id = win.add_page(cx, app);
    let kept = Lang::En.t_args("webpage.kept_bookmark", &[("title", "アプリ")]);
    assert!(win.notice_texts(cx).contains(&kept), "{:?}", win.notice_texts(cx));
    win.open_item(cx, &id);
    let view = win.web_view(cx, 0);
    assert!(view.read_with(cx, |v, _| v.is_bookmark()), "shown as a bookmark");
    assert!(win.shown(cx, "web-bookmark") && win.shown(cx, "web-notes"));

    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    win.with(cx, |w, cx| {
        inspector.update(cx, |i, cx| {
            i.set_items(vec![id.clone()], w, cx);
            i.set_tab(InspectorTab::Details, w, cx);
        })
    });
    win.settle(cx);
    let notes = view.read_with(cx, |v, _| v.notes().clone());
    let inspector_notes = inspector.read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    win.focus_input(cx, &notes);
    win.type_text(cx, "あとで読む");
    win.settle(cx);
    assert_eq!(inspector_notes.read_with(cx, |s, _| s.value().to_string()), "あとで読む", "the inspector follows");

    win.focus_input(cx, &inspector_notes);
    win.type_text(cx, "。");
    win.settle(cx);
    let typed = inspector_notes.read_with(cx, |s, _| s.value().to_string());
    assert!(typed.contains('。') && typed.contains("あとで読む"), "{typed}");
    assert_eq!(notes.read_with(cx, |s, _| s.value().to_string()), typed, "and the viewer follows it");
    win.flush(cx);
    let file = win.project(cx).read_with(cx, |m, _| m.project().plain_file(&id, TextKind::Notes));
    assert_eq!(file.read().unwrap(), typed);

    // A bookmark has no copy to lose, so it is captured again at once.
    let before = web.asked().len();
    win.click_on(cx, "web-capture-again");
    assert!(!cx.has_pending_prompt());
    win.settle(cx);
    assert_eq!(web.asked().len(), before + 1);
    win.close(cx);
}

#[gpui::test]
fn saved_page_hits_follow_rendered_headings_quotes_and_tables(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let web = fake_web(cx);
    let page = story_page(
        "<h2>合図<br>続き</h2><blockquote><p>引用</p></blockquote>\
         <table><tr><th>名前</th><th>場所</th></tr><tr><td>門</td></tr></table>\
         <ul><li>項目</li></ul><p>合図 続き</p>",
    );
    web.serve(PAGE, "text/html; charset=utf-8", page);
    win.add_page(cx, PAGE);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "合図 続き");
    win.settle(cx);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let hits = search.read_with(cx, |s, _| s.results()[0].hits.clone());
    assert_eq!(hits.len(), 2);
    win.press(cx, "enter enter");
    win.settle(cx);
    let rendered = win.page_text(cx, 0);
    let view = win.web_view(cx, 0);
    view.read_with(cx, |v, _| {
        let (matches, current) = v.matches().unwrap();
        assert_eq!(current, Some(1));
        assert_eq!(matches.len(), hits.len());
        for (hit, range) in hits.iter().zip(matches) {
            let prefix = &rendered[..range.start];
            assert_eq!(hit.para, prefix.matches('\n').count());
            assert_eq!(hit.range.start, prefix.rsplit('\n').next().unwrap().len());
            assert_eq!(&rendered[range.clone()], "合図 続き");
        }
    });
    win.close(cx);
}

#[gpui::test]
fn linked_page_navigation_continues_into_the_next_document(cx: &mut TestAppContext) {
    let f = fixture_with(cx, "蟋蟀", "別");
    let win = open(cx, &f.root);
    let _web = fake_web(cx);
    let page = win.add_page(cx, PAGE);
    win.open_item(cx, &f.b);
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "蟋蟀");
    win.settle(cx);
    win.press(cx, "enter enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(page.clone())]);
    win.focus_pane(cx, 0);
    win.press(cx, "f3");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.focus_pane(cx, 0);
    win.press(cx, "shift-f3");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(page.clone())]);
    assert!(!win.shown(cx, "viewer-find"), "the bar would only repeat the panel beside it");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleTree), cx));
    win.settle(cx);
    win.click_on(cx, "viewer-find-next");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.focus_pane(cx, 0);
    win.press(cx, "shift-f3");
    win.settle(cx);
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-f enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(page)], "Mod+F looks in this page alone, and goes round it");
    win.close(cx);
}

#[gpui::test]
fn find_in_a_saved_page_steps_through_its_matches(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let web = fake_web(cx);
    web.serve(PAGE, "text/html; charset=utf-8", story_page("<p>ある<mark>下人</mark>の話。</p>"));
    let id = win.add_page(cx, PAGE);
    win.open_item(cx, &id);
    win.focus_pane(cx, 0);
    let view = win.web_view(cx, 0);
    win.press(cx, "secondary-f");
    assert!(view.read_with(cx, |v, _| v.find_open()), "Mod+F opens the find bar");
    assert!(win.shown(cx, "viewer-find"));
    win.type_text(cx, "下人");
    win.settle(cx);
    let text = win.page_text(cx, 0);
    assert!(text.contains("ある下人の話。"), "author highlights stay searchable: {text}");
    let expected: Vec<std::ops::Range<usize>> = text.match_indices("下人").map(|(i, s)| i..i + s.len()).collect();
    assert!(expected.len() >= 4, "{text}");
    let at = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.matches().map(|(m, c)| (m.to_vec(), c)));
    assert_eq!(at(cx), Some((expected.clone(), Some(0))));
    win.press(cx, "enter");
    assert_eq!(at(cx).unwrap().1, Some(1), "Enter goes to the next match");
    win.press(cx, "shift-enter");
    assert_eq!(at(cx).unwrap().1, Some(0), "Shift+Enter to the one before");
    win.press(cx, "shift-enter");
    assert_eq!(at(cx).unwrap().1, Some(expected.len() - 1), "round to the last");
    // The last hit is inside <mark>. Check the painted background, not
    // just the requested colours: inline styles can paint over Find.
    cx.executor().advance_clock(Duration::from_millis(300));
    win.with(cx, |w, cx| {
        use ruqoku_ui::theme::{chrome, contrast, over};
        frame(w, cx);
        let hit = chrome(cx).reading_highlight(expected.last().unwrap().clone(), true);
        let quads = w.painted_quads();
        let i = quads.iter().position(|q| q.background.as_solid() == Some(hit.background())).expect("current fill");
        let center = quads[i].bounds.center();
        let bg = quads[i + 1..]
            .iter()
            .filter(|q| q.bounds.contains(&center))
            .filter_map(|q| q.background.as_solid())
            .fold(hit.background(), |bg, fill| over(fill, bg));
        assert!(contrast(hit.foreground().unwrap(), bg) >= 7.0, "Find on <mark> against {bg:?}");
    });
    win.press(cx, "f3");
    assert_eq!(at(cx).unwrap().1, Some(0), "F3 goes on past the last");
    win.press(cx, "f3 shift-f3");
    assert_eq!(at(cx).unwrap().1, Some(0));
    win.press(cx, "escape");
    assert!(!view.read_with(cx, |v, _| v.find_open()), "Escape closes the bar");

    win.press(cx, "secondary-= secondary-= secondary-= secondary-= secondary-=");
    win.press(cx, "secondary-- secondary-- secondary-- secondary-- secondary--");
    assert_eq!(view.read_with(cx, |v, _| v.zoom()), 1.0, "100% restores the heading weight");
    win.press(cx, "secondary-= secondary-=");
    let zoomed = view.read_with(cx, |v, _| v.zoom());
    assert!(zoomed > 1.2, "{zoomed}");
    win.press(cx, "secondary-0");
    assert_eq!(view.read_with(cx, |v, _| v.zoom()), 1.0);
    win.close(cx);
}

#[gpui::test]
fn a_saved_page_link_opens_from_the_keyboard(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    // The kit's window root handles Tab when the focused view doesn't.
    win.with(cx, |w, cx| {
        w.replace_root(cx, |w, cx| gpui_kit::base::Root::new(win.ws.clone(), w, cx));
    });
    let _web = fake_web(cx);
    let id = win.add_page(cx, PAGE);
    win.open_item(cx, &id);
    win.settle(cx);
    let view = win.web_view(cx, 0);
    let body = view.read_with(cx, |v, cx| v.text().unwrap().read(cx).focus_handle().clone());
    win.with(cx, |w, cx| body.focus(w, cx));
    win.press(cx, "tab");
    win.press_focused_button(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://www.aozora.gr.jp/cards/000879/"));
    win.close(cx);
}

#[gpui::test]
fn links_in_a_saved_page_open_only_web_addresses(cx: &mut TestAppContext) {
    setup(cx);
    for refused in ["javascript:alert(1)", "file:///etc/passwd", "mailto:a@example.jp", "data:text/html,x", "/a/b", "page.html"] {
        assert!(!cx.update(|cx| follow_link(refused, cx)), "a link that is not a web address is refused: {refused}");
    }
    assert_eq!(cx.opened_url(), None);
    assert!(cx.update(|cx| follow_link("https://www.aozora.gr.jp/cards/000879/", cx)));
    assert_eq!(cx.opened_url().as_deref(), Some("https://www.aozora.gr.jp/cards/000879/"));
}

/// A saved page's text alone in a window, its pictures from `pictures`,
/// or loaded as GPUI would without them.
struct PageOnly {
    text: Entity<gpui_kit::base::TextViewState>,
    pictures: Option<Pictures>,
}

impl gpui_kit::Render for PageOnly {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        let view = gpui_kit::base::TextView::new(&self.text).scrollable(true);
        let view = match self.pictures.clone() {
            Some(p) => view.image_source(move |uri| p.resolve(uri)),
            None => view,
        };
        gpui_kit::div().size_full().child(view)
    }
}

/// What a window showing `markdown` asks the network for.
fn requests_for(cx: &mut TestAppContext, markdown: &'static str, pictures: Option<Pictures>) -> Vec<String> {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let client = gpui_kit::http_client::FakeHttpClient::create({
        let asked = asked.clone();
        move |req| {
            asked.lock().unwrap().push(req.uri().to_string());
            async move { Ok(gpui_kit::http_client::Response::builder().status(404).body(Default::default()).unwrap()) }
        }
    });
    cx.update(|cx| cx.set_http_client(client));
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, cx| PageOnly {
        text: cx.new(|cx| gpui_kit::base::TextViewState::markdown(markdown, cx)),
        pictures,
    });
    let window: AnyWindowHandle = window.into();
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
    }
    cx.run_until_parked();
    std::mem::take(&mut *asked.lock().unwrap())
}

#[gpui::test]
fn a_saved_page_shows_only_pictures_from_its_own_assets(cx: &mut TestAppContext) {
    use ruqoku_core::project::AssetName;
    use ruqoku_core::web::{Captured, SavedPage, Skipped};
    setup(cx);
    let f = fixture();
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let research = p.manifest().research.clone();
    let id = p.add_web_pages(vec![web_url(PAGE)], Place::LastIn(research)).unwrap().items.remove(0);
    let saved = SavedPage {
        final_url: web_url(PAGE),
        title: Some("門".into()),
        html: r#"<p><img src="assets/001.png"></p>"#.into(),
        assets: vec![(AssetName::parse("001.png").unwrap(), png(4, 3))],
        skipped: Skipped::default(),
    };
    p.apply_capture(&id, Captured::Saved(saved)).unwrap();
    p.queue().flush(Duration::from_secs(5)).unwrap();
    let dir = p.item_dir(&id);
    fs::write(dir.join("secret.png"), png(2, 2)).unwrap();
    let outside = f.root.join("outside.png");
    fs::write(&outside, png(2, 2)).unwrap();
    let source = p.web_page_source(&id).unwrap();

    // What the page names is read only from the item's own assets/.
    let srcs = [
        "assets/001.png".to_string(),
        "assets/../secret.png".to_string(),
        "assets/../../../outside.png".to_string(),
        outside.display().to_string(),
        format!("file://{}", outside.display()),
        "https://tracker.example/pixel.png".to_string(),
        "assets/002.png".to_string(),
    ];
    let pictures = Pictures::load(&source, srcs.to_vec());
    assert_eq!(pictures.len(), 1, "only the item's own picture is read");
    for src in &srcs {
        let shown = pictures.resolve(&src.clone().into());
        assert!(matches!(shown, gpui_kit::ImageSource::Render(_)), "{src} would be loaded");
    }

    // With the sanitiser bypassed, as for a page.html edited by hand, the
    // viewer still asks the network for nothing.
    let markdown = "![](https://tracker.example/pixel.png)\n\n![](//tracker.example/b.png)\n\n![](assets/001.png)\n\n![x](http://tracker.example/c.gif)";
    assert_eq!(requests_for(cx, markdown, Some(pictures)), Vec::<String>::new(), "no request");
    // Without the viewer's resolver, GPUI would fetch it: the probe works.
    let control = requests_for(cx, "![](https://tracker.example/pixel.png)", None);
    assert!(control.iter().any(|u| u.contains("tracker.example")), "{control:?}");
}

#[gpui::test]
fn a_web_page_cannot_be_dragged_into_the_manuscript(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let _web = fake_web(cx);
    let id = win.add_page(cx, PAGE);
    let research = win.research(cx);
    let tree = win.tree(cx);
    let ms = win.manuscript(cx);
    tree.update(cx, |t, cx| t.drop_on(&f.a, DropAt::After, std::slice::from_ref(&id), cx));
    cx.run_until_parked();
    tree.update(cx, |t, cx| t.drop_on(&ms, DropAt::Into, std::slice::from_ref(&id), cx));
    cx.run_until_parked();
    assert_eq!(tree_titles(cx, &win), ["A", "B"], "a web page does not go in the Manuscript");
    let parent = win.project(cx).read_with(cx, |m, _| m.project().item(&id).and_then(|it| it.parent.clone()));
    assert_eq!(parent, Some(research));
    let why = Lang::En.t(ruqoku_core::project::StoreError::NotForManuscript.key());
    assert_eq!(win.notice_texts(cx).last(), Some(&why), "the refusal is explained");
    win.close(cx);
}

#[gpui::test]
fn the_seal_holds_the_menus(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.click_on(cx, "app-menu");
    win.press(cx, "escape");
    assert!(win.editor_focused(cx, 0), "the focus goes back where it was");

    // View's fifth command shows or hides the tree.
    assert!(win.shown(cx, "tree"));
    win.open_menu(cx, 2);
    win.press(cx, "down down down down enter");
    assert!(!win.shown(cx, "tree"), "a command chosen from a menu runs");
    win.close(cx);
}

#[gpui::test]
fn a_command_buttons_tooltip_shows_its_keys_as_caps(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let (button, x, y) = {
        let b = win.bounds_of(cx, "tb-inspector-tip");
        (b, b.center().x.as_f32(), b.center().y.as_f32())
    };
    win.point_at(cx, x, y);
    assert!(!win.shown(cx, "key-tip"), "not at once");
    win.wait(cx, 600);
    let tip = win.bounds_of(cx, "key-tip");
    assert!(tip.top() >= button.bottom(), "under the button");
    for cap in ["key-cap-Ctrl", "key-cap-Shift", "key-cap-I"] {
        assert!(win.shown(cx, cap), "{cap}");
    }
    win.point_at(cx, x, y + 200.0);
    assert!(!win.shown(cx, "key-tip"), "gone when the pointer leaves");
    win.close(cx);
}

#[gpui::test]
fn the_toolbar_fits_at_any_resolution(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let files_dir = tempfile::TempDir::new().unwrap();
    keep_settings_in(cx, files_dir.path());

    for &lang in &[Lang::En, Lang::Ja] {
        cx.update(|cx| {
            let mut s = cx.global::<EditorConfig>().settings().clone();
            s.language = Some(lang);
            install(s, cx);
        });
        for &width in &[1920.0_f32, 1280.0, 960.0] {
            let win = open_sized(cx, &f.root, size(px(width), px(720.0)));
            let marks = ["app-menu", "pane-path", "pane-menu-tip", "tb-inspector"].map(|m| win.bounds_of(cx, m));
            for pair in marks.windows(2) {
                assert!(pair[0].right() <= pair[1].left(), "apart at {width}px ({lang:?})");
            }
            assert!(marks[3].right() <= px(width), "in the window at {width}px ({lang:?})");
            win.close(cx);
        }

        for &width in &[1920.0_f32, 1280.0, 960.0] {
            let page = cx.open_window(size(px(width), px(720.0)), |w, cx| SettingsPage::new(None, w, cx));
            let win: gpui_kit::AnyWindowHandle = page.into();
            win.update(cx, |_, w, cx| frame(w, cx)).unwrap();
            let mut vcx = gpui_kit::VisualTestContext::from_window(win, cx);
            let [back, search, title, band, last] =
                ["settings-back", "page-search", "page-title", "page-band", "cat-8"]
                    .map(|part| vcx.debug_bounds(part).unwrap_or_else(|| panic!("{part} is drawn")));
            let seal = vcx.debug_bounds("app-seal").expect("the seal is drawn");
            assert!(vcx.debug_bounds("app-menu").is_none(), "its commands need a project");
            assert!(seal.right() <= back.left() && back.right() <= search.left(), "at {width}px ({lang:?})");
            assert!(search.right() < px(width) && search.bottom() <= band.top(), "at {width}px ({lang:?})");
            assert!(title.top() >= band.top() && title.bottom() <= band.bottom(), "at {width}px ({lang:?})");
            assert!(last.right() <= px(width), "every tab is in the window at {width}px ({lang:?})");
            win.update(cx, |_, w, _| w.remove_window()).unwrap();
        }
    }
}

#[gpui::test]
fn the_menus_draw_shortcuts_only_as_key_caps(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    win.open_menu(cx, 0);
    for cap in ["key-cap-Ctrl", "key-cap-O", "key-cap-N", "key-cap-S"] {
        assert!(win.shown(cx, cap), "key cap {cap} is shown");
    }
    for dup in ["kbd:ctrl-o", "kbd:ctrl-n", "kbd:ctrl-s"] {
        assert!(!win.shown(cx, dup), "duplicate plain-text shortcut {dup} must not be shown");
    }
    win.close(cx);
}

#[gpui::test]
fn comment_jumps_keep_the_chosen_inner_note_until_the_caret_moves(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let start = Pos::default();
    let (outer, inner) = win.doc(cx, 0).update(cx, |m, cx| {
        let outer = m.add_comment(start..Pos::new(0, 9), Kind::REVISION, "all".into(), cx);
        let inner = m.add_comment(Pos::new(0, 3)..Pos::new(0, 6), Kind::FORESHADOWING, "one".into(), cx);
        (outer, inner)
    });
    let pane = win.pane(cx, 0);
    let active = |cx: &mut TestAppContext| {
        pane.read_with(cx, |p, cx| p.editor().unwrap().read(cx).active_comment().map(str::to_owned))
    };
    win.ws(cx, |ws, w, cx| ws.jump_comment(&f.a, inner.id.clone(), inner.range(), w, cx));
    win.settle(cx);
    assert_eq!(active(cx), Some(inner.id));
    pane.update(cx, |p, cx| p.jump_to(&f.a, start, cx));
    win.settle(cx);
    assert_eq!(active(cx), Some(outer.id.clone()));
    win.press(cx, "secondary-2");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-[" } else { "alt-left" });
    win.settle(cx);
    assert_eq!(active(cx), Some(outer.id));
    win.close(cx);
}

#[gpui::test]
fn revision_notes_anchor_jump_resolve_and_export(cx: &mut TestAppContext) {
    use ruqoku_core::export::CommentExport;
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.settle(cx);

    let model = win.project(cx).read_with(cx, |p, _| p.open_doc(&f.a).cloned().unwrap());
    win.with(cx, |_, cx| {
        model.update(cx, |m, cx| {
            m.reset(notation::read_document("鷺坂町の石段に立つと、雨上がりの匂いがした。\n「まだ間に合う」"), cx);
        });
    });
    win.settle(cx);

    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned().unwrap());
    let phrase_end = "鷺坂町".len();
    win.select(cx, 0, Pos::new(0, 0)..Pos::new(0, phrase_end));
    win.press(cx, "ctrl-alt-m");
    assert!(win.shown(cx, "comment-popover"), "Ctrl+Alt+M opens the inline revision-note popover");

    let pop_input = editor.read_with(cx, |e, cx| e.comment_popover().unwrap().read(cx).input().clone());
    win.with(cx, |w, cx| {
        pop_input.update(cx, |s, cx| s.set_value("ここで伏線を張る", w, cx));
        frame(w, cx);
    });
    win.press(cx, "enter");
    win.settle(cx);
    assert!(!win.shown(cx, "comment-popover"), "Enter commits and closes the popover");
    assert!(
        win.with(cx, |w, cx| editor.read(cx).focus_handle(cx).is_focused(w)),
        "focus returns to the editor right after adding a revision note"
    );
    let prose = model.read_with(cx, |m, _| m.doc().plain_text());
    assert_eq!(prose, "鷺坂町の石段に立つと、雨上がりの匂いがした。\n「まだ間に合う」", "prose is unpolluted");
    let comments = model.read_with(cx, |m, _| m.comments().to_vec());
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].quote, "鷺坂町");
    assert_eq!(comments[0].body, "ここで伏線を張る");
    assert_eq!(comments[0].done(), Some(false));

    win.ws(cx, |ws, w, cx| {
        ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx));
    });
    win.settle(cx);
    assert!(win.shown(cx, "comment-card-0"), "revision note card is listed in Comments tab");

    win.with(cx, |w, cx| {
        editor.update(cx, |e, cx| e.jump_to(DocPos::new(0, Pos::new(1, 0)), cx));
        frame(w, cx);
    });
    assert_eq!(editor.read_with(cx, |e, _| e.selection().head.pos.para), 1);
    win.click_on(cx, "comment-card-0");
    win.settle(cx);
    let sel = editor.read_with(cx, |e, _| e.selection());
    assert_eq!(sel.start().pos, Pos::new(0, 0), "clicking comment jumps to exact start");
    assert_eq!(sel.end().pos, Pos::new(0, phrase_end), "clicking comment selects exact anchored phrase");

    let dialog = win.open_export(cx);
    let omitted = dialog.read_with(cx, |d, _| d.opening().unwrap().join("\n"));
    assert!(!omitted.contains("ここで伏線を張る"), "default export omits revision notes");

    win.with(cx, |_, cx| {
        dialog.update(cx, |d, cx| d.choose(cx, |c| c.opts.comments = CommentExport::InlineOpen));
    });
    win.settle(cx);
    let with_notes = dialog.read_with(cx, |d, _| d.opening().unwrap().join("\n"));
    assert!(with_notes.contains("ここで伏線を張る"), "self-proofreading export includes revision note: {with_notes}");

    win.press(cx, "escape");
    win.settle(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "comment-menu-0");
    win.settle(cx);
    win.choose_from_menu(cx, &["Edit note"]);
    win.settle(cx);
    win.press(cx, "backspace enter");
    win.settle(cx);
    assert_eq!(model.read_with(cx, |m, _| m.comments()[0].body.clone()), "ここで伏線を張る");
    win.click_on(cx, "comment-menu-0");
    win.settle(cx);
    win.choose_from_menu(cx, &["Edit note", "Mark as resolved"]);
    win.settle(cx);
    assert_eq!(model.read_with(cx, |m, _| m.comments()[0].done()), Some(true), "resolve toggle marks TODO done");

    win.project(cx).read_with(cx, |p, _| p.queue().flush(Duration::from_secs(5)).unwrap());
    let saved = attachments(&f, &f.a).join("comments.toml");
    assert!(saved.exists(), "comments.toml is saved with the document");
    let raw = std::fs::read_to_string(&saved).unwrap();
    assert!(raw.contains("ここで伏線を張る") && raw.contains("resolved = true"), "{raw}");

    win.close(cx);
}

#[gpui::test]
fn detached_editor_offers_only_commands_it_can_run(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let check = |view: &Win, in_main: bool, cx: &mut TestAppContext| {
        gpui_kit::VisualTestContext::from_window(view.window, cx).simulate_accessibility_activation();
        view.settle(cx);
        assert_eq!(view.shown(cx, "app-menu"), in_main);
        view.right_click_on(cx, "pane-editor-body");
        let menu = view.a11y(cx);
        assert!(menu.contains(&cx.update(|cx| cx.t("cmd.add_comment"))));
        for key in ["cmd.add_link", "cmd.insert_illustration", "cmd.open_comments", "cmd.add_name_page"] {
            assert_eq!(menu.contains(&cx.update(|cx| cx.t(key))), in_main, "{key}");
        }
    };
    check(&win, true, cx);
    win.press(cx, "escape");
    let (window, pane) = win.open_window(cx, &f.a);
    let child = Win { window, ws: win.ws.clone() };
    check(&child, false, cx);
    child.press(cx, "down enter");
    child.settle(cx);
    assert!(pane.read_with(cx, |p, cx| p.editor().unwrap().read(cx).comment_popover().is_some()));
    win.close(cx);
}

#[gpui::test]
fn project_notices_follow_the_focused_pane_window(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (window, _) = win.open_window(cx, &f.a);
    let child = Win { window, ws: win.ws.clone() };
    for view in [&win, &child] {
        gpui_kit::VisualTestContext::from_window(view.window, cx).simulate_accessibility_activation();
    }
    child.with(cx, |w, _| w.activate_window());
    child.settle(cx);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let hint = "Notice in the active window";
    notices.update(cx, |n, cx| n.text(hint, cx));
    assert!(child.a11y(cx).contains(hint));
    assert!(!win.a11y(cx).contains(hint));
    win.with(cx, |w, _| w.activate_window());
    win.settle(cx);
    assert!(win.a11y(cx).contains(hint));
    assert!(!child.a11y(cx).contains(hint));
    win.close(cx);
}

#[gpui::test]
fn detached_editor_shortcuts_do_not_act_on_another_document(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;

    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    let (child, _) = win.open_window(cx, &f.b);
    for key in ["secondary-l", "secondary-j", "secondary-k", "secondary-shift-s", "f8"] {
        press_in(cx, child, key);
        child.update(cx, |_, w, cx| {
            assert!(!w.notifications(cx).is_empty(), "missing guidance for {key}");
            w.clear_notifications(cx);
        }).unwrap();
        cx.run_until_parked();
    }
    assert_eq!(win.items(cx), [Some(f.a)]);
    assert_eq!(win.caret(cx, 0), (0, 9));
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);
    win.close(cx);
}

#[gpui::test]
fn the_editor_menu_runs_its_commands_in_the_editor(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.settle(cx);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned().unwrap());
    win.right_click_on(cx, "pane-editor-body");
    win.press(cx, "down enter");
    win.settle(cx);
    assert!(win.shown(cx, "comment-popover"), "the menu's Add note opens the note box");
    assert!(editor.read_with(cx, |e, _| e.comment_popover().is_some()));
    win.close(cx);
}

#[gpui::test]
fn the_note_box_closes_when_the_focus_moves_on(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.settle(cx);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned().unwrap());
    win.press(cx, "ctrl-alt-m");
    assert!(win.shown(cx, "comment-popover"));
    // GPUI tells a window going to the background as a blur too; the box
    // stays open over it, with what was typed.
    gpui_kit::VisualTestContext::from_window(win.window, cx).deactivate_window();
    win.settle(cx);
    assert!(win.shown(cx, "comment-popover"), "the box stays open while the window is in the background");
    win.with(cx, |w, _| w.activate_window());
    win.settle(cx);
    // Find takes the focus from the box: it closes rather than hide an
    // editor that has put its shortcuts aside for it, and the find field
    // keeps the focus.
    win.press(cx, "ctrl-f");
    win.settle(cx);
    assert!(!win.shown(cx, "comment-popover"), "the box closes once the focus has left it");
    assert!(editor.read_with(cx, |e, _| e.comment_popover().is_none()));
    let query = win.pane(cx, 0).read_with(cx, |p, _| p.find_input().cloned().unwrap());
    assert!(win.with(cx, |w, cx| query.read(cx).focus_handle(cx).is_focused(w)), "the find field keeps the focus");
    win.close(cx);
}

fn phrase(text: &str, s: &str) -> std::ops::Range<Pos> {
    let at = text.find(s).unwrap_or_else(|| panic!("no {s} in {text}"));
    Pos::new(0, at)..Pos::new(0, at + s.len())
}

const PLANTED_IN_A: &str = "夕暮れに古い鍵を拾った。";
const PAID_OFF_IN_B: &str = "鍵を回すと扉が開いた。第一話を思い出す。";

fn planted_story(cx: &mut TestAppContext) -> (Fixture, Win, Comment, Vec<Comment>) {
    let (f, note, links) = plant(cx);
    let win = open(cx, &f.root);
    (f, win, note, links)
}

fn plant(cx: &mut TestAppContext) -> (Fixture, Comment, Vec<Comment>) {
    use ruqoku_core::comments::{Comment, Kind, Target, sort_comments};
    let f = fixture_with(cx, PLANTED_IN_A, PAID_OFF_IN_B);
    let (a, b) = (notation::read_document(PLANTED_IN_A), notation::read_document(PAID_OFF_IN_B));
    let setup = Comment::new(&a, phrase(PLANTED_IN_A, "古い鍵"), Kind::FORESHADOWING, "地下室の鍵".into());
    let revision = Comment::new(&a, phrase(PLANTED_IN_A, "夕暮れ"), Kind::REVISION, "描写を足す".into());
    let to_setup = Kind::Link(Target::Note { doc: f.a.clone(), note: setup.id.clone() });
    let to_a = Kind::Link(Target::Document(f.a.clone()));
    let links = vec![
        Comment::new(&b, phrase(PAID_OFF_IN_B, "鍵を回す"), to_setup.clone(), String::new()),
        Comment::new(&b, phrase(PAID_OFF_IN_B, "扉"), to_setup, String::new()),
        Comment::new(&b, phrase(PAID_OFF_IN_B, "第一話"), to_a, String::new()),
    ];
    let mut in_a = vec![revision, setup.clone()];
    sort_comments(&mut in_a);
    write_comments(&f, &[(&f.a, &in_a), (&f.b, &links)]);
    (f, setup, links)
}

#[gpui::test]
fn the_comments_command_gives_the_note_at_the_caret_or_the_first_one_the_keyboard(cx: &mut TestAppContext) {
    use details::focused_is;
    use ruqoku_core::comments::{Comment, Kind};
    let f = fixture_with(cx, "夕暮れに古い鍵を拾った。", "四五");
    let body = notation::read_document("夕暮れに古い鍵を拾った。");
    let note =
        |s: &str| Comment::new(&body, phrase("夕暮れに古い鍵を拾った。", s), Kind::REVISION, format!("{s}を直す"));
    write_comments(&f, &[(&f.a, &[note("夕暮れ"), note("鍵")])]);
    let win = open(cx, &f.root);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.settle(cx);
    let doc = win.doc(cx, 0);
    let pane = win.pane(cx, 0);
    let at = |s: &str| phrase("夕暮れに古い鍵を拾った。", s);
    for (caret, s) in [("end", "夕暮れ"), ("home right right right right right right right", "鍵")] {
        win.focus_pane(cx, 0);
        win.press(cx, caret);
        win.choose_finder(cx, FinderKind::Commands, "Comments");
        win.settle(cx);
        win.type_text(cx, "x");
        assert_eq!(text(cx, &doc), "夕暮れに古い鍵を拾った。", "typing doesn't reach the manuscript");
        win.press_focused_button(cx);
        assert_eq!(selected(cx, &pane), ((0, at(s).start.off), (0, at(s).end.off)), "Enter goes to the note on {s}");
    }

    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_items(std::slice::from_ref(&f.b), cx));
    cx.run_until_parked();
    win.choose_finder(cx, FinderKind::Commands, "Comments");
    win.settle(cx);
    assert!(focused_is(cx, win.window, "Revision notes (0)"), "with none, the kinds of note to choose from");
    win.close(cx);
}

#[gpui::test]
fn a_note_edited_in_a_closed_document_does_not_send_the_keyboard_to_the_first_one(cx: &mut TestAppContext) {
    use details::focused_is;
    use ruqoku_core::comments::{Comment, Kind};
    let f = fixture_with(cx, "一二三", "四五");
    let body = notation::read_document("一二三");
    let notes = ["一", "三"].map(|s| Comment::new(&body, phrase("一二三", s), Kind::REVISION, format!("{s}を直す")));
    write_comments(&f, &[(&f.a, &notes)]);
    let win = open(cx, &f.root);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.focus_tree(cx);
    win.tree(cx).update(cx, |t, cx| t.select_items(std::slice::from_ref(&f.a), cx));
    cx.run_until_parked();
    win.choose_finder(cx, FinderKind::Commands, "Comments");
    win.settle(cx);
    let first = "Revision note P1 “一”: 一を直す";
    assert!(focused_is(cx, win.window, first), "once the notes are read");

    win.click_on(cx, "comment-menu-1");
    win.settle(cx);
    win.choose_from_menu(cx, &["Edit note"]);
    win.settle(cx);
    win.away_and_back(cx);
    win.type_text(cx, "書き直した");
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.a11y(cx).contains("書き直した"));
    assert!(!focused_is(cx, win.window, first));
    win.close(cx);
}

#[gpui::test]
fn foreshadowing_lists_its_payoffs_in_the_comments_tab(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    let (f, win, _, links) = planted_story(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.settle(cx);
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx)));
    win.settle(cx);
    let tree = win.a11y(cx);
    for said in ["Revision notes (1)", "Foreshadowing (1)", "Links (0)", "All (1)", "Open (1)", "Resolved (0)"] {
        assert!(tree.contains(said), "the tab says {said}");
    }
    assert!(tree.contains("描写を足す") && !tree.contains("地下室の鍵"), "revision notes are listed first, alone");

    win.click_on(cx, "kind-filter-Foreshadowing");
    win.settle(cx);
    let tree = win.a11y(cx);
    for said in ["All (1)", "Open (1)", "Paid off (0)", "地下室の鍵", "Payoffs 2", "“鍵を回す”　B", "“扉”　B"] {
        assert!(tree.contains(said), "the foreshadowing card says {said}");
    }
    assert!(!tree.contains("描写を足す"));

    win.click_on(cx, "payoff-0-1");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())], "the payoff opens beside");
    let door = phrase(PAID_OFF_IN_B, "扉");
    let beside = win.pane(cx, 1);
    assert_eq!(selected(cx, &beside), ((0, door.start.off), (0, door.end.off)), "at its phrase");

    let b = win.doc(cx, 1);
    win.with(cx, |_, cx| b.update(cx, |m, cx| m.remove_comment(&links[0].id, cx)));
    win.wait(cx, 600);
    let tree = win.a11y(cx);
    assert!(tree.contains("Payoffs 1") && !tree.contains("“鍵を回す”"), "the payoff taken away goes");

    win.click_on(cx, "comment-menu-0");
    win.settle(cx);
    win.choose_from_menu(cx, &["Edit note", "Mark as paid off"]);
    win.settle(cx);
    let a = win.doc(cx, 0);
    let kinds = |cx: &mut TestAppContext| {
        a.read_with(cx, |m, _| m.comments().iter().map(|c| c.kind.clone()).collect::<Vec<_>>())
    };
    assert_eq!(kinds(cx), [Kind::REVISION, Kind::Foreshadowing { paid_off: true }]);
    assert!(win.a11y(cx).contains("Paid off (1)"), "resolving foreshadowing pays it off");

    win.click_on(cx, "comment-menu-0");
    win.settle(cx);
    win.choose_from_menu(cx, &["Edit note", "Reopen", "Make it a revision note"]);
    win.settle(cx);
    assert_eq!(kinds(cx), [Kind::REVISION, Kind::Revision { resolved: true }], "a note can change its kind");
    let tree = win.a11y(cx);
    assert!(tree.contains("Revision notes (2)") && tree.contains("Resolved (1)"), "and is listed with its new kind");
    win.close(cx);
}

#[gpui::test]
fn a_phrase_links_to_what_is_chosen_from_the_list(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    use ruqoku_core::comments::{Kind, Target};
    let (f, win, setup_note, _) = planted_story(cx);
    win.open_item(cx, &f.b);
    win.settle(cx);
    let b = win.doc(cx, 0);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned().unwrap());
    let remember = phrase(PAID_OFF_IN_B, "思い出す");
    win.select(cx, 0, remember.clone());
    win.press(cx, "ctrl-l");
    win.settle(cx);
    let finder = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.finder().cloned());
    let list = finder(cx).expect("the list of what to link to");
    let rows = |cx: &mut TestAppContext| {
        let rows = list.read_with(cx, |f, _| f.rows().iter().map(|r| r.map(String::from)).collect::<Vec<_>>());
        rows.into_iter().map(|[label, note, detail]| format!("{label}|{note}|{detail}")).collect::<Vec<_>>()
    };
    assert_eq!(rows(cx), ["“古い鍵”|地下室の鍵|Foreshadowing　A", "A||原稿", "B||原稿"]);
    let input = list.read_with(cx, |f, _| f.input().clone());
    let only_the_key = ["“古い鍵”|地下室の鍵|Foreshadowing　A"];
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "地下", None, w, cx)));
    assert_eq!(rows(cx), only_the_key, "text still being composed narrows the list, by what foreshadowing says");
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.replace_text_in_range(None, "地下", w, cx)));
    assert_eq!(rows(cx), only_the_key);
    win.press(cx, "enter");
    win.settle(cx);
    assert!(finder(cx).is_none() && win.editor_focused(cx, 0), "the list closes, and the text has the keyboard");
    let made = b.read_with(cx, |m, _| m.comments().iter().find(|c| c.quote == "思い出す").cloned());
    let made = made.expect("a link from the phrase");
    assert_eq!(made.kind, Kind::Link(Target::Note { doc: f.a.clone(), note: setup_note.id.clone() }));
    assert_eq!((made.range(), made.body.as_str()), (remember, ""));
    assert_eq!(b.read_with(cx, |m, _| m.doc().plain_text()), PAID_OFF_IN_B, "nothing is written into the text");
    assert_eq!(win.notice_texts(cx), ["“思い出す” now links to “古い鍵” in A"]);

    win.with(cx, |w, cx| {
        editor.update(cx, |e, cx| e.jump_to(DocPos::new(0, Pos::new(0, "鍵を".len())), cx));
        frame(w, cx);
    });
    win.press(cx, "ctrl-l");
    win.type_text(cx, "A");
    win.press(cx, "enter");
    win.settle(cx);
    let first = b.read_with(cx, |m, _| m.comments().iter().find(|c| c.quote == "鍵を回すと扉が開いた。").cloned());
    assert_eq!(first.expect("a link from the sentence").kind, Kind::Link(Target::Document(f.a.clone())));
    win.close(cx);
}

#[gpui::test]
fn a_link_is_followed_and_looked_up_from_the_text(cx: &mut TestAppContext) {
    let (f, win, _, links) = planted_story(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.b);
    win.settle(cx);
    win.press(cx, "ctrl-\\");
    win.focus_pane(cx, 0);
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.b.clone())]);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned().unwrap());
    let caret_at = |cx: &mut TestAppContext, s: &str| {
        let at = phrase(PAID_OFF_IN_B, s).start;
        win.with(cx, |w, cx| {
            editor.update(cx, |e, cx| e.jump_to(DocPos::new(0, at), cx));
            frame(w, cx);
        });
    };

    caret_at(cx, "第一話");
    win.press(cx, "ctrl-enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())], "Ctrl+Enter follows the link beside");
    assert_eq!(win.caret(cx, 1), (0, 0), "to the top of the document");
    assert!(win.editor_focused(cx, 0), "and the text keeps the keyboard");

    win.focus_pane(cx, 1);
    win.press(cx, "alt-left");
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.b.clone())], "the pane goes back where it was");
    win.focus_pane(cx, 0);

    let door = win.on_text(cx, 0, "扉");
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    win.click_at_with(cx, door.x.as_f32(), door.y.as_f32(), secondary);
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())], "Ctrl+click follows it too");
    let key = phrase(PLANTED_IN_A, "古い鍵");
    let beside = win.pane(cx, 1);
    assert_eq!(selected(cx, &beside), ((0, key.start.off), (0, key.end.off)), "to the note it points at");

    caret_at(cx, "扉");
    win.press(cx, "ctrl-i");
    win.settle(cx);
    let tree = win.a11y(cx);
    for said in ["Link to “古い鍵” in A", "地下室の鍵", "Foreshadowing　Open　A"] {
        assert!(tree.contains(said), "the card says {said}");
    }
    win.press(cx, "escape");
    win.point_on(cx, "第一話");
    win.wait(cx, 600);
    assert!(win.a11y(cx).contains("Link to A"), "resting the pointer on a link brings its card up");

    let broken = |cx: &mut TestAppContext| editor.read_with(cx, |e, _| e.broken_links().len());
    assert_eq!(broken(cx), 0);
    let project = win.project(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(std::slice::from_ref(&f.a))).unwrap());
    win.settle(cx);
    assert_eq!(broken(cx), links.len(), "every link into the Trash is drawn broken");
    project.update(cx, |m, cx| m.command(cx, |p| p.restore_from_trash(std::slice::from_ref(&f.a))).unwrap());
    win.settle(cx);
    assert_eq!(broken(cx), 0, "and whole again once the document is back");
    win.close(cx);
}

#[gpui::test]
fn the_related_tab_lists_the_links_leaving_and_arriving(cx: &mut TestAppContext) {
    let (f, win, setup_note, links) = planted_story(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.settle(cx);
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Related, w, cx)));
    win.settle(cx);
    let tree = win.a11y(cx);
    for said in ["Links to here 3", "“鍵を回す”　B　→ “古い鍵”", "“扉”　B　→ “古い鍵”", "“第一話”　B"] {
        assert!(tree.contains(said), "A's Related tab says {said}");
    }
    assert!(!tree.contains("Links from here"), "A links nowhere");

    let a = win.doc(cx, 0);
    win.with(cx, |_, cx| a.update(cx, |m, cx| m.remove_comment(&setup_note.id, cx)));
    win.wait(cx, 600);
    let gone = "What this link pointed at no longer exists";
    assert!(win.a11y(cx).contains(&format!("“扉”　B　{gone}")), "an arriving link to a note that is gone is broken");
    win.click_on(cx, "related-to-1-remove");
    win.settle(cx);
    win.project(cx).read_with(cx, |p, _| p.queue().flush(Duration::from_secs(5)).unwrap());
    let saved = fs::read_to_string(attachments(&f, &f.b).join("comments.toml")).unwrap();
    assert!(!saved.contains(&links[1].id) && saved.contains(&links[0].id), "B, not open, loses that link alone");
    win.wait(cx, 600);
    assert!(win.a11y(cx).contains("Links to here 2"));

    win.click_on(cx, "related-to-1");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())], "an arriving link opens beside");
    let film = phrase(PAID_OFF_IN_B, "第一話");
    let beside = win.pane(cx, 1);
    assert_eq!(selected(cx, &beside), ((0, film.start.off), (0, film.end.off)), "at the phrase it stands at");

    win.focus_pane(cx, 1);
    win.settle(cx);
    let tree = win.a11y(cx);
    for said in ["Links from here 2", &format!("“鍵を回す”　{gone}"), "“第一話”　A"] {
        assert!(tree.contains(said), "B's Related tab says {said}");
    }
    win.click_on(cx, "related-from-0-remove");
    win.settle(cx);
    let left = win.doc(cx, 1).read_with(cx, |m, _| m.comments().iter().map(|c| c.id.clone()).collect::<Vec<_>>());
    assert_eq!(left, [links[2].id.clone()], "the broken link is taken away from the open document too");
    win.click_on(cx, "related-from-0");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())], "a leaving link follows into the other pane");
    assert_eq!(win.caret(cx, 0), (0, 0), "to the top of the document it points at");
    win.close(cx);
}

#[gpui::test]
fn the_project_foreshadowing_is_listed_for_a_root(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Comment, Kind};
    let (f, _, mut in_b) = plant(cx);
    let b = notation::read_document(PAID_OFF_IN_B);
    let umbrella = Comment::new(&b, phrase(PAID_OFF_IN_B, "思い出す"), Kind::FORESHADOWING, "傘の記憶".into());
    in_b.push(umbrella);
    ruqoku_core::comments::sort_comments(&mut in_b);
    write_comments(&f, &[(&f.b, &in_b)]);
    let win = open(cx, &f.root);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.settle(cx);
    assert!(win.editor_focused(cx, 0));
    win.press(cx, "ctrl-shift-l");
    choose_tree_command(cx, &win, "Foreshadowing in the project");
    let inspector = win.ws.read_with(cx, |ws, _| ws.inspector().clone());
    let in_inspector = win.with(cx, |w, cx| inspector.read(cx).focus_handle(cx).contains_focused(w, cx));
    assert!(in_inspector, "the list takes the keyboard, though the tree is hidden");
    let tree = win.a11y(cx);
    let first = "“古い鍵”　地下室の鍵　A　Open　2 payoffs";
    let summary = "2 foreshadowing notes, 1 open with no payoff yet";
    for said in [summary, "原稿", first, "“思い出す”　傘の記憶　B　Open　0 payoffs"] {
        assert!(tree.contains(said), "the list says {said}");
    }
    assert!(!tree.contains("Snapshots"), "a root has no snapshots to show");
    for _ in 0..4 {
        win.tab_from_button(cx);
    }
    win.press_focused_button(cx);
    win.settle(cx);
    let tree = win.a11y(cx);
    assert!(!tree.contains(first) && tree.contains("“思い出す”　傘の記憶"), "narrowed to what waits for a payoff");
    win.click_on(cx, "planted-0");
    win.settle(cx);
    let at = phrase(PAID_OFF_IN_B, "思い出す");
    let pane = win.panes(cx).into_iter().find(|p| p.read_with(cx, |p, _| p.item() == Some(&f.b))).expect("B open");
    assert_eq!(selected(cx, &pane), ((0, at.start.off), (0, at.end.off)), "a row goes to the note");
    win.close(cx);
}

#[gpui::test]
fn a_link_breaks_in_the_trash_and_mends_on_restore(cx: &mut TestAppContext) {
    let (f, win, _, _) = planted_story(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.b);
    win.settle(cx);
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx)));
    win.click_on(cx, "kind-filter-Links");
    win.settle(cx);
    let tree = win.a11y(cx);
    assert!(tree.contains("Links (3)") && tree.contains("“古い鍵” in A"), "a link names the note it points at");
    for note in ["秘密", ""] {
        win.click_on(cx, "comment-menu-0");
        win.settle(cx);
        win.choose_from_menu(cx, &["Follow link", "Edit note"]);
        win.settle(cx);
        if note.is_empty() {
            win.press(cx, "backspace");
        } else {
            win.type_text(cx, note);
        }
        win.press(cx, "enter");
        win.settle(cx);
        assert_eq!(win.doc(cx, 0).read_with(cx, |m, _| m.comments()[0].body.clone()), note);
    }

    let project = win.project(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(std::slice::from_ref(&f.a))).unwrap());
    win.settle(cx);
    assert!(win.a11y(cx).contains("A is in the Trash"), "a link into the Trash is broken");
    win.click_on(cx, "comment-follow-0");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone())], "a broken link opens nothing");
    assert_eq!(win.notice_texts(cx), ["A is in the Trash"], "and says why");

    project.update(cx, |m, cx| m.command(cx, |p| p.restore_from_trash(std::slice::from_ref(&f.a))).unwrap());
    win.settle(cx);
    assert!(win.a11y(cx).contains("“古い鍵” in A"), "whole again once restored");
    win.click_on(cx, "comment-follow-0");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone()), Some(f.a.clone())], "followed, it opens beside");
    let key = phrase(PLANTED_IN_A, "古い鍵");
    let beside = win.pane(cx, 1);
    assert_eq!(selected(cx, &beside), ((0, key.start.off), (0, key.end.off)), "at the note it points at");
    win.close(cx);
}

#[gpui::test]
fn the_link_list_keeps_its_highlight_as_foreshadowing_arrives(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Kind, Target};
    let (f, win, _, _) = planted_story(cx);
    win.open_item(cx, &f.b);
    win.settle(cx);
    let b = win.doc(cx, 0);
    let remember = phrase(PAID_OFF_IN_B, "思い出す");
    win.select(cx, 0, remember.clone());
    win.press(cx, "ctrl-l");
    win.settle(cx);
    let list = win.ws.read_with(cx, |ws, _| ws.finder().cloned()).expect("the list of what to link to");
    let labels = |cx: &mut TestAppContext| {
        list.read_with(cx, |f, _| f.rows().iter().map(|r| r[0].to_string()).collect::<Vec<_>>())
    };
    assert_eq!(labels(cx), ["“古い鍵”", "A", "B"]);
    win.press(cx, "down");
    let opened = phrase(PAID_OFF_IN_B, "開いた");
    win.with(cx, |_, cx| {
        b.update(cx, |m, cx| {
            m.add_comment(opened, Kind::FORESHADOWING, "扉の向こう".into(), cx);
        })
    });
    win.wait(cx, 600);
    assert_eq!(labels(cx), ["“古い鍵”", "“開いた”", "A", "B"], "foreshadowing written meanwhile joins the list");
    win.press(cx, "enter");
    win.settle(cx);
    let made = b.read_with(cx, |m, _| m.comments().iter().find(|c| c.quote == "思い出す").map(|c| c.kind.clone()));
    assert_eq!(made, Some(Kind::Link(Target::Document(f.a.clone()))), "the phrase links to the row highlighted");
    win.close(cx);
}

#[gpui::test]
fn making_or_not_making_a_link_leaves_nothing_to_type_over(cx: &mut TestAppContext) {
    const TEXT: &str = "雨が降る。傘を差した。";
    let (_f, win) = story(cx, TEXT, "四五");
    win.settle(cx);
    let pane = win.pane(cx, 0);
    let a = win.doc(cx, 0);
    let list_open = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.finder().is_some());

    let at = phrase(TEXT, "差").start;
    win.select(cx, 0, at..at);
    win.press(cx, "ctrl-l");
    win.settle(cx);
    assert!(list_open(cx), "the list of what to link to");
    let (start, end) = selected(cx, &pane);
    assert_ne!(start, end, "the sentence is selected while it is open");
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!list_open(cx));
    assert_eq!(selected(cx, &pane), ((0, at.off), (0, at.off)), "closed, the caret is where it was");
    win.type_text(cx, "あ");
    let typed = "雨が降る。傘をあ差した。";
    assert_eq!(text(cx, &a), typed, "the next key types at the caret");

    let own = phrase(typed, "傘を");
    win.select(cx, 0, own.clone());
    win.press(cx, "ctrl-l");
    win.settle(cx);
    win.press(cx, "escape");
    win.settle(cx);
    assert_eq!(selected(cx, &pane), ((0, own.start.off), (0, own.end.off)), "a selection of the writer's stays");

    let at = phrase(typed, "降").start;
    win.select(cx, 0, at..at);
    win.press(cx, "ctrl-l");
    win.settle(cx);
    win.press(cx, "enter");
    win.settle(cx);
    assert!(!list_open(cx));
    let end = a.read_with(cx, |m, _| m.comments().iter().find(|c| c.target().is_some()).map(|c| c.end));
    let end = end.expect("the link made");
    assert!(end.off > at.off, "the link covers the sentence at the caret");
    assert_eq!(selected(cx, &pane), ((0, end.off), (0, end.off)), "made, the caret is at the end of the phrase");
    win.type_text(cx, "い");
    let mut linked = typed.to_string();
    linked.insert_str(end.off, "い");
    assert_eq!(text(cx, &a), linked, "the next key types after the phrase");
    win.close(cx);
}

#[gpui::test]
fn links_into_the_trash_are_broken_as_soon_as_they_show(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Kind, Target};
    let (f, win, _, links) = planted_story(cx);
    let manuscript = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_continuous(vec![manuscript.clone()], w, cx)));
    win.settle(cx);
    assert_eq!(win.sources(cx, 0), 2);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open(&f.a, w, cx)));
    win.settle(cx);
    let project = win.project(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(std::slice::from_ref(&f.a))).unwrap());
    win.settle(cx);

    let broken_now = |p: &Pane, cx: &App| p.editor().map_or(0, |e| e.read(cx).broken_links().len());
    let shown = win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.open(&f.b, w, cx));
        broken_now(pane.read(cx), cx)
    });
    assert_eq!(shown, links.len(), "a document opened draws its links into the Trash broken from the first");
    let shown = win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| p.open_continuous(vec![manuscript.clone()], w, cx));
        broken_now(pane.read(cx), cx)
    });
    assert_eq!(shown, links.len(), "and so does the Continuous view");
    win.settle(cx);

    let b = project.read_with(cx, |m, _| m.open_doc(&f.b).cloned().unwrap());
    let opened = phrase(PAID_OFF_IN_B, "開いた");
    win.with(cx, |_, cx| {
        b.update(cx, |m, cx| {
            m.add_comment(opened, Kind::Link(Target::Document(f.a.clone())), String::new(), cx);
        })
    });
    cx.run_until_parked();
    let broken = pane.read_with(cx, |p, cx| broken_now(p, cx));
    assert_eq!(broken, links.len() + 1, "a link into the Trash added later is broken at once");
    win.close(cx);
}

#[gpui::test]
fn the_note_box_chooses_the_kind_of_note(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.settle(cx);
    let model = win.project(cx).read_with(cx, |p, _| p.open_doc(&f.a).cloned().unwrap());
    win.with(cx, |_, cx| model.update(cx, |m, cx| m.reset(notation::read_document("鍵は引き出しにある。"), cx)));
    win.settle(cx);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned().unwrap());
    win.select(cx, 0, Pos::new(0, 0)..Pos::new(0, "鍵".len()));
    win.press(cx, "ctrl-alt-m");
    let pop = editor.read_with(cx, |e, _| e.comment_popover().cloned().expect("the note box"));
    let input = pop.read_with(cx, |p, _| p.input().clone());
    let kind = |cx: &mut TestAppContext| pop.read_with(cx, |p, _| p.kind().clone());
    let kept = |cx: &mut TestAppContext| {
        let focused = win.with(cx, |w, cx| input.read(cx).focus_handle(cx).is_focused(w));
        let typed = input.read_with(cx, |s, _| s.value().to_string());
        focused && typed == "地下室の鍵"
    };
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let chosen = |cx: &mut TestAppContext| -> Vec<(String, String)> {
        let tree = win.a11y(cx);
        let field = |aria: &str, key: &str| {
            let line = aria.lines().find(|l| l.trim_start().starts_with(&format!("\"{key}\":")));
            line.map(|l| l.split_once(':').unwrap().1.trim().trim_end_matches(',').to_string()).unwrap_or_default()
        };
        let arias = tree.split("\"aria\": {").skip(1).map(|s| s.split('}').next().unwrap());
        let radios = arias.filter(|a| field(a, "role") == "\"RadioButton\"");
        radios.map(|a| (field(a, "label"), field(a, "toggled"))).collect()
    };
    assert_eq!(kind(cx), Kind::REVISION, "a revision note unless told otherwise");
    win.type_text(cx, "地下室の鍵");
    win.press(cx, "tab");
    assert_eq!(kind(cx), Kind::FORESHADOWING, "Tab turns it to foreshadowing");
    assert!(kept(cx), "the field keeps the focus and the text");
    let radios = chosen(cx);
    let told = |label: &str, toggled: &str| (format!("\"{label}\""), format!("\"{toggled}\""));
    assert!(radios.contains(&told("Revision note", "False")), "{radios:?}");
    assert!(radios.contains(&told("Foreshadowing", "True")), "a screen reader is told the kind: {radios:?}");
    win.press(cx, "shift-tab");
    assert_eq!(kind(cx), Kind::REVISION, "and back");
    win.click_on(cx, "comment-kind-foreshadowing");
    assert_eq!(kind(cx), Kind::FORESHADOWING, "a click chooses the kind");
    assert!(win.shown(cx, "comment-popover") && kept(cx), "the box stays open with the focus in its field");
    win.press(cx, "enter");
    win.settle(cx);
    let notes = model.read_with(cx, |m, _| m.comments().to_vec());
    assert_eq!(notes.len(), 1);
    assert_eq!((&notes[0].kind, notes[0].body.as_str()), (&Kind::FORESHADOWING, "地下室の鍵"));
    assert_eq!(model.read_with(cx, |m, _| m.doc().plain_text()), "鍵は引き出しにある。", "the prose is untouched");
    win.close(cx);
}
