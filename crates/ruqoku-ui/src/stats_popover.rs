use std::num::NonZeroUsize;

use gpui_kit::component::button::Button;
use gpui_kit::component::{IconName, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, Role, Styled, Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::display_title;
use ruqoku_core::targets::{SessionTarget, Stats, TargetStatus};
use ruqoku_core::timestamp;
use ruqoku_editor::keymap::context::CHOOSER;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::ChooserCancel;
use crate::pane::Pane;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsEvent {
    Close,
    ResetSession,
    ConfigureTargets,
    OpenHistory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub manuscript: Option<Stats>,
    pub document: Option<Stats>,
    pub selection: Option<Stats>,
}

pub struct StatsPopover {
    project: Entity<ProjectModel>,
    pane: Entity<Pane>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<StatsEvent> for StatsPopover {}

impl Focusable for StatsPopover {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl StatsPopover {
    pub fn new(
        project: Entity<ProjectModel>,
        pane: Entity<Pane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let subs = vec![
            cx.observe(&project, |_, _, cx| cx.notify()),
            cx.observe(&pane, |_, _, cx| cx.notify()),
            cx.observe_global::<EditorConfig>(|_, cx| cx.notify()),
        ];
        focus.focus(window, cx);
        StatsPopover { project, pane, focus, _subs: subs }
    }

    pub fn snapshot(&self, cx: &mut App) -> StatsSnapshot {
        let manuscript = self.project.update(cx, |p, cx| p.manuscript_stats(cx));
        let pane = self.pane.clone();
        let (document, selection) = pane.update(cx, |p, cx| p.active_stats(cx));
        StatsSnapshot { manuscript, document, selection }
    }
}

fn status_percent(status: TargetStatus) -> u32 {
    match status {
        TargetStatus::Progress { percent, .. } | TargetStatus::Met { percent } | TargetStatus::Over { percent, .. } => {
            percent
        }
    }
}

fn status_tone(status: TargetStatus, c: &Chrome) -> gpui_kit::Hsla {
    match status {
        TargetStatus::Over { .. } => c.warning,
        TargetStatus::Met { .. } => c.success,
        TargetStatus::Progress { .. } => c.muted,
    }
}

impl Render for StatsPopover {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let reading_speed = cx.global::<EditorConfig>().settings().reading_speed;

        let snap = self.snapshot(cx);
        let basis = self.project.read(cx).project().manifest().primary_count;
        let targets = self.project.read(cx).project().manifest().targets.clone();
        let session_net = self.project.read(cx).session_count(cx);
        let (other_net, added, deleted, active_secs) = {
            let s = self.project.read(cx).session();
            (
                s.other_net().primary(basis),
                s.added().primary(basis),
                s.deleted().primary(basis),
                s.active_secs(),
            )
        };
        let remaining_days = self.project.read(cx).remaining_writing_days(cx);
        let daily_needed = self.project.update(cx, |p, cx| p.daily_needed(cx));
        let effective_session = self.project.update(cx, |p, cx| p.effective_session_target(cx)).filter(|&t| t > 0);

        let doc_target_info = {
            let item = self.pane.read(cx).item().cloned();
            item.and_then(|id| {
                let target = self.project.read(cx).project().item(&id)?.target?;
                let title = self
                    .project
                    .read(cx)
                    .project()
                    .item(&id)
                    .map(|it| display_title(it, lang))
                    .unwrap_or_default();
                let current = self.project.update(cx, |p, cx| p.counts(&id, cx)).map(|c| c.primary(basis))?;
                Some((title, current, target))
            })
        };

        let has_doc = snap.document.is_some();
        let has_sel = snap.selection.is_some();
        let card_width = if has_sel { 500.0 } else { 420.0 };

        let col_cell = |text: String, muted: bool| {
            div()
                .w(px(92.0))
                .flex_none()
                .text_right()
                .truncate()
                .when(muted, |d| d.text_color(c.muted))
                .child(text)
        };

        let table_header = div()
            .flex()
            .items_center()
            .gap_2()
            .pb_1()
            .border_b_1()
            .border_color(c.border)
            .ui_small()
            .text_color(c.muted)
            .child(div().flex_1().min_w_0())
            .child(col_cell(lang.t("root.manuscript"), true))
            .when(has_doc, |d| d.child(col_cell(lang.t("stats.current_doc"), true)))
            .when(has_sel, |d| d.child(col_cell(lang.t("stats.selection"), true)));

        let dash = "—".to_string();
        let metric_row = |label: String, ms: String, doc: Option<String>, sel: Option<String>| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .py_0p5()
                .ui_body()
                .child(div().flex_1().min_w_0().text_color(c.muted).child(label))
                .child(col_cell(ms, false))
                .when(has_doc, |d| d.child(col_cell(doc.unwrap_or_else(|| dash.clone()), false)))
                .when(has_sel, |d| d.child(col_cell(sel.unwrap_or_else(|| dash.clone()), false)))
        };

        let fmt_opt = |s: Option<Stats>, f: fn(Stats) -> String| s.map(f).unwrap_or_else(|| "—".into());
        let pages_str = |s: Stats| lang.t_args("unit.pages", &[("n", &i18n::format_int(s.counts.paper_pages()))]);
        let reading_str =
            |s: Stats| lang.t_args("unit.minutes", &[("n", &i18n::format_int(s.reading_minutes(reading_speed)))]);

        let table = div()
            .flex()
            .flex_col()
            .child(table_header)
            .child(metric_row(
                lang.t("count.no_whitespace"),
                fmt_opt(snap.manuscript, |s| i18n::format_int(s.counts.no_whitespace)),
                snap.document.map(|s| i18n::format_int(s.counts.no_whitespace)),
                snap.selection.map(|s| i18n::format_int(s.counts.no_whitespace)),
            ))
            .child(metric_row(
                lang.t("count.all"),
                fmt_opt(snap.manuscript, |s| i18n::format_int(s.counts.all)),
                snap.document.map(|s| i18n::format_int(s.counts.all)),
                snap.selection.map(|s| i18n::format_int(s.counts.all)),
            ))
            .child(metric_row(
                lang.t("count.paragraphs"),
                fmt_opt(snap.manuscript, |s| i18n::format_int(s.counts.paragraphs)),
                snap.document.map(|s| i18n::format_int(s.counts.paragraphs)),
                snap.selection.map(|s| i18n::format_int(s.counts.paragraphs)),
            ))
            .child(metric_row(
                lang.t("count.paper"),
                snap.manuscript.map(pages_str).unwrap_or_else(|| "—".into()),
                snap.document.map(pages_str),
                snap.selection.map(pages_str),
            ))
            .child(metric_row(
                lang.t("stats.documents"),
                fmt_opt(snap.manuscript, |s| i18n::format_int(s.documents)),
                snap.document.map(|s| i18n::format_int(s.documents)),
                None,
            ))
            .child(metric_row(
                lang.t("stats.avg_doc_length"),
                snap.manuscript.map(|s| i18n::format_int(s.avg_doc_length(basis))).unwrap_or_else(|| "—".into()),
                snap.document.filter(|s| s.documents > 1).map(|s| i18n::format_int(s.avg_doc_length(basis))),
                None,
            ))
            .child(metric_row(
                lang.t("count.reading"),
                snap.manuscript.map(reading_str).unwrap_or_else(|| "—".into()),
                snap.document.map(reading_str),
                snap.selection.map(reading_str),
            ));

        let mut target_blocks: Vec<AnyElement> = Vec::new();

        if let Some(goal) = targets.manuscript.map(NonZeroUsize::get) {
            let cur = snap.manuscript.map_or(0, |s| s.counts.primary(basis));
            let status = TargetStatus::progress(cur, goal, None);
            let percent = status_percent(status);
            let tone = status_tone(status, &c);
            let deadline_note: Option<(String, bool)> = targets.deadline.map(|dl| {
                let date = timestamp::format_day(dl);
                match remaining_days {
                    None => (lang.t_args("target.deadline_passed", &[("date", &date)]), true),
                    Some(_) if cur >= goal => (lang.t_args("target.deadline_met", &[("date", &date)]), false),
                    Some(0) => (lang.t_args("target.deadline_no_days", &[("date", &date)]), true),
                    Some(days) => {
                        let daily = daily_needed.unwrap_or(0);
                        (
                            lang.t_args(
                                "target.deadline_pace",
                                &[
                                    ("date", &date),
                                    ("days", &i18n::format_int(days)),
                                    ("daily", &lang.format_chars(daily)),
                                ],
                            ),
                            false,
                        )
                    }
                }
            });
            target_blocks.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .ui_body()
                            .child(div().text_color(c.fg).child(lang.t("target.manuscript")))
                            .child(
                                div().text_color(tone).child(format!(
                                    "{} / {} ({percent}%)",
                                    i18n::format_int(cur),
                                    lang.format_chars(goal)
                                )),
                            ),
                    )
                    .child(widgets::target_bar(status, None, 6.0, &c))
                    .when_some(deadline_note, |d, (note, warn)| {
                        d.child(div().ui_small().text_color(if warn { c.warning } else { c.muted }).child(note))
                    })
                    .into_any_element(),
            );
        }

        let session_is_daily = targets.session == Some(SessionTarget::Daily);
        let session_title = if session_is_daily {
            format!("{} {}", lang.t("target.session"), lang.t("target.daily_badge"))
        } else {
            lang.t("target.session")
        };
        let (session_readout, session_bar): (AnyElement, Option<AnyElement>) = match effective_session {
            Some(goal) => {
                let status = TargetStatus::progress(session_net.max(0) as usize, goal, None);
                let percent = status_percent(status);
                let tone = status_tone(status, &c);
                let text = format!(
                    "{} / {} ({percent}%)",
                    widgets::format_signed_int(session_net),
                    lang.format_chars(goal)
                );
                (
                    div().ui_body().text_color(tone).child(text).into_any_element(),
                    Some(widgets::target_bar(status, None, 6.0, &c).into_any_element()),
                )
            }
            None => (
                div()
                    .ui_body()
                    .text_color(c.fg)
                    .child(widgets::format_signed_chars(lang, session_net))
                    .into_any_element(),
                None,
            ),
        };
        let added_deleted = lang.t_args(
            "stats.added_deleted",
            &[("added", &i18n::format_int(added)), ("deleted", &i18n::format_int(deleted))],
        );
        let active_label =
            lang.t_args("stats.active_time", &[("time", &widgets::format_active_time(active_secs, lang))]);
        let other_label = (other_net != 0).then(|| {
            lang.t_args("stats.outside_manuscript", &[("n", &widgets::format_signed_chars(lang, other_net))])
        });
        target_blocks.push(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .py_0p5()
                        .child(div().ui_body().text_color(c.fg).child(session_title))
                        // On the figures' edge, as every count above it.
                        .child(session_readout),
                )
                .children(session_bar)
                // What the session holds, and beside it the button that
                // starts it again, under the figure rather than pushing it in.
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_3()
                                .ui_small()
                                .text_color(c.muted)
                                .child(added_deleted)
                                .child(active_label)
                                .children(other_label),
                        )
                        .child(
                            Button::new("stats-reset-session")
                                .small()
                                .label(lang.t("cmd.reset_session"))
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(StatsEvent::ResetSession))),
                        ),
                )
                .into_any_element(),
        );

        if let Some((title, cur, dt)) = doc_target_info {
            let status = TargetStatus::progress(cur, dt.chars(), dt.max_chars());
            let percent = status_percent(status);
            let tone = status_tone(status, &c);
            let over_note = match status {
                TargetStatus::Over { max, .. } => {
                    Some(lang.t_args("target.over_limit", &[("max", &lang.format_chars(max))]))
                }
                _ => None,
            };
            target_blocks.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .py_0p5()
                            .ui_body()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(c.fg)
                                    .child(format!("{} — {title}", lang.t("target.document"))),
                            )
                            .child(
                                div().flex_none().text_color(tone).child(format!(
                                    "{} / {} ({percent}%)",
                                    i18n::format_int(cur),
                                    lang.format_chars(dt.chars())
                                )),
                            ),
                    )
                    .child(widgets::target_bar(status, None, 6.0, &c))
                    .when_some(over_note, |d, note| d.child(div().ui_small().text_color(c.warning).child(note)))
                    .into_any_element(),
            );
        }

        let card = div()
            .id("stats-popover")
            .role(Role::Dialog)
            .aria_label(lang.t("cmd.open_statistics"))
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(StatsEvent::Close)))
            .occlude()
            .absolute()
            .bottom(px(34.0))
            .left(px(12.0))
            .w(px(card_width))
            .max_h(px(620.0))
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .text_color(c.fg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    // A dialog's heading, as the history and export dialogs
                    // it opens have.
                    .child(widgets::strong(div().ui_heading()).child(lang.t("cmd.open_statistics")))
                    .child(
                        crate::widgets::bar_icon("stats-close")
                            // Its inset drawn back, as a dialog's × stands
                            // over the edge its content keeps.
                            .mr(px(-8.0))
                            .icon_tip(IconName::Close, lang.t("find.close"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(StatsEvent::Close))),
                    ),
            )
            .child(table)
            // As far below its rule as the figures' last row stands above it:
            // the card's gap, and the half-step each row of figures keeps.
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(target_blocks),
            )
            // Buttons as a dialog's footer has them, ending on the figures'
            // edge.
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.border)
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("stats-writing-history")
                            .small()
                            .label(lang.t("cmd.open_writing_history"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(StatsEvent::OpenHistory))),
                    )
                    .child(
                        Button::new("stats-configure-targets")
                            .small()
                            .label(lang.t("stats.configure_targets"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(StatsEvent::ConfigureTargets))),
                    ),
            );

        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("stats-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(StatsEvent::Close))),
            )
            .child(card)
    }
}
