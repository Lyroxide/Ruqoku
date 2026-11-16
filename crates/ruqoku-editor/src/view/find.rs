//! Find and replace in the view (ED-32 to ED-37). The view finds a query's
//! matches in every document it shows, so in the Continuous view the whole
//! stitched text (ED-37). It keeps them current as the text changes, paints
//! them, and replaces them following the span rules of §5.1 (ED-36).
//!
//! Matches are cached per paragraph, keyed by the paragraph's address. An
//! edit makes new paragraphs only where it changes text and shares the rest,
//! so a keystroke searches one paragraph again, not every document.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{App, Context, EntityId};

use ruqoku_core::doc::{Paragraph, Pos, SpanKind};
use ruqoku_core::edit::InsertMode;
use ruqoku_core::history::{Group, Selection, StepKind};
use ruqoku_core::search::{self, Matcher};
use ruqoku_text::Affinity;

use super::{DocPos, EditorView, ViewSelection};

/// What the view looks for.
#[derive(Clone, Debug)]
pub struct FindQuery {
    pub matcher: Matcher,
    /// Only matches inside this range count: "search within selection"
    /// (ED-34). It follows edits like the caret does.
    pub within: Option<Range<DocPos>>,
}

/// A match in the view. It lies in one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindMatch {
    pub start: DocPos,
    pub end: DocPos,
    /// The match is in the reading of this ruby span, and `start..end` is
    /// the span's base. Replace leaves it alone (ED-35).
    pub ruby: Option<usize>,
}

/// A paragraph's matches: byte ranges, each with the ruby span whose
/// reading matched, if it was a reading.
type ParaMatches = Arc<[(Range<usize>, Option<usize>)]>;

pub(super) struct Find {
    pub(super) query: FindQuery,
    /// Each source's model and buffer version when `matches` was found.
    seen: Vec<(EntityId, u64)>,
    pub(super) matches: Vec<FindMatch>,
    /// The Arc keeps each address from being reused while it is a key.
    paras: HashMap<usize, (Arc<Paragraph>, ParaMatches)>,
}

impl Find {
    fn new(query: FindQuery) -> Self {
        Find { query, seen: Vec::new(), matches: Vec::new(), paras: HashMap::new() }
    }

    /// Forgets which texts the matches were found in, after the documents
    /// shown changed.
    pub(super) fn invalidate(&mut self) {
        self.seen.clear();
    }

    /// The query's matches in one paragraph: in its text, and in readings
    /// when the query includes ruby text, in order.
    fn search(m: &Matcher, p: &Paragraph) -> ParaMatches {
        let mut out: Vec<(Range<usize>, Option<usize>)> = m.find_in(&p.text).into_iter().map(|r| (r, None)).collect();
        if m.includes_ruby() {
            for (k, s) in p.spans.iter().enumerate() {
                if let SpanKind::Ruby(reading) = &s.kind
                    && !m.find_in(reading).is_empty()
                {
                    out.push((s.start..s.end, Some(k)));
                }
            }
            out.sort_by_key(|(r, ruby)| (r.start, r.end, ruby.is_some()));
        }
        out.into()
    }
}

impl EditorView {
    /// Starts or stops looking for a query (ED-32). Its matches are
    /// highlighted until it stops.
    pub fn set_find(&mut self, query: Option<FindQuery>, cx: &mut Context<Self>) {
        self.find = query.map(Find::new);
        cx.notify();
    }

    pub fn find_query(&self) -> Option<&FindQuery> {
        self.find.as_ref().map(|f| &f.query)
    }

    /// Brings the matches up to date with every source's text.
    pub(super) fn refresh_find(&mut self, cx: &App) {
        let Some(f) = &mut self.find else { return };
        let seen: Vec<(EntityId, u64)> =
            self.sources.iter().map(|s| (s.model.entity_id(), s.model.read(cx).buffer().version())).collect();
        if f.seen == seen {
            return;
        }
        let mut old = std::mem::take(&mut f.paras);
        let mut matches = Vec::new();
        let within = f.query.within.clone();
        for (src, s) in self.sources.iter().enumerate() {
            for (i, p) in s.model.read(cx).doc().paragraphs().iter().enumerate() {
                let key = Arc::as_ptr(p) as usize;
                let found = match old.remove(&key) {
                    Some((_, found)) => found,
                    None => Find::search(&f.query.matcher, p),
                };
                for (r, ruby) in found.iter() {
                    let (start, end) = (DocPos::new(src, Pos::new(i, r.start)), DocPos::new(src, Pos::new(i, r.end)));
                    if within.as_ref().is_none_or(|w| w.start <= start && end <= w.end) {
                        matches.push(FindMatch { start, end, ruby: *ruby });
                    }
                }
                f.paras.insert(key, (p.clone(), found));
            }
        }
        f.matches = matches;
        f.seen = seen;
    }

    /// The matches in reading order, across every document shown (ED-37).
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

    /// The match to go to next (ED-32): after the selection, or going back,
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

    /// Selects a match and scrolls it into view.
    pub fn select_match(&mut self, i: usize, cx: &mut Context<Self>) {
        self.refresh_find(cx);
        let Some(m) = self.find.as_ref().and_then(|f| f.matches.get(i)).cloned() else { return };
        self.goal = None;
        self.change_selection(ViewSelection::new(m.start, m.end), Affinity::Downstream, cx);
    }

    /// Selects a range of one document and scrolls it into view (SR-4).
    pub fn select_range(&mut self, src: usize, range: Range<Pos>, cx: &mut Context<Self>) {
        let (a, b) = (self.clamp(DocPos::new(src, range.start), cx), self.clamp(DocPos::new(src, range.end), cx));
        self.goal = None;
        self.change_selection(ViewSelection::new(a, b), Affinity::Downstream, cx);
    }

    /// Replaces one match (ED-33) as one undo step, with the caret after the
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
        let line = &self.doc(src, cx).para(range.start.para).text;
        let with = f.query.matcher.replacement(line, range.start.off..range.end.off, template);
        let before = match self.sel.in_one() {
            Some((s, sel)) if s == src => sel,
            _ => Selection::new(range.start, range.end),
        };
        let edit = self.edit_doc(src, cx, |b| {
            b.replace(StepKind::Command, range, &[Paragraph::new(with)], InsertMode::Typed, before)
        });
        let Some(e) = edit else { return false };
        self.sel = ViewSelection::caret(DocPos::new(src, e.inserted_end));
        self.goal = None;
        self.touch(cx);
        true
    }

    /// The documents "Replace all" would change, with how many matches each:
    /// those with matches outside readings that can be edited.
    pub fn replaceable(&mut self, cx: &App) -> Vec<(usize, usize)> {
        let mut per: Vec<(usize, usize)> = Vec::new();
        for m in self.matches(cx).iter().filter(|m| m.ruby.is_none()) {
            match per.last_mut() {
                Some((src, n)) if *src == m.start.src => *n += 1,
                _ => per.push((m.start.src, 1)),
            }
        }
        per.retain(|&(src, _)| !self.read_only(src, cx));
        per
    }

    /// Replaces every match (ED-33), within the selection when the query
    /// says so: one undo step in each document, and across documents one
    /// group (ED-53). Readings are left as they are (ED-35). Returns how
    /// many matches were replaced.
    pub fn replace_all(&mut self, template: &str, cx: &mut Context<Self>) -> usize {
        let per = self.replaceable(cx);
        let Some(f) = &self.find else { return 0 };
        let (matcher, within) = (f.query.matcher.clone(), f.query.within.clone());
        let (Some(&(first, _)), Some(&(last, _))) = (per.first(), per.last()) else { return 0 };
        if per.len() > 1 {
            let sequence = self.model(first).read(cx).buffer().history().sequence().clone();
            let g = Group::new(&sequence, per.len());
            for &(src, _) in &per {
                self.model(src).update(cx, |m, _| m.set_group(Some(g)));
            }
            self.group = Some((g, first..=last));
        }
        let mut n = 0;
        for &(src, _) in &per {
            let local = within.as_ref().map(|w| self.part_in(w, src, cx));
            let before = match self.sel.in_one() {
                Some((s, sel)) if s == src => sel,
                _ => Selection::default(),
            };
            let done = self.edit_doc(src, cx, |b| {
                b.command(StepKind::Command, before, |d| {
                    let changes = search::replace_all(d, &matcher, template, local);
                    let k = changes.len();
                    (changes, before, k)
                })
            });
            n += done.unwrap_or(0);
        }
        self.end_group(cx);
        self.touch(cx);
        n
    }

    /// The part of a range of the view in one document.
    fn part_in(&self, r: &Range<DocPos>, src: usize, cx: &App) -> Range<Pos> {
        let start = if r.start.src == src { r.start.pos } else { Pos::default() };
        let end = if r.end.src == src { r.end.pos } else { self.doc(src, cx).end() };
        start..end
    }
}
