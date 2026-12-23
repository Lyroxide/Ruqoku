//! Character counting.

use std::collections::HashMap;
use std::ops::Range;

use crate::doc::{Document, Paragraph, Pos};
use crate::text;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Grapheme clusters excluding whitespace (the default primary count).
    pub no_whitespace: usize,
    /// Grapheme clusters including whitespace.
    pub all: usize,
    /// Non-empty paragraphs.
    pub paragraphs: usize,
    /// Manuscript-paper lines (20 characters each; an empty paragraph is one line).
    pub paper_lines: usize,
}

impl Counts {
    pub fn add(&mut self, o: &Counts) {
        self.no_whitespace += o.no_whitespace;
        self.all += o.all;
        self.paragraphs += o.paragraphs;
        self.paper_lines += o.paper_lines;
    }
    /// 原稿用紙換算 pages.
    pub fn paper_pages(&self) -> usize {
        self.paper_lines.div_ceil(20)
    }
    pub fn primary(&self, basis: CountBasis) -> usize {
        match basis {
            CountBasis::NoWhitespace => self.no_whitespace,
            CountBasis::All => self.all,
        }
    }
}

/// The project's primary count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CountBasis {
    #[default]
    #[serde(rename = "no_whitespace")]
    NoWhitespace,
    #[serde(rename = "all")]
    All,
}

fn count_str(s: &str) -> (usize, usize) {
    let bytes = s.as_bytes();
    let mut ns = 0usize;
    let mut all = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b0 = bytes[i];
        if (0xE4..=0xE9).contains(&b0) {
            // U+4000..=U+9FFF (CJK Ext A, Yijing, CJK Unified Ideographs): all simple non-whitespace.
            all += 1;
            ns += 1;
            i += 3;
            continue;
        }
        if b0 == 0xE3 {
            let b1 = bytes[i + 1];
            let b2 = bytes[i + 2];
            if b1 == 0x81 || b1 == 0x83 || (b1 == 0x82 && b2 != 0x99 && b2 != 0x9A) {
                // Hiragana/Katakana excluding combining dakuten/handakuten (U+3099/U+309A).
                all += 1;
                ns += 1;
                i += 3;
                continue;
            }
            if b1 == 0x80 && b2 <= 0xA9 {
                all += 1;
                if b2 != 0x80 {
                    // U+3000 is FULLWIDTH_SPACE; U+3001..=U+3029 are non-whitespace punctuation/brackets.
                    ns += 1;
                }
                i += 3;
                continue;
            }
        } else if (0x20..=0x7E).contains(&b0) {
            all += 1;
            if b0 != b' ' {
                ns += 1;
            }
            i += 1;
            continue;
        }
        let c = s[i..].chars().next().unwrap();
        if !text::is_simple_grapheme(c) {
            return count_str_slow(s);
        }
        all += 1;
        if !text::is_space(c) {
            ns += 1;
        }
        i += c.len_utf8();
    }
    (ns, all)
}

fn count_str_slow(s: &str) -> (usize, usize) {
    let mut ns = 0;
    let mut all = 0;
    for (_, g) in text::graphemes(s) {
        all += 1;
        if !text::is_whitespace_cluster(g) {
            ns += 1;
        }
    }
    (ns, all)
}

fn counts_of_str(s: &str) -> Counts {
    let (ns, all) = count_str(s);
    Counts { no_whitespace: ns, all, paragraphs: usize::from(!s.is_empty()), paper_lines: all.div_ceil(20).max(1) }
}

pub fn count_paragraph(p: &Paragraph) -> Counts {
    counts_of_str(&p.text)
}

pub fn count_document(d: &Document) -> Counts {
    let mut c = Counts::default();
    for p in d.paragraphs() {
        c.add(&count_paragraph(p));
    }
    c
}

/// Counts of a selection. Partial paragraphs count their selected part.
pub fn count_range(d: &Document, a: Pos, b: Pos) -> Counts {
    let (a, b) = (a.min(b), a.max(b));
    let mut c = Counts::default();
    for i in a.para..=b.para {
        let t = &d.para(i).text;
        let s = if i == a.para { a.off } else { 0 };
        let e = if i == b.para { b.off } else { t.len() };
        c.add(&counts_of_str(&t[s..e]));
    }
    c
}

/// The part of a selection that is in one document.
#[derive(Clone, Debug)]
pub struct Selected<'a> {
    /// What tells the document from others, and the version of its text.
    pub of: (u64, u64),
    pub doc: &'a Document,
    pub range: Range<Pos>,
}

/// The counts of a selection over any number of documents. What is asked
/// for again is counted again only in a document whose text or part changed.
#[derive(Clone, Debug, Default)]
pub struct SelectionCounts {
    parts: HashMap<(u64, u64), (Range<Pos>, Counts)>,
}

impl SelectionCounts {
    pub fn count<'a>(&mut self, parts: impl IntoIterator<Item = Selected<'a>>) -> Counts {
        let before = std::mem::take(&mut self.parts);
        let mut total = Counts::default();
        for Selected { of, doc, range } in parts {
            let counts = match before.get(&of) {
                Some((same, counts)) if *same == range => *counts,
                _ => count_range(doc, range.start, range.end),
            };
            total.add(&counts);
            self.parts.insert(of, (range, counts));
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::read_document;

    #[test]
    fn appendix_d() {
        let d = read_document("｜鏤刻《るこく》の街\n\n　《注》 x\t");
        let c = count_document(&d);
        assert_eq!(c.no_whitespace, 8);
        assert_eq!(c.all, 11);
        assert_eq!(c.paragraphs, 2);
        assert_eq!(c.paper_lines, 3);
        assert_eq!(c.paper_pages(), 1);
        let d = read_document("葛\u{E0100}👍🏽e\u{301}");
        assert_eq!(count_document(&d).all, 3);
    }

    #[test]
    fn a_selection_is_counted_again_only_where_it_changed() {
        let (a, b) = (Document::from_plain("一二 三\n四五"), Document::from_plain("六七八九"));
        fn part(of: (u64, u64), doc: &Document, from: Pos, to: Pos) -> Selected<'_> {
            Selected { of, doc, range: from..to }
        }
        let (start, end) = (Pos::new(0, 3), Pos::new(0, 6));
        let mut kept = SelectionCounts::default();
        let mut count = |parts: Vec<Selected<'_>>| kept.count(parts).no_whitespace;
        assert_eq!(count(vec![part((1, 0), &a, start, a.end()), part((2, 0), &b, b.start(), end)]), 4 + 2);

        // Another text under the same version shows which one is read.
        let other = Document::from_plain("犬犬犬犬犬犬犬\n犬犬犬犬");
        let again = vec![part((1, 0), &other, start, a.end()), part((2, 0), &other, b.start(), end)];
        assert_eq!(count(again), 4 + 2, "neither text is read for the same selection");
        let longer = vec![part((1, 0), &other, start, a.end()), part((2, 0), &b, b.start(), b.end())];
        assert_eq!(count(longer), 4 + 4, "only the one it ends in is read once it grows");
        let edited = vec![part((1, 1), &other, start, a.end()), part((2, 0), &other, b.start(), b.end())];
        assert_eq!(count(edited), 8 + 4, "and only the one edited once its text is another");
        assert_eq!(count(Vec::new()), 0);
    }

    #[test]
    fn paper_pages() {
        let d = Document::from_plain(&"あ".repeat(401));
        let c = count_document(&d);
        assert_eq!(c.paper_lines, 21);
        assert_eq!(c.paper_pages(), 2);
    }

    #[test]
    fn fast_count_agrees_with_icu4x_across_scripts_and_marks() {
        let samples = [
            "",
            "   　\t",
            "　東京の空に、雲が浮かんでいる。",
            "─○×éüäö□●ⅠⅡⅢα𢌞𠮷",
            "｜漢字《かんじ》と《《傍点》》のテスト",
            "か\u{3099}き\u{309A}e\u{0301}葛\u{E0100}👍🏽🇯🇵1\u{FE0F}\u{20E3}",
            "abc 123\u{3000}ＡＢＣ！？…―",
            "〰\u{3030}〽\u{303D}▪\u{25AA}▶\u{25B6}",
        ];
        for s in samples {
            assert_eq!(count_str(s), count_str_slow(s), "sample {s:?}");
            let doc = read_document(s);
            for p in doc.paragraphs() {
                assert_eq!(count_str(&p.text), count_str_slow(&p.text), "parsed {s:?}");
            }
        }
    }
}
