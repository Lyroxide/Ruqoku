use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{Capslock, ModifiersChangedEvent, VisualTestContext};

use ruqoku_core::comments::{Kind, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::search::{Matcher, Query};
use ruqoku_core::settings::HeadMargin;
use ruqoku_core::theme::{BuiltIn, Color, Colors};
use ruqoku_editor::colors::hsla;
use ruqoku_editor::{FindQuery, HeadMode, NameLine};

use super::*;

fn painted(ed: &Ed, cx: &mut TestAppContext, mode: WritingMode, color: fn(&Colors) -> Color) -> Vec<LineBox> {
    let mut found: Vec<LineBox> = ed.with(cx, |w, cx| {
        frame(w, cx);
        let k = w.scale_factor();
        let color = hsla(color(cx.global::<EditorConfig>().colors()));
        w.painted_quads()
            .iter()
            .filter(|q| q.background.as_solid() == Some(color))
            .map(|q| {
                let (left, top) = (q.bounds.origin.x.0 / k, q.bounds.origin.y.0 / k);
                let (width, height) = (q.bounds.size.width.0 / k, q.bounds.size.height.0 / k);
                LineBox::new(mode, (left, top, left + width, top + height))
            })
            .collect()
    });
    found.sort_by(|a, b| (a.b0, a.i0).partial_cmp(&(b.b0, b.i0)).unwrap());
    found
}

fn text_box(ed: &Ed, cx: &mut TestAppContext, mode: WritingMode) -> LineBox {
    let b = ed.page(cx).text;
    LineBox::new(mode, (b.left().as_f32(), b.top().as_f32(), b.right().as_f32(), b.bottom().as_f32()))
}

fn whole(v: f32) -> bool {
    (v - v.round()).abs() < 0.01
}

fn wait(cx: &mut TestAppContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    cx.run_until_parked();
}

fn rest(ed: &Ed, cx: &mut TestAppContext) {
    for millis in [150, 250] {
        wait(cx, millis);
        ed.with(cx, frame);
    }
}

fn numbered(cx: &mut TestAppContext, lines: usize) -> Entity<DocModel> {
    let body: Vec<String> = (0..lines).map(|i| format!("{i:03}行目")).collect();
    model(cx, &body.join("\n"), plain_assists())
}

fn without_notes(cx: &mut TestAppContext) {
    settings(cx, |s| {
        let notes = &mut s.head_notes;
        (notes.revisions, notes.foreshadowing, notes.links) = (false, false, false);
    });
}

fn at(para: usize, off: usize) -> DocPos {
    DocPos::new(0, Pos::new(para, off))
}

fn paras_in_view(ed: &Ed, cx: &mut TestAppContext) -> std::ops::RangeInclusive<usize> {
    let (first, last) = ed.view.read_with(cx, |v, _| v.visible_text()).expect("a painted page");
    first.pos.para..=last.pos.para
}

fn sees_the_caret(ed: &Ed, cx: &mut TestAppContext) -> bool {
    ed.page(cx).caret.is_some()
}

#[gpui::test]
fn a_ruled_line_is_halfway_between_two_lines_of_text(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一\n二\n三\n四", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        for zoom in [1.0, 1.1, 0.9, 1.6] {
            ed.view.update(cx, |v, cx| v.set_zoom(zoom, cx));
            ed.with(cx, frame);
            assert!(whole(ed.page(cx).pitch), "{mode:?} at {zoom}");
            for para in 0..3 {
                let (above, below) = (ed.caret_box(cx, mode, para, 0), ed.caret_box(cx, mode, para + 1, 0));
                let rules = painted(&ed, cx, mode, |c| c.rule);
                let between: Vec<&LineBox> = rules.iter().filter(|r| r.b0 > above.b1 && r.b1 < below.b0).collect();
                let [rule] = between[..] else { panic!("{mode:?} at {zoom}: one line, not {between:?}") };
                let (before, after) = (rule.b0 - above.b1, below.b0 - rule.b1);
                assert!((before - after).abs() < 0.01, "{mode:?} at {zoom}: {before} before it, {after} after");
            }
        }
    }
}

#[gpui::test]
fn the_page_is_ruled_to_its_end_between_the_lines_of_its_frame(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一行だけ", plain_assists());
    for mode in MODES {
        settings(cx, |s| s.ruled_lines = true);
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let (text, pitch) = (text_box(&ed, cx, mode), ed.page(cx).pitch);
        let rules = painted(&ed, cx, mode, |c| c.rule);
        assert_eq!(rules.len() as f32, (text.b1 - text.b0) / pitch - 2.0, "{mode:?}: the empty page is ruled too");
        assert!(rules.windows(2).all(|w| near(w[1].b0 - w[0].b0, pitch)), "{mode:?}: {rules:?}");
        let edges = painted(&ed, cx, mode, |c| c.edge);
        let [start, end] = edges[..] else { panic!("{mode:?}: a line at each end of the lines, not {edges:?}") };
        assert!(near(text.i0 - start.i1, 9.0) && near(end.i0 - text.i1, 9.0), "{mode:?}: {start:?} {end:?} {text:?}");
        for edge in [start, end] {
            assert!(near(edge.b0, text.b0 + pitch) && near(edge.b1, rules[rules.len() - 1].b1), "{mode:?}: {edge:?}");
        }
        assert!(rules.iter().all(|r| near(r.i0, start.i1) && near(r.i1, end.i0)), "{mode:?}: from one to the other");

        settings(cx, |s| s.ruled_lines = false);
        assert!(painted(&ed, cx, mode, |c| c.rule).is_empty());
        assert_eq!(painted(&ed, cx, mode, |c| c.edge).len(), 2, "{mode:?}: the frame stays");
    }
}

#[gpui::test]
fn a_ruled_line_breaks_off_beside_a_reading_it_would_touch(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前\n｜漢字《かんじ》の話", plain_assists());
    for (spacing, pieces) in [(2.2, 1), (2.0, 2), (1.7, 2)] {
        settings(cx, |s| {
            for mode in MODES {
                s.appearance_mut(mode).line_spacing = spacing;
            }
        });
        for mode in MODES {
            let ed = open(cx, std::slice::from_ref(&m), mode);
            let (above, below) = (ed.caret_box(cx, mode, 0, 0), ed.caret_box(cx, mode, 1, 0));
            let rules = painted(&ed, cx, mode, |c| c.rule);
            let between: Vec<&LineBox> = rules.iter().filter(|r| r.b0 > above.b1 && r.b1 < below.b0).collect();
            assert_eq!(between.len(), pieces, "{mode:?} at {spacing}: {between:?}");
            if let [before, after] = between[..] {
                let reading = 1.5 * (below.i1 - below.i0);
                assert!(after.i0 - before.i1 >= reading, "{mode:?} at {spacing}: clear of the reading: {between:?}");
            }
        }
    }
}

#[gpui::test]
fn a_title_takes_two_lines_and_an_empty_one_and_no_rule_runs_through_it(cx: &mut TestAppContext) {
    setup(cx);
    let (plain, titled) = (model(cx, "本文", plain_assists()), titled(cx, "題名", "本文"));
    for mode in MODES {
        let (without, with) = (open(cx, &[plain.clone()], mode), open(cx, &[titled.clone()], mode));
        let pitch = with.page(cx).pitch;
        let further = with.caret_box(cx, mode, 0, 0).b0 - without.caret_box(cx, mode, 0, 0).b0;
        assert!(near(further, 3.0 * pitch), "{mode:?}: the text is {further} further on");
        let text = text_box(&with, cx, mode);
        let rules = painted(&with, cx, mode, |c| c.rule);
        let numbers: Vec<i64> = rules.iter().map(|r| ((r.b1 - text.b0) / pitch).round() as i64 - 1).collect();
        let lines = ((text.b1 - text.b0) / pitch).round() as i64;
        assert_eq!(numbers, (2..=lines - 2).collect::<Vec<_>>(), "{mode:?}: none after the title's first line");
    }
}

#[gpui::test]
fn the_page_rests_on_whole_lines(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        for (width, height) in [SIZE, (700.0, 455.0), (913.0, 640.0)] {
            cx.simulate_window_resize(ed.window, size(px(width), px(height)));
            ed.with(cx, frame);
            ed.wheel(cx, 517.0);
            rest(&ed, cx);
            let (page, text) = (ed.page(cx), text_box(&ed, cx, mode));
            assert!(ed.scroll(cx) > 400.0 && whole(ed.scroll(cx) / page.pitch), "{mode:?}: {}", ed.scroll(cx));
            assert!(whole((text.b1 - text.b0) / page.pitch), "{mode:?} at {width}×{height}: {text:?}");
            let first = if mode == WritingMode::Vertical { -page.first_line } else { page.first_line };
            assert!(near(first, text.b0), "{mode:?} at {width}×{height}: {page:?}");
            ed.press(cx, "ctrl-end");
            assert!(whole(ed.scroll(cx) / page.pitch), "{mode:?}: at the end");
            ed.press(cx, "ctrl-home");
        }
    }
}

fn blank_ends(ed: &Ed, cx: &mut TestAppContext, mode: WritingMode, (width, height): (f32, f32)) -> (f32, f32) {
    let text = text_box(ed, cx, mode);
    match mode {
        WritingMode::Horizontal => (text.b0, height - text.b1),
        WritingMode::Vertical => (text.b0 + width, -text.b1),
    }
}

#[gpui::test]
fn focus_mode_rests_on_whole_lines_too(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    for mode in MODES {
        for typewriter in [false, true] {
            let ed = open(cx, std::slice::from_ref(&m), mode);
            look(cx, &ed, |p| p.typewriter = typewriter);
            for view in [SIZE, (700.0, 455.0), (913.0, 641.0), (1280.0, 720.0)] {
                let what = format!("{mode:?} at {view:?}, typewriter {typewriter}");
                cx.simulate_window_resize(ed.window, size(px(view.0), px(view.1)));
                ed.with(cx, frame);
                let settled = |cx: &mut TestAppContext| {
                    rest(&ed, cx);
                    let (page, text) = (ed.page(cx), text_box(&ed, cx, mode));
                    assert!(whole((text.b1 - text.b0) / page.pitch), "{what}: {text:?}");
                    assert!(whole(ed.scroll(cx) / page.pitch), "{what}: at {}", ed.scroll(cx));
                    let (before, after) = blank_ends(&ed, cx, mode, view);
                    assert!((before - after).abs() < 1.0 && before >= 0.0, "{what}: {before} and {after}");
                    assert!(before < page.pitch, "{what}: {before} is left blank");
                };
                settled(cx);
                ed.wheel(cx, 517.0);
                settled(cx);
                ed.select(cx, (0, 150, 0), (0, 150, 0));
                settled(cx);
                assert!(sees_the_caret(&ed, cx), "{what}");
                if typewriter {
                    let across = if mode == WritingMode::Vertical { view.0 } else { view.1 };
                    let line = ed.caret_line_at(cx, mode);
                    assert!((line - across / 2.0).abs() < 1.0, "{what}: the line is at {line}, not in the middle");
                }
                for keys in ["pagedown", "ctrl-end", "pageup", "ctrl-home"] {
                    ed.press(cx, keys);
                    settled(cx);
                    assert!(sees_the_caret(&ed, cx), "{what}: after {keys}");
                }
            }
        }
    }
}

#[gpui::test]
fn a_click_in_what_focus_mode_leaves_blank_is_on_the_line_beside_it(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        look(cx, &ed, |p| p.typewriter = false);
        let (mut view, mut blank) = (SIZE, (0.0, 0.0));
        for more in 0..60 {
            view = (SIZE.0 + more as f32, SIZE.1 + more as f32);
            cx.simulate_window_resize(ed.window, size(px(view.0), px(view.1)));
            ed.with(cx, frame);
            blank = blank_ends(&ed, cx, mode, view);
            if blank.0 > 8.0 {
                break;
            }
        }
        assert!(blank.0 > 8.0 && blank.1 > 8.0, "{mode:?}: {blank:?}");
        ed.wheel(cx, 900.0);
        rest(&ed, cx);
        let seen = paras_in_view(&ed, cx);
        let along = ed.page(cx).text.center();
        let (first, last) = match mode {
            WritingMode::Horizontal => ((along.x, px(3.0)), (along.x, px(view.1 - 3.0))),
            WritingMode::Vertical => ((px(view.0 - 3.0), along.y), (px(3.0), along.y)),
        };
        ed.click(cx, gpui_kit::point(first.0, first.1));
        assert_eq!(ed.caret(cx).0, *seen.start(), "{mode:?}: before the first line");
        rest(&ed, cx);
        let seen = paras_in_view(&ed, cx);
        ed.click(cx, gpui_kit::point(last.0, last.1));
        assert_eq!(ed.caret(cx).0, *seen.end(), "{mode:?}: after the last");
    }
}

#[gpui::test]
fn close_lines_show_the_readings_of_the_first_one_and_none_of_the_next(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, &["｜漢字《かんじ》"; 120].join("\n"), plain_assists());
    for spacing in [1.6, 1.8, 2.0, 2.2] {
        settings(cx, |s| {
            for mode in MODES {
                s.appearance_mut(mode).line_spacing = spacing;
            }
        });
        for mode in MODES {
            let ed = open(cx, std::slice::from_ref(&m), mode);
            let whole = |para| Mark { para, extent: Extent::Paragraph, kind: MarkKind::Deleted, change: para };
            ed.mark_changes(cx, (0..120).map(whole).collect(), None);
            ed.wheel(cx, 1100.0);
            rest(&ed, cx);
            let text = text_box(&ed, cx, mode);
            let tints = ed.change_paint(cx, mode).tints;
            let cut = |edge: f32| tints.iter().map(|t| t.1).find(|t| t.b0 < edge - 0.5 && t.b1 > edge + 0.5);
            assert_eq!((cut(text.b0), cut(text.b1)), (None, None), "{mode:?} at {spacing}: in {text:?}");
        }
    }
}

#[gpui::test]
fn the_page_comes_to_rest_at_once_where_nothing_should_move(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    for (theme, still, at_once) in
        [(BuiltIn::Wara, false, false), (BuiltIn::Wara, true, true), (BuiltIn::Eink, false, true)]
    {
        settings(cx, |s| s.theme_light = theme.id().into());
        cx.update(|cx| cx.set_reduce_motion(still));
        let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
        ed.wheel(cx, 517.0);
        assert_eq!(ed.scroll(cx), 517.0, "the wheel goes where it is turned");
        wait(cx, 150);
        let resting = whole(ed.scroll(cx) / ed.page(cx).pitch);
        assert_eq!(resting, at_once, "{theme:?}, reduced motion {still}: {}", ed.scroll(cx));
        rest(&ed, cx);
        assert!(whole(ed.scroll(cx) / ed.page(cx).pitch));
    }
    cx.update(|cx| cx.set_reduce_motion(false));
}

#[gpui::test]
fn a_click_doesnt_stop_the_page_between_two_lines(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let on_a_line = |cx: &mut TestAppContext| whole(ed.scroll(cx) / ed.page(cx).pitch);
        ed.wheel(cx, 500.0);
        for millis in [150, 50] {
            wait(cx, millis);
            ed.with(cx, frame);
        }
        assert!(!on_a_line(cx) && ed.scroll(cx) != 500.0, "{mode:?}: at {}", ed.scroll(cx));
        let middle = ed.page(cx).text.center();
        ed.click(cx, middle);
        assert_ne!(ed.caret(cx).0, 0, "{mode:?}: the click put the caret there");
        rest(&ed, cx);
        assert!(on_a_line(cx), "{mode:?}: at {}", ed.scroll(cx));
        assert!(sees_the_caret(&ed, cx), "{mode:?}");
    }
}

#[gpui::test]
fn typing_under_a_title_that_fills_the_view_shows_the_caret(cx: &mut TestAppContext) {
    setup(cx);
    let m = titled(cx, "題名", &["本文"; 40].join("\n"));
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let small = match mode {
            WritingMode::Horizontal => size(px(SIZE.0), px(500.0)),
            WritingMode::Vertical => size(px(500.0), px(SIZE.1)),
        };
        cx.simulate_window_resize(ed.window, small);
        ed.view.update(cx, |v, cx| v.set_zoom(3.0, cx));
        ed.press(cx, "ctrl-home");
        assert!(sees_the_caret(&ed, cx), "{mode:?}: at the start of the text");
        for typed in ["あ", "い"] {
            ed.wheel(cx, -5000.0);
            rest(&ed, cx);
            assert_eq!(ed.scroll(cx), 0.0, "{mode:?}");
            assert!(!sees_the_caret(&ed, cx), "{mode:?}: the title takes all of the view");
            ed.type_text(cx, typed);
            assert!(sees_the_caret(&ed, cx), "{mode:?}: after {typed}, at {}", ed.scroll(cx));
        }
    }
}

#[gpui::test]
fn there_is_a_margin_only_for_notes_to_show(cx: &mut TestAppContext) {
    setup(cx);
    let head = |ed: &Ed, cx: &mut TestAppContext| {
        ed.with(cx, frame);
        ed.view.read_with(cx, |v, _| v.head()).map(|h| h.mode)
    };
    for mode in MODES {
        let m = model(cx, "雨が降っていた。", plain_assists());
        let ed = open(cx, std::slice::from_ref(&m), mode);
        assert_eq!(head(&ed, cx), Some(HeadMode::None));
        ed.view.update(cx, |v, cx| v.set_synopses(vec![Some("雨の日の話".into())], cx));
        assert_ne!(head(&ed, cx), Some(HeadMode::None), "{mode:?}: for a synopsis");
        ed.view.update(cx, |v, cx| v.set_synopses(vec![Some(" ".into())], cx));
        assert_eq!(head(&ed, cx), Some(HeadMode::None), "{mode:?}: but not for an empty one");

        m.update(cx, |m, cx| m.add_comment(Pos::new(0, 0)..Pos::new(0, 3), Kind::FORESHADOWING, "傘".into(), cx));
        assert_ne!(head(&ed, cx), Some(HeadMode::None), "{mode:?}: for a note");
        for (margin, want) in [(HeadMargin::Marks, HeadMode::Mini), (HeadMargin::Full, HeadMode::Full)] {
            settings(cx, |s| s.head_notes.margin = Some(margin));
            assert_eq!(head(&ed, cx), Some(want), "{mode:?}");
        }
        let margin = ed.view.read_with(cx, |v, _| v.head()).expect("a margin");
        let text = ed.page(cx).text;
        match mode {
            WritingMode::Horizontal => assert!(text.right().as_f32() < SIZE.0 - margin.size, "{margin:?}"),
            WritingMode::Vertical => assert!(text.top().as_f32() > margin.size, "{margin:?}"),
        }
        settings(cx, |s| s.head_notes.foreshadowing = false);
        assert_eq!(head(&ed, cx), Some(HeadMode::None), "{mode:?}: nor for a kind that isn't shown");
        settings(cx, |s| (s.head_notes.foreshadowing, s.head_notes.margin) = (true, None));
        look(cx, &ed, |_| {});
        assert_eq!(head(&ed, cx), None, "{mode:?}: focus mode has none");
    }
}

#[gpui::test]
fn marks_on_words_are_as_wide_as_the_words(cx: &mut TestAppContext) {
    setup(cx);
    without_notes(cx);
    for mode in MODES {
        let m = model(cx, "｜漢字《かんじ》の話。", plain_assists());
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let (start, end) = (ed.caret_box(cx, mode, 0, 0), ed.caret_box(cx, mode, 0, 6));
        ed.activate(cx);
        ed.select(cx, (0, 0, 0), (0, 0, 6));
        let picked = painted(&ed, cx, mode, |c| c.pick);
        let [picked] = picked[..] else { panic!("{mode:?}: one selection, not {picked:?}") };
        assert_on(mode, picked, start.i0, end.i0, start);

        ed.select(cx, (0, 0, 12), (0, 0, 12));
        let note = m.update(cx, |m, cx| {
            m.add_comment(Pos::new(0, 0)..Pos::new(0, 6), Kind::REVISION, "読みを直す".into(), cx)
        });
        let washed = painted(&ed, cx, mode, |c| c.revision.fill);
        let [wash] = washed[..] else { panic!("{mode:?}: one wash, not {washed:?}") };
        assert_on(mode, wash, start.i0, end.i0, start);
        ed.view.update(cx, |v, cx| v.set_active_comment(Some(note.id.clone()), cx));
        let deeper = painted(&ed, cx, mode, |c| c.revision.active);
        assert_eq!(deeper.len(), 1, "{mode:?}: deeper while it is the one meant");
    }
}

#[gpui::test]
fn a_selection_is_paler_while_the_keyboard_is_elsewhere(cx: &mut TestAppContext) {
    setup(cx);
    without_notes(cx);
    let m = model(cx, "海の話", plain_assists());
    for theme in [BuiltIn::Wara, BuiltIn::Eink] {
        settings(cx, |s| s.theme_light = theme.id().into());
        for (mode, elsewhere) in MODES.into_iter().flat_map(|m| [(m, "in this window"), (m, "in another window")]) {
            let at = format!("{theme:?} {mode:?} {elsewhere}");
            let other = open(cx, std::slice::from_ref(&m), mode);
            let ed = open(cx, std::slice::from_ref(&m), mode);
            ed.activate(cx);
            ed.select(cx, (0, 0, 0), (0, 0, 3));
            let held = painted(&ed, cx, mode, |c| c.pick);
            if elsewhere == "in this window" { ed.with(cx, |w, cx| w.blur(cx)) } else { other.activate(cx) }
            let idle = painted(&ed, cx, mode, Colors::pick_idle);
            let [idle] = idle[..] else { panic!("{at}: one selection, not {idle:?}") };
            assert!(held.contains(&idle), "{at}: it still shows where it is");
            let picked = painted(&ed, cx, mode, |c| c.pick);
            assert!(!picked.contains(&idle), "{at}: nothing to type over here");
            let ink = cx.update(|cx| hsla(cx.global::<EditorConfig>().colors().ink));
            assert!(glyph_ink(cx, &ed).iter().all(|(_, i)| *i == ink), "{at}: in the ink of the page");
        }
    }
}

#[gpui::test]
fn selected_words_are_in_the_ink_of_the_selection_on_an_e_reader(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| s.theme_light = BuiltIn::Eink.id().into());
    let colors = cx.update(|cx| *cx.global::<EditorConfig>().colors());
    let picked = hsla(colors.pick_ink);
    let inverted = |cx: &mut TestAppContext, ed: &Ed| {
        glyph_ink(cx, ed).iter().map(|(_, ink)| *ink == picked).collect::<Vec<_>>()
    };
    let m = model(cx, "海の話と海", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let matcher = Matcher::new(&Query::new("海")).unwrap();
        ed.view.update(cx, |v, cx| v.set_find(Some(FindQuery { matcher, within: None }), cx));
        ed.activate(cx);
        ed.select(cx, (0, 0, 0), (0, 0, 9));
        assert_eq!(inverted(cx, &ed), [true, true, true, false, false], "{mode:?}");
    }
    let m = model(cx, "第12話", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.activate(cx);
    for (from, to) in [(3, 4), (4, 5), (3, 5)] {
        ed.select(cx, (0, 0, from), (0, 0, to));
        assert_eq!(inverted(cx, &ed), [false, true, true, false], "{from} to {to}");
    }
}

#[gpui::test]
fn kinds_of_note_are_told_apart_without_colour(cx: &mut TestAppContext) {
    setup(cx);
    without_notes(cx);
    settings(cx, |s| s.theme_light = BuiltIn::Eink.id().into());
    let m = model(cx, "修正と伏線と資料。", plain_assists());
    let link = Kind::Link(Target::Document(ItemId::parse("elsewhere").unwrap()));
    m.update(cx, |m, cx| {
        for (from, kind) in [(0, Kind::REVISION), (9, Kind::FORESHADOWING), (18, link)] {
            m.add_comment(Pos::new(0, from)..Pos::new(0, from + 6), kind, String::new(), cx);
        }
    });
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let (flat, _) = ed.on_words(cx, mode);
        assert_eq!(flat.len(), 1, "{mode:?}: a revision is on flat grey");
        let (hatched, dots) = ed.with(cx, |w, _| {
            let k = w.scale_factor();
            let quads = w.painted_quads();
            let small = |v: f32| v / k <= 2.0;
            (
                quads.iter().filter(|q| q.background.as_solid().is_none()).count(),
                quads.iter().filter(|q| small(q.bounds.size.width.0) && small(q.bounds.size.height.0)).count(),
            )
        });
        assert_eq!(hatched, 1, "{mode:?}: foreshadowing is hatched");
        assert!(dots > 20, "{mode:?}: a link is dotted, with {dots} dots");
    }
}

#[gpui::test]
fn the_caret_stands_a_little_past_its_line_on_both_sides(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一行目", plain_assists());
    for (mode, size) in [(WritingMode::Horizontal, 18.0), (WritingMode::Vertical, 20.0)] {
        for thick in [1.0, 2.0, 4.0] {
            settings(cx, |s| s.caret_width = thick);
            let ed = open(cx, std::slice::from_ref(&m), mode);
            let line = ed.caret_box(cx, mode, 0, 3);
            let carets = painted(&ed, cx, mode, |c| c.accent);
            let [caret] = carets[..] else { panic!("{mode:?}: one caret, not {carets:?}") };
            let (middle, tall) = ((caret.i0 + caret.i1) / 2.0, caret.b1 - caret.b0);
            assert!(near(caret.i1 - caret.i0, thick) && near(middle, line.i0), "{caret:?} {line:?}");
            assert!((tall - 1.3 * size).abs() <= 0.5 && near(caret.mid(), line.mid()), "{caret:?} {line:?}");
        }
    }
}

#[gpui::test]
fn a_name_is_marked_where_its_page_is_first_named(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    let girl = c.page("転校生", &["彼女"]);
    for mode in MODES {
        let m = model(cx, "転校生は来た。\n彼女は転校生だ。", plain_assists());
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        let once = found(&[(0, "転校生")]);
        assert_eq!(ed.underlined(cx), once, "{mode:?}: under any of its names");

        let (again, elsewhere) = (ed.text_bounds(cx, 8..10).center(), ed.text_bounds(cx, 14..15).center());
        ed.point(cx, again, None);
        assert_eq!(ed.underlined(cx), found(&[(0, "転校生"), (0, "彼女")]), "{mode:?}: and the one pointed at");
        ed.point(cx, elsewhere, None);
        assert_eq!(ed.underlined(cx), once, "{mode:?}");

        let trace = |cx: &mut TestAppContext, pages: Option<HashSet<ItemId>>| {
            ed.view.update(cx, |v, cx| v.set_traced(pages.map(Arc::new), cx));
            ed.name_marks(cx)
        };
        let marks = trace(cx, Some(HashSet::from([girl.clone()])));
        assert!(marks.len() == 3 && marks.iter().all(|m| m.line == NameLine::Solid), "{mode:?}: every use: {marks:?}");
        settings(cx, |s| s.underline_names = false);
        assert_eq!(ed.name_marks(cx).len(), 3, "{mode:?}: whether or not names are marked at rest");
        settings(cx, |s| s.underline_names = true);
        let marks = trace(cx, None);
        assert!(marks.len() == 1 && marks[0].line == NameLine::Dotted, "{mode:?}: {marks:?}");

        settings(cx, |s| s.underline_every_name = true);
        assert_eq!(ed.underlined(cx).len(), 3, "{mode:?}: or every use, if the writer wants");
        settings(cx, |s| s.underline_every_name = false);

        ed.select(cx, (0, 0, 0), (0, 0, 0));
        ed.type_text(cx, "彼女と");
        let first = found(&[(0, "彼女")]);
        assert_eq!(ed.underlined(cx), first, "{mode:?}: the first use is another once text is put before it");
    }
}

#[gpui::test]
fn holding_the_modifier_over_a_name_traces_it(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    let (girl, me) = (c.page("転校生", &["彼女"]), c.page("僕", &[]));
    let m = model(cx, EPISODE, plain_assists());
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        let traced = Rc::new(RefCell::new(Vec::new()));
        let seen = traced.clone();
        let _sub = cx.update(|cx| {
            cx.subscribe(&ed.view, move |_, ev: &EditorEvent, _| {
                if let EditorEvent::Traced(name) = ev {
                    seen.borrow_mut().push(name.as_ref().map(|n| n.pages()));
                }
            })
        });
        let hold = |cx: &mut TestAppContext, modifiers: Modifiers| {
            ed.with(cx, |w, cx| {
                let ev = ModifiersChangedEvent { modifiers, capslock: Capslock { on: false } };
                w.dispatch_event(ev.to_platform_input(), cx);
                frame(w, cx);
            });
        };
        let (name, other) = (ed.text_bounds(cx, 6..9).center(), ed.text_bounds(cx, 14..15).center());
        let beside = name + gpui_kit::point(px(1.0), px(1.0));

        ed.point(cx, name, None);
        hold(cx, secondary);
        wait(cx, 100);
        assert!(traced.take().is_empty(), "{mode:?}: not before the key has been down a while");
        wait(cx, 60);
        assert_eq!(traced.take(), [Some(vec![girl.clone()])], "{mode:?}");
        ed.point(cx, beside, None);
        assert!(traced.take().is_empty(), "{mode:?}: moving along the name tells nothing new");
        ed.point(cx, other, None);
        assert_eq!(traced.take(), [Some(vec![me.clone()])], "{mode:?}: on to another name");
        hold(cx, Modifiers::default());
        assert_eq!(traced.take(), [None], "{mode:?}: until the key is let go");

        ed.point(cx, name, None);
        hold(cx, secondary);
        ed.press(cx, "ctrl-left");
        wait(cx, 300);
        assert!(traced.take().is_empty(), "{mode:?}: another key means something else");
        hold(cx, Modifiers::default());
        hold(cx, secondary);
        wait(cx, 300);
        assert!(traced.take().is_empty(), "{mode:?}: and a pointer left lying there means nothing");
        hold(cx, Modifiers::default());

        ed.point(cx, beside, None);
        hold(cx, secondary);
        wait(cx, 160);
        assert_eq!(traced.take().len(), 1, "{mode:?}");
        ed.press(cx, "right");
        assert_eq!(traced.take(), [None], "{mode:?}: a key ends it");
        hold(cx, Modifiers::default());
        assert!(traced.take().is_empty());
    }
}

#[gpui::test]
fn a_traced_name_is_let_go_with_the_keys(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    c.page("転校生", &[]);
    let m = model(cx, EPISODE, plain_assists());
    let ed = open(cx, &[m], WritingMode::Vertical);
    ed.set_names(cx, c.index());
    // Only the active window hears that the focus went elsewhere.
    ed.with(cx, |w, cx| {
        w.activate_window();
        frame(w, cx);
    });
    cx.run_until_parked();
    ed.with(cx, frame);
    let traced = Rc::new(RefCell::new(Vec::new()));
    let seen = traced.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&ed.view, move |_, ev: &EditorEvent, _| {
            if let EditorEvent::Traced(name) = ev {
                seen.borrow_mut().push(name.is_some());
            }
        })
    });
    let name = ed.text_bounds(cx, 6..9).center();
    ed.point(cx, name, None);
    ed.with(cx, |w, cx| {
        let modifiers = Modifiers::secondary_key(cx);
        w.dispatch_event(ModifiersChangedEvent { modifiers, capslock: Capslock { on: false } }.to_platform_input(), cx);
    });
    wait(cx, 160);
    assert_eq!(traced.take(), [true]);
    ed.with(cx, |w, cx| {
        w.blur(cx);
        frame(w, cx);
    });
    cx.run_until_parked();
    assert_eq!(traced.take(), [false]);
}

#[gpui::test]
fn a_button_leads_back_to_a_caret_out_of_view(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    let button = |ed: &Ed, cx: &mut TestAppContext| {
        ed.with(cx, frame);
        VisualTestContext::from_window(ed.window, cx).debug_bounds("back-to-caret")
    };
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.wheel(cx, 3000.0);
        rest(&ed, cx);
        assert_eq!(button(&ed, cx), None, "{mode:?}: a caret nobody placed is no place to go back to");
        ed.press(cx, "ctrl-home");
        assert_eq!(button(&ed, cx), None, "{mode:?}: in view");
        ed.press(cx, "down right left");
        let caret = ed.caret(cx);
        for forward in [3000.0, 200.0] {
            ed.wheel(cx, forward);
            rest(&ed, cx);
            assert!(!sees_the_caret(&ed, cx), "{mode:?}: scrolled past it");
            let back = button(&ed, cx).expect("the way back");
            let scroll = ed.scroll(cx);
            ed.with(cx, |w, cx| {
                let ev = gpui_kit::ScrollEvent {
                    position: back.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.0), px(-200.0))),
                    ..Default::default()
                };
                w.dispatch_event(ev.to_platform_input(), cx);
                frame(w, cx);
            });
            let gone = ed.scroll(cx) - scroll;
            assert!((gone - 200.0).abs() < 1.0, "{mode:?}: the wheel goes on over the button, not {gone}");
            rest(&ed, cx);
            match mode {
                WritingMode::Horizontal => assert!(back.center().y.as_f32() < SIZE.1 / 2.0, "it went out at the top"),
                WritingMode::Vertical => assert!(back.center().x.as_f32() > SIZE.0 / 2.0, "it went out at the right"),
            }
            ed.click(cx, back.center());
            rest(&ed, cx);
            assert!(sees_the_caret(&ed, cx), "{mode:?}: after {forward}");
            assert_eq!(ed.caret(cx), caret, "{mode:?}: it leads to the caret and doesn't move it");
            assert_eq!(button(&ed, cx), None, "{mode:?}");
        }
        ed.press(cx, "ctrl-end");
        ed.wheel(cx, -3000.0);
        rest(&ed, cx);
        let ahead = button(&ed, cx).expect("the way on");
        match mode {
            WritingMode::Horizontal => assert!(ahead.center().y.as_f32() > SIZE.1 / 2.0, "it went out at the foot"),
            WritingMode::Vertical => assert!(ahead.center().x.as_f32() < SIZE.0 / 2.0, "it went out at the left"),
        }
    }
}

#[gpui::test]
fn a_document_opens_where_its_caret_was_left(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let restore = |cx: &mut TestAppContext, p: DocPos, scroll: f32| {
            ed.view.update(cx, |v, cx| v.restore_caret(ViewSelection::new(p, p), scroll, cx));
            ed.with(cx, frame);
        };
        restore(cx, at(150, 3), 0.0);
        assert!(sees_the_caret(&ed, cx), "{mode:?}");
        let (line, middle) = (ed.caret_line_at(cx, mode), ed.middle(cx, mode));
        let pitch = ed.page(cx).pitch;
        assert!((line - middle).abs() <= pitch / 2.0 + 0.5, "{mode:?}: at {line}, not in the middle at {middle}");

        restore(cx, at(150, 3), 148.0 * pitch);
        assert_eq!(ed.scroll(cx), 148.0 * pitch, "{mode:?}: as it was left, where that shows the caret");

        restore(cx, at(0, 0), 0.0);
        assert_eq!(ed.scroll(cx), 0.0, "{mode:?}: a document nobody wrote in opens at its start");
    }
}

#[gpui::test]
fn the_same_words_stay_in_view_however_they_are_set(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..200).map(|i| format!("{i:03}{}", "あ".repeat(60))).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    let ed = open(cx, &[m], WritingMode::Horizontal);
    let across = |cx: &mut TestAppContext, mode: WritingMode| {
        let (text, line) = (text_box(&ed, cx, mode), ed.caret_line_at(cx, mode));
        let line = if mode == WritingMode::Vertical { -line } else { line };
        (line - text.b0) / (text.b1 - text.b0)
    };
    type Change = fn(&Ed, &mut TestAppContext);
    let changes: [(&str, WritingMode, Change); 4] = [
        ("size", WritingMode::Horizontal, |ed, cx| ed.view.update(cx, |v, cx| v.set_zoom(1.4, cx))),
        ("mode", WritingMode::Vertical, |ed, cx| ed.view.update(cx, |v, cx| v.set_mode(WritingMode::Vertical, cx))),
        ("window", WritingMode::Vertical, |ed, cx| {
            cx.simulate_window_resize(ed.window, size(px(700.0), px(380.0)));
        }),
        ("mode", WritingMode::Horizontal, |ed, cx| {
            ed.view.update(cx, |v, cx| v.set_mode(WritingMode::Horizontal, cx));
        }),
    ];

    ed.select(cx, (0, 80, 60), (0, 80, 60));
    ed.wheel(cx, -120.0);
    rest(&ed, cx);
    assert!(sees_the_caret(&ed, cx));
    let before = across(cx, WritingMode::Horizontal);
    for (what, mode, change) in &changes {
        change(&ed, cx);
        ed.with(cx, frame);
        let (now, page) = (across(cx, *mode), text_box(&ed, cx, *mode));
        let half_a_line = 0.51 * ed.page(cx).pitch / (page.b1 - page.b0);
        assert!((now - before).abs() <= half_a_line, "the caret's line was at {before}, and after the {what} at {now}");
    }

    ed.wheel(cx, 5000.0);
    rest(&ed, cx);
    assert!(!sees_the_caret(&ed, cx));
    let seen = paras_in_view(&ed, cx);
    let middle = (seen.start() + seen.end()) / 2;
    for (what, _, change) in &changes[..2] {
        change(&ed, cx);
        ed.with(cx, frame);
        let now = paras_in_view(&ed, cx);
        assert!(now.contains(&middle), "paragraph {middle} was amid {seen:?}, and after the {what} {now:?}");
        assert!(!sees_the_caret(&ed, cx), "nothing but the reader goes back to it");
    }
}

#[gpui::test]
fn a_caret_at_the_end_of_a_wrapped_line_stays_in_view_in_larger_type(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| {
        for mode in MODES {
            s.appearance_mut(mode).line_length = 10;
        }
    });
    let m = model(cx, &"あ".repeat(600), plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.select(cx, (0, 0, 915), (0, 0, 915));
        ed.press(cx, "end");
        assert_eq!(ed.caret(cx), (0, 930), "{mode:?}");
        let before_the_caret = |cx: &mut TestAppContext| {
            let page = ed.page(cx);
            let c = page.caret.expect("the caret in view");
            let c = LineBox::new(mode, (c.left().as_f32(), c.top().as_f32(), c.right().as_f32(), c.bottom().as_f32()));
            ((c.mid() - text_box(&ed, cx, mode).b0) / page.pitch).floor()
        };
        let (lines, pitch) = (before_the_caret(cx), ed.page(cx).pitch);
        ed.wheel(cx, lines * pitch);
        rest(&ed, cx);
        assert_eq!(before_the_caret(cx), 0.0, "{mode:?}: its line is the first in view");
        for zoom in [1.5, 2.0, 1.0] {
            ed.view.update(cx, |v, cx| v.set_zoom(zoom, cx));
            ed.with(cx, frame);
            assert_eq!(before_the_caret(cx), 0.0, "{mode:?}: and still is at {zoom}");
        }
    }
}

#[gpui::test]
fn the_caret_stays_in_view_after_a_stop_that_ends_a_full_line(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| {
        for mode in MODES {
            let a = s.appearance_mut(mode);
            (a.size, a.letter_spacing) = (20.0, 0.0);
        }
    });
    let lines: Vec<String> = (1..=30).map(|n| "あ".repeat(n) + "。").collect();
    let m = model(cx, &lines.join("\n"), plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        for (zoom, step) in [1.0, 2.0, 3.0].into_iter().flat_map(|zoom| (0..10).map(move |step| (zoom, step))) {
            let len = 260.0 + 20.0 * step as f32;
            let small = match mode {
                WritingMode::Horizontal => size(px(len), px(SIZE.1)),
                WritingMode::Vertical => size(px(SIZE.0), px(len)),
            };
            cx.simulate_window_resize(ed.window, small);
            ed.view.update(cx, |v, cx| v.set_zoom(zoom, cx));
            ed.with(cx, frame);
            let line = text_box(&ed, cx, mode);
            let full = ((line.i1 - line.i0) / (20.0 * zoom)).round() as usize;
            let end = "あ".len() * full + "。".len();
            ed.view.update(cx, |v, cx| v.jump_to(at(full - 1, end), cx));
            ed.with(cx, frame);
            let c = ed.page(cx).caret.expect("the caret's line in view");
            let c = LineBox::new(mode, (c.left().as_f32(), c.top().as_f32(), c.right().as_f32(), c.bottom().as_f32()));
            assert!(c.i0 >= 0.0 && c.i1 <= len, "{mode:?} at {zoom}: {c:?} in {len}");
            assert!(zoom > 1.0 || c.i0 > line.i1, "{mode:?} in {len}: type of the usual size has room to hang");
        }
    }
}

#[gpui::test]
fn a_scroll_given_with_a_change_of_type_is_where_the_page_goes(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    let ed = open(cx, &[m], WritingMode::Horizontal);
    ed.view.update(cx, |v, cx| {
        v.set_zoom(1.5, cx);
        v.scroll_to(ScrollPos { src: 0, para: 200, into: 0.0 }, cx);
    });
    ed.with(cx, frame);
    let seen = paras_in_view(&ed, cx);
    assert!(seen.contains(&206), "the words scrolled to, not the ones before: {seen:?}");
}

#[gpui::test]
fn a_smaller_window_doesnt_cover_the_carets_line(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 300);
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let smaller = match mode {
            WritingMode::Horizontal => size(px(SIZE.0), px(400.0)),
            WritingMode::Vertical => size(px(500.0), px(SIZE.1)),
        };
        ed.select(cx, (0, 11, 0), (0, 11, 0));
        assert_eq!(ed.scroll(cx), 0.0, "{mode:?}: it is in view");
        cx.simulate_window_resize(ed.window, smaller);
        ed.with(cx, frame);
        assert!(sees_the_caret(&ed, cx), "{mode:?}: and still is");
        let (text, line) = (text_box(&ed, cx, mode), ed.caret_box(cx, mode, 11, 0));
        let pitch = ed.page(cx).pitch;
        assert!(text.b1 - line.mid() > 1.5 * pitch, "{mode:?}: clear of the edge: {line:?} in {text:?}");

        ed.wheel(cx, 4000.0);
        rest(&ed, cx);
        let scroll = ed.scroll(cx);
        cx.simulate_window_resize(ed.window, size(px(SIZE.0), px(SIZE.1)));
        ed.with(cx, frame);
        assert_eq!(ed.scroll(cx), scroll, "{mode:?}");
    }
}

#[gpui::test]
fn the_host_is_told_what_is_in_view_and_can_show_another_place(cx: &mut TestAppContext) {
    setup(cx);
    let m = numbered(cx, 100);
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let page = ed.page(cx);
        let text = text_box(&ed, cx, mode);
        let lines = ((text.b1 - text.b0) / page.pitch).round() as usize - 1;
        let seen = ed.view.read_with(cx, |v, _| v.visible_text());
        assert_eq!(seen, Some((at(0, 0), at(lines - 1, "000行目".len()))), "{mode:?}");
        assert_eq!(page.mode, mode);
        assert!(page.caret.is_some_and(|c| text_holds(&page, c)), "{mode:?}: {page:?}");

        ed.view.update(cx, |v, cx| v.reveal(at(70, 0), cx));
        rest(&ed, cx);
        let seen = paras_in_view(&ed, cx);
        let middle = (seen.start() + seen.end()) / 2;
        assert!(middle.abs_diff(70) <= 1, "{mode:?}: in the middle of {seen:?}");
        assert_eq!(ed.caret(cx), (0, 0), "{mode:?}: the caret stays");
        assert!(!sees_the_caret(&ed, cx), "{mode:?}");
        ed.view.update(cx, |v, cx| v.reveal(at(75, 0), cx));
        rest(&ed, cx);
        let seen = paras_in_view(&ed, cx);
        assert!((seen.start() + seen.end()).div_ceil(2).abs_diff(75) <= 1, "{mode:?}: {seen:?}");
    }
}

fn text_holds(page: &PageBox, caret: Bounds<Pixels>) -> bool {
    page.text.contains(&caret.center())
}
