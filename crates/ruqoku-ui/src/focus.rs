//! Focus mode's presets and backdrop images.

pub(crate) mod frame;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use gpui_kit::{App, Global, ImgResourceLoader, IntoElement, RenderImage};

use ruqoku_core::focus::{Backdrop, Fit, FocusPreset, FocusPresets, PAPER, image_path};
use ruqoku_core::theme::{Color, Colors};
use ruqoku_editor::{EditorConfig, backdrop::fitted_photo};

use crate::settings_page::AppFiles;

/// The id of the built-in preset with the picture of Mishima Pond.
const POND: &str = "mishima-pond";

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

/// A preset as it is worn. The built-in Paper is the page of the theme in
/// use, so that focus mode shows the page the writer came from; in the dark
/// it lies on a darker ground. The pond is seen by night in the dark.
pub fn worn(preset: &FocusPreset, cx: &App) -> FocusPreset {
    let mut p = preset.clone();
    let colors = cx.global::<EditorConfig>().colors();
    match p.id.as_str() {
        PAPER => on_the_page(&mut p, colors),
        POND if colors.dark => by_night(&mut p, colors),
        _ => {}
    }
    p
}

/// The light on the picture is turned down, and the theme's page lies on it.
fn by_night(p: &mut FocusPreset, c: &Colors) {
    if let Backdrop::Image { dim, .. } = &mut p.backdrop {
        *dim = 0.5;
    }
    (p.text, p.paper, p.paper_opacity) = (c.ink.to_hex(), c.page.to_hex(), 90);
}

fn on_the_page(p: &mut FocusPreset, c: &Colors) {
    let ground = if c.dark { Color::BLACK.mixed(0.38, c.page) } else { c.page };
    (p.text, p.paper) = (c.ink.to_hex(), c.page.to_hex());
    p.backdrop = Backdrop::Color(ground.to_hex());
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

/// Personal pictures take precedence over the collection and bundled backdrops.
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

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::theme::{BuiltIn, Theme};
    use ruqoku_editor::Look;

    #[test]
    fn paper_is_the_page_of_the_theme_and_lies_on_a_darker_ground_in_the_dark() {
        let theme = Theme::BuiltIn(BuiltIn::Eink);
        let worn = |dark: bool| {
            let colors = Colors::new(&theme, dark, false, None);
            let mut p = FocusPresets::default().resolve(PAPER).clone();
            on_the_page(&mut p, &colors);
            assert_eq!((p.text, p.paper), (colors.ink.to_hex(), colors.page.to_hex()));
            p
        };
        assert!(!Look::from(&worn(false)).sheet, "one page from edge to edge");
        let dark = worn(true);
        assert!(Look::from(&dark).sheet, "a sheet on its ground");
        let Backdrop::Color(ground) = dark.backdrop else { panic!("a plain ground") };
        assert!(ground & 0xFF < dark.paper & 0xFF);
    }

    #[test]
    fn the_pond_is_darker_by_night_under_the_page_of_the_theme() {
        let colors = Colors::new(&Theme::BuiltIn(BuiltIn::Eink), true, false, None);
        let mut p = FocusPresets::default().resolve(POND).clone();
        let by_day = p.clone();
        by_night(&mut p, &colors);
        assert_eq!((p.text, p.paper), (colors.ink.to_hex(), colors.page.to_hex()));
        let dim = |p: &FocusPreset| match p.backdrop {
            Backdrop::Image { dim, .. } => dim,
            Backdrop::Color(_) => panic!("the pond is a picture"),
        };
        assert!(dim(&p) > dim(&by_day));
    }
}
