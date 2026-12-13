//! Character classes and grapheme utilities shared by every layer.
//!
//! Grapheme boundaries come from one place (ICU4X) so that the document
//! model, counting and the text engine always agree on what a character is.

use icu_properties::props::{BinaryProperty, Emoji, EmojiPresentation, Script};
use icu_properties::{CodePointMapData, CodePointSetData};
use icu_segmenter::{GraphemeClusterSegmenter, GraphemeClusterSegmenterBorrowed, WordSegmenter};

pub const FULLWIDTH_SPACE: char = '\u{3000}';
pub const BAR: char = '｜';
pub const HALF_BAR: char = '|';
pub const OPEN_RUBY: char = '《';
pub const CLOSE_RUBY: char = '》';

pub fn is_bar(c: char) -> bool {
    c == BAR || c == HALF_BAR
}

const GRAPHEMES: GraphemeClusterSegmenterBorrowed<'static> = GraphemeClusterSegmenter::new();

fn boundaries_after_start(s: &str) -> impl Iterator<Item = usize> + '_ {
    GRAPHEMES.segment_str(s).filter(|&b| b > 0)
}

/// Byte offsets of every grapheme-cluster boundary in `s`, including 0 and `s.len()`.
pub fn grapheme_boundaries(s: &str) -> Vec<usize> {
    std::iter::once(0).chain(boundaries_after_start(s)).collect()
}

/// Byte offsets of every word boundary in `s`, including 0 and `s.len()`.
/// The segmenter is built at each call: its constructor is not `const`.
pub fn word_boundaries(s: &str) -> Vec<usize> {
    if s.is_empty() {
        return vec![0];
    }
    WordSegmenter::new_auto(Default::default()).segment_str(s).collect()
}

/// Iterates over the grapheme clusters of `s` as `(start, cluster)`.
pub fn graphemes(s: &str) -> impl Iterator<Item = (usize, &str)> + '_ {
    let mut start = 0;
    boundaries_after_start(s).map(move |end| {
        let g = (start, &s[start..end]);
        start = end;
        g
    })
}

pub fn grapheme_count(s: &str) -> usize {
    boundaries_after_start(s).count()
}

/// The boundary before `off` (0 at the start; the end of `s` past it).
pub fn prev_boundary(s: &str, off: usize) -> usize {
    boundaries_after_start(s).take_while(|&b| b < off).last().unwrap_or(0)
}

/// The boundary strictly after `off` (or `s.len()`).
pub fn next_boundary(s: &str, off: usize) -> usize {
    boundaries_after_start(s).find(|&b| b > off).unwrap_or(s.len())
}

/// Rounds `off` down to a grapheme boundary.
pub fn floor_boundary(s: &str, off: usize) -> usize {
    boundaries_after_start(s).take_while(|&b| b <= off).last().unwrap_or(0)
}

#[cfg(test)]
pub fn ceil_boundary(s: &str, off: usize) -> usize {
    let off = off.min(s.len());
    if off == 0 {
        return 0;
    }
    boundaries_after_start(s).find(|&b| b >= off).unwrap_or(s.len())
}

pub fn is_boundary(s: &str, off: usize) -> bool {
    off == 0 || boundaries_after_start(s).take_while(|&b| b <= off).any(|b| b == off)
}

/// Kanji: script Han, plus 〆 and ヶ.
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

pub fn is_space(c: char) -> bool {
    c.is_whitespace()
}

pub fn is_whitespace_cluster(g: &str) -> bool {
    !g.is_empty() && g.chars().all(is_space)
}

/// Emoji presentation, used to route a cluster to the framework's colour emoji path.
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

/// Punctuation, which carries no emphasis mark: neither on screen nor in the
/// per-character ruby the Narou profile writes for emphasis.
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

/// Closing brackets (line-start prohibited).
pub const CLOSING_BRACKETS: &[char] =
    &['）', '〕', '］', '｝', '〉', '》', '」', '』', '】', '〙', '〗', '〟', '’', '”', '｠', '»', ')', ']', '}'];
/// Opening brackets (line-end prohibited).
pub const OPENING_BRACKETS: &[char] =
    &['（', '〔', '［', '｛', '〈', '《', '「', '『', '【', '〘', '〖', '〝', '‘', '“', '｟', '«', '(', '[', '{'];

pub fn is_closing_bracket(c: char) -> bool {
    CLOSING_BRACKETS.contains(&c)
}

pub fn is_opening_bracket(c: char) -> bool {
    OPENING_BRACKETS.contains(&c)
}

fn ends_sentence(c: char) -> bool {
    matches!(c, '。' | '．' | '！' | '？' | '!' | '?' | '‼' | '⁇' | '⁈' | '⁉')
}

/// The sentence of a paragraph holding byte offset `off`, for focus-mode
/// dimming. A sentence ends after `。`, `！`, `？` and the like outside
/// brackets, with the closing brackets and further ends that follow. A quote
/// that ends in one, such as `「はい。」`, ends a sentence only where an
/// opening bracket, a space or the paragraph's end follows, so that
/// `「はい。」と言った。` is one.
pub fn sentence_at(s: &str, off: usize) -> std::ops::Range<usize> {
    let mut start = 0;
    let mut depth = 0usize;
    // Some once a sentence's end is read: the next character that is not
    // part of the end begins another. Some(true) for a quote's end, after
    // which only an opening bracket or a space does.
    let mut end: Option<bool> = None;
    let mut after_end_mark = false;
    for (i, c) in s.char_indices() {
        let (closes, ends) = (is_closing_bracket(c), ends_sentence(c));
        if let Some(quote) = end {
            let begins = if quote { is_opening_bracket(c) || is_space(c) } else { !closes && !ends };
            if begins {
                if off < i {
                    return start..i;
                }
                start = i;
            }
            if !closes && !ends {
                end = None;
            }
        }
        if is_opening_bracket(c) {
            depth += 1;
        } else if closes {
            depth = depth.saturating_sub(1);
            if depth == 0 && after_end_mark && end.is_none() {
                end = Some(true);
            }
        } else if ends && depth == 0 {
            end = Some(false);
        }
        after_end_mark = ends || (closes && after_end_mark);
    }
    start..s.len()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strictness {
    #[default]
    Strict,
    Normal,
    Loose,
}

/// Whether `c` may not start a line (行頭禁則).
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

/// Whether `c` may not end a line (行末禁則).
pub fn is_line_end_prohibited(c: char) -> bool {
    is_opening_bracket(c)
}

/// Whether a line may not break between two of `c` (分離禁止).
pub fn is_inseparable(c: char) -> bool {
    matches!(c, '…' | '‥' | '―' | '—')
}

/// Whether `c` may hang past the end of a line (ぶら下げ).
pub fn is_hanging(c: char) -> bool {
    matches!(c, '、' | '。' | '，' | '．')
}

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
    fn sentences_for_dimming() {
        let s = "　朝だ。窓を開けた！「寒い。」と言った。「本当？」「うん。」";
        let parts = ["　朝だ。", "窓を開けた！", "「寒い。」と言った。", "「本当？」", "「うん。」"];
        let mut at = 0;
        for p in parts {
            for off in [at, at + p.len() - 1] {
                let r = sentence_at(s, off);
                assert_eq!(&s[r], p, "at {off}");
            }
            at += p.len();
        }
        assert_eq!(&s[sentence_at(s, s.len())], "「うん。」");
        assert_eq!(sentence_at("", 0), 0..0);
        let open = "彼は「待って。行かないで。";
        assert_eq!(sentence_at(open, open.len()), 0..open.len(), "a bracket left open runs to the end");
        let tail = "えっ！？」本当に。";
        assert_eq!(&tail[sentence_at(tail, 0)], "えっ！？」");
    }

    #[test]
    fn graphemes_combine() {
        let s = "a\u{0301}字👍🏽";
        let b = grapheme_boundaries(s);
        assert_eq!(b.len() - 1, 3);
        assert_eq!(grapheme_count("葛\u{E0100}"), 1);
    }

    #[test]
    fn boundary_helpers() {
        for s in ["", "a", "a\u{0301}字👍🏽", "葛\u{E0100}x"] {
            let b = grapheme_boundaries(s);
            assert_eq!(b.first(), Some(&0));
            assert_eq!(b.last(), Some(&s.len()));
            assert_eq!(grapheme_count(s), b.len() - 1);
            let clusters: Vec<usize> = graphemes(s).map(|(start, _)| start).collect();
            assert_eq!(clusters, b[..b.len() - 1]);
            for off in 0..=s.len() + 1 {
                let at = |o: usize| b.binary_search(&o);
                let floor = match at(off.min(s.len())) {
                    Ok(_) => off.min(s.len()),
                    Err(i) => b[i - 1],
                };
                let ceil = match at(off.min(s.len())) {
                    Ok(_) => off.min(s.len()),
                    Err(i) => b[i],
                };
                assert_eq!(floor_boundary(s, off), floor, "{s:?} {off}");
                assert_eq!(ceil_boundary(s, off), ceil, "{s:?} {off}");
                assert_eq!(is_boundary(s, off), at(off).is_ok(), "{s:?} {off}");
                let prev = b.iter().copied().filter(|&x| x < off).last().unwrap_or(0);
                let next = b.iter().copied().find(|&x| x > off).unwrap_or(s.len());
                assert_eq!(prev_boundary(s, off), prev, "{s:?} {off}");
                assert_eq!(next_boundary(s, off), next, "{s:?} {off}");
            }
        }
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
