use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, Window, WindowAppearance, rgb};

use ruqoku_core::settings::ThemeChoice;
use ruqoku_editor::EditorConfig;
pub use ruqoku_editor::colors::contrast;
use ruqoku_editor::colors::dark_selection;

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
    let mut a: Hsla = rgb(accent).into();
    if dark {
        // Lifted on dark surfaces, where the same shade sinks into them, and
        // a cool accent quieter, so a filled checkbox or button doesn't glare
        // off the browns. A warm accent shares their hue and keeps nearly
        // all of its colour, as a seal's ink on dark wood, or it dulls to a
        // salmon that reads as neither chosen nor plain.
        let warm = a.h < 0.15 || a.h > 0.9;
        a.l = (a.l + 0.1).min(0.7);
        a.s *= if warm { 0.92 } else { 0.72 };
    }
    Theme::update(cx, |t| {
        washi(t, dark);
        // Text on an accent fill takes white or near-black, whichever
        // reads better; text, links and focus rings drawn in the accent on
        // the chrome take the nearest shade of it that reads at 4.5:1.
        let on_accent = [rgb(0xFFFFFF).into(), rgb(0x131110).into()]
            .into_iter()
            .max_by(|x: &Hsla, y: &Hsla| contrast(*x, a).total_cmp(&contrast(*y, a)))
            .unwrap_or(t.colors.primary_foreground);
        let k = &mut t.colors;
        let grounds =
            [k.background, k.sidebar, over(k.list_hover, k.background), over(k.list_hover, k.popover), k.popover];
        let text = readable(a, &grounds, dark);
        k.primary = a;
        k.primary_hover = a.opacity(0.9);
        k.primary_active = a.opacity(0.8);
        k.primary_foreground = on_accent;
        k.ring = text;
        k.caret = a;
        if dark {
            k.selection = dark_selection(rgb(accent).into(), k.foreground);
        }
        k.button_primary = a;
        k.button_primary_hover = a.opacity(0.9);
        k.button_primary_active = a.opacity(0.8);
        k.button_primary_foreground = on_accent;
        k.list_active_border = a;
        k.link = text;
        k.link_hover = text;
        k.link_active = text;
        k.success = readable(k.success, &grounds, dark);
        k.danger = readable(k.danger, &grounds, dark);
        k.warning = readable(k.warning, &grounds, dark);
        t.radius = gpui_kit::px(6.0);
    });
    cx.global_mut::<EditorConfig>().set_dark(dark);
    cx.refresh_windows();
}

/// The interface's own neutrals: warm paper greys in light, ink
/// browns in dark, so the chrome sits with the editor's paper instead of
/// against it. Each surface steps one shade from its neighbour: the window
/// frame, the sidebars, the page the panes are drawn on. On the dark browns
/// the page stands a clear step above the sidebars, as the editor's sheet
/// does, or the three panels would read as one near-black.
fn washi(t: &mut Theme, dark: bool) {
    let c = |v: u32| -> Hsla { rgb(v).into() };
    let (frame, side, page, surround, border, fg, muted, popover) = if dark {
        (0x131110, 0x171512, 0x272420, 0x1E1C18, 0x38342E, 0xE9E3D8, 0xC9C1B3, 0x2B2823)
    } else {
        (0xEDEAE3, 0xF4F1EB, 0xFBF9F4, 0xEFECE5, 0xE1DCD2, 0x2A2722, 0x58514A, 0xFFFDF9)
    };
    // On the dark browns a hover is a film of the text's light, so it lifts
    // the frame, a sidebar, the page and a menu by one clear step alike. A
    // fixed brown stood well above the sidebars but barely above the page.
    // Ghost buttons draw the accent token at half strength in dark, so it
    // takes the film twice over, and a menu's item takes it whole.
    let (hover, accent) = if dark { (c(fg).opacity(0.13), c(fg).opacity(0.26)) } else { (c(0xE9E5DC), c(0xE9E5DC)) };
    let k = &mut t.colors;
    k.background = c(page);
    k.foreground = c(fg);
    k.border = c(border);
    k.muted = c(surround);
    k.muted_foreground = c(muted);
    k.sidebar = c(side);
    k.sidebar_border = c(border);
    k.sidebar_foreground = c(fg);
    k.sidebar_accent = hover;
    k.sidebar_accent_foreground = c(fg);
    k.title_bar = c(frame);
    k.title_bar_border = c(border);
    k.status_bar = c(frame);
    k.status_bar_border = c(border);
    k.window_border = c(border);
    k.list = c(page);
    k.list_hover = hover;
    k.list_even = c(side);
    k.list_head = c(side);
    k.table = c(page);
    k.table_head = c(side);
    k.table_hover = hover;
    k.table_row_border = c(border);
    k.popover = c(popover);
    k.popover_foreground = c(fg);
    // A field's edge a step past a divider, so an empty or plain value
    // still reads as a field. On the paper, where a field has no fill of
    // its own, the edge is all there is of it, so it stands at nearly 3:1;
    // on the dark browns the field's fill sets it off, and an edge as firm
    // would outshine the text it holds, so it keeps to about 2:1.
    k.input = c(if dark { 0x5A544B } else { 0x9E978B });
    k.accent = accent;
    // Muted, like every semantic colour: done work and a met
    // target read as settled, not as an alert.
    k.success = c(if dark { 0x89BD96 } else { 0x4E7E5A });
    k.accent_foreground = c(fg);
    k.secondary = hover;
    k.secondary_hover = if dark { c(fg).opacity(0.16) } else { c(0xE2DDD3) };
    k.secondary_active = if dark { c(fg).opacity(0.2) } else { c(0xDAD4C9) };
    k.secondary_foreground = c(fg);
    // A plain button: the text's own warm ink, on one fill wherever it
    // stands, a step above the page in dark and the paper's white in light,
    // where the library's default was a cold white film that took a
    // different shade on each surface.
    k.button = c(if dark { 0x332F29 } else { 0xFFFDF9 });
    k.button_hover = c(if dark { 0x3D3832 } else { 0xF2EEE6 });
    k.button_active = c(if dark { 0x46413A } else { 0xE9E5DC });
    k.button_foreground = c(fg);
    k.tab_bar = c(side);
    // A segmented control's recess. On the light paper it sinks a shade. On
    // the dark browns a darker hole read as a gap in the bar, and vanished
    // into an inactive pane's header, whose band is the sidebar's near-black;
    // a film of light sets it a step above any band, as dark controls are,
    // firm enough that the header's tools still read as controls there.
    k.tab_bar_segmented = if dark { c(fg).opacity(0.1) } else { c(0xDCD5C9) };
    // A switch that's off: a plain recess, with the knob in the paper's
    // light, so it reads apart from one that's on, which fills with the
    // accent under the same knob.
    k.switch = if dark { c(fg).opacity(0.24) } else { c(0xCAC3B7) };
    k.switch_thumb = if dark { c(fg) } else { c(0xFFFFFF) };
    k.tab = c(side);
    k.tab_active = c(page);
    k.tab_foreground = c(muted);
    k.tab_active_foreground = c(fg);
    k.group_box = c(side);
    k.group_box_foreground = c(fg);
    k.skeleton = hover;
    k.scrollbar_thumb = c(muted).opacity(0.45);
    k.scrollbar_thumb_hover = c(muted).opacity(0.7);
    k.overlay = gpui_kit::hsla(30.0 / 360.0, 0.2, 0.08, if dark { 0.6 } else { 0.5 });
}

/// `top` painted over `under`, as one colour: opaque where `under` is.
pub fn over(top: Hsla, under: Hsla) -> Hsla {
    let (t, u) = (top.to_rgb(), under.to_rgb());
    let a = t.a + u.a * (1.0 - t.a);
    if a <= 0.0 {
        return top;
    }
    let mix = |x: f32, y: f32| (x * t.a + y * u.a * (1.0 - t.a)) / a;
    gpui_kit::Rgba { r: mix(t.r, u.r), g: mix(t.g, u.g), b: mix(t.b, u.b), a }.into()
}

/// `c` itself where it reads at 4.5:1 on every ground (WCAG AA for text),
/// else the nearest shade of its hue that does: darker on the light
/// paper, lighter on the dark browns.
pub(crate) fn readable(mut c: Hsla, grounds: &[Hsla], dark: bool) -> Hsla {
    let step = if dark { 0.01 } else { -0.01 };
    while grounds.iter().any(|g| contrast(c, *g) < 4.5) && (0.0..=1.0).contains(&(c.l + step)) {
        c.l += step;
    }
    c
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
    pub text_selection: Hsla,
    /// The accent as a fill: a button, a checkbox, a chosen row's wash.
    pub accent: Hsla,
    /// The accent for text and thin marks on the chrome, at 4.5:1.
    pub accent_text: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    /// The recess a segmented control's segments sit in.
    pub track: Hsla,
    /// A surface raised above the page: the chosen segment, a card.
    pub raised: Hsla,
    /// A field's edge, a step firmer than a divider.
    pub field_edge: Hsla,
    /// The fill of a card of settings: near-white in light and a lighter
    /// brown in dark, a clear step over the settings page's ground, which
    /// is [`surround`](Self::surround).
    pub card: Hsla,
    /// A card's edge, and the hairlines between its rows, firm enough to
    /// hold its shape on either paper.
    pub card_edge: Hsla,
    pub dark: bool,
}

impl Chrome {
    /// The strongest end of the tab gradient also sets the contrast floor
    /// for text on the lighter search chips.
    pub fn panel_wash(&self) -> Hsla {
        self.accent.opacity(if self.dark { 0.23 } else { 0.14 })
    }

    pub fn panel_ink(&self) -> Hsla {
        readable(self.accent_text, &[over(self.panel_wash(), self.sidebar)], self.dark)
    }

    /// Reverse the ink for the current match. Both fills are opaque so
    /// links and inline code read as clearly as the surrounding prose.
    pub fn reading_highlight(&self, range: std::ops::Range<usize>, current: bool) -> gpui_kit::base::RangeHighlight {
        let colors = ruqoku_editor::colors::find_colors(self.dark, current);
        gpui_kit::base::RangeHighlight::new(range, colors.fill).with_foreground(colors.ink)
    }

    /// Inline code has its own highlight, independent of fenced code blocks.
    pub fn reading_style(&self) -> gpui_kit::base::TextViewStyle {
        gpui_kit::base::TextViewStyle::default()
            .with_foreground(self.fg)
            .with_muted_foreground(self.muted)
            .with_link(self.accent_text)
            .with_selection(self.text_selection)
            .with_code_background(self.surround)
            .with_inline_code(gpui_kit::HighlightStyle {
                color: Some(self.fg),
                background_color: Some(self.sidebar),
                ..Default::default()
            })
            .with_border(self.border)
            .with_dark(self.dark)
    }
}

pub fn chrome(cx: &App) -> Chrome {
    use gpui_kit::component::ActiveTheme;
    let t = cx.theme();
    let accent = t.colors.primary;
    let dark = t.mode.is_dark();
    let raised: Hsla = if dark { rgb(0x3B3730).into() } else { rgb(0xFFFEFB).into() };
    // A wash of the accent, stronger on the dark browns, where a step of
    // brown alone reads as disabled rather than chosen. On the light paper
    // a thin wash of a cool accent greys out against the warm ground, so it
    // takes a brighter, purer shade of its hue, which stays blue there. A
    // warm accent shares the ground's hue and keeps its own shade, thinner,
    // or the wash turns pink.
    let warm = accent.h < 0.15 || accent.h > 0.9;
    let selected = if dark {
        accent.opacity(0.28)
    } else if warm {
        accent.opacity(0.13)
    } else {
        let mut pure = accent;
        pure.s = (pure.s * 1.4).min(0.75);
        pure.l = 0.55;
        pure.opacity(0.17)
    };
    Chrome {
        bg: t.colors.background,
        surround: t.colors.muted,
        fg: t.colors.foreground,
        muted: t.colors.muted_foreground,
        border: t.colors.border,
        sidebar: t.colors.sidebar,
        hover: t.colors.list_hover,
        selected,
        text_selection: if dark { t.colors.selection } else { accent.opacity(0.25) },
        accent,
        accent_text: t.colors.link,
        success: t.colors.success,
        danger: t.colors.danger,
        warning: t.colors.warning,
        track: t.colors.tab_bar_segmented,
        raised,
        field_edge: t.colors.input,
        card: if dark { rgb(0x312D28).into() } else { rgb(0xFFFEFB).into() },
        card_edge: if dark { rgb(0x403B34).into() } else { rgb(0xDDD7CC).into() },
        dark,
    }
}

pub fn parse_hex(s: &str) -> Option<Hsla> {
    let v = u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?;
    (s.len() == 7).then(|| rgb(v).into())
}

pub fn rgb_of(c: Hsla) -> u32 {
    let c = gpui_kit::Rgba::from(c);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(c.r) << 16) | (byte(c.g) << 8) | byte(c.b)
}

pub fn to_hex(c: Hsla) -> String {
    format!("#{:06X}", rgb_of(c))
}
