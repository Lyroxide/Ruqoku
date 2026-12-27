use super::details::wide;
use super::*;
use gpui_kit::{ScrollDelta, ScrollEvent};
use ruqoku_core::search::Field;
use ruqoku_ui::actions::{ToggleInspector, ToggleLockPane};
use ruqoku_ui::search::SearchPanel;

fn write_notes(f: &Fixture, id: &ItemId, notes: &str) {
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_plain(id, TextKind::Notes, notes);
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

fn add_scene(f: &Fixture, title: &str, text: &str) -> ItemId {
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let manuscript = p.manifest().manuscript.clone();
    let id = p.create_item(ItemKind::Text, title, Place::LastIn(manuscript)).unwrap();
    p.save_text(&id, notation::read_document(text), Vec::new());
    p.queue().flush(Duration::from_secs(5)).unwrap();
    id
}

fn search_panel(cx: &mut TestAppContext, win: &Win) -> Entity<SearchPanel> {
    win.ws.read_with(cx, |ws, _| ws.search().clone())
}

fn find_next(cx: &mut TestAppContext, win: &Win, pane: usize) {
    win.focus_pane(cx, pane);
    win.press(cx, "f3");
    win.settle(cx);
}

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
    let c = add_scene(&f, "C", "鳥と猫");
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
fn a_locked_scene_stays_when_the_search_goes_on_from_a_memo(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "犬", "犬と鳥");
    write_notes(&f, &f.b, "猫の名前");
    let c = add_scene(&f, "C", "鳥と猫");
    let win = wide(cx, &f);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ToggleLockPane), cx));
    win.settle(cx);
    assert!(win.pane(cx, 0).read_with(cx, |p, _| p.is_locked()));
    look_for(cx, &win, "猫");
    assert!(win.shown(cx, "slip-0"));
    assert_eq!(win.items(cx), [Some(f.a.clone())]);

    find_next(cx, &win, 0);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(c)], "the scene that has it opens beside");
    assert!(win.active(cx) == 1 && win.editor_focused(cx, 1), "and takes the keyboard");
    let beside = win.pane(cx, 1);
    assert_eq!(selected(cx, &beside), ((0, 6), (0, 9)));
    win.close(cx);
}

#[gpui::test]
fn f3_goes_from_a_memo_to_the_next_past_a_text_that_was_not_searched(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "鳥と猫", "犬と鳥");
    write_notes(&f, &f.b, "猫の名前");
    let c = add_scene(&f, "C", "犬");
    write_notes(&f, &c, "猫の餌");
    let win = wide(cx, &f);
    let (pane, search) = (win.pane(cx, 0), search_panel(cx, &win));
    let at = |cx: &mut TestAppContext| search.read_with(cx, |s, _| s.current_item());
    win.press(cx, "ctrl-shift-f");
    win.settle(cx);
    for chip in ["title", "text", "synopsis", "keywords"] {
        win.click_on(cx, Box::leak(format!("search-field-search.field.{chip}").into_boxed_str()));
    }
    look_for(cx, &win, "猫");
    assert_eq!(at(cx), Some(f.b.clone()));

    for next in [&c, &f.b] {
        find_next(cx, &win, 0);
        assert_eq!(at(cx).as_ref(), Some(next));
        assert_eq!(selected(cx, &pane), ((0, 0), (0, 0)), "the caret stays before the word in the text");
    }
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn f3_looks_for_what_the_panel_looks_for_now(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬と猫と犬", "鳥");
    let win = open(cx, &f.root);
    look_for(cx, &win, "猫");
    let (pane, search) = (win.pane(cx, 0), search_panel(cx, &win));
    assert_eq!(selected(cx, &pane), ((0, 0), (0, 3)));
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "犬");
    win.settle(cx);
    find_next(cx, &win, 0);
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 9)), "not the second 猫");

    win.press(cx, "ctrl-f");
    win.type_text(cx, "と");
    win.with(cx, |w, cx| search.update(cx, |s, cx| s.set_query("鳥", w, cx)));
    win.settle(cx);
    let words = pane.read_with(cx, |p, cx| p.find_text(cx));
    assert_eq!(words.as_deref(), Some("と"), "a bar with words of its own keeps them");
    win.close(cx);
}

#[gpui::test]
fn f3_passes_over_a_text_the_panel_looks_in_no_more(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と猫と猫", "犬");
    write_notes(&f, &f.b, "猫の名前");
    let win = wide(cx, &f);
    let note = win.project(cx).update(cx, |m, cx| {
        let research = m.project().manifest().research.clone();
        m.command(cx, |p| p.create_item(ItemKind::Text, "猫", Place::LastIn(research))).unwrap()
    });
    let (pane, search) = (win.pane(cx, 0), search_panel(cx, &win));
    look_for(cx, &win, "猫");
    let first = ((0, 0), (0, 3));
    assert_eq!((win.items(cx), selected(cx, &pane)), (vec![Some(f.a.clone())], first));

    win.click_on(cx, "search-field-search.field.text");
    win.settle(cx);
    find_next(cx, &win, 0);
    assert!(win.shown(cx, "slip-0"), "the memo is next");
    assert_eq!((win.items(cx), selected(cx, &pane)), (vec![Some(f.a.clone())], first), "not the second match here");

    win.click_on(cx, "search-field-search.field.text");
    win.settle(cx);
    find_next(cx, &win, 0);
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 9)), "which counts again with the texts");

    win.click_on(cx, "search-root-0");
    win.settle(cx);
    assert_eq!(search.read_with(cx, |s, _| s.results().len()), 1, "the manuscript is left out");
    find_next(cx, &win, 0);
    assert_eq!(win.items(cx), [Some(note)], "nor is there a match in a folder that isn't searched");
    win.close(cx);
}

#[gpui::test]
fn f3_goes_first_to_what_else_was_found_in_the_scene_shown(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と猫", "犬");
    write_notes(&f, &f.a, "猫の餌");
    write_notes(&f, &f.b, "猫の名前");
    let win = wide(cx, &f);
    let search = search_panel(cx, &win);
    look_for(cx, &win, "猫");
    let next = |cx: &mut TestAppContext| {
        search.update(cx, |s, cx| s.next_item(Some(&f.a), true, cx)).map(|(id, hit)| (id, hit.field))
    };
    assert_eq!(next(cx), Some((f.b.clone(), Field::Notes)), "past the matches in its text is the next item");
    win.click_on(cx, "search-field-search.field.text");
    win.settle(cx);
    assert_eq!(next(cx), Some((f.a.clone(), Field::Notes)), "with the texts left out its own memo comes first");
    assert_eq!(next(cx), Some((f.b.clone(), Field::Notes)));
    win.close(cx);
}

#[gpui::test]
fn f3_passes_over_a_saved_page_the_panel_looks_in_no_more(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let c = add_scene(&f, "下人", "鳥");
    let win = open(cx, &f.root);
    let _web = fake_web(cx);
    let page = win.add_page(cx, PAGE);
    look_for(cx, &win, "下人");
    assert_eq!(win.items(cx), [Some(c.clone())], "found by its title");
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(page)]);
    win.click_on(cx, "search-field-search.field.text");
    win.settle(cx);
    find_next(cx, &win, 0);
    assert_eq!(win.items(cx), [Some(c)], "not the second match in the page");
    win.close(cx);
}

#[gpui::test]
fn f3_in_a_saved_page_looks_for_what_the_panel_looks_for_now(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let _web = fake_web(cx);
    let page = win.add_page(cx, PAGE);
    look_for(cx, &win, "下人");
    assert_eq!(win.items(cx), [Some(page)]);
    let view = win.web_view(cx, 0);
    let matches = |cx: &mut TestAppContext| view.read_with(cx, |v, _| v.matches().map(|(m, i)| (m.len(), i)));
    assert!(matches(cx).is_some_and(|(n, i)| n > 1 && i == Some(0)));
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "蟋蟀");
    win.settle(cx);
    assert_eq!(matches(cx), Some((1, None)), "marked, and the page stays where it is");
    find_next(cx, &win, 0);
    assert_eq!(matches(cx), Some((1, Some(0))));
    win.close(cx);
}

#[gpui::test]
fn a_match_in_the_text_opens_as_text_where_a_board_was_left(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let c = add_scene(&f, "湊", "波と風");
    let win = open(cx, &f.root);
    win.project(cx).update(cx, |m, cx| {
        m.command(cx, |p| p.move_items(std::slice::from_ref(&f.b), Place::LastIn(c.clone()))).unwrap();
    });
    let pane = win.pane(cx, 0);
    let board = |cx: &mut TestAppContext| pane.read_with(cx, |p, _| p.cards().is_some());
    win.open_item(cx, &c);
    win.press(cx, "ctrl-2");
    win.settle(cx);
    assert!(board(cx));

    win.open_item(cx, &f.a);
    look_for(cx, &win, "湊");
    assert!(board(cx), "a title opens the way it was left");

    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-p");
    win.type_text(cx, "風");
    win.settle(cx);
    win.press(cx, "enter");
    win.settle(cx);
    win.press(cx, "enter");
    win.settle(cx);
    assert!(!board(cx));
    assert_eq!(selected(cx, &pane), ((0, 6), (0, 9)));
    win.close(cx);
}

#[gpui::test]
fn how_words_are_looked_for_goes_along_when_the_range_changes(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "a1とA2", "a[12]");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let (pane, search) = (win.pane(cx, 0), search_panel(cx, &win));
    let here = |cx: &mut TestAppContext| find_count(cx, &pane).map(|(_, n)| n);
    let found = |cx: &mut TestAppContext| {
        search.read_with(cx, |s, _| s.results().iter().map(|r| (r.id.clone(), r.hits.len())).collect::<Vec<_>>())
    };
    win.press(cx, "ctrl-f");
    win.click_on(cx, "find-regex-tip");
    let field = pane.read_with(cx, |p, _| p.find_input().cloned()).expect("the bar's field");
    win.focus_input(cx, &field);
    win.type_text(cx, "a[12]");
    win.settle(cx);
    assert_eq!(here(cx), Some(2));

    win.click_on(cx, "find-scope-project");
    win.settle(cx);
    assert_eq!(found(cx), [(f.a.clone(), 2)], "still a pattern, which B's text only spells out");
    win.click_on(cx, "search-case-tip");
    win.settle(cx);
    assert_eq!(found(cx), [(f.a.clone(), 1)]);
    win.click_on(cx, "search-scope-text");
    win.settle(cx);
    assert!(win.shown(cx, "find-bar"));
    assert_eq!(here(cx), Some(1), "and back, with what was switched there");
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

#[gpui::test]
fn the_line_between_two_panes_is_pulled_from_either_side(cx: &mut TestAppContext) {
    for beside in [true, false] {
        let (f, win) = start(cx);
        win.open_item(cx, &f.a);
        let split = if beside { "ruqoku::SplitRight" } else { "ruqoku::SplitDown" };
        win.with(cx, |w, cx| w.dispatch_action(cx.build_action(split, None).unwrap(), cx));
        win.settle(cx);
        assert_eq!((win.panes(cx).len(), win.active(cx)), (2, 1));

        let area = win.bounds_of(cx, "tile-area").center();
        let spot = |along: f32| if beside { point(px(along), area.y) } else { point(area.x, px(along)) };
        let line = |cx: &mut TestAppContext| {
            let second = win.bounds_of(cx, "pane-header");
            (if beside { second.left() } else { second.top() }).as_f32() - 1.0
        };
        let pull = |cx: &mut TestAppContext, from: f32, to: f32| {
            let (button, modifiers) = (MouseButton::Left, Modifiers::default());
            win.with(cx, |w, cx| {
                let position = spot(from);
                let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
                w.dispatch_event(down.to_platform_input(), cx);
                frame(w, cx);
                for along in [(from + to) / 2.0, to] {
                    let moved = MouseMoveEvent { position: spot(along), pressed_button: Some(button), modifiers };
                    w.dispatch_event(moved.to_platform_input(), cx);
                    frame(w, cx);
                }
                let up = MouseUpEvent { button, position: spot(to), modifiers, click_count: 1 };
                w.dispatch_event(up.to_platform_input(), cx);
            });
            win.settle(cx);
        };

        let start = line(cx);
        for from in if beside { [-3.5, 0.5, 8.5] } else { [-3.5, 0.5, 4.5] } {
            pull(cx, start + from, start + 40.0);
            assert!((line(cx) - start - 40.0).abs() <= 1.0, "{split}: pulled from {from}, it is at {}", line(cx));
            assert_eq!(win.active(cx), 1, "{split}: the text beside the line isn't clicked, from {from}");
            let now = line(cx);
            pull(cx, now + 0.5, start);
            assert!((line(cx) - start).abs() <= 1.0, "{split}: and put back");
        }
        let grip = win.bounds_of(cx, "pane-grip");
        assert!(beside || grip.top().as_f32() >= line(cx) + 5.0, "the buttons below the line are clear of it");
        pull(cx, start - 6.0, start + 40.0);
        assert!((line(cx) - start).abs() <= 1.0, "{split}: further off is the text's");
        win.close(cx);
    }
}
