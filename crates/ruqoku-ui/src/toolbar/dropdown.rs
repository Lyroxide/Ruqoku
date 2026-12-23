//! The menus under the toolbar's words. A row is as tall as the controls on
//! the bar, its words are the bar's size and begin under the word pressed,
//! and what is chosen is ticked at the right. Menus that open further menus,
//! and those under the right button, keep the kit's own rows.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    App, Context, Div, ElementId, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Role, SharedString, Styled, Window, div, prelude::*, px,
};

use crate::scale::{self, TypeScale};
use crate::theme::chrome;
use crate::widgets::{self, Named};

/// The room before a word on the bar, which the words under it start at too.
pub(crate) const INSET: f32 = 12.0;
/// The room round the rows of a menu.
const EDGE: f32 = 4.0;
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
    button.dropdown_menu(move |menu, window, cx| {
        build(menu.check_side(gpui_kit::component::Side::Right).min_w(px(LEAST)), window, cx)
    })
}

/// A row of such a menu, with the keys of `command` at its end when it has any.
pub(crate) fn row(label: impl Into<SharedString>, command: Option<&str>, cx: &App) -> PopupMenuItem {
    let label = label.into();
    let keys = command.and_then(|id| widgets::shortcut(cx, id));
    let platform = widgets::key_platform(cx);
    PopupMenuItem::element(move |_, cx| {
        let c = chrome(cx);
        div()
            .flex_1()
            .h(scale::CONTROL)
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .ui_body()
            .child(gpui_kit::Text::new("label".into(), label.clone()))
            .children(keys.as_ref().map(|keys| widgets::key_caps(keys, platform, &c)))
    })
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
    let popover = Popover::new(id).p(px(EDGE)).trigger(button).content(move |state, window, cx| {
        *shown.borrow_mut() = Some(state.focus_handle(cx));
        rows(window, cx)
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
        .px(px(INSET - EDGE))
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

/// The line between two groups of a [`panel`]'s rows.
pub(crate) fn rule(cx: &App) -> Div {
    div().h(px(1.0)).mx(px(INSET - EDGE)).my(px(EDGE)).bg(chrome(cx).border)
}
