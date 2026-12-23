//! Animations rest when the system asks for reduced motion. GPUI keeps
//! the flag ([`App::reduce_motion`], which its own spinners and Ruqoku's
//! fades obey) but never reads the system's setting, so this does, at launch.

use std::time::{Duration, Instant};

use gpui_kit::component::input::CursorBlink;
use gpui_kit::{Animation, App, Global, Styled, Window, px};
use ruqoku_editor::EditorConfig;

pub const PAGE: Duration = Duration::from_millis(250);
pub const PANEL: Duration = Duration::from_millis(180);

fn ease_out(x: f32) -> f32 {
    let mut t = x;
    for _ in 0..5 {
        let error = ((0.58 * t - 0.06) * t + 0.48) * t - x;
        t -= error / ((1.74 * t - 0.12) * t + 0.48);
    }
    1.0 - (1.0 - t).powi(3)
}

pub fn popover() -> Animation {
    Animation::new(PANEL).with_easing(ease_out)
}

pub fn change<K: Copy + Eq + 'static>(
    id: &'static str,
    key: Option<K>,
    span: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let state = window.use_keyed_state(id, cx, |_, _| (key, None));
    let (last, started) = *state.read(cx);
    if last == key && started.is_none() {
        return 0.0;
    }
    let now = cx.background_executor().now();
    let start = started.filter(|_| last == key).unwrap_or(now);
    let elapsed = now - start;
    if key.is_none() || cx.reduce_motion() || elapsed >= span {
        state.update(cx, |s, _| *s = (key, None));
        return 0.0;
    }
    if last != key {
        state.update(cx, |s, _| *s = (key, Some(start)));
    }
    window.request_animation_frame();
    1.0 - ease_out(elapsed.as_secs_f32() / span.as_secs_f32())
}

pub fn rise<E: Styled>(element: E, remaining: f32) -> E {
    if remaining == 0.0 {
        return element;
    }
    element.relative().top(px(10.0 * remaining)).opacity(1.0 - 0.8 * remaining)
}

/// Several movements that set off together, each at its own pace. Where
/// nothing moves, everything has arrived already.
#[derive(Clone, Copy)]
pub struct Timeline(Option<Duration>);

impl Timeline {
    pub const ARRIVED: Timeline = Timeline(None);

    /// Where the movements that set off at `start` are now. The last arrives
    /// after `span`; until then the view is drawn again with every frame.
    pub fn since(start: Instant, span: Duration, window: &mut Window, cx: &App) -> Timeline {
        let elapsed = cx.background_executor().now().saturating_duration_since(start);
        if cx.reduce_motion() || elapsed >= span {
            return Self::ARRIVED;
        }
        window.request_animation_frame();
        Timeline(Some(elapsed))
    }

    /// How far, from 0 to 1, a movement is that waits `delay` and then takes
    /// `span`, both in milliseconds.
    pub fn at(&self, delay: f32, span: f32, ease: impl Fn(f32) -> f32) -> f32 {
        match self.0 {
            None => 1.0,
            Some(t) => ease(((t.as_secs_f32() * 1000.0 - delay) / span).clamp(0.0, 1.0)),
        }
    }
}

/// What the system asks for, kept while the theme's paper holds everything
/// still.
struct Resting(bool);

impl Global for Resting {}

/// E-paper leaves a ghost of whatever moves across it, so on a theme made for
/// it nothing does.
pub fn rest_on_paper(eink: bool, cx: &mut App) {
    match (eink, cx.has_global::<Resting>()) {
        (true, false) => {
            cx.set_global(Resting(cx.reduce_motion()));
            cx.set_reduce_motion(true);
        }
        (false, true) => {
            let Resting(system) = cx.remove_global::<Resting>();
            cx.set_reduce_motion(system);
        }
        _ => {}
    }
}

/// Lets the carets of the kit's fields blink only where the one in the text
/// does. The kit forgets it whenever its theme changes, and the system can ask
/// for less motion at any time.
pub fn rest_carets(cx: &mut App) {
    let config = cx.global::<EditorConfig>();
    let blink = config.settings().caret_blink && !config.colors().eink && !cx.reduce_motion();
    let caret = if blink { CursorBlink::default() } else { CursorBlink::steady() };
    if gpui_kit::base::Theme::global(cx).cursor_blink != caret {
        gpui_kit::base::Theme::global_mut(cx).cursor_blink = caret;
    }
}

fn system_asks(reduce: bool, cx: &mut App) {
    if cx.has_global::<Resting>() {
        cx.set_global(Resting(reduce));
    } else {
        cx.set_reduce_motion(reduce);
    }
}

pub fn follow_system(cx: &mut App) {
    #[cfg(target_os = "macos")]
    system_asks(objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion(), cx);
    #[cfg(windows)]
    if let Some(on) = ruqoku_core::system::animations_enabled() {
        system_asks(!on, cx);
    }
    #[cfg(target_os = "linux")]
    ask_portal(cx);
}

/// GNOME and KDE publish their animation setting through the desktop portal.
#[cfg(target_os = "linux")]
fn ask_portal(cx: &mut App) {
    use ashpd::desktop::settings::Settings;
    cx.spawn(async |cx| {
        let Ok(settings) = Settings::new().await else { return };
        let gnome = settings.read::<bool>("org.gnome.desktop.interface", "enable-animations").await.ok();
        let kde = settings.read::<f64>("org.kde.kdeglobals.KDE", "AnimationDurationFactor").await.ok();
        let reduce = gnome == Some(false) || kde.is_some_and(|factor| factor <= 0.0);
        tracing::debug!(reduce, "reduced motion from the desktop portal");
        cx.update(|cx| system_asks(reduce, cx));
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext, Context, IntoElement, Render, TestAppContext, div};

    #[derive(Default)]
    struct Page {
        key: Option<usize>,
        remaining: f32,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.remaining = change("page", self.key, PAGE, window, cx);
            rise(div(), self.remaining)
        }
    }

    #[gpui_kit::test]
    fn navigation_animates_once_and_reduced_motion_finishes_it(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Page::default());
        let draw = |cx: &mut TestAppContext, key| {
            window
                .update(cx, |page, _, cx| {
                    page.key = key;
                    cx.notify();
                })
                .unwrap();
            cx.update_window(window.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
            window.update(cx, |page, _, _| page.remaining).unwrap()
        };
        assert_eq!(draw(cx, None), 0.0);
        assert_eq!(draw(cx, Some(1)), 1.0);
        cx.executor().advance_clock(PAGE / 4);
        let moving = draw(cx, Some(1));
        assert!(moving > 0.0 && moving < 0.2);
        assert_eq!(draw(cx, Some(2)), 1.0);
        cx.executor().advance_clock(PAGE);
        assert_eq!(draw(cx, Some(2)), 0.0);
        assert_eq!(draw(cx, None), 0.0);
        assert_eq!(draw(cx, Some(2)), 1.0);
        cx.update(|cx| cx.set_reduce_motion(true));
        assert_eq!(draw(cx, Some(2)), 0.0);
        assert_eq!(draw(cx, Some(1)), 0.0);
        cx.update(|cx| cx.set_reduce_motion(false));
        assert_eq!(draw(cx, Some(1)), 0.0);
    }

    #[test]
    fn a_movement_waits_for_its_turn() {
        let halfway = Timeline(Some(Duration::from_millis(300)));
        let straight = |t: f32| t;
        assert_eq!(halfway.at(400.0, 100.0, straight), 0.0);
        assert!((halfway.at(200.0, 200.0, straight) - 0.5).abs() < 1e-4);
        assert_eq!(halfway.at(0.0, 300.0, straight), 1.0);
        assert_eq!(Timeline::ARRIVED.at(400.0, 100.0, straight), 1.0);
    }

    #[gpui_kit::test]
    fn e_paper_rests_and_gives_back_what_the_system_asked_for(cx: &mut TestAppContext) {
        cx.update(|cx| {
            rest_on_paper(false, cx);
            assert!(!cx.reduce_motion());
            rest_on_paper(true, cx);
            rest_on_paper(true, cx);
            assert!(cx.reduce_motion());
            rest_on_paper(false, cx);
            assert!(!cx.reduce_motion());
            rest_on_paper(true, cx);
            system_asks(true, cx);
            rest_on_paper(false, cx);
            assert!(cx.reduce_motion(), "asked for meanwhile");
        });
    }
}
