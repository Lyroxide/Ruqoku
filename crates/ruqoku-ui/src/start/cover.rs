//! The jacket laid open: the front with the app's label, the spine, the back
//! with the barcodes, and the obi round the foot of all three.

use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, BoxShadow, Context, Div, ElementId, Hsla, IntoElement, ParentElement, Pixels, Role, SharedString,
    Styled, Window, black, div, img, linear_color_stop, linear_gradient, prelude::*, px,
};

use ruqoku_core::i18n::{Lang, format_int};
use ruqoku_core::targets::TargetStatus;
use ruqoku_core::text::grapheme_boundaries;
use ruqoku_editor::{Tategaki, Translate, Typeface, Typeset, tategaki};

use super::room::{Room, SPINE, STRIP};
use super::setting::{Hand, side_by_side};
use super::{StartScreen, copy, label, new_project, shelf};
use crate::actions::{OpenSettings, UserGuide};
use crate::app;
use crate::motion::Timeline;
use crate::theme::{self, Chrome, Jacket, chrome};
use crate::widgets::{self, IconButton};
use crate::workspace::band;

/// What is on the spine of every book here until it has a name.
const PUBLISHER: &str = "鏤刻";
/// The spine of the editor's window, which this one's becomes.
const EDITOR_SPINE: f32 = crate::workspace::SPINE;
/// The most of a title that goes on the spine.
const ON_SPINE: usize = 12;

/// A title being typed, on the label.
const NAME: Hand = Hand { face: Typeface::SerifBold, leading: 1.18, spacing: 0.0 };
const NAME_SIZES: [f32; 8] = [64.0, 54.0, 46.0, 38.0, 32.0, 26.0, 21.0, 18.0];

/// Where the parts are while the jacket arrives or is folded away.
#[derive(Clone, Copy)]
pub(super) struct Pose {
    /// How much of its height the obi has still to come up.
    below: f32,
    /// How large the seal is, and how much of its ink has come out.
    seal: (f32, f32),
    /// How far the bubble has popped up.
    burst: f32,
    folding: Option<Folding>,
}

#[derive(Clone, Copy)]
struct Folding {
    /// How far the obi and the spine are on their way to the editor's.
    moved: f32,
    /// How much is left to see of what stands on the obi, and of the jacket.
    words: f32,
    pictures: f32,
    /// How far the ground has turned into the page.
    page: f32,
    /// The editor has the spine of a vertical book on the right.
    vertical: bool,
}

impl Pose {
    /// The obi is slipped on, the seal pressed, and the bubble stuck on.
    pub fn arriving(t: Timeline) -> Pose {
        let press = t.at(560.0, 340.0, |t| t);
        let ease = cubic_bezier(0.3, 0.0, 0.2, 1.0);
        // Down a little past the paper, and up again.
        let seal = if press < 0.7 {
            let down = ease(press / 0.7);
            (1.35 - 0.365 * down, down)
        } else {
            (0.985 + 0.015 * ease((press - 0.7) / 0.3), 1.0)
        };
        Pose {
            below: 1.0 - t.at(80.0, 620.0, cubic_bezier(0.2, 0.8, 0.25, 1.0)),
            seal,
            burst: t.at(740.0, 300.0, |t| t),
            folding: None,
        }
    }

    /// The back is folded away, and the obi goes down to the band's height.
    pub fn leaving(t: Timeline, vertical: bool) -> Pose {
        let fade = |delay, span| t.at(delay, span, cubic_bezier(0.25, 0.1, 0.25, 1.0));
        let folding = Folding {
            moved: t.at(0.0, 460.0, cubic_bezier(0.4, 0.0, 0.15, 1.0)),
            words: 1.0 - fade(0.0, 160.0),
            pictures: 1.0 - fade(120.0, 300.0),
            page: fade(140.0, 300.0),
            vertical,
        };
        Pose { folding: Some(folding), ..Pose::arriving(Timeline::ARRIVED) }
    }
}

pub(super) fn jacket(s: &StartScreen, room: Room, pose: Pose, window: &Window, cx: &mut Context<StartScreen>) -> Div {
    let c = chrome(cx);
    let (j, worn) = theme::jacket(cx);
    let room = &room;
    let folding = pose.folding;
    let pictures = folding.map_or(1.0, |f| f.pictures);
    let ground = folding.map_or(j.ground, |f| widgets::blend_hsla(j.ground, c.bg, f.page));
    let (half, spine) = (room.px(room.half()), room.px(SPINE));
    // From the obi's height to the band's, and from this spine to the editor's.
    let moved = folding.map_or(0.0, |f| f.moved);
    let on_the_way = |from: f32, to: f32| px((from + (to - from) * moved).round());
    let obi = on_the_way(room.px(room.obi).as_f32(), band::height(window, cx));
    let open = div().absolute().top_0().bottom(room.px(room.obi)).opacity(pictures);
    let front = open.left_0().w(half).child(front(s, room, &j, &pose, &c, cx));
    let base = div()
        .debug_selector(|| "cover".into())
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(ground)
        .child(div().absolute().inset_0().opacity(pictures).child(s.art.element(&worn, *room, &j)))
        .child(front);
    let base = if room.front_only() {
        base
    } else {
        let left = if folding.is_some_and(|f| f.vertical) { room.w * room.k - EDITOR_SPINE } else { 0.0 };
        let back = div().absolute().top_0().bottom(room.px(room.obi)).opacity(pictures);
        let back = back.right_0().left(half + spine).children(s.label().map(|l| label::element(l, room, &j, cx)));
        base.child(back).child(
            jacket_spine(s, room, &j, &c, cx)
                .absolute()
                .top_0()
                .bottom(obi)
                .left(on_the_way(half.as_f32(), left))
                .w(on_the_way(spine.as_f32(), EDITOR_SPINE)),
        )
    };
    base.child(
        round_the_foot(s, room, &j, &pose, &c, cx)
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(-(1.02 * pose.below * obi.as_f32()).round()))
            .h(obi),
    )
}

/// What is printed on paper of its own and lies on the jacket.
pub(super) fn paper<E: Styled>(e: E, j: &Jacket, eink: bool) -> E {
    let e = e.bg(j.label).text_color(j.label_ink);
    if eink {
        e.border(px(1.5)).border_color(j.label_ink)
    } else {
        e.shadow(vec![BoxShadow::new(px(0.0), px(2.0), black().opacity(0.18)).blur_radius(px(10.0))])
    }
}

/// The front, with the label of the app or, while a book is being named, the
/// book's own.
fn front(
    s: &StartScreen,
    room: &Room,
    j: &Jacket,
    pose: &Pose,
    c: &Chrome,
    cx: &mut Context<StartScreen>,
) -> AnyElement {
    let over = if room.low() { 0.0 } else { 14.0 };
    let tall = if room.low() { room.open() - 48.0 } else { (room.open() - over - 76.0).min(500.0) };
    let label = match s.typed(cx) {
        Some(title) => named(&title, tall, room, j, c, cx),
        None => sealed(tall, room.open() - over, room, j, pose.seal, c, cx),
    };
    div()
        .size_full()
        .pt(room.px(over))
        .flex()
        .items_center()
        .justify_center()
        .child(label)
        .into_any_element()
}

/// A label double ruled as on a stitched book, `tall` with its edge.
fn plate(tall: f32, room: &Room, j: &Jacket, c: &Chrome) -> Div {
    let rule = |inset: f32, width: f32| {
        div().absolute().inset(room.px(inset)).border(room.px(width)).border_color(j.label_ink)
    };
    paper(div(), j, c.eink).relative().flex_none().h(room.px(tall)).child(rule(8.0, 3.0)).child(rule(14.0, 1.0))
}

/// The app's: its seal, how that is read, and what the app is for.
fn sealed(tall: f32, open: f32, room: &Room, j: &Jacket, seal: (f32, f32), c: &Chrome, cx: &App) -> Div {
    let (size, ink) = seal;
    let inner = tall - 56.0;
    let (w, h) = (inner / 2.0, inner);
    let seal = img(app::SEAL)
        .absolute()
        .left(room.px((w - w * size) / 2.0))
        .top(room.px((h - h * size) / 2.0))
        .w(room.px(w * size))
        .h(room.px(h * size))
        .opacity(ink)
        .grayscale(c.eink);
    let reading = |kana: &'static str, middle: f32| {
        let n = kana.chars().count() as f32;
        let long = 18.0 * (n + 0.3 * (n - 1.0));
        tategaki(kana)
            .face(Typeface::Serif)
            .em(room.em(18.0))
            .pitch(room.px(18.0))
            .spacing(0.3)
            .columns(1)
            .absolute()
            .left(room.px(w + 5.0))
            .top(room.px(middle - long / 2.0))
    };
    let tagline = Lang::Ja.t("app.tagline");
    let n = tagline.chars().count().max(2) as f32;
    // From the top of the seal to its foot.
    let long = inner - 6.0;
    let em = (0.036 * open).clamp(15.0, 23.0).min(long / n);
    let line = tategaki(tagline)
        .id("cover-tagline")
        .face(Typeface::Serif)
        .em(room.em(em))
        .pitch(room.px(em * 1.4))
        .spacing(((long / em - n) / (n - 1.0)).max(0.0))
        .columns(1)
        .mt(room.px(3.0));
    plate(tall, room, j, c)
        .flex()
        .flex_row_reverse()
        .items_start()
        .gap(room.px(18.0))
        .py(room.px(28.0))
        .pl(room.px(28.0))
        .pr(room.px(50.0))
        .child(
            div()
                .id("cover-seal")
                .role(Role::Image)
                .aria_label(cx.t("app.name"))
                .relative()
                .flex_none()
                .w(room.px(w))
                .h(room.px(h))
                .child(seal)
                .child(reading("る", 0.25 * h))
                .child(reading("こく", 0.75 * h)),
        )
        .child(line)
}

/// The book's own, its title set on it as it is typed.
fn named(title: &str, tall: f32, room: &Room, j: &Jacket, c: &Chrome, cx: &mut App) -> Div {
    let inner = tall - 68.0;
    let plate = plate(tall, room, j, c).w(room.px(210.0)).py(room.px(34.0)).flex().justify_center();
    if title.is_empty() {
        let em = NAME_SIZES[0].min(inner / 2.5);
        let ghost = tategaki("題名").face(NAME.face).em(room.em(em)).pitch(room.px(em * NAME.leading));
        let ghost = ghost.spacing(0.4).columns(1).ink(j.label_ink.opacity(0.2));
        // The space after the last character doesn't count.
        return plate.items_center().child(ghost.mt(room.px(0.4 * em)));
    }
    let name = NAME.fit(title, &NAME_SIZES, 150.0, inner, cx);
    plate.items_start().child(
        side_by_side(&name.columns, &NAME, name.size, inner, room)
            .id("cover-name")
            .role(Role::Label)
            .aria_value(title.to_owned()),
    )
}

/// The shade along the edge where paper is folded. Electronic paper has a line
/// instead.
fn crease(left: bool, wide: Pixels, depth: f32, ink: Hsla, eink: bool) -> Div {
    let strip = div().absolute().top_0().bottom_0();
    let strip = if left { strip.left_0() } else { strip.right_0() };
    if eink {
        return strip.w(px(1.5)).bg(ink);
    }
    let shade = black().opacity(depth);
    strip.w(wide).bg(linear_gradient(
        if left { 90.0 } else { 270.0 },
        linear_color_stop(shade, 0.0),
        linear_color_stop(shade.opacity(0.0), 1.0),
    ))
}

fn jacket_spine(s: &StartScreen, room: &Room, j: &Jacket, c: &Chrome, cx: &App) -> Div {
    let tall = (room.open() - 58.0 - 24.0 - 60.0).max(30.0);
    let typed = s.typed(cx).filter(|title| !title.is_empty());
    let name: Tategaki = match &typed {
        Some(title) => {
            let bounds = grapheme_boundaries(title);
            let end = bounds.get(ON_SPINE).copied().unwrap_or(title.len());
            tategaki(title[..end].to_owned()).em(room.em(28.0)).pitch(room.px(28.0)).spacing(0.1)
        }
        None => {
            let em = 46.0f32.min(tall / 2.5);
            tategaki(PUBLISHER).em(room.em(em)).pitch(room.px(em)).spacing(0.22)
        }
    };
    div()
        .bg(j.ground)
        .pt(room.px(58.0))
        .pb(room.px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        .child(crease(true, room.px(9.0), 0.2, c.edge, c.eink))
        .child(crease(false, room.px(9.0), 0.2, c.edge, c.eink))
        .child(name.face(Typeface::SerifBold).ink(j.ink).columns(1).h(room.px(tall)))
        .child(widgets::seal(room.px(34.0).as_f32(), c))
}

/// The obi, and the strip at its foot with what belongs to the app.
fn round_the_foot(
    s: &StartScreen,
    room: &Room,
    j: &Jacket,
    pose: &Pose,
    c: &Chrome,
    cx: &mut Context<StartScreen>,
) -> Div {
    let (half, spine) = (room.px(room.half()), room.px(SPINE));
    let front = match &s.form {
        Some(form) => new_project::form(form, room, j, cx),
        None => copy::front(s, room, j, pose.burst, cx).into_any_element(),
    };
    let copy = div().flex_none().h(room.px(room.obi - STRIP)).flex();
    let copy = if room.front_only() || room.form_across() {
        copy.child(div().size_full().child(front))
    } else {
        copy.child(div().flex_none().w(half).h_full().child(front))
            .child(share(s, room, c, cx).flex_none().w(spine).h_full())
            .child(div().flex_1().min_w_0().h_full().child(shelf::back(s, room, j, cx)))
    };
    let obi = div()
        .bg(c.obi)
        .text_color(c.obi_ink)
        .overflow_hidden()
        .child(
            div()
                .opacity(pose.folding.map_or(1.0, |f| f.words))
                .flex()
                .flex_col()
                .child(copy)
                .child(strip(room, j, cx)),
        );
    if c.eink {
        obi.border_t(px(1.5)).border_color(c.edge)
    } else {
        obi.shadow(vec![BoxShadow::new(px(0.0), px(-1.0), black().opacity(0.24)).blur_radius(px(7.0))])
    }
}

/// How large a number of characters can stand on the spine, and its unit where
/// that has room beside it.
fn counted(written: &str) -> (f32, &'static str) {
    // The comma counts for a digit.
    match written.len() {
        0..=3 => (30.0, "字"),
        4..=5 => (19.0, "字"),
        6 => (19.0, ""),
        7 => (17.0, ""),
        8..=9 => (14.0, ""),
        _ => (13.0, ""),
    }
}

/// How far the book has come, on the spine of the obi.
fn share(s: &StartScreen, room: &Room, c: &Chrome, cx: &App) -> Div {
    let figure = |figure: String, unit: &'static str, size: f32| {
        let large = div().face(Typeface::Figures, cx).text_size(room.em(size)).line_height(room.px(size));
        // In lines of one height the smaller text stands higher by this much.
        let sunk = room.px((size - 15.0) * 0.38);
        let small = div().relative().top(sunk).text_size(room.em(15.0)).line_height(room.px(size));
        div().flex().items_baseline().child(large.child(figure)).child(small.child(unit))
    };
    let said = match s.front().filter(|_| s.form.is_none()) {
        None => {
            // The space after the last character doesn't count.
            let new = tategaki("新刊").face(Typeface::SerifBold).em(room.em(30.0)).pitch(room.px(30.0));
            div().child(new.spacing(0.3).columns(1).mt(room.px(9.0)))
        }
        Some(book) => {
            let n = book.chars;
            let large = match book.details.targets.manuscript {
                Some(target) => {
                    let percent = TargetStatus::progress(n, target.get(), None).percent().min(100);
                    figure(percent.to_string(), "%", 30.0)
                }
                None => {
                    let written = format_int(n);
                    let (size, unit) = counted(&written);
                    figure(written, unit, size)
                }
            };
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(room.px(6.0))
                .child(div().text_size(room.em(15.0)).line_height(room.px(22.0)).child("原稿"))
                .child(large)
        }
    };
    let depth = if c.dark { 0.3 } else { 0.11 };
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(crease(true, room.px(8.0), depth, c.edge, c.eink))
        .child(crease(false, room.px(8.0), depth, c.edge, c.eink))
        .child(said)
}

/// Half of the obi, whose parts go from right to left.
pub(super) fn section(room: &Room) -> Div {
    div()
        .size_full()
        .flex()
        .flex_row_reverse()
        .items_stretch()
        .gap(room.px(room.gap()))
        .px(room.px(room.margin()))
        .pt(room.px(room.obi_top()))
        .pb(room.px(room.obi_foot()))
}

/// What a half of the obi is about.
pub(super) fn tag(text: &'static str, room: &Room, j: &Jacket) -> Div {
    let said = tategaki(text).em(room.em(16.0)).pitch(room.px(16.0)).spacing(0.12).columns(1).ink(j.strip_ink);
    div().flex_none().self_start().bg(j.strip).px(room.px(7.0)).pt(room.px(13.0)).pb(room.px(11.0)).child(said)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rank {
    /// The one that is most likely wanted.
    Main,
    Other,
}

/// A button on the obi.
pub(super) fn tool(id: impl Into<ElementId>, rank: Rank, room: &Room, j: &Jacket, cx: &App) -> Button {
    let c = chrome(cx);
    let (ground, ink, hover) = match rank {
        Rank::Main => (j.button, j.button_ink, j.button_hover),
        Rank::Other => (c.obi_open, c.obi_ink, theme::over(c.obi.opacity(0.55), c.obi_open)),
    };
    widgets::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(ground)
                .foreground(ink)
                .hover_foreground(ink)
                .hover(hover)
                .active(hover),
        )
        .bg(ground)
        .text_color(ink)
        .rounded(room.px(widgets::CONTROL_RADIUS))
        .h(room.px(40.0))
        .px(room.px(18.0))
}

/// A button's label, and the icon beside it.
pub(super) fn word(text: impl Into<SharedString>, size: f32, room: &Room) -> Div {
    div().text_size(room.em(size)).line_height(room.px(24.0)).child(text.into())
}

pub(super) fn icon(name: IconName, room: &Room) -> Icon {
    Icon::from(name).size(room.px(18.0))
}

fn quiet(id: impl Into<ElementId>, room: &Room, j: &Jacket, cx: &App) -> Button {
    let hover = theme::over(j.strip_ink.opacity(0.16), j.strip);
    let style = ButtonCustomVariant::new(cx).color(j.strip.opacity(0.0)).foreground(j.strip_ink);
    widgets::button(id)
        .custom(style.hover_foreground(j.strip_ink).hover(hover).active(hover))
        .rounded(px(3.0))
        .h(room.px(30.0))
        .px(room.px(10.0))
}

/// Where the writing is kept, the guide, Settings and the language.
fn strip(room: &Room, j: &Jacket, cx: &mut Context<StartScreen>) -> Div {
    let lang = cx.lang();
    let half = room.px(room.half());
    // Icons alone where the words have no room beside the languages.
    let worded = room.half() >= 430.0;
    let (guide, settings) = (lang.t("cmd.guide"), lang.t("settings.title"));
    let guide = quiet("start-guide", room, j, cx)
        .debug_selector(|| "start-guide".into())
        .accessibility_label(guide.clone())
        .child(Icon::from(IconName::BookOpen).size(room.px(17.0)))
        .when(worded, |b| b.child(word(guide.clone(), 14.0, room)))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(UserGuide), cx))
        .key_tip(guide, "ruqoku::UserGuide", cx);
    let settings = quiet("start-settings", room, j, cx)
        .debug_selector(|| "start-settings".into())
        .accessibility_label(settings.clone())
        .child(Icon::from(IconName::Settings).size(room.px(17.0)))
        .when(worded, |b| b.child(word(settings.clone(), 14.0, room)))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx))
        .key_tip(settings, "ruqoku::OpenSettings", cx);
    let languages = Lang::ALL.map(|l| {
        let chosen = l == lang;
        let choice = quiet(SharedString::from(format!("start-language-{l:?}")), room, j, cx)
            .role(Role::RadioButton)
            .toggled(chosen)
            .accessibility_label(l.native_name())
            .child(word(l.native_name(), 14.0, room))
            .on_click(cx.listener(move |s, _, _, cx| s.language(l, cx)));
        let line = div().absolute().left_0().right_0().bottom_0().h(px(2.0)).bg(j.strip_ink);
        div().relative().child(choice).when(chosen, |d| d.child(line))
    });
    let languages = div()
        .id("start-language")
        .debug_selector(|| "start-language".into())
        .role(Role::RadioGroup)
        .aria_label(lang.t("settings.language"))
        .flex_none()
        .flex()
        .children(languages);
    let controls = div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(room.px(6.0))
        // The first button's inset goes over the edge of the copy above it.
        .pl(room.px(room.margin() - 10.0))
        .pr(room.px(room.margin()))
        .child(guide)
        .child(settings)
        .child(div().flex_1())
        .child(Icon::from(gpui_kit::assets::IconName::Globe).size(room.px(17.0)))
        .child(languages);
    div()
        .flex_none()
        .h(room.px(STRIP))
        .flex()
        .items_center()
        .bg(j.strip)
        .text_color(j.strip_ink)
        .when(!room.front_only(), |d| {
            d.child(
                div().flex_none().w(half + room.px(SPINE)).px(room.px(room.margin())).child(
                    div()
                        .id("start-storage")
                        .role(Role::Label)
                        .aria_value(lang.t("start.storage"))
                        .text_size(room.em(14.0))
                        .truncate()
                        .child(lang.t("start.storage")),
                ),
            )
        })
        .child(controls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_of_any_length_stays_on_the_spine() {
        // The advances of the figures' face, in ems.
        let wide = |c: char| if c == ',' { 0.325 } else { 0.59 };
        for n in [0, 999, 1_783, 9_999, 94_429, 104_556, 1_234_567, 12_345_678] {
            let written = format_int(n);
            let (size, unit) = counted(&written);
            let long = written.chars().map(wide).sum::<f32>() * size + if unit.is_empty() { 0.0 } else { 15.0 };
            assert!((13.0..=30.0).contains(&size) && long <= SPINE - 4.0, "{written} is {long} px wide");
        }
    }
}
