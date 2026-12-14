//! Convention warnings.

use crate::doc::{Document, Pos};

/// A warning range: the `。` before a closing bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Warning {
    pub para: usize,
    pub start: usize,
    pub end: usize,
}

impl Warning {
    pub fn pos(&self) -> Pos {
        Pos::new(self.para, self.start)
    }
}

/// Finds every `。` immediately before one of `closing` in paragraph `i`.
pub fn paragraph_warnings(text: &str, para: usize, closing: &[char], out: &mut Vec<Warning>) {
    if closing.is_empty() {
        return;
    }
    let bytes = text.as_bytes();
    if bytes.len() < 4 {
        return;
    }
    let mut i = 0;
    let limit = bytes.len() - 3;
    while i < limit {
        // '。' in UTF-8 is [0xE3, 0x80, 0x82]. Checking 0x80 first skips
        // Hiragana (0xE3 0x81..), Katakana (0xE3 0x82..0x83) and Kanji (0xE4..0xE9).
        if bytes[i + 1] == 0x80 && bytes[i] == 0xE3 && bytes[i + 2] == 0x82 {
            let after = i + 3;
            if let Some(c) = text[after..].chars().next()
                && closing.contains(&c)
            {
                out.push(Warning { para, start: i, end: after });
            }
            i = after;
        } else {
            i += 1;
        }
    }
}

pub fn document_warnings(d: &Document, closing: &[char]) -> Vec<Warning> {
    let mut out = Vec::new();
    for (i, p) in d.paragraphs().iter().enumerate() {
        paragraph_warnings(&p.text, i, closing, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_period_before_bracket() {
        let d = Document::from_plain("「はい。」\n『いいえ。』と。");
        let w = document_warnings(&d, &['」', '』']);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0], Warning { para: 0, start: 9, end: 12 });
    }
}
