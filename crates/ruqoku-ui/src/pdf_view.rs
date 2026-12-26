//! A continuous, fit-width reader for a copied research PDF. Only the
//! visible pages have bitmaps and glyph positions. Find uses the same
//! unpaginated UTF-8 text as project search.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::component::scroll::{ScrollableElement, ScrollbarAxis};
use gpui_kit::component::Disableable;
use gpui_kit::{
    App, AppContext, Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, PinchEvent, Pixels,
    Point, Render, RenderImage, Role, ScrollHandle, Size, StatefulInteractiveElement, Styled, Subscription, Task,
    Window, canvas, div, fill, img, outline, point, prelude::*, px, rgb,
};

use ruqoku_core::pdf::{self, Document, Layer, PdfError};
use ruqoku_core::project::ItemId;
use ruqoku_core::search::Query;
use ruqoku_editor::Translate;
use ruqoku_editor::actions as ed;
use ruqoku_editor::keymap::context::EDITOR;

use crate::actions::CloseFind;
use crate::image_view::{laid, render_image};
use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::toolbar::fit::{Part, Ruler};
use crate::viewer_find::{FindBar, FindBeyond, FindTarget};
use crate::widgets::{self, IconButton, Named};

const GAP: f32 = 28.0;
const ZOOM_STEP: f32 = 1.25;
const ZOOM_RANGE: (f32, f32) = (0.5, 4.0);
const EDGE_ON_LIGHT: u32 = 0x793500;
const EDGE_ON_DARK: u32 = 0xF7C948;

#[derive(Clone, Copy, PartialEq)]
enum Highlight {
    Selection,
    Current,
    Other,
}

impl Highlight {
    // A PDF is already rasterized. Keep the tint light over the ink
    // and distinguish the current match by its edge instead.
    fn tint(self, c: &Chrome) -> Hsla {
        let found: Hsla = rgb(if c.eink { 0x808080 } else { 0xFFA000 }).into();
        match self {
            Self::Selection => c.accent.opacity(0.30),
            Self::Current => found.opacity(if c.eink { 0.40 } else { 0.25 }),
            Self::Other => found.opacity(if c.eink { 0.28 } else { 0.16 }),
        }
    }

    fn edges(self, c: &Chrome) -> Vec<Hsla> {
        match self {
            Self::Current if c.eink => vec![gpui_kit::black(), gpui_kit::white()],
            Self::Current => vec![rgb(EDGE_ON_LIGHT).into(), rgb(EDGE_ON_DARK).into()],
            Self::Other if c.eink => vec![rgb(0x808080).into()],
            Self::Selection | Self::Other => Vec::new(),
        }
    }
}

// Join adjacent boxes along a line or column. Outlining individual glyphs
// would put a border through the middle of a word.
fn same_run(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let x = a.right().min(b.right()) - a.left().max(b.left());
    let y = a.bottom().min(b.bottom()) - a.top().max(b.top());
    // Allow a quarter-cell gap at any zoom. Require most of the larger
    // cross section to overlap so a wrapped line can't join a long run.
    let aligned =
        |across: Pixels, along: Pixels, a: Pixels, b: Pixels| across >= a.max(b) * 0.7 && along >= -a.min(b) * 0.25;
    aligned(y, x, a.size.height, b.size.height) || aligned(x, y, a.size.width, b.size.width)
}

#[test]
fn pdf_match_frames_follow_horizontal_and_vertical_runs() {
    for zoom in [ZOOM_RANGE.0, 1., ZOOM_RANGE.1] {
        let cell = |x, y, em| {
            let side = px(em * zoom);
            Bounds::new(point(px(x * zoom), px(y * zoom)), gpui_kit::size(side, side))
        };
        let first = cell(0., 0., 10.);
        let right = cell(10., 0., 10.);
        let below = cell(0., 10., 10.);
        assert!(same_run(first, right));
        assert!(same_run(first, below));
        assert!(same_run(first, cell(11.5, 1., 8.)));
        assert!(same_run(first, cell(1., 11.5, 8.)));
        assert!(!same_run(first, cell(10., 10., 10.)));
        assert!(!same_run(first, cell(20., 0., 10.)));
        assert!(!same_run(first.union(&right), below));
        assert!(!same_run(first.union(&below), right));
    }
}

#[test]
fn pdf_tints_keep_black_and_white_print_legible() {
    use crate::theme::{contrast, over, rgb_of};
    use ruqoku_core::theme::{BuiltIn, Colors, Theme};
    let black = rgb(0).into();
    let white = rgb(0xFFFFFF).into();
    for theme in [BuiltIn::Wara, BuiltIn::Eink] {
        for dark in [false, true] {
            let c = Chrome::new(&Colors::new(&Theme::BuiltIn(theme), dark, false, None));
            for kind in [Highlight::Current, Highlight::Other] {
                let tint = kind.tint(&c);
                assert!(contrast(over(tint, black), over(tint, white)) >= 7.0);
                let edges = kind.edges(&c);
                assert_eq!(edges.len(), if kind == Highlight::Current { 2 } else { c.eink as usize });
                for paper in [black, white] {
                    let seen = edges.iter().any(|edge| contrast(*edge, paper) >= 3.0);
                    assert!(seen || edges.is_empty(), "{theme:?}: a line that shows on any paper");
                }
                for color in edges.into_iter().chain([over(tint, white)]).filter(|_| c.eink) {
                    let v = rgb_of(color);
                    assert_eq!(v, (v & 0xFF) * 0x010101, "a grey on e-paper");
                }
            }
        }
    }
}

/// Logical pixels in the scrollable sheet. The final top is the bottom
/// of the sheet, including the margin after the last page.
#[derive(Default)]
struct Layout {
    viewport: Size<Pixels>,
    left: f32,
    width: f32,
    tops: Vec<f32>,
}

impl Layout {
    fn new(viewport: Size<Pixels>, zoom: f32, document: &Document) -> Self {
        let vw = viewport.width.as_f32();
        let width = ((vw - 2.0 * GAP) * zoom).round().max(1.0);
        let mut tops = Vec::with_capacity(document.sizes().len() + 1);
        let mut y = GAP;
        for &(w, h) in document.sizes() {
            tops.push(y);
            y += (width * h / w).round().max(1.0) + GAP;
        }
        tops.push(y);
        Self { viewport, left: GAP.max((vw - width) / 2.0), width, tops }
    }

    fn height(&self, page: usize) -> f32 {
        self.tops[page + 1] - self.tops[page] - GAP
    }

    fn page_at(&self, y: f32) -> usize {
        self.tops.partition_point(|top| *top <= y + GAP / 2.0).saturating_sub(1).min(self.tops.len() - 2)
    }

    fn bottom(&self) -> f32 {
        self.tops.last().copied().unwrap_or_default()
    }

    fn visible(&self, y: f32) -> Range<usize> {
        if self.tops.is_empty() {
            return 0..0;
        }
        self.page_at(y)..self.page_at(y + self.viewport.height.as_f32()) + 1
    }
}

struct Page {
    width: u32,
    image: Option<Arc<RenderImage>>,
    layer: Layer,
}

impl Page {
    fn read(doc: &Document, index: usize, width: u32) -> Self {
        let image = doc.render(index, width).ok().and_then(render_image).map(|(image, ..)| Arc::new(image));
        let layer = doc.layer(index).unwrap_or_default();
        Self { width, image, layer }
    }

    fn release(&mut self, cx: &mut App) {
        if let Some(image) = self.image.take() {
            cx.drop_image(image, None);
        }
    }
}

/// A page index and a byte offset in its text layer.
type Position = (usize, usize);

pub struct PdfView {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    item: ItemId,
    focus: FocusHandle,
    document: Option<Result<Arc<Document>, PdfError>>,
    opening: Option<Task<()>>,
    pages: HashMap<usize, Page>,
    rendering: Option<Task<()>>,
    scroll: ScrollHandle,
    layout: Layout,
    zoom: f32,
    page: usize,
    page_input: Entity<InputState>,
    last_y: f32,
    dragging: Option<Range<Position>>,
    selection: Option<Range<Position>>,
    copy_when_ready: bool,
    text: Option<Result<Arc<pdf::Text>, PdfError>>,
    reading: Option<Task<()>>,
    find: Option<FindBar>,
    searching: Option<Task<()>>,
    reveal: Option<Position>,
    _subs: Vec<Subscription>,
}

impl Focusable for PdfView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<FindBeyond> for PdfView {}

impl PdfView {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        item: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let page_input = cx.new(|cx| InputState::new(window, cx));
        let subs =
            vec![
                cx.subscribe(&project, |this: &mut Self, _, event: &ProjectEvent, cx| {
                    if let ProjectEvent::PageChanged(id) = event
                        && *id == this.item
                    {
                        this.reload(cx);
                    }
                }),
                cx.subscribe_in(&page_input, window, |this: &mut Self, input, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => {
                            if let Ok(n) = input.read(cx).value().trim().parse::<usize>() {
                                this.go_to(n.saturating_sub(1), cx);
                            }
                            this.focus.focus(window, cx);
                        }
                        InputEvent::Blur => cx.notify(),
                        _ => {}
                    }
                }),
                cx.on_blur(&focus, window, |this: &mut Self, _, _| {
                    this.dragging = None;
                    this.copy_when_ready = false;
                }),
                cx.on_release(|this: &mut Self, cx| this.clear_pages(cx)),
            ];
        let mut view = Self {
            project,
            notices,
            item,
            focus,
            document: None,
            opening: None,
            pages: HashMap::new(),
            rendering: None,
            scroll: ScrollHandle::new(),
            layout: Layout::default(),
            zoom: 1.0,
            page: 0,
            page_input,
            last_y: 0.0,
            dragging: None,
            selection: None,
            copy_when_ready: false,
            text: None,
            reading: None,
            find: None,
            searching: None,
            reveal: None,
            _subs: subs,
        };
        view.reload(cx);
        view
    }

    fn clear_pages(&mut self, cx: &mut App) {
        self.rendering = None;
        for (_, mut page) in self.pages.drain() {
            page.release(cx);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.clear_pages(cx);
        self.document = None;
        self.layout = Layout::default();
        self.dragging = None;
        self.selection = None;
        self.copy_when_ready = false;
        self.reveal = None;
        self.text = None;
        self.reading = None;
        self.searching = None;
        if let Some(bar) = &mut self.find {
            bar.set_matches("", Vec::new());
        }
        let source = self.project.read(cx).project().pdf_source(&self.item);
        let fonts = cx.global::<ruqoku_editor::EditorConfig>().engine().fonts.clone();
        let open = cx.background_spawn(async move {
            let doc = source.ok_or(PdfError::Missing)?.open()?;
            Ok(Arc::new(doc.with_japanese_fallback(move || {
                let face = fonts.load(&ruqoku_core::font::FamilyId::default(), 400).ok()?;
                Some(fonts.face(face).data.clone())
            })))
        });
        self.opening = Some(cx.spawn(async move |this, cx| {
            let doc = open.await;
            let _ = this.update(cx, |v, cx| {
                v.opening = None;
                v.document = Some(doc);
                v.page = v.page.min(v.page_count().saturating_sub(1));
                v.search(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn page_count(&self) -> usize {
        match &self.document {
            Some(Ok(doc)) => doc.sizes().len(),
            _ => 0,
        }
    }

    /// One-based, as shown beside its controls.
    pub fn page(&self) -> usize {
        self.page + 1
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn failure(&self) -> Option<PdfError> {
        self.document.as_ref()?.as_ref().err().copied()
    }

    pub fn summary(&self) -> Vec<String> {
        if self.page_count() == 0 {
            return Vec::new();
        }
        vec!["PDF".into(), format!("{} / {}", self.page(), self.page_count()), self.percent()]
    }

    fn percent(&self) -> String {
        format!("{}%", (self.zoom * 100.0).round() as usize)
    }

    fn open_in_system_viewer(&self, cx: &mut Context<Self>) {
        let source = self.project.read(cx).project().pdf_source(&self.item);
        match source.as_ref().ok_or(PdfError::Missing).and_then(|s| s.saved_path()) {
            Ok(path) => cx.open_with_system(path),
            Err(error) => {
                let msg = error.message(cx.lang());
                self.notices.update(cx, |n, cx| n.error(msg, cx));
            }
        }
    }

    fn offset(&self) -> Point<f32> {
        let p = self.scroll.offset();
        point(-p.x.as_f32(), -p.y.as_f32())
    }

    fn scroll_to(&mut self, x: f32, y: f32) {
        let l = &self.layout;
        let max_x = (l.width + 2.0 * GAP - l.viewport.width.as_f32()).max(0.0);
        let max_y = (l.bottom() - l.viewport.height.as_f32()).max(0.0);
        self.last_y = y.clamp(0.0, max_y);
        self.scroll.set_offset(point(px(-x.clamp(0.0, max_x)), px(-self.last_y)));
    }

    fn go_to(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page.min(self.page_count().saturating_sub(1));
        self.reveal = None;
        if let Some(&top) = self.layout.tops.get(self.page) {
            self.scroll_to(self.offset().x, top - GAP);
        }
        cx.notify();
    }

    fn scroll_by(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let pos = self.offset();
        self.scroll.set_offset(point(px(-pos.x - x), px(-pos.y - y)));
        cx.notify();
    }

    /// Keep the same part of the current page in view across a resize
    /// or zoom, even when the pages have different aspect ratios.
    fn resize(&mut self, viewport: Size<Pixels>, zoom: f32, cx: &mut Context<Self>) {
        let Some(Ok(doc)) = &self.document else { return };
        if viewport.width <= px(0.0) || viewport.height <= px(0.0) {
            return;
        }
        self.zoom = zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        let l = Layout::new(viewport, self.zoom, doc);
        let old = std::mem::replace(&mut self.layout, l);
        let l = &self.layout;
        if old.tops.is_empty() {
            self.scroll_to(0.0, l.tops[self.page] - GAP);
        } else {
            let pos = self.offset();
            let ratio = l.width / old.width;
            let x =
                (pos.x + old.viewport.width.as_f32() / 2.0 - old.left) * ratio + l.left - viewport.width.as_f32() / 2.0;
            let anchor = ((old.tops[self.page] + old.height(self.page) / 2.0) - pos.y)
                .clamp(0.0, old.viewport.height.as_f32() / 2.0);
            let y = l.tops[self.page] + (pos.y + anchor - old.tops[self.page]) * ratio - anchor;
            self.scroll_to(x, y);
        }
        self.reveal_match();
        cx.notify();
    }

    fn zoom_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.resize(self.layout.viewport, zoom, cx);
    }

    /// One raster job per pane. A slow page finishes before another starts;
    /// the next request always uses the latest viewport and scale.
    fn visible_pages(&mut self, scale: f32, cx: &mut Context<Self>) -> Range<usize> {
        let y = self.offset().y;
        let range = self.layout.visible(y);
        if !range.is_empty() && (self.last_y - y).abs() > 0.5 {
            let vh = self.layout.viewport.height.as_f32();
            let page = if y <= 0.5 {
                0
            } else if y + vh >= self.layout.bottom() - 0.5 {
                self.page_count() - 1
            } else {
                self.layout.page_at(y + vh / 3.0)
            };
            self.last_y = y;
            self.reveal = None;
            if self.page != page {
                self.page = page;
                cx.notify();
            }
        }
        self.pages.retain(|index, page| {
            if range.contains(index) {
                true
            } else {
                page.release(cx);
                false
            }
        });
        if self.rendering.is_none()
            && let Some(Ok(doc)) = &self.document
        {
            let width = (self.layout.width * scale).ceil() as u32;
            let next = range
                .clone()
                .filter(|i| self.pages.get(i).is_none_or(|p| p.width != width))
                .min_by_key(|i| i.abs_diff(self.page));
            if let Some(index) = next {
                let doc = doc.clone();
                let render = cx.background_spawn(async move { Page::read(&doc, index, width) });
                self.rendering = Some(cx.spawn(async move |this, cx| {
                    let page = render.await;
                    let _ = this.update(cx, |v, cx| {
                        v.rendering = None;
                        if let Some(mut old) = v.pages.insert(index, page) {
                            old.release(cx);
                        }
                        v.reveal_match();
                        cx.notify();
                    });
                }));
            }
        }
        range
    }

    fn glyph_at(&self, position: Point<Pixels>, dragging: bool) -> Option<Range<Position>> {
        let l = &self.layout;
        if l.tops.is_empty() {
            return None;
        }
        let p = position - self.scroll.bounds().origin;
        let pos = self.offset();
        let x = p.x.as_f32() + pos.x - l.left;
        let y = p.y.as_f32() + pos.y;
        let page = l.page_at(y);
        let y = y - l.tops[page];
        let h = l.height(page);
        let glyphs = &self.pages.get(&page)?.layer.glyphs;
        let (glyph, distance) = glyphs
            .iter()
            .map(|g| {
                let dx = x - x.clamp(g.left * l.width, g.right * l.width);
                let dy = y - y.clamp(g.top * h, g.bottom * h);
                (g, dx * dx + dy * dy)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        (dragging || distance <= 9.0).then_some((page, glyph.range.start)..(page, glyph.range.end))
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.dragging = self.glyph_at(ev.position, false);
        self.copy_when_ready = false;
        self.selection = None;
        if let Some(hit) = &self.dragging {
            let (page, byte) = hit.start;
            self.page = page;
            if ev.click_count >= 2 {
                let words = ruqoku_core::text::word_boundaries(&self.pages[&page].layer.text);
                let at = words.partition_point(|&b| b <= byte);
                self.selection = Some((page, words[at - 1])..(page, words[at]));
            }
        }
        cx.notify();
    }

    fn drag_to(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            self.dragging = None;
            return;
        }
        let Some(anchor) = &self.dragging else { return };
        let Some(hit) = self.glyph_at(ev.position, true) else { return };
        let range = anchor.start.min(hit.start)..anchor.end.max(hit.end);
        if range.start.0 != range.end.0 {
            self.read_text(cx);
        }
        self.selection = Some(range);
        cx.notify();
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        if self.page_count() > 0 {
            self.selection = Some((0, 0)..(self.page_count() - 1, usize::MAX));
            self.read_text(cx);
            cx.notify();
        }
    }

    pub fn selected_text(&self) -> Option<&str> {
        let range = self.selection.as_ref()?;
        let ((first, start), (last, end)) = (range.start, range.end);
        if first == last
            && let Some(p) = self.pages.get(&first)
        {
            let text = &p.layer.text;
            return text.get(start..end.min(text.len()));
        }
        let text = self.text.as_ref()?.as_ref().ok()?;
        let a = &text.pages[first];
        let b = &text.pages[last];
        text.text.get(a.start + start..b.start + end.min(b.len()))
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            if !text.trim().is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }
        } else if self.selection.is_some() && self.text.is_none() {
            self.copy_when_ready = true;
            self.read_text(cx);
        }
    }

    fn read_text(&mut self, cx: &mut Context<Self>) {
        if self.text.is_some() || self.reading.is_some() {
            return;
        }
        let Some(Ok(doc)) = self.document.clone() else { return };
        let read = cx.background_spawn(async move { doc.text().map(Arc::new) });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let text = read.await;
            let _ = this.update(cx, |v, cx| {
                v.reading = None;
                v.text = Some(text);
                if std::mem::take(&mut v.copy_when_ready) {
                    v.copy(cx);
                }
                v.search(cx);
                cx.notify();
            });
        }));
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let phrase = crate::search::selection_query(self.selected_text().map(str::trim));
        self.open_find_with(phrase.as_deref().map(Query::new), window, cx);
    }

    pub fn find_open(&self) -> bool {
        self.find.is_some()
    }

    pub fn matches(&self) -> Option<(&[Range<usize>], Option<usize>)> {
        self.find.as_ref().map(|b| (b.matches.as_slice(), b.current))
    }

    fn find_status(&self, cx: &App) -> Option<String> {
        if let Some(error) = self.failure() {
            return Some(error.message(cx.lang()));
        }
        match &self.text {
            Some(Err(error)) => Some(error.message(cx.lang())),
            Some(Ok(text)) if text.text.trim().is_empty() => Some(cx.t("pdf.no_text")),
            None => Some(cx.t("pane.loading")),
            _ if self.searching.is_some() => Some(cx.t("pane.loading")),
            _ => None,
        }
    }

    /// First bring the right page into the working set. Once its glyphs
    /// arrive, reveal the exact occurrence, including at high zoom.
    fn reveal_match(&mut self) {
        let Some((page, at)) = self.reveal else { return };
        let l = &self.layout;
        if l.tops.is_empty() {
            return;
        }
        let Some(p) = self.pages.get(&page) else {
            self.scroll_to(self.offset().x, l.tops[page] - GAP);
            return;
        };
        self.reveal = None;
        let Some(g) = p.layer.glyphs.iter().find(|g| g.range.end > at) else { return };
        let x = l.left + l.width * (g.left + g.right) / 2.0;
        let y = l.tops[page] + l.height(page) * (g.top + g.bottom) / 2.0;
        self.scroll_to(x - l.viewport.width.as_f32() / 2.0, y - l.viewport.height.as_f32() / 3.0);
    }

    fn highlights(&self, index: usize, layer: &Layer) -> Vec<(Bounds<Pixels>, Highlight)> {
        let selected = self.selection.as_ref().filter(|r| (r.start.0..=r.end.0).contains(&index));
        let (matches, current) = self.matches().unwrap_or_default();
        if selected.is_none() && matches.is_empty() {
            return Vec::new();
        }
        let start = match &self.text {
            Some(Ok(t)) => t.pages[index].start,
            _ => 0,
        };
        let (width, height) = (self.layout.width, self.layout.height(index));
        let mut i = matches.partition_point(|r| r.end <= start);
        let mut rects: Vec<(Bounds<Pixels>, Highlight)> = Vec::new();
        for g in &layer.glyphs {
            let at = start + g.range.start;
            while matches.get(i).is_some_and(|r| r.end <= at) {
                i += 1;
            }
            let kind = if selected.is_some_and(|r| r.start < (index, g.range.end) && r.end > (index, g.range.start)) {
                Highlight::Selection
            } else if matches.get(i).is_some_and(|r| r.start < start + g.range.end) {
                if Some(i) == current { Highlight::Current } else { Highlight::Other }
            } else {
                continue;
            };
            let rect = Bounds::from_corners(
                point(px(g.left * width), px(g.top * height)),
                point(px(g.right * width), px(g.bottom * height)),
            );
            if let Some((last, prev)) = rects.last_mut()
                && *prev == kind
                && same_run(*last, rect)
            {
                *last = last.union(&rect);
            } else {
                rects.push((rect, kind));
            }
        }
        rects
    }

    pub(crate) fn header_controls(
        &self,
        ruler: &Ruler,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Part> {
        const GAP: f32 = 2.0;
        const PERCENT_WIDTH: f32 = 44.0;
        const MARGINS: f32 = 2.0 * 4.0;
        const RULE_WIDTH: f32 = 1.0 + MARGINS;
        let count = self.page_count();
        if count == 0 {
            return None;
        }
        let c = chrome(cx);
        let lang = cx.lang();
        let value = self.page().to_string();
        let input = self.page_input.read(cx);
        if !input.focus_handle(cx).is_focused(window) && input.value().as_ref() != value {
            self.page_input.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        let field_width = if count >= 1000 { 62.0 } else { 48.0 };
        let of = format!("/ {count}");
        let of_width = ruler.word(&of) + MARGINS;
        let icons = 7.0 * scale::CONTROL.as_f32();
        let controls_width = icons + field_width + of_width + PERCENT_WIDTH + 2.0 * RULE_WIDTH + 11.0 * GAP;
        let controls = div()
            .flex()
            .items_center()
            .gap(px(GAP))
            .ui_small()
            .text_color(c.muted)
            .child(
                widgets::bar_icon("pdf-prev")
                    .debug_selector(|| "pdf-prev".into())
                    .disabled(self.page == 0)
                    .on_click(cx.listener(|v, _, window, cx| {
                        v.focus.focus(window, cx);
                        v.go_to(v.page.saturating_sub(1), cx);
                    }))
                    .icon_tip(IconName::ChevronUp, lang.t("book.previous")),
            )
            .child(
                div()
                    .debug_selector(|| "pdf-page-input".into())
                    .w(px(field_width))
                    .on_action(widgets::keep_enter_in_field)
                    .on_action(cx.listener(|v, _: &Escape, window, cx| v.focus.focus(window, cx)))
                    .child(crate::widgets::input(&self.page_input).aria_label(lang.t("pdf.page"))),
            )
            .child(div().mx_1().child(of))
            .child(
                widgets::bar_icon("pdf-next")
                    .debug_selector(|| "pdf-next".into())
                    .disabled(self.page() >= count)
                    .on_click(cx.listener(|v, _, window, cx| {
                        v.focus.focus(window, cx);
                        v.go_to(v.page + 1, cx);
                    }))
                    .icon_tip(IconName::ChevronDown, lang.t("book.next")),
            )
            .child(widgets::group_rule(&c).mx_1())
            .child(
                widgets::bar_icon("pdf-minus")
                    .disabled(self.zoom <= ZOOM_RANGE.0)
                    .on_click(cx.listener(|v, _, window, cx| {
                        v.focus.focus(window, cx);
                        v.zoom_to(v.zoom / ZOOM_STEP, cx);
                    }))
                    .icon_key_tip(IconName::ZoomOut, lang.t("book.zoom_out"), "rq_editor::ZoomOut", cx),
            )
            .child(div().min_w(px(PERCENT_WIDTH)).text_center().child(self.percent()))
            .child(
                widgets::bar_icon("pdf-plus")
                    .disabled(self.zoom >= ZOOM_RANGE.1)
                    .on_click(cx.listener(|v, _, window, cx| {
                        v.focus.focus(window, cx);
                        v.zoom_to(v.zoom * ZOOM_STEP, cx);
                    }))
                    .icon_key_tip(IconName::ZoomIn, lang.t("book.zoom_in"), "rq_editor::ZoomIn", cx),
            )
            .child(
                widgets::bar_icon("pdf-fit")
                    .debug_selector(|| "pdf-fit".into())
                    .on_click(cx.listener(|v, _, window, cx| {
                        v.focus.focus(window, cx);
                        v.zoom_to(1.0, cx);
                    }))
                    .icon_key_tip(IconName::UnfoldHorizontal, lang.t("pdf.fit_width"), "rq_editor::ZoomReset", cx),
            )
            .child(widgets::group_rule(&c).mx_1())
            .child(
                widgets::bar_icon("pdf-find")
                    .debug_selector(|| "pdf-find".into())
                    .toggled(self.find_open())
                    .on_click(cx.listener(|v, _, window, cx| {
                        if v.find_open() {
                            v.close_find(window, cx);
                        } else {
                            v.open_find(window, cx);
                        }
                    }))
                    .icon_key_tip(IconName::Search, lang.t("cmd.find"), "ruqoku::Find", cx),
            )
            .child(
                widgets::bar_icon("pdf-open-system")
                    .on_click(cx.listener(|v, _, _, cx| v.open_in_system_viewer(cx)))
                    .icon_tip(IconName::ExternalLink, lang.t("image.open_system")),
            );
        Some(Part::new(controls_width, controls))
    }

    fn render_page(&self, index: usize, cx: &App) -> impl IntoElement + use<> {
        let l = &self.layout;
        let sheet = div()
            .absolute()
            .left(px(l.left))
            .top(px(l.tops[index]))
            .w(px(l.width))
            .h(px(l.height(index)))
            .bg(rgb(0xffffff));
        let page = laid(sheet, &chrome(cx));
        let rendered = self.pages.get(&index);
        let Some(Page { image: Some(image), layer, .. }) = rendered else {
            let key = if rendered.is_some() { "pdf.page_error" } else { "pane.loading" };
            return page.flex().items_center().justify_center().ui_body().text_color(rgb(0x555555)).child(cx.t(key));
        };
        let highlights = self.highlights(index, layer);
        page.when(!layer.glyphs.is_empty(), |d| d.cursor_text())
            .child(
                img(image.clone())
                    .grayscale(chrome(cx).eink)
                    .debug_selector(move || format!("pdf-page-{index}"))
                    .size_full()
                    .object_fit(gpui_kit::ObjectFit::Fill),
            )
            .when(!highlights.is_empty(), |d| {
                let c = chrome(cx);
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            for (rect, kind) in &highlights {
                                let rect = Bounds::new(bounds.origin + rect.origin, rect.size);
                                let edges = kind.edges(&c);
                                for (i, edge) in edges.iter().enumerate() {
                                    let out = edges.len() - i;
                                    let around = rect.dilate(px(out as f32));
                                    let line = outline(around, *edge, gpui_kit::BorderStyle::Solid);
                                    window.paint_quad(if out == 2 { line.corner_radii(px(2.0)) } else { line });
                                }
                                window.paint_quad(fill(rect, kind.tint(&c)));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }

    fn viewport(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let visible = self.visible_pages(window.scale_factor(), cx);
        let l = &self.layout;
        let viewport = l.viewport;
        let weak = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                if bounds.size != viewport {
                    let weak = weak.clone();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |v, cx| v.resize(bounds.size, v.zoom, cx));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let content = div()
            .relative()
            .flex_none()
            .w(px(l.width + 2.0 * l.left))
            .h(px(l.bottom()))
            .children(visible.map(|i| self.render_page(i, cx)));
        let area = div()
            .id("pdf-viewport")
            .debug_selector(|| "pdf-viewport".into())
            .size_full()
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .child(content)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(|v, ev, _, cx| v.drag_to(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, _| v.dragging = None))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, _, _, _| v.dragging = None))
            .on_pinch(cx.listener(|v, ev: &PinchEvent, _, cx| v.zoom_to(v.zoom * (1.0 + ev.delta), cx)));
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(measure)
            .child(area)
            .scrollbar(&self.scroll, ScrollbarAxis::Both)
    }

    fn render_failed(&self, error: PdfError, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (lang, c) = (cx.lang(), chrome(cx));
        let mut ways = vec![
            widgets::button("pdf-again")
                .debug_selector(|| "pdf-again".into())
                .named(lang.t("pane.read_again"))
                .on_click(cx.listener(|v, _, _, cx| v.reload(cx)))
                .into_any_element(),
        ];
        if !matches!(error, PdfError::Missing | PdfError::Redirected) {
            ways.push(
                widgets::button("pdf-failed-open")
                    .debug_selector(|| "pdf-failed-open".into())
                    .named(lang.t("image.open_system"))
                    .on_click(cx.listener(|v, _, _, cx| v.open_in_system_viewer(cx)))
                    .into_any_element(),
            );
        }
        let why = widgets::readout("pdf-error", error.message(lang), true);
        widgets::standstill("pdf-failed", lang.t("pdf.not_shown"), why, ways, &c, cx)
    }
}

impl FindTarget for PdfView {
    fn project(&self) -> &Entity<ProjectModel> {
        &self.project
    }

    fn find_mut(&mut self) -> &mut Option<FindBar> {
        &mut self.find
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.searching = None;
        self.reveal = None;
        let Some(bar) = &mut self.find else { return };
        let query = bar.request(cx);
        let Some(Ok(text)) = self.text.clone() else {
            self.read_text(cx);
            return;
        };
        if query.text.is_empty() || text.text.is_empty() {
            bar.set_matches(&text.text, Vec::new());
            cx.notify();
            return;
        }
        let matched = cx.background_spawn(async move {
            let matches = FindBar::find(&query, &text.text);
            (text, matches)
        });
        self.searching = Some(cx.spawn(async move |this, cx| {
            let (text, matches) = matched.await;
            let _ = this.update(cx, |v, cx| {
                v.searching = None;
                if let Some(bar) = &mut v.find {
                    bar.set_matches(&text.text, matches);
                    v.paint_matches(cx);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn paint_matches(&mut self, cx: &mut Context<Self>) {
        self.reveal = None;
        let Some(bar) = &self.find else {
            self.searching = None;
            return;
        };
        let Some(hit) = bar.current.and_then(|i| bar.matches.get(i)) else { return };
        let Some(Ok(text)) = &self.text else { return };
        let page = text.pages.partition_point(|p| p.end <= hit.start);
        let Some(range) = text.pages.get(page) else { return };
        self.selection = None;
        self.page = page;
        // A multiline match may begin on the separator before this page.
        self.reveal = Some((page, hit.start.saturating_sub(range.start)));
        self.reveal_match();
        cx.notify();
    }
}

impl Render for PdfView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let find = self.find.as_ref().map(|bar| bar.render(&self.project, self.find_status(cx), cx));
        let body = match &self.document {
            Some(Ok(_)) => self.viewport(window, cx).into_any_element(),
            Some(Err(error)) => {
                let failed = self.render_failed(*error, cx);
                div().flex_1().min_h_0().flex().items_center().justify_center().child(failed).into_any_element()
            }
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .ui_body()
                .text_color(c.muted)
                .child(widgets::readout("pdf-loading", cx.t("pane.loading"), false))
                .into_any_element(),
        };
        div()
            .id("pdf-view")
            .debug_selector(|| "pdf-view".into())
            .role(Role::Group)
            .aria_label(cx.t("pdf.viewer"))
            .key_context(EDITOR)
            .track_focus(&self.focus)
            .on_action(cx.listener(|v, _: &ed::ZoomIn, _, cx| v.zoom_to(v.zoom * ZOOM_STEP, cx)))
            .on_action(cx.listener(|v, _: &ed::ZoomOut, _, cx| v.zoom_to(v.zoom / ZOOM_STEP, cx)))
            .on_action(cx.listener(|v, _: &ed::ZoomReset, _, cx| v.zoom_to(1.0, cx)))
            .on_action(cx.listener(|v, _: &ed::PageBack, _, cx| v.go_to(v.page.saturating_sub(1), cx)))
            .on_action(cx.listener(|v, _: &ed::PageForward, _, cx| v.go_to(v.page + 1, cx)))
            .on_action(cx.listener(|v, _: &ed::DocStart, _, cx| v.go_to(0, cx)))
            .on_action(cx.listener(|v, _: &ed::DocEnd, _, cx| v.go_to(usize::MAX, cx)))
            .on_action(cx.listener(|v, _: &ed::PrevLine, _, cx| v.scroll_by(0.0, -48.0, cx)))
            .on_action(cx.listener(|v, _: &ed::NextLine, _, cx| v.scroll_by(0.0, 48.0, cx)))
            .on_action(cx.listener(|v, _: &ed::PrevChar, _, cx| v.scroll_by(-48.0, 0.0, cx)))
            .on_action(cx.listener(|v, _: &ed::NextChar, _, cx| v.scroll_by(48.0, 0.0, cx)))
            .on_action(cx.listener(|v, _: &ed::SelectAll, _, cx| v.select_all(cx)))
            .on_action(cx.listener(|v, _: &ed::Copy, _, cx| v.copy(cx)))
            .on_action(cx.listener(|v, _: &CloseFind, window, cx| {
                if v.find_open() {
                    v.close_find(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(c.surround)
            .children(find)
            .child(body)
    }
}
