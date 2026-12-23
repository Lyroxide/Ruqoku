use std::cell::RefCell;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, Window, WindowAppearance, rgb};

use ruqoku_core::settings::ThemeChoice;
use ruqoku_core::theme::{Colors, NoteColors};
use ruqoku_editor::EditorConfig;
use ruqoku_editor::colors::{FindColors, find_colors};
pub use ruqoku_editor::colors::{contrast, hsla};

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
    let choice = cx.global::<EditorConfig>().settings().theme;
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
    let config = cx.global_mut::<EditorConfig>();
    config.set_dark(dark);
    let colors = *config.colors();
    Theme::update(cx, |t| {
        dye(t, &colors);
        t.radius = gpui_kit::px(if colors.eink { 2.0 } else { 3.0 });
        t.radius_lg = gpui_kit::px(if colors.eink { 2.0 } else { 4.0 });
        t.shadow = !colors.eink;
    });
    crate::motion::rest_on_paper(colors.eink, cx);
    crate::motion::rest_carets(cx);
    cx.refresh_windows();
}

/// The component library's own colours, from the theme's.
fn dye(t: &mut Theme, c: &Colors) {
    let page = hsla(c.page);
    let (ink, ink2, line, raised) = (hsla(c.ink), hsla(c.ink2), hsla(c.line), hsla(c.raised));
    let (hover, selected, primary) = (hsla(c.hover), hsla(c.selected), hsla(c.primary));
    let pressed = hsla(c.selected_hover);
    // What the main button is when pointed at: a little darker on paper, a
    // little lighter in the dark.
    let towards = if c.dark { ruqoku_core::theme::Color::WHITE } else { ruqoku_core::theme::Color::BLACK };
    let read = |color| readable(hsla(color), &grounds(c), c.dark);
    let accent = read(c.accent);
    let k = &mut t.colors;
    k.background = page;
    k.foreground = ink;
    k.border = line;
    k.muted = hsla(c.board);
    k.muted_foreground = ink2;
    k.sidebar = page;
    k.sidebar_border = line;
    k.sidebar_foreground = ink;
    k.sidebar_accent = hover;
    k.sidebar_accent_foreground = ink;
    k.title_bar = page;
    k.title_bar_border = line;
    k.status_bar = page;
    k.status_bar_border = line;
    k.window_border = line;
    k.list = page;
    k.list_hover = hover;
    k.list_active = selected;
    k.list_active_border = hsla(c.accent);
    k.list_even = page;
    k.list_head = page;
    k.table = page;
    k.table_head = page;
    k.table_hover = hover;
    k.table_active = selected;
    k.table_active_border = hsla(c.accent);
    k.table_row_border = hsla(c.line_faint);
    k.popover = raised;
    k.popover_foreground = ink;
    k.input = line;
    // Ghost buttons draw the accent token at half strength in the dark, so it
    // takes the film twice over there.
    k.accent = if c.dark && c.hover.a < 1.0 { hsla(c.hover.film(c.hover.a * 2.0)) } else { hover };
    k.accent_foreground = ink;
    k.secondary = hover;
    k.secondary_hover = selected;
    k.secondary_active = pressed;
    k.secondary_foreground = ink;
    k.primary = primary;
    k.primary_hover = hsla(towards.mixed(if c.dark { 0.22 } else { 0.12 }, c.primary));
    k.primary_active = hsla(towards.mixed(if c.dark { 0.32 } else { 0.2 }, c.primary));
    k.primary_foreground = hsla(c.on_primary);
    k.button_primary = k.primary;
    k.button_primary_hover = k.primary_hover;
    k.button_primary_active = k.primary_active;
    k.button_primary_foreground = k.primary_foreground;
    k.button_danger = hsla(c.danger_fill);
    k.button_danger_hover = hsla(towards.mixed(0.12, c.danger_fill));
    k.button_danger_active = hsla(towards.mixed(0.2, c.danger_fill));
    k.button_danger_foreground =
        if c.eink { hsla(c.on_primary) } else { hsla(ruqoku_core::theme::Color::WHITE) };
    // A plain button has an edge and a ground of its own, and the hover lies
    // on that.
    k.button = raised;
    k.button_hover = over(hover, raised);
    k.button_active = if c.eink { over(hover, raised) } else { over(selected, raised) };
    k.button_foreground = ink;
    k.ring = accent;
    k.caret = hsla(c.accent);
    k.selection = selection_ground(c);
    k.link = accent;
    k.link_hover = accent;
    k.link_active = accent;
    k.success = read(c.success);
    k.danger = read(c.danger);
    k.warning = read(c.warning);
    k.tab_bar = page;
    k.tab_bar_segmented = hsla(c.track);
    k.tab = page;
    k.tab_active = page;
    k.tab_foreground = ink2;
    k.tab_active_foreground = ink;
    k.group_box = page;
    k.group_box_foreground = ink;
    k.skeleton = hover;
    k.progress_bar = hsla(c.accent);
    k.slider_bar = primary;
    k.scrollbar_thumb = hsla(c.ink3.film(0.55));
    k.scrollbar_thumb_hover = hsla(c.ink3.film(0.8));
    k.overlay = match (c.eink, c.dark) {
        // Behind a dialog, paper goes pale rather than grey.
        (true, _) => hsla(c.page.film(0.8)),
        (_, true) => gpui_kit::black().opacity(0.62),
        (_, false) => hsla(c.ink.film(0.34)),
    };
}

/// What selected text lies on in the kit's fields and texts, which don't change
/// its colour. The editor turns it round on e-paper, and that would be ink on
/// ink here. In the dark a field can lie on a memo or a menu, where the
/// editor's ground, made for the page, would all but vanish.
fn selection_ground(c: &Colors) -> Hsla {
    hsla(match (c.eink, c.dark) {
        (true, _) => c.thumb,
        (false, true) => c.accent.mixed(0.34, c.page),
        (false, false) => c.pick,
    })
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

/// What small writing in a colour may lie on.
fn grounds(c: &Colors) -> [Hsla; 5] {
    let (page, raised, hover) = (hsla(c.page), hsla(c.raised), hsla(c.hover));
    [page, raised, over(hover, page), over(hover, raised), hsla(c.spine)]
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

/// The colours of a kind of note on the interface.
#[derive(Clone, Copy)]
pub struct NoteInk {
    /// Lines and dots.
    pub line: Hsla,
    /// Under the words it is about.
    pub fill: Hsla,
    /// The same, while the note is the current one.
    pub active: Hsla,
    /// Small writing in its colour.
    pub text: Hsla,
}

impl From<NoteColors> for NoteInk {
    fn from(n: NoteColors) -> Self {
        NoteInk { line: hsla(n.line), fill: hsla(n.fill), active: hsla(n.active), text: hsla(n.text) }
    }
}

/// The interface's colours. A stronger surface has more of the theme's dye in
/// it; what lies over the page has none.
#[derive(Clone)]
pub struct Chrome {
    pub dark: bool,
    /// Drawn as an e-reader would: no shadows, films or motion, ink edges, and
    /// what is chosen turned round.
    pub eink: bool,

    pub bg: Hsla,
    /// The desk under cards.
    pub surround: Hsla,
    /// The side panels are the page; only the spine is a surface of its own.
    pub sidebar: Hsla,
    pub spine: Hsla,
    /// A surface raised above the page: a menu, a dialog, a card.
    pub raised: Hsla,
    pub card: Hsla,
    pub card_edge: Hsla,
    /// The ground of a field.
    pub well: Hsla,
    /// The recess a segmented control's segments sit in, and the place field.
    pub track: Hsla,
    pub thumb: Hsla,

    pub fg: Hsla,
    /// Small writing.
    pub muted: Hsla,
    /// Marks, and what is out of reach.
    pub faint: Hsla,

    pub border: Hsla,
    pub border_faint: Hsla,
    /// A field's edge when it is pointed at.
    pub field_edge: Hsla,
    /// The ink line under a side panel's heading and round the page.
    pub edge: Hsla,
    /// The ruled lines between lines of text.
    pub rule: Hsla,

    /// Films, laid over whatever is under them.
    pub hover: Hsla,
    pub selected: Hsla,
    pub selected_hover: Hsla,
    /// What a selection of text lies on, in the colour it had.
    pub text_selection: Hsla,
    /// What a search found: the match it stands at, and the others.
    pub found: FindColors,
    pub found_other: FindColors,

    /// The dye as a fill: the main button, a tick, a switch that is on.
    pub primary: Hsla,
    pub on_primary: Hsla,
    /// The caret, its line on the band, the open tab and progress.
    pub accent: Hsla,
    /// The accent for writing and thin marks on the chrome, at 4.5:1.
    pub accent_text: Hsla,
    /// The writing history's.
    pub chart: Hsla,
    /// Its squares, by how deep a day is coloured.
    pub depths: [Hsla; ruqoku_core::writing_history::DEPTHS],
    pub success: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    /// The line beside a name.
    pub name: Hsla,
    /// Ruqoku's seal, and the character cut in it.
    pub seal: Hsla,
    pub seal_ink: Hsla,

    /// A paper slip, its top edge and its rules.
    pub memo: Hsla,
    pub memo_top: Hsla,
    pub memo_line: Hsla,

    pub obi: Hsla,
    /// A part of the band that is open or pointed at.
    pub obi_open: Hsla,
    pub obi_ink: Hsla,
    /// The inside of a line of dialogue on the band.
    pub obi_hollow: Hsla,
    /// The frame round what the editor shows.
    pub obi_frame: Hsla,
    pub obi_warning: Hsla,

    pub revision: NoteInk,
    pub foreshadowing: NoteInk,
    pub link: NoteInk,
    pub illustration: NoteInk,

    /// See [`chosen`](Self::chosen).
    pub selected_ink: Hsla,
    pub selected_ink2: Hsla,
}

impl Chrome {
    pub fn new(c: &Colors) -> Chrome {
        let (page, raised, hover) = (hsla(c.page), hsla(c.raised), hsla(c.hover));
        let read = |color| readable(hsla(color), &grounds(c), c.dark);
        Chrome {
            dark: c.dark,
            eink: c.eink,
            bg: page,
            surround: hsla(c.board),
            sidebar: page,
            spine: hsla(c.spine),
            raised,
            card: raised,
            card_edge: hsla(c.line),
            well: hsla(c.well),
            track: hsla(c.track),
            thumb: hsla(c.thumb),
            fg: hsla(c.ink),
            muted: hsla(c.ink2),
            faint: hsla(c.ink3),
            border: hsla(c.line),
            border_faint: hsla(c.line_faint),
            field_edge: hsla(c.line_firm),
            edge: hsla(c.edge),
            rule: hsla(c.rule),
            hover,
            selected: hsla(c.selected),
            selected_hover: hsla(c.selected_hover),
            text_selection: selection_ground(c),
            found: find_colors(c, true),
            found_other: find_colors(c, false),
            primary: hsla(c.primary),
            on_primary: hsla(c.on_primary),
            accent: hsla(c.accent),
            accent_text: read(c.accent),
            chart: hsla(c.chart),
            depths: c.depths().map(hsla),
            success: read(c.success),
            danger: read(c.danger),
            warning: read(c.warning),
            name: hsla(c.name),
            seal: hsla(c.seal),
            seal_ink: hsla(c.seal_ink),
            memo: hsla(c.memo),
            memo_top: hsla(c.memo_top),
            memo_line: hsla(c.memo_line),
            obi: hsla(c.obi),
            obi_open: hsla(c.obi_open),
            obi_ink: hsla(c.obi_ink),
            obi_hollow: hsla(c.obi_hollow),
            obi_frame: hsla(c.obi_frame),
            obi_warning: hsla(c.obi_warning),
            revision: c.revision.into(),
            foreshadowing: c.foreshadowing.into(),
            link: c.link.into(),
            illustration: c.illustration.into(),
            selected_ink: hsla(c.selected_ink),
            selected_ink2: hsla(c.selected_ink2),
        }
    }

    /// The colours of what stands on a chosen row or button, whose ground is
    /// [`selected`](Self::selected). Small writing is darker there, and on
    /// e-paper everything is turned round.
    pub fn chosen(&self) -> Chrome {
        let mut c = self.clone();
        c.fg = self.selected_ink;
        c.muted = self.selected_ink2;
        if self.eink {
            c.faint = self.selected_ink2;
            c.accent = self.selected_ink;
            c.accent_text = self.selected_ink;
            c.success = self.selected_ink;
            c.warning = self.selected_ink;
            c.danger = self.selected_ink;
            c.bg = self.selected;
        }
        c
    }

    /// The ground of what takes the thing dragged over it. What stands on it
    /// keeps its colours, which would be lost on the black of e-paper.
    pub fn landing(&self) -> Hsla {
        if self.eink { self.hover } else { self.selected }
    }

    /// A colour the writer gave a label, a keyword or a status, as this theme
    /// can show it: e-paper has the grey that is as light.
    pub fn label(&self, color: Hsla) -> Hsla {
        if !self.eink {
            return color;
        }
        let c = color.to_rgb();
        hsla(ruqoku_core::theme::Color { r: c.r, g: c.g, b: c.b, a: c.a }.grey())
    }

    /// Reverse the ink for the current match. Both fills are opaque so
    /// links and inline code read as clearly as the surrounding prose.
    pub fn reading_highlight(&self, range: std::ops::Range<usize>, current: bool) -> gpui_kit::base::RangeHighlight {
        let match_ = if current { self.found } else { self.found_other };
        gpui_kit::base::RangeHighlight::new(range, match_.fill).with_foreground(match_.ink)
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
                background_color: Some(over(self.hover, self.bg)),
                ..Default::default()
            })
            .with_border(self.border)
            .with_dark(self.dark)
    }
}

pub fn chrome(cx: &App) -> Chrome {
    thread_local! {
        /// The last ones made. Every control asks for them each time it is
        /// drawn, and finding the shades that can be read takes a while.
        static LAST: RefCell<Option<(Colors, Chrome)>> = const { RefCell::new(None) };
    }
    let colors = cx.global::<EditorConfig>().colors();
    LAST.with_borrow_mut(|last| {
        let kept = last.as_ref().filter(|(of, _)| of == colors).map(|(_, chrome)| chrome.clone());
        kept.unwrap_or_else(|| {
            let chrome = Chrome::new(colors);
            *last = Some((*colors, chrome.clone()));
            chrome
        })
    })
}

/// The colours of the start screen, which are on nothing else: see
/// [`ruqoku_core::theme::Jacket`].
#[derive(Clone, Copy)]
pub struct Jacket {
    pub ground: Hsla,
    pub lighter: Hsla,
    pub darker: Hsla,
    pub pale: Hsla,
    pub ink: Hsla,
    pub label: Hsla,
    pub label_ink: Hsla,
    pub strip: Hsla,
    pub strip_ink: Hsla,
    pub burst: Hsla,
    pub burst_ink: Hsla,
    pub button: Hsla,
    pub button_ink: Hsla,
    pub button_hover: Hsla,
}

/// The jacket of the theme worn now, and that theme's id.
pub fn jacket(cx: &App) -> (Jacket, String) {
    let config = cx.global::<EditorConfig>();
    let worn = config.settings().theme_of(config.colors().dark);
    let j = ruqoku_core::theme::Jacket::new(&worn, config.colors());
    let jacket = Jacket {
        ground: hsla(j.ground),
        lighter: hsla(j.lighter),
        darker: hsla(j.darker),
        pale: hsla(j.pale),
        ink: hsla(j.ink),
        label: hsla(j.label),
        label_ink: hsla(j.label_ink),
        strip: hsla(j.strip),
        strip_ink: hsla(j.strip_ink),
        burst: hsla(j.burst),
        burst_ink: hsla(j.burst_ink),
        button: hsla(j.button),
        button_ink: hsla(j.button_ink),
        button_hover: hsla(j.button_hover),
    };
    (jacket, worn.id().to_owned())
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

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::theme::{BuiltIn, Theme as Worn};

    fn of(theme: BuiltIn, dark: bool, black: bool) -> Chrome {
        Chrome::new(&Colors::new(&Worn::BuiltIn(theme), dark, black, None))
    }

    #[test]
    fn selected_text_can_be_read_in_the_fields_of_every_theme() {
        for theme in BuiltIn::ALL {
            for (dark, black) in [(false, false), (true, false), (true, true)] {
                let c = of(theme, dark, black);
                let got = contrast(c.fg, c.text_selection);
                assert!(got >= 4.5, "{theme:?} dark={dark} black={black}: {got:.2}");
            }
        }
    }

    #[test]
    fn writing_on_what_is_chosen_or_held_over_can_be_read() {
        for theme in BuiltIn::ALL {
            for (dark, black) in [(false, false), (true, false), (true, true)] {
                let c = of(theme, dark, black);
                let on = c.chosen();
                let grounds = [
                    ("chosen", c.selected, [on.fg, on.muted], 4.5),
                    // The kit's ground for a button that stays pressed.
                    ("pressed", c.selected_hover, [on.fg, on.muted], 4.5),
                    ("held over", c.landing(), [c.fg, c.muted], 3.9),
                ];
                for (name, ground, inks, least) in grounds {
                    for ink in inks {
                        let got = contrast(ink, over(ground, c.bg));
                        assert!(got >= least, "{theme:?} dark={dark} black={black}: on what is {name}, {got:.2}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_labels_colour_is_a_grey_on_e_paper_and_its_own_elsewhere() {
        let red: Hsla = rgb(0xC8372D).into();
        assert_eq!(of(BuiltIn::Wara, false, false).label(red), red);
        let eink = of(BuiltIn::Eink, false, false);
        let grey = rgb_of(eink.label(red));
        assert!(grey >> 16 == grey & 0xFF && (grey >> 8) & 0xFF == grey & 0xFF, "{grey:06X}");
        assert_eq!(rgb_of(eink.label(eink.label(red))), grey, "and stays the same grey");
    }
}
