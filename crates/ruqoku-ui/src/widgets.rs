use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::accesskit::Live;
use gpui_kit::{
    AnimationExt, AnyElement, App, Bounds, ClickEvent, Context, Div, ElementId, Entity, FontWeight, Global, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, PromptButton, PromptLevel,
    Render, RenderOnce, Rgba, Role, SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled,
    Subscription, Task, WeakEntity, Window, deferred, div, prelude::*, px, relative,
};

use std::time::Instant;

use gpui_kit::base::{TooltipDefaults, TooltipPositioner};
use gpui_kit::component::tooltip::Tooltip;
use ruqoku_core::i18n;
use ruqoku_core::keymap::{Keys, Platform};
use ruqoku_core::project::{CustomFieldType, CustomNumber, CustomValue, Item, ItemKind, MetaChange, Project, RootRole};
use ruqoku_core::targets::{TargetStatus, Weekday};
pub use ruqoku_core::timestamp::{Day, Month, month_grid, shift_month};
use ruqoku_editor::keymap::ActiveKeymap;
use ruqoku_editor::{EditorConfig, Translate};

use crate::scale::{self, TypeScale};
use crate::theme::Chrome;

/// A button, its label set on a line that centres in it. GPUI Kit sets a
/// label on a line 1.25 times its size, 17.5 px at the body size: in a
/// control's 22 px inside its border that line starts at 3.5 px, the layout
/// rounds it to 4 and the text is drawn on the unrounded line, so every
/// label sat a pixel low. On an even line it starts on a whole pixel and
/// the em box, Japanese and Latin alike, centres in any even control.
/// Make every button here; a test in `tests/type_scale.rs` holds the
/// chrome to it.
pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).line_height(px(18.0))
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

pub fn tooltip_element<E, F>(builder: F, cx: &App) -> Tooltip
where
    E: IntoElement,
    F: Fn(&mut Window, &mut App) -> E + 'static,
{
    style_tooltip(Tooltip::element(builder), cx)
}

fn style_tooltip(tip: Tooltip, cx: &App) -> Tooltip {
    tip.font(crate::app::interface_font(cx)).py(px(3.0)).line_height(px(20.0))
}

/// Wraps any trigger element in a styled tooltip drawn by [`tooltip_element`].
pub fn tip(id: impl Into<ElementId>, trigger: impl IntoElement, label: impl Into<SharedString>) -> KeyTip {
    let id = id.into();
    KeyTip {
        id: ElementId::Name(format!("{id}-tip").into()),
        trigger: trigger.into_any_element(),
        label: label.into(),
        keys: None,
        platform: Platform::Other,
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
        self.icon(icon.into()).accessibility_label(tip.clone()).tip(tip)
    }

    fn tip(mut self, tip: impl Into<SharedString>) -> KeyTip {
        let label = tip.into();
        let id = self.interactivity().element_id.clone().unwrap_or_else(|| ElementId::Name(label.clone()));
        KeyTip {
            id: ElementId::Name(format!("{id}-tip").into()),
            trigger: self.into_any_element(),
            label,
            keys: None,
            platform: Platform::Other,
            style: StyleRefinement::default(),
        }
    }

    fn icon_key_tip(self, icon: impl Into<Icon>, label: impl Into<SharedString>, cmd_id: &str, cx: &App) -> KeyTip {
        let label = label.into();
        let name = match shortcut_label(cx, cmd_id) {
            Some(keys) => format!("{label} ({keys})").into(),
            None => label.clone(),
        };
        self.icon(icon.into()).accessibility_label(name).key_tip(label, cmd_id, cx)
    }

    fn key_tip(mut self, label: impl Into<SharedString>, cmd_id: &str, cx: &App) -> KeyTip {
        let label = label.into();
        let id = self.interactivity().element_id.clone().unwrap_or_else(|| ElementId::Name(label.clone()));
        KeyTip {
            id: ElementId::Name(format!("{id}-tip").into()),
            trigger: self.into_any_element(),
            label,
            keys: shortcut(cx, cmd_id),
            platform: key_platform(cx),
            style: StyleRefinement::default(),
        }
    }
}

/// The height of a band that ends in a hairline: the title bar and the
/// headers along the top of the sidebars and the inspector. Odd, so the
/// space inside the hairline is even and the band's middle falls on a whole
/// pixel. On a half pixel, icons snap up and a line's baseline snaps down,
/// and text sits a pixel under the icons beside it.
pub const BAND: f32 = 35.0;

/// The height of a pane's toolbar under its header, odd as [`BAND`] is.
pub const SLIM_BAND: f32 = 29.0;

/// The height of the status bar above its hairline, odd as [`BAND`] is.
pub const FOOTER_BAND: f32 = 27.0;

/// How far each level of a hierarchy steps in, in the tree and the outline
/// alike, so an item sits as deep in one as in the other.
pub const INDENT: f32 = 14.0;

/// The common row height for the tree, collections, search results and palette.
pub const LIST_ROW: f32 = 28.0;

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

pub(crate) fn item_icon(p: &Project, item: &Item, expanded: bool) -> Glyph {
    if let Some(name) = item.icon.as_deref()
        && let Some((_, icon, _)) = ITEM_ICONS.iter().find(|(key, _, _)| *key == name)
    {
        return *icon;
    }
    let m = p.manifest();
    match item.kind {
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
    }
}

pub(crate) fn item_label_color(p: &Project, item: &Item) -> Option<Hsla> {
    let label = p.manifest().label(item.label.as_deref()?)?;
    crate::theme::parse_hex(&label.color)
}

/// The same label ink in the tree and the pane header. Thin strokes need
/// a lighter shade on dark surfaces; a whole row's tint does not.
pub(crate) fn item_icon_color(p: &Project, item: &Item, c: &Chrome) -> Option<Hsla> {
    let color = item_label_color(p, item)?;
    Some(if c.dark { blend_hsla(color, c.fg, 0.3) } else { color })
}

/// The first live keyboard shortcut bound to `cmd_id`, if any.
pub fn shortcut(cx: &App, cmd_id: &str) -> Option<Keys> {
    let keymap = cx.try_global::<ActiveKeymap>()?.keymap();
    keymap.bindings_for(cmd_id).next().map(|b| b.keys.clone())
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
        for cap in stroke.caps(platform) {
            let selector = format!("key-cap-{cap}");
            row = row.child(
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
                    .ui_key()
                    .text_color(c.fg)
                    .child(CapName { name: cap.into(), inner: height - 3.0 }),
            );
        }
    }
    row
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
/// `cmd_id` as key caps at its end. The label is accessible
/// text, which names the item for assistive technology.
pub fn menu_item(label: String, cmd_id: &str, cx: &App) -> PopupMenuItem {
    let Some(keys) = shortcut(cx, cmd_id) else {
        return PopupMenuItem::new(label);
    };
    let platform = key_platform(cx);
    PopupMenuItem::element(move |_, cx| {
        let c = crate::theme::chrome(cx);
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(gpui_kit::Text::new("label".into(), label.clone().into()))
            .child(key_caps(&keys, platform, &c))
    })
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
    platform: Platform,
    style: StyleRefinement,
}

impl Styled for KeyTip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

#[derive(Default)]
struct KeyTipState {
    bounds: Bounds<Pixels>,
    hovered: bool,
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
        self.hovered = hovered;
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
                if s.hovered && !s.pressed {
                    s.shown = true;
                    cx.notify();
                }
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
            let (label, keys, platform) = (self.label, self.keys, self.platform);
            let selector = if keys.is_some() { "key-tip" } else { "ui-tip" };
            let view = tooltip_element(
                move |_, cx| {
                    let c = crate::theme::chrome(cx);
                    div()
                        .debug_selector(move || selector.into())
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(label.clone())
                        .when_some(keys.as_ref(), |d, k| d.child(key_caps(k, platform, &c)))
                },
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

/// How far below the window's top a dialog hangs from: just under the title
/// bar, as the palette drops from the title bar's search field.
pub const MODAL_TOP: f32 = 40.0;

pub fn modal(
    id: &'static str,
    top: f32,
    occlude: bool,
    dim: bool,
    on_cancel: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    panel: impl IntoElement,
) -> Div {
    let sheet = div().absolute().inset_0().flex().justify_center().items_start().child(panel);
    overlay(id, occlude, dim, on_cancel).child(
        sheet.with_animation((ElementId::from(id), "sheet"), crate::motion::popover(), move |d, t| {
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
    let sheet = div().absolute().inset_0().py(px(40.0)).flex().justify_center().items_center().child(panel);
    overlay(id, true, true, on_cancel).child(
        sheet.with_animation((ElementId::from(id), "sheet"), crate::motion::popover(), |d, t| {
            let offset = px(10.0 * (1.0 - t));
            d.top(offset).bottom(-offset).opacity(t)
        }),
    )
}

fn overlay(
    id: &'static str,
    occlude: bool,
    dim: bool,
    on_cancel: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    // A veil that takes the page behind out of play, warm like the paper it
    // lies on. A dark wash leaves dark text on a light page legible, so on
    // the light theme it is a near-opaque mid grey that brings text and page
    // together; on the dark theme, a deep shade.
    let veil = gpui_kit::canvas(
        |_, _, _| {},
        |bounds, _, window, cx| {
            let tone = if crate::theme::chrome(cx).dark {
                gpui_kit::hsla(30.0 / 360.0, 0.2, 0.05, 0.66)
            } else {
                gpui_kit::hsla(30.0 / 360.0, 0.06, 0.46, 0.97)
            };
            window.paint_quad(gpui_kit::fill(bounds, tone));
        },
    );
    let backdrop = div()
        .id(id)
        .absolute()
        .inset_0()
        .when(occlude, |d| d.occlude())
        .when(dim, |d| {
            d.child(veil.absolute().inset_0().size_full().with_animation("dim", crate::motion::popover(), |v, t| {
                v.opacity(t)
            }))
        })
        .on_mouse_down(MouseButton::Left, on_cancel);
    div().absolute().inset_0().child(backdrop)
}

pub fn readout(id: impl Into<ElementId>, text: impl Into<SharedString>, alert: bool) -> Stateful<Div> {
    let text = text.into();
    let d = div().id(id).aria_label(text.clone()).child(text);
    if alert { announce(d.role(Role::Alert), Live::Assertive) } else { d.role(Role::Status) }
}

pub fn announce(d: Stateful<Div>, live: Live) -> Stateful<Div> {
    d.a11y_synthetic_children(move |b| b.parent_node().set_live(live))
}

/// Bold that shows. A variable system font is drawn at its default weight
/// only, and its fallbacks take that weight from it, so a heading names the
/// interface's Japanese face, which has a bold of its own.
pub fn strong<E: Styled>(e: E) -> E {
    e.font_family("Noto Sans JP").font_weight(FontWeight::BOLD)
}

pub fn synopsis_card(input: Textarea, focused: bool, c: &Chrome, cx: &App) -> Div {
    let name = cx.t("inspector.synopsis");
    div()
        .relative()
        .rounded(px(8.0))
        .shadow_sm()
        .border_1()
        .bg(c.card)
        .border_color(if focused { c.accent_text } else { c.card_edge })
        .hover(|s| s.border_color(c.accent_text.opacity(0.6)))
        .px_1()
        .py_2()
        .child(
            strong(div().flex().items_center().gap_2().px_2().ui_body())
                .child(Icon::new(IconName::BookOpen).small().text_color(c.accent_text))
                .child(name.clone()),
        )
        .child(input.small().aria_label(name).bg(gpui_kit::transparent_black()).bordered(false).py_1())
        .child(
            Icon::empty()
                .path(crate::app::FOLD)
                .absolute()
                .bottom_0()
                .right_0()
                .size(px(16.0))
                .text_color(c.accent_text.opacity(0.3)),
        )
}

/// A dialog's title bar, with `close` (a [`close_button`]) at its end. The
/// command that opened it may end in an ellipsis; the title doesn't.
pub fn header(c: &Chrome, title: String, close: impl IntoElement) -> Div {
    let title = title.trim_end_matches(['…', '.']).to_string();
    div()
        .pl_4()
        .pr_2()
        .py_2()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b_1()
        .border_color(c.border)
        // A size above the sections inside, so the dialog's name leads them.
        .child(strong(div().py_1().ui_heading()).child(title))
        .child(close)
}

/// Minimum breathing room between the centred title-bar element and the
/// controls on either side.
const TITLE_BAR_GAP: f32 = 12.0;

struct TitleBarInsets {
    /// Distance from the window's left edge to GPUI Kit's `#bar` content start.
    left_inset: f32,
    /// Distance from GPUI Kit's `#bar` content end to the window's right edge.
    right_inset: f32,
    /// Left padding applied to `start` inside `#bar`.
    start_pad: f32,
    /// Total width reserved at the right edge of the window by window controls.
    right_controls: f32,
}

fn title_bar_insets(window: &Window) -> TitleBarInsets {
    #[cfg(target_os = "linux")]
    {
        let fullscreen_pad = if window.is_fullscreen() {
            gpui_kit::rems(0.75).to_pixels(window.rem_size()).as_f32()
        } else {
            0.0
        };
        TitleBarInsets {
            left_inset: fullscreen_pad,
            right_inset: 0.0,
            start_pad: if window.is_fullscreen() { 0.0 } else { 7.0 },
            right_controls: 3.0 * WINDOW_CONTROL_W,
        }
    }
    #[cfg(target_os = "windows")]
    {
        let controls = window.window_controls();
        let count = usize::from(controls.minimize) + usize::from(controls.maximize) + 1;
        let right = count as f32 * 34.0;
        TitleBarInsets {
            left_inset: 0.0,
            right_inset: right,
            start_pad: 7.0,
            right_controls: right,
        }
    }
    #[cfg(target_os = "macos")]
    {
        TitleBarInsets {
            left_inset: 0.0,
            right_inset: 0.0,
            start_pad: if window.is_fullscreen() { 12.0 } else { 80.0 },
            right_controls: 0.0,
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = window;
        TitleBarInsets { left_inset: 0.0, right_inset: 0.0, start_pad: 7.0, right_controls: 0.0 }
    }
}

/// Computes `(width, compact_menus)` for a centred search field in the title
/// bar so that it stays centred on the window at every resolution without
/// covering the menus on the left or the controls on the right.
pub fn title_bar_search_layout(
    ideal_w: f32,
    min_with_menus: f32,
    min_w: f32,
    end_w: f32,
    window: &Window,
    cx: &App,
) -> (f32, bool) {
    let viewport_w = window.viewport_size().width.as_f32();
    if viewport_w <= 0.0 {
        return (ideal_w, false);
    }
    let insets = title_bar_insets(window);
    let half = viewport_w / 2.0;
    let max_for_right = (2.0 * (half - end_w - insets.right_controls - TITLE_BAR_GAP)).floor();
    let full_start_right = insets.left_inset + insets.start_pad + crate::menus::title_bar_start_width(window, cx);
    let max_for_menus = (2.0 * (half - full_start_right - TITLE_BAR_GAP)).floor();
    if max_for_menus >= min_with_menus {
        (ideal_w.min(max_for_menus).min(max_for_right).max(min_w), false)
    } else {
        (ideal_w.min(max_for_right).max(min_w), true)
    }
}

/// A window's title bar, a band as tall as the panels' headers, with `middle`
/// centred horizontally on the window regardless of how wide the controls on
/// either side are. Its first icon's glyph stands over the sidebar's text, as
/// far in from the edge as the last icon's is from the other.
///
/// On Linux the window's minimize, maximize and close buttons stand at its
/// far right on every screen, whatever the compositor offers: a tiling
/// compositor that draws no frame, or one that grants client-side
/// decorations, would otherwise leave the window with no way to close it
/// by pointer. GPUI Kit's own buttons stay on Windows, where the system
/// hit-tests them, and macOS keeps its traffic lights.
pub fn title_bar_centered(
    middle: impl IntoElement,
    compact: bool,
    end: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::component::TitleBar {
    let insets = title_bar_insets(window);
    let start = crate::menus::title_bar_start(compact, window, cx);
    let end_group = div()
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .child(div().flex().items_center().gap_1().pr_2().child(end))
        .when(cfg!(target_os = "linux"), |d| d.child(WindowControls));
    let middle_layer = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-insets.left_inset))
        .right(px(-insets.right_inset))
        .flex()
        .items_center()
        .justify_center()
        .child(middle);
    // GPUI Kit's bar never shrinks below what it holds, so the row asks for
    // no width of its own: wide parts would otherwise widen the bar past the
    // window's edge and push the buttons after them out of sight.
    let row = div()
        .relative()
        .flex_1()
        .w_0()
        .h_full()
        .flex()
        .items_center()
        .justify_between()
        .child(div().flex_none().h_full().flex().items_center().pl(px(insets.start_pad)).child(start))
        .child(end_group)
        .child(middle_layer);
    framed_bar(row)
}

pub(crate) fn pane_window_bar(
    title: String,
    status: impl IntoElement,
    window: &Window,
    cx: &App,
) -> gpui_kit::component::TitleBar {
    let back = bar_icon("return-pane")
        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::actions::ReturnPaneToMain), cx))
        .icon_key_tip(Glyph::PanelLeftClose, cx.t("cmd.return_pane_to_main"), "ruqoku::ReturnPaneToMain", cx);
    let row = div()
        .flex_1()
        .w_0()
        .h_full()
        .flex()
        .items_center()
        .gap_2()
        .pl(px(title_bar_insets(window).start_pad))
        .child(back)
        .child(strong(div().ui_body().flex_1().min_w_0().truncate().child(title)))
        .child(div().ui_small().max_w(relative(0.4)).min_w_0().pr_2().child(status))
        .when(cfg!(target_os = "linux"), |d| d.child(WindowControls));
    framed_bar(row)
}

fn framed_bar(row: Div) -> gpui_kit::component::TitleBar {
    let bar = gpui_kit::component::TitleBar::new().h(px(BAND)).pl_0();
    if cfg!(target_os = "linux") {
        bar.window_controls(false).child(row)
    } else {
        bar.child(row)
    }
}

/// A title bar with a centred screen title, collapsing the menus into a
/// compact button if a narrow window would bring them into the title.
pub fn title_bar_with(
    title: impl Into<SharedString>,
    end: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::component::TitleBar {
    let title: SharedString = title.into();
    let viewport_w = window.viewport_size().width.as_f32();
    let compact = if viewport_w > 0.0 {
        let insets = title_bar_insets(window);
        let mut style = window.text_style();
        style.font_family = ruqoku_editor::Typeface::Gothic.family(cx).into();
        style.font_weight = FontWeight::BOLD;
        let line = window
            .text_system()
            .shape_line(title.clone(), scale::BODY, &[style.to_run(title.len())], None);
        let title_w = line.width.as_f32().ceil();
        let full_start_right = insets.left_inset + insets.start_pad + crate::menus::title_bar_start_width(window, cx);
        full_start_right + TITLE_BAR_GAP > viewport_w / 2.0 - title_w / 2.0
    } else {
        false
    };
    title_bar_centered(title_bar_title(title), compact, end, window, cx)
}

/// The width of each of the window's buttons at the title bar's end.
const WINDOW_CONTROL_W: f32 = 44.0;

/// The window's minimize, maximize or restore, and close buttons, the
/// title bar's full height, the last flush with the window's edge.
#[derive(IntoElement)]
struct WindowControls;

impl RenderOnce for WindowControls {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::theme::chrome(cx);
        let lang = cx.lang();
        let maximized = window.is_maximized();
        let (zoom_icon, zoom_tip) = if maximized {
            (IconName::WindowRestore, lang.t("window.restore"))
        } else {
            (IconName::WindowMaximize, lang.t("window.maximize"))
        };
        div()
            .id("window-controls")
            .role(Role::Group)
            .flex()
            .flex_none()
            .h_full()
            .items_center()
            .child(window_control("window-minimize", IconName::WindowMinimize, lang.t("window.minimize"), false, &c, |w, _| {
                w.minimize_window()
            }))
            .child(window_control("window-zoom", zoom_icon, zoom_tip, false, &c, |w, _| w.zoom_window()))
            .child(window_control("window-close", IconName::WindowClose, lang.t("cmd.close_window"), true, &c, |w, cx| {
                w.dispatch_action(Box::new(crate::actions::CloseWindow), cx)
            }))
    }
}

/// One of [`WindowControls`]: a press on it never starts a window move, as
/// a press elsewhere on the bar does. Close fills with the danger colour
/// under the pointer, its glyph white.
fn window_control(
    id: &'static str,
    icon: IconName,
    tip: String,
    close: bool,
    c: &Chrome,
    on: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (hover, pressed) = if close { (c.danger, c.danger.opacity(0.85)) } else { (c.hover, c.selected) };
    let glyph = if close { gpui_kit::white() } else { c.fg };
    let label = tip.clone();
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .w(px(WINDOW_CONTROL_W))
        .h_full()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .text_color(c.fg)
        .hover(move |s| s.bg(hover).text_color(glyph))
        .active(move |s| s.bg(pressed).text_color(glyph))
        .tooltip(move |window, cx| tooltip(tip.clone(), cx).build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on(window, cx);
        })
        .child(Icon::new(icon).with_size(gpui_kit::component::Size::Medium))
}

/// The name of the screen a title bar stands over, for its middle: in bold,
/// so where it has to stand beside the menus it isn't read as one of them.
pub fn title_bar_title(text: impl Into<SharedString>) -> Div {
    strong(div().debug_selector(|| "title-bar-title".into()).flex_none().ui_body().child(text.into()))
}

/// The × in a dialog's title bar; give it the dialog's cancel action.
pub fn close_button(
    id: &'static str,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> KeyTip {
    bar_icon(id).on_click(on_click).icon_tip(IconName::Close, cx.lang().t("common.close"))
}

pub fn footer(c: &Chrome, summary: String, error: bool, cancel: Button, confirm: Button) -> Div {
    let tone = if error { c.danger } else { c.muted };
    div()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(c.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(readout("summary", summary, error).min_w_0().truncate().ui_small().text_color(tone))
        // The controls' height, as every other button and field is.
        .child(div().flex().gap_2().child(cancel.small()).child(confirm.small()))
}

/// [`choices`] in body-size type, for a form or dialog whose labels and
/// fields are set at that size, so the control isn't a step under them.
pub fn form_choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let options = options.into_iter().map(|(v, label, enabled)| (v, label, None, enabled));
    segmented(id, options, current, Span::Form, cx, on)
}

/// [`form_choices`] at the settings page's size: segments on a track as
/// tall as the page's other controls, their labels in the page's type.
pub fn page_choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let options = options.into_iter().map(|(v, label, enabled)| (v, label, None, enabled));
    segmented(id, options, current, Span::Page, cx, on)
}

/// [`page_choices`] with a name for each segment, shown as its tooltip and
/// read out in place of its label.
pub fn page_named_choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, Option<String>, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    segmented(id, options, current, Span::Page, cx, on)
}

/// Segments in the chrome's control size, as wide as their labels: for a
/// header, a toolbar or a sidebar.
pub fn choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let options = options.into_iter().map(|(v, label, enabled)| (v, label, None, enabled));
    segmented(id, options, current, Span::Chrome, cx, on)
}

/// [`choices`] spanning the width it is given, in body-size type: for a
/// form whose fields all run to one edge, where a control as wide as its
/// labels would leave that edge ragged. Each segment is as wide as its
/// label and a share of the rest, so a long label is never cut short.
pub fn wide_choices<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, bool)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let options = options.into_iter().map(|(v, label, enabled)| (v, label, None, enabled));
    segmented(id, options, current, Span::Wide, cx, on)
}

/// How a segmented control sits: in the chrome's control size, in a form's
/// body size, in that size spanning the width it is given, or in the
/// settings page's larger size.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Span {
    Chrome,
    Form,
    Wide,
    Page,
}

fn segmented<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: impl IntoIterator<Item = (T, String, Option<String>, bool)>,
    current: T,
    span: Span,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let wide = span == Span::Wide;
    let page = span == Span::Page;
    let c = crate::theme::chrome(cx);
    let mut d = segment_track(&c)
        .id(SharedString::from(id.to_string()))
        .role(Role::RadioGroup)
        .flex_wrap()
        .when(wide, |d| d.w_full());
    let options: Vec<_> = options.into_iter().collect();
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
            let h = if page { 14.0 } else { 12.0 };
            d = d.child(div().w(px(1.0)).h(px(h)).flex_none().when(shown, |d| d.bg(c.fg.opacity(0.14))));
        }
        prev_sel = Some(sel);
        let segment_id = format!("{id}-{i}");
        let b = button(SharedString::from(segment_id.clone())).debug_selector(move || segment_id);
        let b = if page {
            segment(b.large().px_3().min_w(px(36.0)).when(cells, |b| b.px_0().w(px(40.0))), sel, cx)
                .h(scale::PAGE_SEGMENT)
        } else {
            let b = b.small().when(wide, |b| b.flex_auto()).px_2().min_w(px(30.0));
            segment(b.when(cells, |b| b.px_0().w(px(32.0))), sel, cx)
        };
        let btn = b
            .label(label)
            .when_some(name.clone(), |b, name| b.accessibility_label(name))
            .role(Role::RadioButton)
            .toggled(sel)
            .disabled(!enabled)
            .on_click(cx.listener(move |this, _, window, cx| on(this, v, window, cx)));
        d = d.child(match name {
            Some(name) => btn.tip(name).into_any_element(),
            None => btn.into_any_element(),
        });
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

/// A popup menu for a `Choice` custom field, showing an optional colour dot
/// beside each option name.
pub fn choice_menu(
    menu: PopupMenu,
    none: &str,
    options: &[(String, String, Option<Hsla>)],
    checked: MenuCheck<'_>,
    pick: impl Fn(Option<String>, &mut App) + Clone + 'static,
) -> PopupMenu {
    let p = pick.clone();
    let none_item = PopupMenuItem::new(none.to_string()).checked(checked == MenuCheck::Selected(None));
    let mut menu = menu.item(none_item.on_click(move |_, _, cx| p(None, cx)));
    for (id, name, color) in options {
        let (pick, value) = (pick.clone(), Some(id.clone()));
        let is_checked = checked == MenuCheck::Selected(Some(id.as_str()));
        let item = match *color {
            Some(dot) => {
                let label = name.clone();
                PopupMenuItem::element(move |_, _| {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().size(px(8.0)).flex_none().rounded_full().bg(dot))
                        .child(gpui_kit::Text::new("label".into(), label.clone().into()))
                })
            }
            None => PopupMenuItem::new(name.clone()),
        };
        menu = menu.item(item.checked(is_checked).on_click(move |_, _, cx| pick(value.clone(), cx)));
    }
    menu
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
                .small()
                .on_click(move |_, window, cx| on_prev(-1, window, cx))
                .icon_tip(IconName::ChevronLeft, lang.t("date.prev_month")),
        )
        .child(
            div()
                .flex_1()
                .text_center()
                .ui_small()
                .font_weight(FontWeight::SEMIBOLD)
                .child(lang.format_year_month(year, u8::from(month))),
        )
        .child(
            button(SharedString::from(format!("{prefix}-next")))
                .ghost()
                .small()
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
                            .when(is_selected, |d| d.bg(c.accent).text_color(gpui_kit::white()))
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
                .small()
                .label(lang.t("date.today"))
                .on_click(move |_, window, cx| on_today(today, window, cx)),
        )
        .child(
            button(SharedString::from(format!("{prefix}-clear")))
                .ghost()
                .small()
                .label(lang.t("date.clear"))
                .on_click(move |_, window, cx| on_clear(window, cx)),
        );

    div()
        .id(SharedString::from(format!("{prefix}-panel")))
        .role(Role::Group)
        .aria_label(lang.t("date.pick"))
        .rounded(px(8.0))
        .bg(c.bg)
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

pub fn confirm(
    msg: &str,
    detail: Option<&str>,
    confirm_label_key: &str,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = bool> + use<> {
    let lang = cx.lang();
    let answers = [PromptButton::ok(lang.t(confirm_label_key)), PromptButton::cancel(lang.t("common.cancel"))];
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

/// The colour the status at `rank` of `count` is named in. The first, not
/// yet started, is muted. Those between are the work in hand, darkening from
/// a grey toward the text's ink in their order; each is told from the others
/// by its figure (see [`status_mark`]), so none needs the accent, which
/// marks what is chosen and would make a stage of the work look like an
/// alert. The last, done, takes the success colour.
pub fn status_tone(c: &Chrome, rank: usize, count: usize) -> Hsla {
    let last = count.saturating_sub(1);
    if rank == 0 && last > 0 {
        return c.muted;
    }
    if rank >= last {
        return c.success;
    }
    blend_hsla(c.muted, c.fg, 0.45 + 0.4 * status_step(rank, last))
}

/// How far along the statuses between the first and the last `rank` is, 0 to 1.
fn status_step(rank: usize, last: usize) -> f32 {
    let between = last - 1;
    if between > 1 { (rank - 1) as f32 / (between - 1) as f32 } else { 1.0 }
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

/// How far along a status is, drawn: a dashed ring before it starts, a ring
/// whose pie fills by the stage's share of the way while it is in hand, and a
/// disc with a check when done, each in its [`status_tone`]. Every stage has
/// its own figure, so the stage reads without the colour.
pub fn status_mark(c: &Chrome, rank: usize, count: usize, size: Pixels) -> impl IntoElement {
    let tone = status_tone(c, rank, count);
    let last = count.saturating_sub(1).max(1);
    let share = rank.min(last) as f32 / last as f32;
    let knock = if c.dark { c.bg } else { gpui_kit::white() };
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            use gpui_kit::{PathBuilder, point};
            let s = bounds.size.width.min(bounds.size.height).as_f32();
            let (cx, cy) = (bounds.center().x.as_f32(), bounds.center().y.as_f32());
            let w = (s * 0.11).max(1.0);
            let r = s / 2.0 - w / 2.0;
            let at = |x: f32, y: f32| point(px(x), px(y));
            let circle = |pb: &mut PathBuilder, r: f32| {
                pb.move_to(at(cx + r, cy));
                pb.arc_to(at(r, r), px(0.0), false, true, at(cx - r, cy));
                pb.arc_to(at(r, r), px(0.0), false, true, at(cx + r, cy));
                pb.close();
            };
            if share >= 1.0 {
                let mut disc = PathBuilder::fill();
                circle(&mut disc, s / 2.0);
                if let Ok(path) = disc.build() {
                    window.paint_path(path, tone);
                }
                let mut check = PathBuilder::stroke(px(w * 1.2));
                let (x0, y0) = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                check.move_to(at(x0 + s * 0.29, y0 + s * 0.52));
                check.line_to(at(x0 + s * 0.44, y0 + s * 0.66));
                check.line_to(at(x0 + s * 0.72, y0 + s * 0.36));
                if let Ok(path) = check.build() {
                    window.paint_path(path, knock);
                }
                return;
            }
            let mut ring = PathBuilder::stroke(px(w));
            if share <= 0.0 {
                let round = std::f32::consts::TAU * r;
                ring = ring.dash_array(&[px(round / 16.0), px(round / 16.0)]);
            }
            circle(&mut ring, r);
            if let Ok(path) = ring.build() {
                window.paint_path(path, tone);
            }
            if share > 0.0 {
                // From twelve o'clock, clockwise, inside the ring with a gap.
                let ri = r - w * 1.6;
                let a = share * std::f32::consts::TAU;
                let mut pie = PathBuilder::fill();
                pie.move_to(at(cx, cy));
                pie.line_to(at(cx, cy - ri));
                pie.arc_to(at(ri, ri), px(0.0), share > 0.5, true, at(cx + ri * a.sin(), cy - ri * a.cos()));
                pie.close();
                if let Ok(path) = pie.build() {
                    window.paint_path(path, tone);
                }
            }
        },
    )
    .size(size)
    .flex_none()
}

pub fn blend_hsla(from: Hsla, to: Hsla, t: f32) -> Hsla {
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

/// How far an icon button's glyph sits in from its box's edge.
pub const ICON_INSET: f32 = 4.0;

/// The space between adjacent icon buttons in an [`icon_run`].
pub const ICON_GAP: f32 = 4.0;

/// A row for a run of icon buttons, [`ICON_GAP`] apart.
pub fn icon_run() -> Div {
    div().flex_none().flex().items_center().gap(px(ICON_GAP))
}

/// A run of icon buttons at the end of a sidebar's row, drawn out by the
/// inset each keeps around its glyph, so the last glyph ends on the edge
/// the rows' counts end on rather than short of it.
pub fn trailing_icons(group: Div) -> Div {
    group.mr(px(-ICON_INSET))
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

/// The colour of a target's figure: warning over its upper limit, success
/// once met, and muted until then.
pub fn target_tone(status: TargetStatus, c: &Chrome) -> Hsla {
    match status {
        TargetStatus::Over { .. } => c.warning,
        TargetStatus::Met { .. } => c.success,
        TargetStatus::Progress { .. } => c.muted,
    }
}

/// Reusable target progress bar: moves from neutral to accent as it fills,
/// turns success at 100%, and warning when over an optional upper limit.
pub fn target_bar(status: TargetStatus, width: Option<f32>, height: f32, c: &Chrome) -> Div {
    let (fill_ratio, fill_color) = match status {
        TargetStatus::Progress { ratio, .. } => {
            let r = ratio.clamp(0.0, 1.0);
            // The neutral ink at the start, which already shows against the
            // track, coming to the accent as it nears the target, so
            // a board of fresh drafts isn't a row of coloured bars.
            (r, blend_hsla(c.muted, c.accent, r * r))
        }
        TargetStatus::Met { .. } => (1.0, c.success),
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

/// Ruqoku's seal: 刻 in paper white on vermilion, `size` px square.
pub fn seal(size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px((size * 0.22).round()))
        .bg(gpui_kit::rgb(0xA9473C))
        .child(
            gpui_kit::svg()
                .path(crate::app::SEAL_MARK)
                .size(px((size * 0.78).round()))
                .text_color(gpui_kit::rgb(0xFBF7F0)),
        )
}

/// The corner of a [`segment_track`], and of a control set beside one.
pub const CONTROL_RADIUS: f32 = 7.0;

/// A bar's tool: a ghost button as tall as the controls beside it, so every
/// hover in a bar is one size, its label at the interface's text size.
pub fn tool(id: impl Into<ElementId>) -> Button {
    button(id).ghost().small().h(scale::CONTROL).px_2()
}

/// A bar's icon button: its icon at the size an icon takes alone, in a
/// square as tall as the bar's other controls.
pub fn bar_icon(id: impl Into<ElementId>) -> Button {
    button(id).ghost().with_size(gpui_kit::component::Size::Medium).size(scale::CONTROL)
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

/// The recess a segmented control's segments sit in.
pub fn segment_track(c: &Chrome) -> Div {
    div().flex().items_center().gap(px(1.0)).p(px(2.0)).rounded(px(CONTROL_RADIUS)).bg(c.track)
}

/// The fill an unchosen segment takes under the pointer, over its track: a
/// paler chip on the light paper, the hover's film on the dark browns,
/// where the raised fill is as dark as the track and hardly showed.
pub fn segment_hover(c: &Chrome) -> Hsla {
    if c.dark { c.hover } else { c.raised.opacity(0.55) }
}

pub fn count_badge(n: usize, c: &Chrome) -> Div {
    div()
        .flex_none()
        .flex()
        .justify_center()
        .min_w(px(21.))
        .px_1p5()
        .rounded(px(6.))
        .ui_small()
        .bg(c.fg.opacity(0.075))
        .text_color(c.muted)
        .child(ruqoku_core::i18n::format_int(n))
}

/// Panels share a fixed strip; only the content below it moves.
pub fn panel_tabs() -> Div {
    div().flex().h_full().min_w_0().overflow_hidden()
}

pub fn panel_tab(b: Button, chosen: bool, cx: &App) -> Div {
    use gpui_kit::{linear_color_stop, linear_gradient};
    let c = crate::theme::chrome(cx);
    let clear = c.accent.opacity(0.0);
    let wash = c.panel_wash();
    let ink = c.panel_ink();
    let b = b
        .custom(
            ButtonCustomVariant::new(cx)
                .color(clear)
                .foreground(if chosen { ink } else { c.muted })
                .hover_foreground(if chosen { ink } else { c.fg })
                .hover(if chosen { clear } else { c.fg.opacity(0.055) })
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
        .when(chosen, |d| {
            d.bg(linear_gradient(180., linear_color_stop(clear, 0.), linear_color_stop(wash, 1.)))
                .child(div().absolute().left_1().right_1().bottom_0().h(px(2.0)).rounded_full().bg(c.accent_text))
        })
        .child(b)
}

/// Styles `b` as one segment of a segmented control: muted in the track,
/// raised and inked when chosen, so the choice reads at a glance even where
/// two controls stand side by side. The ink is the accent on light paper; on
/// the dark browns accent text sinks into the raised fill, so there the fill
/// takes the accent and the text keeps its own light.
pub fn segment(b: Button, chosen: bool, cx: &App) -> Button {
    segment_inked(b, chosen, true, cx)
}

/// A [`segment`] whose chosen half takes the accent only when `inked`: a
/// pane's controls are inked while it is the active pane, so the accent
/// says which pane that is, and sit in the text's own colour behind it.
/// The text of an unchosen segment or a toggle that is off: the text's
/// colour, lighter, so it reads as on offer and not as disabled, and a step
/// behind the chosen one's even where that isn't inked, though still at
/// 4.5:1 on a track. On the dark track a little further, where the chosen
/// segment's chip takes some of its text's contrast.
pub fn offered_ink(c: &Chrome) -> Hsla {
    c.fg.opacity(if c.dark { 0.66 } else { 0.8 })
}

/// The text of a toggle or chip that is off. It stands on the panel, not
/// on a track, so the paper doesn't take its contrast as a track does: it
/// sits a step lighter than an unchosen segment's, at about 5:1, and so
/// behind an on toggle's ink in both themes.
pub fn off_ink(c: &Chrome) -> Hsla {
    c.fg.opacity(0.66)
}

/// The text of a chosen segment or a toggle that is on: a tone of the
/// accent that keeps more than 5:1 on the chip or fill behind it, deeper on
/// the paper and lighter on the dark browns, so the chosen half never reads
/// dimmer than the offered ones beside it.
pub fn chosen_ink(c: &Chrome) -> Hsla {
    Hsla { l: if c.dark { 0.9 } else { 0.32 }, ..c.accent }
}

pub fn segment_inked(b: Button, chosen: bool, inked: bool, cx: &App) -> Button {
    let c = crate::theme::chrome(cx);
    let clear = c.track.opacity(0.0);
    // Inked, the chosen half's text takes a tone of the accent in both
    // themes, as a chip of paper with colour on it (see chosen_ink).
    let ink = if inked { chosen_ink(&c) } else { c.fg };
    let offered = offered_ink(&c);
    // On the dark browns the raised fill is lighter, so the chosen half
    // stands well out of the track, and no more, so its text stands out of it.
    let lifted = if c.dark { blend_hsla(c.raised, c.fg, 0.2) } else { c.raised };
    b.custom(
        ButtonCustomVariant::new(cx)
            .color(if chosen { lifted } else { clear })
            .foreground(if chosen { ink } else { offered })
            .hover_foreground(if chosen { ink } else { c.fg })
            .hover(if chosen { lifted } else { segment_hover(&c) })
            .active(lifted)
            .shadow(chosen),
    )
    // Every segmented control is one size, in a pane's header or a form,
    // its track as tall as the controls beside it.
    .h(scale::SEGMENT)
    .selected(chosen)
    // Every segment has the edge, so choosing one doesn't shift the others.
    // On a dark track the raised fill alone lifts the chosen one; a light
    // edge there would read as an outline instead.
    .border_1()
    .border_color(if !chosen {
        clear
    } else if c.bg.l < 0.5 {
        c.fg.opacity(0.06)
    } else {
        c.fg.opacity(0.2)
    })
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
        .when_some(dot, |d, color| d.child(div().size(px(8.0)).flex_none().rounded_full().bg(color)))
        .child(div().min_w_0().truncate().child(text.clone()));
    let t = gpui_kit::component::ActiveTheme::theme(cx);
    button(id)
        .ghost()
        .small()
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
pub fn menu_choice<V: 'static, T: Copy + PartialEq + 'static>(
    id: &str,
    options: Vec<(T, String)>,
    current: T,
    cx: &Context<V>,
    on: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> gpui_kit::AnyElement {
    let text = options.iter().find(|(v, _)| *v == current).map(|(_, l)| l.clone()).unwrap_or_default();
    let weak = cx.entity().downgrade();
    field_select(SharedString::from(id.to_string()), text, None, cx).dropdown_menu(move |mut menu, _, _| {
        for (v, label) in &options {
            let (w, on, v) = (weak.clone(), on.clone(), *v);
            menu = menu.item(PopupMenuItem::new(label.clone()).checked(v == current).on_click(move |_, window, cx| {
                let _ = w.update(cx, |this, cx| on(this, v, window, cx));
            }));
        }
        menu
    })
    .into_any_element()
}

/// A form field's name: a step darker than the muted hints and placeholders
/// beside it, so a label, a hint and an unset value don't read alike.
pub fn label_ink(c: &Chrome) -> Hsla {
    blend_hsla(c.muted, c.fg, 0.35)
}

/// The heading over a group of fields: in a side panel, a dialog or the
/// settings.
pub fn section_label(text: impl Into<SharedString>, c: &Chrome) -> Div {
    // In bold and near the text's own colour, so a heading leads what it
    // heads; at the text's own size, as one style heads every section.
    strong(div().ui_body().text_color(blend_hsla(c.muted, c.fg, 0.5))).child(text.into())
}

#[cfg(test)]
mod tests {
    use super::capitals_shift;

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
