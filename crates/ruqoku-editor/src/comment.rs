use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton, Pixels, Point, Render,
    Role, SharedString, Subscription, Toggled, Window, anchored, deferred, div, prelude::*, px,
};

use ruqoku_core::comments::Kind;
use ruqoku_core::i18n::quoted;
use ruqoku_core::theme::{Color, Colors};

use crate::actions::{CancelPopover, NextNoteKind};
use crate::colors::hsla;
use crate::config::{EditorConfig, Translate};
use crate::keymap::context;
use crate::note_ink;
use crate::scale::TypeScale;

pub(crate) const WIDTH: f32 = 300.0;

pub(crate) fn popover_panel(colors: &Colors, width: f32) -> Div {
    div()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .w(px(width))
        .p_2()
        .gap_2()
        .flex()
        .flex_col()
        .bg(hsla(colors.raised))
        .text_color(hsla(colors.ink))
        .map(|d| match colors.eink {
            true => d.border(px(1.5)).border_color(hsla(colors.ink)),
            false => d.border_1().border_color(hsla(colors.line)).shadow_lg(),
        })
        .rounded_md()
}

pub enum CommentPopoverEvent {
    Confirm(Kind, String),
    Cancel,
}

const KINDS: [Kind; 2] = [Kind::REVISION, Kind::FORESHADOWING];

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
        quote: String,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = cx.t(placeholder_key(&Kind::REVISION));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subs = vec![cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.confirm(cx),
            // Focus that moves elsewhere in the window closes the box, or it
            // would stay open over an editor that has put its shortcuts aside
            // for it. GPUI also reports the window going to the background as
            // a blur; the box stays open then, with what was typed.
            InputEvent::Blur if window.is_window_active() => this.cancel(cx),
            InputEvent::Blur | InputEvent::Focus | InputEvent::Change => {}
        })];
        CommentPopover { quote, kind: Kind::REVISION, input, anchor, done: false, _subs: subs }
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

    pub(crate) fn keep_open(&mut self) {
        self.done = false;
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
            cx.emit(CommentPopoverEvent::Confirm(self.kind.clone(), text));
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        cx.emit(CommentPopoverEvent::Cancel);
    }

    fn kinds(&self, colors: &Colors, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut row = div()
            .id("comment-kinds")
            .role(Role::RadioGroup)
            .aria_label(SharedString::from(cx.t("comment.kind")))
            .flex()
            .gap_1();
        for kind in KINDS {
            let chosen = kind == self.kind;
            let ink = note_ink::of(&kind, colors);
            let label = cx.t(kind.label_key());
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
                    .border_color(hsla(if chosen { ink.line } else { Color::CLEAR }))
                    .text_color(hsla(if chosen { ink.text } else { colors.ink2 }))
                    .when(chosen, |d| d.bg(hsla(ink.fill)))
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
        let colors = *cx.global::<EditorConfig>().colors();
        let quote_line = if self.quote.is_empty() {
            None
        } else {
            let formatted = quoted(&self.quote, cx.lang());
            Some(
                div()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(hsla(note_ink::of(&self.kind, &colors).fill))
                    .ui_small()
                    .text_color(hsla(colors.ink))
                    .truncate()
                    .child(formatted),
            )
        };
        let kinds = self.kinds(&colors, cx);
        let panel = popover_panel(&colors, WIDTH)
            .id("comment-popover")
            .debug_selector(|| "comment-popover".into())
            .key_context(context::RUBY_POPOVER)
            .on_action(cx.listener(|this, _: &CancelPopover, _, cx| this.cancel(cx)))
            .on_action(cx.listener(|this, _: &NextNoteKind, window, cx| this.next_kind(window, cx)))
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::Escape, _, cx| this.cancel(cx)))
            .on_action(|_: &gpui_kit::component::input::Enter, _, _| {})
            .child(kinds)
            .children(quote_line)
            .child(Input::new(&self.input))
            .child(div().ui_small().text_color(hsla(colors.ink2)).child(cx.t("comment.hint")));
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
