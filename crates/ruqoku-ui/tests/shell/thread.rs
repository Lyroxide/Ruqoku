//! Following one thread of foreshadowing.

use super::details::{carry, hold, let_go, same, set_mode, wide, write_memo};
use super::*;
use gpui_kit::VisualTestContext;
use ruqoku_core::comments::{Comment, Kind, Target, sort_comments};
use ruqoku_ui::actions::FollowForeshadowing;

/// The first scene open, with the caret in the words that plant the thread.
fn at_the_planting(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    plant(&f);
    let win = open_at_the_planting(cx, &f, 1280.0);
    (f, win)
}

fn open_at_the_planting(cx: &mut TestAppContext, f: &Fixture, width: f32) -> Win {
    let win = open_sized(cx, &f.root, size(px(width), px(820.0)));
    win.open_item(cx, &f.a);
    win.settle(cx);
    put_caret(cx, &win, &f.a, phrase(PLANTED_IN_A, "鍵を").start);
    win
}

/// Plants another thread in the first scene, which nothing pays off.
fn plant_another(f: &Fixture, words: &str, body: &str) {
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let doc = notation::read_document(PLANTED_IN_A);
    let mut notes = p.comments_file(&f.a).read().unwrap();
    notes.push(Comment::new(&doc, phrase(PLANTED_IN_A, words), Kind::FORESHADOWING, body.into()));
    sort_comments(&mut notes);
    p.save_comments(&f.a, &notes);
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

fn put_caret(cx: &mut TestAppContext, win: &Win, id: &ItemId, at: Pos) {
    win.pane(cx, 0).update(cx, |p, cx| p.jump_to(id, at, cx));
    win.settle(cx);
}

fn follow(cx: &mut TestAppContext, win: &Win) {
    win.with(cx, |w, cx| w.dispatch_action(Box::new(FollowForeshadowing), cx));
    win.settle(cx);
}

/// Follows the thread at the caret, which has to be there.
fn followed(cx: &mut TestAppContext, win: &Win) {
    follow(cx, win);
    assert!(win.shown(cx, "thread"), "the thread at the caret");
}

fn press(cx: &mut TestAppContext, win: &Win, keys: &str) {
    win.press(cx, keys);
    win.settle(cx);
}

fn click(cx: &mut TestAppContext, win: &Win, selector: &'static str) {
    win.click_on(cx, selector);
    win.settle(cx);
}

/// Asserts that the view is gone and `words` of `id` are selected in the first
/// pane, which has the keys.
fn went_to(cx: &mut TestAppContext, win: &Win, id: &ItemId, text: &str, words: &str) {
    assert!(!win.shown(cx, "thread"), "the view closes on the way to {words}");
    assert_eq!(win.items(cx), [Some(id.clone())]);
    let (pane, at) = (win.pane(cx, 0), phrase(text, words));
    assert_eq!(selected(cx, &pane), ((0, at.start.off), (0, at.end.off)), "at {words}");
    assert!(win.editor_focused(cx, 0));
}

#[gpui::test]
fn the_thread_at_the_caret_is_shown_in_place_of_the_panes(cx: &mut TestAppContext) {
    let (f, win) = at_the_planting(cx);
    press(cx, &win, "ctrl-\\");
    let before = |cx: &mut TestAppContext| (win.items(cx), win.active(cx), win.caret(cx, 0), win.caret(cx, 1));
    let was = before(cx);
    assert_eq!((was.0.len(), was.1), (2, 1));

    for way in ["escape", "the button", "the command again"] {
        followed(cx, &win);
        for part in ["thread-bar", "thread-planted", "thread-payoff", "thread-payoffs"] {
            assert!(win.shown(cx, part), "{part}");
        }
        assert!(!win.shown(cx, "thread-open"));
        assert!(!win.editor_focused(cx, 1), "the keys are in the view");
        match way {
            "escape" => press(cx, &win, "escape"),
            "the button" => click(cx, &win, "thread-back"),
            _ => follow(cx, &win),
        }
        assert!(!win.shown(cx, "thread"), "{way} closes it");
        assert_eq!(before(cx), was, "{way}: the panes are as they were");
        assert!(win.editor_focused(cx, 1), "{way}: and the keys are where they were");
    }
    assert_eq!(was.0, [Some(f.a.clone()), Some(f.a.clone())]);
    win.close(cx);
}

#[gpui::test]
fn without_foreshadowing_at_the_caret_the_command_says_so(cx: &mut TestAppContext) {
    let (f, win) = at_the_planting(cx);
    // There is a note at the first of these, about something else.
    for words in ["夕暮れ", "拾った"] {
        put_caret(cx, &win, &f.a, phrase(PLANTED_IN_A, words).start);
        follow(cx, &win);
        assert!(!win.shown(cx, "thread"), "nothing is planted at {words}");
        assert!(win.notice_texts(cx).contains(&Lang::En.t("thread.none_here")));
        assert!(win.editor_focused(cx, 0));
    }
    win.close(cx);
}

#[gpui::test]
fn each_end_leads_to_its_passage(cx: &mut TestAppContext) {
    let (f, win) = at_the_planting(cx);
    followed(cx, &win);
    click(cx, &win, "thread-go-payoff");
    went_to(cx, &win, &f.b, PAID_OFF_IN_B, "鍵を回す");

    followed(cx, &win);
    press(cx, &win, "enter");
    went_to(cx, &win, &f.a, PLANTED_IN_A, "古い鍵");

    followed(cx, &win);
    press(cx, &win, "f6");
    press(cx, &win, "enter");
    went_to(cx, &win, &f.b, PAID_OFF_IN_B, "鍵を回す");
    win.close(cx);
}

#[gpui::test]
fn one_of_several_payoffs_is_chosen(cx: &mut TestAppContext) {
    let (f, win) = at_the_planting(cx);
    followed(cx, &win);
    click(cx, &win, "thread-payoffs-1");
    assert!(win.shown(cx, "thread"));
    click(cx, &win, "thread-go-payoff");
    went_to(cx, &win, &f.b, PAID_OFF_IN_B, "扉");
    win.close(cx);
}

#[gpui::test]
fn the_threads_are_gone_through_in_the_order_of_the_book(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    plant(&f);
    // Its words come up once more, in the other scene.
    plant_another(&f, "鍵", "どこの鍵か");
    let win = open_at_the_planting(cx, &f, 1280.0);
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    followed(cx, &win);
    assert!(win.a11y(cx).contains("\"1 / 2\""));
    let second = |cx: &mut TestAppContext| {
        let tree = win.a11y(cx);
        assert_ne!(tree.contains("\"1 / 2\""), tree.contains("\"2 / 2\""));
        let named = tree.contains("\"Foreshadowing　どこの鍵か\"");
        assert_eq!(named, tree.contains("\"2 / 2\""), "the bar says which it is");
        tree.contains("\"2 / 2\"")
    };
    for (way, to_second) in [("f7", true), ("f7", false), ("shift-f7", true), ("shift-f7", false)] {
        press(cx, &win, way);
        assert_eq!(second(cx), to_second, "{way}");
        assert_eq!(win.shown(cx, "thread-open"), to_second, "nothing pays the second off");
        assert_eq!(win.shown(cx, "thread-go-payoff"), !to_second);
    }
    click(cx, &win, "thread-next");
    assert!(second(cx));
    click(cx, &win, "thread-prev");
    assert!(!second(cx));

    press(cx, &win, "f7");
    assert!(!win.shown(cx, "thread-hit-1"), "what comes before it is not offered");
    click(cx, &win, "thread-hit-0");
    went_to(cx, &win, &f.b, PAID_OFF_IN_B, "鍵");
    win.close(cx);
}

#[gpui::test]
fn a_memo_makes_way_for_a_passage_and_is_back_in_its_place_afterwards(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    plant(&f);
    let win = wide(cx, &f);
    set_mode(cx, &win, WritingMode::Vertical);
    write_memo(cx, &win, "石段は百十八段");
    put_caret(cx, &win, &f.a, phrase(PLANTED_IN_A, "鍵を").start);
    followed(cx, &win);
    let page = win.bounds_of(cx, "thread-payoff");
    press(cx, &win, "escape");

    // Put where the first line of that page will begin, which pays it off.
    win.ws(cx, |ws, w, cx| ws.show_memo(f.a.clone(), 0, w, cx));
    win.settle(cx);
    let slip = win.bounds_of(cx, "slip-0");
    let from = hold(cx, &win, "memo-strip-0");
    let to = point(page.right() - slip.size.width, page.top() + px(60.0)) + (from - slip.origin);
    carry(cx, &win, from, to);
    let_go(cx, &win, to);
    let place = win.bounds_of(cx, "slip-0");

    followed(cx, &win);
    let there = win.bounds_of(cx, "slip-0");
    assert!(there.top() > place.top() + px(100.0), "it goes down the line, off the words: {place:?} {there:?}");
    assert!(there.left() >= page.left() && there.right() <= page.right() + px(1.0), "{there:?} in {page:?}");
    press(cx, &win, "escape");
    assert!(same(win.bounds_of(cx, "slip-0"), place), "the writer's place for it is kept");
    win.close(cx);
}

#[gpui::test]
fn how_to_pay_a_thread_off_is_said_in_the_text(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    plant(&f);
    plant_another(&f, "拾った", "誰かが見ている");
    let win = open_at_the_planting(cx, &f, 1280.0);
    put_caret(cx, &win, &f.a, phrase(PLANTED_IN_A, "った").start);
    followed(cx, &win);
    assert!(win.shown(cx, "thread-open") && !win.shown(cx, "thread-hit-0"));
    click(cx, &win, "thread-choose");
    assert!(!win.shown(cx, "thread"));
    assert!(win.editor_focused(cx, 0));
    assert!(win.notice_texts(cx).iter().any(|t| t.contains("Link to…")));
    win.close(cx);
}

#[gpui::test]
fn a_thread_closes_with_its_note(cx: &mut TestAppContext) {
    let (_f, win) = at_the_planting(cx);
    let doc = win.doc(cx, 0);
    let planted = doc.read_with(cx, |m, _| m.comments().iter().find(|c| c.quote == "古い鍵").cloned());
    let planted = planted.expect("the note").id;
    followed(cx, &win);
    win.with(cx, |_, cx| doc.update(cx, |m, cx| m.remove_comment(&planted, cx)));
    win.settle(cx);
    assert!(!win.shown(cx, "thread"));
    assert!(win.editor_focused(cx, 0), "and the text has the keys");
    win.close(cx);
}

#[gpui::test]
fn a_thread_keeps_up_with_the_trash(cx: &mut TestAppContext) {
    let (f, win) = at_the_planting(cx);
    let project = win.project(cx);
    let trash = |cx: &mut TestAppContext, id: &ItemId| {
        project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(std::slice::from_ref(id))).unwrap());
        win.wait(cx, 600);
        win.settle(cx);
    };
    followed(cx, &win);
    trash(cx, &f.b);
    assert!(win.shown(cx, "thread-open"), "nothing outside the trash pays it off");
    project.update(cx, |m, cx| m.command(cx, |p| p.restore_from_trash(&f.b)).unwrap());
    win.wait(cx, 600);
    win.settle(cx);
    assert!(win.shown(cx, "thread-go-payoff") && !win.shown(cx, "thread-open"));

    click(cx, &win, "thread-go-payoff");
    followed(cx, &win);
    trash(cx, &f.a);
    assert!(!win.shown(cx, "thread"), "it goes with the text it is planted in");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.close(cx);
}

#[gpui::test]
fn a_passage_deleted_is_said_to_be(cx: &mut TestAppContext) {
    let (f, win) = at_the_planting(cx);
    let doc = win.doc(cx, 0);
    let words = phrase(PLANTED_IN_A, "古い鍵");
    win.pane(cx, 0).update(cx, |p, cx| p.select_in(&f.a, words, cx));
    win.settle(cx);
    press(cx, &win, "delete");
    win.wait(cx, 600);
    assert_eq!(text(cx, &doc), "夕暮れにを拾った。");
    followed(cx, &win);
    assert!(win.shown(cx, "thread-planted-gone"));
    assert!(win.shown(cx, "thread-go-payoff") && !win.shown(cx, "thread-payoff-gone"));

    // As another window of the project would.
    win.with(cx, |_, cx| doc.update(cx, |m, cx| m.edit(cx, |b| b.undo())));
    win.settle(cx);
    assert_eq!(text(cx, &doc), PLANTED_IN_A);
    assert!(win.shown(cx, "thread") && !win.shown(cx, "thread-planted-gone"), "it is back with its words");
    win.with(cx, |_, cx| doc.update(cx, |m, cx| m.edit(cx, |b| b.redo())));
    win.settle(cx);
    assert!(win.shown(cx, "thread-planted-gone"));
    press(cx, &win, "escape");
    assert!(!win.shown(cx, "thread") && win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn going_anywhere_else_closes_the_thread(cx: &mut TestAppContext) {
    let (f, win) = at_the_planting(cx);
    let key = phrase(PLANTED_IN_A, "鍵を").start;
    let closed = |cx: &mut TestAppContext, way: &str| {
        win.settle(cx);
        assert!(!win.shown(cx, "thread"), "{way} closes it");
    };

    followed(cx, &win);
    emit(cx, &win, TreeEvent::Open { item: f.a.clone(), focus: true });
    closed(cx, "opening the text that is open");
    assert!(win.editor_focused(cx, 0));

    followed(cx, &win);
    win.focus_pane(cx, 0);
    closed(cx, "going back to the text");

    followed(cx, &win);
    win.press(cx, "secondary-f");
    closed(cx, "looking for words");
    assert!(win.pane(cx, 0).read_with(cx, |p, _| p.find_open()), "in the text of the pane");
    press(cx, &win, "escape");

    put_caret(cx, &win, &f.a, key);
    win.focus_pane(cx, 0);
    followed(cx, &win);
    win.open_item(cx, &f.b);
    closed(cx, "opening another text");
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert!(win.editor_focused(cx, 0));

    put_caret(cx, &win, &f.b, phrase(PAID_OFF_IN_B, "回す").start);
    followed(cx, &win);
    win.press(cx, "alt-left");
    closed(cx, "going back");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}

/// Where the ends stand: whether the planting is over the payoff, to its left
/// or to its right.
fn standing(cx: &mut TestAppContext, win: &Win) -> &'static str {
    let (planted, payoff) = (win.bounds_of(cx, "thread-planted"), win.bounds_of(cx, "thread-payoff"));
    if planted.bottom() <= payoff.top() {
        "over"
    } else if planted.right() <= payoff.left() {
        "left"
    } else if payoff.right() <= planted.left() {
        "right"
    } else {
        "one on the other"
    }
}

#[gpui::test]
fn the_ends_stand_as_the_text_runs(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    plant(&f);
    for (width, horizontal) in [(1280.0, "over"), (1900.0, "left")] {
        let win = open_at_the_planting(cx, &f, width);
        followed(cx, &win);
        assert_eq!(standing(cx, &win), horizontal, "in a window of {width}");
        for (mode, stands) in [(WritingMode::Vertical, "right"), (WritingMode::Horizontal, horizontal)] {
            win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
            win.settle(cx);
            assert!(win.shown(cx, "thread"), "the view turns with the text");
            assert_eq!(standing(cx, &win), stands, "{mode:?} in a window of {width}");
            assert_eq!(win.pane(cx, 0).read_with(cx, |p, cx| p.mode(cx)), Some(mode));
        }
        win.close(cx);
    }
}

#[gpui::test]
fn a_thread_is_named_for_assistive_technology(cx: &mut TestAppContext) {
    let (_f, win) = at_the_planting(cx);
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    followed(cx, &win);
    let tree = win.a11y(cx);
    // The buttons also say their shortcuts.
    let said = ["\"Foreshadowing　地下室の鍵\"", "\"Planted here\"", "\"Paid off here\"", "\"Paid off in 2 places\""];
    let ways = ["\"Previous foreshadowing", "\"1 / 1\"", "\"Next foreshadowing", "\"Back to where you were\""];
    for said in said.into_iter().chain(ways).chain(["\"Go to this passage\""]) {
        assert!(tree.contains(said), "{said}");
    }
    win.close(cx);
}

#[gpui::test]
fn an_arc_on_the_band_opens_its_thread(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    // Two scenes of ten lines, 90 px long each on the band of a wide window.
    let ten_lines = vec!["あ".repeat(30); 10].join("\n");
    set_texts(&f, &ten_lines, &ten_lines);
    let doc = notation::read_document(&ten_lines);
    let words = |para: usize| Pos::new(para, 0)..Pos::new(para, "ああ".len());
    let planted = Comment::new(&doc, words(2), Kind::FORESHADOWING, "地下室の鍵".into());
    let link = Kind::Link(Target::Note { doc: f.a.clone(), note: planted.id.clone() });
    let payoff = Comment::new(&doc, words(5), link, String::new());
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_comments(&f.a, &[planted]);
    p.save_comments(&f.b, &[payoff]);
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);

    let win = open_sized(cx, &f.root, size(px(1440.0), px(1000.0)));
    win.open_item(cx, &f.a);
    win.settle(cx);
    let strip = win.bounds_of(cx, "band-strip");
    let click_along = |cx: &mut TestAppContext, along: f32, down: f32| {
        win.click_at(cx, strip.left().as_f32() + along, strip.top().as_f32() + down);
        win.settle(cx);
    };
    // The ends stand over the third line of the one and the sixth of the other.
    click_along(cx, 22.0, 36.0);
    assert!(win.shown(cx, "thread"));
    assert_eq!((win.items(cx), win.caret(cx, 0)), (vec![Some(f.a.clone())], (0, 0)), "the panes stay as they are");
    click_along(cx, 149.0, 36.0);
    assert!(!win.shown(cx, "thread"), "the arc of the thread shown closes it");
    assert_eq!((win.items(cx), win.caret(cx, 0)), (vec![Some(f.a.clone())], (0, 0)));

    click_along(cx, 149.0, 36.0);
    assert!(win.shown(cx, "thread"));
    click_along(cx, 49.0, 62.0);
    assert!(!win.shown(cx, "thread"), "a line on the band is somewhere else");
    assert_eq!(win.caret(cx, 0).0, 5);
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}
