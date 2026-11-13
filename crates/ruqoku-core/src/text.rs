//! Character classes and grapheme utilities shared by every layer.
//!
//! Grapheme boundaries come from one place (ICU4X) so that the document
//! model, counting and the text engine always agree on what a character is
//! (ED-13, ED-47, Appendix D).

use icu_properties::props::{BinaryProperty, Emoji, EmojiPresentation, Script};
use icu_properties::{CodePointMapData, CodePointSetData};
use icu_segmenter::GraphemeClusterSegmenter;

/// U+3000 IDEOGRAPHIC SPACE, the paragraph indent.
pub const FULLWIDTH_SPACE: char = '\u{3000}';
/// U+FF5C FULLWIDTH VERTICAL LINE, the ruby bar.
pub const BAR: char = '｜';
/// U+007C, the half-width bar, accepted on reading.
pub const HALF_BAR: char = '|';
/// U+300A, opens ruby text.
pub const OPEN_RUBY: char = '《';
/// U+300B, closes ruby text.
pub const CLOSE_RUBY: char = '》';

pub fn is_bar(c: char) -> bool {
    c == BAR || c == HALF_BAR
}

/// Byte offsets of every grapheme-cluster boundary in `s`, including 0 and `s.len()`.
pub fn grapheme_boundaries(s: &str) -> Vec<usize> {
    if s.is_empty() {
        return vec![0];
    }
    GraphemeClusterSegmenter::new().segment_str(s).collect()
}

/// Iterates over the grapheme clusters of `s` as `(start, cluster)`.
pub fn graphemes(s: &str) -> impl Iterator<Item = (usize, &str)> + '_ {
    let b = grapheme_boundaries(s);
    (0..b.len().saturating_sub(1)).map(move |i| (b[i], &s[b[i]..b[i + 1]]))
}

pub fn grapheme_count(s: &str) -> usize {
    grapheme_boundaries(s).len() - 1
}

/// The boundary at or before `off`.
pub fn prev_boundary(s: &str, off: usize) -> usize {
    if off == 0 {
        return 0;
    }
    let b = grapheme_boundaries(s);
    match b.binary_search(&off) {
        Ok(i) => b[i.saturating_sub(1)],
        Err(i) => b[i.saturating_sub(1)],
    }
}

/// The boundary strictly after `off` (or `s.len()`).
pub fn next_boundary(s: &str, off: usize) -> usize {
    let b = grapheme_boundaries(s);
    match b.binary_search(&off) {
        Ok(i) => b.get(i + 1).copied().unwrap_or(s.len()),
        Err(i) => b.get(i).copied().unwrap_or(s.len()),
    }
}

/// Rounds `off` down to a grapheme boundary.
pub fn floor_boundary(s: &str, off: usize) -> usize {
    let off = off.min(s.len());
    let b = grapheme_boundaries(s);
    match b.binary_search(&off) {
        Ok(_) => off,
        Err(i) => b[i - 1],
    }
}

/// Rounds `off` up to a grapheme boundary.
pub fn ceil_boundary(s: &str, off: usize) -> usize {
    let off = off.min(s.len());
    let b = grapheme_boundaries(s);
    match b.binary_search(&off) {
        Ok(_) => off,
        Err(i) => b[i],
    }
}

pub fn is_boundary(s: &str, off: usize) -> bool {
    grapheme_boundaries(s).binary_search(&off).is_ok()
}

/// Appendix A, class *Kanji*: script Han, plus 〆 and ヶ.
pub fn is_kanji(c: char) -> bool {
    if c == '〆' || c == 'ヶ' {
        return true;
    }
    CodePointMapData::<Script>::new().get(c) == Script::Han
}

pub fn is_hiragana(c: char) -> bool {
    ('\u{3041}'..='\u{309F}').contains(&c)
}

pub fn is_katakana(c: char) -> bool {
    ('\u{30A0}'..='\u{30FF}').contains(&c)
        || ('\u{31F0}'..='\u{31FF}').contains(&c)
        || ('\u{FF66}'..='\u{FF9F}').contains(&c)
}

pub fn is_kana(c: char) -> bool {
    is_hiragana(c) || is_katakana(c)
}

/// Whitespace for counting purposes (Appendix D) and assists.
pub fn is_space(c: char) -> bool {
    c.is_whitespace()
}

pub fn is_whitespace_cluster(g: &str) -> bool {
    !g.is_empty() && g.chars().all(is_space)
}

/// Emoji presentation, used to route a cluster to the framework's colour emoji path (TY-24).
pub fn is_emoji_cluster(g: &str) -> bool {
    let mut chars = g.chars();
    let Some(first) = chars.next() else { return false };
    if first.is_ascii() {
        // Keycaps such as "1\u{FE0F}\u{20E3}" are emoji; plain digits are not.
        return g.contains('\u{20E3}');
    }
    if EmojiPresentation::for_char(first) {
        return true;
    }
    if CodePointSetData::new::<Emoji>().contains(first) {
        // Text-default emoji become emoji with VS16 or a ZWJ sequence.
        return g.contains('\u{FE0F}') || g.contains('\u{200D}');
    }
    false
}

/// Punctuation for the purposes of TY-17 (no emphasis mark) and the Narou profile.
pub fn is_punctuation(c: char) -> bool {
    use icu_properties::props::GeneralCategory as G;
    let gc = CodePointMapData::<G>::new().get(c);
    matches!(
        gc,
        G::ConnectorPunctuation
            | G::DashPunctuation
            | G::OpenPunctuation
            | G::ClosePunctuation
            | G::InitialPunctuation
            | G::FinalPunctuation
            | G::OtherPunctuation
    ) || matches!(c, '…' | '‥' | '―' | '—' | '・')
}

/// Appendix A: closing brackets (line-start prohibited).
pub const CLOSING_BRACKETS: &[char] =
    &['）', '〕', '］', '｝', '〉', '》', '」', '』', '】', '〙', '〗', '〟', '’', '”', '｠', '»', ')', ']', '}'];
/// Appendix A: opening brackets (line-end prohibited).
pub const OPENING_BRACKETS: &[char] =
    &['（', '〔', '［', '｛', '〈', '《', '「', '『', '【', '〘', '〖', '〝', '‘', '“', '｟', '«', '(', '[', '{'];

pub fn is_closing_bracket(c: char) -> bool {
    CLOSING_BRACKETS.contains(&c)
}

pub fn is_opening_bracket(c: char) -> bool {
    OPENING_BRACKETS.contains(&c)
}

/// Line-breaking strictness (TY-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strictness {
    #[default]
    Strict,
    Normal,
    Loose,
}

/// Appendix A, line-start prohibited (行頭禁則).
pub fn is_line_start_prohibited(c: char, strictness: Strictness) -> bool {
    if is_closing_bracket(c) {
        return true;
    }
    if matches!(
        c,
        '、' | '。'
            | '，'
            | '．'
            | ','
            | '.'
            | '・'
            | '：'
            | '；'
            | ':'
            | ';'
            | '！'
            | '？'
            | '‼'
            | '⁇'
            | '⁈'
            | '⁉'
            | '!'
            | '?'
    ) {
        return true;
    }
    if matches!(c, '々' | '〻' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ') {
        return true;
    }
    if strictness == Strictness::Strict {
        if c == 'ー' {
            return true;
        }
        if matches!(
            c,
            'ぁ' | 'ぃ'
                | 'ぅ'
                | 'ぇ'
                | 'ぉ'
                | 'っ'
                | 'ゃ'
                | 'ゅ'
                | 'ょ'
                | 'ゎ'
                | 'ゕ'
                | 'ゖ'
                | 'ァ'
                | 'ィ'
                | 'ゥ'
                | 'ェ'
                | 'ォ'
                | 'ッ'
                | 'ャ'
                | 'ュ'
                | 'ョ'
                | 'ヮ'
                | 'ヵ'
                | 'ヶ'
        ) || ('\u{31F0}'..='\u{31FF}').contains(&c)
        {
            return true;
        }
    }
    false
}

/// Appendix A, line-end prohibited (行末禁則).
pub fn is_line_end_prohibited(c: char) -> bool {
    is_opening_bracket(c)
}

/// Appendix A, inseparable (分離禁止).
pub fn is_inseparable(c: char) -> bool {
    matches!(c, '…' | '‥' | '―' | '—')
}

/// Appendix A, hanging (ぶら下げ).
pub fn is_hanging(c: char) -> bool {
    matches!(c, '、' | '。' | '，' | '．')
}

/// Number of UTF-16 code units in `s`.
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Converts a UTF-16 offset within `s` to a byte offset, clamping to char boundaries.
pub fn utf16_to_byte(s: &str, u16_off: usize) -> usize {
    let mut acc = 0;
    for (i, c) in s.char_indices() {
        if acc >= u16_off {
            return i;
        }
        acc += c.len_utf16();
    }
    s.len()
}

pub fn byte_to_utf16(s: &str, byte_off: usize) -> usize {
    utf16_len(&s[..byte_off.min(s.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphemes_combine() {
        let s = "a\u{0301}字👍🏽";
        let b = grapheme_boundaries(s);
        assert_eq!(b.len() - 1, 3);
        assert_eq!(grapheme_count("葛\u{E0100}"), 1);
    }

    #[test]
    fn kanji_class() {
        assert!(is_kanji('漢'));
        assert!(is_kanji('〆'));
        assert!(is_kanji('ヶ'));
        assert!(!is_kanji('か'));
        assert!(!is_kanji('ア'));
    }

    #[test]
    fn emoji_detection() {
        assert!(is_emoji_cluster("😀"));
        assert!(is_emoji_cluster("👍🏽"));
        assert!(!is_emoji_cluster("1"));
        assert!(!is_emoji_cluster("漢"));
        assert!(!is_emoji_cluster("©"));
        assert!(is_emoji_cluster("©\u{FE0F}"));
    }

    #[test]
    fn utf16_conversions() {
        let s = "a𠮷b";
        assert_eq!(utf16_len(s), 4);
        assert_eq!(utf16_to_byte(s, 3), 5);
        assert_eq!(byte_to_utf16(s, 5), 3);
    }
}
