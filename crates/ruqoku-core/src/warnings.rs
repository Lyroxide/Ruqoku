//! Convention warnings (§5.8.3).

use crate::doc::{Document, Pos};

/// A warning range: the `。` before a closing bracket (TA-13).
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
    let mut prev: Option<(usize, char)> = None;
    for (i, c) in text.char_indices() {
        if let Some((pi, '。')) = prev {
            if closing.contains(&c) {
                out.push(Warning { para, start: pi, end: pi + '。'.len_utf8() });
            }
        }
        prev = Some((i, c));
    }
}

pub fn document_warnings(d: &Document, closing: &[char]) -> Vec<Warning> {
    let mut out = Vec::new();
    for (i, p) in d.paragraphs().iter().enumerate() {
        paragraph_warnings(&p.text, i, closing, &mut out);
    }
    out
}

/// The next warning at or after `from`, wrapping around (TA-15).
pub fn next_warning(ws: &[Warning], from: Pos) -> Option<Warning> {
    ws.iter().find(|w| w.pos() > from).or_else(|| ws.first()).copied()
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
        assert_eq!(next_warning(&w, Pos::new(0, 9)).unwrap().para, 1);
        assert_eq!(next_warning(&w, Pos::new(1, 20)).unwrap().para, 0);
    }
}
