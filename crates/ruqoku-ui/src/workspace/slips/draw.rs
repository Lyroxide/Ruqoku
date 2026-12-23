//! How a slip is drawn: the strip it is moved by, whose memo it is, the
//! writing and the pictures.

use std::time::Duration;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Escape;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Empty, ExternalPaths, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, PathBuilder, Role, ScrollEvent,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, canvas, deferred, div, linear_color_stop,
    linear_gradient, point, prelude::*, px, relative, size,
};

use ruqoku_core::memos::MemoRef;
use ruqoku_core::project::{WritingMode, display_title};
use ruqoku_editor::{Translate, Typeface, Typeset, tategaki};

use super::columns;
use super::place::{LINE, PAPER, PICTURE, PICTURE_GAP, Rect, SOURCE, STRIP, column};
use super::{Over, PulledMemo};
use crate::inspector::{CarriedMemo, Lift, MemoAct, Picture, Written, memo_menu, picture, pinned, sheet, writing};
use crate::motion::Timeline;
use crate::popup::ContextMenuExt;
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};
use crate::workspace::Workspace;

/// How long and how high a slip jumps when it is called to the front.
const JUMP: Duration = Duration::from_millis(500);
const JUMP_HEIGHT: f32 = 7.0;
/// How far the writing fades out where there is more of it.
const FADE: f32 = 44.0;

/// A memo that is out, with what is needed to draw it.
pub(super) struct Slip {
    pub at: MemoRef,
    pub title: String,
    pub written: Written,
    pub rect: Rect,
}

impl Slip {
    fn text(&self, cx: &App) -> SharedString {
        self.written.input.read(cx).value()
    }
}

/// How high a picture is on a slip in vertical writing.
pub(super) fn picture_height(p: &Picture, column: f32) -> f32 {
    (PICTURE * p.tall).min(column)
}

/// How much of the memo is in view, and which part, along the slip's edge.
fn gauge(vertical: bool, all: f32, view: f32, at: f32, c: &Chrome) -> Div {
    let (at, len) = (relative((at / all).clamp(0.0, 1.0)), relative((view / all).clamp(0.0, 1.0)));
    let (track, bar) = (div().absolute().bg(c.memo_line), div().absolute().bg(c.faint));
    if vertical {
        let bar = bar.top_0().h_full().right(at).w(len);
        track.left(px(22.0)).right(px(PAPER)).bottom(px(5.0)).h(px(2.0)).child(bar)
    } else {
        let bar = bar.left_0().w_full().top(at).h(len);
        track.top(px(40.0)).bottom(px(22.0)).right(px(4.0)).w(px(2.0)).child(bar)
    }
}

/// The two strokes in the corner a slip is pulled by.
fn corner(vertical: bool, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            for along in [px(6.5), px(12.0)] {
                let (foot, side) = if vertical {
                    (point(b.left() + along, b.bottom()), point(b.left(), b.bottom() - along))
                } else {
                    (point(b.right() - along, b.bottom()), point(b.right(), b.bottom() - along))
                };
                let mut stroke = PathBuilder::stroke(px(1.0));
                stroke.move_to(foot);
                stroke.line_to(side);
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, ink);
                }
            }
        },
    )
    .size_full()
}

/// The lines on the strip that say it can be taken hold of.
fn hold(c: &Chrome) -> Div {
    let line = || div().h(px(1.0)).w_full().bg(c.memo_line);
    div().w_full().px(px(6.0)).flex().flex_col().gap(px(3.0)).child(line()).child(line())
}

fn source_in_columns(title: &str, ink: Hsla) -> impl IntoElement {
    tategaki(title.to_owned()).face(Typeface::Gothic).em(scale::COUNT).pitch(px(20.0)).columns(1).ink(ink).h_full()
}

impl Workspace {
    pub(super) fn slip_of(&self, at: &MemoRef, rect: Rect, cx: &App) -> Option<Slip> {
        let written = self.on_page(at, cx)?;
        let title = display_title(self.project.read(cx).project().item(&at.item)?, cx.lang());
        Some(Slip { at: at.clone(), title, written, rect })
    }

    /// Something to be done with a memo when it is asked for.
    pub(super) fn memo_actor(
        at: &MemoRef,
        cx: &Context<Self>,
    ) -> impl Fn(MemoAct, &mut Window, &mut App) + Clone + 'static + use<> {
        let (ws, at) = (cx.weak_entity(), at.clone());
        move |act, window, cx| {
            let _ = ws.update(cx, |ws, cx| ws.do_memo(&at, act, window, cx));
        }
    }

    /// The panes, and the slips that lie on them.
    pub(in crate::workspace) fn render_slips(
        &mut self,
        panes: AnyElement,
        c: &Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.holds_memo() && !cx.has_active_drag() {
            self.put_memo_back(window, cx);
        }
        let mode = self.binding(cx);
        self.lay_slips(mode, window, cx);
        let vertical = mode == WritingMode::Vertical;
        let held = self.slips.held.as_ref().map(|h| h.memo.clone());
        let lying = self.state.memos.iter().filter(|o| !o.tucked && Some(&o.memo) != held.as_ref());
        let lying: Vec<MemoRef> = lying.map(|o| o.memo.clone()).collect();
        let mut slips = Vec::new();
        for at in &lying {
            if let Some(rect) = self.slips.laid.get(at).copied()
                && let Some(slip) = self.slip_of(at, rect, cx)
            {
                slips.push(self.render_slip(&slip, vertical, c, window, cx));
            }
        }
        self.tell_boards(&lying, cx);
        let carried = self.render_carried(mode, c, cx);
        let zoom = self.slips.zoom.as_ref().map(|(zoom, _)| zoom.clone());
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .flex()
            .child(panes)
            .child(self.watch_page(mode, cx))
            .children(slips)
            .children(carried)
            .children(zoom)
            .into_any_element()
    }

    /// Tells the boards of cards where the slips lie, so that a new card isn't
    /// put under one.
    fn tell_boards(&self, lying: &[MemoRef], cx: &mut Context<Self>) {
        let boards: Vec<_> =
            self.layout.panes().into_iter().filter_map(|slot| slot.pane.read(cx).cards().cloned()).collect();
        if boards.is_empty() {
            return;
        }
        let laid = lying.iter().filter_map(|at| self.slips.laid.get(at));
        let slips: Vec<_> = laid.map(|r| Bounds::new(self.corner(r), size(px(r.w), px(r.h)))).collect();
        for board in boards {
            if board.read(cx).slips() != slips {
                board.update(cx, |board, _| board.set_slips(slips.clone()));
            }
        }
    }

    /// How far above its place a slip that was called to the front is.
    fn jump_of(&self, at: &MemoRef, window: &mut Window, cx: &App) -> f32 {
        let Some((_, since)) = self.slips.called.as_ref().filter(|(called, _)| called == at) else { return 0.0 };
        let t = Timeline::since(*since, JUMP, window, cx).at(0.0, JUMP.as_millis() as f32, |t| t);
        JUMP_HEIGHT * if t < 0.35 { t / 0.35 } else { (1.0 - t) / 0.65 }
    }

    fn render_slip(
        &mut self,
        slip: &Slip,
        vertical: bool,
        c: &Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (r, i, at) = (slip.rect, slip.at.index, slip.at.clone());
        let key = slip.written.input.entity_id();
        let hands = self.hands(key, cx);
        let (whole, strip) = (hands.whole.clone(), hands.strip.clone());
        let focused = whole.contains_focused(window, cx);
        let top = px(r.y - self.jump_of(&slip.at, window, cx));
        let place = |d: Div| {
            let d = d.absolute().top(top).w(px(r.w)).h(px(r.h));
            if vertical { d.right(px(r.x)) } else { d.left(px(r.x)) }
        };
        if self.slips.glass && !focused && self.slips.under.contains(&slip.at) {
            // The text shows through, and the pointer reaches it.
            let trace = (!c.eink).then(|| div().size_full().opacity(0.07).child(self.still(slip, vertical, c, cx)));
            return place(div())
                .debug_selector(move || format!("slip-glass-{i}"))
                .rounded(px(2.0))
                .border_1()
                .border_color(c.fg.opacity(if c.eink { 0.6 } else { 0.24 }))
                .children(trace)
                .into_any_element();
        }
        if focused && self.state.memos.last().is_none_or(|o| o.memo != slip.at) {
            let at = slip.at.clone();
            cx.defer_in(window, move |ws, _, cx| {
                ws.to_front(&at, cx);
                cx.notify();
            });
        }
        let head = self.strip(slip, strip, cx);
        let paper = if vertical {
            self.paper_in_columns(slip, c, window, cx)
        } else {
            self.paper_in_lines(slip, c, cx)
        };
        let group = SharedString::from(format!("slip-{}", key.as_u64()));
        let (touched, onto, pulled) = (at.clone(), at.clone(), at.clone());
        let selected = c.selected;
        let resize = cx.t("memo.resize");
        let grip = div()
            .id("memo-corner")
            .debug_selector(move || format!("memo-corner-{i}"))
            .absolute()
            .bottom_0()
            .size(px(18.0))
            .map(|d| if vertical { d.left_0().cursor_nesw_resize() } else { d.right_0().cursor_nwse_resize() })
            .opacity(if focused { 1.0 } else { 0.0 })
            .group_hover(group.clone(), |d| d.opacity(1.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, ev: &MouseDownEvent, window, cx| {
                    ws.touch(&touched, ev.position, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_drag(PulledMemo(pulled.clone()), |_, _, _, cx| cx.new(|_| Empty))
            .on_click(cx.listener(move |ws, ev: &ClickEvent, _, cx| {
                if ev.click_count() == 2 {
                    ws.size_by_itself(&pulled, cx);
                }
            }))
            .tooltip(move |w, cx| widgets::tooltip(resize.clone(), cx).build(w, cx))
            .child(corner(vertical, c.faint));
        let pressed = at.clone();
        sheet(place(div()), Lift::Slip, focused, c)
            .id(("slip", key))
            .debug_selector(move || format!("slip-{i}"))
            .role(Role::Group)
            .aria_label(cx.t_args("memo.of", &[("title", &slip.title)]))
            .track_focus(&whole)
            .group(group)
            .occlude()
            .flex()
            .flex_col()
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, ev: &MouseDownEvent, window, cx| ws.touch(&pressed, ev.position, window, cx)),
            )
            .on_drag(CarriedMemo(at), |_, _, _, cx| cx.new(|_| Empty))
            .drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(selected))
            .on_drop(cx.listener(move |ws, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                ws.inspector.update(cx, |i, cx| i.attach(&onto, files.paths().to_vec(), cx));
            }))
            .capture_action(cx.listener(|ws, _: &Escape, window, cx| {
                // Back to the word the writer left.
                cx.stop_propagation();
                ws.restore_focus(window, cx);
            }))
            .child(head)
            .child(paper)
            .child(grip)
            .into_any_element()
    }

    /// The strip along the top, by which a slip is moved, and its buttons.
    fn strip(&self, slip: &Slip, strip: FocusHandle, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        let lang = cx.lang();
        let i = slip.at.index;
        let act = Self::memo_actor(&slip.at, cx);
        let button = |id: &'static str, icon: Icon, key: &str, what: MemoAct| {
            let act = act.clone();
            widgets::mini_icon(id)
                .debug_selector(move || format!("{id}-{i}"))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    act(what, window, cx);
                })
                .icon_tip(icon, lang.t(key))
        };
        let (moved, pressed, keyed) = (lang.t("memo.move"), slip.at.clone(), slip.at.clone());
        let (own, input) = (strip.clone(), slip.written.input.clone());
        let several = self.state.memos.iter().filter(|o| !o.tucked).count() > 1;
        let (accent, menu_act) = (c.accent, act.clone());
        let buttons = div()
            .flex()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(button("slip-attach", AssetIcon::ImagePlus.into(), "inspector.attach", MemoAct::AddImage))
            .child(button("slip-tuck", Icon::empty().path(crate::app::TUCK), "memo.tuck", MemoAct::Tuck))
            .child(button("slip-home", AssetIcon::X.into(), "memo.home", MemoAct::Home));
        div()
            .id("memo-strip")
            .debug_selector(move || format!("memo-strip-{i}"))
            .role(Role::Button)
            .aria_label(lang.t_args("memo.move_of", &[("title", &slip.title)]))
            .aria_description(moved.clone())
            .track_focus(&strip)
            .flex_none()
            .h(px(STRIP))
            .flex()
            .items_center()
            .px(px(2.0))
            .rounded_t(px(2.0))
            .bg(c.memo_top)
            .border_b_2()
            .border_color(c.memo_top)
            .focus_visible(move |d| d.border_color(accent))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, ev: &MouseDownEvent, window, cx| ws.touch(&pressed, ev.position, window, cx)),
            )
            .on_key_down(cx.listener(move |ws, ev: &KeyDownEvent, window, cx| {
                let keys = &ev.keystroke.modifiers;
                if !own.is_focused(window) || keys.control || keys.alt || keys.platform {
                    return;
                }
                let way = match ev.keystroke.key.as_str() {
                    "left" => (-1.0, 0.0),
                    "right" => (1.0, 0.0),
                    "up" => (0.0, -1.0),
                    "down" => (0.0, 1.0),
                    "enter" => {
                        cx.stop_propagation();
                        return input.update(cx, |s, cx| s.focus(window, cx));
                    }
                    "escape" => {
                        cx.stop_propagation();
                        return ws.restore_focus(window, cx);
                    }
                    _ => return,
                };
                cx.stop_propagation();
                ws.nudge(&keyed, way, keys.shift, cx);
            }))
            .child(
                div()
                    .id("memo-hold")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .tooltip(move |w, cx| widgets::tooltip(moved.clone(), cx).build(w, cx))
                    .child(hold(&c)),
            )
            .child(buttons)
            .context_menu(move |menu, _, cx| memo_menu(menu, Some(false), several, cx.lang(), menu_act.clone()))
            .into_any_element()
    }

    /// Whose memo it is. A press shows that page in the details.
    fn source(&self, slip: &Slip, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = chrome(cx);
        let i = slip.at.index;
        let label = cx.t_args("memo.source", &[("title", &slip.title)]);
        let (tip, item, hover, ink) = (label.clone(), slip.at.item.clone(), c.hover, c.fg);
        div()
            .id("memo-source")
            .debug_selector(move || format!("memo-source-{i}"))
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .rounded(px(2.0))
            .text_color(c.muted)
            .hover(move |d| d.bg(hover).text_color(ink))
            .focus_visible(move |d| d.bg(hover).text_color(ink))
            .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
            .on_click(cx.listener(move |ws, _, window, cx| {
                cx.stop_propagation();
                ws.open_note(ws.active, &item, &[], window, cx);
            }))
    }

    /// The writing in columns, with the pictures after it on the left. It is
    /// scrolled here, since nothing else scrolls from right to left.
    fn paper_in_columns(
        &mut self,
        slip: &Slip,
        c: &Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = &slip.written.input;
        let (key, length) = (input.entity_id(), column(slip.rect.h));
        let set = self.slips.sets.of(input, WritingMode::Vertical, length, cx);
        let pictures = &slip.written.pictures;
        let all = set.width() + pictures.len() as f32 * (PICTURE + PICTURE_GAP);
        let view = (slip.rect.w - PAPER * 2.0 - SOURCE).max(1.0);
        let most = (all - view).max(0.0);
        let state = input.read(cx);
        let (caret, picked) = (state.cursor(), !state.selected_range().is_empty());
        let hands = self.hands(key, cx);
        // A slip just taken out shows its beginning, or what a search found.
        let moved = hands.caret.map_or(picked, |was| was != caret);
        hands.caret = Some(caret);
        if moved {
            let from = set.caret(caret).0 as f32 * LINE;
            hands.scrolled = hands.scrolled.min(from).max(from + LINE - view);
        }
        hands.scrolled = hands.scrolled.clamp(0.0, most);
        let (scrolled, picking) = (hands.scrolled, hands.picking.clone());

        let label = SharedString::from(cx.t_args("memo.of", &[("title", &slip.title)]));
        let field = columns::field(input, set, label, picking, c, window, cx);
        let act = Self::memo_actor(&slip.at, cx);
        let lang = cx.lang();
        let pictures = pictures.iter().enumerate().map(|(i, p)| {
            let size = picture_height(p, length);
            pinned(p, i, c, act.clone(), lang).w(px(PICTURE)).h(px(size)).mr(px(PICTURE_GAP))
        });
        let writing = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-scrolled))
            .w(px(all))
            .flex()
            .flex_row_reverse()
            .items_start()
            .child(field)
            .children(pictures);
        let source = self.source(slip, cx).absolute().top_0().bottom_0().right_0().w(px(20.0)).overflow_hidden();
        let clear = c.memo.opacity(0.0);
        let fade = (scrolled + 4.0 < most && !c.eink).then(|| {
            let shade = linear_gradient(90.0, linear_color_stop(c.memo, 0.0), linear_color_stop(clear, 1.0));
            div().absolute().top_0().bottom_0().left_0().w(px(FADE)).bg(shade)
        });
        let written = input.clone();
        div()
            .id("memo-paper")
            .flex_1()
            .min_h_0()
            .p(px(PAPER))
            .on_click(cx.listener(move |_, _, window, cx| written.update(cx, |s, cx| s.focus(window, cx))))
            .on_scroll(cx.listener(move |ws, ev: &ScrollEvent, _, cx| {
                let by = ev.delta.pixel_delta(px(LINE));
                // The wheel goes on through the text, and a sideways swipe
                // takes the paper along.
                let by = if by.y.abs() > by.x.abs() { -by.y } else { by.x };
                let hands = ws.hands(key, cx);
                let to = (hands.scrolled + by.as_f32()).clamp(0.0, most);
                if to != hands.scrolled {
                    hands.scrolled = to;
                    cx.notify();
                }
                if most > 0.0 {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .relative()
                    .size_full()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .right(px(SOURCE))
                            .overflow_hidden()
                            .child(writing)
                            .children(fade),
                    )
                    .child(source.child(source_in_columns(&slip.title, c.muted))),
            )
            .children((most > 4.0).then(|| gauge(true, all, view, scrolled, c)))
            .into_any_element()
    }

    /// The writing in lines, with the pictures below it.
    fn paper_in_lines(&mut self, slip: &Slip, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let input = &slip.written.input;
        let scroll = self.hands(input.entity_id(), cx).scroll.clone();
        let view = (slip.rect.h - STRIP - PAPER * 2.0 - SOURCE).max(LINE);
        // The field scrolls by itself to keep the caret in view, which it can
        // only do within lines that are.
        let rows = (view / LINE).floor() as usize;
        self.inspector.update(cx, |i, cx| i.fit_memo(&slip.at, rows, cx));
        let label = cx.t_args("memo.of", &[("title", &slip.title)]);
        let act = Self::memo_actor(&slip.at, cx);
        let lang = cx.lang();
        let pictures = slip.written.pictures.iter().enumerate().map(|(i, p)| {
            pinned(p, i, c, act.clone(), lang).mt(px(PICTURE_GAP)).w_full().aspect_ratio(1.0 / p.tall)
        });
        let (at, most) = (-scroll.offset().y.as_f32(), scroll.max_offset().y.as_f32());
        let clear = c.memo.opacity(0.0);
        let fade = (at + 4.0 < most && !c.eink).then(|| {
            let shade = linear_gradient(0.0, linear_color_stop(c.memo, 0.0), linear_color_stop(clear, 1.0));
            div().absolute().left_0().right_0().bottom_0().h(px(FADE)).bg(shade)
        });
        let written = input.clone();
        let text = div()
            .cursor_text()
            // Dragging along the words selects them.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(writing(input, label, cx));
        div()
            .id("memo-paper")
            .flex_1()
            .min_h_0()
            .p(px(PAPER))
            .flex()
            .flex_col()
            .on_click(cx.listener(move |_, _, window, cx| written.update(cx, |s, cx| s.focus(window, cx))))
            .child(
                self.source(slip, cx)
                    .flex_none()
                    .h(px(20.0))
                    .mb(px(SOURCE - 20.0))
                    .ui_count()
                    .line_height(px(20.0))
                    .truncate()
                    .child(slip.title.clone()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("memo-writing")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(text)
                            .children(pictures),
                    )
                    .children(fade),
            )
            .children((most > 4.0).then(|| gauge(false, view + most, view, at, c)))
            .into_any_element()
    }

    /// A slip to look at only, filling its box: the one in the hand, and what
    /// shows of one that has turned to glass.
    fn still(&self, slip: &Slip, vertical: bool, c: &Chrome, cx: &App) -> Div {
        let text = slip.text(cx);
        let hands = self.slips.hands.get(&slip.written.input.entity_id());
        let pictures = &slip.written.pictures;
        let head = div().flex_none().h(px(STRIP)).flex().items_center().px(px(2.0)).bg(c.memo_top).child(hold(c));
        let whole = div().size_full().flex().flex_col().overflow_hidden().child(head);
        if vertical {
            let length = column(slip.rect.h);
            let width = self.slips.sets.of(&slip.written.input, WritingMode::Vertical, length, cx).width();
            let scrolled = hands.map_or(0.0, |h| h.scrolled);
            let pictures = pictures
                .iter()
                .map(|p| picture(p, c).w(px(PICTURE)).h(px(picture_height(p, length))).mr(px(PICTURE_GAP)));
            let writing = div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-scrolled))
                .flex()
                .flex_row_reverse()
                .items_start()
                .child(columns::read(&text, c.fg).w(px(width)).h(px(length)))
                .children(pictures);
            let paper = div()
                .relative()
                .size_full()
                .child(
                    div().absolute().top_0().bottom_0().right_0().w(px(20.0)).overflow_hidden().child(
                        source_in_columns(&slip.title, c.muted),
                    ),
                )
                .child(
                    div().absolute().top_0().bottom_0().left_0().right(px(SOURCE)).overflow_hidden().child(writing),
                );
            return whole.child(div().flex_1().min_h_0().p(px(PAPER)).child(paper));
        }
        let top = hands.map_or(px(0.0), |h| h.scroll.offset().y);
        let pictures =
            pictures.iter().map(|p| picture(p, c).mt(px(PICTURE_GAP)).w_full().aspect_ratio(1.0 / p.tall));
        let source = div().flex_none().h(px(SOURCE)).ui_count().line_height(px(20.0)).text_color(c.muted).truncate();
        let words = div().ui_list().line_height(px(LINE)).face(Typeface::Pencil, cx).child(text);
        let writing = div().absolute().left_0().right_0().top(top).child(words).children(pictures);
        whole.child(
            div()
                .flex_1()
                .min_h_0()
                .p(px(PAPER))
                .flex()
                .flex_col()
                .child(source.child(slip.title.clone()))
                .child(div().relative().flex_1().min_h_0().overflow_hidden().child(writing)),
        )
    }

    /// The slip in the hand. Over the page it goes from line to line; over
    /// the band and the details it is pale, since it goes in there.
    fn render_carried(&self, mode: WritingMode, c: &Chrome, cx: &App) -> Option<AnyElement> {
        let held = self.slips.held.as_ref()?;
        let (_, mut rect) = self.carried(mode, cx)?;
        if held.over == Over::Page {
            (rect.x, rect.y) = self.slips.desk.settle((rect.w, rect.h), (rect.x, rect.y));
        }
        let vertical = mode == WritingMode::Vertical;
        let slip = self.slip_of(&held.memo, rect, cx)?;
        let paper = sheet(div(), Lift::Held, false, c)
            .debug_selector(|| "memo-held".into())
            .absolute()
            .top(px(rect.y))
            .map(|d| if vertical { d.right(px(rect.x)) } else { d.left(px(rect.x)) })
            .w(px(rect.w))
            .h(px(rect.h))
            .when(held.over != Over::Page && !c.eink, |d| d.opacity(0.35))
            .child(self.still(&slip, vertical, c, cx));
        Some(deferred(paper).with_priority(1).into_any_element())
    }
}
