//! Focus mode's presets and backdrop images (§11, FM-4, FM-7).

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use gpui_kit::{App, Global, RenderImage};

use ruqoku_core::focus::{FocusPreset, FocusPresets, image_path, remove_images};
use ruqoku_core::save_queue::Folder;
use ruqoku_editor::EditorConfig;

use crate::settings_page::AppFiles;

/// The presets, and the folder they are kept in with their images (FM-7).
pub struct Presets {
    presets: FocusPresets,
    dir: PathBuf,
    /// Why `presets.toml` could not be read. While it could not, nothing
    /// writes it, so the presets it holds are not lost.
    unreadable: Option<String>,
}

impl Global for Presets {}

impl Presets {
    /// Reads `presets.toml` in `dir`, the configuration folder's `focus`.
    pub fn load(dir: PathBuf) -> Presets {
        let (presets, problem) = FocusPresets::load_from(&dir.join("presets.toml"));
        if let Some(e) = &problem {
            tracing::warn!(error = %e, "focus-mode presets could not all be read");
        }
        Presets { presets, dir, unreadable: problem.map(|e| e.to_string().trim_end().to_string()) }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("presets.toml")
    }

    pub fn unreadable(&self) -> Option<&str> {
        self.unreadable.as_deref()
    }
}

pub fn presets(cx: &App) -> &FocusPresets {
    static BUILT_IN: LazyLock<FocusPresets> = LazyLock::new(FocusPresets::default);
    cx.try_global::<Presets>().map_or(&BUILT_IN, |p| &p.presets)
}

/// The default preset (§15), or Paper when it is gone (FM-5).
pub fn preset(cx: &App) -> &FocusPreset {
    presets(cx).resolve(&cx.global::<EditorConfig>().settings().focus_preset)
}

/// Changes the user's presets. A change applies at once, is written to
/// `presets.toml` through the application files' queue, and takes with it
/// the images no preset shows any more (FM-7); while the file could not be
/// read, it applies until Ruqoku quits and nothing is written or removed.
pub fn update_presets<R>(cx: &mut App, f: impl FnOnce(&mut FocusPresets) -> R) -> R {
    let state = cx.global_mut::<Presets>();
    let before = state.presets.clone();
    let r = f(&mut state.presets);
    if state.presets == before {
        return r;
    }
    if state.unreadable.is_none() {
        let unused = state.presets.unused_images(&before);
        let (path, dir) = (state.path(), state.dir.clone());
        match state.presets.to_toml() {
            Ok(s) => cx.global::<AppFiles>().queue.write_now(&path, Folder::Create, s.into_bytes()),
            Err(e) => tracing::error!(error = %e, "could not save the focus-mode presets"),
        }
        if !unused.is_empty() {
            cx.background_executor().spawn(async move { remove_images(&dir, &unused) }).detach();
        }
    }
    cx.refresh_windows();
    r
}

/// The folder backdrop images are copied into (FM-7).
pub fn images_dir(cx: &App) -> Option<PathBuf> {
    cx.try_global::<Presets>().map(|p| p.dir.clone())
}

/// A backdrop image: one copied into `dir`, the [`images_dir`], or one that
/// comes with Ruqoku.
pub fn backdrop_file(dir: Option<&Path>, file: &str) -> Option<PathBuf> {
    let own = dir.and_then(|d| image_path(d, file)).filter(|p| p.is_file());
    own.or_else(|| {
        let shipped = ruqoku_text::fonts::assets_dir()?.join("focus");
        image_path(&shipped, file).filter(|p| p.is_file())
    })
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
