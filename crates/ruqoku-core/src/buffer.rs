//! An open document: its text, undo history and assist state, shared by every
//! view of it (ED-28, AR-20).

use std::ops::Range;

use crate::assists::{AssistState, Plan};
use crate::doc::{Document, Paragraph, Pos};
use crate::edit::{self, Change, Edit, InsertMode, Replacement};
use crate::history::{AssistUndoInfo, History, Selection, Sequence, StepKind};

/// The text changes only through the methods below, so that each change is
/// recorded for undo, moves the assist state along and is reported once in
/// a [`Delta`].
#[derive(Clone, Debug)]
pub struct Buffer {
    doc: Document,
    history: History,
    assist: AssistState,
    /// Incremented on every change of the text.
    version: u64,
    /// Opened read-only (invalid UTF-8, PF-14).
    read_only: bool,
    /// What changed since [`Buffer::take_delta`] last asked, from `outbox_from`.
    outbox: Vec<Applied>,
    outbox_from: u64,
}

/// Why the text changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A new edit, recorded as undo step `seq` or merged into it (ED-29).
    Edit { kind: StepKind, seq: u64 },
    /// Undo of step `seq`.
    Undo { kind: StepKind, seq: u64 },
    /// Redo of step `seq`.
    Redo { kind: StepKind, seq: u64 },
    /// Replaced from outside its editing: reload, restore (ED-54).
    Reset,
}

/// Changes applied for one cause, in order; each is in the document the
/// previous one left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub cause: Cause,
    pub changes: Vec<Change>,
}

/// What a buffer's text went through between two versions (AR-20). Every
/// view of the document moves its positions through it, and the session
/// count reads what each edit inserted and removed (TG-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delta {
    pub from: u64,
    pub to: u64,
    /// In the order applied.
    pub applied: Vec<Applied>,
}

impl Delta {
    pub fn changes(&self) -> impl Iterator<Item = &Change> {
        self.applied.iter().flat_map(|a| &a.changes)
    }

    /// Moves positions in the document at `from` to the same text at `to`.
    /// `after` decides where a position at an insertion point goes; one
    /// inside replaced text goes to its start, or with `after` to the end of
    /// the replacement.
    pub fn map_all<'a>(&self, positions: impl IntoIterator<Item = &'a mut Pos>, after: bool) {
        let reps: Vec<Replacement> = self.changes().map(Change::replacement).collect();
        for p in positions {
            *p = reps.iter().fold(*p, |p, r| r.map(p, after));
        }
    }

    #[cfg(test)]
    pub fn map(&self, mut p: Pos, after: bool) -> Pos {
        self.map_all([&mut p], after);
        p
    }
}

fn inverse(c: &Change) -> Change {
    Change { start: c.start, old: c.new.clone(), new: c.old.clone() }
}

impl Buffer {
    /// A buffer numbering its undo steps from the project's `sequence` (ED-53).
    pub fn new(doc: Document, read_only: bool, sequence: Sequence) -> Buffer {
        Buffer {
            doc,
            history: History::new(sequence),
            assist: AssistState::default(),
            version: 0,
            read_only,
            outbox: Vec::new(),
            outbox_from: 0,
        }
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// The assist state the next event is planned from (§5.8).
    pub fn assist_state(&self) -> &AssistState {
        &self.assist
    }

    /// Incremented on every change of the text.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Opened read-only (invalid UTF-8, PF-14): no method changes the text.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Makes the steps recorded from now on members of `group`, for an
    /// action over several documents (ED-53); None ends it.
    pub fn set_group(&mut self, group: Option<crate::history::Group>) {
        self.history.set_group(group);
    }

    /// Settles a group once the action is over: how many documents it touched.
    pub fn retag_group(&mut self, id: u64, members: u32) {
        self.history.retag_group(id, members);
    }

    /// Ends the open typing group: caret movement, focus change (ED-29).
    pub fn close_group(&mut self) {
        self.history.close_group();
    }

    /// Paragraphs to write blank (TA-9 on disk).
    pub fn blank_on_save(&self) -> Vec<usize> {
        self.assist.blank_on_save(&self.doc)
    }

    /// What changed since the last call, or None if the text did not.
    pub fn take_delta(&mut self) -> Option<Delta> {
        let from = std::mem::replace(&mut self.outbox_from, self.version);
        if self.outbox.is_empty() {
            return None;
        }
        Some(Delta { from, to: self.version, applied: std::mem::take(&mut self.outbox) })
    }

    /// Notes changes already made to the text: a new version, and an entry
    /// for [`Buffer::take_delta`].
    fn applied(&mut self, cause: Cause, mut changes: Vec<Change>) {
        changes.retain(|c| !c.is_noop());
        if !changes.is_empty() {
            self.version += 1;
            self.outbox.push(Applied { cause, changes });
        }
    }

    fn apply_all(&mut self, changes: &[Change]) {
        for c in changes {
            c.apply(&mut self.doc);
        }
    }

    /// Applies an assist plan made from this buffer's text and assist state:
    /// the event as one step and the assists as a separate step after it
    /// (TA-14). A plan that changes no text only moves the assist state on
    /// (TA-9). Returns the selection to show.
    pub fn run(&mut self, plan: Plan, before: Selection) -> Selection {
        if self.read_only {
            return before;
        }
        self.apply_all(&plan.event);
        let seq =
            self.history.record(plan.event_kind, plan.event.clone(), before, plan.after_event, AssistUndoInfo::default());
        self.applied(Cause::Edit { kind: plan.event_kind, seq }, plan.event);
        self.apply_all(&plan.assists);
        let changed_as = plan.assists.iter().any(|c| !c.is_noop());
        if changed_as {
            self.history.close_group();
        }
        let seq =
            self.history.record(StepKind::Assist, plan.assists.clone(), plan.after_event, plan.after, plan.assist_info);
        self.applied(Cause::Edit { kind: StepKind::Assist, seq }, plan.assists);
        if changed_as {
            self.history.close_group();
        }
        self.assist = plan.state;
        plan.after
    }

    /// A direct edit with no assists (paste without assists, cut, delete of a
    /// selection, programmatic changes).
    pub fn replace(
        &mut self,
        kind: StepKind,
        range: Range<Pos>,
        frag: &[Paragraph],
        mode: InsertMode,
        before: Selection,
    ) -> Option<Edit> {
        if self.read_only {
            return None;
        }
        let e = edit::replace(&mut self.doc, range, frag, mode);
        let after = Selection::caret(e.inserted_end);
        if !e.change.is_noop() {
            self.assist.map_through(&e.change);
            self.history.close_group();
            let seq = self.history.record(kind, vec![e.change.clone()], before, after, AssistUndoInfo::default());
            self.history.close_group();
            self.applied(Cause::Edit { kind, seq }, vec![e.change.clone()]);
        }
        Some(e)
    }

    /// Runs a command that edits the document and returns its changes (span
    /// commands, format indentation) and records them as one step.
    pub fn command<T>(
        &mut self,
        kind: StepKind,
        before: Selection,
        f: impl FnOnce(&mut Document) -> (Vec<Change>, Selection, T),
    ) -> Option<T> {
        if self.read_only {
            return None;
        }
        let (changes, after, out) = f(&mut self.doc);
        if changes.iter().any(|c| !c.is_noop()) {
            for c in &changes {
                self.assist.map_through(c);
            }
            self.history.close_group();
            let seq = self.history.record(kind, changes.clone(), before, after, AssistUndoInfo::default());
            self.history.close_group();
            self.applied(Cause::Edit { kind, seq }, changes);
        }
        Some(out)
    }

    /// Undoes the latest step of this document; returns the selection before it (ED-30).
    pub fn undo(&mut self) -> Option<Selection> {
        if self.read_only {
            return None;
        }
        let step = self.history.undo(&mut self.doc)?;
        let reverted: Vec<Change> = step.changes.iter().rev().map(inverse).collect();
        for c in &reverted {
            self.assist.map_through(c);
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
        self.applied(Cause::Undo { kind: step.kind, seq: step.seq }, reverted);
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
        self.applied(Cause::Redo { kind: step.kind, seq: step.seq }, step.changes);
        Some(step.after)
    }

    /// Whether the text may change, after a reload found the file valid
    /// UTF-8 or not (PF-14, AS-18).
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Replaces the text from outside its own editing (reload, restore): the
    /// history and assist state are cleared (ED-54).
    pub fn reset(&mut self, doc: Document) {
        let old = std::mem::replace(&mut self.doc, doc);
        self.history.clear();
        self.assist = AssistState::default();
        let change = Change { start: 0, old: old.paragraphs().to_vec(), new: self.doc.paragraphs().to_vec() };
        self.applied(Cause::Reset, vec![change]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assists::{self, AssistConfig};
    use crate::notation;

    fn buffer(doc: Document, read_only: bool) -> Buffer {
        Buffer::new(doc, read_only, Sequence::new())
    }

    #[test]
    fn typing_assists_and_undo() {
        let mut b = buffer(Document::new(), false);
        let cfg = AssistConfig::default();
        let mut sel = Selection::caret(Pos::new(0, 0));
        // TA-8: the first character of an empty paragraph gains an indent.
        let p = assists::on_insert(b.doc(), sel, "雨", true, b.assist_state(), &cfg);
        sel = b.run(p, sel);
        assert_eq!(b.doc().plain_text(), "\u{3000}雨");
        // Undo the assist: the typed text stays and the indent is declined.
        let s = b.undo().unwrap();
        assert_eq!(b.doc().plain_text(), "雨");
        assert_eq!(b.assist_state().declined, Some(0));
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
        let mut b = buffer(Document::new(), false);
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
        let mut b = buffer(notation::read_document("あ"), true);
        let sel = Selection::caret(Pos::new(0, 0));
        let p = assists::on_insert(b.doc(), sel, "い", false, b.assist_state(), &AssistConfig::default());
        b.run(p, sel);
        assert_eq!(b.doc().plain_text(), "あ");
        assert!(b.replace(StepKind::Paste, sel.range(), &[Paragraph::new("x")], InsertMode::Paste, sel).is_none());
        assert_eq!(b.take_delta(), None);
    }

    #[test]
    fn deltas_say_what_changed_and_why() {
        let mut b = buffer(Document::new(), false);
        let cfg = AssistConfig::default();
        let sel = Selection::caret(Pos::new(0, 0));
        let p = assists::on_insert(b.doc(), sel, "雨", true, b.assist_state(), &cfg);
        b.run(p, sel);
        let d = b.take_delta().unwrap();
        assert_eq!((d.from, d.to), (0, b.version()));
        // The typed text and the indent assist after it (TA-14), each with its step.
        let causes: Vec<Cause> = d.applied.iter().map(|a| a.cause).collect();
        let seq = b.history().undo_top().unwrap().0;
        assert!(
            matches!(causes[..], [Cause::Edit { kind: StepKind::Ime, seq: s0 }, Cause::Edit { kind: StepKind::Assist, seq: s1 }] if s0 < s1 && s1 == seq),
            "{causes:?}"
        );
        assert_eq!(b.take_delta(), None);
        b.undo();
        let d = b.take_delta().unwrap();
        assert_eq!(d.applied.len(), 1);
        assert_eq!(d.applied[0].cause, Cause::Undo { kind: StepKind::Assist, seq });
        // The undo's change runs from the text before it to the text after.
        let c = &d.applied[0].changes[0];
        assert_eq!((c.old[0].text.as_str(), c.new[0].text.as_str()), ("\u{3000}雨", "雨"));
        b.redo();
        assert_eq!(b.take_delta().unwrap().applied[0].cause, Cause::Redo { kind: StepKind::Assist, seq });
    }

    #[test]
    fn edits_that_change_nothing_make_no_delta() {
        let mut b = buffer(notation::read_document("あい"), false);
        let sel = Selection::new(Pos::new(0, 0), Pos::new(0, 3));
        b.replace(StepKind::Paste, sel.range(), &[Paragraph::new("あ")], InsertMode::Paste, sel);
        assert_eq!(b.take_delta(), None);
        assert_eq!(b.version(), 0);
        assert!(!b.history().can_undo());
    }

    #[test]
    fn positions_follow_their_text_through_a_delta() {
        let mut b = buffer(notation::read_document("一二三\n四五六"), false);
        let caret = Selection::caret(Pos::new(0, 3));
        b.replace(
            StepKind::Paste,
            caret.range(),
            &[Paragraph::new("あ"), Paragraph::new("い")],
            InsertMode::Paste,
            caret,
        );
        let at = Selection::caret(Pos::new(1, 3));
        b.replace(StepKind::Delete, Pos::new(1, 3)..Pos::new(1, 6), &[Paragraph::default()], InsertMode::Typed, at);
        let d = b.take_delta().unwrap();
        assert_eq!(b.doc().plain_text(), "一あ\nい三\n四五六");
        // 三 and 六 keep the positions before them; 二, deleted, takes its place.
        assert_eq!(d.map(Pos::new(0, 6), false), Pos::new(1, 3));
        assert_eq!(d.map(Pos::new(1, 6), false), Pos::new(2, 6));
        assert_eq!(d.map(Pos::new(0, 3), false), Pos::new(0, 3));
        // Undo brings them back.
        b.undo();
        b.undo();
        let d = b.take_delta().unwrap();
        assert_eq!(d.map(Pos::new(2, 6), false), Pos::new(1, 6));
    }

    #[test]
    fn a_reset_maps_the_unchanged_text() {
        let mut b = buffer(notation::read_document("一\n二\n三"), false);
        b.reset(notation::read_document("一\n二\n追加\n三"));
        let d = b.take_delta().unwrap();
        assert_eq!(d.applied[0].cause, Cause::Reset);
        assert_eq!(d.map(Pos::new(2, 3), false), Pos::new(3, 3));
        assert_eq!(d.map(Pos::new(1, 3), false), Pos::new(1, 3));
    }
}
