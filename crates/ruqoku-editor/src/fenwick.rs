//! A Fenwick tree: a list of values and their prefix sums.

use std::ops::{AddAssign, Range, Sub, SubAssign};

/// A list of values with O(log n) prefix sums, single-value updates and
/// search for the value an offset falls in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fenwick<T> {
    values: Vec<T>,
    /// `tree[k]` sums the values from `k - lowbit(k)` up to `k - 1`; `tree[0]` is unused.
    tree: Vec<T>,
}

impl<T: Copy + Default + PartialOrd + AddAssign + SubAssign + Sub<Output = T>> Fenwick<T> {
    pub fn new(values: Vec<T>) -> Self {
        let mut f = Fenwick { values, tree: Vec::new() };
        f.rebuild();
        f
    }

    fn rebuild(&mut self) {
        let n = self.values.len();
        self.tree.clear();
        self.tree.resize(n + 1, T::default());
        for i in 1..=n {
            self.tree[i] += self.values[i - 1];
            let j = i + i.isolate_lowest_one();
            if j <= n {
                let t = self.tree[i];
                self.tree[j] += t;
            }
        }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn get(&self, i: usize) -> T {
        self.values[i]
    }

    pub fn set(&mut self, i: usize, v: T) {
        let d = v - self.values[i];
        if d == T::default() {
            return;
        }
        self.values[i] = v;
        let mut k = i + 1;
        while k < self.tree.len() {
            self.tree[k] += d;
            k += k.isolate_lowest_one();
        }
    }

    /// The sum of the values before `i`.
    pub fn start(&self, i: usize) -> T {
        let mut s = T::default();
        let mut k = i.min(self.len());
        while k > 0 {
            s += self.tree[k];
            k -= k.isolate_lowest_one();
        }
        s
    }

    /// The index of the last value that starts at or before `offset`: past
    /// the end, the last index; before the start, or with no values, 0.
    pub fn at(&self, offset: T) -> usize {
        let n = self.len();
        if n == 0 {
            return 0;
        }
        let mut pos = 0;
        let mut rem = offset;
        let mut step = 1usize << (usize::BITS - 1 - n.leading_zeros());
        while step > 0 {
            if pos + step <= n && self.tree[pos + step] <= rem {
                pos += step;
                rem -= self.tree[pos];
            }
            step >>= 1;
        }
        pos.min(n - 1)
    }

    pub fn splice(&mut self, range: Range<usize>, values: impl IntoIterator<Item = T>) {
        let iter = values.into_iter();
        let (lo, hi) = iter.size_hint();
        if hi == Some(lo) && lo == range.len() {
            for (i, v) in iter.enumerate() {
                self.set(range.start + i, v);
            }
            return;
        }
        self.values.splice(range, iter);
        self.rebuild();
    }
}
