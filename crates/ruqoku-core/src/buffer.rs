//! An open document: its text, undo history and assist state, shared by every
//! view of it (ED-28, AR-20).

use std::ops::Range;

use crate::assists::{AssistState, Plan};
use crate::doc::{Document, Paragraph, Pos};
use crate::edit::{self, Change, Edit, InsertMode};
use crate::history::{AssistUndoInfo, History, Selection, StepKind};

#[derive(Debug)]
pub struct Buffer {
    pub item: String,
    doc: Document,
    pub history: History,
    pub assist: AssistState,
    /// Incremented on every change of the text.
    pub version: u64,
    /// Opened read-only (invalid UTF-8, PF-14).
    pub read_only: bool,
}

fn inverse(c: &Change) -> Change {
    Change { start: c.start, old: c.new.clone(), new: c.old.clone() }
}

impl Buffer {
    pub fn new(item: impl Into<String>, doc: Document, read_only: bool) -> Buffer {
        Buffer { item: item.into(), doc, history: History::new(), assist: AssistState::default(), version: 0, read_only }
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    /// Paragraphs to write blank (TA-9 on disk).
    pub fn blank_on_save(&self) -> Vec<usize> {
        self.assist.blank_on_save(&self.doc)
    }

    fn apply_ops(&mut self, ops: &[crate::assists::Op]) -> Vec<Change> {
        ops.iter().map(|op| edit::replace(&mut self.doc, op.range.clone(), &op.frag, op.mode).change).collect()
    }

    /// Applies an assist plan: the event as one step and the assists as a
    /// separate step after it (TA-14). Returns the selection to show.
    pub fn run(&mut self, plan: Plan, before: Selection) -> Selection {
        if self.read_only {
            return before;
        }
        let ev = self.apply_ops(&plan.event);
        let changed_ev = ev.iter().any(|c| !c.is_noop());
        self.history.record(plan.event_kind, ev, before, plan.after_event, AssistUndoInfo::default());
        let asst = self.apply_ops(&plan.assists);
        let changed_as = asst.iter().any(|c| !c.is_noop());
        if changed_as {
            self.history.close_group();
        }
        self.history.record(StepKind::Assist, asst, plan.after_event, plan.after, plan.assist_info);
        if changed_as {
            self.history.close_group();
        }
        self.assist = plan.state;
        if changed_ev || changed_as {
            self.version += 1;
        }
        plan.after
    }

    /// A direct edit with no assists (paste without assists, cut, delete of a
    /// selection, programmatic changes).
    pub fn replace(&mut self, kind: StepKind, range: Range<Pos>, frag: &[Paragraph], mode: InsertMode, before: Selection) -> Option<Edit> {
        if self.read_only {
            return None;
        }
        let e = edit::replace(&mut self.doc, range, frag, mode);
        let after = Selection::caret(e.inserted_end);
        if !e.change.is_noop() {
            self.assist.map_through(&e.change);
            self.history.close_group();
            self.history.record(kind, vec![e.change.clone()], before, after, AssistUndoInfo::default());
            self.history.close_group();
            self.version += 1;
        }
        Some(e)
    }

    /// Runs a command that edits the document and returns its changes (span
    /// commands, format indentation) and records them as one step.
    pub fn command<T>(&mut self, kind: StepKind, before: Selection, f: impl FnOnce(&mut Document) -> (Vec<Change>, Selection, T)) -> Option<T> {
        if self.read_only {
            return None;
        }
        let (changes, after, out) = f(&mut self.doc);
        if changes.iter().any(|c| !c.is_noop()) {
            for c in &changes {
                self.assist.map_through(c);
            }
            self.history.close_group();
            self.history.record(kind, changes, before, after, AssistUndoInfo::default());
            self.history.close_group();
            self.version += 1;
        }
        Some(out)
    }

    /// Undoes the latest step of this document; returns the selection before it (ED-30).
    pub fn undo(&mut self) -> Option<Selection> {
        if self.read_only {
            return None;
        }
        let step = self.history.undo(&mut self.doc)?;
        for c in step.changes.iter().rev() {
            self.assist.map_through(&inverse(c));
        }
        if step.kind == StepKind::Assist {
            // TA-14: undoing an assist clears what it created and declines its indent.
            if step.assist.created_pending {
                self.assist.pending.clear();
            }
            if let Some(p) = step.assist.added_indent {
                self.assist.declined = Some(p);
                if self.assist.provisional == Some(p) {
                    self.assist.provisional = None;
                }
            }
        }
        self.version += 1;
        Some(step.before)
    }

    /// Redoes; the pending state is not restored (TA-14).
    pub fn redo(&mut self) -> Option<Selection> {
        if self.read_only {
            return None;
        }
        let step = self.history.redo(&mut self.doc)?;
        for c in &step.changes {
            self.assist.map_through(c);
        }
        self.version += 1;
        Some(step.after)
    }

    /// Replaces the text from outside its own editing (reload, restore): the
    /// history and assist state are cleared (ED-54).
    pub fn reset(&mut self, doc: Document) {
        self.doc = doc;
        self.history.clear();
        self.assist = AssistState::default();
        self.version += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assists::{self, AssistConfig};
    use crate::notation;

    #[test]
    fn typing_assists_and_undo() {
        let mut b = Buffer::new("x", Document::new(), false);
        let cfg = AssistConfig::default();
        let mut sel = Selection::caret(Pos::new(0, 0));
        // TA-8: the first character of an empty paragraph gains an indent.
        let p = assists::on_insert(b.doc(), sel, "雨", true, &b.assist, &cfg);
        sel = b.run(p, sel);
        assert_eq!(b.doc().plain_text(), "\u{3000}雨");
        // Undo the assist: the typed text stays and the indent is declined.
        let s = b.undo().unwrap();
        assert_eq!(b.doc().plain_text(), "雨");
        assert_eq!(b.assist.declined, Some(0));
        assert_eq!(s, Selection::caret(Pos::new(0, "雨".len())));
        b.undo();
        assert_eq!(b.doc().plain_text(), "");
        b.redo();
        b.redo();
        assert_eq!(b.doc().plain_text(), "\u{3000}雨");
        let _ = sel;
    }

    #[test]
    fn pasted_indent_redo_restores_a_valid_caret() {
        // TA-12 after a paste of "x\n　「x」" into an empty document (the view's sequence).
        let mut b = Buffer::new("x", Document::new(), false);
        let at = Selection::caret(Pos::new(0, 0));
        let frag = notation::parse_fragment("x\n\u{3000}「x」");
        let e = b.replace(StepKind::Paste, at.range(), &frag, InsertMode::Paste, at).unwrap();
        let before = Selection::caret(e.inserted_end);
        let after = b
            .command(StepKind::Assist, before, |d| {
                let (ch, _, after) = edit::format_indentation(d, 0..2, &['「'], before);
                (ch, after, after)
            })
            .unwrap();
        assert_eq!(b.doc().plain_text(), "\u{3000}x\n「x」");
        assert_eq!(b.doc().clamp(after.head), after.head);
        assert_eq!(b.undo(), Some(before));
        let redone = b.redo().unwrap();
        assert_eq!(redone, after);
        assert_eq!(b.doc().clamp(redone.head), redone.head);
        // The ruby command at the redone caret used to slice past the paragraph end.
        let _ = edit::ruby_target(b.doc(), redone.range());
    }

    #[test]
    fn read_only_refuses_edits() {
        let mut b = Buffer::new("x", notation::read_document("あ"), true);
        let sel = Selection::caret(Pos::new(0, 0));
        let p = assists::on_insert(b.doc(), sel, "い", false, &b.assist, &AssistConfig::default());
        b.run(p, sel);
        assert_eq!(b.doc().plain_text(), "あ");
        assert!(b.replace(StepKind::Paste, sel.range(), &[Paragraph::new("x")], InsertMode::Paste, sel).is_none());
    }
}
