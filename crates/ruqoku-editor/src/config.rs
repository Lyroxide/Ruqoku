use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use gpui_kit::{App, Font, FontFeatures, FontId, FontStyle, FontWeight, Global, SharedString, px};

use ruqoku_core::i18n::Lang;
use ruqoku_core::settings::AppSettings;
use ruqoku_core::theme::Colors;
use ruqoku_text::fonts::MappedFile;
use ruqoku_text::{Engine, Face, FaceId, FontRegistry};

/// A rotated glyph as an alpha-mask SVG, with its view box in font units.
pub struct RotatedGlyph {
    pub key: SharedString,
    pub svg: Arc<[u8]>,
    pub x_min: f32,
    pub x_max: f32,
    pub y_min: f32,
    pub y_max: f32,
}

#[derive(Default)]
struct RenderCaches {
    fonts: HashMap<FaceId, FontId>,
    rotated: HashMap<(FaceId, u32), Option<Arc<RotatedGlyph>>>,
}

impl Global for RenderCaches {}

pub struct EditorConfig {
    settings: AppSettings,
    lang: Lang,
    engine: Arc<Engine>,
    dark: bool,
    colors: [Colors; 2],
}

impl Global for EditorConfig {}

impl EditorConfig {
    pub fn new(settings: AppSettings, registry: Arc<FontRegistry>) -> Self {
        EditorConfig {
            lang: settings.effective_lang(),
            colors: [settings.colors(false), settings.colors(true)],
            settings,
            engine: Arc::new(Engine::new(registry)),
            dark: false,
        }
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    pub fn update_settings(&mut self, f: impl FnOnce(&mut AppSettings)) {
        f(&mut self.settings);
        self.settings = std::mem::take(&mut self.settings).sanitized();
        self.lang = self.settings.effective_lang();
        self.colors = [self.settings.colors(false), self.settings.colors(true)];
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    pub fn colors(&self) -> &Colors {
        self.colors_of(self.dark)
    }

    pub fn colors_of(&self, dark: bool) -> &Colors {
        &self.colors[usize::from(dark)]
    }
}

pub fn font_id(cx: &App, face: FaceId) -> Option<FontId> {
    cx.try_global::<RenderCaches>().and_then(|c| c.fonts.get(&face).copied())
}

pub trait Translate {
    fn lang(&self) -> Lang;

    fn t(&self, key: &str) -> String {
        self.lang().t(key)
    }

    fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.lang().t_args(key, args)
    }
}

impl Translate for App {
    fn lang(&self) -> Lang {
        self.global::<EditorConfig>().lang
    }
}

/// A face's bytes for the framework's text system. The framework keeps every
/// font it is given until the process ends and has no call to release one,
/// so it borrows the face's shared buffer for that long: one reference to it
/// is never dropped. A face's private name stands for its contents, so each
/// is kept once per process, however often its family is removed and added
/// again and however many registries load it (every test has its own).
fn bytes_for_framework(face: &Face) -> &'static [u8] {
    static KEPT: LazyLock<Mutex<HashMap<String, &'static MappedFile>>> = LazyLock::new(Mutex::default);
    let mut kept = KEPT.lock().unwrap();
    kept.entry(face.private_name.clone()).or_insert_with(|| &**Box::leak(Box::new(face.data.clone())))
}

/// Registers faces the engine has loaded with the framework under their
/// private names and verifies that the framework resolves exactly those
/// files.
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
    let caches = cx.default_global::<RenderCaches>();
    for (face, id, ok, reason) in results {
        if ok {
            caches.fonts.insert(face.id, id);
        } else {
            tracing::error!(family = %face.family, %reason, "font failed verification");
        }
    }
}

pub fn rotated_glyph(cx: &mut App, face: FaceId, glyph: u32) -> Option<Arc<RotatedGlyph>> {
    if let Some(v) = cx.try_global::<RenderCaches>().and_then(|c| c.rotated.get(&(face, glyph))) {
        return v.clone();
    }
    let f = cx.global::<EditorConfig>().engine.fonts.face(face);
    let result = (|| {
        let path = f.svg_path(glyph)?;
        let ext = f.font.glyph_metrics().extents(read_fonts::types::GlyphId::new(glyph))?;
        if ext.width <= 0.0 || ext.height <= 0.0 {
            return None;
        }
        let x_min = ext.x_bearing;
        let x_max = ext.x_bearing + ext.width;
        // GPUI snaps the rotated width to pixels and scales the SVG by
        // that width. A thin dash can vanish or stretch into the next cell.
        // Pad its mask to an em without changing the outline or the advance.
        let pad = if ext.height < f.upem / 4.0 { (f.upem - ext.height) / 2.0 } else { 0.0 };
        let y_max = ext.y_bearing + pad;
        let y_min = ext.y_bearing - ext.height - pad;
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}"><path transform="matrix(0 1 1 0 0 0)" d="{}"/></svg>"#,
            y_min,
            x_min,
            y_max - y_min,
            x_max - x_min,
            path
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
    cx.default_global::<RenderCaches>().rotated.insert((face, glyph), result.clone());
    result
}

pub fn emoji_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Apple Color Emoji"
    } else if cfg!(target_os = "windows") {
        "Segoe UI Emoji"
    } else {
        "Noto Color Emoji"
    }
}
