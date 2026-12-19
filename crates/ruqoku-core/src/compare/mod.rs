//! What changed between two versions of a document, and the three texts the
//! compare view shows it in.
//!
//! [`diff`] aligns the paragraphs of the two documents into [`Row`]s, and
//! inside each pair of paragraphs that one was edited into the other finds
//! the [`Hunk`]s that changed. The [`Comparison`] it returns holds the older
//! text with what was removed marked, the newer text with what was added
//! marked, and one inline text that holds both. A diff takes time: it runs
//! on the background executor, and the view shows what it returns.

mod hunks;
mod paras;
mod seq;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::sync::Arc;

use crate::buffer::Buffer;
use crate::doc::{Document, Paragraph, Pos, Span};
use crate::edit::InsertMode;
use crate::history::{Selection, StepKind};

/// A paragraph of either document beside the paragraph it is in the other.
/// The numbers are paragraph indices. Rows are in reading order: each
/// document's paragraphs appear once, in order. Where paragraphs were
/// replaced, the removed ones come before the added ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// The same paragraph, text and spans, in both.
    Same { old: usize, new: usize },
    /// A paragraph that was edited. There is at least one hunk.
    Changed { old: usize, new: usize, hunks: Vec<Hunk> },
    /// A paragraph only the older document has.
    Removed { old: usize },
    /// A paragraph only the newer document has.
    Added { new: usize },
}

/// One changed run in a pair of paragraphs, as the bytes of each
/// `Paragraph::text` that the other replaces. Either range may be empty,
/// never both. Each lies between whole characters and whole spans, since a
/// change to a span counts as a change: a ruby is all in or all out, and a
/// change of reading or of emphasis mark covers exactly the characters that
/// carry it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Inserted,
    Deleted,
}

/// How much of a paragraph a mark covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extent {
    /// All of it and its line break: a paragraph that was added or removed,
    /// which may be a blank line with no text to paint a range on.
    Paragraph,
    /// These bytes of its text, never none, between whole characters.
    Range(Range<usize>),
}

/// Something to paint as inserted or deleted. `change` is the number of the
/// change it belongs to, from 0 in reading order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub para: usize,
    pub extent: Extent,
    pub kind: MarkKind,
    pub change: usize,
}

/// A text ready to show: its marks in reading order, and for every change
/// the place to scroll to. `anchors[k]` is where change `k` is in
/// `doc`, or where it would be when all of it is in the other document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    pub doc: Document,
    pub marks: Vec<Mark>,
    pub anchors: Vec<Pos>,
}

impl Marked {
    fn change_range(&self, k: usize) -> Range<Pos> {
        let start = self.anchors[k];
        let end = self.marks.partition_point(|mark| mark.change <= k);
        let Some(last) = self.marks[..end].last().filter(|m| m.change == k) else {
            return start..start;
        };
        match &last.extent {
            Extent::Range(bytes) => start..Pos::new(last.para, bytes.end),
            Extent::Paragraph if last.para + 1 < self.doc.len() => start..Pos::new(last.para + 1, 0),
            // At the end of the document the break belongs before the run.
            Extent::Paragraph if start.para > 0 => {
                let prev = start.para - 1;
                Pos::new(prev, self.doc.para(prev).len())..self.doc.end()
            }
            Extent::Paragraph => start..self.doc.end(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Comparison {
    rows: Vec<Row>,
    old: Marked,
    new: Marked,
    inline: Marked,
}

impl Comparison {
    /// Which paragraph sits beside which, for the side-by-side view and
    /// its linked scrolling.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The number of changes. A change is one hunk, or one run of
    /// removed and added paragraphs with no other row between them.
    pub fn changes(&self) -> usize {
        self.inline.anchors.len()
    }

    /// Restores one numbered change as one undo step, only in the draft
    /// this comparison was made against. A changed reading counts too.
    pub fn restore_change(&self, k: usize, draft: &mut Buffer) -> bool {
        if k >= self.changes() || !draft.is_editable() || draft.doc() != &self.new.doc {
            return false;
        }
        let range = self.new.change_range(k);
        let before = Selection::caret(range.start);
        let original = self.old.doc.fragment(self.old.change_range(k));
        draft.replace(StepKind::Command, range, &original, InsertMode::Exact, before).is_some()
    }

    /// The older document, with what the newer one lacks marked deleted.
    pub fn old(&self) -> &Marked {
        &self.old
    }

    /// The newer document, with what the older one lacks marked inserted.
    pub fn new(&self) -> &Marked {
        &self.new
    }

    /// Both versions in one text, a paragraph for each row: an
    /// edited paragraph once, each hunk as its old run marked deleted and
    /// then its new run marked inserted. Without what is marked inserted it
    /// is the older document, and without what is marked deleted the newer.
    pub fn inline(&self) -> &Marked {
        &self.inline
    }
}

pub fn diff(old: &Document, new: &Document) -> Comparison {
    let hunks_if_paired = |(a, b): (usize, usize)| {
        if old.para_arc(a) == new.para_arc(b) {
            return Some(Paired { old: a, new: b, hunks: Vec::new() });
        }
        hunks::hunks_if_edit(old.para(a), new.para(b)).map(|hunks| Paired { old: a, new: b, hunks })
    };
    let paired: Vec<Paired> = paras::pairs(old, new).into_iter().filter_map(hunks_if_paired).collect();
    let inside_rewrite: Vec<bool> =
        (0..paired.len()).map(|k| blank_line_inside_rewrite(&paired, k, old, new)).collect();
    let mut rows = Vec::new();
    let (mut next_old, mut next_new) = (0, 0);
    let one_sided = |rows: &mut Vec<Row>, a: Range<usize>, b: Range<usize>| {
        rows.extend(a.map(|old| Row::Removed { old }));
        rows.extend(b.map(|new| Row::Added { new }));
    };
    for (pair, inside_rewrite) in paired.into_iter().zip(inside_rewrite) {
        if inside_rewrite {
            continue;
        }
        one_sided(&mut rows, next_old..pair.old, next_new..pair.new);
        (next_old, next_new) = (pair.old + 1, pair.new + 1);
        rows.push(if pair.hunks.is_empty() {
            Row::Same { old: pair.old, new: pair.new }
        } else {
            Row::Changed { old: pair.old, new: pair.new, hunks: pair.hunks }
        });
    }
    one_sided(&mut rows, next_old..old.len(), next_new..new.len());
    marked(old, new, rows)
}

fn shares_a_fifth(shared: usize, of: usize) -> bool {
    shared * 5 >= of
}

struct Paired {
    old: usize,
    new: usize,
    hunks: Vec<Hunk>,
}

fn blank_line_inside_rewrite(paired: &[Paired], k: usize, old: &Document, new: &Document) -> bool {
    let pair = &paired[k];
    let unchanged_blank = pair.hunks.is_empty() && old.para(pair.old).text.trim().is_empty();
    let after_last_pair = k.checked_sub(1).map_or((0, 0), |k| (paired[k].old + 1, paired[k].new + 1));
    let next_pair = paired.get(k + 1).map_or((old.len(), new.len()), |next| (next.old, next.new));
    let unpaired_before = after_last_pair.0 < pair.old && after_last_pair.1 < pair.new;
    let unpaired_after = pair.old + 1 < next_pair.0 && pair.new + 1 < next_pair.1;
    unchanged_blank && unpaired_before && unpaired_after
}

fn marked(old: &Document, new: &Document, rows: Vec<Row>) -> Comparison {
    let text = |doc: Document| Marked { doc, marks: Vec::new(), anchors: Vec::new() };
    let (mut a, mut b, mut both) = (text(old.clone()), text(new.clone()), text(Document::new()));
    let mut inline: Vec<Arc<Paragraph>> = Vec::with_capacity(rows.len());
    let top = |doc: &Document, para: usize| if para < doc.len() { Pos::new(para, 0) } else { doc.end() };
    let whole = |para, kind, change| Mark { para, extent: Extent::Paragraph, kind, change };
    let part = |para, range: &Range<usize>, kind, change| {
        (!range.is_empty()).then(|| Mark { para, extent: Extent::Range(range.clone()), kind, change })
    };
    let (mut next_old, mut next_new) = (0, 0);
    let mut in_one_sided_run = false;
    for row in &rows {
        let at = inline.len();
        let one_sided = matches!(row, Row::Removed { .. } | Row::Added { .. });
        if one_sided && !in_one_sided_run {
            a.anchors.push(top(old, next_old));
            b.anchors.push(top(new, next_new));
            both.anchors.push(Pos::new(at, 0));
        }
        in_one_sided_run = one_sided;
        let change = both.anchors.len();
        match row {
            Row::Same { old: para, .. } => inline.push(old.para_arc(*para).clone()),
            Row::Removed { old: para } => {
                a.marks.push(whole(*para, MarkKind::Deleted, change - 1));
                both.marks.push(whole(at, MarkKind::Deleted, change - 1));
                inline.push(old.para_arc(*para).clone());
            }
            Row::Added { new: para } => {
                b.marks.push(whole(*para, MarkKind::Inserted, change - 1));
                both.marks.push(whole(at, MarkKind::Inserted, change - 1));
                inline.push(new.para_arc(*para).clone());
            }
            Row::Changed { old: pa, new: pb, hunks } => {
                let (was, now) = (old.para(*pa), new.para(*pb));
                let mut merged = Paragraph::default();
                let mut done = 0;
                for (change, hunk) in (change..).zip(hunks) {
                    append(&mut merged, was, done..hunk.old.start);
                    let deleted = append(&mut merged, was, hunk.old.clone());
                    let inserted = append(&mut merged, now, hunk.new.clone());
                    a.anchors.push(Pos::new(*pa, hunk.old.start));
                    b.anchors.push(Pos::new(*pb, hunk.new.start));
                    both.anchors.push(Pos::new(at, deleted.start));
                    a.marks.extend(part(*pa, &hunk.old, MarkKind::Deleted, change));
                    b.marks.extend(part(*pb, &hunk.new, MarkKind::Inserted, change));
                    both.marks.extend(part(at, &deleted, MarkKind::Deleted, change));
                    both.marks.extend(part(at, &inserted, MarkKind::Inserted, change));
                    done = hunk.old.end;
                }
                append(&mut merged, was, done..was.len());
                merged.normalize();
                inline.push(Arc::new(merged));
            }
        }
        next_old += usize::from(!matches!(row, Row::Added { .. }));
        next_new += usize::from(!matches!(row, Row::Removed { .. }));
    }
    both.doc = Document::from_arcs(inline);
    Comparison { rows, old: a, new: b, inline: both }
}

fn append(to: &mut Paragraph, from: &Paragraph, range: Range<usize>) -> Range<usize> {
    let at = to.text.len();
    let piece = from.slice(range);
    to.text.push_str(&piece.text);
    to.spans.extend(piece.spans.into_iter().map(|s| Span::new(s.start + at, s.end + at, s.kind)));
    at..to.text.len()
}
