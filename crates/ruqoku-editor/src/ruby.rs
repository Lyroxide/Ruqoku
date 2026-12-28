use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Pixels, Point, Render, Subscription,
    Window, anchored, deferred, div, prelude::*, px,
};

use ruqoku_core::edit::RubyTarget;
use ruqoku_core::export;

use crate::actions::{CancelPopover, NextNoteKind};
use crate::colors::hsla;
use crate::config::{EditorConfig, Translate};
use crate::keymap::context;
use crate::scale::TypeScale;

pub(crate) const WIDTH: f32 = 260.0;

pub enum RubyPopoverEvent {
    /// Apply this ruby text to the target; empty removes the ruby.
    Confirm(RubyTarget, String),
    Cancel,
}

pub struct RubyPopover {
    target: RubyTarget,
    base: String,
    input: Entity<InputState>,
    anchor: Point<Pixels>,
    done: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<RubyPopoverEvent> for RubyPopover {}

impl Focusable for RubyPopover {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl RubyPopover {
    pub fn new(
        target: RubyTarget,
        base: String,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let existing = target.existing.clone().unwrap_or_default();
        let placeholder = cx.t("ruby.placeholder");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(existing));
        let subs = vec![cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.confirm(cx),
            InputEvent::Change => cx.notify(),
            InputEvent::Blur if window.is_window_active() => this.cancel(cx),
            InputEvent::Blur | InputEvent::Focus => {}
        })];
        RubyPopover { target, base, input, anchor, done: false, _subs: subs }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    pub(crate) fn keep_open(&mut self) {
        self.done = false;
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        let text = self.input.read(cx).value().trim().to_string();
        cx.emit(RubyPopoverEvent::Confirm(self.target.clone(), text));
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        cx.emit(RubyPopoverEvent::Cancel);
    }

    fn stay_open_on_tab(&mut self, _: &NextNoteKind, _: &mut Window, _: &mut Context<Self>) {}
}

impl Render for RubyPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ruby = self.input.read(cx).value().trim().to_string();
        let colors = *cx.global::<EditorConfig>().colors();
        let advisory = if ruby.is_empty() { Vec::new() } else { export::ruby_advisory(&self.base, &ruby) };
        let mut panel = crate::comment::popover_panel(&colors, WIDTH)
            .key_context(context::RUBY_POPOVER)
            .on_action(cx.listener(|this, _: &CancelPopover, _, cx| this.cancel(cx)))
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::Escape, _, cx| this.cancel(cx)))
            .on_action(cx.listener(Self::stay_open_on_tab))
            .child(div().ui_small().text_color(hsla(colors.ink2)).child(cx.t("ruby.title")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .py_1()
                    .child(div().ui_small().min_h(px(14.0)).child(ruby.clone()))
                    .child(div().ui_heading().child(self.base.clone())),
            )
            .child(Input::new(&self.input));
        if !advisory.is_empty() {
            let names: Vec<String> = advisory.iter().map(|s| cx.t(s.key())).collect();
            panel = panel.child(
                div()
                    .ui_small()
                    .text_color(hsla(colors.warning))
                    .child(cx.t_args("ruby.advisory", &[("sites", &names.join(&cx.t("common.list_sep")))])),
            );
        }
        if self.target.existing.is_some() {
            panel = panel.child(div().ui_small().text_color(hsla(colors.ink2)).child(cx.t("ruby.remove")));
        }
        deferred(anchored().position(self.anchor).snap_to_window_with_margin(px(8.0)).child(panel)).with_priority(1)
    }
}
