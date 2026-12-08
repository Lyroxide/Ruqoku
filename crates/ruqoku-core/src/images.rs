//! The pictures of image items (§12.2): what format a file holds, the size
//! its header gives, and its pixels decoded for display, within the limits
//! of RS-5. Every picture is untrusted input (SP-5), and an SVG is drawn
//! with nothing outside it loaded (SP-8). Nothing here knows about projects.

use std::io::{BufRead, Cursor, Read, Seek};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, LazyLock};

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Limits};
use resvg::{tiny_skia, usvg};

use crate::i18n::{Lang, format_int};

/// The largest file an image item takes (RS-5).
pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// The most pixels a raster picture may have (RS-5). An SVG has no pixels
/// of its own, so this does not refuse one.
pub const MAX_PIXELS: u64 = 100_000_000;
/// The most pixels a picture is shown with; a larger one is reduced (RS-5).
pub const DISPLAY_PIXELS: u64 = 24_000_000;

/// Room for a decoder's working buffers beside the picture itself.
const DECODE_SLACK: u64 = 64 * 1024 * 1024;
/// An SVG is drawn at least this many pixels along its longer side, so that
/// a small drawing stays sharp at any zoom the viewer offers (RS-3).
const SVG_SIDE: f64 = 2048.0;

/// The formats an image item can hold (RS-1), told by content, never by file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    Png,
    Jpeg,
    WebP,
    Gif,
    Bmp,
    Svg,
}

impl ImageFormat {
    /// The extension a copied picture is kept under (§19.2).
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::WebP => "webp",
            ImageFormat::Gif => "gif",
            ImageFormat::Bmp => "bmp",
            ImageFormat::Svg => "svg",
        }
    }

    /// The format of a file that starts with `head`, by its signature. An
    /// SVG is UTF-8 text whose first element is `<svg`, after an optional
    /// byte-order mark, XML declaration, comments and doctype.
    pub fn sniff(head: &[u8]) -> Option<ImageFormat> {
        let bmp_header = head.get(14..18).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
        let bmp = head.starts_with(b"BM")
            && bmp_header.is_some_and(|n| [12, 16, 40, 52, 56, 64, 108, 124].contains(&n));
        if head.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(ImageFormat::Png)
        } else if head.starts_with(b"\xFF\xD8\xFF") {
            Some(ImageFormat::Jpeg)
        } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
            Some(ImageFormat::Gif)
        } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(&b"WEBP"[..]) {
            Some(ImageFormat::WebP)
        } else if bmp {
            Some(ImageFormat::Bmp)
        } else if starts_svg(head) {
            Some(ImageFormat::Svg)
        } else {
            None
        }
    }

    fn codec(self) -> Option<image::ImageFormat> {
        match self {
            ImageFormat::Png => Some(image::ImageFormat::Png),
            ImageFormat::Jpeg => Some(image::ImageFormat::Jpeg),
            ImageFormat::WebP => Some(image::ImageFormat::WebP),
            ImageFormat::Gif => Some(image::ImageFormat::Gif),
            ImageFormat::Bmp => Some(image::ImageFormat::Bmp),
            ImageFormat::Svg => None,
        }
    }
}

fn starts_svg(head: &[u8]) -> bool {
    let mut rest = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    loop {
        rest = rest.trim_ascii_start();
        let skipped = if rest.starts_with(b"<?") {
            after(&rest[2..], b"?>")
        } else if rest.starts_with(b"<!--") {
            after(&rest[4..], b"-->")
        } else if rest.get(..9).is_some_and(|d| d.eq_ignore_ascii_case(b"<!DOCTYPE")) {
            after_doctype(&rest[9..])
        } else {
            break;
        };
        match skipped {
            Some(r) => rest = r,
            None => return false,
        }
    }
    rest.strip_prefix(b"<svg")
        .is_some_and(|r| r.first().is_none_or(|&c| c.is_ascii_whitespace() || c == b'>' || c == b'/'))
}

fn after<'a>(s: &'a [u8], end: &[u8]) -> Option<&'a [u8]> {
    s.windows(end.len()).position(|w| w == end).map(|i| &s[i + end.len()..])
}

fn after_doctype(s: &[u8]) -> Option<&[u8]> {
    let i = s.iter().position(|&c| c == b'>' || c == b'[')?;
    if s[i] == b'>' {
        return Some(&s[i + 1..]);
    }
    after(after(&s[i + 1..], b"]")?, b">")
}

/// What the header says, read before any decoding (RS-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probe {
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
}

/// Why a picture is refused or cannot be shown (RS-5, SP-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error("the picture's file is missing or cannot be read")]
    Missing,
    #[error("the picture's file is a link, which is not followed")]
    Redirected,
    #[error("the file is larger than 50 MB")]
    TooLarge { bytes: u64 },
    #[error("the picture has more than 100 megapixels")]
    TooManyPixels { width: u32, height: u32 },
    #[error("not a PNG, JPEG, WebP, GIF, BMP or SVG picture")]
    Unsupported,
    #[error("the picture is damaged")]
    Damaged,
}

impl ImageError {
    /// The catalogue key of the explanation shown to the writer.
    pub fn key(&self) -> &'static str {
        match self {
            ImageError::Missing => "image.missing",
            ImageError::Redirected => "image.redirected",
            ImageError::TooLarge { .. } => "image.too_large",
            ImageError::TooManyPixels { .. } => "image.too_many_pixels",
            ImageError::Unsupported => "image.unsupported",
            ImageError::Damaged => "image.damaged",
        }
    }

    /// What to tell the writer, in `lang`.
    pub fn message(&self, lang: Lang) -> String {
        match *self {
            ImageError::TooLarge { bytes } => {
                let size = format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0));
                lang.t_args(self.key(), &[("size", &size)])
            }
            ImageError::TooManyPixels { width, height } => lang.t_args(
                self.key(),
                &[("width", &format_int(width as usize)), ("height", &format_int(height as usize))],
            ),
            _ => lang.t(self.key()),
        }
    }
}

/// Reads the format and size of a picture from its header (RS-5): a raster
/// picture is not decoded, and one of more than [`MAX_PIXELS`] is refused
/// here. An SVG is parsed for its size, with nothing it refers to loaded.
pub fn probe(bytes: &[u8]) -> Result<Probe, ImageError> {
    probe_from(Cursor::new(bytes))
}

/// [`probe`] for a reader at the start of a file. Of a raster picture, only
/// what its decoder needs for the header is read.
pub(crate) fn probe_from(mut r: impl BufRead + Seek) -> Result<Probe, ImageError> {
    let head = r.fill_buf().map_err(|_| ImageError::Missing)?;
    let format = ImageFormat::sniff(head).ok_or(ImageError::Unsupported)?;
    let (width, height) = guarded(move || match format.codec() {
        Some(codec) => {
            let mut reader = ImageReader::with_format(r, codec);
            reader.limits(decode_limits());
            reader.into_dimensions().map_err(|_| ImageError::Damaged)
        }
        None => {
            let mut text = Vec::new();
            r.take(MAX_FILE_BYTES).read_to_end(&mut text).map_err(|_| ImageError::Missing)?;
            let size = usvg::Tree::from_data(&text, &svg_options(false)).map_err(|_| ImageError::Damaged)?.size();
            Ok((svg_side(size.width()), svg_side(size.height())))
        }
    })?;
    if width == 0 || height == 0 {
        return Err(ImageError::Damaged);
    }
    if format != ImageFormat::Svg && u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ImageError::TooManyPixels { width, height });
    }
    Ok(Probe { format, width, height })
}

fn svg_side(v: f32) -> u32 {
    v.ceil().max(1.0) as u32
}

/// A picture decoded for display: straight (not premultiplied) RGBA8, rows
/// top to bottom, never more pixels than it was decoded for.
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// The size of the original, when it had more pixels than the picture
    /// was decoded for and is shown reduced (RS-5).
    pub reduced_from: Option<(u32, u32)>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("reduced_from", &self.reduced_from)
            .finish_non_exhaustive()
    }
}

impl Picture {
    /// The picture turned clockwise by `quarter_turns` quarter turns, for the
    /// viewer's rotation, which changes nothing on disk (RS-3).
    /// [`Self::reduced_from`] turns with it.
    pub fn rotated(&self, quarter_turns: u8) -> Picture {
        let turns = quarter_turns % 4;
        let (w, h) = (self.width as usize, self.height as usize);
        let across = turns % 2 == 1;
        let new_w = if across { h } else { w };
        let mut rgba = vec![0; self.rgba.len()];
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = match turns {
                    0 => (x, y),
                    1 => (h - 1 - y, x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (y, w - 1 - x),
                };
                let (from, to) = ((y * w + x) * 4, (ny * new_w + nx) * 4);
                rgba[to..to + 4].copy_from_slice(&self.rgba[from..from + 4]);
            }
        }
        let (width, height) = if across { (self.height, self.width) } else { (self.width, self.height) };
        let reduced_from = self.reduced_from.map(|(a, b)| if across { (b, a) } else { (a, b) });
        Picture { width, height, rgba, reduced_from }
    }
}

/// Decodes a picture for display, with no more than `max_pixels` pixels
/// ([`DISPLAY_PIXELS`] for the viewer, RS-5). The header is read first, so
/// a picture over the limits is refused before anything is allocated for
/// it. A raster picture with more pixels than `max_pixels` is decoded in
/// full and then reduced: no decoder here reads at a reduced scale, so the
/// [`MAX_PIXELS`] refusal is what bounds the full decode. A GIF shows its
/// first frame, and a photo is turned as its Exif orientation says. An SVG
/// is drawn at least 2048 pixels along its longer side, within
/// `max_pixels`. One picture is decoded at a time in the whole process.
pub fn decode(bytes: &[u8], max_pixels: u64) -> Result<Picture, ImageError> {
    let probe = probe(bytes)?;
    let cap = max_pixels.clamp(1, MAX_PIXELS);
    let decoder = decoder::take();
    guarded(|| match probe.format {
        ImageFormat::Svg => decoder.svg(bytes, cap),
        _ => decoder.raster(bytes, probe, cap),
    })
}

/// A thumbnail of a picture as PNG bytes, whose longer side is at most
/// `max_side` pixels (RS-4, RS-5).
pub fn thumbnail_png(bytes: &[u8], max_side: u32) -> Result<Vec<u8>, ImageError> {
    let side = max_side.max(1);
    let picture = decode(bytes, u64::from(side) * u64::from(side))?;
    let rgba = image::RgbaImage::from_raw(picture.width, picture.height, picture.rgba).ok_or(ImageError::Damaged)?;
    let rgba = if rgba.width().max(rgba.height()) > side {
        DynamicImage::ImageRgba8(rgba).thumbnail(side, side).into_rgba8()
    } else {
        rgba
    };
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
        .map_err(|_| ImageError::Damaged)?;
    Ok(png)
}

/// Runs a parser of untrusted input; one that panics has met a damaged
/// picture (SP-5).
fn guarded<T>(f: impl FnOnce() -> Result<T, ImageError>) -> Result<T, ImageError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err(ImageError::Damaged))
}

mod decoder {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// The one decoder of the process (RS-5). Decoding a picture needs it,
    /// and nothing but [`take`] gives it, so one picture is decoded at a time.
    pub(super) struct Decoder(());

    static DECODER: Mutex<Decoder> = Mutex::new(Decoder(()));

    /// Waits for the decoder.
    pub(super) fn take() -> MutexGuard<'static, Decoder> {
        DECODER.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl decoder::Decoder {
    fn raster(&self, bytes: &[u8], probe: Probe, cap: u64) -> Result<Picture, ImageError> {
        let codec = probe.format.codec().ok_or(ImageError::Unsupported)?;
        let refused = |e: image::ImageError| match e {
            image::ImageError::Limits(_) => ImageError::TooManyPixels { width: probe.width, height: probe.height },
            _ => ImageError::Damaged,
        };
        let mut limits = decode_limits();
        limits.max_image_width = Some(probe.width);
        limits.max_image_height = Some(probe.height);
        let mut reader = ImageReader::with_format(Cursor::new(bytes), codec);
        reader.limits(limits.clone());
        let mut decoder = reader.into_decoder().map_err(refused)?;
        limits.reserve(decoder.total_bytes()).map_err(refused)?;
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let full = DynamicImage::from_decoder(decoder).map_err(refused)?;
        let (width, height) = (full.width(), full.height());
        let reduced = u64::from(width) * u64::from(height) > cap;
        let mut shown = if reduced {
            let (w, h) = fit(f64::from(width), f64::from(height), cap);
            let small = full.thumbnail_exact(w, h);
            drop(full);
            small
        } else {
            full
        };
        shown.apply_orientation(orientation);
        let across = matches!(
            orientation,
            Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH
        );
        let reduced_from = reduced.then_some(if across { (height, width) } else { (width, height) });
        let rgba = shown.into_rgba8();
        Ok(Picture { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw(), reduced_from })
    }

    fn svg(&self, bytes: &[u8], cap: u64) -> Result<Picture, ImageError> {
        let tree = usvg::Tree::from_data(bytes, &svg_options(true)).map_err(|_| ImageError::Damaged)?;
        let size = tree.size();
        let (w, h) = (f64::from(size.width()), f64::from(size.height()));
        let grow = SVG_SIDE.max(w.max(h)) / w.max(h);
        let (width, height) = fit(w * grow, h * grow, cap);
        let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or(ImageError::Damaged)?;
        let scale = tiny_skia::Transform::from_scale(width as f32 / size.width(), height as f32 / size.height());
        resvg::render(&tree, scale, &mut pixmap.as_mut());
        let mut rgba = pixmap.take();
        for p in rgba.chunks_exact_mut(4) {
            let a = u16::from(p[3]);
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((u16::from(*c) * 255 + a / 2) / a) as u8;
                }
            }
        }
        Ok(Picture { width, height, rgba, reduced_from: None })
    }
}

/// What a decoder may allocate (SP-5), reading a header or a whole picture:
/// the largest picture taken, and room for its working buffers.
fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4 + DECODE_SLACK);
    limits
}

/// The largest size of `width` × `height` with at most `cap` pixels, at
/// least one pixel each way. A side that comes out a hair under a whole
/// number of pixels is taken as that number.
fn fit(width: f64, height: f64, cap: u64) -> (u32, u32) {
    let scale = (cap as f64 / (width * height)).sqrt().min(1.0);
    let side = |v: f64| ((v * scale + 1e-6).floor() as u64).max(1);
    let (mut w, mut h) = (side(width), side(height));
    if w * h > cap {
        if w > h {
            w = (cap / h).max(1);
        } else {
            h = (cap / w).max(1);
        }
    }
    (w as u32, h as u32)
}

/// System fonts for the text of SVG pictures, loaded once.
static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::new();
    db.load_system_fonts();
    Arc::new(db)
});

/// How an SVG is read (SP-8): no file or URL it names is loaded. Drawing
/// takes the pictures embedded in it that are within [`MAX_PIXELS`], and
/// system fonts; measuring takes neither.
fn svg_options(draw: bool) -> usvg::Options<'static> {
    let resolve_data: usvg::ImageHrefDataResolverFn<'static> = if draw {
        let embedded = usvg::ImageHrefResolver::default_data_resolver();
        Box::new(move |mime, data, opts| {
            probe(&data).ok()?;
            embedded(mime, data, opts)
        })
    } else {
        Box::new(|_, _, _| None)
    };
    usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver { resolve_data, resolve_string: Box::new(|_, _| None) },
        fontdb: if draw { FONTS.clone() } else { Arc::default() },
        ..usvg::Options::default()
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures directly")]
mod tests {
    use super::*;

    use image::{Rgba, RgbaImage};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn encoded(format: image::ImageFormat, width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(width, height, Rgba(color))).write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        encoded(image::ImageFormat::Png, width, height, color)
    }

    fn pixel(p: &Picture, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.width + x) * 4) as usize;
        p.rgba[i..i + 4].try_into().unwrap()
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in bytes {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let crc = crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
    }

    /// A PNG that is only a header claiming `width` × `height`: no pixel data.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend(width.to_be_bytes());
        ihdr.extend(height.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &[]);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    fn base64(bytes: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in bytes.chunks(3) {
            let n = c.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
            for i in 0..4 {
                s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
            }
        }
        s
    }

    fn svg_with_image(href: &str) -> Vec<u8> {
        let image = format!(r#"<image href="{href}" width="10" height="10"/>"#);
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">{image}</svg>"#).into_bytes()
    }

    fn svg_rect(width: u32, height: u32, fill: &str) -> Vec<u8> {
        let rect = format!(r#"<rect width="{width}" height="{height}" fill="{fill}"/>"#);
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">{rect}</svg>"#);
        svg.into_bytes()
    }

    #[test]
    fn probe_reads_each_format_and_its_size() {
        let cases = [
            (png(7, 3, RED), ImageFormat::Png),
            (encoded(image::ImageFormat::Jpeg, 7, 3, RED), ImageFormat::Jpeg),
            (encoded(image::ImageFormat::WebP, 7, 3, RED), ImageFormat::WebP),
            (encoded(image::ImageFormat::Gif, 7, 3, RED), ImageFormat::Gif),
            (encoded(image::ImageFormat::Bmp, 7, 3, RED), ImageFormat::Bmp),
            (br#"<svg xmlns="http://www.w3.org/2000/svg" width="7" height="3"/>"#.to_vec(), ImageFormat::Svg),
        ];
        for (bytes, format) in cases {
            assert_eq!(probe(&bytes), Ok(Probe { format, width: 7, height: 3 }), "{format:?}");
        }
    }

    #[test]
    fn an_svg_is_known_past_its_prolog() {
        let svg = "\u{FEFF}<?xml version=\"1.0\"?>\n<!-- drawn by hand -->\n\
                   <!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \
                   \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" [ <!ENTITY e \"x\"> ]>\n\
                   <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 40 30\"/>";
        assert_eq!(probe(svg.as_bytes()), Ok(Probe { format: ImageFormat::Svg, width: 40, height: 30 }));
        for text in ["<html><svg/></html>", "hello <svg/>", "<svgx/>", "<!-- never closed <svg/>"] {
            assert_eq!(ImageFormat::sniff(text.as_bytes()), None, "{text}");
        }
    }

    #[test]
    fn a_picture_claiming_more_than_100_megapixels_is_refused_unread() {
        let header = png_header(20_000, 20_000);
        let refused = ImageError::TooManyPixels { width: 20_000, height: 20_000 };
        assert_eq!(probe(&header), Err(refused));
        assert_eq!(decode(&header, DISPLAY_PIXELS).err(), Some(refused));
        assert_eq!(probe(&png_header(10_000, 10_000)).map(|p| p.width), Ok(10_000));
    }

    #[test]
    fn a_picture_over_the_cap_is_reduced_and_says_from_what() {
        let bytes = png(40, 20, RED);
        let small = decode(&bytes, 200).unwrap();
        assert_eq!((small.width, small.height), (20, 10));
        assert_eq!(small.reduced_from, Some((40, 20)));
        assert_eq!(small.rgba.len(), 20 * 10 * 4);
        assert_eq!(pixel(&small, 10, 5), RED);
        let full = decode(&bytes, 800).unwrap();
        assert_eq!((full.width, full.height, full.reduced_from), (40, 20, None));
    }

    #[test]
    fn a_gif_shows_its_first_frame() {
        let mut bytes = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut bytes)
            .encode_frames([RED, BLUE].map(|c| image::Frame::new(RgbaImage::from_pixel(4, 4, Rgba(c)))))
            .unwrap();
        let p = decode(&bytes, DISPLAY_PIXELS).unwrap();
        assert_eq!((p.width, p.height), (4, 4));
        assert_eq!(pixel(&p, 2, 2), RED);
    }

    #[test]
    fn a_photo_is_turned_as_its_exif_says() {
        let mut stored = RgbaImage::from_pixel(16, 8, Rgba(RED));
        for (x, _, p) in stored.enumerate_pixels_mut() {
            if x >= 8 {
                *p = Rgba(BLUE);
            }
        }
        let exif = vec![b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0];
        let mut bytes = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95);
        encoder.set_exif_metadata(exif).unwrap();
        let rgb = DynamicImage::ImageRgba8(stored).to_rgb8();
        encoder.write_image(&rgb, 16, 8, image::ExtendedColorType::Rgb8).unwrap();
        let p = decode(&bytes, DISPLAY_PIXELS).unwrap();
        assert_eq!((p.width, p.height), (8, 16));
        let [r, _, b, _] = pixel(&p, 4, 2);
        assert!(r > 200 && b < 60, "red on top: {:?}", pixel(&p, 4, 2));
        let [r, _, b, _] = pixel(&p, 4, 13);
        assert!(b > 200 && r < 60, "blue below: {:?}", pixel(&p, 4, 13));
    }

    #[test]
    fn damaged_and_unknown_files_are_told_apart() {
        let whole = png(16, 16, RED);
        let damaged = [
            whole[..whole.len() / 2].to_vec(),
            [&whole[..8], &b"garbage garbage garbage garbage"[..]].concat(),
            [&b"\xFF\xD8\xFF\xE0"[..], &[0x5A; 64][..]].concat(),
            [&b"GIF89a"[..], &[1, 0, 1, 0, 0, 0, 0], &[0x5A; 32][..]].concat(),
            br#"<svg xmlns="http://www.w3.org/2000/svg"><rect"#.to_vec(),
        ];
        for bytes in damaged {
            assert_eq!(decode(&bytes, DISPLAY_PIXELS).err(), Some(ImageError::Damaged), "{:?}", &bytes[..8]);
        }
        for bytes in [&b"\x00\x01\x02\x03 not a picture"[..], b"", b"plain text"] {
            assert_eq!(decode(bytes, DISPLAY_PIXELS).err(), Some(ImageError::Unsupported), "{bytes:?}");
        }
    }

    #[test]
    fn an_svg_draws_nothing_from_outside_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let sibling = dir.path().join("sibling.png");
        std::fs::write(&sibling, png(4, 4, RED)).unwrap();
        let path = sibling.to_str().unwrap();
        for href in [path.to_string(), format!("file://{path}"), "sibling.png".to_string()] {
            let p = decode(&svg_with_image(&href), 100 * 100).unwrap();
            assert!(p.rgba.chunks_exact(4).all(|px| px[3] == 0), "{href} was drawn");
        }
    }

    #[test]
    fn an_svg_draws_a_small_embedded_picture() {
        let href = format!("data:image/png;base64,{}", base64(&png(4, 4, GREEN)));
        let p = decode(&svg_with_image(&href), 100 * 100).unwrap();
        assert_eq!((p.width, p.height), (100, 100));
        assert_eq!(pixel(&p, 50, 50), GREEN);
    }

    #[test]
    fn an_svg_skips_an_embedded_picture_over_100_megapixels() {
        let (w, h) = (10_001, 10_000);
        let mut black = Vec::new();
        image::codecs::png::PngEncoder::new_with_quality(
            &mut black,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::NoFilter,
        )
        .write_image(&vec![0; w as usize * h as usize], w, h, image::ExtendedColorType::L8)
        .unwrap();
        let href = format!("data:image/png;base64,{}", base64(&black));
        let p = decode(&svg_with_image(&href), 100 * 100).unwrap();
        assert!(p.rgba.chunks_exact(4).all(|px| px[3] == 0));
    }

    #[test]
    fn svg_scripts_never_run() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"
            onload="document.getElementById('r').setAttribute('fill', 'red')">
            <script>document.getElementById('r').setAttribute('fill', 'red')</script>
            <rect id="r" width="10" height="10" fill="blue"/></svg>"#;
        let p = decode(svg, 100).unwrap();
        assert_eq!(pixel(&p, 5, 5), BLUE);
    }

    #[test]
    fn a_small_svg_is_drawn_2048_pixels_long_within_the_cap() {
        let svg = svg_rect(30, 20, "blue");
        let p = decode(&svg, DISPLAY_PIXELS).unwrap();
        assert_eq!((p.width, p.height, p.reduced_from), (2048, 1365, None));
        assert_eq!(pixel(&p, 1000, 600), BLUE);
        let p = decode(&svg, 600).unwrap();
        assert_eq!((p.width, p.height, p.reduced_from), (30, 20, None));
    }

    #[test]
    fn a_thumbnail_fits_its_longer_side() {
        for bytes in [png(300, 100, GREEN), svg_rect(300, 100, "lime")] {
            let thumb = image::load_from_memory(&thumbnail_png(&bytes, 64).unwrap()).unwrap();
            assert_eq!((thumb.width(), thumb.height()), (64, 21));
            assert_eq!(thumb.to_rgba8().get_pixel(32, 10).0, GREEN);
        }
    }

    #[test]
    fn turning_a_picture_moves_its_pixels_clockwise() {
        let p = Picture { width: 2, height: 1, rgba: [RED, BLUE].concat(), reduced_from: Some((20, 10)) };
        let cw = p.rotated(1);
        assert_eq!((cw.width, cw.height, cw.reduced_from), (1, 2, Some((10, 20))));
        assert_eq!(cw.rgba, [RED, BLUE].concat());
        let half = p.rotated(2);
        assert_eq!(half.rgba, [BLUE, RED].concat());
        let ccw = p.rotated(3);
        assert_eq!(ccw.rgba, [BLUE, RED].concat());
        assert_eq!((ccw.width, ccw.height), (1, 2));
        let all = p.rotated(4);
        assert_eq!((all.width, all.height, all.rgba, all.reduced_from), (2, 1, p.rgba.clone(), p.reduced_from));
    }

    #[test]
    fn refusals_explain_the_limit() {
        let large = ImageError::TooLarge { bytes: 63 * 1024 * 1024 };
        assert!(large.message(Lang::En).contains("50 MB") && large.message(Lang::En).contains("63.0 MB"));
        let pixels = ImageError::TooManyPixels { width: 12_000, height: 9_000 };
        assert!(pixels.message(Lang::Ja).contains("12,000"));
    }
}
