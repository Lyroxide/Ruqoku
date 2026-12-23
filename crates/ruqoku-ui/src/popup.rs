//! The app's menus: what a button drops down and what the right button opens.
//! The kit's have small rows of a height that can't be changed, and an edge
//! that can't be a line of ink, so these are drawn here. They answer to the
//! keys and actions the kit binds for its own.

use std::cell::{Cell, RefCell};
use std::panic::Location;
use std::rc::Rc;

use gpui_kit::base::actions::{Cancel, Confirm, SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::base::{A11yDisabledExt, ElementExt, POPUP_PRIORITY, TextSelection, layer_priority};
use gpui_kit::component::button::Button;
use gpui_kit::component::input as text_input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    Action, Anchor, AnyElement, App, AvailableSpace, Bounds, ClickEvent, Context, DismissEvent, Edges, Element,
    ElementId, Entity, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, LongPressEvent, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, RenderOnce, Role, ScrollHandle, SharedString, Styled, Subscription,
    Toggled, TouchPhase, WeakEntity, WeakFocusHandle, Window, anchored, canvas, deferred, div, point, px,
};

use ruqoku_core::keymap::{Keys, Platform};
use ruqoku_editor::actions as ed;

use crate::actions::{CardsUndo, OutlineUndo, TreeUndo};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets;

pub use gpui_kit::component::menu::ShowContextMenu;

/// The room round the rows of a menu.
pub(crate) const EDGE: f32 = 4.0;
/// The room beside what a row says. With the menu's edge and the room round
/// the rows it comes to what a word on the toolbar has beside it.
pub(crate) const SIDE: f32 = 7.0;
/// The space between two rows.
const GAP: f32 = 2.0;
const NARROWEST: f32 = 128.0;
const WIDEST: f32 = 500.0;
/// How near a menu comes to the edge of the window.
const AWAY: f32 = 8.0;
/// A menu of more rows than this is a list to choose from, unless it says
/// that it holds commands. It opens on what is chosen, and is no taller than
/// [`TALLEST`].
const LONG: usize = 20;
const TALLEST: f32 = 480.0;
/// How many frames a list waits to be measured before it is left at its top.
const LOOKS: u8 = 4;

type Fill = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;
type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

enum What {
    /// The line between two groups of rows.
    Line,
    /// What the rows under it are.
    Heading,
    Row,
    Submenu(Entity<PopupMenu>),
}

/// One row of a [`PopupMenu`].
pub struct PopupMenuItem {
    what: What,
    name: Option<SharedString>,
    draw: Option<Box<dyn Fn(&mut Window, &mut App) -> AnyElement>>,
    keys: Option<(Keys, Platform)>,
    icon: Option<Icon>,
    dot: Option<Hsla>,
    /// Whether the row is ticked, for one that can be.
    checked: Option<bool>,
    disabled: bool,
    danger: bool,
    action: Option<Box<dyn Action>>,
    handler: Option<Handler>,
}

impl FluentBuilder for PopupMenuItem {}

impl PopupMenuItem {
    fn blank(what: What) -> Self {
        Self {
            what,
            name: None,
            draw: None,
            keys: None,
            icon: None,
            dot: None,
            checked: None,
            disabled: false,
            danger: false,
            action: None,
            handler: None,
        }
    }

    pub fn new(name: impl Into<SharedString>) -> Self {
        Self { name: Some(name.into()), ..Self::blank(What::Row) }
    }

    /// A row that `draw` fills. Unless it is given a name, it is read aloud as
    /// the text in it.
    pub fn element<E: IntoElement>(draw: impl Fn(&mut Window, &mut App) -> E + 'static) -> Self {
        Self {
            draw: Some(Box::new(move |window, cx| draw(window, cx).into_any_element())),
            ..Self::blank(What::Row)
        }
    }

    /// The name of the rows that follow, which can't be chosen.
    pub fn label(name: impl Into<SharedString>) -> Self {
        Self { name: Some(name.into()), ..Self::blank(What::Heading) }
    }

    pub fn accessibility_label(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// The colour the writer gave what the row stands for, as a dot before its
    /// name.
    pub fn dot(mut self, color: Option<Hsla>) -> Self {
        self.dot = color;
        self
    }

    /// The keys that do the same, drawn at the end of the row.
    pub fn keys(mut self, keys: Option<Keys>, platform: Platform) -> Self {
        self.keys = keys.map(|keys| (keys, platform));
        self
    }

    /// Whether the row is ticked. One that is never given this is a row that
    /// can't be, which is read aloud as another thing than one that isn't.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// What can't be taken back, in the colour that says so.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// What choosing the row dispatches when it has no click handler.
    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        self.action = Some(action);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }

    fn is_ticked(&self) -> bool {
        self.checked == Some(true)
    }

    fn is_row(&self) -> bool {
        matches!(self.what, What::Row | What::Submenu(_))
    }

    /// Whether the row can be chosen.
    fn is_live(&self) -> bool {
        self.is_row() && !self.disabled
    }
}

/// The next row that can be chosen after `from`, or before it, going round at
/// the end. The arrow keys go so among other choices too.
pub(crate) fn step(from: Option<usize>, live: &[bool], forward: bool) -> Option<usize> {
    let can = |ix: &usize| live[*ix];
    if forward {
        let from = from.map_or(0, |ix| ix + 1).min(live.len());
        (from..live.len()).chain(0..from).find(can)
    } else {
        let from = from.unwrap_or(0).min(live.len());
        (0..from).rev().chain((from..live.len()).rev()).find(can)
    }
}

pub struct PopupMenu {
    focus: FocusHandle,
    items: Vec<PopupMenuItem>,
    name: Option<SharedString>,
    /// Where the menu's actions go, and the keyboard once it is closed.
    action_context: Option<FocusHandle>,
    /// What had the keyboard before the menu opened.
    previous: Option<FocusHandle>,
    /// The text that had it last, for the actions [`Self::action_context`]
    /// has no use for.
    text: Option<FocusHandle>,
    selected: Option<usize>,
    least: Option<Pixels>,
    most: Option<Pixels>,
    scroll: ScrollHandle,
    /// Whether the rows are commands, however many there are.
    commands: bool,
    /// Frames left to scroll a list to what is chosen in it.
    looks: u8,
    parent: Option<WeakEntity<PopupMenu>>,
    /// How many menus this one was opened from.
    depth: usize,
    bounds: Bounds<Pixels>,
    /// Whether there was no room for it at the right of the menu it is from.
    at_left: bool,
    /// What closes the menu when the keyboard leaves it.
    _leaving: [Subscription; 2],
}

impl FluentBuilder for PopupMenu {}
impl EventEmitter<DismissEvent> for PopupMenu {}

impl Focusable for PopupMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PopupMenu {
    pub fn build(
        window: &mut Window,
        cx: &mut App,
        fill: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Entity<Self> {
        Self::after(None, window, cx, fill)
    }

    /// A menu that gives the keyboard back to `previous`.
    fn after(
        previous: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
        fill: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Entity<Self> {
        cx.new(|cx| {
            // What the menu is on may not be there in a window of another
            // size. An unchanged size is reported too.
            let size = window.viewport_size();
            cx.observe_window_bounds(window, move |menu: &mut Self, window, cx| {
                if menu.parent.is_none() && window.viewport_size() != size {
                    menu.close(window, cx);
                }
            })
            .detach();
            let focus = cx.focus_handle();
            let menu = Self {
                _leaving: [Self::close_on_tab(window, cx), Self::close_on_blur(&focus, window, cx)],
                focus,
                items: Vec::new(),
                name: None,
                action_context: None,
                previous,
                text: None,
                selected: None,
                least: None,
                most: None,
                scroll: ScrollHandle::new(),
                commands: false,
                looks: LOOKS,
                parent: None,
                depth: 0,
                bounds: Bounds::default(),
                at_left: false,
            };
            fill(menu, window, cx)
        })
    }

    /// Closes the menu on Tab, which would take the keyboard to what is
    /// behind it. The kit has bound the key, so this comes before bindings.
    fn close_on_tab(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let (menu, handle) = (cx.weak_entity(), window.window_handle());
        cx.intercept_keystrokes(move |ev, window, cx| {
            let held = ev.keystroke.modifiers;
            let tab = ev.keystroke.key == "tab" && !held.control && !held.alt && !held.platform;
            if !tab || window.window_handle() != handle {
                return;
            }
            let Some(menu) = menu.upgrade() else { return };
            menu.update(cx, |menu, cx| {
                if menu.parent.is_none() && menu.focus.contains_focused(window, cx) {
                    menu.close(window, cx);
                    cx.stop_propagation();
                }
            });
        })
    }

    /// Closes the menu when the keyboard is taken out of it and of all it
    /// opened. A window that goes behind another keeps its menu.
    fn close_on_blur(focus: &FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.on_focus_out(focus, window, |menu, _, window, cx| {
            if menu.parent.is_none() && !menu.focus.contains_focused(window, cx) {
                menu.close(window, cx);
            }
        })
    }

    /// Has the menu's actions dispatched where `focus` is, and gives it the
    /// keyboard back.
    pub fn action_context(mut self, focus: FocusHandle) -> Self {
        self.action_context = Some(focus);
        self
    }

    /// The same, with what had the keyboard before the menu opened. Where that
    /// is a button, as the menu's own is when it is opened by key, what it has
    /// no use for goes to the text that had the keyboard before it.
    pub fn acts_on_focus(mut self) -> Self {
        self.action_context = self.previous.clone();
        self
    }

    /// Says that the menu holds commands, with all it opens: it has as many of
    /// them in view as the window has room for, from the first.
    pub fn commands(mut self) -> Self {
        self.commands = true;
        self
    }

    pub fn min_w(mut self, width: Pixels) -> Self {
        self.least = Some(width);
        self
    }

    pub fn max_w(mut self, width: Pixels) -> Self {
        self.most = Some(width);
        self
    }

    pub fn item(mut self, item: impl Into<PopupMenuItem>) -> Self {
        self.items.push(item.into());
        self
    }

    pub fn label(self, name: impl Into<SharedString>) -> Self {
        self.item(PopupMenuItem::label(name))
    }

    /// A line under the rows so far. There is never one over the first row,
    /// nor two together, nor one under the last.
    pub fn separator(self) -> Self {
        if self.items.last().is_none_or(|item| matches!(item.what, What::Line)) {
            return self;
        }
        self.item(PopupMenuItem::blank(What::Line))
    }

    /// A row that opens the menu `fill` makes beside itself.
    pub fn submenu(
        self,
        name: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        fill: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Self {
        let name = name.into();
        let menu = Self::build(window, cx, fill);
        let parent = cx.entity().downgrade();
        menu.update(cx, |menu, _| {
            menu.parent = Some(parent);
            menu.name = Some(name.clone());
        });
        self.item(PopupMenuItem { name: Some(name), ..PopupMenuItem::blank(What::Submenu(menu)) })
    }

    fn open_submenu(&self) -> Option<Entity<Self>> {
        match &self.items.get(self.selected?)?.what {
            What::Submenu(menu) => Some(menu.clone()),
            _ => None,
        }
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let live: Vec<bool> = self.items.iter().map(PopupMenuItem::is_live).collect();
        if let Some(ix) = step(self.selected, &live, forward) {
            self.selected = Some(ix);
            self.scroll.scroll_to_item(ix);
            cx.notify();
        }
    }

    /// Into the open submenu, or back out of this one, whichever is on the
    /// side of the arrow key.
    fn sideways(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_submenu().is_some_and(|menu| menu.read(cx).at_left != right) {
            self.enter(window, cx);
        } else if self.at_left == right
            && let Some(parent) = self.parent.as_ref().and_then(WeakEntity::upgrade)
        {
            self.selected = None;
            cx.notify();
            parent.update(cx, |parent, cx| {
                parent.focus.focus(window, cx);
                cx.notify();
            });
        }
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.open_submenu() else { return };
        menu.update(cx, |menu, cx| {
            menu.selected = None;
            menu.step(true, cx);
            menu.focus.focus(window, cx);
            cx.notify();
        });
        cx.notify();
    }

    /// The pointer came to a row, or left it. What it is on is chosen, and a
    /// row that can't be chosen leaves nothing for Enter to run.
    fn pointed(&mut self, ix: usize, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on {
            let next = self.items.get(ix).filter(|item| item.is_live()).map(|_| ix);
            if self.selected != next
                && self.open_submenu().is_some_and(|menu| menu.read(cx).focus.contains_focused(window, cx))
            {
                self.focus.focus(window, cx);
            }
            self.selected = next;
        } else if self.selected == Some(ix) && self.open_submenu().is_none() && !window.last_input_was_keyboard() {
            self.selected = None;
        }
        cx.notify();
    }

    fn choose(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.selected.and_then(|ix| self.items.get(ix)).filter(|item| item.is_live()) else {
            return;
        };
        if matches!(item.what, What::Submenu(_)) {
            self.enter(window, cx);
            return;
        }
        if let Some(handler) = item.handler.clone() {
            handler(event, window, cx);
        } else if let Some(action) = item.action.as_ref().map(|action| action.boxed_clone()) {
            if let Some(target) = self.target(action.as_ref(), window, cx) {
                target.focus(window, cx);
            }
            window.dispatch_action(action, cx);
        }
        self.close(window, cx);
    }

    /// Where `action` goes: the menu's own context, or that of the nearest
    /// menu it was opened from that has one, unless only the text takes it.
    fn target(&self, action: &dyn Action, window: &Window, cx: &App) -> Option<FocusHandle> {
        let Some(context) = &self.action_context else {
            return self.parent.as_ref()?.upgrade()?.read(cx).target(action, window, cx);
        };
        let takes = |focus: &FocusHandle| window.is_action_available_in(action, focus, cx);
        let text = self.text.as_ref().filter(|text| !takes(context) && takes(text));
        Some(text.unwrap_or(context).clone())
    }

    /// Closes the menu with all it was opened from. The keyboard goes back to
    /// where it was, unless what was chosen has taken it elsewhere.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = None;
        cx.emit(DismissEvent);
        if let Some(parent) = self.parent.as_ref().and_then(WeakEntity::upgrade) {
            parent.update(cx, |parent, cx| parent.close(window, cx));
            return;
        }
        let taken = window.focused(cx).is_some() && !self.focus.contains_focused(window, cx);
        if !taken && let Some(back) = self.previous.as_ref().or(self.action_context.as_ref()) {
            back.focus(window, cx);
        }
    }

    /// A press outside this menu closes it, except on the menu it was opened
    /// from, and except while a submenu is open, which sees the press too and
    /// may be where it fell.
    fn pressed_outside(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.parent.as_ref().and_then(WeakEntity::upgrade);
        let on_parent = parent.is_some_and(|parent| parent.read(cx).bounds.contains(&event.position));
        if !on_parent && self.open_submenu().is_none() {
            self.close(window, cx);
        }
    }

    fn is_list(&self) -> bool {
        !self.commands && self.items.len() > LONG
    }

    /// Scrolls a list to what is chosen in it as it opens, once its rows are
    /// measured.
    fn show_chosen(&mut self, window: &Window) {
        if self.looks == 0 {
            return;
        }
        let chosen = self.items.iter().position(PopupMenuItem::is_ticked).filter(|ix| *ix > 0);
        let Some(chosen) = chosen.filter(|_| self.is_list()) else {
            self.looks = 0;
            return;
        };
        if let (Some(first), Some(chosen)) = (self.scroll.bounds_for_item(0), self.scroll.bounds_for_item(chosen)) {
            self.looks = 0;
            self.scroll.set_offset(point(self.scroll.offset().x, first.top() - chosen.top()));
        } else {
            self.looks -= 1;
            window.request_animation_frame();
        }
    }

    /// The row at `ix`, the `place`th of all that can be chosen. `icons` and
    /// `ends` are whether any row has something in those columns.
    fn row(
        &self,
        ix: usize,
        place: (usize, usize),
        (icons, ends): (bool, bool),
        c: &Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = &self.items[ix];
        match &item.what {
            What::Line => {
                return div()
                    .flex_none()
                    .h(px(1.0))
                    .mx(px(SIDE))
                    .my(px(EDGE - GAP))
                    .bg(c.border)
                    .into_any_element();
            }
            What::Heading => {
                return div()
                    .flex_none()
                    .min_h(scale::SEGMENT)
                    .px(px(SIDE))
                    .flex()
                    .items_center()
                    .ui_small()
                    .text_color(c.muted)
                    .children(item.name.clone())
                    .into_any_element();
            }
            What::Row | What::Submenu(_) => {}
        }
        let (on, live) = (self.selected == Some(ix), item.is_live());
        let ink = match (live, item.danger) {
            (false, _) => c.muted,
            (true, true) => c.danger,
            (true, false) => c.fg,
        };
        let ground = if item.danger && !c.eink { c.danger.opacity(0.12) } else { c.hover };
        let words = match &item.draw {
            Some(draw) => draw(window, cx),
            None => div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .children(item.dot.map(|dot| div().flex_none().size(px(8.0)).rounded_full().bg(c.label(dot))))
                .child(div().min_w_0().truncate().children(item.name.clone()))
                .into_any_element(),
        };
        let end = match (&item.what, item.is_ticked()) {
            (What::Submenu(_), _) => Some(Icon::new(IconName::ChevronRight).small().text_color(c.muted)),
            (_, true) => {
                let ink = if live { c.accent_text } else { c.muted };
                Some(Icon::new(IconName::Check).small().text_color(ink))
            }
            _ => None,
        };
        let submenu = self.open_submenu().filter(|_| on);
        let name = item.name.clone().unwrap_or_default();
        div()
            .id(ix)
            .debug_selector(move || format!("menu-row-{name}"))
            .role(if item.checked.is_some() { Role::MenuItemCheckBox } else { Role::MenuItem })
            .when_some(item.name.clone(), |d, name| d.aria_label(name))
            .aria_position_in_set(place.0)
            .aria_size_of_set(place.1)
            .aria_selected(on)
            // The keyboard is the whole menu's, which says which row it is on.
            // One with the pointer in what it opened leaves that to no other.
            .when(on && self.focus.is_focused(window), |d| d.aria_active_descendant())
            .when_some(item.checked, |d, on| d.aria_toggled(Toggled::from(on)))
            .when(matches!(item.what, What::Submenu(_)), |d| d.aria_expanded(on))
            .relative()
            .flex_none()
            .min_h(scale::CONTROL)
            .px(px(SIDE))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(3.0))
            .ui_body()
            .text_color(ink)
            .when(on, |d| d.bg(ground))
            .on_hover(cx.listener(move |this, on: &bool, window, cx| this.pointed(ix, *on, window, cx)))
            .when(live, |d| {
                d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(
                    move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.selected = Some(ix);
                        this.choose(event, window, cx);
                    },
                ))
            })
            .when(icons, |d| {
                let icon = item.icon.clone().map(|icon| icon.size(scale::ICON));
                d.child(div().flex_none().size(scale::ICON).children(icon))
            })
            .child(words)
            .children(item.keys.as_ref().map(|(keys, platform)| {
                div().flex_none().pl(px(8.0)).child(widgets::key_caps(keys, *platform, c))
            }))
            .when(ends, |d| {
                d.child(div().flex_none().size(scale::ICON).flex().items_center().justify_center().children(end))
            })
            .children(submenu.map(|menu| beside(menu, self.depth + 1)))
            .a11y_disabled(!live)
            .into_any_element()
    }
}

/// `menu` at the right of the row this is put in, or at its left where there
/// is no room, its first row level with this one.
fn beside(menu: Entity<PopupMenu>, depth: usize) -> impl IntoElement {
    let priority = layer_priority(POPUP_PRIORITY + depth);
    canvas(
        move |row, window, cx| {
            let (level, across) = (px(EDGE + 1.0), px(2.0 * EDGE));
            let around = row.extend(Edges { top: level, right: across, bottom: level, left: across });
            let mut layer = deferred(
                anchored()
                    .attach(around, Anchor::TopRight)
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(px(AWAY))
                    .child(menu),
            )
            .with_priority(priority)
            .into_any_element();
            layer.prepaint_as_root(row.origin, AvailableSpace::min_size(), window, cx);
            layer
        },
        |_, mut layer, window, cx| layer.paint(window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl Render for PopupMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (depth, commands) = (self.depth + 1, self.commands);
        for item in &self.items {
            if let What::Submenu(menu) = &item.what {
                menu.update(cx, |menu, _| {
                    menu.depth = depth;
                    menu.commands |= commands;
                });
            }
        }
        self.show_chosen(window);
        let c = chrome(cx);
        let room = window.viewport_size().height - px(2.0 * AWAY);
        let tallest = if self.is_list() { room.min(px(TALLEST)) } else { room };
        let columns = (
            self.items.iter().any(|item| item.icon.is_some()),
            self.items.iter().any(|item| item.is_ticked() || matches!(item.what, What::Submenu(_))),
        );
        let ends_in_line = self.items.last().is_some_and(|item| matches!(item.what, What::Line));
        let shown = self.items.len() - usize::from(ends_in_line);
        let count = self.items.iter().filter(|item| item.is_row()).count();
        let mut place = 0;
        let mut rows = Vec::with_capacity(shown);
        for ix in 0..shown {
            place += usize::from(self.items[ix].is_row());
            rows.push(self.row(ix, (place, count), columns, &c, window, cx));
        }
        let view = cx.entity();
        let menu = div()
            .id("popup-menu")
            .role(Role::Menu)
            .when_some(self.name.clone(), |d, name| d.aria_label(name))
            .key_context("PopupMenu")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.sideways(false, window, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| this.sideways(true, window, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                this.choose(&ClickEvent::default(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.close(window, cx)))
            .on_mouse_down_out(cx.listener(Self::pressed_outside))
            .occlude()
            .relative()
            .cursor_default();
        widgets::lifted(menu, &c)
            .child(
                div()
                    .id("rows")
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    .p(px(EDGE))
                    .min_w(self.least.unwrap_or(px(NARROWEST)))
                    .max_w(self.most.unwrap_or(px(WIDEST)))
                    .max_h(tallest)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .on_prepaint(move |bounds, _, cx| {
                view.update(cx, |menu, cx| {
                    menu.bounds = bounds;
                    if let Some(parent) = menu.parent.as_ref().and_then(WeakEntity::upgrade) {
                        menu.at_left = bounds.center().x < parent.read(cx).bounds.center().x;
                    }
                });
            })
            .vertical_scrollbar(&self.scroll)
    }
}

/// A button that drops a menu.
pub trait DropdownMenu: Sized {
    /// The button with the menu `fill` makes under it. It is made anew every
    /// time it opens.
    fn dropdown_menu(
        self,
        fill: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Dropdown {
        self.dropdown_menu_with_anchor(Anchor::TopLeft, fill)
    }

    /// The same, with this corner of the menu at the button.
    fn dropdown_menu_with_anchor(
        self,
        anchor: Anchor,
        fill: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Dropdown;
}

impl DropdownMenu for Button {
    fn dropdown_menu_with_anchor(
        mut self,
        anchor: Anchor,
        fill: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Dropdown {
        let id = self.interactivity().element_id.clone().unwrap_or(ElementId::Integer(0));
        Dropdown { id: SharedString::from(format!("menu-of-{id:?}")).into(), anchor, button: self, fill: Rc::new(fill) }
    }
}

/// What a button keeps of its menu from frame to frame.
struct Under {
    menu: Option<Entity<PopupMenu>>,
    open: bool,
    /// What had the keyboard before the popover took it. A strong handle
    /// would keep the keyboard on something that is gone.
    before: Option<WeakFocusHandle>,
    /// The text that had it last. The keyboard goes from there over other
    /// buttons to this one, and what is chosen is still meant for the text,
    /// unless something else with an undo of its own was worked in since.
    text: Option<WeakFocusHandle>,
    _keys: Subscription,
}

impl Under {
    fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        let handle = window.window_handle();
        // Tab goes over what lies on the way to the button. Any other key is
        // meant for what has the keyboard.
        let keys = cx.observe_keystrokes(move |under, ev, window, cx| {
            if under.open || ev.keystroke.key == "tab" || window.window_handle() != handle {
                return;
            }
            let elsewhere = |focus: &FocusHandle| under.text.as_ref().is_some_and(|text| text != focus);
            let Some(focus) = window.focused(cx).filter(elsewhere) else { return };
            if Self::has_own_undo(&focus, window, cx) {
                under.before = Some(focus.downgrade());
                under.text = None;
            }
        });
        Self { menu: None, open: false, before: None, text: None, _keys: keys }
    }

    /// Whether `focus` is in a field, a tree or a board.
    fn has_own_undo(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
        let own: [&dyn Action; 4] = [&text_input::Undo, &TreeUndo, &CardsUndo, &OutlineUndo];
        own.iter().any(|undo| window.is_action_available_in(*undo, focus, cx))
    }

    /// Notes what has the keyboard while the menu isn't open.
    fn look(this: &Entity<Self>, window: &Window, cx: &mut App) {
        if this.read(cx).open {
            return;
        }
        let now = window.focused(cx);
        // What has just been given the keyboard may not be drawn yet, so it is
        // asked again as it gives it up.
        let left = this.read(cx).before.as_ref().and_then(WeakFocusHandle::upgrade);
        let is_text = |focus: &&FocusHandle| window.is_action_available_in(&ed::Copy, focus, cx);
        let text = [&now, &left].into_iter().flatten().find(is_text);
        // The mouse only gives the keyboard to what it was pressed on.
        let pressed = now.as_ref().filter(|_| now != left && !window.last_input_was_keyboard());
        let elsewhere = pressed.is_some_and(|focus| Self::has_own_undo(focus, window, cx));
        let (before, text) = (now.as_ref().map(FocusHandle::downgrade), text.map(FocusHandle::downgrade));
        this.update(cx, |under, _| {
            under.before = before;
            under.text = if elsewhere { None } else { text.or(under.text.take()) };
        });
    }

    /// What had the keyboard before the menu opens, and the text that what is
    /// chosen may be meant for: none where the keyboard was in a field, a tree
    /// or a board, which have an undo of their own.
    fn targets(&self, window: &Window, cx: &App) -> (Option<FocusHandle>, Option<FocusHandle>) {
        let before = self.before.as_ref().and_then(WeakFocusHandle::upgrade);
        let text = self.text.as_ref().and_then(WeakFocusHandle::upgrade);
        let text = text.filter(|_| !before.as_ref().is_some_and(|focus| Self::has_own_undo(focus, window, cx)));
        (before, text)
    }
}

#[derive(IntoElement)]
pub struct Dropdown {
    id: ElementId,
    anchor: Anchor,
    button: Button,
    fill: Rc<Fill>,
}

impl RenderOnce for Dropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shown = window.use_keyed_state(self.id.clone(), cx, |window, cx| Under::new(window, cx));
        Under::look(&shown, window, cx);
        // A press here that closes another menu gives the keyboard back
        // first, with no frame before this one opens.
        let pressed = shown.clone();
        let look = move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| Under::look(&pressed, window, cx);
        let button = self.button.on_mouse_down(MouseButton::Left, look);
        let (fill, changed) = (self.fill, shown.clone());
        Popover::new(SharedString::from(format!("under-{}", self.id)))
            .appearance(false)
            .overlay_closable(false)
            .anchor(self.anchor)
            .trigger(button)
            .on_open_change(move |open: &bool, _, cx| changed.update(cx, |shown, _| shown.open = *open))
            .content(move |_, window, cx| {
                if let Some(menu) = shown.read(cx).menu.clone() {
                    return menu;
                }
                let (before, text) = shown.read(cx).targets(window, cx);
                let fill = fill.clone();
                let menu = PopupMenu::after(before, window, cx, move |menu, window, cx| {
                    fill(PopupMenu { text, ..menu }, window, cx)
                });
                shown.update(cx, |shown, _| shown.menu = Some(menu.clone()));
                menu.read(cx).focus.clone().focus(window, cx);
                // Both are held weakly: the menu holds this closure, and
                // would otherwise keep itself.
                let (popover, shown) = (cx.entity().downgrade(), shown.downgrade());
                window
                    .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                        let _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                        let _ = shown.update(cx, |shown, _| shown.menu = None);
                    })
                    .detach();
                menu
            })
    }
}

/// An element with a menu under the right button.
pub trait ContextMenuExt: InteractiveElement + ParentElement + IntoElement + 'static {
    /// The element with the menu `fill` makes, at the pointer when the right
    /// button is pressed on it, and at its foot when [`ShowContextMenu`] is
    /// pressed in it. When `fill` puts nothing in the menu, the press goes on
    /// to the element around it.
    #[track_caller]
    fn context_menu(
        mut self,
        fill: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> ContextMenu<Self> {
        let painted: Rc<RefCell<Option<Rc<Place>>>> = Rc::default();
        self.interactivity().on_action({
            let painted = painted.clone();
            move |_: &ShowContextMenu, window, cx| {
                let Some(place) = painted.borrow().clone() else { return cx.propagate() };
                let bounds = place.hitbox.bounds;
                let foot = point(bounds.left(), (bounds.bottom() - px(1.0)).max(bounds.top()));
                open(&place, foot, window, cx);
            }
        });
        // The same from frame to frame, or an open menu would be lost with the
        // next one.
        let id = match &self.interactivity().element_id {
            Some(id) => ElementId::Name(format!("context-menu-{id:?}").into()),
            None => ElementId::CodeLocation(*Location::caller()),
        };
        ContextMenu { id, element: Some(self), fill: Rc::new(fill), painted }
    }
}

impl<E: InteractiveElement + ParentElement + IntoElement + 'static> ContextMenuExt for E {}

pub struct ContextMenu<E> {
    id: ElementId,
    element: Option<E>,
    fill: Rc<Fill>,
    painted: Rc<RefCell<Option<Rc<Place>>>>,
}

/// The menu that is open on an element, and where it was asked for.
#[derive(Default)]
pub struct Open {
    menu: Option<(Entity<PopupMenu>, Subscription)>,
    at: Point<Pixels>,
    /// While a frame is laid out, whether an element that the menu may be on
    /// has turned out to hold that point.
    held: Option<bool>,
}

/// An element with a menu, as it was last painted.
struct Place {
    open: Rc<RefCell<Open>>,
    fill: Rc<Fill>,
    hitbox: Hitbox,
    /// The one this was painted inside.
    outer: Option<Rc<Place>>,
}

thread_local! {
    /// The element whose children are being painted.
    static PAINTING: RefCell<Option<Rc<Place>>> = const { RefCell::new(None) };
}

/// Opens the menu of `place`, or where that is empty the one of the nearest
/// element around it whose menu is not.
fn open(place: &Rc<Place>, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let mut places = vec![place.clone()];
    let mut outer = place.outer.clone();
    while let Some(next) = outer {
        outer = next.outer.clone();
        if next.hitbox.bounds.contains(&at) {
            places.push(next);
        }
    }
    // The keyboard goes back to where it was before the first menu when one
    // is opened in place of another.
    let mut previous = window.focused(cx);
    for place in &places {
        let replaced = place.open.borrow_mut().menu.take();
        if let Some((menu, _)) = replaced
            && previous.as_ref() == Some(&menu.read(cx).focus)
        {
            previous = menu.read(cx).previous.clone();
        }
    }
    // What was pressed deals with the press first, since the menu may read
    // what that changes.
    window.defer(cx, move |window, cx| {
        let made = places.into_iter().find_map(|place| {
            let menu = PopupMenu::after(previous.clone(), window, cx, |menu, window, cx| {
                (place.fill)(menu.commands(), window, cx)
            });
            let empty = menu.read(cx).items.is_empty();
            (!empty).then_some((place, menu))
        });
        let Some((place, menu)) = made else { return };
        menu.read(cx).focus.clone().focus(window, cx);
        let open = Rc::downgrade(&place.open);
        let closed = window.subscribe(&menu, cx, move |_, _: &DismissEvent, window, _| {
            if let Some(open) = open.upgrade() {
                open.borrow_mut().menu = None;
            }
            window.refresh();
        });
        *place.open.borrow_mut() = Open { menu: Some((menu, closed)), at, held: None };
        window.refresh();
    });
}

/// Closes the menu once no element that it may be on holds the point it was
/// asked for at, `here` being whether the one laid out now does. It isn't
/// drawn then, and would keep the keyboard unseen until it came back.
fn keep_held(open: &Rc<RefCell<Open>>, here: bool, window: &Window, cx: &mut App) {
    let mut state = open.borrow_mut();
    let Some(menu) = state.menu.as_ref().map(|(menu, _)| menu.downgrade()) else { return };
    if let Some(held) = &mut state.held {
        *held |= here;
        return;
    }
    state.held = Some(here);
    let open = open.clone();
    // After the frame, when all of them have been laid out.
    window.defer(cx, move |window, cx| {
        let held = open.borrow_mut().held.take();
        if held == Some(false) {
            let _ = menu.update(cx, |menu, cx| menu.close(window, cx));
        }
    });
}

/// `menu` at the point it was asked for, over a pane that keeps the wheel from
/// what is behind it.
fn at_pointer(menu: Entity<PopupMenu>, at: Point<Pixels>, window: &Window) -> AnyElement {
    let menu = anchored().position(at).snap_to_window_with_margin(px(AWAY)).child(menu);
    let window = window.viewport_size();
    let pane = div().w(window.width).h(window.height).on_scroll(|_, _, cx| cx.stop_propagation()).child(menu);
    deferred(anchored().position(Point::default()).child(pane))
        .with_priority(layer_priority(POPUP_PRIORITY))
        .into_any_element()
}

impl<E: ParentElement + IntoElement + 'static> Element for ContextMenu<E> {
    /// The element, the menu open on it, and whether the menu was asked for
    /// within this one: elements without an id share the open menu with all
    /// that come from the same place in the code.
    type RequestLayoutState = (AnyElement, Rc<RefCell<Open>>, Rc<Cell<bool>>);
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let open = window.with_optional_element_state::<Rc<RefCell<Open>>, _>(id, |kept, _| {
            let open = kept.flatten().unwrap_or_default();
            (open.clone(), Some(open))
        });
        let here = Rc::new(Cell::new(false));
        let menu = open.borrow().menu.as_ref().map(|(menu, _)| {
            let (menu, at, here) = (menu.clone(), open.borrow().at, here.clone());
            canvas(
                move |bounds, window, cx| {
                    let mut layer = here.get().then(|| at_pointer(menu, at, window))?;
                    layer.prepaint_as_root(bounds.origin, window.viewport_size().into(), window, cx);
                    Some(layer)
                },
                |_, layer, window, cx| {
                    if let Some(mut layer) = layer {
                        layer.paint(window, cx);
                    }
                },
            )
            .absolute()
            .size_0()
        });
        let mut element = match self.element.take() {
            Some(element) => element.children(menu).into_any_element(),
            None => div().into_any_element(),
        };
        let layout = element.request_layout(window, cx);
        (layout, (element, open, here))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (element, open, here): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        here.set(bounds.contains(&open.borrow().at));
        keep_held(open, here.get(), window, cx);
        element.prepaint(window, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (element, state, _): &mut Self::RequestLayoutState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let outer = PAINTING.with(|painting| painting.borrow().clone());
        let place = Rc::new(Place {
            open: state.clone(),
            fill: self.fill.clone(),
            hitbox: hitbox.clone(),
            outer: outer.clone(),
        });
        // A finger has no right button: it opens the menu by staying where it
        // is, unless that is on text it selects.
        window.on_mouse_event({
            let place = place.clone();
            move |event: &LongPressEvent, phase, window, cx| {
                if phase.bubble()
                    && event.phase == TouchPhase::Started
                    && !window.default_prevented()
                    && place.hitbox.is_hovered(window)
                    && !TextSelection::is_selectable_at(event.start_position, window, cx)
                {
                    window.prevent_default();
                    open(&place, event.start_position, window, cx);
                }
            }
        });
        // Listeners are asked last to first, so this comes before the children
        // are painted, and theirs deal with the press before it.
        window.on_mouse_event({
            let place = place.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Right && place.hitbox.is_hovered(window) {
                    cx.stop_propagation();
                    open(&place, event.position, window, cx);
                }
            }
        });
        *self.painted.borrow_mut() = Some(place.clone());
        PAINTING.with(|painting| *painting.borrow_mut() = Some(place));
        element.paint(window, cx);
        PAINTING.with(|painting| *painting.borrow_mut() = outer);
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn the_arrows_pass_what_cannot_be_chosen_and_go_round() {
        let live = [false, true, false, true, false];
        assert_eq!(step(None, &live, true), Some(1));
        assert_eq!(step(Some(1), &live, true), Some(3));
        assert_eq!(step(Some(3), &live, true), Some(1));
        assert_eq!(step(None, &live, false), Some(3));
        assert_eq!(step(Some(3), &live, false), Some(1));
        assert_eq!(step(Some(1), &live, false), Some(3));
    }

    #[test]
    fn a_menu_with_nothing_to_choose_chooses_nothing() {
        let menus: [&[bool]; 2] = [&[], &[false, false]];
        for live in menus {
            for from in [None, Some(0), Some(1)] {
                assert_eq!(step(from, live, true), None);
                assert_eq!(step(from, live, false), None);
            }
        }
    }
}
