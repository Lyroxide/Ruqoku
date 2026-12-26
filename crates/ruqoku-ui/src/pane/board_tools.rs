use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::{Context, Div, Entity, div, prelude::*, px};
use ruqoku_editor::Translate;

use super::{CardsView, Pane};
use crate::scale;
use crate::theme::Chrome;
use crate::widgets::{self, IconButton, Named};

const PADDING: f32 = 2.0;
const PERCENT_WIDTH: f32 = 48.0;

pub(super) fn zoom_width() -> f32 {
    2.0 * PADDING + 2.0 * scale::SEGMENT.as_f32() + PERCENT_WIDTH
}

pub(super) fn zoom(view: Entity<CardsView>, c: &Chrome, cx: &mut Context<Pane>) -> Div {
    let lang = cx.lang();
    let pct = (view.read(cx).freeform_zoom() * 100.0).round() as i32;
    let step = |id: &'static str, icon, tip, factor, cx: &mut Context<Pane>| {
        let view = view.clone();
        widgets::bar_icon(id)
            .w(scale::SEGMENT)
            .on_click(cx.listener(move |pane, _, window, cx| {
                view.update(cx, |v, cx| v.zoom_freeform(factor, cx));
                pane.focus(window, cx);
            }))
            .icon_tip(icon, tip)
    };
    let out = step("cards-zoom-out", AssetIcon::Minus, lang.t("cards.zoom_out"), 1.0 / 1.25, cx);
    let zoom_in = step("cards-zoom-in", AssetIcon::Plus, lang.t("cards.zoom_in"), 1.25, cx);
    let reset = widgets::tool("cards-zoom-reset")
        .px_0()
        .w(px(PERCENT_WIDTH))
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
        .h(scale::CONTROL)
        .px(px(PADDING))
        .flex()
        .items_center()
        .text_color(c.muted)
        .child(out)
        .child(reset)
        .child(zoom_in)
}
