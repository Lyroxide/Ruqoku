//! The bar along the top of every window: the seal, which holds the whole
//! application's menu, what the window puts beside it, and the window's own
//! buttons. It has no hairline, since the page goes on under it.

pub(crate) mod dropdown;
pub(crate) mod fit;

use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    App, Div, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce, Role, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use ruqoku_editor::Translate;

use crate::scale;
use crate::theme::{Chrome, chrome};
use crate::widgets;

/// The room between the seal and what stands after it.
const AFTER_SEAL: f32 = 9.0;

/// How wide a bar's parts can be together in `window`.
pub(crate) fn room(window: &Window) -> f32 {
    let edges = gpui_kit::component::window_paddings(window);
    let controls = if cfg!(target_os = "macos") { 0.0 } else { 3.0 * WINDOW_CONTROL_W };
    let taken = start_pad(window) + scale::CONTROL.as_f32() + AFTER_SEAL + controls;
    (window.viewport_size().width - edges.left - edges.right).as_f32() - taken
}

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
    bar_in_ink(menu, 1.0, parts, window, cx)
}

/// [`bar`] with the seal and the window's buttons in `ink`, one being all of
/// it. The parts see to their own.
pub(crate) fn bar_in_ink(
    menu: bool,
    ink: f32,
    parts: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::component::TitleBar {
    let seal = if menu {
        crate::menus::seal_menu(cx)
    } else {
        div()
            .debug_selector(|| "app-seal".into())
            .size(scale::CONTROL)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(widgets::seal(widgets::BAR_SEAL, &chrome(cx)))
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
        .child(div().flex_none().opacity(ink).child(seal))
        .child(
            div().flex_1().min_w_0().h_full().flex().items_center().gap(px(fit::GAP)).ml(px(AFTER_SEAL)).child(parts),
        )
        .when(cfg!(target_os = "linux"), |d| {
            d.child(div().flex_none().h_full().opacity(ink).child(WindowControls(crate::theme::chrome(cx))))
        });
    let bar = gpui_kit::component::TitleBar::new().h(px(widgets::TOOLBAR)).pl_0().border_b_0();
    if cfg!(target_os = "linux") { bar.window_controls(false).child(row) } else { bar.child(row) }
}

/// The bar over the start screen's jacket: only the window's buttons, in the
/// jacket's ink, with a little of its ground about them to keep the pattern
/// off.
pub(crate) fn over_jacket(j: &crate::theme::Jacket, cx: &App) -> gpui_kit::component::TitleBar {
    let mut c = crate::theme::chrome(cx);
    (c.fg, c.hover, c.selected) = (j.ink, j.ink.opacity(0.16), j.ink.opacity(0.28));
    c.selected_ink = j.ink;
    let bar = gpui_kit::component::TitleBar::new()
        .h(px(widgets::TOOLBAR))
        .pl_0()
        .border_b_0()
        .bg(gpui_kit::transparent_black())
        .text_color(j.ink);
    if !cfg!(target_os = "linux") {
        return bar;
    }
    // A shadow alone, so the ground fades into the pattern without an edge.
    let clear = j.ground.opacity(0.85);
    let halo = gpui_kit::BoxShadow::new(px(0.0), px(0.0), clear).blur_radius(px(6.0)).spread_radius(px(6.0));
    let behind = if c.eink {
        div().absolute().inset_0().bg(j.ground).border_l_1().border_b_1().border_color(j.ink)
    } else {
        div().absolute().inset(px(14.0)).rounded(px(9.0)).shadow(vec![halo])
    };
    let controls = div().relative().flex_none().h_full().child(behind).child(WindowControls(c));
    bar.window_controls(false).child(div().flex_1().w_0().h_full().flex().justify_end().child(controls))
}

/// The width of each of the window's buttons at the bar's end.
const WINDOW_CONTROL_W: f32 = 46.0;

/// The window's minimize, maximize or restore, and close buttons, the
/// bar's full height, the last flush with the window's edge.
#[derive(IntoElement)]
struct WindowControls(Chrome);

impl RenderOnce for WindowControls {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = self.0;
        let lang = cx.lang();
        let maximized = window.is_maximized();
        let t = gpui_kit::component::ActiveTheme::theme(cx);
        let (danger, on_danger) = (t.button_danger, t.button_danger_foreground);
        let plain = [(c.hover, c.fg), (c.selected, c.selected_ink)];
        let close = [(danger, on_danger), (danger.opacity(0.85), on_danger)];
        let (minimize_tip, close_tip) = (lang.t("window.minimize"), lang.t("cmd.close_window"));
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
            .child(window_control("window-minimize", IconName::WindowMinimize, minimize_tip, plain, &c, |w, _| {
                w.minimize_window()
            }))
            .child(window_control("window-zoom", zoom_icon, zoom_tip, plain, &c, |w, _| w.zoom_window()))
            .child(window_control("window-close", IconName::WindowClose, close_tip, close, &c, |w, cx| {
                w.dispatch_action(Box::new(crate::actions::CloseWindow), cx)
            }))
    }
}

/// One of [`WindowControls`]: a press on it never starts a window move, as
/// a press elsewhere on the bar does. `inks` are its ground and its glyph
/// under the pointer, and the same while it is pressed.
fn window_control(
    id: &'static str,
    icon: IconName,
    tip: String,
    inks: [(Hsla, Hsla); 2],
    c: &Chrome,
    on: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let [(hover, pointed), (press, pressed)] = inks;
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
        .hover(move |s| s.bg(hover).text_color(pointed))
        .active(move |s| s.bg(press).text_color(pressed))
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

#[cfg(test)]
pub(crate) mod testing {
    use gpui_kit::{TestAppContext, WindowHandle, px, size};
    use ruqoku_core::i18n::Lang;
    use ruqoku_core::project::{ItemId, ItemKind, Place, Project, Template, WritingMode};
    use ruqoku_core::settings::AppSettings;
    use ruqoku_editor::{EditorConfig, keymap};

    use crate::workspace::Workspace;

    /// A window on a new project whose one document is open and has the
    /// keyboard. The folder holds the project while the test runs.
    pub(crate) fn opened(cx: &mut TestAppContext) -> (tempfile::TempDir, WindowHandle<Workspace>, ItemId) {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
        let mut project = Project::open_unlocked(&root, Lang::En).unwrap();
        let manuscript = project.manifest().manuscript.clone();
        let id = project.create_item(ItemKind::Text, "A", Place::LastIn(manuscript)).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            let fonts = ruqoku_text::FontRegistry::bundled().unwrap();
            cx.set_global(EditorConfig::new(AppSettings::default(), fonts.into()));
            keymap::install_defaults(cx);
        });
        let window = cx.open_window(size(px(1280.0), px(820.0)), |window, cx| Workspace::new(project, window, cx));
        window
            .update(cx, |ws, window, cx| {
                window.activate_window();
                ws.open_in(0, &id, true, window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        (dir, window, id)
    }
}
