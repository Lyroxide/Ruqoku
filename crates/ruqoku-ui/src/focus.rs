//! Focus mode's presets and backdrop images.

pub(crate) mod frame;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use gpui_kit::{App, Global, ImgResourceLoader, IntoElement, RenderImage};

use ruqoku_core::focus::{BUILT_IN, Backdrop, Fit, FocusPreset, FocusPresets, PAPER, image_path};
use ruqoku_core::images::{self, ImageError, Picture};
use ruqoku_core::theme::{Color, Colors};
use ruqoku_editor::{EditorConfig, backdrop::fitted_photo};

use crate::settings_page::AppFiles;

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

/// A preset as it is worn. Paper is the page of the theme in use, so that
/// focus mode shows the page the writer came from; in the dark it lies on a
/// darker ground. The pond is seen by night in the dark. A copy of either
/// does the same for as long as nobody recoloured it.
pub fn worn(preset: &FocusPreset, cx: &App) -> FocusPreset {
    dressed(preset, cx.global::<EditorConfig>().colors())
}

/// A preset with the colours it is worn in, and every number as it is kept:
/// what its settings show.
pub fn coloured(preset: &FocusPreset, cx: &App) -> FocusPreset {
    in_colour(preset, cx.global::<EditorConfig>().colors())
}

fn alike(a: &FocusPreset, b: &FocusPreset) -> bool {
    let same_backdrop = match (&a.backdrop, &b.backdrop) {
        (Backdrop::Color(a), Backdrop::Color(b)) => a == b,
        (Backdrop::Image { file: a, .. }, Backdrop::Image { file: b, .. }) => a == b,
        _ => false,
    };
    same_backdrop && (a.text, a.paper) == (b.text, b.paper)
}

fn follows(p: &FocusPreset, id: &str) -> bool {
    !p.recoloured && BUILT_IN.iter().any(|b| b.id == id && alike(b, p))
}

fn dressed(preset: &FocusPreset, c: &Colors) -> FocusPreset {
    let mut p = preset.clone();
    if follows(preset, PAPER) {
        on_the_page(&mut p, c);
    } else if c.dark && follows(preset, POND) {
        (p.text, p.paper) = (c.ink.to_hex(), c.page.to_hex());
        turn_down(&mut p);
    }
    p
}

fn in_colour(preset: &FocusPreset, c: &Colors) -> FocusPreset {
    let seen = dressed(preset, c);
    let backdrop = match seen.backdrop {
        Backdrop::Color(_) => seen.backdrop,
        Backdrop::Image { .. } => preset.backdrop.clone(),
    };
    FocusPreset { text: seen.text, paper: seen.paper, backdrop, ..preset.clone() }
}

fn turn_down(p: &mut FocusPreset) {
    if let Backdrop::Image { dim, .. } = &mut p.backdrop {
        *dim = 1.0 - (1.0 - *dim) * 0.5;
    }
    if BUILT_IN.iter().any(|b| b.id == POND && b.paper_opacity == p.paper_opacity) {
        p.paper_opacity = 90;
    }
}

fn on_the_page(p: &mut FocusPreset, c: &Colors) {
    let ground = if c.dark { Color::BLACK.mixed(0.38, c.page) } else { c.page };
    (p.text, p.paper) = (c.ink.to_hex(), c.page.to_hex());
    p.backdrop = Backdrop::Color(ground.to_hex());
}

pub(crate) fn change(p: &mut FocusPreset, c: &Colors, f: impl FnOnce(&mut FocusPreset)) {
    let kept = p.clone();
    let seen = in_colour(&kept, c);
    *p = seen.clone();
    f(p);
    if alike(p, &seen) {
        (p.text, p.paper) = (kept.text, kept.paper);
        if let Backdrop::Color(_) = kept.backdrop {
            p.backdrop = kept.backdrop;
        }
        return;
    }
    let paper = &BUILT_IN[0];
    if alike(p, &dressed(paper, c)) {
        (p.text, p.paper, p.backdrop) = (paper.text, paper.paper, paper.backdrop.clone());
        p.recoloured = false;
        return;
    }
    p.recoloured = true;
    if c.dark && follows(&kept, POND) {
        turn_down(p);
    }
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
    let bytes = ruqoku_core::fsx::read_capped(path, images::MAX_FILE_BYTES).ok()?;
    let picture = images::decode(&bytes, images::DISPLAY_PIXELS).ok()?;
    render_backdrop(picture, blur).ok()
}

pub(crate) fn render_backdrop(p: Picture, blur: f32) -> Result<RenderImage, ImageError> {
    let pixels = image::RgbaImage::from_raw(p.width, p.height, p.rgba).ok_or(ImageError::Damaged)?;
    let image = image::DynamicImage::ImageRgba8(pixels);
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
    Ok(RenderImage::new(vec![image::Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::i18n::Lang;
    use ruqoku_core::theme::{BuiltIn, Theme};
    use ruqoku_editor::Look;

    fn side(dark: bool) -> Colors {
        Colors::new(&Theme::BuiltIn(BuiltIn::Kon), dark, false, None)
    }

    fn drawn(p: &FocusPreset) -> (u32, u32, u8, Backdrop) {
        (p.text, p.paper, p.paper_opacity, p.backdrop.clone())
    }

    fn dim(p: &FocusPreset) -> f32 {
        match p.backdrop {
            Backdrop::Image { dim, .. } => dim,
            Backdrop::Color(_) => panic!("a picture"),
        }
    }

    #[test]
    fn paper_is_the_page_of_the_theme_and_lies_on_a_darker_ground_in_the_dark() {
        let theme = Theme::BuiltIn(BuiltIn::Eink);
        let worn = |dark: bool| {
            let colors = Colors::new(&theme, dark, false, None);
            let p = dressed(FocusPresets::default().resolve(PAPER), &colors);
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
    fn focus_backdrops_honour_the_orientation_of_a_photo() {
        use image::ImageEncoder;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portrait.jpg");
        let mut bytes = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut bytes);
        let rotate = vec![b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 1, 1, 18, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0];
        encoder.set_exif_metadata(rotate).unwrap();
        encoder.write_image(&[0; 16 * 8 * 3], 16, 8, image::ExtendedColorType::Rgb8).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let size = backdrop_image(&path, 0.0).unwrap().size(0);
        assert_eq!((u32::from(size.width), u32::from(size.height)), (8, 16));
    }

    #[test]
    fn the_pond_is_darker_by_night_under_the_page_of_the_theme() {
        let by_day = FocusPresets::default().resolve(POND).clone();
        assert_eq!(dressed(&by_day, &side(false)), by_day);
        let by_night = dressed(&by_day, &side(true));
        assert_eq!((by_night.text, by_night.paper), (side(true).ink.to_hex(), side(true).page.to_hex()));
        assert_eq!((dim(&by_night), by_night.paper_opacity), (0.5, 90));
    }

    #[test]
    fn a_copy_goes_with_the_theme_until_it_is_recoloured() {
        let mut all = FocusPresets::default();
        let copies = [PAPER, POND].map(|id| (id, all.duplicate(id, Lang::Ja).unwrap()));
        for (id, copy) in copies {
            for dark in [false, true] {
                let seen = |p: &FocusPreset| drawn(&dressed(p, &side(dark)));
                assert_eq!(seen(all.resolve(&copy)), seen(all.resolve(id)), "{id} dark={dark}");
            }
            let mut p = all.resolve(&copy).clone();
            change(&mut p, &side(true), |p| p.paper_width = 30);
            assert_eq!(p, FocusPreset { paper_width: 30, ..all.resolve(&copy).clone() });

            change(&mut p, &side(true), |p| p.text = 0xAABBCC);
            let night = dressed(all.resolve(id), &side(true));
            assert_eq!(drawn(&p), (0xAABBCC, night.paper, night.paper_opacity, night.backdrop), "nothing else jumps");
            assert_eq!(dressed(&p, &side(false)), p, "its colours are the writer's now");
        }
        assert_eq!(dressed(all.resolve("night"), &side(false)), *all.resolve("night"), "Night is always dark");
    }

    #[test]
    fn a_recoloured_copy_can_be_as_cream_as_paper_was_and_goes_back_to_the_theme() {
        let mut all = FocusPresets::default();
        let copy = all.duplicate(PAPER, Lang::Ja).unwrap();
        let mut p = all.resolve(&copy).clone();
        let was = p.clone();
        change(&mut p, &side(true), |p| p.text = was.text);
        change(&mut p, &side(true), |p| p.paper = was.paper);
        change(&mut p, &side(true), |p| p.backdrop = was.backdrop.clone());
        assert_eq!(drawn(&dressed(&p, &side(true))), drawn(&was), "cream in the dark, chosen by hand");

        let reset = dressed(&was, &side(true));
        change(&mut p, &side(true), |p| p.text = reset.text);
        change(&mut p, &side(true), |p| p.paper = reset.paper);
        change(&mut p, &side(true), |p| p.backdrop = reset.backdrop.clone());
        assert_eq!(p, was, "with Paper's colours it is a copy of Paper again");
    }

    #[test]
    fn by_night_a_picture_is_darkened_on_top_of_its_own_setting() {
        let mut all = FocusPresets::default();
        let copy = all.duplicate(POND, Lang::Ja).unwrap();
        let mut p = all.resolve(&copy).clone();
        change(&mut p, &side(true), |p| {
            p.paper_opacity = 60;
            if let Backdrop::Image { dim, .. } = &mut p.backdrop {
                *dim += 0.2;
            }
        });
        assert_eq!((dim(&p), p.paper_opacity, p.recoloured), (0.2, 60, false));
        let night = dressed(&p, &side(true));
        assert!((dim(&night) - 0.6).abs() < 1e-6 && night.paper_opacity == 60);
        change(&mut p, &side(true), |p| p.backdrop = Backdrop::with_image(Some(&p.backdrop), "lake.jpg".into()));
        assert!((dim(&p) - 0.6).abs() < 1e-6 && p.recoloured);
        assert_eq!(p.paper, night.paper);
    }
}
