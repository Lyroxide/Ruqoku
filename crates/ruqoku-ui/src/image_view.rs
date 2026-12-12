//! The image viewer (§12.2): an image item's picture, fitted to the pane or
//! zoomed and panned, turned in quarter turns for viewing only (RS-3).

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, PathPromptOptions, PinchEvent, Pixels, Point, Render,
    RenderImage, Role, ScrollEvent, StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, div,
    img, point, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::images::{self, DISPLAY_PIXELS, ImageError, ImageFormat, Picture};
use ruqoku_core::project::{ImageSource, ItemId, NewImage};
use ruqoku_editor::Translate;
use ruqoku_editor::actions::{ZoomIn, ZoomOut, ZoomReset};
use ruqoku_editor::keymap::context::EDITOR;

use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel};
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

/// The zoom range, as device pixels per pixel of the picture.
const ZOOM_RANGE: (f32, f32) = (0.02, 32.0);
/// What one step of the zoom keys and buttons multiplies the zoom by.
const ZOOM_STEP: f32 = 1.25;

enum Load {
    Loading,
    Shown(Shown),
    /// The picture cannot be shown. Only a linked file that is missing can
    /// be located again (RS-2).
    Failed { error: ImageError, linked: bool },
}

/// A decoded picture, in memory while the viewer shows it (RS-5).
struct Shown {
    image: Arc<RenderImage>,
    /// The bitmap's size, as it is turned.
    size: (u32, u32),
    /// The picture's own size, as it is turned, when it is shown reduced (RS-5).
    reduced_from: Option<(u32, u32)>,
    format: ImageFormat,
    /// The quarter turns the bitmap has, clockwise.
    turns: u8,
}

impl Shown {
    /// The picture's own size, as it is turned.
    fn full(&self) -> (f32, f32) {
        let (w, h) = self.reduced_from.unwrap_or(self.size);
        (w as f32, h as f32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom {
    /// Fitted to the pane, never larger than actual size (RS-3).
    Fit,
    /// Device pixels per pixel of the picture: 1.0 is actual size.
    Scale(f32),
}

/// How the picture is viewed. None of it is saved (RS-3).
struct ViewState {
    zoom: Zoom,
    /// Where the picture's centre is from the viewport's, in logical pixels.
    pan: Point<f32>,
    /// The quarter turns wanted, clockwise.
    turns: u8,
}

/// Where the picture is drawn this frame.
struct Geometry {
    /// Device pixels per pixel of the picture.
    zoom: f32,
    /// The picture's size on screen, in logical pixels.
    shown: (f32, f32),
    viewport: Bounds<Pixels>,
}

impl Geometry {
    fn viewport_size(&self) -> (f32, f32) {
        (self.viewport.size.width.as_f32(), self.viewport.size.height.as_f32())
    }

    fn from_centre(&self, p: Point<Pixels>) -> Point<f32> {
        let c = self.viewport.center();
        point((p.x - c.x).as_f32(), (p.y - c.y).as_f32())
    }
}

pub struct ImageView {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    item: ItemId,
    focus: FocusHandle,
    load: Load,
    view: ViewState,
    /// The decode or turn under way; a new one replaces it.
    work: Option<Task<()>>,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    /// The window's scale factor when last drawn.
    scale_factor: f32,
    dragging: Option<Point<Pixels>>,
    _subs: Vec<Subscription>,
}

impl Focusable for ImageView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<()> for ImageView {}

impl ImageView {
    pub fn new(project: Entity<ProjectModel>, notices: Entity<Notices>, item: ItemId, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.subscribe(&project, |this: &mut Self, _, ev: &ProjectEvent, cx| {
                if matches!(ev, ProjectEvent::PictureChanged(id) if *id == this.item) {
                    this.reload(cx);
                }
            }),
            // RS-5: the decoded picture goes with the viewer, when its pane
            // closes or shows something else.
            cx.on_release(|this: &mut Self, cx| {
                if let Load::Shown(s) = std::mem::replace(&mut this.load, Load::Loading) {
                    cx.drop_image(s.image, None);
                }
            }),
        ];
        let mut view = ImageView {
            project,
            notices,
            item,
            focus: cx.focus_handle(),
            load: Load::Loading,
            view: ViewState { zoom: Zoom::Fit, pan: point(0.0, 0.0), turns: 0 },
            work: None,
            viewport: Rc::new(Cell::new(Bounds::default())),
            scale_factor: 1.0,
            dragging: None,
            _subs: subs,
        };
        view.reload(cx);
        view
    }

    pub fn item(&self) -> &ItemId {
        &self.item
    }

    /// Whether the picture is on screen, rather than on its way or refused.
    pub fn is_shown(&self) -> bool {
        matches!(self.load, Load::Shown(_))
    }

    /// Why the picture cannot be shown, and whether "Locate…" is offered.
    pub fn failure(&self) -> Option<(ImageError, bool)> {
        match self.load {
            Load::Failed { error, linked } => Some((error, linked && error == ImageError::Missing)),
            _ => None,
        }
    }

    /// The picture's size as it is turned, and the size it was reduced from.
    pub fn picture_size(&self) -> Option<((u32, u32), Option<(u32, u32)>)> {
        match &self.load {
            Load::Shown(s) => Some((s.size, s.reduced_from)),
            _ => None,
        }
    }

    /// Reads the picture again, the turns kept. What is shown stays until
    /// the new one is ready.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let source = self.project.read(cx).project().image_source(&self.item);
        let turns = self.view.turns;
        let decoded = cx.background_spawn(async move { decode(source, turns) });
        self.work = Some(cx.spawn(async move |this, cx| {
            let decoded = decoded.await;
            let _ = this.update(cx, |v, cx| {
                v.work = None;
                v.show(decoded.map_or_else(|(error, linked)| Load::Failed { error, linked }, Load::Shown), cx);
                v.settle_turns(cx);
            });
        }));
    }

    fn show(&mut self, load: Load, cx: &mut Context<Self>) {
        let fresh = !matches!(self.load, Load::Shown(_));
        if let Load::Shown(old) = std::mem::replace(&mut self.load, load) {
            cx.drop_image(old.image, None);
        }
        if fresh {
            self.view.pan = point(0.0, 0.0);
        }
        self.clamp();
        cx.notify();
    }

    /// Turns the bitmap to the turns wanted, once nothing else is under way.
    fn settle_turns(&mut self, cx: &mut Context<Self>) {
        let Load::Shown(s) = &self.load else { return };
        let by = turn_between(s.turns, self.view.turns);
        if by == 0 || self.work.is_some() {
            return;
        }
        let (image, size, reduced_from, format, turns) = (s.image.clone(), s.size, s.reduced_from, s.format, s.turns);
        let turned = cx.background_spawn(async move { turn_bitmap(&image, size, reduced_from, by) });
        self.work = Some(cx.spawn(async move |this, cx| {
            let turned = turned.await;
            let _ = this.update(cx, |v, cx| {
                v.work = None;
                if let Some((image, size, reduced_from)) = turned {
                    let turns = (turns + by) % 4;
                    v.view.pan = point(0.0, 0.0);
                    v.show(Load::Shown(Shown { image: Arc::new(image), size, reduced_from, format, turns }), cx);
                }
                v.settle_turns(cx);
            });
        }));
    }

    /// Turns the picture a quarter turn for viewing (RS-3).
    pub fn rotate(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        self.view.turns = quarter_turn(self.view.turns, clockwise);
        self.settle_turns(cx);
        cx.notify();
    }

    /// Fits the picture to the pane (RS-3).
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.view.zoom = Zoom::Fit;
        self.view.pan = point(0.0, 0.0);
        cx.notify();
    }

    /// One pixel of the picture to one pixel of the screen (RS-3).
    pub fn actual_size(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.geometry() {
            self.zoom_at(None, 1.0 / g.zoom, cx);
        }
    }

    /// Zooms by `factor`, keeping still the point of the picture under
    /// `at`, or under the viewport's centre (RS-3).
    pub fn zoom_at(&mut self, at: Option<Point<Pixels>>, factor: f32, cx: &mut Context<Self>) {
        let Some(g) = self.geometry() else { return };
        let to = (g.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        let at = at.map_or(point(0.0, 0.0), |p| g.from_centre(p));
        self.view.pan = zoom_about(self.view.pan, at, g.zoom, to);
        self.view.zoom = Zoom::Scale(to);
        self.clamp();
        cx.notify();
    }

    /// The zoom, as device pixels per pixel of the picture.
    pub fn zoom(&self) -> Option<f32> {
        self.geometry().map(|g| g.zoom)
    }

    fn clamp(&mut self) {
        if let Some(g) = self.geometry() {
            self.view.pan = clamp_pan(self.view.pan, g.shown, g.viewport_size());
        }
    }

    fn geometry(&self) -> Option<Geometry> {
        let Load::Shown(s) = &self.load else { return None };
        let viewport = self.viewport.get();
        let k = self.scale_factor;
        let (vw, vh) = (viewport.size.width.as_f32(), viewport.size.height.as_f32());
        if vw <= 0.0 || vh <= 0.0 {
            return None;
        }
        let full = s.full();
        // A fitted picture keeps a margin, so its frame shows it as an
        // object lying on the canvas rather than a band across it.
        let (fw, fh) = ((vw - 2.0 * FIT_MARGIN).max(1.0), (vh - 2.0 * FIT_MARGIN).max(1.0));
        let zoom = match self.view.zoom {
            Zoom::Fit => fit_zoom(full, (fw * k, fh * k)),
            Zoom::Scale(z) => z,
        };
        Some(Geometry { zoom, shown: (full.0 * zoom / k, full.1 * zoom / k), viewport })
    }

    fn drag_to(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(from) = self.dragging else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.dragging = None;
            return;
        }
        self.dragging = Some(ev.position);
        let d = ev.position - from;
        self.view.pan = point(self.view.pan.x + d.x.as_f32(), self.view.pan.y + d.y.as_f32());
        self.clamp();
        cx.notify();
    }

    fn scroll(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let dy = ev.delta.pixel_delta(px(20.0)).y.as_f32();
        if dy.abs() > 0.01 {
            self.zoom_at(Some(ev.position), (1.0 + dy * 0.004).clamp(0.7, 1.4), cx);
        }
    }

    /// "Locate…" (RS-2): the writer picks the file a linked picture moved to.
    fn locate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("image.locate_pick").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |v, cx| v.relink(path, cx));
            }
        })
        .detach();
    }

    /// Links the picture to `path` once it proves to be one (RS-2, RS-5).
    /// Undoable in the tree.
    pub fn relink(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let checked = cx.background_spawn({
            let path = path.clone();
            async move { NewImage::from_file(&path, true).map(drop) }
        });
        cx.spawn(async move |this, cx| {
            let checked = checked.await;
            let _ = this.update(cx, |v, cx| v.finish_relink(path, checked, cx));
        })
        .detach();
    }

    fn finish_relink(&mut self, path: PathBuf, checked: Result<(), ImageError>, cx: &mut Context<Self>) {
        let lang = cx.lang();
        if let Err(e) = checked {
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let msg = lang.t_args("image.locate_failed", &[("file", &file), ("error", &e.message(lang))]);
            self.notices.update(cx, |n, cx| n.error(msg, cx));
            return;
        }
        let item = self.item.clone();
        let before = self.project.read(cx).project().item(&item).and_then(|it| it.image.clone());
        match self.project.update(cx, |m, cx| m.command(cx, |p| p.relink_image(&item, &path))) {
            Ok(()) if self.project.read(cx).project().item(&item).and_then(|it| it.image.clone()) == before => {
                self.project.update(cx, |m, cx| m.picture_changed(item, cx))
            }
            Ok(()) => {}
            Err(e) => self.notices.update(cx, |n, cx| n.text(lang.t(e.key()), cx)),
        }
    }

    fn open_in_system_viewer(&mut self, cx: &mut Context<Self>) {
        if let Some(source) = self.project.read(cx).project().image_source(&self.item) {
            cx.open_with_system(&source.path);
        }
    }

    /// What the status bar says of the picture: its format, its own
    /// size and the zoom.
    pub fn summary(&self) -> Vec<String> {
        let Load::Shown(s) = &self.load else { return Vec::new() };
        let (w, h) = s.reduced_from.unwrap_or(s.size);
        let mut out = vec![format_name(s.format).to_string(), pixel_size(w, h)];
        out.extend(self.geometry().map(|g| percent(g.zoom)));
        out
    }

    /// The picture's controls, which sit in the pane's header with the
    /// other views' controls rather than in a bar of their own; `None`
    /// until there is a picture.
    /// The zoom pair, the zoom it stands at and rotation for the pane
    /// header; `active` inks the chosen zoom in the accent, as only the
    /// active pane's controls are.
    pub fn header_controls(&self, active: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.is_shown() {
            return None;
        }
        let lang = cx.lang();
        let c = chrome(cx);
        let fit = self.view.zoom == Zoom::Fit;
        let zoom = self.geometry().map(|g| g.zoom);
        let actual = zoom.is_some_and(|z| (z - 1.0).abs() < 0.001);
        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                widgets::segment_track(&c)
                    .id("image-zoom")
                    .role(Role::RadioGroup)
                    .mr_1()
                    .child(
                        widgets::tool_label(
                            widgets::segment_inked(Button::new("image-fit").xsmall().px_2(), fit, active, cx),
                            lang.t("image.fit"),
                            cx,
                        )
                            .role(Role::RadioButton)
                            .toggled(fit)
                            .tooltip(widgets::tip_with_key(cx, "image.fit", "rq_editor::ZoomReset"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus.focus(window, cx);
                                this.fit(cx);
                            })),
                    )
                    .child(
                        widgets::tool_label(
                            widgets::segment_inked(
                                Button::new("image-actual").xsmall().px_2(),
                                actual && !fit,
                                active,
                                cx,
                            ),
                            lang.t("image.actual_size"),
                            cx,
                        )
                            .role(Role::RadioButton)
                            .toggled(actual && !fit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus.focus(window, cx);
                                this.actual_size(cx);
                            })),
                    ),
            )
            // The zoom the picture stands at, beside the pair that sets it,
            // so a wheel or pinch between the two still says where it is,
            // in an inactive pane too.
            .children(zoom.map(|z| {
                let level = percent(z);
                div()
                    .id("image-zoom-level")
                    .role(Role::Status)
                    .aria_label(level.clone())
                    .min_w(px(40.0))
                    .mr_1()
                    .flex()
                    .justify_end()
                    .text_xs()
                    .text_color(c.muted)
                    .child(level)
            }))
            .child(
                Button::new("image-rotate-left")
                    .ghost()
                    .xsmall()
                    .icon_tip(
                        gpui_kit::assets::IconName::RotateCcw,
                        widgets::tip_with_key(cx, "cmd.rotate_image_left", "ruqoku::RotateImageLeft"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.rotate(false, cx);
                    })),
            )
            .child(
                Button::new("image-rotate-right")
                    .ghost()
                    .xsmall()
                    .icon_tip(
                        IconName::RotateCw,
                        widgets::tip_with_key(cx, "cmd.rotate_image_right", "ruqoku::RotateImageRight"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.rotate(true, cx);
                    })),
            );
        Some(controls.into_any_element())
    }

    fn render_reduced(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let Load::Shown(s) = &self.load else { return None };
        let (w, h) = s.reduced_from?;
        let lang = cx.lang();
        let c = chrome(cx);
        Some(
            div()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .border_b_1()
                .border_color(c.border)
                .bg(c.bg)
                .text_xs()
                .text_color(c.muted)
                .child(
                    div().min_w_0().truncate().child(lang.t_args(
                        "image.reduced",
                        &[("width", &i18n::format_int(w as usize)), ("height", &i18n::format_int(h as usize))],
                    )),
                )
                .child(
                    Button::new("image-open-system")
                        .ghost()
                        .xsmall()
                        .label(lang.t("image.open_system"))
                        .on_click(cx.listener(|this, _, _, cx| this.open_in_system_viewer(cx))),
                ),
        )
    }

    fn render_placeholder(&self, error: ImageError, locate: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        div()
            .id("image-missing")
            .debug_selector(|| "image-missing".into())
            .role(Role::Group)
            .aria_label(error.message(lang))
            .max_w(px(360.0))
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(c.muted)
            .child(Icon::new(gpui_kit::assets::IconName::ImageOff).large().text_color(c.muted))
            .child(div().text_center().child(error.message(lang)))
            .when(locate, |d| {
                d.child(
                    div().debug_selector(|| "image-locate".into()).child(
                        Button::new("image-locate")
                            .small()
                            .label(lang.t("image.locate"))
                            .on_click(cx.listener(|this, _, window, cx| this.locate(window, cx))),
                    ),
                )
            })
    }
}

impl Render for ImageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale_factor = window.scale_factor();
        let lang = cx.lang();
        let c = chrome(cx);
        let measure = self.viewport.clone();
        let weak = cx.entity().downgrade();
        let probe = canvas(
            move |bounds, window, _| {
                if measure.get() != bounds {
                    measure.set(bounds);
                    let weak = weak.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |v, cx| {
                            v.clamp();
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let geometry = self.geometry();
        let body = match &self.load {
            Load::Loading => div().text_sm().text_color(c.muted).child(lang.t("pane.loading")).into_any_element(),
            Load::Failed { error, linked } => {
                let locate = *linked && *error == ImageError::Missing;
                self.render_placeholder(*error, locate, cx).into_any_element()
            }
            Load::Shown(s) => match &geometry {
                None => div().into_any_element(),
                Some(g) => {
                    let (vw, vh) = g.viewport_size();
                    let left = vw / 2.0 + self.view.pan.x - g.shown.0 / 2.0;
                    let top = vh / 2.0 + self.view.pan.y - g.shown.1 / 2.0;
                    img(s.image.clone())
                        .debug_selector(|| "image-picture".into())
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(g.shown.0))
                        .h(px(g.shown.1))
                        // Lifted off the page like a print laid on it, so
                        // it reads as the item, not as a hole in the pane;
                        // its edge a shade firmer than the panels' hairline,
                        // so a picture as pale as the paper keeps its edge.
                        .border_1()
                        .border_color(c.fg.opacity(0.14))
                        .shadow_sm()
                        .into_any_element()
                }
            },
        };
        let pannable = geometry.as_ref().is_some_and(|g| {
            let (vw, vh) = g.viewport_size();
            g.shown.0 > vw + 0.5 || g.shown.1 > vh + 0.5
        });
        let viewport = div()
            .id("image-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            // The page's tone, as an editor's: a pane of another shade
            // beside it would read as the active one, or the inactive one.
            .bg(c.bg)
            .when(pannable, |d| d.cursor_grab())
            .child(probe)
            .child(body)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.dragging = Some(ev.position);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.drag_to(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = None))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = None))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| this.scroll(ev, cx)))
            .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| this.zoom_at(Some(ev.position), 1.0 + ev.delta, cx)));
        let reduced = self.render_reduced(cx);
        div()
            .id("image-view")
            .role(Role::Group)
            .aria_label(lang.t("image.viewer"))
            // The zoom keys are bound in the Editor context (§16.2), so the viewer takes them from there (RS-3).
            .key_context(EDITOR)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_at(None, ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_at(None, 1.0 / ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.fit(cx)))
            .size_full()
            .flex()
            .flex_col()
            .children(reduced)
            .child(viewport)
    }
}

/// Reads and decodes an image item's picture, turned by `turns` (RS-5).
/// On failure, whether the picture is a linked file.
fn decode(source: Option<ImageSource>, turns: u8) -> Result<Shown, (ImageError, bool)> {
    let source = source.ok_or((ImageError::Missing, false))?;
    let failed = |e: ImageError| (e, source.linked);
    let bytes = source.read().map_err(failed)?;
    let format = ImageFormat::sniff(&bytes).ok_or(failed(ImageError::Unsupported))?;
    let picture = images::decode(&bytes, DISPLAY_PIXELS).map_err(failed)?;
    drop(bytes);
    let picture = if turns % 4 == 0 { picture } else { picture.rotated(turns) };
    let (image, size, reduced_from) = render_image(picture).ok_or(failed(ImageError::Damaged))?;
    Ok(Shown { image: Arc::new(image), size, reduced_from, format, turns: turns % 4 })
}

/// A picture as GPUI paints it, in BGRA; its size and the size it was
/// reduced from.
pub(crate) fn render_image(mut picture: Picture) -> Option<(RenderImage, (u32, u32), Option<(u32, u32)>)> {
    for p in picture.rgba.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    from_bgra(picture)
}

/// A bitmap made by [`render_image`], turned `by` quarter turns clockwise.
fn turn_bitmap(
    image: &RenderImage,
    size: (u32, u32),
    reduced_from: Option<(u32, u32)>,
    by: u8,
) -> Option<(RenderImage, (u32, u32), Option<(u32, u32)>)> {
    let picture = Picture { width: size.0, height: size.1, rgba: image.as_bytes(0)?.to_vec(), reduced_from };
    from_bgra(picture.rotated(by))
}

/// [`render_image`] for a picture whose bytes are BGRA already.
fn from_bgra(picture: Picture) -> Option<(RenderImage, (u32, u32), Option<(u32, u32)>)> {
    let Picture { width, height, rgba, reduced_from } = picture;
    let pixels = image::RgbaImage::from_raw(width, height, rgba)?;
    Some((RenderImage::new(vec![image::Frame::new(pixels)]), (width, height), reduced_from))
}

fn format_name(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::WebP => "WebP",
        ImageFormat::Gif => "GIF",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Svg => "SVG",
    }
}

fn pixel_size(w: u32, h: u32) -> String {
    format!("{} × {}", i18n::format_int(w as usize), i18n::format_int(h as usize))
}

fn percent(zoom: f32) -> String {
    format!("{}%", (zoom * 100.0).round() as i64)
}

/// The zoom at which a picture `full` pixels in size fits `viewport` device
/// pixels; one smaller than the viewport is shown at actual size (RS-3).
/// The space kept around a picture fitted to the pane, in logical pixels.
const FIT_MARGIN: f32 = 24.0;

fn fit_zoom(full: (f32, f32), viewport: (f32, f32)) -> f32 {
    (viewport.0 / full.0).min(viewport.1 / full.1).min(1.0)
}

/// The pan that keeps still the point `at` (from the viewport's centre)
/// when the zoom goes from `from` to `to`.
fn zoom_about(pan: Point<f32>, at: Point<f32>, from: f32, to: f32) -> Point<f32> {
    let k = to / from;
    point(at.x - (at.x - pan.x) * k, at.y - (at.y - pan.y) * k)
}

/// `pan` kept so that the picture, `shown` in size, cannot be lost: along
/// an axis where it is smaller than the viewport it stays centred, and
/// where it is larger it leaves no gap at its edges.
fn clamp_pan(pan: Point<f32>, shown: (f32, f32), viewport: (f32, f32)) -> Point<f32> {
    let axis = |p: f32, s: f32, v: f32| {
        let room = ((s - v) / 2.0).max(0.0);
        p.clamp(-room, room)
    };
    point(axis(pan.x, shown.0, viewport.0), axis(pan.y, shown.1, viewport.1))
}

/// The quarter turns after one more, clockwise or not.
fn quarter_turn(turns: u8, clockwise: bool) -> u8 {
    if clockwise { (turns + 1) % 4 } else { (turns + 3) % 4 }
}

/// The clockwise quarter turns that take a picture from `from` turns to `to`.
fn turn_between(from: u8, to: u8) -> u8 {
    (to % 4 + 4 - from % 4) % 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_the_viewport_but_is_never_enlarged() {
        assert_eq!(fit_zoom((4000.0, 2000.0), (1000.0, 1000.0)), 0.25);
        assert_eq!(fit_zoom((1000.0, 4000.0), (1000.0, 1000.0)), 0.25);
        assert_eq!(fit_zoom((100.0, 50.0), (1000.0, 1000.0)), 1.0);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer_still() {
        let (pan, at) = (point(10.0, -20.0), point(100.0, 50.0));
        let next = zoom_about(pan, at, 0.5, 2.0);
        let before = point((at.x - pan.x) / 0.5, (at.y - pan.y) / 0.5);
        let after = point((at.x - next.x) / 2.0, (at.y - next.y) / 2.0);
        assert!((before.x - after.x).abs() < 1e-3 && (before.y - after.y).abs() < 1e-3, "{before:?} {after:?}");
        assert_eq!(zoom_about(pan, point(0.0, 0.0), 1.0, 2.0), point(20.0, -40.0), "about the centre");
    }

    #[test]
    fn panning_never_loses_the_picture() {
        let viewport = (800.0, 600.0);
        assert_eq!(clamp_pan(point(50.0, -30.0), (400.0, 300.0), viewport), point(0.0, 0.0), "small stays centred");
        assert_eq!(clamp_pan(point(500.0, -500.0), (1600.0, 1000.0), viewport), point(400.0, -200.0));
        assert_eq!(clamp_pan(point(-120.0, 90.0), (1600.0, 1000.0), viewport), point(-120.0, 90.0));
        assert_eq!(clamp_pan(point(300.0, 300.0), (1600.0, 500.0), viewport), point(300.0, 0.0), "per axis");
    }

    #[test]
    fn a_turned_bitmap_keeps_its_colours() {
        let rgba = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]].concat();
        let picture = Picture { width: 2, height: 2, rgba, reduced_from: None };
        let (shown, size, _) = render_image(picture.clone()).unwrap();
        for by in 1..4 {
            let (turned, turned_size, _) = turn_bitmap(&shown, size, None, by).unwrap();
            let (expected, expected_size, _) = render_image(picture.rotated(by)).unwrap();
            assert_eq!(turned_size, expected_size);
            assert_eq!(turned.as_bytes(0), expected.as_bytes(0), "{by} quarter turns");
        }
    }

    #[test]
    fn quarter_turns_go_round() {
        assert_eq!(quarter_turn(0, true), 1);
        assert_eq!(quarter_turn(3, true), 0);
        assert_eq!(quarter_turn(0, false), 3);
        assert_eq!(turn_between(0, 3), 3);
        assert_eq!(turn_between(3, 0), 1);
        assert_eq!(turn_between(2, 2), 0);
        let mut t = 0;
        for _ in 0..3 {
            t = quarter_turn(t, false);
        }
        assert_eq!((t, turn_between(0, t)), (1, 1), "three to the left is one to the right");
    }
}
