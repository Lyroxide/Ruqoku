//! Settings › Appearance: which theme is worn, light and dark, and making one.

use gpui_kit::{AnyElement, App, IntoElement, ParentElement, Styled, div};

/// The themes as a row of volumes, the worn one marked, for a click to
/// change. The band's key shows it too.
pub(crate) fn shelf(_cx: &mut App) -> AnyElement {
    div().flex().children(None::<AnyElement>).into_any_element()
}

/// Light, dark or the system's choice.
pub(crate) fn brightness(_cx: &mut App) -> AnyElement {
    div().flex().children(None::<AnyElement>).into_any_element()
}
