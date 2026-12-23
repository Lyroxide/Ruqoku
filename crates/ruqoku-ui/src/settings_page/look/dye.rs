//! Making a theme from a hue, how strong it is and how much of it the paper
//! takes, and reading one somebody wrote out.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext, Bounds, ClickEvent, ClipboardItem, Context, Corners, Div, DragMoveEvent, Empty, Entity, EntityId, Hsla,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels, Render, Role, Styled, Subscription,
    Window, canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, relative, size,
    transparent_black,
};
use ruqoku_core::settings::AppSettings;
use ruqoku_core::theme::{BuiltIn, Color, Colors, Oklch, OwnTheme, Theme};
use ruqoku_editor::{EditorConfig, Translate};

use super::picture;
use crate::scale::TypeScale;
use crate::settings_page::SettingsPage;
use crate::theme::{Chrome, hsla};
use crate::widgets::{self, HoverPill, Named};

/// The dialog over the page, if one is.
pub(super) enum Open {
    Dye(Dyeing),
    Load(Loading),
}

pub(super) struct Dyeing {
    theme: OwnTheme,
    /// The writer gave it a name. Until then its name follows its colour.
    named: bool,
    /// As it was on the shelf when the dialog opened, for one that isn't new.
    was: Option<OwnTheme>,
    name: Entity<InputState>,
    copied: bool,
    _sub: Subscription,
}

pub(super) struct Loading {
    field: Entity<InputState>,
    _sub: Subscription,
}

/// One of the three numbers a theme is made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Hue,
    Strength,
    Paper,
}

/// Half a slider's knob, which stays within the track.
const KNOB: f32 = 13.0;

impl Part {
    fn id(self) -> &'static str {
        match self {
            Part::Hue => "look-hue",
            Part::Strength => "look-strength",
            Part::Paper => "look-paper",
        }
    }

    fn most(self) -> u16 {
        if self == Part::Hue { 359 } else { 100 }
    }

    fn of(self, t: &OwnTheme) -> u16 {
        match self {
            Part::Hue => t.hue,
            Part::Strength => t.strength.into(),
            Part::Paper => t.paper.into(),
        }
    }

    fn put(self, t: &mut OwnTheme, value: u16) {
        let value = value.min(self.most());
        match self {
            Part::Hue => t.hue = value,
            Part::Strength => t.strength = value as u8,
            Part::Paper => t.paper = value as u8,
        }
    }

    /// The number a press at `x` asks for, on a slider that starts at `left`
    /// and is `width` wide.
    fn pressed(self, x: f32, left: f32, width: f32) -> u16 {
        let at = ((x - left - KNOB) / (width - 2.0 * KNOB).max(1.0)).clamp(0.0, 1.0);
        (at * f32::from(self.most())).round() as u16
    }

    /// The number `key` leads to from `value`.
    fn key(self, value: u16, key: &str, shift: bool) -> Option<u16> {
        let step = if shift { 10 } else { 1 };
        let to = match key {
            "left" | "down" => value.saturating_sub(step),
            "right" | "up" => value + step,
            "pagedown" => value.saturating_sub(10),
            "pageup" => value + 10,
            "home" => 0,
            "end" => self.most(),
            _ => return None,
        };
        Some(to.min(self.most()))
    }

    /// How many pieces its track is drawn in: enough for the colours between
    /// two ends to be the ones a slider there would give.
    fn pieces(self) -> usize {
        match self {
            Part::Hue => 24,
            Part::Strength => 20,
            Part::Paper => 5,
        }
    }

    /// The colour of its track `at` of the way along.
    fn colour(self, t: &OwnTheme, at: f64) -> Color {
        let hue = f64::from(t.hue);
        match self {
            // A hue shows even where the dye is too weak to have one.
            Part::Hue => Oklch::new(0.68, 0.13 * (f64::from(t.strength) / 100.0).max(0.25), at * 359.0).color(),
            Part::Strength => {
                let t = OwnTheme { strength: (at * 100.0).round() as u8, ..t.clone() };
                // A yellow band in the dye itself is a deep ochre.
                let ochre = t.bold && t.is_gold();
                if ochre { Oklch::new(0.5, 0.11 * at, hue).color() } else { t.dyes().dye }
            }
            // Stronger than the paper comes out, whose last shades hardly part.
            Part::Paper => Oklch::new(0.984 - 0.05 * at, 0.001 + 0.04 * at, hue).color(),
        }
    }

    /// The colour of its knob.
    fn dot(self, t: &OwnTheme) -> Color {
        match self {
            Part::Paper => t.dyes().page,
            _ => self.colour(t, f64::from(self.of(t)) / f64::from(self.most())),
        }
    }
}

/// A slider that is being dragged; every slider sees the drag.
#[derive(Clone, Copy, PartialEq)]
struct DragDye(EntityId, Part);

impl Render for DragDye {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// Why a written theme can't be read: a key of the locale file, and the piece
/// that is in the way. `None` for one that can.
fn fault(code: &str) -> Option<(&'static str, String)> {
    let parts: Vec<&str> = code.trim().split(['/', '／']).map(str::trim).collect();
    if parts.len() < 4 || parts.iter().take(5).any(|p| p.is_empty()) {
        return Some(("look.code_shape", String::new()));
    }
    let number = |part: &str| {
        let digits: String = part.chars().map(half_width).collect();
        digits.starts_with(|c: char| c.is_ascii_digit()) && digits.parse::<f64>().is_ok()
    };
    let numbers = ["look.code_hue", "look.code_strength", "look.code_paper"];
    for (part, key) in parts[1..4].iter().zip(numbers) {
        if !number(part) {
            return Some((key, part.to_string()));
        }
    }
    parts.get(4).filter(|band| **band != "濃").map(|band| ("look.code_band", band.to_string()))
}

fn half_width(c: char) -> char {
    match c {
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        c => c,
    }
}

fn paint_ramp(part: Part, t: &OwnTheme, at: Bounds<Pixels>, window: &mut Window) {
    let n = part.pieces();
    let colours: Vec<Hsla> = (0..=n).map(|i| hsla(part.colour(t, i as f64 / n as f64))).collect();
    let edges: Vec<Pixels> =
        (0..=n).map(|i| window.pixel_snap(at.left() + at.size.width * (i as f32 / n as f32))).collect();
    let round = at.size.height / 2.0;
    let square = px(0.0);
    for i in 0..n {
        let piece = Bounds::new(point(edges[i], at.top()), size(edges[i + 1] - edges[i], at.size.height));
        let (first, last) = (if i == 0 { round } else { square }, if i == n - 1 { round } else { square });
        let corners = Corners { top_left: first, bottom_left: first, top_right: last, bottom_right: last };
        let from = linear_color_stop(colours[i], 0.0);
        let to = linear_color_stop(colours[i + 1], 1.0);
        window.paint_quad(fill(piece, linear_gradient(90.0, from, to)).corner_radii(corners));
    }
    let edge = gpui_kit::black().opacity(0.14);
    window.paint_quad(fill(at, transparent_black()).corner_radii(round).border_widths(px(1.0)).border_color(edge));
}

/// A field or a choice of the dialog under its name.
fn under(name: String, control: impl IntoElement, c: &Chrome) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(div().ui_small().text_color(widgets::label_ink(c)).child(name))
        .child(div().flex().child(control))
}

/// Both sides of `theme` as the window would be drawn in them.
fn proofs(theme: &OwnTheme, s: &AppSettings, c: &Chrome, cx: &Context<SettingsPage>) -> Div {
    let theme = Theme::Own(theme.clone());
    let accent = s.accent.map(|a| Color::hex(a.rgb()));
    let proof = |dark: bool| {
        let name = cx.t(if dark { "theme.dark" } else { "theme.light" });
        div()
            .flex_1()
            .min_w_0()
            .child(picture::small(Colors::new(&theme, dark, s.theme_black, accent), None, c))
            .child(div().pt(px(5.0)).ui_small().text_color(c.muted).child(name))
    };
    div().flex().gap(px(14.0)).child(proof(false)).child(proof(true))
}

impl SettingsPage {
    /// An id no theme has, nor one of the settings still points at.
    fn fresh_theme_id(&self, cx: &Context<Self>) -> String {
        let s = cx.global::<EditorConfig>().settings();
        let kept = s.own_themes.iter().map(|t| t.id.as_str());
        let worn = [Some(s.theme_light.as_str()), s.theme_dark.as_deref()].into_iter().flatten();
        let deleted = self.look.deleted.iter().map(|(_, t)| t.id.as_str());
        OwnTheme::fresh_id(kept.chain(worn).chain(deleted))
    }

    /// Opens the dialog that makes a theme.
    pub(super) fn make_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = OwnTheme::draft(self.fresh_theme_id(cx));
        self.dye(theme, false, false, window, cx);
    }

    /// The same, starting from the colours of one that comes with the app.
    pub(super) fn copy_theme(&mut self, theme: BuiltIn, window: &mut Window, cx: &mut Context<Self>) {
        let mut copy = OwnTheme::from_built_in(theme, self.fresh_theme_id(cx));
        copy.name = OwnTheme::clean_name(&cx.lang().t_args("look.copy_of", &[("name", theme.name())]));
        self.dye(copy, true, false, window, cx);
    }

    pub(super) fn edit_theme(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let own = &cx.global::<EditorConfig>().settings().own_themes;
        let Some(theme) = own.iter().find(|t| t.id == id).cloned() else { return };
        let named = theme.name != theme.traditional().0;
        self.dye(theme, named, true, window, cx);
    }

    fn dye(&mut self, theme: OwnTheme, named: bool, old: bool, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(theme.name.clone()));
        let sub = cx.subscribe_in(&name, window, Self::name_event);
        self.look.before = window.focused(cx).map(|focus| focus.downgrade());
        name.update(cx, |i, cx| i.focus(window, cx));
        let was = old.then(|| theme.clone());
        self.look.open = Some(Open::Dye(Dyeing { theme, named, was, name, copied: false, _sub: sub }));
        cx.notify();
    }

    /// Opens the dialog that reads a theme from a line of text.
    pub(super) fn load_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("菖蒲/325/60/35"));
        let sub = cx.subscribe_in(&field, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.keep_theme(window, cx),
            _ => {}
        });
        self.look.before = window.focused(cx).map(|focus| focus.downgrade());
        field.update(cx, |i, cx| i.focus(window, cx));
        self.look.open = Some(Open::Load(Loading { field, _sub: sub }));
        cx.notify();
    }

    fn name_event(
        &mut self,
        input: &Entity<InputState>,
        ev: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Open::Dye(d)) = &mut self.look.open else { return };
        match ev {
            InputEvent::Change => {
                let name = OwnTheme::clean_name(&input.read(cx).value());
                if name == d.theme.name {
                    return;
                }
                d.named = !name.is_empty();
                d.theme.name = if d.named { name } else { d.theme.traditional().0.to_owned() };
                d.copied = false;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.keep_theme(window, cx),
            InputEvent::Blur => self.show_name(window, cx),
            InputEvent::Focus => {}
        }
    }

    /// Puts the theme's name in its field, where what was typed there isn't
    /// one, or where the colour gave it another.
    fn show_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Open::Dye(d)) = &self.look.open else { return };
        let (field, name) = (d.name.clone(), d.theme.name.clone());
        if field.read(cx).value() != name {
            field.update(cx, |i, cx| i.set_value(name, window, cx));
        }
    }

    fn turn(&mut self, part: Part, value: u16, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Open::Dye(d)) = &mut self.look.open else { return };
        if part.of(&d.theme) == value {
            return;
        }
        part.put(&mut d.theme, value);
        d.copied = false;
        if !d.named {
            d.theme.name = d.theme.traditional().0.to_owned();
        }
        self.show_name(window, cx);
        cx.notify();
    }

    /// Closes the dialog, if one is open. The keyboard goes back to where it
    /// was, or to the page where that is gone.
    pub(in crate::settings_page) fn close_look_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.look.open.take().is_some();
        if open {
            let before = self.look.before.take().and_then(|focus| focus.upgrade());
            let before = before.filter(|focus| focus.is_rendered(window));
            before.as_ref().unwrap_or(&self.focus).focus(window, cx);
            cx.notify();
        }
        open
    }

    /// Takes what the dialog has: a changed theme changes, and a new one goes
    /// on the shelf and is worn on the side the writer is looking at.
    fn keep_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Another window may have made one since the dialog opened, so a new
        // theme gets its id only now.
        let fresh = self.fresh_theme_id(cx);
        let own = &cx.global::<EditorConfig>().settings().own_themes;
        let (theme, new) = match &self.look.open {
            Some(Open::Dye(Dyeing { theme, was: Some(was), .. })) => {
                // Another window may have changed it since, or given its id to
                // another theme. That one stays, and this goes beside it.
                let taken = own.iter().any(|t| t.id == was.id && t != was && t != theme);
                let id = if taken { fresh } else { was.id.clone() };
                (Some(OwnTheme { id, ..theme.clone() }), false)
            }
            Some(Open::Dye(d)) => (Some(OwnTheme { id: fresh, ..d.theme.clone() }), true),
            Some(Open::Load(l)) => (OwnTheme::from_code(&l.field.read(cx).value(), fresh), true),
            None => (None, false),
        };
        let Some(theme) = theme else { return };
        let dark = cx.global::<EditorConfig>().dark();
        self.look.deleted = None;
        self.set(cx, |s| {
            if new {
                s.wear(&theme.id, dark);
            }
            match s.own_themes.iter().position(|t| t.id == theme.id) {
                Some(at) => s.own_themes[at] = theme,
                None => s.own_themes.push(theme),
            }
        });
        self.close_look_dialog(window, cx);
    }

    /// Takes the theme off the shelf. Where it was worn its id stays, so that
    /// it is worn again if it comes back.
    fn delete_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Open::Dye(Dyeing { was: Some(was), .. })) = &self.look.open else { return };
        let was = was.clone();
        let own = &cx.global::<EditorConfig>().settings().own_themes;
        // One that is something else by now isn't the one to delete.
        if let Some(at) = own.iter().position(|t| *t == was) {
            self.set(cx, |s| s.own_themes.retain(|t| t.id != was.id));
            self.look.deleted = Some((at, was));
            // The button that opened the dialog goes with the theme.
            self.look.before = None;
        }
        self.close_look_dialog(window, cx);
    }

    /// Puts the theme deleted last back in its place.
    pub(super) fn restore_theme(&mut self, cx: &mut Context<Self>) {
        let Some((at, mut theme)) = self.look.deleted.take() else { return };
        // Another window doesn't know of it and may have given its id away.
        let own = &cx.global::<EditorConfig>().settings().own_themes;
        if own.iter().any(|t| t.id == theme.id) {
            theme.id = self.fresh_theme_id(cx);
        }
        self.set(cx, |s| s.own_themes.insert(at.min(s.own_themes.len()), theme));
    }

    fn copy_code(&mut self, cx: &mut Context<Self>) {
        let Some(Open::Dye(d)) = &mut self.look.open else { return };
        d.copied = true;
        cx.write_to_clipboard(ClipboardItem::new_string(d.theme.code()));
        cx.notify();
    }

    /// The dialog over the page, if one is open.
    pub(in crate::settings_page) fn look_dialog(&self, c: &Chrome, cx: &Context<Self>) -> Option<Div> {
        let (title, body, footer) = match self.look.open.as_ref()? {
            Open::Dye(d) => {
                let title = cx.t(if d.was.is_some() { "look.edit" } else { "look.make" });
                (title, self.dyeing(d, c, cx), Self::dye_footer(d, c, cx))
            }
            Open::Load(l) => (cx.t("look.load_title"), Self::loading(l, c, cx), Self::load_footer(l, c, cx)),
        };
        let wide = matches!(self.look.open, Some(Open::Dye(_)));
        let width = if wide { widgets::DIALOG_WIDE } else { widgets::DIALOG };
        let close = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            this.close_look_dialog(window, cx);
        });
        let close = widgets::close_button("look-close", cx, close);
        let panel = widgets::dialog("look-dialog", title.clone(), width, c)
            .child(widgets::header(c, title, close, cx))
            .child(widgets::dialog_body("look-dialog-body").child(body))
            .child(footer);
        let away = cx.listener(|this: &mut Self, _: &MouseDownEvent, window, cx| {
            this.close_look_dialog(window, cx);
        });
        Some(widgets::centred_modal("look-backdrop", away, panel))
    }

    fn dyeing(&self, d: &Dyeing, c: &Chrome, cx: &Context<Self>) -> Div {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings();
        let t = &d.theme;
        let name = lang.t("settings.value_name");
        let field = div().w(px(180.0)).child(widgets::input(&d.name).aria_label(name.clone()));
        let ends = |lo: &str, hi: &str| Some((lang.t(lo), lang.t(hi)));
        let bands = [(false, lang.t("look.band_pale"), true), (true, lang.t("look.band_bold"), true)];
        let band = widgets::form_choices("look-band", bands, t.bold, cx, |this: &mut Self, bold, _, cx| {
            if let Some(Open::Dye(d)) = &mut this.look.open {
                d.theme.bold = bold;
                d.copied = false;
                cx.notify();
            }
        });
        let vat = div()
            .w(px(296.0))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(under(name, field, c))
            .child(Self::slider(Part::Hue, t, lang.t("look.hue"), t.traditional().0.to_owned(), None, c, cx))
            .child(Self::slider(
                Part::Strength,
                t,
                lang.t("look.strength"),
                t.strength.to_string(),
                ends("look.weak", "look.strong"),
                c,
                cx,
            ))
            .child(Self::slider(
                Part::Paper,
                t,
                lang.t("look.paper"),
                t.paper.to_string(),
                ends("look.white", "look.dyed"),
                c,
                cx,
            ))
            .child(under(lang.t("look.band"), band, c));
        let copy = widgets::text_button("look-copy-code", lang.t("cmd.copy"))
            .debug_selector(|| "look-copy-code".into())
            .flex_none()
            .tab_index(0)
            .hover_pill(c)
            .on_click(cx.listener(|this, _, _, cx| this.copy_code(cx)));
        let copied = d.copied.then(|| {
            widgets::readout("look-copied", lang.t("look.copied"), false).flex_none().ui_small().text_color(c.muted)
        });
        let code = div()
            .pt(px(10.0))
            .border_t_1()
            .border_color(c.border_faint)
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().flex_none().ui_small().text_color(c.muted).child(lang.t("look.code")))
            .child(widgets::readout("look-code", t.code(), false).flex_1().min_w_0().truncate())
            .children(copied)
            .child(copy);
        let result = div()
            .flex_1()
            .min_w(px(260.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(proofs(t, s, c, cx))
            .child(div().ui_small().text_color(c.muted).child(lang.t("look.readable")))
            .child(code);
        div().flex().flex_wrap().gap(px(30.0)).child(vat).child(result)
    }

    /// One number of a theme, on a track in the colours it would come to.
    /// `ends` says what lies at each.
    fn slider(
        part: Part,
        t: &OwnTheme,
        name: String,
        value: String,
        ends: Option<(String, String)>,
        c: &Chrome,
        cx: &Context<Self>,
    ) -> Div {
        let now = part.of(t);
        let room: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let (probe, theme) = (room.clone(), t.clone());
        let track = canvas(
            move |at, _, _| probe.set(at),
            move |at, _, window, _| paint_ramp(part, &theme, at, window),
        );
        let shade = gpui_kit::black().opacity(0.3);
        let knob = div()
            .absolute()
            .left(relative(f32::from(now) / f32::from(part.most())))
            .top_0()
            .size(px(2.0 * KNOB))
            .rounded_full()
            .border_1()
            .border_color(shade)
            .when(!c.eink, |d| d.shadow_sm())
            .child(
                div().size_full().rounded_full().border(px(3.0)).border_color(gpui_kit::white()).bg(hsla(part.dot(t))),
            );
        let id = part.id();
        let me = cx.entity_id();
        let ring = c.accent_text;
        let slider = div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Slider)
            .aria_label(name.clone())
            .aria_value(value.clone())
            .aria_numeric_value(now.into())
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(part.most().into())
            .tab_index(0)
            .relative()
            .w_full()
            .h(px(2.0 * KNOB + 2.0))
            .py(px(1.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |s| s.border_color(ring))
            .cursor_pointer()
            .child(track.absolute().left_0().right_0().top(px(5.0)).h(px(16.0)))
            .child(div().absolute().top_0().left_0().right(px(2.0 * KNOB)).h_full().child(knob))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    let at = room.get();
                    let to = part.pressed(ev.position.x.as_f32(), at.left().as_f32(), at.size.width.as_f32());
                    this.turn(part, to, window, cx);
                }),
            )
            .on_drag(DragDye(me, part), |d, _, _, cx| cx.new(|_| *d))
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DragDye>, window, cx| {
                if *ev.drag(cx) != DragDye(me, part) {
                    return;
                }
                let x = ev.event.position.x.as_f32();
                let to = part.pressed(x, ev.bounds.left().as_f32(), ev.bounds.size.width.as_f32());
                this.turn(part, to, window, cx);
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let held = ev.keystroke.modifiers;
                if held.control || held.alt || held.platform {
                    return;
                }
                if let Some(to) = part.key(now, &ev.keystroke.key, held.shift) {
                    cx.stop_propagation();
                    this.turn(part, to, window, cx);
                }
            }));
        let ends = ends.map(|(lo, hi)| {
            div().flex().justify_between().ui_count().text_color(c.muted).child(lo).child(hi)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .ui_small()
                    .child(div().text_color(widgets::label_ink(c)).child(name))
                    .child(value),
            )
            .child(slider)
            .children(ends)
    }

    fn cancel_button(cx: &Context<Self>) -> Button {
        let cancel = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            this.close_look_dialog(window, cx);
        });
        widgets::button("look-cancel").outline().named(cx.t("common.cancel")).on_click(cancel)
    }

    fn dye_footer(d: &Dyeing, c: &Chrome, cx: &Context<Self>) -> Div {
        let delete = d.was.is_some().then(|| {
            widgets::button("look-delete")
                .debug_selector(|| "look-delete".into())
                .ghost()
                .text_color(c.danger)
                .named(cx.t("sheet.delete"))
                .on_click(cx.listener(|this, _, window, cx| this.delete_theme(window, cx)))
        });
        let keep = widgets::button("look-keep")
            .debug_selector(|| "look-keep".into())
            .primary()
            .named(cx.t(if d.was.is_some() { "sheet.save" } else { "look.make_and_wear" }))
            .on_click(cx.listener(|this, _, window, cx| this.keep_theme(window, cx)));
        widgets::footer_bar(c)
            .child(div().flex_1().flex().ml(px(-8.0)).children(delete))
            .child(Self::cancel_button(cx))
            .child(keep)
    }

    fn loading(l: &Loading, c: &Chrome, cx: &Context<Self>) -> Div {
        let lang = cx.lang();
        let raw = l.field.read(cx).value();
        let theme = OwnTheme::from_code(&raw, String::new());
        let (says, wrong) = match (&theme, fault(&raw)) {
            (Some(t), _) => (lang.t_args("look.code_adds", &[("name", &t.name)]), false),
            _ if raw.trim().is_empty() => (lang.t("look.code_help"), false),
            (None, Some((key, part))) => (lang.t_args(key, &[("part", &part)]), true),
            (None, None) => (lang.t("look.code_shape"), true),
        };
        let name = lang.t("look.code_name");
        let field = div().flex_1().child(widgets::input(&l.field).aria_label(name.clone()));
        let s = cx.global::<EditorConfig>().settings();
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(under(name, field, c))
            .children(theme.map(|t| proofs(&t, s, c, cx)))
            .child(
                widgets::readout("look-code-says", says, wrong)
                    .ui_small()
                    .text_color(if wrong { c.danger } else { c.muted }),
            )
    }

    fn load_footer(l: &Loading, c: &Chrome, cx: &Context<Self>) -> Div {
        let add = widgets::button("look-keep")
            .debug_selector(|| "look-keep".into())
            .primary()
            .disabled(OwnTheme::from_code(&l.field.read(cx).value(), String::new()).is_none())
            .named(cx.t("look.add"))
            .on_click(cx.listener(|this, _, window, cx| this.keep_theme(window, cx)));
        widgets::footer_bar(c).child(div().flex_1()).child(Self::cancel_button(cx)).child(add)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_gives_every_number_and_its_ends_are_reached() {
        for part in [Part::Hue, Part::Strength, Part::Paper] {
            assert_eq!(part.pressed(100.0, 100.0, 296.0), 0);
            assert_eq!(part.pressed(396.0, 100.0, 296.0), part.most());
            assert_eq!(part.pressed(-50.0, 100.0, 296.0), 0);
        }
        assert_eq!(Part::Strength.pressed(248.0, 100.0, 296.0), 50);
        assert_eq!(Part::Hue.key(358, "right", true), Some(359));
        assert_eq!(Part::Paper.key(3, "left", true), Some(0));
        assert_eq!(Part::Paper.key(3, "a", false), None);
    }

    #[test]
    fn a_written_theme_that_reads_has_no_fault_and_one_that_does_not_says_where() {
        for good in ["菖蒲/325/60/35", " 菖蒲／３２５／６０／３５ ", "菫/300/72/45/濃", "a/1.5/250/3"] {
            assert!(OwnTheme::from_code(good, String::new()).is_some(), "{good}");
            assert_eq!(fault(good), None, "{good}");
        }
        let faults = [
            ("", "look.code_shape", ""),
            ("菖蒲", "look.code_shape", ""),
            ("/325/60/35", "look.code_shape", ""),
            ("菖蒲/325/60/", "look.code_shape", ""),
            ("菖蒲/赤/60/35", "look.code_hue", "赤"),
            ("菖蒲/325/-6/35", "look.code_strength", "-6"),
            ("菖蒲/325/60/35%", "look.code_paper", "35%"),
            ("菖蒲/325/60/35/太", "look.code_band", "太"),
        ];
        for (bad, key, part) in faults {
            assert!(OwnTheme::from_code(bad, String::new()).is_none(), "{bad}");
            assert_eq!(fault(bad), Some((key, part.to_string())), "{bad}");
        }
    }

    #[test]
    fn the_knob_stands_on_its_own_colour() {
        let t = OwnTheme::draft("own1".into());
        assert_eq!(Part::Strength.dot(&t), t.dyes().dye);
        assert_eq!(Part::Paper.dot(&t), t.dyes().page);
        let ochre = OwnTheme { hue: 80, strength: 80, bold: true, ..t };
        assert!(Part::Strength.dot(&ochre).oklch().l < 0.6, "a yellow band has to hold white letters");
    }
}
