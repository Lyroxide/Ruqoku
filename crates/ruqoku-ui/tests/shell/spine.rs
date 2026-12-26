//! The spine and the panels beside it: the project's folders, collections and
//! search.

use super::*;
use gpui_kit::{Pixels, Point};
use ruqoku_core::memos::{MemoRef, SEPARATOR};
use ruqoku_core::workspace::MIN_WINDOW;

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn tab(id: &ItemId) -> &'static str {
    leak(format!("spine-{id}"))
}

fn row(id: &ItemId) -> &'static str {
    leak(format!("tr-{id}"))
}

/// A web novel, which has three folders of its own between the manuscript and
/// the research.
struct Novel {
    _dir: tempfile::TempDir,
    win: Win,
    /// In their order, without the trash.
    folders: [ItemId; 5],
    trash: ItemId,
}

/// Opens a web novel whose own folders have `names`, or the names it is made
/// with, after [`setup`].
fn novel(cx: &mut TestAppContext, names: Option<[&str; 3]>, height: f32) -> Novel {
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "novel", Template::WebNovel, WritingMode::Vertical, Lang::En).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
    let mut folders = p.roots();
    let trash = folders.pop().unwrap();
    for (id, name) in folders[1..4].iter().zip(names.into_iter().flatten()) {
        p.rename(id, name).unwrap();
    }
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);
    let win = open_sized(cx, &root, size(px(1280.0), px(height)));
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.settle(cx);
    Novel { _dir: dir, win, folders: folders.try_into().unwrap(), trash }
}

impl Novel {
    fn roots(&self, cx: &mut TestAppContext) -> Vec<ItemId> {
        self.win.project(cx).read_with(cx, |m, _| m.project().roots())
    }

    /// The numbers of the folders in the order they stand in now.
    fn order(&self, cx: &mut TestAppContext) -> Vec<usize> {
        let mut roots = self.roots(cx);
        assert_eq!(roots.pop().as_ref(), Some(&self.trash), "the trash stays last");
        roots.iter().map(|r| self.folders.iter().position(|f| f == r).unwrap()).collect()
    }

    fn title(&self, cx: &mut TestAppContext, i: usize) -> String {
        self.win.project(cx).read_with(cx, |m, _| m.project().item(&self.folders[i]).unwrap().title.clone())
    }

    /// Carries the tab of folder `i` to just inside the top of what is drawn
    /// as `over`, and lets go.
    fn drag_tab(&self, cx: &mut TestAppContext, i: usize, over: &'static str) {
        let from = self.win.bounds_of(cx, tab(&self.folders[i])).center();
        let over = self.win.bounds_of(cx, over);
        let to = point(over.center().x, over.top() + px(3.0));
        carry(cx, &self.win, from, to);
        assert!(self.win.shown(cx, "spine-gap"), "a mark shows where it goes");
        let_go(cx, &self.win, to);
        assert!(!self.win.shown(cx, "spine-gap"));
    }
}

/// Takes hold of what is at `from` and carries it to `to`.
fn carry(cx: &mut TestAppContext, win: &Win, from: Point<Pixels>, to: Point<Pixels>) {
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    win.with(cx, |w, cx| {
        let down = MouseDownEvent { button, position: from, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        frame(w, cx);
        for position in [from + point(px(0.0), px(8.0)), to + point(px(0.0), px(1.0)), to] {
            let moved = MouseMoveEvent { position, pressed_button: Some(button), modifiers };
            w.dispatch_event(moved.to_platform_input(), cx);
            frame(w, cx);
        }
    });
    win.settle(cx);
}

fn let_go(cx: &mut TestAppContext, win: &Win, at: Point<Pixels>) {
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    win.with(cx, |w, cx| {
        w.dispatch_event(MouseUpEvent { button, position: at, modifiers, click_count: 1 }.to_platform_input(), cx);
        frame(w, cx);
    });
    win.settle(cx);
}

fn right_click(cx: &mut TestAppContext, win: &Win, selector: &'static str) {
    let position = win.bounds_of(cx, selector).center();
    let (button, modifiers) = (MouseButton::Right, Modifiers::default());
    win.with(cx, |w, cx| {
        let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
    });
    win.settle(cx);
}

/// The panel's folder, or `None` while no folder is open.
fn open_folder(cx: &mut TestAppContext, win: &Win) -> Option<ItemId> {
    let open = win.shown(cx, "tree") && win.ws.read_with(cx, |ws, _| ws.sidebar()) == SidebarTab::Tree;
    open.then(|| win.tree(cx).read_with(cx, |t, _| t.root().clone()))
}

fn parent(cx: &mut TestAppContext, win: &Win, id: &ItemId) -> Option<ItemId> {
    win.project(cx).read_with(cx, |m, _| m.project().item(id).unwrap().parent.clone())
}

#[gpui::test]
fn folders_are_put_in_order_on_the_spine(cx: &mut TestAppContext) {
    setup(cx);
    let n = novel(cx, None, 990.0);
    let win = &n.win;
    let open = open_folder(cx, win);
    n.drag_tab(cx, 3, tab(&n.folders[1]));
    assert_eq!(n.order(cx), [0, 3, 1, 2, 4]);
    assert_eq!(open_folder(cx, win), open, "a folder that is moved opens nothing");

    // The tab has the keyboard now.
    win.press(cx, "ctrl-down");
    assert_eq!(n.order(cx), [0, 1, 3, 2, 4]);
    win.press(cx, "ctrl-z");
    win.press(cx, "ctrl-z");
    assert_eq!(n.order(cx), [0, 1, 2, 3, 4], "each move is one step to undo");
    win.press(cx, "ctrl-shift-z");
    assert_eq!(n.order(cx), [0, 3, 1, 2, 4]);
    win.press(cx, "ctrl-up");
    win.press(cx, "ctrl-up");
    assert_eq!(n.order(cx), [3, 0, 1, 2, 4], "the first one stays where it is");

    n.drag_tab(cx, 3, "spine-trash");
    assert_eq!(n.order(cx), [0, 1, 2, 4, 3], "under the tabs is the last place");
    win.press(cx, "ctrl-down");
    assert_eq!(n.order(cx), [0, 1, 2, 4, 3]);
    n.win.close(cx);
}

#[gpui::test]
fn a_folder_moves_from_its_menu(cx: &mut TestAppContext) {
    setup(cx);
    // Tall enough for the whole menu under the tab, so that it doesn't open
    // with a row under the pointer, which the arrow keys would go on from.
    let n = novel(cx, None, 1600.0);
    let entries = [
        "Open in",
        "New document",
        "New document from template…",
        "New folder",
        "Import image…",
        "Link image instead of copying…",
        "Import PDF…",
        "Add web page…",
        "Rename",
        "Recognise names",
        "Show character portraits",
        "Item icon…",
        "Move up",
        "Move down",
    ];
    right_click(cx, &n.win, tab(&n.folders[2]));
    let json = n.win.a11y(cx);
    assert!(!json.contains("\"New child document\""), "a new document is a child already");
    n.win.choose_from_menu(cx, &entries[..13]);
    n.win.settle(cx);
    assert_eq!(n.order(cx), [0, 2, 1, 3, 4]);
    right_click(cx, &n.win, tab(&n.folders[2]));
    n.win.choose_from_menu(cx, &entries);
    n.win.settle(cx);
    assert_eq!(n.order(cx), [0, 1, 2, 3, 4]);
    n.win.close(cx);
}

#[gpui::test]
fn a_folder_is_renamed_on_its_tab_and_the_books_own_are_not(cx: &mut TestAppContext) {
    setup(cx);
    let n = novel(cx, None, 990.0);
    let win = &n.win;
    let before = n.title(cx, 3);
    n.drag_tab(cx, 3, tab(&n.folders[1]));
    win.press(cx, "f2");
    assert!(win.shown(cx, "spine-rename"));
    win.type_text(cx, "結末");
    win.press(cx, "enter");
    win.settle(cx);
    assert!(!win.shown(cx, "spine-rename"));
    assert_eq!(n.title(cx, 3), "結末");
    win.press(cx, "ctrl-z");
    assert_eq!(n.title(cx, 3), before, "the keys are back on the tab");

    win.press(cx, "f2");
    win.type_text(cx, "別の名");
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, "spine-rename"));
    assert_eq!(n.title(cx, 3), before, "Escape leaves the name as it was");

    win.press(cx, "f2");
    win.type_text(cx, "結末");
    gpui_kit::VisualTestContext::from_window(win.window, cx).deactivate_window();
    win.settle(cx);
    win.with(cx, |w, _| w.activate_window());
    win.settle(cx);
    assert_eq!(n.title(cx, 3), "結末", "kept as the window goes to the background");
    win.press(cx, "ctrl-z");
    assert_eq!(n.title(cx, 3), before, "the keys are on the tab");

    // Up goes to the manuscript's tab, and down to the research's at the end.
    win.press(cx, "up f2");
    assert!(!win.shown(cx, "spine-rename"));
    win.press(cx, "down down down down f2");
    assert!(!win.shown(cx, "spine-rename"));
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(open_folder(cx, win), Some(n.folders[4].clone()), "Enter opens the folder of the tab");
    n.win.close(cx);
}

#[gpui::test]
fn in_a_low_window_the_last_folders_go_under_one_tab(cx: &mut TestAppContext) {
    setup(cx);
    let names = ["登場人物とその来歴", "世界観と舞台の設定", "プロットと伏線の表"];
    let n = novel(cx, Some(names), 600.0);
    let win = &n.win;
    let hidden: Vec<usize> = (0..5).filter(|&i| !win.shown(cx, tab(&n.folders[i]))).collect();
    assert_eq!(hidden.last(), Some(&3), "the last of the folders that can go went first");
    assert!(win.shown(cx, tab(&n.folders[0])) && win.shown(cx, tab(&n.folders[4])));

    let apart = |cx: &mut TestAppContext| {
        let folders: Vec<&'static str> = n.folders.iter().map(tab).filter(|&t| win.shown(cx, t)).collect();
        let more = win.shown(cx, "spine-more").then_some("spine-more");
        let rest = ["spine-collections", "spine-search", "spine-trash", "spine-settings"];
        let parts: Vec<&'static str> =
            std::iter::once("spine-title").chain(folders).chain(more).chain(rest).collect();
        for pair in parts.windows(2) {
            let (over, under) = (win.bounds_of(cx, pair[0]), win.bounds_of(cx, pair[1]));
            assert!(over.bottom() <= under.top() + px(0.5), "{pair:?}: {over:?}, {under:?}");
        }
        let (last, spine) = (win.bounds_of(cx, "spine-settings"), win.bounds_of(cx, "spine"));
        assert!(last.bottom() <= spine.bottom() + px(0.5), "{last:?} in {spine:?}");
    };
    apart(cx);

    win.click_on(cx, "spine-more");
    win.settle(cx);
    let listed: Vec<&str> = hidden.iter().map(|&i| names[i - 1]).collect();
    win.choose_from_menu(cx, &listed);
    win.settle(cx);
    assert_eq!(open_folder(cx, win), Some(n.folders[3].clone()));
    assert!(win.shown(cx, tab(&n.folders[3])), "the open folder has a tab");
    apart(cx);
    n.win.close(cx);
}

/// Opens the project at `root` as the app does, with no more than its last
/// window left.
fn open_as_left(cx: &mut TestAppContext, root: &Path) -> Win {
    let project = Project::open_unlocked(root, Lang::En).unwrap();
    let handle = cx.open_window(size(px(1280.0), px(820.0)), move |window, cx| Workspace::new(project, window, cx));
    let ws = handle.update(cx, |_, _, cx| cx.entity()).unwrap();
    let win = Win { window: handle.into(), ws };
    win.with(cx, |w, _| w.activate_window());
    win.settle(cx);
    win
}

#[gpui::test]
fn a_new_project_opens_in_its_first_document(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open_as_left(cx, &f.root);
    assert!(!win.shown(cx, "tree") && !win.shown(cx, "inspector"), "the panels are closed");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert!(win.editor_focused(cx, 0), "ready to write");
    win.open_item(cx, &f.b);
    win.close(cx);
    let win = open_as_left(cx, &f.root);
    assert_eq!(win.items(cx), [Some(f.b.clone())], "from then on where it was left");
    win.close(cx);

    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "empty", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
    let win = open_as_left(cx, &root);
    assert_eq!(win.items(cx), [None], "there is nothing in it yet");
    win.close(cx);
}

#[gpui::test]
fn a_new_document_is_named_in_the_list_whatever_the_panel_shows(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let manuscript = win.manuscript(cx);
    for panel in [SidebarTab::Search, SidebarTab::Collections] {
        win.ws(cx, |ws, w, cx| ws.show_sidebar(panel, w, cx));
        win.press(cx, "secondary-n");
        win.settle(cx);
        assert_eq!(open_folder(cx, &win), Some(manuscript.clone()), "from {panel:?}");
        win.type_text(cx, "C");
        win.press(cx, "enter");
        win.settle(cx);
        let made = win.items(cx).remove(0).expect("the new document");
        let title = win.project(cx).read_with(cx, |m, _| m.project().item(&made).unwrap().title.clone());
        assert_eq!(title, "C", "from {panel:?}");
    }
    win.close(cx);
}

/// Two scenes with names on the band, the first of them open, in a window
/// tall enough for the whole of a scene's menu over the band.
fn over_the_band(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    let lines = vec!["あ".repeat(30); 10].join("\n");
    set_texts(&f, &lines, &lines);
    let win = open_sized(cx, &f.root, size(px(1440.0), px(1600.0)));
    win.open_item(cx, &f.a);
    win.settle(cx);
    (f, win)
}

/// Chooses the entry called `key` from the menu of the scene `id` on the band.
fn choose_on_the_band(cx: &mut TestAppContext, win: &Win, id: &ItemId, key: &str) {
    right_click(cx, win, leak(format!("band-scene-{id}")));
    let entry = leak(format!("menu-row-{}", cx.update(|cx| cx.t(key))));
    win.click_on(cx, entry);
    win.settle(cx);
}

#[gpui::test]
fn a_child_made_from_the_band_is_named_in_the_list_whatever_the_panel_shows(cx: &mut TestAppContext) {
    let (f, win) = over_the_band(cx);
    let manuscript = win.manuscript(cx);
    for (scene, panel) in [(&f.b, None), (&f.a, Some(SidebarTab::Collections))] {
        match panel {
            Some(panel) => win.ws(cx, |ws, w, cx| ws.show_sidebar(panel, w, cx)),
            None => win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleTree), cx)),
        }
        win.settle(cx);
        assert_eq!(open_folder(cx, &win), None, "the list isn't there to begin with");
        choose_on_the_band(cx, &win, scene, "sheet.child");
        assert_eq!(open_folder(cx, &win), Some(manuscript.clone()), "from {panel:?}");
        win.type_text(cx, "C");
        win.press(cx, "enter");
        win.settle(cx);
        assert_eq!(win.children(cx, scene), [("C".to_string(), ItemKind::Text)], "from {panel:?}");
    }
    win.close(cx);
}

#[gpui::test]
fn a_titled_snapshot_is_of_the_scene_whose_menu_asked_for_it(cx: &mut TestAppContext) {
    let (f, win) = over_the_band(cx);
    choose_on_the_band(cx, &win, &f.b, "cmd.take_snapshot_titled");
    assert!(win.shown(cx, "snapshot-prompt-take"));
    win.type_text(cx, "D");
    win.press(cx, "enter");
    win.settle(cx);
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let titles = |id: &ItemId| -> Vec<String> {
        let list = p.snapshots(id).list().into_iter();
        list.filter(|s| s.kind == SnapshotKind::Manual).map(|s| s.title).collect()
    };
    assert_eq!(titles(&f.b), ["D"]);
    assert!(titles(&f.a).is_empty(), "the open scene was not meant");
}

#[gpui::test]
fn the_heading_makes_a_document_in_the_folder_it_names(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let research = win.research(cx);
    win.show_root(cx, &research);
    win.open_item(cx, &f.a);
    win.close(cx);
    // Nothing is chosen in the list of a project that was just opened.
    for (made, by_key) in [(1, false), (2, true)] {
        let win = open(cx, &f.root);
        win.settle(cx);
        assert_eq!(open_folder(cx, &win), Some(research.clone()));
        assert_eq!(win.items(cx), [Some(f.a.clone())]);
        if by_key {
            win.focus_tree(cx);
            win.press(cx, "secondary-n");
        } else {
            win.click_on(cx, "tree-new-doc");
        }
        win.settle(cx);
        win.press(cx, "enter");
        win.settle(cx);
        assert_eq!(open_folder(cx, &win), Some(research.clone()), "the list stays where it was");
        assert_eq!(win.children(cx, &research).len(), made);
        assert_eq!(tree_titles(cx, &win), ["A", "B"], "and the open document gets no sibling");
        win.open_item(cx, &f.a);
        win.close(cx);
    }
}

#[gpui::test]
fn a_name_is_typed_in_the_whole_list_when_the_filter_hides_its_row(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let tree = win.tree(cx);
    let filter = |cx: &mut TestAppContext, words: &str| {
        win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter(words, w, cx)));
        win.settle(cx);
    };
    filter(cx, "B");
    assert!(!win.shown(cx, row(&f.a)) && win.shown(cx, row(&f.b)));
    win.click_on(cx, "tree-new-doc");
    win.settle(cx);
    assert!(!tree.read_with(cx, |t, _| t.filtering()));
    let made = tree.read_with(cx, |t, cx| t.selection(cx)).remove(0);
    assert!(win.shown(cx, row(&made)) && win.shown(cx, row(&f.a)));
    win.type_text(cx, "C");
    win.press(cx, "enter");
    win.settle(cx);
    let title = |cx: &mut TestAppContext, id: &ItemId| {
        win.project(cx).read_with(cx, |m, _| m.project().item(id).unwrap().title.clone())
    };
    assert_eq!(title(cx, &made), "C");

    tree.update(cx, |t, cx| t.select_only(&f.b, cx));
    filter(cx, "C");
    assert!(!win.shown(cx, row(&f.b)));
    win.focus_tree(cx);
    win.press(cx, "f2");
    win.settle(cx);
    assert!(win.shown(cx, row(&f.b)), "an item that is renamed is in the list as well");
    win.type_text(cx, "D");
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(title(cx, &f.b), "D");
    win.close(cx);
}

#[gpui::test]
fn only_what_the_list_shows_stays_chosen_after_a_restore(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{TreeRestore, TreeTrash};
    let (f, win) = start(cx);
    let (tree, project, research) = (win.tree(cx), win.project(cx), win.research(cx));
    let note = project
        .update(cx, |m, cx| m.command(cx, |p| p.create_item(ItemKind::Text, "Note", Place::LastIn(research))))
        .unwrap();
    let both = [f.b.clone(), note];
    project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(&both))).unwrap();
    win.click_on(cx, "spine-trash");
    win.settle(cx);
    tree.update(cx, |t, cx| t.select_items(&both, cx));
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)).len(), 2, "both lie in the trash");
    win.focus_tree(cx);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(TreeRestore), cx));
    win.settle(cx);

    let in_trash = |cx: &mut TestAppContext| {
        project.read_with(cx, |m, _| both.iter().filter(|id| m.project().in_trash(id)).cloned().collect::<Vec<_>>())
    };
    assert!(in_trash(cx).is_empty());
    let chosen = tree.read_with(cx, |t, cx| t.selection(cx));
    assert_eq!(chosen.len(), 1);
    assert_eq!(parent(cx, &win, &chosen[0]), open_folder(cx, &win));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(TreeTrash), cx));
    win.settle(cx);
    assert_eq!(in_trash(cx), chosen, "what the list doesn't show stays where it is");
    win.close(cx);
}

#[gpui::test]
fn what_the_filter_hides_is_chosen_no_more(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::TreeTrash;
    let (f, win) = start(cx);
    let (tree, project) = (win.tree(cx), win.project(cx));
    let filter = |cx: &mut TestAppContext, words: &str| {
        win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter(words, w, cx)));
        win.settle(cx);
    };
    let chosen = |cx: &mut TestAppContext| tree.read_with(cx, |t, cx| t.selection(cx));
    let trash = |cx: &mut TestAppContext| {
        win.focus_tree(cx);
        win.with(cx, |w, cx| w.dispatch_action(Box::new(TreeTrash), cx));
        win.settle(cx);
        let ids = [f.a.clone(), f.b.clone()];
        project.read_with(cx, |m, _| ids.map(|id| m.project().in_trash(&id)))
    };
    tree.update(cx, |t, cx| t.select_items(&[f.b.clone(), f.a.clone()], cx));
    filter(cx, "A");
    assert!(win.shown(cx, row(&f.a)) && !win.shown(cx, row(&f.b)));
    assert_eq!(chosen(cx), [f.a.clone()]);

    filter(cx, "zzz");
    assert!(chosen(cx).is_empty());
    assert_eq!(trash(cx), [false, false], "nothing the list shows is chosen");
    filter(cx, "");
    assert_eq!(chosen(cx), [f.a.clone()], "what the keys are on is chosen again");

    tree.update(cx, |t, cx| t.select_items(&[f.b.clone(), f.a.clone()], cx));
    filter(cx, "A");
    assert_eq!(trash(cx), [true, false], "what the list doesn't show stays where it is");
    win.close(cx);
}

#[gpui::test]
fn what_a_closed_folder_hides_is_chosen_no_more(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (tree, project) = (win.tree(cx), win.project(cx));
    let manuscript = parent(cx, &win, &f.b).unwrap();
    let folder = project
        .update(cx, |m, cx| m.command(cx, |p| p.create_item(ItemKind::Folder, "F", Place::LastIn(manuscript))))
        .unwrap();
    let inside = Place::LastIn(folder.clone());
    project.update(cx, |m, cx| m.command(cx, |p| p.move_items(std::slice::from_ref(&f.b), inside))).unwrap();
    let chosen = |cx: &mut TestAppContext| tree.read_with(cx, |t, cx| t.selection(cx));
    let chevron = leak(format!("tw-{folder}"));

    tree.update(cx, |t, cx| t.select_items(&[f.b.clone(), f.a.clone()], cx));
    win.settle(cx);
    assert!(win.shown(cx, row(&f.b)));
    win.click_on(cx, chevron);
    win.settle(cx);
    assert!(!win.shown(cx, row(&f.b)));
    assert_eq!(chosen(cx), [f.a.clone()]);

    tree.update(cx, |t, cx| t.select_items(std::slice::from_ref(&f.b), cx));
    win.settle(cx);
    assert!(win.shown(cx, row(&f.b)), "the folder opens for it");
    win.click_on(cx, chevron);
    win.settle(cx);
    assert!(!win.shown(cx, row(&f.b)));
    assert_eq!(chosen(cx), [folder], "with nothing else chosen the folder is");
    win.close(cx);
}

/// The panel turns to another folder and back while the document being written
/// in is not in its list.
#[gpui::test]
fn a_document_the_list_does_not_show_is_not_chosen_on_coming_back(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::TreeTrash;
    let (f, win) = start(cx);
    let (tree, project, research) = (win.tree(cx), win.project(cx), win.research(cx));
    let manuscript = win.manuscript(cx);
    let folder = project
        .update(cx, |m, cx| {
            let at = Place::LastIn(manuscript.clone());
            m.command(cx, |p| p.create_item(ItemKind::Folder, "F", at))
        })
        .unwrap();
    let inside = Place::LastIn(folder.clone());
    project.update(cx, |m, cx| m.command(cx, |p| p.move_items(std::slice::from_ref(&f.b), inside))).unwrap();
    win.open_item(cx, &f.b);
    let there_and_back = |cx: &mut TestAppContext| {
        for root in [&research, &manuscript] {
            tree.update(cx, |t, cx| t.set_root(root, cx));
            win.settle(cx);
        }
        tree.read_with(cx, |t, cx| t.selection(cx))
    };
    let trash = |cx: &mut TestAppContext| {
        win.focus_tree(cx);
        win.with(cx, |w, cx| w.dispatch_action(Box::new(TreeTrash), cx));
        win.settle(cx);
        project.read_with(cx, |m, _| m.project().in_trash(&f.b))
    };
    assert_eq!(there_and_back(cx), std::slice::from_ref(&f.b));

    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("A", w, cx)));
    win.settle(cx);
    assert!(!win.shown(cx, row(&f.b)));
    assert!(!there_and_back(cx).contains(&f.b), "the filter hides it");
    assert!(!trash(cx), "so it stays where it is");

    win.with(cx, |w, cx| tree.update(cx, |t, cx| t.set_filter("", w, cx)));
    win.settle(cx);
    if win.shown(cx, row(&f.b)) {
        win.click_on(cx, leak(format!("tw-{folder}")));
        win.settle(cx);
    }
    assert!(!win.shown(cx, row(&f.b)));
    assert_eq!(there_and_back(cx), [folder], "the closed folder it is in is chosen");
    win.close(cx);
}

#[gpui::test]
fn an_item_that_goes_to_another_folder_is_chosen_no_more(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::TreeTrash;
    let (f, win) = start(cx);
    let (tree, research) = (win.tree(cx), win.research(cx));
    tree.update(cx, |t, cx| t.select_items(&[f.b.clone(), f.a.clone()], cx));
    // As from a board, which leaves the list alone.
    let at = Place::LastIn(research.clone());
    let project = win.project(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.move_items(std::slice::from_ref(&f.b), at))).unwrap();
    win.settle(cx);
    assert_eq!(tree.read_with(cx, |t, cx| t.selection(cx)), [f.a.clone()]);
    win.focus_tree(cx);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(TreeTrash), cx));
    win.settle(cx);
    assert!(project.read_with(cx, |m, _| m.project().in_trash(&f.a)));
    assert_eq!(parent(cx, &win, &f.b), Some(research));
    win.close(cx);
}

#[gpui::test]
fn what_a_menu_opens_while_no_panel_is_open_has_the_keys(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleTree), cx));
    win.settle(cx);
    assert!(!win.shown(cx, "tree"));
    emit(cx, &win, TreeEvent::OpenIn { items: vec![f.b.clone()], target: PaneTarget::New });
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(f.b.clone())]);
    assert!(win.editor_focused(cx, 1), "there is no list to have them");
    win.close(cx);
}

#[gpui::test]
fn an_item_can_be_opened_over_a_board_from_the_toolbar(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (manuscript, pane) = (win.manuscript(cx), win.pane(cx, 0));
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![manuscript], w, cx)));
    win.settle(cx);
    assert!(!win.shown(cx, "pane-landing"));
    let from = win.bounds_of(cx, row(&f.b)).center();
    let to = win.bounds_of(cx, "pane-path").center();
    carry(cx, &win, from, to);
    assert!(win.shown(cx, "pane-landing"), "the board would put it in its list");
    let_go(cx, &win, to);
    assert!(!win.shown(cx, "pane-landing"));
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.close(cx);
}

/// The smallest window, with the panels at its sides set as wide as they go.
fn crowded(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    let state = WorkspaceState {
        tree_visible: true,
        tree_width: 480.0,
        inspector_visible: true,
        inspector_width: 520.0,
        ..WorkspaceState::default()
    };
    let project = Project::open_unlocked(&f.root, Lang::En).unwrap();
    project.save_workspace_state(&state);
    project.queue().flush(Duration::from_secs(5)).unwrap();
    drop(project);
    let win = open_sized(cx, &f.root, size(px(MIN_WINDOW.0), px(MIN_WINDOW.1)));
    win.open_item(cx, &f.a);
    win.settle(cx);
    (f, win)
}

#[gpui::test]
fn wide_panels_leave_a_page_between_them_in_a_small_window(cx: &mut TestAppContext) {
    let (_f, win) = crowded(cx);
    let [side, page, details] = ["tree", "tile-area", "inspector"].map(|part| win.bounds_of(cx, part));
    assert!(side.right() <= page.left() && page.right() <= details.left(), "{side:?}, {page:?}, {details:?}");
    assert!(page.size.width >= px(200.0) && details.right() <= px(MIN_WINDOW.0), "{page:?}, {details:?}");
    win.close(cx);
}

#[gpui::test]
fn the_edge_of_a_panel_stays_under_the_pointer_in_a_small_window(cx: &mut TestAppContext) {
    let (_f, win) = crowded(cx);
    // Each edge is pulled out a little, out until the other panel has to give way, and back.
    for (panel, by) in [
        ("tree", 8.0),
        ("tree", 40.0),
        ("tree", -60.0),
        ("inspector", -8.0),
        ("inspector", -90.0),
        ("inspector", 60.0),
    ] {
        let bounds = win.bounds_of(cx, panel);
        // The handle is inside the edge.
        let (edge, held) = match panel {
            "tree" => (bounds.right().as_f32(), -2.0),
            _ => (bounds.left().as_f32(), 2.0),
        };
        let to = edge + by;
        win.drag(cx, edge + held, &[edge + by / 2.0, to]);
        win.settle(cx);
        let [side, page, details] = ["tree", "tile-area", "inspector"].map(|part| win.bounds_of(cx, part));
        let edge = if panel == "tree" { side.right() } else { details.left() };
        assert_eq!(edge, px(to), "the {panel}'s edge, pulled by {by}");
        assert!(page.size.width >= px(200.0) && details.right() <= px(MIN_WINDOW.0), "{page:?}, {details:?}");
    }
    win.close(cx);
}

#[gpui::test]
fn a_click_on_a_tab_opens_its_panel_and_another_closes_it(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let research = win.research(cx);
    win.open_item(cx, &f.a);
    win.show_root(cx, &research);
    win.settle(cx);
    assert_eq!(open_folder(cx, &win), Some(research.clone()));
    assert!(win.editor_focused(cx, 0), "the keys stay in the text");
    win.show_root(cx, &research);
    win.settle(cx);
    assert_eq!(open_folder(cx, &win), None);
    win.click_on(cx, "spine-search");
    win.settle(cx);
    assert_eq!(win.ws.read_with(cx, |ws, _| ws.sidebar()), SidebarTab::Search);
    win.close(cx);
}

#[gpui::test]
fn the_title_opens_the_projects_menu(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let entries = |cx: &mut TestAppContext| win.a11y(cx).matches("\"Project settings\"").count();
    let without = entries(cx);
    win.click_on(cx, "spine-title");
    win.settle(cx);
    assert!(entries(cx) > without);
    win.click_on(cx, "spine-title");
    win.settle(cx);
    assert_eq!(entries(cx), without, "a second click closes it");
    win.click_on(cx, "spine-title");
    win.settle(cx);
    win.choose_from_menu(cx, &["Project settings", "Targets", "Statistics"]);
    win.settle(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.stats_popover().is_some()));
    win.close(cx);
}

#[gpui::test]
fn the_spine_shows_icons_when_asked(cx: &mut TestAppContext) {
    setup(cx);
    let config = tempfile::tempdir().unwrap();
    let (files, _) = AppFiles::load(config.path().join("settings.toml"), config.path().join("keymap.toml"));
    cx.update(|cx| cx.set_global(files));
    let n = novel(cx, None, 990.0);
    let height = |cx: &mut TestAppContext| n.win.bounds_of(cx, tab(&n.folders[0])).size.height;
    let named = height(cx);
    right_click(cx, &n.win, tab(&n.folders[0]));
    // The choice stands at the end of the menu.
    n.win.press(cx, "up enter");
    n.win.settle(cx);
    assert!(cx.update(|cx| cx.global::<EditorConfig>().settings().spine_icons));
    assert!(height(cx) < named, "a tab with an icon is lower than one with a name");
    assert!(n.win.a11y(cx).contains("\"原稿\""), "it still has its name");
    n.win.close(cx);
}

#[gpui::test]
fn an_icon_can_be_a_character(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.focus_tree(cx);
    let icon =
        |cx: &mut TestAppContext| win.project(cx).read_with(cx, |m, _| m.project().item(&f.a).unwrap().icon.clone());
    emit(cx, &win, TreeEvent::PickIcon(vec![f.a.clone()]));
    win.settle(cx);
    assert!(win.shown(cx, "icon-picker"));
    assert!(win.shown(cx, "icon-A"), "the characters of the title are offered");
    win.type_text(cx, "雪");
    win.settle(cx);
    assert!(!win.shown(cx, "icon-picker"));
    assert_eq!(icon(cx).as_deref(), Some("雪"));

    emit(cx, &win, TreeEvent::PickIcon(vec![f.a.clone()]));
    win.settle(cx);
    win.press(cx, "enter");
    win.settle(cx);
    assert!(!win.shown(cx, "icon-picker"), "Enter in the empty field closes it");
    assert_eq!(icon(cx).as_deref(), Some("雪"));
    assert_eq!(win.items(cx), [None], "and opens nothing in the tree under it");

    emit(cx, &win, TreeEvent::PickIcon(vec![f.a.clone()]));
    win.settle(cx);
    win.click_on(cx, "icon-default");
    win.settle(cx);
    assert_eq!(icon(cx), None);
    win.close(cx);
}

#[gpui::test]
fn items_are_dropped_on_a_tab_and_on_the_trash(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (manuscript, research) = (win.manuscript(cx), win.research(cx));
    let from = win.bounds_of(cx, row(&f.a)).center();
    let to = win.bounds_of(cx, tab(&research)).center();
    carry(cx, &win, from, to);
    assert!(!win.shown(cx, "spine-gap"), "an item goes into a folder and not between two");
    assert_eq!(open_folder(cx, &win), Some(research.clone()), "its panel opens under the item");
    let_go(cx, &win, to);
    assert_eq!(parent(cx, &win, &f.a), Some(research.clone()));

    win.show_root(cx, &manuscript);
    win.settle(cx);
    let from = win.bounds_of(cx, row(&f.b)).center();
    let to = win.bounds_of(cx, "spine-trash").center();
    carry(cx, &win, from, to);
    let_go(cx, &win, to);
    assert!(win.project(cx).read_with(cx, |m, _| m.project().in_trash(&f.b)));
    assert_eq!(open_folder(cx, &win), Some(manuscript), "the panel stays where the writer was");
    win.click_on(cx, "spine-trash");
    win.settle(cx);
    assert!(win.shown(cx, row(&f.b)));
    win.close(cx);
}

#[gpui::test]
fn a_row_shows_what_its_item_has(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let status = p.manifest().statuses[0].id.clone();
        p.set_meta(std::slice::from_ref(&f.b), MetaChange::Status(Some(status))).unwrap();
        p.set_meta(std::slice::from_ref(&f.b), MetaChange::IncludeInExport(false)).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.tree(cx).update(cx, |t, cx| t.select_only(&f.b, cx));
    win.settle(cx);
    let marks = |cx: &mut TestAppContext, id: &ItemId| {
        ["tree-open", "tree-status", "tree-left-out", "tree-locked"]
            .map(|mark| win.shown(cx, leak(format!("{mark}-{id}"))))
    };
    assert_eq!(marks(cx, &f.a), [true, false, false, false]);
    assert_eq!(marks(cx, &f.b), [false, true, true, false]);
    win.close(cx);
}

#[gpui::test]
fn a_memo_is_taken_out_from_the_row_of_its_item(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    {
        let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        p.save_plain(&f.a, TextKind::Notes, &format!("{SEPARATOR}鍵は真鍮"));
        p.queue().flush(Duration::from_secs(5)).unwrap();
    }
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.settle(cx);
    let mark = |id: &ItemId| leak(format!("tree-memos-{id}"));
    assert!(win.shown(cx, mark(&f.a)) && !win.shown(cx, mark(&f.b)));
    win.click_on(cx, mark(&f.a));
    win.settle(cx);
    let out = win.ws.read_with(cx, |ws, _| ws.memos_out().iter().map(|o| o.memo.clone()).collect::<Vec<_>>());
    assert_eq!(out, [MemoRef::new(f.a.clone(), 1)], "an empty memo before it keeps its number");
    assert!(win.shown(cx, mark(&f.a)), "the mark stays, as an outline");

    // A text that is written in the panel of details follows at once.
    win.project(cx).update(cx, |m, cx| m.save_plain(&f.b, TextKind::Notes, "潮の時刻", cx));
    win.settle(cx);
    assert!(win.shown(cx, mark(&f.b)));
    win.close(cx);
}

#[gpui::test]
fn the_filter_opens_from_the_heading(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.click_on(cx, "tree-toggle-filter");
    win.settle(cx);
    win.type_text(cx, "B");
    win.settle(cx);
    assert!(win.tree(cx).read_with(cx, |t, _| t.filtering()));
    assert!(win.shown(cx, row(&f.b)) && !win.shown(cx, row(&f.a)));
    win.click_on(cx, "tree-toggle-filter");
    win.settle(cx);
    assert!(!win.tree(cx).read_with(cx, |t, _| t.filtering()), "it closes with its words");
    assert!(win.shown(cx, row(&f.a)));
    win.close(cx);
}

#[gpui::test]
fn a_collection_is_made_in_a_dialog(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "spine-collections");
    win.settle(cx);
    let names = |cx: &mut TestAppContext| {
        win.project(cx).read_with(cx, |m, _| {
            m.project().collections().iter().map(|c| c.name.clone()).collect::<Vec<_>>()
        })
    };
    let begin = |cx: &mut TestAppContext| {
        win.click_on(cx, "col-new");
        win.settle(cx);
        win.choose_from_menu(cx, &["New manual collection"]);
        win.settle(cx);
        assert!(win.shown(cx, "col-editor"));
    };
    let before = names(cx);

    begin(cx);
    win.click_on(cx, "col-edit-save");
    win.settle(cx);
    assert!(win.shown(cx, "col-editor"), "one without a name isn't made");
    let collections = win.ws.read_with(cx, |ws, _| ws.collections().clone());
    let name = collections.read_with(cx, |c, _| c.editor_name_input().unwrap());
    win.focus_input(cx, &name);
    win.type_text(cx, "好きな場面");
    win.press(cx, "enter");
    win.settle(cx);
    assert!(!win.shown(cx, "col-editor"));
    assert_eq!(names(cx).len(), before.len() + 1);
    assert!(names(cx).contains(&"好きな場面".to_string()));

    for leave in ["escape", "col-edit-cancel"] {
        begin(cx);
        win.type_text(cx, "やめる");
        match leave {
            "escape" => win.press(cx, "escape"),
            button => win.click_on(cx, button),
        }
        win.settle(cx);
        assert!(!win.shown(cx, "col-editor"), "{leave} closes it");
        assert_eq!(names(cx).len(), before.len() + 1);
    }
    win.close(cx);
}
