//! The Writing history window: how many days in a row, the bars of the
//! manuscript by day, week or month, a year of squares and a table of days.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::Disableable;
use gpui_kit::component::input::Escape;
use gpui_kit::{
    App, Bounds, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Render, Role, ScrollHandle, ScrollStrategy, Stateful,
    StatefulInteractiveElement, Styled, Task, UniformListScrollHandle, Window, div, px,
};

use ruqoku_core::count::CountBasis;
use ruqoku_core::fsx;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::settings::paths;
use ruqoku_core::targets;
use ruqoku_core::timestamp::{Day, Timestamp};
use ruqoku_core::util;
use ruqoku_core::writing_history::{self, Bucket, DayTotals, Period, Scale, Span, Squares, WritingHistory};
use ruqoku_editor::keymap::context::CHOOSER;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::ChooserCancel;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, Named};

mod chart;
mod marks;
mod squares;
mod table;
mod words;

/// The column at the left of the chart and of the squares, for the figures and
/// the names of the weekdays, and the space after it.
const GUTTER: f32 = 38.0;
const GUTTER_GAP: f32 = 8.0;

/// The small print round the chart and the squares sits on lines this high.
const LINE: f32 = 16.0;

pub enum HistoryEvent {
    Close,
}

/// A bar or a square, one of which can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Bar(usize),
    Day(Day),
}

/// What the chart and the squares show, worked out once for the period and the
/// year that were chosen.
struct Shown {
    period: Period,
    buckets: Vec<Bucket>,
    target: Option<usize>,
    scale: Scale,
    squares: Squares,
    /// How deep each of the days shown is coloured.
    depths: Vec<u8>,
    /// Whether a full square means a target that was met.
    targeted: bool,
}

impl Shown {
    fn new(history: &WritingHistory, period: Period, span: Span, today: Day, basis: CountBasis) -> Shown {
        let buckets = history.buckets(period, span.chart_end(period, today), basis);
        let target = writing_history::target_line(period, &buckets);
        let squares = Squares::new(span, today);
        let measure = history.measure(basis);
        let depth = |day| history.days().get(&day).map_or(0, |t| measure.depth(t, basis));
        Shown {
            period,
            scale: Scale::new(&buckets, target),
            buckets,
            target,
            squares,
            depths: squares.days().map(depth).collect(),
            targeted: measure.targeted,
        }
    }
}

/// The Writing history window: streaks, averages, a chart by day,
/// week or month, a year of squares and a table of days, in the project's
/// primary count.
pub struct HistoryDialog {
    focus: FocusHandle,
    title: String,
    basis: CountBasis,
    writing_days: targets::WeekdaySet,
    today: Day,
    history: Option<Rc<WritingHistory>>,
    /// Days newest first, for the table.
    days: Vec<(Day, DayTotals)>,
    period: Period,
    span: Span,
    shown: Option<Rc<Shown>>,
    pointed: Option<Spot>,
    /// Where the arrow keys stand among the bars and among the squares: on the
    /// last one until they are used.
    bar: Option<usize>,
    day: Option<Day>,
    bars_focus: FocusHandle,
    squares_focus: FocusHandle,
    /// Where the bars and the squares were last drawn.
    bars_at: Rc<Cell<Bounds<Pixels>>>,
    squares_at: Rc<Cell<Bounds<Pixels>>>,
    status: Option<(String, bool)>,
    body: ScrollHandle,
    /// The part of the body the keyboard brought into view.
    revealed: Option<usize>,
    rows: UniformListScrollHandle,
    _reading: Task<()>,
}

impl EventEmitter<HistoryEvent> for HistoryDialog {}

impl Focusable for HistoryDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HistoryDialog {
    pub fn new(project: &Entity<ProjectModel>, cx: &mut Context<Self>) -> Self {
        let day_start = cx.global::<EditorConfig>().settings().day_start_hour;
        let (title, basis, writing_days) = {
            let m = project.read(cx).project().manifest();
            (m.title.clone(), m.primary_count, m.targets.writing_days)
        };
        let read = project.update(cx, |p, cx| p.writing_history(cx));
        let reading = cx.spawn(async move |this, cx| {
            let history = read.await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.days = history.days().iter().rev().map(|(day, t)| (*day, *t)).collect();
                d.history = Some(Rc::new(history));
                d.refresh();
                cx.notify();
            });
        });
        HistoryDialog {
            focus: cx.focus_handle(),
            title,
            basis,
            writing_days,
            today: targets::history_day(Timestamp::now(), day_start),
            history: None,
            days: Vec::new(),
            period: Period::Day,
            span: Span::PastYear,
            shown: None,
            pointed: None,
            bar: None,
            day: None,
            bars_focus: cx.focus_handle().tab_stop(true),
            squares_focus: cx.focus_handle().tab_stop(true),
            bars_at: Rc::default(),
            squares_at: Rc::default(),
            status: None,
            body: ScrollHandle::new(),
            revealed: None,
            rows: UniformListScrollHandle::new(),
            _reading: reading,
        }
    }

    /// The history, once read.
    pub fn history(&self) -> Option<&WritingHistory> {
        self.history.as_deref()
    }

    pub fn set_period(&mut self, period: Period, cx: &mut Context<Self>) {
        self.period = period;
        self.bar = None;
        self.refresh();
        cx.notify();
    }

    /// The year the squares show. The chart ends where they do, and the table
    /// goes to its last day.
    pub fn span(&self) -> Span {
        self.span
    }

    pub fn set_span(&mut self, span: Span, cx: &mut Context<Self>) {
        self.span = span;
        self.bar = None;
        self.refresh();
        let (_, last) = span.days(self.today);
        let row = self.days.iter().position(|(day, _)| *day <= last).unwrap_or(0);
        self.rows.scroll_to_item_strict(row, ScrollStrategy::Top);
        cx.notify();
    }

    fn earlier(&self) -> Option<Span> {
        self.span.earlier(self.days.last().map(|(day, _)| *day), self.today)
    }

    fn later(&self) -> Option<Span> {
        self.span.later(self.today)
    }

    fn refresh(&mut self) {
        let history = self.history.as_ref().filter(|h| !h.is_empty());
        self.shown = history.map(|h| Rc::new(Shown::new(h, self.period, self.span, self.today, self.basis)));
        self.pointed = None;
    }

    fn point(&mut self, at: Option<Spot>, cx: &mut Context<Self>) {
        if self.pointed != at {
            self.pointed = at;
            cx.notify();
        }
    }

    /// The bar the arrow keys stand on.
    fn bar_at(&self, shown: &Shown) -> usize {
        self.bar.unwrap_or(usize::MAX).min(shown.buckets.len().saturating_sub(1))
    }

    /// The square the arrow keys stand on.
    fn day_at(&self, shown: &Shown) -> Day {
        self.day.filter(|d| shown.squares.index(*d).is_some()).unwrap_or(shown.squares.last())
    }

    /// The bar or the square to read out: where the keys stand while they are
    /// in use, else the one under the pointer.
    fn spot(&self, shown: &Shown, window: &Window) -> Option<Spot> {
        if window.last_input_was_keyboard() {
            if self.bars_focus.is_focused(window) {
                return Some(Spot::Bar(self.bar_at(shown)));
            }
            if self.squares_focus.is_focused(window) {
                return Some(Spot::Day(self.day_at(shown)));
            }
        }
        self.pointed
    }

    /// Page Up and Page Down go through the years, from the bars and from the
    /// squares.
    fn turn_year(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let to = match ev.keystroke.key.as_str() {
            "pageup" => self.earlier(),
            "pagedown" => self.later(),
            _ => return false,
        };
        if let Some(span) = to {
            self.set_span(span, cx);
        }
        true
    }

    fn export_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = &self.history else { return };
        let csv = history.csv(self.basis);
        let lang = cx.lang();
        let name = lang.t_args("history.csv_name", &[("title", &util::sanitize_folder_name(&self.title))]);
        let rx = cx.prompt_for_new_path(&paths::documents_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let to = path.clone();
            let r = cx.background_executor().spawn(async move { fsx::write_atomic(&to, csv.as_bytes()) }).await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.status = Some(match r {
                    Ok(()) => (lang.t_args("history.exported", &[("path", &path.display().to_string())]), false),
                    Err(e) => (lang.t_args("history.export_failed", &[("error", &e.to_string())]), true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn stats(&self, history: &WritingHistory, lang: Lang, c: &Chrome) -> Div {
        let streaks = history.streaks(self.basis, self.writing_days, self.today);
        let days = |n: usize| lang.t_args("history.days", &[("n", &i18n::format_int(n))]);
        let averages = history.averages(self.basis);
        let dash = || "—".to_string();
        let stat = |id: &'static str, label: &str, value: String| {
            let label = lang.t(label);
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Group)
                .aria_label(format!("{label}: {value}"))
                .flex_1()
                .min_w_0()
                .child(div().ui_small().line_height(px(20.0)).text_color(c.muted).truncate().child(label))
                .child(div().ui_heading().line_height(px(30.0)).truncate().child(value))
        };
        div()
            .flex_none()
            .flex()
            .gap(px(10.0))
            .child(stat("history-current", "history.current_streak", days(streaks.current)))
            .child(stat("history-longest", "history.longest_streak", days(streaks.longest)))
            .child(stat(
                "history-average",
                "history.average_net",
                averages.map_or_else(dash, |a| widgets::format_signed_chars(lang, a.manuscript_net)),
            ))
            .child(stat(
                "history-active",
                "history.average_active",
                averages.map_or_else(dash, |a| widgets::format_active_time(a.active_secs, lang)),
            ))
    }

    /// What stands under the title: the figures, the bars, the squares and the
    /// table, or why there are none.
    fn contents(&self, room: Pixels, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let c = chrome(cx);
        let body = widgets::dialog_body("history-body").track_scroll(&self.body);
        let (Some(history), Some(shown)) = (&self.history, &self.shown) else {
            let key = if self.history.is_some() { "history.empty" } else { "history.reading" };
            let why = widgets::readout("history-standing", lang.t(key), false);
            return body.child(why.py(px(64.0)).text_center().text_color(c.muted));
        };
        let spot = self.spot(shown, window);
        body.child(self.stats(history, lang, &c))
            .child(self.chart(shown, spot, window, cx))
            .child(self.year(history, shown, spot, room, window, cx))
            .child(self.table(cx))
    }
}

/// The heading of the chart and of the squares, with what belongs to it at the
/// other end of the line.
fn section(title: Div, end: impl IntoElement) -> Div {
    div()
        .flex_none()
        .pt(px(14.0))
        .pb(px(4.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(title.flex_none().flex().items_center().gap(px(8.0)))
        .child(end)
}

/// Which of `n` equal parts the point at `share` of the whole is in.
fn part(share: f32, n: usize) -> Option<usize> {
    (0.0..1.0).contains(&share).then(|| ((share * n as f32) as usize).min(n.saturating_sub(1))).filter(|_| n > 0)
}

impl Render for HistoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let title = lang.t("cmd.open_writing_history");
        // The body's second and third parts, below the fold of a small window.
        let revealed = if !window.last_input_was_keyboard() {
            None
        } else if self.bars_focus.is_focused(window) {
            Some(1)
        } else if self.squares_focus.is_focused(window) {
            Some(2)
        } else {
            None
        };
        if self.revealed != revealed {
            self.revealed = revealed;
            if let Some(part) = revealed {
                self.body.scroll_to_item(part);
            }
        }
        let wide = (window.viewport_size().width * 0.94).min(px(widgets::DIALOG_WIDE));
        let room = wide - px(2.0 + 40.0 + GUTTER + GUTTER_GAP);
        let contents = self.contents(room, window, cx);
        let ready = self.shown.is_some();
        let (summary, error) = match (&self.status, &self.history) {
            (Some((s, e)), _) => (s.clone(), *e),
            (None, Some(h)) if ready => {
                (lang.t_args("history.recorded", &[("n", &i18n::format_int(h.days().len()))]), false)
            }
            _ => (String::new(), false),
        };
        let close = widgets::close_button("history-close", cx, cx.listener(|_, _, _, cx| cx.emit(HistoryEvent::Close)));
        let tone = if error { c.danger } else { c.muted };
        let panel = widgets::dialog("history-dialog", title.clone(), widgets::DIALOG_WIDE, &c)
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(HistoryEvent::Close)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(HistoryEvent::Close)))
            .child(widgets::header(&c, title, close, cx))
            .child(contents)
            .child(
                widgets::footer_bar(&c)
                    .debug_selector(|| "history-footer".into())
                    .child(
                        widgets::readout("summary", summary, error)
                            .flex_1()
                            .min_w_0()
                            .line_height(px(20.0))
                            .text_color(tone),
                    )
                    .child(
                        widgets::button("history-export")
                            .debug_selector(|| "history-export".into())
                            .disabled(!ready)
                            .named(lang.t("history.export_csv"))
                            .on_click(cx.listener(|this, _, window, cx| this.export_csv(window, cx))),
                    ),
            );
        widgets::centred_modal("history-backdrop", cx.listener(|_, _, _, cx| cx.emit(HistoryEvent::Close)), panel)
    }
}

#[cfg(test)]
mod tests {
    use super::part;

    #[test]
    fn a_point_falls_in_one_of_the_equal_parts() {
        assert_eq!([0.0, 0.24, 0.25, 0.99].map(|at| part(at, 4)), [Some(0), Some(0), Some(1), Some(3)]);
        assert_eq!([-0.01, 1.0, f32::NAN].map(|at| part(at, 4)), [None; 3]);
        assert_eq!(part(0.5, 0), None);
    }
}
