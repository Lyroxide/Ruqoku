//! The composed text the input method sees.
//!
//! During a composition every query is answered against the document with
//! the marked text in place of the range it replaces; the document itself is
//! unchanged until commit. Offsets are UTF-16 code units in the focused
//! document only, paragraphs joined by a line feed.

use std::ops::Range;

use ruqoku_core::doc::{Document, Paragraph, Pos, Span};
use ruqoku_core::text::{byte_to_utf16, utf16_len, utf16_to_byte};

use crate::fenwick::Fenwick;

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
    pub text: String,
    /// The platform's selection inside the marked text, in bytes: the clause being converted.
    pub selected: Option<Range<usize>>,
}

impl Composition {
    /// Whether paragraph `i` is hidden: replaced, wholly or up to `through`.
    pub fn hides(&self, i: usize) -> bool {
        self.through.is_some_and(|t| i > self.para && i <= t.para)
    }

    fn bounds(&self, t: &str) -> (usize, usize) {
        let a = self.range.start.min(t.len());
        let b = if self.through.is_some() { t.len() } else { self.range.end.clamp(a, t.len()) };
        (a, b)
    }

    fn tail<'d>(&self, doc: &'d Document) -> &'d str {
        match self.through {
            Some(t) => {
                let q = &doc.para(t.para).text;
                &q[t.off.min(q.len())..]
            }
            None => "",
        }
    }

    /// The UTF-16 length of the composed paragraph, given the `uncomposed` one.
    fn composed_len(&self, doc: &Document, uncomposed: usize) -> usize {
        let t = &doc.para(self.para).text;
        let (a, b) = self.bounds(t);
        uncomposed - utf16_len(&t[a..b]) + utf16_len(&self.text) + utf16_len(self.tail(doc))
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
                if s.start < a && s.end > a && s.kind.is_ruby() {
                    return None;
                }
                (s1 > s0).then(|| Span::new(s0, s1, s.kind.clone()))
            })
            .collect();
        if let Some(t) = self.through {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Doc(Pos),
    /// A byte offset into the marked text. Its end counts too: the caret
    /// there stands after the marked text even when it replaces nothing.
    Marked(usize),
}

/// Per-paragraph UTF-16 lengths, supporting O(log P) prefix sums, O(log P)
/// reverse lookup and O(log P) single-paragraph updates.
#[derive(Clone, Debug)]
pub struct Utf16Index {
    /// Each paragraph's length plus its `\n` separator.
    tree: Fenwick<isize>,
}

impl Utf16Index {
    pub fn from_doc(doc: &Document) -> Self {
        Utf16Index { tree: Fenwick::new(doc.paragraphs().iter().map(|p| utf16_len(&p.text) as isize + 1).collect()) }
    }

    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.len() == 0
    }

    pub fn para_len(&self, i: usize) -> usize {
        self.tree.get(i) as usize - 1
    }

    /// Total UTF-16 length of the uncomposed document.
    pub fn total_utf16(&self) -> usize {
        self.start(self.len()).saturating_sub(1)
    }

    /// UTF-16 start offset of paragraph `i` in the uncomposed document.
    pub fn start(&self, i: usize) -> usize {
        self.tree.start(i) as usize
    }

    /// Paragraph containing UTF-16 offset `u` in the uncomposed document.
    pub fn para_at(&self, u: usize) -> usize {
        self.tree.at(isize::try_from(u).unwrap_or(isize::MAX))
    }

    pub fn set(&mut self, i: usize, new_len: usize) {
        self.tree.set(i, new_len as isize + 1);
    }

    pub fn splice(&mut self, range: Range<usize>, new_lens: impl IntoIterator<Item = usize>) {
        self.tree.splice(range, new_lens.into_iter().map(|l| l as isize + 1));
    }
}

pub struct Utf16Map<'a> {
    doc: &'a Document,
    index: &'a Utf16Index,
    comp: Option<&'a Composition>,
    /// Start offset of `comp.para` (when `comp` is `Some`).
    comp_start: usize,
    /// Composed length of `comp.para`.
    comp_len: usize,
    /// Last paragraph index affected by `comp` (`comp.para`, or `through.para`).
    comp_last: usize,
    /// Net shift applied to paragraphs strictly after `comp_last`.
    comp_delta: isize,
    total: usize,
}

impl<'a> Utf16Map<'a> {
    pub fn from_index(doc: &'a Document, index: &'a Utf16Index, comp: Option<&'a Composition>) -> Self {
        let base_total = index.total_utf16();
        let Some(c) = comp else {
            return Utf16Map {
                doc,
                index,
                comp: None,
                comp_start: 0,
                comp_len: 0,
                comp_last: 0,
                comp_delta: 0,
                total: base_total,
            };
        };
        let comp_start = index.start(c.para);
        let comp_len = c.composed_len(doc, index.para_len(c.para));
        let comp_last = c.through.map_or(c.para, |e| e.para).min(index.len().saturating_sub(1));
        let orig_span = index.start(comp_last + 1) - comp_start;
        let new_span = comp_len + 1;
        let comp_delta = new_span as isize - orig_span as isize;
        let total = (base_total as isize + comp_delta).max(0) as usize;
        Utf16Map { doc, index, comp: Some(c), comp_start, comp_len, comp_last, comp_delta, total }
    }

    fn para_start(&self, p: usize) -> usize {
        match self.comp {
            Some(_) if p > self.comp_last => (self.index.start(p) as isize + self.comp_delta) as usize,
            Some(c) if p > c.para => self.comp_start + self.comp_len + 1,
            _ => self.index.start(p),
        }
    }

    fn para_at(&self, u: usize) -> usize {
        let Some(c) = self.comp else {
            return self.index.para_at(u);
        };
        if u < self.comp_start {
            self.index.para_at(u)
        } else if u <= self.comp_start + self.comp_len {
            c.para
        } else {
            let orig = (u as isize - self.comp_delta).max(0) as usize;
            self.index.para_at(orig).max((self.comp_last + 1).min(self.index.len().saturating_sub(1)))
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
        let base = self.para_start(p.para);
        match self.comp {
            Some(c) if c.hides(p.para) => {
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
        self.comp_start + byte_to_utf16(t, a) + byte_to_utf16(&c.text, byte.min(c.text.len()))
    }

    pub fn u16_to_target(&self, u: usize) -> Target {
        let u = u.min(self.total);
        let p = self.para_at(u);
        let t = &self.doc.para(p).text;
        let local = u - self.para_start(p);
        match self.comp {
            Some(c) if c.para == p => {
                let (a, b) = c.bounds(t);
                let la = byte_to_utf16(t, a);
                let lm = utf16_len(&c.text);
                if local <= la {
                    Target::Doc(Pos::new(p, utf16_to_byte(t, local)))
                } else if local <= la + lm {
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
            _ => Target::Doc(Pos::new(p, utf16_to_byte(t, local.min(self.index.para_len(p))))),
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

    pub fn text(&self, range: Range<usize>) -> String {
        let (s, e) = (range.start.min(self.total), range.end.min(self.total));
        if s >= e {
            return String::new();
        }
        let mut out = String::new();
        let first = self.para_at(s);
        let n = self.index.len();
        for p in first..n {
            if self.comp.is_some_and(|c| c.hides(p)) {
                continue;
            }
            let ps = self.para_start(p);
            if ps > e {
                break;
            }
            let composed = match self.comp {
                Some(c) if c.para == p => Some(c.composed_paragraph(self.doc).0.text),
                _ => None,
            };
            let text_ref = composed.as_deref().unwrap_or(&self.doc.para(p).text);
            let l = if composed.is_some() { self.comp_len } else { self.index.para_len(p) };
            let a = s.saturating_sub(ps).min(l);
            let b = (e - ps).min(l);
            if a < b {
                out.push_str(&text_ref[utf16_to_byte(text_ref, a)..utf16_to_byte(text_ref, b)]);
            }
            if ps + l < e && p + 1 < n {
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
        let idx = Utf16Index::from_doc(&doc);
        let m = Utf16Map::from_index(&doc, &idx, None);
        assert_eq!(m.len(), 2 + 1 + 4);
        assert_eq!(m.pos_to_u16(Pos::new(1, "う𠮷".len())), 3 + 3);
        assert_eq!(m.pos_to_u16(Pos::new(1, 0)), 3);
        assert_eq!(m.text(0..7), "あい\nう𠮷え");
        let c = Composition { para: 0, range: 3..6, through: None, text: "かんじ".into(), selected: None };
        let m = Utf16Map::from_index(&doc, &idx, Some(&c));
        assert_eq!(m.len(), 4 + 1 + 4);
        assert_eq!(m.text(0..4), "あかんじ");
        assert_eq!(m.u16_to_target(2), Target::Marked("か".len()));
        assert_eq!(m.u16_to_target(4), Target::Marked("かんじ".len()));
        assert_eq!(m.u16_to_target(5), Target::Doc(Pos::new(1, 0)));
        assert_eq!(m.pos_to_u16(Pos::new(1, 0)), 5);
        assert_eq!(m.marked_to_u16(0), 1);
    }

    #[test]
    fn inserted_marked_text_ends_after_itself() {
        let doc = notation::read_document("前後");
        let idx = Utf16Index::from_doc(&doc);
        let c = Composition { para: 0, range: 3..3, through: None, text: "にほん".into(), selected: None };
        let m = Utf16Map::from_index(&doc, &idx, Some(&c));
        assert_eq!(m.u16_to_target(1), Target::Doc(Pos::new(0, 3)));
        assert_eq!(m.u16_to_target(4), Target::Marked("にほん".len()));
        assert_eq!(m.u16_to_target(5), Target::Doc(Pos::new(0, 6)));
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

    #[test]
    fn composition_across_paragraphs() {
        let doc = notation::read_document("ab\ncd\nef");
        let idx = Utf16Index::from_doc(&doc);
        let c = Composition { para: 0, range: 1..2, through: Some(Pos::new(1, 1)), text: "X".into(), selected: None };
        assert!(c.hides(1) && !c.hides(0) && !c.hides(2));
        assert_eq!(c.composed_paragraph(&doc).0.text, "aXd");
        let m = Utf16Map::from_index(&doc, &idx, Some(&c));
        assert_eq!(m.len(), 3 + 1 + 2);
        assert_eq!(m.text(0..6), "aXd\nef");
        assert_eq!(m.text(0..3), "aXd");
        assert_eq!(m.u16_to_target(1), Target::Doc(Pos::new(0, 1)));
        assert_eq!(m.u16_to_target(2), Target::Marked(1));
        assert_eq!(m.u16_to_target(3), Target::Doc(Pos::new(1, 2)));
        assert_eq!(m.u16_to_target(4), Target::Doc(Pos::new(2, 0)));
        assert_eq!(m.pos_to_u16(Pos::new(1, 2)), 3);
        assert_eq!(m.pos_to_u16(Pos::new(1, 0)), 1);
        assert_eq!(m.pos_to_u16(Pos::new(2, 1)), 5);
    }
}
