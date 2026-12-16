use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Pixels, Point, Render, Subscription,
    Window, anchored, deferred, div, prelude::*, px, rgb,
};

use ruqoku_core::edit::RubyTarget;
use ruqoku_core::export;

use crate::actions::{CancelPopover, NextNoteKind};
use crate::config::{EditorConfig, Translate};
use crate::keymap::context;
use crate::scale::TypeScale;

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
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(placeholder);
            if !existing.is_empty() {
                s = s.default_value(existing.clone());
            }
            s
        });
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, _window, cx| match ev {
            InputEvent::PressEnter { .. } => this.confirm(cx),
            InputEvent::Change => cx.notify(),
            InputEvent::Blur => this.cancel(cx),
            InputEvent::Focus => {}
        }));
        RubyPopover { target, base, input, anchor, done: false, _subs: subs }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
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
}

impl Render for RubyPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ruby = self.input.read(cx).value().trim().to_string();
        let cfg = cx.global::<EditorConfig>();
        let dark = cfg.dark();
        let (bg, fg, border, muted, warn) = if dark {
            (0x2A2A2E, 0xE8E8EA, 0x46464C, 0xA0A0A8, 0xE0A040)
        } else {
            (0xFFFFFF, 0x1E1E22, 0xD0D0D6, 0x6A6A72, 0xA05A10)
        };
        let advisory = if ruby.is_empty() { Vec::new() } else { export::ruby_advisory(&self.base, &ruby) };
        let mut panel = div()
            .key_context(context::RUBY_POPOVER)
            .on_action(cx.listener(|this, _: &CancelPopover, _, cx| this.cancel(cx)))
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::Escape, _, cx| this.cancel(cx)))
            // Tab and Shift+Tab choose a note's kind in the note box, which
            // shares this box's keys. A reading has no kind, so they stop
            // here: passed on, the window would move the keyboard out of the
            // box, which closes it and drops the reading typed.
            .on_action(|_: &NextNoteKind, _, _| {})
            .w(px(260.0))
            .p_2()
            .gap_2()
            .flex()
            .flex_col()
            .bg(rgb(bg))
            .text_color(rgb(fg))
            .border_1()
            .border_color(rgb(border))
            .rounded_md()
            .shadow_lg()
            .child(div().ui_small().text_color(rgb(muted)).child(cx.t("ruby.title")))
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
                    .text_color(rgb(warn))
                    .child(cx.t_args("ruby.advisory", &[("sites", &names.join("、"))])),
            );
        }
        if self.target.existing.is_some() {
            panel = panel.child(div().ui_small().text_color(rgb(muted)).child(cx.t("ruby.remove")));
        }
        deferred(anchored().position(self.anchor).snap_to_window_with_margin(px(8.0)).child(panel)).with_priority(1)
    }
}
