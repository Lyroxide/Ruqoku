use std::num::NonZeroUsize;

use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, BoxShadow, Context, Div, ElementId, Hsla, IntoElement, ParentElement, Pixels, Role, SharedString,
    Styled, Window, black, div, img, linear_color_stop, linear_gradient, prelude::*, px,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::text::grapheme_boundaries;
use ruqoku_editor::{Tategaki, Translate, Typeface, tategaki};

use super::room::{Room, SPINE, STRIP};
use super::setting::{Hand, side_by_side};
use super::{PerLang, StartScreen, copy, label, new_project, shelf};
use crate::actions::{OpenSettings, UserGuide};
use crate::app;
use crate::figure::Figure;
use crate::motion::Timeline;
use crate::theme::{self, Chrome, Jacket, chrome};
use crate::widgets::{self, IconButton};
use crate::workspace::band;

const PUBLISHER: &str = "鏤刻";
const EDITOR_SPINE: f32 = crate::workspace::SPINE;
const MAX_TITLE_CHARS_ON_SPINE: usize = 12;

const NAME: Hand = Hand { face: Typeface::SerifBold, leading: 1.18, spacing: 0.0 };
const NAME_SIZES: [f32; 8] = [64.0, 54.0, 46.0, 38.0, 32.0, 26.0, 21.0, 18.0];

#[derive(Clone, Copy)]
pub(super) struct Pose {
    below: f32,
    seal: Seal,
    burst: f32,
    folding: Option<Folding>,
}

#[derive(Clone, Copy)]
struct Seal {
    scale: f32,
    opacity: f32,
}

#[derive(Clone, Copy)]
struct Folding {
    moved: f32,
    words_opacity: f32,
    pictures_opacity: f32,
    page_blend: f32,
    vertical: bool,
}

impl Pose {
    pub fn arriving(t: Timeline) -> Pose {
        let press = t.at(560.0, 340.0, |t| t);
        let ease = cubic_bezier(0.3, 0.0, 0.2, 1.0);
        let seal = if press < 0.7 {
            let down = ease(press / 0.7);
            Seal { scale: 1.35 - 0.365 * down, opacity: down }
        } else {
            Seal { scale: 0.985 + 0.015 * ease((press - 0.7) / 0.3), opacity: 1.0 }
        };
        Pose {
            below: 1.0 - t.at(80.0, 620.0, cubic_bezier(0.2, 0.8, 0.25, 1.0)),
            seal,
            burst: t.at(740.0, 300.0, |t| t),
            folding: None,
        }
    }

    pub fn leaving(t: Timeline, vertical: bool) -> Pose {
        let fade = |delay, span| t.at(delay, span, cubic_bezier(0.25, 0.1, 0.25, 1.0));
        let folding = Folding {
            moved: t.at(0.0, 460.0, cubic_bezier(0.4, 0.0, 0.15, 1.0)),
            words_opacity: 1.0 - fade(0.0, 160.0),
            pictures_opacity: 1.0 - fade(120.0, 300.0),
            page_blend: fade(140.0, 300.0),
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
    let pictures = folding.map_or(1.0, |f| f.pictures_opacity);
    let ground = folding.map_or(j.ground, |f| widgets::blend_hsla(j.ground, c.bg, f.page_blend));
    let (half, spine) = (room.px(room.half()), room.px(SPINE));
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
        let left = if folding.is_some_and(|f| f.vertical) { room.w * room.scale - EDITOR_SPINE } else { 0.0 };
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

pub(super) fn paper<E: Styled>(e: E, j: &Jacket, eink: bool) -> E {
    let e = e.bg(j.label).text_color(j.label_ink);
    if eink {
        e.border(px(1.5)).border_color(j.label_ink)
    } else {
        e.shadow(vec![BoxShadow::new(px(0.0), px(2.0), black().opacity(0.18)).blur_radius(px(10.0))])
    }
}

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

fn plate(tall: f32, room: &Room, j: &Jacket, c: &Chrome) -> Div {
    let rule = |inset: f32, width: f32| {
        div().absolute().inset(room.px(inset)).border(room.px(width)).border_color(j.label_ink)
    };
    paper(div(), j, c.eink).relative().flex_none().h(room.px(tall)).child(rule(8.0, 3.0)).child(rule(14.0, 1.0))
}

fn sealed(tall: f32, open: f32, room: &Room, j: &Jacket, seal: Seal, c: &Chrome, cx: &App) -> Div {
    let Seal { scale, opacity } = seal;
    let inner = tall - 56.0;
    let (w, h) = (inner / 2.0, inner);
    let seal = img(app::SEAL)
        .absolute()
        .left(room.px((w - w * scale) / 2.0))
        .top(room.px((h - h * scale) / 2.0))
        .w(room.px(w * scale))
        .h(room.px(h * scale))
        .opacity(opacity)
        .grayscale(c.eink);
    let reading = |kana: &'static str, middle: f32| {
        let n = kana.chars().count() as f32;
        let long = 18.0 * (n + 0.3 * (n - 1.0));
        tategaki(kana)
            .face(Typeface::Serif)
            .em(room.type_size(18.0))
            .pitch(room.px(18.0))
            .spacing(0.3)
            .columns(1)
            .absolute()
            .left(room.px(w + 5.0))
            .top(room.px(middle - long / 2.0))
    };
    let tagline = Lang::Ja.t("app.tagline");
    let n = tagline.chars().count().max(2) as f32;
    let long = inner - 6.0;
    let em = (0.036 * open).clamp(15.0, 23.0).min(long / n);
    let line = tategaki(tagline)
        .id("cover-tagline")
        .face(Typeface::Serif)
        .em(room.type_size(em))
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

fn named(title: &str, tall: f32, room: &Room, j: &Jacket, c: &Chrome, cx: &mut App) -> Div {
    let inner = tall - 68.0;
    let plate = plate(tall, room, j, c).w(room.px(210.0)).py(room.px(34.0)).flex().justify_center();
    if title.is_empty() {
        let em = NAME_SIZES[0].min(inner / 2.5);
        let ghost = centred_column("題名", em, em * NAME.leading, 0.4, room);
        return plate.items_center().child(ghost.ink(j.label_ink.opacity(0.2)));
    }
    let name = NAME.fit(title, &NAME_SIZES, 150.0, inner, cx);
    plate.items_start().child(
        side_by_side(&name.columns, &NAME, name.size, inner, room)
            .id("cover-name")
            .role(Role::Label)
            .aria_value(title.to_owned()),
    )
}

fn centred_column(text: &'static str, em: f32, pitch: f32, spacing: f32, room: &Room) -> Tategaki {
    let space_after_last = spacing * em;
    tategaki(text)
        .face(Typeface::SerifBold)
        .em(room.type_size(em))
        .pitch(room.px(pitch))
        .spacing(spacing)
        .columns(1)
        .mt(room.px(space_after_last))
}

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
            let end = bounds.get(MAX_TITLE_CHARS_ON_SPINE).copied().unwrap_or(title.len());
            tategaki(title[..end].to_owned()).em(room.type_size(28.0)).pitch(room.px(28.0)).spacing(0.1)
        }
        None => {
            let em = 46.0f32.min(tall / 2.5);
            tategaki(PUBLISHER).em(room.type_size(em)).pitch(room.px(em)).spacing(0.22)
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
            .child(share(s, room, c).flex_none().w(spine).h_full())
            .child(div().flex_1().min_w_0().h_full().child(shelf::back(s, room, j, cx)))
    };
    let obi = div()
        .bg(c.obi)
        .text_color(c.obi_ink)
        .overflow_hidden()
        .child(
            div()
                .opacity(pose.folding.map_or(1.0, |f| f.words_opacity))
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

const FIGURES: [f32; 7] = [30.0, 26.0, 23.0, 20.0, 17.0, 15.0, 13.0];
const UNIT: f32 = 15.0;
const CREASE: f32 = 8.0;

fn figure_size(figure: &Figure, room: &Room) -> Pixels {
    figure.fit(&FIGURES.map(|size| room.type_size(size)), room.type_size(UNIT), room.type_size(SPINE - 2.0 * CREASE))
}

fn share(s: &StartScreen, room: &Room, c: &Chrome) -> Div {
    let said = match s.front().filter(|_| s.form.is_none()) {
        None => {
            div().child(centred_column("新刊", 30.0, 30.0, 0.3, room))
        }
        Some(book) => {
            let target = book.details.targets.manuscript.map(NonZeroUsize::get);
            let written = book.chars.min(target.unwrap_or(book.chars));
            let figure = Figure::share_or_count(written, target, Lang::Ja);
            let size = figure_size(&figure, room);
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(room.px(6.0))
                .child(div().text_size(room.type_size(15.0)).line_height(room.px(22.0)).child("原稿"))
                .child(figure.draw(size, room.type_size(UNIT)))
        }
    };
    let depth = if c.dark { 0.3 } else { 0.11 };
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(crease(true, room.px(CREASE), depth, c.edge, c.eink))
        .child(crease(false, room.px(CREASE), depth, c.edge, c.eink))
        .child(said)
}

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

pub(super) fn tag(text: &'static str, room: &Room, j: &Jacket) -> Div {
    let said = tategaki(text).em(room.type_size(16.0)).pitch(room.px(16.0)).spacing(0.12).columns(1).ink(j.strip_ink);
    div().flex_none().self_start().bg(j.strip).px(room.px(7.0)).pt(room.px(13.0)).pb(room.px(11.0)).child(said)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rank {
    Main,
    Other,
}

pub(super) const WIDEST_BUTTON: PerLang = PerLang { ja: 206.0, en: 184.0 };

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

pub(super) fn word(text: impl Into<SharedString>, size: f32, room: &Room) -> Div {
    div().text_size(room.type_size(size)).line_height(room.px(24.0)).child(text.into())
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

fn strip(room: &Room, j: &Jacket, cx: &mut Context<StartScreen>) -> Div {
    let lang = cx.lang();
    let half = room.px(room.half());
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
                        .text_size(room.type_size(14.0))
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
    use gpui_kit::size;

    #[test]
    fn a_count_of_any_length_stays_between_the_creases() {
        for window in [size(px(1520.0), px(990.0)), size(px(2560.0), px(1440.0))] {
            let room = Room::new(window, false);
            for n in [0, 99, 106, 1_783, 94_429, 104_556, 999_999, 1_234_567, 12_345_678] {
                let figure = Figure::count(n, Lang::Ja);
                let width = figure.width(figure_size(&figure, &room), room.type_size(UNIT));
                assert!(width <= room.type_size(SPINE - 2.0 * CREASE), "{figure:?} is {width:?} wide");
            }
        }
    }
}
