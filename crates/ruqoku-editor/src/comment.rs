use std::ops::Range;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton, Pixels, Point, Render,
    Subscription, Window, anchored, deferred, div, prelude::*, px, rgb,
};

use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::Lang;

use crate::actions::CancelPopover;
use crate::config::{EditorConfig, Translate};
use crate::keymap::context;
use crate::scale::TypeScale;

pub enum CommentPopoverEvent {
    /// Save a new revision note anchored to `range` with `body`.
    Confirm(Range<Pos>, String),
    Cancel,
}

pub struct CommentPopover {
    range: Range<Pos>,
    quote: String,
    input: Entity<InputState>,
    anchor: Point<Pixels>,
    done: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CommentPopoverEvent> for CommentPopover {}

impl Focusable for CommentPopover {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl CommentPopover {
    pub fn new(
        range: Range<Pos>,
        quote: String,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = cx.t("comment.placeholder");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subs = vec![cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.confirm(cx),
            InputEvent::Change => cx.notify(),
            // Focus that moves elsewhere in the window closes the box, or it
            // would stay open over an editor that has put its shortcuts aside
            // for it. GPUI also reports the window going to the background as
            // a blur; the box stays open then, with what was typed.
            InputEvent::Blur if window.is_window_active() => this.cancel(cx),
            InputEvent::Blur | InputEvent::Focus => {}
        })];
        CommentPopover { range, quote, input, anchor, done: false, _subs: subs }
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |s, cx| s.focus(window, cx));
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            cx.emit(CommentPopoverEvent::Cancel);
        } else {
            cx.emit(CommentPopoverEvent::Confirm(self.range.clone(), text));
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        cx.emit(CommentPopoverEvent::Cancel);
    }
}

impl Render for CommentPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = cx.global::<EditorConfig>();
        let dark = cfg.dark();
        let (bg, fg, border, muted, quote_bg) = if dark {
            (0x2A2A2E, 0xE8E8EA, 0x46464C, 0xA0A0A8, 0x353226)
        } else {
            (0xFFFFFF, 0x1E1E22, 0xD0D0D6, 0x6A6A72, 0xFAF3DC)
        };
        let quote_line = if self.quote.is_empty() {
            None
        } else {
            let formatted = match cx.lang() {
                Lang::Ja => format!("「{}」", self.quote),
                Lang::En => format!("“{}”", self.quote),
            };
            Some(
                div()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(rgb(quote_bg))
                    .ui_small()
                    .text_color(rgb(fg))
                    .truncate()
                    .child(formatted),
            )
        };
        let panel = div()
            .id("comment-popover")
            .debug_selector(|| "comment-popover".into())
            .key_context(context::RUBY_POPOVER)
            .on_action(cx.listener(|this, _: &CancelPopover, _, cx| this.cancel(cx)))
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::Escape, _, cx| this.cancel(cx)))
            .on_action(|_: &gpui_kit::component::input::Enter, _, _| {})
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(300.0))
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
            .child(div().ui_small().text_color(rgb(muted)).child(cx.t("comment.title")))
            .children(quote_line)
            .child(Input::new(&self.input))
            .child(div().ui_small().text_color(rgb(muted)).child(cx.t("comment.hint")));
        let backdrop = div()
            .id("comment-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.cancel(cx)));
        div().absolute().inset_0().child(backdrop).child(
            deferred(anchored().position(self.anchor).snap_to_window_with_margin(px(8.0)).child(panel))
                .with_priority(2),
        )
    }
}
