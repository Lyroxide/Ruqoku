use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable};
use gpui_kit::accesskit::Live;
use gpui_kit::{
    App, Context, Div, ElementId, Entity, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, PromptLevel, Rgba, Role, SharedString, Stateful, Styled, Subscription, Window, div, prelude::*, px,
    relative,
};

use ruqoku_core::i18n;
use ruqoku_core::project::MetaChange;
use ruqoku_core::targets::TargetStatus;
use ruqoku_editor::keymap::ActiveKeymap;
use ruqoku_editor::{EditorConfig, Translate};

use crate::theme::Chrome;

pub trait IconButton {
    fn icon_tip(self, icon: impl Into<Icon>, tip: impl Into<SharedString>) -> Self;
}

impl IconButton for Button {
    fn icon_tip(self, icon: impl Into<Icon>, tip: impl Into<SharedString>) -> Self {
        let tip = tip.into();
        self.icon(icon.into()).tooltip(tip.clone()).accessibility_label(tip)
    }
}

pub fn text_button(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div().id(id).role(Role::Button).aria_label(text.clone()).cursor_pointer().child(text)
}

/// The first live keyboard shortcut bound to `cmd_id`, if any (SH-24).
pub fn shortcut_text(cx: &App, cmd_id: &str) -> Option<String> {
    let keymap = cx.try_global::<ActiveKeymap>()?.keymap();
    keymap.bindings_for(cmd_id).next().map(|b| b.keys.to_string()).filter(|s| !s.is_empty())
}

/// A localised tooltip or label with the command's live keyboard shortcut
/// appended in parentheses when bound (SH-24).
pub fn tip_with_key(cx: &App, label_key: &str, cmd_id: &str) -> String {
    let label = cx.t(label_key);
    match shortcut_text(cx, cmd_id) {
        Some(keys) => format!("{label} ({keys})"),
        None => label,
    }
}

/// A popup menu item showing `label` and, when bound, the live shortcut for
/// `cmd_id` right-aligned in muted ink (SH-13, SH-24). The label is accessible
/// text, which names the item for assistive technology (AC-4).
pub fn menu_item(label: String, cmd_id: &str, cx: &App) -> PopupMenuItem {
    let Some(keys) = shortcut_text(cx, cmd_id) else {
        return PopupMenuItem::new(label);
    };
    PopupMenuItem::element(move |_, cx| {
        let c = crate::theme::chrome(cx);
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(gpui_kit::Text::new("label".into(), label.clone().into()))
            .child(div().flex_none().text_xs().text_color(c.muted).child(keys.clone()))
    })
}

pub fn modal(
    id: &'static str,
    top: f32,
    occlude: bool,
    dim: bool,
    on_cancel: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    panel: impl IntoElement,
) -> Div {
    let backdrop = div()
        .id(id)
        .absolute()
        .inset_0()
        .when(occlude, |d| d.occlude())
        .when(dim, |d| d.bg(gpui_kit::black().opacity(0.2)))
        .on_mouse_down(MouseButton::Left, on_cancel);
    div().absolute().inset_0().child(backdrop).child(
        div().absolute().top(px(top)).bottom_0().left_0().right_0().flex().justify_center().items_start().child(panel),
    )
}

pub fn readout(id: impl Into<ElementId>, text: impl Into<SharedString>, alert: bool) -> Stateful<Div> {
    let text = text.into();
    let d = div().id(id).aria_label(text.clone()).child(text);
    if alert { announce(d.role(Role::Alert), Live::Assertive) } else { d.role(Role::Status) }
}

pub fn announce(d: Stateful<Div>, live: Live) -> Stateful<Div> {
    d.a11y_synthetic_children(move |b| b.parent_node().set_live(live))
}

pub fn header(c: &Chrome, title: String) -> Div {
    div().px_3().py_2().border_b_1().border_color(c.border).text_sm().child(title)
}

pub fn footer(c: &Chrome, summary: String, error: bool, cancel: Button, confirm: Button) -> Div {
    let tone = if error { c.danger } else { c.muted };
    div()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(c.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(readout("summary", summary, error).min_w_0().truncate().text_xs().text_color(tone))
        .child(div().flex().gap_2().child(cancel).child(confirm))
}

pub fn choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let options = options.into_iter().map(|(v, label, enabled)| (v, label, None, enabled));
    named_choices(id, options, current, cx, on)
}

pub fn named_choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, Option<String>, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let mut d = div().id(SharedString::from(id.to_string())).role(Role::RadioGroup).flex().flex_wrap().gap_1();
    for (i, (v, label, name, enabled)) in options.into_iter().enumerate() {
        let on = on.clone();
        let sel = v == current;
        d = d.child(
            Button::new(SharedString::from(format!("{id}-{i}")))
                .xsmall()
                .label(label)
                .when_some(name, |b, name| b.tooltip(name.clone()).accessibility_label(name))
                .role(Role::RadioButton)
                .selected(sel)
                .toggled(sel)
                .disabled(!enabled)
                .when(!sel, |b| b.ghost())
                .on_click(cx.listener(move |this, _, window, cx| on(this, v, window, cx))),
        );
    }
    d
}

pub fn common_value<I, T: PartialEq>(items: &[I], f: impl Fn(&I) -> T) -> Option<T> {
    let (first, rest) = items.split_first()?;
    let value = f(first);
    rest.iter().all(|it| f(it) == value).then_some(value)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCheck<'a> {
    Mixed,
    Selected(Option<&'a str>),
}

impl<'a> MenuCheck<'a> {
    pub fn from_shared(shared: Option<&'a Option<String>>) -> Self {
        match shared {
            None => MenuCheck::Mixed,
            Some(v) => MenuCheck::Selected(v.as_deref()),
        }
    }
}

pub fn value_menu(
    menu: PopupMenu,
    none: &str,
    values: &[(String, String)],
    checked: MenuCheck<'_>,
    kind: fn(Option<String>) -> MetaChange,
    pick: impl Fn(MetaChange, &mut App) + Clone + 'static,
) -> PopupMenu {
    let p = pick.clone();
    let none = PopupMenuItem::new(none.to_string()).checked(checked == MenuCheck::Selected(None));
    let mut menu = menu.item(none.on_click(move |_, _, cx| p(kind(None), cx)));
    for (id, name) in values {
        let (pick, value) = (pick.clone(), Some(id.clone()));
        let item = PopupMenuItem::new(name.clone()).checked(checked == MenuCheck::Selected(Some(id.as_str())));
        menu = menu.item(item.on_click(move |_, _, cx| pick(kind(value.clone()), cx)));
    }
    menu
}

pub fn confirm(
    msg: &str,
    detail: Option<&str>,
    confirm_label_key: &str,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let lang = cx.lang();
    let answers = [lang.t(confirm_label_key), lang.t("common.cancel")];
    let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
    let rx = window.prompt(PromptLevel::Warning, msg, detail, &answers, cx);
    async move { rx.await == Ok(0) }
}

pub trait Placeholder: Sized + 'static {
    fn show_placeholder(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>);
}

impl Placeholder for InputState {
    fn show_placeholder(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_placeholder(text, window, cx);
    }
}

impl Placeholder for TextareaState {
    fn show_placeholder(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_placeholder(text, window, cx);
    }
}

pub fn placeholder<V: 'static, I: Placeholder>(
    input: &Entity<I>,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Subscription {
    let lang = cx.lang();
    input.update(cx, |i, cx| i.show_placeholder(lang.t(key), window, cx));
    let input = input.clone();
    let mut shown = lang;
    cx.observe_global_in::<EditorConfig>(window, move |_, window, cx| {
        let lang = cx.lang();
        if lang != shown {
            shown = lang;
            input.update(cx, |i, cx| i.show_placeholder(lang.t(key), window, cx));
        }
    })
}

fn blend_hsla(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let a = Rgba::from(from);
    let b = Rgba::from(to);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

/// Reusable target progress bar (TG-5): moves from neutral to accent as it fills,
/// turns success at 100%, and warning when over an optional upper limit.
pub fn target_bar(status: TargetStatus, width: Option<f32>, height: f32, c: &Chrome) -> Div {
    let (fill_ratio, fill_color) = match status {
        TargetStatus::Progress { ratio, .. } => {
            let r = ratio.clamp(0.0, 1.0);
            (r, blend_hsla(c.muted, c.accent, r))
        }
        TargetStatus::Met { .. } => (1.0, c.success),
        TargetStatus::Over { .. } => (1.0, c.warning),
    };
    let track = div().h(px(height)).rounded_full().bg(c.border.opacity(0.75)).overflow_hidden();
    let track = match width {
        Some(w) => track.w(px(w)).flex_none(),
        None => track.w_full(),
    };
    let fill = div().h_full().rounded_full().bg(fill_color);
    let fill = if fill_ratio >= 1.0 { fill.w_full() } else { fill.w(relative(fill_ratio)) };
    track.child(fill)
}

/// Parses a non-negative integer from user input, accepting ASCII or full-width digits
/// and ignoring commas and spaces.
pub fn parse_count(s: &str) -> Option<usize> {
    let mut digits = String::new();
    for ch in s.trim().chars() {
        match ch {
            '0'..='9' => digits.push(ch),
            '０'..='９' => digits.push(char::from(b'0' + (ch as u32 - '０' as u32) as u8)),
            ',' | '、' | '_' | ' ' | '\u{3000}' => {}
            _ => return None,
        }
    }
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

pub fn format_signed_int(n: i64) -> String {
    if n < 0 {
        format!("−{}", i18n::format_int(n.unsigned_abs() as usize))
    } else {
        i18n::format_int(n as usize)
    }
}

pub fn format_active_time(secs: u64, lang: i18n::Lang) -> String {
    let total_mins = (secs / 60) as usize;
    if total_mins >= 60 {
        let h = total_mins / 60;
        let m = total_mins % 60;
        lang.t_args("stats.hours_minutes", &[("h", &i18n::format_int(h)), ("m", &i18n::format_int(m))])
    } else {
        lang.t_args("unit.minutes", &[("n", &i18n::format_int(total_mins))])
    }
}

pub fn format_signed_chars(lang: i18n::Lang, n: i64) -> String {
    if n < 0 {
        format!("−{}", lang.format_chars(n.unsigned_abs() as usize))
    } else {
        lang.format_chars(n as usize)
    }
}
