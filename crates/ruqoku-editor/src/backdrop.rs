//! The ordinary editor and Focus Mode use the same crop and tile geometry.
//! Each pane paints into its own viewport, even in a split or a preview.

use std::sync::Arc;

use gpui_kit::{
    App, Bounds, DevicePixels, Div, IntoElement, ObjectFit, Pixels, RenderImage, Size, Window, canvas, div, hsla,
    point, prelude::*, px, rgb, size,
};
use ruqoku_core::focus::{Backdrop, Fit};
use ruqoku_core::images::ImageError;
use ruqoku_core::project::EditorAppearance;

/// One decoded picture shared by all the regular editors of a project.
#[derive(Default)]
pub struct EditorPaper {
    pub appearance: EditorAppearance,
    pub image: Option<Arc<RenderImage>>,
    pub error: Option<ImageError>,
}

impl EditorPaper {
    /// Until a photo loads, keep the normal opaque palette.
    pub(crate) fn visible_backdrop(&self) -> Option<&Backdrop> {
        self.appearance.backdrop.as_ref().filter(|b| matches!(b, Backdrop::Color(_)) || self.image.is_some())
    }
}

pub fn layer(
    backdrop: &Backdrop,
    load: impl FnOnce(&mut Window, &mut App) -> Option<Arc<RenderImage>> + 'static,
) -> Div {
    let layer = div().absolute().inset_0().overflow_hidden();
    match backdrop {
        Backdrop::Color(c) => layer.bg(rgb(*c)),
        Backdrop::Image { fit, position, dim, .. } => layer
            .child(fitted_photo(*fit, *position, load))
            .when(*dim > 0.0, |d| d.child(div().absolute().inset_0().bg(hsla(0.0, 0.0, 0.0, *dim)))),
    }
}

/// Preserve the chosen part of the scene as the window changes shape.
/// An axis with nothing to crop stays flush with the window.
fn photo_bounds(view: Bounds<Pixels>, image: Size<DevicePixels>, fit: Fit, [x, y]: [u8; 2]) -> Bounds<Pixels> {
    if fit == Fit::Contain {
        return ObjectFit::Contain.get_bounds(view, image);
    }
    let mut photo = ObjectFit::Cover.get_bounds(view, image);
    photo.origin.x = view.left() + (view.size.width - photo.size.width) * (f32::from(x) / 100.0);
    photo.origin.y = view.top() + (view.size.height - photo.size.height) * (f32::from(y) / 100.0);
    photo
}

pub fn fitted_photo(
    fit: Fit,
    position: [u8; 2],
    load: impl FnOnce(&mut Window, &mut App) -> Option<Arc<RenderImage>> + 'static,
) -> impl IntoElement {
    canvas(
        move |_, window, cx| load(window, cx),
        move |view, image, window, _| {
            let Some(image) = image else { return };
            let paint = |bounds, window: &mut Window| {
                if let Err(e) = window.paint_image(view, bounds, Default::default(), image.clone(), 0, false) {
                    tracing::warn!(error = %e, "could not paint the backdrop");
                }
            };
            if fit != Fit::Tile {
                paint(photo_bounds(view, image.size(0), fit, position), window);
                return;
            }
            let s = image.size(0);
            let k = window.scale_factor();
            let (mut w, mut h) = ((s.width.0 as f32 / k).max(1.0), (s.height.0 as f32 / k).max(1.0));
            let (vw, vh) = (view.size.width.as_f32(), view.size.height.as_f32());
            // Bound even a one-pixel pattern to a few hundred draws.
            while (vw / w).ceil() * (vh / h).ceil() > 400.0 {
                (w, h) = (w * 2.0, h * 2.0);
            }
            for y in 0..(vh / h).ceil() as usize {
                for x in 0..(vw / w).ceil() as usize {
                    let tile = point(view.left() + px(x as f32 * w), view.top() + px(y as f32 * h));
                    paint(Bounds::new(tile, size(px(w), px(h))), window);
                }
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_horizon_and_a_right_hand_subject_survive_different_screens() {
        let landscape = size(DevicePixels(3000), DevicePixels(2000));
        let wide = Bounds::new(point(px(20.), px(40.)), size(px(3600.), px(1200.)));
        let photo = photo_bounds(wide, landscape, Fit::Cover, [90, 100]);
        assert_eq!((photo.left(), photo.right(), photo.bottom()), (wide.left(), wide.right(), wide.bottom()));
        assert_eq!(photo.size.height, px(2400.));
        let tall = Bounds::new(wide.origin, size(px(900.), px(1600.)));
        let photo = photo_bounds(tall, landscape, Fit::Cover, [100, 90]);
        assert_eq!((photo.top(), photo.bottom(), photo.right()), (tall.top(), tall.bottom(), tall.right()));
        assert_eq!(photo_bounds(tall, landscape, Fit::Cover, [50, 50]), ObjectFit::Cover.get_bounds(tall, landscape));
        assert_eq!(
            photo_bounds(wide, landscape, Fit::Contain, [90, 100]),
            ObjectFit::Contain.get_bounds(wide, landscape)
        );
    }
}
