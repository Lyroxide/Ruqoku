//! "Add web page…": asks for the address of the page to add.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, div, px,
};

use ruqoku_core::web::WebUrl;
use ruqoku_editor::Translate;

use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets;

#[derive(Clone, Debug)]
pub enum WebPromptEvent {
    Add(WebUrl),
    Dismissed,
}

pub struct WebPrompt {
    input: Entity<InputState>,
    focus: FocusHandle,
    /// The entry was refused as no web address; cleared once it changes.
    invalid: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<WebPromptEvent> for WebPrompt {}

impl Focusable for WebPrompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WebPrompt {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![cx.subscribe(&input, |this: &mut Self, _, ev: &InputEvent, cx| match ev {
            InputEvent::PressEnter { .. } => this.add(cx),
            InputEvent::Change if this.invalid => {
                this.invalid = false;
                cx.notify();
            }
            _ => {}
        })];
        input.update(cx, |s, cx| {
            s.set_placeholder("https://", window, cx);
            s.focus(window, cx);
        });
        WebPrompt { input, focus: cx.focus_handle(), invalid: false, _subs: subs }
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn is_invalid(&self) -> bool {
        self.invalid
    }

    pub fn add(&mut self, cx: &mut Context<Self>) {
        match WebUrl::from_input(&self.input.read(cx).value()) {
            Some(url) => cx.emit(WebPromptEvent::Add(url)),
            None => {
                self.invalid = true;
                cx.notify();
            }
        }
    }
}

impl Render for WebPrompt {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let title = widgets::command_title(lang.t("cmd.add_web_page"));
        let under = if self.invalid {
            widgets::readout("web-prompt-invalid", lang.t("webpage.prompt_invalid"), true)
                .debug_selector(|| "web-prompt-invalid".into())
                .text_color(c.danger)
        } else {
            widgets::readout("web-prompt-hint", lang.t("webpage.prompt"), false).text_color(c.muted)
        };
        let address = lang.t("webpage.address");
        let field = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(widgets::input(&self.input).aria_label(address.clone()))
            .child(under.ui_small().line_height(px(20.0)));
        let panel = widgets::dialog("web-prompt", title.clone(), widgets::DIALOG, &c);
        let body = widgets::dialog_body("web-prompt-body").child(widgets::field_row(address, field, &c));
        widgets::Form {
            title,
            focus: &self.focus,
            cancel_id: "web-prompt-cancel",
            accept: widgets::primary_button("web-prompt-add", lang.t("webpage.add")),
            confirm: |this: &mut Self, _, cx| this.add(cx),
            cancel: |_, _, cx| cx.emit(WebPromptEvent::Dismissed),
        }
        .show("web-prompt-backdrop", panel, body, (String::new(), false), &c, cx)
    }
}
