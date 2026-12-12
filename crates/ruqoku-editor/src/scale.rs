//! The interface's one scale of text, icon and control sizes (§4.11). The
//! chrome takes every size from here, so a label reads the same wherever it
//! sits, and nothing is smaller than [`SMALL`]. A test in `ruqoku-ui` reads
//! the sources and fails on a size set any other way. The editor's text has
//! its own sizes (§5.13), as do pictures of a page, such as a preset's
//! thumbnail.

use gpui_kit::{Pixels, Styled, px};

/// The floor: secondary text, such as a hint, a count or the status bar.
pub const SMALL: Pixels = px(13.0);

/// The interface's text: controls, tabs, the tree, lists, menus and fields.
pub const BODY: Pixels = px(14.0);

/// What a pane, a card or a sheet shows, in bold over what it holds.
pub const TITLE: Pixels = px(16.0);

/// A dialog's or a page's heading.
pub const HEADING: Pixels = px(18.0);

/// The height of every control, in a bar, a row or a form: a button, a
/// field, a dropdown, a segmented control's track. A small button's and a
/// small field's own height, so the controls set beside them match. Even,
/// so it centres on a whole pixel in the bands, whose space inside their
/// hairline is even.
pub const CONTROL: Pixels = px(24.0);

/// The height of a segment inside its track, which pads it by 2 px.
pub const SEGMENT: Pixels = px(20.0);

pub trait TypeScale: Styled + Sized {
    fn ui_small(self) -> Self {
        self.text_size(SMALL)
    }

    fn ui_body(self) -> Self {
        self.text_size(BODY)
    }

    fn ui_title(self) -> Self {
        self.text_size(TITLE)
    }

    fn ui_heading(self) -> Self {
        self.text_size(HEADING)
    }
}

impl<E: Styled> TypeScale for E {}
