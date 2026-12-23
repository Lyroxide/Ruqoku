//! What the band says in words: under the spine how much of the Manuscript is
//! written, and at the other end whether it is saved, this session, and what
//! the active pane counts.

use std::num::NonZeroUsize;

use gpui_kit::accesskit::Live;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::save_queue::SaveStatus;
use ruqoku_core::settings::BandHeight;
use ruqoku_core::targets::TargetStatus;
use ruqoku_core::warnings::Checks;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::super::spine::{SPINE, fold};
use super::super::{Workspace, WorkspaceEvent};
use super::strip::Band;
use super::trace;
use crate::actions::NextWarning;
use crate::pane::Pane;
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, over};
use crate::toolbar::fit::Ruler;
use crate::widgets;

/// What the words have beside them, inside the fill they get under the pointer.
pub(super) const PAD: f32 = 6.0;
/// The icon before some of them, and the bar of a target after others.
const ICON: f32 = 16.0;
const BAR: f32 = 64.0;
/// What stands between two of them, and between the pane's.
const GAP: f32 = 7.0;
const PIECES: f32 = 8.0;
/// The room beside the rows.
pub(super) const SIDE: f32 = 12.0;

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
        .gap(px(GAP))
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
    selected || zoomed(pane, cx) || pane.target_input().is_some() || pane.cards().is_some() || pane.viewer().is_some()
}

fn zoomed(pane: &Pane, cx: &App) -> bool {
    pane.editor().is_some_and(|e| (e.read(cx).zoom() * 100.0).round() as i32 != 100)
}

/// The room a figure takes while it grows to `most`, whatever its digits are.
fn roomy(most: usize) -> String {
    i18n::format_int(most).chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect()
}

/// [`roomy`] with its unit.
fn roomy_chars(most: usize, lang: Lang) -> String {
    lang.t_args("unit.chars", &[("n", &roomy(most))])
}

/// What a screen reader has been told about saving. The texts are saved after
/// every pause in the writing, so that they are is only news once they
/// couldn't be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Told {
    #[default]
    Nothing,
    Trouble,
    Mended,
}

impl Told {
    fn then(self, status: &SaveStatus) -> Told {
        match (status, self) {
            (SaveStatus::Failed(_) | SaveStatus::Conflict(_), _) => Told::Trouble,
            (SaveStatus::Saving, Told::Trouble) => Told::Trouble,
            (SaveStatus::Saved, Told::Trouble | Told::Mended) => Told::Mended,
            (SaveStatus::Saving | SaveStatus::Saved, _) => Told::Nothing,
        }
    }

    fn live(self, status: &SaveStatus) -> Option<Live> {
        match (status, self) {
            (SaveStatus::Failed(_) | SaveStatus::Conflict(_), _) => Some(Live::Assertive),
            (SaveStatus::Saved, Told::Mended) => Some(Live::Polite),
            _ => None,
        }
    }
}

/// The words on saving, read out when they are news.
#[derive(IntoElement)]
struct Spoken {
    words: Stateful<Div>,
    status: SaveStatus,
}

impl RenderOnce for Spoken {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let told = window.use_keyed_state("save-told", cx, |_, _| Told::default());
        let now = told.read(cx).then(&self.status);
        told.update(cx, |told, _| *told = now);
        match now.live(&self.status) {
            Some(live) => widgets::announce(self.words, live),
            None => self.words,
        }
    }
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
                    Some(BAR),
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
        let (icon, text, color) = match status {
            SaveStatus::Saved => (AssetIcon::CircleCheck, lang.t("save.saved"), None),
            SaveStatus::Saving => (AssetIcon::Loader, lang.t("save.saving"), None),
            SaveStatus::Failed(f) => {
                let text = lang.t_args("save.failed", &[("error", &f.error.message(lang))]);
                (AssetIcon::TriangleAlert, text, Some(c.danger))
            }
            SaveStatus::Conflict(_) => (AssetIcon::TriangleAlert, lang.t("save.conflict"), Some(c.warning)),
        };
        let words = div()
            .id("save-status")
            .role(Role::Status)
            .aria_label(text.clone())
            .when_some(color, |d, color| d.text_color(color))
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(GAP))
            .child(Icon::from(icon).with_size(px(ICON)).flex_none())
            .child(div().min_w_0().truncate().child(text));
        Spoken { words, status: status.clone() }
    }

    /// The room the rows need for what they come to say: figures with a
    /// digit more, a warning, a selection, a name in their place. The strip
    /// has the rest, and doesn't move with any of them.
    fn readouts_width(&mut self, tall: BandHeight, window: &Window, cx: &mut Context<Self>) -> f32 {
        let lang = cx.lang();
        let ruler = Ruler::new(window, cx);
        let pane = self.active_pane().clone();
        let ends = 2.0 * PAD;
        let (session, goal, checked) = self.project.update(cx, |p, cx| {
            let session = p.session_count().unsigned_abs() as usize;
            let checked = p.effective_assists(cx).checks(true) != Checks::default();
            (session, p.effective_session_target(cx).filter(|&t| t > 0), checked)
        });

        let saved = ["save.saved", "save.saving"].map(|key| ruler.small(&lang.t(key)));
        let mut save = ends + ICON + GAP + saved[0].max(saved[1]) + 4.0;
        if checked {
            save += 4.0 + ends + ruler.small(&lang.t_args("status.warnings", &[("n", "0")])) - SIDE;
        }
        let selected = lang.t_args("count.selection_of", &[("n", &roomy_chars(100_000, lang))]);
        // Of what stands in for the rows, this is the line that can't be cut.
        let held = ruler.small(&lang.t(trace::held_key(cx)));
        let mut widest = save.max(ends + ruler.small(&selected)).max(held);

        if tall != BandHeight::Slim {
            let n = roomy(session.max(goal.unwrap_or(0)).max(1000));
            let (text, bar) = match goal {
                Some(goal) => {
                    let target = roomy_chars(goal, lang);
                    (lang.t_args("status.session_target", &[("n", &n), ("target", &target)]), GAP + BAR)
                }
                None => (lang.t_args("status.session", &[("n", &lang.t_args("unit.chars", &[("n", &n)]))]), 0.0),
            };
            widest = widest.max(ends + ruler.small(&text) + bar);
        }
        widest = widest.max(match manuscript_target(self.project.read(cx).project().manifest()) {
            Some(goal) => {
                let n = roomy(self.manuscript_chars(cx).unwrap_or(0).max(goal));
                let target = roomy_chars(goal, lang);
                ends + ruler.small(&lang.t_args("status.manuscript_target", &[("n", &n), ("target", &target)]))
            }
            None => ends + ICON + GAP + ruler.small(&lang.t("band.set_target")),
        });
        widest.max(ends + self.pane_room(pane.read(cx), tall, &ruler, cx)).ceil()
    }

    /// The room for [`status_readout`](Pane::status_readout), which goes by
    /// what kind of thing the pane shows rather than by which.
    fn pane_room(&self, pane: &Pane, tall: BandHeight, ruler: &Ruler, cx: &App) -> f32 {
        // The name of the document in view is cut to what is left of this.
        const CONTINUOUS: f32 = 244.0;
        const VIEWER: f32 = 200.0;
        let lang = cx.lang();
        if pane.cards().is_some() {
            let counts = ["cards.n_cards", "cards.n_selected"].map(|key| lang.t_args(key, &[("n", "000")]));
            let chars = roomy_chars(100_000, lang);
            return ruler.small(&counts[0]) + ruler.small(&chars) + ruler.small(&counts[1]) + 2.0 * PIECES;
        }
        if pane.viewer().is_some() {
            return VIEWER;
        }
        let zoom = if zoomed(pane, cx) { PIECES + ICON + 4.0 + ruler.small("000%") } else { 0.0 };
        // A lower band has this row for a selection, which has its room
        // already, and for the zoom.
        if pane.editor().is_none() || tall != BandHeight::Full && zoom == 0.0 {
            return 0.0;
        }
        if pane.is_continuous() {
            return CONTINUOUS + zoom;
        }
        let target = pane.item().and_then(|id| self.project.read(cx).project().item(id)?.target);
        let Some(target) = target else { return ruler.small(&roomy_chars(10_000, lang)) + zoom };
        let counts = format!("{} / {}", roomy(target.chars()), roomy_chars(target.chars(), lang));
        let over = target.max_chars().map_or(String::new(), |_| format!(" ({})", lang.t("target.over_short")));
        ruler.small(&counts) + PIECES + BAR + PIECES + ruler.small(&format!("000%{over}")) + zoom
    }

    /// A row under another, as many as the band has room for. What the pane
    /// says of its own text comes last; on a lower band it takes a row from
    /// the others, once it is more than the text's length.
    pub(super) fn render_readouts(
        &mut self,
        tall: BandHeight,
        c: &Chrome,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = &on_band(c);
        let width = self.readouts_width(tall, window, cx);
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
            .min_w(px(width + 2.0 * SIDE))
            .px(px(SIDE))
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
            // They come and go while one types, and take the room beside the
            // rows rather than that of the strip.
            alarm(div().flex_none().ml(px(4.0)).mr(px(-SIDE)), c).child(pill(words, c).on_click(next))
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
                .child(Icon::from(AssetIcon::Target).with_size(px(ICON)))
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
    // Only the Japanese one is short enough to stand beside a figure, and only
    // beside a short one.
    let unit = if lang == Lang::Ja && text.len() <= 3 { lang.t("unit.chars_suffix") } else { String::new() };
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
            // On electronic paper only the band's own edge is drawn.
            .when(!c.eink, |d| d.child(fold(self.seen.right, c)))
            .child(if slim { label.ui_count() } else { label.ui_small() })
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .line_height(size)
                    .whitespace_nowrap()
                    .child(div().text_size(size).face(Typeface::Figures, cx).child(figure))
                    // In lines of one height the smaller text stands higher.
                    .child(div().relative().top((size - scale::SMALL) * 0.38).ui_small().child(unit)),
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
        assert_eq!(figure(None, Some(1783), false, Lang::Ja), ("1,783".into(), scale::TITLE, String::new()));
        assert_eq!(figure(None, Some(1783), false, Lang::En), ("1,783".into(), scale::TITLE, String::new()));
        let mut last = large;
        for n in [7, 1783, 17_830, 178_300, 1_783_000] {
            let (_, size, _) = figure(None, Some(n), false, Lang::Ja);
            assert!(size <= last && size >= scale::COUNT, "{n}");
            last = size;
        }
        assert_eq!(figure(Some(4800), None, false, Lang::Ja).0, "…", "while it is still counted");
    }

    #[test]
    fn saving_is_read_out_only_when_it_is_news() {
        use SaveStatus::{Saved, Saving};
        let conflict = || SaveStatus::Conflict("scene.md".into());
        let steps = [
            (Saving, None),
            (Saved, None),
            (conflict(), Some(Live::Assertive)),
            (Saving, None),
            (Saved, Some(Live::Polite)),
            (Saved, Some(Live::Polite)),
            (Saving, None),
            (Saved, None),
        ];
        let mut told = Told::default();
        for (i, (status, live)) in steps.into_iter().enumerate() {
            told = told.then(&status);
            assert_eq!(told.live(&status), live, "step {i}: {status:?}");
        }
    }
}
