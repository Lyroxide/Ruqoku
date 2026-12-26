mod strokes;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, Entity, FocusHandle, HitboxBehavior, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window,
    canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, relative, size,
    transparent_black,
};
use ruqoku_editor::{Translate, Typeface, tategaki};

use self::strokes::{Fit, Run};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets;

pub(crate) const COLUMN_W: f32 = 800.0;
const MARGIN: f32 = 30.0;

const BAND: f32 = 80.0;
const BARE: f32 = 48.0;
const NAME: f32 = 61.0;
const ABOVE_STROKES: f32 = 14.0;
const STROKES_TO_NAME: f32 = 9.0;
const NAME_ROW: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stroke {
    pub length: f32,
    pub changed: bool,
    pub found: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct StrokeGroup {
    pub name: String,
    pub strokes: Vec<Stroke>,
}

pub(crate) struct Tab<'a> {
    pub name: String,
    pub icon: Icon,
    pub focus: &'a FocusHandle,
    pub groups: Vec<StrokeGroup>,
}

impl Tab<'_> {
    fn sizes(&self) -> Vec<usize> {
        self.groups.iter().map(|g| g.strokes.len()).collect()
    }

    fn found(&self) -> usize {
        self.groups.iter().flat_map(|g| &g.strokes).map(|s| s.found).sum()
    }
}

pub(crate) struct Band<'a> {
    pub title: String,
    pub tabs: Vec<Tab<'a>>,
    pub open: usize,
    pub searching: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Go {
    Tab(usize),
    Group(usize),
}

#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    start: Instant,
}

const GLIDE: Duration = Duration::from_millis(320);
const MARKED: Duration = Duration::from_millis(1600);
const REST: f32 = 22.0;

#[derive(Clone, Copy)]
struct PendingScroll {
    row: usize,
    smooth: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Body {
    pub scroll: ScrollHandle,
    rows: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    pending_scroll: Rc<Cell<Option<PendingScroll>>>,
    glide: Rc<Cell<Option<Glide>>>,
    marked: Rc<Cell<Option<(usize, Instant)>>>,
}

impl Body {
    pub fn begin(&self, rows: usize, window: &mut Window, cx: &App) {
        let mut known = self.rows.borrow_mut();
        known.clear();
        known.resize(rows, None);
        let now = cx.background_executor().now();
        if let Some(glide) = self.glide.get() {
            let t = (now - glide.start).as_secs_f32() / GLIDE.as_secs_f32();
            let at = if t >= 1.0 { glide.to } else { glide.from + (glide.to - glide.from) * (1.0 - (1.0 - t).powi(3)) };
            self.scroll.set_offset(point(px(0.0), px(at)));
            if t >= 1.0 {
                self.glide.set(None);
            } else {
                window.request_animation_frame();
            }
        }
        if let Some((_, start)) = self.marked.get() {
            if now - start >= MARKED || cx.reduce_motion() {
                self.marked.set(None);
            } else {
                window.request_animation_frame();
            }
        }
    }

    pub fn row(&self, at: usize, element: impl IntoElement, c: &Chrome, cx: &App) -> Div {
        let mark = self.marked.get().filter(|(row, _)| *row == at).map(|(_, start)| {
            let t = (cx.background_executor().now() - start).as_secs_f32() / MARKED.as_secs_f32();
            1.0 - t.clamp(0.0, 1.0)
        });
        let rows = self.rows.clone();
        let probe = canvas(
            move |bounds, _, _| {
                if let Some(row) = rows.borrow_mut().get_mut(at) {
                    *row = Some(bounds);
                }
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .when_some(mark, |d, t| d.bg(c.selected.opacity(t)))
            .child(probe.absolute().inset_0())
            .child(element)
    }

    pub fn stop(&self, at: usize, element: impl IntoElement) -> Div {
        let body = self.clone();
        let probe = canvas(
            move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                let Some(pending) = body.pending_scroll.get().filter(|p| p.row == at) else { return };
                body.pending_scroll.set(None);
                let from = body.scroll.offset().y;
                let to = from - (bounds.top() - body.scroll.bounds().top()) + px(REST);
                body.to(to, pending.smooth, cx);
                window.request_animation_frame();
            },
            |_, _, _, _| {},
        );
        div().relative().child(probe.absolute().inset_0()).child(element)
    }

    pub fn to(&self, to: Pixels, smooth: bool, cx: &App) {
        let to = to.clamp(-self.scroll.max_offset().y, px(0.0));
        if smooth && !cx.reduce_motion() {
            let start = cx.background_executor().now();
            self.glide.set(Some(Glide { from: self.scroll.offset().y.as_f32(), to: to.as_f32(), start }));
        } else {
            self.glide.set(None);
            self.scroll.set_offset(point(px(0.0), to));
        }
    }

    pub fn show(&self, at: usize, smooth: bool, cx: &App) {
        self.glide.set(None);
        self.pending_scroll.set(Some(PendingScroll { row: at, smooth }));
        if !cx.reduce_motion() {
            self.marked.set(Some((at, cx.background_executor().now())));
        }
    }

    pub fn is_waiting(&self) -> bool {
        self.pending_scroll.get().is_some()
    }

    pub fn top(&self, smooth: bool, cx: &App) {
        self.pending_scroll.set(None);
        self.marked.set(None);
        self.to(px(0.0), smooth, cx);
    }

    pub fn draw(&self, id: &'static str, ground: Hsla, column: Div) -> gpui_kit::Stateful<Div> {
        let glide = self.glide.clone();
        let scroller = div()
            .id(id)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(move |_, _, _| glide.set(None))
            .px(px(MARGIN))
            .pt(px(28.0))
            .pb(px(70.0))
            .flex()
            .flex_col()
            .items_center()
            .child(column);
        div()
            .id((id, 0usize))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(ground)
            .child(scroller)
            .vertical_scrollbar(&self.scroll)
    }
}

pub(crate) fn shade(c: &Chrome) -> Option<Div> {
    let shade = div().absolute().top_0().left_0().right_0();
    if c.eink {
        return Some(shade.h(px(1.0)).bg(c.edge));
    }
    let from = linear_color_stop(gpui_kit::black().opacity(0.09), 0.0);
    (!c.dark).then(|| shade.h(px(5.0)).bg(linear_gradient(180.0, from, linear_color_stop(transparent_black(), 1.0))))
}

pub(crate) fn width(window: &Window) -> f32 {
    (window.viewport_size().width.as_f32() - 2.0 * MARGIN).min(COLUMN_W)
}

pub(crate) fn search(field: &Entity<InputState>, window: &Window, cx: &App) -> Div {
    let c = chrome(cx);
    let whole = window.viewport_size().width.as_f32();
    let width = (whole - 400.0).clamp(120.0, COLUMN_W);
    let keys = field
        .read(cx)
        .value()
        .is_empty()
        .then(|| widgets::shortcut(cx, "ruqoku::FocusSettingsSearch"))
        .flatten()
        .filter(|_| width >= 260.0)
        .map(|k| widgets::key_caps_sized(&k, widgets::key_platform(cx), &c, 20.0));
    let input = Styled::h(Input::new(field).large(), scale::CONTROL)
        .py_0()
        .ui_body()
        .cleanable(true)
        .prefix(Icon::new(IconName::Search).text_color(c.muted))
        .when_some(keys, |i, keys| i.suffix(keys));
    div()
        .absolute()
        .top_0()
        .left(px(((whole - width) / 2.0).round()))
        .w(px(width))
        .h(px(widgets::TOOLBAR))
        .flex()
        .items_center()
        .child(div().debug_selector(|| "page-search".into()).w_full().occlude().child(input))
}

fn names(tabs: &[Tab<'_>], window: &Window, cx: &App) -> Vec<f32> {
    let font = crate::app::interface_font(cx);
    let text = window.text_system().clone();
    let width = |name: &str| {
        let run = gpui_kit::TextRun {
            len: name.len(),
            font: font.clone(),
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        text.shape_line(SharedString::from(name.to_string()), scale::LIST, &[run], None).width.as_f32().ceil()
    };
    tabs.iter().map(|t| width(&t.name)).collect()
}

fn band_accent(c: &Chrome) -> Hsla {
    if !c.dark && !c.eink && c.obi_ink.l > 0.9 { c.obi_ink } else { c.accent }
}

struct Strokes {
    lefts: Vec<f32>,
    inset: f32,
    strokes: Vec<Stroke>,
    width: f32,
    lit: bool,
    searching: bool,
    frame: Option<Body>,
    ink: Hsla,
}

impl Strokes {
    fn paint(&self, tab: Bounds<Pixels>, hovered: bool, window: &mut Window) {
        let x = window.pixel_snap(tab.left() + px(self.inset));
        let y = tab.top() + px(ABOVE_STROKES - 1.0);
        for (stroke, left) in self.strokes.iter().zip(&self.lefts) {
            let ink = match (self.searching, stroke.found > 0) {
                (true, true) => 1.0,
                (true, false) => 0.2,
                _ if hovered || self.lit => 1.0,
                _ if stroke.changed => 0.85,
                _ => 0.45,
            };
            let at = point(x + px(*left), y);
            let length = size(px(self.width), px(strokes::height(stroke.length)));
            window.paint_quad(fill(Bounds::new(at, length), self.ink.opacity(ink)));
            if stroke.changed && !self.searching {
                let dot = point(at.x + px((self.width - 4.0) / 2.0), y - px(6.0));
                let dot = fill(Bounds::new(dot, size(px(4.0), px(4.0))), self.ink);
                window.paint_quad(dot.corner_radii(px(2.0)));
            }
        }
        let Some(body) = &self.frame else { return };
        let view = body.scroll.bounds();
        let span = |row: Bounds<Pixels>| (row.top().as_f32(), row.bottom().as_f32());
        let rows: Vec<_> = body.rows.borrow().iter().map(|row| row.map(span)).collect();
        let seen = strokes::seen(&rows, (view.top().as_f32(), view.bottom().as_f32()));
        let Some((first, last)) = seen.filter(|(_, last)| *last < self.lefts.len()) else { return };
        let (left, width) = strokes::frame(&self.lefts, self.width, first, last);
        let bounds = Bounds::new(point(x + px(left), tab.top() + px(7.0)), size(px(width), px(33.0)));
        window.paint_quad(
            fill(bounds, transparent_black()).corner_radii(px(4.0)).border_widths(px(1.5)).border_color(self.ink),
        );
    }
}

pub(crate) fn band<V: 'static>(
    band: Band<'_>,
    body: &Body,
    go: impl Fn(&mut V, Go, &mut Window, &mut Context<V>) + Copy + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let c = chrome(cx);
    let Band { title, tabs, open, searching } = band;
    let names = names(&tabs, window, cx);
    let measured: Vec<(f32, Vec<usize>)> = names.iter().copied().zip(tabs.iter().map(Tab::sizes)).collect();
    let fit = strokes::fit(&measured, window.viewport_size().width.as_f32() - 2.0 * NAME);
    let height = if fit.strokes { BAND } else { BARE };
    let count = tabs.len();
    let mut row = div()
        .id("page-tabs")
        .role(Role::TabList)
        .aria_label(title.clone())
        .h_full()
        .pt(px(4.0))
        .flex()
        .justify_center()
        .gap(px(strokes::BETWEEN));
    for (i, (tab, (name_width, sizes))) in tabs.into_iter().zip(measured).enumerate() {
        row = row.child(draw_tab(i, tab, name_width, &sizes, &fit, (open, count, searching), body, &c, go, cx));
    }
    let japanese = !title.is_ascii();
    let em = match (fit.strokes, japanese) {
        (true, _) => 20.0,
        (false, true) => 15.0,
        (false, false) => 11.0,
    };
    let name = div()
        .id("page-title")
        .debug_selector(|| "page-title".into())
        .role(Role::Heading)
        .aria_label(title.clone())
        .absolute()
        .left(px(14.0))
        .top_0()
        .bottom_0()
        .w(px(27.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(tategaki(title).face(Typeface::SerifBold).em(px(em)).pitch(px(27.0)).ink(c.obi_ink).columns(1));
    div()
        .debug_selector(|| "page-band".into())
        .relative()
        .flex_none()
        .w_full()
        .h(px(height))
        .bg(c.obi)
        .text_color(c.obi_ink)
        .when(c.eink, |d| d.border_t_1().border_color(c.edge))
        .child(name)
        .child(row)
        .into_any_element()
}

#[allow(clippy::too_many_arguments, reason = "internal helper taking the band's measurements")]
fn draw_tab<V: 'static>(
    i: usize,
    tab: Tab<'_>,
    name_width: f32,
    sizes: &[usize],
    fit: &Fit,
    (open, count, searching): (usize, usize, bool),
    body: &Body,
    c: &Chrome,
    go: impl Fn(&mut V, Go, &mut Window, &mut Context<V>) + Copy + 'static,
    cx: &Context<V>,
) -> AnyElement {
    let lit = i == open && !searching;
    let found = tab.found();
    let Run { lefts, width: run } = if fit.strokes { fit.run(sizes) } else { Run::default() };
    let named = if fit.names { strokes::ICON + strokes::ICON_GAP + name_width } else { strokes::ICON };
    let width = (2.0 * fit.pad + run.max(named)).ceil();
    let inset = ((width - run) / 2.0).round() - 1.0;

    let picture = Strokes {
        inset,
        strokes: tab.groups.iter().flat_map(|g| g.strokes.iter().copied()).collect(),
        width: fit.stroke,
        lit,
        searching,
        frame: (lit && fit.strokes).then(|| body.clone()),
        ink: c.obi_ink,
        lefts: lefts.clone(),
    };
    let picture = canvas(
        |bounds, window: &mut Window, _: &mut App| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| picture.paint(bounds, hitbox.is_hovered(window), window),
    );

    let mut ways = Vec::new();
    let mut first = 0;
    for (g, group) in tab.groups.into_iter().enumerate() {
        let n = group.strokes.len();
        if n == 0 || !fit.strokes {
            continue;
        }
        let from = lefts[first] - fit.group / 2.0;
        let to = lefts[first + n - 1] + fit.stroke + fit.group / 2.0;
        first += n;
        let changed = group.strokes.iter().filter(|s| s.changed).count();
        let name = if group.name.is_empty() { tab.name.clone() } else { group.name };
        let tip = match changed {
            0 => name.clone(),
            n => format!("{name}\n{}", cx.lang().t_args("settings.changed", &[("n", &n.to_string())])),
        };
        let way = div()
            .id(SharedString::from(format!("cat-{i}-group-{g}")))
            .debug_selector(move || format!("cat-{i}-group-{g}"))
            .absolute()
            .left(px(inset + from))
            .top_0()
            .w(px(to - from))
            .h(px(ABOVE_STROKES + strokes::TALL + STROKES_TO_NAME))
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
            .when(lit, |d| {
                d.role(Role::Button).aria_label(name).on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    go(this, Go::Group(g), window, cx);
                }))
            });
        ways.push(way);
    }

    let label = div()
        .relative()
        .h(px(NAME_ROW))
        .flex()
        .items_center()
        .gap(px(strokes::ICON_GAP))
        .ui_list()
        .whitespace_nowrap()
        .when(searching && found == 0, |d| d.opacity(0.9))
        .child(tab.icon.with_size(px(strokes::ICON)))
        .when(fit.names, |d| d.child(tab.name.clone()))
        .when(searching && found > 0, |d| {
            d.child(div().absolute().left(relative(1.0)).ml(px(4.0)).ui_small().child(found.to_string()))
        });
    let over = if fit.strokes { ABOVE_STROKES + strokes::TALL + STROKES_TO_NAME } else { 9.0 };
    let pointed = widgets::blend_hsla(c.obi, c.obi_open, 0.42);
    let (ink, name) = (c.obi_ink, tab.name.clone());
    div()
        .id(SharedString::from(format!("cat-{i}")))
        .debug_selector(move || format!("cat-{i}"))
        .role(Role::Tab)
        .aria_label(tab.name)
        .aria_selected(lit)
        .relative()
        .flex_none()
        .w(px(width))
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(over - 1.0))
        .rounded_t(px(3.0))
        .cursor_pointer()
        .map(|d| if lit { d.bg(c.obi_open) } else { d.hover(move |d| d.bg(pointed)) })
        // An element that tracks a handle takes its place among the stops of
        // Tab from that handle, not from itself.
        .track_focus(&tab.focus.clone().tab_index(0).tab_stop(i == open))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(move |s| s.border_color(ink))
        .when(fit.strokes, |d| d.child(picture.absolute().inset_0()).children(ways))
        .child(label)
        .when(lit, |d| {
            d.child(div().absolute().left(px(-1.0)).right(px(-1.0)).bottom(px(-1.0)).h(px(3.0)).bg(band_accent(c)))
        })
        .when(!fit.names, |d| d.tooltip(move |window, cx| widgets::tooltip(name.clone(), cx).build(window, cx)))
        .on_click(cx.listener(move |this, _, window, cx| go(this, Go::Tab(i), window, cx)))
        .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.modifiers.modified() {
                return;
            }
            let to = match ev.keystroke.key.as_str() {
                "left" => (i + count - 1) % count,
                "right" => (i + 1) % count,
                "home" => 0,
                "end" => count - 1,
                _ => return,
            };
            cx.stop_propagation();
            go(this, Go::Tab(to), window, cx);
        }))
        .into_any_element()
}
