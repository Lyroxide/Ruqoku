use gpui_kit::{
    Font, IntoElement, Pixels, ShapedLine, SharedString, Styled, TextAlign, TextRun, Window, canvas, point, px,
};

use ruqoku_core::i18n::{Lang, format_int};
use ruqoku_core::targets::TargetStatus;
use ruqoku_editor::Typeface;

const LONG: usize = 1_000_000;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Figure {
    digits: String,
    unit: String,
}

impl Figure {
    pub fn share_or_count(written: usize, target: Option<usize>, lang: Lang) -> Figure {
        target.map_or_else(|| Figure::count(written, lang), |target| Figure::share(written, target))
    }

    pub fn share(written: usize, target: usize) -> Figure {
        let percent = TargetStatus::progress(written, target, None).percent();
        Figure { digits: percent.to_string(), unit: "%".into() }
    }

    pub fn count(written: usize, lang: Lang) -> Figure {
        let (digits, unit) = match lang {
            Lang::Ja if written >= LONG => (format_int(written / 10_000), "万".into()),
            Lang::En if written >= LONG => (format!("{}.{}", written / LONG, written % LONG / 100_000), "M".into()),
            Lang::Ja if written < 1000 => (written.to_string(), lang.t("unit.chars_suffix")),
            _ => (format_int(written), String::new()),
        };
        Figure { digits, unit }
    }

    pub fn unknown() -> Figure {
        Figure { digits: "…".into(), unit: String::new() }
    }

    pub fn width(&self, size: Pixels, unit: Pixels) -> Pixels {
        let ems = |c: char| match c {
            '0'..='9' => 0.59,
            ',' | '.' => 0.325,
            _ => 1.0,
        };
        size * self.digits.chars().map(ems).sum::<f32>() + if self.unit.is_empty() { px(0.0) } else { unit }
    }

    pub fn fit(&self, sizes: &[Pixels], unit: Pixels, room: Pixels) -> Pixels {
        let fits = sizes.iter().copied().find(|&size| self.width(size, unit) <= room);
        fits.or(sizes.last().copied()).unwrap_or(unit)
    }

    pub fn draw(self, size: Pixels, unit: Pixels) -> impl IntoElement {
        let kanji = !self.unit.is_ascii();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let digits = shape(self.digits, size, Typeface::Figures.font(cx), window);
                let font = window.text_style().font();
                let after = shape(self.unit, unit, font, window);
                let scale = window.scale_factor();
                let whole = |v: Pixels| px((v.as_f32() * scale).round() / scale);
                let height = bounds.size.height;
                let line = whole(bounds.top() + baseline(&digits, height));
                let face = Typeface::Gothic.bundled(cx).0;
                let raised = if kanji { px(kanji_drop(unit.as_f32() * scale, face) / scale) } else { px(0.0) };
                let left = whole(bounds.center().x - (digits.width + after.width) / 2.0);
                for (text, x, line) in [(&digits, left, line), (&after, left + digits.width, line - raised)] {
                    let origin = point(x, line - baseline(text, height));
                    let _ = text.paint(origin, height, TextAlign::Left, None, window, cx);
                }
            },
        )
        .flex_none()
        .w_full()
        .h(size)
    }
}

fn shape(text: String, size: Pixels, font: Font, window: &Window) -> ShapedLine {
    let color = window.text_style().color;
    let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(SharedString::from(text), size, &[run], None)
}

struct KanjiDrop {
    ratio: f32,
    whole: fn(f32) -> f32,
}

const NOTO_SANS_JP: KanjiDrop = KanjiDrop { ratio: 0.08, whole: f32::ceil };
const OTHER_FACES: KanjiDrop = KanjiDrop { ratio: 0.085, whole: f32::round };

fn kanji_drop(size: f32, face: &str) -> f32 {
    let KanjiDrop { ratio, whole } = if face == "noto-sans-jp" { NOTO_SANS_JP } else { OTHER_FACES };
    whole(size * ratio)
}

fn baseline(text: &ShapedLine, height: Pixels) -> Pixels {
    (height + text.ascent - text.descent) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(written: usize, target: Option<usize>, lang: Lang) -> (String, String) {
        let Figure { digits, unit } = Figure::share_or_count(written, target, lang);
        (digits, unit)
    }

    #[test]
    fn a_figure_has_its_unit_where_there_is_room_for_it() {
        let own = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(said(1783, Some(4800), Lang::Ja), own("37", "%"));
        assert_eq!(said(1234, Some(100), Lang::Ja), own("1234", "%"));
        assert_eq!(said(106, None, Lang::Ja), own("106", "字"));
        assert_eq!(said(106, None, Lang::En), own("106", ""));
        assert_eq!(said(1783, None, Lang::Ja), own("1,783", ""));
        assert_eq!(said(999_999, None, Lang::Ja), own("999,999", ""));
        assert_eq!(said(1_234_567, None, Lang::Ja), own("123", "万"));
        assert_eq!(said(1_050_000, None, Lang::En), own("1.0", "M"));
    }

    #[test]
    fn a_figure_is_as_large_as_it_can_be_in_its_room() {
        let sizes = [26.0, 20.0, 17.0, 15.0, 13.0].map(px);
        let size = |n, room| Figure::count(n, Lang::Ja).fit(&sizes, px(14.0), px(room));
        let counts = [7, 99, 106, 1_783, 17_830, 178_300];
        assert_eq!(counts.map(|n| size(n, 51.0)), [26.0, 26.0, 20.0, 17.0, 15.0, 13.0].map(px));
        assert_eq!(size(178_300, 20.0), px(13.0), "no smaller than the last");
    }
}
