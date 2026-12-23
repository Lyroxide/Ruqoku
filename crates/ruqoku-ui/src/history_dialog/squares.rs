//! The year: a square for each day, as deep as the day came near its target.

use std::rc::Rc;

use gpui_kit::component::{Disableable, IconName};
use gpui_kit::{
    Bounds, Context, Div, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Pixels, Point, Role, StatefulInteractiveElement, Styled, Window, canvas, div, point, prelude::*,
    px, quad, relative, size, transparent_black,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::targets::Weekday;
use ruqoku_core::timestamp::Day;
use ruqoku_core::writing_history::{DEPTHS, MET, Period, Span, WritingHistory};
use ruqoku_editor::Translate;

use super::chart::year_of;
use super::marks;
use super::words::{Words, push_option};
use super::{GUTTER, GUTTER_GAP, HistoryDialog, LINE, Shown, Spot, part, section};
use crate::actions::{ChooserDown, ChooserUp};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

/// The space at each side of a square, which the ring round the one pointed at
/// is drawn in.
const EDGE: f32 = 1.5;

impl HistoryDialog {
    /// The squares, `room` wide.
    pub(super) fn year(
        &self,
        history: &Rc<WritingHistory>,
        shown: &Rc<Shown>,
        spot: Option<Spot>,
        room: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let (earlier, later) = (self.earlier(), self.later());
        let step = |id: &'static str, to: Option<Span>, icon: IconName, tip: &str| {
            widgets::mini_icon(id)
                .debug_selector(move || id.into())
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(span) = to {
                        this.set_span(span, cx);
                    }
                }))
                .icon_tip(icon, lang.t(tip))
        };
        let title = year_of(self.span, lang).unwrap_or_else(|| lang.t("history.calendar"));
        let title = div().child(widgets::section_label(title, &c)).when(earlier.is_some() || later.is_some(), |d| {
            d.child(
                div()
                    .flex()
                    .child(step("history-earlier", earlier, IconName::ChevronLeft, "history.earlier_year"))
                    .child(step("history-later", later, IconName::ChevronRight, "history.later_year")),
            )
        });
        let weeks = shown.squares.weeks();
        let height = (room / weeks as f32 * 7.0).round();
        let small = || div().ui_count().line_height(px(LINE)).text_color(c.muted);
        let months = shown.squares.months().into_iter().map(|(week, month)| {
            div()
                .absolute()
                .top_0()
                .left(relative(week as f32 / weeks as f32))
                .whitespace_nowrap()
                .child(lang.format_month_short(u8::from(month)))
        });
        let weekdays = Weekday::ALL.iter().enumerate().step_by(2).map(|(row, day)| {
            div()
                .absolute()
                .right_0()
                .top(relative((row as f32 + 0.5) / 7.0))
                .mt(px(-LINE / 2.0))
                .whitespace_nowrap()
                .child(lang.t(day.key()))
        });
        let at = match spot {
            Some(Spot::Day(day)) => Some(day),
            _ => None,
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(section(title, key(shown.targeted, lang, &c)))
            .child(small().ml(px(GUTTER + GUTTER_GAP)).h(px(LINE + 4.0)).relative().children(months))
            .child(
                div()
                    .h(height)
                    .flex()
                    .child(small().flex_none().w(px(GUTTER)).mr(px(GUTTER_GAP)).relative().children(weekdays))
                    .child(self.days_drawn(history, shown, at, window, cx)),
            )
    }

    fn days_drawn(
        &self,
        history: &Rc<WritingHistory>,
        shown: &Rc<Shown>,
        at: Option<Day>,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let squares = shown.squares;
        let (basis, today) = (self.basis, self.today);
        let focused = self.squares_focus.is_focused(window);
        let mark = at.and_then(|day| Some((day, squares.place(squares.index(day)?)))).map(|(day, (week, row))| {
            let words = Words::of(&history.bucket(day, day, basis), Period::Day, today, lang);
            let (across, down) = (1.0 / squares.weeks() as f32, 1.0 / 7.0);
            div()
                .id("history-day")
                .debug_selector(|| "history-day".into())
                .role(Role::ListBoxOption)
                .aria_label(words.name(lang))
                .aria_selected(true)
                .when(focused, |d| d.aria_active_descendant())
                .absolute()
                .left(relative(week as f32 * across))
                .top(relative(row as f32 * down))
                .w(relative(across))
                .h(relative(down))
                .child(div().absolute().left(relative(0.5)).top_0().child(words.tip(&c)))
        });
        let drawn = {
            let (shown, bounds_at, c) = (shown.clone(), self.squares_at.clone(), c.clone());
            canvas(
                move |bounds, _, _| bounds_at.set(bounds),
                move |bounds, _, window, _| paint(bounds, &shown, at, &c, window),
            )
        };
        div()
            .id("history-calendar")
            .debug_selector(|| "history-calendar".into())
            .role(Role::ListBox)
            .aria_label(year_of(self.span, lang).unwrap_or_else(|| lang.t("history.calendar")))
            .a11y_synthetic_children({
                let history = history.clone();
                move |b| {
                    for (i, day) in squares.days().enumerate().filter(|(_, day)| Some(*day) != at) {
                        let words = Words::of(&history.bucket(day, day, basis), Period::Day, today, lang);
                        push_option(b, i, words.name(lang));
                    }
                }
            })
            .track_focus(&self.squares_focus)
            .on_action(cx.listener(|this, _: &ChooserUp, _, cx| this.step_day(-1, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, _, cx| this.step_day(1, cx)))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.square_key(ev, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                let at = this.square_under(ev.position);
                this.point(at.map(Spot::Day), cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, _| {
                    this.day = this.square_under(ev.position).or(this.day);
                }),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                // The pointer may have gone straight to the other plot.
                if !over && matches!(this.pointed, Some(Spot::Day(_))) {
                    this.point(None, cx);
                }
            }))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(drawn.absolute().inset_0().size_full())
            .children(mark)
    }

    fn square_under(&self, at: Point<Pixels>) -> Option<Day> {
        let (bounds, squares) = (self.squares_at.get(), self.shown.as_ref()?.squares);
        let week = part((at.x - bounds.left()) / bounds.size.width, squares.weeks())?;
        squares.at(week, part((at.y - bounds.top()) / bounds.size.height, 7)?)
    }

    fn step_day(&mut self, by: i64, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else { return };
        self.day = Some(shown.squares.step(self.day_at(shown), by));
        cx.notify();
    }

    fn square_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(shown) = self.shown.clone().filter(|_| !ev.keystroke.modifiers.modified()) else { return };
        match ev.keystroke.key.as_str() {
            "left" => self.step_day(-7, cx),
            "right" => self.step_day(7, cx),
            "home" | "end" => {
                let to = if ev.keystroke.key == "home" { shown.squares.first() } else { shown.squares.last() };
                self.day = Some(to);
                cx.notify();
            }
            _ if self.turn_year(ev, cx) => {}
            _ => return,
        }
        cx.stop_propagation();
    }
}

/// What the depths of the squares mean. Where no day ever had a target, they
/// tell a day from an ordinary one.
fn key(targeted: bool, lang: Lang, c: &Chrome) -> Div {
    let (met, twice) =
        if targeted { ("history.met", "history.twice") } else { ("history.usual", "history.twice_usual") };
    let full = |depth, name: &str| {
        div().ml(px(8.0)).flex().items_center().gap(px(5.0)).child(marks::key_square(depth, c)).child(lang.t(name))
    };
    div()
        .debug_selector(|| "history-key".into())
        .flex_none()
        .flex()
        .items_center()
        .gap(px(3.0))
        .ui_count()
        .line_height(px(LINE))
        .text_color(c.muted)
        .child(div().mr(px(4.0)).child(lang.t("history.less")))
        .children((0..MET).map(|depth| marks::key_square(depth, c)))
        .child(full(MET, met))
        .child(full(DEPTHS as u8 - 1, twice))
}

/// The left or the top of a square, `step` from the ones beside it, on a whole
/// pixel of the screen, so that all of them come out the same size.
fn placed(from: f32, step: f32, index: usize, scale: f32) -> f32 {
    ((from + step * index as f32 + EDGE) * scale).round() / scale
}

/// The side of a square, in whole pixels of the screen.
fn side(across: f32, down: f32, scale: f32) -> f32 {
    ((across.min(down) - EDGE * 2.0) * scale).floor().max(1.0) / scale
}

fn paint(bounds: Bounds<Pixels>, shown: &Shown, at: Option<Day>, c: &Chrome, window: &mut Window) {
    let squares = shown.squares;
    let scale = window.scale_factor();
    let across = bounds.size.width.as_f32() / squares.weeks() as f32;
    let down = bounds.size.height.as_f32() / 7.0;
    let side = px(side(across, down, scale));
    let square = |index: usize| {
        let (week, row) = squares.place(index);
        let left = placed(bounds.left().as_f32(), across, week, scale);
        let top = placed(bounds.top().as_f32(), down, row, scale);
        Bounds::new(point(px(left), px(top)), size(side, side))
    };
    for (i, depth) in shown.depths.iter().enumerate() {
        marks::paint_square(square(i), *depth, c, window);
    }
    if let Some(i) = at.and_then(|day| squares.index(day)) {
        let ring = square(i).dilate(px(EDGE));
        let round = px(if c.eink { 2.0 } else { 4.0 });
        window.paint_quad(quad(ring, round, transparent_black(), px(EDGE), c.fg, gpui_kit::BorderStyle::Solid));
    }
}

#[cfg(test)]
mod tests {
    use super::{EDGE, placed, side};

    #[test]
    fn squares_are_all_one_size_with_a_gap_between_them() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for across in [15.04f32, 15.32, 16.98] {
                let side = side(across, across, scale);
                assert!(((side * scale).round() - side * scale).abs() < 0.001, "{side} at {scale}");
                for i in 0..53 {
                    let (this, next) = (placed(365.0, across, i, scale), placed(365.0, across, i + 1, scale));
                    let gap = next - this - side;
                    assert!(gap >= EDGE, "{gap} between squares {across} apart at {scale}");
                }
            }
        }
    }
}
