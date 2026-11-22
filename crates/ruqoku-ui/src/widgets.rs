//! Pieces the shell's dialogs and pages share.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Selectable, Sizable};
use gpui_kit::{
    App, Context, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, PromptLevel,
    SharedString, Styled, Window, div, prelude::*, px,
};

use ruqoku_core::project::MetaChange;
use ruqoku_editor::Translate;

use crate::theme::Chrome;

/// `panel` over the window, `top` from its top and centred across it, over a
/// backdrop that calls `on_cancel` when pressed. `occlude` keeps the press
/// from what lies under the backdrop, and `dim` darkens it.
pub fn modal(
    id: &'static str,
    top: f32,
    occlude: bool,
    dim: bool,
    on_cancel: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    panel: impl IntoElement,
) -> Div {
    let backdrop = div()
        .id(id)
        .absolute()
        .inset_0()
        .when(occlude, |d| d.occlude())
        .when(dim, |d| d.bg(gpui_kit::black().opacity(0.2)))
        .on_mouse_down(MouseButton::Left, on_cancel);
    div()
        .absolute()
        .inset_0()
        .child(backdrop)
        .child(div().absolute().top(px(top)).left_0().right_0().flex().justify_center().child(panel))
}

/// A dialog's head: its title over a line.
pub fn header(c: &Chrome, title: String) -> Div {
    div().px_3().py_2().border_b_1().border_color(c.border).text_sm().child(title)
}

/// A dialog's foot: `summary`, cut short when long and in the danger colour
/// when it tells of an `error`, then the `cancel` and `confirm` buttons.
pub fn footer(c: &Chrome, summary: String, error: bool, cancel: Button, confirm: Button) -> Div {
    div()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(c.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(div().min_w_0().truncate().text_xs().text_color(if error { c.danger } else { c.muted }).child(summary))
        .child(div().flex().gap_2().child(cancel).child(confirm))
}

/// A row of small buttons, one for each option's value and label, with the
/// value `current` selected and the options not enabled greyed out. Each
/// button's id is `id` and its place; pressing it calls `on` with its value.
pub fn choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Div {
    let mut d = div().flex().flex_wrap().gap_1();
    for (i, (v, label, enabled)) in options.into_iter().enumerate() {
        let on = on.clone();
        let sel = v == current;
        d = d.child(
            Button::new(SharedString::from(format!("{id}-{i}")))
                .xsmall()
                .label(label)
                .selected(sel)
                .disabled(!enabled)
                .when(!sel, |b| b.ghost())
                .on_click(cx.listener(move |this, _, window, cx| on(this, v, window, cx))),
        );
    }
    d
}

/// The value `f` gives every one of `items`, or None when they differ
/// (SH-9).
pub fn shared<I, T: PartialEq>(items: &[I], f: impl Fn(&I) -> T) -> Option<T> {
    let first = f(&items[0]);
    items.iter().all(|it| f(it) == first).then_some(first)
}

/// `menu` with "none" and then each of `values`, an id and a name, for a
/// label or a status: picking one calls `pick` with `kind` of its id, or of
/// None. The value `now` names, when given, is checked.
pub fn value_menu(
    menu: PopupMenu,
    none: &str,
    values: &[(String, String)],
    now: Option<&Option<String>>,
    kind: fn(Option<String>) -> MetaChange,
    pick: impl Fn(MetaChange, &mut App) + Clone + 'static,
) -> PopupMenu {
    let p = pick.clone();
    let none = PopupMenuItem::new(none.to_string()).checked(now == Some(&None));
    let mut menu = menu.item(none.on_click(move |_, _, cx| p(kind(None), cx)));
    for (id, name) in values {
        let (pick, value) = (pick.clone(), Some(id.clone()));
        let item = PopupMenuItem::new(name.clone()).checked(now == Some(&value));
        menu = menu.item(item.on_click(move |_, _, cx| pick(kind(value.clone()), cx)));
    }
    menu
}

/// Asks `msg`, with `detail` under it, as a warning offering the answer
/// that the text key `yes` names, and Cancel. The future tells whether the
/// writer chose `yes`.
pub fn confirm(
    msg: &str,
    detail: Option<&str>,
    yes: &str,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let lang = cx.lang();
    let answers = [lang.t(yes), lang.t("common.cancel")];
    let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
    let rx = window.prompt(PromptLevel::Warning, msg, detail, &answers, cx);
    async move { rx.await == Ok(0) }
}
