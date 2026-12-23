use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{Sizable, Size};
use gpui_kit::{App, Context, Div, Entity, div, prelude::*, px};
use ruqoku_editor::Translate;

use super::{CardsView, Pane};
use crate::scale;
use crate::theme::{Chrome, chrome, over, readable};
use crate::widgets::{self, IconButton};
use crate::widgets::Named;

pub(super) fn row() -> Div {
    div().flex_none().flex().items_center().gap_1p5()
}

pub(super) fn rule(c: &Chrome) -> Div {
    widgets::group_rule(c).bg(c.fg.opacity(0.2)).mx_1()
}

pub(super) fn tool(id: &'static str, cx: &App) -> Button {
    let c = chrome(cx);
    let fill = c.fg.opacity(if c.dark { 0.11 } else { 0.09 });
    let look = ButtonCustomVariant::new(cx).hover(c.fg.opacity(0.18)).active(c.fg.opacity(0.24));
    widgets::tool(id).debug_selector(move || id.into()).custom(look).bg(fill).rounded(px(5.0))
}

pub(super) fn icon(id: &'static str, cx: &App) -> Button {
    tool(id, cx).px_0().w(px(28.0)).with_size(Size::Medium)
}

pub(super) fn accent(button: Button, cx: &App) -> Button {
    let c = chrome(cx);
    // The pressed fill has the least contrast, on both active and inactive headers.
    let fill = c.selected;
    let pressed = c.accent.opacity(fill.a + 0.16);
    let ink = readable(c.accent_text, &[over(pressed, c.bg), over(pressed, c.sidebar)], c.dark);
    let look = ButtonCustomVariant::new(cx)
        .color(c.accent.opacity(0.46))
        .foreground(ink)
        .hover(c.accent.opacity(fill.a + 0.08))
        .active(pressed);
    button.custom(look).bg(fill).border_1()
}

/// These are two independent commands, not a mutually exclusive choice.
pub(super) fn pair(first: Button, second: Button, c: &Chrome) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .child(first.rounded_r_none())
        .child(div().w(px(1.0)).h(scale::CONTROL).bg(c.fg.opacity(0.25)))
        .child(second.rounded_l_none())
}

pub(super) fn zoom(view: Entity<CardsView>, c: &Chrome, cx: &mut Context<Pane>) -> Div {
    let lang = cx.lang();
    let pct = (view.read(cx).freeform_zoom() * 100.0).round() as i32;
    let step = |id, icon, tip, factor, cx: &mut Context<Pane>| {
        let view = view.clone();
        widgets::button(id)
            .custom(ButtonCustomVariant::new(cx).hover(c.fg.opacity(0.31)).active(c.fg.opacity(0.4)))
            .px_0()
            .size(scale::SEGMENT)
            .rounded(scale::SEGMENT / 2.0)
            .bg(if c.dark { c.fg.opacity(0.19) } else { c.raised })
            .on_click(cx.listener(move |pane, _, window, cx| {
                view.update(cx, |v, cx| v.zoom_freeform(factor, cx));
                pane.focus(window, cx);
            }))
            .icon_tip(icon, tip)
    };
    let out = step("cards-zoom-out", AssetIcon::Minus, lang.t("cards.zoom_out"), 1.0 / 1.25, cx);
    let zoom_in = step("cards-zoom-in", AssetIcon::Plus, lang.t("cards.zoom_in"), 1.25, cx);
    // Keep both ends still when the percentage crosses 100%.
    let reset = widgets::tool("cards-zoom-reset")
        .px_0()
        .w(px(48.0))
        .h(scale::SEGMENT)
        .named(format!("{pct}%"))
        .accessibility_label(lang.t("cards.zoom_reset"))
        .on_click(cx.listener(move |pane, _, window, cx| {
            view.update(cx, |v, cx| v.reset_freeform_zoom(cx));
            pane.focus(window, cx);
        }))
        .tip(lang.t("cards.zoom_reset"));
    div()
        .debug_selector(|| "cards-zoom".into())
        .flex_none()
        .flex()
        .items_center()
        .h(scale::CONTROL)
        .p(px(1.0))
        .rounded_full()
        .border_1()
        .border_color(c.fg.opacity(0.2))
        .bg(if c.dark { c.sidebar } else { c.track })
        .child(out)
        .child(reset)
        .child(zoom_in)
}
