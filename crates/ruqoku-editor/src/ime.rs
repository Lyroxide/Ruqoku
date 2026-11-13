//! The composed text the input method sees (IM-8, AR-15, AR-16).
//!
//! During a composition every query is answered against the document with
//! the marked text in place of the range it replaces; the document itself is
//! unchanged until commit. Offsets are UTF-16 code units in the focused
//! document only (IM-9), paragraphs joined by a line feed.

use std::ops::Range;

use ruqoku_core::doc::{Document, Paragraph, Pos, Span};
use ruqoku_core::text::{byte_to_utf16, utf16_len, utf16_to_byte};

/// Composition state, held beside the buffer (AR-16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composition {
    pub para: usize,
    /// The replaced range of the paragraph, in bytes; with `through`, it runs
    /// to the paragraph's end.
    pub range: Range<usize>,
    /// Where the replaced text ends when it runs into later paragraphs. Those
    /// paragraphs are hidden while composing, and the rest of the last one
    /// follows the marked text.
    pub through: Option<Pos>,
    /// The marked text.
    pub text: String,
    /// The platform's selection inside the marked text, in bytes (the active clause, IM-2).
    pub selected: Option<Range<usize>>,
}

impl Composition {
    /// Whether paragraph `i` is hidden: replaced, wholly or up to `through`.
    pub fn hides(&self, i: usize) -> bool {
        self.through.is_some_and(|t| i > self.para && i <= t.para)
    }

    /// The replaced byte range of the composition's paragraph.
    fn bounds(&self, t: &str) -> (usize, usize) {
        let a = self.range.start.min(t.len());
        let b = if self.through.is_some() { t.len() } else { self.range.end.clamp(a, t.len()) };
        (a, b)
    }

    /// The text of the last replaced paragraph that follows the marked text.
    fn tail<'d>(&self, doc: &'d Document) -> &'d str {
        match self.through {
            Some(t) => {
                let q = &doc.para(t.para).text;
                &q[t.off.min(q.len())..]
            }
            None => "",
        }
    }

    /// The composed paragraph used for layout, and the marked range within it.
    pub fn composed_paragraph(&self, doc: &Document) -> (Paragraph, Range<usize>) {
        let p = doc.para(self.para);
        let (a, b) = self.bounds(&p.text);
        let mut text = String::with_capacity(p.text.len() + self.text.len());
        text.push_str(&p.text[..a]);
        text.push_str(&self.text);
        text.push_str(&p.text[b..]);
        let delta = self.text.len() as isize - (b - a) as isize;
        let len = self.text.len();
        // A span that begins at the insertion point begins after the marked text;
        // one that ends there ends before it.
        let shift_start = |x: usize| -> usize {
            if x < a {
                x
            } else if x >= b {
                (x as isize + delta) as usize
            } else {
                a + len
            }
        };
        let shift_end = |x: usize| -> usize {
            if x <= a {
                x
            } else if x >= b {
                (x as isize + delta) as usize
            } else {
                a
            }
        };
        let mut spans: Vec<Span> = p
            .spans
            .iter()
            .filter_map(|s| {
                let (s0, s1) = (shift_start(s.start), shift_end(s.end));
                // A span the composition falls inside of is shown without it.
                if s.start < a && s.end > a && s.kind.is_ruby() {
                    return None;
                }
                (s1 > s0).then(|| Span::new(s0, s1, s.kind.clone()))
            })
            .collect();
        if let Some(t) = self.through {
            // The rest of the last replaced paragraph, with its spans.
            let q = doc.para(t.para);
            let off = t.off.min(q.text.len());
            let base = text.len();
            text.push_str(&q.text[off..]);
            for s in &q.spans {
                if s.end <= off || (s.start < off && s.kind.is_ruby()) {
                    continue;
                }
                let (s0, s1) = (s.start.max(off) - off + base, s.end - off + base);
                if s1 > s0 {
                    spans.push(Span::new(s0, s1, s.kind.clone()));
                }
            }
        }
        (Paragraph { text, spans }, a..a + self.text.len())
    }
}

/// Where a composed-text offset falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Doc(Pos),
    /// A byte offset inside the marked text.
    Marked(usize),
}

pub struct Utf16Map<'a> {
    doc: &'a Document,
    comp: Option<&'a Composition>,
    starts: Vec<usize>,
    total: usize,
}

/// UTF-16 lengths of the document's paragraphs (cache this per buffer version).
pub fn paragraph_lengths(doc: &Document) -> Vec<usize> {
    doc.paragraphs().iter().map(|p| utf16_len(&p.text)).collect()
}

impl<'a> Utf16Map<'a> {
    pub fn new(doc: &'a Document, lens16: &[usize], comp: Option<&'a Composition>) -> Self {
        let mut starts = Vec::with_capacity(lens16.len());
        let mut acc = 0;
        for (i, &l) in lens16.iter().enumerate() {
            starts.push(acc);
            // Hidden paragraphs take no room and start where the next one does.
            if comp.is_some_and(|c| c.hides(i)) {
                continue;
            }
            acc += Self::composed_len(doc, comp, i, l) + 1;
        }
        let total = acc.saturating_sub(1);
        Utf16Map { doc, comp, starts, total }
    }

    fn composed_len(doc: &Document, comp: Option<&Composition>, i: usize, l: usize) -> usize {
        match comp {
            Some(c) if c.para == i => {
                let t = &doc.para(i).text;
                let (a, b) = c.bounds(t);
                l - utf16_len(&t[a..b]) + utf16_len(&c.text) + utf16_len(c.tail(doc))
            }
            _ => l,
        }
    }

    pub fn len(&self) -> usize {
        self.total
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    pub fn pos_to_u16(&self, p: Pos) -> usize {
        let t = &self.doc.para(p.para).text;
        let off = p.off.min(t.len());
        let base = self.starts[p.para];
        match self.comp {
            Some(c) if c.hides(p.para) => {
                // Replaced text maps to the composition's start, the rest of
                // the last paragraph to after the marked text.
                let start = self.marked_to_u16(0);
                match c.through {
                    Some(e) if p.para == e.para && off >= e.off => {
                        start + utf16_len(&c.text) + utf16_len(&t[e.off.min(off)..off])
                    }
                    _ => start,
                }
            }
            Some(c) if c.para == p.para => {
                let (a, b) = c.bounds(t);
                if off <= a {
                    base + byte_to_utf16(t, off)
                } else if off >= b {
                    base + byte_to_utf16(t, a) + utf16_len(&c.text) + utf16_len(&t[b..off])
                } else {
                    base + byte_to_utf16(t, a)
                }
            }
            _ => base + byte_to_utf16(t, off),
        }
    }

    pub fn marked_to_u16(&self, byte: usize) -> usize {
        let c = self.comp.expect("composition");
        let t = &self.doc.para(c.para).text;
        let a = c.range.start.min(t.len());
        self.starts[c.para] + byte_to_utf16(t, a) + byte_to_utf16(&c.text, byte.min(c.text.len()))
    }

    pub fn u16_to_target(&self, u: usize) -> Target {
        let u = u.min(self.total);
        let p = self.starts.partition_point(|&s| s <= u).saturating_sub(1);
        let t = &self.doc.para(p).text;
        let local = u - self.starts[p];
        match self.comp {
            Some(c) if c.para == p => {
                let (a, b) = c.bounds(t);
                let la = byte_to_utf16(t, a);
                let lm = utf16_len(&c.text);
                if local <= la {
                    Target::Doc(Pos::new(p, utf16_to_byte(t, local)))
                } else if local < la + lm {
                    Target::Marked(utf16_to_byte(&c.text, local - la))
                } else if let Some(e) = c.through {
                    let tail = c.tail(self.doc);
                    Target::Doc(Pos::new(
                        e.para,
                        e.off.min(self.doc.para(e.para).text.len()) + utf16_to_byte(tail, local - la - lm),
                    ))
                } else {
                    Target::Doc(Pos::new(p, b + utf16_to_byte(&t[b..], local - la - lm)))
                }
            }
            _ => Target::Doc(Pos::new(p, utf16_to_byte(t, local.min(utf16_len(t))))),
        }
    }

    /// A document position for an offset; marked offsets map to the composition start.
    pub fn u16_to_pos(&self, u: usize) -> Pos {
        match self.u16_to_target(u) {
            Target::Doc(p) => p,
            Target::Marked(_) => {
                let c = self.comp.unwrap();
                Pos::new(c.para, c.range.start)
            }
        }
    }

    /// The composed text in a UTF-16 range.
    pub fn text(&self, range: Range<usize>) -> String {
        let (s, e) = (range.start.min(self.total), range.end.min(self.total));
        if s >= e {
            return String::new();
        }
        let mut out = String::new();
        let first = self.starts.partition_point(|&x| x <= s).saturating_sub(1);
        for p in first..self.starts.len() {
            if self.comp.is_some_and(|c| c.hides(p)) {
                continue;
            }
            let ps = self.starts[p];
            if ps > e {
                break;
            }
            let composed = match self.comp {
                Some(c) if c.para == p => c.composed_paragraph(self.doc).0.text,
                _ => self.doc.para(p).text.clone(),
            };
            let l = utf16_len(&composed);
            let a = s.saturating_sub(ps).min(l);
            let b = (e - ps).min(l);
            if a < b {
                out.push_str(&composed[utf16_to_byte(&composed, a)..utf16_to_byte(&composed, b)]);
            }
            if ps + l < e && p + 1 < self.starts.len() {
                out.push('\n');
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::notation;

    #[test]
    fn composed_offsets_shift_and_return() {
        let doc = notation::read_document("あい\nう𠮷え");
        let lens = paragraph_lengths(&doc);
        let m = Utf16Map::new(&doc, &lens, None);
        assert_eq!(m.len(), 2 + 1 + 4);
        assert_eq!(m.pos_to_u16(Pos::new(1, "う𠮷".len())), 3 + 3);
        assert_eq!(m.text(0..7), "あい\nう𠮷え");
        // Compose "かんじ" in place of "い".
        let c = Composition { para: 0, range: 3..6, through: None, text: "かんじ".into(), selected: None };
        let m = Utf16Map::new(&doc, &lens, Some(&c));
        assert_eq!(m.len(), 4 + 1 + 4);
        assert_eq!(m.text(0..4), "あかんじ");
        assert_eq!(m.u16_to_target(2), Target::Marked("か".len()));
        assert_eq!(m.u16_to_target(4), Target::Doc(Pos::new(0, 6)));
        assert_eq!(m.pos_to_u16(Pos::new(1, 0)), 5);
        assert_eq!(m.marked_to_u16(0), 1);
        // Cancelling restores the original offsets.
        let m = Utf16Map::new(&doc, &lens, None);
        assert_eq!(m.pos_to_u16(Pos::new(1, 0)), 3);
    }

    #[test]
    fn composed_paragraph_keeps_spans() {
        let doc = notation::read_document("あ｜漢字《かんじ》い");
        let c = Composition { para: 0, range: 3..3, through: None, text: "xy".into(), selected: None };
        let (cp, r) = c.composed_paragraph(&doc);
        assert_eq!(cp.text, "あxy漢字い");
        assert_eq!(r, 3..5);
        assert_eq!(cp.spans[0].start, 5);
    }

    /// A composition over a selection spanning paragraphs: `b↵c` of `ab↵cd`
    /// replaced by `X` reads `aXd` while composing; the document is unchanged.
    #[test]
    fn composition_across_paragraphs() {
        let doc = notation::read_document("ab\ncd\nef");
        let lens = paragraph_lengths(&doc);
        let c = Composition { para: 0, range: 1..2, through: Some(Pos::new(1, 1)), text: "X".into(), selected: None };
        assert!(c.hides(1) && !c.hides(0) && !c.hides(2));
        assert_eq!(c.composed_paragraph(&doc).0.text, "aXd");
        let m = Utf16Map::new(&doc, &lens, Some(&c));
        assert_eq!(m.len(), 3 + 1 + 2);
        assert_eq!(m.text(0..6), "aXd\nef");
        assert_eq!(m.text(0..3), "aXd");
        assert_eq!(m.u16_to_target(1), Target::Doc(Pos::new(0, 1)));
        assert_eq!(m.u16_to_target(2), Target::Doc(Pos::new(1, 1)));
        assert_eq!(m.u16_to_target(3), Target::Doc(Pos::new(1, 2)));
        assert_eq!(m.u16_to_target(4), Target::Doc(Pos::new(2, 0)));
        assert_eq!(m.pos_to_u16(Pos::new(1, 2)), 3);
        assert_eq!(m.pos_to_u16(Pos::new(1, 0)), 1);
        assert_eq!(m.pos_to_u16(Pos::new(2, 1)), 5);
        assert_eq!(doc.plain_text(), "ab\ncd\nef");
    }
}
