//! "Add web page…" (RS-6): asks for the address of the page to add.

use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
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

    /// Whether the entry was refused as no web address.
    pub fn is_invalid(&self) -> bool {
        self.invalid
    }

    /// Adds the page at the address typed, when it is one (SP-2).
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
        let error = self.invalid.then(|| {
            div().ui_small().text_color(c.danger).child(widgets::readout(
                "web-prompt-invalid",
                lang.t("webpage.prompt_invalid"),
                true,
            ))
        });
        let panel = div()
            .id("web-prompt")
            .debug_selector(|| "web-prompt".into())
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.add(cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(WebPromptEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(WebPromptEvent::Dismissed)))
            // The field passes Enter on once it has taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .occlude()
            .w(px(480.0))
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
            .child(div().ui_small().text_color(c.muted).child(lang.t("webpage.prompt")))
            .child(
                div().flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(&self.input).small())).child(
                    Button::new("web-prompt-add")
                        .primary()
                        .small()
                        .label(lang.t("webpage.add"))
                        .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                ),
            )
            .children(error);
        widgets::modal(
            "web-prompt-backdrop",
            widgets::MODAL_TOP,
            true,
            false,
            cx.listener(|_, _, _, cx| cx.emit(WebPromptEvent::Dismissed)),
            panel,
        )
    }
}
