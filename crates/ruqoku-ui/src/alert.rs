//! The window's own question dialog, in place of GPUI's fallback, which is
//! white on a grey wash whatever the theme and answers no key. It is drawn
//! as the app's other dialogs are, over the same veil, and every platform
//! gets it so it always follows the app's theme rather than the system's.

use gpui_kit::component::Sizable;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Escape;
use gpui_kit::{
    App, AppContext, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, PromptButton, PromptHandle, PromptLevel, PromptResponse, Render, RenderablePromptHandle, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px, relative,
};

use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::{ChooserCancel, ChooserConfirm};
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets;

/// Draws every `window.prompt` in the window from now on.
pub fn install(cx: &mut App) {
    cx.set_prompt_builder(build);
}

fn build(
    _level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    answers: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let view = cx.new(|cx| Alert {
        message: message.into(),
        detail: detail.map(SharedString::from),
        buttons: answers.iter().map(|_| cx.focus_handle()).collect(),
        answers: answers.to_vec(),
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

pub struct Alert {
    message: SharedString,
    detail: Option<SharedString>,
    answers: Vec<PromptButton>,
    /// One for each answer, so Enter gives the one Tab has reached.
    buttons: Vec<FocusHandle>,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for Alert {}

impl Focusable for Alert {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Alert {
    /// The answer Enter gives: the first that isn't Cancel, which the
    /// callers put first.
    fn default_answer(&self) -> usize {
        self.answers.iter().position(|a| !a.is_cancel()).unwrap_or(0)
    }

    /// The answer Escape and a click outside give. Callers put Cancel last,
    /// and a lone OK answers both.
    fn cancel_answer(&self) -> usize {
        self.answers.iter().position(PromptButton::is_cancel).unwrap_or(self.answers.len().saturating_sub(1))
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.buttons.iter().position(|f| f.is_focused(window));
        cx.emit(PromptResponse(focused.unwrap_or_else(|| self.default_answer())));
    }

    /// Tab steps through the buttons in the order they're drawn and stays
    /// among them: the page behind is out of play while the question is up.
    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let order: Vec<usize> = (0..self.buttons.len()).rev().collect();
        if order.is_empty() {
            return;
        }
        let at = order.iter().position(|&i| self.buttons[i].is_focused(window));
        let next = match (at, back) {
            (Some(at), false) => (at + 1) % order.len(),
            (Some(at), true) => (at + order.len() - 1) % order.len(),
            (None, false) => 0,
            (None, true) => order.len() - 1,
        };
        self.buttons[order[next]].focus(window, cx);
    }
}

impl Render for Alert {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let default = self.default_answer();
        // Cancel first and the default last, as the other dialogs set their
        // footers, so the answer Enter gives sits where the eye ends.
        let buttons = self.answers.iter().enumerate().rev().map(|(ix, answer)| {
            widgets::button(SharedString::from(format!("alert-answer-{ix}")))
                .small()
                .track_focus(&self.buttons[ix])
                .label(answer.label().clone())
                .when(ix == default && self.answers.len() > 1, |b| b.primary())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(ix))))
        });
        let body = div()
            .px_4()
            .pt_4()
            .pb_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(widgets::strong(div().ui_body().text_color(c.fg)).child(self.message.clone()))
            .children(self.detail.clone().map(|detail| {
                // A list of files can run long; it scrolls rather than push
                // the answers off the window.
                div()
                    .id("alert-detail")
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .ui_body()
                    .text_color(c.muted)
                    .child(detail)
            }));
        let panel = div()
            .id("alert")
            .role(Role::AlertDialog)
            .aria_label(self.message.clone())
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|this, _: &ChooserCancel, _, cx| cx.emit(PromptResponse(this.cancel_answer()))))
            .on_action(cx.listener(|this, _: &Escape, _, cx| cx.emit(PromptResponse(this.cancel_answer()))))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                if k.key == "tab" && !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform {
                    this.step(k.modifiers.shift, window, cx);
                    cx.stop_propagation();
                }
            }))
            .occlude()
            .w(px(400.0))
            .max_w(relative(0.9))
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .cursor_default()
            .child(body)
            .child(div().px_4().pb_4().flex().justify_end().gap_2().children(buttons));
        // GPUI stretches the prompt over the window, outside the app's view,
        // so it takes the interface's font here; the veil and the panel are
        // laid over that.
        div().size_full().font(crate::app::interface_font(cx)).child(widgets::centred_modal(
            "alert-backdrop",
            cx.listener(|this, _, _, cx| cx.emit(PromptResponse(this.cancel_answer()))),
            panel,
        ))
    }
}
