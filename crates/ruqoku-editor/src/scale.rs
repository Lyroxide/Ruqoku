//! The interface's one scale of text, icon and control sizes. The
//! chrome takes every size from here, so a label reads the same wherever it
//! sits, and nothing is smaller than [`SMALL`]. A test in `ruqoku-ui` reads
//! the sources and fails on a size set any other way. The editor's text has
//! its own sizes, as do pictures of a page, such as a preset's
//! thumbnail.

use gpui_kit::{Pixels, Styled, px};

/// The floor: secondary text, such as a hint, a count or the status bar.
pub const SMALL: Pixels = px(13.0);

/// The interface's text: controls, tabs, the tree, lists, menus and fields.
pub const BODY: Pixels = px(14.0);

/// A key cap's name. At it, hinting draws Adwaita Sans's capitals,
/// arrows and `>` an odd number of pixels tall, as the space inside a cap
/// is, so each centres exactly; its capitals stand as tall as the body's.
pub const KEY: Pixels = px(15.0);

/// What a pane, a card or a sheet shows, in bold over what it holds.
pub const TITLE: Pixels = px(16.0);

/// A dialog's or a page's heading.
pub const HEADING: Pixels = px(18.0);

/// The title of a guide article, above its section headings.
pub const ARTICLE_TITLE: Pixels = px(24.0);

/// The height of every control, in a bar, a row or a form: a button, a
/// field, a dropdown, a segmented control's track. A small button's and a
/// small field's own height, so the controls set beside them match. Even,
/// so it centres on a whole pixel in the bands, whose space inside their
/// hairline is even.
pub const CONTROL: Pixels = px(24.0);

/// The height of a segment inside its track, which pads it by 2 px.
pub const SEGMENT: Pixels = px(20.0);

/// The settings page's text: a setting's name, and the text of the fields,
/// buttons and segments beside it, a step over the chrome's, as a page
/// read at leisure rather than a bar glanced at.
pub const PAGE: Pixels = px(16.0);

/// The height of a button, a switch's row, a stepper's or a segmented
/// control's track on the settings page.
pub const PAGE_CONTROL: Pixels = px(32.0);

/// The height of a segment inside a [`PAGE_CONTROL`] track, which pads it
/// by 2 px.
pub const PAGE_SEGMENT: Pixels = px(28.0);

/// The height of a text field on the settings page.
pub const PAGE_FIELD: Pixels = px(36.0);

/// The height of the settings page's search field, and of the Back button
/// beside it.
pub const PAGE_SEARCH: Pixels = px(40.0);

pub trait TypeScale: Styled + Sized {
    fn ui_small(self) -> Self {
        self.text_size(SMALL)
    }

    fn ui_body(self) -> Self {
        self.text_size(BODY)
    }

    fn ui_key(self) -> Self {
        self.text_size(KEY)
    }

    fn ui_title(self) -> Self {
        self.text_size(TITLE)
    }

    fn ui_heading(self) -> Self {
        self.text_size(HEADING)
    }

    fn ui_page(self) -> Self {
        self.text_size(PAGE)
    }
}

impl<E: Styled> TypeScale for E {}
