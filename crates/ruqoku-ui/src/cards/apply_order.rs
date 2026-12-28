use gpui_kit::component::Disableable;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, IntoElement, ParentElement, Styled, Window, div, prelude::*, px,
};

use ruqoku_core::cards;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::{Translate, Typeface, Typeset};

use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets;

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
        let rtl = self.rtl;
        let proposed = cards::freeform_reading_order(&self.cards, &positions, card_h, rtl);
        let changed = proposed != self.cards;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.freeform.order_preview = Some(OrderPreview { proposed, changed, rtl, focus });
        cx.notify();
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
        let reading = if preview.rtl {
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
                let was = old_idx.filter(|_| moved).map(|i| {
                    let from = i18n::format_int(i + 1);
                    lang.t_args("cards.apply_order_was", &[("n", &from)])
                });
                div()
                    .px(px(20.0))
                    .min_h(px(36.0))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .border_b_1()
                    .border_color(c.border_faint)
                    .child(
                        div()
                            .w(px(28.0))
                            .flex_none()
                            .text_right()
                            .text_color(c.muted)
                            .child(i18n::format_int(new_idx + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .ui_list()
                            .face(Typeface::Serif, cx)
                            .text_color(if moved || !preview.changed { c.fg } else { c.muted })
                            .child(title),
                    )
                    .when_some(was, |d, was| {
                        d.child(div().flex_none().ui_small().text_color(c.accent_text).child(was))
                    })
                    .into_any_element()
            })
            .collect();

        let summary = if preview.changed {
            String::new()
        } else {
            lang.t("cards.apply_order_unchanged")
        };

        let title = lang.t("cards.apply_order_title");
        let panel = widgets::dialog("cards-apply-order-panel", title.clone(), widgets::DIALOG_SMALL, c);
        let body = widgets::dialog_body("cards-apply-order-list")
            .px_0()
            .child(div().px(px(20.0)).pb(px(8.0)).ui_small().text_color(c.muted).child(reading))
            .children(rows);
        let modal = widgets::Form {
            title,
            focus: &preview.focus,
            cancel_id: "cards-apply-order-cancel",
            accept: widgets::primary_button("cards-apply-order-confirm", lang.t("cards.apply_order_confirm"))
                .disabled(!preview.changed),
            confirm: Self::confirm_apply_order,
            cancel: Self::cancel_apply_order,
        }
        .show("cards-apply-order-backdrop", panel, body, (summary, false), c, cx);
        Some(modal.into_any_element())
    }
}
