use gpui_kit::accesskit::Live;
use gpui_kit::assets::{IconName as Glyph, IconNamed};
use gpui_kit::base::input::{InputBaseState, InputModeKind};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::scroll::{ScrollableMask, ScrollbarHandle};
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnimationExt, AnyElement, App, Axis, Bounds, ClickEvent, Context, Div, ElementId, Entity, EntityId, FocusHandle,
    Focusable, Global, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    PathPromptOptions, Pixels, PromptButton, PromptLevel, Render, RenderOnce, Rgba, Role, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Subscription, Task, WeakEntity, Window, deferred, div,
    prelude::*, px, relative,
};

use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::base::{FocusTrapElement, TooltipDefaults, TooltipPositioner};
use gpui_kit::component::tooltip::Tooltip;
use ruqoku_core::i18n;
use ruqoku_core::keymap::{Keys, Platform};
use ruqoku_core::project::{
    CustomFieldKind, CustomFieldType, CustomNumber, CustomValue, Item, ItemId, ItemKind, MetaChange, Project, RootRole,
    StoreError,
};
use ruqoku_core::targets::{TargetStatus, Weekday};
pub use ruqoku_core::timestamp::{Day, Month, month_grid, shift_month};
use ruqoku_editor::keymap::{ActiveKeymap, context::CHOOSER};
use ruqoku_editor::{EditorConfig, Translate, Typeface, Typeset};

use crate::actions::{ChooserCancel, ChooserConfirm};
use crate::popup::{DropdownMenu, PopupMenu, PopupMenuItem};
use crate::project::ProjectModel;
use crate::scale::{self, TypeScale};
use crate::theme::Chrome;

/// Layout is already using the previous measurement. Redraw next frame
/// only if these bounds change what the view will draw.
pub fn measure(view: EntityId, changed: impl FnOnce(Bounds<Pixels>, &Window) -> bool + 'static) -> impl IntoElement {
    gpui_kit::canvas(
        move |bounds, window, _| {
            if changed(bounds, window) {
                window.on_next_frame(move |_, cx| cx.notify(view));
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// A button as tall as every other control, its label set on a line that
/// centres in it. GPUI Kit sets a label on a line 1.25 times its size, which
/// starts between two pixels: the layout rounds it down and the text is drawn
/// on the unrounded line, a pixel low. On an even line it starts on a whole
/// pixel and the em box, Japanese and Latin alike, centres in any even
/// control. Its icon comes out at [`scale::ICON`]: the kit draws one at three
/// quarters of the size a button is given. Name it with [`Named::named`], since
/// the kit's own label has a size of its own.
/// Make every button here; a test in `tests/type_scale.rs` holds the
/// chrome to it.
pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).line_height(px(20.0)).with_size(px(24.0)).h(scale::CONTROL).px(px(10.0))
}

pub trait Named {
    /// Sets the button's label, in the size of the controls, and its name for
    /// assistive technology.
    fn named(self, label: impl Into<SharedString>) -> Self;
}

impl Named for Button {
    fn named(self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.accessibility_label(label.clone())
            .child(div().min_w_0().truncate().ui_body().child(label))
    }
}

/// A field of one line, as tall as the buttons beside it. Give it another
/// height with `Styled::h(field, height)`: `field.h(height)` is the field's
/// own, which is for several lines and does nothing here.
pub fn input(state: &Entity<InputState>) -> Input {
    Styled::h(Input::new(state).small().px(px(9.0)).ui_body(), scale::CONTROL)
}

/// gpui-base's one-line input passes Enter on after acting on it, and a key
/// that nothing takes is then typed over the selected text.
pub fn keep_enter_in_field(_: &Enter, _: &mut Window, _: &mut App) {}

/// A dialog's Enter. GPUI clicks the focused button on Enter only when no
/// action took the key, so it goes on from there.
pub fn confirm_unless_button_focused<V: 'static, F: Fn(&mut V, &mut Window, &mut Context<V>) + 'static>(
    dialog: &FocusHandle,
    confirm: F,
    cx: &Context<V>,
) -> impl Fn(&ChooserConfirm, &mut Window, &mut App) + 'static {
    let dialog = dialog.clone();
    cx.listener(move |this, _: &ChooserConfirm, window, cx| {
        if dialog.is_focused(window) { confirm(this, window, cx) } else { cx.propagate() }
    })
}

pub fn arrows_move_focus(e: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    match e.keystroke.key.as_str() {
        "down" => window.focus_next(cx),
        "up" => window.focus_prev(cx),
        _ => return,
    }
    cx.stop_propagation();
}

pub fn focus_and<V: Focusable + 'static>(
    act: fn(&mut V, &mut Context<V>),
    cx: &Context<V>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |view, _, window, cx| {
        view.focus_handle(cx).focus(window, cx);
        act(view, cx);
    })
}

pub fn keep_focus_on_press(_: &MouseDownEvent, window: &mut Window, _: &mut App) {
    window.prevent_default();
}

fn square(mut b: Button) -> Button {
    let style = b.style();
    let height = style.size.height;
    if style.size.width.is_none() {
        style.size.width = height;
    }
    b.px_0()
}

/// A tooltip in the interface's font, with its text centred vertically.
/// GPUI Kit's default tooltip uses `py_0p5` over GPUI's golden-ratio line
/// height (`23 px` at `14 px` text), leaving an odd 27 px inside the border
/// that sets Japanese a pixel low — and native GPUI tooltips lay out outside
/// `Root`, so they need the interface font explicitly too. On a 20 px line
/// with 3 px padding above and below, the interior is 26 px (even) for plain
/// tips and key-cap tips alike, centring Japanese labels, Latin labels and
/// 20 px key caps with equal rows above and below.
pub fn tooltip(text: impl Into<SharedString>, cx: &App) -> Tooltip {
    style_tooltip(Tooltip::new(text.into()), cx)
}

fn style_tooltip(tip: Tooltip, cx: &App) -> Tooltip {
    let c = crate::theme::chrome(cx);
    let tip = tip.font(crate::app::interface_font(cx)).py(px(3.0)).line_height(px(20.0));
    if c.eink { tip.border(px(1.5)).border_color(c.fg).shadow(Vec::new()) } else { tip }
}

pub fn tip(id: impl Into<ElementId>, trigger: impl IntoElement, label: impl Into<SharedString>) -> KeyTip {
    let id = id.into();
    KeyTip {
        id: ElementId::Name(format!("{id}-tip").into()),
        trigger: trigger.into_any_element(),
        label: label.into(),
        keys: None,
        style: StyleRefinement::default(),
    }
}

pub trait IconButton {
    /// An icon button with a centred tooltip in the interface font. Ends the
    /// chain, so set everything else on the button first.
    fn icon_tip(self, icon: impl Into<Icon>, tip: impl Into<SharedString>) -> KeyTip;

    /// Wraps `self` in a centred tooltip in the interface font. Ends the
    /// chain, so set everything else on the button first.
    fn tip(self, tip: impl Into<SharedString>) -> KeyTip;

    /// An icon button for a command: its tooltip names the command and shows
    /// the command's live shortcut as key caps. It ends the chain, so set
    /// everything else on the button first.
    fn icon_key_tip(self, icon: impl Into<Icon>, label: impl Into<SharedString>, cmd_id: &str, cx: &App) -> KeyTip;

    /// Wraps `self` in a tooltip of `label` and the live shortcut of
    /// `cmd_id`. It ends the chain, so set everything else first.
    fn key_tip(self, label: impl Into<SharedString>, cmd_id: &str, cx: &App) -> KeyTip;
}

impl IconButton for Button {
    fn icon_tip(self, icon: impl Into<Icon>, tip: impl Into<SharedString>) -> KeyTip {
        let tip = tip.into();
        square(self).icon(icon.into()).accessibility_label(tip.clone()).tip(tip)
    }

    fn tip(mut self, tip: impl Into<SharedString>) -> KeyTip {
        let label = tip.into();
        let id = self.interactivity().element_id.clone().unwrap_or_else(|| ElementId::Name(label.clone()));
        self::tip(id, self, label)
    }

    fn icon_key_tip(self, icon: impl Into<Icon>, label: impl Into<SharedString>, cmd_id: &str, cx: &App) -> KeyTip {
        let label = label.into();
        let name = match shortcut_label(cx, cmd_id) {
            Some(keys) => format!("{label} ({keys})").into(),
            None => label.clone(),
        };
        square(self).icon(icon.into()).accessibility_label(name).key_tip(label, cmd_id, cx)
    }

    fn key_tip(self, label: impl Into<SharedString>, cmd_id: &str, cx: &App) -> KeyTip {
        self.tip(label).with_keys(cmd_id, cx)
    }
}

/// The height of the bar along the window's top, which has no hairline: the
/// page goes on under it.
pub const TOOLBAR: f32 = 46.0;

/// The height of a side panel's heading above its ink line.
pub const PANEL_HEAD: f32 = 50.0;

pub const INDENT: f32 = 16.0;

pub const LIST_ROW: f32 = 34.0;

/// GPUI leaves a cached view's nodes out of the accessibility tree whenever it
/// reuses the cache.
pub(crate) fn panel<V: Render>(view: &Entity<V>, window: &Window) -> AnyElement {
    if window.is_a11y_active() {
        div().size_full().child(view.clone()).into_any_element()
    } else {
        view.clone().cached(StyleRefinement::default().size_full()).into_any_element()
    }
}

pub fn text_button(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div().id(id).role(Role::Button).aria_label(text.clone()).cursor_pointer().child(text)
}

/// Words that lead on from a card, in the accent's ink. A click leaves the
/// keys where they are.
pub fn text_link(id: impl Into<ElementId>, text: impl Into<SharedString>, c: &Chrome) -> Stateful<Div> {
    let ground = c.hover;
    text_button(id, text)
        .flex_none()
        .px(px(6.0))
        .py(px(3.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(CONTROL_RADIUS))
        .ui_body()
        .whitespace_nowrap()
        .text_color(c.accent_text)
        .tab_index(0)
        .hover(move |d| d.bg(ground))
        .focus_visible(move |d| d.bg(ground))
        .on_mouse_down(MouseButton::Left, keep_focus_on_press)
}

/// A web page's icon: a globe for a saved copy, a bookmark without one.
pub fn page_icon(page: Option<&ruqoku_core::project::WebPageRef>) -> gpui_kit::assets::IconName {
    if page.is_none_or(|w| w.bookmark_only) {
        gpui_kit::assets::IconName::Bookmark
    } else {
        gpui_kit::assets::IconName::Globe
    }
}

/// The stored names are independent of the icon library and the UI language.
pub(crate) const ITEM_ICONS: &[(&str, Glyph, &str)] = &[
    ("user", Glyph::User, "tree.icon.user"),
    ("users", Glyph::Users, "tree.icon.users"),
    ("dialogue", Glyph::MessageCircle, "tree.icon.dialogue"),
    ("drama", Glyph::Drama, "tree.icon.drama"),
    ("heart", Glyph::Heart, "tree.icon.heart"),
    ("swords", Glyph::Swords, "tree.icon.swords"),
    ("crown", Glyph::Crown, "tree.icon.crown"),
    ("globe", Glyph::Globe, "tree.icon.globe"),
    ("map", Glyph::Map, "tree.icon.map"),
    ("pin", Glyph::MapPin, "tree.icon.pin"),
    ("house", Glyph::House, "tree.icon.house"),
    ("castle", Glyph::Castle, "tree.icon.castle"),
    ("compass", Glyph::Compass, "tree.icon.compass"),
    ("plot", Glyph::Waypoints, "tree.icon.plot"),
    ("clock", Glyph::Clock, "tree.icon.clock"),
    ("book", Glyph::BookOpen, "tree.icon.book"),
    ("feather", Glyph::Feather, "tree.icon.feather"),
    ("notes", Glyph::Notebook, "tree.icon.notes"),
    ("bookmark", Glyph::Bookmark, "tree.icon.bookmark"),
    ("idea", Glyph::Lightbulb, "tree.icon.idea"),
    ("key", Glyph::Key, "tree.icon.key"),
    ("puzzle", Glyph::Puzzle, "tree.icon.puzzle"),
    ("moon", Glyph::Moon, "tree.icon.moon"),
    ("music", Glyph::Music, "tree.icon.music"),
    ("star", Glyph::Star, "tree.icon.star"),
    ("flag", Glyph::Flag, "tree.icon.flag"),
    ("todo", Glyph::ListTodo, "tree.icon.todo"),
    ("done", Glyph::CircleCheck, "tree.icon.done"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemIcon {
    Drawn(Glyph),
    Stamp(char),
}

impl IconNamed for ItemIcon {
    fn path(self) -> SharedString {
        match self {
            ItemIcon::Drawn(glyph) => glyph.path(),
            ItemIcon::Stamp(c) => crate::stamp::path(c),
        }
    }
}

pub(crate) fn chosen_icon(item: &Item) -> Option<ItemIcon> {
    let name = item.icon.as_deref()?;
    let drawn = ITEM_ICONS.iter().find(|(key, _, _)| *key == name).map(|(_, glyph, _)| ItemIcon::Drawn(*glyph));
    drawn.or_else(|| item.stamp().map(ItemIcon::Stamp))
}

pub(crate) fn item_icon(p: &Project, item: &Item, expanded: bool) -> ItemIcon {
    if let Some(icon) = chosen_icon(item) {
        return icon;
    }
    let m = p.manifest();
    ItemIcon::Drawn(match item.kind {
        ItemKind::Text => Glyph::FileText,
        ItemKind::Image => Glyph::Image,
        ItemKind::Pdf => Glyph::FileStack,
        ItemKind::Webpage => page_icon(item.webpage.as_ref()),
        ItemKind::Root if item.id == m.manuscript => Glyph::Feather,
        ItemKind::Root if item.id == m.research => Glyph::BookOpen,
        ItemKind::Root if item.id == m.trash => Glyph::Trash,
        ItemKind::Root => match item.root_role {
            Some(RootRole::Characters) => Glyph::Users,
            Some(RootRole::World) => Glyph::Globe,
            Some(RootRole::Plot) => Glyph::Waypoints,
            None => Glyph::Folder,
        },
        ItemKind::Folder if expanded => Glyph::FolderOpen,
        ItemKind::Folder => Glyph::Folder,
    })
}

pub(crate) fn item_label_color(p: &Project, item: &Item) -> Option<Hsla> {
    let label = p.manifest().label(item.label.as_deref()?)?;
    crate::theme::parse_hex(&label.color)
}

pub(crate) fn item_icon_color(p: &Project, item: &Item, c: &Chrome) -> Option<Hsla> {
    let color = item_label_color(p, item)?;
    Some(c.label(if c.dark { blend_hsla(color, c.fg, 0.3) } else { color }))
}

/// The first live keyboard shortcut bound to `cmd_id`, if any.
pub fn shortcut(cx: &App, cmd_id: &str) -> Option<Keys> {
    cx.try_global::<ActiveKeymap>()?.keymap().shown(cmd_id).cloned()
}

/// The platform whose names keys are shown in.
pub fn key_platform(cx: &App) -> Platform {
    cx.try_global::<ActiveKeymap>().map_or_else(|| ruqoku_editor::keymap::platform(cx), |k| k.keymap().platform())
}

/// The command's live shortcut as text, `Ctrl+B`, for a name read aloud or
/// a sentence. [`key_caps`] draws it everywhere else.
pub fn shortcut_label(cx: &App, cmd_id: &str) -> Option<String> {
    shortcut(cx, cmd_id).map(|k| k.label(key_platform(cx)))
}

/// `keys` drawn as the caps a person presses, `Ctrl` `F`, wherever a
/// shortcut is shown: menus, tooltips, the palette and the shortcut editor.
pub fn key_caps(keys: &Keys, platform: Platform, c: &Chrome) -> Div {
    key_caps_sized(keys, platform, c, 20.0)
}

/// [`key_caps`] at `height`, even, for a cap set inside a control.
///
/// A cap stands on a lip twice as thick as its other edges, as a key
/// stands on its side. The lip leaves an odd space inside the even cap,
/// where names hinted an odd number of pixels tall centre exactly, and the
/// cap itself centres in an even control.
pub fn key_caps_sized(keys: &Keys, platform: Platform, c: &Chrome, height: f32) -> Div {
    let mut row = div().flex().flex_none().items_center().gap_1();
    for (i, stroke) in keys.strokes().iter().enumerate() {
        // The presses of a sequence stand further apart than one press's keys.
        if i > 0 {
            row = row.child(div().flex_none().w(px(4.0)));
        }
        row = row.children(stroke.caps(platform).into_iter().map(|cap| key_cap(cap, c, height)));
    }
    row
}

/// One cap, for a key that is held and not a shortcut by itself.
pub fn key_cap(name: impl Into<SharedString>, c: &Chrome, height: f32) -> Div {
    let name = name.into();
    let selector = format!("key-cap-{name}");
    div()
        .debug_selector(move || selector)
        .flex_none()
        .h(px(height))
        .min_w(px(height))
        .px(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .border_1()
        .border_b_2()
        .border_color(c.field_edge)
        .bg(c.raised)
        .ui_count()
        .text_color(c.muted)
        .child(CapName { name, inner: height - 3.0 })
}

/// A cap's name, its capitals centred in the cap. GPUI centres a line's
/// ascent and descent, not its capitals, which in a font with a tall
/// ascent leaves them a pixel low in a cap this small. Case-sensitive forms
/// lift `>`, `+`, `-` and brackets level with the capitals, so every name
/// centres with them.
#[derive(IntoElement)]
struct CapName {
    name: SharedString,
    /// The cap's height inside its edges.
    inner: f32,
}

impl RenderOnce for CapName {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let features = gpui_kit::FontFeatures(std::sync::Arc::new(vec![("case".into(), 1)]));
        let mut style = window.text_style();
        style.font_features = features.clone();
        let size = style.font_size.to_pixels(window.rem_size());
        let text = window.text_system();
        let cap = text.cap_height(text.resolve_font(&style.font()), size);
        let line = text.shape_line(self.name.clone(), size, &[style.to_run(self.name.len())], None);
        let shift = capitals_shift(self.inner, cap.into(), line.ascent.into(), line.descent.into(), window.scale_factor());
        div().relative().top(px(shift)).line_height(px(self.inner)).font_features(features).child(self.name)
    }
}

/// How far to move a line `inner` tall, of a font with `ascent`, `descent`
/// and capitals `cap` tall, so as many device pixels show over its
/// capitals as under them. GPUI rounds a baseline to the nearest device
/// pixel, the upper one on a tie. The capitals fill every row they reach:
/// hinting stretches them to whole pixels at this size, and unhinted their
/// top row is still tinted. When the rows left over are odd, the capitals
/// sit the half pixel high, where the eye puts the centre.
fn capitals_shift(inner: f32, cap: f32, ascent: f32, descent: f32, scale: f32) -> f32 {
    let round = |v: f32| (v - 0.5).ceil();
    let drawn = round(((inner - ascent - descent) / 2.0 + ascent) * scale);
    let centred = round((inner * scale + (cap * scale).ceil()) / 2.0);
    (centred - drawn) / scale
}

/// A click handler, as a menu item takes, that runs `f` on `view` while it
/// lives.
pub fn act<V: 'static>(
    view: &WeakEntity<V>,
    f: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let view = view.clone();
    move |_, window, cx| {
        let _ = view.update(cx, |v, cx| f(v, window, cx));
    }
}

/// A popup menu item showing `label` and, when bound, the live shortcut for
/// `cmd_id` as key caps at its end.
pub fn menu_item(label: String, cmd_id: &str, cx: &App) -> PopupMenuItem {
    PopupMenuItem::new(label).keys(shortcut(cx, cmd_id), key_platform(cx))
}

/// A tooltip naming a command, with its live shortcut drawn as key caps.
///
/// GPUI Kit's buttons take a tooltip as text alone, so this wraps the
/// trigger and draws its own where theirs stand, centred over the trigger
/// or under it where there is no room above, after the same rest, and at
/// once while another has just closed.
#[derive(IntoElement)]
pub struct KeyTip {
    id: ElementId,
    trigger: AnyElement,
    label: SharedString,
    keys: Option<Keys>,
    style: StyleRefinement,
}

impl KeyTip {
    /// The live shortcut of `cmd_id` after what the tooltip says.
    pub fn with_keys(mut self, cmd_id: &str, cx: &App) -> Self {
        self.keys = shortcut(cx, cmd_id);
        self
    }
}

impl Styled for KeyTip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

#[derive(Default)]
struct KeyTipState {
    bounds: Bounds<Pixels>,
    shown: bool,
    /// Pressed since the pointer came in: the tip stays away until it leaves.
    pressed: bool,
    show: Option<Task<()>>,
}

/// When a key tip last closed, so that the next opens at once within the
/// grace period, as GPUI Kit's own tooltips do.
struct KeyTipClosed(Instant);

impl Global for KeyTipClosed {}

impl KeyTipState {
    fn hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if !hovered {
            self.pressed = false;
            self.hide(cx);
            return;
        }
        if self.pressed || self.shown {
            return;
        }
        let defaults = TooltipDefaults::global(cx);
        if cx.try_global::<KeyTipClosed>().is_some_and(|c| c.0.elapsed() < defaults.grace_period()) {
            self.shown = true;
            cx.notify();
            return;
        }
        self.show = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(defaults.show_delay()).await;
            let _ = this.update(cx, |s, cx| {
                s.shown = true;
                cx.notify();
            });
        }));
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.show = None;
        if std::mem::take(&mut self.shown) {
            cx.set_global(KeyTipClosed(Instant::now()));
            cx.notify();
        }
    }
}

impl RenderOnce for KeyTip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| KeyTipState::default());
        let (shown, bounds) = {
            let s = state.read(cx);
            (s.shown, s.bounds)
        };
        let tip = shown.then(|| {
            let (label, keys) = (self.label, self.keys);
            let selector = if keys.is_some() { "key-tip" } else { "ui-tip" };
            let view = style_tooltip(
                Tooltip::element(move |_, cx| {
                    let c = crate::theme::chrome(cx);
                    div()
                        .debug_selector(move || selector.into())
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(label.clone())
                        .when_some(keys.as_ref(), |d, k| d.child(key_caps(k, key_platform(cx), &c)))
                }),
                cx,
            )
            .build(window, cx);
            // Over popups, as GPUI Kit's tooltips are.
            deferred(TooltipPositioner::new(bounds).child(view)).with_priority(200)
        });
        let (measure, hover, press) = (state.clone(), state.clone(), state);
        let selector = self.id.to_string();
        let mut wrapper = div()
            .debug_selector(move || selector)
            .flex()
            .flex_none()
            .child(self.trigger)
            .on_children_prepainted(move |b, _, cx| {
                if let Some(b) = b.first() {
                    measure.update(cx, |s, cx| {
                        if s.shown && s.bounds.size.width > px(0.0) && s.bounds != *b {
                            s.hide(cx);
                        }
                        s.bounds = *b;
                    });
                }
            })
            .id(self.id)
            .on_hover(move |hovered, _, cx| hover.update(cx, |s, cx| s.hover(*hovered, cx)))
            .capture_any_mouse_down(move |_, _, cx| {
                press.update(cx, |s, cx| {
                    s.pressed = true;
                    s.hide(cx);
                })
            })
            .children(tip);
        gpui_kit::Refineable::refine(wrapper.style(), &self.style);
        wrapper
    }
}

pub fn modal(
    id: &'static str,
    top: f32,
    dim: bool,
    on_cancel: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    panel: impl IntoElement,
) -> Div {
    let body = div().absolute().inset_0().flex().justify_center().items_start().child(panel);
    overlay(id, dim, on_cancel).child(
        Sheet { id, body }.with_animation((ElementId::from(id), "sheet"), crate::motion::popover(), move |d, t| {
            let offset = px(8.0 * (1.0 - t));
            d.top(px(top) - offset).bottom(offset).opacity(t)
        }),
    )
}

/// A dialog in the middle of the window, for one tall enough that hanging
/// it from the top would leave the window's lower part empty.
pub fn centred_modal(
    id: &'static str,
    on_cancel: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    panel: impl IntoElement,
) -> Div {
    let body = div().absolute().inset_0().py(px(40.0)).flex().justify_center().items_center().child(panel);
    overlay(id, true, on_cancel).child(
        Sheet { id, body }.with_animation((ElementId::from(id), "sheet"), crate::motion::popover(), |d, t| {
            let offset = px(10.0 * (1.0 - t));
            d.top(offset).bottom(-offset).opacity(t)
        }),
    )
}

#[derive(IntoElement)]
struct Sheet {
    id: &'static str,
    body: Div,
}

impl Styled for Sheet {
    fn style(&mut self) -> &mut StyleRefinement {
        self.body.style()
    }
}

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::from(self.id);
        let focus = window.use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        // A press beside the panel is the backdrop's. The sheet would take the
        // keyboard by it, where none of the dialog's shortcuts are heard.
        self.body.on_any_mouse_down(keep_focus_on_press).focus_trap((id, "sheet-keys"), &focus)
    }
}

fn overlay(
    id: &'static str,
    dim: bool,
    on_cancel: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let veil = gpui_kit::canvas(
        |_, _, _| {},
        |bounds, _, window, cx| {
            let tone = gpui_kit::component::ActiveTheme::theme(cx).overlay;
            window.paint_quad(gpui_kit::fill(bounds, tone));
        },
    );
    let backdrop = div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .when(dim, |d| {
            d.child(veil.absolute().inset_0().size_full().with_animation("dim", crate::motion::popover(), |v, t| {
                v.opacity(t)
            }))
        })
        .on_mouse_down(MouseButton::Left, on_cancel);
    div().absolute().inset_0().child(backdrop)
}

/// The widths a dialog comes in: a question or one field, a form, and a form
/// beside what comes of it.
pub const DIALOG_SMALL: f32 = 440.0;
pub const DIALOG: f32 = 560.0;
pub const DIALOG_WIDE: f32 = 900.0;

/// The ground, edge, corners and shadow of what stands over the page. On
/// e-paper the edge is ink and nothing casts a shadow.
pub fn lifted<E: Styled>(e: E, c: &Chrome) -> E {
    let e = e.bg(c.raised).text_color(c.fg).rounded(px(CONTROL_RADIUS));
    if c.eink {
        return e.border(px(1.5)).border_color(c.fg).shadow(Vec::new());
    }
    let shade = gpui_kit::black().opacity(if c.dark { 0.48 } else { 0.2 });
    let shadow = gpui_kit::BoxShadow::new(px(0.0), px(6.0), shade).blur_radius(px(22.0));
    e.border_1().border_color(c.border).shadow(vec![shadow])
}

/// A dialog's panel for a [`centred_modal`], as wide as it is given where the
/// window has the room and never taller than the window: a [`header`], a body
/// that scrolls ([`dialog_body`]) and a [`footer`].
pub fn dialog(id: &'static str, title: impl Into<SharedString>, width: f32, c: &Chrome) -> Stateful<Div> {
    let panel = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Dialog)
        .aria_label(title)
        .occlude()
        .w(px(width))
        .max_w(relative(0.94))
        .max_h_full()
        .flex()
        .flex_col()
        .ui_body()
        .cursor_default();
    lifted(panel, c)
}

/// What a dialog holds between its header and its footer. It scrolls rather
/// than push the footer's buttons off a short window.
pub fn dialog_body(id: &'static str) -> Stateful<Div> {
    div().id(id).flex_1().min_h_0().overflow_y_scroll().pt(px(14.0)).pb(px(18.0)).px(px(20.0)).flex().flex_col()
}

/// A list that scrolls inside a page that scrolls. The wheel moves the list as
/// far as it goes and only then the page. GPUI on its own moves both at once.
pub fn inner_scroll(list: impl IntoElement, scroll: &(impl ScrollbarHandle + Clone)) -> Div {
    div().relative().child(list).child(ScrollableMask::new(Axis::Vertical, scroll))
}

pub const FIELD_NAME_WIDTH: f32 = 128.0;

/// A field of a dialog: its name, then its control along the rest of the
/// line. A name too long for its column goes on to a second line.
pub fn field_row(name: impl Into<SharedString>, control: impl IntoElement, c: &Chrome) -> Div {
    let line = || div().min_h(scale::CONTROL).flex().items_center();
    let name = name.into();
    let name = line().flex_none().w(px(FIELD_NAME_WIDTH)).line_height(px(20.0)).text_color(c.muted).child(name);
    div().flex().items_start().gap(px(12.0)).ui_body().child(name).child(line().flex_1().min_w_0().child(control))
}

/// A [`field_row`] around a control that doesn't say its own name.
pub fn named_row(id: &'static str, name: String, control: impl IntoElement, c: &Chrome) -> Stateful<Div> {
    field_row(name.clone(), control, c)
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Group)
        .aria_label(name)
}

/// A passage as it will be written out, to read before it is: in the serif,
/// on the ground of a field.
pub fn sample(c: &Chrome, cx: &App) -> Div {
    div()
        .px(px(14.0))
        .py(px(12.0))
        .rounded(px(CONTROL_RADIUS - 1.0))
        .border_1()
        .border_color(c.border_faint)
        .bg(c.well)
        .ui_body()
        .line_height(px(28.0))
        .face(Typeface::Serif, cx)
}

/// What stands in the middle of a view that cannot show its document: what is
/// the matter in a heading, why, and the buttons that lead on from there.
pub fn standstill(
    id: &'static str,
    title: impl Into<SharedString>,
    why: impl IntoElement,
    ways: impl IntoIterator<Item = AnyElement>,
    c: &Chrome,
    cx: &App,
) -> Stateful<Div> {
    let title = title.into();
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Group)
        .aria_label(title.clone())
        .w(px(440.0))
        .max_w(relative(0.88))
        .flex()
        .flex_col()
        .gap_2()
        .ui_body()
        .child(heading(title, cx))
        .child(div().line_height(relative(1.7)).text_color(c.muted).child(why))
        .child(div().pt(px(6.0)).flex().flex_wrap().gap_2().children(ways))
}

pub fn readout(id: impl Into<ElementId>, text: impl Into<SharedString>, alert: bool) -> Stateful<Div> {
    let text = text.into();
    let d = div().id(id).aria_label(text.clone()).child(text);
    if alert { announce(d.role(Role::Alert), Live::Assertive) } else { d.role(Role::Status) }
}

pub fn announce(d: Stateful<Div>, live: Live) -> Stateful<Div> {
    d.a11y_synthetic_children(move |b| b.parent_node().set_live(live))
}

/// The serif's bold, for what is set at 18 px or more. Smaller things are told
/// apart by size, ink and space, never by weight, since bold thickens the
/// strokes of small kanji until they close up.
pub fn bold<E: Styled>(e: E, cx: &App) -> E {
    e.face(Typeface::SerifBold, cx)
}

pub fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    bold(div().ui_heading().line_height(px(28.0)), cx).child(text.into())
}

pub fn command_title(mut label: String) -> String {
    if label.ends_with('…') {
        label.pop();
    }
    label
}

pub fn header(c: &Chrome, title: String, close: impl IntoElement, cx: &App) -> Div {
    div()
        .flex_none()
        .pl(px(20.0))
        .pr(px(12.0))
        .py(px(12.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b_1()
        .border_color(c.border_faint)
        .child(heading(title, cx).min_w_0().truncate())
        .child(close)
}

/// The × in a dialog's title bar; give it the dialog's cancel action.
pub fn close_button(
    id: &'static str,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> KeyTip {
    bar_icon(id).on_click(on_click).icon_tip(IconName::Close, cx.lang().t("common.close"))
}

pub(crate) struct Form<'a, V: 'static> {
    pub title: String,
    pub focus: &'a FocusHandle,
    pub cancel_id: &'static str,
    pub accept: Button,
    pub confirm: fn(&mut V, &mut Window, &mut Context<V>),
    pub cancel: fn(&mut V, &mut Window, &mut Context<V>),
}

pub(crate) fn primary_button(id: &'static str, label: String) -> Button {
    button(id).debug_selector(move || id.into()).primary().named(label)
}

impl<V: 'static> Form<'_, V> {
    pub fn show(
        self,
        backdrop: &'static str,
        panel: Stateful<Div>,
        body: impl IntoElement,
        (summary, error): (String, bool),
        c: &Chrome,
        cx: &Context<V>,
    ) -> Div {
        let Self { title, focus, cancel_id, accept, confirm, cancel } = self;
        let close = close_button("form-close", cx, cx.listener(move |v, _, w, cx| cancel(v, w, cx)));
        let dismiss = button(cancel_id)
            .debug_selector(move || cancel_id.into())
            .named(cx.t("common.cancel"))
            .on_click(cx.listener(move |v, _, w, cx| cancel(v, w, cx)));
        let accept = accept.on_click(cx.listener(move |v, _, w, cx| confirm(v, w, cx)));
        let panel = panel
            .key_context(CHOOSER)
            .track_focus(focus)
            .on_action(confirm_unless_button_focused(focus, confirm, cx))
            .on_action(cx.listener(move |v, _: &ChooserCancel, w, cx| cancel(v, w, cx)))
            .on_action(cx.listener(move |v, _: &Escape, w, cx| cancel(v, w, cx)))
            .on_action(keep_enter_in_field)
            .child(header(c, title, close, cx))
            .child(body)
            .child(footer(c, summary, error, dismiss, accept));
        centred_modal(backdrop, cx.listener(move |v, _, w, cx| cancel(v, w, cx)), panel)
    }
}

pub fn footer(c: &Chrome, summary: String, error: bool, cancel: Button, confirm: Button) -> Div {
    let tone = if error { c.danger } else { c.muted };
    let said = (!summary.is_empty())
        .then(|| readout("summary", summary, error).line_height(px(20.0)).text_color(tone));
    footer_bar(c).child(div().flex_1().min_w_0().children(said)).child(cancel).child(confirm)
}

pub fn strip(c: &Chrome, x: f32, y: f32) -> Div {
    div().flex_none().flex().items_center().px(px(x)).py(px(y)).border_b_1().border_color(c.border).bg(c.bg)
}

/// The strip a dialog ends in. Its answers stand at its end, the one Enter
/// gives last.
pub fn footer_bar(c: &Chrome) -> Div {
    div()
        .flex_none()
        .pl(px(20.0))
        .pr(px(16.0))
        .py(px(11.0))
        .border_t_1()
        .border_color(c.border_faint)
        .flex()
        .items_center()
        .gap_2()
        .ui_body()
}

/// [`choices`] with a name for each segment, shown as its tooltip and
/// read out in place of its label.
pub fn page_named_choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, Option<String>, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    segmented(id, options, current, false, cx, on)
}

pub fn choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let options = options.into_iter().map(|(v, label, enabled)| (v, label, None, enabled));
    segmented(id, options, current, false, cx, on)
}

/// [`choices`] spanning the width it is given: for a
/// form whose fields all run to one edge, where a control as wide as its
/// labels would leave that edge ragged. Each segment is as wide as its
/// label and a share of the rest, so a long label is never cut short.
pub fn wide_choices<V: 'static, T: Clone + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let options = options.into_iter().map(|(v, label, enabled)| (v, label, None, enabled));
    segmented(id, options, current, true, cx, on)
}

fn segmented<V: 'static, T: Clone + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, Option<String>, bool)>,
    current: T,
    wide: bool,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let c = crate::theme::chrome(cx);
    let mut d = segment_track(&c)
        .id(SharedString::from(id.to_string()))
        .role(Role::RadioGroup)
        .flex_wrap()
        .when(wide, |d| d.w_full());
    let options: Vec<_> = options.into_iter().collect();
    let values: std::rc::Rc<[T]> = options.iter().map(|(value, ..)| value.clone()).collect();
    let live: std::rc::Rc<[bool]> = options.iter().map(|(.., enabled)| *enabled).collect();
    // Choices of one character each, as the emphasis marks are, in equal
    // cells, so the row reads as a set of like choices whatever each
    // glyph's own width.
    let cells = !wide && options.iter().all(|(_, label, ..)| label.chars().count() == 1);
    let mut prev_sel: Option<bool> = None;
    for (i, (v, label, name, enabled)) in options.into_iter().enumerate() {
        let on = on.clone();
        let sel = v == current;
        // A hairline between two unchosen segments, so short labels read as
        // separate choices rather than one run of text, in every track alike.
        if let Some(prev) = prev_sel {
            let shown = !prev && !sel;
            d = d.child(div().w(px(1.0)).h(px(14.0)).flex_none().when(shown, |d| d.bg(c.fg.opacity(0.14))));
        }
        prev_sel = Some(sel);
        let segment_id = format!("{id}-{i}");
        let b = button(SharedString::from(segment_id.clone())).debug_selector(move || segment_id);
        let b = b.when(wide, |b| b.flex_auto()).px(px(if wide { 8.0 } else { 12.0 })).min_w(px(34.0));
        let b = segment(b.when(cells, |b| b.px_0().w(px(36.0))), sel, cx);
        let btn = b
            .named(label)
            .when_some(name.clone(), |b, name| b.accessibility_label(name))
            .role(Role::RadioButton)
            .toggled(sel)
            .disabled(!enabled)
            .on_key_down(cx.listener({
                let (on, values, live) = (on.clone(), values.clone(), live.clone());
                move |this, key: &KeyDownEvent, window, cx| {
                    if let Some(to) = choice_beside(key, i, &live, window, cx) {
                        on(this, values[to].clone(), window, cx);
                    }
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| on(this, v.clone(), window, cx)));
        d = d.child(match name {
            Some(name) => btn.tip(name).into_any_element(),
            None => btn.into_any_element(),
        });
    }
    d
}

/// Which of a group of choices an arrow key goes to from the `at`th, as it does
/// among radio buttons: the next one or the one before, going round at the end.
/// It gets the keyboard, and the caller chooses it. `live` says of each whether
/// it can be chosen; those that can are to be tab stops one after another.
pub fn choice_beside(
    key: &KeyDownEvent,
    at: usize,
    live: &[bool],
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    let forward = match key.keystroke.key.as_str() {
        "right" | "down" => true,
        "left" | "up" => false,
        _ => return None,
    };
    if key.keystroke.modifiers.modified() {
        return None;
    }
    let to = crate::popup::step(Some(at), live, forward).filter(|to| *to != at)?;
    cx.stop_propagation();
    let stops = |between: std::ops::Range<usize>| live[between].iter().filter(|live| **live).count();
    if to > at {
        (0..stops(at + 1..to + 1)).for_each(|_| window.focus_next(cx));
    } else {
        (0..stops(to..at)).for_each(|_| window.focus_prev(cx));
    }
    Some(to)
}

pub fn common_value<I, T: PartialEq>(items: &[I], f: impl Fn(&I) -> T) -> Option<T> {
    let (first, rest) = items.split_first()?;
    let value = f(first);
    rest.iter().all(|it| f(it) == value).then_some(value)
}

pub(crate) enum ChoiceField {
    Label,
    Status,
    Custom(String),
}

impl ChoiceField {
    pub fn menu(
        &self,
        mut menu: PopupMenu,
        project: &Project,
        targets: &[ItemId],
        pick: impl Fn(MetaChange, &mut App) + Clone + 'static,
        cx: &App,
    ) -> PopupMenu {
        let m = project.manifest();
        let shared = common_value(targets, |id| {
            let item = project.item(id)?;
            match self {
                Self::Label => item.label.clone(),
                Self::Status => item.status.clone(),
                Self::Custom(field) => match item.custom_value(m.custom_field(field)?)? {
                    CustomValue::Choice(id) => Some(id),
                    _ => None,
                },
            }
        });
        let c = crate::theme::chrome(cx);
        let add = |menu: PopupMenu, id: Option<&str>, name: &str, color: Option<&str>| {
            let id = id.map(str::to_owned);
            let checked = shared.as_ref() == Some(&id);
            let change = match self {
                Self::Label => MetaChange::Label(id),
                Self::Status => MetaChange::Status(id),
                Self::Custom(f) => MetaChange::Custom { field: f.clone(), value: id.map(CustomValue::Choice) },
            };
            let dot = color.and_then(crate::theme::parse_hex).map(|ink| c.label(ink));
            let item = PopupMenuItem::new(name.to_owned()).dot(dot).checked(checked);
            let pick = pick.clone();
            menu.item(item.on_click(move |_, _, cx| pick(change.clone(), cx)))
        };
        menu = add(menu, None, &cx.t("meta.none"), None);
        match self {
            Self::Label => {
                for v in &m.labels {
                    menu = add(menu, Some(&v.id), &v.name, Some(&v.color));
                }
            }
            Self::Status => {
                for v in &m.statuses {
                    menu = add(menu, Some(&v.id), &v.name, None);
                }
            }
            Self::Custom(field) => {
                if let Some(CustomFieldKind::Choice(options)) = m.custom_field(field).map(|f| &f.kind) {
                    for v in options {
                        menu = add(menu, Some(&v.id), &v.name, v.color.as_deref());
                    }
                }
            }
        }
        menu
    }
}

pub(crate) fn label_status_menus(
    menu: PopupMenu,
    project: &Entity<ProjectModel>,
    targets: &[ItemId],
    pick: impl Fn(MetaChange, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let m = project.read(cx).project().manifest();
    let (label, status) = (m.label_title.clone(), m.status_title.clone());
    menu.submenu(label, window, cx, |menu, _, cx| {
        ChoiceField::Label.menu(menu, project.read(cx).project(), targets, pick.clone(), cx)
    })
    .submenu(status, window, cx, |menu, _, cx| {
        ChoiceField::Status.menu(menu, project.read(cx).project(), targets, pick, cx)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatePickerView {
    pub year: i32,
    pub month: Month,
    pub selected: Option<Day>,
    pub today: Day,
}

/// Compact Monday-first calendar panel shared by the Inspector and Outline date pickers.
pub fn date_picker_panel(
    id_prefix: impl Into<SharedString>,
    view: DatePickerView,
    lang: i18n::Lang,
    c: &Chrome,
    on_shift: impl Fn(i32, &mut Window, &mut App) + Clone + 'static,
    on_pick: impl Fn(Day, &mut Window, &mut App) + Clone + 'static,
    on_clear: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let DatePickerView { year, month, selected, today } = view;
    let prefix = id_prefix.into();
    let on_prev = on_shift.clone();
    let on_next = on_shift;
    let on_today = on_pick.clone();

    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_1()
        .child(
            button(SharedString::from(format!("{prefix}-prev")))
                .ghost()
                .on_click(move |_, window, cx| on_prev(-1, window, cx))
                .icon_tip(IconName::ChevronLeft, lang.t("date.prev_month")),
        )
        .child(
            div()
                .flex_1()
                .text_center()
                .ui_body()
                .child(lang.format_year_month(year, u8::from(month))),
        )
        .child(
            button(SharedString::from(format!("{prefix}-next")))
                .ghost()
                .on_click(move |_, window, cx| on_next(1, window, cx))
                .icon_tip(IconName::ChevronRight, lang.t("date.next_month")),
        );

    let mut weekdays = div().flex().items_center().gap_0p5();
    for w in Weekday::ALL {
        weekdays = weekdays.child(
            div().flex_1().text_center().ui_small().text_color(c.muted).child(lang.t(w.key())),
        );
    }

    let mut grid = div().flex().flex_col().gap_0p5();
    for week in month_grid(year, month) {
        let mut row = div().flex().items_center().gap_0p5();
        for cell in week {
            match cell {
                None => {
                    row = row.child(div().flex_1().h(px(24.0)));
                }
                Some(day) => {
                    let is_selected = selected == Some(day);
                    let is_today = day == today;
                    let on_pick = on_pick.clone();
                    let aria = lang.format_date(day.year(), u8::from(day.month()), day.day());
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("{prefix}-d-{}", day.day())))
                            .role(Role::Button)
                            .aria_label(aria)
                            .aria_selected(is_selected)
                            .flex_1()
                            .h(px(24.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .ui_small()
                            .cursor_pointer()
                            .when(is_selected, |d| d.bg(c.primary).text_color(c.on_primary))
                            .when(!is_selected, |d| d.text_color(c.fg).hover(|d| d.bg(c.hover)))
                            .when(is_today && !is_selected, |d| d.border_1().border_color(c.accent))
                            .on_click(move |_, window, cx| on_pick(day, window, cx))
                            .child(day.day().to_string()),
                    );
                }
            }
        }
        grid = grid.child(row);
    }

    let footer = div()
        .pt_1()
        .border_t_1()
        .border_color(c.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_1()
        .child(
            button(SharedString::from(format!("{prefix}-today")))
                .ghost()
                .named(lang.t("date.today"))
                .on_click(move |_, window, cx| on_today(today, window, cx)),
        )
        .child(
            button(SharedString::from(format!("{prefix}-clear")))
                .ghost()
                .named(lang.t("date.clear"))
                .on_click(move |_, window, cx| on_clear(window, cx)),
        );

    div()
        .id(SharedString::from(format!("{prefix}-panel")))
        .role(Role::Group)
        .aria_label(lang.t("date.pick"))
        .rounded(px(4.0))
        .bg(c.raised)
        .border_1()
        .border_color(c.border)
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(header)
        .child(weekdays)
        .child(grid)
        .child(footer)
}

pub(crate) fn ask_paths<V: 'static>(
    options: PathPromptOptions,
    window: &mut Window,
    cx: &mut Context<V>,
    then: impl FnOnce(&mut V, Vec<PathBuf>, &mut Window, &mut Context<V>) + 'static,
) {
    let rx = cx.prompt_for_paths(options);
    cx.spawn_in(window, async move |view, cx| {
        if let Some(paths) = file_choice(rx.await, cx) {
            let _ = view.update_in(cx, |view, window, cx| then(view, paths, window, cx));
        }
    })
    .detach();
}

pub(crate) fn ask_path<V: 'static>(
    options: PathPromptOptions,
    window: &mut Window,
    cx: &mut Context<V>,
    then: impl FnOnce(&mut V, PathBuf, &mut Window, &mut Context<V>) + 'static,
) {
    ask_paths(options, window, cx, move |view, paths, window, cx| {
        if let Some(path) = paths.into_iter().next() {
            then(view, path, window, cx);
        }
    });
}

pub(crate) fn file_choice<T>(
    answer: Result<gpui_kit::Result<Option<T>>, impl std::fmt::Display>,
    cx: &mut gpui_kit::AsyncWindowContext,
) -> Option<T> {
    match answer {
        Ok(Ok(selection)) => return selection,
        Ok(Err(e)) => tracing::warn!(error = %e, "file chooser failed"),
        Err(e) => tracing::warn!(error = %e, "file chooser disconnected"),
    }
    let _ = cx.update(|window, cx| {
        let msg = cx.t("dialog.failed");
        let detail = cfg!(target_os = "linux").then(|| cx.t("dialog.portal"));
        let ok = PromptButton::ok(cx.t("common.ok"));
        drop(window.prompt(PromptLevel::Warning, &msg, detail.as_deref(), &[ok], cx));
    });
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    Destroy,
    Proceed,
}

pub fn confirm(
    kind: Confirm,
    msg: &str,
    detail: Option<&str>,
    confirm_label_key: &str,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let lang = cx.lang();
    let answers = [PromptButton::ok(lang.t(confirm_label_key)), PromptButton::cancel(lang.t("common.cancel"))];
    let level = match kind {
        Confirm::Destroy => PromptLevel::Critical,
        Confirm::Proceed => PromptLevel::Warning,
    };
    let rx = window.prompt(level, msg, detail, &answers, cx);
    async move { rx.await == Ok(0) }
}

pub(crate) fn once_confirmed<V: 'static>(
    answer: impl Future<Output = bool> + 'static,
    cx: &mut Context<V>,
    then: impl FnOnce(&mut V, &mut Context<V>) + 'static,
) {
    cx.spawn(async move |this, cx| {
        if answer.await {
            let _ = this.update(cx, then);
        }
    })
    .detach();
}

pub(crate) struct TitleEdit {
    pub item: ItemId,
    pub input: Entity<InputState>,
    original: String,
    _sub: Subscription,
}

impl TitleEdit {
    pub fn new<V: 'static>(
        item: ItemId,
        original: String,
        window: &mut Window,
        cx: &mut Context<V>,
        on_input: impl FnMut(&mut V, &Entity<InputState>, &InputEvent, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let hint = cx.t("item.untitled");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(original.clone()));
        let sub = cx.subscribe_in(&input, window, on_input);
        focus_all(&input, window, cx);
        Self { item, input, original, _sub: sub }
    }

    pub fn commit(&self, project: &Entity<ProjectModel>, cx: &mut App) -> Result<(), StoreError> {
        let raw = self.input.read(cx).value();
        let name = raw.trim();
        if raw.as_ref() == self.original || name == self.original {
            return Ok(());
        }
        let latest = project.read(cx).project().item(&self.item).ok_or(StoreError::NoSuchItem)?;
        if latest.title == name {
            return Ok(());
        }
        if latest.title != self.original {
            return Err(StoreError::Changed);
        }
        project.update(cx, |p, cx| p.command(cx, |s| s.rename(&self.item, name)))
    }
}

pub(crate) fn focus_all(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |s, cx| {
        s.focus(window, cx);
        s.select_all(window, cx);
    });
}

pub fn placeholder<V: 'static, M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Subscription {
    let lang = cx.lang();
    input.update(cx, |i, cx| i.set_placeholder(lang.t(key), window, cx));
    let input = input.clone();
    let mut shown = lang;
    cx.observe_global_in::<EditorConfig>(window, move |_, window, cx| {
        let lang = cx.lang();
        if lang != shown {
            shown = lang;
            input.update(cx, |i, cx| i.set_placeholder(lang.t(key), window, cx));
        }
    })
}

/// The status at `rank` of `count` by name, led by its [`status_mark`]
/// `glyph` square, as a label is by its dot: no box around it, so a run of
/// them reads as a column of words and not as a row of buttons. The name of
/// a status in hand or done is set in the text's colour and not started in
/// the muted one, so the glyph carries the stage and the word stays readable.
pub fn status_pill(c: &Chrome, name: impl Into<SharedString>, rank: usize, count: usize, glyph: Pixels) -> Div {
    let untouched = rank == 0 && count > 1;
    div()
        .flex()
        .items_center()
        .gap_1()
        .ui_small()
        .text_color(if untouched { c.muted } else { c.fg })
        .when(count > 1, |d| d.child(status_mark(c, rank, count, glyph)))
        .child(name.into())
}

/// How far along a status is, drawn in a thin line of the muted ink: a dashed
/// ring before it starts, a ring whose pie fills by the stage's share of the
/// way while it is in hand, and a ring with a tick when done.
pub fn status_mark(c: &Chrome, rank: usize, count: usize, size: Pixels) -> impl IntoElement + use<> {
    let ink = c.muted;
    let last = count.saturating_sub(1).max(1);
    let share = rank.min(last) as f32 / last as f32;
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            use gpui_kit::{PathBuilder, point};
            let s = bounds.size.width.min(bounds.size.height).as_f32();
            let (cx, cy) = (bounds.center().x.as_f32(), bounds.center().y.as_f32());
            let w = (s / 16.0).max(1.0);
            let r = s / 2.0 - w / 2.0;
            let at = |x: f32, y: f32| point(px(x), px(y));
            let mut ring = PathBuilder::stroke(px(w));
            if share <= 0.0 {
                let round = std::f32::consts::TAU * r;
                ring = ring.dash_array(&[px(round / 16.0), px(round / 16.0)]);
            }
            ring.move_to(at(cx + r, cy));
            ring.arc_to(at(r, r), px(0.0), false, true, at(cx - r, cy));
            ring.arc_to(at(r, r), px(0.0), false, true, at(cx + r, cy));
            ring.close();
            if let Ok(path) = ring.build() {
                window.paint_path(path, ink);
            }
            if share >= 1.0 {
                let mut tick = PathBuilder::stroke(px(w * 1.2));
                tick.move_to(at(cx - s * 0.2, cy + s * 0.02));
                tick.line_to(at(cx - s * 0.05, cy + s * 0.16));
                tick.line_to(at(cx + s * 0.21, cy - s * 0.14));
                if let Ok(path) = tick.build() {
                    window.paint_path(path, ink);
                }
            } else if share > 0.0 {
                let ri = r * 0.62;
                let a = share * std::f32::consts::TAU;
                let mut pie = PathBuilder::fill();
                pie.move_to(at(cx, cy));
                pie.line_to(at(cx, cy - ri));
                pie.arc_to(at(ri, ri), px(0.0), share > 0.5, true, at(cx + ri * a.sin(), cy - ri * a.cos()));
                pie.close();
                if let Ok(path) = pie.build() {
                    window.paint_path(path, ink);
                }
            }
        },
    )
    .size(size)
    .flex_none()
}

pub fn blend_hsla(from: Hsla, to: Hsla, t: f32) -> Hsla {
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

pub fn icon_run() -> Div {
    div().flex_none().flex().items_center().gap(px(4.0))
}

/// The short upright hairline that parts neighbouring groups of controls in
/// a bar, so two groups never read as one.
pub fn group_rule(c: &Chrome) -> Div {
    div().flex_none().w(px(1.0)).h(px(16.0)).bg(c.border)
}

/// A keyword's colour chip: a small rounded square, where a label's colour is
/// a round dot or a card's stripe, so the two never read as one code.
pub fn keyword_mark(color: Hsla, size: Pixels) -> Div {
    div().size(size).flex_none().rounded(size * 0.25).bg(color)
}

pub fn target_tone(status: TargetStatus, c: &Chrome) -> Hsla {
    match status {
        TargetStatus::Over { .. } => c.warning,
        TargetStatus::Met { .. } => c.accent_text,
        TargetStatus::Progress { .. } => c.muted,
    }
}

pub fn target_bar(status: TargetStatus, width: Option<f32>, height: f32, c: &Chrome) -> Div {
    let (fill_ratio, fill_color) = match status {
        TargetStatus::Progress { ratio: r, .. } => {
            // The neutral ink at the start, which already shows against the
            // track, coming to the accent as it nears the target, so
            // a board of fresh drafts isn't a row of coloured bars.
            (r, blend_hsla(c.muted, c.accent, r * r))
        }
        TargetStatus::Met { .. } => (1.0, c.accent),
        TargetStatus::Over { .. } => (1.0, c.warning),
    };
    // A shade stronger on the dark browns, where the same share sinks in.
    let track = div().h(px(height)).rounded_full().bg(c.fg.opacity(if c.dark { 0.26 } else { 0.2 })).overflow_hidden();
    let track = match width {
        Some(w) => track.w(px(w)).flex_none(),
        None => track.w_full(),
    };
    let fill = div().h_full().rounded_full().bg(fill_color);
    // Any start shows as a round dot, not a sliver too thin to see, as the
    // figure beside it says 1% at least (TargetStatus::progress), and no
    // wider, so a start never passes for a tenth.
    let fill = if fill_ratio >= 1.0 {
        fill.w_full()
    } else if fill_ratio > 0.0 {
        fill.w(relative(fill_ratio)).min_w(px(height))
    } else {
        fill.w(px(0.0))
    };
    track.child(fill)
}

/// A custom field's value as typed in its input: `Some(None)` when the input
/// is blank and `None` when it does not parse. Text keeps what was typed;
/// a number or a date is read trimmed.
pub fn parse_custom_input(t: CustomFieldType, raw: &str) -> Option<Option<CustomValue>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(None);
    }
    match t {
        CustomFieldType::Text => Some(Some(CustomValue::Text(raw.to_string()))),
        CustomFieldType::Number => CustomNumber::parse(trimmed).map(|n| Some(CustomValue::Number(n))),
        CustomFieldType::Date => ruqoku_core::timestamp::parse_day(trimmed).map(|d| Some(CustomValue::Date(d))),
        CustomFieldType::Checkbox | CustomFieldType::Choice => None,
    }
}

pub(crate) fn toggle<T: PartialEq + Clone>(selection: &mut Vec<T>, id: &T) {
    if let Some(i) = selection.iter().position(|selected| selected == id) {
        selection.remove(i);
    } else {
        selection.push(id.clone());
    }
}

pub fn line_spacing(value: f32) -> String {
    let mut label = format!("{value:.2}");
    if label.ends_with('0') {
        label.pop();
    }
    label
}

/// Parses a non-negative integer from user input, accepting ASCII or full-width digits
/// and ignoring commas and spaces.
pub fn parse_count(s: &str) -> Option<usize> {
    let mut digits = String::new();
    for ch in s.trim().chars() {
        match ch {
            '0'..='9' => digits.push(ch),
            '０'..='９' => digits.push(char::from(b'0' + (ch as u32 - '０' as u32) as u8)),
            ',' | '，' | '、' | '_' | ' ' | '\u{3000}' => {}
            _ => return None,
        }
    }
    // Project files store counts as signed TOML integers.
    digits.parse::<i64>().ok()?.try_into().ok()
}

pub fn typed_count(s: &str) -> Option<usize> {
    if s.trim().is_empty() { Some(0) } else { parse_count(s) }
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

/// How large the seal's place is on a toolbar: even, as [`scale::CONTROL`] and
/// [`TOOLBAR`] are, so that there is as much room on every side of it.
pub const BAR_SEAL: f32 = 28.0;

/// Ruqoku's seal, 刻 cut in vermilion, in a place `size` px square with the
/// margin a pressed seal has.
pub fn seal(size: f32, c: &Chrome) -> Div {
    let side = size - 2.0 * (size * 0.031).round();
    let mark = side - 2.0 * (side * 0.094).round();
    div().size(px(size)).flex_none().flex().items_center().justify_center().child(
        div()
            .size(px(side))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(side * 0.142))
            .bg(c.seal)
            .child(gpui_kit::svg().path(crate::app::SEAL_MARK).size(px(mark)).text_color(c.seal_ink)),
    )
}

type Switched = std::rc::Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    name: SharedString,
    on: bool,
    disabled: bool,
    switched: Option<Switched>,
}

/// A pill with a knob, which fills when it is on. It has no words of its own,
/// so `name` is what assistive technology reads. Who draws it keeps the value.
pub fn switch(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool) -> Switch {
    Switch { id: id.into(), name: name.into(), on, disabled: false, switched: None }
}

impl Switch {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Takes the value asked for, by a click, Space or Enter.
    pub fn on_click(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.switched = Some(std::rc::Rc::new(f));
        self
    }
}

/// The ground of a [`switch`] and its knob.
pub fn switch_inks(on: bool, c: &Chrome) -> (Hsla, Hsla) {
    match (on, c.dark) {
        (true, true) => (c.primary, c.on_primary),
        (true, false) => (c.primary, gpui_kit::white()),
        (false, true) => (c.fg.opacity(0.22), gpui_kit::white()),
        (false, false) => (c.track, gpui_kit::white()),
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::component::ActiveTheme;
        let c = crate::theme::chrome(cx);
        let (ground, knob) = switch_inks(self.on, &c);
        let travel = cx.theme().motion_tokens().spring_move;
        let along = if self.on { px(18.0) } else { px(2.0) };
        let left = gpui_kit::base::spring((self.id.clone(), "knob"), along, travel, window, cx);
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let edge = if c.eink && !self.on { 1.0 } else { 0.0 };
        let shade = gpui_kit::black().opacity(0.25);
        let under = gpui_kit::BoxShadow::new(px(0.0), px(1.0), shade).blur_radius(px(2.0));
        gpui_kit::base::Switch::new(self.id)
            .accessibility_label(self.name)
            .checked(self.on)
            .disabled(self.disabled)
            .when_some(self.switched, |s, f| s.on_change(move |on, _, window, cx| f(&on, window, cx)))
            .track_focus(&focus)
            .relative()
            .flex_none()
            .w(px(38.0))
            .h(px(22.0))
            .rounded(px(11.0))
            .bg(ground)
            .border(px(edge))
            .border_color(c.fg)
            .when(self.disabled, |s| s.opacity(0.5))
            .when(!self.disabled, |s| s.cursor_pointer())
            .child(
                div()
                    .absolute()
                    .left(left - px(edge))
                    .top(px(2.0 - edge))
                    .size(px(18.0))
                    .rounded_full()
                    .bg(knob)
                    .border(px(edge))
                    .border_color(c.fg)
                    .when(!c.eink, |d| d.shadow(vec![under])),
            )
            .when(focused, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset(px(-4.0 - edge))
                        .rounded(px(15.0))
                        .border_2()
                        .border_color(c.accent_text),
                )
            })
    }
}

/// The corner of a [`segment_track`], and of a control set beside one.
pub const CONTROL_RADIUS: f32 = 4.0;

/// A bar's tool: a ghost button as tall as the controls beside it, so every
/// hover in a bar is one size, its label at the interface's text size.
pub fn tool(id: impl Into<ElementId>) -> Button {
    button(id).ghost()
}

/// A bar's icon button: its icon at the size an icon takes alone, in a
/// square as tall as the bar's other controls.
pub fn bar_icon(id: impl Into<ElementId>) -> Button {
    button(id).ghost().w(scale::CONTROL).px_0()
}

pub fn chip(button: Button, on: bool, cx: &App) -> Div {
    let c = crate::theme::chrome(cx);
    let (fill, hover, ink) = match (on, c.eink) {
        (true, false) => (c.selected, c.selected_hover, c.selected_ink),
        (true, true) => (c.hover, c.hover, c.fg),
        (false, _) => (c.selected.opacity(0.0), c.hover, c.muted),
    };
    let edge = match (on, c.eink) {
        (true, true) => Some(c.fg),
        (true, false) => None,
        (false, _) => Some(c.border),
    };
    let look = ButtonCustomVariant::new(cx)
        .color(fill)
        .foreground(ink)
        .hover(hover)
        .hover_foreground(if on { ink } else { c.fg })
        .active(if on { fill } else { c.hover });
    let button = button.custom(look).h(px(if edge.is_some() { 23.0 } else { 25.0 })).selected(on).toggled(on);
    div().rounded(px(CONTROL_RADIUS)).when_some(edge, |d, edge| d.border_1().border_color(edge)).child(button)
}

/// An icon button inside a row or a field, where a whole control would push
/// the lines apart.
pub fn mini_icon(id: impl Into<ElementId>) -> Button {
    button(id).ghost().with_size(px(20.0)).size(scale::MINI).px_0()
}

/// A ghost button that stays pressed while `on`, its icon then in the ink of
/// that ground. The button's own ink would be lost on it on e-paper.
pub fn pressed(b: Button, on: bool, cx: &App) -> Button {
    let b = b.selected(on).toggled(on);
    if on { b.text_color(crate::theme::chrome(cx).selected_ink) } else { b }
}

pub trait HoverPill {
    /// A word that acts as a button, given a fill under the pointer that
    /// reaches past it on both sides without moving it. Its ink coming up
    /// to the text's alone hardly shows on the dark browns, where the muted
    /// ink is already light.
    fn hover_pill(self, c: &Chrome) -> Self;
}

impl<E: Styled + InteractiveElement> HoverPill for E {
    fn hover_pill(self, c: &Chrome) -> Self {
        let (fill, ink) = (c.hover, c.fg);
        self.px_1().mx(px(-4.0)).rounded(px(4.0)).hover(move |d| d.bg(fill).text_color(ink))
    }
}

pub fn segment_track(c: &Chrome) -> Div {
    let track = div().flex().items_center().gap(px(1.0)).rounded(px(CONTROL_RADIUS));
    if c.eink { track.p(px(1.0)).border_1().border_color(c.border) } else { track.p(px(2.0)).bg(c.track) }
}

pub fn count_badge(n: usize, c: &Chrome) -> Div {
    div()
        .flex_none()
        .flex()
        .justify_center()
        .min_w(px(21.))
        .px_1p5()
        .rounded(px(4.))
        .ui_count()
        .map(|d| if c.eink { d.border_1().border_color(c.border) } else { d.bg(c.track) })
        .text_color(c.muted)
        .child(ruqoku_core::i18n::format_int(n))
}

/// The strip a side panel starts with, over the ink line the page's own top
/// line runs into: its name, then its tools.
pub fn panel_head(c: &Chrome) -> Div {
    div()
        .flex_none()
        .h(px(PANEL_HEAD))
        .mx(px(14.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b(px(1.5))
        .border_color(c.edge)
}

pub fn panel_name(text: impl Into<SharedString>, cx: &App) -> Div {
    bold(div().ui_panel().min_w_0().truncate(), cx).px_1().child(text.into())
}

/// One tab of a side panel: a word over the panel's ink line, and a bar of the
/// accent on the line under the open one.
pub fn panel_tab(b: Button, chosen: bool, cx: &App) -> Div {
    let c = crate::theme::chrome(cx);
    let clear = c.accent.opacity(0.0);
    let ink = if chosen { c.fg } else { c.muted };
    let b = b
        .custom(
            ButtonCustomVariant::new(cx)
                .color(clear)
                .foreground(ink)
                .hover_foreground(c.fg)
                .hover(clear)
                .active(clear),
        )
        .selected(chosen)
        .px_0()
        .size_full();
    div()
        .relative()
        .h_full()
        .flex_grow(1.0)
        .flex()
        .items_center()
        .justify_center()
        .child(b)
        .when(chosen, |d| {
            d.child(div().absolute().left(px(4.0)).right(px(4.0)).bottom(px(-3.0)).h(px(4.0)).bg(c.accent))
        })
}

/// Styles `b` as one segment of a segmented control: on the track, and on a
/// thumb of its own when chosen.
pub fn segment(b: Button, chosen: bool, cx: &App) -> Button {
    let c = crate::theme::chrome(cx);
    let clear = c.track.opacity(0.0);
    let (thumb, ink) = if c.eink { (c.selected, c.selected_ink) } else { (c.thumb, c.fg) };
    b.custom(
        ButtonCustomVariant::new(cx)
            .color(if chosen { thumb } else { clear })
            .foreground(if chosen { ink } else { c.muted })
            .hover_foreground(if chosen { ink } else { c.fg })
            .hover(if chosen { thumb } else { c.hover })
            .active(thumb),
    )
    .h(scale::SEGMENT)
    .rounded(px(CONTROL_RADIUS - 1.0))
    .selected(chosen)
}

/// The two ranges of the one search: the text shown, and the project. The
/// bar over the text and the search panel both start with it.
pub fn search_scope(
    id: &'static str,
    project: bool,
    cx: &App,
    choose: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Div {
    let c = crate::theme::chrome(cx);
    let choose = std::rc::Rc::new(choose);
    let part = |key: &'static str, whole: bool| {
        let choose = choose.clone();
        let selector = format!("{id}-{}", if whole { "project" } else { "text" });
        segment(button(SharedString::from(selector.clone())).debug_selector(move || selector.clone()), project == whole, cx)
            .flex_1()
            .named(cx.t(key))
            .on_click(move |_, window, cx| choose(whole, window, cx))
    };
    segment_track(&c).child(part("search.scope_text", false)).child(part("search.scope_project", true))
}

/// A value picker drawn as a field: an optional colour dot and the value at
/// the start, a caret at the end, so it reads as editable beside the inputs.
pub fn field_select(id: impl Into<ElementId>, text: impl Into<SharedString>, dot: Option<Hsla>, cx: &App) -> Button {
    let c = crate::theme::chrome(cx);
    let text = text.into();
    let shown = div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .text_color(c.fg)
        .when_some(dot, |d, color| d.child(div().size(px(8.0)).flex_none().rounded_full().bg(c.label(color))))
        .child(div().min_w_0().truncate().ui_body().child(text.clone()));
    let t = gpui_kit::component::ActiveTheme::theme(cx);
    button(id)
        .ghost()
        .w_full()
        .dropdown_caret(true)
        .accessibility_label(text)
        // The fill and edge of the text inputs beside it, so one form has
        // one kind of field.
        .bg(t.input_background())
        .border_1()
        .border_color(t.input)
        .child(shown)
}

/// One of several choices as a field that opens a menu, for options too
/// long to sit side by side as segments.
pub fn menu_choice<V: 'static, T: Clone + PartialEq + 'static>(
    id: &str,
    options: Vec<(T, String)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> gpui_kit::AnyElement {
    let text = options.iter().find(|(v, _)| *v == current).map(|(_, l)| l.clone()).unwrap_or_default();
    labelled_choice(id, options, (current, text), cx, on)
}

pub fn labelled_choice<V: 'static, T: Clone + PartialEq + 'static>(
    id: &str,
    options: Vec<(T, String)>,
    (current, text): (T, String),
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> gpui_kit::AnyElement {
    let weak = cx.entity().downgrade();
    let field = field_select(SharedString::from(id.to_string()), text, None, cx).dropdown_menu(move |mut menu, _, _| {
        for (v, label) in &options {
            let (w, on, v) = (weak.clone(), on.clone(), v.clone());
            menu = menu.item(PopupMenuItem::new(label.clone()).checked(v == current).on_click(move |_, window, cx| {
                let _ = w.update(cx, |this, cx| on(this, v.clone(), window, cx));
            }));
        }
        menu
    });
    // The kit puts the button into a box only as wide as its words.
    div().w_full().min_w_0().child(field).into_any_element()
}

/// The heading over a group of fields: in a side panel, a dialog or the
/// settings. It leads by its size alone.
pub fn section_label(text: impl Into<SharedString>, c: &Chrome) -> Div {
    div().ui_list().text_color(c.fg).child(text.into())
}

#[cfg(test)]
mod tests {
    use super::{capitals_shift, line_spacing, parse_count};

    #[test]
    fn spacing_keeps_half_steps() {
        assert_eq!(line_spacing(2.15), "2.15");
        assert_eq!(line_spacing(2.2), "2.2");
        assert_eq!(line_spacing(2.0), "2.0");
    }

    #[test]
    fn counts_accept_japanese_grouping_and_fit_the_project_file() {
        for input in ["１０，０００", "１０、０００", "10,000"] {
            assert_eq!(parse_count(input), Some(10000));
        }
        for input in ["9999999999999999999", "18446744073709551616", "", "-1"] {
            assert_eq!(parse_count(input), None);
        }
    }

    #[test]
    fn a_caps_name_has_as_many_rows_over_its_capitals_as_under_them() {
        // Ascent, descent and capital height per em: Adwaita Sans and Inter,
        // Segoe UI, Noto Sans, SF Pro.
        let fonts = [(0.969, 0.241, 0.728), (1.079, 0.251, 0.700), (1.069, 0.293, 0.714), (0.952, 0.241, 0.705)];
        let round = |v: f32| (v - 0.5).ceil();
        for (ascent, descent, cap) in fonts {
            for size in [13.0, 14.0, 15.0, 16.0] {
                for inner in [15.0f32, 16.0, 17.0, 19.0] {
                    for scale in [1.0, 1.5, 2.0] {
                        if (inner * scale).fract() != 0.0 {
                            continue;
                        }
                        let (a, d, c) = (ascent * size, descent * size, cap * size);
                        let shift = capitals_shift(inner, c, a, d, scale);
                        let baseline = round(((inner - a - d) / 2.0 + a + shift) * scale);
                        let over = baseline - (c * scale).ceil();
                        let under = inner * scale - baseline;
                        assert!(
                            under - over == 0.0 || under - over == 1.0,
                            "{over} over and {under} under at {size} px in {inner} at {scale}x"
                        );
                        assert_eq!((shift * scale).fract(), 0.0, "moved by whole device pixels");
                    }
                }
            }
        }
    }
}
