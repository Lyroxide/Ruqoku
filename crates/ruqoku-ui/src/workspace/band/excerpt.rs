//! The words at a place in the text, for the slip over the band.

use std::ops::Range;

use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::text::floor_boundary;

/// How much of the text a slip shows, in characters.
const LONG: usize = 62;
/// The furthest before the place it may begin.
const BEFORE: usize = 36;

/// Paragraphs to read, from the start of the sentence at a place.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Excerpt {
    pub paras: Vec<String>,
    /// The words asked for: which paragraph they are in, and where.
    pub mark: Option<(usize, Range<usize>)>,
}

/// The text from the sentence `at` is in, with the words up to `end` marked
/// when it is past `at`.
pub(super) fn excerpt(doc: &Document, at: Pos, end: Pos) -> Excerpt {
    let mut out = Excerpt::default();
    let at = doc.clamp(at);
    let mut left = LONG;
    for (i, para) in doc.paragraphs().iter().enumerate().skip(at.para) {
        let text = para.text.as_str();
        let first = i == at.para;
        let (from, cut) = if first { sentence(text, at.off) } else { (0, false) };
        let shown = text[from..].trim_start();
        let start = text.len() - shown.len();
        let shown = shown.trim_end();
        if shown.is_empty() {
            continue;
        }
        if left == 0 {
            if let Some(last) = out.paras.last_mut() {
                last.push('…');
            }
            break;
        }
        let (kept, more) = match shown.char_indices().nth(left) {
            Some((to, _)) => (&shown[..to], true),
            None => (shown, false),
        };
        let lead = if cut { "…" } else { "" };
        if first && at.para == end.para && end.off > at.off && at.off >= start {
            let into = |off: usize| lead.len() + floor_boundary(text, off.min(start + kept.len())) - start;
            out.mark = Some((out.paras.len(), into(at.off)..into(end.off))).filter(|(_, r)| !r.is_empty());
        }
        left -= kept.chars().count();
        out.paras.push(format!("{lead}{kept}{}", if more { "…" } else { "" }));
        if more {
            break;
        }
    }
    out
}

/// Where the sentence that `off` is in begins, and whether that is too far
/// back and it is cut.
fn sentence(text: &str, off: usize) -> (usize, bool) {
    let before = &text[..off];
    // A place at the end of a sentence belongs to it, not to the next.
    let inside = before.trim_end_matches(['。', '」']);
    let from = inside.rfind(['。', '」']).map_or(0, |i| i + inside[i..].chars().next().map_or(0, char::len_utf8));
    let from = if off < text.len() && inside.len() < before.len() { off } else { from };
    match text[from..off].char_indices().rev().nth(BEFORE - 1) {
        Some((i, _)) if i > 0 => (from + i, true),
        _ => (from, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, needle: &str) -> Excerpt {
        let doc = Document::from_plain(text);
        let (para, p) = doc.paragraphs().iter().enumerate().find(|(_, p)| p.text.contains(needle)).unwrap();
        let off = p.text.find(needle).unwrap();
        excerpt(&doc, Pos::new(para, off), Pos::new(para, off + needle.len()))
    }

    #[test]
    fn it_begins_with_the_sentence_and_marks_the_words() {
        let e = at("　朝になった。海辺の東京は静かだ。", "東京");
        assert_eq!(e.paras, ["海辺の東京は静かだ。"]);
        let (para, range) = e.mark.unwrap();
        assert_eq!(&e.paras[para][range], "東京");
        assert_eq!(at("　東京は静かだ。", "東京").paras, ["東京は静かだ。"], "without the space it is indented by");
    }

    #[test]
    fn a_place_between_two_sentences_shows_the_one_it_comes_before() {
        let doc = Document::from_plain("朝になった。海が見える。");
        let off = "朝になった。".len();
        let pos = Pos::new(0, off);
        assert_eq!(excerpt(&doc, pos, pos), Excerpt { paras: vec!["海が見える。".into()], mark: None });
        let end = doc.end();
        assert_eq!(excerpt(&doc, end, end).paras, ["海が見える。"], "and the last one at the end");
    }

    #[test]
    fn it_goes_on_into_the_next_paragraphs_and_says_when_there_is_more() {
        let long = "い".repeat(80);
        let e = at(&format!("「あ」\n\n{long}\n終わり"), "あ");
        assert_eq!(e.paras, ["「あ」".to_string(), format!("{}…", "い".repeat(59))]);
        let whole = at("一。\n二。", "一");
        assert_eq!(whole.paras, ["一。", "二。"], "nothing is left out, so nothing says so");
        let exact = at(&format!("{}\n続き", "う".repeat(62)), "う");
        assert_eq!(exact.paras, [format!("{}…", "う".repeat(62))]);
    }

    #[test]
    fn a_long_sentence_is_cut_before_the_words_too() {
        let e = at(&format!("{}東京{}", "あ".repeat(100), "い".repeat(100)), "東京");
        assert!(e.paras[0].starts_with("…あ") && e.paras[0].ends_with('…'));
        let (para, range) = e.mark.unwrap();
        assert_eq!(&e.paras[para][range], "東京");
        assert_eq!(e.paras[0].chars().count(), LONG + 2);
    }

    #[test]
    fn an_empty_document_has_nothing_to_show() {
        assert_eq!(excerpt(&Document::from_plain(""), Pos::default(), Pos::default()), Excerpt::default());
    }
}
