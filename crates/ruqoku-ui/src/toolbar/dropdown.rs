//! The menus under the toolbar's words. The words of a row begin under the
//! word pressed, and what is chosen is ticked at the right.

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

/// The room before a word on the bar, which the words under it start at too.
pub(crate) const INSET: f32 = 12.0;
const LEAST: f32 = 200.0;

/// A word on the toolbar that opens a menu under it.
pub(crate) fn word(id: &'static str, name: impl Into<SharedString>) -> Button {
    widgets::tool(id).debug_selector(move || id.into()).px(px(INSET)).named(name).dropdown_caret(true)
}

/// `button` with the menu that `build` fills.
pub(crate) fn menu(
    button: Button,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    button.dropdown_menu(move |menu, window, cx| build(menu.min_w(px(LEAST)), window, cx))
}

/// `button` over rows that are ticked one after another, so the menu stays
/// open until the writer is done with it. `rows` is called whenever it is
/// drawn. The arrow keys go from row to row as they do in a menu.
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

/// The rows of a [`panel`], one under the other.
pub(crate) fn rows() -> Div {
    div().flex().flex_col().min_w(px(LEAST - 2.0 * EDGE))
}

/// A row of a [`panel`]: what it says is on or off, and pressing it changes
/// that and nothing else.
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

/// A row of a [`panel`] with choices side by side, one of which holds, under
/// what they are of. Up and down leave them for the next row, as from any
/// other; left and right go from one choice to the next.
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

/// The line between two groups of a [`panel`]'s rows.
pub(crate) fn rule(cx: &App) -> Div {
    div().h(px(1.0)).mx(px(SIDE)).my(px(EDGE)).bg(chrome(cx).border)
}
