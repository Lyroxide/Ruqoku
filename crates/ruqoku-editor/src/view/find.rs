use std::ops::Range;

use gpui_kit::{App, Context};

use ruqoku_core::buffer::Delta;
use ruqoku_core::doc::{Document, Paragraph, Pos, SpanKind};
use ruqoku_core::edit::InsertMode;
use ruqoku_core::history::{Group, Selection, StepKind};
use ruqoku_core::project::Reason;
use ruqoku_core::search::{self, Matcher};
use ruqoku_text::Affinity;

use super::{DocPos, EditorEvent, EditorView, ViewSelection};

#[derive(Clone, Debug)]
pub struct FindQuery {
    pub matcher: Matcher,
    /// Only matches inside this range count: "search within selection".
    /// It follows edits like the caret does.
    pub within: Option<Range<DocPos>>,
}

/// A match in the view. It lies in one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindMatch {
    pub start: DocPos,
    pub end: DocPos,
    /// The match is in the reading of this ruby span, and `start..end` is
    /// the span's base. Replace leaves it alone.
    pub ruby: Option<usize>,
}

pub(super) struct Find {
    pub(super) query: FindQuery,
    seen: Vec<u64>,
    pub(super) matches: Vec<FindMatch>,
}

impl Find {
    fn new(query: FindQuery) -> Self {
        Find { query, seen: Vec::new(), matches: Vec::new() }
    }

    pub(super) fn invalidate(&mut self) {
        self.seen.clear();
        self.matches.clear();
    }

    /// A local edit cannot change matches outside its paragraphs. For a
    /// passage, a moving selection or a compound edit, refresh the source
    /// once from its final version instead.
    pub(super) fn edited(&mut self, src: usize, delta: &Delta) {
        if self.seen.get(src) != Some(&delta.from) || self.query.matcher.multiline() || self.query.within.is_some() {
            return;
        }
        let mut changes = delta.changes();
        let Some(change) = changes.next() else { return };
        if changes.next().is_some() {
            return;
        }
        let at = |para| self.matches.partition_point(|m| m.start < DocPos::new(src, Pos::new(para, 0)));
        let range = at(change.start)..at(change.start + change.old.len());
        let mut found = Vec::new();
        for (i, p) in change.new.iter().enumerate() {
            self.query.paragraph(src, change.start + i, p, &mut found);
        }
        if change.old.len() != change.new.len() {
            for m in self.matches[range.end..].iter_mut().take_while(|m| m.start.src == src) {
                m.start.pos.para = m.start.pos.para - change.old.len() + change.new.len();
                m.end.pos.para = m.start.pos.para;
            }
        }
        self.matches.splice(range, found);
        self.seen[src] = delta.to;
    }
}

impl FindQuery {
    fn push(&self, out: &mut Vec<FindMatch>, start: DocPos, end: DocPos, ruby: Option<usize>) {
        if self.within.as_ref().is_none_or(|w| w.start <= start && end <= w.end) {
            out.push(FindMatch { start, end, ruby });
        }
    }

    fn paragraph(&self, src: usize, i: usize, p: &Paragraph, out: &mut Vec<FindMatch>) {
        let pos = |off| DocPos::new(src, Pos::new(i, off));
        if self.within.as_ref().is_some_and(|w| pos(p.len()) <= w.start || w.end <= pos(0)) {
            return;
        }
        let first = out.len();
        if !self.matcher.multiline() {
            self.matcher.for_each_in(&p.text, |r| self.push(out, pos(r.start), pos(r.end), None));
        }
        if self.matcher.includes_ruby() {
            let base = out.len();
            for (k, s) in p.spans.iter().enumerate() {
                if let SpanKind::Ruby(reading) = &s.kind
                    && self.matcher.first_in(reading).is_some()
                {
                    self.push(out, pos(s.start), pos(s.end), Some(k));
                }
            }
            if base > first && out.len() > base {
                out[first..].sort_by_key(|m| (m.start, m.end, m.ruby.is_some()));
            }
        }
    }

    fn source(&self, src: usize, doc: &Document, out: &mut Vec<FindMatch>) {
        let first = out.len();
        if self.matcher.multiline() {
            self.matcher.for_each_match(doc, |r| {
                self.push(out, DocPos::new(src, r.start), DocPos::new(src, r.end), None);
            });
            if !self.matcher.includes_ruby() {
                return;
            }
        }
        for (i, p) in doc.paragraphs().iter().enumerate() {
            self.paragraph(src, i, p, out);
        }
        if self.matcher.multiline() {
            out[first..].sort_by_key(|m| (m.start, m.ruby.is_some()));
        }
    }
}

impl EditorView {
    pub fn set_find(&mut self, query: Option<FindQuery>, cx: &mut Context<Self>) {
        if query.as_ref().is_some_and(|q| q.within.is_some()) {
            self.saved_passage = None;
        } else if let Some(passage) = self.find.take().and_then(|f| f.query.within) {
            self.saved_passage = Some(passage);
        }
        self.find = query.map(Find::new);
        cx.notify();
    }

    /// Keep the original selection moving with the document even while the
    /// option is off, or the search field is empty or invalid.
    pub fn remember_find_selection(&mut self) {
        self.saved_passage = (!self.sel.is_empty()).then(|| self.sel.start()..self.sel.end());
    }

    pub fn find_passage(&self) -> Option<Range<DocPos>> {
        self.find.as_ref().and_then(|f| f.query.within.clone()).or_else(|| self.saved_passage.clone())
    }

    pub(super) fn refresh_find(&mut self, cx: &App) {
        let Some(f) = &mut self.find else { return };
        for (src, s) in self.sources.iter().enumerate() {
            let model = s.model.read(cx);
            let version = model.buffer().version();
            if src == f.seen.len() {
                f.query.source(src, model.doc(), &mut f.matches);
                f.seen.push(version);
            } else if version != f.seen[src] {
                let start = f.matches.partition_point(|m| m.start.src < src);
                let end = f.matches.partition_point(|m| m.start.src <= src);
                if end == f.matches.len() {
                    f.matches.truncate(start);
                    f.query.source(src, model.doc(), &mut f.matches);
                } else {
                    let mut found = Vec::new();
                    f.query.source(src, model.doc(), &mut found);
                    f.matches.splice(start..end, found);
                }
                f.seen[src] = version;
            }
        }
    }

    /// The matches in reading order, across every document shown.
    pub fn matches(&mut self, cx: &App) -> &[FindMatch] {
        self.refresh_find(cx);
        self.find.as_ref().map_or(&[], |f| &f.matches)
    }

    /// The match the selection covers exactly: the current one ("3 / 17").
    pub fn current_match(&mut self, cx: &App) -> Option<usize> {
        let (a, b) = (self.sel.start(), self.sel.end());
        if a == b {
            return None;
        }
        let ms = self.matches(cx);
        let i = ms.partition_point(|m| m.start < a);
        ms[i..].iter().take_while(|m| m.start == a).position(|m| m.end == b).map(|k| i + k)
    }

    /// The match to go to next: after the selection, or going back,
    /// before it, and whether the search wrapped round to reach it.
    pub fn next_match(&mut self, forward: bool, cx: &App) -> Option<(usize, bool)> {
        let from = if forward { self.sel.end() } else { self.sel.start() };
        search::step(self.matches(cx), |m| m.start, from, forward)
    }

    /// The first match at or after `from`, wrapping round: where a search
    /// typed in the find bar shows its first match.
    pub fn match_from(&mut self, from: DocPos, cx: &App) -> Option<usize> {
        search::step(self.matches(cx), |m| m.start, from, true).map(|(i, _)| i)
    }

    pub fn select_match(&mut self, i: usize, cx: &mut Context<Self>) {
        self.refresh_find(cx);
        let Some(m) = self.find.as_ref().and_then(|f| f.matches.get(i)).cloned() else { return };
        self.goal = None;
        self.change_selection(ViewSelection::new(m.start, m.end), Affinity::Downstream, cx);
    }

    pub fn select_range(&mut self, src: usize, range: Range<Pos>, cx: &mut Context<Self>) {
        let (a, b) = (self.clamp(DocPos::new(src, range.start), cx), self.clamp(DocPos::new(src, range.end), cx));
        self.goal = None;
        self.change_selection(ViewSelection::new(a, b), Affinity::Downstream, cx);
    }

    /// Replaces one match as one undo step, with the caret after the
    /// replacement. A match in a reading or in a read-only document is left
    /// as it is, and the answer is false.
    pub fn replace_match(&mut self, i: usize, template: &str, cx: &mut Context<Self>) -> bool {
        self.refresh_find(cx);
        let Some(f) = &self.find else { return false };
        let Some(m) = f.matches.get(i).cloned() else { return false };
        let src = m.start.src;
        if m.ruby.is_some() || self.read_only(src, cx) {
            return false;
        }
        let range = m.start.pos..m.end.pos;
        let Some(with) = f.query.matcher.replacement_in(self.doc(src, cx), range.clone(), template) else {
            return false;
        };
        let before = self.sel_in(src).unwrap_or(Selection::new(range.start, range.end));
        let edit = self.edit_doc(src, cx, |b| b.replace(StepKind::Replace, range, &with, InsertMode::Paste, before));
        let Some(e) = edit else { return false };
        self.sel = ViewSelection::caret(DocPos::new(src, e.replaced.inserted_end));
        self.goal = None;
        self.touch(cx);
        true
    }

    fn replaceable(&mut self, cx: &App) -> Vec<(usize, Selection)> {
        let mut per = Vec::new();
        for m in self.matches(cx).iter().filter(|m| m.ruby.is_none()) {
            if !matches!(per.last(), Some((src, _)) if *src == m.start.src) {
                per.push((m.start.src, Selection::new(m.start.pos, m.end.pos)));
            }
        }
        per.retain(|&(src, _)| !self.read_only(src, cx));
        per
    }

    /// Replaces every match, within the selection when the query
    /// says so: one undo step in each document, and across documents one
    /// group. Readings are left as they are. Returns how
    /// many matches were replaced.
    pub fn replace_all(&mut self, template: &str, cx: &mut Context<Self>) -> usize {
        let per = self.replaceable(cx);
        let Some(f) = &self.find else { return 0 };
        let (matcher, within) = (f.query.matcher.clone(), f.query.within.clone());
        let (Some(&(first, _)), Some(&(last, _))) = (per.first(), per.last()) else { return 0 };
        if per.len() > 1 {
            let sequence = self.source(first).read(cx).buffer().history().sequence().clone();
            let g = Group::new(&sequence, per.len());
            for &(src, _) in &per {
                self.source(src).update(cx, |m, _| m.set_group(Some(g)));
            }
            self.group = Some((g, first..=last));
        }
        let mut n = 0;
        for (src, first_match) in per {
            let local = within.as_ref().map(|w| self.part_in(w, src, cx));
            let model = self.source(src).read(cx);
            let mut next = model.doc().clone();
            let (changes, count) =
                search::replace_all(&mut next, &matcher, template, local, model.buffer().assist_state());
            if changes.is_empty() {
                continue;
            }
            cx.emit(EditorEvent::Snapshot {
                item: model.item().clone(),
                before: model.buffer().document_for_save(),
                reason: Reason::Replace,
            });
            let before = self.sel_in(src).unwrap_or(first_match);
            let done = self.edit_doc(src, cx, |b| {
                b.command(StepKind::Command, before, |d| {
                    *d = next;
                    // Redo restores this selection after applying the edits.
                    // Follow the same changes as the live view, in edit order.
                    let mut after = before;
                    for r in changes.iter().flat_map(|c| c.replacements()) {
                        after.anchor = r.map(after.anchor, false);
                        after.head = r.map(after.head, false);
                    }
                    (changes, after, count)
                })
            });
            n += done.unwrap_or(0);
        }
        self.end_group(cx);
        self.touch(cx);
        n
    }

    pub(super) fn part_in(&self, r: &Range<DocPos>, src: usize, cx: &App) -> Range<Pos> {
        let start = if r.start.src == src { r.start.pos } else { Pos::default() };
        let end = if r.end.src == src { r.end.pos } else { self.doc(src, cx).end() };
        start..end
    }
}
