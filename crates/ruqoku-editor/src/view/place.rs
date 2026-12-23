//! The reader's place in the text. It holds through a change of writing
//! mode, type, window or panel, and the page never comes to rest on half a
//! line. Nothing but the reader takes the text away from the caret, and then
//! a button at the edge the caret went out by leads back to it.

use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Context, IntoElement, PathBuilder, Pixels, Role, Task, Window, canvas,
    div, point, prelude::*, px, size,
};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::WritingMode;
use ruqoku_text::{Affinity, Engine};

use super::geom::Geom;
use super::rows::RowRef;
use super::{DocPos, EditorEvent, EditorView, PageBox};
use crate::colors::hsla;
use crate::config::{EditorConfig, Translate};
use crate::scale::TypeScale;
use crate::typeface::{Typeface, Typeset};

/// How long the wheel is still before the page goes on to a whole line.
const STILL: Duration = Duration::from_millis(120);
const GLIDE: Duration = Duration::from_millis(200);
/// How far in from the edge the caret's line is brought when a panel or a
/// smaller window covered it, in lines.
const CLEAR_OF_THE_EDGE: f32 = 2.5;

/// The view a place was read from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    scroll: f32,
    viewport: f32,
    layout: u64,
}

/// The words the reader is at, and how far across the view they are, from 0
/// at its leading edge to 1.
#[derive(Clone, Copy, Debug)]
pub(super) struct Held {
    at: DocPos,
    /// Whether they end a line or start the next, where a caret can do both.
    aff: Affinity,
    across: f32,
    /// They are the caret's. Else they are the ones in the middle.
    caret: bool,
    /// The view stood at the start of the text.
    start: bool,
    seen: Seen,
}

struct Glide {
    from: f32,
    to: f32,
    since: Instant,
    announced: bool,
}

/// What the view knows of the reader's place.
#[derive(Default)]
pub(super) struct Reading {
    held: Option<Held>,
    glide: Option<Glide>,
    resting: Option<Task<()>>,
    /// Text to bring to the middle of the view.
    pub sought: Option<DocPos>,
    /// The view was just given back the scroll it was left at, which counts
    /// only if it shows the caret.
    pub opening: bool,
    /// The caret has been put somewhere. In a document nobody wrote in, it
    /// stands at the start without meaning it.
    pub placed: bool,
    /// The caret as last painted, blinking or not, if it is in view.
    caret: Option<Bounds<Pixels>>,
    /// The caret is out of view, back the way the text is read or ahead.
    away: Option<Way>,
    pub followed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Back,
    Ahead,
}

impl Reading {
    /// The places that move with an edit.
    pub fn positions(&mut self) -> impl Iterator<Item = &mut DocPos> {
        self.held.as_mut().map(|h| &mut h.at).into_iter().chain(self.sought.as_mut())
    }

    /// Everything before the view grew by `by`, so the text in it is further on.
    pub fn moved_on(&mut self, by: f32) {
        if let Some(g) = &mut self.glide {
            (g.from, g.to) = (g.from + by, g.to + by);
        }
        if let Some(h) = &mut self.held {
            h.seen.scroll += by;
        }
    }

    pub fn stop(&mut self) {
        self.glide = None;
    }

    pub fn is_gliding(&self) -> bool {
        self.glide.is_some()
    }

    pub fn holds_the_caret(&self) -> bool {
        self.held.is_some_and(|h| h.caret)
    }

    /// The view goes elsewhere, so the words in it are no longer the place.
    pub fn let_go(&mut self) {
        self.held = None;
    }

    /// Whether a view laid out as `layout` was scrolled to `scroll` since its
    /// words were last noted.
    pub fn is_behind(&self, layout: u64, scroll: f32) -> bool {
        self.held.is_none_or(|h| h.seen.layout == layout && h.seen.scroll != scroll)
    }

    pub fn held(&self) -> Option<Held> {
        self.held
    }

    /// Follows documents that were reordered, added or removed.
    pub fn remap(&mut self, f: impl Fn(DocPos) -> Option<DocPos>) {
        self.held = self.held.and_then(|h| Some(Held { at: f(h.at)?, ..h }));
        self.sought = self.sought.and_then(f);
    }
}

/// Slows into its end.
fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// The scroll that brings a line `across` the view, whose length is `view`,
/// clear of the edge it went out by, or `None` if it is in view.
fn brought_in(scroll: f32, across: f32, view: f32, pitch: f32) -> Option<f32> {
    let clear = (CLEAR_OF_THE_EDGE * pitch).min(view / 2.0);
    if across <= 0.0 {
        Some(scroll + across - clear)
    } else if across >= view {
        Some(scroll + across - view + clear)
    } else {
        None
    }
}

/// The least and the most a view `view` lines long may be scrolled, in whole
/// lines, to show the caret's line and two on either side of it, or as many as
/// there is room for. The caret's line follows `line` others and `before`
/// lines of blank page. A caret on the first line under a title has the title,
/// which starts at line `title`, in view with it if both fit.
pub(super) fn around_caret(before: f32, line: f32, view: f32, title: Option<f32>) -> (f32, f32) {
    // A hair less than it takes, so that rounding never asks for a line more.
    let least = (before + line + 1.0 - view - 1e-3).ceil();
    let past = (view / 3.0 + 1e-3).floor().clamp(0.0, 2.0);
    let most = match title {
        Some(title) if least <= before + title => (before + line - past).min(least.max(title)),
        _ => before + line - past,
    };
    ((least + past).min(most), most)
}

impl EditorView {
    /// Where the middle of a line's characters is, from the view's leading
    /// edge.
    pub(super) fn across(&self, row: usize, line: usize, g: &Geom) -> f32 {
        g.centre(self.rows.start(row) + (line + 1) as f32 * g.style.pitch) - self.scroll
    }

    pub(super) fn in_view(across: f32, g: &Geom) -> bool {
        across > 0.0 && across < g.viewport
    }

    /// Where text is, as [`EditorView::across`] gives it.
    fn text_across(&mut self, at: DocPos, g: &Geom, engine: &Engine, cx: &App) -> f32 {
        let row = self.rows.para_row(at.src, at.pos.para.min(self.rows.paras(at.src).saturating_sub(1)));
        let l = self.layout_row(row, g, engine, cx);
        // The caret's line may be the one that ends there.
        let (off, aff) = if at == self.sel.head {
            (self.caret_offset(), self.aff)
        } else {
            (self.layout_offset(at.src, at.pos), Affinity::Downstream)
        };
        let line = l.map_or(0, |l| l.caret(off, aff).line);
        self.across(row, line, g)
    }

    /// Scrolls the words `h` holds back to where they were in the view.
    pub(super) fn put_back(&mut self, h: &Held, g: &Geom, engine: &Engine, cx: &App) {
        let at = self.text_across(h.at, g, engine, cx);
        if h.start && Self::in_view(at + self.scroll, g) {
            self.scroll = 0.0;
            return;
        }
        self.scroll = g.whole_lines(self.scroll + at - h.across * g.viewport);
    }

    /// Brings the caret, `across` the view, back into it: to its middle in a
    /// view just opened, or in from the edge that covered it.
    pub(super) fn uncover_caret(&mut self, across: f32, g: &Geom) {
        let to = if self.reading.opening && !Self::in_view(across, g) {
            Some(self.scroll + across - g.viewport / 2.0)
        } else {
            brought_in(self.scroll, across, g.viewport, g.style.pitch)
        };
        if let Some(to) = to {
            self.scroll = g.whole_lines(to);
        }
    }

    /// Goes towards the text sought, or straight to it when it is far off or
    /// nothing should move.
    pub(super) fn seek(&mut self, g: &Geom, engine: &Engine, (min, max): (f32, f32), cx: &App) {
        let Some(at) = self.reading.sought else { return };
        let across = self.text_across(at, g, engine, cx);
        let to = g.whole_lines(self.scroll + across - g.viewport / 2.0).clamp(min, max);
        if (to - self.scroll).abs() <= g.viewport && Self::moves(cx) {
            self.reading.sought = None;
            self.start_glide(to, true, cx);
        } else {
            self.scroll = to;
        }
    }

    /// Remembers the words in view for the next time the lines break anew.
    /// `kept` are the ones just put back, which stay the ones to go by.
    pub(super) fn hold(&mut self, g: &Geom, caret: Option<f32>, kept: Option<Held>) {
        let seen = Seen { scroll: self.scroll, viewport: g.viewport, layout: self.layout_key };
        if let Some(h) = kept {
            self.reading.held = Some(Held { seen, ..h });
            return;
        }
        let caret = caret.filter(|&c| Self::in_view(c, g));
        let head = (self.sel.head, self.aff);
        if self.reading.held.is_some_and(|h| {
            h.seen == seen && h.caret == caret.is_some() && (!h.caret || (h.at, h.aff) == head)
        }) {
            return;
        }
        let ((at, aff), across) = match caret {
            Some(across) => (head, across),
            None => {
                let (row, line) = self.line_at(g.viewport / 2.0, g);
                ((self.line_start_of(row, line), Affinity::Downstream), self.across(row, line, g))
            }
        };
        let (caret, start) = (caret.is_some(), self.scroll == 0.0);
        self.reading.held = Some(Held { at, aff, across: across / g.viewport.max(1.0), caret, start, seen });
    }

    /// The line `across` the view: its row, and its place among the row's
    /// lines.
    fn line_at(&self, across: f32, g: &Geom) -> (usize, usize) {
        let block = (self.scroll + across - g.lead - g.half_gap()).max(0.0);
        let row = self.rows.at(block);
        let lines = (self.rows.extent(row) / g.style.pitch).round().max(1.0) as usize;
        let line = ((block - self.rows.start(row)) / g.style.pitch).max(0.0) as usize;
        (row, line.min(lines - 1))
    }

    fn line_start_of(&self, row: usize, line: usize) -> DocPos {
        match self.rows.locate(row) {
            RowRef::Heading(src) => DocPos::new(src, Pos::default()),
            RowRef::Para(src, para) => DocPos::new(src, Pos::new(para, self.line_ends(row, line).0)),
        }
    }

    /// The first and the last offset of a line, as it was last laid out.
    fn line_ends(&self, row: usize, line: usize) -> (usize, usize) {
        let r = self.rows.row(row);
        let len = r.para.text.len();
        match &r.layout {
            Some(l) => {
                let range = l.line_range(line.min(l.line_count() - 1));
                (range.start.min(len), range.end.min(len))
            }
            None => (0, len),
        }
    }

    /// The first and the last place in view, as last painted. A line counts
    /// once the middle of its characters is in view.
    pub fn visible_text(&self) -> Option<(DocPos, DocPos)> {
        let g = self.geom.as_ref()?;
        let half = g.style.pitch / 2.0;
        let (row, line) = self.line_at(half, g);
        let first = self.line_start_of(row, line);
        let (row, line) = self.line_at((g.viewport - half).max(half), g);
        let last = match self.rows.locate(row) {
            // The title at the foot of the view, with none of its text.
            RowRef::Heading(src) => DocPos::new(src, Pos::default()),
            RowRef::Para(src, para) => DocPos::new(src, Pos::new(para, self.line_ends(row, line).1)),
        };
        Some((first, last.max(first)))
    }

    /// Brings a place to the middle of the view without moving the caret.
    pub fn reveal(&mut self, at: DocPos, cx: &mut Context<Self>) {
        self.reading.stop();
        self.reading.sought = Some(self.clamp(at, cx));
        self.autoscroll = None;
        cx.notify();
    }

    /// The text as last painted.
    pub fn page_box(&self) -> Option<PageBox> {
        let g = self.geom.as_ref()?;
        let (b0, b1) = (self.scroll - g.lead, self.scroll - g.lead + g.viewport);
        let lines_from = g.lead + g.half_gap() + g.hair() / 2.0 - self.scroll;
        let first = if lines_from >= 0.0 { lines_from } else { lines_from.rem_euclid(g.style.pitch) };
        // A line that starts at the very edge is whole, however its place
        // was rounded.
        let first = if g.style.pitch - first < 0.01 { 0.0 } else { first };
        let edge = g.point(0.0, b0 + first, self.scroll);
        let first_line = if self.mode == WritingMode::Vertical { edge.x } else { edge.y };
        Some(PageBox {
            mode: self.mode,
            text: g.rect(0.0, g.style.line_length, b0, b1, self.scroll),
            pitch: g.style.pitch,
            first_line: first_line.as_f32(),
            caret: self.reading.caret,
        })
    }

    /// Whether the page may be seen moving.
    fn moves(cx: &App) -> bool {
        !cx.reduce_motion() && !cx.global::<EditorConfig>().colors().eink
    }

    fn start_glide(&mut self, to: f32, announced: bool, cx: &App) {
        let since = cx.background_executor().now();
        self.reading.glide = Some(Glide { from: self.scroll, to, since, announced });
    }

    /// Goes on to the nearest whole line once the wheel has been still for a
    /// moment. A view another one leads doesn't announce it.
    pub(super) fn rest_soon(&mut self, announced: bool, cx: &mut Context<Self>) {
        self.reading.resting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STILL).await;
            let _ = this.update(cx, |v: &mut EditorView, cx| v.rest(announced, cx));
        }));
    }

    /// Ends a glide where the page is, for a caret that is put somewhere
    /// meanwhile. The page still goes on to a whole line in a moment.
    pub(super) fn halt(&mut self, cx: &mut Context<Self>) {
        if let Some(glide) = self.reading.glide.take() {
            self.rest_soon(glide.announced, cx);
        }
    }

    fn rest(&mut self, announced: bool, cx: &mut Context<Self>) {
        let Some(g) = self.geom.clone() else { return };
        let (min, max) = self.scroll_limits(&g, self.typewriter(cx));
        let to = g.whole_lines(self.scroll).clamp(min, max);
        if (to - self.scroll).abs() < 0.01 {
            return;
        }
        if Self::moves(cx) {
            self.start_glide(to, announced, cx);
        } else {
            self.scroll = to;
            self.pointed.forget();
            if announced {
                cx.emit(EditorEvent::Scrolled);
            }
        }
        cx.notify();
    }

    /// Takes the view as far as its glide has come by now.
    pub(super) fn glide_on(&mut self, cx: &mut Context<Self>) {
        let Some(g) = &self.reading.glide else { return };
        let gone = cx.background_executor().now().saturating_duration_since(g.since);
        let t = gone.as_secs_f32() / GLIDE.as_secs_f32();
        let announced = g.announced;
        let to = if t >= 1.0 { g.to } else { g.from + (g.to - g.from) * eased(t) };
        if t >= 1.0 {
            self.reading.glide = None;
        }
        if to != self.scroll {
            self.scroll = to;
            self.pointed.forget();
            if announced {
                cx.emit(EditorEvent::Scrolled);
            }
        }
    }

    /// Notes where the caret was painted, for the host and for the way back
    /// to it.
    pub(super) fn note_caret(&mut self, across: Option<f32>, bounds: Option<Bounds<Pixels>>, g: &Geom, cx: &App) {
        let across = across.unwrap_or(g.viewport / 2.0);
        self.reading.caret = bounds.filter(|_| Self::in_view(across, g));
        let written = self.reading.placed && !self.caret_source().read(cx).buffer().is_read_only();
        self.reading.away = match g.page {
            Some(_) if written && across <= 0.0 => Some(Way::Back),
            Some(_) if written && across >= g.viewport => Some(Way::Ahead),
            _ => None,
        };
    }

    /// Brings the caret's line back and gives the keys to the text.
    fn back_to_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.reveal(self.sel.head, cx);
    }

    /// The layer the way back to the caret is drawn in. It is placed after
    /// the text, whose frame says whether the caret is in view.
    pub(super) fn way_back(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        canvas(
            move |bounds, window, cx| {
                let (mut button, way, mode, frame) = view.update(cx, |v, cx| {
                    let way = v.reading.away?;
                    let frame = v.geom.as_ref()?.page?.frame.1;
                    Some((v.back_button(way, cx), way, v.mode, frame))
                })?;
                let any = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
                let taken = button.layout_as_root(any, window, cx);
                let view = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                let (x, y) = way_back_at(mode, way, view, frame, taken.width.as_f32());
                button.prepaint_at(bounds.origin + point(px(x), px(y)), window, cx);
                Some(button)
            },
            |_, button: Option<AnyElement>, window, cx| {
                if let Some(mut button) = button {
                    button.paint(window, cx);
                }
            },
        )
        .absolute()
        .inset_0()
    }

    fn back_button(&self, way: Way, cx: &mut Context<Self>) -> AnyElement {
        let colors = *cx.global::<EditorConfig>().colors();
        let accent = hsla(colors.accent);
        let (page, under_pointer) = (hsla(colors.page), hsla(colors.hover.over(colors.page)));
        let vertical = self.mode == WritingMode::Vertical;
        // The arrow stands on the side it points to.
        let last = vertical && way == Way::Back;
        let arrow = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let at = |x: f32, y: f32| b.origin + point(b.size.width * x, b.size.height * y);
                let (near, far) = if way == Way::Back { (0.64, 0.36) } else { (0.36, 0.64) };
                let ends = if vertical {
                    [at(far, 0.25), at(near, 0.5), at(far, 0.75)]
                } else {
                    [at(0.25, near), at(0.5, far), at(0.75, near)]
                };
                let mut line = PathBuilder::stroke(px(1.25));
                line.move_to(ends[0]);
                line.line_to(ends[1]);
                line.line_to(ends[2]);
                if let Ok(path) = line.build() {
                    window.paint_path(path, accent);
                }
            },
        )
        .size(px(15.0))
        .flex_none();
        div()
            .id("back-to-caret")
            .debug_selector(|| "back-to-caret".into())
            .role(Role::Button)
            .aria_label(cx.t("editor.back_to_caret_tip"))
            // The wheel goes on over it: it comes up under a pointer that
            // is scrolling.
            .block_mouse_except_scroll()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(2.0))
            .h(px(WAY_BACK_HEIGHT))
            .when(last, |d| d.flex_row_reverse().pl(px(7.0)).pr(px(3.0)))
            .when(!last, |d| d.pl(px(3.0)).pr(px(7.0)))
            .border_1()
            .border_color(accent.opacity(0.45))
            .rounded(px(2.0))
            .bg(page)
            .hover(move |s| s.bg(under_pointer))
            .face(Typeface::Gothic, cx)
            .ui_count()
            .text_color(accent)
            .whitespace_nowrap()
            .on_click(cx.listener(|v, _, window, cx| v.back_to_caret(window, cx)))
            .child(arrow)
            .child(cx.t("editor.back_to_caret"))
            .into_any_element()
    }
}

/// With the line round it.
const WAY_BACK_HEIGHT: f32 = 24.0;

/// Where the way back stands in a `view` so wide and high: past the end of
/// the frame, at the side the caret went out by.
fn way_back_at(mode: WritingMode, way: Way, view: (f32, f32), frame_end: f32, width: f32) -> (f32, f32) {
    match (mode, way) {
        (WritingMode::Vertical, Way::Back) => (view.0 - width - 7.0, below(frame_end, view.1)),
        (WritingMode::Vertical, Way::Ahead) => (1.0, below(frame_end, view.1)),
        (WritingMode::Horizontal, Way::Back) => (beside(frame_end, view.0, width), 7.0),
        (WritingMode::Horizontal, Way::Ahead) => (beside(frame_end, view.0, width), view.1 - 31.0),
    }
}

fn below(frame_end: f32, height: f32) -> f32 {
    (frame_end + 4.0).min(height - WAY_BACK_HEIGHT - 1.0).max(0.0)
}

fn beside(frame_end: f32, view: f32, width: f32) -> f32 {
    (frame_end + 11.0).min(view - width - 7.0).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_covered_line_comes_in_two_lines_and_a_half_from_the_edge() {
        let across_after = |scroll: f32, across: f32| {
            brought_in(scroll, across, 600.0, 40.0).map(|to| across - (to - scroll))
        };
        assert_eq!(across_after(400.0, -300.0), Some(100.0));
        assert_eq!(across_after(400.0, 780.0), Some(500.0));
        assert_eq!(across_after(400.0, 599.0), None, "in view, it stays where it is");
        // A view too small for that gets it in the middle.
        assert_eq!(brought_in(0.0, 200.0, 80.0, 40.0), Some(160.0));
    }

    #[test]
    fn the_carets_line_shows_with_two_on_either_side_where_there_is_room() {
        assert_eq!(around_caret(1.0, 50.0, 12.0, None), (42.0, 49.0));
        assert_eq!(around_caret(1.0, 50.0, 5.0, None), (48.0, 50.0));
        assert_eq!(around_caret(1.0, 50.0, 2.0, None), (50.0, 51.0));
        // It is all there even where only one whole line is.
        assert_eq!(around_caret(1.0, 50.0, 1.6, None), (51.0, 51.0));
        assert_eq!(around_caret(1.0, 50.0, 0.4, None), (51.0, 51.0));
        assert_eq!(around_caret(1.0, 50.0, 12.000001, None), around_caret(1.0, 50.0, 11.999999, None));
    }

    #[test]
    fn a_title_shows_with_the_first_line_only_where_both_fit() {
        // Two lines of title, an empty one and the caret's, after a blank one.
        let under_a_title = |view| around_caret(1.0, 3.0, view, Some(0.0));
        assert_eq!(under_a_title(12.0), (-5.0, 0.0), "from the start of the page");
        assert_eq!(under_a_title(5.0), (0.0, 0.0));
        assert_eq!(under_a_title(4.0), (1.0, 1.0), "without the blank line");
        assert_eq!(under_a_title(3.0), (3.0, 3.0), "the caret's line and one on either side");
        for view in 1..30 {
            let (least, most) = under_a_title(view as f32);
            // The caret's is the fifth line of the page.
            let (from, to) = (4.0 - most, 5.0 - least);
            assert!(least <= most && from >= 0.0 && to <= view as f32, "{view}: from {least} to {most}");
        }
    }

    #[test]
    fn a_glide_starts_where_the_view_is_and_ends_on_the_line() {
        assert_eq!((eased(0.0), eased(1.0), eased(4.0)), (0.0, 1.0, 1.0));
        assert!(eased(0.25) > 0.25 && eased(0.5) > eased(0.25));
    }

    #[test]
    fn the_way_back_stands_at_the_side_the_caret_went_out_by() {
        let view = (1000.0, 700.0);
        let at = |mode, way, frame| way_back_at(mode, way, view, frame, 90.0);
        let (v, h) = (WritingMode::Vertical, WritingMode::Horizontal);
        assert_eq!(at(v, Way::Back, 600.0), (903.0, 604.0));
        assert_eq!(at(v, Way::Ahead, 600.0), (1.0, 604.0));
        assert_eq!(at(v, Way::Ahead, 690.0).1, 675.0, "never past the foot of the view");
        assert_eq!(at(h, Way::Back, 800.0), (811.0, 7.0));
        assert_eq!(at(h, Way::Ahead, 980.0), (903.0, 669.0), "nor past its side");
    }
}
