//! The interface's one scale of text, icon and control sizes. The
//! chrome takes every size from here, so a label reads the same wherever it
//! sits, and nothing is smaller than [`SMALL`]. A test in `ruqoku-ui` reads
//! the sources and fails on a size set any other way. The editor's text has
//! its own sizes, as do pictures of a page, such as a preset's
//! thumbnail.

use gpui_kit::{Pixels, Styled, px};

/// The floor: a count beside a name, a key cap, a day in a calendar.
pub const COUNT: Pixels = px(13.0);

/// Labels and small print: a field's name, a hint, a status.
pub const SMALL: Pixels = px(14.0);

/// What is pressed or typed in: a button, a tab, a menu, a field.
pub const BODY: Pixels = px(15.0);

/// What is read down a column: the tree, a list, a section's heading, and
/// the text of the settings and the guide.
pub const LIST: Pixels = px(16.0);

/// The name of the open document, in the serif.
pub const TITLE: Pixels = px(17.0);

/// The heading of a side panel, in the serif's bold.
pub const PANEL: Pixels = px(19.0);

/// The heading of a dialog, a card or a page, in the serif's bold.
pub const HEADING: Pixels = px(20.0);

/// The title of a guide article, above its section headings.
pub const ARTICLE_TITLE: Pixels = px(26.0);

/// A key cap's name.
pub const KEY: Pixels = COUNT;

/// The height of every control, in a bar, a row or a form: a button, a
/// field, a dropdown, a segmented control's track. Even, so it centres on a
/// whole pixel.
pub const CONTROL: Pixels = px(32.0);

/// The height of a segment inside its track, which pads it by 2 px.
pub const SEGMENT: Pixels = px(28.0);

/// A control inside a row of a list or a field, where a whole one would
/// push the lines apart.
pub const MINI: Pixels = px(24.0);

/// An icon beside a word or alone in a control.
pub const ICON: Pixels = px(18.0);

pub trait TypeScale: Styled + Sized {
    fn ui_count(self) -> Self {
        self.text_size(COUNT)
    }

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

    fn ui_list(self) -> Self {
        self.text_size(LIST)
    }

    fn ui_panel(self) -> Self {
        self.text_size(PANEL)
    }
}

impl<E: Styled> TypeScale for E {}
