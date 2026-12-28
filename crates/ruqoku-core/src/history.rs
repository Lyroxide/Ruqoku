//! Per-document undo history.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::doc::{Document, Pos};
use crate::edit::Change;

/// Step sequence numbers, one counter for every document of a project,
/// so that a view of several documents can undo their steps in the
/// order they were made. Clones share the counter.
#[derive(Clone, Debug)]
pub struct Sequence(Arc<AtomicU64>);

impl Default for Sequence {
    fn default() -> Self {
        Sequence(Arc::new(AtomicU64::new(1)))
    }
}

impl Sequence {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next number; each is issued once and later ones are larger.
    pub fn issue(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }
}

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

/// What kind of edit a step records; grouping only merges equal kinds.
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
    /// One find match replaced. Replace all is a `Command`.
    Replace,
    Command,
}

impl StepKind {
    /// Whether this edit counts as writing in session and history figures.
    pub fn counts_as_writing(self) -> bool {
        !matches!(self, StepKind::Span | StepKind::Command)
    }
}

/// Links the steps one action made in several documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Group {
    pub id: u64,
    /// How many documents took a step in it.
    pub members: u32,
}

impl Group {
    /// A new group for an action over `members` documents, numbered from
    /// the project's sequence.
    pub fn new(sequence: &Sequence, members: usize) -> Group {
        Group { id: sequence.issue(), members: members as u32 }
    }
}

/// The step an undo or redo would take next in one document: its sequence
/// number and group.
pub type Top = (u64, Option<Group>);

/// The documents whose steps one undo takes in a view of several documents,
/// given what each would undo next: the latest step of all, with
/// the rest of its group when every member is still the latest of its
/// document. Indices into `tops`.
pub fn undo_plan(tops: &[Option<Top>]) -> Vec<usize> {
    plan(tops, |a, b| a > b)
}

/// Redo mirrors undo: the step undone last, which has the lowest number
/// among those redo would take.
pub fn redo_plan(tops: &[Option<Top>]) -> Vec<usize> {
    let indices = plan(tops, |a, b| a < b);
    if let [i] = indices.as_slice()
        && let Some((_, Some(group))) = tops[*i]
        && group.members > 1
    {
        return Vec::new();
    }
    indices
}

fn plan(tops: &[Option<Top>], better: impl Fn(u64, u64) -> bool) -> Vec<usize> {
    let mut best: Option<(usize, Top)> = None;
    for (i, t) in tops.iter().enumerate() {
        if let Some(t) = t
            && best.is_none_or(|(_, b)| better(t.0, b.0))
        {
            best = Some((i, *t));
        }
    }
    let Some((i, (_, group))) = best else { return Vec::new() };
    let Some(g) = group else { return vec![i] };
    let members: Vec<usize> =
        tops.iter().enumerate().filter(|(_, t)| t.is_some_and(|t| t.1.is_some_and(|tg| tg.id == g.id))).map(|(j, _)| j).collect();
    if members.len() == g.members as usize { members } else { vec![i] }
}

/// Undo declines an indent this step added. A different step can keep a
/// provisional indent or move it to another paragraph without adding one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Indent {
    pub added: Option<usize>,
    pub provisional: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub seq: u64,
    pub group: Option<Group>,
    pub kind: StepKind,
    pub changes: Vec<Change>,
    pub before: Selection,
    pub after: Selection,
    pub indent: Indent,
    at: Instant,
    open: bool,
}

#[derive(Clone, Debug)]
struct Undone {
    step: Step,
    redo_group: Option<Group>,
}

/// Undo and redo stacks for one document, shared by every view of it.
#[derive(Clone, Default, Debug)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Undone>,
    sequence: Sequence,
    group: Option<Group>,
}

pub const GROUP_PAUSE: Duration = Duration::from_millis(800);

impl History {
    /// An empty history numbering its steps from `sequence`.
    pub fn new(sequence: Sequence) -> Self {
        History { undo: Vec::new(), redo: Vec::new(), sequence, group: None }
    }

    /// Makes the steps recorded from now on members of `group`;
    /// None ends it.
    pub fn set_group(&mut self, group: Option<Group>) {
        self.group = group;
    }

    pub fn sequence(&self) -> &Sequence {
        &self.sequence
    }

    /// Whether a step of group `id` is among the steps recorded since the
    /// group was numbered.
    pub fn in_group(&self, id: u64) -> bool {
        self.undo.iter().rev().take_while(|s| s.seq > id).any(|s| s.group.is_some_and(|g| g.id == id))
    }

    /// Sets how many documents group `id` turned out to touch, on this
    /// document's steps in it.
    pub fn retag_group(&mut self, id: u64, members: u32) {
        for s in self.undo.iter_mut().rev().take_while(|s| s.seq > id) {
            if let Some(g) = &mut s.group
                && g.id == id
            {
                g.members = members;
            }
        }
    }

    pub fn undo_top(&self) -> Option<Top> {
        self.undo.last().map(|s| (s.seq, s.group))
    }

    pub fn redo_top(&self) -> Option<Top> {
        let last = self.redo.last()?;
        Some((last.step.seq, last.redo_group))
    }

    /// A sibling step of the same action can have a later sequence number
    /// even when only this document was undone in a separate view.
    pub fn redo_blocked_by(&self, other: &History) -> bool {
        let (Some(next), Some(last)) = (self.redo.last(), other.undo.last()) else { return false };
        last.seq > next.step.seq && !matches!((last.group, next.step.group), (Some(a), Some(b)) if a.id == b.id)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub(crate) fn provisional_indent(&self) -> Option<usize> {
        self.undo.last()?.indent.provisional
    }

    pub(crate) fn discard_redo(&mut self) {
        self.redo.clear();
    }

    /// Ends the open typing group (caret movement, focus change).
    pub fn close_group(&mut self) {
        if let Some(s) = self.undo.last_mut() {
            s.open = false;
        }
    }

    /// Records a step. Consecutive `Typing` steps merge while the group is open,
    /// within the pause and contiguous.
    pub fn record(
        &mut self,
        kind: StepKind,
        changes: Vec<Change>,
        before: Selection,
        after: Selection,
        indent: Indent,
    ) -> Option<u64> {
        self.record_at(kind, changes, before, after, indent, Instant::now())
    }

    pub fn record_at(
        &mut self,
        kind: StepKind,
        changes: Vec<Change>,
        before: Selection,
        after: Selection,
        indent: Indent,
        now: Instant,
    ) -> Option<u64> {
        let changes: Vec<Change> = changes.into_iter().filter(|c| !c.is_noop()).collect();
        if changes.is_empty() {
            return None;
        }
        self.redo.clear();
        if kind == StepKind::Typing
            && self.group.is_none()
            && let Some(last) = self.undo.last_mut()
            && last.group.is_none()
            && last.open
            && self.sequence.0.load(Ordering::Relaxed) == last.seq + 1
            && now.duration_since(last.at) < GROUP_PAUSE
            && last.after == before
            && last.changes.len() == 1
            && changes.len() == 1
            && let Some(c) = last.changes[0].compose(&changes[0])
        {
            last.changes[0] = c;
            last.after = after;
            last.indent = indent;
            last.at = now;
            return Some(last.seq);
        }
        if let Some(last) = self.undo.last_mut() {
            last.open = false;
        }
        let seq = self.sequence.issue();
        self.undo.push(Step {
            seq,
            group: if kind == StepKind::Assist { None } else { self.group },
            kind,
            changes,
            before,
            after,
            indent,
            at: now,
            open: kind == StepKind::Typing,
        });
        Some(seq)
    }

    /// Undoes the latest step; returns it for the caller to restore state.
    pub fn undo(&mut self, doc: &mut Document, participants: usize) -> Option<Step> {
        let step = self.undo.pop()?;
        for c in step.changes.iter().rev() {
            c.revert(doc);
        }
        let redo_group = step.group.filter(|_| participants > 1);
        self.redo.push(Undone { step: step.clone(), redo_group });
        Some(step)
    }

    pub fn redo(&mut self, doc: &mut Document) -> Option<Step> {
        let mut step = self.redo.pop()?.step;
        for c in &step.changes {
            c.apply(doc);
        }
        step.open = false;
        self.undo.push(step.clone());
        Some(step)
    }

    #[cfg(test)]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::insert_text;

    #[test]
    fn typing_groups_and_breaks() {
        let mut d = Document::new();
        let mut h = History::default();
        let t0 = Instant::now();
        let mut caret = Pos::new(0, 0);
        for (i, ch) in ["あ", "い", "う"].iter().enumerate() {
            let e = insert_text(&mut d, caret..caret, ch);
            let after = e.replaced.inserted_end;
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
        let e = insert_text(&mut d, caret..caret, "え");
        h.record_at(
            StepKind::Typing,
            vec![e.change],
            Selection::caret(caret),
            Selection::caret(e.replaced.inserted_end),
            Default::default(),
            t0 + Duration::from_secs(5),
        );
        assert_eq!(h.undo_len(), 2);
        h.undo(&mut d, 1);
        assert_eq!(d.plain_text(), "あいう");
        h.undo(&mut d, 1);
        assert_eq!(d.plain_text(), "");
        h.redo(&mut d);
        h.redo(&mut d);
        assert_eq!(d.plain_text(), "あいうえ");
    }

    #[test]
    fn documents_share_the_project_sequence() {
        let seq = Sequence::new();
        let (mut a, mut b) = (History::new(seq.clone()), History::new(seq));
        let mut d = Document::new();
        let step = |h: &mut History, d: &mut Document, s: &str| {
            let e = insert_text(d, Pos::new(0, 0)..Pos::new(0, 0), s);
            h.record(StepKind::Paste, vec![e.change], Selection::default(), Selection::default(), Default::default())
        };
        let first = step(&mut a, &mut d, "一").unwrap();
        let second = step(&mut b, &mut d, "二").unwrap();
        let third = step(&mut a, &mut d, "三").unwrap();
        assert!(first < second && second < third);
        assert_eq!(step(&mut History::default(), &mut d, "四"), Some(1));
    }

    #[test]
    fn group_plans() {
        let g = Some(Group { id: 10, members: 2 });
        assert_eq!(undo_plan(&[Some((3, None)), Some((5, None)), None]), [1]);
        assert_eq!(undo_plan(&[Some((7, g)), Some((8, g)), Some((2, None))]), [0, 1]);
        assert_eq!(undo_plan(&[Some((7, g)), Some((4, None))]), [0]);
        assert_eq!(undo_plan(&[Some((7, g)), Some((9, None))]), [1]);
        assert_eq!(redo_plan(&[Some((7, g)), Some((8, g)), Some((9, None))]), [0, 1]);
        assert!(redo_plan(&[Some((7, g)), None]).is_empty());
        assert_eq!(redo_plan(&[Some((7, None)), Some((3, None))]), [1]);
        assert!(undo_plan(&[None, None]).is_empty());
    }

    #[test]
    fn grouped_steps() {
        let seq = Sequence::new();
        let (mut a, mut b) = (History::new(seq.clone()), History::new(seq.clone()));
        let (mut da, mut db) = (Document::new(), Document::new());
        let g = Group::new(&seq, 2);
        for (h, d) in [(&mut a, &mut da), (&mut b, &mut db)] {
            h.set_group(Some(g));
            let e = insert_text(d, Pos::new(0, 0)..Pos::new(0, 0), "x");
            h.record(StepKind::Typing, vec![e.change], Selection::default(), Selection::default(), Default::default());
            let e = insert_text(d, Pos::new(0, 1)..Pos::new(0, 1), "y");
            h.record(StepKind::Typing, vec![e.change], Selection::default(), Selection::default(), Default::default());
            h.set_group(None);
        }
        assert_eq!(a.undo_len(), 2, "grouped steps do not merge");
        let tops = [a.undo_top(), b.undo_top()];
        assert_eq!(tops[0].unwrap().1, Some(g));
        assert_eq!(undo_plan(&tops), [0, 1]);
        let e = insert_text(&mut da, Pos::new(0, 2)..Pos::new(0, 2), "z");
        a.record(StepKind::Typing, vec![e.change], Selection::default(), Selection::default(), Default::default());
        assert_eq!(a.undo_len(), 3);
        assert_eq!(a.undo_top().unwrap().1, None);
    }

    #[test]
    fn assist_steps_stay_outside_groups() {
        let seq = Sequence::new();
        let mut a = History::new(seq.clone());
        let mut d = Document::new();
        let g = Group::new(&seq, 2);
        a.set_group(Some(g));
        let e = insert_text(&mut d, Pos::new(0, 0)..Pos::new(0, 0), "「");
        a.record(StepKind::Typing, vec![e.change], Selection::default(), Selection::default(), Default::default());
        let e = insert_text(&mut d, Pos::new(0, 1)..Pos::new(0, 1), "」");
        a.record(StepKind::Assist, vec![e.change], Selection::default(), Selection::default(), Default::default());
        a.set_group(None);
        assert_eq!(a.undo_top().unwrap().1, None);
        assert!(a.in_group(g.id));
        a.retag_group(g.id, 1);
        a.undo(&mut d, 1);
        assert_eq!(a.undo_top().unwrap().1, Some(Group { id: g.id, members: 1 }));
    }

    #[test]
    fn ime_commit_is_own_step() {
        let mut d = Document::new();
        let mut h = History::default();
        let now = Instant::now();
        let e = insert_text(&mut d, Pos::new(0, 0)..Pos::new(0, 0), "漢字");
        h.record_at(
            StepKind::Ime,
            vec![e.change],
            Selection::default(),
            Selection::caret(e.replaced.inserted_end),
            Default::default(),
            now,
        );
        let c = e.replaced.inserted_end;
        let e = insert_text(&mut d, c..c, "a");
        h.record_at(
            StepKind::Typing,
            vec![e.change],
            Selection::caret(c),
            Selection::caret(e.replaced.inserted_end),
            Default::default(),
            now,
        );
        assert_eq!(h.undo_len(), 2);
    }
}
