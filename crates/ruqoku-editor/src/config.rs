//! Editor-wide state shared by every editor view: settings, the text engine,
//! the bridge from engine faces to the framework's font IDs (AR-10) and the
//! cache of rotated glyph images (AR-12).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Font, FontFeatures, FontId, FontStyle, FontWeight, Global, SharedString, px};
use read_fonts::model::glyph::outline::{DrawOptions, PathSink};

use ruqoku_core::export::Site;
use ruqoku_core::font::FamilyId;
use ruqoku_core::settings::AppSettings;
use ruqoku_text::{Engine, Face, FaceId, FontRegistry};

/// A face that failed registration or verification.
#[derive(Clone, Debug)]
pub struct FontProblem {
    pub family: FamilyId,
    pub reason: String,
}

#[derive(Default)]
pub struct FontBridge {
    ids: HashMap<FaceId, FontId>,
    pub problems: Vec<FontProblem>,
}

impl FontBridge {
    pub fn font_id(&self, face: FaceId) -> Option<FontId> {
        self.ids.get(&face).copied()
    }
}

/// A rotated glyph as an alpha-mask SVG, with its ink box in font units.
pub struct RotatedGlyph {
    pub key: SharedString,
    pub svg: Arc<[u8]>,
    pub x_min: f32,
    pub x_max: f32,
    pub y_min: f32,
    pub y_max: f32,
}

pub struct EditorConfig {
    pub settings: AppSettings,
    pub engine: Arc<Engine>,
    pub fonts: FontBridge,
    pub rotated: HashMap<(FaceId, u32), Option<Arc<RotatedGlyph>>>,
    /// The project's posting sites, for the ruby advisory (RB-5).
    pub sites: Vec<Site>,
    pub dark: bool,
    /// Bumped whenever settings or the palette change, so views can tell a
    /// settings change from cache updates made while painting.
    pub generation: u64,
}

impl Global for EditorConfig {}

impl EditorConfig {
    pub fn new(settings: AppSettings, registry: Arc<FontRegistry>) -> Self {
        EditorConfig {
            settings,
            engine: Arc::new(Engine::new(registry)),
            fonts: FontBridge::default(),
            rotated: HashMap::new(),
            sites: Vec::new(),
            dark: false,
            generation: 0,
        }
    }

    pub fn global(cx: &App) -> &EditorConfig {
        cx.global::<EditorConfig>()
    }
}

/// A face's bytes for the framework's text system. The framework keeps every
/// font it is given until the process ends and has no call to release one,
/// so it borrows the face's shared buffer for that long: one reference to it
/// is never dropped. The registry hands out each face once, so this happens
/// once per face, however often its family is removed and added again.
fn bytes_for_framework(face: &Face) -> &'static [u8] {
    let kept: &'static Arc<Vec<u8>> = Box::leak(Box::new(face.data.clone()));
    kept.as_slice()
}

/// Registers faces the engine has loaded with the framework under their
/// private names and verifies that the framework resolves exactly those
/// files (AR-10).
pub fn register_pending_fonts(cx: &mut App) {
    let pending = cx.global::<EditorConfig>().engine.fonts.take_unregistered();
    if pending.is_empty() {
        return;
    }
    let data: Vec<Cow<'static, [u8]>> = pending.iter().map(|f| Cow::Borrowed(bytes_for_framework(f))).collect();
    if let Err(e) = cx.text_system().add_fonts(data) {
        tracing::error!(error = %e, "font registration failed");
    }
    let mut results = Vec::new();
    for face in &pending {
        let font = Font {
            family: SharedString::from(face.private_name.clone()),
            features: FontFeatures::default(),
            fallbacks: None,
            weight: FontWeight(face.weight as f32),
            style: FontStyle::Normal,
        };
        let ts = cx.text_system();
        let id = ts.resolve_font(&font);
        let resolved = ts.get_font_for_id(id).map(|f| f.family.to_string());
        let mut ok = resolved.as_deref() == Some(face.private_name.as_str());
        let mut reason = String::from("framework resolved another font");
        if ok {
            // Compare advances of proportional and full-width samples.
            for c in ['a', 'W', 'i', '1', 'あ', '漢'] {
                let Some(mine) = face.char_advance(c, 100.0) else { continue };
                match ts.advance(id, px(100.0), c) {
                    Ok(theirs) if (theirs.width.as_f32() - mine).abs() <= 0.5 => {}
                    _ => {
                        ok = false;
                        reason = format!("advance mismatch for {c:?}");
                        break;
                    }
                }
            }
        }
        results.push((face.clone(), id, ok, reason));
    }
    let cfg = cx.global_mut::<EditorConfig>();
    for (face, id, ok, reason) in results {
        if ok {
            face.verified.store(true, std::sync::atomic::Ordering::Relaxed);
            cfg.fonts.ids.insert(face.id, id);
        } else {
            tracing::error!(family = %face.family, %reason, "font failed verification");
            cfg.fonts.problems.push(FontProblem { family: face.family.clone(), reason });
        }
    }
}

struct SwapSink {
    d: String,
}

impl SwapSink {
    fn pt(&mut self, x: f32, y: f32) {
        use std::fmt::Write;
        // (gx, gy) → (gy, gx): the outline turned 90° clockwise on screen.
        let _ = write!(self.d, "{:.1} {:.1} ", y, x);
    }
}

impl PathSink for SwapSink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.d.push('M');
        self.pt(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.d.push('L');
        self.pt(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.d.push('Q');
        self.pt(cx0, cy0);
        self.pt(x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.d.push('C');
        self.pt(cx0, cy0);
        self.pt(cx1, cy1);
        self.pt(x, y);
    }
    fn close(&mut self) {
        self.d.push('Z');
    }
}

/// Builds (and caches) the rotated outline of a glyph (AR-12, strategy A with
/// the framework's SVG rasteriser and sprite atlas).
pub fn rotated_glyph(cx: &mut App, face: FaceId, glyph: u32) -> Option<Arc<RotatedGlyph>> {
    if let Some(v) = cx.global::<EditorConfig>().rotated.get(&(face, glyph)) {
        return v.clone();
    }
    let f = cx.global::<EditorConfig>().engine.fonts.face(face);
    let result = (|| {
        let outlines = f.font.outline_glyphs();
        let g = outlines.get(read_fonts::types::GlyphId::new(glyph))?;
        let mut sink = SwapSink { d: String::new() };
        g.draw(&DrawOptions::new(), Default::default(), &mut sink).ok()?;
        let ext = f.font.glyph_metrics().extents(read_fonts::types::GlyphId::new(glyph))?;
        if sink.d.is_empty() || ext.width <= 0.0 || ext.height <= 0.0 {
            return None;
        }
        let x_min = ext.x_bearing;
        let x_max = ext.x_bearing + ext.width;
        let y_max = ext.y_bearing;
        let y_min = ext.y_bearing - ext.height;
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\"><path d=\"{}\"/></svg>",
            y_min,
            x_min,
            y_max - y_min,
            x_max - x_min,
            sink.d
        );
        Some(Arc::new(RotatedGlyph {
            key: SharedString::from(format!("ruqoku-rotated/{}/{}", face.0, glyph)),
            svg: Arc::from(svg.into_bytes()),
            x_min,
            x_max,
            y_min,
            y_max,
        }))
    })();
    cx.global_mut::<EditorConfig>().rotated.insert((face, glyph), result.clone());
    result
}

/// The platform's colour emoji family (TY-24).
pub fn emoji_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Apple Color Emoji"
    } else if cfg!(target_os = "windows") {
        "Segoe UI Emoji"
    } else {
        "Noto Color Emoji"
    }
}
