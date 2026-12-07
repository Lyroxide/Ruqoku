//! A pane's navigation history (PN-6): the places it showed before, to go
//! back to, and those it went back from, to go forward to again.

use std::collections::VecDeque;

use crate::collections::Subject;
use crate::project::{ItemId, WritingMode};
use crate::workspace::{CaretState, ViewKind};

/// How many places a pane remembers in each direction (PN-6).
pub const DEPTH: usize = 50;

/// A place a pane showed: its subject in its view, its writing mode, and
/// its caret and scroll position (PN-6).
#[derive(Clone, Debug, PartialEq)]
pub struct NavEntry {
    pub view: ViewKind,
    pub subject: Subject,
    pub item: Option<ItemId>,
    pub mode: Option<WritingMode>,
    pub caret: Option<CaretState>,
}

impl NavEntry {
    /// Whether two places show the same subject in the same view.
    pub fn same_subject(&self, other: &NavEntry) -> bool {
        self.view == other.view && self.subject == other.subject
    }
}

#[derive(Clone, Debug, Default)]
pub struct NavHistory {
    back: VecDeque<NavEntry>,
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
        dedup_keep_last(&mut back);
        self.back = back.into();
        dedup_keep_last(&mut self.forward);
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

fn dedup_keep_last(v: &mut Vec<NavEntry>) {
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
    use crate::collections::CollectionRef;

    fn doc(id: &ItemId, para: usize) -> NavEntry {
        NavEntry {
            view: ViewKind::Editor,
            subject: Subject::Items(vec![id.clone()]),
            item: Some(id.clone()),
            mode: None,
            caret: Some(CaretState { para, off: 0, scroll: 0.0 }),
        }
    }

    fn cont(ids: &[&ItemId]) -> NavEntry {
        NavEntry {
            view: ViewKind::Continuous,
            subject: Subject::Items(ids.iter().map(|i| (*i).clone()).collect()),
            item: Some(ids[0].clone()),
            mode: Some(WritingMode::Vertical),
            caret: None,
        }
    }

    fn cards(ids: &[&ItemId]) -> NavEntry {
        NavEntry {
            view: ViewKind::Cards,
            subject: Subject::Items(ids.iter().map(|i| (*i).clone()).collect()),
            item: None,
            mode: None,
            caret: None,
        }
    }

    fn outline(ids: &[&ItemId]) -> NavEntry {
        NavEntry {
            view: ViewKind::Outline,
            subject: Subject::Items(ids.iter().map(|i| (*i).clone()).collect()),
            item: None,
            mode: None,
            caret: None,
        }
    }

    fn col(view: ViewKind, c: CollectionRef) -> NavEntry {
        NavEntry {
            view,
            subject: Subject::Collection(c),
            item: None,
            mode: None,
            caret: None,
        }
    }

    #[test]
    fn back_and_forward() {
        let (a, b, c) = (ItemId::generate(), ItemId::generate(), ItemId::generate());
        let mut h = NavHistory::default();
        assert!(!h.can_go_back() && !h.can_go_forward());
        h.push(doc(&a, 1));
        h.push(cards(&[&a]));
        h.push(doc(&b, 2));
        assert_eq!(h.back(Some(doc(&c, 3))), Some(doc(&b, 2)));
        assert_eq!(h.back(Some(doc(&b, 4))), Some(cards(&[&a])));
        assert_eq!(h.back(Some(cards(&[&a]))), Some(doc(&a, 1)));
        assert_eq!(h.back(Some(doc(&a, 1))), None, "nothing further back");
        assert!(h.can_go_forward());
        assert_eq!(h.forward(Some(doc(&a, 5))), Some(cards(&[&a])));
        assert_eq!(h.forward(Some(cards(&[&a]))), Some(doc(&b, 4)), "B as it was left");
        assert_eq!(h.back(Some(doc(&b, 4))), Some(cards(&[&a])));
        h.push(doc(&a, 5));
        assert!(!h.can_go_forward(), "going somewhere new drops what was ahead");
    }

    #[test]
    fn views_are_places() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        assert!(!doc(&a, 0).same_subject(&cont(&[&a])));
        assert!(!doc(&a, 0).same_subject(&cards(&[&a])));
        assert!(!cont(&[&a]).same_subject(&cards(&[&a])));
        assert!(doc(&a, 0).same_subject(&doc(&a, 9)));
        assert!(cont(&[&a]).same_subject(&NavEntry { item: None, ..cont(&[&a]) }));
        assert!(cards(&[&a, &b]).same_subject(&cards(&[&a, &b])));
        assert!(!cards(&[&a]).same_subject(&cards(&[&a, &b])));
        assert!(!doc(&a, 0).same_subject(&outline(&[&a])));
        assert!(!cont(&[&a]).same_subject(&outline(&[&a])));
        assert!(!cards(&[&a]).same_subject(&outline(&[&a])));
        assert!(outline(&[&a, &b]).same_subject(&outline(&[&a, &b])));
        assert!(!outline(&[&a]).same_subject(&outline(&[&a, &b])));
    }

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

    #[test]
    fn collection_places_and_retain() {
        let a = ItemId::generate();
        let c1 = CollectionRef::User("col-01".into());
        let c2 = CollectionRef::User("col-02".into());
        let recent = CollectionRef::RecentlyEdited;

        assert!(col(ViewKind::Cards, c1.clone()).same_subject(&col(ViewKind::Cards, c1.clone())));
        assert!(!col(ViewKind::Cards, c1.clone()).same_subject(&col(ViewKind::Outline, c1.clone())));
        assert!(!col(ViewKind::Cards, c1.clone()).same_subject(&col(ViewKind::Cards, c2.clone())));
        assert!(!col(ViewKind::Cards, c1.clone()).same_subject(&cards(&[&a])));

        let mut h = NavHistory::default();
        h.push(doc(&a, 0));
        h.push(col(ViewKind::Cards, c1.clone()));
        h.push(col(ViewKind::Outline, c1.clone()));
        h.push(col(ViewKind::Continuous, recent.clone()));

        assert_eq!(h.back(Some(col(ViewKind::Cards, c2.clone()))), Some(col(ViewKind::Continuous, recent.clone())));
        assert_eq!(h.back(Some(col(ViewKind::Continuous, recent.clone()))), Some(col(ViewKind::Outline, c1.clone())));

        h.retain(|e| !matches!(&e.subject, Subject::Collection(CollectionRef::User(id)) if id == "col-01"));
        assert_eq!(h.back(Some(col(ViewKind::Continuous, recent))), Some(doc(&a, 0)));
    }
}
