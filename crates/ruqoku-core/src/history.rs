//! Per-document undo history (§5.11).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::doc::{Document, Pos};
use crate::edit::Change;

/// Project-wide step sequence numbers (ED-53).
static SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub fn next_sequence() -> u64 {
    SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

/// A selection: anchor and head.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn caret(p: Pos) -> Self {
        Selection { anchor: p, head: p }
    }
    pub fn new(anchor: Pos, head: Pos) -> Self {
        Selection { anchor, head }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    pub fn start(&self) -> Pos {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> Pos {
        self.anchor.max(self.head)
    }
    pub fn range(&self) -> std::ops::Range<Pos> {
        self.start()..self.end()
    }
}

/// What kind of edit a step records; grouping (ED-29) only merges equal kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    Typing,
    Ime,
    Delete,
    Break,
    Paste,
    Cut,
    Span,
    Assist,
    Command,
}

/// Bookkeeping an assist step needs when undone (TA-14).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssistUndoInfo {
    /// The paragraph whose indent this step added; undoing declines it.
    pub added_indent: Option<usize>,
    /// Whether the step created a pending closing bracket.
    pub created_pending: bool,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub seq: u64,
    pub group: Option<u64>,
    pub kind: StepKind,
    pub changes: Vec<Change>,
    pub before: Selection,
    pub after: Selection,
    pub assist: AssistUndoInfo,
    at: Instant,
    open: bool,
}

/// Undo and redo stacks for one document, shared by every view of it (ED-28).
#[derive(Default, Debug)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// The typing-group pause (ED-29).
pub const GROUP_PAUSE: Duration = Duration::from_millis(800);

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The sequence number of the latest undoable step (CV-7).
    pub fn latest_seq(&self) -> Option<u64> {
        self.undo.last().map(|s| s.seq)
    }

    /// The sequence number of the step redo would restore (CV-7).
    pub fn next_redo_seq(&self) -> Option<u64> {
        self.redo.last().map(|s| s.seq)
    }

    /// Ends the open typing group (caret movement, focus change).
    pub fn close_group(&mut self) {
        if let Some(s) = self.undo.last_mut() {
            s.open = false;
        }
    }

    /// Records a step. Consecutive `Typing` steps merge while the group is open,
    /// within the pause and contiguous (ED-29).
    pub fn record(
        &mut self,
        kind: StepKind,
        changes: Vec<Change>,
        before: Selection,
        after: Selection,
        assist: AssistUndoInfo,
    ) -> u64 {
        self.record_at(kind, changes, before, after, assist, Instant::now())
    }

    pub fn record_at(
        &mut self,
        kind: StepKind,
        changes: Vec<Change>,
        before: Selection,
        after: Selection,
        assist: AssistUndoInfo,
        now: Instant,
    ) -> u64 {
        let changes: Vec<Change> = changes.into_iter().filter(|c| !c.is_noop()).collect();
        if changes.is_empty() {
            return 0;
        }
        self.redo.clear();
        if kind == StepKind::Typing {
            if let Some(last) = self.undo.last_mut() {
                if last.open
                    && last.kind == StepKind::Typing
                    && now.duration_since(last.at) < GROUP_PAUSE
                    && last.after == before
                    && last.changes.len() == 1
                    && changes.len() == 1
                {
                    if let Some(c) = last.changes[0].compose(&changes[0]) {
                        last.changes[0] = c;
                        last.after = after;
                        last.at = now;
                        return last.seq;
                    }
                }
            }
        }
        if let Some(last) = self.undo.last_mut() {
            last.open = false;
        }
        let seq = next_sequence();
        self.undo.push(Step {
            seq,
            group: None,
            kind,
            changes,
            before,
            after,
            assist,
            at: now,
            // Only typing stays open for merging; an IME commit is always its own step.
            open: kind == StepKind::Typing,
        });
        seq
    }

    pub fn last_kind(&self) -> Option<StepKind> {
        self.undo.last().map(|s| s.kind)
    }

    /// Undoes the latest step; returns it for the caller to restore state.
    pub fn undo(&mut self, doc: &mut Document) -> Option<Step> {
        let step = self.undo.pop()?;
        for c in step.changes.iter().rev() {
            c.revert(doc);
        }
        self.redo.push(step.clone());
        Some(step)
    }

    pub fn redo(&mut self, doc: &mut Document) -> Option<Step> {
        let mut step = self.redo.pop()?;
        for c in &step.changes {
            c.apply(doc);
        }
        step.open = false;
        self.undo.push(step.clone());
        Some(step)
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Pos;
    use crate::edit::insert_text;

    #[test]
    fn typing_groups_and_breaks() {
        let mut d = Document::new();
        let mut h = History::new();
        let t0 = Instant::now();
        let mut caret = Pos::new(0, 0);
        for (i, ch) in ["あ", "い", "う"].iter().enumerate() {
            let e = insert_text(&mut d, caret..caret, ch);
            let after = e.inserted_end;
            h.record_at(
                StepKind::Typing,
                vec![e.change],
                Selection::caret(caret),
                Selection::caret(after),
                Default::default(),
                t0 + Duration::from_millis(100 * i as u64),
            );
            caret = after;
        }
        assert_eq!(h.undo_len(), 1);
        // A pause starts a new step.
        let e = insert_text(&mut d, caret..caret, "え");
        h.record_at(
            StepKind::Typing,
            vec![e.change],
            Selection::caret(caret),
            Selection::caret(e.inserted_end),
            Default::default(),
            t0 + Duration::from_secs(5),
        );
        assert_eq!(h.undo_len(), 2);
        h.undo(&mut d);
        assert_eq!(d.plain_text(), "あいう");
        h.undo(&mut d);
        assert_eq!(d.plain_text(), "");
        h.redo(&mut d);
        h.redo(&mut d);
        assert_eq!(d.plain_text(), "あいうえ");
    }

    #[test]
    fn ime_commit_is_own_step() {
        let mut d = Document::new();
        let mut h = History::new();
        let now = Instant::now();
        let e = insert_text(&mut d, Pos::new(0, 0)..Pos::new(0, 0), "漢字");
        h.record_at(
            StepKind::Ime,
            vec![e.change],
            Selection::default(),
            Selection::caret(e.inserted_end),
            Default::default(),
            now,
        );
        let c = e.inserted_end;
        let e = insert_text(&mut d, c..c, "a");
        h.record_at(
            StepKind::Typing,
            vec![e.change],
            Selection::caret(c),
            Selection::caret(e.inserted_end),
            Default::default(),
            now,
        );
        assert_eq!(h.undo_len(), 2);
    }
}
