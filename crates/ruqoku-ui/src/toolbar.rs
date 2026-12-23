//! The bar along the top of every window: the seal, which holds the whole
//! application's menu, what the window puts beside it, and the window's own
//! buttons. It has no hairline, since the page goes on under it.

use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    App, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce, Role, SharedString,
    Stateful, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use ruqoku_editor::{Translate, Typeface, Typeset};

use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets;

/// The room before the seal, clear of the system's own buttons and edges.
fn start_pad(window: &Window) -> f32 {
    match (cfg!(target_os = "macos"), window.is_fullscreen()) {
        (true, false) => 80.0,
        (_, true) => 12.0,
        (false, false) => 7.0,
    }
}

/// A window's bar with `parts` between the seal and the window's buttons.
/// The seal opens the application's menu where `menu` says the window can
/// run its commands, and is only its mark elsewhere.
///
/// On Linux the window's minimize, maximize and close buttons stand at its
/// far right on every screen, whatever the compositor offers: a tiling
/// compositor that draws no frame, or one that grants client-side
/// decorations, would otherwise leave the window with no way to close it
/// by pointer. GPUI Kit's own buttons stay on Windows, where the system
/// hit-tests them, and macOS keeps its traffic lights.
pub fn bar(menu: bool, parts: impl IntoElement, window: &mut Window, cx: &mut App) -> gpui_kit::component::TitleBar {
    let seal = if menu {
        crate::menus::seal_menu(cx)
    } else {
        div()
            .debug_selector(|| "app-seal".into())
            .size(crate::scale::CONTROL)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(widgets::seal(27.0))
            .into_any_element()
    };
    // GPUI Kit's bar never shrinks below what it holds, so the row asks for
    // no width of its own: wide parts would otherwise widen the bar past the
    // window's edge and push the buttons after them out of sight.
    let row = div()
        .flex_1()
        .w_0()
        .h_full()
        .flex()
        .items_center()
        .pl(px(start_pad(window)))
        .child(seal)
        .child(div().flex_1().min_w_0().h_full().flex().items_center().gap(px(5.0)).ml(px(9.0)).child(parts))
        .when(cfg!(target_os = "linux"), |d| d.child(WindowControls));
    let bar = gpui_kit::component::TitleBar::new().h(px(widgets::TOOLBAR)).pl_0().border_b_0();
    if cfg!(target_os = "linux") { bar.window_controls(false).child(row) } else { bar.child(row) }
}

/// The bar of a window or a page that has only a name to show, in its middle.
pub fn titled(title: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> gpui_kit::component::TitleBar {
    let name = div()
        .debug_selector(|| "title-bar-title".into())
        .flex_1()
        .min_w_0()
        .truncate()
        .text_center()
        .ui_title()
        .face(Typeface::Serif, cx)
        .child(title.into());
    bar(false, name, window, cx)
}

/// The width of each of the window's buttons at the bar's end.
const WINDOW_CONTROL_W: f32 = 46.0;

/// The window's minimize, maximize or restore, and close buttons, the
/// bar's full height, the last flush with the window's edge.
#[derive(IntoElement)]
struct WindowControls;

impl RenderOnce for WindowControls {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::theme::chrome(cx);
        let lang = cx.lang();
        let maximized = window.is_maximized();
        let (zoom_icon, zoom_tip) = if maximized {
            (IconName::WindowRestore, lang.t("window.restore"))
        } else {
            (IconName::WindowMaximize, lang.t("window.maximize"))
        };
        div()
            .id("window-controls")
            .role(Role::Group)
            .flex()
            .flex_none()
            .h_full()
            .items_center()
            .child(window_control("window-minimize", IconName::WindowMinimize, lang.t("window.minimize"), false, &c, |w, _| {
                w.minimize_window()
            }))
            .child(window_control("window-zoom", zoom_icon, zoom_tip, false, &c, |w, _| w.zoom_window()))
            .child(window_control("window-close", IconName::WindowClose, lang.t("cmd.close_window"), true, &c, |w, cx| {
                w.dispatch_action(Box::new(crate::actions::CloseWindow), cx)
            }))
    }
}

/// One of [`WindowControls`]: a press on it never starts a window move, as
/// a press elsewhere on the bar does. Close fills with the danger colour
/// under the pointer, its glyph white.
fn window_control(
    id: &'static str,
    icon: IconName,
    tip: String,
    close: bool,
    c: &Chrome,
    on: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, pressed) = if close { (c.danger, c.danger.opacity(0.85)) } else { (c.hover, c.selected) };
    let glyph = if close { gpui_kit::white() } else { c.fg };
    let label = tip.clone();
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .w(px(WINDOW_CONTROL_W))
        .h_full()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .text_color(c.fg)
        .hover(move |s| s.bg(hover).text_color(glyph))
        .active(move |s| s.bg(pressed).text_color(glyph))
        .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on(window, cx);
        })
        .child(Icon::new(icon).with_size(gpui_kit::component::Size::Medium))
}

