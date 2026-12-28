use gpui_kit::{App, Div, ParentElement, Styled, div, px};

use ruqoku_core::text::{
    Strictness, grapheme_boundaries, is_hiragana, is_inseparable, is_line_end_prohibited, is_line_start_prohibited,
    word_boundaries,
};
use ruqoku_editor::{Tategaki, Typeface, tategaki};

use super::room::Room;

#[derive(Clone, Copy)]
pub(super) struct Hand {
    pub face: Typeface,
    pub leading: f32,
    pub spacing: f32,
}

pub(super) const TITLE: Hand = Hand { face: Typeface::SerifBold, leading: 1.22, spacing: 0.02 };

impl Hand {
    fn length(&self, text: &str, cx: &mut App) -> f32 {
        const EM: f32 = 100.0;
        let set = tategaki(text.to_owned()).face(self.face).em(px(EM)).spacing(self.spacing);
        set.measure(None, cx).1.as_f32() / EM
    }

    pub fn column(&self, text: &str, size: f32, room: &Room) -> Tategaki {
        tategaki(text.trim().to_owned())
            .face(self.face)
            .em(room.type_size(size))
            .pitch(room.px(size * self.leading))
            .spacing(self.spacing)
            .columns(1)
    }

    pub fn columns(&self, text: &str, size: f32, most: usize, tall: f32, cx: &mut App) -> Option<Vec<String>> {
        columns(text, most, tall / size, |part| self.length(part, cx))
    }

    pub fn fit(&self, text: &str, sizes: &[f32], wide: f32, tall: f32, cx: &mut App) -> Fitted {
        let most = |size: f32| (wide / (size * self.leading)).floor().max(1.0) as usize;
        for &size in sizes {
            if let Some(columns) = self.columns(text, size, most(size), tall, cx) {
                return Fitted { size, columns };
            }
        }
        let size = sizes.last().copied().unwrap_or(17.0);
        Fitted { size, columns: self.cut(text, size, most(size), tall, cx) }
    }

    pub fn cut(&self, text: &str, size: f32, most: usize, tall: f32, cx: &mut App) -> Vec<String> {
        let mut all = self.columns(text, size, usize::MAX, tall, cx).unwrap_or_else(|| vec![text.to_owned()]);
        if all.len() > most {
            let rest = all.split_off(most.max(1) - 1).concat();
            all.push(rest);
        }
        all
    }
}

pub(super) struct Fitted {
    pub size: f32,
    pub columns: Vec<String>,
}

impl Fitted {
    pub fn wide(&self, hand: &Hand) -> f32 {
        self.columns.len() as f32 * self.size * hand.leading
    }
}

pub(super) fn side_by_side(columns: &[String], hand: &Hand, size: f32, tall: f32, room: &Room) -> Div {
    let columns = columns.iter().map(|text| hand.column(text, size, room).h(room.px(tall)));
    div().flex_none().flex().flex_row_reverse().children(columns)
}

fn held(before: char, next: char) -> bool {
    is_line_start_prohibited(next, Strictness::Strict)
        || is_line_end_prohibited(before)
        || next.is_whitespace()
        || (is_inseparable(before) && is_inseparable(next))
}

fn joined(before: char, next: char) -> bool {
    let ended = before.is_whitespace() || matches!(before, '、' | '。' | '！' | '？' | '!' | '?');
    held(before, next) || (is_hiragana(next) && !ended) || before.is_ascii_digit()
}

fn parts(text: &str, bounds: Vec<usize>, hold: fn(char, char) -> bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for at in bounds {
        let around = text[..at].chars().next_back().zip(text[at..].chars().next());
        if at > from && around.is_none_or(|(before, next)| !hold(before, next)) {
            parts.push(&text[from..at]);
            from = at;
        }
    }
    parts
}

fn pieces<'a>(text: &'a str, room: f32, len: &mut impl FnMut(&str) -> f32) -> Vec<(&'a str, f32)> {
    let mut pieces = Vec::new();
    for phrase in parts(text, word_boundaries(text), joined) {
        let long = len(phrase);
        if long <= room {
            pieces.push((phrase, long));
            continue;
        }
        for word in parts(phrase, word_boundaries(phrase), held) {
            let long = len(word);
            if long <= room {
                pieces.push((word, long));
            } else {
                pieces.extend(parts(word, grapheme_boundaries(word), held).into_iter().map(|c| (c, len(c))));
            }
        }
    }
    pieces
}

fn filled(pieces: &[(&str, f32)], limit: f32) -> Option<(Vec<usize>, f32)> {
    let mut counts: Vec<usize> = Vec::new();
    let (mut now, mut longest) = (0.0f32, 0.0f32);
    for (_, long) in pieces {
        if *long > limit {
            return None;
        }
        match counts.last_mut() {
            Some(count) if now + long <= limit => {
                *count += 1;
                now += long;
            }
            _ => {
                counts.push(1);
                now = *long;
            }
        }
        longest = longest.max(now);
    }
    Some((counts, longest))
}

fn columns(text: &str, most: usize, room: f32, mut len: impl FnMut(&str) -> f32) -> Option<Vec<String>> {
    let pieces = pieces(text, room, &mut len);
    if pieces.is_empty() {
        return Some(Vec::new());
    }
    let (mut counts, mut longest) = filled(&pieces, room + 0.01).filter(|(counts, _)| counts.len() <= most)?;
    while let Some(shorter) = filled(&pieces, longest - 0.02).filter(|(c, _)| c.len() == counts.len()) {
        (counts, longest) = shorter;
    }
    let mut pieces = pieces.into_iter().map(|(text, _)| text);
    let column = |count| pieces.by_ref().take(count).collect::<String>();
    Some(counts.into_iter().map(column).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str, most: usize, room: f32) -> Option<Vec<String>> {
        columns(text, most, room, |s| s.chars().count() as f32)
    }

    #[test]
    fn columns_break_between_phrases_and_are_about_as_long() {
        assert_eq!(set("鷺坂の白地図", 1, 10.0).unwrap(), ["鷺坂の白地図"]);
        assert_eq!(set("鷺坂の白地図", 2, 5.0).unwrap(), ["鷺坂の", "白地図"]);
        assert_eq!(set("鷺坂の白地図", 1, 5.0), None);
        let line = set("「ほら、今日もちゃんと中にいる」", 3, 13.0).unwrap();
        assert_eq!(line, ["「ほら、今日もちゃんと", "中にいる」"]);
        assert_eq!(set("", 1, 5.0).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_word_too_long_for_a_column_is_broken_where_a_line_may_be() {
        let broken = set("スーパーカリフラジリスティック", 9, 5.0).unwrap();
        assert_eq!(broken.concat(), "スーパーカリフラジリスティック");
        for column in &broken {
            assert!(column.chars().count() <= 5, "{broken:?}");
            assert!(!column.starts_with(['ー', 'ィ', 'ッ']), "{broken:?}");
        }
    }

    #[test]
    fn words_of_another_language_and_numbers_are_kept_whole() {
        assert_eq!(set("Night on the Galactic Railroad", 2, 20.0).unwrap(), ["Night on the ", "Galactic Railroad"]);
        assert_eq!(set("全100日の記録", 2, 6.0).unwrap().concat(), "全100日の記録");
        assert!(!set("全100日の記録", 3, 5.0).unwrap().iter().any(|c| c.starts_with('日')));
    }
}
