//! An open document: its text, undo history and assist state, shared by every
//! view of it.

use std::ops::Range;

use crate::assists::{AssistState, Plan};
use crate::doc::{Document, Paragraph, Pos};
use crate::edit::{self, Change, Edit, InsertMode};
use crate::history::{History, Indent, Selection, Sequence, StepKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextLock {
    Manual,
    Trash,
}

/// The text changes only through the methods below, so that each change is
/// recorded for undo, moves the assist state along and is reported once in
/// a [`Delta`].
#[derive(Clone, Debug)]
pub struct Buffer {
    doc: Document,
    history: History,
    assist: AssistState,
    version: u64,
    read_only: bool,
    lock: Option<TextLock>,
    outbox: Vec<Applied>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A new edit, recorded as undo step `seq` or merged into it.
    Edit { kind: StepKind, seq: u64 },
    Undo { kind: StepKind, seq: u64 },
    Redo { kind: StepKind, seq: u64 },
    /// Replaced from outside its editing: reload, restore.
    Reset,
}

/// Changes applied for one cause, in order; each is in the document the
/// previous one left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub cause: Cause,
    pub changes: Vec<Change>,
}

/// What a buffer's text went through between two versions. Every
/// view of the document moves its positions through it, and the session
/// count reads what each edit inserted and removed.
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
    /// Positions at an insertion stay before it; replaced positions go to its start.
    pub fn map_all<'a>(&self, positions: impl IntoIterator<Item = &'a mut Pos>) {
        let mut positions: Vec<_> = positions.into_iter().collect();
        for rep in self.changes().flat_map(Change::replacements) {
            for p in &mut positions {
                **p = rep.map(**p, false);
            }
        }
    }

    #[cfg(test)]
    pub fn map(&self, mut p: Pos) -> Pos {
        self.map_all([&mut p]);
        p
    }
}

impl Buffer {
    /// A buffer numbering its undo steps from the project's `sequence`.
    pub fn new(doc: Document, read_only: bool, sequence: Sequence) -> Buffer {
        Buffer {
            doc,
            history: History::new(sequence),
            assist: AssistState::default(),
            version: 0,
            read_only,
            lock: None,
            outbox: Vec::new(),
        }
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// The assist state the next event is planned from.
    pub fn assist_state(&self) -> &AssistState {
        &self.assist
    }

    /// Incremented on every change of the text.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Opened read-only, because the file is not valid UTF-8.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn lock(&self) -> Option<TextLock> {
        self.lock
    }

    /// Whether the text may change: neither read-only nor locked. When it
    /// may not, no method but [`Self::reset`] changes it.
    pub fn is_editable(&self) -> bool {
        !self.read_only && self.lock.is_none()
    }

    /// Makes the steps recorded from now on members of `group`, for an
    /// action over several documents; None ends it.
    pub fn set_group(&mut self, group: Option<crate::history::Group>) {
        self.history.set_group(group);
    }

    /// Settles a group once the action is over: how many documents it touched.
    pub fn retag_group(&mut self, id: u64, members: u32) {
        self.history.retag_group(id, members);
    }

    /// Ends the open typing group: caret movement, focus change.
    pub fn close_group(&mut self) {
        self.history.close_group();
    }

    /// Paragraphs to write blank: those holding only the indent assist's
    /// unconfirmed space.
    pub fn blank_on_save(&self) -> Vec<usize> {
        self.assist.blank_on_save(&self.doc)
    }

    /// The text a snapshot or project command can keep without the editor's
    /// assist state. The live buffer still has its provisional indent for Undo.
    pub fn document_for_save(&self) -> Document {
        self.doc.clone().with_blank_paragraphs(&self.blank_on_save())
    }

    /// What changed since the last call, or None if the text did not.
    pub fn take_delta(&mut self) -> Option<Delta> {
        if self.outbox.is_empty() {
            return None;
        }
        let applied = std::mem::take(&mut self.outbox);
        Some(Delta { from: self.version - applied.len() as u64, to: self.version, applied })
    }

    fn applied(&mut self, cause: Cause, mut changes: Vec<Change>) {
        changes.retain(|c| !c.is_noop());
        if !changes.is_empty() {
            self.version += 1;
            self.outbox.push(Applied { cause, changes });
        }
    }

    fn record(&mut self, kind: StepKind, changes: Vec<Change>, before: Selection, after: Selection, indent: Indent) {
        if let Some(seq) = self.history.record(kind, changes.clone(), before, after, indent) {
            self.applied(Cause::Edit { kind, seq }, changes);
        }
    }

    /// Applies an assist plan made from this buffer's text and assist state:
    /// the event as one step and the assists as a separate step after it.
    /// A plan that changes no text only moves the assist state on.
    /// Returns the selection to show.
    pub fn run(&mut self, mut plan: Plan, before: Selection) -> Selection {
        if !self.is_editable() {
            return before;
        }
        let mut edited = false;
        let split = plan.event_kind == StepKind::Break && !plan.assists.is_empty();
        for (kind, mut changes, from, to, added) in [
            (plan.event_kind, plan.event, before, plan.after_event, None),
            (StepKind::Assist, plan.assists, plan.after_event, plan.after, plan.added_indent),
        ] {
            if changes.iter().all(Change::is_noop) {
                continue;
            }
            for c in &changes {
                c.apply(&mut self.doc);
            }
            if !edited && self.retire_unused_indent(&mut changes, to) {
                plan.state.provisional = plan.added_indent.filter(|_| split);
            }
            edited = true;
            let provisional = if split && kind == StepKind::Break {
                self.assist.indent_after(&changes)
            } else {
                plan.state.provisional
            };
            self.record(kind, changes, from, to, Indent { added, provisional });
        }
        if !edited && self.assist.empty_indent(&self.doc).is_some() {
            plan.state.provisional = self.assist.provisional;
        }
        self.assist = plan.state;
        plan.after
    }

    fn retire_unused_indent(&mut self, changes: &mut Vec<Change>, after: Selection) -> bool {
        let Some(mut p) = self.assist.provisional else { return false };
        for change in changes.iter().filter(|c| !c.is_noop()) {
            if p >= change.start {
                if p < change.start + change.old.len() {
                    return false;
                }
                p = p - change.old.len() + change.new.len();
            }
        }
        if p == after.head.para || p == after.anchor.para || p >= self.doc.len() || self.doc.para(p).text != "　" {
            return false;
        }
        let range = Pos::new(p, 0)..Pos::new(p, "　".len());
        changes.push(edit::insert_text(&mut self.doc, range, "").change);
        true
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
        let range = self.assist.include_joined_indent(&self.doc, range);
        let provisional = self.assist.provisional;
        self.command(kind, before, |doc| {
            let mut e = edit::replace(doc, range, frag, mode);
            e.confirm_indent(provisional);
            (vec![e.change.clone()], Selection::caret(e.replaced.inserted_end), e)
        })
    }

    /// Runs a command that edits the document and returns its changes (span
    /// commands, format indentation) and records them as one step.
    pub fn command<T>(
        &mut self,
        kind: StepKind,
        before: Selection,
        f: impl FnOnce(&mut Document) -> (Vec<Change>, Selection, T),
    ) -> Option<T> {
        if !self.is_editable() {
            return None;
        }
        let (mut changes, after, out) = f(&mut self.doc);
        if changes.iter().any(|c| !c.is_noop()) {
            if self.retire_unused_indent(&mut changes, after) {
                self.assist.provisional = None;
            }
            for c in &changes {
                self.assist.map_through(c);
            }
            let indent = Indent { added: None, provisional: self.assist.provisional };
            self.record(kind, changes, before, after, indent);
        }
        Some(out)
    }

    /// Undoes the latest step of this document; returns the selection before it.
    pub fn undo(&mut self) -> Option<Selection> {
        self.undo_in_view(1)
    }

    /// `participants` counts the documents actually undone together, not all those in the view.
    pub fn undo_in_view(&mut self, participants: usize) -> Option<Selection> {
        if !self.is_editable() {
            return None;
        }
        let step = self.history.undo(&mut self.doc, participants)?;
        let reverted: Vec<Change> = step.changes.iter().rev().map(Change::inverse).collect();
        for c in &reverted {
            self.assist.map_through(c);
        }
        if let Some(p) = step.indent.added {
            self.assist.declined = Some(p);
        }
        self.assist.provisional = self.history.provisional_indent();
        self.applied(Cause::Undo { kind: step.kind, seq: step.seq }, reverted);
        Some(step.before)
    }

    pub fn discard_redo(&mut self) {
        self.history.discard_redo();
    }

    pub fn redo(&mut self) -> Option<Selection> {
        if !self.is_editable() {
            return None;
        }
        let step = self.history.redo(&mut self.doc)?;
        for c in &step.changes {
            self.assist.map_through(c);
        }
        self.assist.provisional = step.indent.provisional;
        self.applied(Cause::Redo { kind: step.kind, seq: step.seq }, step.changes);
        Some(step.after)
    }

    /// Whether the file reads as read-only, after a reload found it valid
    /// UTF-8 or not.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    pub fn set_lock(&mut self, lock: Option<TextLock>) {
        self.lock = lock;
    }

    /// Replaces the text from outside its own editing (reload, restore): the
    /// history and assist state are cleared.
    pub fn reset(&mut self, doc: Document) {
        let change = Change::reset(&self.doc, &doc, self.assist.empty_indent(&self.doc));
        self.doc = doc;
        self.history.clear();
        self.assist = AssistState::default();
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

    fn enter_between(left: &str, right: &str) -> (Buffer, Selection) {
        let mut b = buffer(Document::from_plain(&format!("{left}{right}")), false);
        let at = Selection::caret(Pos::new(0, left.len()));
        let plan = assists::on_paragraph_break(b.doc(), at, b.assist_state(), &AssistConfig::default());
        let next = b.run(plan, at);
        (b, next)
    }

    fn restored_indent(left: &str, right: &str) -> (Buffer, Selection) {
        let (mut b, next) = enter_between(left, right);
        let typed = assists::on_insert(b.doc(), next, "雪", false, b.assist_state(), &AssistConfig::default());
        b.run(typed, next);
        assert_eq!(b.undo(), Some(next));
        assert_eq!(b.blank_on_save(), [1]);
        (b, next)
    }

    #[test]
    fn typing_assists_and_undo() {
        let mut b = buffer(Document::new(), false);
        let cfg = AssistConfig::default();
        let sel = Selection::caret(Pos::new(0, 0));
        let p = assists::on_insert(b.doc(), sel, "雨", true, b.assist_state(), &cfg);
        b.run(p, sel);
        assert_eq!(b.doc().plain_text(), "\u{3000}雨");
        let s = b.undo().unwrap();
        assert_eq!(b.doc().plain_text(), "雨");
        assert_eq!(b.assist_state().declined, Some(0));
        assert_eq!(s, Selection::caret(Pos::new(0, "雨".len())));
        b.undo();
        assert_eq!(b.doc().plain_text(), "");
        b.redo();
        b.redo();
        assert_eq!(b.doc().plain_text(), "\u{3000}雨");
    }

    #[test]
    fn undo_restores_a_provisional_indent_but_never_treats_a_typed_space_as_one() {
        let cfg = AssistConfig::default();
        let (mut b, next) = enter_between("first", "");
        b.run(assists::on_insert(b.doc(), next, "text", false, b.assist_state(), &cfg), next);
        assert!(b.blank_on_save().is_empty());
        b.undo().unwrap();
        assert_eq!(b.blank_on_save(), [1]);
        b.undo().unwrap();
        assert!(b.blank_on_save().is_empty());
        b.redo().unwrap();
        assert_eq!(b.blank_on_save(), [1]);
        b.redo().unwrap();
        assert!(b.blank_on_save().is_empty());
        let mut b = buffer(notation::read_document("　"), false);
        let end = Selection::caret(b.doc().end());
        b.run(assists::on_insert(b.doc(), end, "text", false, b.assist_state(), &cfg), end);
        b.undo().unwrap();
        assert!(b.blank_on_save().is_empty());
    }

    #[test]
    fn replacing_an_automatic_indent_with_an_identical_space_is_a_saved_edit() {
        let cfg = AssistConfig::default();
        for kind in [StepKind::Typing, StepKind::Ime, StepKind::Paste] {
            let (mut b, next) = enter_between("雨", "");
            b.take_delta();
            let selected = Selection::new(Pos::new(1, 0), next.head);
            if kind == StepKind::Paste {
                b.replace(kind, selected.range(), &[Paragraph::new("　")], InsertMode::Paste, selected);
            } else {
                let plan = assists::on_insert(b.doc(), selected, "　", kind == StepKind::Ime, b.assist_state(), &cfg);
                b.run(plan, selected);
            }
            assert_eq!(b.document_for_save().plain_text(), "雨\n　");
            assert!(b.take_delta().is_some(), "{kind:?} must notify the save queue");
            assert_eq!(b.undo(), Some(selected));
            assert_eq!(b.document_for_save().plain_text(), "雨\n");
            assert_eq!(b.redo(), Some(next));
            assert_eq!(b.document_for_save().plain_text(), "雨\n　");
        }
    }

    #[test]
    fn a_pasted_indent_stays_real_when_the_text_after_it_is_deleted() {
        let (mut b, caret) = enter_between("雨", "雪");
        let space = Selection::new(Pos::new(1, 0), caret.head);
        b.replace(StepKind::Paste, space.range(), &[Paragraph::new("　")], InsertMode::Paste, space);
        b.run(assists::on_delete(b.doc(), caret, b.assist_state()), caret);
        assert_eq!(b.document_for_save().plain_text(), "雨\n　");
        b.undo().unwrap();
        b.undo().unwrap();
        b.run(assists::on_delete(b.doc(), caret, b.assist_state()), caret);
        assert_eq!(b.document_for_save().plain_text(), "雨\n");
    }

    #[test]
    fn reloading_a_real_space_in_place_of_an_automatic_one_reports_a_reset() {
        let (mut b, caret) = enter_between("雨", "");
        b.take_delta();
        b.reset(Document::from_plain("雨\n　"));
        assert_eq!(b.document_for_save().plain_text(), "雨\n　");
        let delta = b.take_delta().expect("the saved text changed");
        assert_eq!(delta.applied[0].cause, Cause::Reset);
        assert_eq!(delta.map(caret.head), caret.head);
        b.reset(Document::from_plain("雨\n　"));
        assert_eq!(b.take_delta(), None);
    }

    #[test]
    fn pasting_a_space_after_deleting_an_auto_indent_keeps_the_pasted_space() {
        let (mut b, _) = enter_between("雨", "");
        let start = Selection::caret(Pos::new(1, 0));
        b.run(assists::on_delete(b.doc(), start, b.assist_state()), start);
        b.replace(StepKind::Paste, start.range(), &[Paragraph::new("　")], InsertMode::Paste, start);
        assert_eq!(b.document_for_save().plain_text(), "雨\n　");
        b.undo().unwrap();
        b.undo().unwrap();
        assert_eq!(b.blank_on_save(), [1]);
        b.redo().unwrap();
        b.redo().unwrap();
        assert_eq!(b.document_for_save().plain_text(), "雨\n　");
    }

    #[test]
    fn navigation_preserves_redo_in_either_document_until_it_is_used() {
        let (mut a, caret) = enter_between("雨", "");
        let (mut b, _) = restored_indent("風", "");
        let end = Selection::caret(Pos::new(0, "雨".len()));
        a.run(assists::on_blur(&a, 1, caret, [&b]), caret);
        a.run(assists::on_caret_leave(&a, 1, end, [&b]), end);
        b.run(assists::on_caret_leave(&b, 1, end, [&a]), end);
        for buffer in [&a, &b] {
            assert_eq!(buffer.blank_on_save(), [1]);
        }
        b.redo().unwrap();
        assert_eq!(b.document_for_save().plain_text(), "風\n　雪");
        a.run(assists::on_caret_leave(&a, 1, end, [&b]), end);
        assert_eq!(a.doc().plain_text(), "雨\n");
    }

    #[test]
    fn a_new_edit_elsewhere_retires_the_restored_indent_without_a_separate_undo_step() {
        let cfg = AssistConfig::default();
        let (mut b, _) = restored_indent("雨", "");
        let end = Selection::caret(Pos::new(0, "雨".len()));
        b.run(assists::on_caret_leave(&b, 1, end, []), end);
        assert_eq!(b.blank_on_save(), [1]);
        b.run(assists::on_insert(b.doc(), end, "。", false, b.assist_state(), &cfg), end);
        assert_eq!(b.doc().plain_text(), "雨。\n");
        assert!(b.redo().is_none());
        b.undo().unwrap();
        assert_eq!(b.doc().plain_text(), "雨\n　");
        assert_eq!(b.blank_on_save(), [1]);
        let pasted = notation::parse_fragment("も\n雪も");
        b.replace(StepKind::Paste, end.range(), &pasted, InsertMode::Paste, end);
        assert_eq!(b.doc().plain_text(), "雨も\n雪も\n");
        assert!(b.blank_on_save().is_empty());
        b.undo().unwrap();
        b.run(assists::on_paragraph_break(b.doc(), end, b.assist_state(), &cfg), end);
        assert_eq!(b.doc().plain_text(), "雨\n　\n");
        assert_eq!(b.blank_on_save(), [1], "the new line gets its own provisional indent");
    }

    #[test]
    fn replace_all_can_supply_the_same_space_as_the_automatic_indent() {
        use crate::search::{self, Matcher, Query};

        let matcher = Matcher::new(&Query::new(r"\n")).unwrap();
        for (suffix, matches, saved) in [("", 1, "雨\n　"), ("\n風", 2, "雨\n　\n　風")] {
            let (mut b, next) = restored_indent("雨", suffix);
            b.take_delta();
            let state = b.assist_state().clone();
            b.command(StepKind::Command, next, |doc| {
                let (changes, count) = search::replace_all(doc, &matcher, r"\n　", None, &state);
                assert_eq!(count, matches);
                (changes, next, ())
            });
            assert_eq!(b.document_for_save().plain_text(), saved);
            let delta = b.take_delta().expect("confirming an indent must notify the save queue");
            assert_eq!(delta.map(next.head), next.head);
            assert_eq!(b.undo(), Some(next));
            assert_eq!(b.document_for_save().plain_text(), format!("雨\n{suffix}"));
            assert_eq!(b.redo(), Some(next));
            assert_eq!(b.document_for_save().plain_text(), saved);
        }
    }

    #[test]
    fn replacing_the_following_line_keeps_an_untouched_indent_provisional() {
        use crate::search::{self, Matcher, Query};

        let (mut b, next) = restored_indent("雨", "\n風");
        let matcher = Matcher::new(&Query::new(r"\n風")).unwrap();
        let state = b.assist_state().clone();
        b.command(StepKind::Command, next, |doc| {
            let (changes, _) = search::replace_all(doc, &matcher, r"\n晴", None, &state);
            (changes, next, ())
        });
        assert_eq!(b.doc().plain_text(), "雨\n　\n晴");
        assert_eq!(b.document_for_save().plain_text(), "雨\n\n晴");
        b.undo().unwrap();
        assert_eq!(b.document_for_save().plain_text(), "雨\n\n風");
        b.redo().unwrap();
        assert_eq!(b.document_for_save().plain_text(), "雨\n\n晴");
    }

    #[test]
    fn joining_paragraphs_removes_only_a_provisional_indent() {
        let cfg = AssistConfig::default();
        let (mut b, _) = restored_indent("雨", "");
        let end = Selection::caret(Pos::new(0, "雨".len()));
        b.run(assists::on_caret_leave(&b, 1, end, []), end);
        let join = Selection::new(end.head, Pos::new(1, 0));
        let start = Selection::caret(join.head);
        let after = b.run(assists::on_delete(b.doc(), end, b.assist_state()), end);
        assert_eq!(after, end);
        assert_eq!(b.doc().plain_text(), "雨");
        b.undo().unwrap();
        assert_eq!(b.blank_on_save(), [1]);
        b.run(assists::on_backspace(b.doc(), start, b.assist_state(), &cfg), start);
        assert_eq!(b.doc().plain_text(), "雨");
        b.undo().unwrap();
        b.replace(StepKind::Paste, join.range(), &[Paragraph::new("。")], InsertMode::Paste, join);
        assert_eq!(b.doc().plain_text(), "雨。");
        b.undo().unwrap();
        b.run(assists::on_insert(b.doc(), join, "風", false, b.assist_state(), &cfg), join);
        assert_eq!(b.doc().plain_text(), "雨風");
        b.undo().unwrap();
        b.redo().unwrap();
        assert_eq!(b.doc().plain_text(), "雨風");

        let mut typed = buffer(notation::read_document("雨\n　"), false);
        typed.run(assists::on_delete(typed.doc(), end, typed.assist_state()), end);
        assert_eq!(typed.doc().plain_text(), "雨　");
    }

    #[test]
    fn pasted_indent_redo_restores_a_valid_caret() {
        let mut b = buffer(Document::new(), false);
        let at = Selection::caret(Pos::new(0, 0));
        let frag = notation::parse_fragment("x\n\u{3000}「x」");
        let e = b.replace(StepKind::Paste, at.range(), &frag, InsertMode::Paste, at).unwrap();
        let before = Selection::caret(e.replaced.inserted_end);
        let after = b
            .command(StepKind::Assist, before, |d| {
                let (ch, after) = edit::format_indentation(d, 0..2, &['「'], before);
                (ch, after, after)
            })
            .unwrap();
        assert_eq!(b.doc().plain_text(), "\u{3000}x\n「x」");
        assert_eq!(b.doc().clamp(after.head), after.head);
        assert_eq!(b.undo(), Some(before));
        let redone = b.redo().unwrap();
        assert_eq!(redone, after);
        assert_eq!(b.doc().clamp(redone.head), redone.head);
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
    fn a_lock_refuses_edits_and_undo_until_unlocked() {
        let mut b = buffer(notation::read_document("あ"), false);
        let sel = Selection::caret(b.doc().end());
        b.replace(StepKind::Paste, sel.range(), &[Paragraph::new("い")], InsertMode::Paste, sel);
        b.take_delta();
        b.set_lock(Some(TextLock::Manual));
        assert!(!b.is_editable() && !b.is_read_only());
        let p = assists::on_insert(b.doc(), sel, "う", false, b.assist_state(), &AssistConfig::default());
        b.run(p, sel);
        assert!(b.replace(StepKind::Paste, sel.range(), &[Paragraph::new("x")], InsertMode::Paste, sel).is_none());
        assert!(b.undo().is_none());
        assert_eq!(b.doc().plain_text(), "あい");
        assert_eq!(b.take_delta(), None);
        b.set_lock(None);
        assert!(b.undo().is_some());
        assert_eq!(b.doc().plain_text(), "あ");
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
        assert!(b.history().undo_top().is_none());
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
        assert_eq!(d.map(Pos::new(0, 6)), Pos::new(1, 3));
        assert_eq!(d.map(Pos::new(1, 6)), Pos::new(2, 6));
        assert_eq!(d.map(Pos::new(0, 3)), Pos::new(0, 3));
        b.undo();
        b.undo();
        let d = b.take_delta().unwrap();
        assert_eq!(d.map(Pos::new(2, 6)), Pos::new(1, 6));
    }

    #[test]
    fn a_reset_maps_the_unchanged_text() {
        let mut b = buffer(notation::read_document("一\n二\n三"), false);
        b.reset(notation::read_document("一\n二\n追加\n三"));
        let d = b.take_delta().unwrap();
        assert_eq!(d.applied[0].cause, Cause::Reset);
        assert_eq!(d.map(Pos::new(2, 3)), Pos::new(3, 3));
        assert_eq!(d.map(Pos::new(1, 3)), Pos::new(1, 3));
    }
}
