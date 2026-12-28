//! The editing engine: every text change is a [`replace`], which keeps the
//! spans valid and produces a [`Change`] that can be applied in either
//! direction. Text typed strictly inside a span joins it, text at an edge
//! stays outside, and a ruby that an edit would divide is removed while its
//! base text stays.

use std::ops::Range;
use std::sync::Arc;

use crate::doc::{Document, Mark, Paragraph, Pos, Span, SpanKind, allowed_in_emphasis, allowed_in_ruby_base};
use crate::history::Selection;
use crate::{text, warnings};

/// How inserted content interacts with a span it lands strictly inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertMode {
    /// Typed text or an IME commit: plain text that joins a host span.
    Typed,
    /// Pasted structured content. Pasted into a ruby, it joins the base as
    /// plain text; anywhere else it keeps its own spans.
    Paste,
    /// Keep exactly the fragment's spans, even inside existing emphasis.
    Exact,
}

/// A replacement of a contiguous run of paragraphs. Applying it forward turns
/// `old` into `new`; backward turns `new` into `old`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub start: usize,
    pub old: Vec<Arc<Paragraph>>,
    pub new: Vec<Arc<Paragraph>>,
    edits: TextEdits,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TextEdits {
    Infer,
    Unchanged,
    ConfirmIndent,
    One { first_off: usize, old_last_off: usize, new_last_off: usize },
    Batch(Arc<[Replacement]>),
}

fn holds(doc: &Document, start: usize, paras: &[Arc<Paragraph>]) -> bool {
    doc.paragraphs().get(start..start + paras.len()) == Some(paras)
}

impl Change {
    pub(crate) fn reset(old: &Document, new: &Document, blank: Option<usize>) -> Self {
        if let Some(start) = blank
            && old == new
        {
            let line = old.para_arc(start).clone();
            return Self { start, old: vec![line.clone()], new: vec![line], edits: TextEdits::ConfirmIndent };
        }
        Self::between(0, old.paragraphs().to_vec(), new.paragraphs().to_vec())
    }

    pub(crate) fn between(start: usize, old: Vec<Arc<Paragraph>>, new: Vec<Arc<Paragraph>>) -> Self {
        Self { start, old, new, edits: TextEdits::Infer }
    }

    pub(crate) fn batch(
        start: usize,
        old: Vec<Arc<Paragraph>>,
        new: Vec<Arc<Paragraph>>,
        edits: Vec<Replacement>,
    ) -> Self {
        Self { start, old, new, edits: TextEdits::Batch(edits.into()) }
    }

    pub(crate) fn keep_base(&mut self, source: Range<usize>, base: Range<usize>) {
        let deletions = [base.end..source.end, source.start..base.start];
        self.edits = TextEdits::Batch(
            deletions
                .into_iter()
                .filter(|r| !r.is_empty())
                .map(|r| {
                    let at = Pos::new(self.start, r.start);
                    Replacement { range: at..Pos::new(self.start, r.end), inserted_end: at }
                })
                .collect(),
        );
    }

    /// The original edits, in application order, for mapping carets and notes.
    pub fn replacements(&self) -> impl Iterator<Item = Replacement> + '_ {
        let (one, batch) = match &self.edits {
            TextEdits::Infer => (Some(self.replacement()), &[][..]),
            TextEdits::Unchanged | TextEdits::ConfirmIndent => (None, &[][..]),
            TextEdits::One { first_off, old_last_off, new_last_off } => {
                let a = Pos::new(self.start, *first_off);
                let b = Pos::new(self.start + self.old.len() - 1, *old_last_off);
                let inserted_end = Pos::new(self.start + self.new.len() - 1, *new_last_off);
                (Some(Replacement { range: a..b, inserted_end }), &[][..])
            }
            TextEdits::Batch(edits) => (None, edits.as_ref()),
        };
        one.into_iter().chain(batch.iter().cloned())
    }

    pub(crate) fn inverse(&self) -> Self {
        let edits = match &self.edits {
            TextEdits::Infer => TextEdits::Infer,
            TextEdits::Unchanged => TextEdits::Unchanged,
            TextEdits::ConfirmIndent => TextEdits::ConfirmIndent,
            TextEdits::One { first_off, old_last_off, new_last_off } => {
                TextEdits::One { first_off: *first_off, old_last_off: *new_last_off, new_last_off: *old_last_off }
            }
            TextEdits::Batch(edits) => TextEdits::Batch(edits.iter().rev().map(Replacement::inverse).collect()),
        };
        Self { start: self.start, old: self.new.clone(), new: self.old.clone(), edits }
    }

    /// Applies the change to the document it was made in (or one with the
    /// same paragraphs there).
    pub fn apply(&self, doc: &mut Document) {
        debug_assert!(holds(doc, self.start, &self.old), "change applied to text it was not made in");
        doc.splice(self.start..self.start + self.old.len(), self.new.clone());
    }
    /// Takes the change back out of the document it left.
    pub fn revert(&self, doc: &mut Document) {
        debug_assert!(holds(doc, self.start, &self.new), "change reverted from text it did not leave");
        doc.splice(self.start..self.start + self.new.len(), self.old.clone());
    }
    pub fn is_noop(&self) -> bool {
        !matches!(self.edits, TextEdits::ConfirmIndent) && self.old == self.new
    }
    pub fn delta_paras(&self) -> isize {
        self.new.len() as isize - self.old.len() as isize
    }

    pub(crate) fn map_indent(&self, para: usize) -> Option<usize> {
        if para < self.start {
            return Some(para);
        }
        if para >= self.start + self.old.len() {
            return Some(para - self.old.len() + self.new.len());
        }
        if matches!(self.edits, TextEdits::ConfirmIndent) {
            return None;
        }
        let mut space = Pos::new(para, 0);
        for edit in self.replacements() {
            if edit.range.contains(&space) {
                return None;
            }
            space = edit.map(space, true);
        }
        (space.off == 0).then_some(space.para)
    }

    /// Composes `self` followed by `next` into one change, when the two touch
    /// or overlap (in the coordinates of the document between them).
    pub fn compose(&self, next: &Change) -> Option<Change> {
        let (f1, n1) = (self.start, self.new.len());
        let (f2, o2) = (next.start, next.old.len());
        if f2 > f1 + n1 || f1 > f2 + o2 {
            return None;
        }
        let u0 = f1.min(f2);
        let old = [&next.old[..f1 - u0], &self.old, &next.old[o2.min(f1 + n1 - f2)..]].concat();
        let new = [&self.new[..f2 - u0], &next.new, &self.new[n1.min(f2 + o2 - f1)..]].concat();
        let edits = match (&self.edits, &next.edits) {
            (
                TextEdits::One { first_off, old_last_off, new_last_off: middle },
                TextEdits::One { first_off: a, old_last_off: b, new_last_off },
            ) if f1 + n1 == f2 + 1 && middle == a && a == b && o2 == 1 => {
                TextEdits::One { first_off: *first_off, old_last_off: *old_last_off, new_last_off: *new_last_off }
            }
            _ => TextEdits::Batch(self.replacements().chain(next.replacements()).collect()),
        };
        Some(Change { start: u0, old, new, edits })
    }

    /// The text this change replaced, narrowed from whole paragraphs to
    /// where the text differs, so that positions can be mapped through it.
    /// Where the inserted text repeats its surroundings ("aa" to "aaa") the
    /// difference is placed as late as possible. A change of spans alone
    /// replaces nothing.
    fn replacement(&self) -> Replacement {
        let (old, new, start) = (&self.old, &self.new, self.start);
        let mut i = 0;
        while i + 1 < old.len() && i + 1 < new.len() && old[i].text == new[i].text {
            i += 1;
        }
        let prefix =
            old[..i].iter().map(|p| p.text.len() + 1).sum::<usize>() + text::shared_start(&old[i].text, &new[i].text);
        let mut suffix = 0;
        let (mut io, mut inn) = (old.len(), new.len());
        loop {
            let (o, n) = (&old[io - 1].text, &new[inn - 1].text);
            let k = text::shared_end(o, n);
            suffix += k;
            if k < o.len() || k < n.len() || io == 1 || inn == 1 {
                break;
            }
            suffix += 1;
            io -= 1;
            inn -= 1;
        }
        let (old_len, new_len) = (joined_len(old), joined_len(new));
        let suffix = suffix.min(old_len.min(new_len) - prefix);
        let at = |paras: &[Arc<Paragraph>], x: usize| {
            let (para, off) = locate(paras, x);
            Pos::new(start + para, off)
        };
        Replacement { range: at(old, prefix)..at(old, old_len - suffix), inserted_end: at(new, new_len - suffix) }
    }
}

fn joined_len(paras: &[Arc<Paragraph>]) -> usize {
    paras.iter().map(|p| p.text.len() + 1).sum::<usize>().saturating_sub(1)
}

fn locate(paras: &[Arc<Paragraph>], mut x: usize) -> (usize, usize) {
    for (i, p) in paras.iter().enumerate() {
        if x <= p.text.len() {
            return (i, x);
        }
        x -= p.text.len() + 1;
    }
    unreachable!("offset beyond the paragraphs")
}

/// A replaced stretch of text: the range it covered in the document before,
/// and the end of what replaced it in the document after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<Pos>,
    pub inserted_end: Pos,
}

impl Replacement {
    fn inverse(&self) -> Self {
        Self { range: self.range.start..self.inserted_end, inserted_end: self.range.end }
    }

    /// Maps a position in the document before to the document after.
    /// `after` decides where a position at the insertion point goes.
    pub fn map(&self, p: Pos, after: bool) -> Pos {
        let (range, ins_end) = (&self.range, self.inserted_end);
        let (a, b) = (range.start, range.end);
        if p < a || (p == a && !after) {
            return p;
        }
        if p >= b {
            if p.para == b.para {
                return Pos::new(ins_end.para, ins_end.off + (p.off - b.off));
            }
            let delta = ins_end.para as isize - b.para as isize;
            return Pos::new((p.para as isize + delta) as usize, p.off);
        }
        if after { ins_end } else { a }
    }
}

#[derive(Clone, Debug)]
pub struct Edit {
    pub change: Change,
    pub replaced: Replacement,
}

impl Edit {
    pub(crate) fn confirm_indent(&mut self, provisional: Option<usize>) {
        if let Some(p) = provisional
            && matches!(self.change.edits, TextEdits::Unchanged)
            && self.replaced.range.contains(&Pos::new(p, 0))
        {
            self.change.edits = TextEdits::ConfirmIndent;
        }
    }
}

fn shift(spans: &[Span], by: usize) -> impl Iterator<Item = Span> + '_ {
    spans.iter().map(move |s| Span::new(s.start + by, s.end + by, s.kind.clone()))
}

/// Replaces `range` with `frag` (one or more paragraphs; `[""]` for a pure
/// deletion, `["", ""]` for a paragraph break), keeping the spans valid.
pub fn replace(doc: &mut Document, range: Range<Pos>, frag: &[Paragraph], mode: InsertMode) -> Edit {
    let (a, b) = if range.start <= range.end { (range.start, range.end) } else { (range.end, range.start) };
    replace_at(doc, doc.clamp(a)..doc.clamp(b), frag, mode)
}

// During a batch, a mark just inserted to the right may have joined the
// final grapheme. The original match still ends at the same UTF-8 byte.
pub(crate) fn replace_at(doc: &mut Document, range: Range<Pos>, frag: &[Paragraph], mode: InsertMode) -> Edit {
    let (a, b) = (range.start, range.end);
    assert!(!frag.is_empty(), "even a deletion inserts one empty paragraph");
    let pa = doc.para(a.para);
    let pb = doc.para(b.para);
    let same = a.para == b.para;
    let multi = frag.len() > 1;
    let ins_nonempty = multi || !frag[0].is_empty();

    let host: Option<&Span> = if same && mode != InsertMode::Exact {
        pa.spans.iter().find(|s| {
            if a.off == b.off {
                s.start < a.off && a.off < s.end
            } else {
                s.start <= a.off && b.off <= s.end && !(s.start == a.off && s.end == b.off)
            }
        })
    } else {
        None
    };

    let mut left_spans: Vec<Span> = Vec::new();
    for s in &pa.spans {
        if Some(s) == host {
            continue;
        }
        if s.end <= a.off {
            left_spans.push(s.clone());
        } else if s.start < a.off {
            if s.kind.is_ruby() && ins_nonempty {
                continue;
            }
            left_spans.push(Span::new(s.start, a.off, s.kind.clone()));
        }
    }
    let mut right_spans: Vec<Span> = Vec::new();
    for s in &pb.spans {
        if Some(s) == host {
            continue;
        }
        if s.start >= b.off {
            right_spans.push(Span::new(s.start - b.off, s.end - b.off, s.kind.clone()));
        } else if s.end > b.off {
            if s.kind.is_ruby() && ins_nonempty {
                continue;
            }
            right_spans.push(Span::new(0, s.end - b.off, s.kind.clone()));
        }
    }

    let keep_spans = mode != InsertMode::Typed && !host.is_some_and(|s| s.kind.is_ruby());
    let n = frag.len();
    let mut new_paras: Vec<Paragraph> = Vec::with_capacity(n);
    for (i, fp) in frag.iter().enumerate() {
        let prefix = if i == 0 { a.off } else { 0 };
        let suffix = if i == n - 1 { pb.len() - b.off } else { 0 };
        let mut text = String::with_capacity(prefix + fp.len() + suffix);
        let mut spans: Vec<Span> = Vec::new();
        if i == 0 {
            text.push_str(&pa.text[..a.off]);
            spans.extend(left_spans.iter().cloned());
        }
        text.push_str(&fp.text);
        let own = if keep_spans { fp.spans.as_slice() } else { &[] };
        spans.extend(shift(own, prefix));
        let ins_end = prefix + fp.len();
        if i == n - 1 {
            text.push_str(&pb.text[b.off..]);
            spans.extend(shift(&right_spans, ins_end));
        }
        if let Some(h) = host {
            let h_right_len = h.end - b.off;
            match &h.kind {
                SpanKind::Ruby(r) => {
                    if !multi {
                        let start = h.start;
                        let end = ins_end + h_right_len;
                        if text[start..end].chars().all(allowed_in_ruby_base) {
                            spans.push(Span::new(start, end, SpanKind::Ruby(r.clone())));
                        }
                    }
                }
                SpanKind::Emphasis(_) => {
                    let start = if i == 0 { h.start } else { 0 };
                    let end = if i == n - 1 { ins_end + h_right_len } else { ins_end };
                    Span::new(start, end, h.kind.clone())
                        .fill_gaps(own.iter().map(|s| prefix + s.start..prefix + s.end), &mut spans);
                }
            }
        }
        new_paras.push(Paragraph::with_spans(text, spans));
    }

    let old: Vec<Arc<Paragraph>> = doc.paragraphs()[a.para..=b.para].to_vec();
    let new: Vec<Arc<Paragraph>> = new_paras.into_iter().map(Arc::new).collect();
    let inserted_end = Pos::new(a.para + n - 1, if n == 1 { a.off } else { 0 } + frag[n - 1].text.len());
    let edits = if b == inserted_end && old.iter().zip(&new).all(|(o, n)| o.text == n.text) {
        TextEdits::Unchanged
    } else {
        TextEdits::One { first_off: a.off, old_last_off: b.off, new_last_off: inserted_end.off }
    };
    let change = Change { start: a.para, old, new, edits };
    change.apply(doc);
    Edit { change, replaced: Replacement { range: a..b, inserted_end } }
}

/// Inserts typed plain text (may contain `\n`).
pub fn insert_text(doc: &mut Document, range: Range<Pos>, s: &str) -> Edit {
    let frag: Vec<Paragraph> = s.split('\n').map(Paragraph::new).collect();
    replace(doc, range, &frag, InsertMode::Typed)
}

fn set_spans(doc: &mut Document, para: usize, spans: Vec<Span>) -> Change {
    let old = doc.para_arc(para).clone();
    let p = Paragraph::with_spans(old.text.clone(), spans);
    let change = Change { start: para, old: vec![old], new: vec![Arc::new(p)], edits: TextEdits::Unchanged };
    change.apply(doc);
    change
}

fn without_emphasis(spans: &[Span], range: &Range<usize>) -> Vec<Span> {
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        if span.kind.is_ruby() {
            out.push(span.clone());
        } else {
            span.fill_gaps(std::iter::once(range.clone()), &mut out);
        }
    }
    out
}

/// Why a ruby or emphasis command is disabled (shown to the user).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpanCommandError {
    MultipleParagraphs,
    CutsThroughRuby,
    ForbiddenCharacter,
    NoSelection,
    InvalidRuby,
}

impl SpanCommandError {
    pub fn key(&self) -> &'static str {
        match self {
            Self::MultipleParagraphs => "ruby.err.multiple_paragraphs",
            Self::CutsThroughRuby => "ruby.err.cuts_through",
            Self::ForbiddenCharacter => "ruby.err.forbidden",
            Self::NoSelection => "ruby.err.select_first",
            Self::InvalidRuby => "ruby.err.invalid",
        }
    }
}

/// Where the ruby popover applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RubyTarget {
    pub para: usize,
    pub range: Range<usize>,
    pub existing: Option<String>,
}

pub fn ruby_target(doc: &Document, sel: Range<Pos>) -> Result<RubyTarget, SpanCommandError> {
    let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
    if a.para != b.para {
        return Err(SpanCommandError::MultipleParagraphs);
    }
    let p = doc.para(a.para);
    if a.off == b.off {
        let off = a.off;
        if let Some(s) = p.spans.iter().find(|s| s.kind.is_ruby() && s.start <= off && off <= s.end)
            && let SpanKind::Ruby(r) = &s.kind
        {
            return Ok(RubyTarget { para: a.para, range: s.range(), existing: Some(r.clone()) });
        }
        let before = &p.text[..off];
        let mut start = off;
        for (i, c) in before.char_indices().rev() {
            if !text::is_kanji(c) || p.spans.iter().any(|s| s.kind.is_ruby() && s.start <= i && i < s.end) {
                break;
            }
            start = i;
        }
        if start == off {
            return Err(SpanCommandError::NoSelection);
        }
        return Ok(RubyTarget { para: a.para, range: start..off, existing: None });
    }
    let r = a.off..b.off;
    for s in &p.spans {
        if s.kind.is_ruby() && s.start < r.end && r.start < s.end && !(r.start <= s.start && s.end <= r.end) {
            return Err(SpanCommandError::CutsThroughRuby);
        }
    }
    if !p.text[r.clone()].chars().all(allowed_in_ruby_base) {
        return Err(SpanCommandError::ForbiddenCharacter);
    }
    let existing = p.spans.iter().find(|s| s.range() == r).and_then(|s| match &s.kind {
        SpanKind::Ruby(t) => Some(t.clone()),
        _ => None,
    });
    Ok(RubyTarget { para: a.para, range: r, existing })
}

/// Applies (or with empty `ruby`, removes) ruby over a target.
pub fn apply_ruby(doc: &mut Document, target: &RubyTarget, ruby: &str) -> Result<Change, SpanCommandError> {
    let p = doc.para(target.para);
    let r = text::floor_boundary(&p.text, target.range.start)..text::ceil_boundary(&p.text, target.range.end);
    if !p.text[r.clone()].chars().all(allowed_in_ruby_base) {
        return Err(SpanCommandError::ForbiddenCharacter);
    }
    let ruby = ruby.trim_matches(['\n', '\r']);
    let mut spans: Vec<Span> =
        p.spans.iter().filter(|s| !(s.kind.is_ruby() && r.start <= s.start && s.end <= r.end)).cloned().collect();
    if ruby.is_empty() {
        return Ok(set_spans(doc, target.para, spans));
    }
    if !crate::doc::valid_ruby_text(ruby) {
        return Err(SpanCommandError::InvalidRuby);
    }
    spans = without_emphasis(&spans, &r);
    spans.push(Span::new(r.start, r.end, SpanKind::Ruby(ruby.to_string())));
    Ok(set_spans(doc, target.para, spans))
}

#[derive(Clone, Debug, Default)]
pub struct EmphasisOutcome {
    pub changes: Vec<Change>,
    /// Characters carrying ruby were left out; the UI shows a notice.
    pub skipped_ruby: bool,
}

/// Toggles emphasis over a selection: one decision for the whole
/// selection, applied paragraph by paragraph.
pub fn toggle_emphasis(doc: &mut Document, sel: Range<Pos>) -> EmphasisOutcome {
    change_emphasis(doc, sel, None)
}

fn change_emphasis(doc: &mut Document, sel: Range<Pos>, mark: Option<Mark>) -> EmphasisOutcome {
    let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
    let mut out = EmphasisOutcome::default();
    let mut parts = Vec::new();
    let mut remove = mark.is_none();
    for para in a.para..=b.para {
        let p = doc.para(para);
        let start = if para == a.para { text::ceil_boundary(&p.text, a.off) } else { 0 };
        let end = if para == b.para { text::floor_boundary(&p.text, b.off) } else { p.len() };
        if start >= end {
            continue;
        }
        let overlaps = p.spans.iter().filter(|s| s.start < end && start < s.end);
        out.skipped_ruby |= overlaps.clone().any(|s| s.kind.is_ruby());
        let blockers = overlaps.filter(|s| mark.is_none() || s.kind.is_ruby());
        let mut additions = Vec::new();
        let kind = SpanKind::Emphasis(mark.unwrap_or(Mark::Standard));
        Span::new(start, end, kind).fill_gaps(blockers.map(Span::range), &mut additions);
        if remove
            && additions.iter().any(|gap| {
                text::graphemes(&p.text[gap.range()])
                    .any(|(_, g)| g.chars().all(|c| allowed_in_emphasis(c, Mark::Standard)))
            })
        {
            remove = false;
        }
        parts.push((para, start..end, additions));
    }
    for (para, range, additions) in parts {
        let p = doc.para(para);
        let mut spans = if remove || mark.is_some() { without_emphasis(&p.spans, &range) } else { p.spans.clone() };
        if !remove {
            spans.extend(additions);
        }
        out.changes.push(set_spans(doc, para, spans));
    }
    out
}

fn emphasis_at(doc: &Document, caret: Pos) -> Option<&Span> {
    doc.para(caret.para).spans.iter().find(|s| !s.kind.is_ruby() && s.start <= caret.off && caret.off <= s.end)
}

pub fn remove_emphasis_at(doc: &mut Document, caret: Pos) -> Option<Change> {
    let s = emphasis_at(doc, caret)?;
    let spans = doc.para(caret.para).spans.iter().filter(|x| *x != s).cloned().collect();
    Some(set_spans(doc, caret.para, spans))
}

/// Gives `mark` to the selection, or with an empty selection to the span at
/// the caret.
pub fn set_emphasis_mark(doc: &mut Document, sel: Range<Pos>, mark: Mark) -> EmphasisOutcome {
    let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
    let mut out = EmphasisOutcome::default();
    if a == b {
        if let Some(s) = emphasis_at(doc, a) {
            let spans = doc
                .para(a.para)
                .spans
                .iter()
                .map(|x| if x == s { Span::new(x.start, x.end, SpanKind::Emphasis(mark)) } else { x.clone() })
                .collect();
            out.changes.push(set_spans(doc, a.para, spans));
        }
        return out;
    }
    change_emphasis(doc, a..b, Some(mark))
}

/// Returns the changes, one per paragraph changed, and `sel` mapped through
/// them (a selection keeps an indent added at its edges inside it).
pub fn format_indentation(
    doc: &mut Document,
    paras: Range<usize>,
    suppressing: &[char],
    sel: Selection,
) -> (Vec<Change>, Selection) {
    let checks = warnings::Checks { indent: Some(suppressing.to_vec()), ..Default::default() };
    warnings::apply(doc, &warnings::document_warnings(doc, paras, &checks), sel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ExplicitMark;
    use crate::notation::{read_paragraph, write_paragraph};

    fn doc(s: &str) -> Document {
        crate::notation::read_document(s)
    }
    fn p0(d: &Document) -> String {
        write_paragraph(d.para(0))
    }
    fn pos(off: usize) -> Pos {
        Pos::new(0, off)
    }

    #[test]
    fn format_indentation_maps_the_selection() {
        let mut d = doc("x\n\u{3000}「x」");
        let end = Pos::new(1, "\u{3000}「x」".len());
        let (ch, sel) = format_indentation(&mut d, 0..2, &['「'], Selection::caret(end));
        assert_eq!(ch.len(), 2);
        assert_eq!(sel, Selection::caret(Pos::new(1, "「x」".len())));
        assert_eq!(d.clamp(sel.head), sel.head);
        let mut d = doc("a\nb");
        let (_, sel) = format_indentation(&mut d, 0..2, &[], Selection::caret(Pos::new(1, 0)));
        assert_eq!(sel, Selection::caret(Pos::new(1, 3)));
        let mut d = doc("a\nb");
        let (_, sel) = format_indentation(&mut d, 0..2, &[], Selection::new(Pos::new(1, 1), Pos::new(0, 0)));
        assert_eq!(sel, Selection::new(Pos::new(1, 4), Pos::new(0, 0)));
    }

    #[test]
    fn insert_strictly_inside() {
        let mut d = doc("｜漢字《かんじ》");
        insert_text(&mut d, pos(3)..pos(3), "の");
        assert_eq!(p0(&d), "｜漢の字《かんじ》");
        let mut d = doc("《《強調》》");
        insert_text(&mut d, pos(3)..pos(3), "い");
        assert_eq!(p0(&d), "《《強い調》》");
    }

    #[test]
    fn insert_at_edges_stays_outside() {
        let mut d = doc("｜漢字《かんじ》");
        insert_text(&mut d, pos(0)..pos(0), "あ");
        insert_text(&mut d, pos(9)..pos(9), "い");
        assert_eq!(p0(&d), "あ｜漢字《かんじ》い");
        let mut d = doc("《《強調》》");
        insert_text(&mut d, pos(6)..pos(6), "だ");
        assert_eq!(p0(&d), "《《強調》》だ");
    }

    #[test]
    fn insert_forbidden_char() {
        let mut d = doc("｜漢字《かんじ》");
        insert_text(&mut d, pos(3)..pos(3), "｜");
        assert_eq!(d.para(0).text, "漢｜字");
        assert!(d.para(0).spans.is_empty());
        let mut d = doc("《《強調》》");
        insert_text(&mut d, pos(3)..pos(3), "《");
        assert_eq!(p0(&d), "《《強》》｜《《《調》》");
    }

    #[test]
    fn delete_part_and_all() {
        let mut d = doc("｜漢字《かんじ》");
        insert_text(&mut d, pos(3)..pos(6), "");
        assert_eq!(p0(&d), "｜漢《かんじ》");
        insert_text(&mut d, pos(0)..pos(3), "");
        assert_eq!(p0(&d), "");
        let mut d = doc("《《強調》》");
        insert_text(&mut d, pos(0)..pos(3), "");
        assert_eq!(p0(&d), "《《調》》");
        let mut d = doc("｜漢字《かんじ》です");
        insert_text(&mut d, pos(3)..pos(9), "");
        assert_eq!(p0(&d), "｜漢《かんじ》す");
    }

    #[test]
    fn paragraph_break_inside() {
        let mut d = doc("｜漢字《かんじ》");
        insert_text(&mut d, pos(3)..pos(3), "\n");
        assert_eq!(d.len(), 2);
        assert_eq!(d.para(0).text, "漢");
        assert_eq!(d.para(1).text, "字");
        assert!(d.para(0).spans.is_empty() && d.para(1).spans.is_empty());
        let mut d = doc("《《強調》》");
        insert_text(&mut d, pos(3)..pos(3), "\n");
        assert_eq!(write_paragraph(d.para(0)), "《《強》》");
        assert_eq!(write_paragraph(d.para(1)), "《《調》》");
    }

    #[test]
    fn join_merges_emphasis() {
        let mut d = doc("《《強》》\n《《調》》");
        insert_text(&mut d, Pos::new(0, 3)..Pos::new(1, 0), "");
        assert_eq!(d.len(), 1);
        assert_eq!(p0(&d), "《《強調》》");
        let mut d = doc("｜漢《かん》\n｜字《じ》");
        insert_text(&mut d, Pos::new(0, 3)..Pos::new(1, 0), "");
        assert_eq!(p0(&d), "｜漢《かん》｜字《じ》");
    }

    #[test]
    fn replace_partly_overlapping() {
        let mut d = doc("｜漢字《かんじ》です");
        insert_text(&mut d, pos(3)..pos(9), "x");
        assert_eq!(p0(&d), "漢xす");
        let mut d = doc("《《強調》》です");
        insert_text(&mut d, pos(3)..pos(9), "x");
        assert_eq!(p0(&d), "《《強》》xす");
    }

    #[test]
    fn paste_inside() {
        let frag = vec![read_paragraph("｜東京《とうきょう》と《《強》》")];
        let mut d = doc("｜漢字《かんじ》");
        replace(&mut d, pos(3)..pos(3), &frag, InsertMode::Paste);
        assert_eq!(p0(&d), "｜漢東京と強字《かんじ》");
        let mut d = doc("《《強調》》");
        replace(&mut d, pos(3)..pos(3), &frag, InsertMode::Paste);
        assert_eq!(p0(&d), "《《強》》｜東京《とうきょう》《《と強調》》");
        let frag = vec![read_paragraph("｜点《●》")];
        let mut d = doc("《《強調》》");
        replace(&mut d, pos(3)..pos(3), &frag, InsertMode::Paste);
        assert_eq!(p0(&d), "《《強》》｜点《●》《《調》》");
    }

    #[test]
    fn replace_inside_keeps_reading() {
        let mut d = doc("｜漢字《かんじ》");
        insert_text(&mut d, pos(0)..pos(3), "感");
        assert_eq!(p0(&d), "｜感字《かんじ》");
        let mut d = doc("｜漢字《かんじ》");
        insert_text(&mut d, pos(0)..pos(6), "感");
        assert_eq!(p0(&d), "感");
    }

    #[test]
    fn undo_change_round_trip() {
        let mut d = doc("abc\ndef");
        let before = d.clone();
        let e = insert_text(&mut d, Pos::new(0, 1)..Pos::new(1, 1), "X\nY");
        e.change.revert(&mut d);
        assert_eq!(d, before);
        e.change.apply(&mut d);
        assert_eq!(d.plain_text(), "aX\nYef");
    }

    #[test]
    fn compose_changes() {
        let mut d = doc("abc");
        let base = d.clone();
        let e1 = insert_text(&mut d, pos(3)..pos(3), "d");
        let e2 = insert_text(&mut d, pos(4)..pos(4), "\ne");
        let c = e1.change.compose(&e2.change).unwrap();
        let mut d2 = base.clone();
        c.apply(&mut d2);
        assert_eq!(d2, d);
        c.revert(&mut d2);
        assert_eq!(d2, base);
    }

    #[test]
    fn grouped_typing_shifts_the_original_occurrences_once() {
        let mut d = doc("雨雨");
        let a = insert_text(&mut d, pos(0)..pos(0), "雨");
        let b = insert_text(&mut d, pos(3)..pos(3), "雨");
        let group = a.change.compose(&b.change).unwrap();
        assert_eq!(group.replacements().count(), 1);
        let forward = group.replacements().next().unwrap();
        let backward = group.inverse().replacements().next().unwrap();
        for n in [3, 6] {
            assert_eq!(forward.map(pos(n), false), pos(n + 6));
            assert_eq!(backward.map(pos(n + 6), false), pos(n));
        }
    }

    #[test]
    fn ruby_commands() {
        let mut d = doc("東京へ");
        let t = ruby_target(&d, pos(6)..pos(6)).unwrap();
        assert_eq!(t.range, 0..6);
        apply_ruby(&mut d, &t, "とうきょう").unwrap();
        assert_eq!(p0(&d), "｜東京《とうきょう》へ");
        let t = ruby_target(&d, pos(3)..pos(3)).unwrap();
        assert_eq!(t.existing.as_deref(), Some("とうきょう"));
        apply_ruby(&mut d, &t, "").unwrap();
        assert_eq!(p0(&d), "東京へ");
        assert_eq!(ruby_target(&d, pos(9)..pos(9)), Err(SpanCommandError::NoSelection));
        let mut d = doc("｜東京《とうきょう》へ");
        assert_eq!(ruby_target(&d, pos(3)..pos(9)), Err(SpanCommandError::CutsThroughRuby));
        let t = ruby_target(&d, pos(0)..pos(9)).unwrap();
        apply_ruby(&mut d, &t, "とうきょうへ").unwrap();
        assert_eq!(p0(&d), "｜東京へ《とうきょうへ》");
        let d = doc("あ｜い");
        assert_eq!(ruby_target(&d, pos(0)..pos(9)), Err(SpanCommandError::ForbiddenCharacter));
        let mut d = doc("《《強調》》");
        let t = ruby_target(&d, pos(0)..pos(3)).unwrap();
        apply_ruby(&mut d, &t, "きょう").unwrap();
        assert_eq!(p0(&d), "｜強《きょう》《《調》》");
    }

    #[test]
    fn a_mark_on_part_of_a_cluster_replaces_its_emphasis() {
        let mut d = doc("《《a\u{301}》》");
        let target = RubyTarget { para: 0, range: 0..1, existing: None };
        apply_ruby(&mut d, &target, "●").unwrap();
        let mark = ExplicitMark::from_ruby_text("●").unwrap();
        assert_eq!(d.para(0).spans, [Span::new(0, 3, SpanKind::Emphasis(Mark::Explicit(mark)))]);
    }

    #[test]
    fn emphasis_toggle_over_literal_brackets_ignores_only_ineligible_clusters() {
        let mut d = doc("｜《遠い空》が見たい。");
        let before = d.clone();
        let range = pos(0)..d.end();
        assert!(!toggle_emphasis(&mut d, range.clone()).skipped_ruby);
        assert_eq!(d.para(0).spans.len(), 2);
        toggle_emphasis(&mut d, range);
        assert_eq!(d, before);
    }

    #[test]
    fn emphasis_toggle() {
        let mut d = doc("強調する");
        let o = toggle_emphasis(&mut d, pos(0)..pos(6));
        assert!(!o.skipped_ruby);
        assert_eq!(p0(&d), "《《強調》》する");
        toggle_emphasis(&mut d, pos(0)..pos(6));
        assert_eq!(p0(&d), "強調する");
        let mut d = doc("｜強《●》調");
        toggle_emphasis(&mut d, pos(0)..pos(6));
        assert_eq!(p0(&d), "｜強《●》《《調》》");
        let mut d = doc("《《強調》》\n普通");
        toggle_emphasis(&mut d, Pos::new(0, 0)..Pos::new(1, 6));
        assert_eq!(crate::notation::write_document(&d), "《《強調》》\n《《普通》》\n");
        let mut d = doc("｜漢《かん》字");
        let o = toggle_emphasis(&mut d, pos(0)..pos(6));
        assert!(o.skipped_ruby);
        assert_eq!(p0(&d), "｜漢《かん》《《字》》");
        remove_emphasis_at(&mut d, pos(4)).unwrap();
        assert_eq!(p0(&d), "｜漢《かん》字");
        let mut d = doc("《《強調》》");
        set_emphasis_mark(&mut d, pos(3)..pos(3), Mark::Explicit(ExplicitMark::TriangleOpen));
        assert_eq!(p0(&d), "｜強調《△》");
    }

    fn replacement_of(text: &str, range: Range<Pos>, ins: &str) -> Replacement {
        let mut d = Document::from_plain(text);
        insert_text(&mut d, range, ins).change.replacement()
    }

    #[test]
    fn replacement_narrows_to_the_differing_text() {
        let p = Pos::new;
        let r = replacement_of("一二\n三四五\n六", p(1, 3)..p(1, 3), "あい");
        assert_eq!(r, Replacement { range: p(1, 3)..p(1, 3), inserted_end: p(1, 9) });
        assert_eq!(r.map(p(1, 6), false), p(1, 12));
        assert_eq!(r.map(p(1, 3), false), p(1, 3));
        assert_eq!(r.map(p(1, 3), true), p(1, 9));
        assert_eq!(r.map(p(2, 3), false), p(2, 3));
        let r = replacement_of("一二\n三四五\n六", p(1, 3)..p(1, 3), "\n");
        assert_eq!(r.map(p(1, 6), false), p(2, 3));
        assert_eq!(r.map(p(2, 0), false), p(3, 0));
        assert_eq!(r.map(p(0, 6), false), p(0, 6));
        let r = replacement_of("一二\n三四五\n六", p(0, 3)..p(1, 6), "");
        assert_eq!(r.range, p(0, 3)..p(1, 6));
        assert_eq!(r.map(p(1, 3), false), p(0, 3));
        assert_eq!(r.map(p(1, 9), false), p(0, 6));
        assert_eq!(r.map(p(2, 3), false), p(1, 3));
        let r = replacement_of("一二三", p(0, 3)..p(0, 6), "二");
        assert!(r.range.is_empty());
        assert_eq!(r.map(p(0, 3), false), p(0, 3));
        assert_eq!(r.map(p(0, 6), false), p(0, 6));
        let r = replacement_of("ああ", p(0, 0)..p(0, 0), "あ");
        assert_eq!(r, Replacement { range: p(0, 6)..p(0, 6), inserted_end: p(0, 9) });
    }

    #[test]
    fn a_change_of_spans_replaces_no_text() {
        let mut d = doc("強調する");
        let c = toggle_emphasis(&mut d, Pos::new(0, 0)..Pos::new(0, 6)).changes.remove(0);
        let r = c.replacement();
        assert!(r.range.is_empty());
        assert_eq!(r.map(Pos::new(0, 9), false), Pos::new(0, 9));
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    fn text() -> impl Strategy<Value = String> {
        prop::collection::vec(prop_oneof![Just("a"), Just("あ"), Just("\n"), Just("e\u{301}")], 0..10)
            .prop_map(|v| v.concat())
    }

    fn pos_at(d: &Document, mut x: usize) -> Pos {
        for (i, p) in d.paragraphs().iter().enumerate() {
            if x <= p.text.len() {
                return Pos::new(i, x);
            }
            x -= p.text.len() + 1;
        }
        unreachable!()
    }
    fn offset_of(d: &Document, p: Pos) -> usize {
        d.paragraphs()[..p.para].iter().map(|q| q.text.len() + 1).sum::<usize>() + p.off
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]

        #[test]
        fn replacement_describes_the_edit(t in text(), a in 0usize..40, b in 0usize..40, ins in text()) {
            let before = Document::from_plain(&t);
            let (a, b) = (t.floor_char_boundary(a.min(b)), t.floor_char_boundary(a.max(b)));
            let mut after = before.clone();
            let e = insert_text(&mut after, pos_at(&before, a)..pos_at(&before, b), &ins);
            let r = e.change.replacement();
            let (o, n) = (before.plain_text(), after.plain_text());
            let (ra, rb, ie) = (offset_of(&before, r.range.start), offset_of(&before, r.range.end), offset_of(&after, r.inserted_end));
            prop_assert!(ra <= rb && ra <= ie);
            prop_assert_eq!(&o[..ra], &n[..ra]);
            prop_assert_eq!(&o[rb..], &n[ie..]);
            for x in (0..=o.len()).filter(|&x| o.is_char_boundary(x)) {
                let p = pos_at(&before, x);
                let m = offset_of(&after, r.map(p, false));
                if x <= ra {
                    prop_assert_eq!(m, x);
                } else if x >= rb {
                    prop_assert_eq!(&n[m..], &o[x..]);
                } else {
                    prop_assert_eq!(m, ra);
                }
                if p.para < e.change.start || p.para >= e.change.start + e.change.old.len() {
                    prop_assert_eq!(r.map(p, false), e.replaced.map(p, false));
                }
            }
        }
    }
}
