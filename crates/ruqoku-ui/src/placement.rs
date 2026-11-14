//! Where the window goes (SH-3, SH-4). Each project keeps the window's place,
//! and gets it back when it is reopened.
//!
//! GPUI places a window when it opens it, and can resize and maximise it
//! afterwards but not move it. So a project gets its whole place back when
//! Ruqoku starts with it ([`opening_bounds`]); one opened later, in the
//! window already open, gets its size and maximised state ([`restore_size`]).

use gpui_kit::{App, Bounds, Pixels, Size, Window, WindowBounds, point, px, size};

use ruqoku_core::workspace::{MIN_WINDOW, WindowState};

/// The size of a window with no place to go back to.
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
    let Some(s) = saved.and_then(WindowState::sanitized) else {
        return WindowBounds::Windowed(Bounds::centered(None, size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)), cx));
    };
    let displays: Vec<_> = cx.displays().iter().map(|d| area(d.bounds())).collect();
    let bounds = if s.is_on(&displays) {
        Bounds { origin: point(px(s.x), px(s.y)), size: size(px(s.width), px(s.height)) }
    } else {
        Bounds::centered(None, size(px(s.width), px(s.height)), cx)
    };
    if s.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }
}

/// Gives the window already open a project's size and maximised state
/// (SH-4). It stays where it is, kept on its display. A window that is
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

/// `want`, made no larger than `room` and no smaller than the minimum (SH-3).
fn fit(want: Size<Pixels>, room: Size<Pixels>) -> Size<Pixels> {
    size(want.width.min(room.width).max(px(MIN_WINDOW.0)), want.height.min(room.height).max(px(MIN_WINDOW.1)))
}

fn area(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (b.origin.x.as_f32(), b.origin.y.as_f32(), b.size.width.as_f32(), b.size.height.as_f32())
}
