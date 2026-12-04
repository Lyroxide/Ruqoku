use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, Window, WindowAppearance, rgb};

use ruqoku_core::settings::ThemeChoice;
use ruqoku_editor::EditorConfig;

fn is_dark_appearance(a: WindowAppearance) -> bool {
    matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// GPUI on Linux reports light until its own desktop portal answer arrives.
struct LaunchedDark;
impl Global for LaunchedDark {}

#[cfg(target_os = "linux")]
pub fn ask_system(cx: &mut App) {
    use ashpd::desktop::settings::{ColorScheme, Settings};
    if cx.global::<EditorConfig>().settings().theme != ThemeChoice::System {
        return;
    }
    let ask = async { Settings::new().await.ok()?.color_scheme().await.ok() };
    let answer = cx.foreground_executor().block_with_timeout(std::time::Duration::from_millis(200), ask);
    if let Ok(Some(ColorScheme::PreferDark)) = answer {
        cx.set_global(LaunchedDark);
        cx.spawn(async |cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            cx.update(|cx| {
                if cx.has_global::<LaunchedDark>() {
                    cx.remove_global::<LaunchedDark>();
                    apply(None, cx);
                }
            });
        })
        .detach();
    }
}

pub fn apply(window: Option<&Window>, cx: &mut App) {
    let (choice, accent) = {
        let s = cx.global::<EditorConfig>().settings();
        (s.theme, s.accent.rgb())
    };
    let reported = is_dark_appearance(window.map(|w| w.appearance()).unwrap_or_else(|| cx.window_appearance()));
    if reported && cx.has_global::<LaunchedDark>() {
        cx.remove_global::<LaunchedDark>();
    }
    let dark = match choice {
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
        ThemeChoice::System => reported || cx.has_global::<LaunchedDark>(),
    };
    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    let a: Hsla = rgb(accent).into();
    Theme::update(cx, |t| {
        t.colors.primary = a;
        t.colors.primary_hover = a.opacity(0.9);
        t.colors.primary_active = a.opacity(0.8);
        t.colors.ring = a;
        t.colors.caret = a;
        t.colors.button_primary = a;
        t.colors.button_primary_hover = a.opacity(0.9);
        t.colors.button_primary_active = a.opacity(0.8);
        t.colors.list_active_border = a;
        t.colors.switch = a;
        t.radius = gpui_kit::px(6.0);
    });
    cx.global_mut::<EditorConfig>().set_dark(dark);
    cx.refresh_windows();
}

pub struct Chrome {
    pub bg: Hsla,
    pub surround: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub sidebar: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub accent: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
}

pub fn chrome(cx: &App) -> Chrome {
    use gpui_kit::component::ActiveTheme;
    let t = cx.theme();
    let accent = t.colors.primary;
    let mut selected = accent;
    selected.a = 0.18;
    Chrome {
        bg: t.colors.background,
        surround: t.colors.muted,
        fg: t.colors.foreground,
        muted: t.colors.muted_foreground,
        border: t.colors.border,
        sidebar: t.colors.sidebar,
        hover: t.colors.list_hover,
        selected,
        accent,
        success: t.colors.success,
        danger: t.colors.danger,
        warning: t.colors.warning,
    }
}

pub fn parse_hex(s: &str) -> Option<Hsla> {
    let v = u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?;
    (s.len() == 7).then(|| rgb(v).into())
}

pub fn to_hex(c: Hsla) -> String {
    let c = gpui_kit::Rgba::from(c);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", byte(c.r), byte(c.g), byte(c.b))
}
