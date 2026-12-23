use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Escape;
use gpui_kit::component::Disableable;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px, relative,
};

use ruqoku_core::cards;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::{ChooserCancel, ChooserConfirm};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets;
use crate::widgets::Named;

use super::CardsView;

pub(super) struct OrderPreview {
    pub proposed: Vec<ItemId>,
    pub changed: bool,
    pub rtl: bool,
    pub focus: FocusHandle,
}

impl CardsView {
    pub fn can_apply_order(&self, cx: &App) -> bool {
        self.can_reorder(cx) && self.cards.len() >= 2
    }

    pub fn open_apply_order_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_apply_order(cx) {
            return;
        }
        self.commit_edit(false, window, cx);
        let positions = self.resolve_freeform_positions(cx);
        let (_, card_h) = self.layout.card_size();
        let rtl = Self::is_rtl(cx);
        let proposed = cards::freeform_reading_order(&self.cards, &positions, card_h, rtl);
        let changed = proposed != self.cards;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.freeform.order_preview = Some(OrderPreview { proposed, changed, rtl, focus });
        cx.notify();
    }

    pub fn apply_order_preview_open(&self) -> bool {
        self.freeform.order_preview.is_some()
    }

    pub fn apply_order_proposed(&self) -> Option<Vec<ItemId>> {
        self.freeform.order_preview.as_ref().map(|p| p.proposed.clone())
    }

    pub fn confirm_apply_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.freeform.order_preview.take() else { return };
        if preview.changed {
            if let Some(container) = self.container.clone() {
                if let Err(e) = self
                    .project
                    .update(cx, |p, cx| p.command(cx, |s| s.reorder_children(&container, &preview.proposed)))
                {
                    self.refused(e, cx);
                }
            } else if let Some(col_id) = self.manual_collection_id(cx)
                && let Err(e) = self.project.update(cx, |p, cx| p.reorder_collection_items(&col_id, &preview.proposed, cx))
            {
                self.refused(e, cx);
            }
            self.refresh_cards(cx);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn cancel_apply_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.freeform.order_preview.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn render_apply_order_modal(&self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let preview = self.freeform.order_preview.as_ref()?;
        let lang = cx.lang();
        let subtitle = if preview.rtl {
            lang.t("cards.apply_order_rtl")
        } else {
            lang.t("cards.apply_order_ltr")
        };

        let p = self.project.read(cx).project();
        let rows: Vec<AnyElement> = preview
            .proposed
            .iter()
            .enumerate()
            .map(|(new_idx, id)| {
                let old_idx = self.cards.iter().position(|c| c == id);
                let moved = old_idx != Some(new_idx);
                let title = p.item(id).map(|it| display_title(it, lang)).unwrap_or_default();
                let badge = moved.then(|| {
                    let from = old_idx.map(|i| i + 1).unwrap_or(new_idx + 1);
                    format!("#{} → #{}", i18n::format_int(from), i18n::format_int(new_idx + 1))
                });
                div()
                    .id(SharedString::from(format!("apply-order-row-{new_idx}")))
                    .px_3()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .ui_body()
                    .when(moved, |d| d.bg(c.accent.opacity(0.06)))
                    .child(
                        div()
                            .w(px(28.0))
                            .flex_none()
                            .ui_small()
                            .text_color(c.muted)
                            .child(format!("{}.", i18n::format_int(new_idx + 1))),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_color(c.fg).child(title))
                    .when_some(badge, |d, b| {
                        d.child(
                            div()
                                .flex_none()
                                .ui_small()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.accent_text)
                                .child(b),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        let summary = if preview.changed {
            String::new()
        } else {
            lang.t("cards.apply_order_unchanged")
        };

        let cancel_btn = widgets::button("cards-apply-order-cancel")
            .named(lang.t("common.cancel"))
            .on_click(cx.listener(|this, _, window, cx| this.cancel_apply_order(window, cx)));
        let confirm_btn = widgets::button("cards-apply-order-confirm")
            .primary()
            .named(lang.t("cards.apply_order_confirm"))
            .disabled(!preview.changed)
            .on_click(cx.listener(|this, _, window, cx| this.confirm_apply_order(window, cx)));

        let panel = div()
            .id("cards-apply-order-panel")
            .key_context(CHOOSER)
            .track_focus(&preview.focus)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| this.confirm_apply_order(window, cx)))
            .on_action(cx.listener(|this, _: &ChooserCancel, window, cx| this.cancel_apply_order(window, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_apply_order(window, cx)))
            .w(px(460.0))
            .max_w(relative(0.9))
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(c.border)
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().ui_body().font_weight(FontWeight::MEDIUM).child(lang.t("cards.apply_order_title")))
                    .child(div().ui_small().text_color(c.muted).child(subtitle)),
            )
            .child(
                div()
                    .id("cards-apply-order-list")
                    .max_h(px(320.0))
                    .overflow_y_scroll()
                    .py_1()
                    .children(rows),
            )
            .child(widgets::footer(c, summary, false, cancel_btn, confirm_btn));

        Some(
            widgets::modal(
                "cards-apply-order-backdrop",
                64.0,
                true,
                true,
                cx.listener(|this, _, window, cx| this.cancel_apply_order(window, cx)),
                panel,
            )
            .into_any_element(),
        )
    }
}
