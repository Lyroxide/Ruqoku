//! Focus mode: the active pane's text alone on a backdrop, full screen,
//! with a bar that comes out of the bottom edge.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Context, DispatchPhase, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseMoveEvent, ParentElement, RenderImage, Role, StatefulInteractiveElement, Styled, Task, Window,
    canvas, div, ease_in_out, hsla, img, prelude::*, px, rgb,
};

use ruqoku_core::focus::{Backdrop, Fit, FocusPreset, FrameStyle};
use ruqoku_core::i18n;
use ruqoku_core::project::{WritingMode, display_title};
use ruqoku_core::targets::TargetStatus;
use ruqoku_editor::{Look, Translate};

use super::Workspace;
use crate::focus;
use crate::focus::frame::{self, Layout};
use crate::pane::Pane;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

/// How long the bar stays once the pointer stops.
const LINGER: Duration = Duration::from_secs(2);
/// How long the bar takes to fade in or out.
const FADE: Duration = Duration::from_millis(150);
/// How near the bottom edge the pointer brings the bar out.
const EDGE: f32 = 8.0;
/// The height of the strip along the bottom edge that the bar sits in.
const BAR_ZONE: f32 = 72.0;

pub(super) struct FocusMode {
    was_fullscreen: bool,
    bar: Bar,
    bar_focus: FocusHandle,
    bar_task: Option<Task<()>>,
    backdrop: Option<BackdropImage>,
}

/// The bar along the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bar {
    Hidden,
    /// Until the pointer has rested this long, or while the keyboard is in
    /// the bar or its menu.
    Shown {
        until: Instant,
    },
    /// Fading out.
    Leaving,
}

/// A backdrop image, read and blurred away from the UI thread.
struct BackdropImage {
    file: String,
    blur: u32,
    preview: Option<PathBuf>,
    image: Option<Arc<RenderImage>>,
    _load: Task<()>,
}

/// An editor: without one there is nothing to show and nothing to take Esc.
fn shows_text(pane: &gpui_kit::Entity<Pane>, cx: &App) -> bool {
    pane.read(cx).editor().is_some()
}

impl Workspace {
    pub fn in_focus_mode(&self) -> bool {
        self.focus_mode.is_some()
    }

    pub(super) fn toggle_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_mode.is_some() {
            self.leave_focus_mode(window, cx);
        } else {
            self.enter_focus_mode(window, cx);
        }
    }

    /// For the active pane's document or continuous subject. In Cards
    /// or Outline, the one document selected is opened first.
    fn enter_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        let selected = {
            let p = pane.read(cx);
            p.cards().map(|v| v.read(cx).selection()).or_else(|| p.outline().map(|v| v.read(cx).selection()))
        };
        if let Some(selected) = selected {
            let [id] = selected.as_slice() else { return };
            if !self.project.read(cx).project().is_document(id) {
                return;
            }
            let id = id.clone();
            pane.update(cx, |p, cx| p.open(&id, window, cx));
        }
        if !shows_text(&pane, cx) {
            self.focus_on_open = pane.read(cx).item().cloned();
            return;
        }
        let was_fullscreen = window.is_fullscreen();
        if !was_fullscreen {
            window.toggle_fullscreen();
        }
        self.focus_mode = Some(FocusMode {
            was_fullscreen,
            bar: Bar::Hidden,
            bar_focus: cx.focus_handle().tab_stop(true),
            bar_task: None,
            backdrop: None,
        });
        self.activated(window, cx);
        pane.update(cx, |p, cx| p.focus(window, cx));
    }

    /// Back to the window and layout as they were, with the caret where it
    /// is.
    pub(super) fn leave_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_for_chrome(window, cx) {
            self.restore_focus(window, cx);
        }
    }

    /// Leaves focus mode for a command that brings out the sidebar or the
    /// inspector, which then decides where the keyboard goes. False when
    /// not in focus mode.
    pub(super) fn leave_for_chrome(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(fm) = self.focus_mode.take() else { return false };
        if !fm.was_fullscreen && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        if let Some(image) = fm.backdrop.and_then(|b| b.image) {
            cx.drop_image(image, Some(window));
        }
        self.activated(window, cx);
        cx.notify();
        true
    }

    /// Gives the active pane the default preset's look and the others none,
    /// and leaves focus mode once the active pane shows no text and none is
    /// on its way.
    pub(super) fn sync_focus_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.focus_on_open.take()
            && self.active_pane().read(cx).item() == Some(&id)
        {
            if !shows_text(self.active_pane(), cx) {
                self.focus_on_open = Some(id);
            } else if self.focus_mode.is_none() {
                self.enter_focus_mode(window, cx);
                return;
            }
        }
        let loading = self.active_pane().read(cx).is_loading();
        if self.focus_mode.is_some() && !shows_text(self.active_pane(), cx) && !loading {
            self.leave_focus_mode(window, cx);
            return;
        }
        let look = self.focus_mode.as_ref().map(|_| Look::from(focus::preset(cx)));
        let active = self.active;
        for (k, pane) in self.panes().into_iter().enumerate() {
            let look = if k == active { look.clone() } else { None };
            pane.update(cx, |p, cx| p.set_look(look, cx));
        }
    }

    /// Makes `id` the default preset.
    fn choose_preset(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        crate::settings_page::update_settings(cx, |s| s.focus_preset = id);
        self.sync_focus_look(window, cx);
        cx.notify();
    }

    /// Brings out the bar with the keyboard in it, for Tab to move through
    /// its controls.
    pub(super) fn show_focus_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fm) = &self.focus_mode else { return };
        fm.bar_focus.clone().focus(window, cx);
        self.show_bar(window, cx);
    }

    fn pointer_moved(&mut self, y: f32, over_footer: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fm) = &self.focus_mode else { return };
        let height = window.viewport_size().height.as_f32();
        let reveal = match fm.bar {
            Bar::Shown { .. } => true,
            Bar::Leaving => y >= height - BAR_ZONE,
            Bar::Hidden => y >= height - EDGE,
        };
        if reveal || over_footer {
            self.show_bar(window, cx);
        }
    }

    fn show_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fm) = &mut self.focus_mode else { return };
        if !matches!(fm.bar, Bar::Shown { .. }) {
            cx.notify();
        }
        fm.bar = Bar::Shown { until: cx.background_executor().now() + LINGER };
        if fm.bar_task.is_some() {
            return;
        }
        fm.bar_task = Some(cx.spawn_in(window, async move |ws, cx| {
            while let Ok(Some(wait)) = ws.update_in(cx, |ws, window, cx| ws.bar_tick(window, cx)) {
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    /// Moves the bar on: how long until it next changes, or `None` once it
    /// is gone.
    fn bar_tick(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Duration> {
        let now = cx.background_executor().now();
        let fm = self.focus_mode.as_mut()?;
        let next = match fm.bar {
            Bar::Shown { .. } if fm.bar_focus.contains_focused(window, cx) => return Some(LINGER),
            Bar::Shown { until } if until > now => return Some(until - now),
            Bar::Shown { .. } if !cx.reduce_motion() => Bar::Leaving,
            _ => Bar::Hidden,
        };
        fm.bar = next;
        cx.notify();
        if next == Bar::Leaving {
            return Some(FADE);
        }
        fm.bar_task = None;
        None
    }

    /// The image of the backdrop, once read.
    fn backdrop_image(
        &mut self,
        file: &str,
        blur: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<&BackdropImage> {
        let fm = self.focus_mode.as_mut()?;
        let bits = blur.to_bits();
        if fm.backdrop.as_ref().is_none_or(|b| b.file != file || b.blur != bits) {
            if let Some(old) = fm.backdrop.take().and_then(|b| b.image) {
                cx.drop_image(old, Some(window));
            }
            let name = file.to_string();
            let path = focus::backdrop_file(focus::images_dir(cx).as_deref(), file);
            let preview = path.as_deref().filter(|_| blur == 0.0).and_then(focus::small_preview);
            let load = cx.spawn(async move |ws, cx| {
                let read = cx.background_executor().spawn(async move { focus::backdrop_image(&path?, blur) });
                let image = read.await.map(Arc::new);
                let _ = ws.update(cx, |ws, cx| {
                    if let Some(b) = ws.focus_mode.as_mut().and_then(|f| f.backdrop.as_mut())
                        && b.blur == bits
                        && b.file == name
                    {
                        b.image = image;
                        cx.notify();
                    }
                });
            });
            fm.backdrop = Some(BackdropImage { file: file.to_string(), blur: bits, preview, image: None, _load: load });
        }
        fm.backdrop.as_ref()
    }

    /// The backdrop, the pane on it, and the bar.
    pub(super) fn render_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let preset = focus::preset(cx).clone();
        let backdrop = self.render_backdrop(&preset, window, cx);
        let layout = (preset.frame != FrameStyle::Plain).then(|| Layout::new(window.viewport_size(), preset.frame));
        let bar = self.render_bar(&preset, layout, cx);
        let ws = cx.entity().downgrade();
        let pointer = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let ws = ws.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let (x, y) = (ev.position.x.as_f32(), ev.position.y.as_f32());
                        let over_footer = layout.is_some_and(|l| {
                            (l.x..=l.x + l.width).contains(&x)
                                && (l.y + l.height - l.footer - l.pad * 0.5..=l.y + l.height).contains(&y)
                        });
                        let _ = ws.update(cx, |ws, cx| ws.pointer_moved(y, over_footer, window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let pane = div().absolute().flex().child(self.active_pane().clone());
        let page = if let Some(l) = layout {
            div()
                .debug_selector(|| "focus-frame".into())
                .absolute()
                .left(px(l.x))
                .top(px(l.y))
                .w(px(l.width))
                .h(px(l.height))
                .child(frame::surface(&preset))
                .child(
                    pane.debug_selector(|| "focus-manuscript".into())
                        .top(px(l.pad))
                        .bottom(px(l.footer + l.pad))
                        .left(px(l.pad * 1.6))
                        .right(px(l.pad * 1.6)),
                )
        } else {
            div().absolute().inset_0().child(pane.inset_0())
        };
        div()
            .absolute()
            .inset_0()
            .debug_selector(|| "focus-mode".into())
            .child(backdrop)
            .child(page.children(bar))
            .child(pointer)
            .into_any_element()
    }

    fn render_backdrop(&mut self, preset: &FocusPreset, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let layer = div().absolute().inset_0().overflow_hidden();
        let (file, fit, position, dim, blur) = match &preset.backdrop {
            Backdrop::Color(c) => return layer.bg(rgb(*c)).into_any_element(),
            Backdrop::Image { file, fit, position, dim, blur } => (file, *fit, *position, *dim, *blur),
        };
        let backdrop = self.backdrop_image(file, blur, window, cx);
        let image = backdrop.and_then(|b| b.image.clone());
        let layer = layer.bg(rgb(preset.paper));
        let layer = match (image, fit) {
            (None, Fit::Cover | Fit::Contain) => {
                layer.children(backdrop.and_then(|b| b.preview.clone()).map(|path| focus::preview(path, fit, position)))
            }
            (None, _) => layer,
            (Some(image), Fit::Cover | Fit::Contain) => {
                layer.child(focus::fitted_photo(fit, position, move |_, _| Some(image)))
            }
            (Some(image), Fit::Tile) => {
                let s = image.size(0);
                let k = window.scale_factor();
                let (mut w, mut h) = ((s.width.0 as f32 / k).max(1.0), (s.height.0 as f32 / k).max(1.0));
                let view = window.viewport_size();
                let (vw, vh) = (view.width.as_f32(), view.height.as_f32());
                while (vw / w).ceil() * (vh / h).ceil() > 400.0 {
                    (w, h) = (w * 2.0, h * 2.0);
                }
                let (cols, rows) = ((vw / w).ceil() as usize, (vh / h).ceil() as usize);
                layer.children((0..rows * cols).map(|i| {
                    let (x, y) = ((i % cols) as f32 * w, (i / cols) as f32 * h);
                    img(image.clone()).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
                }))
            }
        };
        layer.when(dim > 0.0, |d| d.child(div().absolute().inset_0().bg(hsla(0.0, 0.0, 0.0, dim)))).into_any_element()
    }

    /// Title, count and targets, writing mode, zoom, appearance, exit.
    fn render_bar(
        &mut self,
        preset: &FocusPreset,
        layout: Option<Layout>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let fm = self.focus_mode.as_ref()?;
        let state = fm.bar;
        if state == Bar::Hidden {
            return None;
        }
        let bar_focus = fm.bar_focus.clone();
        let lang = cx.lang();
        let (ink, paper): (gpui_kit::Hsla, gpui_kit::Hsla) = (rgb(preset.text).into(), rgb(preset.paper).into());
        // The readouts a step under the title, still at reading contrast on
        // the paper, as they are what a glance at the bar is for.
        let mut c = Chrome { fg: ink, muted: ink.opacity(0.72), border: ink.opacity(0.22), ..chrome(cx) };
        let framed = layout.is_some();
        let wide = layout.is_some_and(|l| l.width >= 1400.0);
        let key_height = px(if wide { 44.0 } else { 34.0 });
        if framed {
            c.accent = rgb(preset.trim).into();
            c.dark = paper.l < 0.5;
            c.muted = ink.opacity(0.92);
        }
        let pane = self.active_pane().clone();
        let editor = pane.read(cx).editor().cloned();
        let title = {
            let p = self.project.read(cx).project();
            pane.read(cx).item().and_then(|id| p.item(id)).map(|it| display_title(it, lang)).unwrap_or_default()
        };
        let (count, target) = pane.update(cx, |p, cx| p.item_count(cx));
        let (session, session_bar) = self.session_readout(&c, cx);
        // On a small laptop two progress bars can crowd out the title.
        // Keep both numeric readouts, including their targets.
        let compact = target.is_some() && session_bar.is_some() && layout.is_some_and(|l| l.width < 1150.0);
        let count = match target {
            Some(t) => {
                let status = TargetStatus::progress(count, t.chars(), t.max_chars());
                let text = format!("{} / {}", i18n::format_int(count), lang.format_chars(t.chars()));
                div()
                    .id("focus-count")
                    .debug_selector(|| "focus-target".into())
                    .role(Role::Status)
                    .aria_label(text.clone())
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(text)
                    .when(!compact, |d| d.child(widgets::target_bar(status, Some(64.0), 4.0, &c)))
            }
            None => {
                let text = lang.format_chars(count);
                div().id("focus-count").role(Role::Status).aria_label(text.clone()).child(text)
            }
        };
        let session = div()
            .id("focus-session")
            .debug_selector(|| "focus-session".into())
            .role(Role::Status)
            .aria_label(session.clone())
            .flex()
            .items_center()
            .gap_2()
            .child(session)
            .children(session_bar.filter(|_| !compact));
        let style = ButtonCustomVariant::new(cx).foreground(ink).hover(ink.opacity(0.1)).active(ink.opacity(0.18));
        let button = |id: &'static str| {
            widgets::button(id).custom(style).when(framed, |b| b.large().h(key_height).rounded(px(2.0)))
        };
        let (mode, zoom) = editor.as_ref().map_or((WritingMode::Vertical, 1.0), |e| {
            let e = e.read(cx);
            (e.mode(), e.zoom())
        });
        // The frame's own trim underlines the current direction. The plain
        // bar keeps its raised segment and the app accent on light paper.
        let chosen_ink = if framed || paper.l > 0.5 { c.accent } else { ink };
        let chosen_style =
            ButtonCustomVariant::new(cx).foreground(chosen_ink).hover(ink.opacity(0.06)).active(ink.opacity(0.1));
        let other_style = ButtonCustomVariant::new(cx)
            .foreground(ink.opacity(0.72))
            .hover_foreground(ink)
            .hover(ink.opacity(0.1))
            .active(ink.opacity(0.18));
        let mode_tip = lang.t("mode.toggle");
        let mut mode_pair = div()
            .id("focus-mode")
            .role(Role::RadioGroup)
            .flex()
            .items_center()
            .gap(px(1.0))
            .when(!framed, |d| d.p(px(2.0)).rounded(px(7.0)).bg(ink.opacity(0.07)));
        for (m, id, label, name) in [
            (WritingMode::Vertical, "focus-mode-v", "mode.toggle_v", "mode.vertical"),
            (WritingMode::Horizontal, "focus-mode-h", "mode.toggle_h", "mode.horizontal"),
        ] {
            let chosen = m == mode;
            let pane = pane.clone();
            let key = if framed {
                div().border_b_2().border_color(if chosen { c.accent } else { gpui_kit::transparent_black() })
            } else {
                div().rounded_md().when(chosen, |d| d.bg(paper).shadow_sm())
            };
            mode_pair = mode_pair.child(
                key.child(
                    widgets::button(id)
                        .debug_selector(move || id.into())
                        .when(framed, |b| b.large().h(key_height - px(2.0)).rounded(px(2.0)))
                        .when(wide, |b| b.min_w(px(62.0)))
                        .custom(if chosen { chosen_style } else { other_style })
                        .disabled(!chosen && editor.as_ref().is_some_and(|e| e.read(cx).mode_locked()))
                        .label(lang.t(label))
                        .accessibility_label(lang.t(name))
                        .role(Role::RadioButton)
                        .toggled(chosen)
                        .on_click(move |_, _, cx| {
                            if !chosen {
                                pane.update(cx, |p, cx| p.toggle_mode(cx));
                            }
                        })
                        .key_tip(mode_tip.clone(), "rq_editor::ToggleWritingMode", cx),
                ),
            );
        }
        // The text's size and the page's look live in one menu, so the bar
        // keeps to what the page is, its direction and the way out; the size
        // heads the menu as it stands now.
        let current = preset.id.clone();
        let presets: Vec<(String, String)> =
            focus::presets(cx).all().map(|p| (p.id.clone(), p.display_name(lang))).collect();
        let ws = cx.entity().downgrade();
        let (edit, presets_label) = (lang.t("focus.edit_presets"), lang.t("focus.presets"));
        let size = lang.t_args("focus.text_size", &[("percent", &format!("{}%", (zoom * 100.0).round() as i32))]);
        let zooms = [
            (lang.t("cmd.zoom_in"), 0.1_f32, true),
            (lang.t("cmd.zoom_out"), -0.1, true),
            (lang.t("cmd.zoom_reset"), 0.0, (zoom - 1.0).abs() > f32::EPSILON),
        ];
        let appearance = button("focus-appearance")
            .when(wide, |b| b.min_w(px(120.0)))
            .debug_selector(|| "focus-appearance".into())
            .label(lang.t("focus.appearance"))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu =
                    zooms.iter().fold(menu.item(PopupMenuItem::label(size.clone())), |menu, (name, step, on)| {
                        let (editor, step) = (editor.clone(), *step);
                        menu.item(PopupMenuItem::new(name.clone()).disabled(!on).on_click(move |_, _, cx| {
                            if let Some(e) = &editor {
                                e.update(cx, |e, cx| {
                                    let z = if step == 0.0 { 1.0 } else { e.zoom() + step };
                                    e.set_zoom(z, cx);
                                });
                            }
                        }))
                    });
                let menu = presets.iter().fold(
                    menu.separator().item(PopupMenuItem::label(presets_label.clone())),
                    |menu, (id, name)| {
                        let (ws, id) = (ws.clone(), id.clone());
                        menu.item(PopupMenuItem::new(name.clone()).checked(id == current).on_click(
                            move |_, window, cx| {
                                let _ = ws.update(cx, |ws, cx| ws.choose_preset(id.clone(), window, cx));
                            },
                        ))
                    },
                );
                let ws = ws.clone();
                menu.separator().item(PopupMenuItem::new(edit.clone()).on_click(move |_, _, cx| {
                    let _ = ws.update(cx, |_, cx| cx.emit(super::WorkspaceEvent::OpenFocusPresets));
                }))
            });
        let exit = button("focus-exit")
            .debug_selector(|| "focus-exit".into())
            .when(framed, |b| b.w(key_height))
            .on_click(cx.listener(|ws, _, window, cx| ws.leave_focus_mode(window, cx)))
            .icon_key_tip(IconName::Close, lang.t("focus.exit"), "ruqoku::ToggleFocusMode", cx);
        // The bar's surface a step off the page, lighter on light paper and
        // darker on dark, so it reads as a thing laid on the page and not as
        // a patch of it.
        let surface = if paper.l > 0.5 {
            widgets::blend_hsla(paper, gpui_kit::white(), 0.6)
        } else {
            widgets::blend_hsla(paper, gpui_kit::black(), 0.3)
        }
        .opacity(0.97);
        let bar = div()
            .id("focus-bar")
            .debug_selector(|| "focus-bar".into())
            .track_focus(&bar_focus)
            .role(Role::Toolbar)
            .aria_label(lang.t("cmd.toggle_focus_mode"))
            .occlude()
            .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    ws.restore_focus(window, cx);
                }
            }))
            .flex()
            .items_center()
            .text_size(if wide { crate::scale::HEADING } else { crate::scale::TITLE })
            .text_color(c.muted);
        let title = widgets::strong(div().debug_selector(|| "focus-title".into()).min_w_0().truncate().text_color(ink))
            .when(wide, |d| d.text_size(crate::scale::ARTICLE_TITLE))
            .child(title);
        let bar = if let Some(l) = layout {
            // No second surface or outer border: the keys sit on the same
            // translucent paper as the text, under one fine rule.
            let key = || {
                div()
                    .flex()
                    .flex_none()
                    .whitespace_nowrap()
                    .items_center()
                    .justify_center()
                    .h(key_height)
                    .bg(if c.dark { paper.opacity(0.55) } else { ink.opacity(0.07) })
            };
            let gap = px(if wide { 10.0 } else { 5.0 });
            let pad = px(if wide { 24.0 } else { 10.0 });
            let readouts = div()
                .flex()
                .items_center()
                .gap(gap)
                .min_w_0()
                .flex_1()
                .child(frame::mark(preset.frame, c.accent, paper))
                .child(title.flex_1().ml_2())
                .child(key().px(pad).child(count))
                .child(key().px(pad).child(session));
            let controls = div()
                .flex()
                .items_center()
                .gap(gap)
                .flex_none()
                .child(key().child(mode_pair))
                .child(key().child(appearance))
                .child(key().child(exit));
            bar.w_full()
                .h(px(l.footer))
                .border_t_1()
                .border_color(c.accent.opacity(0.5))
                .px_2()
                .gap(gap)
                .when(l.stacked, |d| d.flex_col().items_end())
                .child(readouts.when(l.stacked, |d| d.w_full()))
                .child(controls)
        } else {
            let controls = div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .p_0p5()
                .rounded_lg()
                .bg(ink.opacity(0.05))
                .child(mode_pair)
                .child(widgets::group_rule(&c).mx_1())
                .child(appearance);
            bar.max_w(gpui_kit::relative(0.96))
                .h(px(48.0))
                .pl_4()
                .pr_1p5()
                .gap_4()
                .rounded_xl()
                .border_1()
                .border_color(c.border)
                .bg(surface)
                .shadow_md()
                .child(title.max_w(px(320.0)))
                .child(widgets::group_rule(&c))
                .child(count)
                .child(widgets::group_rule(&c))
                .child(session)
                .child(controls)
                .child(exit)
        };
        let bar = match state {
            _ if cx.reduce_motion() => bar.into_any_element(),
            Bar::Leaving => bar
                .with_animation("focus-bar-out", Animation::new(FADE).with_easing(ease_in_out), |b, t| {
                    b.opacity(1.0 - t)
                })
                .into_any_element(),
            _ => bar
                .with_animation("focus-bar-in", Animation::new(FADE).with_easing(ease_in_out), |b, t| b.opacity(t))
                .into_any_element(),
        };
        let (side, bottom) = layout.map_or((0.0, 24.0), |l| (l.pad, l.pad * 0.5));
        Some(
            div()
                .absolute()
                .left(px(side))
                .right(px(side))
                .bottom(px(bottom))
                .flex()
                .justify_center()
                .child(bar)
                .into_any_element(),
        )
    }
}
