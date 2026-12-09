//! The web snapshot viewer (§12.3): a web page's saved copy, read natively
//! in the interface font with its own text zoom and in-page find (RS-7),
//! under a header with the page's title, address, capture date and actions
//! (RS-8); or, with no copy, the bookmark and its notes (RS-9).

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui_kit::base::{RangeHighlight, RenderedText, TextView, TextViewState, TextViewStyle};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::{
    App, AppContext, ClickEvent, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, ImageSource,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render, RenderImage, Role, SharedUri, Styled,
    Subscription, Task, Window, canvas, div, prelude::*, px, relative, rems,
};

use ruqoku_core::i18n;
use ruqoku_core::images;
use ruqoku_core::project::{ItemId, TextKind, WebPageRef, WebPageSource, display_title};
use ruqoku_core::search::{Matcher, QueryOptions};
use ruqoku_core::web::{self, PageError, PageMarkdown, WebUrl};
use ruqoku_editor::Translate;
use ruqoku_editor::actions::{ZoomIn, ZoomOut, ZoomReset};
use ruqoku_editor::keymap::context::EDITOR;

use crate::actions::CloseFind;
use crate::image_view::render_image;
use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel};
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

/// The reading size at 100 %, in logical pixels.
const READ_SIZE: f32 = 16.0;
/// The text zoom range, as a factor of [`READ_SIZE`] (RS-7).
const ZOOM_RANGE: (f32, f32) = (0.5, 3.0);
/// What one step of the zoom keys multiplies the text size by.
const ZOOM_STEP: f32 = 1.1;
/// The longest line, in characters of the reading size: a full-width
/// character is about one em wide.
const MEASURE: f32 = 40.0;
/// The least space either side of the text.
const MARGIN: f32 = 24.0;
/// The most pixels a page's picture is decoded with. A reading column never
/// shows more, so a larger picture is reduced (RS-5).
const PICTURE_PIXELS: u64 = 4_000_000;

/// The saved page's pictures, decoded off the UI thread: the only images
/// the viewer can show (SP-8).
#[derive(Clone, Default)]
pub struct Pictures(Arc<HashMap<String, Arc<RenderImage>>>);

/// What stands for an image the page's own `assets/` does not hold.
static NOTHING: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let blank = image::RgbaImage::new(1, 1);
    Arc::new(RenderImage::new(vec![image::Frame::new(blank)]))
});

impl Pictures {
    /// Decodes the pictures `srcs` name that the item's own `assets/` holds
    /// (SP-8). Blocks, so it runs off the UI thread.
    pub fn load(source: &WebPageSource, srcs: Vec<String>) -> Pictures {
        let decoded = srcs
            .into_iter()
            .filter_map(|src| {
                let name = web::local_asset(&src)?;
                let bytes = source.asset(name.as_str())?;
                let picture = images::decode(&bytes, PICTURE_PIXELS).ok()?;
                let (image, _, _) = render_image(picture)?;
                Some((src, Arc::new(image)))
            })
            .collect();
        Pictures(Arc::new(decoded))
    }

    /// What the viewer shows for the image at `uri`: the decoded picture of
    /// that name, or an empty one. Never a source GPUI would load, so no
    /// image is fetched or read from anywhere (SP-8).
    pub fn resolve(&self, uri: &SharedUri) -> ImageSource {
        ImageSource::Render(self.0.get::<str>(uri).unwrap_or(&*NOTHING).clone())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn drop_all(&self, cx: &mut App) {
        for image in self.0.values() {
            cx.drop_image(image.clone(), None);
        }
    }
}

/// Opens `url` in the system browser when it is an `http` or `https`
/// address, and says whether it did (SP-7).
pub fn follow_link(url: &str, cx: &mut App) -> bool {
    let Some(url) = WebUrl::parse(url) else { return false };
    cx.open_url(url.as_str());
    true
}

/// Whether `ev` is a click that opens a link: a left or middle click, a
/// key press, or a tap.
fn opens_link(ev: &ClickEvent) -> bool {
    match ev {
        ClickEvent::Mouse(click) => matches!(click.up.button, MouseButton::Left | MouseButton::Middle),
        ClickEvent::Keyboard(_) => true,
        ClickEvent::Touch(tap) => !tap.long_press,
    }
}

enum Body {
    Loading,
    Page {
        text: Entity<TextViewState>,
        pictures: Pictures,
        /// The rendered text as last counted, and its characters.
        counted: Option<(RenderedText, usize)>,
        _parsed: Subscription,
    },
    /// No saved copy (RS-9).
    Bookmark,
    Failed(PageError),
}

/// In-page find (RS-7).
struct FindBar {
    input: Entity<InputState>,
    /// The query the matches are for.
    query: String,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    /// The rendered text the matches index.
    searched: Option<RenderedText>,
    _subs: Vec<Subscription>,
}

pub struct WebView {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    item: ItemId,
    focus: FocusHandle,
    body: Body,
    /// The read under way; a new one replaces it.
    work: Option<Task<()>>,
    /// The text zoom, a factor of [`READ_SIZE`]. Not saved.
    zoom: f32,
    find: Option<FindBar>,
    notes: Entity<TextareaState>,
    /// The notes as last read or saved; none until read.
    notes_text: Option<String>,
    /// The reading area's width when last drawn.
    width: Rc<Cell<Pixels>>,
    _subs: Vec<Subscription>,
}

impl Focusable for WebView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<()> for WebView {}

impl WebView {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        item: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let notes = cx.new(|cx| TextareaState::new(window, cx));
        let subs = vec![
            widgets::placeholder(&notes, "inspector.notes_hint", window, cx),
            cx.subscribe(&notes, |this: &mut Self, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.save_notes(cx);
                }
            }),
            cx.subscribe_in(&project, window, |this: &mut Self, _, ev: &ProjectEvent, window, cx| match ev {
                ProjectEvent::PageChanged(id) if *id == this.item => this.reload(cx),
                ProjectEvent::Capturing(id) | ProjectEvent::Captured(id, _) if *id == this.item => cx.notify(),
                ProjectEvent::PlainChanged(id, TextKind::Notes, text) if *id == this.item => {
                    this.notes_changed(text, window, cx)
                }
                _ => {}
            }),
            // RS-5: the decoded pictures go with the viewer.
            cx.on_release(|this: &mut Self, cx| {
                if let Body::Page { pictures, .. } = &this.body {
                    pictures.drop_all(cx);
                }
            }),
        ];
        let mut view = WebView {
            project,
            notices,
            item,
            focus: cx.focus_handle(),
            body: Body::Loading,
            work: None,
            zoom: 1.0,
            find: None,
            notes,
            notes_text: None,
            width: Rc::new(Cell::new(px(0.0))),
            _subs: subs,
        };
        view.reload(cx);
        view.read_notes(window, cx);
        view
    }

    pub fn item(&self) -> &ItemId {
        &self.item
    }

    fn page<'a>(&self, cx: &'a App) -> Option<&'a WebPageRef> {
        self.project.read(cx).project().item(&self.item)?.webpage.as_ref()
    }

    fn url(&self, cx: &App) -> Option<WebUrl> {
        self.page(cx)?.url.clone()
    }

    /// The page's title, or the item's.
    fn title(&self, cx: &App) -> String {
        let p = self.project.read(cx).project();
        match self.page(cx).and_then(|w| w.page_title.clone()) {
            Some(t) if !t.trim().is_empty() => t,
            _ => p.item(&self.item).map(|it| display_title(it, cx.lang())).unwrap_or_default(),
        }
    }

    /// The saved copy's text as it is shown, once it is.
    pub fn text(&self) -> Option<&Entity<TextViewState>> {
        match &self.body {
            Body::Page { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The pictures the shown copy holds.
    pub fn pictures(&self) -> Option<&Pictures> {
        match &self.body {
            Body::Page { pictures, .. } => Some(pictures),
            _ => None,
        }
    }

    /// Whether the item is shown as a bookmark (RS-9).
    pub fn is_bookmark(&self) -> bool {
        matches!(self.body, Body::Bookmark)
    }

    /// Why the saved copy cannot be shown.
    pub fn failure(&self) -> Option<PageError> {
        match self.body {
            Body::Failed(e) => Some(e),
            _ => None,
        }
    }

    pub fn notes(&self) -> &Entity<TextareaState> {
        &self.notes
    }

    /// Reads the saved copy again; what is shown stays until it is ready.
    /// A bookmark has none to read (RS-9).
    fn reload(&mut self, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        if self.page(cx).is_none_or(|w| w.bookmark_only) {
            self.work = None;
            return self.show(Body::Bookmark, cx);
        }
        let Some(source) = p.web_page_source(&self.item) else {
            return self.show(Body::Failed(PageError::Missing), cx);
        };
        let read = cx.background_spawn(async move {
            let PageMarkdown { markdown, pictures } = web::markdown(&source.read_page()?);
            Ok::<_, PageError>((markdown, Pictures::load(&source, pictures)))
        });
        self.work = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |v, cx| {
                v.work = None;
                let body = match read {
                    Ok((markdown, pictures)) => {
                        let text = cx.new(|cx| TextViewState::markdown(&markdown, cx));
                        let parsed = cx.observe(&text, |v: &mut Self, _, cx| v.parsed(cx));
                        Body::Page { text, pictures, counted: None, _parsed: parsed }
                    }
                    Err(e) => Body::Failed(e),
                };
                v.show(body, cx);
            });
        }));
    }

    fn show(&mut self, body: Body, cx: &mut Context<Self>) {
        if let Body::Page { pictures, .. } = std::mem::replace(&mut self.body, body) {
            pictures.drop_all(cx);
        }
        self.parsed(cx);
        cx.notify();
    }

    /// The text's parse landed, or the text changed: what is counted and
    /// found follows.
    fn parsed(&mut self, cx: &mut Context<Self>) {
        if let Body::Page { text, counted, .. } = &mut self.body {
            let rendered = text.read(cx).rendered_text();
            if counted.as_ref().is_some_and(|(r, _)| *r == rendered) {
                return;
            }
            let n = rendered.as_str().chars().filter(|c| !c.is_whitespace()).count();
            *counted = Some((rendered, n));
        }
        self.search(cx);
    }

    fn read_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let file = self.project.read(cx).project().plain_file(&self.item, TextKind::Notes);
        let read = cx.background_spawn(async move { file.read() });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |v, window, cx| match read {
                Ok(text) => v.notes_changed(&text, window, cx),
                Err(e) => tracing::warn!(item = %v.item, error = %e, "a web page's notes could not be read"),
            });
        })
        .detach();
    }

    fn notes_changed(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.notes_text = Some(text.to_string());
        if self.notes.read(cx).value().as_ref() != text {
            let text = text.to_string();
            self.notes.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        cx.notify();
    }

    fn save_notes(&mut self, cx: &mut Context<Self>) {
        let text = self.notes.read(cx).value().to_string();
        if self.notes_text.as_ref().is_none_or(|t| *t == text) {
            return;
        }
        self.notes_text = Some(text.clone());
        let id = self.item.clone();
        self.project.update(cx, |m, cx| m.save_plain(&id, TextKind::Notes, &text, cx));
    }

    /// "Open original in browser" (RS-8, RS-9).
    pub fn open_original(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.url(cx) {
            follow_link(url.as_str(), cx);
        }
    }

    /// "Copy URL" (RS-8).
    pub fn copy_url(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.url(cx) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(url.as_str().to_string()));
        let msg = cx.t("webpage.url_copied");
        self.notices.update(cx, |n, cx| n.text(msg, cx));
    }

    /// "Capture again" (RS-8): a saved copy is replaced only once the writer
    /// confirms; a bookmark, or a copy that cannot be read, has none to lose.
    pub fn capture_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let readable = !matches!(self.body, Body::Failed(_));
        let has_copy = readable && self.page(cx).is_some_and(|w| !w.bookmark_only);
        if self.url(cx).is_none() || self.project.read(cx).is_capturing(&self.item) {
            return;
        }
        let (project, item) = (self.project.clone(), self.item.clone());
        if !has_copy {
            return project.update(cx, |m, cx| m.capture(&item, cx));
        }
        let lang = cx.lang();
        let msg = lang.t_args("webpage.capture_again_confirm", &[("title", &self.title(cx))]);
        let detail = lang.t("webpage.capture_again_detail");
        let answer = widgets::confirm(&msg, Some(&detail), "webpage.capture_again", window, cx);
        cx.spawn(async move |_, cx| {
            if answer.await {
                let _ = project.update(cx, |m, cx| m.capture(&item, cx));
            }
        })
        .detach();
    }

    pub fn cancel_capture(&mut self, cx: &mut Context<Self>) {
        let item = self.item.clone();
        self.project.update(cx, |m, cx| m.cancel_capture(&item, cx));
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Multiplies the text size by `factor`, within [`ZOOM_RANGE`] (RS-7).
    pub fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        self.zoom = (self.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        cx.notify();
    }

    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.zoom = 1.0;
        cx.notify();
    }

    /// What the pane's footer says of the page: its length and the zoom.
    pub fn summary(&self, cx: &App) -> Vec<String> {
        let Body::Page { counted: Some((_, chars)), .. } = &self.body else { return Vec::new() };
        let lang = cx.lang();
        vec![lang.t_args("unit.chars", &[("n", &i18n::format_int(*chars))]), percent(self.zoom)]
    }

    pub fn find_open(&self) -> bool {
        self.find.is_some()
    }

    /// `Mod+F` (RS-7): the find bar opens, or its field takes focus, with
    /// the selected text as the query when it is on one line.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.text().map(|t| t.read(cx).selected_text()).unwrap_or_default();
        let selected = selected.trim();
        let phrase = (!selected.is_empty() && !selected.contains('\n')).then(|| selected.to_string());
        let input = match &self.find {
            Some(bar) => bar.input.clone(),
            None => {
                let input = cx.new(|cx| InputState::new(window, cx));
                let subs = vec![
                    widgets::placeholder(&input, "find.placeholder", window, cx),
                    cx.subscribe(&input, |this: &mut Self, _, ev: &InputEvent, cx| match ev {
                        InputEvent::Change => this.search(cx),
                        InputEvent::PressEnter { shift, .. } => this.find_step(!*shift, cx),
                        _ => {}
                    }),
                ];
                self.find = Some(FindBar {
                    input: input.clone(),
                    query: String::new(),
                    matches: Vec::new(),
                    current: None,
                    searched: None,
                    _subs: subs,
                });
                input
            }
        };
        input.update(cx, |s, cx| {
            if let Some(p) = phrase {
                s.set_value(p, window, cx);
            }
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.search(cx);
        cx.notify();
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some()
            && let Some(text) = self.text()
        {
            text.update(cx, |t, cx| t.clear_range_highlights(cx));
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The matches of the query in the shown text, and the current one.
    pub fn matches(&self) -> Option<(&[Range<usize>], Option<usize>)> {
        self.find.as_ref().map(|b| (b.matches.as_slice(), b.current))
    }

    /// Finds the query in the text as it is shown now.
    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else { return };
        let query = bar.input.read(cx).value().to_string();
        let rendered = match &self.body {
            Body::Page { text, .. } => Some(text.read(cx).rendered_text()),
            _ => None,
        };
        if query == bar.query && rendered == bar.searched {
            return;
        }
        let found = |r: &RenderedText| match Matcher::new(&QueryOptions::default().into_query(query.clone())) {
            Ok(m) => m.find_in(r.as_str()),
            Err(_) => Vec::new(),
        };
        let matches = rendered.as_ref().map(found).unwrap_or_default();
        // A new query starts at the first match; the same one, found again
        // in a changed text, keeps its place as far as it can.
        bar.current = match bar.current {
            Some(i) if query == bar.query => Some(i.min(matches.len().saturating_sub(1))),
            _ => None,
        }
        .or(Some(0))
        .filter(|_| !matches.is_empty());
        bar.query = query;
        bar.matches = matches;
        bar.searched = rendered;
        self.paint_matches(true, cx);
        cx.notify();
    }

    /// F3 / Shift+F3, Enter / Shift+Enter in the find bar (RS-7).
    pub fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else { return };
        let n = bar.matches.len();
        if n == 0 {
            return;
        }
        bar.current = Some(match bar.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        });
        self.paint_matches(true, cx);
        cx.notify();
    }

    fn paint_matches(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let (Some(bar), Some(text)) = (&self.find, self.text()) else { return };
        let c = chrome(cx);
        let (mut all, mut current) = (c.warning, c.warning);
        all.a = 0.3;
        current.a = 0.75;
        let highlights: Vec<RangeHighlight> = bar
            .matches
            .iter()
            .enumerate()
            .map(|(i, r)| RangeHighlight::new(r.clone(), if Some(i) == bar.current { current } else { all }))
            .collect();
        let at = bar.current.and_then(|i| bar.matches.get(i)).cloned();
        text.update(cx, |t, cx| {
            if let Err(e) = t.set_range_highlights(highlights, cx) {
                tracing::warn!(error = ?e, "find matches could not be shown");
            }
            if reveal && let Some(at) = at {
                let _ = t.reveal_range(at, cx);
            }
        });
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let page = self.page(cx).cloned();
        let url = page.as_ref().and_then(|w| w.url.clone());
        let capturing = self.project.read(cx).is_capturing(&self.item);
        let icon = widgets::page_icon(page.as_ref());
        let address = url.as_ref().map_or_else(|| lang.t("webpage.no_address"), |u| u.shown());
        let captured = page
            .as_ref()
            .and_then(|w| w.captured)
            .map(|t| lang.t_args("webpage.captured_at", &[("time", &lang.format_timestamp(t))]));
        let action = |id: &'static str, icon: gpui_kit::assets::IconName, key: &str| {
            Button::new(id).ghost().xsmall().icon_tip(icon, lang.t(key)).disabled(url.is_none())
        };
        div()
            .id("web-header")
            .flex_none()
            .px_3()
            .py_2()
            .flex()
            .items_start()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .child(div().pt(px(2.0)).child(Icon::new(icon).small().text_color(c.muted)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .debug_selector(|| "web-title".into())
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(self.title(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .text_xs()
                            .text_color(c.muted)
                            .child(div().min_w_0().truncate().debug_selector(|| "web-url".into()).child(address))
                            .children(captured.map(|t| div().flex_none().child(t))),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div().debug_selector(|| "web-open-original".into()).child(
                            action(
                                "web-open-original",
                                gpui_kit::assets::IconName::ExternalLink,
                                "webpage.open_original",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.open_original(cx))),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "web-capture-again".into()).child(
                            action("web-capture-again", gpui_kit::assets::IconName::RefreshCw, "webpage.capture_again")
                                .disabled(url.is_none() || capturing)
                                .on_click(cx.listener(|this, _, window, cx| this.capture_again(window, cx))),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "web-copy-url".into()).child(
                            action("web-copy-url", gpui_kit::assets::IconName::Copy, "webpage.copy_url")
                                .on_click(cx.listener(|this, _, _, cx| this.copy_url(cx))),
                        ),
                    ),
            )
    }

    fn render_find(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let bar = self.find.as_ref()?;
        let lang = cx.lang();
        let c = chrome(cx);
        let empty = bar.query.is_empty();
        let n = bar.matches.len();
        let status = match bar.current {
            _ if empty => None,
            _ if n == 0 => Some((lang.t("find.none"), c.danger)),
            Some(i) => Some((
                lang.t_args("find.count", &[("n", &i18n::format_int(i + 1)), ("total", &i18n::format_int(n))]),
                c.muted,
            )),
            None => Some((lang.t_args("find.total", &[("total", &i18n::format_int(n))]), c.muted)),
        };
        let nav = |id: &'static str,
                   icon: gpui_kit::assets::IconName,
                   tip: &str,
                   cmd: &str,
                   forward: bool,
                   cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon_tip(icon, widgets::tip_with_key(cx, tip, cmd))
                .disabled(n == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.find_step(forward, cx)))
        };
        Some(
            div()
                .id("web-find")
                .debug_selector(|| "web-find".into())
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(c.border)
                .bg(c.bg)
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
                // The field reports Enter and passes it on; taken here, so
                // that it is not typed over a selected query.
                .on_action(|_: &Enter, _, _| {})
                .child(div().flex_1().min_w_0().max_w(px(360.0)).child(Input::new(&bar.input).xsmall()))
                .child(div().flex_none().min_w(px(64.0)).text_xs().when_some(status, |d, (s, color)| {
                    d.text_color(color).child(widgets::readout("web-find-status", s, n == 0))
                }))
                .child(nav(
                    "web-find-prev",
                    gpui_kit::assets::IconName::ArrowUp,
                    "find.previous",
                    "ruqoku::FindPrevious",
                    false,
                    cx,
                ))
                .child(nav(
                    "web-find-next",
                    gpui_kit::assets::IconName::ArrowDown,
                    "find.next",
                    "ruqoku::FindNext",
                    true,
                    cx,
                ))
                .child(div().flex_1())
                .child(
                    Button::new("web-find-close")
                        .ghost()
                        .xsmall()
                        .icon_tip(
                            gpui_kit::component::IconName::Close,
                            widgets::tip_with_key(cx, "find.close", "ruqoku::CloseFind"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                ),
        )
    }

    /// The capture under way, over a copy that stays until it is replaced.
    fn render_capturing_banner(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        div()
            .id("web-capturing")
            .debug_selector(|| "web-capturing".into())
            .role(Role::Status)
            .aria_label(lang.t("webpage.capturing_again"))
            .flex_none()
            .px_3()
            .py_1()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .text_xs()
            .text_color(c.muted)
            .child(Spinner::new().xsmall().color(c.muted))
            .child(div().flex_1().min_w_0().truncate().child(lang.t("webpage.capturing_again")))
            .child(
                Button::new("web-cancel-capture")
                    .ghost()
                    .xsmall()
                    .label(lang.t("common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_capture(cx))),
            )
    }

    /// A page with nothing to show yet, being captured.
    fn render_capturing(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        placard("web-capturing", Spinner::new().large().color(c.muted).into_any_element(), cx)
            .role(Role::Status)
            .aria_label(lang.t("webpage.capturing"))
            .child(div().text_center().child(lang.t("webpage.capturing")))
            .child(
                Button::new("web-cancel-capture")
                    .small()
                    .label(lang.t("common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_capture(cx))),
            )
    }

    /// RS-9: the address kept, with the notes in place.
    fn render_bookmark(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let has_url = self.url(cx).is_some();
        let ready = self.notes_text.is_some();
        div()
            .id("web-bookmark")
            .debug_selector(|| "web-bookmark".into())
            .size_full()
            .overflow_y_scroll()
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(560.0))
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_sm()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .text_color(c.muted)
                            .child(Icon::new(gpui_kit::assets::IconName::Bookmark).small())
                            .child(div().flex_1().min_w_0().child(lang.t("webpage.bookmark"))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("web-bookmark-open")
                                    .small()
                                    .icon(gpui_kit::assets::IconName::ExternalLink)
                                    .label(lang.t("webpage.open_original"))
                                    .disabled(!has_url)
                                    .on_click(cx.listener(|this, _, _, cx| this.open_original(cx))),
                            )
                            .child(
                                Button::new("web-bookmark-capture")
                                    .small()
                                    .icon(gpui_kit::assets::IconName::RefreshCw)
                                    .label(lang.t("webpage.capture_again"))
                                    .disabled(!has_url)
                                    .on_click(cx.listener(|this, _, window, cx| this.capture_again(window, cx))),
                            ),
                    )
                    .child(div().pt_2().text_xs().text_color(c.muted).child(lang.t("inspector.notes")))
                    .child(div().debug_selector(|| "web-notes".into()).h(px(220.0)).child(
                        Textarea::new(&self.notes).aria_label(lang.t("inspector.notes")).h_full().readonly(!ready),
                    )),
            )
    }

    fn render_failed(&self, error: PageError, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let has_url = self.url(cx).is_some();
        let icon = Icon::new(gpui_kit::assets::IconName::TriangleAlert).large().text_color(c.muted);
        placard("web-failed", icon.into_any_element(), cx)
            .role(Role::Group)
            .aria_label(error.message(lang))
            .child(div().text_center().child(error.message(lang)))
            .child(
                div().debug_selector(|| "web-failed-capture".into()).child(
                    Button::new("web-failed-capture")
                        .small()
                        .label(lang.t("webpage.capture_again"))
                        .disabled(!has_url)
                        .on_click(cx.listener(|this, _, window, cx| this.capture_again(window, cx))),
                ),
            )
    }

    fn render_page(
        &self,
        text: &Entity<TextViewState>,
        pictures: &Pictures,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let c = chrome(cx);
        let size = READ_SIZE * self.zoom;
        let gutter = ((self.width.get().as_f32() - size * MEASURE) / 2.0).max(MARGIN);
        let mut selection = c.accent;
        selection.a = 0.25;
        let style = TextViewStyle::default()
            .with_foreground(c.fg)
            .with_muted_foreground(c.muted)
            .with_link(c.accent)
            .with_selection(selection)
            .with_code_background(c.surround)
            .with_border(c.border)
            .with_dark(cx.theme().mode.is_dark())
            .with_paragraph_gap(rems(1.0));
        let pictures = pictures.clone();
        let measure = self.width.clone();
        let weak = cx.entity().downgrade();
        let probe = canvas(
            move |bounds, window, _| {
                if measure.get() != bounds.size.width {
                    measure.set(bounds.size.width);
                    let weak = weak.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .id("web-page")
            .debug_selector(|| "web-page".into())
            .relative()
            .size_full()
            .text_size(px(size))
            .line_height(relative(1.8))
            .child(probe)
            .child(
                TextView::new(text)
                    .scrollable(true)
                    .selectable(true)
                    .style(style)
                    .image_source(move |uri| pictures.resolve(uri))
                    .on_link_click(|url, ev, _, cx| {
                        if opens_link(ev) {
                            follow_link(url, cx);
                        }
                    })
                    .px(px(gutter))
                    .pt_4(),
            )
    }
}

/// A message in the middle of the viewer, under `icon`.
fn placard(id: &'static str, icon: gpui_kit::AnyElement, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let c = chrome(cx);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .max_w(px(360.0))
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .text_sm()
        .text_color(c.muted)
        .child(icon)
}

fn percent(zoom: f32) -> String {
    format!("{}%", (zoom * 100.0).round() as i32)
}

impl Render for WebView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let capturing = self.project.read(cx).is_capturing(&self.item);
        let header = self.render_header(cx);
        let find = self.render_find(cx);
        let (banner, body) = match &self.body {
            Body::Page { text, pictures, .. } => {
                let text = text.clone();
                let pictures = pictures.clone();
                let banner = capturing.then(|| self.render_capturing_banner(cx));
                (banner, self.render_page(&text, &pictures, cx).into_any_element())
            }
            _ if capturing => (None, self.render_capturing(cx).into_any_element()),
            Body::Loading => {
                (None, div().text_sm().text_color(c.muted).child(lang.t("pane.loading")).into_any_element())
            }
            Body::Bookmark => (None, self.render_bookmark(cx).into_any_element()),
            Body::Failed(e) => (None, self.render_failed(*e, cx).into_any_element()),
        };
        div()
            .id("web-view")
            .debug_selector(|| "web-view".into())
            .role(Role::Group)
            .aria_label(lang.t("webpage.viewer"))
            // The zoom keys are bound in the Editor context (§16.2), so the
            // viewer takes them from there, as the image viewer does (RS-7).
            .key_context(EDITOR)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(1.0 / ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.reset_zoom(cx)))
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| {
                if this.find_open() {
                    this.close_find(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(c.bg)
            .child(header)
            .children(banner)
            .children(find)
            .child(div().flex_1().min_h_0().flex().items_center().justify_center().child(body))
    }
}
