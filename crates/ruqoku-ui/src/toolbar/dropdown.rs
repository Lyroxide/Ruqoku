use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    App, Context, Div, ElementId, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Role, SharedString, Styled, Window, div, prelude::*, px,
};

use crate::popup::{DropdownMenu, EDGE, PopupMenu, SIDE};
use crate::scale::{self, TypeScale};
use crate::theme::chrome;
use crate::widgets::{self, Named};

pub(crate) const INSET: f32 = 12.0;
const LEAST: f32 = 200.0;

pub(crate) fn word(id: &'static str, name: impl Into<SharedString>) -> Button {
    widgets::tool(id).debug_selector(move || id.into()).px(px(INSET)).named(name).dropdown_caret(true)
}

pub(crate) fn menu(
    button: Button,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    button.dropdown_menu(move |menu, window, cx| build(menu.min_w(px(LEAST)), window, cx))
}

pub(crate) fn panel(
    id: impl Into<ElementId>,
    button: Button,
    rows: impl Fn(&mut Window, &mut App) -> Div + 'static,
) -> Div {
    let open: Rc<RefCell<Option<FocusHandle>>> = Rc::default();
    let shown = open.clone();
    let popover = Popover::new(id).appearance(false).trigger(button).content(move |state, window, cx| {
        *shown.borrow_mut() = Some(state.focus_handle(cx));
        let ground = widgets::lifted(div().p(px(EDGE)), &chrome(cx));
        ground.child(rows(window, cx))
    });
    div()
        .flex_none()
        .on_key_down(move |e: &KeyDownEvent, window, cx| {
            if !open.borrow().as_ref().is_some_and(|f| f.contains_focused(window, cx)) {
                return;
            }
            match e.keystroke.key.as_str() {
                "down" => window.focus_next(cx),
                "up" => window.focus_prev(cx),
                _ => return,
            }
            cx.stop_propagation();
        })
        .child(popover)
}

pub(crate) fn rows() -> Div {
    div().flex().flex_col().min_w(px(LEAST - 2.0 * EDGE))
}

pub(crate) fn tick(
    id: &'static str,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let (c, label) = (chrome(cx), label.into());
    widgets::tool(id)
        .debug_selector(move || id.into())
        .w_full()
        .px(px(SIDE))
        .role(Role::MenuItemCheckBox)
        .toggled(on)
        .accessibility_label(label.clone())
        .child(div().flex_1().min_w_0().truncate().ui_body().child(label))
        .child(
            div().flex_none().size(scale::ICON).flex().items_center().justify_center().when(on, |d| {
                d.child(Icon::new(IconName::Check).small().text_color(c.accent_text))
            }),
        )
        .on_click(move |_, window, cx| press(window, cx))
}

pub(crate) fn choices(name: impl Into<SharedString>, choices: Option<impl IntoElement>, cx: &App) -> Div {
    div()
        .px(px(SIDE))
        .pt(px(2.0))
        .pb(px(SIDE - EDGE))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .capture_key_down(|e: &KeyDownEvent, window, cx| {
            match e.keystroke.key.as_str() {
                "down" => window.focus_next(cx),
                "up" => window.focus_prev(cx),
                _ => return,
            }
            cx.stop_propagation();
        })
        .child(div().ui_small().text_color(chrome(cx).muted).child(name.into()))
        .children(choices)
}

pub(crate) fn rule(cx: &App) -> Div {
    div().h(px(1.0)).mx(px(SIDE)).my(px(EDGE)).bg(chrome(cx).border)
}
