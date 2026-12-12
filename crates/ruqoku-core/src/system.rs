//! System settings the interface follows that GPUI does not read for it.

/// Whether Windows shows animations (Settings ▸ Accessibility ▸ Visual
/// effects ▸ Animation effects), or `None` if it can't be read.
#[cfg(windows)]
#[allow(unsafe_code, reason = "SystemParametersInfoW has no safe wrapper")]
pub fn animations_enabled() -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on: windows_sys::core::BOOL = 0;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through the
    // pointer, which points at `on`, and reads nothing else.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    (ok != 0).then_some(on != 0)
}
