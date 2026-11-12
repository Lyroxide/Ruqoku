//! Character counting (Appendix D, TG-1).

use crate::doc::{Document, Paragraph, Pos};
use crate::text;

/// Body counts of some text.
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
    /// 原稿用紙換算 pages (Appendix D).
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

/// The project's primary count (TG-2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CountBasis {
    #[default]
    #[serde(rename = "no_whitespace")]
    NoWhitespace,
    #[serde(rename = "all")]
    All,
}

pub fn count_str(s: &str) -> (usize, usize) {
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

pub fn count_paragraph(p: &Paragraph) -> Counts {
    let (ns, all) = count_str(&p.text);
    Counts { no_whitespace: ns, all, paragraphs: usize::from(!p.text.is_empty()), paper_lines: all.div_ceil(20).max(1) }
}

pub fn count_document(d: &Document) -> Counts {
    let mut c = Counts::default();
    for p in d.paragraphs() {
        c.add(&count_paragraph(p));
    }
    c
}

/// Counts of a selection (TG-3). Partial paragraphs count their selected part.
pub fn count_range(d: &Document, a: Pos, b: Pos) -> Counts {
    let (a, b) = (a.min(b), a.max(b));
    let mut c = Counts::default();
    for i in a.para..=b.para {
        let t = &d.para(i).text;
        let s = if i == a.para { a.off } else { 0 };
        let e = if i == b.para { b.off } else { t.len() };
        c.add(&count_paragraph(&Paragraph::new(&t[s..e])));
    }
    c
}

/// Reading time in minutes (Appendix D).
pub fn reading_minutes(c: &Counts, chars_per_minute: usize) -> usize {
    c.no_whitespace.div_ceil(chars_per_minute.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::read_document;

    #[test]
    fn appendix_d() {
        let d = read_document("｜鏤刻《るこく》の街\n\n　《注》 x\t");
        let c = count_document(&d);
        // 鏤刻の街 = 4; 《注》x = 4; ruby text and delimiters not counted.
        assert_eq!(c.no_whitespace, 8);
        // Plus full-width space, half-width space, tab.
        assert_eq!(c.all, 11);
        assert_eq!(c.paragraphs, 2);
        assert_eq!(c.paper_lines, 3);
        assert_eq!(c.paper_pages(), 1);
        let d = read_document("葛\u{E0100}👍🏽e\u{301}");
        assert_eq!(count_document(&d).all, 3);
    }

    #[test]
    fn paper_pages() {
        let d = Document::from_plain(&"あ".repeat(401));
        let c = count_document(&d);
        assert_eq!(c.paper_lines, 21);
        assert_eq!(c.paper_pages(), 2);
    }
}
