//! The bundled faces the interface is set in. Each has one job, and weight is
//! only ever Noto Serif JP's at 18 px or more: bold thickens the strokes of
//! small kanji until they close up.

use gpui_kit::{App, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Styled};
use ruqoku_core::font::FamilyId;
use ruqoku_core::settings::InterfaceFont;
use ruqoku_text::FaceId;
use ruqoku_text::fonts::LATIN_FAMILY;

use crate::config::EditorConfig;

/// The bundled family whose Latin the gothics take.
const LATIN_FROM: &str = "noto-sans-jp";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Typeface {
    /// Everything that is read at a glance: buttons, lists, labels, menus. The
    /// writer picks which gothic it is.
    #[default]
    Gothic,
    /// Large figures, such as the count on the band.
    Figures,
    /// A name that stands on its own: the open document, the book.
    Serif,
    /// A heading, at 18 px or more.
    SerifBold,
    /// The text of a book, away from the page it is written on.
    Mincho,
    /// What the writer noted by hand: synopses, notes and memos.
    Pencil,
}

impl Typeface {
    pub const ALL: [Typeface; 6] = [
        Typeface::Gothic,
        Typeface::Figures,
        Typeface::Serif,
        Typeface::SerifBold,
        Typeface::Mincho,
        Typeface::Pencil,
    ];

    /// The bundled family's id and the weight taken from it.
    pub fn bundled(self, cx: &App) -> (&'static str, u16) {
        match self {
            Typeface::Gothic => match cx.global::<EditorConfig>().settings().interface_font {
                InterfaceFont::BizUdGothic => ("biz-udgothic", 400),
                InterfaceFont::NotoSansJp => ("noto-sans-jp", 400),
            },
            Typeface::Figures => ("noto-sans-jp", 700),
            Typeface::Serif => ("noto-serif-jp", 400),
            Typeface::SerifBold => ("noto-serif-jp", 700),
            Typeface::Mincho => ("zen-old-mincho", 400),
            Typeface::Pencil => ("klee-one", 400),
        }
    }

    /// The family's own name, which the framework knows the interface's copy
    /// of the face by.
    pub fn family(self, cx: &App) -> &'static str {
        let (id, _) = self.bundled(cx);
        ruqoku_text::fonts::BUNDLED.iter().find(|f| f.id == id).map_or("Noto Sans JP", |f| f.name)
    }

    pub fn weight(self, cx: &App) -> FontWeight {
        FontWeight(f32::from(self.bundled(cx).1))
    }

    /// For text the framework sets. A gothic takes its Latin letters from a
    /// face that holds only those, since BIZ UDGothic's are all one width. What
    /// none of the bundled faces has comes from the system's own interface font.
    pub fn font(self, cx: &App) -> Font {
        let own = self.family(cx);
        let family = if self == Typeface::Gothic { LATIN_FAMILY } else { own };
        let mut fallbacks = vec![own.to_string()];
        if self != Typeface::Gothic {
            fallbacks.push(Typeface::Gothic.family(cx).to_string());
        }
        fallbacks.extend(cx.try_global::<gpui_kit::component::Theme>().map(|theme| theme.font_family.to_string()));
        Font {
            family: family.into(),
            features: FontFeatures::default(),
            fallbacks: Some(FontFallbacks::from_fonts(fallbacks)),
            weight: self.weight(cx),
            style: FontStyle::Normal,
        }
    }

    /// For text set by the app itself: the face, and what stands in for the
    /// characters it lacks.
    pub fn chain(self, cx: &App) -> Vec<FaceId> {
        let (id, weight) = self.bundled(cx);
        let config = cx.global::<EditorConfig>();
        let mut chain = config.font_chain(&FamilyId::Bundled(id.into()), weight);
        if self == Typeface::Gothic && id != LATIN_FROM {
            chain.splice(0..0, config.engine().fonts.load_ascii(&FamilyId::Bundled(LATIN_FROM.into()), weight));
        }
        chain
    }
}

pub trait Typeset: Styled + Sized {
    fn face(self, face: Typeface, cx: &App) -> Self {
        self.font(face.font(cx))
    }
}

impl<E: Styled> Typeset for E {}
