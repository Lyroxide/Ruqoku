//! The preview of a replace in project (SR-5): every change, item by item,
//! each item with a checkbox. Nothing changes until the writer confirms.

use std::ops::Range;

use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, HighlightStyle, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, StrikethroughStyle, Styled, StyledText, UniformListScrollHandle,
    Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::i18n;
use ruqoku_core::project::ItemId;
use ruqoku_core::search::{Field, ItemReplace};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::theme::chrome;

const ROW: f32 = 24.0;

/// One item's changes.
pub struct PreviewItem {
    pub id: ItemId,
    /// The title shown.
    pub title: String,
    pub plan: ItemReplace,
    /// Replaced when confirmed.
    pub checked: bool,
}

pub enum PreviewEvent {
    Confirm,
    Cancel,
}

#[derive(Clone, Copy)]
enum Row {
    Item(usize),
    Line(usize, usize),
}

pub struct ReplacePreview {
    focus: FocusHandle,
    items: Vec<PreviewItem>,
    rows: Vec<Row>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<PreviewEvent> for ReplacePreview {}

impl Focusable for ReplacePreview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ReplacePreview {
    pub fn new(items: Vec<PreviewItem>, cx: &mut Context<Self>) -> Self {
        let mut rows = Vec::new();
        for (i, it) in items.iter().enumerate() {
            rows.push(Row::Item(i));
            rows.extend((0..it.plan.lines.len()).map(|k| Row::Line(i, k)));
        }
        ReplacePreview { focus: cx.focus_handle(), items, rows, scroll: UniformListScrollHandle::new() }
    }

    pub fn items(&self) -> &[PreviewItem] {
        &self.items
    }

    /// The items to replace in.
    pub fn chosen(&self) -> Vec<&PreviewItem> {
        self.items.iter().filter(|it| it.checked).collect()
    }

    pub fn set_checked(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        if let Some(it) = self.items.get_mut(i) {
            it.checked = on;
            cx.notify();
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if !self.chosen().is_empty() {
            cx.emit(PreviewEvent::Confirm);
        }
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let old = HighlightStyle {
            background_color: Some(c.danger.opacity(0.2)),
            strikethrough: Some(StrikethroughStyle { thickness: px(1.0), color: None }),
            ..Default::default()
        };
        let new = HighlightStyle { background_color: Some(c.accent.opacity(0.25)), ..Default::default() };
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(&row) = self.rows.get(j) else { break };
            let el = match row {
                Row::Item(i) => {
                    let it = &self.items[i];
                    let label = format!("{}（{}）", it.title, i18n::format_int(it.plan.lines.len()));
                    div().h(px(ROW)).px_2().flex().items_center().child(
                        Checkbox::new(SharedString::from(format!("replace-item-{i}")))
                            .checked(it.checked)
                            .label(label)
                            .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_checked(i, *on, cx))),
                    )
                }
                Row::Line(i, k) => {
                    let it = &self.items[i];
                    let l = &it.plan.lines[k];
                    // The old text struck through, the new after it.
                    let (h, w) = (l.highlight.clone(), &l.with);
                    let text = format!("{}{}{}", &l.excerpt[..h.end], w, &l.excerpt[h.end..]);
                    let added = h.end..h.end + w.len();
                    div()
                        .h(px(ROW))
                        .pl(px(32.0))
                        .pr_2()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_sm()
                        .when(l.field != Field::Text, |d| {
                            d.child(div().flex_none().text_xs().text_color(c.muted).child(lang.t(l.field.key())))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .when(!it.checked, |d| d.text_color(c.muted))
                                .child(StyledText::new(text).with_highlights([(h, old), (added, new)])),
                        )
                }
            };
            out.push(el.into_any_element());
        }
        out
    }
}

impl Render for ReplacePreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let chosen = self.chosen();
        let (n, items) = (chosen.iter().map(|it| it.plan.lines.len()).sum::<usize>(), chosen.len());
        let summary =
            lang.t_args("replace.summary", &[("n", &i18n::format_int(n)), ("items", &i18n::format_int(items))]);
        let list = uniform_list(
            "replace-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .h(px(360.0))
        .py_1();
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(PreviewEvent::Cancel)))
            .w(px(600.0))
            .max_w(gpui_kit::relative(0.9))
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
                    .child(div().text_sm().child(lang.t("replace.title")))
                    .child(div().text_xs().text_color(c.muted).child(summary)),
            )
            .child(list)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(c.border)
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("replace-cancel")
                            .small()
                            .label(lang.t("replace.cancel"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel))),
                    )
                    .child(
                        Button::new("replace-confirm")
                            .primary()
                            .small()
                            .label(lang.t("replace.confirm"))
                            .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                    ),
            );
        // Clicking outside cancels.
        let backdrop = div()
            .id("replace-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui_kit::black().opacity(0.2))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel)));
        div()
            .absolute()
            .inset_0()
            .child(backdrop)
            .child(div().absolute().top(px(64.0)).left_0().right_0().flex().justify_center().child(panel))
    }
}
