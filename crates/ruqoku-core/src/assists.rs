//! Typing assists as pure functions: given the document, the
//! selection, the assist state and an editor event, they return the edits to
//! apply — the event's own edit and, separately, the assists' edits —
//! together with the resulting selections and the new assist state.

use std::ops::Range;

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
    /// Paragraph indentation for this document.
    pub indent: bool,
    pub indent_suppressing: Vec<char>,
}

impl Default for AssistConfig {
    fn default() -> Self {
        let pairs = vec![('「', '」'), ('『', '』'), ('（', '）'), ('【', '】')];
        AssistConfig {
            bracket_pairing: true,
            wrap_selection: true,
            indent_suppressing: pairs.iter().map(|p| p.0).collect(),
            pairs,
            convert_notation: true,
            substitute_marks: true,
            space_after_marks: true,
            indent: true,
        }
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
    /// The paragraph whose leading full-width space the indent assist placed
    /// after `Enter`, and that typing has not yet confirmed.
    pub provisional: Option<usize>,
    /// The paragraph in which the writer declined the indent.
    pub declined: Option<usize>,
}

impl AssistState {
    /// Paragraphs to write blank because their whole content is the assist's
    /// unconfirmed space, so that a crash or reload never leaves a lone space
    /// behind.
    pub fn blank_on_save(&self, doc: &Document) -> Vec<usize> {
        match self.provisional {
            Some(p) if p < doc.len() && doc.para(p).text == "\u{3000}" => vec![p],
            _ => Vec::new(),
        }
    }

    /// Maps paragraph indices through a change applied from outside the assist
    /// functions (undo, another pane). Pending brackets are dropped.
    pub fn map_through(&mut self, change: &edit::Change) {
        self.pending.clear();
        let map = |p: Option<usize>| -> Option<usize> {
            let p = p?;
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
        };
        self.provisional = map(self.provisional);
        self.declined = map(self.declined);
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
    fn apply(&mut self, op: Op, tracked: &mut [(&mut Pos, bool)], pending: &mut [Pending]) {
        let base = self.base;
        let local = Pos::new(op.range.start.para - base, op.range.start.off)..Pos::new(op.range.end.para - base, op.range.end.off);
        let mut e = edit::replace(&mut self.doc, local, &op.frag, op.mode);
        e.change.start += base;
        e.range.start.para += base;
        e.range.end.para += base;
        e.inserted_end.para += base;
        for (p, after) in tracked.iter_mut() {
            **p = e.map(**p, *after);
        }
        for pd in pending.iter_mut() {
            pd.open = e.map(pd.open, false);
            pd.close = e.map(pd.close, true);
        }
        self.changes.push(e.change);
    }
    fn para(&self, i: usize) -> &Paragraph {
        self.doc.para(i - self.base)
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
        w.apply(Op::replace_text(s..s, input), &mut [(&mut s, true), (&mut e, true)], &mut st.pending);
        let event = std::mem::take(&mut w.changes);
        let after_event = if sel.anchor <= sel.head { Selection::new(s, e) } else { Selection::new(e, s) };
        let open_at = Pos::new(s.para, s.off - first.len_utf8());
        let mut open_at_m = open_at;
        w.apply(
            Op::replace_text(e..e, &close.to_string()),
            &mut [(&mut s, false), (&mut e, false), (&mut open_at_m, false)],
            &mut st.pending,
        );
        if cfg.indent && cfg.is_suppressing(first) {
            erase_indent(&mut w, open_at_m, first.len_utf8(), &mut [&mut s, &mut e], &mut st.pending);
        }
        let after = if sel.anchor <= sel.head { Selection::new(s, e) } else { Selection::new(e, s) };
        if st.provisional == Some(s.para) {
            st.provisional = None;
        }
        return Plan { event_kind: kind, event, after_event, assists: w.changes, after, state: st, added_indent: None };
    }

    if cfg.bracket_pairing && sel.is_empty() && single {
        let caret = sel.head;
        if let Some(i) = st.pending.iter().position(|p| p.close == caret && p.close_ch == first) {
            st.pending.remove(i);
            let next = Pos::new(caret.para, caret.off + first.len_utf8());
            return Plan::none(Selection::caret(next), &st);
        }
    }

    let ins = sel.start();
    let para_was_empty = sel.is_empty() && doc.para(ins.para).is_empty();
    let mut w = Work::new(doc, sel.start().para..sel.end().para + 1);
    retain_containing(&mut st.pending, &sel.range());
    let mut caret = sel.start();
    w.apply(Op::replace_text(sel.range(), input), &mut [(&mut caret, true)], &mut st.pending);
    if st.provisional == Some(ins.para) {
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

    if cfg.bracket_pairing
        && !both
        && let Some(close) = cfg.closing_for(last)
    {
        let p = w.para(caret.para);
        let next = p.text[caret.off..].chars().next();
        let ok = match next {
            None => true,
            Some(c) => c.is_whitespace() || text::is_closing_bracket(c) || matches!(c, '、' | '。' | '！' | '？' | '…'),
        };
        if ok {
            let open = Pos::new(caret.para, caret.off - last.len_utf8());
            let at = caret;
            w.apply(Op::replace_text(at..at, &close.to_string()), &mut [(&mut caret, false)], &mut st.pending);
            st.pending.push(Pending { open, close: at, open_ch: last, close_ch: close });
        }
    }

    let mut committed_start = ins;
    if cfg.indent && cfg.is_suppressing(first) {
        // The input length only locates the old indent before notation
        // and punctuation substitutions change the committed text.
        let first_line_len = input.find('\n').unwrap_or(input.len());
        erase_indent(&mut w, ins, first_line_len, &mut [&mut caret, &mut committed_start], &mut st.pending);
    }

    if cfg.convert_notation
        && last == text::CLOSE_RUBY
        && let Some((range, frag)) = find_construct(w.para(caret.para), caret.off)
    {
        let r = Pos::new(caret.para, range.start)..Pos::new(caret.para, range.end);
        // The construct may start before the commit (even a half-width
        // ruby bar). Both offsets must refer to the converted text.
        w.apply(
            Op { range: r, frag: vec![frag], mode: InsertMode::Paste },
            &mut [(&mut committed_start, false), (&mut caret, true)],
            &mut st.pending,
        );
    }

    if cfg.substitute_marks || cfg.space_after_marks {
        for para in (committed_start.para..=caret.para).rev() {
            let p = w.para(para);
            let start = if para == committed_start.para { committed_start.off } else { 0 };
            let end = if para == caret.para { caret.off } else { p.len() };
            let fixes = warnings::typed(p, para, start..end, cfg.substitute_marks, cfg.space_after_marks);
            for finding in fixes.into_iter().rev() {
                let (range, replacement) = finding.fix();
                w.apply(Op::replace_text(range, replacement), &mut [(&mut caret, true)], &mut st.pending);
            }
        }
    }

    if para_was_empty {
        added_indent = indent_started(&mut w, ins.para, first, &mut caret, &mut st, cfg);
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

/// Event: a name chosen from the list, which may carry ruby.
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
        Op { range: sel.range(), frag: vec![name.clone()], mode: InsertMode::Paste },
        &mut [(&mut caret, true)],
        &mut [],
    );
    let event = std::mem::take(&mut w.changes);
    for change in &event {
        st.map_through(change);
    }
    let after_event = Selection::caret(caret);
    let para_was_empty = sel.is_empty() && doc.para(para).is_empty();
    let first = name.text.chars().next().filter(|_| para_was_empty);
    let added_indent = first.and_then(|first| indent_started(&mut w, para, first, &mut caret, &mut st, cfg));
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

/// Indents the empty paragraph `para` that text beginning with `first` has
/// just started, and returns it, unless it is to start at the edge.
fn indent_started(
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
    w.apply(Op::replace_text(start..start, "\u{3000}"), &mut [(caret, true)], &mut st.pending);
    Some(para)
}

fn erase_indent(w: &mut Work, at: Pos, len: usize, tracked: &mut [&mut Pos], pending: &mut [Pending]) {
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
        w.apply(Op::delete(r), &mut t, pending);
    }
}

fn find_construct(p: &Paragraph, caret: usize) -> Option<(Range<usize>, Paragraph)> {
    let region_start = p.spans.iter().filter(|s| s.end <= caret).map(|s| s.end).max().unwrap_or(0);
    let sub = &p.text[region_start..caret];
    if !sub.ends_with(text::CLOSE_RUBY) {
        return None;
    }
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
    Some((range, frag))
}

pub fn on_backspace(doc: &Document, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    if sel.is_empty() && sel.head == Pos::new(0, 0) {
        return Plan::none(sel, state);
    }
    let mut st = state.clone();
    let base = sel.start().para.saturating_sub(1);
    let mut w = Work::new(doc, base..sel.end().para + 1);
    if !sel.is_empty() {
        retain_containing(&mut st.pending, &sel.range());
        let mut c = sel.start();
        w.apply(Op::delete(sel.range()), &mut [(&mut c, false)], &mut st.pending);
        return plan_simple(StepKind::Delete, w.changes, c, st);
    }
    let caret = sel.head;
    if cfg.bracket_pairing
        && let Some(i) = st.pending.iter().position(|p| p.close == caret && p.inner_start() == caret)
    {
        let p = st.pending.remove(i);
        let mut c = p.open;
        w.apply(Op::delete(p.open..caret), &mut [], &mut st.pending);
        let event = std::mem::take(&mut w.changes);
        let close_at = p.open;
        w.apply(
            Op::delete(close_at..Pos::new(close_at.para, close_at.off + p.close_ch.len_utf8())),
            &mut [(&mut c, false)],
            &mut st.pending,
        );
        return Plan {
            event_kind: StepKind::Delete,
            event,
            after_event: Selection::caret(p.open),
            assists: w.changes,
            after: Selection::caret(c),
            state: st,
            added_indent: None,
        };
    }
    let para = doc.para(caret.para);
    if caret.off == 3 && starts_with_space(para) {
        st.declined = Some(caret.para);
        if st.provisional == Some(caret.para) {
            st.provisional = None;
        }
    }
    let range = if caret.off == 0 {
        let prev = caret.para - 1;
        st.pending.clear();
        Pos::new(prev, doc.para(prev).len())..caret
    } else {
        Pos::new(caret.para, text::prev_boundary(&para.text, caret.off))..caret
    };
    retain_containing(&mut st.pending, &range);
    let mut c = range.start;
    w.apply(Op::delete(range), &mut [(&mut c, false)], &mut st.pending);
    if caret.off == 0 {
        st.provisional = None;
        st.declined = None;
    }
    plan_simple(StepKind::Delete, w.changes, c, st)
}

pub fn on_delete(doc: &Document, sel: Selection, state: &AssistState) -> Plan {
    let mut st = state.clone();
    let range = if !sel.is_empty() {
        sel.range()
    } else {
        let caret = sel.head;
        let para = doc.para(caret.para);
        if caret.off == para.len() {
            if caret.para + 1 >= doc.len() {
                return Plan::none(sel, state);
            }
            st.provisional = None;
            st.declined = None;
            caret..Pos::new(caret.para + 1, 0)
        } else {
            caret..Pos::new(caret.para, text::next_boundary(&para.text, caret.off))
        }
    };
    let mut w = Work::new(doc, range.start.para..range.end.para + 1);
    retain_containing(&mut st.pending, &range);
    let mut c = range.start;
    w.apply(Op::delete(range), &mut [(&mut c, false)], &mut st.pending);
    plan_simple(StepKind::Delete, w.changes, c, st)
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
    w.apply(Op::replace_text(sel.range(), "\n"), &mut [(&mut caret, true)], &mut st.pending);
    let event = std::mem::take(&mut w.changes);
    let after_event = Selection::caret(caret);
    let left = start.para;
    let mut added_indent = None;
    let was_provisional = st.provisional == Some(left);
    st.provisional = None;
    st.declined = None;
    if cfg.indent {
        if was_provisional && w.para(left).text == "\u{3000}" {
            w.apply(Op::delete(Pos::new(left, 0)..Pos::new(left, 3)), &mut [(&mut caret, true)], &mut st.pending);
        }
        let moved = w.para(caret.para).text.chars().next();
        let add = match moved {
            None => true,
            Some(c) => !c.is_whitespace() && !cfg.is_suppressing(c),
        };
        if add {
            w.apply(
                Op::replace_text(Pos::new(caret.para, 0)..Pos::new(caret.para, 0), "\u{3000}"),
                &mut [(&mut caret, true)],
                &mut st.pending,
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
pub fn on_caret_leave(doc: &Document, left: usize, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    let mut plan = on_blur(doc, left, sel, state, cfg);
    plan.state.declined = None;
    plan
}

/// Event: the keyboard went elsewhere, such as to another pane or a list to
/// choose a name from, with the caret still in paragraph `left`.
pub fn on_blur(doc: &Document, left: usize, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    let mut st = state.clone();
    st.pending.clear();
    let need_erase =
        cfg.indent && st.provisional == Some(left) && left < doc.len() && doc.para(left).text == "\u{3000}";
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
        &mut st.pending,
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
            let mut t = notation::write_paragraph(p);
            if i == caret.para {
                let mut base = p.text.clone();
                base.insert(caret.off, '▮');
                t = if p.spans.is_empty() { base } else { t };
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
            let p = on_caret_leave(self.buf.doc(), left, self.sel, self.buf.assist_state(), &self.cfg);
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
    }

    #[test]
    fn wrap_selection() {
        let mut e = Ed::new("彼はこんにちはと言った");
        e.sel = Selection::new(Pos::new(0, 6), Pos::new(0, 21));
        e.ty("「");
        assert_eq!(e.doc().para(0).text, "彼は「こんにちは」と言った");
        assert_eq!(e.sel, Selection::new(Pos::new(0, 9), Pos::new(0, 24)));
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
        let mut e = Ed::new("▮");
        e.ty("雨");
        e.undo_once();
        assert_eq!(e.show(), "雨▮");
        assert_eq!(e.ty("が").show(), "雨が▮");
        let mut e = Ed::new("␣▮");
        e.ty("「");
        e.undo_once();
        assert_eq!(e.show(), "␣「▮");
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
        Select(usize, usize, usize, usize),
    }

    fn event() -> impl Strategy<Value = Event> {
        prop_oneof![
            4 => piece().prop_map(Event::Type),
            2 => prop::collection::vec(piece(), 1..5).prop_map(|v| Event::Commit(v.concat())),
            2 => Just(Event::Backspace),
            1 => Just(Event::Delete),
            2 => Just(Event::Break),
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
            cfg in config(),
            events in prop::collection::vec(event(), 1..16),
        ) {
            let mut buf = Buffer::new(notation::read_document(&paras.join("\n")), false, Sequence::new());
            let mut sel = Selection::default();
            for ev in events {
                let plan = match ev {
                    Event::Select(a, b, c, d) => {
                        let left = sel.head.para;
                        sel = Selection::new(pos(buf.doc(), a, b), pos(buf.doc(), c, d));
                        if sel.head.para == left {
                            continue;
                        }
                        on_caret_leave(buf.doc(), left, sel, buf.assist_state(), &cfg)
                    }
                    Event::Type(s) => on_insert(buf.doc(), sel, s, false, buf.assist_state(), &cfg),
                    Event::Commit(ref s) => on_insert(buf.doc(), sel, s, true, buf.assist_state(), &cfg),
                    Event::Backspace => on_backspace(buf.doc(), sel, buf.assist_state(), &cfg),
                    Event::Delete => on_delete(buf.doc(), sel, buf.assist_state()),
                    Event::Break => on_paragraph_break(buf.doc(), sel, buf.assist_state(), &cfg),
                };
                let before = (buf.doc().clone(), sel);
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
                let want = if event_changes { before.1 } else { after_event };
                prop_assert_eq!(s, want, "{:?}", ev);
                let mut s = s;
                for _ in 0..steps {
                    s = probe.redo().unwrap();
                }
                prop_assert_eq!(probe.doc(), &after.0, "{:?}: redo", ev);
                prop_assert_eq!(s, after.1, "{:?}: redo", ev);
            }
        }
    }
}
