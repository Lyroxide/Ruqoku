//! Settings › Appearance: light or dark, the theme worn on each side, making
//! one, and what else of the window is a matter of taste.
//!
//! A theme is a pair of volumes, a light one and a dark one, and each side is
//! chosen by itself. Until a dark one is chosen, the dark side follows the
//! light one.

mod dye;
mod picture;

use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, KeyDownEvent, ParentElement, Role, SharedString, Styled, Toggled,
    WeakFocusHandle, Window, div, prelude::*, px, transparent_black,
};
use ruqoku_core::i18n::Lang;
use ruqoku_core::settings::{Accent, AppSettings, BandHeight, InterfaceFont, ThemeChoice};
use ruqoku_core::theme::{BuiltIn, Color, Colors, OwnTheme, Theme};
use ruqoku_editor::{EditorConfig, Translate};

use super::rows::{Entry, Group, Shown, terms_of};
use super::{SettingsPage, update_settings};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome, hsla};
use crate::widgets::{self, IconButton, Named};

/// What the tab keeps from one frame to the next.
#[derive(Default)]
pub(super) struct Look {
    open: Option<dye::Open>,
    /// The theme deleted last, and where on the shelf it stood.
    deleted: Option<(usize, OwnTheme)>,
    /// How many pairs stand beside each other.
    columns: u16,
    /// What had the keyboard before the dialog opened.
    before: Option<WeakFocusHandle>,
}

/// The narrowest a pair of volumes gets, and what parts two pairs.
const PAIR: f32 = 150.0;
const APART: f32 = 12.0;

fn columns(width: f32) -> u16 {
    (((width + APART) / (PAIR + APART)) as u16).max(1)
}

impl Look {
    /// Sets the shelf out for a column of `width`.
    pub(super) fn fit(&mut self, width: f32) {
        self.columns = columns(width);
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

fn on(chosen: bool) -> Toggled {
    if chosen { Toggled::True } else { Toggled::False }
}

/// The theme's name in the language of the interface. A theme somebody made
/// has only the one its maker gave it.
fn name(theme: &Theme, lang: Lang) -> String {
    match theme {
        Theme::BuiltIn(t) => lang.t(t.key()),
        Theme::Own(t) => t.name.clone(),
    }
}

/// How its name is read, for a reader of Japanese.
fn reading(theme: &Theme, lang: Lang) -> &'static str {
    match theme {
        _ if lang != Lang::Ja => "",
        Theme::BuiltIn(t) => t.reading(),
        Theme::Own(t) => t.reading(),
    }
}

fn shelved(s: &AppSettings) -> impl Iterator<Item = Theme> + '_ {
    BuiltIn::ALL.into_iter().map(Theme::BuiltIn).chain(s.own_themes.iter().cloned().map(Theme::Own))
}

/// Every name a theme is searched for by.
fn theme_names(s: &AppSettings) -> Vec<String> {
    let built_in = BuiltIn::ALL.into_iter().flat_map(|t| {
        let names = Lang::ALL.into_iter().map(move |l| l.t(t.key()));
        names.chain([t.reading().to_owned()])
    });
    built_in.filter(|n| !n.is_empty()).chain(s.own_themes.iter().map(|t| t.name.clone())).collect()
}

impl SettingsPage {
    pub(super) fn look_groups(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let lang = cx.lang();

        // The band only asks how many rows there are.
        let empty = || div().into_any_element();
        let schemes = if self.drawing { Self::schemes(&s, c, cx) } else { empty() };
        let brightness = Entry {
            terms: terms_of(&["settings.theme", "settings.automatic", "theme.system", "theme.light", "theme.dark"]),
            element: Shown::from(schemes).changed(s.theme != def.theme),
        };
        let black = {
            let label = lang.t("look.black");
            Entry {
                terms: terms_of(&["look.black", "look.black_hint", "theme.dark"]),
                element: Self::row_with_hint(
                    c,
                    "black",
                    label.clone(),
                    Some((lang.t("look.black_hint"), false)),
                    Self::toggle("black", &label, s.theme_black, cx, |this, on, cx| {
                        this.set(cx, |s| s.theme_black = on);
                    }),
                    s.theme_black != def.theme_black,
                    cx,
                    |this, _, cx| this.set(cx, |s| s.theme_black = false),
                ),
            }
        };

        let worn = s.theme_dark.is_some() || s.theme_light != def.theme_light;
        let shelf = if self.drawing { self.volumes(&s, c, cx) } else { empty() };
        let mut terms = terms_of(&["settings.theme", "look.make", "look.load"]);
        terms.extend(theme_names(&s));
        let themes = Entry { terms, element: Shown::from(shelf).changed(worn) };
        let reset = worn.then(|| {
            Self::reset_button("themes", cx, |this, _, cx| {
                this.set(cx, |s| {
                    s.theme_light = AppSettings::default().theme_light;
                    s.theme_dark = None;
                });
            })
        });
        let make = widgets::button("look-make")
            .debug_selector(|| "look-make".into())
            .outline()
            .icon(Lucide::Droplet)
            .named(lang.t("look.make"))
            .on_click(cx.listener(|this, _, window, cx| this.make_theme(window, cx)));
        let load = widgets::button("look-load")
            .debug_selector(|| "look-load".into())
            .outline()
            .icon(Lucide::Plus)
            .named(lang.t("look.load"))
            .on_click(cx.listener(|this, _, window, cx| this.load_theme(window, cx)));
        let tools = div().flex().items_center().gap_2().children(reset).child(make).child(load);

        let mut accent_terms = terms_of(&["settings.accent"]);
        for a in Accent::ALL {
            accent_terms.extend(terms_of(&[a.key()]));
        }
        let (accents, hint) = if c.eink {
            (div().ui_body().text_color(c.muted).child(lang.t("look.ink")).into_any_element(), "look.ink_hint")
        } else {
            (Self::accents(&s, c, cx), "look.accent_hint")
        };
        let accent = Entry {
            terms: accent_terms,
            element: Self::row_with_hint(
                c,
                "accent",
                lang.t("settings.accent"),
                Some((lang.t(hint), false)),
                accents,
                s.accent != def.accent,
                cx,
                |this, _, cx| this.set(cx, |s| s.accent = None),
            ),
        };
        let fonts = InterfaceFont::ALL.map(|f| (f, f.name().to_string())).to_vec();
        let heights = std::iter::once((None, lang.t("settings.automatic")))
            .chain(BandHeight::ALL.map(|h| {
                let key = match h {
                    BandHeight::Full => "look.band_full",
                    BandHeight::Low => "look.band_low",
                    BandHeight::Slim => "look.band_slim",
                };
                (Some(h), lang.t(key))
            }))
            .collect();
        let details = vec![
            accent,
            Self::choice_row(
                c,
                "look.interface_font",
                "interface-font",
                fonts,
                s.interface_font,
                def.interface_font,
                cx,
                |s, f| s.interface_font = f,
            ),
            Self::choice_row(
                c,
                "look.band_height",
                "band-height",
                heights,
                s.band_height,
                def.band_height,
                cx,
                |s, h| s.band_height = h,
            ),
            Self::toggle_row(c, "spine.icons", "spine-icons", s.spine_icons, def.spine_icons, cx, |s, on| {
                s.spine_icons = on;
            }),
        ];
        vec![
            Group::open("look.brightness", brightness),
            Group::untitled(vec![black]),
            Group::open("look.themes", themes).with_tools(tools),
            Group::titled("look.details", details),
        ]
    }

    /// Automatic, light and dark, each a picture of the window it gives.
    fn schemes(s: &AppSettings, c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (light, dark) = (s.colors(false), s.colors(true));
        let mut dark_name = name(&s.theme_of(true), lang);
        if s.theme_black {
            dark_name = lang.t_args("look.and_black", &[("name", &dark_name)]);
        }
        let schemes = [
            (ThemeChoice::System, "settings.automatic", lang.t("look.as_computer"), light, Some(dark)),
            (ThemeChoice::Light, "theme.light", name(&s.theme_of(false), lang), light, None),
            (ThemeChoice::Dark, "theme.dark", dark_name, dark, None),
        ];
        let choices = schemes.each_ref().map(|(choice, ..)| *choice);
        let mut row = div()
            .id("schemes")
            .role(Role::RadioGroup)
            .aria_label(lang.t("look.brightness"))
            .grid()
            .grid_cols(3)
            .gap(px(14.0));
        for (i, (choice, key, note, whole, rest)) in schemes.into_iter().enumerate() {
            let chosen = s.theme == choice;
            let (edge, firm) = (if chosen { c.primary } else { c.card_edge }, c.field_edge);
            let label = lang.t(key);
            let words = div()
                .pt(px(8.0))
                .px(px(4.0))
                .flex()
                .items_baseline()
                .gap(px(8.0))
                .overflow_hidden()
                .child(div().flex_none().ui_body().child(label.clone()))
                .child(div().min_w_0().truncate().ui_count().text_color(c.muted).child(note));
            row = row.child(
                div()
                    .id(SharedString::from(format!("scheme-{i}")))
                    .debug_selector(move || format!("scheme-{i}"))
                    .role(Role::RadioButton)
                    .aria_label(label)
                    .aria_toggled(on(chosen))
                    .tab_index(0)
                    .cursor_pointer()
                    .min_w_0()
                    .rounded(px(5.0))
                    .border_2()
                    .border_color(edge)
                    // An edge of one pixel round those that aren't chosen, in
                    // the room the chosen one's takes.
                    .when(!chosen, |d| d.border_1().p(px(1.0)))
                    .bg(c.card)
                    .when(!chosen, |d| d.hover(move |d| d.border_color(firm)))
                    .focus_visible({
                        let ring = c.accent_text;
                        move |s| s.border_color(ring)
                    })
                    .child(div().pt(px(6.0)).px(px(6.0)).pb(px(9.0)).child(picture::small(whole, rest, c)).child(words))
                    .on_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                        if let Some(to) = widgets::choice_beside(key, i, &[true; 3], window, cx) {
                            this.set(cx, |s| s.theme = choices[to]);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.theme = choice))),
            );
        }
        row.into_any_element()
    }

    /// The shelf: every theme's two volumes, a click on one wearing it.
    fn volumes(&self, s: &AppSettings, c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let worn = [s.theme_of(false), s.theme_of(true)].map(|t| t.id().to_owned());
        let mut shelf = div()
            .id("shelf")
            .role(Role::Group)
            .aria_label(lang.t("look.themes"))
            .grid()
            .grid_cols(self.look.columns.max(1))
            .gap(px(APART));
        for theme in shelved(s) {
            shelf = shelf.child(Self::pair(&theme, s, &worn, c, cx));
        }
        let deleted = self.look.deleted.as_ref().map(|(_, theme)| {
            let said = lang.t_args("look.deleted", &[("name", &theme.name)]);
            div()
                .pt(px(12.0))
                .flex()
                .items_center()
                .gap_2()
                .child(widgets::readout("look-deleted", said, false).ui_body().text_color(c.muted))
                .child(
                    widgets::button("look-restore")
                        .debug_selector(|| "look-restore".into())
                        .ghost()
                        .named(lang.t("tree.restore"))
                        .on_click(cx.listener(|this, _, _, cx| this.restore_theme(cx))),
                )
        });
        div().flex().flex_col().child(shelf).children(deleted).into_any_element()
    }

    fn pair(theme: &Theme, s: &AppSettings, worn: &[String; 2], c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let id = theme.id().to_owned();
        let shown = name(theme, lang);
        let both = worn.iter().all(|w| *w == id);
        let volumes = div()
            .flex()
            .justify_center()
            // The ring round one and the badge of the other need the room.
            .gap(px(if both { 19.0 } else { 11.0 }))
            .pb(px(13.0))
            .border_b_1()
            .border_color(c.border_faint)
            .child(Self::volume(theme, false, worn[0] == id, s, c, cx))
            .child(Self::volume(theme, true, worn[1] == id, s, c, cx));
        let tool = match theme {
            Theme::BuiltIn(BuiltIn::Eink) => None,
            Theme::BuiltIn(t) => {
                let t = *t;
                let tip = lang.t_args("look.copy", &[("name", &shown)]);
                let copy = widgets::mini_icon(SharedString::from(format!("theme-copy-{id}")))
                    .debug_selector(move || format!("theme-copy-{}", t.id()))
                    .on_click(cx.listener(move |this, _, window, cx| this.copy_theme(t, window, cx)));
                Some(copy.icon_tip(Lucide::Copy, tip))
            }
            Theme::Own(_) => {
                let tip = lang.t_args("look.edit_named", &[("name", &shown)]);
                let selector = format!("theme-edit-{id}");
                let edit = widgets::mini_icon(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .on_click(cx.listener(move |this, _, window, cx| this.edit_theme(&id, window, cx)));
                Some(edit.icon_tip(Lucide::Pencil, tip))
            }
        };
        let reading = reading(theme, lang);
        let foot = div()
            .min_h(px(34.0))
            .pl(px(2.0))
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .items_baseline()
                    .gap(px(6.0))
                    .child(div().ui_body().child(shown))
                    .when(!reading.is_empty(), |d| {
                        d.child(div().min_w_0().truncate().ui_count().text_color(c.muted).child(reading))
                    }),
            )
            .children(tool.map(|t| t.mr(px(-6.0))));
        div()
            .min_w_0()
            .pt(px(18.0))
            .px(px(10.0))
            .pb(px(5.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(c.card_edge)
            .bg(c.card)
            .child(volumes)
            .child(foot)
            .into_any_element()
    }

    fn volume(theme: &Theme, dark: bool, worn: bool, s: &AppSettings, c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let id = theme.id().to_owned();
        let selector = format!("volume-{id}-{}", if dark { "dark" } else { "light" });
        let key = if dark { "look.volume_dark" } else { "look.volume_light" };
        let label = cx.lang().t_args(key, &[("name", &name(theme, cx.lang()))]);
        let tip = label.clone();
        let group = SharedString::from(selector.clone());
        let cover = picture::cover(theme, Colors::new(theme, dark, s.theme_black, None), c.eink)
            .when(!cx.reduce_motion(), |d| d.group_hover(group.clone(), |d| d.top(px(-3.0))));
        // Which side it is worn on, in the corner of the ring.
        let badge = worn.then(|| {
            let icon = Icon::new(if dark { Lucide::Moon } else { Lucide::Sun });
            div()
                .absolute()
                .right(px(-10.0))
                .bottom(px(-10.0))
                .size(px(25.0))
                .rounded_full()
                .border_2()
                .border_color(c.card)
                .bg(c.primary)
                .text_color(c.on_primary)
                .flex()
                .items_center()
                .justify_center()
                .child(icon.with_size(px(13.0)))
        });
        let ring = c.accent_text;
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .group(group)
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(on(worn))
            .relative()
            .flex_none()
            // The ring lies outside the cover and takes no room of its own.
            .m(px(-5.0))
            .p(px(3.0))
            .border_2()
            .rounded(px(5.0))
            .border_color(if worn { c.primary } else { transparent_black() })
            .tab_index(0)
            .focus_visible(move |s| s.border_color(ring))
            .cursor_pointer()
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.wear(&id, dark))))
            .child(cover)
            .children(badge)
            .into_any_element()
    }

    /// The accent: the theme's own, or a colour that wins over it, each as the
    /// side being looked at would show it.
    fn accents(s: &AppSettings, c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let theme = s.theme_of(c.dark);
        let shade = |a: Accent| -> Hsla {
            hsla(Colors::new(&theme, c.dark, s.theme_black, Some(Color::hex(a.rgb()))).accent)
        };
        let ring = c.accent_text;
        let own = s.accent.is_none();
        let (hover, ink) = (c.hover, if own { c.selected_ink } else { c.fg });
        let mut accents = div()
            .id("accents")
            .role(Role::RadioGroup)
            .aria_label(lang.t("settings.accent"))
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(1.0))
            .child(
                div()
                    .id("accent-0")
                    .debug_selector(|| "accent-0".into())
                    .role(Role::RadioButton)
                    .aria_label(lang.t("accent.theme"))
                    .aria_toggled(on(own))
                    .tab_index(0)
                    .h(scale::SEGMENT)
                    .mr(px(4.0))
                    .px(px(6.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(move |s| s.border_color(ring))
                    .flex()
                    .items_center()
                    .ui_body()
                    .text_color(ink)
                    .cursor_pointer()
                    .map(|d| if own { d.bg(c.selected) } else { d.hover(move |d| d.bg(hover)) })
                    .child(lang.t("accent.theme"))
                    .on_key_down(cx.listener(|this, key: &KeyDownEvent, window, cx| {
                        this.accent_by_key(0, key, window, cx);
                    }))
                    .on_click(cx.listener(|this, _, _, cx| this.set(cx, |s| s.accent = None))),
            );
        for (i, accent) in Accent::ALL.into_iter().enumerate() {
            let chosen = s.accent == Some(accent);
            let firm = c.field_edge;
            let selector = format!("accent-{}", i + 1);
            accents = accents.child(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::RadioButton)
                    .aria_label(lang.t(accent.key()))
                    .aria_toggled(on(chosen))
                    .tab_index(0)
                    .p(px(2.0))
                    .rounded_full()
                    .border_2()
                    .border_color(if chosen { c.fg } else { transparent_black() })
                    .when(!chosen, |d| d.hover(move |d| d.border_color(firm)))
                    .focus_visible(move |s| s.border_color(ring))
                    .cursor_pointer()
                    .child(div().size(px(22.0)).rounded_full().bg(shade(accent)))
                    .on_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                        this.accent_by_key(i + 1, key, window, cx);
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.accent = Some(accent)))),
            );
        }
        accents.into_any_element()
    }

    /// Takes the accent beside the `at`th, of which the first is the theme's.
    fn accent_by_key(&mut self, at: usize, key: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = widgets::choice_beside(key, at, &[true; Accent::ALL.len() + 1], window, cx) {
            self.set(cx, |s| s.accent = to.checked_sub(1).map(|i| Accent::ALL[i]));
        }
    }
}

/// Changes how the window looks from outside the settings.
fn change(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut AppSettings)) {
    update_settings(cx, f);
    crate::theme::apply(Some(window), cx);
}

/// Every theme at its smallest, the worn one marked. A click wears one on the
/// side being looked at. The band's key shows it.
pub(crate) fn shelf(cx: &mut App) -> AnyElement {
    let c = chrome(cx);
    let lang = cx.lang();
    let s = cx.global::<EditorConfig>().settings();
    let worn = s.theme_of(c.dark).id().to_owned();
    let ids: Rc<[String]> = shelved(s).map(|theme| theme.id().to_owned()).collect();
    let mut shelf = div()
        .id("theme-swatches")
        .role(Role::RadioGroup)
        .aria_label(lang.t("look.themes"))
        .flex()
        .flex_wrap()
        .gap(px(2.0));
    for (i, theme) in shelved(s).enumerate() {
        let id = theme.id().to_owned();
        let chosen = id == worn;
        let shown = name(&theme, lang);
        // The one name that is wider than its swatch by more than the gaps.
        let short = if theme.is_eink() { lang.t("look.eink_short") } else { shown.clone() };
        let reading = reading(&theme, lang);
        let tip = if reading.is_empty() { shown.clone() } else { format!("{shown}（{reading}）") };
        let selector = format!("swatch-{id}");
        let (hover, ring, dark, ids) = (c.hover, c.accent_text, c.dark, ids.clone());
        shelf = shelf.child(
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::RadioButton)
                .aria_label(shown)
                .aria_toggled(on(chosen))
                .tab_index(0)
                .w(px(50.0))
                .p(px(1.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(transparent_black())
                .focus_visible(move |d| d.border_color(ring))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.0))
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .child(
                    div()
                        .p(px(1.0))
                        .border_2()
                        .rounded(px(5.0))
                        .border_color(if chosen { c.primary } else { transparent_black() })
                        .child(picture::swatch(&Colors::new(&theme, c.dark, s.theme_black, None))),
                )
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .ui_count()
                        .text_color(if chosen { c.fg } else { c.muted })
                        .child(short),
                )
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
                .on_key_down(move |key, window, cx| {
                    if let Some(to) = widgets::choice_beside(key, i, &vec![true; ids.len()], window, cx) {
                        change(window, cx, |s| s.wear(&ids[to], dark));
                    }
                })
                .on_click(move |_, window, cx| change(window, cx, |s| s.wear(&id, dark))),
        );
    }
    shelf.into_any_element()
}

/// Automatic, light or dark, and in the dark whether the page is plain black.
pub(crate) fn brightness(cx: &mut App) -> AnyElement {
    let c = chrome(cx);
    let lang = cx.lang();
    let s = cx.global::<EditorConfig>().settings();
    let choices = [
        (ThemeChoice::System, "settings.automatic"),
        (ThemeChoice::Light, "theme.light"),
        (ThemeChoice::Dark, "theme.dark"),
    ];
    let mut track =
        widgets::segment_track(&c).id("brightness").role(Role::RadioGroup).aria_label(lang.t("look.brightness"));
    for (i, (choice, key)) in choices.into_iter().enumerate() {
        let chosen = s.theme == choice;
        let selector = format!("brightness-{i}");
        let part = widgets::button(SharedString::from(selector.clone())).debug_selector(move || selector);
        track = track.child(
            widgets::segment(part.flex_1().px(px(12.0)), chosen, cx)
                .named(lang.t(key))
                .role(Role::RadioButton)
                .toggled(chosen)
                .on_key_down(move |key, window, cx| {
                    if let Some(to) = widgets::choice_beside(key, i, &[true; 3], window, cx) {
                        change(window, cx, |s| s.theme = choices[to].0);
                    }
                })
                .on_click(move |_, window, cx| change(window, cx, |s| s.theme = choice)),
        );
    }
    let black = c.dark.then(|| {
        Checkbox::new("look-black")
            .checked(s.theme_black)
            .label(lang.t("look.page_black"))
            .on_click(|on: &bool, window, cx| {
                let on = *on;
                change(window, cx, |s| s.theme_black = on);
            })
    });
    div().flex().flex_col().gap(px(8.0)).child(track).children(black).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_pairs_stand_across_the_whole_column_and_one_at_the_least() {
        assert_eq!(columns(crate::page::COLUMN_W), 5);
        assert_eq!(columns(540.0), 3);
        assert_eq!(columns(90.0), 1);
    }

    #[test]
    fn a_theme_is_called_what_the_interface_calls_it() {
        let straw = Theme::default();
        assert_eq!((name(&straw, Lang::Ja), reading(&straw, Lang::Ja)), ("藁".into(), "わら"));
        assert_eq!((name(&straw, Lang::En), reading(&straw, Lang::En)), ("Straw".into(), ""));
        let own = Theme::Own(OwnTheme::draft("own1".into()));
        assert_eq!((name(&own, Lang::En), reading(&own, Lang::Ja)), ("菖蒲".into(), "あやめ"));
    }

    #[test]
    fn a_search_finds_a_theme_by_any_of_its_names() {
        let s = AppSettings { own_themes: vec![OwnTheme::draft("own1".into())], ..AppSettings::default() };
        let names = theme_names(&s);
        for name in ["藁", "Straw", "わら", "電子ペーパー", "菖蒲"] {
            assert!(names.iter().any(|n| n == name), "{name}");
        }
        assert!(names.iter().all(|n| !n.is_empty()), "an empty name would be found by everything");
    }
}
