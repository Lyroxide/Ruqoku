//! The slip over the band: the text at the point the pointer is at.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{
    Anchor, AnyElement, App, AppContext, Context, Div, Entity, FontWeight, HighlightStyle, IntoElement, ParentElement,
    Pixels, Point, SharedString, Styled, StyledText, UnderlineStyle, anchored, canvas, deferred, div, point,
    prelude::*, px,
};

use ruqoku_core::band::Lines;
use ruqoku_core::doc::{Document, Paragraph};
use ruqoku_core::project::{ItemId, WritingMode};
use ruqoku_core::settings::Tcy;
use ruqoku_editor::{EditorConfig, Typeface, Typeset, tategaki};
use ruqoku_text::Style;

use super::excerpt::Excerpt;
use super::strip::Band;
use crate::project::ProjectModel;
use crate::scale::{self, TypeScale};
use crate::theme::Chrome;
use crate::widgets;

/// The texts of documents that aren't open, kept for a few so that the slip
/// follows the pointer.
#[derive(Default)]
pub(super) struct Texts {
    read: Vec<(ItemId, Arc<Lines>, Document)>,
    reading: HashSet<ItemId>,
}

const KEPT: usize = 12;

impl Texts {
    /// What `take` makes of the text of `id`, whose lines are `lines`, or
    /// none until it has been read. The band is drawn again once it is.
    pub fn read<R>(
        &mut self,
        id: &ItemId,
        lines: &Arc<Lines>,
        project: &Entity<ProjectModel>,
        cx: &mut Context<Band>,
        take: impl FnOnce(&Document) -> R,
    ) -> Option<R> {
        if let Some(doc) = project.read(cx).open_doc(id) {
            return Some(take(doc.read(cx).doc()));
        }
        // The lines are made again when the file changes, and the text with them.
        if let Some((.., doc)) = self.read.iter().find(|(d, of, _)| d == id && Arc::ptr_eq(of, lines)) {
            return Some(take(doc));
        }
        if self.reading.insert(id.clone()) {
            let file = project.read(cx).project().body_file(id);
            let read = cx.background_spawn(async move { file.read().map(|b| b.doc).ok() });
            let (id, lines) = (id.clone(), lines.clone());
            cx.spawn(async move |band, cx| {
                let doc = read.await.unwrap_or_default();
                let _ = band.update(cx, |b, cx| {
                    b.texts().keep(id, lines, doc);
                    cx.notify();
                });
            })
            .detach();
        }
        None
    }

    fn keep(&mut self, id: ItemId, lines: Arc<Lines>, doc: Document) {
        self.reading.remove(&id);
        self.read.retain(|(d, ..)| *d != id);
        if self.read.len() >= KEPT {
            self.read.remove(0);
        }
        self.read.push((id, lines, doc));
    }
}

/// What the slip says.
pub(super) enum Words {
    Text(Excerpt),
    /// There is nothing written there, only this to say.
    Unwritten(String),
}

/// Two lines of text on the slip stand this far apart.
const PITCH: f32 = 30.0;
const VERTICAL: f32 = 264.0;
const HORIZONTAL: f32 = 320.0;

/// The slip, its middle over `at`, where the band begins.
pub(super) fn slip(
    chapter: Option<String>,
    title: String,
    words: Words,
    vertical: bool,
    at: Point<Pixels>,
    c: &Chrome,
    cx: &App,
) -> AnyElement {
    let short = matches!(words, Words::Unwritten(_));
    let body = match words {
        Words::Unwritten(text) => {
            div().ui_small().line_height(px(PITCH)).text_color(c.muted).child(text).into_any_element()
        }
        Words::Text(e) if vertical => columns(&e, c, cx).into_any_element(),
        Words::Text(e) => rows(e, c, cx).into_any_element(),
    };
    let head = if vertical {
        // A long name ends where the text beside it does.
        let (one, both) = if chapter.is_some() { (px(72.0), px(150.0)) } else { (px(0.0), px(232.0)) };
        let title = tategaki(title).face(Typeface::SerifBold).em(px(18.0)).pitch(px(PITCH)).ink(c.fg).columns(1);
        let chapter = chapter.map(|t| tategaki(t).em(scale::COUNT).pitch(px(PITCH)).ink(c.muted).columns(1));
        let chapter = chapter.map(|t| t.flex_none().max_h(one));
        div().flex_none().flex().flex_col().items_center().gap(px(10.0)).children(chapter).child(
            title.flex_none().max_h(both),
        )
    } else {
        let chapter = chapter.map(|t| div().flex_none().ui_count().text_color(c.muted).child(t));
        let title = div().min_w_0().truncate().text_size(scale::PANEL).face(Typeface::SerifBold, cx).child(title);
        div().flex().items_baseline().gap(px(10.0)).line_height(px(PITCH)).children(chapter).child(title)
    };
    let slip = widgets::lifted(div().debug_selector(|| "band-slip".into()), c)
        .rounded(px(3.0))
        .border_t(px(5.0))
        .border_color(if c.eink { c.fg } else { c.border })
        .px(px(18.0))
        .py(px(16.0));
    let slip = if vertical {
        let slip = slip.flex().flex_row_reverse().items_start();
        if short { slip.gap(px(8.0)) } else { slip.h(px(VERTICAL)) }
    } else {
        slip.w(px(HORIZONTAL)).flex().flex_col()
    };
    over(at, slip.relative().child(head).child(body).child(strap(c)))
}

/// What a note is about, over the mark at `at`.
pub(super) fn note(text: String, at: Point<Pixels>, c: &Chrome) -> AnyElement {
    let note = widgets::lifted(div().debug_selector(|| "band-note".into()), c);
    over(at, note.max_w(px(HORIZONTAL)).px(px(10.0)).py(px(6.0)).ui_small().child(text))
}

/// Puts a slip a little above `at`, inside the window.
fn over(at: Point<Pixels>, slip: Div) -> AnyElement {
    deferred(
        anchored()
            .position(at - point(px(0.0), px(10.0)))
            .anchor(Anchor::BottomCenter)
            .snap_to_window_with_margin(px(8.0))
            .child(slip),
    )
    .with_priority(1)
    .into_any_element()
}

/// The band's own colour along the slip's top edge. A border has one colour
/// all round, so this lies over it.
fn strap(c: &Chrome) -> Div {
    div().absolute().left_0().right_0().top(px(-5.0)).h(px(5.0)).rounded_t(px(2.0)).bg(c.obi)
}

/// The text across, its lines wrapping.
fn rows(e: Excerpt, c: &Chrome, cx: &App) -> Div {
    let marked = |range: Range<usize>| {
        let line = UnderlineStyle { thickness: px(2.0), color: Some(c.fg), wavy: false };
        let style =
            HighlightStyle { background_color: Some(c.fg.opacity(0.09)), underline: Some(line), ..Default::default() };
        [(range, style)]
    };
    let paras = e.paras.into_iter().enumerate().map(|(i, text)| {
        let mark = e.mark.as_ref().filter(|(para, _)| *para == i).map(|(_, range)| range.clone());
        let text = StyledText::new(SharedString::from(text));
        div().child(match mark {
            Some(range) => text.with_highlights(marked(range)),
            None => text,
        })
    });
    div().ui_list().line_height(px(PITCH)).face(Typeface::Mincho, cx).font_weight(FontWeight::NORMAL).children(paras)
}

/// The text down, a paragraph after another from right to left.
fn columns(e: &Excerpt, c: &Chrome, cx: &App) -> Div {
    let length = VERTICAL - 5.0 - 32.0;
    let paras = e.paras.iter().enumerate().map(|(i, text)| {
        let mark = e.mark.as_ref().filter(|(para, _)| *para == i).map(|(_, range)| marks_down(text, range, length, cx));
        let (tint, line) = (c.fg.opacity(0.09), c.fg);
        let under = mark.map(|marks| {
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    for (column, from, to) in &marks {
                        let right = bounds.right() - px(*column as f32 * PITCH);
                        // The tint is behind the characters, the line on their left.
                        let wide = scale::LIST + px(4.0);
                        let left = right - (px(PITCH) + wide) / 2.0;
                        let at = |x: Pixels, w: Pixels| {
                            let corner = point(x, bounds.top() + px(*from));
                            gpui_kit::Bounds::new(corner, gpui_kit::size(w, px(to - from)))
                        };
                        window.paint_quad(gpui_kit::fill(at(left, wide), tint));
                        window.paint_quad(gpui_kit::fill(at(left - px(1.0), px(2.0)), line));
                    }
                },
            )
            .absolute()
            .inset_0()
        });
        let text = tategaki(text.clone()).face(Typeface::Mincho).em(scale::LIST).pitch(px(PITCH)).ink(c.fg);
        div().relative().flex_none().h(px(length)).children(under).child(text.h_full())
    });
    div().flex_none().flex().flex_row_reverse().children(paras)
}

/// Where the characters in `range` stand once `text` is set in columns of
/// `length`: which column, and from where to where down it. The text is laid
/// out just as [`tategaki`] does it.
fn marks_down(text: &str, range: &Range<usize>, length: f32, cx: &App) -> Vec<(usize, f32, f32)> {
    let config = EditorConfig::global(cx);
    let settings = config.settings();
    let style = Style {
        mode: WritingMode::Vertical,
        chain: Typeface::Mincho.chain(cx),
        size: scale::LIST.as_f32(),
        pitch: PITCH,
        letter_spacing: 0.0,
        line_length: length + 0.5,
        strictness: settings.strictness,
        hanging: false,
        tcy: Tcy::TwoDigits,
        standard_mark: settings.standard_mark(WritingMode::Vertical),
    };
    config.engine().layout(&Paragraph::new(text), &style).range_rects(range.clone())
}
