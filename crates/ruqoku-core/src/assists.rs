//! Typing assists as pure functions: given the document, the
//! selection, the assist state and an editor event, they return the edits to
//! apply — the event's own edit and, separately, the assists' edits —
//! together with the resulting selections and the new assist state.

use std::ops::Range;

use crate::buffer::Buffer;
use crate::doc::{Document, Paragraph, Pos, Span};
use crate::edit::{self, Change, InsertMode};
use crate::history::{Selection, StepKind};
use crate::notation;
use crate::text::{self, FULLWIDTH_SPACE};
use crate::warnings;

/// Assist settings resolved for one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistConfig {
    pub bracket_pairing: bool,
    pub wrap_selection: bool,
    pub pairs: Vec<(char, char)>,
    pub convert_notation: bool,
    pub substitute_marks: bool,
    pub space_after_marks: bool,
    pub indent: bool,
    pub indent_suppressing: Vec<char>,
}

impl Default for AssistConfig {
    fn default() -> Self {
        crate::settings::AssistSettings::default().config(true, true)
    }
}

impl AssistConfig {
    fn closing_for(&self, open: char) -> Option<char> {
        self.pairs.iter().find(|p| p.0 == open).map(|p| p.1)
    }
    fn is_suppressing(&self, c: char) -> bool {
        self.indent_suppressing.contains(&c)
    }
}

/// A closing bracket that auto-close inserted, or that was typed together
/// with its opening bracket, which typing the same bracket steps over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub open: Pos,
    pub close: Pos,
    pub open_ch: char,
    pub close_ch: char,
}

impl Pending {
    fn inner_start(&self) -> Pos {
        Pos::new(self.open.para, self.open.off + self.open_ch.len_utf8())
    }
}

/// Per-document assist state, in memory only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssistState {
    pub pending: Vec<Pending>,
    literal_open: Option<Pos>,
    /// The paragraph whose leading full-width space the indent assist placed
    /// after `Enter`, and that typing has not yet confirmed.
    pub provisional: Option<usize>,
    /// The paragraph in which the writer declined the indent.
    pub declined: Option<usize>,
}

impl AssistState {
    pub(crate) fn empty_indent(&self, doc: &Document) -> Option<usize> {
        self.provisional.filter(|&p| p < doc.len() && doc.para(p).text == "\u{3000}")
    }

    pub(crate) fn indent_after(&self, changes: &[Change]) -> Option<usize> {
        changes.iter().try_fold(self.provisional?, |p, change| change.map_indent(p))
    }

    /// Paragraphs to write blank because their whole content is the assist's
    /// unconfirmed space, so that a crash or reload never leaves a lone space
    /// behind.
    pub fn blank_on_save(&self, doc: &Document) -> Vec<usize> {
        self.empty_indent(doc).into_iter().collect()
    }

    pub(crate) fn include_joined_indent(&self, doc: &Document, mut range: Range<Pos>) -> Range<Pos> {
        if range.start.para < range.end.para && range.end.off == 0 && self.empty_indent(doc) == Some(range.end.para) {
            range.end.off = FULLWIDTH_SPACE.len_utf8();
        }
        range
    }

    /// Maps paragraph indices through a change applied from outside the assist
    /// functions (undo, another pane). Pending brackets are dropped.
    pub fn map_through(&mut self, change: &edit::Change) {
        self.pending.clear();
        self.literal_open = None;
        self.provisional = self.provisional.and_then(|p| change.map_indent(p));
        self.declined = self.declined.and_then(|p| {
            let end = change.start + change.old.len();
            if p < change.start {
                Some(p)
            } else if p >= end {
                Some((p as isize + change.delta_paras()) as usize)
            } else if change.old.len() == 1 && change.new.len() == 1 {
                Some(p)
            } else {
                None
            }
        });
    }
}

struct Op {
    range: Range<Pos>,
    frag: Vec<Paragraph>,
    mode: InsertMode,
}

impl Op {
    fn delete(range: Range<Pos>) -> Op {
        Op { range, frag: vec![Paragraph::default()], mode: InsertMode::Typed }
    }
    fn replace_text(range: Range<Pos>, s: &str) -> Op {
        Op { range, frag: s.split('\n').map(Paragraph::new).collect(), mode: InsertMode::Typed }
    }
}

/// The outcome of an editor event. Its changes were worked out on a copy of
/// the document, so the buffer applies them as they are, without editing
/// again; each is in the document the previous one left.
#[derive(Clone, Debug)]
pub struct Plan {
    pub event_kind: StepKind,
    /// The event's own edit (empty when typing steps over a pending closing
    /// bracket).
    pub event: Vec<Change>,
    pub after_event: Selection,
    /// Automatic changes, recorded as one separate undo step.
    pub assists: Vec<Change>,
    pub after: Selection,
    pub state: AssistState,
    pub added_indent: Option<usize>,
}

impl Plan {
    fn none(sel: Selection, state: &AssistState) -> Plan {
        Plan {
            event_kind: StepKind::Typing,
            event: Vec::new(),
            after_event: sel,
            assists: Vec::new(),
            after: sel,
            state: state.clone(),
            added_indent: None,
        }
    }
}

struct Work {
    base: usize,
    doc: Document,
    changes: Vec<Change>,
}

impl Work {
    fn new(doc: &Document, paras: Range<usize>) -> Self {
        let base = paras.start.min(doc.len().saturating_sub(1));
        let end = paras.end.clamp(base + 1, doc.len());
        let slice = doc.paragraphs()[base..end].to_vec();
        Work { base, doc: Document::from_arcs(slice), changes: Vec::new() }
    }
    fn apply(&mut self, op: Op, tracked: &mut [(&mut Pos, bool)], st: &mut AssistState) -> &mut Change {
        let base = self.base;
        let local = Pos::new(op.range.start.para - base, op.range.start.off)..Pos::new(op.range.end.para - base, op.range.end.off);
        let mut e = edit::replace(&mut self.doc, local, &op.frag, op.mode);
        e.change.start += base;
        e.replaced.range.start.para += base;
        e.replaced.range.end.para += base;
        e.replaced.inserted_end.para += base;
        e.confirm_indent(st.provisional);
        for (p, after) in tracked.iter_mut() {
            **p = e.replaced.map(**p, *after);
        }
        st.literal_open = st.literal_open.filter(|p| !e.replaced.range.contains(p)).map(|p| e.replaced.map(p, true));
        for pd in &mut st.pending {
            pd.open = e.replaced.map(pd.open, false);
            pd.close = e.replaced.map(pd.close, true);
        }
        self.changes.push(e.change);
        self.changes.last_mut().unwrap()
    }
    fn para(&self, i: usize) -> &Paragraph {
        self.doc.para(i - self.base)
    }

    fn clear_lone_indent(&mut self, left: usize, tracked: &mut Pos, st: &mut AssistState) {
        if st.provisional == Some(left) && self.para(left).text == "\u{3000}" {
            let range = Pos::new(left, 0)..Pos::new(left, FULLWIDTH_SPACE.len_utf8());
            self.apply(Op::delete(range), &mut [(tracked, true)], st);
            st.provisional = None;
        }
    }
}

fn starts_with_space(p: &Paragraph) -> bool {
    p.text.starts_with(FULLWIDTH_SPACE)
}

fn retain_containing(pending: &mut Vec<Pending>, range: &Range<Pos>) {
    pending.retain(|p| p.inner_start() <= range.start && range.end <= p.close);
}

/// Event: an insertion — a typed character or an IME commit.
pub fn on_insert(
    doc: &Document,
    sel: Selection,
    input: &str,
    from_ime: bool,
    state: &AssistState,
    cfg: &AssistConfig,
) -> Plan {
    if input.is_empty() {
        return Plan::none(sel, state);
    }
    let kind = if from_ime { StepKind::Ime } else { StepKind::Typing };
    let mut st = state.clone();
    let first = input.chars().next().unwrap();
    let last = input.chars().last().unwrap();
    let single = input.chars().count() == 1;

    if cfg.bracket_pairing
        && cfg.wrap_selection
        && !sel.is_empty()
        && sel.start().para == sel.end().para
        && single
        && let Some(close) = cfg.closing_for(first)
    {
        let mut w = Work::new(doc, sel.start().para..sel.end().para + 1);
        let (mut s, mut e) = (sel.start(), sel.end());
        retain_containing(&mut st.pending, &(s..e));
        w.apply(Op::replace_text(s..s, input), &mut [(&mut s, true), (&mut e, true)], &mut st);
        let event = std::mem::take(&mut w.changes);
        let after_event = if sel.anchor <= sel.head { Selection::new(s, e) } else { Selection::new(e, s) };
        let open_at = Pos::new(s.para, s.off - first.len_utf8());
        w.apply(Op::replace_text(e..e, &close.to_string()), &mut [], &mut st);
        if cfg.indent && cfg.is_suppressing(first) {
            erase_indent(&mut w, open_at, first.len_utf8(), &mut [&mut s, &mut e], &mut st);
        }
        st.pending.push(Pending {
            open: Pos::new(s.para, s.off - first.len_utf8()),
            close: e,
            open_ch: first,
            close_ch: close,
        });
        let after = if sel.anchor <= sel.head { Selection::new(s, e) } else { Selection::new(e, s) };
        if st.provisional == Some(s.para) {
            st.provisional = None;
        }
        return Plan { event_kind: kind, event, after_event, assists: w.changes, after, state: st, added_indent: None };
    }

    if cfg.bracket_pairing && single {
        let caret = sel.end();
        if let Some(i) = st
            .pending
            .iter()
            .position(|p| p.close == caret && p.close_ch == first && (sel.is_empty() || p.inner_start() == sel.start()))
        {
            st.pending.remove(i);
            let next = Pos::new(caret.para, caret.off + first.len_utf8());
            return Plan::none(Selection::caret(next), &st);
        }
    }

    let ins = sel.start();
    let para_was_empty = sel.is_empty() && doc.para(ins.para).is_empty();
    let mut w = Work::new(doc, sel.start().para..sel.end().para + 1);
    let range = state.include_joined_indent(doc, sel.range());
    retain_containing(&mut st.pending, &range);
    let mut caret = sel.start();
    w.apply(Op::replace_text(range, input), &mut [(&mut caret, true)], &mut st);
    st.provisional = st.indent_after(&w.changes);
    let mut committed_start = ins;
    if caret.para != ins.para {
        w.clear_lone_indent(ins.para, &mut committed_start, &mut st);
    }
    if st.provisional == Some(ins.para) && w.para(ins.para).text != "　" {
        st.provisional = None;
    }
    let event = std::mem::take(&mut w.changes);

    let mut added_indent = None;
    let both = input.chars().count() == 2 && cfg.closing_for(first) == Some(last);
    if cfg.bracket_pairing && both {
        let close = Pos::new(caret.para, caret.off - last.len_utf8());
        st.pending.push(Pending {
            open: Pos::new(close.para, close.off - first.len_utf8()),
            close,
            open_ch: first,
            close_ch: last,
        });
        caret = close;
    }
    let after_event = Selection::caret(caret);

    if cfg.indent && cfg.is_suppressing(first) {
        let first_line_len = input.find('\n').unwrap_or(input.len());
        erase_indent(&mut w, ins, first_line_len, &mut [&mut caret, &mut committed_start], &mut st);
    }

    if cfg.bracket_pairing
        && !both
        && let Some(close) = cfg.closing_for(last)
    {
        let p = w.para(caret.para);
        let next = p.text[caret.off..].chars().next();
        if next.is_none_or(|c| {
            c.is_whitespace() || text::is_closing_bracket(c) || matches!(c, '、' | '。' | '！' | '？' | '…')
        }) {
            let open = Pos::new(caret.para, caret.off - last.len_utf8());
            w.apply(Op::replace_text(caret..caret, &close.to_string()), &mut [], &mut st);
            st.pending.push(Pending { open, close: caret, open_ch: last, close_ch: close });
        }
    }

    if cfg.convert_notation
        && last == text::CLOSE_RUBY
        && let Some((range, base, frag)) = find_construct(w.para(caret.para), caret, st.literal_open)
    {
        let r = Pos::new(caret.para, range.start)..Pos::new(caret.para, range.end);
        // The construct may start before the commit (even a half-width
        // ruby bar). Both offsets must refer to the converted text.
        w.apply(
            Op { range: r, frag: vec![frag], mode: InsertMode::Paste },
            &mut [(&mut committed_start, false), (&mut caret, true)],
            &mut st,
        )
        .keep_base(range, base);
    }

    if cfg.convert_notation && input.contains(text::OPEN_RUBY) {
        for para in committed_start.para..=caret.para {
            let line = &w.para(para).text;
            let start = if para == committed_start.para { committed_start.off } else { 0 };
            let end = if para == caret.para { caret.off } else { line.len() };
            let escapes: Vec<_> = line[start..end]
                .match_indices(text::OPEN_RUBY)
                .filter_map(|(i, _)| {
                    let open = start + i;
                    let bar = line[..open].chars().next_back().filter(|&c| text::is_bar(c))?;
                    Some(Pos::new(para, open - bar.len_utf8())..Pos::new(para, open))
                })
                .collect();
            if let Some(last) = escapes.last() {
                st.literal_open = Some(last.end);
            }
            for escape in escapes.into_iter().rev() {
                w.apply(Op::delete(escape), &mut [(&mut committed_start, false), (&mut caret, true)], &mut st);
            }
        }
    }

    if cfg.substitute_marks || cfg.space_after_marks {
        for para in (committed_start.para..=caret.para).rev() {
            let p = w.para(para);
            let start = if para == committed_start.para { committed_start.off } else { 0 };
            let end = if para == caret.para { caret.off } else { p.len() };
            let fixes = warnings::typed(p, para, start..end, cfg.substitute_marks, cfg.space_after_marks);
            for finding in fixes.into_iter().rev() {
                let (range, replacement) = finding.fix();
                w.apply(Op::replace_text(range, replacement), &mut [(&mut caret, true)], &mut st);
            }
        }
    }

    if para_was_empty {
        added_indent = indent_new_paragraph(&mut w, ins.para, first, &mut caret, &mut st, cfg);
    }

    Plan {
        event_kind: kind,
        event,
        after_event,
        assists: w.changes,
        after: Selection::caret(caret),
        state: st,
        added_indent,
    }
}

pub fn on_insert_name(
    doc: &Document,
    sel: Selection,
    name: &Paragraph,
    state: &AssistState,
    cfg: &AssistConfig,
) -> Plan {
    let mut st = state.clone();
    let mut caret = sel.start();
    let para = caret.para;
    let mut w = Work::new(doc, para..sel.end().para + 1);
    w.apply(
        Op { range: state.include_joined_indent(doc, sel.range()), frag: vec![name.clone()], mode: InsertMode::Paste },
        &mut [(&mut caret, true)],
        &mut st,
    );
    let event = std::mem::take(&mut w.changes);
    for change in &event {
        st.map_through(change);
    }
    let after_event = Selection::caret(caret);
    let para_was_empty = sel.is_empty() && doc.para(para).is_empty();
    let first = name.text.chars().next().filter(|_| para_was_empty);
    let added_indent = first.and_then(|first| indent_new_paragraph(&mut w, para, first, &mut caret, &mut st, cfg));
    Plan {
        event_kind: StepKind::Paste,
        event,
        after_event,
        assists: w.changes,
        after: Selection::caret(caret),
        state: st,
        added_indent,
    }
}

fn indent_new_paragraph(
    w: &mut Work,
    para: usize,
    first: char,
    caret: &mut Pos,
    st: &mut AssistState,
    cfg: &AssistConfig,
) -> Option<usize> {
    if !cfg.indent || first.is_whitespace() || cfg.is_suppressing(first) || st.declined == Some(para) {
        return None;
    }
    let start = Pos::new(para, 0);
    w.apply(Op::replace_text(start..start, "\u{3000}"), &mut [(caret, true)], st);
    Some(para)
}

fn erase_indent(w: &mut Work, at: Pos, len: usize, tracked: &mut [&mut Pos], st: &mut AssistState) {
    let p = w.para(at.para);
    let range = if at.off == 3 && starts_with_space(p) {
        Some(Pos::new(at.para, 0)..Pos::new(at.para, 3))
    } else if at.off == 0 && p.text.get(len..).is_some_and(|t| t.starts_with(FULLWIDTH_SPACE)) {
        Some(Pos::new(at.para, len)..Pos::new(at.para, len + 3))
    } else {
        None
    };
    if let Some(r) = range {
        let mut t: Vec<(&mut Pos, bool)> = tracked.iter_mut().map(|p| (&mut **p, true)).collect();
        w.apply(Op::delete(r), &mut t, st);
    }
}

fn find_construct(
    p: &Paragraph,
    at: Pos,
    literal_open: Option<Pos>,
) -> Option<(Range<usize>, Range<usize>, Paragraph)> {
    let caret = at.off;
    let literal_end = literal_open
        .filter(|pos| pos.para == at.para && pos.off < caret)
        .map_or(0, |pos| pos.off + text::OPEN_RUBY.len_utf8());
    let region_start = p.spans.iter().filter(|s| s.end <= caret).map(|s| s.end).max().unwrap_or(0).max(literal_end);
    let sub = &p.text[region_start..caret];
    let (base, raw) = notation::parse_raw(sub);
    let (span, src) = raw.last()?;
    if src.end != sub.len() {
        return None;
    }
    let range = region_start + src.start..region_start + src.end;
    if p.spans.iter().any(|s| s.start < range.end && range.start < s.end) {
        return None;
    }
    let text = base[span.start..span.end].to_string();
    let len = text.len();
    let frag = Paragraph::with_spans(text, vec![Span::new(0, len, span.kind.clone())]);
    if frag.spans.is_empty() {
        return None;
    }
    let start = range.start + sub[src.clone()].find(&frag.text)?;
    Some((range, start..start + frag.len(), frag))
}

pub fn on_backspace(doc: &Document, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    if !sel.is_empty() {
        return on_delete(doc, sel, state);
    }
    let caret = sel.head;
    if caret == doc.start() {
        return Plan::none(sel, state);
    }
    let mut st = state.clone();
    if cfg.bracket_pairing
        && let Some(i) = st.pending.iter().position(|p| p.close == caret && p.inner_start() == caret)
    {
        let p = st.pending.remove(i);
        let mut w = Work::new(doc, p.open.para..caret.para + 1);
        w.apply(Op::delete(p.open..caret), &mut [], &mut st);
        let event = std::mem::take(&mut w.changes);
        w.apply(Op::delete(p.open..Pos::new(p.open.para, p.open.off + p.close_ch.len_utf8())), &mut [], &mut st);
        return Plan {
            event_kind: StepKind::Delete,
            event,
            after_event: Selection::caret(p.open),
            assists: w.changes,
            after: Selection::caret(p.open),
            state: st,
            added_indent: None,
        };
    }
    let para = doc.para(caret.para);
    if caret.off == 3 && starts_with_space(para) {
        st.declined = Some(caret.para);
    }
    let range = if caret.off == 0 {
        let prev = caret.para - 1;
        Pos::new(prev, doc.para(prev).len())..caret
    } else {
        Pos::new(caret.para, text::prev_boundary(&para.text, caret.off))..caret
    };
    delete(doc, range, st)
}

pub fn on_delete(doc: &Document, sel: Selection, state: &AssistState) -> Plan {
    let range = if !sel.is_empty() {
        sel.range()
    } else {
        let caret = sel.head;
        let para = doc.para(caret.para);
        if caret.off == para.len() {
            if caret.para + 1 >= doc.len() {
                return Plan::none(sel, state);
            }
            caret..Pos::new(caret.para + 1, 0)
        } else {
            caret..Pos::new(caret.para, text::next_boundary(&para.text, caret.off))
        }
    };
    delete(doc, range, state.clone())
}

fn delete(doc: &Document, range: Range<Pos>, mut st: AssistState) -> Plan {
    let range = st.include_joined_indent(doc, range);
    if range.start.para != range.end.para {
        st.declined = None;
    }
    let mut w = Work::new(doc, range.start.para..range.end.para + 1);
    retain_containing(&mut st.pending, &range);
    let caret = range.start;
    w.apply(Op::delete(range), &mut [], &mut st);
    st.provisional = st.indent_after(&w.changes);
    plan_simple(StepKind::Delete, w.changes, caret, st)
}

fn plan_simple(kind: StepKind, event: Vec<Change>, caret: Pos, st: AssistState) -> Plan {
    Plan {
        event_kind: kind,
        event,
        after_event: Selection::caret(caret),
        assists: Vec::new(),
        after: Selection::caret(caret),
        state: st,
        added_indent: None,
    }
}

/// Event: a paragraph break. `Enter` and `Shift+Enter` both make one; there
/// is no soft line break.
pub fn on_paragraph_break(doc: &Document, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    let mut st = state.clone();
    st.pending.clear();
    let mut w = Work::new(doc, sel.start().para..sel.end().para + 1);
    let start = sel.start();
    let mut caret = start;
    let range = state.include_joined_indent(doc, sel.range());
    w.apply(Op::replace_text(range, "\n"), &mut [(&mut caret, true)], &mut st);
    let event = std::mem::take(&mut w.changes);
    let after_event = Selection::caret(caret);
    let left = start.para;
    let mut added_indent = None;
    st.provisional = st.indent_after(&event);
    w.clear_lone_indent(left, &mut caret, &mut st);
    st.provisional = st.provisional.filter(|&p| p == caret.para);
    st.declined = None;
    if cfg.indent {
        let moved = w.para(caret.para).text.chars().next();
        if moved.is_none_or(|c| !c.is_whitespace() && !cfg.is_suppressing(c)) {
            w.apply(
                Op::replace_text(Pos::new(caret.para, 0)..Pos::new(caret.para, 0), "\u{3000}"),
                &mut [(&mut caret, true)],
                &mut st,
            );
            st.provisional = Some(caret.para);
            added_indent = Some(caret.para);
        }
    }
    Plan {
        event_kind: StepKind::Break,
        event,
        after_event,
        assists: w.changes,
        after: Selection::caret(caret),
        state: st,
        added_indent,
    }
}

/// Event: the caret left paragraph `left` by an arrow key or a click. `sel`
/// is the selection after the move.
pub fn on_caret_leave<'a>(
    buffer: &'a Buffer,
    left: usize,
    sel: Selection,
    siblings: impl IntoIterator<Item = &'a Buffer>,
) -> Plan {
    let mut plan = on_blur(buffer, left, sel, siblings);
    plan.state.declined = None;
    plan
}

/// Event: the keyboard went elsewhere, such as to another pane or a list to
/// choose a name from, with the caret still in paragraph `left`.
pub fn on_blur<'a>(
    buffer: &'a Buffer,
    left: usize,
    sel: Selection,
    siblings: impl IntoIterator<Item = &'a Buffer>,
) -> Plan {
    let doc = buffer.doc();
    let mut st = buffer.assist_state().clone();
    st.pending.clear();
    let need_erase = st.empty_indent(doc) == Some(left);
    if need_erase && std::iter::once(buffer).chain(siblings).any(|b| b.history().redo_top().is_some()) {
        return Plan::none(sel, &st);
    }
    if st.provisional == Some(left) {
        st.provisional = None;
    }
    if !need_erase {
        return Plan::none(sel, &st);
    }
    let mut w = Work::new(doc, left..left + 1);
    let (mut a, mut h) = (sel.anchor, sel.head);
    w.apply(
        Op::delete(Pos::new(left, 0)..Pos::new(left, 3)),
        &mut [(&mut a, true), (&mut h, true)],
        &mut st,
    );
    Plan {
        event_kind: StepKind::Assist,
        event: Vec::new(),
        after_event: sel,
        assists: w.changes,
        after: Selection::new(a, h),
        state: st,
        added_indent: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::history::Sequence;

    fn fixture(s: &str) -> (Document, Pos) {
        let s = s.replace('␣', "\u{3000}");
        let mut caret = Pos::default();
        let mut paras = Vec::new();
        for (i, line) in s.split('↵').enumerate() {
            if let Some(off) = line.find('▮') {
                caret = Pos::new(i, off);
            }
            paras.push(Paragraph::new(line.replace('▮', "")));
        }
        (Document::from_paragraphs(paras), caret)
    }

    fn render(doc: &Document, caret: Pos) -> String {
        let mut out = Vec::new();
        for (i, p) in doc.paragraphs().iter().enumerate() {
            let mut t = p.text.clone();
            if i == caret.para {
                t.insert(caret.off, '▮');
            }
            out.push(t.replace('\u{3000}', "␣"));
        }
        out.join("↵")
    }

    struct Ed {
        buf: Buffer,
        sel: Selection,
        cfg: AssistConfig,
    }

    impl Ed {
        fn new(s: &str) -> Self {
            let (doc, caret) = fixture(s);
            Ed { buf: Buffer::new(doc, false, Sequence::new()), sel: Selection::caret(caret), cfg: AssistConfig::default() }
        }
        fn doc(&self) -> &Document {
            self.buf.doc()
        }
        fn run(&mut self, plan: Plan) -> &mut Self {
            self.sel = self.buf.run(plan, self.sel);
            self
        }
        fn ty(&mut self, s: &str) -> &mut Self {
            let p = on_insert(self.buf.doc(), self.sel, s, false, self.buf.assist_state(), &self.cfg);
            self.run(p)
        }
        fn ime(&mut self, s: &str) -> &mut Self {
            let p = on_insert(self.buf.doc(), self.sel, s, true, self.buf.assist_state(), &self.cfg);
            self.run(p)
        }
        fn name(&mut self) -> &mut Self {
            let name = Paragraph::with_spans("小夜", vec![Span::new(0, 6, crate::doc::SpanKind::Ruby("さよ".into()))]);
            let p = on_insert_name(self.buf.doc(), self.sel, &name, self.buf.assist_state(), &self.cfg);
            self.run(p)
        }
        fn enter(&mut self) -> &mut Self {
            let p = on_paragraph_break(self.buf.doc(), self.sel, self.buf.assist_state(), &self.cfg);
            self.run(p)
        }
        fn bs(&mut self) -> &mut Self {
            let p = on_backspace(self.buf.doc(), self.sel, self.buf.assist_state(), &self.cfg);
            self.run(p)
        }
        fn click(&mut self, at: Pos) -> &mut Self {
            let left = self.sel.head.para;
            self.sel = Selection::caret(at);
            let p = on_caret_leave(&self.buf, left, self.sel, []);
            self.run(p)
        }
        fn undo_once(&mut self) -> &mut Self {
            self.sel = self.buf.undo().expect("a step to undo");
            self
        }
        fn show(&self) -> String {
            render(self.buf.doc(), self.sel.head)
        }
    }

    #[test]
    fn punctuation_follows_commits_and_undo_restores_literal_input() {
        let mut e = Ed::new("▮");
        assert_eq!(e.ty("「").ty(".").ty(".").ty(".").show(), "「……▮」");
        assert_eq!(e.undo_once().show(), "「...▮」");
        assert_eq!(e.ty("あ").show(), "「...あ▮」");
        let mut e = Ed::new("▮");
        assert_eq!(e.ty("「").ty("-").ty("-").ime("え！？").show(), "「――え！？▮」");
        assert_eq!(e.ime("本当？").ty("」").show(), "「――え！？␣本当？」▮");
        let mut e = Ed::new("前▮後");
        assert_eq!(e.ime("え？本当...待て！！逃げるな--").show(), "前え？␣本当……待て！！␣逃げるな――▮後");
        assert_eq!(e.undo_once().show(), "前え？本当...待て！！逃げるな--▮後");
        assert_eq!(e.undo_once().show(), "前▮後");
    }

    #[test]
    fn typing_does_not_reformat_existing_prose_or_interfere_with_punctuation() {
        assert_eq!(Ed::new("雨…▮").ty("…").show(), "雨……▮");
        assert_eq!(Ed::new("「何▮」").ty("？").ty("…").ty("…").show(), "「何？……▮」");
        assert_eq!(Ed::new("前▮後").ty("！").show(), "前！▮後");
        assert_eq!(Ed::new("前...▮").ty("後").show(), "前...後▮");
        assert_eq!(Ed::new("▮").ime("「何！？」").show(), "「何！？」▮");
        let mut e = Ed::new("前▮");
        e.cfg.substitute_marks = false;
        assert_eq!(e.ime("...え？次").show(), "前...え？␣次▮");
        e.cfg.space_after_marks = false;
        assert_eq!(e.ime("！次--").show(), "前...え？␣次！次--▮");
    }

    #[test]
    fn punctuation_preserves_ruby_across_commits() {
        let mut e = Ed::new("前|▮");
        e.ime("東京《とうきょう》");
        assert_eq!(e.doc().para(0).text, "前東京");
        assert_eq!(e.sel.head, e.doc().end());
        let mut e = Ed::new("前｜空《▮");
        e.ty(".").ty(".").ty(".").ty("》");
        assert_eq!(notation::write_paragraph(e.doc().para(0)), "前｜空《...》");
    }

    #[test]
    fn punctuation_and_dialogue_indent_share_an_ime_commit() {
        for before in ["▮␣続き", "␣▮続き"] {
            let mut e = Ed::new(before);
            assert_eq!(e.ime("「え？次...」").show(), "「え？␣次……」▮続き");
            assert_eq!(e.undo_once().undo_once().show(), before);
        }
    }

    #[test]
    fn bracket_examples() {
        assert_eq!(Ed::new("彼は言った。▮").ty("「").show(), "彼は言った。「▮」");
        assert_eq!(Ed::new("▮").ime("「」").show(), "「▮」");
        let mut e = Ed::new("▮");
        e.cfg.indent = false;
        assert_eq!(e.ty("「").ty("こんにちは").ty("」").show(), "「こんにちは」▮");
        let mut e = Ed::new("▮");
        e.cfg.indent = false;
        assert_eq!(e.ty("「").bs().show(), "▮");
        assert_eq!(Ed::new("▮こんにちは").ty("「").show(), "「▮こんにちは");
        let mut e = Ed::new("彼は▮");
        assert_eq!(e.ime("こう言った「").show(), "彼はこう言った「▮」");
        assert_eq!(Ed::new("▮").ty("「").ime("朝\n").bs().ty("」").show(), "「朝」▮");
    }

    #[test]
    fn wrap_selection() {
        let mut e = Ed::new("彼はこんにちはと言った");
        e.sel = Selection::new(Pos::new(0, 6), Pos::new(0, 21));
        e.ty("「");
        assert_eq!(e.doc().para(0).text, "彼は「こんにちは」と言った");
        assert_eq!(e.sel, Selection::new(Pos::new(0, 9), Pos::new(0, 24)));
        assert_eq!(e.ty("」").show(), "彼は「こんにちは」▮と言った");
    }

    #[test]
    fn opening_bracket_before_an_indent_does_not_close_before_the_text() {
        for at in ["▮␣続き", "␣▮続き"] {
            let mut e = Ed::new(at);
            assert_eq!(e.ty("「").show(), "「▮続き");
            assert_eq!(e.undo_once().undo_once().show(), at);
        }
        assert_eq!(Ed::new("▮␣").ty("「").show(), "「▮」");
    }

    #[test]
    fn indent_examples() {
        let mut e = Ed::new("␣雨が降っていた。▮");
        assert_eq!(e.enter().show(), "␣雨が降っていた。↵␣▮");
        let mut e = Ed::new("␣雨が降っていた。▮");
        e.enter();
        assert_eq!(e.ty("「").show(), "␣雨が降っていた。↵「▮」");
        let mut e = Ed::new("␣雨が降っていた。▮");
        e.enter();
        assert_eq!(e.enter().show(), "␣雨が降っていた。↵↵␣▮");
        assert_eq!(Ed::new("▮").ty("雨").show(), "␣雨▮");
        assert_eq!(Ed::new("␣▮こんにちは").ty("「").show(), "「▮こんにちは");
        assert_eq!(Ed::new("␣雨が▮降っていた。").enter().show(), "␣雨が↵␣▮降っていた。");
    }

    #[test]
    fn a_break_and_its_assist_each_remember_which_indent_is_provisional() {
        let mut e = Ed::new("雨▮雪");
        e.enter();
        let delete = on_delete(e.doc(), e.sel, e.buf.assist_state());
        e.run(delete);
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n");
        e.undo_once();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n　雪");
        e.sel = e.buf.redo().unwrap();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n");

        e.enter();
        assert_eq!(e.buf.blank_on_save(), [2]);
        e.undo_once();
        assert_eq!(e.buf.blank_on_save(), [1]);
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n");
        e.buf.redo().unwrap();
        assert_eq!(e.buf.blank_on_save(), [2]);
    }

    #[test]
    fn backspace_after_undoing_the_second_indent_keeps_the_first_one_provisional() {
        let mut e = Ed::new("雨▮");
        e.enter().enter().undo_once().bs();
        assert_eq!(e.show(), "雨↵␣▮");
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n");
        e.undo_once();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n");
        e.buf.redo().unwrap();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n");
    }

    #[test]
    fn enter_over_an_existing_break_retires_the_old_indent_with_the_new_assist() {
        let mut e = Ed::new("雨↵風▮");
        e.enter().ty("雪").undo_once();
        e.sel = Selection::new(Pos::new(0, "雨".len()), Pos::new(1, 0));
        e.enter();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n　風\n");
        assert_eq!(e.show(), "雨↵␣▮風↵");
        e.undo_once();
        assert_eq!(e.buf.blank_on_save(), [2]);
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n風\n");
        e.buf.redo().unwrap();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n　風\n");
    }

    #[test]
    fn enter_that_changes_nothing_preserves_the_restored_indent_and_redo() {
        let mut e = Ed::new("雨↵␣風▮");
        e.enter().ty("雪").undo_once();
        e.sel = Selection::new(Pos::new(0, "雨".len()), Pos::new(1, 0));
        let version = e.buf.version();
        e.enter();
        assert_eq!(e.buf.version(), version);
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n　風\n");
        e.buf.redo().unwrap();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n　風\n　雪");
    }

    #[test]
    fn a_multiline_commit_after_the_indent_leaves_its_line_blank() {
        let mut e = Ed::new("雨▮↵風");
        e.enter().ty("雪").undo_once();
        e.sel = Selection::new(e.sel.head, e.doc().end());
        e.ime("\n晴");
        assert_eq!(e.show(), "雨↵↵晴▮");
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n晴");
        e.undo_once();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n風");
    }

    #[test]
    fn turning_off_indentation_before_enter_cleans_up_only_the_automatic_space() {
        let mut e = Ed::new("雨▮");
        e.enter().ty("雪").undo_once();
        e.cfg.indent = false;
        e.enter();
        assert_eq!(e.show(), "雨↵↵▮");
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n");
        e.undo_once();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n");
        e.buf.redo().unwrap();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n");

        let mut typed = Ed::new("雨↵␣▮");
        typed.cfg.indent = false;
        assert_eq!(typed.enter().show(), "雨↵␣↵▮");
    }

    #[test]
    fn turning_off_indentation_then_leaving_a_restored_space_keeps_redo() {
        let mut e = Ed::new("雨▮");
        e.enter().ty("雪").undo_once();
        e.cfg.indent = false;
        e.click(Pos::default());
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n");
        e.buf.redo().unwrap();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n　雪");
    }

    #[test]
    fn breaking_before_an_auto_indent_does_not_turn_it_into_a_typed_space() {
        let mut e = Ed::new("雨▮");
        e.enter();
        e.sel = Selection::caret(Pos::new(1, 0));
        e.enter();
        assert_eq!(e.buf.blank_on_save(), [2]);
        e.undo_once();
        assert_eq!(e.buf.blank_on_save(), [1]);
        e.buf.redo().unwrap();
        assert_eq!(e.buf.document_for_save().plain_text(), "雨\n\n");
    }

    #[test]
    fn declined_indent() {
        let mut e = Ed::new("␣雨。▮");
        e.enter();
        e.bs();
        assert_eq!(e.show(), "␣雨。↵▮");
        assert_eq!(e.ty("雨").show(), "␣雨。↵雨▮");
        let mut e = Ed::new("␣雨。▮");
        e.enter().bs().bs();
        assert_eq!(e.show(), "␣雨。▮");
    }

    #[test]
    fn an_inserted_name_starts_a_paragraph_as_typing_would() {
        let named = |s: &str| {
            let mut e = Ed::new(s);
            e.name();
            e
        };
        assert_eq!(named("▮").doc().para(0).text, "\u{3000}小夜");
        assert_eq!(named("▮").sel.head, Pos::new(0, 9), "the caret is after the name");
        assert_eq!(named("␣▮").doc().para(0).text, "\u{3000}小夜");
        assert_eq!(named("彼と▮").doc().para(0).text, "彼と小夜");
        assert_eq!(named("▮").doc().para(0).spans[0].range(), 3..9, "the ruby stays on the name");

        let mut e = named("▮");
        e.undo_once();
        assert_eq!(e.doc().para(0).text, "小夜", "the indent is its own step");
        e.undo_once();
        assert_eq!(e.doc().para(0).text, "");

        let mut e = Ed::new("␣雨。▮");
        e.enter().bs().name();
        assert_eq!(e.doc().para(1).text, "小夜", "an indent taken out stays out");
        let mut e = Ed::new("▮");
        e.cfg.indent = false;
        assert_eq!(e.name().doc().para(0).text, "小夜");
    }

    #[test]
    fn caret_leave_removes_lone_space() {
        let mut e = Ed::new("␣雨。▮");
        e.enter().click(Pos::new(0, 3));
        assert_eq!(e.doc().para(1).text, "");
        assert_eq!(e.buf.blank_on_save(), Vec::<usize>::new());
        let mut e = Ed::new("␣雨。▮");
        e.enter();
        assert_eq!(e.buf.blank_on_save(), vec![1]);
    }

    #[test]
    fn assists_separately_undoable() {
        let mut e = Ed::new("彼は言った。▮");
        e.ty("「");
        e.undo_once();
        assert_eq!(e.show(), "彼は言った。「▮");
        e.undo_once();
        assert_eq!(e.show(), "彼は言った。▮");
        let mut e = Ed::new("␣▮");
        e.ty("「");
        e.undo_once();
        assert_eq!(e.show(), "␣「▮");
    }

    #[test]
    fn typed_literal_ruby_openings_survive_the_closing_bracket_and_round_trip() {
        for bar in ["｜", "|"] {
            let mut e = Ed::new("看板▮");
            assert_eq!(e.ty(bar).ty("《").show(), "看板《▮");
            assert_eq!(e.ime("秘密").ty("》").show(), "看板《秘密》▮");
            e.ime("と｜鍵《かぎ》").ime("と《《大事》》");
            let p = e.doc().para(0);
            assert_eq!(p.text, "看板《秘密》と鍵と大事");
            assert_eq!(notation::write_paragraph(p), "看板｜《秘密》と｜鍵《かぎ》と《《大事》》");
        }
        let mut e = Ed::new("▮");
        e.cfg.indent = false;
        assert_eq!(e.ime("看板｜《秘密》と|《鍵》").show(), "看板《秘密》と《鍵》▮");
        assert_eq!(e.undo_once().show(), "看板｜《秘密》と|《鍵》▮");
        e.cfg.convert_notation = false;
        assert_eq!(e.ty("｜《").show(), "看板｜《秘密》と|《鍵》｜《▮");
    }

    #[test]
    fn typed_notation() {
        let mut e = Ed::new("▮");
        e.cfg.indent = false;
        e.ime("｜鏤刻《るこく》");
        assert_eq!(notation::write_paragraph(e.doc().para(0)), "｜鏤刻《るこく》");
        assert_eq!(e.doc().para(0).text, "鏤刻");
        assert_eq!(e.sel.head, Pos::new(0, 6));
        e.undo_once();
        assert_eq!(e.doc().para(0).text, "｜鏤刻《るこく》");

        let mut e = Ed::new("鏤刻▮");
        e.cfg.indent = false;
        for c in ["《", "る", "こ", "く", "》"] {
            e.ty(c);
        }
        assert_eq!(e.doc().para(0).text, "鏤刻");
        assert_eq!(e.doc().para(0).spans.len(), 1);

        let mut e = Ed::new("▮");
        e.cfg.indent = false;
        e.ime("《《強調》》");
        assert_eq!(notation::write_paragraph(e.doc().para(0)), "《《強調》》");

        let mut e = Ed::new("魔法▮");
        e.cfg.indent = false;
        e.cfg.pairs.push(('《', '》'));
        e.ty("《").ty("ファイアボール").ty("》");
        assert_eq!(e.doc().para(0).text, "魔法《ファイアボール》");
        assert!(e.doc().para(0).spans.is_empty());
    }

    #[test]
    fn pair_delete_only_when_pending() {
        let mut e = Ed::new("「▮」");
        e.cfg.indent = false;
        e.bs();
        assert_eq!(e.show(), "▮」");
    }

    #[test]
    fn selection_across_paragraphs_is_replaced_whole() {
        let sel = Selection::new(Pos::new(0, 1), Pos::new(1, 1));
        for (input, want) in [(Some("X"), "aXd"), (Some("エ"), "aエd"), (None, "ad")] {
            let mut e = Ed::new("ab↵cd");
            e.cfg.indent = false;
            e.sel = sel;
            match input {
                Some(s) if s.is_ascii() => e.ty(s),
                Some(s) => e.ime(s),
                None => e.bs(),
            };
            assert_eq!(e.doc().plain_text(), want);
        }
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::history::Sequence;
    use proptest::prelude::*;

    const PIECES: [&str; 18] = [
        "あ", "雨", "字", "a", " ", "\u{3000}", "「", "」", "『", "』", "（", "）", "《", "》", "｜", "、", "。",
        "e\u{301}",
    ];

    fn piece() -> impl Strategy<Value = &'static str> {
        prop::sample::select(&PIECES[..])
    }

    fn text(max: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(piece(), 0..max).prop_map(|v| v.concat())
    }

    #[derive(Clone, Debug)]
    enum Event {
        Type(&'static str),
        Commit(String),
        Backspace,
        Delete,
        Break,
        ToggleIndent,
        Select(usize, usize, usize, usize),
    }

    fn event() -> impl Strategy<Value = Event> {
        prop_oneof![
            4 => piece().prop_map(Event::Type),
            2 => prop::collection::vec(prop_oneof![5 => piece(), 1 => Just("\n")], 1..5)
                .prop_map(|v| Event::Commit(v.concat())),
            2 => Just(Event::Backspace),
            1 => Just(Event::Delete),
            2 => Just(Event::Break),
            1 => Just(Event::ToggleIndent),
            2 => any::<(usize, usize, usize, usize)>().prop_map(|(a, b, c, d)| Event::Select(a, b, c, d)),
        ]
    }

    fn config() -> impl Strategy<Value = AssistConfig> {
        any::<(bool, bool, bool, bool, bool)>().prop_map(|(pairing, wrap, convert, indent, angle)| {
            let mut c = AssistConfig {
                bracket_pairing: pairing,
                wrap_selection: wrap,
                convert_notation: convert,
                indent,
                ..AssistConfig::default()
            };
            if angle {
                c.pairs.push(('《', '》'));
            }
            c
        })
    }

    fn pos(doc: &Document, para: usize, off: usize) -> Pos {
        let para = para % doc.len();
        let b = text::grapheme_boundaries(&doc.para(para).text);
        Pos::new(para, b[off % b.len()])
    }

    fn valid(doc: &Document, s: Selection) -> bool {
        [s.anchor, s.head].iter().all(|&p| p.para < doc.len() && doc.clamp(p) == p)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1500))]

        #[test]
        fn assists_undo_to_the_state_before(
            paras in prop::collection::vec(text(8), 1..4),
            mut cfg in config(),
            events in prop::collection::vec(event(), 1..16),
        ) {
            let mut buf = Buffer::new(notation::read_document(&paras.join("\n")), false, Sequence::new());
            let mut sel = Selection::default();
            for ev in events {
                let plan = match ev {
                    Event::ToggleIndent => {
                        cfg.indent = !cfg.indent;
                        continue;
                    }
                    Event::Select(a, b, c, d) => {
                        let left = sel.head.para;
                        sel = Selection::new(pos(buf.doc(), a, b), pos(buf.doc(), c, d));
                        if sel.head.para == left {
                            continue;
                        }
                        on_caret_leave(&buf, left, sel, [])
                    }
                    Event::Type(s) => on_insert(buf.doc(), sel, s, false, buf.assist_state(), &cfg),
                    Event::Commit(ref s) => on_insert(buf.doc(), sel, s, true, buf.assist_state(), &cfg),
                    Event::Backspace => on_backspace(buf.doc(), sel, buf.assist_state(), &cfg),
                    Event::Delete => on_delete(buf.doc(), sel, buf.assist_state()),
                    Event::Break => on_paragraph_break(buf.doc(), sel, buf.assist_state(), &cfg),
                };
                let before = (buf.doc().clone(), sel);
                let blanks = buf.blank_on_save();
                let mut evented = before.0.clone();
                for c in &plan.event {
                    c.apply(&mut evented);
                }
                let event_changes = plan.event.iter().any(|c| !c.is_noop());
                let assists_change = plan.assists.iter().any(|c| !c.is_noop());
                let after_event = plan.after_event;
                prop_assert!(valid(&evented, after_event), "{ev:?}: {after_event:?} in {evented:?}");

                buf.close_group();
                let n = buf.history().undo_len();
                sel = buf.run(plan, sel);
                let after = (buf.doc().clone(), sel);
                prop_assert!(valid(&after.0, sel), "{ev:?}: {sel:?} in {:?}", after.0);
                let steps = buf.history().undo_len() - n;
                prop_assert_eq!(steps, usize::from(event_changes) + usize::from(assists_change), "{:?}", ev);
                if steps == 0 {
                    prop_assert_eq!(&after.0, &before.0, "{:?}: a change without a step", ev);
                    prop_assert_eq!(buf.blank_on_save(), blanks, "{:?}: saved text changed without a step", ev);
                    continue;
                }

                let mut probe = buf.clone();
                if steps == 2 {
                    let s = probe.undo().unwrap();
                    prop_assert_eq!(probe.doc(), &evented, "{:?}: undoing the assists", ev);
                    prop_assert_eq!(s, after_event, "{:?}", ev);
                }
                let s = probe.undo().unwrap();
                prop_assert_eq!(probe.doc(), &before.0, "{:?}: undoing the event", ev);
                prop_assert_eq!(probe.blank_on_save(), blanks, "{:?}: undo changed the saved text", ev);
                let want = if event_changes { before.1 } else { after_event };
                prop_assert_eq!(s, want, "{:?}", ev);
                let mut s = s;
                for _ in 0..steps {
                    s = probe.redo().unwrap();
                }
                prop_assert_eq!(probe.doc(), &after.0, "{:?}: redo", ev);
                prop_assert_eq!(probe.blank_on_save(), buf.blank_on_save(), "{:?}: redo changed the saved text", ev);
                prop_assert_eq!(s, after.1, "{:?}: redo", ev);
            }
        }
    }
}
