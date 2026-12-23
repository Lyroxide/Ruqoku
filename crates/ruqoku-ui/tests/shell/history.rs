//! The writing history: its bars, its year of squares, and what they say.

use super::*;
use ruqoku_core::targets::{self, DualCount, DualUnsigned};
use ruqoku_core::timestamp::{Day, Month, Timestamp};
use ruqoku_core::writing_history::{self, Period, Segment, Span, Squares};
use ruqoku_ui::history_dialog::HistoryDialog;

fn today(cx: &mut TestAppContext) -> Day {
    let day_start = cx.read(|cx| cx.global::<EditorConfig>().settings().day_start_hour);
    targets::history_day(Timestamp::now(), day_start)
}

fn days_before(today: Day, days: u64) -> Day {
    today - Duration::from_secs(days * 24 * 60 * 60)
}

/// Records that `net` characters were added on `day`, in 45 minutes.
fn wrote(f: &Fixture, day: Day, net: i64, target: Option<usize>) {
    let both = |n: i64| DualCount { no_whitespace: n, all: n };
    let size = |n: i64| DualUnsigned { no_whitespace: n as usize, all: n as usize };
    let segment = Segment {
        session: "earlier".into(),
        day,
        start: Timestamp::now(),
        end: Timestamp::now(),
        active_s: 45 * 60,
        manuscript_net: both(net),
        other_net: both(12),
        added: size(net.max(0) + 40),
        deleted: size(40 - net.min(0)),
        manuscript_total: None,
        day_target: target,
    };
    writing_history::append(&f.root, &segment).unwrap();
}

/// The writing history of a project that `written` wrote the days of, after
/// [`setup`].
fn history_of(
    cx: &mut TestAppContext,
    window: gpui_kit::Size<gpui_kit::Pixels>,
    written: impl FnOnce(&Fixture, Day),
) -> (Fixture, Win, Entity<HistoryDialog>) {
    let f = fixture();
    let today = today(cx);
    written(&f, today);
    let win = open_sized(cx, &f.root, window);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| {
        w.dispatch_action(Box::new(ruqoku_ui::actions::OpenWritingHistory), cx);
        frame(w, cx);
    });
    win.settle(cx);
    let dialog = win.ws.read_with(cx, |ws, _| ws.writing_history().cloned()).expect("writing history open");
    (f, win, dialog)
}

fn large() -> gpui_kit::Size<gpui_kit::Pixels> {
    size(px(1280.0), px(940.0))
}

/// The middle of the square of `day` among those of `squares`.
fn square_at(cx: &mut TestAppContext, win: &Win, squares: Squares, day: Day) -> (f32, f32) {
    let all = win.bounds_of(cx, "history-calendar");
    let (week, row) = squares.place(squares.index(day).expect("a day it shows"));
    let across = (week as f32 + 0.5) / squares.weeks() as f32;
    let down = (row as f32 + 0.5) / 7.0;
    ((all.left() + all.size.width * across).as_f32(), (all.top() + all.size.height * down).as_f32())
}

/// The square that is read out, as its week and its row.
fn square_read(cx: &mut TestAppContext, win: &Win, squares: Squares) -> (usize, usize) {
    let (all, one) = (win.bounds_of(cx, "history-calendar"), win.bounds_of(cx, "history-day").center());
    let week = (one.x - all.left()) / all.size.width * squares.weeks() as f32;
    let row = (one.y - all.top()) / all.size.height * 7.0;
    (week as usize, row as usize)
}

/// Moves the focus on until a key shows `selector`.
fn tab_to(cx: &mut TestAppContext, win: &Win, selector: &'static str) {
    for _ in 0..16 {
        win.tab_from_button(cx);
        win.press(cx, "end");
        if win.shown(cx, selector) {
            return;
        }
    }
    panic!("{selector} can't be reached from the keyboard");
}

#[gpui::test]
fn pointing_at_a_day_says_what_was_written_on_it(cx: &mut TestAppContext) {
    setup(cx);
    let (_f, win, _) = history_of(cx, large(), |f, today| wrote(f, today, 1634, Some(1500)));
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let today = today(cx);
    assert!(!win.shown(cx, "history-tip"), "nothing is pointed at");

    // The last of the 30 bars is today's, and as high as the chart.
    let chart = win.bounds_of(cx, "history-chart");
    win.point_at(cx, chart.right().as_f32() - 6.0, chart.center().y.as_f32());
    let (tip, bar) = (win.bounds_of(cx, "history-tip"), win.bounds_of(cx, "history-bar"));
    assert!(tip.bottom() <= bar.top(), "over the bar: {tip:?} {bar:?}");
    let said = "+1,634 chars, Target 1,500 chars, 45 min, Target met";
    assert!(win.a11y(cx).contains(said));

    win.point_at(cx, 4.0, 4.0);
    assert!(!win.shown(cx, "history-tip"), "the pointer left the chart");

    let squares = Squares::new(Span::PastYear, today);
    let (x, y) = square_at(cx, &win, squares, today);
    win.point_at(cx, x, y);
    assert_eq!(square_read(cx, &win, squares), squares.place(squares.index(today).unwrap()));
    assert!(win.shown(cx, "history-tip"));
    win.close(cx);
}

#[gpui::test]
fn the_bars_and_the_squares_are_reached_with_the_keyboard(cx: &mut TestAppContext) {
    setup(cx);
    let (_f, win, dialog) = history_of(cx, large(), |f, today| wrote(f, today, 300, None));
    let squares = Squares::new(Span::PastYear, today(cx));

    tab_to(cx, &win, "history-bar");
    let last = win.bounds_of(cx, "history-bar");
    win.press(cx, "left");
    let before = win.bounds_of(cx, "history-bar");
    assert!((before.right() - last.left()).abs() < px(1.0), "one bar back: {before:?} {last:?}");
    win.press(cx, "home left");
    assert!((win.bounds_of(cx, "history-bar").left() - win.bounds_of(cx, "history-chart").left()).abs() < px(1.0));

    tab_to(cx, &win, "history-day");
    assert!(!win.shown(cx, "history-bar"), "one thing is read out at a time");
    let (week, row) = squares.place(squares.index(squares.last()).unwrap());
    assert_eq!(square_read(cx, &win, squares), (week, row), "today to begin with");
    win.press(cx, "right");
    assert_eq!(square_read(cx, &win, squares), (week, row), "there is no next week yet");
    win.press(cx, "left left");
    assert_eq!(square_read(cx, &win, squares), (week - 2, row));
    win.press(cx, "home down");
    assert_eq!(square_read(cx, &win, squares), (0, 1), "the year begins on a Monday");
    win.press(cx, "up up");
    assert_eq!(square_read(cx, &win, squares), (0, 0));
    win.press(cx, "pageup");
    assert_eq!(dialog.read_with(cx, |d, _| d.span()), Span::PastYear, "nothing is older");
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.writing_history().is_none()));
    win.close(cx);
}

#[gpui::test]
fn a_history_of_several_years_is_gone_through_year_by_year(cx: &mut TestAppContext) {
    setup(cx);
    let this = today(cx).year();
    let first = Day::from_calendar_date(this - 2, Month::March, 4).unwrap();
    let (_f, win, dialog) = history_of(cx, large(), |f, today| {
        wrote(f, first, 900, Some(800));
        wrote(f, Day::from_calendar_date(this - 1, Month::December, 31).unwrap(), -350, Some(800));
        wrote(f, today, 500, Some(800));
    });
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let span = |cx: &mut TestAppContext| dialog.read_with(cx, |d, _| d.span());
    assert_eq!(span(cx), Span::PastYear);
    win.click_on(cx, "history-later");
    assert_eq!(span(cx), Span::PastYear, "nothing comes after today");

    win.click_on(cx, "history-earlier");
    assert_eq!(span(cx), Span::Year(this - 1));
    let read = win.a11y(cx);
    assert!(read.contains(&format!("Dec 31, {}, −350 chars, Target 800 chars", this - 1)), "its last day is read out");
    for period in [Period::Week, Period::Month, Period::Day] {
        win.with(cx, |w, cx| {
            dialog.update(cx, |d, cx| d.set_period(period, cx));
            frame(w, cx);
        });
    }
    assert_eq!(span(cx), Span::Year(this - 1), "the period leaves the year alone");

    let whole = Squares::new(Span::Year(this - 1), today(cx));
    tab_to(cx, &win, "history-day");
    win.press(cx, "home");
    assert_eq!(square_read(cx, &win, whole), whole.place(0), "1 January, whichever weekday it is");
    win.press(cx, "pageup");
    assert_eq!(span(cx), Span::Year(this - 2));
    assert!(win.a11y(cx).contains(&format!("Mar 4, {}, +900 chars", this - 2)));
    win.press(cx, "pageup");
    assert_eq!(span(cx), Span::Year(this - 2), "the year it began in");
    win.press(cx, "pagedown pagedown pagedown");
    assert_eq!(span(cx), Span::PastYear);
    win.close(cx);
}

#[gpui::test]
fn a_new_history_has_no_years_to_go_through(cx: &mut TestAppContext) {
    setup(cx);
    let (_f, win, _) = history_of(cx, large(), |f, today| {
        for back in 0..3 {
            wrote(f, days_before(today, back), 200, None);
        }
    });
    assert!(!win.shown(cx, "history-earlier") && !win.shown(cx, "history-later"));
    let table = win.bounds_of(cx, "history-table");
    assert_eq!(table.size.height, px(1.0 + 4.0 * 34.0), "as high as its rows");
    win.close(cx);
}

#[gpui::test]
fn an_empty_history_says_so_and_has_nothing_to_export(cx: &mut TestAppContext) {
    setup(cx);
    let (_f, win, dialog) = history_of(cx, large(), |_, _| {});
    assert!(dialog.read_with(cx, |d, _| d.history().is_some_and(|h| h.is_empty())));
    assert!(!win.shown(cx, "history-chart") && !win.shown(cx, "history-table"));
    win.click_on(cx, "history-export");
    assert!(!cx.did_prompt_for_new_path(), "the button is off");
    win.press(cx, "escape");
    assert!(win.ws.read_with(cx, |ws, _| ws.writing_history().is_none()));
    win.close(cx);
}

#[gpui::test]
fn the_squares_come_into_view_in_the_smallest_window(cx: &mut TestAppContext) {
    use ruqoku_core::workspace::MIN_WINDOW;

    setup(cx);
    let window = size(px(MIN_WINDOW.0), px(MIN_WINDOW.1));
    let (_f, win, _) = history_of(cx, window, |f, today| {
        for back in 0..40 {
            wrote(f, days_before(today, back), 100 * (back as i64 % 9 - 2), Some(400));
        }
    });
    tab_to(cx, &win, "history-day");
    win.settle(cx);
    let (squares, footer) = (win.bounds_of(cx, "history-calendar"), win.bounds_of(cx, "history-footer"));
    assert!(squares.bottom() <= footer.top(), "{squares:?} {footer:?}");
    assert!(footer.bottom() <= window.height);
    win.close(cx);
}

#[gpui::test]
fn the_history_is_drawn_in_every_theme(cx: &mut TestAppContext) {
    use ruqoku_core::settings::ThemeChoice;

    setup(cx);
    let (_f, win, _) = history_of(cx, large(), |f, today| {
        for (back, net) in [(0, 900), (1, 1700), (2, 90), (3, 300), (4, 600), (5, -200)] {
            wrote(f, days_before(today, back), net, Some(800));
        }
    });
    let squares = Squares::new(Span::PastYear, today(cx));
    for (id, theme, black) in [
        ("yamabuki", ThemeChoice::Light, false),
        ("kon", ThemeChoice::Dark, false),
        ("kon", ThemeChoice::Dark, true),
        ("eink", ThemeChoice::Light, false),
        ("eink", ThemeChoice::Dark, false),
    ] {
        cx.update(|cx| {
            cx.global_mut::<EditorConfig>().update_settings(|s| {
                s.theme_light = id.into();
                s.theme_dark = None;
                s.theme = theme;
                s.theme_black = black;
            });
            ruqoku_ui::theme::apply(None, cx);
        });
        let chart = win.bounds_of(cx, "history-chart");
        for bar in 1..7 {
            win.point_at(cx, chart.right().as_f32() - 27.0 * bar as f32 + 12.0, chart.center().y.as_f32());
            assert!(win.shown(cx, "history-tip"), "{id}, {bar}");
        }
        let (x, y) = square_at(cx, &win, squares, squares.last());
        win.point_at(cx, x, y);
        assert!(win.shown(cx, "history-day"), "{id}");
    }
    win.close(cx);
}
