//! The fixed header shared by Settings and the offline guide.
use crate::scale::{self, TypeScale};
use crate::theme::chrome;
use crate::widgets;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

pub(crate) const COLUMN_W: f32 = 800.0;
pub(crate) const MARGIN: f32 = 32.0;
const TAB_H: f32 = 36.0;

pub(crate) struct Tab<'a> {
    pub name: String,
    pub icon: Icon,
    pub selected: bool,
    pub focus: Option<&'a FocusHandle>,
}

/// Whether every tab can show its name beside its icon in `room`.
fn tab_names_fit(tabs: &[Tab<'_>], room: f32, window: &mut Window, cx: &App) -> bool {
    let mut font = crate::app::interface_font(cx);
    // The chosen tab's name is bold, so measure every name as it.
    font.weight = gpui_kit::FontWeight::BOLD;
    let text = window.text_system().clone();
    let gaps = 4.0 * (tabs.len().saturating_sub(1)) as f32;
    // The track's padding and edge, and each tab's padding, icon and gap.
    let mut width = 2.0 * 5.0 + gaps;
    for Tab { name, .. } in tabs {
        let run = gpui_kit::TextRun {
            len: name.len(),
            font: font.clone(),
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = text.shape_line(SharedString::from(name.clone()), scale::PAGE, &[run], None);
        width += line.width.as_f32() + 2.0 * 14.0 + 16.0 + 8.0;
    }
    width <= room
}

/// The bar of tabs: each a pill with its icon and name, or its icon
/// alone with the name in a tooltip where the names don't all fit. A
/// search lights none, as its results come from all of them.
pub(crate) fn tab_bar<V: 'static>(
    title: String,
    tabs: Vec<Tab<'_>>,
    select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Copy + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let c = chrome(cx);
    let room = window.viewport_size().width.as_f32() - 2.0 * MARGIN;
    let named = tab_names_fit(&tabs, room, window, cx);
    let mut bar = div()
        .id("page-tabs")
        .role(Role::TabList)
        .aria_label(title)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .p_1()
        .rounded_full()
        .border_1()
        .border_color(c.card_edge)
        .bg(c.card);
    for (i, Tab { name, icon, selected: sel, focus }) in tabs.into_iter().enumerate() {
        let tip = name.clone();
        // The name in bold, unseen, holds the tab at the width it takes
        // when chosen, so choosing a tab doesn't shift the bar.
        let label = div().relative().child(widgets::strong(div().ui_page().invisible()).child(name.clone())).child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .map(|d| if sel { widgets::strong(d.ui_page()) } else { d.ui_page() })
                .child(name.clone()),
        );
        bar = bar.child(
            div()
                .id(SharedString::from(format!("cat-{i}")))
                .debug_selector(move || format!("cat-{i}"))
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(sel)
                .h(px(TAB_H))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .rounded_full()
                .cursor_pointer()
                .map(|d| if named { d.px(px(14.0)) } else { d.w(px(TAB_H)) })
                .text_color(if sel { widgets::chosen_ink(&c) } else { widgets::offered_ink(&c) })
                .when(sel, |d| d.bg(c.selected))
                .when(!sel, |d| d.hover(|d| d.bg(c.hover).text_color(c.fg)))
                .when_some(focus, |d, handle| {
                    d.track_focus(handle)
                        .tab_index(0)
                        .tab_stop(sel)
                        .focus_visible(|s| s.border_1().border_color(c.accent))
                })
                .child(icon)
                .when(named, |d| d.child(label))
                .when(!named, |d| d.tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx)))
                .on_click(cx.listener(move |this, _, window, cx| select(this, i, window, cx))),
        );
    }
    bar.into_any_element()
}

pub(crate) fn header(back: impl IntoElement, field: &Entity<InputState>, tabs: impl IntoElement, cx: &App) -> Div {
    let c = chrome(cx);
    // The keys that reach the field, at its end while it's empty.
    let platform = widgets::key_platform(cx);
    let keys = field
        .read(cx)
        .value()
        .is_empty()
        .then(|| widgets::shortcut(cx, "ruqoku::FocusSettingsSearch"))
        .flatten()
        .map(|k| widgets::key_caps_sized(&k, platform, &c, 22.0));
    let search = Input::new(field)
        .large()
        .h(scale::PAGE_SEARCH)
        .py_0()
        .cleanable(true)
        .prefix(Icon::new(IconName::Search).text_color(c.muted))
        .when_some(keys, |i, keys| i.suffix(keys));
    div()
        .flex_none()
        .px(px(MARGIN))
        .pt_4()
        .pb_3()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .border_b_1()
        .border_color(c.border)
        .child(
            div()
                .w_full()
                .max_w(px(COLUMN_W))
                .flex()
                .items_center()
                .gap_3()
                .child(back)
                .child(div().flex_1().min_w_0().child(search)),
        )
        .child(tabs)
}
