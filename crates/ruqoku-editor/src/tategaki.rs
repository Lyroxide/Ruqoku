//! Vertical text for the interface: a tab on the spine, a tall card, a note in
//! the margin, a chapter's name on the band. The framework only sets lines from
//! left to right, so this goes through the same engine as the manuscript.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, Global, Hsla, InspectorElementId, LayoutId,
    Pixels, Point, Refineable, Role, SharedString, Size, StyleRefinement, Styled, Window, point, px, size,
};
use ruqoku_core::doc::{Mark, Paragraph, Span, SpanKind};
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::prev_boundary;
use ruqoku_text::{Engine, FaceId, Layer, ParagraphLayout, Style};

use crate::config::{self, EditorConfig};
use crate::glyphs::{self, GlyphCtx, Place};
use crate::typeface::Typeface;

/// How the columns stand between their top and their bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Top,
    Centre,
    Bottom,
}

/// Text read from top to bottom, its columns from right to left. It is as tall
/// as its longest column unless its box says otherwise, and wraps at the bottom
/// of its box.
pub struct Tategaki {
    id: Option<ElementId>,
    text: SharedString,
    face: Typeface,
    size: Pixels,
    pitch: Option<Pixels>,
    spacing: f32,
    color: Option<Hsla>,
    columns: Option<usize>,
    align: Align,
    style: StyleRefinement,
}

pub fn tategaki(text: impl Into<SharedString>) -> Tategaki {
    Tategaki {
        id: None,
        text: text.into(),
        face: Typeface::Gothic,
        size: crate::scale::BODY,
        pitch: None,
        spacing: 0.0,
        color: None,
        columns: None,
        align: Align::Top,
        style: StyleRefinement::default(),
    }
}

impl Tategaki {
    /// Gives it a name of its own for assistive technology. Text inside a
    /// button or a row that already has a label needs none.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn face(mut self, face: Typeface) -> Self {
        self.face = face;
        self
    }

    /// The size of a character.
    pub fn em(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    /// From one column to the next: 1.4 of a character unless set.
    pub fn pitch(mut self, pitch: Pixels) -> Self {
        self.pitch = Some(pitch);
        self
    }

    /// Space after each character, in ems.
    pub fn spacing(mut self, em: f32) -> Self {
        self.spacing = em;
        self
    }

    /// Its ink. Text without one takes the colour of what it stands in.
    pub fn ink(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// At most `n` columns; a longer text ends in an ellipsis.
    pub fn columns(mut self, n: usize) -> Self {
        self.columns = Some(n.max(1));
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// How many columns it takes, and how long the longest is, set `length`
    /// down or without a bound. What it is limited to with
    /// [`columns`](Self::columns) doesn't count.
    pub fn measure(&self, length: Option<Pixels>, cx: &mut App) -> (usize, Pixels) {
        let l = set(&self.text, &self.layout_style(length.map(|l| l.as_f32()), cx), None, cx);
        (l.line_count(), px(extent(&l).ceil()))
    }

    fn pitch_px(&self) -> f32 {
        self.pitch.map_or_else(|| (self.size.as_f32() * 1.4).round(), |p| p.as_f32())
    }

    fn layout_style(&self, length: Option<f32>, cx: &App) -> Style {
        let settings = cx.global::<EditorConfig>().settings();
        Style {
            mode: WritingMode::Vertical,
            chain: self.face.chain(cx),
            size: self.size.as_f32(),
            pitch: self.pitch_px(),
            letter_spacing: self.spacing,
            // Half a pixel to spare, so a box rounded down to whole pixels
            // still holds the text it was measured for.
            line_length: length.map_or(1e6, |l| l + 0.5),
            strictness: settings.strictness,
            hanging: false,
            tcy: Tcy::TwoDigits,
            standard_mark: settings.standard_mark(WritingMode::Vertical),
        }
    }
}

impl Styled for Tategaki {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// Text already set, by what it says and how it is set.
#[derive(Default)]
struct Set(HashMap<(SharedString, u64, usize), Arc<ParagraphLayout>>);

impl Global for Set {}

/// Rather more than one window shows at a time.
const KEPT: usize = 3000;

/// `text` in at most `columns` lines, as it was set before if it was.
pub(crate) fn set(
    text: &SharedString,
    style: &Style,
    columns: Option<usize>,
    cx: &mut App,
) -> Arc<ParagraphLayout> {
    let key = (text.clone(), style.key(), columns.unwrap_or(usize::MAX));
    if let Some(l) = cx.try_global::<Set>().and_then(|s| s.0.get(&key)) {
        return l.clone();
    }
    let engine = cx.global::<EditorConfig>().engine().clone();
    let layout = Arc::new(cut(text, columns, |t| lay(&engine, t, style)));
    let kept = cx.default_global::<Set>();
    if kept.0.len() >= KEPT {
        kept.0.clear();
    }
    kept.0.insert(key, layout.clone());
    layout
}

/// The text as the engine sets it, but with a number like 94,429 turned as one:
/// the engine takes the two digits before the comma for a pair, which stands
/// upright in one cell. It leaves alone a pair that a span ends in the middle
/// of, so each digit beside a comma or a point gets a span of its own, whose
/// mark is not drawn.
fn lay(engine: &Engine, text: &str, style: &Style) -> ParagraphLayout {
    let bytes = text.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let point = |i: usize| i > 0 && matches!(bytes.get(i), Some(b',' | b'.')) && digit(i - 1) && digit(i + 1);
    let spans: Vec<Span> = (0..bytes.len())
        .filter(|&i| digit(i) && (point(i + 1) || (i > 0 && point(i - 1))))
        .map(|i| Span::new(i, i + 1, SpanKind::Emphasis(Mark::Standard)))
        .collect();
    let marked = !spans.is_empty();
    let mut layout = engine.layout(&Paragraph { text: text.to_owned(), spans }, style);
    if marked {
        layout.glyphs.retain(|g| g.layer == Layer::Base);
    }
    layout
}

/// The text laid out, cut short with an ellipsis where it takes more columns
/// than it may.
fn cut(text: &str, columns: Option<usize>, lay: impl Fn(&str) -> ParagraphLayout) -> ParagraphLayout {
    let whole = lay(text);
    let Some(n) = columns.filter(|n| whole.lines.len() > *n) else { return whole };
    let mut kept = &text[..whole.line_range(n - 1).end];
    loop {
        let l = lay(&format!("{}…", kept.trim_end()));
        if l.lines.len() <= n || kept.is_empty() {
            return l;
        }
        kept = &kept[..prev_boundary(kept, kept.len())];
    }
}

/// How long the longest line is.
pub(crate) fn extent(l: &ParagraphLayout) -> f32 {
    l.lines.iter().map(|line| line.extent).fold(0.0, f32::max)
}

struct Columns {
    /// The top right corner, on whole pixels of the screen.
    corner: Point<Pixels>,
    /// The engine leaves room for ruby on the right of each column; here the
    /// characters stand in the middle.
    shift: f32,
}

impl Place for Columns {
    fn point(&self, inline: f32, block: f32) -> Point<Pixels> {
        point(self.corner.x - px(block - self.shift), self.corner.y + px(inline))
    }
}

impl Element for Tategaki {
    type RequestLayoutState = ();
    type PrepaintState = Arc<ParagraphLayout>;

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        self.id.is_some().then_some(Role::Label)
    }

    fn write_a11y_info(&self, node: &mut gpui_kit::accesskit::Node) {
        node.set_value(self.text.to_string());
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = gpui_kit::Style::default();
        style.refine(&self.style);
        let (text, columns, pitch) = (self.text.clone(), self.columns, self.pitch_px());
        let unbound = self.layout_style(None, cx);
        let id = window.request_measured_layout(style, move |known, available, _, cx| {
            let length = known.height.map(|h| h.as_f32()).or(match available.height {
                AvailableSpace::Definite(h) if columns != Some(1) => Some(h.as_f32()),
                _ => None,
            });
            let style = Style { line_length: length.map_or(1e6, |l| l + 0.5), ..unbound.clone() };
            let l = set(&text, &style, columns, cx);
            let natural: Size<Pixels> = size(px(l.line_count() as f32 * pitch), px(extent(&l).ceil()));
            size(known.width.unwrap_or(natural.width), known.height.unwrap_or(natural.height))
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        cx: &mut App,
    ) -> Arc<ParagraphLayout> {
        let style = self.layout_style(Some(bounds.size.height.as_f32()), cx);
        let l = set(&self.text, &style, self.columns, cx);
        config::register_pending_fonts(cx);
        l
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        l: &mut Arc<ParagraphLayout>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let color = self.color.unwrap_or_else(|| window.text_style().color);
        let scale = window.scale_factor();
        let snap = |v: Pixels| px((v.as_f32() * scale).round() / scale);
        let mut faces: Vec<FaceId> = l.glyphs.iter().map(|g| g.face).collect();
        faces.sort_unstable();
        faces.dedup();
        let fonts = faces.into_iter().filter_map(|f| Some((f, config::font_id(cx, f)?))).collect();
        let room = bounds.size.height.as_f32() - extent(l);
        let down = match self.align {
            Align::Top => 0.0,
            Align::Centre => room / 2.0,
            Align::Bottom => room,
        };
        let place = Columns {
            corner: point(snap(bounds.right()), snap(bounds.top() + px(down))),
            shift: (l.pitch - l.size) / 2.0,
        };
        let mut draws = Vec::with_capacity(l.glyphs.len());
        let cull = window.content_mask().bounds.dilate(self.size * 2.0);
        glyphs::emit_glyphs(&mut draws, l, 0.0, |_| color, &GlyphCtx { place, cull, fonts: &fonts }, cx);
        glyphs::paint(&draws, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::doc::ExplicitMark;
    use ruqoku_core::font::FamilyId;
    use ruqoku_core::text::Strictness;
    use ruqoku_text::layout::Line;
    use ruqoku_text::{FontRegistry, GlyphKind};

    /// Five characters to a column, one byte each.
    fn five(text: &str) -> ParagraphLayout {
        let chars: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
        let lines = (0..chars.len() - 1)
            .step_by(5)
            .map(|i| Line {
                start: chars[i],
                end: chars[(i + 5).min(chars.len() - 1)],
                first_cluster: i,
                extent: ((chars.len() - 1 - i).min(5)) as f32,
            })
            .collect();
        ParagraphLayout { lines, ..Default::default() }
    }

    #[test]
    fn a_text_with_too_many_columns_ends_in_an_ellipsis() {
        let ends = |text: &str, n| {
            let shown = std::cell::RefCell::new(String::new());
            let l = cut(text, n, |t| {
                *shown.borrow_mut() = t.to_owned();
                five(t)
            });
            (shown.into_inner(), l.lines.len())
        };
        assert_eq!(ends("海辺の町で", Some(1)), ("海辺の町で".into(), 1));
        assert_eq!(ends("海辺の町で暮らす", None), ("海辺の町で暮らす".into(), 2));
        assert_eq!(ends("海辺の町で暮らす", Some(1)), ("海辺の町…".into(), 1));
        assert_eq!(ends("海辺の町で暮らす人々の話", Some(2)), ("海辺の町で暮らす人…".into(), 2));
        assert_eq!(ends("海辺の　町で暮らす", Some(1)), ("海辺の…".into(), 1));
    }

    #[test]
    fn a_number_with_a_comma_turns_as_one() {
        let engine = Engine::new(Arc::new(FontRegistry::bundled().unwrap()));
        let style = Style {
            mode: WritingMode::Vertical,
            chain: engine.fonts.chain(&FamilyId::Bundled("noto-sans-jp".into()), None, 400),
            size: 14.0,
            pitch: 20.0,
            letter_spacing: 0.0,
            line_length: 1e6,
            strictness: Strictness::Strict,
            hanging: false,
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
        };
        // The digits that share a cell, and how many characters are turned.
        let set = |text: &str| -> (String, usize) {
            let l = lay(&engine, text, &style);
            assert!(l.glyphs.iter().all(|g| g.layer == Layer::Base), "{text} has marks");
            let paired = l.clusters.iter().filter(|c| c.tcy.is_some());
            let turned = l.glyphs.iter().filter(|g| g.kind == GlyphKind::Sideways).count();
            (paired.map(|c| &text[c.start as usize..c.end as usize]).collect(), turned)
        };
        assert_eq!(set("12月14日"), ("1214".into(), 0));
        assert_eq!(set("ほか13作、8話"), ("13".into(), 1));
        assert_eq!(set("2026年、100字"), (String::new(), 7));
        assert_eq!(set("94,429字"), (String::new(), 6));
        assert_eq!(set("6,342字"), (String::new(), 5));
        assert_eq!(set("1,234,567字"), (String::new(), 9));
        assert_eq!(set("10,11,12"), (String::new(), 8), "both digits of a pair are beside a comma");
        assert_eq!(set("3.14"), (String::new(), 4));
        assert_eq!(set("14, 15").0, "1415", "a comma that isn't within a number");
    }
}
