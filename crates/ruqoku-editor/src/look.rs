//! The focus-mode appearance of an editor.

use gpui_kit::{Hsla, rgb};

use ruqoku_core::focus::{Backdrop, Dimming, FocusPreset, FrameStyle};
use ruqoku_core::font::FamilyId;

/// How much of the ink is left on dimmed text.
const DIMMED: f32 = 0.3;

/// A focus-mode preset as an editor paints it. An editor with a look paints
/// no background of its own: only a column of paper, centred, over whatever
/// lies behind it, with the text on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub ink: Hsla,
    /// Its alpha is the paper's opacity.
    pub paper: Hsla,
    /// `None`: the editor's, as are the two below.
    pub family: Option<FamilyId>,
    pub size: Option<f32>,
    pub line_spacing: Option<f32>,
    /// Characters per line, at most; fewer when the window is narrower.
    pub line_length: u32,
    /// Paper beside the text on either side, in characters.
    pub margin: f32,
    /// Whether the paper is a sheet on its backdrop. Paper over a backdrop
    /// of its own colour is the whole screen instead, with no edges to draw.
    pub sheet: bool,
    /// A framed page's host paints the paper, including the toolbar area.
    pub frame_trim: Option<u32>,
    pub ruled: bool,
    /// Typewriter scrolling, in place of the setting.
    pub typewriter: bool,
    pub dimming: Dimming,
}

impl From<&FocusPreset> for Look {
    fn from(p: &FocusPreset) -> Self {
        let mut paper: Hsla = rgb(p.paper).into();
        paper.a = f32::from(p.paper_opacity) / 100.0;
        Look {
            ink: rgb(p.text).into(),
            paper,
            family: p.font.clone(),
            size: p.size,
            line_spacing: p.line_spacing,
            line_length: u32::from(p.paper_width),
            margin: p.margin,
            sheet: p.paper_opacity < 100 || p.backdrop != Backdrop::Color(p.paper),
            frame_trim: (p.frame != FrameStyle::Plain).then_some(p.trim),
            ruled: p.frame != FrameStyle::Plain && p.ruled,
            typewriter: p.typewriter,
            dimming: p.dimming,
        }
    }
}

impl Look {
    /// Light text, so dark ground: the tints of selections and highlights follow.
    pub(crate) fn is_dark(&self) -> bool {
        self.ink.l > 0.5
    }

    pub(crate) fn secondary(&self) -> Hsla {
        Hsla { a: self.ink.a * 0.6, ..self.ink }
    }

    pub(crate) fn dimmed(&self) -> Hsla {
        Hsla { a: self.ink.a * DIMMED, ..self.ink }
    }
}
