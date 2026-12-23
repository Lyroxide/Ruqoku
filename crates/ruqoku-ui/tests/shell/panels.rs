//! The side panels: what the search found, and the collections.

use super::details::wide;
use super::*;
use gpui_kit::{ScrollDelta, ScrollEvent};
use ruqoku_ui::actions::ToggleInspector;

fn write_notes(f: &Fixture, id: &ItemId, notes: &str) {
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_plain(id, TextKind::Notes, notes);
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

/// Looks for `words` in the project and opens the first of the results.
fn look_for(cx: &mut TestAppContext, win: &Win, words: &str) {
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, words);
    win.settle(cx);
    win.press(cx, "enter");
    win.settle(cx);
}

#[gpui::test]
fn f3_goes_past_a_memo_and_leaves_the_scene_where_it_is(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬と鳥");
    write_notes(&f, &f.b, "猫の名前");
    let c = {
        let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        let manuscript = p.manifest().manuscript.clone();
        let c = p.create_item(ItemKind::Text, "C", Place::LastIn(manuscript)).unwrap();
        p.save_text(&c, notation::read_document("鳥と猫"), Vec::new());
        p.queue().flush(Duration::from_secs(5)).unwrap();
        c
    };
    let win = wide(cx, &f);
    let pane = win.pane(cx, 0);
    look_for(cx, &win, "猫");
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)));

    win.focus_pane(cx, 0);
    win.press(cx, "f3");
    win.settle(cx);
    assert!(win.shown(cx, "slip-0"), "the memo comes onto the page");
    assert_eq!((win.items(cx), win.inspected(cx)), (vec![Some(f.a.clone())], vec![f.a.clone()]));
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)));
    assert!(win.editor_focused(cx, 0));

    win.press(cx, "f3");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(c.clone())], "the search goes on from the memo");
    win.press(cx, "shift-f3");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(c)], "the memo again");
    win.press(cx, "shift-f3");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn a_memo_that_is_found_is_shown_on_its_card_while_that_is_in_sight(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    write_notes(&f, &f.a, "猫の名前");
    let win = wide(cx, &f);
    assert!(win.shown(cx, "memo-0"));
    look_for(cx, &win, "猫");
    assert!(win.shown(cx, "memo-0") && !win.shown(cx, "slip-0"));
    assert!(win.ws.read_with(cx, |ws, _| ws.memos_out().is_empty()));

    win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleInspector), cx));
    win.settle(cx);
    let search = win.ws.read_with(cx, |ws, _| ws.search().clone());
    win.with(cx, |_, cx| search.update(cx, |s, cx| s.step(true, cx)));
    win.settle(cx);
    assert!(win.shown(cx, "slip-0"), "without the details it comes onto the page");
    assert!(!win.shown(cx, "inspector"));
    win.close(cx);
}

/// The collections of a project of its own, with more documents than the panel
/// lists at once and a character, whose portrait is under them.
fn at_the_collections(cx: &mut TestAppContext, width: f32, height: f32) -> (tempfile::TempDir, Win, &'static str) {
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "novel", Template::WebNovel, WritingMode::Vertical, Lang::En).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
    let (manuscript, characters) = (p.manifest().manuscript.clone(), p.roots()[1].clone());
    for n in 0..14 {
        let id = p.create_item(ItemKind::Text, &format!("Scene {n}"), Place::LastIn(manuscript.clone())).unwrap();
        p.save_text(&id, notation::read_document("石段"), Vec::new());
    }
    let person = p.create_item(ItemKind::Text, "Aki", Place::LastIn(characters)).unwrap();
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);
    let win = open_sized(cx, &root, size(px(width), px(height)));
    win.click_on(cx, "spine-collections");
    win.wait(cx, 400);
    win.settle(cx);
    (dir, win, Box::leak(format!("portrait-{person}").into_boxed_str()))
}

#[gpui::test]
fn the_portraits_under_the_collections_can_be_seen_in_a_low_window(cx: &mut TestAppContext) {
    setup(cx);
    let (_dir, win, portrait) = at_the_collections(cx, 1520.0, 990.0);
    let tall = win.bounds_of(cx, "col-members").size.height;
    let floor = win.bounds_of(cx, "tree").bottom();
    assert!(win.bounds_of(cx, portrait).bottom() <= floor, "all of the panel at once");
    win.close(cx);

    let (_dir, win, portrait) = at_the_collections(cx, 960.0, 600.0);
    let low = win.bounds_of(cx, "col-members").size.height;
    assert!(low < tall, "the list gives way: {low:?} of {tall:?}");
    assert!(low > px(100.0), "but not all of its rows: {low:?}");
    let position = win.bounds_of(cx, "project-cover").center();
    win.point_at(cx, position.x.as_f32(), position.y.as_f32());
    for _ in 0..30 {
        win.with(cx, |w, cx| {
            let delta = ScrollDelta::Pixels(point(px(0.0), px(-60.0)));
            w.dispatch_event(ScrollEvent { position, delta, ..Default::default() }.to_platform_input(), cx);
            frame(w, cx);
        });
    }
    let floor = win.bounds_of(cx, "tree").bottom();
    assert!(win.bounds_of(cx, portrait).bottom() <= floor, "and the rest is scrolled to");
    win.close(cx);
}
