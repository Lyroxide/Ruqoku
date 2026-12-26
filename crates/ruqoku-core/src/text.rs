//! Character classes and grapheme utilities shared by every layer.
//!
//! Grapheme boundaries come from one place (ICU4X) so that the document
//! model, counting and the text engine always agree on what a character is.

use std::ops::Range;
use std::sync::LazyLock;

use icu_properties::props::{BinaryProperty, Emoji, EmojiPresentation, Script};
use icu_properties::{CodePointMapData, CodePointSetData};
use icu_segmenter::{GraphemeClusterSegmenter, GraphemeClusterSegmenterBorrowed, WordSegmenter, WordSegmenterBorrowed};

use crate::doc::Span;
use crate::settings::Tcy;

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
    if s.is_empty() {
        return vec![0];
    }
    let mut out = Vec::with_capacity(s.len() / 2 + 2);
    for (i, c) in s.char_indices() {
        if !is_simple_grapheme(c) {
            out.clear();
            out.push(0);
            out.extend(boundaries_after_start(s));
            return out;
        }
        out.push(i);
    }
    out.push(s.len());
    out
}

/// Tate-chu-yoko candidates, in grapheme indices. Only whole runs of ASCII
/// digits or !? surrounded by non-alphanumerics turn horizontally. The
/// entire run must be plain or inside the same ruby or emphasis span.
pub fn tcy_groups(s: &str, bounds: &[usize], tcy: Tcy, spans: &[Span]) -> Vec<Range<usize>> {
    let max = match tcy {
        Tcy::Off => return Vec::new(),
        Tcy::TwoDigits => 2,
        Tcy::UpToThreeDigits => 3,
    };
    let ascii = |i: usize| match &s.as_bytes()[bounds[i]..bounds[i + 1]] {
        [b] => *b,
        _ => 0,
    };
    let class = |i| match ascii(i) {
        b'0'..=b'9' => Some(true),
        b'!' | b'?' => Some(false),
        _ => None,
    };
    let n = bounds.len() - 1;
    let same_span = |start, end| {
        let first = spans.partition_point(|span| span.end <= start);
        spans.get(first).is_none_or(|span| span.start >= end || (span.start <= start && end <= span.end))
    };
    let mut groups = Vec::new();
    let mut i = 0;
    while i < n {
        let Some(digits) = class(i) else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < n && class(j) == Some(digits) {
            j += 1;
        }
        let limit = if digits { max } else { 2 };
        if (2..=limit).contains(&(j - i))
            && (i == 0 || !ascii(i - 1).is_ascii_alphanumeric())
            && (j == n || !ascii(j).is_ascii_alphanumeric())
            && same_span(bounds[i], bounds[j])
        {
            groups.push(i..j);
        }
        i = j;
    }
    groups
}

static WORDS: LazyLock<WordSegmenterBorrowed<'static>> = LazyLock::new(|| WordSegmenter::new_auto(Default::default()));

/// Characters guaranteed by UAX #29 to form standalone single-codepoint
/// extended grapheme clusters whenever adjacent to another simple character.
/// Excludes Control/CR/LF, Combining Marks (incl. U+3099/309A, U+FF9E/FF9F),
/// Variation Selectors, ZWJ/ZWNJ, Regional Indicators, Hangul Jamo,
/// Extended_Pictographic (incl. U+00A9, U+00AE, U+3030, U+303D and some of
/// the geometric shapes), and Indic conjuncts.
#[inline]
pub(crate) fn is_simple_grapheme(c: char) -> bool {
    // The commonest in Japanese prose first.
    matches!(
        c as u32,
        0x4E00..=0x9FFF
            | 0x3041..=0x3098
            | 0x309B..=0x30FF
            | 0x0020..=0x007E
            | 0x3000..=0x3029
            | 0x3031..=0x303C
            | 0x303E..=0x3040
            | 0x3400..=0x4DBF
            | 0xFF01..=0xFF9D
            | 0x2010..=0x2027
            | 0x2030..=0x203B
            | 0x2500..=0x25A9
            | 0x25AC..=0x25B5
            | 0x25B7..=0x25BF
            | 0x25C1..=0x25FA
            | 0x25FF
            | 0x00A1..=0x00A8
            | 0x00AA..=0x00AC
            | 0x00AF..=0x024F
            | 0x0370..=0x03FF
            | 0x2150..=0x218F
            | 0xF900..=0xFAFF
            | 0x20000..=0x2FFFF
    )
}

/// The commonest characters that only ever go on with the cluster before them:
/// voiced sound marks, accents and variation selectors. A simple character
/// after one starts another cluster.
#[inline]
fn is_common_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x3099 | 0x309A | 0xFE00..=0xFE0F | 0xFF9E | 0xFF9F)
}

/// Whether the characters on either side of `off` are enough to tell that a
/// cluster ends there.
#[inline]
fn is_plain_boundary(s: &str, off: usize) -> bool {
    s[off..].chars().next().is_some_and(is_simple_grapheme)
        && s[..off].chars().next_back().is_some_and(|c| is_simple_grapheme(c) || is_common_mark(c))
}

/// Finds a guaranteed grapheme boundary at or before `off` (typically O(1)
/// bytes back) so local boundary queries do not scan from byte 0.
#[inline]
fn local_anchor(s: &str, off: usize) -> usize {
    let mut pos = off.min(s.len());
    while pos > 0 && !s.is_char_boundary(pos) {
        pos -= 1;
    }
    let mut iter = s[..pos].char_indices().rev();
    let mut prev_simple = s[pos..].chars().next().is_some_and(is_simple_grapheme);
    while let Some((i, c)) = iter.next() {
        let simple = is_simple_grapheme(c);
        if prev_simple && (simple || is_common_mark(c)) {
            return i + c.len_utf8();
        }
        prev_simple = simple;
    }
    0
}

/// Tells of offsets asked about in rising order whether a grapheme cluster
/// starts or ends there. It reads the text once, however many are asked about
/// and however few of its characters can stand alone.
pub(crate) struct Boundaries<'a> {
    text: &'a str,
    /// The last boundary known.
    at: usize,
}

impl<'a> Boundaries<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Boundaries { text, at: 0 }
    }

    pub(crate) fn contains(&mut self, off: usize) -> bool {
        let s = self.text;
        if off < self.at {
            return is_boundary(s, off);
        }
        if off == 0 || off == s.len() {
            return true;
        }
        if off > s.len() || !s.is_char_boundary(off) {
            return false;
        }
        if is_plain_boundary(s, off) {
            self.at = off;
            return true;
        }
        let rest = &s[self.at..];
        let from = self.at + local_anchor(rest, off - self.at);
        self.at = boundaries_after_start(&s[from..]).map(|b| from + b).take_while(|&b| b <= off).last().unwrap_or(from);
        self.at == off
    }
}

/// Byte offsets of every word boundary in `s`, including 0 and `s.len()`.
pub fn word_boundaries(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    word_boundaries_into(s, &mut out);
    out
}

/// Fills `out` with the byte offsets of every word boundary in `s`,
/// including 0 and `s.len()`, reusing `out`'s allocation.
pub fn word_boundaries_into(s: &str, out: &mut Vec<usize>) {
    out.clear();
    if s.is_empty() {
        out.push(0);
        return;
    }
    out.extend(WORDS.segment_str(s));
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
    if off == 0 {
        return 0;
    }
    if off > s.len() {
        return s.len();
    }
    let mut floored = off;
    while floored > 0 && !s.is_char_boundary(floored) {
        floored -= 1;
    }
    if floored == off
        && let Some((i, c)) = s[..off].char_indices().next_back()
        && is_simple_grapheme(c)
        && (i == 0 || s[..i].chars().next_back().is_some_and(is_simple_grapheme))
        && (off == s.len() || s[off..].chars().next().is_some_and(is_simple_grapheme))
    {
        return i;
    }
    let before_start = if floored > 0 { s[..floored].char_indices().next_back().map_or(0, |(i, _)| i) } else { 0 };
    let anchor = local_anchor(s, before_start);
    let rel = off - anchor;
    let prev = boundaries_after_start(&s[anchor..]).take_while(|&b| b < rel).last().unwrap_or(0);
    anchor + prev
}

/// The boundary strictly after `off` (or `s.len()`).
pub fn next_boundary(s: &str, off: usize) -> usize {
    if off >= s.len() {
        return s.len();
    }
    if s.is_char_boundary(off)
        && let Some(c) = s[off..].chars().next()
        && is_simple_grapheme(c)
    {
        let next = off + c.len_utf8();
        if (off == 0 || s[..off].chars().next_back().is_some_and(is_simple_grapheme))
            && (next == s.len() || s[next..].chars().next().is_some_and(is_simple_grapheme))
        {
            return next;
        }
    }
    let anchor = local_anchor(s, off);
    let rel = off - anchor;
    match boundaries_after_start(&s[anchor..]).find(|&b| b > rel) {
        Some(b) => anchor + b,
        None => s.len(),
    }
}

/// Rounds `off` down to a grapheme boundary.
pub fn floor_boundary(s: &str, off: usize) -> usize {
    if off == 0 {
        return 0;
    }
    let clamped = off.min(s.len());
    if clamped == s.len() {
        return s.len();
    }
    if s.is_char_boundary(clamped)
        && s[..clamped].chars().next_back().is_some_and(is_simple_grapheme)
        && s[clamped..].chars().next().is_some_and(is_simple_grapheme)
    {
        return clamped;
    }
    let anchor = local_anchor(s, clamped);
    let rel = clamped - anchor;
    let found = boundaries_after_start(&s[anchor..]).take_while(|&b| b <= rel).last().unwrap_or(0);
    anchor + found
}

pub fn ceil_boundary(s: &str, off: usize) -> usize {
    let off = off.min(s.len());
    if off == 0 {
        return 0;
    }
    boundaries_after_start(s).find(|&b| b >= off).unwrap_or(s.len())
}

pub fn is_boundary(s: &str, off: usize) -> bool {
    if off == 0 || off == s.len() {
        return true;
    }
    if off > s.len() || !s.is_char_boundary(off) {
        return false;
    }
    if is_plain_boundary(s, off) {
        return true;
    }
    let anchor = local_anchor(s, off);
    let rel = off - anchor;
    boundaries_after_start(&s[anchor..]).take_while(|&b| b <= rel).any(|b| b == rel)
}

/// How many bytes `a` and `b` share at the start, in whole characters. It
/// compares blocks: in a debug build only the comparison of whole slices is
/// fast.
pub fn shared_start(a: &str, b: &str) -> usize {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let most = x.len().min(y.len());
    let mut n = 0;
    for step in [4096, 64, 1] {
        while n + step <= most && x[n..n + step] == y[n..n + step] {
            n += step;
        }
    }
    while !a.is_char_boundary(n) {
        n -= 1;
    }
    n
}

/// How many bytes `a` and `b` share at the end, in whole characters.
pub fn shared_end(a: &str, b: &str) -> usize {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let most = x.len().min(y.len());
    let mut n = 0;
    for step in [4096, 64, 1] {
        while n + step <= most && x[x.len() - n - step..x.len() - n] == y[y.len() - n - step..y.len() - n] {
            n += step;
        }
    }
    while !a.is_char_boundary(a.len() - n) {
        n -= 1;
    }
    n
}

/// Takes from the start of both texts the same grapheme clusters, most of
/// those they share there. The characters on either side of the cut are in
/// what they share, so that it falls between clusters in both.
pub(crate) fn cut_shared_start(a: &mut &str, b: &mut &str) {
    let shared = &a[..shared_start(a, b)];
    let cut = local_anchor(shared, shared.len());
    (*a, *b) = (&a[cut..], &b[cut..]);
}

/// [`cut_shared_start`] at the end.
pub(crate) fn cut_shared_end(a: &mut &str, b: &mut &str) {
    let shared = &a[a.len() - shared_end(a, b)..];
    let kept = shared.char_indices().map(|(i, _)| i).skip(1).find(|&i| is_plain_boundary(shared, i));
    let cut = shared.len() - kept.unwrap_or(shared.len());
    (*a, *b) = (&a[..a.len() - cut], &b[..b.len() - cut]);
}

/// Kanji: script Han, plus 〆 and ヶ.
pub fn is_kanji(c: char) -> bool {
    match c as u32 {
        0x3006 | 0x30F6 | 0x3400..=0x4DBF | 0x4E00..=0x9FFF => true,
        0..0x2E80 | 0x3040..=0x33FF | 0xFF00..=0xFFEF => false,
        _ => CodePointMapData::<Script>::new().get(c) == Script::Han,
    }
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

/// Drop a soft line break between two wide characters instead of
/// inserting a space. Used for saved web pages and research PDFs.
pub(crate) fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF
        | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
        | 0x20000..=0x3FFFD)
}

pub fn is_space(c: char) -> bool {
    c.is_whitespace()
}

pub fn is_whitespace_cluster(g: &str) -> bool {
    !g.is_empty() && g.chars().all(is_space)
}

/// Emoji presentation, used to route a cluster to the framework's colour emoji path.
pub fn is_emoji_cluster(g: &str) -> bool {
    let Some(first) = g.chars().next() else { return false };
    if first.is_ascii() {
        // Keycaps such as "1\u{FE0F}\u{20E3}" are emoji; plain digits are not.
        return g.len() > 1 && g.contains('\u{20E3}');
    }
    // No kana, common kanji or fullwidth form is an emoji.
    if matches!(first as u32, 0x3040..=0x31FF | 0x3400..=0x9FFF | 0xFF00..=0xFFEF) {
        return false;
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
    // A character for each byte that begins one, and a surrogate for each
    // that begins four.
    s.bytes().map(|b| usize::from(b & 0xC0 != 0x80) + usize::from(b >= 0xF0)).sum()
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
    fn boundaries_are_the_same_however_they_are_asked_for() {
        let marks = "か\u{3099}き\u{3099}き\u{3099}字a\u{301}b";
        let flags = "🇯🇵🇫🇷🇩🇪🇯🇵";
        let emoji = "👍🏽👩\u{200D}🚀1\u{FE0F}\u{20E3}葛\u{E0100}ﾊﾟｶﾞ\u{301}\n각क्षि";
        let texts = [marks, flags, emoji, &format!("{emoji}{marks}{flags}"), &format!("{flags}{emoji}{marks}"), ""];
        for s in texts {
            let table = grapheme_boundaries(s);
            let mut rising = Boundaries::new(s);
            for off in 0..=s.len() + 1 {
                let expected = table.contains(&off);
                assert_eq!(is_boundary(s, off), expected, "{s:?} at {off}");
                assert_eq!(rising.contains(off), expected, "{s:?} at {off}, going on");
                assert_eq!(rising.contains(off), expected, "{s:?} at {off}, asked again");
                if off <= s.len() {
                    let before = table.iter().rev().find(|&&b| b <= off).copied().unwrap();
                    assert_eq!(floor_boundary(s, off), before, "{s:?} before {off}");
                }
            }
            for &off in &table {
                assert!(Boundaries::new(s).contains(off), "{s:?} at {off}, asked first");
            }
        }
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
    fn what_two_texts_share_is_in_whole_characters() {
        let long = "雪が降っていた。".repeat(700);
        for (a, b, start, end) in [
            ("", "", 0, 0),
            ("雪", "", 0, 0),
            ("雪国", "雪国", 6, 6),
            ("雪国", "雪", 3, 0),
            // 国 and 図 begin with the same two bytes, and 中 and 伭 end with
            // the same one.
            ("雪国", "雪図", 3, 0),
            ("a中", "b伭", 0, 0),
        ] {
            assert_eq!((shared_start(a, b), shared_end(a, b)), (start, end), "{a:?} and {b:?}");
        }
        for at in [0, 3, 63, 66, 4095, 4098, 12_000, long.len()] {
            let edited = format!("{}夜{}", &long[..at], &long[at..]);
            assert_eq!((shared_start(&long, &edited), shared_end(&long, &edited)), (at, long.len() - at));
        }
    }

    #[test]
    fn utf16_conversions() {
        let s = "a𠮷b";
        assert_eq!(utf16_len(s), 4);
        assert_eq!(utf16_to_byte(s, 3), 5);
        assert_eq!(byte_to_utf16(s, 5), 3);
    }

    #[test]
    fn simple_grapheme_matches_icu4x() {
        // Every codepoint marked simple must form its own grapheme cluster when
        // placed beside any other simple char (tested against representative neighbours).
        let probes = ['a', 'あ', '漢', '。', '　', '1', '#'];
        let mut s = String::new();
        for u in 0u32..=0xFFFF {
            let Some(c) = char::from_u32(u) else { continue };
            if !is_simple_grapheme(c) {
                continue;
            }
            s.clear();
            for &p in &probes {
                s.push(p);
                s.push(c);
            }
            s.push(c);
            assert_eq!(
                grapheme_count(&s),
                probes.len() * 2 + 1,
                "U+{u:04X} ({c:?}) joined with a simple neighbour in ICU4X"
            );
        }
        // Mixed complex clusters embedded in simple text must match ICU4X at every byte offset.
        let mixed = "　東京の空👍🏽a\u{0301}葛\u{E0100}か\u{3099}🇯🇵1\u{FE0F}\u{20E3}おわり。";
        let b = grapheme_boundaries(mixed);
        for off in 0..=mixed.len() + 1 {
            let at = |o: usize| b.binary_search(&o);
            let floor = match at(off.min(mixed.len())) {
                Ok(_) => off.min(mixed.len()),
                Err(i) => b[i - 1],
            };
            let prev = b.iter().copied().filter(|&x| x < off).last().unwrap_or(0);
            let next = b.iter().copied().find(|&x| x > off).unwrap_or(mixed.len());
            assert_eq!(floor_boundary(mixed, off), floor, "floor {off}");
            assert_eq!(prev_boundary(mixed, off), prev, "prev {off}");
            assert_eq!(next_boundary(mixed, off), next, "next {off}");
            assert_eq!(is_boundary(mixed, off), at(off).is_ok(), "is_boundary {off}");
        }
    }

    #[test]
    fn simple_characters_are_clusters_of_their_own() {
        let icu = |s: &str| GRAPHEMES.segment_str(s).count() - 1;
        for c in ('\0'..=char::MAX).filter(|&c| is_simple_grapheme(c)) {
            assert_eq!(icu(&format!("あ{c}{c}あ")), 4, "U+{:04X}", c as u32);
        }
    }

    #[test]
    fn fast_emoji_and_kanji_match_icu4x() {
        let script = CodePointMapData::<Script>::new();
        let emoji = CodePointSetData::new::<Emoji>();
        for u in (0u32..=0xFFFF).chain([0x1F600, 0x20000, 0x2231E, 0x2F800, 0xE0100]) {
            let Some(c) = char::from_u32(u) else { continue };
            let expected_kanji = c == '〆' || c == 'ヶ' || script.get(c) == Script::Han;
            assert_eq!(is_kanji(c), expected_kanji, "is_kanji U+{u:04X} ({c:?})");
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            let expected_emoji = EmojiPresentation::for_char(c);
            assert_eq!(is_emoji_cluster(s), expected_emoji, "is_emoji_cluster U+{u:04X} ({c:?})");
            if emoji.contains(c) && !c.is_ascii() {
                let with_vs16 = format!("{c}\u{FE0F}");
                assert!(is_emoji_cluster(&with_vs16), "VS16 emoji U+{u:04X}");
            }
        }
    }

    #[test]
    fn utf16_len_matches_encode_utf16() {
        let cases = [
            "",
            "hello world 123",
            "café naïve résumé — ß",
            "｜漢字《かんじ》と《《強調》》と、。！？",
            "😀👍🏽𠮷野家𢌞e\u{0301}か\u{3099}",
            "\u{0000}\u{007F}\u{0080}\u{07FF}\u{0800}\u{FFFF}\u{10000}\u{10FFFF}",
        ];
        for s in cases {
            assert_eq!(utf16_len(s), s.encode_utf16().count(), "mismatch on {s:?}");
        }
    }
}
