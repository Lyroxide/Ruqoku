//! The editing engine: every text change is a [`replace`] that follows the
//! span rules of §5.1 ("How edits affect spans"), and produces a [`Change`]
//! that can be applied in either direction.

use std::ops::Range;
use std::sync::Arc;

use crate::doc::{Document, Mark, Paragraph, Pos, Span, SpanKind, allowed_in_ruby_base};
use crate::history::Selection;
use crate::text;

/// How inserted content interacts with a span it lands strictly inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertMode {
    /// Typed text or an IME commit: plain text that joins a host span.
    Typed,
    /// Pasted structured content: §5.1 "Paste inside".
    Paste,
}

/// A replacement of a contiguous run of paragraphs. Applying it forward turns
/// `old` into `new`; backward turns `new` into `old`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub start: usize,
    pub old: Vec<Arc<Paragraph>>,
    pub new: Vec<Arc<Paragraph>>,
}

/// Whether `doc` has `paras` from paragraph `start`.
fn holds(doc: &Document, start: usize, paras: &[Arc<Paragraph>]) -> bool {
    doc.paragraphs()
        .get(start..start + paras.len())
        .is_some_and(|have| have.iter().zip(paras).all(|(a, b)| Arc::ptr_eq(a, b) || a == b))
}

impl Change {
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
        self.old.len() == self.new.len() && self.old.iter().zip(&self.new).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
    }
    pub fn delta_paras(&self) -> isize {
        self.new.len() as isize - self.old.len() as isize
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
        let u1 = (f1 + n1).max(f2 + o2);
        let mid = |i: usize| -> Arc<Paragraph> {
            if i >= f2 && i < f2 + o2 { next.old[i - f2].clone() } else { self.new[i - f1].clone() }
        };
        let mut old = Vec::new();
        for i in u0..f1 {
            old.push(mid(i));
        }
        old.extend(self.old.iter().cloned());
        for i in f1 + n1..u1 {
            old.push(mid(i));
        }
        let mut new = Vec::new();
        for i in u0..f2 {
            new.push(mid(i));
        }
        new.extend(next.new.iter().cloned());
        for i in f2 + o2..u1 {
            new.push(mid(i));
        }
        Some(Change { start: u0, old, new })
    }

    /// The text this change replaced, narrowed from whole paragraphs to
    /// where the text differs, so that positions can be mapped through it.
    /// Where the inserted text repeats its surroundings ("aa" to "aaa") the
    /// difference is placed as late as possible. A change of spans alone
    /// replaces nothing.
    pub fn replacement(&self) -> Replacement {
        let (old, new, start) = (&self.old, &self.new, self.start);
        // Whole paragraphs inserted or removed; the engine does not make these.
        if old.is_empty() || new.is_empty() {
            let at = Pos::new(start, 0);
            return Replacement {
                range: at..Pos::new(start + old.len(), 0),
                inserted_end: Pos::new(start + new.len(), 0),
            };
        }
        // The texts are read as old and new paragraphs joined by line feeds;
        // the difference lies between their common prefix and suffix.
        let mut i = 0;
        while i + 1 < old.len() && i + 1 < new.len() && old[i].text == new[i].text {
            i += 1;
        }
        let prefix =
            old[..i].iter().map(|p| p.text.len() + 1).sum::<usize>() + common_prefix(&old[i].text, &new[i].text);
        let mut suffix = 0;
        let (mut io, mut inn) = (old.len(), new.len());
        loop {
            let (o, n) = (&old[io - 1].text, &new[inn - 1].text);
            let k = common_suffix(o, n);
            suffix += k;
            if k < o.len() || k < n.len() || io == 1 || inn == 1 {
                break;
            }
            // Whole paragraphs alike: the line feed before them is shared too.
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

/// The length of paragraphs' texts joined by line feeds.
fn joined_len(paras: &[Arc<Paragraph>]) -> usize {
    paras.iter().map(|p| p.text.len() + 1).sum::<usize>().saturating_sub(1)
}

/// The paragraph and offset of byte `x` of paragraphs' texts joined by line feeds.
fn locate(paras: &[Arc<Paragraph>], mut x: usize) -> (usize, usize) {
    for (i, p) in paras.iter().enumerate() {
        if x <= p.text.len() {
            return (i, x);
        }
        x -= p.text.len() + 1;
    }
    unreachable!("offset beyond the paragraphs")
}

/// The bytes `a` and `b` share at their start, ending on a character boundary.
fn common_prefix(a: &str, b: &str) -> usize {
    let mut n = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(n) {
        n -= 1;
    }
    n
}

/// The bytes `a` and `b` share at their end, starting on a character boundary.
fn common_suffix(a: &str, b: &str) -> usize {
    let mut n = a.bytes().rev().zip(b.bytes().rev()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(a.len() - n) {
        n -= 1;
    }
    n
}

/// A replaced stretch of text: the range it covered in the document before,
/// and the end of what replaced it in the document after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<Pos>,
    pub inserted_end: Pos,
}

impl Replacement {
    /// Maps a position in the document before to the document after.
    /// `after` decides where a position at the insertion point goes.
    pub fn map(&self, p: Pos, after: bool) -> Pos {
        map_pos(p, &self.range, self.inserted_end, after)
    }
}

/// The result of an edit.
#[derive(Clone, Debug)]
pub struct Edit {
    pub change: Change,
    /// The replaced range, in the document before the edit.
    pub range: Range<Pos>,
    /// End of the inserted content, in the document after the edit.
    pub inserted_end: Pos,
}

impl Edit {
    /// Maps a position through this edit. `after` decides where a position at
    /// the insertion point goes.
    pub fn map(&self, p: Pos, after: bool) -> Pos {
        map_pos(p, &self.range, self.inserted_end, after)
    }
}

fn map_pos(p: Pos, range: &Range<Pos>, ins_end: Pos, after: bool) -> Pos {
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
    // Inside the replaced range.
    if after { ins_end } else { a }
}

fn shift(spans: &[Span], by: usize) -> impl Iterator<Item = Span> + '_ {
    spans.iter().map(move |s| Span::new(s.start + by, s.end + by, s.kind.clone()))
}

/// Replaces `range` with `frag` (one or more paragraphs; `[""]` for a pure
/// deletion, `["", ""]` for a paragraph break) following the span rules of §5.1.
pub fn replace(doc: &mut Document, range: Range<Pos>, frag: &[Paragraph], mode: InsertMode) -> Edit {
    let (a, b) = if range.start <= range.end { (range.start, range.end) } else { (range.end, range.start) };
    let a = doc.clamp(a);
    let b = doc.clamp(b);
    let frag: Vec<Paragraph> = if frag.is_empty() { vec![Paragraph::default()] } else { frag.to_vec() };
    let pa = doc.para(a.para).clone();
    let pb = doc.para(b.para).clone();
    let same = a.para == b.para;
    let ins_len: usize = frag.iter().map(|p| p.text.len()).sum::<usize>() + frag.len() - 1;
    let ins_nonempty = ins_len > 0;
    let multi = frag.len() > 1;

    // The host: a span the edit lands inside (§5.1 "Insert text strictly inside",
    // "Delete part of the text").
    let host: Option<Span> = if same {
        pa.spans
            .iter()
            .find(|s| {
                if a.off == b.off {
                    s.start < a.off && a.off < s.end
                } else {
                    s.start <= a.off && b.off <= s.end && !(s.start == a.off && s.end == b.off)
                }
            })
            .cloned()
    } else {
        None
    };

    // Left and right remainders with their spans clipped.
    let mut left_spans: Vec<Span> = Vec::new();
    for s in &pa.spans {
        if Some(s) == host.as_ref() {
            continue;
        }
        if s.end <= a.off {
            left_spans.push(s.clone());
        } else if s.start < a.off {
            // Partial overlap from the left.
            if s.kind.is_ruby() && ins_nonempty {
                continue; // "Replace a range that partly overlaps the span": ruby removed.
            }
            left_spans.push(Span::new(s.start, a.off, s.kind.clone()));
        }
    }
    let mut right_spans: Vec<Span> = Vec::new();
    for s in &pb.spans {
        if Some(s) == host.as_ref() {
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

    // Inserted content's own spans, per mode and host.
    let host_kind = host.as_ref().map(|h| h.kind.clone());
    let frag_spans = |p: &Paragraph| -> Vec<Span> {
        match (mode, &host_kind) {
            (InsertMode::Typed, _) => Vec::new(),
            (InsertMode::Paste, Some(SpanKind::Ruby(_))) => Vec::new(),
            (InsertMode::Paste, _) => p.spans.clone(),
        }
    };
    // Coverage of inserted text by a host emphasis: the inserted text minus
    // pasted spans (pasted ruby keeps its ruby, pasted emphasis its mark).
    let host_cover = |p: &Paragraph, own: &[Span]| -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut pos = 0;
        for s in own {
            if s.start > pos {
                out.push(pos..s.start);
            }
            pos = s.end;
        }
        if pos < p.text.len() {
            out.push(pos..p.text.len());
        }
        out
    };

    let n = frag.len();
    let mut new_paras: Vec<Paragraph> = Vec::with_capacity(n);
    for (i, fp) in frag.iter().enumerate() {
        let mut text = String::new();
        let mut spans: Vec<Span> = Vec::new();
        let mut base = 0;
        if i == 0 {
            text.push_str(&pa.text[..a.off]);
            spans.extend(left_spans.iter().cloned());
            base = a.off;
        }
        text.push_str(&fp.text);
        let own = frag_spans(fp);
        spans.extend(shift(&own, base));
        let ins_start = base;
        let ins_end = base + fp.text.len();
        if i == n - 1 {
            text.push_str(&pb.text[b.off..]);
            spans.extend(shift(&right_spans, ins_end));
        }
        if let Some(h) = &host {
            let h_left = h.start..a.off.max(h.start);
            let h_right_len = h.end.saturating_sub(b.off);
            match &h.kind {
                SpanKind::Ruby(r) => {
                    if !multi {
                        // Joins the base; reading unchanged. A forbidden character
                        // removes the ruby (normalize).
                        let start = h.start;
                        let end = ins_end + h_right_len;
                        if text[start..end].chars().all(allowed_in_ruby_base) {
                            spans.push(Span::new(start, end, SpanKind::Ruby(r.clone())));
                        }
                    }
                    // A paragraph break inside a ruby removes it; base text stays.
                }
                SpanKind::Emphasis(_) => {
                    if i == 0 && !h_left.is_empty() {
                        spans.push(Span::new(h_left.start, h_left.end, h.kind.clone()));
                    }
                    for r in host_cover(fp, &own) {
                        spans.push(Span::new(ins_start + r.start, ins_start + r.end, h.kind.clone()));
                    }
                    if i == n - 1 && h_right_len > 0 {
                        spans.push(Span::new(ins_end, ins_end + h_right_len, h.kind.clone()));
                    }
                }
            }
        }
        new_paras.push(Paragraph::with_spans(text, spans));
    }

    let old: Vec<Arc<Paragraph>> = doc.paragraphs()[a.para..=b.para].to_vec();
    let new: Vec<Arc<Paragraph>> = new_paras.into_iter().map(Arc::new).collect();
    let inserted_end = Pos::new(a.para + n - 1, if n == 1 { a.off } else { 0 } + frag[n - 1].text.len());
    let change = Change { start: a.para, old, new };
    change.apply(doc);
    Edit { change, range: a..b, inserted_end }
}

/// Inserts typed plain text (may contain `\n`).
pub fn insert_text(doc: &mut Document, range: Range<Pos>, s: &str) -> Edit {
    let frag: Vec<Paragraph> = s.split('\n').map(Paragraph::new).collect();
    replace(doc, range, &frag, InsertMode::Typed)
}

pub fn delete(doc: &mut Document, range: Range<Pos>) -> Edit {
    replace(doc, range, &[Paragraph::default()], InsertMode::Typed)
}

/// Replaces a paragraph's spans wholesale (span commands). Text is unchanged.
fn set_spans(doc: &mut Document, para: usize, spans: Vec<Span>) -> Change {
    let old = doc.para_arc(para).clone();
    let p = Paragraph::with_spans(old.text.clone(), spans);
    let change = Change { start: para, old: vec![old], new: vec![Arc::new(p)] };
    change.apply(doc);
    change
}

fn subtract(spans: &[Span], range: &Range<usize>, pred: impl Fn(&Span) -> bool) -> Vec<Span> {
    let mut out = Vec::new();
    for s in spans {
        if !pred(s) || s.end <= range.start || s.start >= range.end {
            out.push(s.clone());
            continue;
        }
        if s.start < range.start {
            out.push(Span::new(s.start, range.start, s.kind.clone()));
        }
        if s.end > range.end {
            out.push(Span::new(range.end, s.end, s.kind.clone()));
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

/// Where the ruby popover applies (RB-1 to RB-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RubyTarget {
    pub para: usize,
    pub range: Range<usize>,
    pub existing: Option<String>,
}

/// Resolves the ruby command's target from the selection (RB-1 to RB-4).
pub fn ruby_target(doc: &Document, sel: Range<Pos>) -> Result<RubyTarget, SpanCommandError> {
    let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
    if a.para != b.para {
        return Err(SpanCommandError::MultipleParagraphs);
    }
    let p = doc.para(a.para);
    if a.off == b.off {
        let off = a.off;
        // Inside or directly beside a ruby span (RB-2).
        if let Some(s) = p.spans.iter().find(|s| s.kind.is_ruby() && s.start <= off && off <= s.end)
            && let SpanKind::Ruby(r) = &s.kind
        {
            return Ok(RubyTarget { para: a.para, range: s.range(), existing: Some(r.clone()) });
        }
        // Directly after a run of kanji (RB-3), not crossing a ruby.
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
    // A selection that cuts through a ruby span disables the command (RB-4).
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

/// Applies (or with empty `ruby`, removes) ruby over a target (RB-1, RB-2, RB-4, ED-2).
pub fn apply_ruby(doc: &mut Document, target: &RubyTarget, ruby: &str) -> Result<Change, SpanCommandError> {
    let p = doc.para(target.para);
    let r = target.range.clone();
    if !p.text[r.clone()].chars().all(allowed_in_ruby_base) {
        return Err(SpanCommandError::ForbiddenCharacter);
    }
    let ruby = ruby.trim_matches(['\n', '\r']);
    // Remove fully contained rubies (replaced by the new one) and emphasis on the range.
    let mut spans: Vec<Span> =
        p.spans.iter().filter(|s| !(s.kind.is_ruby() && r.start <= s.start && s.end <= r.end)).cloned().collect();
    if ruby.is_empty() {
        let c = set_spans(doc, target.para, spans);
        return Ok(c);
    }
    if !crate::doc::valid_ruby_text(ruby) {
        return Err(SpanCommandError::InvalidRuby);
    }
    spans = subtract(&spans, &r, |s| !s.kind.is_ruby());
    spans.push(Span::new(r.start, r.end, SpanKind::Ruby(ruby.to_string())));
    // A target can end inside a grapheme cluster. Normalising then snaps the
    // new span and what is left of an old one onto the same range, and the
    // earlier of two equal spans wins, so the new one must come first.
    spans.sort_by_key(|s| s.start);
    Ok(set_spans(doc, target.para, spans))
}

/// Result of an emphasis command.
#[derive(Clone, Debug, Default)]
pub struct EmphasisOutcome {
    pub changes: Vec<Change>,
    /// Characters carrying ruby were left out (ED-2); the UI shows a notice.
    pub skipped_ruby: bool,
}

/// Grapheme ranges of `range` in `p` that carry no ruby.
fn non_ruby_clusters(p: &Paragraph, range: Range<usize>) -> Vec<Range<usize>> {
    let b = text::grapheme_boundaries(&p.text);
    b.windows(2)
        .map(|w| w[0]..w[1])
        .filter(|g| g.start >= range.start && g.end <= range.end)
        .filter(|g| !p.spans.iter().any(|s| s.kind.is_ruby() && s.start < g.end && g.start < s.end))
        .collect()
}

/// Each paragraph from `a` to `b` with the part of it selected, when not
/// empty, and the grapheme clusters there that carry no ruby; and whether
/// any selected cluster carries ruby (ED-2).
fn selected_clusters(doc: &Document, a: Pos, b: Pos) -> (Vec<(usize, Range<usize>, Vec<Range<usize>>)>, bool) {
    let mut parts = Vec::new();
    let mut skipped_ruby = false;
    for para in a.para..=b.para {
        let p = doc.para(para);
        let r = if para == a.para { a.off } else { 0 }..if para == b.para { b.off } else { p.len() };
        if r.is_empty() {
            continue;
        }
        let clusters = non_ruby_clusters(p, r.clone());
        if clusters.len() < text::grapheme_count(&p.text[r.clone()]) {
            skipped_ruby = true;
        }
        parts.push((para, r, clusters));
    }
    (parts, skipped_ruby)
}

/// Toggles emphasis over a selection (RB-8): one decision for the whole
/// selection, applied paragraph by paragraph.
pub fn toggle_emphasis(doc: &mut Document, sel: Range<Pos>) -> EmphasisOutcome {
    let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
    let emphasised = |p: &Paragraph, g: &Range<usize>| {
        p.spans.iter().any(|s| !s.kind.is_ruby() && s.start <= g.start && g.end <= s.end)
    };
    let (mut parts, skipped_ruby) = selected_clusters(doc, a, b);
    parts.retain(|(_, _, clusters)| !clusters.is_empty());
    let mut out = EmphasisOutcome { changes: Vec::new(), skipped_ruby };
    let all = parts.iter().all(|(para, _, clusters)| clusters.iter().all(|g| emphasised(doc.para(*para), g)));
    for (para, r, clusters) in parts {
        let p = doc.para(para).clone();
        let spans = if all {
            subtract(&p.spans, &r, |s| !s.kind.is_ruby())
        } else {
            let mut spans = p.spans.clone();
            for g in clusters.iter().filter(|g| !emphasised(&p, g)) {
                spans.push(Span::new(g.start, g.end, SpanKind::Emphasis(Mark::Standard)));
            }
            spans
        };
        let c = set_spans(doc, para, spans);
        if !c.is_noop() {
            out.changes.push(c);
        }
    }
    out
}

/// The emphasis span containing or touching the caret (RB-9, RB-11).
fn emphasis_at(doc: &Document, caret: Pos) -> Option<Span> {
    doc.para(caret.para).spans.iter().find(|s| !s.kind.is_ruby() && s.start <= caret.off && caret.off <= s.end).cloned()
}

/// Removes the emphasis span containing the caret (RB-9).
pub fn remove_emphasis_at(doc: &mut Document, caret: Pos) -> Option<Change> {
    let s = emphasis_at(doc, caret)?;
    let spans = doc.para(caret.para).spans.iter().filter(|x| **x != s).cloned().collect();
    Some(set_spans(doc, caret.para, spans))
}

/// Gives `mark` to the selection, or with an empty selection to the span at
/// the caret (RB-11).
pub fn set_emphasis_mark(doc: &mut Document, sel: Range<Pos>, mark: Mark) -> EmphasisOutcome {
    let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
    let mut out = EmphasisOutcome::default();
    if a == b {
        if let Some(s) = emphasis_at(doc, a) {
            let spans = doc
                .para(a.para)
                .spans
                .iter()
                .map(|x| if *x == s { Span::new(x.start, x.end, SpanKind::Emphasis(mark)) } else { x.clone() })
                .collect();
            out.changes.push(set_spans(doc, a.para, spans));
        }
        return out;
    }
    let (parts, skipped_ruby) = selected_clusters(doc, a, b);
    out.skipped_ruby = skipped_ruby;
    for (para, r, clusters) in parts {
        let mut spans = subtract(&doc.para(para).spans, &r, |s| !s.kind.is_ruby());
        for g in clusters {
            spans.push(Span::new(g.start, g.end, SpanKind::Emphasis(mark)));
        }
        let c = set_spans(doc, para, spans);
        if !c.is_noop() {
            out.changes.push(c);
        }
    }
    out
}

/// Format paragraph indentation (TA-11) over paragraphs `paras`.
/// Returns the changes, one per paragraph changed, and `sel` mapped through
/// them (a selection keeps an indent added at its edges inside it).
pub fn format_indentation(
    doc: &mut Document,
    paras: Range<usize>,
    suppressing: &[char],
    sel: Selection,
) -> (Vec<Change>, Selection) {
    let mut changes = Vec::new();
    let (mut a, mut b) = (sel.start(), sel.end());
    let empty = sel.is_empty();
    for i in paras {
        let p = doc.para(i);
        let first = p.text.chars().next();
        let Some(first) = first else { continue };
        let edit = if !first.is_whitespace() && !suppressing.contains(&first) {
            Some(insert_text(doc, Pos::new(i, 0)..Pos::new(i, 0), "\u{3000}"))
        } else if first == text::FULLWIDTH_SPACE {
            let second = p.text[3..].chars().next();
            if second.is_some_and(|c| suppressing.contains(&c)) {
                Some(delete(doc, Pos::new(i, 0)..Pos::new(i, 3)))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(e) = edit {
            a = e.map(a, empty);
            b = e.map(b, true);
            changes.push(e.change);
        }
    }
    let sel = if sel.anchor <= sel.head { Selection::new(a, b) } else { Selection::new(b, a) };
    (changes, sel)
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
        // Paste of "x\n　「x」" with the caret at the end: the suppressed indent is removed.
        let mut d = doc("x\n\u{3000}「x」");
        let end = Pos::new(1, "\u{3000}「x」".len());
        let (ch, sel) = format_indentation(&mut d, 0..2, &['「'], Selection::caret(end));
        assert_eq!(ch.len(), 2);
        assert_eq!(sel, Selection::caret(Pos::new(1, "「x」".len())));
        assert_eq!(d.clamp(sel.head), sel.head);
        // A caret at a paragraph start moves after the added indent.
        let mut d = doc("a\nb");
        let (_, sel) = format_indentation(&mut d, 0..2, &[], Selection::caret(Pos::new(1, 0)));
        assert_eq!(sel, Selection::caret(Pos::new(1, 3)));
        // A backward selection over both paragraphs keeps both indents inside it.
        let mut d = doc("a\nb");
        let (_, sel) = format_indentation(&mut d, 0..2, &[], Selection::new(Pos::new(1, 1), Pos::new(0, 0)));
        assert_eq!(sel, Selection::new(Pos::new(1, 4), Pos::new(0, 0)));
    }

    // One test per row of "How edits affect spans" (§5.1).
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
        delete(&mut d, pos(3)..pos(6));
        assert_eq!(p0(&d), "｜漢《かんじ》");
        delete(&mut d, pos(0)..pos(3));
        assert_eq!(p0(&d), "");
        let mut d = doc("《《強調》》");
        delete(&mut d, pos(0)..pos(3));
        assert_eq!(p0(&d), "《《調》》");
        // Deleting past the edge shrinks the base too.
        let mut d = doc("｜漢字《かんじ》です");
        delete(&mut d, pos(3)..pos(9));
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
        delete(&mut d, Pos::new(0, 3)..Pos::new(1, 0));
        assert_eq!(d.len(), 1);
        assert_eq!(p0(&d), "《《強調》》");
        let mut d = doc("｜漢《かん》\n｜字《じ》");
        delete(&mut d, Pos::new(0, 3)..Pos::new(1, 0));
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
    fn copy_part_and_all() {
        let d = doc("｜漢字《かんじ》《《強調》》");
        let f = d.fragment(pos(3)..pos(9));
        assert_eq!(write_paragraph(&f[0]), "字《《強》》");
        let f = d.fragment(pos(0)..pos(6));
        assert_eq!(write_paragraph(&f[0]), "｜漢字《かんじ》");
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
        // Pasted emphasis with another mark keeps its mark.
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
        // Ruby removes emphasis on its range.
        let mut d = doc("《《強調》》");
        let t = ruby_target(&d, pos(0)..pos(3)).unwrap();
        apply_ruby(&mut d, &t, "きょう").unwrap();
        assert_eq!(p0(&d), "｜強《きょう》《《調》》");
    }

    /// A target that ends inside a grapheme cluster (in-pane find selects by
    /// character) still takes the new mark: what is left of the old emphasis
    /// snaps onto the same cluster, and the mark asked for wins.
    #[test]
    fn a_mark_on_part_of_a_cluster_replaces_its_emphasis() {
        let mut d = doc("《《a\u{301}》》");
        let target = RubyTarget { para: 0, range: 0..1, existing: None };
        apply_ruby(&mut d, &target, "●").unwrap();
        let mark = ExplicitMark::from_ruby_text("●").unwrap();
        assert_eq!(d.para(0).spans, [Span::new(0, 3, SpanKind::Emphasis(Mark::Explicit(mark)))]);
    }

    #[test]
    fn emphasis_toggle() {
        let mut d = doc("強調する");
        let o = toggle_emphasis(&mut d, pos(0)..pos(6));
        assert!(!o.skipped_ruby);
        assert_eq!(p0(&d), "《《強調》》する");
        toggle_emphasis(&mut d, pos(0)..pos(6));
        assert_eq!(p0(&d), "強調する");
        // Mixed: keeps existing marks.
        let mut d = doc("｜強《●》調");
        toggle_emphasis(&mut d, pos(0)..pos(6));
        assert_eq!(p0(&d), "｜強《●》《《調》》");
        // Several paragraphs: one decision for the whole selection.
        let mut d = doc("《《強調》》\n普通");
        toggle_emphasis(&mut d, Pos::new(0, 0)..Pos::new(1, 6));
        assert_eq!(crate::notation::write_document(&d), "《《強調》》\n《《普通》》\n");
        // Skips ruby.
        let mut d = doc("｜漢《かん》字");
        let o = toggle_emphasis(&mut d, pos(0)..pos(6));
        assert!(o.skipped_ruby);
        assert_eq!(p0(&d), "｜漢《かん》《《字》》");
        // Remove at caret.
        remove_emphasis_at(&mut d, pos(4)).unwrap();
        assert_eq!(p0(&d), "｜漢《かん》字");
        // Set mark.
        let mut d = doc("《《強調》》");
        set_emphasis_mark(&mut d, pos(3)..pos(3), Mark::Explicit(ExplicitMark::TriangleOpen));
        assert_eq!(p0(&d), "｜強調《△》");
    }

    #[test]
    fn format_indent() {
        let mut d = doc("雨\n「はい」\n　「いいえ」\n\n　既に");
        let len = d.len();
        let (ch, _) = format_indentation(&mut d, 0..len, &['「', '『', '（', '【'], Selection::default());
        assert_eq!(ch.len(), 2);
        assert_eq!(d.plain_text(), "　雨\n「はい」\n「いいえ」\n\n　既に");
    }

    /// The replacement of the edit that replaces `range` in `text` with `ins`.
    fn replacement_of(text: &str, range: Range<Pos>, ins: &str) -> Replacement {
        let mut d = Document::from_plain(text);
        let frag: Vec<Paragraph> = ins.split('\n').map(Paragraph::new).collect();
        replace(&mut d, range, &frag, InsertMode::Typed).change.replacement()
    }

    #[test]
    fn replacement_narrows_to_the_differing_text() {
        let p = Pos::new;
        // Typing inside a paragraph.
        let r = replacement_of("一二\n三四五\n六", p(1, 3)..p(1, 3), "あい");
        assert_eq!(r, Replacement { range: p(1, 3)..p(1, 3), inserted_end: p(1, 9) });
        assert_eq!(r.map(p(1, 6), false), p(1, 12));
        assert_eq!(r.map(p(1, 3), false), p(1, 3));
        assert_eq!(r.map(p(1, 3), true), p(1, 9));
        assert_eq!(r.map(p(2, 3), false), p(2, 3));
        // A paragraph break moves the rest of the paragraph and the paragraphs after it.
        let r = replacement_of("一二\n三四五\n六", p(1, 3)..p(1, 3), "\n");
        assert_eq!(r.map(p(1, 6), false), p(2, 3));
        assert_eq!(r.map(p(2, 0), false), p(3, 0));
        assert_eq!(r.map(p(0, 6), false), p(0, 6));
        // Deleting across paragraphs: positions inside go to its start.
        let r = replacement_of("一二\n三四五\n六", p(0, 3)..p(1, 6), "");
        assert_eq!(r.range, p(0, 3)..p(1, 6));
        assert_eq!(r.map(p(1, 3), false), p(0, 3));
        assert_eq!(r.map(p(1, 9), false), p(0, 6));
        assert_eq!(r.map(p(2, 3), false), p(1, 3));
        // Replacing with the same text replaces nothing.
        let r = replacement_of("一二三", p(0, 3)..p(0, 6), "二");
        assert!(r.range.is_empty());
        assert_eq!(r.map(p(0, 3), false), p(0, 3));
        assert_eq!(r.map(p(0, 6), false), p(0, 6));
        // A repeated character: the difference is placed last.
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

    #[test]
    fn whole_paragraph_changes_map_like_line_edits() {
        let para = |s: &str| Arc::new(Paragraph::new(s));
        // Two paragraphs inserted before paragraph 1.
        let c = Change { start: 1, old: vec![], new: vec![para("x"), para("y")] };
        let r = c.replacement();
        assert_eq!(r.map(Pos::new(1, 2), false), Pos::new(3, 2));
        assert_eq!(r.map(Pos::new(0, 2), false), Pos::new(0, 2));
        // Paragraphs 1 and 2 removed.
        let c = Change { start: 1, old: vec![para("x"), para("y")], new: vec![] };
        let r = c.replacement();
        assert_eq!(r.map(Pos::new(2, 1), false), Pos::new(1, 0));
        assert_eq!(r.map(Pos::new(3, 2), false), Pos::new(1, 2));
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

    /// The position at byte `x` of a document's text joined by line feeds, and back.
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
    fn boundary(s: &str, x: usize) -> usize {
        (0..=x.min(s.len())).rev().find(|&i| s.is_char_boundary(i)).unwrap()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]

        /// The narrowed replacement describes the edit exactly, and positions
        /// keep the text on their side of it.
        #[test]
        fn replacement_describes_the_edit(t in text(), a in 0usize..40, b in 0usize..40, ins in text()) {
            let before = Document::from_plain(&t);
            let (a, b) = (boundary(&t, a.min(b)), boundary(&t, a.max(b)));
            let mut after = before.clone();
            let frag: Vec<Paragraph> = ins.split('\n').map(Paragraph::new).collect();
            let e = replace(&mut after, pos_at(&before, a)..pos_at(&before, b), &frag, InsertMode::Typed);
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
                // Paragraphs the change does not touch move exactly as the edit says.
                if p.para < e.change.start || p.para >= e.change.start + e.change.old.len() {
                    prop_assert_eq!(r.map(p, false), e.map(p, false));
                }
            }
        }
    }
}
