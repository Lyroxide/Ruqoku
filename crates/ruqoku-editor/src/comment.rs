use std::ops::Range;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla, IntoElement, MouseButton, Pixels, Point, Render,
    Role, SharedString, Subscription, Toggled, Window, anchored, deferred, div, prelude::*, px, rgb,
};

use ruqoku_core::comments::Kind;
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::Lang;

use crate::actions::{CancelPopover, NextNoteKind};
use crate::config::{EditorConfig, Translate};
use crate::keymap::context;
use crate::note_ink;
use crate::scale::TypeScale;

pub enum CommentPopoverEvent {
    /// Save a new note of `kind` anchored to `range` with `body`.
    Confirm(Range<Pos>, Kind, String),
    Cancel,
}

/// The kinds the box adds, in the order it offers them.
const KINDS: [Kind; 2] = [Kind::REVISION, Kind::FORESHADOWING];

fn label_key(kind: &Kind) -> &'static str {
    match kind {
        Kind::Foreshadowing { .. } => "comment.kind_foreshadowing",
        _ => "comment.kind_revision",
    }
}

fn selector(kind: &Kind) -> &'static str {
    match kind {
        Kind::Foreshadowing { .. } => "comment-kind-foreshadowing",
        _ => "comment-kind-revision",
    }
}

fn placeholder_key(kind: &Kind) -> &'static str {
    match kind {
        Kind::Foreshadowing { .. } => "comment.placeholder_foreshadowing",
        _ => "comment.placeholder",
    }
}

pub struct CommentPopover {
    range: Range<Pos>,
    quote: String,
    kind: Kind,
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
        let placeholder = cx.t(placeholder_key(&Kind::REVISION));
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
        CommentPopover { range, quote, kind: Kind::REVISION, input, anchor, done: false, _subs: subs }
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// The kind of note Enter adds.
    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Makes Enter add a note of `kind`. The field keeps the focus and what
    /// was typed in it.
    pub fn set_kind(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind != kind {
            let placeholder = cx.t(placeholder_key(&kind));
            self.input.update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            self.kind = kind;
            cx.notify();
        }
    }

    fn next_kind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = KINDS.iter().position(|k| *k == self.kind).unwrap_or(0);
        self.set_kind(KINDS[(at + 1) % KINDS.len()].clone(), window, cx);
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
            cx.emit(CommentPopoverEvent::Confirm(self.range.clone(), self.kind.clone(), text));
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        cx.emit(CommentPopoverEvent::Cancel);
    }

    /// The choice between the kinds, each in its own colour. Pressing one
    /// leaves the focus in the field, which closes the box when it loses it.
    fn kinds(&self, dark: bool, muted: Hsla, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut row = div()
            .id("comment-kinds")
            .role(Role::RadioGroup)
            .aria_label(SharedString::from(cx.t("comment.kind")))
            .flex()
            .gap_1();
        for kind in KINDS {
            let chosen = kind == self.kind;
            let ink = note_ink::line(&kind, dark);
            let label = cx.t(label_key(&kind));
            let id = selector(&kind);
            row = row.child(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .role(Role::RadioButton)
                    .aria_label(SharedString::from(label.clone()))
                    .aria_toggled(if chosen { Toggled::True } else { Toggled::False })
                    .px_1p5()
                    .py(px(1.0))
                    .rounded_sm()
                    .ui_small()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if chosen { ink } else { gpui_kit::transparent_black() })
                    .text_color(if chosen { ink } else { muted })
                    .when(chosen, |d| d.bg(ink.opacity(if dark { 0.18 } else { 0.12 })))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.set_kind(kind.clone(), window, cx);
                        }),
                    )
                    .child(label),
            );
        }
        row
    }
}

impl Render for CommentPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = cx.global::<EditorConfig>();
        let dark = cfg.dark();
        let (bg, fg, border, muted) =
            if dark { (0x2A2A2E, 0xE8E8EA, 0x46464C, 0xA0A0A8) } else { (0xFFFFFF, 0x1E1E22, 0xD0D0D6, 0x6A6A72) };
        let wash = note_ink::wash(&self.kind, dark).unwrap_or_else(|| rgb(border).into());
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
                    .bg(wash.opacity(if dark { 0.22 } else { 0.18 }))
                    .ui_small()
                    .text_color(rgb(fg))
                    .truncate()
                    .child(formatted),
            )
        };
        let kinds = self.kinds(dark, rgb(muted).into(), cx);
        let panel = div()
            .id("comment-popover")
            .debug_selector(|| "comment-popover".into())
            .key_context(context::RUBY_POPOVER)
            .on_action(cx.listener(|this, _: &CancelPopover, _, cx| this.cancel(cx)))
            .on_action(cx.listener(|this, _: &NextNoteKind, window, cx| this.next_kind(window, cx)))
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
            .child(kinds)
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
