//! Focus mode's presets and backdrop images.

pub(crate) mod frame;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use gpui_kit::{App, Global, ImgResourceLoader, IntoElement, RenderImage};

use ruqoku_core::focus::{Fit, FocusPreset, FocusPresets, image_path};
use ruqoku_editor::{EditorConfig, backdrop::fitted_photo};

use crate::settings_page::AppFiles;

/// The presets, and the folder they are kept in with their images.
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
        let (presets, problem) = FocusPresets::load_dir(&dir);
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

/// The default preset, or Paper when it is gone.
pub fn preset(cx: &App) -> &FocusPreset {
    presets(cx).resolve(&cx.global::<EditorConfig>().settings().focus_preset)
}

/// Changes the user's presets. A change applies at once, is written to
/// `presets.toml` through the application files' queue, and once written
/// takes with it the images no preset shows any more; while the file
/// could not be read, it applies until Ruqoku quits and nothing is written
/// or removed.
pub fn update_presets<R>(cx: &mut App, f: impl FnOnce(&mut FocusPresets) -> R) -> R {
    let state = cx.global_mut::<Presets>();
    let before = state.presets.clone();
    let r = f(&mut state.presets);
    if state.presets == before {
        return r;
    }
    if state.unreadable.is_none() {
        match state.presets.save(&before, &state.path(), &state.dir) {
            Ok(op) => cx.global::<AppFiles>().queue.run_op(op),
            Err(e) => tracing::error!(error = %e, "could not save the focus-mode presets"),
        }
    }
    cx.refresh_windows();
    r
}

/// The folder backdrop images are copied into.
pub fn images_dir(cx: &App) -> Option<PathBuf> {
    cx.try_global::<Presets>().map(|p| p.dir.clone())
}

/// Personal pictures take precedence over the collection and any legacy
/// backdrop shipped with Ruqoku.
pub fn backdrop_file(dir: Option<&Path>, file: &str) -> Option<PathBuf> {
    let find = |d: &Path| image_path(d, file).filter(|p| p.is_file());
    dir.and_then(|d| find(d).or_else(|| find(&d.join("collection"))))
        .or_else(|| find(&ruqoku_text::fonts::assets_dir()?.join("focus")))
}

/// The gallery can show a whole collection at once. Prefer the small
/// companion image beside a backdrop to decoding every full-size photo.
pub fn preview_file(dir: Option<&Path>, file: &str) -> Option<PathBuf> {
    let path = backdrop_file(dir, file)?;
    Some(small_preview(&path).unwrap_or(path))
}

pub(crate) fn small_preview(path: &Path) -> Option<PathBuf> {
    let preview = path.parent()?.join("previews").join(path.file_name()?);
    preview.is_file().then_some(preview)
}

pub(crate) fn preview(path: PathBuf, fit: Fit, position: [u8; 2]) -> impl IntoElement {
    let fit = if fit == Fit::Tile { Fit::Cover } else { fit };
    fitted_photo(fit, position, move |window, cx| window.use_asset::<ImgResourceLoader>(&path.into(), cx)?.ok())
}

/// The image ready to paint, blurred by about `blur` pixels on a screen
/// 1920 pixels wide. A blurred image is first made smaller: it loses no
/// detail it would show.
pub fn backdrop_image(path: &Path, blur: f32) -> Option<RenderImage> {
    let image = image::load_from_memory(&std::fs::read(path).ok()?).ok()?;
    Some(render_backdrop(image, blur))
}

pub(crate) fn render_backdrop(image: image::DynamicImage, blur: f32) -> RenderImage {
    let largest = if blur > 0.0 { 960 } else { 3840 };
    let image = if image.width().max(image.height()) > largest { image.thumbnail(largest, largest) } else { image };
    let mut pixels = image.into_rgba8();
    if blur > 0.0 {
        let sigma = blur * pixels.width() as f32 / 1920.0;
        pixels = image::imageops::fast_blur(&pixels, sigma);
    }
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    RenderImage::new(vec![image::Frame::new(pixels)])
}
