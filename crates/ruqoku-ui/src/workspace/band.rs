//! The band round the foot of the book, with what the writer keeps an eye on:
//! whether it is saved, the characters of this session, and how far the
//! manuscript has come.

use std::num::NonZeroUsize;

use gpui_kit::accesskit::Live;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement,
    Styled, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::save_queue::SaveStatus;
use ruqoku_core::targets::TargetStatus;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::Workspace;
use super::spine::{SPINE, fold};
use crate::actions::*;
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets::{self, HoverPill};

const HEIGHT: f32 = 116.0;

impl Workspace {
    /// A pane shows another part of the text, or its caret moved.
    pub(super) fn band_looked(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// The secondary modifier is held over a name in the text (`Some`), or
    /// let go.
    pub(super) fn trace_held(&mut self, _at: Option<&ruqoku_editor::NameAt>, _cx: &mut Context<Self>) {}

    /// The session's characters, and its progress to the session target.
    pub(super) fn session_readout(&mut self, c: &Chrome, cx: &mut Context<Self>) -> (String, Option<Div>) {
        let lang = cx.lang();
        let session_count = self.project.read(cx).session_count();
        let session_target = self.project.update(cx, |p, cx| p.effective_session_target(cx)).filter(|&t| t > 0);
        match session_target {
            Some(goal) => (
                lang.t_args(
                    "status.session_target",
                    &[("n", &widgets::format_signed_int(session_count)), ("target", &lang.format_chars(goal))],
                ),
                Some(widgets::target_bar(
                    TargetStatus::progress(session_count.max(0) as usize, goal, None),
                    Some(64.0),
                    4.0,
                    c,
                )),
            ),
            None => (lang.t_args("status.session", &[("n", &widgets::format_signed_chars(lang, session_count))]), None),
        }
    }

    pub(super) fn save_indicator(status: &SaveStatus, c: &Chrome, cx: &App) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let (text, color, failing) = match status {
            SaveStatus::Saved => (lang.t("save.saved"), None, false),
            SaveStatus::Saving => (lang.t("save.saving"), None, false),
            SaveStatus::Failed(f) => (lang.t_args("save.failed", &[("error", &f.error.message(lang))]), Some(c.danger), true),
            SaveStatus::Conflict(_) => (lang.t("save.conflict"), Some(c.warning), false),
        };
        div()
            .id("save-status")
            .role(Role::Status)
            .aria_label(text.clone())
            .when(failing, |d| widgets::announce(d, Live::Assertive))
            .when_some(color, |d, color| d.text_color(color))
            .truncate()
            .child(text)
    }

    pub(super) fn render_band(&mut self, right: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let readout = self.render_readout(c, cx);
        let share = self.render_share(right, c, cx);
        div()
            .debug_selector(|| "band".into())
            .flex_none()
            .h(px(HEIGHT))
            .flex()
            .when(!right, |d| d.flex_row_reverse())
            .bg(c.obi)
            .text_color(c.obi_ink)
            .child(readout)
            .child(div().flex_1().min_w_0())
            .child(share)
            .into_any_element()
    }

    fn render_readout(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let status = self.project.read(cx).queue().status();
        let indicator = Self::save_indicator(&status, c, cx);
        let failing = matches!(status, SaveStatus::Failed(_));
        let conflict = match status {
            SaveStatus::Conflict(p) => Some(p),
            _ => None,
        };
        let ms_target = self.project.read(cx).project().manifest().targets.manuscript.map(NonZeroUsize::get);
        let manuscript = match self.manuscript_chars(cx) {
            Some(n) => match ms_target {
                Some(goal) => lang.t_args(
                    "status.manuscript_target",
                    &[("n", &i18n::format_int(n)), ("target", &lang.format_chars(goal))],
                ),
                None => lang.t_args("status.manuscript", &[("n", &lang.format_chars(n))]),
            },
            None => lang.t("status.counting"),
        };
        let (session_text, session_bar) = self.session_readout(c, cx);
        let pane = self.active_pane().clone();
        let item = pane.read(cx).item().cloned();
        let (pieces, zoom) = pane.update(cx, |p, cx| p.status_readout(c, cx));
        let warnings = item.map_or(0, |id| self.project.update(cx, |p, cx| p.warnings(&id, cx)));
        let line = || div().flex().items_center().gap_2().whitespace_nowrap();
        let mut first = line().child(indicator);
        if failing {
            first = first.child(
                widgets::text_button("save-copy", lang.t("save.copy_elsewhere"))
                    .on_click(cx.listener(|ws, _, window, cx| ws.save_copy_elsewhere(window, cx))),
            );
        }
        if let Some(path) = conflict {
            let (theirs, compare) = (path.clone(), path.clone());
            first = first
                .child(
                    widgets::text_button("conflict-mine", lang.t("save.keep_mine"))
                        .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(path.clone(), true, cx))),
                )
                .child(
                    widgets::text_button("conflict-theirs", lang.t("save.use_theirs"))
                        .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(theirs.clone(), false, cx))),
                )
                .child(
                    widgets::text_button("conflict-compare", lang.t("save.compare"))
                        .on_click(cx.listener(move |ws, _, window, cx| ws.open_compare(compare.clone(), window, cx))),
                );
        }
        if warnings > 0 {
            first = first.child(
                widgets::text_button(
                    "status-warnings",
                    lang.t_args("status.warnings", &[("n", &i18n::format_int(warnings))]),
                )
                .aria_description(lang.t("cmd.next_warning"))
                .text_color(c.obi_warning)
                .on_click(cx.listener(|ws, _, window, cx| ws.next_warning(&NextWarning, window, cx))),
            );
        }
        let session = line()
            .id("status-session")
            .role(Role::Button)
            .aria_label(session_text.clone())
            .aria_description(lang.t("cmd.open_statistics"))
            .cursor_pointer()
            .hover_pill(c)
            .child(session_text)
            .children(session_bar)
            .on_click(cx.listener(|ws, _, window, cx| ws.toggle_statistics(window, cx)));
        let manuscript = line()
            .id("status-manuscript")
            .role(Role::Button)
            .aria_label(manuscript.clone())
            .aria_description(lang.t("cmd.open_statistics"))
            .cursor_pointer()
            .hover_pill(c)
            .child(manuscript)
            .on_click(cx.listener(|ws, _, window, cx| ws.toggle_statistics(window, cx)));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(1.0))
            .pl(px(18.0))
            .pr(px(12.0))
            .ui_small()
            .child(first)
            .child(session)
            .child(manuscript)
            .when(!pieces.is_empty() || zoom.is_some(), |d| d.child(line().children(pieces).children(zoom)))
    }

    /// The end under the spine: how much of the manuscript's target is written.
    fn render_share(&mut self, right: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let target = self.project.read(cx).project().manifest().targets.manuscript.map(NonZeroUsize::get);
        let written = self.manuscript_chars(cx);
        let share = target.zip(written).map(|(goal, n)| TargetStatus::progress(n, goal, None).percent());
        div()
            .id("band-share")
            .debug_selector(|| "band-share".into())
            .role(Role::Button)
            .aria_label(lang.t("cmd.open_statistics"))
            .relative()
            .flex_none()
            .w(px(SPINE))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .cursor_pointer()
            .hover(|d| d.bg(c.obi_open))
            .child(fold(right, c))
            .child(div().ui_small().child(lang.t("root.manuscript")))
            .when_some(share, |d, share| {
                d.child(
                    div()
                        .flex()
                        .items_baseline()
                        .child(div().text_size(ruqoku_editor::scale::ARTICLE_TITLE).face(Typeface::Figures, cx).child(format!("{share}")))
                        .child(div().ui_small().child("%")),
                )
            })
            .on_click(cx.listener(|ws, _, window, cx| ws.toggle_statistics(window, cx)))
            .into_any_element()
    }
}
