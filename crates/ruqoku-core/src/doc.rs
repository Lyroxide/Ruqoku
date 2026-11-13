//! The in-memory document model (§5.1): paragraphs of base text with spans.

use std::ops::Range;
use std::sync::Arc;

use crate::text::{self, CLOSE_RUBY, OPEN_RUBY};

/// One of the ten explicit emphasis marks of TY-18.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExplicitMark {
    SesameFilled,
    SesameOpen,
    DotFilled,
    DotOpen,
    CircleFilled,
    CircleOpen,
    DoubleCircleFilled,
    DoubleCircleOpen,
    TriangleFilled,
    TriangleOpen,
}

impl ExplicitMark {
    pub const ALL: [ExplicitMark; 10] = [
        Self::SesameFilled,
        Self::SesameOpen,
        Self::DotFilled,
        Self::DotOpen,
        Self::CircleFilled,
        Self::CircleOpen,
        Self::DoubleCircleFilled,
        Self::DoubleCircleOpen,
        Self::TriangleFilled,
        Self::TriangleOpen,
    ];

    pub fn char(self) -> char {
        match self {
            Self::SesameFilled => '﹅',
            Self::SesameOpen => '﹆',
            Self::DotFilled => '•',
            Self::DotOpen => '◦',
            Self::CircleFilled => '●',
            Self::CircleOpen => '○',
            Self::DoubleCircleFilled => '◉',
            Self::DoubleCircleOpen => '◎',
            Self::TriangleFilled => '▲',
            Self::TriangleOpen => '△',
        }
    }

    pub fn from_char(c: char) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.char() == c)
    }

    /// Recognises a ruby text that consists of exactly one mark character (§5.2 rule 7).
    pub fn from_ruby_text(s: &str) -> Option<Self> {
        let mut it = s.chars();
        let c = it.next()?;
        if it.next().is_some() {
            return None;
        }
        Self::from_char(c)
    }

    /// Translation key of the mark's name.
    pub fn key(self) -> &'static str {
        match self {
            Self::SesameFilled => "mark.sesame_filled",
            Self::SesameOpen => "mark.sesame_open",
            Self::DotFilled => "mark.dot_filled",
            Self::DotOpen => "mark.dot_open",
            Self::CircleFilled => "mark.circle_filled",
            Self::CircleOpen => "mark.circle_open",
            Self::DoubleCircleFilled => "mark.double_circle_filled",
            Self::DoubleCircleOpen => "mark.double_circle_open",
            Self::TriangleFilled => "mark.triangle_filled",
            Self::TriangleOpen => "mark.triangle_open",
        }
    }
}

/// An emphasis span's mark (TY-27).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Standard,
    Explicit(ExplicitMark),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpanKind {
    Ruby(String),
    Emphasis(Mark),
}

impl SpanKind {
    pub fn is_ruby(&self) -> bool {
        matches!(self, SpanKind::Ruby(_))
    }
    pub fn mark(&self) -> Option<Mark> {
        match self {
            SpanKind::Emphasis(m) => Some(*m),
            _ => None,
        }
    }
}

/// A span over a range of a paragraph's base text, in byte offsets.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: SpanKind,
}

impl Span {
    pub fn new(start: usize, end: usize, kind: SpanKind) -> Self {
        Span { start, end, kind }
    }
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
    pub fn len(&self) -> usize {
        self.end - self.start
    }
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// Whether ruby text is valid (ED-4).
pub fn valid_ruby_text(s: &str) -> bool {
    !s.is_empty() && !s.contains([OPEN_RUBY, CLOSE_RUBY, '\n', '\r'])
}

/// Whether `c` may appear in a ruby base (ED-48).
pub fn allowed_in_ruby_base(c: char) -> bool {
    !(text::is_bar(c) || c == OPEN_RUBY || c == CLOSE_RUBY)
}

/// Whether `c` may appear in emphasised text with `mark` (ED-48).
pub fn allowed_in_emphasis(c: char, mark: Mark) -> bool {
    match mark {
        Mark::Standard => c != OPEN_RUBY && c != CLOSE_RUBY,
        Mark::Explicit(_) => allowed_in_ruby_base(c),
    }
}

/// A paragraph: base text without line breaks, plus sorted non-overlapping spans.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Paragraph {
    pub text: String,
    pub spans: Vec<Span>,
}

impl Paragraph {
    pub fn new(text: impl Into<String>) -> Self {
        Paragraph { text: text.into(), spans: Vec::new() }
    }

    pub fn with_spans(text: impl Into<String>, spans: Vec<Span>) -> Self {
        let mut p = Paragraph { text: text.into(), spans };
        p.normalize();
        p
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The span containing byte `off` strictly inside (start < off < end).
    pub fn span_strictly_containing(&self, off: usize) -> Option<usize> {
        self.spans.iter().position(|s| s.start < off && off < s.end)
    }

    /// The span covering the character starting at `off` (start <= off < end).
    pub fn span_at(&self, off: usize) -> Option<usize> {
        self.spans.iter().position(|s| s.start <= off && off < s.end)
    }

    /// Extracts the sub-paragraph `range` (spans clipped; a clipped ruby is dropped,
    /// because a reading is never divided — §5.1 "Copy or cut part of the text").
    pub fn slice(&self, range: Range<usize>) -> Paragraph {
        let mut spans = Vec::new();
        for s in &self.spans {
            let a = s.start.max(range.start);
            let b = s.end.min(range.end);
            if a >= b {
                continue;
            }
            let whole = a == s.start && b == s.end;
            match &s.kind {
                SpanKind::Ruby(_) if !whole => {}
                k => spans.push(Span::new(a - range.start, b - range.start, k.clone())),
            }
        }
        Paragraph { text: self.text[range].to_string(), spans }
    }

    /// Restores every invariant of §5.1: spans sorted, non-empty, non-overlapping,
    /// on grapheme boundaries, representable (ED-48), valid ruby text (ED-4),
    /// single-mark ruby read as emphasis (§5.2 rule 7) and touching same-mark
    /// emphasis merged (ED-2).
    pub fn normalize(&mut self) {
        let text = &self.text;
        let len = text.len();
        let bounds = text::grapheme_boundaries(text);
        let floor = |o: usize| match bounds.binary_search(&o.min(len)) {
            Ok(_) => o.min(len),
            Err(i) => bounds[i - 1],
        };
        let ceil = |o: usize| match bounds.binary_search(&o.min(len)) {
            Ok(_) => o.min(len),
            Err(i) => bounds[i],
        };
        let mut spans: Vec<Span> = Vec::with_capacity(self.spans.len());
        for mut s in std::mem::take(&mut self.spans) {
            s.start = floor(s.start);
            s.end = ceil(s.end);
            if s.start >= s.end {
                continue;
            }
            if let SpanKind::Ruby(r) = &s.kind {
                if let Some(m) = ExplicitMark::from_ruby_text(r) {
                    s.kind = SpanKind::Emphasis(Mark::Explicit(m));
                } else if !valid_ruby_text(r) {
                    continue;
                }
            }
            spans.push(s);
        }
        // Ruby wins overlaps (ED-2): accept readings first, earlier ones first.
        spans.sort_by_key(|s| s.start);
        let mut resolved: Vec<Span> = Vec::new();
        for s in spans.iter().filter(|s| s.kind.is_ruby()) {
            if resolved.iter().all(|r| s.end <= r.start || s.start >= r.end) {
                resolved.push(s.clone());
            }
        }
        let rubies = resolved.clone();
        let mut emphases: Vec<Span> = Vec::new();
        for s in spans.into_iter().filter(|s| !s.kind.is_ruby()) {
            let mut pieces = vec![s];
            for blocker in rubies.iter().chain(emphases.clone().iter()) {
                let mut next = Vec::new();
                for p in pieces {
                    if p.end <= blocker.start || p.start >= blocker.end {
                        next.push(p);
                        continue;
                    }
                    if p.start < blocker.start {
                        next.push(Span::new(p.start, blocker.start, p.kind.clone()));
                    }
                    if p.end > blocker.end {
                        next.push(Span::new(blocker.end, p.end, p.kind.clone()));
                    }
                }
                pieces = next;
            }
            emphases.extend(pieces);
        }
        resolved.extend(emphases);
        // Representability (ED-48).
        let mut out: Vec<Span> = Vec::new();
        for s in resolved {
            let seg = &text[s.start..s.end];
            match &s.kind {
                SpanKind::Ruby(_) => {
                    if seg.chars().all(allowed_in_ruby_base) {
                        out.push(s);
                    }
                }
                SpanKind::Emphasis(m) => {
                    // Split around characters the span may not contain.
                    let mut run_start: Option<usize> = None;
                    for (i, c) in seg.char_indices() {
                        let abs = s.start + i;
                        if allowed_in_emphasis(c, *m) {
                            if run_start.is_none() {
                                run_start = Some(abs);
                            }
                        } else if let Some(rs) = run_start.take() {
                            out.push(Span::new(rs, abs, s.kind.clone()));
                        }
                    }
                    if let Some(rs) = run_start {
                        out.push(Span::new(rs, s.end, s.kind.clone()));
                    }
                }
            }
        }
        out.retain(|s| s.start < s.end);
        out.sort_by_key(|s| s.start);
        // Snap split pieces to grapheme boundaries again (a split char may sit in a cluster).
        for s in &mut out {
            s.start = ceil(s.start);
            s.end = floor(s.end);
        }
        out.retain(|s| s.start < s.end);
        // Merge touching emphasis with the same mark.
        let mut merged: Vec<Span> = Vec::with_capacity(out.len());
        for s in out {
            if let Some(last) = merged.last_mut()
                && last.end == s.start
                && last.kind == s.kind
                && !s.kind.is_ruby()
            {
                last.end = s.end;
                continue;
            }
            merged.push(s);
        }
        self.spans = merged;
    }

    /// Checks the invariants; used by tests and debug assertions.
    pub fn check_invariants(&self) -> Result<(), String> {
        let mut prev_end = 0;
        let mut prev: Option<&Span> = None;
        for s in &self.spans {
            if s.start >= s.end {
                return Err(format!("empty span {s:?}"));
            }
            if s.start < prev_end {
                return Err(format!("overlap at {s:?}"));
            }
            if s.end > self.text.len() {
                return Err("span past end".into());
            }
            if !text::is_boundary(&self.text, s.start) || !text::is_boundary(&self.text, s.end) {
                return Err(format!("span not on grapheme boundary {s:?}"));
            }
            if let Some(p) = prev
                && p.end == s.start
                && p.kind == s.kind
                && !s.kind.is_ruby()
            {
                return Err("unmerged emphasis".into());
            }
            let seg = &self.text[s.range()];
            match &s.kind {
                SpanKind::Ruby(r) => {
                    if !valid_ruby_text(r) || ExplicitMark::from_ruby_text(r).is_some() {
                        return Err("bad ruby text".into());
                    }
                    if !seg.chars().all(allowed_in_ruby_base) {
                        return Err("bad ruby base".into());
                    }
                }
                SpanKind::Emphasis(m) => {
                    if !seg.chars().all(|c| allowed_in_emphasis(c, *m)) {
                        return Err("bad emphasis text".into());
                    }
                }
            }
            prev_end = s.end;
            prev = Some(s);
        }
        if self.text.contains(['\n', '\r']) {
            return Err("line break in paragraph".into());
        }
        Ok(())
    }
}

/// A position in a document: paragraph index and byte offset in its base text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Pos {
    pub para: usize,
    pub off: usize,
}

impl Pos {
    pub const fn new(para: usize, off: usize) -> Self {
        Pos { para, off }
    }
}

/// A document body: one or more paragraphs. Paragraphs are shared (`Arc`) so
/// that snapshots for undo and saving are cheap (AR-25).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    paras: Vec<Arc<Paragraph>>,
}

impl Default for Document {
    fn default() -> Self {
        Document { paras: vec![Arc::new(Paragraph::default())] }
    }
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_paragraphs(paras: Vec<Paragraph>) -> Self {
        let mut paras: Vec<Arc<Paragraph>> = paras.into_iter().map(Arc::new).collect();
        if paras.is_empty() {
            paras.push(Arc::new(Paragraph::default()));
        }
        Document { paras }
    }

    pub fn from_arcs(mut paras: Vec<Arc<Paragraph>>) -> Self {
        if paras.is_empty() {
            paras.push(Arc::new(Paragraph::default()));
        }
        Document { paras }
    }

    /// A plain document from text with line feeds and no notation.
    pub fn from_plain(s: &str) -> Self {
        Self::from_paragraphs(s.split('\n').map(Paragraph::new).collect())
    }

    pub fn paragraphs(&self) -> &[Arc<Paragraph>] {
        &self.paras
    }

    pub fn para(&self, i: usize) -> &Paragraph {
        &self.paras[i]
    }

    pub fn para_arc(&self, i: usize) -> &Arc<Paragraph> {
        &self.paras[i]
    }

    pub fn len(&self) -> usize {
        self.paras.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paras.len() == 1 && self.paras[0].text.is_empty()
    }

    pub fn start(&self) -> Pos {
        Pos::new(0, 0)
    }

    pub fn end(&self) -> Pos {
        let last = self.paras.len() - 1;
        Pos::new(last, self.paras[last].len())
    }

    pub fn clamp(&self, p: Pos) -> Pos {
        if p.para >= self.paras.len() {
            return self.end();
        }
        let t = &self.paras[p.para].text;
        Pos::new(p.para, text::floor_boundary(t, p.off.min(t.len())))
    }

    /// Replaces paragraphs `range` by `new` (used by undo and the editing engine).
    pub fn splice(&mut self, range: Range<usize>, new: Vec<Arc<Paragraph>>) {
        self.paras.splice(range, new);
        if self.paras.is_empty() {
            self.paras.push(Arc::new(Paragraph::default()));
        }
    }

    /// Plain base text with paragraphs joined by `\n` (no notation).
    pub fn plain_text(&self) -> String {
        let mut s = String::new();
        for (i, p) in self.paras.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(&p.text);
        }
        s
    }

    /// The sub-document covering `range`, as paragraphs (a fragment for the clipboard).
    pub fn fragment(&self, range: Range<Pos>) -> Vec<Paragraph> {
        let (a, b) = (range.start, range.end);
        if a.para == b.para {
            return vec![self.paras[a.para].slice(a.off..b.off)];
        }
        let mut out = Vec::new();
        let first = &self.paras[a.para];
        out.push(first.slice(a.off..first.len()));
        for i in a.para + 1..b.para {
            out.push((*self.paras[i]).clone());
        }
        out.push(self.paras[b.para].slice(0..b.off));
        out
    }

    pub fn check_invariants(&self) -> Result<(), String> {
        for (i, p) in self.paras.iter().enumerate() {
            p.check_invariants().map_err(|e| format!("paragraph {i}: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ruby(a: usize, b: usize, r: &str) -> Span {
        Span::new(a, b, SpanKind::Ruby(r.into()))
    }
    fn emph(a: usize, b: usize) -> Span {
        Span::new(a, b, SpanKind::Emphasis(Mark::Standard))
    }

    #[test]
    fn merges_touching_same_mark() {
        let p = Paragraph::with_spans("強調", vec![emph(0, 3), emph(3, 6)]);
        assert_eq!(p.spans, vec![emph(0, 6)]);
    }

    #[test]
    fn ruby_wins_overlap() {
        let p = Paragraph::with_spans("漢字です", vec![emph(0, 9), ruby(3, 6, "じ")]);
        assert_eq!(p.spans, vec![emph(0, 3), ruby(3, 6, "じ"), emph(6, 9)]);
    }

    #[test]
    fn mark_ruby_becomes_emphasis() {
        let p = Paragraph::with_spans("強", vec![ruby(0, 3, "●")]);
        assert_eq!(p.spans, vec![Span::new(0, 3, SpanKind::Emphasis(Mark::Explicit(ExplicitMark::CircleFilled)))]);
    }

    #[test]
    fn emphasis_split_around_forbidden() {
        let p = Paragraph::with_spans("あ《い", vec![emph(0, 9)]);
        assert_eq!(p.spans, vec![emph(0, 3), emph(6, 9)]);
        let p = Paragraph::with_spans("あ｜い", vec![emph(0, 9)]);
        assert_eq!(p.spans, vec![emph(0, 9)]);
        let m = SpanKind::Emphasis(Mark::Explicit(ExplicitMark::CircleFilled));
        let p = Paragraph::with_spans("あ｜い", vec![Span::new(0, 9, m.clone())]);
        assert_eq!(p.spans, vec![Span::new(0, 3, m.clone()), Span::new(6, 9, m)]);
    }

    #[test]
    fn ruby_with_bad_base_removed() {
        let p = Paragraph::with_spans("あ｜い", vec![ruby(0, 9, "x")]);
        assert!(p.spans.is_empty());
    }

    #[test]
    fn slice_drops_partial_ruby() {
        let p = Paragraph::with_spans("漢字かな", vec![ruby(0, 6, "かんじ"), emph(6, 12)]);
        let s = p.slice(3..9);
        assert_eq!(s.text, "字か");
        assert_eq!(s.spans, vec![emph(3, 6)]);
        let s = p.slice(0..6);
        assert_eq!(s.spans, vec![ruby(0, 6, "かんじ")]);
    }
}
