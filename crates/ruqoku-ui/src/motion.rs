//! AC-6: animations rest when the system asks for reduced motion. GPUI keeps
//! the flag ([`App::reduce_motion`], which its own spinners and Ruqoku's
//! fades obey) but never reads the system's setting, so this does, at launch.

use std::time::Duration;

use gpui_kit::{Animation, App, SpringAnimation, SpringConfig, Styled, Window, px};

pub const PAGE: Duration = Duration::from_millis(250);
pub const PANEL: Duration = Duration::from_millis(180);

pub fn selection(target: f32) -> SpringAnimation<f32> {
    SpringAnimation::new(SpringConfig::new(900., 60., 1.)).to(target)
}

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

pub fn follow_system(cx: &mut App) {
    #[cfg(target_os = "macos")]
    cx.set_reduce_motion(objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion());
    #[cfg(windows)]
    if let Some(on) = ruqoku_core::system::animations_enabled() {
        cx.set_reduce_motion(!on);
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
        cx.update(|cx| cx.set_reduce_motion(reduce));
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
}
