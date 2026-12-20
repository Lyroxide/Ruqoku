//! Resolve the project's ordinary editor appearance once for all its panes.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Context, RenderImage};
use ruqoku_core::focus::Backdrop;
use ruqoku_core::images::{self, ImageError, Picture};
use ruqoku_core::project::{AssetName, EditorAppearance, ImageSource, NewImage};
use ruqoku_editor::EditorPaper;

use super::ProjectModel;

pub(super) fn new(cx: &mut Context<EditorPaper>) -> EditorPaper {
    cx.on_release(clear_image).detach();
    EditorPaper::default()
}

fn clear_image(paper: &mut EditorPaper, cx: &mut App) {
    if let Some(old) = paper.image.take() {
        cx.drop_image(old, None);
    }
    paper.error = None;
}

fn photo(appearance: &EditorAppearance) -> Option<(&str, f32)> {
    match &appearance.backdrop {
        Some(Backdrop::Image { file, blur, .. }) => Some((file, *blur)),
        _ => None,
    }
}

fn render_photo(source: ImageSource, decoded: Option<Picture>, blur: f32) -> Result<RenderImage, ImageError> {
    let p = match decoded {
        Some(p) => p,
        None => images::decode(&source.read()?, images::DISPLAY_PIXELS)?,
    };
    let pixels = image::RgbaImage::from_raw(p.width, p.height, p.rgba).ok_or(ImageError::Damaged)?;
    Ok(crate::focus::render_backdrop(pixels.into(), blur))
}

impl ProjectModel {
    /// Paper changes don't affect the text, targets or collection results.
    pub(crate) fn update_paper(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut EditorAppearance)) {
        self.project.update_manifest(|m| edit(&mut m.editor));
        self.sync_paper(cx);
        cx.notify();
    }

    pub(crate) fn set_paper_photo(
        &mut self,
        image: NewImage,
        decoded: Picture,
        cx: &mut Context<Self>,
    ) -> Result<(), ImageError> {
        let name = self.project.store_memo_image(image)?;
        self.project.update_manifest(|m| {
            let old = m.editor.backdrop.as_ref();
            m.editor.backdrop = Some(Backdrop::with_image(old, name.as_str().to_owned()));
        });
        self.sync_paper_with(Some(decoded), cx);
        cx.notify();
        Ok(())
    }

    pub(super) fn sync_paper(&mut self, cx: &mut Context<Self>) {
        self.sync_paper_with(None, cx);
    }

    fn sync_paper_with(&mut self, decoded: Option<Picture>, cx: &mut Context<Self>) {
        let appearance = &self.project.manifest().editor;
        let previous = self.paper.read(cx);
        if previous.appearance == *appearance && previous.error.is_none() {
            return;
        }
        let old = photo(&previous.appearance);
        let new = photo(appearance);
        let reload = old != new || previous.error.is_some();
        let changing_blur = new.is_some() && old.map(|p| p.0) == new.map(|p| p.0) && previous.image.is_some();
        self.paper.update(cx, |paper, cx| {
            paper.appearance = appearance.clone();
            if reload && !changing_blur {
                clear_image(paper, cx);
            }
            cx.notify();
        });
        if !reload {
            return;
        }
        self.backdrop_load = None;
        let Some((file, blur)) = new else { return };
        let Some(name) = AssetName::parse(file) else { return };
        let source = self.project.memo_image(&name);
        let paper = self.paper.downgrade();
        self.backdrop_load = Some(cx.spawn(async move |_, cx| {
            // Rapid steps on the blur control need just the last decode.
            if changing_blur {
                cx.background_executor().timer(Duration::from_millis(120)).await;
            }
            let result = cx.background_executor().spawn(async move { render_photo(source, decoded, blur) }).await;
            let _ = paper.update(cx, |paper, cx| {
                if photo(&paper.appearance) != Some((name.as_str(), blur)) {
                    return;
                }
                clear_image(paper, cx);
                match result {
                    Ok(image) => paper.image = Some(Arc::new(image)),
                    Err(e) => paper.error = Some(e),
                }
                cx.notify();
            });
        }));
    }
}
