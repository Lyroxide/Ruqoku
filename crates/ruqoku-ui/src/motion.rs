//! AC-6: animations rest when the system asks for reduced motion. GPUI keeps
//! the flag ([`App::reduce_motion`], which its own spinners and Ruqoku's
//! fades obey) but never reads the system's setting, so this does, at launch.

use gpui_kit::App;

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
