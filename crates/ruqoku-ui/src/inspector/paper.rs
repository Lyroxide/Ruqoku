//! What a memo looks like and what can be done with it, wherever it lies: on
//! its card in the details, on the page, or tucked into the band.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::Icon;
use gpui_kit::{
    App, BoxShadow, Div, InteractiveElement, MouseButton, ObjectFit, ParentElement, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledImage, Window, black, div, img, prelude::*, px,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::memos::MemoRef;

use crate::popup::{PopupMenu, PopupMenuItem};
use crate::project::Thumb;
use crate::theme::Chrome;
use crate::widgets::{self, IconButton};

/// A memo on its way from one place to another. Whatever stands for a memo
/// can be dragged with this, and the workspace follows it.
pub(crate) struct CarriedMemo(pub MemoRef);

/// What can be asked of a memo, on whichever of its places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoAct {
    /// Onto the page, or to the front of what is there.
    Out,
    /// Back to its card in the details.
    Home,
    Tuck,
    TuckAll,
    AddImage,
    /// Take off one of its pictures.
    Detach(usize),
    /// Show one of its pictures large over the page.
    Enlarge(usize),
    Delete,
}

/// A picture on a memo, as far as it has been read.
#[derive(Clone, Debug)]
pub(crate) struct Picture {
    pub thumb: Thumb,
    /// Its height over its width.
    pub tall: f32,
}

impl Picture {
    /// One that is still being read, or can't be.
    pub fn without_image(thumb: Thumb) -> Self {
        Picture { thumb, tall: 0.6 }
    }
}

/// How far a memo's paper stands off what is under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lift {
    Card,
    Slip,
    Held,
}

/// The paper of a memo, with its edge and its shadow. On e-paper the edge is
/// ink and nothing casts a shadow.
pub(crate) fn sheet<E: Styled>(e: E, lift: Lift, focused: bool, c: &Chrome) -> E {
    let e = e.bg(c.memo).rounded(px(2.0)).text_color(c.fg);
    let edge = |width: f32, color| BoxShadow::new(px(0.0), px(0.0), color).spread_radius(px(width));
    if c.eink {
        return e.shadow(vec![edge(if focused { 2.0 } else { 1.0 }, c.fg)]);
    }
    let (down, blur, shade) = match lift {
        Lift::Card => (1.0, 3.0, 0.12),
        Lift::Slip => (5.0, 16.0, 0.17),
        Lift::Held => (16.0, 34.0, 0.26),
    };
    let shade = black().opacity(shade * if c.dark { 2.4 } else { 1.0 });
    let shadow = BoxShadow::new(px(0.0), px(down), shade).blur_radius(px(blur));
    e.shadow(vec![shadow, if focused { edge(1.5, c.accent) } else { edge(1.0, c.memo_line) }])
}

/// A picture on a memo, to be given its size. It is dimmed a little in the
/// dark, where white paper would glare.
pub(crate) fn picture(p: &Picture, c: &Chrome) -> Div {
    let frame = div().relative().flex_none().rounded(px(1.0)).border_1().border_color(c.memo_line).bg(c.well);
    match &p.thumb {
        Thumb::Pending => frame,
        Thumb::Failed(_) => frame
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(AssetIcon::ImageOff).text_color(c.muted)),
        Thumb::Ready(path) => {
            let shade = c.dark.then(|| div().absolute().inset_0().bg(black().opacity(0.14)));
            frame
                .child(
                    img(path.clone())
                        .grayscale(c.eink)
                        .debug_selector(|| "memo-image".into())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
                .children(shade)
        }
    }
}

/// A picture pinned to a memo, to be given its size. A click shows it large,
/// and the button that comes up in its corner takes it off.
pub(crate) fn pinned(
    p: &Picture,
    i: usize,
    c: &Chrome,
    act: impl Fn(MemoAct, &mut Window, &mut App) + Clone + 'static,
    lang: Lang,
) -> Stateful<Div> {
    let group = SharedString::from(format!("memo-picture-{i}"));
    let ready = matches!(p.thumb, Thumb::Ready(_));
    let (enlarge, accent, raised) = (lang.t("memo.enlarge"), c.accent, c.raised);
    let (tip, detach) = (enlarge.clone(), act.clone());
    picture(p, c)
        .id(("memo-picture", i))
        .debug_selector(move || format!("memo-picture-{i}"))
        .group(group.clone())
        .role(Role::Button)
        .aria_label(enlarge)
        .tab_index(0)
        .focus_visible(move |d| d.border_color(accent))
        .when(ready, |d| {
            d.cursor_pointer()
                .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
                .on_click(move |_, window, cx| act(MemoAct::Enlarge(i), window, cx))
        })
        .child(
            div()
                .absolute()
                .top_1()
                .right_1()
                .rounded(px(3.0))
                .bg(raised)
                .when(ready, |d| d.opacity(0.0).group_hover(group, |d| d.opacity(1.0)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    widgets::mini_icon(("detach", i))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            detach(MemoAct::Detach(i), window, cx);
                        })
                        .icon_tip(AssetIcon::X, lang.t("inspector.detach")),
                ),
        )
}

/// The start of a memo on one line, or what it is when it has no words.
pub(crate) fn gist(text: &str, pictures: bool, most: usize, lang: Lang) -> String {
    let line = in_one_line(text, most);
    match (line.is_empty(), pictures) {
        (false, _) => line,
        (true, true) => lang.t("memo.only_image"),
        (true, false) => lang.t("memo.empty"),
    }
}

fn in_one_line(text: &str, most: usize) -> String {
    let lines: Vec<&str> = text.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect();
    let line = lines.join("　");
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// The menu of a memo. `tucked` says where it is when it is out, and
/// `several` that more than one lies on the page.
pub(crate) fn memo_menu(
    menu: PopupMenu,
    tucked: Option<bool>,
    several: bool,
    lang: Lang,
    act: impl Fn(MemoAct, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    let item = |key: &str, what: MemoAct| {
        let act = act.clone();
        PopupMenuItem::new(lang.t(key)).on_click(move |_, window, cx| act(what, window, cx))
    };
    let mut menu = menu;
    if tucked != Some(false) {
        menu = menu.item(item("memo.out", MemoAct::Out));
    }
    if tucked != Some(true) {
        menu = menu.item(item("memo.tuck", MemoAct::Tuck));
    }
    if tucked.is_some() {
        menu = menu.item(item("memo.home", MemoAct::Home));
    }
    if several {
        menu = menu.item(item("memo.tuck_all", MemoAct::TuckAll));
    }
    menu.separator()
        .item(item("memo.attach_menu", MemoAct::AddImage))
        .item(item("inspector.delete", MemoAct::Delete).danger())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memo_is_told_by_its_first_words_on_one_line() {
        assert_eq!(in_one_line("石段は百十八段。\n\n  踊り場は六十四段目。\n", 40), "石段は百十八段。　踊り場は六十四段目。");
        assert_eq!(in_one_line("石段は百十八段", 4), "石段は百…");
        assert_eq!(in_one_line("石段は百", 4), "石段は百");
        assert_eq!(gist(" \n", true, 9, Lang::Ja), "（画像）");
        assert_eq!(gist("", false, 9, Lang::Ja), "（空のメモ）");
    }
}
