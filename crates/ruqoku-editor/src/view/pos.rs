//! Positions in a view that shows several documents (CV-3 to CV-5).

use ruqoku_core::doc::Pos;
use ruqoku_core::history::Selection;

/// A position in the view: the index of one of its sources, and a position
/// in that document. Orders by source first, so a view's positions sort in
/// reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct DocPos {
    pub src: usize,
    pub pos: Pos,
}

impl DocPos {
    pub const fn new(src: usize, pos: Pos) -> Self {
        DocPos { src, pos }
    }
}

/// A selection that may cross document boundaries (CV-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ViewSelection {
    pub anchor: DocPos,
    pub head: DocPos,
}

impl ViewSelection {
    pub fn caret(p: DocPos) -> Self {
        ViewSelection { anchor: p, head: p }
    }

    pub fn new(anchor: DocPos, head: DocPos) -> Self {
        ViewSelection { anchor, head }
    }

    /// A selection inside one source.
    pub fn local(src: usize, s: Selection) -> Self {
        ViewSelection { anchor: DocPos::new(src, s.anchor), head: DocPos::new(src, s.head) }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn start(&self) -> DocPos {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> DocPos {
        self.anchor.max(self.head)
    }

    /// The selection as one document's, when it does not cross a boundary.
    pub fn in_one(&self) -> Option<(usize, Selection)> {
        (self.anchor.src == self.head.src).then(|| (self.head.src, Selection::new(self.anchor.pos, self.head.pos)))
    }

    /// Whether `src` holds part of the selection.
    pub fn touches(&self, src: usize) -> bool {
        (self.start().src..=self.end().src).contains(&src)
    }
}
