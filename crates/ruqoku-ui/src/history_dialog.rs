use std::ops::Range;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Escape;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::count::CountBasis;
use ruqoku_core::fsx;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::settings::paths;
use ruqoku_core::targets::{self, Weekday};
use ruqoku_core::timestamp::{self, Day, Timestamp};
use ruqoku_core::util;
use ruqoku_core::writing_history::{self, Bucket, DayTotals, Period, WritingHistory};
use ruqoku_editor::keymap::context::CHOOSER;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::ChooserCancel;
use crate::project::ProjectModel;
use crate::theme::{Chrome, chrome};
use crate::widgets;

const ROW: f32 = 24.0;
const CHART: f32 = 120.0;
const CELL: f32 = 11.0;
const GAP: f32 = 2.0;
const HEAT: [f32; 5] = [0.0, 0.3, 0.5, 0.75, 1.0];

/// The table's columns: label and width, the last taking what is left.
const COLUMNS: [(&str, f32); 7] = [
    ("history.col_date", 92.0),
    ("root.manuscript", 84.0),
    ("history.col_outside", 84.0),
    ("history.col_added", 72.0),
    ("history.col_deleted", 72.0),
    ("history.col_active", 84.0),
    ("history.col_target", 0.0),
];

pub enum HistoryEvent {
    Close,
}

/// The Writing history window (TG-13): streaks, averages, a chart by day,
/// week or month, a calendar heat map and a table of days, in the project's
/// primary count.
pub struct HistoryDialog {
    focus: FocusHandle,
    title: String,
    basis: CountBasis,
    writing_days: targets::WeekdaySet,
    today: Day,
    history: Option<WritingHistory>,
    /// Days newest first, for the table.
    days: Vec<(Day, DayTotals)>,
    period: Period,
    status: Option<(String, bool)>,
    scroll: UniformListScrollHandle,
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
                d.history = Some(history);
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
            status: None,
            scroll: UniformListScrollHandle::new(),
            _reading: reading,
        }
    }

    /// The history, once read.
    pub fn history(&self) -> Option<&WritingHistory> {
        self.history.as_ref()
    }

    pub fn today(&self) -> Day {
        self.today
    }

    pub fn set_period(&mut self, period: Period, cx: &mut Context<Self>) {
        self.period = period;
        cx.notify();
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

    fn tiles(&self, history: &WritingHistory, lang: Lang, c: &Chrome) -> Div {
        let streaks = history.streaks(self.basis, self.writing_days, self.today);
        let days = |n: usize| {
            if n == 1 { lang.t("history.one_day") } else { lang.t_args("history.days", &[("n", &i18n::format_int(n))]) }
        };
        let averages = history.averages(self.basis);
        let dash = || "—".to_string();
        let tile = |id: &'static str, label: String, value: String| {
            div()
                .id(id)
                .role(Role::Group)
                .aria_label(format!("{label}: {value}"))
                .flex_1()
                .min_w_0()
                .px_3()
                .py_2()
                .border_1()
                .border_color(c.border)
                .rounded(px(6.0))
                .child(div().text_xs().text_color(c.muted).truncate().child(label))
                .child(div().text_lg().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(value))
        };
        div()
            .flex()
            .gap_2()
            .child(tile("history-current", lang.t("history.current_streak"), days(streaks.current)))
            .child(tile("history-longest", lang.t("history.longest_streak"), days(streaks.longest)))
            .child(tile(
                "history-average",
                lang.t("history.average_net"),
                averages.map_or_else(dash, |a| widgets::format_signed_chars(lang, a.manuscript_net)),
            ))
            .child(tile(
                "history-active",
                lang.t("history.average_active"),
                averages.map_or_else(dash, |a| widgets::format_active_time(a.active_secs, lang)),
            ))
    }

    fn chart(&self, history: &WritingHistory, lang: Lang, c: &Chrome, cx: &Context<Self>) -> Div {
        let buckets = history.buckets(self.period, self.today, self.basis);
        let top = buckets.iter().map(|b| b.manuscript_net).max().unwrap_or(0).max(0);
        let bottom = -buckets.iter().map(|b| b.manuscript_net).min().unwrap_or(0).min(0);
        let above = if top + bottom == 0 { CHART } else { CHART * top as f32 / (top + bottom) as f32 };
        let below = CHART - above;
        let bars = buckets.iter().enumerate().map(|(i, b)| {
            let net = b.manuscript_net;
            let key = if b.met_all() { "history.entry_met" } else { "history.entry" };
            let name: SharedString = lang
                .t_args(
                    key,
                    &[
                        ("label", &long_label(self.period, b.start, lang)),
                        ("net", &widgets::format_signed_chars(lang, net)),
                    ],
                )
                .into();
            let fill = if b.met_all() {
                c.success
            } else if net < 0 {
                c.muted
            } else {
                c.accent
            };
            let up = if net > 0 { (above * net as f32 / top as f32).max(2.0) } else { 0.0 };
            let down = if net < 0 { (below * -net as f32 / bottom as f32).max(2.0) } else { 0.0 };
            let tip = name.clone();
            div()
                .id(("history-bar", i))
                .role(Role::ListItem)
                .aria_label(name)
                .flex_1()
                .min_w_0()
                .h_full()
                .px(px(1.0))
                .flex()
                .flex_col()
                .rounded(px(2.0))
                .hover(|s| s.bg(c.hover))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(
                    div().h(px(above)).flex().flex_col().justify_end().child(div().h(px(up)).rounded(px(2.0)).bg(fill)),
                )
                .child(div().h(px(below)).child(div().h(px(down)).rounded(px(2.0)).bg(fill)))
        });
        let scale = |n: i64| div().text_xs().text_color(c.muted).child(widgets::format_signed_int(n));
        let axis = |b: Option<&Bucket>| {
            div().text_xs().text_color(c.muted).children(b.map(|b| short_label(self.period, b.start, lang)))
        };
        let period = widgets::choices(
            "history-period",
            Period::ALL.map(|p| (p, lang.t(p.key()), true)),
            self.period,
            cx,
            |this, p, _, cx| this.set_period(p, cx),
        )
        .aria_label(lang.t("history.chart"));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().child(lang.t("history.chart")))
                    .child(period),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(48.0))
                            .flex_none()
                            .h(px(CHART))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .items_end()
                            .child(scale(top))
                            .when(bottom > 0, |d| d.child(scale(-bottom))),
                    )
                    .child(
                        div()
                            .id("history-chart")
                            .role(Role::List)
                            .aria_label(lang.t("history.chart"))
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h(px(CHART))
                            .flex()
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px(above.min(CHART - 1.0)))
                                    .h(px(1.0))
                                    .bg(c.border),
                            )
                            .children(bars),
                    ),
            )
            .child(
                div()
                    .pl(px(56.0))
                    .flex()
                    .justify_between()
                    .child(axis(buckets.first()))
                    .child(axis(buckets.get(buckets.len() / 2)))
                    .child(axis(buckets.last())),
            )
    }

    fn heat_map(&self, history: &WritingHistory, lang: Lang, c: &Chrome) -> Div {
        let calendar = writing_history::calendar(self.today);
        let first = calendar[0][0].unwrap_or(self.today);
        let max = history.days().range(first..=self.today).map(|(_, t)| t.manuscript_net.primary(self.basis)).max();
        let max = max.unwrap_or(0);
        let swatch = |level: usize, met: bool| {
            let fill = match level {
                0 => c.border.opacity(0.6),
                _ => (if met { c.success } else { c.accent }).opacity(HEAT[level]),
            };
            div().size(px(CELL)).flex_none().rounded(px(2.0)).bg(fill)
        };
        let mondays: Vec<Day> = calendar.iter().filter_map(|w| w[0]).collect();
        let months =
            mondays.iter().enumerate().map(|(w, start)| {
                let new_month = w == 0 || mondays[w - 1].month() != start.month();
                div().w(px(CELL)).flex_none().whitespace_nowrap().when(new_month && w + 2 < mondays.len(), |d| {
                    d.child(lang.format_month_short(u8::from(start.month())))
                })
            });
        let weekdays = Weekday::ALL.iter().enumerate().map(|(r, wd)| {
            div().h(px(CELL)).text_size(px(9.0)).line_height(px(CELL)).when(r % 2 == 0, |d| d.child(lang.t(wd.key())))
        });
        let weeks = calendar.iter().enumerate().map(|(w, week)| {
            let cells = week.iter().enumerate().map(|(r, day)| {
                let Some(day) = *day else { return div().size(px(CELL)).into_any_element() };
                let totals = history.days().get(&day).copied().unwrap_or_default();
                let net = totals.manuscript_net.primary(self.basis);
                let met = totals.target_met(self.basis) == Some(true);
                let key = if met { "history.entry_met" } else { "history.entry" };
                let name: SharedString = lang
                    .t_args(
                        key,
                        &[
                            ("label", &long_label(Period::Day, day, lang)),
                            ("net", &widgets::format_signed_chars(lang, net)),
                        ],
                    )
                    .into();
                let tip = name.clone();
                swatch(heat_level(net, max), met)
                    .id(("history-day", w * 7 + r))
                    .role(Role::ListItem)
                    .aria_label(name)
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .into_any_element()
            });
            div().flex().flex_col().gap(px(GAP)).children(cells)
        });
        let legend = div()
            .flex()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(c.muted)
            .child(lang.t("history.less"))
            .children((0..HEAT.len()).map(|l| swatch(l, false)))
            .child(lang.t("history.more"))
            .child(div().w(px(8.0)))
            .child(swatch(4, true))
            .child(lang.t("history.met"));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().child(lang.t("history.calendar")))
                    .child(legend),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .text_color(c.muted)
                    .child(div().w(px(22.0)).flex_none().pt(px(16.0)).flex().flex_col().gap(px(GAP)).children(weekdays))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().h(px(12.0)).flex().gap(px(GAP)).text_size(px(10.0)).children(months))
                            .child(
                                div()
                                    .id("history-calendar")
                                    .role(Role::List)
                                    .aria_label(lang.t("history.calendar"))
                                    .flex()
                                    .gap(px(GAP))
                                    .children(weeks),
                            ),
                    ),
            )
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let mut out = Vec::with_capacity(range.len());
        for i in range {
            let Some(&(day, t)) = self.days.get(i) else { break };
            let (target, met) = match (t.target.filter(|&n| n > 0), t.target_met(self.basis)) {
                (Some(n), Some(true)) => (lang.t_args("history.target_met", &[("n", &i18n::format_int(n))]), true),
                (Some(n), _) => (lang.t_args("history.target_missed", &[("n", &i18n::format_int(n))]), false),
                (None, _) => (lang.t("history.no_target"), false),
            };
            let values = [
                timestamp::format_day(day),
                widgets::format_signed_int(t.manuscript_net.primary(self.basis)),
                widgets::format_signed_int(t.other_net.primary(self.basis)),
                i18n::format_int(t.added.primary(self.basis)),
                i18n::format_int(t.deleted.primary(self.basis)),
                widgets::format_active_time(t.active_secs, lang),
                target,
            ];
            let name = COLUMNS
                .iter()
                .zip(&values)
                .map(|((key, _), v)| format!("{} {v}", lang.t(key)))
                .collect::<Vec<_>>()
                .join(&lang.t("common.list_sep"));
            let row = values.into_iter().enumerate().fold(
                table_row(&c).id(("history-row", i)).role(Role::Row).aria_label(name).hover(|s| s.bg(c.hover)),
                |row, (k, v)| {
                    let cell = column(k).child(v);
                    row.child(if k == COLUMNS.len() - 1 && met { cell.text_color(c.success) } else { cell })
                },
            );
            out.push(row.into_any_element());
        }
        out
    }
}

/// A day, week or month as the chart names it to assistive technology.
fn long_label(period: Period, start: Day, lang: Lang) -> String {
    let date = || lang.format_date(start.year(), u8::from(start.month()), start.day());
    match period {
        Period::Day => date(),
        Period::Week => lang.t_args("history.week_of", &[("date", &date())]),
        Period::Month => lang.format_year_month(start.year(), u8::from(start.month())),
    }
}

/// A day, week or month as the chart's axis shows it.
fn short_label(period: Period, start: Day, lang: Lang) -> String {
    match period {
        Period::Day | Period::Week => format!("{}/{}", u8::from(start.month()), start.day()),
        Period::Month => lang.format_month_short(u8::from(start.month())),
    }
}

/// Intensity 0–4 for the heat map: none without a positive net, else by
/// quarters of the largest net shown.
fn heat_level(net: i64, max: i64) -> usize {
    if net <= 0 || max <= 0 { 0 } else { ((net * 4 + max - 1) / max).clamp(1, 4) as usize }
}

fn table_row(c: &Chrome) -> Div {
    div()
        .w_full()
        .h(px(ROW))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .border_b_1()
        .border_color(c.border.opacity(0.5))
}

fn column(k: usize) -> Div {
    match COLUMNS[k] {
        (_, 0.0) => div().flex_1().min_w_0().truncate().text_right(),
        (_, w) if k == 0 => div().w(px(w)).flex_none(),
        (_, w) => div().w(px(w)).flex_none().text_right(),
    }
}

impl Render for HistoryDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let ready = self.history.as_ref().is_some_and(|h| !h.is_empty());
        let body: AnyElement = match &self.history {
            Some(h) if !h.is_empty() => {
                let header =
                    COLUMNS.iter().enumerate().fold(table_row(&c).text_color(c.muted), |row, (k, (key, _))| {
                        row.child(column(k).child(lang.t(key)))
                    });
                let list = uniform_list(
                    "history-days",
                    self.days.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
                )
                .track_scroll(&self.scroll)
                .h(px(ROW * 6.0));
                div()
                    .px_3()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.tiles(h, lang, &c))
                    .child(self.chart(h, lang, &c, cx))
                    .child(self.heat_map(h, lang, &c))
                    .child(
                        div()
                            .id("history-table")
                            .role(Role::Table)
                            .aria_label(lang.t("cmd.open_writing_history"))
                            .flex()
                            .flex_col()
                            .border_t_1()
                            .border_color(c.border)
                            .child(header)
                            .child(list),
                    )
                    .into_any_element()
            }
            shown => {
                let key = if shown.is_some() { "history.empty" } else { "history.reading" };
                div()
                    .px_3()
                    .py(px(64.0))
                    .text_sm()
                    .text_center()
                    .text_color(c.muted)
                    .child(lang.t(key))
                    .into_any_element()
            }
        };
        let (summary, error) = match (&self.status, &self.history) {
            (Some((s, e)), _) => (s.clone(), *e),
            (None, Some(h)) if h.days().len() == 1 => (lang.t("history.recorded_one"), false),
            (None, Some(h)) if !h.is_empty() => {
                (lang.t_args("history.recorded", &[("n", &i18n::format_int(h.days().len()))]), false)
            }
            _ => (String::new(), false),
        };
        let panel = div()
            .id("history-dialog")
            .role(Role::Dialog)
            .aria_label(lang.t("cmd.open_writing_history"))
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(HistoryEvent::Close)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(HistoryEvent::Close)))
            .occlude()
            .w(px(780.0))
            .max_w(gpui_kit::relative(0.95))
            .max_h(gpui_kit::relative(0.9))
            .flex()
            .flex_col()
            .bg(c.bg)
            .text_color(c.fg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .child(
                widgets::header(
                    &c,
                    lang.t("cmd.open_writing_history"),
                    widgets::close_button("history-close", cx)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HistoryEvent::Close))),
                )
                .flex_none(),
            )
            .child(div().id("history-body").min_h_0().overflow_y_scroll().child(body))
            .child(
                widgets::footer(
                    &c,
                    summary,
                    error,
                    Button::new("history-export")
                        .small()
                        .disabled(!ready)
                        .label(lang.t("history.export_csv"))
                        .on_click(cx.listener(|this, _, window, cx| this.export_csv(window, cx))),
                    Button::new("history-close")
                        .primary()
                        .small()
                        .label(lang.t("find.close"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HistoryEvent::Close))),
                )
                .flex_none()
                .debug_selector(|| "history-footer".into()),
            );
        widgets::modal(
            "history-backdrop",
            40.0,
            true,
            true,
            cx.listener(|_, _, _, cx| cx.emit(HistoryEvent::Close)),
            panel,
        )
    }
}
