//! A pane's navigation history (PN-6): the places it showed before, to go
//! back to, and those it went back from, to go forward to again.

use std::collections::VecDeque;

use crate::project::{ItemId, WritingMode};
use crate::workspace::CaretState;

/// How many places a pane remembers in each direction (PN-6).
pub const DEPTH: usize = 50;

/// A place a pane showed: its subject in its view, its writing mode, and
/// its caret and scroll position (PN-6).
#[derive(Clone, Debug, PartialEq)]
pub struct NavEntry {
    /// The document shown, or in the Continuous view the one holding the caret.
    pub item: Option<ItemId>,
    /// The items the Continuous view stitched; empty for the Editor view.
    pub continuous: Vec<ItemId>,
    /// The writing mode chosen in the pane; `None` for the project's default.
    pub mode: Option<WritingMode>,
    /// Where the caret was in `item`, and the scroll position.
    pub caret: Option<CaretState>,
}

impl NavEntry {
    /// Whether two places show the same subject in the same view.
    pub fn same_subject(&self, other: &NavEntry) -> bool {
        match (self.continuous.is_empty(), other.continuous.is_empty()) {
            (true, true) => self.item == other.item,
            (false, false) => self.continuous == other.continuous,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct NavHistory {
    /// Oldest first.
    back: VecDeque<NavEntry>,
    /// The next place forward last.
    forward: Vec<NavEntry>,
}

impl NavHistory {
    /// The pane leaves `here` for somewhere new: `here` can be gone back
    /// to, and the places ahead are dropped.
    pub fn push(&mut self, here: NavEntry) {
        self.forward.clear();
        push_capped(&mut self.back, here);
    }

    /// The place to go back to, leaving `here` ahead. Places with the same
    /// subject as `here` are passed over, as going back to them would show
    /// nothing new.
    pub fn back(&mut self, here: Option<NavEntry>) -> Option<NavEntry> {
        let to = pop_other(|| self.back.pop_back(), here.as_ref())?;
        if let Some(h) = here {
            self.forward.push(h);
        }
        Some(to)
    }

    /// The place to go forward to, leaving `here` behind.
    pub fn forward(&mut self, here: Option<NavEntry>) -> Option<NavEntry> {
        let to = pop_other(|| self.forward.pop(), here.as_ref())?;
        if let Some(h) = here {
            push_capped(&mut self.back, h);
        }
        Some(to)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Keeps the places `keep` accepts, which may mend them, such as by
    /// dropping items deleted since. Neighbours left showing the same
    /// subject become one, the later.
    pub fn retain(&mut self, mut keep: impl FnMut(&mut NavEntry) -> bool) {
        self.back.retain_mut(&mut keep);
        self.forward.retain_mut(&mut keep);
        let mut back: Vec<NavEntry> = self.back.drain(..).collect();
        dedup(&mut back);
        self.back = back.into();
        // Forward is stored nearest last; dedup keeps the later of a pair,
        // which there is the nearer one.
        dedup(&mut self.forward);
    }
}

fn push_capped(back: &mut VecDeque<NavEntry>, e: NavEntry) {
    back.push_back(e);
    while back.len() > DEPTH {
        back.pop_front();
    }
}

fn pop_other(mut pop: impl FnMut() -> Option<NavEntry>, here: Option<&NavEntry>) -> Option<NavEntry> {
    loop {
        let e = pop()?;
        if !here.is_some_and(|h| h.same_subject(&e)) {
            return Some(e);
        }
    }
}

/// Of neighbours with the same subject, keeps the later.
fn dedup(v: &mut Vec<NavEntry>) {
    let mut i = 0;
    while i + 1 < v.len() {
        if v[i].same_subject(&v[i + 1]) {
            v.remove(i);
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: &ItemId, para: usize) -> NavEntry {
        NavEntry {
            item: Some(id.clone()),
            continuous: Vec::new(),
            mode: None,
            caret: Some(CaretState { para, off: 0, scroll: 0.0 }),
        }
    }

    fn cont(ids: &[&ItemId]) -> NavEntry {
        NavEntry {
            item: Some(ids[0].clone()),
            continuous: ids.iter().map(|i| (*i).clone()).collect(),
            mode: Some(WritingMode::Vertical),
            caret: None,
        }
    }

    /// PN-6: back and forward retrace the places, each with its caret; a
    /// new place drops those ahead.
    #[test]
    fn back_and_forward() {
        let (a, b, c) = (ItemId::generate(), ItemId::generate(), ItemId::generate());
        let mut h = NavHistory::default();
        assert!(!h.can_go_back() && !h.can_go_forward());
        h.push(doc(&a, 1));
        h.push(doc(&b, 2));
        // Now at C.
        assert_eq!(h.back(Some(doc(&c, 3))), Some(doc(&b, 2)));
        assert_eq!(h.back(Some(doc(&b, 4))), Some(doc(&a, 1)));
        assert_eq!(h.back(Some(doc(&a, 1))), None, "nothing further back");
        assert!(h.can_go_forward());
        assert_eq!(h.forward(Some(doc(&a, 5))), Some(doc(&b, 4)), "B as it was left");
        assert_eq!(h.back(Some(doc(&b, 4))), Some(doc(&a, 5)));
        h.push(doc(&a, 5));
        assert!(!h.can_go_forward(), "going somewhere new drops what was ahead");
    }

    /// The Continuous view of an item is another place than its Editor view.
    #[test]
    fn views_are_places() {
        let a = ItemId::generate();
        assert!(!doc(&a, 0).same_subject(&cont(&[&a])));
        assert!(doc(&a, 0).same_subject(&doc(&a, 9)));
        assert!(cont(&[&a]).same_subject(&NavEntry { item: None, ..cont(&[&a]) }));
    }

    /// PN-6: 50 places deep.
    #[test]
    fn depth() {
        let ids: Vec<ItemId> = (0..DEPTH + 10).map(|_| ItemId::generate()).collect();
        let mut h = NavHistory::default();
        for id in &ids {
            h.push(doc(id, 0));
        }
        let mut n = 0;
        let mut last = None;
        while let Some(e) = h.back(None) {
            last = e.item;
            n += 1;
        }
        assert_eq!(n, DEPTH);
        assert_eq!(last.as_ref(), Some(&ids[10]), "the oldest are forgotten");
    }

    /// Places of deleted items go; the neighbours that leaves showing the
    /// same thing become one, and going back skips the place shown.
    #[test]
    fn retain_mends_the_history() {
        let (a, b, c) = (ItemId::generate(), ItemId::generate(), ItemId::generate());
        let mut h = NavHistory::default();
        h.push(doc(&a, 1));
        h.push(doc(&b, 0));
        h.retain(|e| e.item.as_ref() != Some(&b));
        assert_eq!(h.back(Some(doc(&a, 7))), None, "only A was left, and A is shown");
        let mut h = NavHistory::default();
        h.push(doc(&a, 1));
        h.push(doc(&b, 0));
        h.push(doc(&a, 2));
        h.retain(|e| e.item.as_ref() != Some(&b));
        assert_eq!(h.back(Some(doc(&c, 0))), Some(doc(&a, 2)), "the later of the two");
        assert_eq!(h.back(Some(doc(&a, 2))), None);
    }
}
