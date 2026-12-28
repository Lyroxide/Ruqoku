use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Subscription, Window,
};

use ruqoku_editor::Translate;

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
        let lang = cx.lang();
        let c = chrome(cx);
        let title = lang.t("cmd.take_snapshot_titled");
        let name = lang.t("inspector.snapshot_name");
        let panel = widgets::dialog("snapshot-prompt", title.clone(), widgets::DIALOG, &c);
        let body = widgets::dialog_body("snapshot-prompt-body").child(
            widgets::field_row(name.clone(), widgets::input(&self.input).aria_label(name), &c)
                .debug_selector(|| "snapshot-title".into()),
        );
        widgets::Form {
            title,
            focus: &self.focus,
            cancel_id: "snapshot-prompt-cancel",
            accept: widgets::primary_button("snapshot-prompt-take", lang.t("cmd.take_snapshot")),
            confirm: |this: &mut Self, _, cx| this.take(cx),
            cancel: |_, _, cx| cx.emit(SnapshotPromptEvent::Dismissed),
        }
        .show("snapshot-prompt-backdrop", panel, body, (String::new(), false), &c, cx)
    }
}
