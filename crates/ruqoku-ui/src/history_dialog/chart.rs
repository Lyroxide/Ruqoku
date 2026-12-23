//! The bars: what the manuscript gained or lost in each day, week or month.

use std::rc::Rc;

use gpui_kit::{
    Bounds, Context, Div, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Pixels, Point, Role, StatefulInteractiveElement, Styled, Window, canvas, div, fill, point,
    prelude::*, px, relative, size,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::writing_history::{self, Bucket, Period, Span};
use ruqoku_editor::Translate;

use super::marks::{self, Bar};
use super::words::{Words, push_option};
use super::{GUTTER, GUTTER_GAP, HistoryDialog, LINE, Shown, Spot, part, section};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets;

const HEIGHT: f32 = 132.0;

/// A bar is no wider than this, however few there are.
const WIDEST: f32 = 34.0;

/// The least a bar shows of a day something was written on.
const LEAST: f32 = 2.0;

/// The space left at each side of a bar in a place `width` wide.
fn inset(width: f32) -> f32 {
    ((width - WIDEST) / 2.0).max(1.5)
}

impl HistoryDialog {
    pub(super) fn chart(
        &self,
        shown: &Rc<Shown>,
        spot: Option<Spot>,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let period = widgets::choices(
            "history-period",
            Period::ALL.map(|p| (p, lang.t(p.key()), true)),
            self.period,
            cx,
            |this, p, _, cx| this.set_period(p, cx),
        )
        .aria_label(lang.t("history.chart"));
        let year = year_of(self.span, lang).map(|year| div().ui_small().text_color(c.muted).child(year));
        let title = div().child(widgets::section_label(lang.t("history.chart"), &c)).children(year);
        let at = match spot {
            Some(Spot::Bar(i)) => Some(i),
            _ => None,
        };
        let figures = shown.scale.figures(shown.target, (LINE + 2.0) / HEIGHT).into_iter().map(|(n, height)| {
            div()
                .absolute()
                .right_0()
                .bottom(relative(height))
                .mb(px(-LINE / 2.0))
                .whitespace_nowrap()
                .child(widgets::format_signed_int(n))
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(section(title, period))
            .child(
                div()
                    .mt(px(8.0))
                    .h(px(HEIGHT))
                    .flex()
                    .child(
                        div()
                            .flex_none()
                            .w(px(GUTTER))
                            .mr(px(GUTTER_GAP))
                            .relative()
                            .ui_count()
                            .line_height(px(LINE))
                            .text_color(c.muted)
                            .children(figures),
                    )
                    .child(self.bars(shown, at, lang, &c, window, cx)),
            )
            .child(dates(shown, lang, &c))
    }

    fn bars(
        &self,
        shown: &Rc<Shown>,
        at: Option<usize>,
        lang: Lang,
        c: &Chrome,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let n = shown.buckets.len();
        let focused = self.bars_focus.is_focused(window);
        let mark = at.and_then(|i| Some((i, shown.buckets.get(i)?))).map(|(i, bucket)| {
            let words = Words::of(bucket, shown.period, self.today, lang);
            // Over the bar, or over the chart where there is none.
            let top = if bucket.manuscript_net == 0 { 1.0 } else { shown.scale.height(bucket.manuscript_net.max(0)) };
            div()
                .id("history-bar")
                .debug_selector(|| "history-bar".into())
                .role(Role::ListBoxOption)
                .aria_label(words.name(lang))
                .aria_selected(true)
                .when(focused, |d| d.aria_active_descendant())
                .absolute()
                .top_0()
                .h_full()
                .left(relative(i as f32 / n as f32))
                .w(relative(1.0 / n as f32))
                .child(div().absolute().left(relative(0.5)).bottom(relative(top)).child(words.tip(c)))
        });
        let drawn = {
            let (shown, bounds_at, c) = (shown.clone(), self.bars_at.clone(), c.clone());
            canvas(
                move |bounds, _, _| bounds_at.set(bounds),
                move |bounds, _, window, _| paint(bounds, &shown, at, &c, window),
            )
        };
        div()
            .id("history-chart")
            .debug_selector(|| "history-chart".into())
            .role(Role::ListBox)
            .aria_label(lang.t("history.chart"))
            .a11y_synthetic_children({
                let (shown, today) = (shown.clone(), self.today);
                move |b| {
                    for (i, bucket) in shown.buckets.iter().enumerate().filter(|(i, _)| Some(*i) != at) {
                        push_option(b, i, Words::of(bucket, shown.period, today, lang).name(lang));
                    }
                }
            })
            .track_focus(&self.bars_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.bar_key(ev, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                let at = this.bar_under(ev.position);
                this.point(at.map(Spot::Bar), cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.bar = this.bar_under(ev.position).or(this.bar)),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                // The pointer may have gone straight to the other plot.
                if !over && matches!(this.pointed, Some(Spot::Bar(_))) {
                    this.point(None, cx);
                }
            }))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .when_some(shown.target, |d, target| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(relative(shown.scale.height(target as i64)))
                        .border_t_1()
                        .border_dashed()
                        .border_color(c.faint),
                )
            })
            .child(drawn.absolute().inset_0().size_full())
            .children(mark)
    }

    fn bar_under(&self, at: Point<Pixels>) -> Option<usize> {
        let bounds = self.bars_at.get();
        part((at.x - bounds.left()) / bounds.size.width, self.shown.as_ref()?.buckets.len())
    }

    fn bar_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(shown) = self.shown.clone().filter(|_| !ev.keystroke.modifiers.modified()) else { return };
        let (at, last) = (self.bar_at(&shown), shown.buckets.len().saturating_sub(1));
        let to = match ev.keystroke.key.as_str() {
            "left" => at.saturating_sub(1),
            "right" => (at + 1).min(last),
            "home" => 0,
            "end" => last,
            _ => {
                if self.turn_year(ev, cx) {
                    cx.stop_propagation();
                }
                return;
            }
        };
        cx.stop_propagation();
        self.bar = Some(to);
        cx.notify();
    }
}

/// The year of a whole one, as its heading says it.
pub(super) fn year_of(span: Span, lang: Lang) -> Option<String> {
    match span {
        Span::PastYear => None,
        Span::Year(year) => Some(lang.t_args("history.year", &[("year", &year.to_string())])),
    }
}

/// The dates under the bars.
fn dates(shown: &Shown, lang: Lang, c: &Chrome) -> Div {
    let n = shown.buckets.len() as f32;
    let ticks = writing_history::ticks(shown.period, &shown.buckets).into_iter().filter_map(|i| {
        let start = shown.buckets.get(i)?.start;
        let month = u8::from(start.month());
        let date = match shown.period {
            Period::Day => format!("{month}/{}", start.day()),
            Period::Week | Period::Month => lang.format_month_short(month),
        };
        Some(
            div()
                .absolute()
                .bottom_0()
                .left(relative((i as f32 + 0.5) / n))
                .w(px(64.0))
                .ml(px(-32.0))
                .text_center()
                .whitespace_nowrap()
                .child(date),
        )
    });
    div()
        .relative()
        .ml(px(GUTTER + GUTTER_GAP))
        .h(px(LINE + 4.0))
        .ui_count()
        .line_height(px(LINE))
        .text_color(c.muted)
        .children(ticks)
}

fn paint(bounds: Bounds<Pixels>, shown: &Shown, at: Option<usize>, c: &Chrome, window: &mut Window) {
    let width = bounds.size.width / shown.buckets.len().max(1) as f32;
    let left = |i: usize| bounds.left() + width * i as f32;
    if let Some(i) = at {
        let place = Bounds::new(point(left(i), bounds.top()), size(width, bounds.size.height));
        window.paint_quad(fill(place, c.hover));
    }
    let zero = bounds.bottom() - bounds.size.height * shown.scale.height(0);
    let line = Bounds::new(point(bounds.left(), zero - px(1.0)), size(bounds.size.width, px(1.0)));
    window.paint_quad(fill(line, c.field_edge));
    let inset = px(inset(width.as_f32()));
    for (i, bucket) in shown.buckets.iter().enumerate() {
        let Some(bar) = kind(bucket) else { continue };
        let tall = (bounds.size.height * shown.scale.share(bucket.manuscript_net.abs())).max(px(LEAST));
        let top = if bar == Bar::Cut { zero } else { zero - tall };
        let place = Bounds::new(point(left(i) + inset, top), size(width - inset * 2.0, tall));
        marks::paint_bar(place, bar, c, window);
    }
}

/// How a bar is drawn, if there is one to draw.
fn kind(bucket: &Bucket) -> Option<Bar> {
    match bucket.manuscript_net {
        0 => None,
        ..0 => Some(Bar::Cut),
        _ if bucket.met_all() => Some(Bar::Met),
        _ => Some(Bar::Short),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::count::CountBasis;
    use ruqoku_core::timestamp::parse_day;
    use ruqoku_core::writing_history::WritingHistory;

    #[test]
    fn bars_leave_room_between_them_and_never_grow_past_their_width() {
        assert_eq!(inset(27.0), 1.5);
        assert_eq!(inset(37.0), 1.5);
        assert_eq!(inset(67.0), 16.5);
    }

    #[test]
    fn a_bar_is_met_only_when_every_day_with_a_target_met_it() {
        let day = parse_day("2027-01-01").unwrap();
        let empty = WritingHistory::default().bucket(day, day, CountBasis::All);
        let bar = |net, targeted, met| Bucket { manuscript_net: net, targeted, met, ..empty };
        assert!(kind(&bar(0, 0, 0)).is_none());
        assert!(kind(&bar(900, 1, 1)) == Some(Bar::Met));
        assert!(kind(&bar(900, 7, 6)) == Some(Bar::Short));
        assert!(kind(&bar(900, 0, 0)) == Some(Bar::Short), "no target was met without one");
        assert!(kind(&bar(-900, 1, 0)) == Some(Bar::Cut));
    }
}
