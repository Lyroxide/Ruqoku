//! Where the window goes. Each project keeps the window's place,
//! and gets it back when it is reopened.
//!
//! GPUI places a window when it opens it, and can resize and maximise it
//! afterwards but not move it. A project opening in a new window gets its
//! whole place back ([`opening_bounds`]); one reusing the start screen's
//! window gets its size and maximised state ([`restore_size`]).

use gpui_kit::{App, Bounds, Pixels, Size, Window, WindowBounds, point, px, size};

use ruqoku_core::workspace::{MIN_PANE_WINDOW, MIN_WINDOW, WindowState};

pub const DEFAULT_SIZE: (f32, f32) = (1280.0, 820.0);

/// The window's place now. For a maximised or full-screen window, the place
/// it is restored to.
pub fn state_of(window: &Window) -> WindowState {
    let (b, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) => (b, true),
        WindowBounds::Fullscreen(b) => (b, false),
    };
    WindowState {
        x: b.origin.x.as_f32(),
        y: b.origin.y.as_f32(),
        width: b.size.width.as_f32(),
        height: b.size.height.as_f32(),
        maximized,
    }
}

/// Where to open the window: where the project left it, if that is still
/// on a display; otherwise centred on the main display at the project's
/// size, or at the default size, made to fit the display.
pub fn opening_bounds(saved: Option<WindowState>, cx: &App) -> WindowBounds {
    bounds_for(saved, DEFAULT_SIZE, MIN_WINDOW, cx)
}

pub fn pane_bounds(saved: Option<WindowState>, room: Option<Bounds<Pixels>>, slot: usize, cx: &App) -> WindowBounds {
    let default = (720.0, 760.0);
    let (None, Some(room)) = (saved, room) else { return bounds_for(saved, default, MIN_PANE_WINDOW, cx) };
    let want = size(px(default.0), px(default.1));
    let mut bounds = Bounds::centered_at(room.center(), want.min(&room.size));
    // Leave the preceding pane's title bar reachable, if there is room.
    let offset = px(crate::widgets::TOOLBAR * slot as f32);
    bounds.origin.x += offset.min(room.right() - bounds.right());
    bounds.origin.y += offset.min(room.bottom() - bounds.bottom());
    WindowBounds::Windowed(bounds)
}

fn bounds_for(saved: Option<WindowState>, default: (f32, f32), min: (f32, f32), cx: &App) -> WindowBounds {
    let Some(s) = saved.and_then(|s| s.sanitized_for(min)) else {
        return WindowBounds::Windowed(Bounds::centered(None, size(px(default.0), px(default.1)), cx));
    };
    let displays: Vec<_> = cx.displays().iter().map(|d| area(d.bounds())).collect();
    let bounds = if s.is_on(&displays) {
        Bounds { origin: point(px(s.x), px(s.y)), size: size(px(s.width), px(s.height)) }
    } else {
        Bounds::centered(None, size(px(s.width), px(s.height)), cx)
    };
    if s.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }
}

/// Gives the window already open a project's size and maximised state.
/// It stays where it is, kept on its display. A window that is
/// maximised or full screen stays so: not every platform can take a window
/// out of either from here.
pub fn restore_size(saved: WindowState, window: &mut Window, cx: &App) {
    let Some(s) = saved.sanitized() else { return };
    if window.is_maximized() || window.is_fullscreen() {
        return;
    }
    if s.maximized {
        window.zoom_window();
        return;
    }
    let mut want = size(px(s.width), px(s.height));
    if let Some(d) = window.display(cx) {
        let (room, at) = (d.visible_bounds(), window.bounds().origin);
        want = fit(want, size(room.right() - at.x, room.bottom() - at.y));
    }
    if window.bounds().size != want {
        window.resize(want);
    }
}

fn fit(want: Size<Pixels>, room: Size<Pixels>) -> Size<Pixels> {
    size(want.width.min(room.width).max(px(MIN_WINDOW.0)), want.height.min(room.height).max(px(MIN_WINDOW.1)))
}

fn area(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (b.origin.x.as_f32(), b.origin.y.as_f32(), b.size.width.as_f32(), b.size.height.as_f32())
}
