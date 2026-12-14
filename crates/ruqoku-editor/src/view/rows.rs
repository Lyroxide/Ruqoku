use std::ops::Range;
use std::sync::Arc;

use ruqoku_core::doc::{Document, Paragraph};
use ruqoku_text::layout::ParagraphLayout;

#[derive(Clone, Debug, Default)]
pub(crate) struct Extents {
    values: Vec<f32>,
    tree: Vec<f64>,
}

impl Extents {
    pub fn from_values(values: Vec<f32>) -> Self {
        let mut e = Extents { values, tree: Vec::new() };
        e.rebuild();
        e
    }

    fn rebuild(&mut self) {
        let n = self.values.len();
        self.tree.clear();
        self.tree.resize(n + 1, 0.0);
        for i in 1..=n {
            self.tree[i] += self.values[i - 1] as f64;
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

    pub fn get(&self, i: usize) -> f32 {
        self.values[i]
    }

    pub fn set(&mut self, i: usize, v: f32) {
        let d = v as f64 - self.values[i] as f64;
        if d == 0.0 {
            return;
        }
        self.values[i] = v;
        let mut k = i + 1;
        while k < self.tree.len() {
            self.tree[k] += d;
            k += k.isolate_lowest_one();
        }
    }

    pub fn start(&self, i: usize) -> f32 {
        let mut s = 0.0;
        let mut k = i.min(self.len());
        while k > 0 {
            s += self.tree[k];
            k -= k.isolate_lowest_one();
        }
        s as f32
    }

    pub fn total(&self) -> f32 {
        self.start(self.len())
    }

    pub fn at(&self, offset: f32) -> usize {
        let n = self.len();
        if n == 0 {
            return 0;
        }
        let mut pos = 0;
        let mut rem = offset as f64;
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

    pub fn splice(&mut self, range: Range<usize>, values: impl IntoIterator<Item = f32>) {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Estimate {
    pub per_line: f32,
    pub pitch: f32,
    pub heading: f32,
    pub bare_heading: f32,
}

impl Default for Estimate {
    fn default() -> Self {
        Estimate { per_line: 40.0, pitch: 32.0, heading: 0.0, bare_heading: 0.0 }
    }
}

impl Estimate {
    pub fn para(&self, chars: u32) -> f32 {
        (chars as f32 / self.per_line.max(1.0)).ceil().max(1.0) * self.pitch
    }

    pub fn heading(&self, title: &Paragraph) -> f32 {
        if title.text.trim().is_empty() { self.bare_heading } else { self.heading }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowRef {
    Heading(usize),
    Para(usize, usize),
}

pub(crate) struct Row {
    pub para: Arc<Paragraph>,
    pub layout: Option<Arc<ParagraphLayout>>,
    measured: Option<f32>,
    chars: u32,
}

impl Row {
    fn new(para: Arc<Paragraph>) -> Self {
        let bytes = para.text.len();
        let chars = if bytes <= 64 {
            para.text.chars().count() as u32
        } else if para.text.as_bytes()[0] < 0x80 {
            bytes as u32
        } else {
            (bytes / 3).max(1) as u32
        };
        Row { para, layout: None, measured: None, chars }
    }
}

const KEEP_LAID_OUT: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Splice {
    pub at: usize,
    pub removed: usize,
    pub inserted: usize,
    pub old_extent: f32,
    pub new_extent: f32,
}

pub(crate) struct Rows {
    rows: Vec<Row>,
    ext: Extents,
    first: Vec<usize>,
    est: Estimate,
    held: Vec<usize>,
}

impl Rows {
    pub fn new<'a>(sources: impl IntoIterator<Item = (&'a str, &'a Document)>, est: Estimate) -> Rows {
        let mut rows = Vec::new();
        let mut first = Vec::new();
        for (title, doc) in sources {
            first.push(rows.len());
            rows.push(Row::new(Arc::new(Paragraph::new(title))));
            rows.reserve(doc.len());
            rows.extend(doc.paragraphs().iter().map(|p| Row::new(p.clone())));
        }
        first.push(rows.len());
        let mut r = Rows { rows, ext: Extents::default(), first, est, held: Vec::new() };
        r.ext = Extents::from_values(r.rows.iter().enumerate().map(|(i, row)| r.estimate(i, row)).collect());
        r
    }

    fn estimate(&self, i: usize, row: &Row) -> f32 {
        if self.first.binary_search(&i).is_ok() { self.est.heading(&row.para) } else { self.est.para(row.chars) }
    }

    pub fn invalidate(&mut self, est: Estimate) {
        self.est = est;
        self.held.clear();
        for r in &mut self.rows {
            r.layout = None;
            r.measured = None;
        }
        let values = self.rows.iter().enumerate().map(|(i, row)| self.estimate(i, row)).collect();
        self.ext.values = values;
        self.ext.rebuild();
    }

    pub fn sources(&self) -> usize {
        self.first.len() - 1
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn heading_row(&self, src: usize) -> usize {
        self.first[src]
    }

    pub fn para_row(&self, src: usize, para: usize) -> usize {
        self.first[src] + 1 + para
    }

    pub fn paras(&self, src: usize) -> usize {
        self.first[src + 1] - self.first[src] - 1
    }

    pub fn locate(&self, row: usize) -> RowRef {
        let src = self.first.partition_point(|&f| f <= row).saturating_sub(1).min(self.sources() - 1);
        match row - self.first[src] {
            0 => RowRef::Heading(src),
            k => RowRef::Para(src, k - 1),
        }
    }

    pub fn row(&self, row: usize) -> &Row {
        &self.rows[row]
    }

    pub fn set_layout(&mut self, row: usize, l: Arc<ParagraphLayout>) {
        self.rows[row].measured = Some(l.extent());
        if self.rows[row].layout.is_none() {
            self.held.push(row);
        }
        self.rows[row].layout = Some(l);
    }

    /// Records the measured extent of an off-screen row without retaining its
    /// glyph layout in memory.
    pub fn set_measured(&mut self, row: usize, extent: f32) {
        self.rows[row].measured = Some(extent);
    }

    pub fn evict_layouts(&mut self, keep: Range<usize>, caret: usize) {
        if self.held.len() <= keep.len() + 1 + KEEP_LAID_OUT {
            return;
        }
        let rows = &mut self.rows;
        self.held.retain(|&i| {
            let Some(r) = rows.get_mut(i) else { return false };
            if r.layout.is_none() {
                return false;
            }
            if !keep.contains(&i) && i != caret && r.measured.is_some() {
                r.layout = None;
                return false;
            }
            true
        });
    }

    pub fn start(&self, row: usize) -> f32 {
        self.ext.start(row)
    }

    pub fn extent(&self, row: usize) -> f32 {
        self.ext.get(row)
    }

    pub fn total(&self) -> f32 {
        self.ext.total()
    }

    pub fn at(&self, block: f32) -> usize {
        self.ext.at(block)
    }

    pub fn set_extent(&mut self, row: usize, v: f32) {
        self.ext.set(row, v);
    }

    pub fn natural_extent(&self, row: usize) -> f32 {
        let r = &self.rows[row];
        match (&r.layout, r.measured) {
            (Some(l), _) => l.extent(),
            (None, Some(m)) => m,
            (None, None) => self.est.para(r.chars),
        }
    }

    pub fn next_unlaid(&self, from: usize) -> Option<usize> {
        (from..self.rows.len()).find(|&i| self.rows[i].layout.is_none() && self.rows[i].measured.is_none())
    }

    pub fn set_title(&mut self, src: usize, title: &str) {
        let row = self.first[src];
        let r = Row::new(Arc::new(Paragraph::new(title)));
        let e = self.est.heading(&r.para);
        self.rows[row] = r;
        self.ext.set(row, e);
    }

    pub fn sync(&mut self, src: usize, doc: &Document) -> Option<Splice> {
        let base = self.first[src] + 1;
        let old = &self.rows[base..self.first[src + 1]];
        let new = doc.paragraphs();
        let prefix = old.iter().zip(new).take_while(|(r, p)| Arc::ptr_eq(&r.para, p)).count();
        let max_suffix = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(max_suffix)
            .take_while(|(r, p)| Arc::ptr_eq(&r.para, p))
            .count();
        let removed = old.len() - prefix - suffix;
        let inserted = new.len() - prefix - suffix;
        if removed == 0 && inserted == 0 {
            return None;
        }
        self.apply_splice(src, prefix, removed, &new[prefix..prefix + inserted])
    }

    /// Fast path when a `Delta` already tells us which paragraph range changed.
    pub fn sync_range(&mut self, src: usize, start: usize, removed: usize, inserted: &[Arc<Paragraph>]) -> Option<Splice> {
        if removed == 0 && inserted.is_empty() {
            return None;
        }
        self.apply_splice(src, start, removed, inserted)
    }

    fn apply_splice(
        &mut self,
        src: usize,
        prefix: usize,
        removed: usize,
        inserted_paras: &[Arc<Paragraph>],
    ) -> Option<Splice> {
        let base = self.first[src] + 1;
        let inserted = inserted_paras.len();
        let at = base + prefix;
        let old_extent = self.ext.start(at + removed) - self.ext.start(at);
        let fresh: Vec<Row> = inserted_paras.iter().map(|p| Row::new(p.clone())).collect();
        let values: Vec<f32> = fresh.iter().map(|r| self.est.para(r.chars)).collect();
        let new_extent = values.iter().sum();
        if removed == inserted {
            for (slot, row) in self.rows[at..at + removed].iter_mut().zip(fresh) {
                *slot = row;
            }
            for (i, v) in values.into_iter().enumerate() {
                self.ext.set(at + i, v);
            }
        } else {
            self.rows.splice(at..at + removed, fresh);
            self.ext.splice(at..at + removed, values);
            let delta = inserted as isize - removed as isize;
            for f in &mut self.first[src + 1..] {
                *f = (*f as isize + delta) as usize;
            }
            // Remap held indices past the splice; drop indices inside the removed span.
            let mut write = 0;
            for read in 0..self.held.len() {
                let idx = self.held[read];
                if idx < at {
                    self.held[write] = idx;
                    write += 1;
                } else if idx >= at + removed {
                    self.held[write] = (idx as isize + delta) as usize;
                    write += 1;
                }
            }
            self.held.truncate(write);
        }
        Some(Splice { at, removed, inserted, old_extent, new_extent })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::notation;

    fn naive_at(v: &[f32], offset: f32) -> usize {
        let mut acc = 0.0;
        let mut best = 0;
        for (i, &x) in v.iter().enumerate() {
            if acc <= offset {
                best = i;
            }
            acc += x;
        }
        best
    }

    #[test]
    fn extents_answer_like_a_linear_scan() {
        let mut v: Vec<f32> = (0..300).map(|i| [0.0, 32.0, 64.0, 96.0, 16.0][i % 5]).collect();
        let mut e = Extents::from_values(v.clone());
        for step in 0..200 {
            let i = (step * 37) % v.len();
            let x = [0.0, 32.0, 160.0][step % 3];
            v[i] = x;
            e.set(i, x);
            if step % 50 == 0 {
                let at = (step * 7) % v.len();
                v.splice(at..at + 3, [8.0, 0.0]);
                e.splice(at..at + 3, [8.0, 0.0]);
            }
        }
        let total: f32 = v.iter().sum();
        assert_eq!(e.total(), total);
        for i in 0..=v.len() {
            assert_eq!(e.start(i), v[..i].iter().sum::<f32>());
        }
        let mut o = -10.0;
        while o < total + 50.0 {
            assert_eq!(e.at(o), naive_at(&v, o), "offset {o}");
            o += 7.5;
        }
    }

    #[test]
    fn an_empty_entry_is_skipped() {
        let e = Extents::from_values(vec![0.0, 32.0, 0.0, 0.0, 32.0]);
        assert_eq!(e.at(0.0), 1);
        assert_eq!(e.at(31.0), 1);
        assert_eq!(e.at(32.0), 4);
        assert_eq!(e.at(1000.0), 4);
    }

    fn est() -> Estimate {
        Estimate { per_line: 10.0, pitch: 30.0, heading: 50.0, bare_heading: 5.0 }
    }

    #[test]
    fn rows_index_sources_and_paragraphs() {
        let a = notation::read_document("一\n二");
        let b = notation::read_document("三");
        let r = Rows::new([("A", &a), ("", &b)], est());
        assert_eq!(r.len(), 5);
        assert_eq!(r.sources(), 2);
        assert_eq!(r.locate(0), RowRef::Heading(0));
        assert_eq!(r.locate(2), RowRef::Para(0, 1));
        assert_eq!(r.locate(3), RowRef::Heading(1));
        assert_eq!(r.locate(4), RowRef::Para(1, 0));
        assert_eq!(r.para_row(1, 0), 4);
        assert_eq!(r.paras(0), 2);
        assert_eq!(r.total(), 50.0 + 30.0 + 30.0 + 5.0 + 30.0);
        assert_eq!(r.at(81.0), 2);
    }

    #[test]
    fn sync_replaces_only_the_changed_paragraphs() {
        let mut a = notation::read_document("一\n二\n三\n四");
        let b = notation::read_document("五");
        let mut r = Rows::new([("", &a), ("", &b)], est());
        r.set_extent(1, 90.0);
        r.set_extent(4, 60.0);
        let mut paras: Vec<Arc<Paragraph>> = a.paragraphs().to_vec();
        paras.splice(1..2, [Arc::new(Paragraph::new("二a")), Arc::new(Paragraph::new("二b"))]);
        a = Document::from_arcs(paras);
        let s = r.sync(0, &a).unwrap();
        assert_eq!((s.at, s.removed), (2, 1));
        assert_eq!((s.old_extent, s.new_extent), (30.0, 60.0));
        assert_eq!(r.paras(0), 5);
        assert_eq!(r.heading_row(1), 6);
        assert_eq!(r.locate(7), RowRef::Para(1, 0));
        assert_eq!(r.extent(1), 90.0);
        assert_eq!(r.extent(5), 60.0);
        assert_eq!(r.sync(0, &a), None);
        let a = notation::read_document("x");
        let s = r.sync(0, &a).unwrap();
        assert_eq!((s.at, s.removed), (1, 5));
        assert_eq!(r.paras(0), 1);
        assert_eq!(r.heading_row(1), 2);
    }

    #[test]
    fn titles_and_style_changes() {
        let a = notation::read_document("一二三四五六七八九十一二");
        let mut r = Rows::new([("", &a)], est());
        assert_eq!(r.extent(0), 5.0);
        assert_eq!(r.extent(1), 60.0);
        r.set_title(0, "題");
        assert_eq!(r.row(0).para.text, "題");
        assert_eq!(r.extent(0), 50.0);
        r.invalidate(Estimate { per_line: 20.0, ..est() });
        assert_eq!(r.extent(1), 30.0);
        assert_eq!(r.next_unlaid(0), Some(0));
    }
}
