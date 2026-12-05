//! Focus mode's presets and backdrop images (§11, FM-4, FM-7).

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use gpui_kit::{App, Global, RenderImage};

use ruqoku_core::focus::{FocusPreset, FocusPresets, focus_dir};
use ruqoku_editor::EditorConfig;

/// The user's presets, read when Ruqoku starts.
pub struct Presets(pub FocusPresets);

impl Global for Presets {}

pub fn presets(cx: &App) -> &FocusPresets {
    static BUILT_IN: LazyLock<FocusPresets> = LazyLock::new(FocusPresets::default);
    cx.try_global::<Presets>().map_or(&BUILT_IN, |p| &p.0)
}

/// The default preset (§15), or Paper when it is gone (FM-5).
pub fn preset(cx: &App) -> &FocusPreset {
    presets(cx).resolve(&cx.global::<EditorConfig>().settings().focus_preset)
}

/// A backdrop image: one copied into the configuration folder (FM-7), or
/// one that comes with Ruqoku.
pub fn backdrop_file(file: &str) -> Option<PathBuf> {
    if file.is_empty() || Path::new(file).components().count() != 1 {
        return None;
    }
    let own = focus_dir().join(file);
    if own.is_file() {
        return Some(own);
    }
    ruqoku_text::fonts::assets_dir().map(|d| d.join("focus").join(file)).filter(|p| p.is_file())
}

/// The image ready to paint, blurred by about `blur` pixels on a screen
/// 1920 pixels wide. A blurred image is first made smaller: it loses no
/// detail it would show.
pub fn backdrop_image(path: &Path, blur: f32) -> Option<RenderImage> {
    let image = image::load_from_memory(&std::fs::read(path).ok()?).ok()?;
    let largest = if blur > 0.0 { 960 } else { 3840 };
    let image = if image.width().max(image.height()) > largest { image.thumbnail(largest, largest) } else { image };
    let mut pixels = image.to_rgba8();
    if blur > 0.0 {
        let sigma = blur * image.width() as f32 / 1920.0;
        pixels = image::imageops::fast_blur(&pixels, sigma);
    }
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(RenderImage::new(vec![image::Frame::new(pixels)]))
}
