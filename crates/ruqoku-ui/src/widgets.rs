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

pub fn header(c: &Chrome, title: String) -> Div {
    div().px_3().py_2().border_b_1().border_color(c.border).text_sm().child(title)
}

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

pub fn common_value<I, T: PartialEq>(items: &[I], f: impl Fn(&I) -> T) -> Option<T> {
    let (first, rest) = items.split_first()?;
    let value = f(first);
    rest.iter().all(|it| f(it) == value).then_some(value)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCheck<'a> {
    Mixed,
    Selected(Option<&'a str>),
}

impl<'a> MenuCheck<'a> {
    pub fn from_shared(shared: Option<&'a Option<String>>) -> Self {
        match shared {
            None => MenuCheck::Mixed,
            Some(v) => MenuCheck::Selected(v.as_deref()),
        }
    }
}

pub fn value_menu(
    menu: PopupMenu,
    none: &str,
    values: &[(String, String)],
    checked: MenuCheck<'_>,
    kind: fn(Option<String>) -> MetaChange,
    pick: impl Fn(MetaChange, &mut App) + Clone + 'static,
) -> PopupMenu {
    let p = pick.clone();
    let none = PopupMenuItem::new(none.to_string()).checked(checked == MenuCheck::Selected(None));
    let mut menu = menu.item(none.on_click(move |_, _, cx| p(kind(None), cx)));
    for (id, name) in values {
        let (pick, value) = (pick.clone(), Some(id.clone()));
        let item = PopupMenuItem::new(name.clone()).checked(checked == MenuCheck::Selected(Some(id.as_str())));
        menu = menu.item(item.on_click(move |_, _, cx| pick(kind(value.clone()), cx)));
    }
    menu
}

pub fn confirm(
    msg: &str,
    detail: Option<&str>,
    confirm_label_key: &str,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let lang = cx.lang();
    let answers = [lang.t(confirm_label_key), lang.t("common.cancel")];
    let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
    let rx = window.prompt(PromptLevel::Warning, msg, detail, &answers, cx);
    async move { rx.await == Ok(0) }
}
