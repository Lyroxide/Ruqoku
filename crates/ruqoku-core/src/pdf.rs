//! Reading a research PDF. The renderer and text device see the same cropped,
//! rotated page, in the same coordinates. Neither follows actions or links.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use hayro::hayro_interpret::font::{FontQuery, Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, CidFamily};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask, TransformExt, interpret_page,
};
use hayro::hayro_syntax::{LoadPdfError, Pdf, object, page::Page};
use hayro::kurbo::{BezPath, Rect};
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use crate::i18n::Lang;
use crate::images::Picture;
use crate::text::is_wide;

pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
const MAX_PAGES: usize = 5_000;
// At most 16 MB for a page uploaded to the viewer, even on a high-DPI screen.
const MAX_PIXELS: f32 = 4_000_000.0;
const MAX_SIDE: f32 = 4096.0;
const PAGE_GLYPHS: usize = 100_000;
const TEXT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfError {
    Missing,
    Redirected,
    TooLarge,
    TooManyPages,
    Password,
    Damaged,
    TextLimit,
}

impl PdfError {
    pub fn message(self, lang: Lang) -> String {
        lang.t(match self {
            Self::Missing => "pdf.missing",
            Self::Redirected => "pdf.redirected",
            Self::TooLarge => "pdf.too_large",
            Self::TooManyPages => "pdf.too_many_pages",
            Self::Password => "pdf.password",
            Self::Damaged => "pdf.damaged",
            Self::TextLimit => "pdf.text_limit",
        })
    }
}

pub struct Document {
    pdf: Pdf,
    sizes: Vec<(f32, f32)>,
    rendering: InterpreterSettings,
}

/// A single UTF-8 string for Find and project search. Each page starts on
/// a new line, including pages with no text.
pub struct Text {
    pub text: String,
    pub pages: Vec<Range<usize>>,
}

/// Positions are fractions of the page, measured from its top left.
#[derive(Clone, Debug)]
pub struct GlyphBox {
    pub range: Range<usize>,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Default)]
pub struct Layer {
    pub text: String,
    pub glyphs: Vec<GlyphBox>,
}

impl Document {
    pub fn open(bytes: Arc<Vec<u8>>) -> Result<Self, PdfError> {
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(PdfError::TooLarge);
        }
        if !bytes.trim_ascii_start().starts_with(b"%PDF-") {
            return Err(PdfError::Damaged);
        }
        catch_unwind(|| {
            let pdf = Pdf::new(bytes).map_err(|e| match e {
                LoadPdfError::Decryption(_) => PdfError::Password,
                LoadPdfError::Invalid => PdfError::Damaged,
            })?;
            if pdf.pages().len() > MAX_PAGES {
                return Err(PdfError::TooManyPages);
            }
            let sizes: Vec<_> = pdf.pages().iter().map(Page::render_dimensions).collect();
            if sizes.is_empty()
                || sizes.iter().any(|&(w, h)| w <= 0.0 || h <= 0.0 || !(0.01..=100.0).contains(&(w / h)))
            {
                return Err(PdfError::Damaged);
            }
            Ok(Self { pdf, sizes, rendering: InterpreterSettings::default() })
        })
        .unwrap_or(Err(PdfError::Damaged))
    }

    pub fn sizes(&self) -> &[(f32, f32)] {
        &self.sizes
    }

    /// Some Japanese PDFs name a reader-supplied font instead of embedding
    /// one. Resolve it only for rasterization: search always uses the PDF's
    /// character map and never depends on the fonts installed on a machine.
    pub fn with_japanese_fallback<T: AsRef<[u8]> + Send + Sync + 'static>(
        mut self,
        load: impl Fn() -> Option<Arc<T>> + Send + Sync + 'static,
    ) -> Self {
        let default = self.rendering.font_resolver;
        self.rendering.font_resolver = Arc::new(move |query| {
            if let FontQuery::Fallback(f) = query
                && f.character_collection.as_ref().is_some_and(|c| c.family == CidFamily::AdobeJapan1)
                && let Some(bytes) = load()
            {
                return Some((bytes, 0));
            }
            default(query)
        });
        self
    }

    /// Only rasterize the page requested. The cache borrows the document
    /// and is released with this render, not accumulated as the writer reads.
    pub fn render(&self, page: usize, width: u32) -> Result<Picture, PdfError> {
        let &(w, h) = self.sizes.get(page).ok_or(PdfError::Damaged)?;
        let scale = (width.max(1) as f32 / w).min(MAX_SIDE / w.max(h)).min((MAX_PIXELS / (w * h)).sqrt());
        if (w * scale).min(h * scale) < 1.0 {
            return Err(PdfError::Damaged);
        }
        catch_unwind(AssertUnwindSafe(|| {
            let image = hayro::render(
                &self.pdf.pages()[page],
                &RenderCache::new(),
                &self.rendering,
                &RenderSettings::default(),
                &PixmapSettings {
                    x_scale: scale,
                    y_scale: scale,
                    bg_color: hayro::vello_cpu::color::palette::css::WHITE,
                },
            );
            Picture {
                width: image.width().into(),
                height: image.height().into(),
                rgba: image.data_as_u8_slice().to_vec(),
                reduced_from: None,
            }
        }))
        .map_err(|_| PdfError::Damaged)
    }

    /// Only visible pages need the positions of their glyphs.
    pub fn layer(&self, page: usize) -> Result<Layer, PdfError> {
        let page = self.pdf.pages().get(page).ok_or(PdfError::Damaged)?;
        extract(page, &InterpreterCache::new())
    }

    pub fn text(&self) -> Result<Text, PdfError> {
        let cache = InterpreterCache::new();
        let mut text = String::new();
        let mut pages = Vec::with_capacity(self.sizes.len());
        for page in self.pdf.pages().iter() {
            let layer = extract(page, &cache)?;
            if !pages.is_empty() {
                text.push('\n');
            }
            let start = text.len();
            if start + layer.text.len() > TEXT_BYTES {
                return Err(PdfError::TextLimit);
            }
            text.push_str(&layer.text);
            pages.push(start..text.len());
        }
        Ok(Text { text, pages })
    }
}

fn extract<'a>(page: &'a Page<'a>, cache: &InterpreterCache<'a>) -> Result<Layer, PdfError> {
    catch_unwind(AssertUnwindSafe(|| {
        let (w, h) = page.render_dimensions();
        let bounds = Rect::new(0.0, 0.0, f64::from(w), f64::from(h));
        let mut ctx = Context::new(
            page.initial_transform(true).to_kurbo(),
            bounds,
            cache,
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut reader = Reader { bounds, layer: Layer::default(), line: None, actual: None, full: false };
        interpret_page(page, &mut ctx, &mut reader);
        if reader.full { Err(PdfError::TextLimit) } else { Ok(reader.layer) }
    }))
    .unwrap_or(Err(PdfError::Damaged))
}

struct Reader {
    bounds: Rect,
    layer: Layer,
    // First and last glyph of the current visual line or vertical column.
    line: Option<(Rect, Rect)>,
    // An ActualText span replaces the enclosed glyphs (e.g. a ligature).
    actual: Option<(usize, String, Option<Rect>)>,
    full: bool,
}

/// A wrap returns to the margin one line down, or one column left in
/// vertical writing. Allow for a first-line indent, but not a blank line.
fn wraps(start: Rect, prev: Rect, next: Rect, em: f64) -> bool {
    let x = (next.x0 - prev.x0) / em;
    let y = (next.y0 - prev.y0) / em;
    let pitch = 0.8..=2.25;
    let margin = -1.25..=0.5;
    (x < -0.5 && pitch.contains(&y) && margin.contains(&((next.x0 - start.x0) / em)))
        || (y < -0.5 && pitch.contains(&-x) && margin.contains(&((next.y0 - start.y0) / em)))
}

impl Reader {
    fn append(&mut self, rect: Rect, text: &str) {
        if text.is_empty() || self.full {
            return;
        }
        let layer = &mut self.layer;
        if layer.glyphs.len() >= PAGE_GLYPHS || layer.text.len() + text.len() + 1 > TEXT_BYTES {
            self.full = true;
            return;
        }
        let mut first = rect;
        if let Some((start, prev)) = self.line {
            let dx = (prev.x0 - rect.x1).max(rect.x0 - prev.x1);
            let dy = (prev.y0 - rect.y1).max(rect.y0 - prev.y1);
            let em = prev.height().max(rect.height());
            if wraps(start, prev, rect, em) {
                if !(layer.text.ends_with(is_wide) && text.starts_with(is_wide))
                    && !layer.text.ends_with(char::is_whitespace)
                    && !text.starts_with(char::is_whitespace)
                {
                    layer.text.push(' ');
                }
            } else if dx.max(dy) > em || (dx > 0.0 && dy > 0.0) {
                layer.text.push('\n');
            } else {
                first = start;
                if dx > 0.2 * em && dy < -0.5 * em && !layer.text.ends_with(' ') && !text.starts_with(' ') {
                    layer.text.push(' ');
                }
            }
        }
        self.line = Some((first, rect));
        let start = layer.text.len();
        layer.text.push_str(text);
        let (w, h) = (self.bounds.width(), self.bounds.height());
        layer.glyphs.push(GlyphBox {
            range: start..layer.text.len(),
            left: (rect.x0 / w) as f32,
            top: (rect.y0 / h) as f32,
            right: (rect.x1 / w) as f32,
            bottom: (rect.y1 / h) as f32,
        });
    }
}

impl Device<'_> for Reader {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, mode: &DrawMode) {
        let mut seen =
            self.layer.glyphs.len().checked_sub(run.glyphs().len()).filter(|_| matches!(mode, DrawMode::Stroke(_)));
        for glyph in run.glyphs() {
            let width = match &**glyph {
                Glyph::Outline(g) => g.advance_width(),
                Glyph::Type3(g) => g.advance_width(),
            };
            // Hayro normalizes glyphs to 1000 units per em. Use the advance
            // rather than the ink so spaces can also be selected.
            let advance = f64::from(width.filter(|&n| n > 0.0).unwrap_or(1000.0));
            let transform = props.transform * glyph.transform();
            let rect = transform.transform_rect_bbox(Rect::new(0.0, -200.0, advance, 800.0)).intersect(self.bounds);
            if !rect.is_finite() || rect.is_zero_area() {
                continue;
            }
            if let Some((_, _, bounds)) = &mut self.actual {
                *bounds = Some(bounds.map_or(rect, |old| old.union(rect)));
                continue;
            }
            let Some(unicode) = glyph.as_unicode() else { continue };
            let mut buf = [0; 4];
            let text = match &unicode {
                BfString::Char(c) => &*c.encode_utf8(&mut buf),
                BfString::String(s) => s.as_str(),
            };
            // A filled and stroked run is painted twice.
            if let Some(i) = seen {
                let other = &self.layer.glyphs[i];
                if self.layer.text[other.range.clone()] == *text
                    && other.left == (rect.x0 / self.bounds.width()) as f32
                    && other.top == (rect.y0 / self.bounds.height()) as f32
                {
                    seen = Some(i + 1);
                    continue;
                }
                seen = None;
            }
            self.append(rect, text);
        }
    }

    fn begin_marked_content(&mut self, _: &[u8], properties: Option<&object::Dict<'_>>) {
        if let Some((depth, ..)) = &mut self.actual {
            *depth += 1;
        } else if let Some(s) = properties.and_then(|d| d.get::<object::String<'_>>(b"ActualText")) {
            let text = match s.as_bytes().strip_prefix(b"\xfe\xff") {
                Some(bytes) => encoding_rs::UTF_16BE.decode_without_bom_handling(bytes).0,
                None => String::from_utf8_lossy(s.as_bytes()),
            };
            self.actual = Some((1, text.into_owned(), None));
        }
    }

    fn end_marked_content(&mut self) {
        if let Some((depth, ..)) = &mut self.actual {
            *depth -= 1;
            if *depth == 0
                && let Some((_, text, Some(rect))) = self.actual.take()
            {
                self.append(rect, &text);
            }
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn pop_clip(&mut self) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode, _: bool, _: bool) {}
    fn pop_transparency_group(&mut self) {}
}

#[cfg(test)]
pub(crate) mod tests {
    use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};

    use super::{Document, MAX_PIXELS, MAX_SIDE, PdfError};

    pub(crate) fn sample() -> Vec<u8> {
        let mut pdf = Pdf::new();
        let tree = Ref::new(2);
        let font = Ref::new(3);
        pdf.catalog(Ref::new(1)).pages(tree);
        pdf.type1_font(font).base_font(Name(b"Helvetica"));
        pdf.pages(tree).kids([Ref::new(4), Ref::new(5)]).count(2);
        for i in 0..2 {
            let stream = Ref::new(6 + i);
            let mut page = pdf.page(Ref::new(4 + i));
            page.parent(tree).contents(stream).media_box(Rect::new(0., 0., 200., 300.));
            if i == 1 {
                page.rotate(90);
            }
            page.resources().fonts().pair(Name(b"F"), font);
            page.finish();
            let mut ops = Content::new();
            ops.begin_text().set_font(Name(b"F"), 16.).next_line(20., 250.).show(Str(b"sea sea "));
            ops.begin_marked_content_with_properties(Name(b"Span")).properties().actual_text(TextStr("海"));
            ops.show(Str(b"x")).end_marked_content().end_text();
            pdf.stream(stream, &ops.finish());
        }
        pdf.finish()
    }

    #[test]
    fn pdf_text_boxes_follow_the_rotated_pixels() {
        let doc = Document::open(sample().into()).unwrap();
        assert_eq!(doc.sizes(), &[(200., 300.), (300., 200.)]);
        let text = doc.text().unwrap();
        assert_eq!(text.text, "sea sea 海\nsea sea 海");
        for (index, range) in text.pages.iter().enumerate() {
            let layer = doc.layer(index).unwrap();
            assert_eq!(&text.text[range.clone()], layer.text);
            let bitmap = doc.render(index, 600).unwrap();
            for g in layer.glyphs {
                if &layer.text[g.range.clone()] == " " {
                    continue;
                }
                let (w, h) = (bitmap.width as f32, bitmap.height as f32);
                assert!(
                    ((g.top * h) as usize..(g.bottom * h) as usize).any(|y| {
                        ((g.left * w) as usize..(g.right * w) as usize)
                            .any(|x| bitmap.rgba[(y * bitmap.width as usize + x) * 4] < 128)
                    }),
                    "{index}: {g:?}"
                );
            }
        }
    }

    #[test]
    fn pdf_search_joins_wrapped_lines_but_not_separate_blocks() {
        let mut pdf = Pdf::new();
        pdf.catalog(Ref::new(1)).pages(Ref::new(2));
        pdf.pages(Ref::new(2)).kids([Ref::new(3)]).count(1);
        pdf.type1_font(Ref::new(4)).base_font(Name(b"Helvetica"));
        let mut page = pdf.page(Ref::new(3));
        page.parent(Ref::new(2)).contents(Ref::new(5)).media_box(Rect::new(0., 0., 200., 300.));
        page.resources().fonts().pair(Name(b"F"), Ref::new(4));
        page.finish();
        let mut ops = Content::new();
        ops.begin_text().set_font(Name(b"F"), 12.).next_line(20., 270.);
        for line in ["港への取材", "旅行の朝"] {
            for c in line.chars() {
                ops.begin_marked_content_with_properties(Name(b"Span"))
                    .properties()
                    .actual_text(TextStr(&c.to_string()));
                ops.show(Str(b"W")).end_marked_content();
            }
            ops.next_line(0., -18.);
        }
        ops.next_line(0., -36.).show(Str(b"ferry to")).next_line(0., -18.).show(Str(b"the port")).end_text();
        pdf.stream(Ref::new(5), &ops.finish());
        let doc = Document::open(pdf.finish().into()).unwrap();
        let layer = doc.layer(0).unwrap();
        assert_eq!(layer.text, "港への取材旅行の朝\nferry to the port");
        assert_eq!(doc.text().unwrap().text, layer.text);
        let first = &layer.glyphs[5];
        assert_eq!(&layer.text[first.range.clone()], "旅");
        assert!(first.top > layer.glyphs[4].bottom && first.left < layer.glyphs[4].left);
    }

    #[test]
    fn pdf_rejects_bogus_files_and_bounds_the_bitmap() {
        for bad in [b"%PDF-1.7".as_slice(), b"not a PDF", b""] {
            assert_eq!(Document::open(bad.to_vec().into()).err(), Some(PdfError::Damaged));
        }
        let doc = Document::open(sample().into()).unwrap();
        let bitmap = doc.render(0, u32::MAX).unwrap();
        assert!(bitmap.width * bitmap.height <= MAX_PIXELS as u32 && bitmap.height <= MAX_SIDE as u32);
        assert!(doc.render(2, 600).is_err());
    }
}
