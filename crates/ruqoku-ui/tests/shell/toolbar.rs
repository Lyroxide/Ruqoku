//! The toolbar, the panes' headers and the find bar.

use super::details::{focus_on, focused_is, has_keys, set_mode};
use super::*;
use ruqoku_core::cards::CardArrangement;
use ruqoku_core::settings::HeadMargin;
use ruqoku_editor::HeadMode;
use ruqoku_ui::workspace::WorkspaceEvent;

/// What can stand on a toolbar, whatever it is for.
const PARTS: [&str; 32] = [
    "app-menu",
    "app-seal",
    "tb-inspector",
    "return-pane-tip",
    "pane-back-tip",
    "pane-forward-tip",
    "pane-path",
    "doc-locked",
    "head-notes",
    "type-menu",
    "pane-mode-v-tip",
    "pane-mode-h-tip",
    "mode-lock-tip",
    "cards-new",
    "cards-options",
    "cards-lane-field",
    "cards-tidy",
    "cards-apply-order",
    "cards-zoom",
    "cards-zoom-fit-tip",
    "cards-width-slider",
    "outline-expand-all-tip",
    "outline-collapse-all-tip",
    "outline-columns",
    "board-filter-toggle",
    "image-zoom-in-tip",
    "image-open-tip",
    "pdf-prev-tip",
    "pdf-find-tip",
    "pane-view",
    "pane-menu-tip",
    "window-minimize",
];

/// The parts drawn, from the left. Fails where one is over another or out of
/// the window.
fn parts(cx: &mut TestAppContext, win: &Win, width: f32, what: &str) -> Vec<&'static str> {
    let mut drawn = Vec::new();
    for part in PARTS {
        if win.shown(cx, part) {
            drawn.push((part, win.bounds_of(cx, part)));
        }
    }
    drawn.sort_by(|a, b| a.1.left().as_f32().total_cmp(&b.1.left().as_f32()));
    for pair in drawn.windows(2) {
        let ((left, a), (right, b)) = (pair[0], pair[1]);
        assert!(a.right() <= b.left() + px(0.5), "{what} at {width}: {left} {a:?} is over {right} {b:?}");
    }
    let (first, last) = (drawn.first().expect("a toolbar").1, drawn.last().expect("a toolbar").1);
    assert!(first.left() >= px(0.0) && last.right() <= px(width + 0.5), "{what} at {width}: {first:?} to {last:?}");
    drawn.into_iter().map(|(part, _)| part).collect()
}

fn resize(cx: &mut TestAppContext, win: &Win, width: f32) {
    cx.simulate_window_resize(win.window, size(px(width), px(820.0)));
    win.settle(cx);
}

fn say(cx: &mut TestAppContext, key: &str) -> String {
    cx.update(|cx| cx.t(key))
}

fn read_aloud(cx: &mut TestAppContext, win: &Win) {
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.settle(cx);
}

/// What the toolbar's menus change goes into a file, here one in `dir`.
fn keep_settings_in(cx: &mut TestAppContext, dir: &tempfile::TempDir) {
    let (files, _) = AppFiles::load(dir.path().join("settings.toml"), dir.path().join("keymap.toml"));
    cx.update(|cx| cx.set_global(files));
}

fn settings(cx: &mut TestAppContext) -> AppSettings {
    cx.update(|cx| cx.global::<EditorConfig>().settings().clone())
}

fn right_click_on(cx: &mut TestAppContext, win: &Win, selector: &'static str) {
    let position = win.bounds_of(cx, selector).center();
    let (button, modifiers) = (MouseButton::Right, Modifiers::default());
    win.with(cx, |w, cx| {
        let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
    });
    win.settle(cx);
}

/// The row of an open menu that has the words of `key`.
fn menu_row(cx: &mut TestAppContext, key: &str) -> &'static str {
    Box::leak(format!("menu-row-{}", say(cx, key)).into_boxed_str())
}

#[gpui::test]
fn the_details_stand_over_their_own_panel(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    resize(cx, &win, 1536.0);
    let tools = ["head-notes", "type-menu", "pane-mode-v-tip", "pane-mode-h-tip", "mode-lock-tip", "pane-view"];
    let order = |cx: &mut TestAppContext| {
        let mut drawn = parts(cx, &win, 1536.0, "a text");
        drawn.retain(|part| *part != "window-minimize");
        drawn
    };
    let mut across = vec!["app-menu", "pane-back-tip", "pane-forward-tip", "pane-path"];
    across.extend(tools);
    across.extend(["pane-menu-tip", "tb-inspector"]);
    assert_eq!(order(cx), across, "at the right in horizontal writing");
    assert!(win.bounds_of(cx, "tree").left() < win.bounds_of(cx, "inspector").left());

    win.click_on(cx, "pane-mode-v-tip");
    win.settle(cx);
    let mut down = vec!["app-menu", "tb-inspector", "pane-back-tip", "pane-forward-tip", "pane-path"];
    down.extend(tools);
    down.push("pane-menu-tip");
    assert_eq!(order(cx), down, "at the left in vertical writing, with its panel");
    assert!(win.bounds_of(cx, "inspector").left() < win.bounds_of(cx, "tree").left());
    assert!(win.editor_focused(cx, 0), "the text keeps the keyboard");
    win.close(cx);
}

#[gpui::test]
fn the_toolbar_fits_whatever_it_shows_at_every_width(cx: &mut TestAppContext) {
    for lang in [Lang::En, Lang::Ja] {
        cx.update(|cx| install(AppSettings { language: Some(lang), ..AppSettings::default() }, cx));
        let f = fixture();
        let win = open(cx, &f.root);
        let ms = win.manuscript(cx);
        win.project(cx).update(cx, |m, cx| {
            m.command(cx, |p| {
                p.rename(&f.a, &"長い題名".repeat(8)).unwrap();
                let chapter = p.create_item(ItemKind::Folder, "第一章　雨の停車場", Place::LastIn(ms.clone())).unwrap();
                p.move_items(std::slice::from_ref(&f.a), Place::LastIn(chapter)).unwrap();
                p.set_meta(std::slice::from_ref(&f.a), MetaChange::Locked(true)).unwrap();
            });
        });
        let pdf = win.import_pdf(cx, false);
        let pane = win.pane(cx, 0);
        let widths = [1536.0, 1320.0, 1240.0, 1100.0, 960.0];
        let check = |cx: &mut TestAppContext, what: &str| {
            for width in widths {
                resize(cx, &win, width);
                let drawn = parts(cx, &win, width, what);
                for part in ["app-menu", "tb-inspector", "pane-path", "pane-menu-tip"] {
                    assert!(drawn.contains(&part), "{what} at {width} ({lang:?}): no {part} in {drawn:?}");
                }
                let place = win.bounds_of(cx, "pane-path").size.width;
                assert!(place >= px(179.5), "{what} at {width} ({lang:?}): the place has {place:?}");
            }
        };
        win.open_item(cx, &f.a);
        check(cx, "a locked document");
        win.open_item(cx, &ms);
        check(cx, "the manuscript");
        win.open_item(cx, &pdf);
        check(cx, "a PDF");
        for arrangement in CardArrangement::ALL {
            win.with(cx, |w, cx| {
                pane.update(cx, |p, cx| {
                    p.open_cards(vec![ms.clone()], w, cx);
                    p.set_cards_arrangement(arrangement, cx);
                })
            });
            check(cx, &format!("cards, {arrangement:?}"));
        }
        win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms.clone()], w, cx)));
        check(cx, "the outline");
        win.close(cx);
    }
}

#[gpui::test]
fn a_tool_without_room_goes_into_the_panes_menu(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    read_aloud(cx, &win);
    win.open_item(cx, &f.a);
    resize(cx, &win, 1536.0);
    assert!(win.shown(cx, "mode-lock-tip"));
    resize(cx, &win, 960.0);
    assert!(!win.shown(cx, "mode-lock-tip"), "what is pressed now and then goes first");
    assert!(win.shown(cx, "head-notes") && win.shown(cx, "type-menu"));
    win.click_on(cx, "pane-menu-tip");
    let lock = say(cx, "cmd.toggle_mode_lock");
    win.choose_from_menu(cx, &[&lock]);
    win.settle(cx);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).unwrap();
    assert!(editor.read_with(cx, |e, _| e.mode_locked()));

    let ms = win.manuscript(cx);
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![ms], w, cx);
            p.set_cards_arrangement(CardArrangement::Freeform, cx);
        })
    });
    resize(cx, &win, 920.0);
    for gone in ["cards-tidy", "cards-apply-order", "cards-zoom", "cards-width-slider"] {
        assert!(!win.shown(cx, gone), "{gone}");
    }
    win.click_on(cx, "pane-menu-tip");
    win.settle(cx);
    let menu = win.a11y(cx);
    for key in ["cards.tidy", "cards.apply_order", "cards.zoom_in", "cards.zoom_fit", "cards.width"] {
        assert!(menu.contains(&format!("\"{}\"", say(cx, key))), "the menu offers {key}");
    }
    win.press(cx, "escape");
    win.close(cx);
}

#[gpui::test]
fn the_notes_menu_stays_while_its_rows_are_ticked(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    keep_settings_in(cx, &dir);
    win.open_item(cx, &f.a);
    let before = settings(cx).head_notes;
    assert!(before.synopsis && before.margin.is_none());
    win.click_on(cx, "head-notes");
    win.settle(cx);
    for row in ["head-notes-synopsis", "head-notes-foreshadowing"] {
        win.click_on(cx, row);
        win.settle(cx);
        assert!(win.shown(cx, row), "{row} leaves the menu open");
    }
    let now = settings(cx).head_notes;
    assert!(!now.synopsis && !now.foreshadowing, "{now:?}");
    assert!(now.revisions && now.links && now.margin.is_none(), "the others are as they were");
    flush_app_files(cx);
    assert!(fs::read_to_string(dir.path().join("settings.toml")).unwrap().contains("synopsis = false"));

    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, "head-notes-synopsis"));
    assert!(win.editor_focused(cx, 0), "back in the text");
    win.close(cx);
}

#[gpui::test]
fn the_notes_menu_chooses_one_margin_at_a_time(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    keep_settings_in(cx, &dir);
    win.open_item(cx, &f.a);
    win.project(cx).update(cx, |m, cx| m.save_plain(&f.a, TextKind::Synopsis, "駅で会う。", cx));
    let [full, low, marks] = ["head-notes-margin-0", "head-notes-margin-1", "head-notes-margin-2"];
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).unwrap();
    let margin = |cx: &mut TestAppContext| editor.read_with(cx, |e, _| e.head().expect("a page").mode);
    set_mode(cx, &win, WritingMode::Horizontal);
    for (width, unchosen) in [(1900.0, HeadMargin::Full), (1000.0, HeadMargin::Marks)] {
        resize(cx, &win, width);
        let mode = |m| if m == HeadMargin::Marks { HeadMode::Mini } else { HeadMode::Full };
        assert_eq!(margin(cx), mode(unchosen), "by itself at {width}");
        win.click_on(cx, "head-notes");
        win.settle(cx);
        win.click_on(cx, low);
        win.settle(cx);
        assert_eq!(settings(cx).head_notes.margin, None, "beside horizontal lines there is no low one");
        for (choice, wanted) in [(marks, HeadMargin::Marks), (full, HeadMargin::Full), (marks, HeadMargin::Marks)] {
            win.click_on(cx, choice);
            win.settle(cx);
            let chosen = settings(cx).head_notes.margin;
            assert_eq!(chosen, (wanted != unchosen).then_some(wanted), "what the page does anyway isn't kept");
            assert_eq!(margin(cx), mode(wanted));
        }
        win.press(cx, "escape");
        cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.head_notes.margin = None));
        win.settle(cx);
    }

    set_mode(cx, &win, WritingMode::Vertical);
    resize(cx, &win, 1500.0);
    win.click_on(cx, "head-notes");
    win.settle(cx);
    win.click_on(cx, low);
    win.settle(cx);
    assert_eq!(settings(cx).head_notes.margin, Some(HeadMargin::Low));
    win.click_on(cx, marks);
    win.settle(cx);
    assert_eq!(settings(cx).head_notes.margin, Some(HeadMargin::Marks), "one in place of the other");
    win.close(cx);
}

#[gpui::test]
fn the_type_menu_sets_the_lines_of_its_writing_mode(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    keep_settings_in(cx, &dir);
    win.open_item(cx, &f.a);
    let before = settings(cx);
    win.click_on(cx, "type-menu");
    win.settle(cx);
    assert!(win.shown(cx, "type-panel"));
    let (up, down) = (WritingMode::Vertical, WritingMode::Horizontal);
    // The first font listed that isn't the one in use.
    let families = cx.update(|cx| cx.global::<EditorConfig>().engine().fonts.families());
    let other = families.iter().position(|family| family.id != before.appearance(down).font).expect("two fonts");
    win.click_on(cx, Box::leak(format!("type-font-{other}").into_boxed_str()));
    win.settle(cx);
    let now = settings(cx);
    assert_eq!(now.appearance(down).font, families[other].id);
    assert_eq!(now.appearance(up).font, before.appearance(up).font, "vertical writing keeps its own");

    assert!(win.shown(cx, "type-every-name"));
    for row in ["type-typewriter", "type-invisibles", "type-ruled", "type-names"] {
        win.click_on(cx, row);
        win.settle(cx);
        assert!(win.shown(cx, "type-panel"), "{row} leaves the menu open");
    }
    let now = settings(cx);
    assert_eq!(now.typewriter_scrolling, !before.typewriter_scrolling);
    assert_eq!(now.show_invisibles, !before.show_invisibles);
    assert_eq!(now.ruled_lines, !before.ruled_lines);
    assert!(before.underline_names && !now.underline_names);
    assert!(!win.shown(cx, "type-every-name"), "it says how names are underlined");

    let opened = Rc::new(Cell::new(0));
    let count = opened.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&win.ws, move |_, ev: &WorkspaceEvent, _| {
            if matches!(ev, WorkspaceEvent::OpenEditorSettings) {
                count.set(count.get() + 1);
            }
        })
    });
    win.click_on(cx, "type-settings");
    win.settle(cx);
    assert_eq!(opened.get(), 1);
    win.close(cx);
}

#[gpui::test]
fn the_zoom_is_read_and_reset_under_the_type(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.click_on(cx, "type-menu");
    win.settle(cx);
    assert!(!win.shown(cx, "type-zoom-reset"), "nothing to reset at 100%");
    win.press(cx, "escape ctrl-=");
    win.click_on(cx, "type-menu");
    win.settle(cx);
    win.click_on(cx, "type-zoom-reset");
    win.settle(cx);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).unwrap();
    assert_eq!(editor.read_with(cx, |e, _| e.zoom()), 1.0);
    assert!(!win.shown(cx, "type-zoom-reset"));
    win.close(cx);
}

#[gpui::test]
fn the_view_menu_goes_through_the_four_views(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (pane, ms) = (win.pane(cx, 0), win.manuscript(cx));
    let mut choose = |keys: &str| {
        win.click_on(cx, "pane-view");
        win.press(cx, keys);
        win.press(cx, "enter");
        win.settle(cx);
        pane.read_with(cx, |p, _| (p.view_kind(), p.subject()))
    };
    assert_eq!(choose("down"), (Some(ViewKind::Continuous), vec![f.a.clone()]));
    assert_eq!(choose("down down"), (Some(ViewKind::Editor), vec![f.a.clone()]));
    assert_eq!(choose("down down down"), (Some(ViewKind::Cards), vec![ms.clone()]), "among its neighbours");
    // The manuscript has no editor to go to, so its row is passed over.
    assert_eq!(choose("down down down"), (Some(ViewKind::Outline), vec![ms.clone()]));
    assert_eq!(choose("down down"), (Some(ViewKind::Cards), vec![ms.clone()]));
    assert_eq!(choose("down"), (Some(ViewKind::Continuous), vec![ms.clone()]));
    win.close(cx);
}

#[gpui::test]
fn the_panes_menu_has_its_commands(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    read_aloud(cx, &win);
    win.open_item(cx, &f.a);
    resize(cx, &win, 1536.0);
    let keys = ["pane.split_right", "pane.split_down", "pane.lock", "cmd.move_pane_to_window", "cmd.find"];
    let labels = keys.map(|key| say(cx, key));
    let labels = labels.each_ref().map(String::as_str);
    let menu = |cx: &mut TestAppContext| {
        win.click_on(cx, "pane-menu-tip");
        win.settle(cx);
    };
    menu(cx);
    win.choose_from_menu(cx, &labels);
    win.settle(cx);
    let pane = win.pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.find_open()));
    win.press(cx, "escape");

    menu(cx);
    win.choose_from_menu(cx, &labels[..3]);
    win.settle(cx);
    assert!(pane.read_with(cx, |p, _| p.is_locked()));
    menu(cx);
    win.choose_from_menu(cx, &labels[..2]);
    win.settle(cx);
    assert_eq!(win.panes(cx).len(), 2);
    let headers = win.bounds_of(cx, "pane-header");
    assert!(headers.top() > px(250.0), "the new pane is under the first: {headers:?}");
    win.close(cx);
}

#[gpui::test]
fn panes_side_by_side_have_headers_of_their_own(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    assert!(!win.shown(cx, "pane-header"), "one pane alone is named on the toolbar");
    win.press(cx, "ctrl-\\");
    win.settle(cx);
    // What both have is found in the second, which is drawn last.
    let (header, second) = (win.bounds_of(cx, "pane-header"), win.pane(cx, 1));
    for part in ["pane-grip", "pane-name", "pane-lock-tip", "pane-more-tip", "pane-close-tip"] {
        let b = win.bounds_of(cx, part);
        assert!(b.top() >= header.top() && b.bottom() <= header.bottom(), "{part}: {b:?} in {header:?}");
    }
    win.focus_pane(cx, 0);
    win.click_on(cx, "pane-lock-tip");
    win.settle(cx);
    assert!(second.read_with(cx, |p, _| p.is_locked()));
    assert_eq!(win.active(cx), 1, "a press in its header makes it the active one");
    win.click_on(cx, "pane-more-tip");
    win.press(cx, "down down down enter");
    win.settle(cx);
    assert!(!second.read_with(cx, |p, _| p.is_locked()), "its menu is the pane's own");
    win.click_on(cx, "pane-close-tip");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert!(!win.shown(cx, "pane-header"));
    win.close(cx);
}

#[gpui::test]
fn the_name_on_the_toolbar_has_the_items_menu(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    read_aloud(cx, &win);
    win.open_item(cx, &f.a);
    right_click_on(cx, &win, "pane-path");
    let entries = [
        "tree.open_in",
        "item.new_document",
        "sheet.child",
        "sheet.save_doc",
        "sheet.create",
        "item.new_folder",
        "cmd.import_image",
        "cmd.link_image",
        "cmd.import_pdf",
        "cmd.add_web_page",
        "cmd.tree_rename",
    ]
    .map(|key| say(cx, key));
    win.choose_from_menu(cx, &entries.each_ref().map(String::as_str));
    win.settle(cx);
    let pane = win.pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.title_input().is_some()), "the name is changed where it stands");
    win.type_text(cx, "zed");
    win.press(cx, "enter");
    let title = win.project(cx).read_with(cx, |p, _| p.project().item(&f.a).unwrap().title.clone());
    assert_eq!(title, "zed");
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn a_pane_on_its_own_is_duplicated_by_its_name(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (from, area) = (win.bounds_of(cx, "pane-title").center(), win.bounds_of(cx, "tile-area"));
    let to = point(area.right() - px(20.0), area.center().y);
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    win.with(cx, |w, cx| {
        let down = MouseDownEvent { button, position: from, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        frame(w, cx);
        for position in [from + point(px(0.0), px(8.0)), to] {
            let moved = MouseMoveEvent { position, pressed_button: Some(button), modifiers };
            w.dispatch_event(moved.to_platform_input(), cx);
            frame(w, cx);
        }
    });
    assert!(win.shown(cx, "tile-preview"), "the place it goes to is shown");
    win.with(cx, |w, cx| {
        w.dispatch_event(MouseUpEvent { button, position: to, modifiers, click_count: 1 }.to_platform_input(), cx);
        frame(w, cx);
    });
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.a.clone())]);
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()), "only a click opens the list of titles");
    win.close(cx);
}

#[gpui::test]
fn one_search_goes_from_the_text_to_the_project_and_back(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬と鳥");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let pane = win.pane(cx, 0);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    let asked = |cx: &mut TestAppContext| search.read_with(cx, |s, cx| s.query_input().read(cx).value().to_string());
    let tab = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, _| ws.sidebar());
    assert_eq!(tab(cx), SidebarTab::Tree);

    win.press(cx, "ctrl-f");
    win.type_text(cx, "犬");
    win.settle(cx);
    win.click_on(cx, "find-scope-project");
    win.settle(cx);
    assert_eq!((tab(cx), asked(cx)), (SidebarTab::Search, "犬".to_string()), "the words go along");
    assert!(!pane.read_with(cx, |p, _| p.find_open()) && !win.shown(cx, "find-bar"), "and the bar closes");
    assert_eq!(search.read_with(cx, |s, _| s.results().len()), 2);

    // Opening a result marks its matches without a second bar.
    win.press(cx, "enter enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert!(!win.shown(cx, "find-bar"));
    assert_eq!(find_count(cx, &pane), Some((Some(0), 1)));

    win.click_on(cx, "search-scope-text");
    win.settle(cx);
    assert_eq!(tab(cx), SidebarTab::Tree, "the panel is as it was before the search");
    assert!(win.shown(cx, "find-bar"));
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("犬".to_string()));
    win.focus_pane(cx, 0);
    win.press(cx, "f3");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone())], "it goes round this text alone");
    win.press(cx, "ctrl-f escape");
    assert!(!win.shown(cx, "find-bar"));
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn the_project_is_searched_from_any_pane_and_the_panel_goes_again(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleTree), cx));
    win.settle(cx);
    assert!(!win.shown(cx, "tree"));
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "二");
    win.settle(cx);
    assert!(win.shown(cx, "tree"));
    win.press(cx, "ctrl-f");
    win.settle(cx);
    assert!(!win.shown(cx, "tree"), "it was closed before the search");
    let pane = win.pane(cx, 0);
    assert_eq!(pane.read_with(cx, |p, cx| p.find_text(cx)), Some("二".to_string()));
    assert_eq!(selected(cx, &pane), ((0, 3), (0, 6)));
    win.close(cx);
}

#[gpui::test]
fn a_panes_own_window_has_the_same_toolbar(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (window, pane) = win.open_window(cx, &f.b);
    let child = Win { window, ws: win.ws.clone() };
    child.with(cx, |w, _| w.activate_window());
    child.settle(cx);
    let wide = 1100.0;
    resize(cx, &child, wide);
    let drawn = parts(cx, &child, wide, "a window of its own");
    for part in ["app-seal", "return-pane-tip", "pane-path", "head-notes", "type-menu", "pane-view", "pane-menu-tip"] {
        assert!(drawn.contains(&part), "no {part} in {drawn:?}");
    }
    assert!(!drawn.contains(&"tb-inspector"), "the details are the main window's");
    for width in [700.0, 520.0, 420.0] {
        resize(cx, &child, width);
        let drawn = parts(cx, &child, width, "a window of its own");
        assert!(drawn.contains(&"pane-path") && drawn.contains(&"pane-menu-tip"), "at {width}: {drawn:?}");
    }

    resize(cx, &child, wide);
    child.click_on(cx, "pane-title");
    child.settle(cx);
    assert!(child.shown(cx, "finder"), "the list of titles opens over it");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()), "and not over the main window");
    child.type_text(cx, "A");
    child.settle(cx);
    child.press(cx, "enter");
    child.settle(cx);
    assert_eq!(pane.read_with(cx, |p, _| p.item().cloned()), Some(f.a.clone()));
    assert_eq!(win.items(cx), [Some(f.a.clone())]);

    // The press closes the window it is in.
    click_unparked(cx, window, "return-pane-tip");
    win.settle(cx);
    assert!(win.detached(cx).is_empty());
    assert_eq!(win.items(cx).len(), 2);
    win.close(cx);
}

#[gpui::test]
fn a_panes_own_window_leads_to_the_panels_of_the_main_one(cx: &mut TestAppContext) {
    use ruqoku_core::collections::{CollectionKind, CollectionRef};

    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let kind = CollectionKind::Manual { items: vec![f.a.clone(), f.b.clone()] };
    let both = win.project(cx).update(cx, |m, cx| m.create_collection("Both", None, kind, cx)).unwrap();
    let (window, pane) = win.open_window(cx, &f.b);
    let child = Win { window, ws: win.ws.clone() };
    resize(cx, &child, 1100.0);
    // The main window is behind, with its panel closed.
    let leave = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleTree), cx));
        win.settle(cx);
        assert!(!win.shown(cx, "tree"));
        child.with(cx, |w, _| w.activate_window());
        child.settle(cx);
    };
    let led_to = |cx: &mut TestAppContext, panel: SidebarTab| {
        win.settle(cx);
        assert_eq!(cx.update(|cx| cx.active_window()), Some(win.window), "{panel:?}");
        assert!(win.shown(cx, "tree"), "{panel:?}");
        assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), panel);
    };
    let chosen = |cx: &mut TestAppContext| win.tree(cx).read_with(cx, |t, cx| t.selection(cx));

    leave(cx);
    right_click_on(cx, &child, "pane-path");
    let row = menu_row(cx, "cmd.reveal_in_tree");
    child.click_on(cx, row);
    led_to(cx, SidebarTab::Tree);
    assert_eq!(chosen(cx), [f.b.clone()]);

    win.tree(cx).update(cx, |t, cx| t.select_items(std::slice::from_ref(&f.a), cx));
    leave(cx);
    child.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::RevealInTree), cx));
    led_to(cx, SidebarTab::Tree);
    assert_eq!(chosen(cx), [f.b.clone()], "its command does what the menu does");

    leave(cx);
    let both = CollectionRef::User(both);
    child.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_collection(both, ViewKind::Continuous, w, cx)));
    child.settle(cx);
    child.click_on(cx, "pane-ancestor-0");
    led_to(cx, SidebarTab::Collections);
    win.close(cx);
}

#[gpui::test]
fn the_rows_of_every_menu_are_as_tall_as_a_control(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    resize(cx, &win, 1536.0);
    let named = |cx: &mut TestAppContext, key: &str| -> &'static str {
        Box::leak(format!("menu-row-{}", say(cx, key)).into_boxed_str())
    };
    let control = win.bounds_of(cx, "app-menu").size.height;
    for (button, key) in [
        ("app-menu", "menu.file"),
        ("app-menu", "menu.help"),
        ("pane-view", "pane.view_cards"),
        ("pane-menu-tip", "pane.split_right"),
    ] {
        win.click_on(cx, button);
        win.settle(cx);
        let row = named(cx, key);
        assert_eq!(win.bounds_of(cx, row).size.height, control, "{key} under {button}");
        win.press(cx, "escape");
        win.settle(cx);
        assert!(!win.shown(cx, row), "{button} is closed");
    }
    right_click_on(cx, &win, Box::leak(format!("tr-{}", f.b).into_boxed_str()));
    let row = named(cx, "cmd.tree_rename");
    assert_eq!(win.bounds_of(cx, row).size.height, control, "the tree's own menu");
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, row));
    win.close(cx);
}

#[gpui::test]
fn a_press_beside_a_menu_closes_it_with_what_it_opened(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let named = |cx: &mut TestAppContext, key: &str| -> &'static str {
        Box::leak(format!("menu-row-{}", say(cx, key)).into_boxed_str())
    };
    let (file, open) = (named(cx, "menu.file"), named(cx, "cmd.open_project"));
    win.open_menu(cx, 0);
    win.settle(cx);
    assert!(win.shown(cx, file) && win.shown(cx, open));
    let (menu, under) = (win.bounds_of(cx, file), win.bounds_of(cx, open));
    assert!(under.left() >= menu.right() || under.right() <= menu.left(), "{under:?} is beside {menu:?}");
    win.press(cx, "left");
    win.press(cx, "down");
    win.settle(cx);
    assert!(win.shown(cx, file) && !win.shown(cx, open), "the arrows go back to the first menu");
    win.press(cx, "up right");
    win.settle(cx);
    assert!(win.shown(cx, open));
    let band = win.bounds_of(cx, "band").center();
    win.click_at(cx, band.x.as_f32(), band.y.as_f32());
    win.settle(cx);
    assert!(!win.shown(cx, file) && !win.shown(cx, open));
    win.close(cx);
}

#[gpui::test]
fn a_menu_closes_when_the_keyboard_leaves_it(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let (file, open) = (menu_row(cx, "menu.file"), menu_row(cx, "cmd.open_project"));
    for key in ["tab", "shift-tab"] {
        win.open_menu(cx, 0);
        win.settle(cx);
        assert!(win.shown(cx, file) && win.shown(cx, open));
        win.press(cx, key);
        win.settle(cx);
        assert!(!win.shown(cx, file) && !win.shown(cx, open), "{key} closes it with what it opened");
        assert!(win.editor_focused(cx, 0), "and gives the keys back to the text");
    }
    win.open_menu(cx, 0);
    win.settle(cx);
    assert!(win.shown(cx, file) && win.shown(cx, open));
    win.focus_tree(cx);
    win.settle(cx);
    assert!(!win.shown(cx, file) && !win.shown(cx, open), "nor does it stay when something else takes the keys");
    assert!(!win.editor_focused(cx, 0), "which has them still");
    win.close(cx);
}

/// A row that can be ticked, one that opens a menu and one that does neither
/// are three things to somebody who only hears them.
#[gpui::test]
fn the_rows_of_a_menu_are_read_as_what_they_are(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(1536.0), px(1200.0)));
    read_aloud(cx, &win);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    win.open_menu(cx, 2);
    win.settle(cx);
    let tree = win.a11y(cx);
    let arias = tree.split("\"aria\": {").skip(1).filter_map(|node| node.split('}').next());
    let rows: Vec<&str> = arias.filter(|aria| aria.contains("\"role\": \"MenuItem")).collect();
    for (key, role, expanded, toggled) in [
        ("menu.view", "MenuItem", Some("true"), None),
        ("menu.file", "MenuItem", Some("false"), None),
        ("cmd.toggle_tree", "MenuItem", None, None),
        ("cmd.toggle_name_underlines", "MenuItemCheckBox", None, Some("\"True\"")),
        ("cmd.toggle_invisibles", "MenuItemCheckBox", None, Some("\"False\"")),
    ] {
        let label = format!("\"label\": \"{}\"", say(cx, key));
        let row = rows.iter().find(|row| row.contains(&label)).unwrap_or_else(|| panic!("{key} is in no menu"));
        let said = |what: &str| {
            let line = row.lines().find_map(|line| line.trim().strip_prefix(&format!("\"{what}\": ")));
            line.map(|value| value.trim_end_matches(','))
        };
        assert_eq!(said("role"), Some(format!("\"{role}\"").as_str()), "{key}");
        assert_eq!((said("expanded"), said("toggled")), (expanded, toggled), "{key}");
    }
    let (view, first) = (say(cx, "menu.view"), say(cx, "cmd.toggle_continuous"));
    let on = |cx: &mut TestAppContext, row: &str| has_keys(cx, win.window, "active_descendant_focus", row);
    assert!(on(cx, &first), "the keys are on the first row of what was opened");
    win.press(cx, "left");
    assert!(on(cx, &view), "and then on the row it was opened from");
    // The pointer can be on a row of the one while the other has the keys.
    let row = menu_row(cx, "cmd.toggle_tree");
    let at = win.bounds_of(cx, row).center();
    win.point_at(cx, at.x.as_f32(), at.y.as_f32());
    assert!(on(cx, &view));
    win.close(cx);
}

#[gpui::test]
fn a_notice_says_whether_something_was_done(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let last = |cx: &mut TestAppContext| notices.read_with(cx, |n, _| n.list().last().map(|n| n.kind));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::FollowForeshadowing), cx));
    win.settle(cx);
    assert_eq!(last(cx), Some(NoticeKind::Information), "there is no foreshadowing to follow");
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::TakeSnapshot), cx));
    win.settle(cx);
    assert_eq!(win.notice_texts(cx).last(), Some(&say(cx, "snapshot.taken")));
    assert_eq!(last(cx), Some(NoticeKind::Done));
    win.close(cx);
}

#[gpui::test]
fn the_menus_under_the_seal_command_what_had_the_keyboard(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let doc = win.doc(cx, 0);
    let before = text(cx, &doc);
    win.type_text(cx, "雨");
    assert_ne!(text(cx, &doc), before);
    win.open_menu(cx, 1); // Edit, which starts with Undo.
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(text(cx, &doc), before, "undone in the text");
    assert!(win.editor_focused(cx, 0), "which has the keyboard again");

    // The same with another menu open, which the press on the seal closes.
    win.type_text(cx, "雨");
    assert_ne!(text(cx, &doc), before);
    let view = menu_row(cx, "pane.view_cards");
    win.click_on(cx, "pane-view");
    win.settle(cx);
    assert!(win.shown(cx, view));
    win.open_menu(cx, 1);
    assert!(!win.shown(cx, view));
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(text(cx, &doc), before, "undone in the text and not in the menu that is gone");
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

/// From the keyboard the seal is reached over other controls, and it has the
/// keys itself as its menus open.
#[gpui::test]
fn a_menu_opened_by_key_still_commands_the_text(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    read_aloud(cx, &win);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let doc = win.doc(cx, 0);
    let before = text(cx, &doc);
    win.type_text(cx, "雨");
    assert_ne!(text(cx, &doc), before);
    let (seal, edit) = (say(cx, "menu.app"), menu_row(cx, "menu.edit"));
    focus_on(cx, win.window, &seal);
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.shown(cx, edit));
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, edit));
    assert!(focused_is(cx, win.window, &seal), "with nothing chosen, its button has the keys again");

    win.press(cx, "enter");
    win.settle(cx);
    win.press(cx, "down down right enter"); // Edit, which starts with Undo.
    win.settle(cx);
    assert_eq!(text(cx, &doc), before, "undone in the text");
    assert!(win.editor_focused(cx, 0), "which has the keys again");
    win.close(cx);
}

/// Work in the tree is undone in the tree. Once it was worked in, the menus
/// mean no text that had the keyboard before it.
#[gpui::test]
fn a_menu_opened_by_key_after_the_tree_leaves_the_text_alone(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    read_aloud(cx, &win);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let (doc, tree) = (win.doc(cx, 0), win.tree(cx));
    let before = text(cx, &doc);
    win.type_text(cx, "雨");
    let written = text(cx, &doc);
    assert_ne!(written, before);
    let seal = say(cx, "menu.app");
    let undo_from_the_menu = |cx: &mut TestAppContext| {
        // Backwards, as from the tree no text lies on that way.
        for _ in 0..200 {
            if focused_is(cx, win.window, &seal) {
                break;
            }
            win.with(cx, |w, cx| {
                w.focus_prev(cx);
                frame(w, cx);
            });
        }
        assert!(focused_is(cx, win.window, &seal));
        win.press(cx, "enter");
        win.settle(cx);
        win.press(cx, "down down right enter"); // Edit, which starts with Undo.
        win.settle(cx);
    };

    tree.update(cx, |t, cx| t.select_only(&f.b, cx));
    win.focus_tree(cx);
    win.press(cx, "f2");
    win.settle(cx);
    win.type_text(cx, "C");
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    undo_from_the_menu(cx);
    assert_eq!(text(cx, &doc), written, "the tree was worked in last");
    win.press(cx, "escape escape");
    win.settle(cx);

    // The way over the tree alone changes nothing.
    win.focus_pane(cx, 0);
    undo_from_the_menu(cx);
    assert_eq!(text(cx, &doc), before, "undone in the text");
    win.close(cx);
}

/// A menu isn't drawn where its element has gone from under it. It would keep
/// the keyboard unseen, and be there again when the element came back.
#[gpui::test]
fn a_menu_closes_when_what_it_is_on_moves_away(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    // Bound at the right, where the spine goes with the edge of the window.
    let root = Project::create(dir.path(), "novel", Template::WebNovel, WritingMode::Vertical, Lang::En).unwrap();
    let win = open_sized(cx, &root, size(px(1280.0), px(990.0)));
    let (project, tree) = (win.project(cx), win.tree(cx));
    let folders = project.read_with(cx, |m, _| m.project().roots());
    let tab: &'static str = Box::leak(format!("spine-{}", folders[1]).into_boxed_str());
    let row = menu_row(cx, "cmd.import_image");
    let in_list = |cx: &mut TestAppContext| win.with(cx, |w, cx| tree.read(cx).focus_handle(cx).is_focused(w));
    win.focus_tree(cx);
    right_click_on(cx, &win, tab);
    assert!(win.shown(cx, row) && !in_list(cx));
    for width in [1100.0, 1280.0] {
        cx.simulate_window_resize(win.window, size(px(width), px(990.0)));
        win.settle(cx);
        assert!(!win.shown(cx, row), "in a window {width} wide");
        assert!(in_list(cx), "the keys are back where they were, {width}");
    }

    right_click_on(cx, &win, tab);
    assert!(win.shown(cx, row) && !in_list(cx));
    let place = Place::After(folders[3].clone());
    project.update(cx, |m, cx| m.command(cx, |p| p.move_items(&folders[1..2], place))).unwrap();
    win.settle(cx);
    assert!(!win.shown(cx, row) && in_list(cx), "the folder went to another place on the spine");
    win.close(cx);
}
