//! The image viewer: an image item's picture, fitted to the pane or
//! zoomed and panned, turned in quarter turns for viewing only. Under it
//! stands what the writer wrote of it, the item's synopsis, with its title.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Disableable, IconName};
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, BoxShadow, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, PathPromptOptions,
    PinchEvent, Pixels, Point, Render, RenderImage, Role, ScrollEvent, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, black, canvas, div, img, point, prelude::*, px, relative,
};

use ruqoku_core::i18n;
use ruqoku_core::images::{self, DISPLAY_PIXELS, ImageError, ImageFormat, Picture};
use ruqoku_core::project::{ImageSource, ItemId, NewImage, TextKind, display_title};
use ruqoku_editor::actions::{ZoomIn, ZoomOut, ZoomReset};
use ruqoku_editor::keymap::context::EDITOR;
use ruqoku_editor::{Translate, Typeface, Typeset};

use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton, Named};

/// The zoom range, as device pixels per pixel of the picture.
const ZOOM_RANGE: (f32, f32) = (0.02, 32.0);
/// What one step of the zoom keys and buttons multiplies the zoom by.
const ZOOM_STEP: f32 = 1.25;
/// The space kept around a picture fitted to the pane, in logical pixels.
const FIT_MARGIN: f32 = 28.0;
/// The narrowest window whose toolbar has room for the picture's size.
const ROOMY: f32 = 1180.0;

enum Load {
    Loading,
    Shown(Shown),
    /// The picture cannot be shown. Only a linked file that is missing can
    /// be located again.
    Failed { error: ImageError, linked: bool },
}

/// A decoded picture, in memory while the viewer shows it.
struct Shown {
    image: Arc<RenderImage>,
    /// The bitmap's size, as it is turned.
    size: (u32, u32),
    /// The picture's own size, as it is turned, when it is shown reduced.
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
    /// Fitted to the pane, never larger than actual size.
    Fit,
    /// Device pixels per pixel of the picture: 1.0 is actual size.
    Scale(f32),
}

/// How the picture is viewed. None of it is saved.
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
    /// Whether the window was wide enough, when last drawn, for the toolbar to
    /// give the picture's size.
    roomy: bool,
    /// The item's synopsis, with nothing around it; empty until read.
    description: String,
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
            cx.subscribe(&project, |this: &mut Self, _, ev: &ProjectEvent, cx| match ev {
                ProjectEvent::PictureChanged(id) if *id == this.item => this.reload(cx),
                ProjectEvent::PlainChanged(id, TextKind::Synopsis, text) if *id == this.item => this.describe(text, cx),
                _ => {}
            }),
            // The decoded picture goes with the viewer, when its pane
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
            roomy: false,
            description: String::new(),
            dragging: None,
            _subs: subs,
        };
        view.reload(cx);
        view.read_description(cx);
        view
    }

    fn read_description(&mut self, cx: &mut Context<Self>) {
        let file = self.project.read(cx).project().plain_file(&self.item, TextKind::Synopsis);
        let read = cx.background_spawn(async move { file.read() });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |v, cx| match read {
                Ok(text) => v.describe(&text, cx),
                Err(e) => tracing::warn!(item = %v.item, error = %e, "a picture's synopsis could not be read"),
            });
        })
        .detach();
    }

    fn describe(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.description != text.trim() {
            self.description = text.trim().to_string();
            cx.notify();
        }
    }

    /// What the writer wrote of the picture, as shown under it.
    pub fn description(&self) -> &str {
        &self.description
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

    /// Turns the picture a quarter turn for viewing.
    pub fn rotate(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        self.view.turns = quarter_turn(self.view.turns, clockwise);
        self.settle_turns(cx);
        cx.notify();
    }

    /// Fits the picture to the pane.
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.view.zoom = Zoom::Fit;
        self.view.pan = point(0.0, 0.0);
        cx.notify();
    }

    /// One pixel of the picture to one pixel of the screen.
    pub fn actual_size(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.geometry() {
            self.zoom_at(None, 1.0 / g.zoom, cx);
        }
    }

    /// Zooms by `factor`, keeping still the point of the picture under
    /// `at`, or under the viewport's centre.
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

    /// "Locate…": the writer picks the file a linked picture moved to.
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

    /// Links the picture to `path` once it proves to be one.
    /// Undone like any change to an item.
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

    /// What the band says of the picture: its format, its own size and the
    /// zoom.
    pub fn summary(&self) -> Vec<String> {
        let Load::Shown(s) = &self.load else { return Vec::new() };
        let (w, h) = s.reduced_from.unwrap_or(s.size);
        let mut out = vec![format_name(s.format).to_string(), pixel_size(w, h)];
        out.extend(self.geometry().map(|g| percent(g.zoom)));
        out
    }

    /// The picture's controls, which sit in the toolbar with the other
    /// views' controls rather than in a bar of their own; `None` until there
    /// is a picture.
    pub fn header_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Load::Shown(s) = &self.load else { return None };
        let (lang, c) = (cx.lang(), chrome(cx));
        let fit = self.view.zoom == Zoom::Fit;
        let zoom = self.geometry().map(|g| g.zoom);
        let actual = !fit && zoom.is_some_and(|z| (z - 1.0).abs() < 0.001);
        let level = zoom.map(percent).unwrap_or_default();
        let (width, height) = s.reduced_from.unwrap_or(s.size);
        let controls = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                widgets::bar_icon("image-zoom-out")
                    .debug_selector(|| "image-zoom-out".into())
                    .disabled(zoom.is_none_or(|z| z <= ZOOM_RANGE.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.zoom_at(None, 1.0 / ZOOM_STEP, cx);
                    }))
                    .icon_key_tip(AssetIcon::ZoomOut, lang.t("book.zoom_out"), "rq_editor::ZoomOut", cx),
            )
            // Where the picture stands, so that a wheel or a pinch between the
            // two still says it, in an inactive pane too.
            .child(
                widgets::readout("image-zoom-level", level, false)
                    .flex_none()
                    .min_w(px(44.0))
                    .text_center()
                    .ui_small()
                    .text_color(c.muted),
            )
            .child(
                widgets::bar_icon("image-zoom-in")
                    .debug_selector(|| "image-zoom-in".into())
                    .disabled(zoom.is_none_or(|z| z >= ZOOM_RANGE.1))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.zoom_at(None, ZOOM_STEP, cx);
                    }))
                    .icon_key_tip(AssetIcon::ZoomIn, lang.t("book.zoom_in"), "rq_editor::ZoomIn", cx),
            )
            .child(
                widgets::segment_track(&c)
                    .id("image-zoom")
                    .role(Role::RadioGroup)
                    .aria_label(lang.t("image.zoom"))
                    .child(
                        widgets::segment(widgets::button("image-fit").px_2(), fit, cx)
                            .named(lang.t("image.fit"))
                            .role(Role::RadioButton)
                            .toggled(fit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus.focus(window, cx);
                                this.fit(cx);
                            }))
                            .key_tip(lang.t("image.fit"), "rq_editor::ZoomReset", cx),
                    )
                    .child(
                        widgets::segment(widgets::button("image-actual").px_2(), actual, cx)
                            .named(lang.t("image.actual_size"))
                            .role(Role::RadioButton)
                            .toggled(actual)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus.focus(window, cx);
                                this.actual_size(cx);
                            })),
                    ),
            )
            .child(
                widgets::bar_icon("image-rotate-left")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.rotate(false, cx);
                    }))
                    .icon_key_tip(
                        AssetIcon::RotateCcw,
                        lang.t("cmd.rotate_image_left"),
                        "ruqoku::RotateImageLeft",
                        cx,
                    ),
            )
            .child(
                widgets::bar_icon("image-rotate-right")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.rotate(true, cx);
                    }))
                    .icon_key_tip(IconName::RotateCw, lang.t("cmd.rotate_image_right"), "ruqoku::RotateImageRight", cx),
            )
            .when(self.roomy, |d| {
                d.child(div().flex_none().px_1().ui_small().text_color(c.muted).child(pixel_size(width, height)))
            })
            .child(
                widgets::bar_icon("image-open")
                    .debug_selector(|| "image-open".into())
                    .on_click(cx.listener(|this, _, _, cx| this.open_in_system_viewer(cx)))
                    .icon_tip(AssetIcon::ExternalLink, lang.t("image.open_system")),
            );
        Some(controls.into_any_element())
    }

    /// Says that a very large picture is shown smaller than it is, and offers
    /// the app that can show all of it.
    fn render_reduced(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let Load::Shown(s) = &self.load else { return None };
        let (w, h) = s.reduced_from?;
        let (lang, c) = (cx.lang(), chrome(cx));
        let (width, height) = (i18n::format_int(w as usize), i18n::format_int(h as usize));
        let text = lang.t_args("image.reduced", &[("width", &width), ("height", &height)]);
        Some(
            div()
                .flex_none()
                .pl(px(14.0))
                .pr(px(12.0))
                .py(px(5.0))
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(c.border)
                .bg(c.bg)
                .ui_small()
                .text_color(c.muted)
                .child(widgets::readout("image-reduced", text, false).flex_1().min_w_0().truncate())
                .child(
                    widgets::tool("image-open-system")
                        .named(lang.t("image.open_system"))
                        .on_click(cx.listener(|this, _, _, cx| this.open_in_system_viewer(cx))),
                ),
        )
    }

    fn render_failed(&self, error: ImageError, linked: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (lang, c) = (cx.lang(), chrome(cx));
        let mut ways = Vec::new();
        if linked && error == ImageError::Missing {
            ways.push(
                widgets::button("image-locate")
                    .debug_selector(|| "image-locate".into())
                    .named(lang.t("image.locate"))
                    .on_click(cx.listener(|this, _, window, cx| this.locate(window, cx)))
                    .into_any_element(),
            );
        }
        ways.push(
            widgets::button("image-again")
                .debug_selector(|| "image-again".into())
                .named(lang.t("pane.read_again"))
                .on_click(cx.listener(|this, _, _, cx| this.reload(cx)))
                .into_any_element(),
        );
        // The file is there, so another app may know what to do with it.
        if !matches!(error, ImageError::Missing | ImageError::Redirected) {
            ways.push(
                widgets::button("image-open-system")
                    .named(lang.t("image.open_system"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_in_system_viewer(cx)))
                    .into_any_element(),
            );
        }
        let why = widgets::readout("image-error", error.message(lang), true);
        widgets::standstill("image-missing", lang.t("image.not_shown"), why, ways, &c, cx)
    }

    /// The item's title and synopsis, under the picture. An item without a
    /// synopsis leaves the picture all the room.
    fn render_caption(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        if self.description.is_empty() {
            return None;
        }
        let c = chrome(cx);
        let title = self.project.read(cx).project().item(&self.item).map(|it| display_title(it, cx.lang()));
        let title = title.unwrap_or_default();
        Some(
            div()
                .id("image-caption")
                .debug_selector(|| "image-caption".into())
                .role(Role::Group)
                .aria_label(title.clone())
                .flex_none()
                .max_h(px(140.0))
                .overflow_y_scroll()
                .px(px(20.0))
                .py(px(12.0))
                .flex()
                .items_start()
                .justify_center()
                .border_t_1()
                .border_color(c.border)
                .bg(c.bg)
                .child(
                    div()
                        .w_full()
                        .max_w(px(720.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().truncate().ui_title().face(Typeface::Serif, cx).child(title))
                        .child(
                            div()
                                .ui_body()
                                .line_height(relative(1.7))
                                .face(Typeface::Pencil, cx)
                                .child(self.description.clone()),
                        ),
                ),
        )
    }
}

/// A sheet of paper lying on the desk: over a soft shadow, or on e-paper
/// inside a line. Both stand outside the sheet and take none of it.
pub(crate) fn laid<E: Styled>(sheet: E, c: &Chrome) -> E {
    let shadow = if c.eink {
        BoxShadow::new(px(0.0), px(0.0), c.border).spread_radius(px(1.0))
    } else {
        BoxShadow::new(px(0.0), px(2.0), black().opacity(if c.dark { 0.5 } else { 0.12 })).blur_radius(px(12.0))
    };
    sheet.shadow(vec![shadow])
}

impl Render for ImageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale_factor = window.scale_factor();
        self.roomy = window.viewport_size().width >= px(ROOMY);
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
            Load::Loading => widgets::readout("image-loading", lang.t("pane.loading"), false)
                .ui_body()
                .text_color(c.muted)
                .into_any_element(),
            Load::Failed { error, linked } => self.render_failed(*error, *linked, cx).into_any_element(),
            Load::Shown(s) => match &geometry {
                None => div().into_any_element(),
                Some(g) => {
                    let (vw, vh) = g.viewport_size();
                    let left = vw / 2.0 + self.view.pan.x - g.shown.0 / 2.0;
                    let top = vh / 2.0 + self.view.pan.y - g.shown.1 / 2.0;
                    let picture = img(s.image.clone())
                        .grayscale(c.eink)
                        .debug_selector(|| "image-picture".into())
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(g.shown.0))
                        .h(px(g.shown.1));
                    // A line round it would show through a picture without a
                    // ground of its own, so on e-paper it has an edge instead.
                    if c.eink {
                        picture.border_1().border_color(c.border).into_any_element()
                    } else {
                        laid(picture, &c).into_any_element()
                    }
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
            .bg(c.surround)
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
        let caption = self.render_caption(cx);
        div()
            .id("image-view")
            .role(Role::Group)
            .aria_label(lang.t("image.viewer"))
            // The zoom keys are bound in the Editor context, so the viewer takes them from there.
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
            .children(caption)
    }
}

/// Reads and decodes an image item's picture, turned by `turns`.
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
/// pixels; one smaller than the viewport is shown at actual size.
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
