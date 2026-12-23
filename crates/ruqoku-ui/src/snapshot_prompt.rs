//! "Take snapshot with title": asks for the title.

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Subscription, Window,
};

use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::theme::chrome;
use crate::widgets::{self, Named};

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
        let lang = cx.lang();
        let c = chrome(cx);
        let title = lang.t("cmd.take_snapshot_titled");
        let name = lang.t("inspector.snapshot_name");
        let panel = widgets::dialog("snapshot-prompt", title.clone(), widgets::DIALOG, &c)
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| {
                // A button that has the keyboard answers Enter itself.
                if this.focus.is_focused(window) { this.take(cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(SnapshotPromptEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(SnapshotPromptEvent::Dismissed)))
            // The field passes Enter on once it has taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .child(widgets::header(
                &c,
                title,
                widgets::close_button(
                    "snapshot-prompt-close",
                    cx,
                    cx.listener(|_, _, _, cx| cx.emit(SnapshotPromptEvent::Dismissed)),
                ),
                cx,
            ))
            .child(
                widgets::dialog_body("snapshot-prompt-body").child(
                    widgets::field_row(name.clone(), widgets::input(&self.input).aria_label(name), &c)
                        .debug_selector(|| "snapshot-title".into()),
                ),
            )
            .child(widgets::footer(
                &c,
                String::new(),
                false,
                widgets::button("snapshot-prompt-cancel")
                    .debug_selector(|| "snapshot-prompt-cancel".into())
                    .named(lang.t("common.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SnapshotPromptEvent::Dismissed))),
                widgets::button("snapshot-prompt-take")
                    .debug_selector(|| "snapshot-prompt-take".into())
                    .primary()
                    .named(lang.t("cmd.take_snapshot"))
                    .on_click(cx.listener(|this, _, _, cx| this.take(cx))),
            ));
        widgets::centred_modal(
            "snapshot-prompt-backdrop",
            cx.listener(|_, _, _, cx| cx.emit(SnapshotPromptEvent::Dismissed)),
            panel,
        )
    }
}
