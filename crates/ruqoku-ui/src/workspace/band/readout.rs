//! What the band says in words: under the spine how much of the Manuscript is
//! written, and at the other end whether it is saved, this session, and what
//! the active pane counts.

use std::num::NonZeroUsize;

use gpui_kit::accesskit::Live;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, div, prelude::*, px,
};

use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::save_queue::SaveStatus;
use ruqoku_core::settings::BandHeight;
use ruqoku_core::targets::TargetStatus;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::super::spine::{SPINE, fold};
use super::super::{Workspace, WorkspaceEvent};
use super::strip::Band;
use crate::actions::NextWarning;
use crate::pane::Pane;
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, over};
use crate::widgets;

/// What the words have beside them, inside the fill they get under the pointer.
const PAD: f32 = 6.0;
/// The readouts are at least this wide, so that the strip doesn't move with
/// every figure that grows.
const WIDTH: f32 = 256.0;

/// The interface's colours for writing on the band, which is a surface of its
/// own with its own ink.
pub(super) fn on_band(c: &Chrome) -> Chrome {
    Chrome {
        fg: c.obi_ink,
        muted: c.obi_ink,
        faint: c.obi_ink,
        accent: c.obi_ink,
        accent_text: c.obi_ink,
        success: c.obi_ink,
        warning: c.obi_warning,
        danger: c.obi_warning,
        hover: c.obi_open,
        ..c.clone()
    }
}

/// Words on the band that act as a button. A click leaves the keys where they
/// are, so that a writer who looks something up goes on typing.
pub(super) fn pill(words: Stateful<Div>, c: &Chrome) -> Stateful<Div> {
    let ground = c.obi_open;
    words
        .flex_none()
        .h(px(24.0))
        .px(px(PAD))
        .flex()
        .items_center()
        .gap(px(7.0))
        .rounded(px(4.0))
        .whitespace_nowrap()
        .tab_index(0)
        .hover(move |d| d.bg(ground))
        .focus_visible(move |d| d.bg(ground))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

/// The ground something wrong has in the dark, where its red can't be told
/// from the band's ink on the band itself.
fn alarm(d: Div, c: &Chrome) -> Div {
    d.when(c.dark && !c.eink, |d| d.rounded(px(3.0)).bg(over(c.bg.opacity(0.82), c.obi)))
}

fn row() -> Div {
    div().flex_none().w_full().h(px(26.0)).flex().items_center().whitespace_nowrap()
}

/// Whether the pane has more to say than the length of its text.
fn has_news(pane: &Pane, cx: &App) -> bool {
    let selected = pane.selection(cx).is_some_and(|s| !s.is_empty());
    let zoomed = pane.editor().is_some_and(|e| (e.read(cx).zoom() * 100.0).round() as i32 != 100);
    selected || zoomed || pane.target_input().is_some() || pane.cards().is_some() || pane.viewer().is_some()
}

impl Workspace {
    /// The session's characters, and its progress to the session target.
    pub(in crate::workspace) fn session_readout(
        &mut self,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> (String, Option<Div>) {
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

    pub(in crate::workspace) fn save_indicator(
        status: &SaveStatus,
        c: &Chrome,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let (icon, text, color, failing) = match status {
            SaveStatus::Saved => (AssetIcon::CircleCheck, lang.t("save.saved"), None, false),
            SaveStatus::Saving => (AssetIcon::Loader, lang.t("save.saving"), None, false),
            SaveStatus::Failed(f) => {
                let text = lang.t_args("save.failed", &[("error", &f.error.message(lang))]);
                (AssetIcon::TriangleAlert, text, Some(c.danger), true)
            }
            SaveStatus::Conflict(_) => (AssetIcon::TriangleAlert, lang.t("save.conflict"), Some(c.warning), false),
        };
        div()
            .id("save-status")
            .role(Role::Status)
            .aria_label(text.clone())
            .when(failing, |d| widgets::announce(d, Live::Assertive))
            .when_some(color, |d, color| d.text_color(color))
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(Icon::from(icon).with_size(px(16.0)).flex_none())
            .child(div().min_w_0().truncate().child(text))
    }

    /// A row under another, as many as the band has room for. What the pane
    /// says of its own text comes last; on a lower band it takes a row from
    /// the others, once it is more than the text's length.
    pub(super) fn render_readouts(&mut self, tall: BandHeight, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let c = &on_band(c);
        let pane = self.active_pane().clone();
        let news = has_news(pane.read(cx), cx);
        let rows = match tall {
            BandHeight::Full => vec![
                self.save_row(&pane, c, cx),
                self.session_row(c, cx),
                self.manuscript_row(c, cx),
                Self::pane_row(&pane, c, cx),
            ],
            BandHeight::Low if news => {
                vec![self.save_row(&pane, c, cx), self.manuscript_row(c, cx), Self::pane_row(&pane, c, cx)]
            }
            BandHeight::Low => {
                vec![self.save_row(&pane, c, cx), self.session_row(c, cx), self.manuscript_row(c, cx)]
            }
            BandHeight::Slim if news => vec![self.save_row(&pane, c, cx), Self::pane_row(&pane, c, cx)],
            BandHeight::Slim => vec![self.save_row(&pane, c, cx), self.manuscript_row(c, cx)],
        };
        div()
            .debug_selector(|| "band-readouts".into())
            .h_full()
            .min_w(px(WIDTH + 2.0 * 12.0))
            .px(px(12.0))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(if tall == BandHeight::Slim { 0.0 } else { 1.0 }))
            .ui_small()
            .text_color(c.fg)
            .children(rows)
    }

    /// Whether the texts are saved and what to do when they aren't, and the
    /// warnings in the one being written.
    fn save_row(&mut self, pane: &Entity<Pane>, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let status = self.project.read(cx).queue().status();
        let mut save = div().min_w_0().h(px(24.0)).px(px(PAD)).flex().items_center().gap(px(2.0));
        save = save.child(div().min_w_0().mr(px(4.0)).child(Self::save_indicator(&status, c, cx)));
        save = match status {
            SaveStatus::Saved | SaveStatus::Saving => save,
            SaveStatus::Failed(_) => alarm(save, c).child(
                pill(widgets::text_button("save-copy", lang.t("save.copy_elsewhere")), c)
                    .on_click(cx.listener(|ws, _, window, cx| ws.save_copy_elsewhere(window, cx))),
            ),
            SaveStatus::Conflict(path) => {
                let (theirs, compare) = (path.clone(), path.clone());
                alarm(save, c)
                    .child(
                        pill(widgets::text_button("conflict-mine", lang.t("save.keep_mine")), c)
                            .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(path.clone(), true, cx))),
                    )
                    .child(
                        pill(widgets::text_button("conflict-theirs", lang.t("save.use_theirs")), c)
                            .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(theirs.clone(), false, cx))),
                    )
                    .child(
                        pill(widgets::text_button("conflict-compare", lang.t("save.compare")), c)
                            .on_click(cx.listener(move |ws, _, window, cx| {
                                ws.open_compare(compare.clone(), window, cx)
                            })),
                    )
            }
        };
        let item = pane.read(cx).item().cloned();
        let warnings = item.map_or(0, |id| self.project.update(cx, |p, cx| p.warnings(&id, cx)));
        let warnings = (warnings > 0).then(|| {
            let text = lang.t_args("status.warnings", &[("n", &i18n::format_int(warnings))]);
            let words = widgets::text_button("status-warnings", text)
                .debug_selector(|| "status-warnings".into())
                .aria_description(lang.t("cmd.next_warning"))
                .text_color(c.warning);
            let next = cx.listener(|ws, _, window, cx| ws.next_warning(&NextWarning, window, cx));
            alarm(div().flex_none().ml(px(4.0)), c).child(pill(words, c).on_click(next))
        });
        row().child(save).children(warnings)
    }

    fn session_row(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let (text, bar) = self.session_readout(c, cx);
        let words = widgets::text_button("status-session", text)
            .debug_selector(|| "status-session".into())
            .aria_description(cx.t("cmd.open_statistics"));
        row().child(
            pill(words, c)
                .children(bar)
                .on_click(cx.listener(|ws, _, window, cx| ws.toggle_statistics(window, cx))),
        )
    }

    /// The Manuscript's characters against its target, or the way to set one.
    /// How many there are is under the spine then.
    fn manuscript_row(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let Some(goal) = manuscript_target(self.project.read(cx).project().manifest()) else {
            let text = lang.t("band.set_target");
            let words = div()
                .id("status-set-target")
                .debug_selector(|| "status-set-target".into())
                .role(Role::Button)
                .aria_label(text.clone())
                .cursor_pointer()
                .child(Icon::from(AssetIcon::Target).with_size(px(16.0)))
                .child(text);
            return row()
                .child(pill(words, c).on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::OpenTargets))));
        };
        let text = match self.manuscript_chars(cx) {
            Some(n) => written_of(n, goal, lang),
            None => lang.t("status.counting"),
        };
        let words = widgets::text_button("status-manuscript", text)
            .debug_selector(|| "status-manuscript".into())
            .aria_description(lang.t("cmd.open_statistics"));
        row().child(pill(words, c).on_click(cx.listener(|ws, _, window, cx| ws.toggle_statistics(window, cx))))
    }

    /// The pane's own counts and its zoom. They keep to the width the other
    /// rows make, since they change with every document and selection.
    fn pane_row(pane: &Entity<Pane>, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let (pieces, zoom) = pane.update(cx, |p, cx| p.status_readout(c, cx));
        // The fill a piece gets under the pointer goes past its words.
        let pieces =
            div().min_w_0().px(px(4.0)).mx(px(-4.0)).flex().items_center().gap_2().overflow_hidden().children(pieces);
        let zoom = zoom.map(|zoom| div().flex_none().child(zoom));
        let line = div().absolute().inset_0().px(px(PAD)).flex().items_center().gap_2().child(pieces).children(zoom);
        row().debug_selector(|| "band-pane".into()).relative().child(line)
    }
}

fn manuscript_target(manifest: &ruqoku_core::project::Manifest) -> Option<usize> {
    manifest.targets.manuscript.map(NonZeroUsize::get)
}

fn written_of(n: usize, goal: usize, lang: Lang) -> String {
    lang.t_args("status.manuscript_target", &[("n", &i18n::format_int(n)), ("target", &lang.format_chars(goal))])
}

/// The figure under the spine and how large it can be there: the part of the
/// target that is written, or the characters themselves without a target.
/// With it goes its unit, where that has room.
fn figure(target: Option<usize>, written: Option<usize>, slim: bool, lang: Lang) -> (String, gpui_kit::Pixels, String) {
    let Some(n) = written else { return ("…".into(), scale::HEADING, String::new()) };
    let large = if slim { scale::HEADING } else { scale::ARTICLE_TITLE };
    if let Some(goal) = target {
        let percent = TargetStatus::progress(n, goal, None).percent().to_string();
        let size = if percent.len() > 3 { scale::TITLE } else { large };
        return (percent, size, "%".into());
    }
    let text = i18n::format_int(n);
    // The comma counts for a digit.
    let size = match text.len() {
        0..=3 => large,
        4..=6 => scale::TITLE,
        7 => scale::SMALL,
        _ => scale::COUNT,
    };
    // Only the Japanese one is short enough to stand beside a figure.
    let unit = if lang == Lang::Ja && text.len() < 6 { lang.t("unit.chars_suffix") } else { String::new() };
    (text, size, unit)
}

impl Band {
    /// The end under the spine: how much of the Manuscript is written. It
    /// opens the key to the band.
    pub(super) fn render_share(&mut self, tall: BandHeight, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let slim = tall == BandHeight::Slim;
        let (target, written) = self.project().clone().update(cx, |p, cx| {
            (manuscript_target(p.project().manifest()), p.manuscript_count(cx))
        });
        let said = match (written, target) {
            (Some(n), Some(goal)) => written_of(n, goal, lang),
            (Some(n), None) => lang.t_args("status.manuscript", &[("n", &lang.format_chars(n))]),
            (None, _) => lang.t("status.counting"),
        };
        let (figure, size, unit) = figure(target, written, slim, lang);
        let (ground, open) = (c.obi_open, self.key.is_some());
        let tip = SharedString::from(lang.t("band.open_key"));
        let label = div().line_height(px(20.0)).child(lang.t("band.share_label"));
        div()
            .id("band-share")
            .debug_selector(|| "band-share".into())
            .role(Role::Button)
            .aria_label(said)
            .aria_description(tip.clone())
            .aria_expanded(open)
            .relative()
            .flex_none()
            .w(px(SPINE))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(if slim { 0.0 } else { 5.0 }))
            .cursor_pointer()
            .tab_index(0)
            .when(open, |d| d.bg(ground))
            .hover(move |d| d.bg(ground))
            .focus_visible(move |d| d.bg(ground))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
            .child(fold(self.seen.right, c))
            .child(if slim { label.ui_count() } else { label.ui_small() })
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .line_height(size)
                    .whitespace_nowrap()
                    .child(div().text_size(size).face(Typeface::Figures, cx).child(figure))
                    .child(div().ui_small().child(unit)),
            )
            .on_click(cx.listener(|b, _, window, cx| b.open_key(window, cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_figure_under_the_spine_gets_smaller_as_it_gets_longer() {
        let large = scale::ARTICLE_TITLE;
        assert_eq!(figure(Some(4800), Some(1783), false, Lang::Ja), ("37".into(), large, "%".into()));
        assert_eq!(figure(Some(100), Some(1234), false, Lang::Ja), ("1234".into(), scale::TITLE, "%".into()));
        assert_eq!(figure(None, Some(7), false, Lang::Ja), ("7".into(), large, "字".into()));
        assert_eq!(figure(None, Some(7), true, Lang::Ja).1, scale::HEADING);
        assert_eq!(figure(None, Some(1783), false, Lang::En), ("1,783".into(), scale::TITLE, String::new()));
        let mut last = large;
        for n in [7, 1783, 17_830, 178_300, 1_783_000] {
            let (_, size, _) = figure(None, Some(n), false, Lang::Ja);
            assert!(size <= last && size >= scale::COUNT, "{n}");
            last = size;
        }
        assert_eq!(figure(Some(4800), None, false, Lang::Ja).0, "…", "while it is still counted");
    }
}
