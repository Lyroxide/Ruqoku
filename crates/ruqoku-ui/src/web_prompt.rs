//! "Add web page…": asks for the address of the page to add.

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, div, px,
};

use ruqoku_core::web::WebUrl;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, Named};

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

    /// Whether the entry was refused as no web address.
    pub fn is_invalid(&self) -> bool {
        self.invalid
    }

    /// Adds the page at the address typed, when it is one.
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
        let title = lang.t("cmd.add_web_page");
        // Under the field it is about, where the hint was.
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
        let panel = widgets::dialog("web-prompt", title.trim_end_matches('…').to_string(), widgets::DIALOG, &c)
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| {
                // A button that has the keyboard answers Enter itself.
                if this.focus.is_focused(window) { this.add(cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(WebPromptEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(WebPromptEvent::Dismissed)))
            // The field passes Enter on once it has taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .child(widgets::header(
                &c,
                title,
                widgets::close_button(
                    "web-prompt-close",
                    cx,
                    cx.listener(|_, _, _, cx| cx.emit(WebPromptEvent::Dismissed)),
                ),
                cx,
            ))
            .child(widgets::dialog_body("web-prompt-body").child(widgets::field_row(address, field, &c)))
            .child(widgets::footer(
                &c,
                String::new(),
                false,
                widgets::button("web-prompt-cancel")
                    .debug_selector(|| "web-prompt-cancel".into())
                    .named(lang.t("common.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WebPromptEvent::Dismissed))),
                widgets::button("web-prompt-add")
                    .debug_selector(|| "web-prompt-add".into())
                    .primary()
                    .named(lang.t("webpage.add"))
                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
            ));
        widgets::centred_modal(
            "web-prompt-backdrop",
            cx.listener(|_, _, _, cx| cx.emit(WebPromptEvent::Dismissed)),
            panel,
        )
    }
}
