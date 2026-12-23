//! While the writer types, what stands round the page steps back: the
//! toolbar, the spine and the figures on the band. It all comes back once the
//! typing stops, or as soon as the pointer moves.

use std::time::{Duration, Instant};

use gpui_kit::{Context, Pixels, Point, Task, Window};

use super::Workspace;
use crate::theme::chrome;

/// How long after the last change to the text everything comes back.
const QUIET: Duration = Duration::from_millis(2500);
/// How long it takes to go or come.
const TURN: Duration = Duration::from_millis(250);
/// What stays of the ink meanwhile.
const FAINT: f32 = 0.75;

pub(super) struct Writing {
    on: bool,
    ink: f32,
    /// Since when the ink has been changing, and from what.
    turning: Option<(Instant, f32)>,
    pointer: Option<Point<Pixels>>,
    rest: Option<Task<()>>,
}

impl Default for Writing {
    fn default() -> Self {
        Writing { on: false, ink: 1.0, turning: None, pointer: None, rest: None }
    }
}

impl Writing {
    fn turn(&mut self, on: bool, now: Instant) {
        if self.on != on {
            self.on = on;
            self.turning = Some((now, self.ink));
        }
    }

    /// Moves the ink on to where it is at `now`; true while it still changes.
    fn step(&mut self, now: Instant, still: bool) -> bool {
        let Some((since, from)) = self.turning else { return false };
        let to = if self.on { FAINT } else { 1.0 };
        let done = now.saturating_duration_since(since).as_secs_f32() / TURN.as_secs_f32();
        if still || done >= 1.0 {
            self.ink = to;
            self.turning = None;
            return false;
        }
        self.ink = from + (to - from) * done;
        true
    }
}

impl Workspace {
    /// How much of its ink the chrome round the page shows, from 0 to 1.
    pub(super) fn writing_fade(&self) -> f32 {
        self.writing.ink
    }

    /// The text in front of the writer changed. On electronic paper nothing
    /// fades, since each change of grey repaints the panel.
    pub(super) fn typed(&mut self, cx: &mut Context<Self>) {
        if self.focus_mode.is_some() || chrome(cx).eink {
            return;
        }
        self.writing.turn(true, cx.background_executor().now());
        self.writing.rest = Some(cx.spawn(async move |ws, cx| {
            cx.background_executor().timer(QUIET).await;
            let _ = ws.update(cx, |ws, cx| ws.rested(cx));
        }));
        cx.notify();
    }

    fn rested(&mut self, cx: &mut Context<Self>) {
        if self.writing.on {
            self.writing.turn(false, cx.background_executor().now());
            self.writing.rest = None;
            cx.notify();
        }
    }

    pub(super) fn pointer_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.writing.pointer.replace(at).is_some_and(|last| last != at) {
            self.rested(cx);
        }
    }

    /// Called as the workspace is drawn.
    pub(super) fn step_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let still = cx.reduce_motion();
        if self.writing.step(cx.background_executor().now(), still) {
            window.request_animation_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ink_goes_and_comes_back_without_a_jump() {
        let start = Instant::now();
        let mut w = Writing::default();
        assert!(!w.step(start, false));
        assert_eq!(w.ink, 1.0);
        w.turn(true, start);
        assert!(w.step(start + TURN / 2, false));
        let half = w.ink;
        assert!(half > FAINT && half < 1.0);
        // Turned back half way, it goes on from where it is.
        w.turn(false, start + TURN / 2);
        assert!(w.step(start + TURN / 2, false));
        assert_eq!(w.ink, half);
        assert!(!w.step(start + TURN * 2, false));
        assert_eq!(w.ink, 1.0);
    }

    #[test]
    fn with_reduced_motion_it_changes_at_once() {
        let start = Instant::now();
        let mut w = Writing::default();
        w.turn(true, start);
        assert!(!w.step(start, true));
        assert_eq!(w.ink, FAINT);
    }

    #[gpui_kit::test]
    fn what_stands_round_the_page_fades_while_the_text_changes(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext, InputEvent, Modifiers, MouseMoveEvent, WindowHandle, point, px};

        /// The ink once it has had the time to change.
        fn ink(window: WindowHandle<Workspace>, cx: &mut gpui_kit::TestAppContext) -> f32 {
            for _ in 0..2 {
                draw(window, cx);
                cx.executor().advance_clock(TURN);
                cx.run_until_parked();
            }
            draw(window, cx);
            window.update(cx, |ws, _, _| ws.writing_fade()).unwrap()
        }

        fn draw(window: WindowHandle<Workspace>, cx: &mut gpui_kit::TestAppContext) {
            cx.update_window(window.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
        }

        fn point_at(window: WindowHandle<Workspace>, x: f32, cx: &mut gpui_kit::TestAppContext) {
            cx.update_window(window.into(), |_, w, cx| {
                let position = point(px(x), px(300.0));
                let moved = MouseMoveEvent { position, pressed_button: None, modifiers: Modifiers::default() };
                w.dispatch_event(moved.to_platform_input(), cx);
            })
            .unwrap();
            cx.run_until_parked();
        }

        let (_dir, window, _) = crate::toolbar::testing::opened(cx);
        point_at(window, 600.0, cx);
        assert_eq!(ink(window, cx), 1.0);

        cx.simulate_keystrokes(window.into(), "x");
        assert_eq!(ink(window, cx), FAINT);
        point_at(window, 600.0, cx);
        assert_eq!(ink(window, cx), FAINT, "the pointer lies where it lay");
        point_at(window, 640.0, cx);
        assert_eq!(ink(window, cx), 1.0, "it moved");

        cx.simulate_keystrokes(window.into(), "x");
        assert_eq!(ink(window, cx), FAINT);
        cx.executor().advance_clock(QUIET);
        cx.run_until_parked();
        assert_eq!(ink(window, cx), 1.0, "the typing stopped");
    }
}
