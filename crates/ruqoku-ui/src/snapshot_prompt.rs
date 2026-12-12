use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, div, px,
};

use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets;

#[derive(Clone, Debug)]
pub enum SnapshotPromptEvent {
    Take(String),
    Dismissed,
}

pub struct SnapshotPrompt {
    input: Entity<InputState>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SnapshotPromptEvent> for SnapshotPrompt {}

impl Focusable for SnapshotPrompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SnapshotPrompt {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            widgets::placeholder(&input, "inspector.snapshot_title", window, cx),
            cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.take(cx);
                }
            }),
        ];
        input.update(cx, |s, cx| s.focus(window, cx));
        SnapshotPrompt { input, focus: cx.focus_handle(), _subs: subs }
    }

    pub fn take(&mut self, cx: &mut Context<Self>) {
        let title = self.input.read(cx).value().trim().to_string();
        cx.emit(SnapshotPromptEvent::Take(title));
    }
}

impl Render for SnapshotPrompt {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.take(cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(SnapshotPromptEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(SnapshotPromptEvent::Dismissed)))
            // The field passes Enter on once it has taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .occlude()
            .w(px(420.0))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(10.0))
            .shadow_lg()
            .ui_body()
            .child(div().ui_small().text_color(c.muted).child(cx.t("cmd.take_snapshot_titled")))
            .child(Input::new(&self.input).small());
        widgets::modal(
            "snapshot-prompt-backdrop",
            widgets::MODAL_TOP,
            true,
            false,
            cx.listener(|_, _, _, cx| cx.emit(SnapshotPromptEvent::Dismissed)),
            panel,
        )
    }
}
