//! Typing assists (§5.8) as pure functions (AR-4): given the document, the
//! selection, the assist state and an editor event, they return the edits to
//! apply — the event's own edit and, separately, the assists' edits (TA-14) —
//! together with the resulting selections and the new assist state.

use std::ops::Range;

use crate::doc::{Document, Paragraph, Pos, Span};
use crate::edit::{self, Change, InsertMode};
use crate::history::{AssistUndoInfo, Selection, StepKind};
use crate::notation;
use crate::text::{self, FULLWIDTH_SPACE};

/// Assist settings resolved for one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistConfig {
    pub bracket_pairing: bool,
    pub wrap_selection: bool,
    pub pairs: Vec<(char, char)>,
    pub convert_notation: bool,
    /// Paragraph indentation for this document (§5.8.2).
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

/// A closing bracket placed by TA-1 or TA-2 that typing can step over (TA-3).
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

/// Per-document assist state, in memory only (§5.8).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssistState {
    pub pending: Vec<Pending>,
    /// The paragraph whose leading space TA-6 placed and typing has not yet confirmed.
    pub provisional: Option<usize>,
    /// The paragraph in which the writer declined the indent (TA-10).
    pub declined: Option<usize>,
}

impl AssistState {
    /// Paragraphs to write blank because their whole content is the assist's
    /// unconfirmed space (TA-9, on disk).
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

/// One edit a plan makes in its working copy; positions are in the document
/// as it stands after the previous edits of the plan.
struct Op {
    range: Range<Pos>,
    frag: Vec<Paragraph>,
    mode: InsertMode,
}

impl Op {
    fn insert(at: Pos, s: &str) -> Op {
        Op { range: at..at, frag: s.split('\n').map(Paragraph::new).collect(), mode: InsertMode::Typed }
    }
    fn delete(range: Range<Pos>) -> Op {
        Op { range, frag: vec![Paragraph::default()], mode: InsertMode::Typed }
    }
    fn replace_text(range: Range<Pos>, s: &str) -> Op {
        Op { range, frag: s.split('\n').map(Paragraph::new).collect(), mode: InsertMode::Typed }
    }
}

/// The outcome of an editor event. Its changes were worked out on a copy of
/// the document, so the buffer applies them as they are, without editing
/// again (AR-4); each is in the document the previous one left.
#[derive(Clone, Debug)]
pub struct Plan {
    pub event_kind: StepKind,
    /// The event's own edit (empty for a type-over, TA-3).
    pub event: Vec<Change>,
    pub after_event: Selection,
    /// Automatic changes, recorded as one separate undo step (TA-14).
    pub assists: Vec<Change>,
    pub after: Selection,
    pub state: AssistState,
    pub assist_info: AssistUndoInfo,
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
            assist_info: AssistUndoInfo::default(),
        }
    }
}

/// A working copy that applies ops, records their changes and tracks
/// positions through them.
struct Work {
    doc: Document,
    changes: Vec<Change>,
}

impl Work {
    fn new(doc: &Document) -> Self {
        Work { doc: doc.clone(), changes: Vec::new() }
    }
    /// Applies an op and maps `tracked` positions through it (`after` bias per position).
    fn apply(&mut self, op: Op, tracked: &mut [(&mut Pos, bool)], pending: &mut [Pending]) {
        let e = edit::replace(&mut self.doc, op.range, &op.frag, op.mode);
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
        self.doc.para(i)
    }
}

fn starts_with_space(p: &Paragraph) -> bool {
    p.text.starts_with(FULLWIDTH_SPACE)
}

/// Keeps pending brackets whose pair strictly contains `range` and drops the rest
/// (TA-3: "no edit occurs outside the pair").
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

    // TA-5: wrap selection.
    if cfg.bracket_pairing
        && cfg.wrap_selection
        && !sel.is_empty()
        && sel.start().para == sel.end().para
        && single
        && let Some(close) = cfg.closing_for(first)
    {
        let mut w = Work::new(doc);
        let (mut s, mut e) = (sel.start(), sel.end());
        retain_containing(&mut st.pending, &(s..e));
        w.apply(Op::insert(s, input), &mut [(&mut s, true), (&mut e, true)], &mut st.pending);
        let event = std::mem::take(&mut w.changes);
        let after_event = if sel.anchor <= sel.head { Selection::new(s, e) } else { Selection::new(e, s) };
        let open_at = Pos::new(s.para, s.off - first.len_utf8());
        let mut open_at_m = open_at;
        w.apply(
            Op::insert(e, &close.to_string()),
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
        return Plan {
            event_kind: kind,
            event,
            after_event,
            assists: w.changes,
            after,
            state: st,
            assist_info: AssistUndoInfo::default(),
        };
    }

    // TA-3: type-over a pending closing bracket.
    if cfg.bracket_pairing && sel.is_empty() && single {
        let caret = sel.head;
        if let Some(i) = st.pending.iter().position(|p| p.close == caret && p.close_ch == first) {
            st.pending.remove(i);
            let next = Pos::new(caret.para, caret.off + first.len_utf8());
            let mut plan = Plan::none(Selection::caret(next), &st);
            plan.after_event = Selection::caret(next);
            return plan;
        }
    }

    // The event: replace the selection with the input.
    let ins = sel.start();
    let para_was_empty = sel.is_empty() && doc.para(ins.para).is_empty();
    let mut w = Work::new(doc);
    retain_containing(&mut st.pending, &sel.range());
    let mut caret = sel.start();
    w.apply(Op::replace_text(sel.range(), input), &mut [(&mut caret, true)], &mut st.pending);
    if st.provisional == Some(ins.para) {
        st.provisional = None;
    }
    let event = std::mem::take(&mut w.changes);

    // TA-2: both brackets typed at once.
    let mut info = AssistUndoInfo::default();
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

    // TA-1: auto-close.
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
            w.apply(Op::insert(at, &close.to_string()), &mut [(&mut caret, false)], &mut st.pending);
            st.pending.push(Pending { open, close: at, open_ch: last, close_ch: close });
            info.created_pending = true;
        }
    }

    // TA-20: typed notation becomes a span.
    if cfg.convert_notation
        && last == text::CLOSE_RUBY
        && let Some((range, frag)) = find_construct(w.para(caret.para), caret.off)
    {
        let r = Pos::new(caret.para, range.start)..Pos::new(caret.para, range.end);
        let new_end = Pos::new(caret.para, range.start + frag.text.len());
        w.apply(Op { range: r, frag: vec![frag], mode: InsertMode::Paste }, &mut [(&mut caret, true)], &mut st.pending);
        caret = new_end;
    }

    // TA-7: an indent-suppressing character erases the indent.
    if cfg.indent && cfg.is_suppressing(first) {
        let first_line_len = input.split('\n').next().unwrap_or("").len();
        erase_indent(&mut w, ins, first_line_len, &mut [&mut caret], &mut st.pending);
    }

    // TA-8: first character of an empty paragraph.
    if cfg.indent
        && para_was_empty
        && !first.is_whitespace()
        && !cfg.is_suppressing(first)
        && st.declined != Some(ins.para)
    {
        w.apply(Op::insert(Pos::new(ins.para, 0), "\u{3000}"), &mut [(&mut caret, true)], &mut st.pending);
        info.added_indent = Some(ins.para);
    }

    Plan {
        event_kind: kind,
        event,
        after_event,
        assists: w.changes,
        after: Selection::caret(caret),
        state: st,
        assist_info: info,
    }
}

/// TA-7: removes the leading full-width space when text of `len` bytes
/// beginning with an indent-suppressing character was inserted at `at` (the
/// start of the paragraph or directly after its leading space).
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

/// Finds a ruby or emphasis construct in the literal text ending at `caret`
/// (TA-20). Returns the notation's byte range and the replacement fragment.
pub fn find_construct(p: &Paragraph, caret: usize) -> Option<(Range<usize>, Paragraph)> {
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

/// Event: `Backspace`.
pub fn on_backspace(doc: &Document, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    let mut st = state.clone();
    let mut w = Work::new(doc);
    if !sel.is_empty() {
        retain_containing(&mut st.pending, &sel.range());
        let mut c = sel.start();
        w.apply(Op::delete(sel.range()), &mut [(&mut c, false)], &mut st.pending);
        return plan_simple(StepKind::Delete, w.changes, c, st);
    }
    let caret = sel.head;
    if caret == Pos::new(0, 0) {
        return Plan::none(sel, state);
    }
    // TA-4: pair delete.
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
            assist_info: AssistUndoInfo::default(),
        };
    }
    let para = doc.para(caret.para);
    // TA-10: deleting the leading space declines the indent.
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
        // The paragraph joined its predecessor: indices after it shift.
        st.provisional = None;
        st.declined = None;
    }
    plan_simple(StepKind::Delete, w.changes, c, st)
}

/// Event: `Delete` (forward).
pub fn on_delete(doc: &Document, sel: Selection, state: &AssistState, _cfg: &AssistConfig) -> Plan {
    let mut st = state.clone();
    let mut w = Work::new(doc);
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
        assist_info: AssistUndoInfo::default(),
    }
}

/// Event: a paragraph break (`Enter`, `Shift+Enter`; TA-17).
pub fn on_paragraph_break(doc: &Document, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    let mut st = state.clone();
    st.pending.clear();
    let mut w = Work::new(doc);
    let start = sel.start();
    let mut caret = start;
    w.apply(Op::replace_text(sel.range(), "\n"), &mut [(&mut caret, true)], &mut st.pending);
    let event = std::mem::take(&mut w.changes);
    let after_event = Selection::caret(caret);
    let left = start.para;
    let mut info = AssistUndoInfo::default();
    let was_provisional = st.provisional == Some(left);
    st.provisional = None;
    st.declined = None;
    if cfg.indent {
        // TA-9: the paragraph left behind was only the assist's space.
        if was_provisional && w.para(left).text == "\u{3000}" {
            w.apply(Op::delete(Pos::new(left, 0)..Pos::new(left, 3)), &mut [(&mut caret, true)], &mut st.pending);
        }
        // TA-6: the new paragraph begins with a full-width space.
        let moved = w.para(caret.para).text.chars().next();
        let add = match moved {
            None => true,
            Some(c) => !c.is_whitespace() && !cfg.is_suppressing(c),
        };
        if add {
            w.apply(Op::insert(Pos::new(caret.para, 0), "\u{3000}"), &mut [(&mut caret, true)], &mut st.pending);
            st.provisional = Some(caret.para);
            info.added_indent = Some(caret.para);
        }
    }
    Plan {
        event_kind: StepKind::Break,
        event,
        after_event,
        assists: w.changes,
        after: Selection::caret(caret),
        state: st,
        assist_info: info,
    }
}

/// Event: the caret left paragraph `left` by an arrow key, a click or a pane
/// change (TA-9, TA-10, TA-3). `sel` is the selection after the move.
pub fn on_caret_leave(doc: &Document, left: usize, sel: Selection, state: &AssistState, cfg: &AssistConfig) -> Plan {
    let mut st = state.clone();
    st.pending.clear();
    if st.declined == Some(left) {
        st.declined = None;
    }
    let mut w = Work::new(doc);
    let (mut a, mut h) = (sel.anchor, sel.head);
    if cfg.indent && st.provisional == Some(left) && left < doc.len() && doc.para(left).text == "\u{3000}" {
        w.apply(
            Op::delete(Pos::new(left, 0)..Pos::new(left, 3)),
            &mut [(&mut a, true), (&mut h, true)],
            &mut st.pending,
        );
    }
    if st.provisional == Some(left) {
        st.provisional = None;
    }
    Plan {
        event_kind: StepKind::Assist,
        event: Vec::new(),
        after_event: sel,
        assists: w.changes,
        after: Selection::new(a, h),
        state: st,
        assist_info: AssistUndoInfo::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::history::Sequence;

    /// Parses a test fixture: `▮` marks the caret, `␣` a full-width space,
    /// `↵` a paragraph break.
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
                // Place the caret by base offset; tests use plain text only.
                let mut base = p.text.clone();
                base.insert(caret.off, '▮');
                t = if p.spans.is_empty() { base } else { t };
            }
            out.push(t.replace('\u{3000}', "␣"));
        }
        out.join("↵")
    }

    /// A document driven as the editor drives it: each event's plan runs
    /// through [`Buffer::run`], whose history records the event and its
    /// assists as separate steps (TA-14).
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
        fn enter(&mut self) -> &mut Self {
            let p = on_paragraph_break(self.buf.doc(), self.sel, self.buf.assist_state(), &self.cfg);
            self.run(p)
        }
        fn bs(&mut self) -> &mut Self {
            let p = on_backspace(self.buf.doc(), self.sel, self.buf.assist_state(), &self.cfg);
            self.run(p)
        }
        /// Moves the caret, leaving its paragraph as a click does (TA-9).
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

    // §5.8.1 examples.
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

    // §5.8.2 examples.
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
        // The next Backspace joins.
        let mut e = Ed::new("␣雨。▮");
        e.enter().bs().bs();
        assert_eq!(e.show(), "␣雨。▮");
    }

    #[test]
    fn caret_leave_removes_lone_space() {
        let mut e = Ed::new("␣雨。▮");
        e.enter().click(Pos::new(0, 3));
        assert_eq!(e.doc().para(1).text, "");
        assert_eq!(e.buf.blank_on_save(), Vec::<usize>::new());
        // Saved while still in the paragraph: written blank.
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
        // TA-14: the indent undone is declined, so typing on does not bring it back.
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

        // Type-over of a pending 》 is not an insertion: brackets stay literal.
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

    /// Typing, IME input or Backspace over a selection that spans paragraphs
    /// replaces it whole, joining the paragraphs.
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

/// §20.10 "Typing assists": property tests that each event, assists
/// included, is undone exactly.
#[cfg(test)]
mod proptests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::history::Sequence;
    use proptest::prelude::*;

    /// Pieces of text that trigger every assist: brackets of each default
    /// pair and the notation brackets, full-width and other spaces,
    /// kanji for ruby bases, and a grapheme of two characters.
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
        /// One key.
        Type(&'static str),
        /// An IME commit.
        Commit(String),
        Backspace,
        Delete,
        Break,
        /// A new selection, as (paragraph, boundary) choices for anchor and head.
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

    /// The `off`-th grapheme boundary of paragraph `para`, both taken modulo.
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

        /// TA-14: an event's own edit and its assists are separate steps.
        /// Undoing the assists returns to the event's result; undoing the
        /// event too returns to the text and selection before it; redoing
        /// both returns to where the event left off.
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
                        // The editor runs TA-9 only when the caret changes paragraph.
                        if sel.head.para == left {
                            continue;
                        }
                        on_caret_leave(buf.doc(), left, sel, buf.assist_state(), &cfg)
                    }
                    Event::Type(s) => on_insert(buf.doc(), sel, s, false, buf.assist_state(), &cfg),
                    Event::Commit(ref s) => on_insert(buf.doc(), sel, s, true, buf.assist_state(), &cfg),
                    Event::Backspace => on_backspace(buf.doc(), sel, buf.assist_state(), &cfg),
                    Event::Delete => on_delete(buf.doc(), sel, buf.assist_state(), &cfg),
                    Event::Break => on_paragraph_break(buf.doc(), sel, buf.assist_state(), &cfg),
                };
                let before = (buf.doc().clone(), sel);
                // What the event and the assists change, each applied on its own.
                let mut evented = before.0.clone();
                for c in &plan.event {
                    c.apply(&mut evented);
                }
                let event_changes = plan.event.iter().any(|c| !c.is_noop());
                let assists_change = plan.assists.iter().any(|c| !c.is_noop());
                let after_event = plan.after_event;
                prop_assert!(valid(&evented, after_event), "{ev:?}: {after_event:?} in {evented:?}");

                // Each event starts a step of its own, as after a caret move.
                buf.close_group();
                let n = buf.history().undo_len();
                sel = buf.run(plan, sel);
                let after = (buf.doc().clone(), sel);
                prop_assert!(valid(&after.0, sel), "{ev:?}: {sel:?} in {:?}", after.0);
                let steps = buf.history().undo_len() - n;
                // One step for the event and one for the assists, each when it changes something.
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
                // A step of assists alone goes back to the event's selection.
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
