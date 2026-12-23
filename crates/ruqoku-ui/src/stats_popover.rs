use std::num::NonZeroUsize;

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, Role, Stateful, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::*,
    px,
};

use ruqoku_core::count::CountBasis;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::display_title;
use ruqoku_core::targets::{SessionTarget, Stats, TargetStatus};
use ruqoku_core::timestamp::{self, Day};
use ruqoku_editor::keymap::context::CHOOSER;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::ChooserCancel;
use crate::pane::Pane;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets;

const WIDTH: f32 = 348.0;
/// A column of figures.
const COLUMN: f32 = 84.0;
/// What the card keeps from the band and from the window's edges.
const AWAY: f32 = 8.0;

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
    /// The figures it was opened from are at the left end of the band, and
    /// this is how tall the band is.
    left: bool,
    foot: f32,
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
        StatsPopover { project, pane, focus, left: true, foot: 0.0, _subs: subs }
    }

    /// Where the card stands: over what takes `foot` of the window's lower
    /// edge, at the end where the band has its figures.
    pub(crate) fn stand(&mut self, left: bool, foot: f32) {
        (self.left, self.foot) = (left, foot);
    }

    pub fn snapshot(&self, cx: &mut App) -> StatsSnapshot {
        let manuscript = self.project.update(cx, |p, cx| p.manuscript_stats(cx));
        let pane = self.pane.clone();
        let (document, selection) = pane.update(cx, |p, cx| p.active_stats(cx));
        StatsSnapshot { manuscript, document, selection }
    }
}

/// The note under a deadline and whether it warns: passed, met, out of
/// writing days, or the pace that meets it.
pub(crate) fn deadline_note(
    lang: Lang,
    deadline: Day,
    remaining_days: Option<usize>,
    met: bool,
    daily_needed: Option<usize>,
) -> (String, bool) {
    let date = timestamp::format_day(deadline);
    match remaining_days {
        None => (lang.t_args("target.deadline_passed", &[("date", &date)]), true),
        Some(_) if met => (lang.t_args("target.deadline_met", &[("date", &date)]), false),
        Some(0) => (lang.t_args("target.deadline_no_days", &[("date", &date)]), true),
        Some(days) => {
            let daily = daily_needed.unwrap_or(0);
            (
                lang.t_args(
                    "target.deadline_pace",
                    &[("date", &date), ("days", &i18n::format_int(days)), ("daily", &lang.format_chars(daily))],
                ),
                false,
            )
        }
    }
}

/// Counts side by side: the open document's, those of what is selected in it,
/// and the Manuscript's.
fn table(snap: &StatsSnapshot, basis: CountBasis, reading_speed: u32, lang: Lang, c: &Chrome) -> Div {
    type Figure<'a> = &'a dyn Fn(Stats) -> String;
    let document = snap.document.map(|s| (lang.t("stats.current_doc"), Some(s)));
    let selection = snap.selection.map(|s| (lang.t("stats.selection"), Some(s)));
    // The Manuscript has its column while it is still counted.
    let manuscript = Some((lang.t("root.manuscript"), snap.manuscript));
    let columns: Vec<_> = [document, selection, manuscript].into_iter().flatten().collect();
    let last = columns.len() - 1;

    let pages = |s: Stats| lang.t_args("unit.pages", &[("n", &i18n::format_int(s.counts.paper_pages()))]);
    let minutes =
        |s: Stats| lang.t_args("unit.minutes", &[("n", &i18n::format_int(s.reading_minutes(reading_speed)))]);
    // The last two say nothing of a single document or a part of one.
    let rows: [(&'static str, bool, Figure<'_>); 6] = [
        ("count.chars", true, &|s: Stats| i18n::format_int(s.counts.primary(basis))),
        ("count.paragraphs", true, &|s: Stats| i18n::format_int(s.counts.paragraphs)),
        ("count.paper", true, &pages),
        ("count.reading", true, &minutes),
        ("stats.documents", false, &|s: Stats| i18n::format_int(s.documents)),
        ("stats.avg_doc_length", false, &|s: Stats| i18n::format_int(s.avg_doc_length(basis))),
    ];
    let cell = |text: String| div().flex_none().w(px(COLUMN)).text_right().truncate().child(text);
    let head = div()
        .flex()
        .justify_end()
        .ui_small()
        .text_color(c.muted)
        .children(columns.iter().map(|(name, _)| cell(name.clone())));
    let rows = rows.into_iter().map(|(key, always, figure)| {
        let figures: Vec<String> = columns
            .iter()
            .enumerate()
            .map(|(i, (_, stats))| match stats {
                Some(s) if always || i == last || s.documents > 1 => figure(*s),
                Some(_) => String::new(),
                None => "—".into(),
            })
            .collect();
        let named = columns.iter().zip(&figures).filter(|(_, figure)| !figure.is_empty());
        let said: Vec<String> = named.map(|((name, _), figure)| format!("{name} {figure}")).collect();
        let label = lang.t(key);
        div()
            .id(key)
            .role(Role::Label)
            .aria_value(format!("{label}: {}", said.join(&lang.t("common.list_sep"))))
            .flex()
            .items_center()
            .py(px(3.0))
            .child(div().flex_1().min_w_0().truncate().text_color(c.muted).child(label))
            .children(figures.into_iter().map(cell))
    });
    div().flex().flex_col().child(head).children(rows)
}

/// What is written against a target: the figure across from its name, and
/// under them how far it has come.
fn against(name: String, figure: Div, status: Option<TargetStatus>, c: &Chrome) -> Div {
    let percent = status.map(|s| div().flex_none().ui_small().text_color(c.muted).child(format!("{}%", s.percent())));
    let line = div()
        .flex()
        .items_baseline()
        .gap(px(8.0))
        .py(px(3.0))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(figure.flex_none())
        .children(percent);
    div().flex().flex_col().gap(px(4.0)).child(line).children(status.map(|s| widgets::target_bar(s, None, 4.0, c)))
}

/// A figure on its way to a target, coloured once it is there or past it.
fn of(current: String, goal: usize, status: TargetStatus, lang: Lang, c: &Chrome) -> Div {
    let ink = match status {
        TargetStatus::Progress { .. } => c.fg,
        TargetStatus::Met { .. } | TargetStatus::Over { .. } => widgets::target_tone(status, c),
    };
    div().text_color(ink).child(format!("{current} / {}", lang.format_chars(goal)))
}

fn rule(c: &Chrome) -> Div {
    div().flex_none().h(px(1.0)).my(px(4.0)).bg(c.border)
}

impl StatsPopover {
    fn session(&self, basis: CountBasis, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let (goal, daily) = self.project.update(cx, |p, cx| {
            let daily = p.project().manifest().targets.session == Some(SessionTarget::Daily);
            (p.effective_session_target(cx).filter(|&t| t > 0), daily)
        });
        let p = self.project.read(cx);
        let (net, s) = (p.session_count(), p.session());
        let name = if daily {
            format!("{} {}", lang.t("target.session"), lang.t("target.daily_badge"))
        } else {
            lang.t("target.session")
        };
        let (figure, status) = match goal {
            Some(goal) => {
                let status = TargetStatus::progress(net.max(0) as usize, goal, None);
                (of(widgets::format_signed_int(net), goal, status, lang, c), Some(status))
            }
            None => (div().child(widgets::format_signed_chars(lang, net)), None),
        };
        let time = widgets::format_active_time(s.active_secs(), lang);
        let added = i18n::format_int(s.added().primary(basis));
        let deleted = i18n::format_int(s.deleted().primary(basis));
        let outside = Some(s.other_net().primary(basis))
            .filter(|n| *n != 0)
            .map(|n| lang.t_args("stats.outside_manuscript", &[("n", &widgets::format_signed_chars(lang, n))]));
        let remarks = div()
            .flex()
            .flex_wrap()
            .gap_x(px(14.0))
            .ui_small()
            .text_color(c.muted)
            .child(lang.t_args("stats.active_time", &[("time", &time)]))
            .child(lang.t_args("stats.added_deleted", &[("added", &added), ("deleted", &deleted)]))
            .children(outside);
        against(name, figure, status, c).child(remarks)
    }

    fn manuscript(&self, stats: Option<Stats>, basis: CountBasis, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let name = lang.t("target.manuscript");
        let (goal, deadline) = {
            let targets = &self.project.read(cx).project().manifest().targets;
            (targets.manuscript.map(NonZeroUsize::get), targets.deadline)
        };
        let Some(goal) = goal else {
            return against(name, div().text_color(c.muted).child(lang.t("target.no_max")), None, c);
        };
        let current = stats.map_or(0, |s| s.counts.primary(basis));
        let status = TargetStatus::progress(current, goal, None);
        let days = self.project.read(cx).remaining_writing_days(cx);
        let daily = self.project.update(cx, |p, cx| p.daily_needed(cx));
        let note = deadline.map(|day| deadline_note(lang, day, days, current >= goal, daily));
        let note = note.map(|(note, warns)| {
            div().ui_small().text_color(if warns { c.warning } else { c.muted }).child(note)
        });
        against(name, of(i18n::format_int(current), goal, status, lang, c), Some(status), c).children(note)
    }

    /// The open document's own target, if it has one.
    fn document(&self, basis: CountBasis, c: &Chrome, cx: &mut Context<Self>) -> Option<Div> {
        let lang = cx.lang();
        let id = self.pane.read(cx).item().cloned()?;
        let item = self.project.read(cx).project().item(&id)?;
        let (target, title) = (item.target?, display_title(item, lang));
        let current = self.project.update(cx, |p, cx| p.counts(&id, cx))?.primary(basis);
        let status = TargetStatus::progress(current, target.chars(), target.max_chars());
        let over = match status {
            TargetStatus::Over { max, .. } => {
                let note = lang.t_args("target.over_limit", &[("max", &lang.format_chars(max))]);
                Some(div().ui_small().text_color(c.warning).child(note))
            }
            _ => None,
        };
        let name = format!("{} — {title}", lang.t("target.document"));
        let figure = of(i18n::format_int(current), target.chars(), status, lang, c);
        Some(against(name, figure, Some(status), c).children(over))
    }

    fn way(id: &'static str, text: String, ev: StatsEvent, c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        widgets::text_link(id, text, c)
            .debug_selector(move || id.into())
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ev)))
    }
}

impl Render for StatsPopover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = &chrome(cx);
        let reading_speed = cx.global::<EditorConfig>().settings().reading_speed;
        let snap = self.snapshot(cx);
        let basis = self.project.read(cx).project().manifest().primary_count;
        let width = if snap.selection.is_some() { WIDTH + COLUMN } else { WIDTH };
        let room = window.viewport_size().height - px(self.foot + 2.0 * AWAY);
        let (history, targets) = (lang.t("cmd.open_writing_history"), lang.t("stats.configure_targets"));
        let ways = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .ml(px(-6.0))
            .child(Self::way("stats-writing-history", history, StatsEvent::OpenHistory, c, cx))
            .child(Self::way("stats-configure-targets", targets, StatsEvent::ConfigureTargets, c, cx))
            .child(Self::way("stats-reset-session", lang.t("cmd.reset_session"), StatsEvent::ResetSession, c, cx));
        let card = div()
            .id("stats-popover")
            .debug_selector(|| "stats-popover".into())
            .role(Role::Dialog)
            .aria_label(lang.t("cmd.open_statistics"))
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(StatsEvent::Close)))
            .occlude()
            .overflow_y_scroll();
        let card = widgets::lifted(card, c)
            .absolute()
            .bottom(px(self.foot + AWAY))
            .when_else(self.left, |d| d.left(px(AWAY)), |d| d.right(px(AWAY)))
            .w(px(width))
            .max_h(room.max(px(0.0)))
            .px(px(16.0))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .ui_body()
            .child(widgets::section_label(lang.t("cmd.open_statistics"), c))
            .child(table(&snap, basis, reading_speed, lang, c))
            .child(rule(c))
            .child(self.session(basis, c, cx))
            .child(self.manuscript(snap.manuscript, basis, c, cx))
            .children(self.document(basis, c, cx))
            .child(rule(c))
            .child(ways);
        let backdrop = div()
            .id("stats-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(StatsEvent::Close)));
        div().absolute().inset_0().child(backdrop).child(card)
    }
}
