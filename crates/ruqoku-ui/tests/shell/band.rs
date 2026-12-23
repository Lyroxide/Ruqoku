//! The band: the ruler, marks, names on it, its key and statistics.

use super::*;
use gpui_kit::VisualTestContext;
use ruqoku_core::settings::BandHeight;
use ruqoku_core::targets::DocumentTarget;

/// The middle of the bars, from the top of a band of the full height.
const BARS: f32 = 62.0;

/// Ten paragraphs of one line each. Two such texts are 90 px long each on the
/// band of a wide window, with 10 px between them.
fn ten_lines() -> String {
    vec!["あ".repeat(30); 10].join("\n")
}

/// A window with room for the whole band.
fn wide(cx: &mut TestAppContext, f: &Fixture) -> Win {
    let win = open_sized(cx, &f.root, size(px(1440.0), px(1000.0)));
    win.settle(cx);
    win
}

/// Two scenes of ten lines, with the first open.
fn two_scenes(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    set_texts(&f, &ten_lines(), &ten_lines());
    let win = wide(cx, &f);
    win.open_item(cx, &f.a);
    win.settle(cx);
    (f, win)
}

/// The point `x` along the strip from the end the book is bound at.
fn along(cx: &mut TestAppContext, win: &Win, x: f32) -> (f32, f32) {
    let (share, strip) = (win.bounds_of(cx, "band-share"), win.bounds_of(cx, "band-strip"));
    let x = if share.left() > strip.left() { strip.right() - px(x) } else { strip.left() + px(x) };
    (x.as_f32(), strip.top().as_f32() + BARS)
}

fn click_along(cx: &mut TestAppContext, win: &Win, x: f32) {
    let (x, y) = along(cx, win, x);
    win.click_at(cx, x, y);
    win.settle(cx);
}

fn drag_along(cx: &mut TestAppContext, win: &Win, from: f32, to: f32) {
    let ((x, y), (end, _)) = (along(cx, win, from), along(cx, win, to));
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    win.with(cx, |w, cx| {
        let position = point(px(x), px(y));
        let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        frame(w, cx);
        let position = point(px(end), px(y));
        let moved = MouseMoveEvent { position, pressed_button: Some(button), modifiers };
        w.dispatch_event(moved.to_platform_input(), cx);
        frame(w, cx);
        w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
        frame(w, cx);
    });
    win.settle(cx);
}

fn of(what: &str, id: &ItemId) -> &'static str {
    Box::leak(format!("{what}-{id}").into_boxed_str())
}

fn set_mode(cx: &mut TestAppContext, win: &Win, mode: WritingMode) {
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).expect("an editor");
    editor.update(cx, |e, cx| e.set_mode(mode, cx));
    win.settle(cx);
}

fn resize(cx: &mut TestAppContext, win: &Win, width: f32, height: f32) {
    VisualTestContext::from_window(win.window, cx).simulate_resize(size(px(width), px(height)));
    win.settle(cx);
}

/// Goes from control to control until the strip has the keys.
fn focus_strip(cx: &mut TestAppContext, win: &Win) {
    for _ in 0..200 {
        win.tab_from_button(cx);
        if strip_focused(cx, win) {
            return;
        }
    }
    panic!("the strip can't be reached by the keyboard");
}

fn strip_focused(cx: &mut TestAppContext, win: &Win) -> bool {
    let tree = win.a11y(cx);
    let Some((_, rest)) = tree.split_once("\"gpui_focus\": \"") else { return false };
    let id = rest.split('"').next().unwrap_or_default();
    let Some((_, node)) = tree.split_once(&format!("\n    \"{id}\": {{")) else { return false };
    let node = node.split("\n    }").next().unwrap_or_default();
    node.contains("\"Place in the manuscript\"")
}

#[gpui::test]
fn the_band_is_as_tall_as_the_window_has_room_for(cx: &mut TestAppContext) {
    use ruqoku_core::workspace::MIN_WINDOW;
    let (_f, win) = two_scenes(cx);
    let tall = |cx: &mut TestAppContext| win.bounds_of(cx, "band").size.height;
    assert_eq!(tall(cx), px(116.0));
    resize(cx, &win, 1440.0, 800.0);
    assert_eq!(tall(cx), px(56.0), "a low window has a thin one");
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.band_height = Some(BandHeight::Low)));
    win.settle(cx);
    assert_eq!(tall(cx), px(88.0), "unless the writer chose");

    for chosen in [BandHeight::Full, BandHeight::Low, BandHeight::Slim] {
        cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.band_height = Some(chosen)));
        resize(cx, &win, MIN_WINDOW.0, MIN_WINDOW.1);
        let [share, strip, readouts] =
            ["band-share", "band-strip", "band-readouts"].map(|part| win.bounds_of(cx, part));
        assert!(share.right() <= strip.left() && strip.right() <= readouts.left(), "{chosen:?} in a small window");
        assert!(readouts.right() <= px(MIN_WINDOW.0) && strip.size.width > px(60.0), "{chosen:?}: {strip:?}");
    }

    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.language = Some(Lang::Ja)));
    set_mode(cx, &win, WritingMode::Vertical);
    let [share, strip, readouts] = ["band-share", "band-strip", "band-readouts"].map(|part| win.bounds_of(cx, part));
    assert!(readouts.left() >= px(0.0) && readouts.right() <= strip.left(), "{readouts:?} beside {strip:?}");
    assert!(strip.right() <= share.left() && share.right() <= px(MIN_WINDOW.0), "{strip:?} beside {share:?}");
    win.close(cx);
}

#[gpui::test]
fn the_strip_has_what_the_readouts_leave_and_keeps_still(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, &format!("　{}", "あ".repeat(30)), "四五");
    let win = wide(cx, &f);
    win.open_item(cx, &f.a);
    for (width, height) in [(1100.0, 700.0), (1440.0, 1000.0)] {
        resize(cx, &win, width, height);
        let strip = win.bounds_of(cx, "band-strip");
        if height < 800.0 {
            let room = win.bounds_of(cx, "band-readouts").size.width;
            assert!(room < px(260.0), "two short lines take {room:?}");
        }
        win.press(cx, "home shift-end");
        win.settle(cx);
        assert_eq!(win.bounds_of(cx, "band-strip"), strip, "beside the length of a selection");
        win.press(cx, "home delete");
        win.settle(cx);
        assert!(win.shown(cx, "status-warnings"), "a paragraph without its indent");
        assert_eq!(win.bounds_of(cx, "band-strip"), strip, "beside a warning");
        win.press(cx, "secondary-z");
        win.settle(cx);
        assert!(!win.shown(cx, "status-warnings"));
    }
    win.close(cx);
}

#[gpui::test]
fn a_click_on_the_band_goes_to_the_line_there(cx: &mut TestAppContext) {
    let (f, win) = two_scenes(cx);
    assert_eq!(win.caret(cx, 0), (0, 0));
    click_along(cx, &win, 49.0);
    assert_eq!(win.caret(cx, 0).0, 5, "the sixth of ten lines");
    assert!(win.editor_focused(cx, 0));

    click_along(cx, &win, 100.0 + 22.0);
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(win.caret(cx, 0).0, 2, "the third line of the other scene");
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn a_drag_on_the_band_looks_and_leaves_the_caret(cx: &mut TestAppContext) {
    let (f, win) = two_scenes(cx);
    drag_along(cx, &win, 5.0, 80.0);
    assert_eq!((win.items(cx), win.caret(cx, 0)), (vec![Some(f.a.clone())], (0, 0)));

    drag_along(cx, &win, 5.0, 140.0);
    assert_eq!(win.items(cx), [Some(f.b.clone())], "a text on no page opens once the drag ends in it");
    win.close(cx);
}

#[gpui::test]
fn the_band_goes_the_way_the_book_does(cx: &mut TestAppContext) {
    let (_f, win) = two_scenes(cx);
    let ends = |cx: &mut TestAppContext| {
        let (share, readouts) = (win.bounds_of(cx, "band-share"), win.bounds_of(cx, "band-readouts"));
        [share.left(), share.right(), readouts.left(), readouts.right()].map(|x| x.as_f32().round())
    };
    let [left, _, _, right] = ends(cx);
    assert_eq!((left, right), (0.0, 1440.0), "bound on the left");
    click_along(cx, &win, 49.0);
    assert_eq!(win.caret(cx, 0).0, 5);

    set_mode(cx, &win, WritingMode::Vertical);
    let [_, right, left, _] = ends(cx);
    assert_eq!((left, right), (0.0, 1440.0), "bound on the right");
    click_along(cx, &win, 22.0);
    assert_eq!(win.caret(cx, 0).0, 2, "the third line from the right");
    win.close(cx);
}

#[gpui::test]
fn the_band_goes_along_with_an_edit_and_its_undo(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Comment, Kind};
    use ruqoku_core::doc::Paragraph;
    use ruqoku_core::edit::InsertMode;
    use ruqoku_core::history::{Selection, StepKind};
    setup(cx);
    let f = fixture();
    set_texts(&f, &ten_lines(), &ten_lines());
    let sixth = Pos::new(5, 0)..Pos::new(5, 9);
    let note = Comment::new(&notation::read_document(&ten_lines()), sixth, Kind::REVISION, String::new());
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_comments(&f.a, &[note]);
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);
    let win = wide(cx, &f);
    win.open_item(cx, &f.a);
    win.settle(cx);
    // The mark of a note stands a little over the bars.
    let noted = |cx: &mut TestAppContext, x: f32| {
        let (x, y) = along(cx, &win, x);
        win.point_at(cx, x, y - 28.0);
        win.settle(cx);
        win.shown(cx, "band-note")
    };
    assert_eq!([noted(cx, 45.0), noted(cx, 135.0)], [true, false], "on the sixth of ten lines");

    let doc = win.doc(cx, 0);
    let mut before = vec![Paragraph::new("い".repeat(30)); 10];
    before.push(Paragraph::default());
    let at = Selection::caret(Pos::default());
    win.with(cx, |_, cx| {
        doc.update(cx, |m, cx| {
            m.edit(cx, |b| b.replace(StepKind::Paste, at.range(), &before, InsertMode::Paste, at));
        })
    });
    win.settle(cx);
    assert_eq!([noted(cx, 45.0), noted(cx, 135.0)], [false, true], "it goes along with its words at once");
    click_along(cx, &win, 139.0);
    assert_eq!(win.caret(cx, 0).0, 15, "the sixteenth of twenty lines");

    win.with(cx, |_, cx| doc.update(cx, |m, cx| m.edit(cx, |b| b.undo())));
    win.settle(cx);
    assert_eq!([noted(cx, 45.0), noted(cx, 135.0)], [true, false], "and back with them");
    click_along(cx, &win, 100.0 + 22.0);
    assert_eq!((win.items(cx), win.caret(cx, 0).0), (vec![Some(f.b.clone())], 2), "the other scene is back as well");
    win.close(cx);
}

#[gpui::test]
fn the_text_under_the_pointer_is_shown_over_the_band(cx: &mut TestAppContext) {
    let (_f, win) = two_scenes(cx);
    // One is open, and the other is read for this.
    for x in [49.0, 149.0] {
        let (x, y) = along(cx, &win, x);
        win.point_at(cx, x, y);
        win.settle(cx);
        let (slip, band) = (win.bounds_of(cx, "band-slip"), win.bounds_of(cx, "band"));
        assert!(slip.bottom() <= band.top(), "{slip:?} covers {band:?}");
        assert!(slip.left() >= px(0.0), "{slip:?} runs out of the window");
        win.point_at(cx, x, 300.0);
        win.settle(cx);
        assert!(!win.shown(cx, "band-slip"), "gone with the pointer");
    }
    win.close(cx);
}

#[gpui::test]
fn what_is_left_to_a_target_is_on_the_band(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, &ten_lines(), "四五");
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.set_meta(std::slice::from_ref(&f.b), MetaChange::Target(DocumentTarget::new(300, None))).unwrap();
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);
    let win = wide(cx, &f);
    win.open_item(cx, &f.a);
    win.settle(cx);
    let (x, y) = along(cx, &win, 160.0);
    win.point_at(cx, x, y);
    win.settle(cx);
    assert!(win.shown(cx, "band-slip"), "how much is left");
    win.click_at(cx, x, y);
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone())], "a click opens the scene, to go on writing");
    win.close(cx);
}

#[gpui::test]
fn the_names_on_the_band_open_what_they_name(cx: &mut TestAppContext) {
    let (f, win) = two_scenes(cx);
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, of("band-scene", &f.b));
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert!(win.editor_focused(cx, 0));

    let position = win.bounds_of(cx, of("band-scene", &f.a)).center();
    win.with(cx, |w, cx| {
        let (button, modifiers) = (MouseButton::Right, Modifiers::default());
        let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
        w.dispatch_event(down.to_platform_input(), cx);
        w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
        frame(w, cx);
    });
    win.settle(cx);
    let menu = win.a11y(cx);
    for entry in ["Open in", "New document", "Rename"] {
        assert!(menu.contains(&format!("\"{entry}\"")), "the tree's menu, with {entry}");
    }
    assert_eq!(win.items(cx), [Some(f.b.clone())], "and nothing opens for it");
    win.press(cx, "escape");
    win.close(cx);
}

#[gpui::test]
fn the_arrows_go_from_scene_to_scene_on_the_band(cx: &mut TestAppContext) {
    let (f, win) = two_scenes(cx);
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    focus_strip(cx, &win);
    for (key, to) in [("right", &f.b), ("left", &f.a), ("end", &f.b), ("home", &f.a), ("down", &f.b), ("up", &f.a)] {
        win.press(cx, key);
        win.settle(cx);
        assert_eq!(win.items(cx), [Some(to.clone())], "{key}");
        assert!(strip_focused(cx, &win), "the keys stay on the band after {key}");
    }
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.editor_focused(cx, 0), "Enter goes on to the text");

    set_mode(cx, &win, WritingMode::Vertical);
    focus_strip(cx, &win);
    win.press(cx, "left");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone())], "the next scene is on the left of a book bound on the right");
    win.press(cx, "escape");
    win.settle(cx);
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn the_key_explains_the_band_and_sets_its_height(cx: &mut TestAppContext) {
    let (_f, win) = two_scenes(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let (files, _) = AppFiles::load(dir.path().join("settings.toml"), dir.path().join("keymap.toml"));
    cx.update(|cx| cx.set_global(files));

    win.click_on(cx, "band-share");
    win.settle(cx);
    let (key, band) = (win.bounds_of(cx, "band-key"), win.bounds_of(cx, "band"));
    assert!(key.bottom() <= band.top() && key.top() >= px(0.0), "{key:?} stands over {band:?}");
    win.click_on(cx, "band-key-height-1");
    win.settle(cx);
    assert_eq!(win.bounds_of(cx, "band").size.height, px(88.0));
    assert!(win.shown(cx, "band-key"), "to be looked at with the band it explains");
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, "band-key"));
    assert!(win.editor_focused(cx, 0), "the keys go back to the text");

    win.click_on(cx, "band-share");
    win.settle(cx);
    win.click_at(cx, 900.0, 300.0);
    win.settle(cx);
    assert!(!win.shown(cx, "band-key"), "a click beside it closes it");
    assert_eq!(win.caret(cx, 0), (0, 0), "and does nothing else");

    win.click_on(cx, "band-share");
    win.settle(cx);
    win.click_on(cx, "band-key-statistics");
    win.settle(cx);
    assert!(!win.shown(cx, "band-key") && win.shown(cx, "stats-popover"));
    win.close(cx);
}

#[gpui::test]
fn statistics_stand_over_the_readouts(cx: &mut TestAppContext) {
    let (_f, win) = two_scenes(cx);
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        set_mode(cx, &win, mode);
        win.click_on(cx, "status-session");
        win.settle(cx);
        let (card, band) = (win.bounds_of(cx, "stats-popover"), win.bounds_of(cx, "band"));
        assert!(card.bottom() <= band.top(), "{mode:?}: {card:?} covers {band:?}");
        match mode {
            WritingMode::Horizontal => assert!(card.right() > px(1420.0), "{card:?}"),
            WritingMode::Vertical => assert!(card.left() < px(20.0), "{card:?}"),
        }
        let (x, y) = along(cx, &win, 49.0);
        win.point_at(cx, x, y);
        win.settle(cx);
        assert!(!win.shown(cx, "band-slip"), "{mode:?}: the pointer is for what stands over the band");
        win.click_at(cx, 720.0, 300.0);
        win.settle(cx);
        assert!(!win.shown(cx, "stats-popover"), "{mode:?}: a click beside it closes it");
    }
    win.close(cx);
}

#[gpui::test]
fn a_thin_band_says_what_the_pane_has_to_say_in_place_of_the_manuscript(cx: &mut TestAppContext) {
    use std::num::NonZeroUsize;
    let (_f, win) = two_scenes(cx);
    let rows = |cx: &mut TestAppContext| {
        ["status-session", "status-set-target", "status-manuscript", "band-pane"].map(|row| win.shown(cx, row))
    };
    assert_eq!(rows(cx), [true, true, false, true]);
    let project = win.project(cx);
    project.update(cx, |p, cx| p.update_targets(cx, |t| t.manuscript = NonZeroUsize::new(1000)));
    win.settle(cx);
    assert_eq!(rows(cx), [true, false, true, true], "the target stands where the way to set one was");

    resize(cx, &win, 1440.0, 800.0);
    assert_eq!(rows(cx), [false, false, true, false]);
    win.press(cx, "home shift-right");
    win.settle(cx);
    assert_eq!(rows(cx), [false, false, false, true], "a selection is news");
    win.press(cx, "right");
    win.settle(cx);
    assert_eq!(rows(cx), [false, false, true, false]);
    win.close(cx);
}

/// Three uses of 東京 in two scenes, and the window with the first open.
fn named_thrice(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    set_texts(&f, &format!("東京から先生が来た。\n{}\n東京へ帰る。", ten_lines()), "四五\n東京。");
    name_pages(&f, &["東京"]);
    let win = wide(cx, &f);
    win.open_item(cx, &f.a);
    win.settle(cx);
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    (f, win)
}

#[gpui::test]
fn a_name_kept_on_the_band_is_gone_through_use_by_use(cx: &mut TestAppContext) {
    let (f, win) = named_thrice(cx);
    win.press(cx, "end");
    win.point_on(cx, "東京");
    win.wait(cx, 600);
    win.click_on(cx, "name-card-trace-0");
    win.settle(cx);
    assert!(!win.shown(cx, "name-card"));
    assert!(win.shown(cx, "band-trace"));
    assert!(win.a11y(cx).contains("東京: 3 uses in 2 scenes"));

    let (first, second, third) = ((&f.a, (0, 0)), (&f.a, (11, 0)), (&f.b, (1, 0)));
    let ways = [("band-next-use", [second, third, first]), ("band-previous-use", [third, second, first])];
    for (way, places) in ways {
        for (doc, at) in places {
            win.click_on(cx, way);
            win.settle(cx);
            assert_eq!((win.items(cx), win.caret(cx, 0)), (vec![Some(doc.clone())], at), "{way}");
            assert!(win.a11y(cx).contains(" of 3, in 2 scenes"), "which one it is");
        }
    }

    win.focus_pane(cx, 0);
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, "band-trace"), "Escape ends it");

    win.press(cx, "home right ctrl-i");
    win.click_on(cx, "name-card-trace-0");
    win.settle(cx);
    win.click_on(cx, "band-trace-end");
    win.settle(cx);
    assert!(!win.shown(cx, "band-trace"), "and so does its button");
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn holding_the_modifier_over_a_name_shows_its_uses(cx: &mut TestAppContext) {
    let (_f, win) = named_thrice(cx);
    win.point_on(cx, "東京");
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    VisualTestContext::from_window(win.window, cx).simulate_modifiers_change(secondary);
    win.wait(cx, 200);
    win.settle(cx);
    assert!(win.shown(cx, "band-trace"));
    assert!(!win.shown(cx, "band-next-use"), "there is no hand free to click with");
    VisualTestContext::from_window(win.window, cx).simulate_modifiers_change(Modifiers::default());
    win.settle(cx);
    assert!(!win.shown(cx, "band-trace"));
    win.close(cx);
}

#[gpui::test]
fn a_revision_note_on_the_band_leads_to_its_words(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    plant(&f);
    let win = wide(cx, &f);
    win.open_item(cx, &f.b);
    win.settle(cx);
    let strip = win.bounds_of(cx, "band-strip");
    let (x, y) = (strip.left().as_f32() + 1.0, strip.top().as_f32() + 34.0);
    win.point_at(cx, x, y);
    win.settle(cx);
    assert!(win.shown(cx, "band-note"), "what it is about");
    assert!(!win.shown(cx, "band-slip"));
    win.click_at(cx, x, y);
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    win.close(cx);
}
