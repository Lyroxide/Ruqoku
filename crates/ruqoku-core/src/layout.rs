//! The pane layout (§3.4, PN-1 to PN-3): a tree of splits whose leaves are
//! panes. A split lays its two sides out in a row (split right) or a column
//! (split down) and divides the space by a ratio. Any nesting with at most
//! four panes is allowed, a 2 × 2 grid included.
//!
//! Panes are numbered in reading order: depth first, the first side of each
//! split before the second. That number is what "active pane" and the saved
//! state refer to.

use serde::{Deserialize, Serialize};

pub const MAX_PANES: usize = 4;

const MIN_RATIO: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Side by side: the second pane to the right (`Mod+\`).
    Row,
    /// Stacked: the second pane below (`Mod+Shift+\`).
    Column,
}

/// An edge for tiling or a direction to move focus in (PN-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// A rectangle in the unit square the pane area is mapped to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const UNIT: Rect = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    fn split(self, axis: Axis, ratio: f32) -> (Rect, Rect) {
        match axis {
            Axis::Row => {
                let w = self.w * ratio;
                (Rect { w, ..self }, Rect { x: self.x + w, w: self.w - w, ..self })
            }
            Axis::Column => {
                let h = self.h * ratio;
                (Rect { h, ..self }, Rect { y: self.y + h, h: self.h - h, ..self })
            }
        }
    }
}

/// One node of a layout: a pane, or a split of two sides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Node<T> {
    Pane(T),
    Split {
        axis: Axis,
        /// The first side's share, between 0 and 1.
        ratio: f32,
        first: Box<Node<T>>,
        second: Box<Node<T>>,
    },
}

impl<T> Node<T> {
    pub fn count(&self) -> usize {
        match self {
            Node::Pane(_) => 1,
            Node::Split { first, second, .. } => first.count() + second.count(),
        }
    }

    fn walk<'a>(&'a self, out: &mut Vec<&'a T>) {
        match self {
            Node::Pane(t) => out.push(t),
            Node::Split { first, second, .. } => {
                first.walk(out);
                second.walk(out);
            }
        }
    }

    fn map_ref<U>(&self, f: &mut impl FnMut(&T) -> U) -> Node<U> {
        match self {
            Node::Pane(t) => Node::Pane(f(t)),
            Node::Split { axis, ratio, first, second } => Node::Split {
                axis: *axis,
                ratio: *ratio,
                first: Box::new(first.map_ref(f)),
                second: Box::new(second.map_ref(f)),
            },
        }
    }

    fn leaves_mut<'a>(&'a mut self, out: &mut Vec<&'a mut Node<T>>) {
        match self {
            Node::Pane(_) => out.push(self),
            Node::Split { first, second, .. } => {
                first.leaves_mut(out);
                second.leaves_mut(out);
            }
        }
    }

    fn insert(self, i: usize, axis: Axis, before: bool, new: T) -> Node<T> {
        match self {
            Node::Pane(_) => {
                let (a, b) = if before { (Node::Pane(new), self) } else { (self, Node::Pane(new)) };
                Node::Split { axis, ratio: 0.5, first: Box::new(a), second: Box::new(b) }
            }
            Node::Split { axis: parent, ratio, first, second } => {
                let k = first.count();
                if i < k {
                    Node::Split { axis: parent, ratio, first: Box::new(first.insert(i, axis, before, new)), second }
                } else {
                    Node::Split {
                        axis: parent,
                        ratio,
                        first,
                        second: Box::new(second.insert(i - k, axis, before, new)),
                    }
                }
            }
        }
    }

    fn remove(self, i: usize) -> (Option<Node<T>>, Option<T>) {
        match self {
            Node::Pane(t) if i == 0 => (None, Some(t)),
            Node::Pane(t) => (Some(Node::Pane(t)), None),
            Node::Split { axis, ratio, first, second } => {
                let k = first.count();
                if i < k {
                    match first.remove(i) {
                        (None, gone) => (Some(*second), gone),
                        (Some(f), gone) => (Some(Node::Split { axis, ratio, first: Box::new(f), second }), gone),
                    }
                } else {
                    match second.remove(i - k) {
                        (None, gone) => (Some(*first), gone),
                        (Some(s), gone) => (Some(Node::Split { axis, ratio, first, second: Box::new(s) }), gone),
                    }
                }
            }
        }
    }

    fn rects_in(&self, r: Rect, out: &mut Vec<Rect>) {
        match self {
            Node::Pane(_) => out.push(r),
            Node::Split { axis, ratio, first, second } => {
                let (a, b) = r.split(*axis, *ratio);
                first.rects_in(a, out);
                second.rects_in(b, out);
            }
        }
    }

    fn at_mut(&mut self, path: &[bool]) -> Option<&mut Node<T>> {
        match (path.split_first(), self) {
            (None, n) => Some(n),
            (Some((&side, rest)), Node::Split { first, second, .. }) => {
                if side {
                    second.at_mut(rest)
                } else {
                    first.at_mut(rest)
                }
            }
            (Some(_), Node::Pane(_)) => None,
        }
    }

    fn fix_ratios(&mut self) {
        if let Node::Split { ratio, first, second, .. } = self {
            *ratio = clamp_ratio(*ratio);
            first.fix_ratios();
            second.fix_ratios();
        }
    }
}

/// A layout of one to [`MAX_PANES`] panes holding a `T` each.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Layout<T> {
    root: Option<Node<T>>,
}

/// Which way to go at each split from the top to reach a split or a pane:
/// `false` for the first side. The view uses it to address a divider.
pub type Path = Vec<bool>;

impl<T> Layout<T> {
    pub fn single(t: T) -> Layout<T> {
        Layout { root: Some(Node::Pane(t)) }
    }

    /// The tree, to lay out (the view walks it to place dividers).
    pub fn root(&self) -> &Node<T> {
        self.root.as_ref().expect("a layout always has a root")
    }

    pub fn count(&self) -> usize {
        self.root().count()
    }

    /// The panes in reading order.
    pub fn panes(&self) -> Vec<&T> {
        let mut out = Vec::new();
        self.root().walk(&mut out);
        out
    }

    pub fn get(&self, i: usize) -> Option<&T> {
        self.panes().get(i).copied()
    }

    /// The same layout holding `f` of a reference to each pane.
    pub fn map_ref<U>(&self, mut f: impl FnMut(&T) -> U) -> Layout<U> {
        Layout { root: Some(self.root().map_ref(&mut f)) }
    }

    /// Splits pane `i`: it keeps its place as the first side and `new` takes
    /// the second, half each (PN-1, PN-2). Refused, handing `new` back, when
    /// there are already [`MAX_PANES`] panes or no pane `i`. Returns the new
    /// pane's number.
    pub fn split(&mut self, i: usize, axis: Axis, new: T) -> Result<usize, T> {
        self.split_at(i, if axis == Axis::Row { Dir::Right } else { Dir::Down }, new)
    }

    /// Insert a new pane on any edge of an existing one.
    pub fn split_at(&mut self, i: usize, edge: Dir, new: T) -> Result<usize, T> {
        if self.count() >= MAX_PANES || i >= self.count() {
            return Err(new);
        }
        let axis = match edge {
            Dir::Left | Dir::Right => Axis::Row,
            Dir::Up | Dir::Down => Axis::Column,
        };
        let before = matches!(edge, Dir::Left | Dir::Up);
        self.root = self.root.take().map(|root| root.insert(i, axis, before, new));
        Ok(if before { i } else { i + 1 })
    }

    /// Move a live pane to an edge of another, or swap their places for a
    /// centre drop. Both indices refer to the layout before the move.
    pub fn relocate(&mut self, from: usize, to: usize, edge: Option<Dir>) -> Option<usize> {
        if from == to || from.max(to) >= self.count() {
            return None;
        }
        if let Some(edge) = edge {
            let pane = self.remove(from)?;
            let target = if from < to { to - 1 } else { to };
            return self.split_at(target, edge, pane).ok();
        }
        let mut leaves = Vec::new();
        self.root.as_mut()?.leaves_mut(&mut leaves);
        let [a, b] = leaves.get_disjoint_mut([from, to]).ok()?;
        std::mem::swap(*a, *b);
        Some(to)
    }

    /// Removes pane `i`; its sibling takes the whole of their split. The
    /// last pane cannot be removed (PN-7).
    pub fn remove(&mut self, i: usize) -> Option<T> {
        if self.count() <= 1 || i >= self.count() {
            return None;
        }
        let (rest, gone) = self.root.take()?.remove(i);
        self.root = rest;
        gone
    }

    /// Where each pane lies in the unit square, in reading order.
    pub fn rects(&self) -> Vec<Rect> {
        let mut out = Vec::new();
        self.root().rects_in(Rect::UNIT, &mut out);
        out
    }

    /// The pane next to pane `i` in direction `d` (PN-4): of those beyond
    /// its edge, the one sharing most of it.
    pub fn neighbour(&self, i: usize, d: Dir) -> Option<usize> {
        let rects = self.rects();
        let r = *rects.get(i)?;
        const EPS: f32 = 1e-4;
        let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)).max(0.0);
        rects
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .filter_map(|(j, o)| {
                let (beyond, shared) = match d {
                    Dir::Left => ((o.x + o.w - r.x).abs() < EPS, overlap(r.y, r.y + r.h, o.y, o.y + o.h)),
                    Dir::Right => ((r.x + r.w - o.x).abs() < EPS, overlap(r.y, r.y + r.h, o.y, o.y + o.h)),
                    Dir::Up => ((o.y + o.h - r.y).abs() < EPS, overlap(r.x, r.x + r.w, o.x, o.x + o.w)),
                    Dir::Down => ((r.y + r.h - o.y).abs() < EPS, overlap(r.x, r.x + r.w, o.x, o.x + o.w)),
                };
                (beyond && shared > EPS).then_some((j, shared))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
            .map(|(j, _)| j)
    }

    /// Sets the ratio of the split at `path` (PN-3), kept away from the ends.
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        if let Some(Node::Split { ratio: r, .. }) = self.root.as_mut().and_then(|n| n.at_mut(path)) {
            *r = clamp_ratio(ratio);
        }
    }

    /// The layout as it can be used: ratios that are not numbers or are out
    /// of range are mended, and panes beyond [`MAX_PANES`] are dropped, as
    /// in a state file edited by hand. None when it has no pane at all.
    pub fn sanitized(mut self) -> Option<Layout<T>> {
        self.root.as_ref()?;
        while self.count() > MAX_PANES {
            let last = self.count() - 1;
            self.remove(last);
        }
        if let Some(r) = &mut self.root {
            r.fix_ratios();
        }
        Some(self)
    }
}

fn clamp_ratio(r: f32) -> f32 {
    if r.is_finite() { r.clamp(MIN_RATIO, 1.0 - MIN_RATIO) } else { 0.5 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_make_a_grid_and_stop_at_four() {
        let mut l = Layout::single('a');
        assert_eq!(l.split(0, Axis::Row, 'b'), Ok(1));
        assert_eq!(l.split(0, Axis::Column, 'c'), Ok(1));
        assert_eq!(l.split(2, Axis::Column, 'd'), Ok(3));
        assert_eq!(l.panes(), [&'a', &'c', &'b', &'d']);
        assert_eq!(l.split(0, Axis::Row, 'e'), Err('e'));
        let r = l.rects();
        assert_eq!(r[1], Rect { x: 0.0, y: 0.5, w: 0.5, h: 0.5 });
        assert_eq!(r[3], Rect { x: 0.5, y: 0.5, w: 0.5, h: 0.5 });
        assert_eq!(l.neighbour(0, Dir::Right), Some(2));
        assert_eq!(l.neighbour(0, Dir::Down), Some(1));
        assert_eq!(l.neighbour(3, Dir::Left), Some(1));
        assert_eq!(l.neighbour(3, Dir::Up), Some(2));
        assert_eq!(l.neighbour(0, Dir::Left), None);
    }

    #[test]
    fn tile_on_each_edge_and_reparent_at_capacity() {
        let mut l = Layout::single('a');
        assert_eq!(l.split_at(0, Dir::Left, 'b'), Ok(0));
        assert_eq!(l.split_at(1, Dir::Up, 'c'), Ok(1));
        assert_eq!(l.split_at(0, Dir::Down, 'd'), Ok(1));
        assert_eq!(l.panes(), [&'b', &'d', &'c', &'a']);
        l.set_ratio(&[], 0.35);
        let rects = l.rects();
        assert_eq!(l.relocate(0, 3, None), Some(3));
        assert_eq!(l.rects(), rects);
        assert_eq!(l.panes(), [&'a', &'d', &'c', &'b']);
        assert_eq!(l.relocate(0, 2, Some(Dir::Right)), Some(2));
        assert_eq!(l.panes(), [&'d', &'c', &'a', &'b']);
        assert_eq!(l.rects()[0], Rect { x: 0.0, y: 0.0, w: 0.35, h: 1.0 });
        assert_eq!(l.neighbour(2, Dir::Left), Some(1));
        assert_eq!(l.relocate(3, 0, Some(Dir::Up)), Some(0));
        assert_eq!(l.panes(), [&'b', &'d', &'c', &'a']);
        let before = l.clone();
        assert_eq!(l.relocate(0, 0, Some(Dir::Up)), None);
        assert_eq!(l.relocate(1, 4, None), None);
        assert_eq!(l.relocate(1, 4, Some(Dir::Left)), None);
        assert_eq!(l, before);
    }

    #[test]
    fn removing_gives_the_space_to_the_sibling() {
        let mut l = Layout::single(1);
        l.split(0, Axis::Row, 2).unwrap();
        l.split(1, Axis::Column, 3).unwrap();
        assert_eq!(l.remove(1), Some(2));
        assert_eq!(l.panes(), [&1, &3]);
        assert_eq!(l.rects()[1], Rect { x: 0.5, y: 0.0, w: 0.5, h: 1.0 });
        assert_eq!(l.remove(0), Some(1));
        assert_eq!(l, Layout::single(3));
        assert_eq!(l.remove(0), None, "the last pane stays");
    }

    #[test]
    fn neighbours_prefer_the_most_shared_edge() {
        let mut l = Layout::single('a');
        l.split(0, Axis::Row, 'b').unwrap();
        l.split(1, Axis::Column, 'c').unwrap();
        l.set_ratio(&[true], 0.7);
        assert_eq!(l.neighbour(0, Dir::Right), Some(1));
        l.set_ratio(&[true], 0.3);
        assert_eq!(l.neighbour(0, Dir::Right), Some(2));
    }

    #[test]
    fn saved_layouts_round_trip_and_are_sanitized() {
        let mut l = Layout::single(0u8);
        l.split(0, Axis::Row, 1).unwrap();
        l.split(1, Axis::Column, 2).unwrap();
        l.set_ratio(&[], 0.3);
        let s = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Layout<u8>>(&s).unwrap(), l);
        let row = |a: u8, b: &str| {
            format!(r#"{{"split": {{"axis": "row", "ratio": 7.0, "first": {{"pane": {a}}}, "second": {b}}}}}"#)
        };
        let json = row(0, &row(1, &row(2, &row(3, r#"{"pane": 4}"#))));
        let bad: Layout<u8> = serde_json::from_str(&json).unwrap();
        assert_eq!(bad.count(), 5);
        let good = bad.sanitized().unwrap();
        assert_eq!(good.count(), MAX_PANES);
        assert!(good.rects().iter().all(|r| r.w > 0.0 && r.h > 0.0 && r.w < 1.0), "{:?}", good.rects());
        assert_eq!(serde_json::from_str::<Layout<u8>>("null").unwrap().sanitized(), None);
    }
}
