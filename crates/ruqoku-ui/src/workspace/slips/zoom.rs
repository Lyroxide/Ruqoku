use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::{
    Bounds, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, RenderImage, Role, ScrollEvent,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, Window, black, div, img, prelude::*, px,
};

use ruqoku_core::images::{self, DISPLAY_PIXELS, ImageError};
use ruqoku_core::project::ImageSource;
use ruqoku_editor::Translate;
use ruqoku_editor::actions::{ZoomIn, ZoomOut, ZoomReset};
use ruqoku_editor::keymap::context::EDITOR;

use crate::actions::CloseFind;
use crate::inspector::{Lift, sheet};
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

const BUTTON_FACTOR: f32 = 1.4;
const WHEEL_FACTOR: f32 = 1.15;
const LARGEST: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    scale: f32,
    x: f32,
    y: f32,
}

fn fit((w, h): (f32, f32), room: (f32, f32)) -> f32 {
    ((room.0 - 80.0) / w.max(1.0)).min((room.1 - 90.0) / h.max(1.0)).clamp(0.01, 4.0)
}

impl Look {
    fn fitted(scale: f32) -> Self {
        Look { scale, x: 0.0, y: 0.0 }
    }

    fn closer(self, by: f32, at: (f32, f32), fit: f32) -> Self {
        let scale = (self.scale * by).min(LARGEST).max(fit * 0.5);
        let k = scale / self.scale;
        Look { scale, x: at.0 - (at.0 - self.x) * k, y: at.1 - (at.1 - self.y) * k }
    }

    fn covers(self, (w, h): (f32, f32), at: (f32, f32)) -> bool {
        (at.0 - self.x).abs() <= w * self.scale / 2.0 && (at.1 - self.y).abs() <= h * self.scale / 2.0
    }
}

enum Load {
    Reading,
    Shown { image: Arc<RenderImage>, size: (f32, f32) },
    Failed(ImageError),
}

struct Press {
    at: Point<Pixels>,
    ready: bool,
    moved: bool,
}

impl Press {
    fn pan(&mut self, to: Point<Pixels>, current: Option<Look>) -> Option<Look> {
        let by = to - self.at;
        self.moved |= by.x.as_f32().hypot(by.y.as_f32()) > 4.0;
        if !self.ready || !self.moved {
            return None;
        }
        let mut look = current?;
        self.at = to;
        look.x += by.x.as_f32();
        look.y += by.y.as_f32();
        Some(look)
    }
}

pub(super) struct Closed;

pub(super) struct Zoom {
    focus: FocusHandle,
    load: Load,
    look: Option<Look>,
    room: Rc<Cell<Bounds<Pixels>>>,
    press: Option<Press>,
    _reading: Task<()>,
    _release: Subscription,
}

impl EventEmitter<Closed> for Zoom {}

impl Focusable for Zoom {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

fn read(source: ImageSource) -> Result<(RenderImage, (f32, f32)), ImageError> {
    let picture = images::decode(&source.read()?, DISPLAY_PIXELS)?;
    let (image, size, reduced_from) = crate::image_view::render_image(picture).ok_or(ImageError::Damaged)?;
    let (w, h) = reduced_from.unwrap_or(size);
    Ok((image, (w as f32, h as f32)))
}

impl Zoom {
    pub fn new(source: ImageSource, cx: &mut Context<Self>) -> Self {
        let picture = cx.background_spawn(async move { read(source) });
        let reading = cx.spawn(async move |this, cx| {
            let picture = picture.await;
            let _ = this.update(cx, |z: &mut Zoom, cx| {
                z.load = match picture {
                    Ok((image, size)) => Load::Shown { image: Arc::new(image), size },
                    Err(e) => Load::Failed(e),
                };
                cx.notify();
            });
        });
        let release = cx.on_release(|z: &mut Self, cx| {
            if let Load::Shown { image, .. } = &z.load {
                cx.drop_image(image.clone(), None);
            }
        });
        Zoom {
            focus: cx.focus_handle(),
            load: Load::Reading,
            look: None,
            room: Rc::default(),
            press: None,
            _reading: reading,
            _release: release,
        }
    }

    fn size(&self) -> Option<(f32, f32)> {
        match self.load {
            Load::Shown { size, .. } => Some(size),
            _ => None,
        }
    }

    fn fit(&self) -> Option<f32> {
        let room = self.room.get().size;
        Some(fit(self.size()?, (room.width.as_f32(), room.height.as_f32())))
    }

    fn look(&self) -> Option<Look> {
        let fit = self.fit()?;
        Some(self.look.unwrap_or(Look::fitted(fit)))
    }

    fn off_middle(&self, at: Point<Pixels>) -> (f32, f32) {
        let away = at - self.room.get().center();
        (away.x.as_f32(), away.y.as_f32())
    }

    fn closer(&mut self, by: f32, at: (f32, f32), cx: &mut Context<Self>) {
        if let (Some(look), Some(fit)) = (self.look(), self.fit()) {
            self.look = Some(look.closer(by, at, fit));
            cx.notify();
        }
    }

    fn scroll(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let notches = ev.delta.pixel_delta(px(20.0)).y.as_f32() / 60.0;
        if notches != 0.0 {
            self.closer(WHEEL_FACTOR.powf(notches.clamp(-2.0, 2.0)), self.off_middle(ev.position), cx);
        }
    }

    fn drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            self.press = None;
            return;
        }
        let current = self.look();
        if let Some(next) = self.press.as_mut().and_then(|p| p.pan(ev.position, current)) {
            self.look = Some(next);
            cx.notify();
        }
    }

    fn let_go(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else { return };
        let at = self.off_middle(ev.position);
        let beside = self.look().zip(self.size()).is_none_or(|(look, size)| !look.covers(size, at));
        if !press.moved && beside {
            cx.emit(Closed);
        }
    }
}

impl Render for Zoom {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let lang = cx.lang();
        let look = self.look();
        let room = self.room.clone();
        let measure = widgets::measure(cx.entity_id(), move |b, _| room.replace(b) != b);
        let shown = match (&self.load, look) {
            (Load::Failed(e), _) => Some(widgets::readout("memo-zoom-error", e.message(lang), true).into_any_element()),
            (Load::Shown { image, size }, Some(look)) => {
                let (w, h) = (size.0 * look.scale, size.1 * look.scale);
                let room = self.room.get().size;
                let shade = c.dark.then(|| div().absolute().inset_0().bg(black().opacity(0.14)));
                let picture = img(image.clone())
                    .grayscale(c.eink)
                    .debug_selector(|| "memo-zoom-picture".into())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(gpui_kit::ObjectFit::Fill);
                let at = |room: Pixels, length: f32, off: f32| px((room.as_f32() - length) / 2.0 + off);
                Some(
                    sheet(div(), Lift::Held, false, &c)
                        .absolute()
                        .left(at(room.width, w, look.x))
                        .top(at(room.height, h, look.y))
                        .w(px(w))
                        .h(px(h))
                        .child(picture)
                        .children(shade)
                        .into_any_element(),
                )
            }
            _ => None,
        };
        let percent = look.map(|l| format!("{}%", (l.scale * window.scale_factor() * 100.0).round()));
        let bar = widgets::lifted(div(), &c)
            .absolute()
            .top(px(12.0))
            .right(px(14.0))
            .p(px(3.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                widgets::bar_icon("memo-zoom-out")
                    .on_click(cx.listener(|z, _, _, cx| z.closer(1.0 / BUTTON_FACTOR, (0.0, 0.0), cx)))
                    .icon_tip(AssetIcon::ZoomOut, lang.t("book.zoom_out")),
            )
            .child(
                div().min_w(px(50.0)).text_center().ui_small().child(
                    widgets::readout("memo-zoom-size", percent.unwrap_or_default(), false),
                ),
            )
            .child(
                widgets::bar_icon("memo-zoom-in")
                    .on_click(cx.listener(|z, _, _, cx| z.closer(BUTTON_FACTOR, (0.0, 0.0), cx)))
                    .icon_tip(AssetIcon::ZoomIn, lang.t("book.zoom_in")),
            )
            .child(
                widgets::bar_icon("memo-zoom-close")
                    .debug_selector(|| "memo-zoom-close".into())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed)))
                    .icon_tip(AssetIcon::X, lang.t("common.close")),
            );
        div()
            .id("memo-zoom")
            .debug_selector(|| "memo-zoom".into())
            .role(Role::Dialog)
            .aria_label(lang.t("memo.image"))
            .key_context(EDITOR)
            .track_focus(&self.focus)
            .on_action(cx.listener(|z, _: &ZoomIn, _, cx| z.closer(BUTTON_FACTOR, (0.0, 0.0), cx)))
            .on_action(cx.listener(|z, _: &ZoomOut, _, cx| z.closer(1.0 / BUTTON_FACTOR, (0.0, 0.0), cx)))
            .on_action(cx.listener(|z, _: &ZoomReset, _, cx| {
                z.look = None;
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &CloseFind, _, cx| cx.emit(Closed)))
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(c.bg.opacity(0.88))
            .text_color(c.fg)
            .ui_body()
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|z, ev: &MouseDownEvent, _, _| {
                    z.press = Some(Press { at: ev.position, ready: z.size().is_some(), moved: false });
                }),
            )
            .on_mouse_move(cx.listener(|z, ev: &MouseMoveEvent, _, cx| z.drag(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|z, ev: &MouseUpEvent, _, cx| z.let_go(ev, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|z, _: &MouseUpEvent, _, _| z.press = None))
            .on_scroll(cx.listener(|z, ev: &ScrollEvent, _, cx| z.scroll(ev, cx)))
            .child(measure)
            .children(shown)
            .child(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fills_the_room_but_is_not_blown_up_without_end() {
        assert_eq!(fit((1000.0, 500.0), (580.0, 890.0)), 0.5);
        assert_eq!(fit((500.0, 1000.0), (880.0, 590.0)), 0.5);
        assert_eq!(fit((10.0, 10.0), (900.0, 900.0)), 4.0);
        assert!(fit((1000.0, 500.0), (0.0, 0.0)) > 0.0, "before the room is measured");
    }

    #[test]
    fn going_closer_keeps_what_is_under_the_pointer() {
        let look = Look::fitted(0.5).closer(2.0, (100.0, -40.0), 0.5);
        assert_eq!(look, Look { scale: 1.0, x: -100.0, y: 40.0 });
        assert!(look.covers((600.0, 600.0), (100.0, -40.0)));
        assert_eq!(look.closer(100.0, (0.0, 0.0), 0.5).scale, LARGEST);
        assert_eq!(look.closer(0.001, (0.0, 0.0), 0.5).scale, 0.25);
    }

    #[test]
    fn panning_follows_zoom_and_never_takes_a_size_from_an_unloaded_image() {
        let at = |x| gpui_kit::point(px(x), px(5.0));
        let fit = Look::fitted(0.25);
        let mut press = Press { at: at(0.0), ready: false, moved: false };
        assert_eq!(press.pan(at(10.0), None), None);
        assert!(press.moved);
        assert_eq!(press.pan(at(12.0), Some(fit)), None);

        let mut press = Press { at: at(0.0), ready: true, moved: false };
        assert_eq!(press.pan(at(1.0), Some(fit)), None);
        let moved = press.pan(at(10.0), Some(fit)).unwrap();
        let zoomed = moved.closer(2.0, (0.0, 0.0), fit.scale);
        assert_eq!(press.pan(at(20.0), Some(zoomed)), Some(Look { x: 30.0, ..zoomed }));
        assert_eq!(press.pan(at(22.0), Some(fit)), Some(Look { x: 2.0, ..fit }));
    }

    #[test]
    fn a_click_beside_the_picture_is_told_from_one_on_it() {
        let look = Look { scale: 0.5, x: 10.0, y: 0.0 };
        assert!(look.covers((200.0, 100.0), (59.0, 24.0)));
        assert!(!look.covers((200.0, 100.0), (61.0, 0.0)));
        assert!(!look.covers((200.0, 100.0), (0.0, 26.0)));
    }
}
