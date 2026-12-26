use std::ops::Range;
use std::sync::Arc;

use ruqoku_core::doc::{Document, Paragraph};
use ruqoku_core::names::NameMatch;
use ruqoku_core::warnings::{self, Checks, Warning};
use ruqoku_text::layout::{LONG, ParagraphLayout};

use crate::fenwick::Fenwick;

/// Row extents, summed in `f64`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Extents(Fenwick<f64>);

impl Extents {
    pub fn from_values(values: impl IntoIterator<Item = f32>) -> Self {
        Extents(Fenwick::new(values.into_iter().map(f64::from).collect()))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn get(&self, i: usize) -> f32 {
        self.0.get(i) as f32
    }

    pub fn set(&mut self, i: usize, v: f32) {
        self.0.set(i, v.into());
    }

    pub fn start(&self, i: usize) -> f32 {
        self.0.start(i) as f32
    }

    pub fn total(&self) -> f32 {
        self.start(self.len())
    }

    pub fn at(&self, offset: f32) -> usize {
        self.0.at(offset.into())
    }

    pub fn splice(&mut self, range: Range<usize>, values: impl IntoIterator<Item = f32>) {
        self.0.splice(range, values.into_iter().map(f64::from));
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
    /// The paragraph an edit replaced with this one, and how it was laid out.
    was: Option<Box<LaidOut>>,
    measured: Option<f32>,
    chars: u32,
    names: Option<Box<FoundNames>>,
    warnings: Option<Box<FoundWarnings>>,
}

pub(crate) struct LaidOut {
    pub para: Arc<Paragraph>,
    pub layout: Arc<ParagraphLayout>,
}

struct FoundNames {
    index_stamp: u64,
    names: Arc<[NameMatch]>,
}

struct FoundWarnings {
    checks: Checks,
    warnings: Arc<[Warning]>,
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
        Row { para, layout: None, was: None, measured: None, chars, names: None, warnings: None }
    }

    fn laid_out(&mut self) -> Option<Box<LaidOut>> {
        let now = self.layout.take().map(|layout| Box::new(LaidOut { para: self.para.clone(), layout }));
        now.or_else(|| self.was.take())
    }
}

const KEEP_LAID_OUT: usize = 160;

/// Some of the rows, as ranges in order that neither meet nor overlap.
#[derive(Debug, Default)]
struct RowSet(Vec<Range<usize>>);

impl RowSet {
    /// Beyond this many ranges the two closest become one, with the rows
    /// between them: a few rows too many cost less than a long list.
    const MOST: usize = 64;

    fn add(&mut self, r: Range<usize>) {
        if r.is_empty() {
            return;
        }
        let from = self.0.partition_point(|x| x.end < r.start);
        let to = self.0.partition_point(|x| x.start <= r.end);
        let joined = self.0[from..to].iter().fold(r, |a, b| a.start.min(b.start)..a.end.max(b.end));
        self.0.splice(from..to, [joined]);
        self.shorten();
    }

    fn shorten(&mut self) {
        while self.0.len() > Self::MOST {
            let gap = |&i: &usize| self.0[i].start - self.0[i - 1].end;
            let closest = (1..self.0.len()).min_by_key(gap).unwrap_or(1);
            self.0[closest - 1].end = self.0[closest].end;
            self.0.remove(closest);
        }
    }

    fn pop(&mut self) -> Option<usize> {
        let r = self.0.first_mut()?;
        let row = r.start;
        r.start += 1;
        if r.start == r.end {
            self.0.remove(0);
        }
        Some(row)
    }

    /// Follows the rows through a splice, without those it takes out.
    fn splice(&mut self, at: usize, removed: usize, inserted: usize) {
        let mut out: Vec<Range<usize>> = Vec::with_capacity(self.0.len() + 1);
        for r in std::mem::take(&mut self.0) {
            let before = r.start..r.end.min(at);
            let after = r.start.max(at + removed)..r.end;
            let after = (after.start + inserted - removed)..(after.end + inserted).saturating_sub(removed);
            for part in [before, after] {
                match out.last_mut() {
                    _ if part.is_empty() => {}
                    Some(last) if last.end == part.start => last.end = part.end,
                    _ => out.push(part),
                }
            }
        }
        self.0 = out;
        self.shorten();
    }
}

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
    /// The rows that may have no extent of their own yet, and those of them
    /// that are being measured.
    unmeasured: RowSet,
    measuring: RowSet,
    /// How many bytes of text each row has with its line break, and none for
    /// a heading. Only kept once something has asked for it.
    bytes: Option<Fenwick<i64>>,
    /// Goes up each time a paragraph changes.
    changes: u64,
}

impl Rows {
    pub fn new<'a>(sources: impl IntoIterator<Item = (&'a str, &'a Document)>, est: Estimate) -> Rows {
        let mut rows = Vec::new();
        let mut first = Vec::new();
        let mut values = Vec::new();
        for (title, doc) in sources {
            first.push(rows.len());
            let head = Row::new(Arc::new(Paragraph::new(title)));
            values.push(est.heading(&head.para));
            rows.push(head);
            rows.reserve(doc.len());
            values.reserve(doc.len());
            for p in doc.paragraphs() {
                let r = Row::new(p.clone());
                values.push(est.para(r.chars));
                rows.push(r);
            }
        }
        first.push(rows.len());
        let mut unmeasured = RowSet::default();
        unmeasured.add(0..rows.len());
        Rows {
            rows,
            ext: Extents::from_values(values),
            first,
            est,
            held: Vec::new(),
            unmeasured,
            measuring: RowSet::default(),
            bytes: None,
            changes: 0,
        }
    }

    pub fn invalidate(&mut self, est: Estimate) {
        self.est = est;
        self.held.clear();
        self.unmeasured.add(0..self.rows.len());
        self.measuring = RowSet::default();
        let mut values = Vec::with_capacity(self.rows.len());
        let mut next_src = 0usize;
        let headings = &self.first[..self.first.len().saturating_sub(1)];
        for (i, r) in self.rows.iter_mut().enumerate() {
            r.layout = None;
            r.was = None;
            r.measured = None;
            if headings.get(next_src) == Some(&i) {
                values.push(est.heading(&r.para));
                next_src += 1;
            } else {
                values.push(est.para(r.chars));
            }
        }
        self.ext = Extents::from_values(values);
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
        let r = &mut self.rows[row];
        r.measured = Some(l.extent());
        r.was = None;
        if r.layout.replace(l).is_none() {
            self.held.push(row);
        }
    }

    /// What a row can be laid out from, if it was edited since it last was.
    pub fn take_was(&mut self, row: usize) -> Option<LaidOut> {
        self.rows[row].was.take().map(|was| *was)
    }

    /// Records the measured extent of an off-screen row without retaining its
    /// glyph layout in memory.
    pub fn set_measured(&mut self, row: usize, extent: f32) {
        self.rows[row].measured = Some(extent);
        self.rows[row].was = None;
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
                r.warnings = None;
                return false;
            }
            true
        });
    }

    /// What `checks` find in a row. Only the place of each finding in the
    /// paragraph is to be relied on.
    pub fn warnings(&mut self, row: usize, checks: &Checks) -> Arc<[Warning]> {
        let r = &mut self.rows[row];
        if let Some(found) = r.warnings.as_deref().filter(|f| f.checks == *checks) {
            return found.warnings.clone();
        }
        let mut found = Vec::new();
        warnings::paragraph_warnings(&r.para, row, checks, &mut found);
        let warnings: Arc<[Warning]> = found.into();
        r.warnings = Some(Box::new(FoundWarnings { checks: checks.clone(), warnings: warnings.clone() }));
        warnings
    }

    pub fn names(&self, row: usize, stamp: u64) -> Option<Arc<[NameMatch]>> {
        self.rows[row].names.as_deref().filter(|f| f.index_stamp == stamp).map(|f| f.names.clone())
    }

    pub fn set_names(&mut self, row: usize, stamp: u64, found: Arc<[NameMatch]>) {
        self.rows[row].names = Some(Box::new(FoundNames { index_stamp: stamp, names: found }));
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

    /// Whether a row may still have to be measured that isn't being.
    pub fn has_unmeasured(&self) -> bool {
        !self.unmeasured.0.is_empty()
    }

    /// Takes the next row that may have to be measured. An edit before
    /// [`Self::measuring_done`] puts it back, as it may move the row.
    pub fn next_unmeasured(&mut self) -> Option<usize> {
        let row = self.unmeasured.pop()?;
        self.measuring.add(row..row + 1);
        Some(row)
    }

    pub fn measuring_done(&mut self) {
        self.measuring = RowSet::default();
    }

    #[cfg(test)]
    pub fn next_unlaid(&self, from: usize) -> Option<usize> {
        (from..self.rows.len()).find(|&i| self.is_unlaid(i))
    }

    pub fn is_unlaid(&self, row: usize) -> bool {
        self.rows[row].layout.is_none() && self.rows[row].measured.is_none()
    }

    pub fn set_title(&mut self, src: usize, title: &str) {
        let row = self.first[src];
        let r = Row::new(Arc::new(Paragraph::new(title)));
        let e = self.est.heading(&r.para);
        self.rows[row] = r;
        self.ext.set(row, e);
        self.held.retain(|&i| i != row);
        self.unmeasured.add(row..row + 1);
    }

    /// Goes up each time a paragraph changes.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// How many bytes of text each row has with its line break, and none for
    /// a heading.
    pub fn bytes(&mut self) -> &Fenwick<i64> {
        self.bytes.get_or_insert_with(|| {
            let mut bytes: Vec<i64> = self.rows.iter().map(|r| bytes_of(&r.para)).collect();
            for &heading in &self.first[..self.first.len() - 1] {
                bytes[heading] = 0;
            }
            Fenwick::new(bytes)
        })
    }

    /// The paragraphs among some of the rows, without the headings.
    pub fn paras_among(&self, rows: Range<usize>) -> impl Iterator<Item = &Arc<Paragraph>> {
        let from = rows.start;
        let mut headings = self.first[self.first.partition_point(|&f| f < from)..].iter().peekable();
        let texts = self.rows[rows].iter().zip(from..);
        texts.filter(move |(_, row)| headings.next_if(|h| *h == row).is_none()).map(|(r, _)| &r.para)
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
        let mut fresh: Vec<Row> = inserted_paras.iter().map(|p| Row::new(p.clone())).collect();
        self.hand_down(at..at + removed, &mut fresh);
        let values: Vec<f32> = fresh.iter().map(|r| self.est.para(r.chars)).collect();
        let new_extent = values.iter().sum();
        let delta = inserted as isize - removed as isize;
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
            for f in &mut self.first[src + 1..] {
                *f = (*f as isize + delta) as usize;
            }
        }
        // The rows put in have no layout yet, so none of them is held.
        self.held.retain_mut(|i| {
            if *i < at {
                return true;
            }
            let after = *i >= at + removed;
            if after {
                *i = (*i as isize + delta) as usize;
            }
            after
        });
        for r in std::mem::take(&mut self.measuring).0 {
            self.unmeasured.add(r);
        }
        self.unmeasured.splice(at, removed, inserted);
        self.unmeasured.add(at..at + inserted);
        if let Some(bytes) = &mut self.bytes {
            bytes.splice(at..at + removed, inserted_paras.iter().map(|p| bytes_of(p)));
        }
        self.changes += 1;
        Some(Splice { at, removed, inserted, old_extent, new_extent })
    }

    /// Leaves the long paragraphs put in what they can be laid out from: the
    /// first and the last of those taken out are where they come from, whole
    /// or in part.
    fn hand_down(&mut self, old: Range<usize>, fresh: &mut [Row]) {
        if old.is_empty() || fresh.iter().all(|r| r.para.text.len() < LONG) {
            return;
        }
        let first = self.rows[old.start].laid_out();
        let last = if old.len() > 1 {
            self.rows[old.end - 1].laid_out()
        } else {
            first.as_ref().filter(|_| fresh.len() > 1).map(|l| {
                Box::new(LaidOut { para: l.para.clone(), layout: l.layout.clone() })
            })
        };
        match fresh {
            [] => {}
            [only] => only.was = [first, last].into_iter().flatten().max_by_key(|l| l.para.text.len()),
            [a, .., b] => (a.was, b.was) = (first, last),
        }
        for r in fresh.iter_mut().filter(|r| r.para.text.len() < LONG) {
            r.was = None;
        }
    }
}

fn bytes_of(p: &Paragraph) -> i64 {
    p.text.len() as i64 + 1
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

    #[test]
    fn row_sets_follow_splices_like_a_list_of_flags() {
        let mut flags = vec![true; 500];
        let mut set = RowSet::default();
        set.add(0..500);
        let mut seed = 5usize;
        let mut roll = |sides: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % sides
        };
        for step in 0..3000 {
            match roll(4) {
                0 => {
                    let first = flags.iter().position(|&f| f);
                    assert_eq!(set.pop(), first, "step {step}");
                    if let Some(i) = first {
                        flags[i] = false;
                    }
                }
                1 => {
                    let at = roll(flags.len());
                    let end = (at + roll(4)).min(flags.len());
                    set.add(at..end);
                    flags[at..end].fill(true);
                }
                _ => {
                    let at = roll(flags.len());
                    let (removed, inserted) = (roll(4).min(flags.len() - at), if flags.len() > 700 { 0 } else { roll(4) });
                    set.splice(at, removed, inserted);
                    flags.splice(at..at + removed, vec![false; inserted]);
                }
            }
            assert!(set.0.len() <= RowSet::MOST, "{} ranges", set.0.len());
            assert!(set.0.windows(2).all(|w| w[0].end < w[1].start), "step {step}: {:?}", set.0);
            let mut held = vec![false; flags.len()];
            for r in &set.0 {
                held[r.clone()].fill(true);
            }
            assert!(flags.iter().zip(&held).all(|(f, h)| !f || *h), "step {step}: a row is missing");
            if step < 60 {
                assert_eq!(held, flags, "step {step}, before there are enough to join");
            }
            flags = held;
        }
    }

    #[test]
    fn an_edit_at_the_top_leaves_the_rest_measured() {
        let mut doc = notation::read_document(&"\n".repeat(20_000));
        let mut r = Rows::new([("", &doc)], est());
        let measure = |r: &mut Rows| {
            let mut seen = 0;
            while let Some(row) = r.next_unmeasured() {
                seen += 1;
                if r.is_unlaid(row) {
                    r.set_measured(row, 30.0);
                }
            }
            r.measuring_done();
            seen
        };
        assert_eq!(measure(&mut r), r.len());
        for _ in 0..20 {
            let mut paras = doc.paragraphs().to_vec();
            paras.splice(0..1, [Arc::new(Paragraph::new("")), Arc::new(Paragraph::new(""))]);
            doc = Document::from_arcs(paras);
            r.sync(0, &doc);
            assert!(measure(&mut r) <= 2);
            assert_eq!(r.next_unlaid(0), None);
        }
        // Rows on their way to be measured when an edit moves them go again.
        r.invalidate(est());
        for _ in 0..100 {
            r.next_unmeasured();
        }
        r.sync_range(0, 50, 0, &[Arc::new(Paragraph::new("間"))]);
        assert_eq!(measure(&mut r), r.len());
        assert_eq!(r.next_unlaid(0), None);
    }

    #[test]
    fn the_bytes_of_rows_follow_edits() {
        let (a, b) = (notation::read_document("一\n二二\n三"), notation::read_document("四"));
        let mut r = Rows::new([("題", &a), ("", &b)], est());
        let values = |r: &mut Rows| {
            let bytes = r.bytes();
            (0..bytes.len()).map(|i| bytes.get(i)).collect::<Vec<_>>()
        };
        let texts = |r: &Rows, rows| r.paras_among(rows).map(|p| p.text.clone()).collect::<Vec<_>>();
        assert_eq!(values(&mut r), [0, 4, 7, 4, 0, 4]);
        assert_eq!(texts(&r, 0..6), ["一", "二二", "三", "四"]);
        assert_eq!(texts(&r, 2..5), ["二二", "三"]);
        let before = r.changes();
        r.sync_range(0, 1, 2, &[Arc::new(Paragraph::new("五"))]);
        r.sync_range(1, 0, 1, &[Arc::new(Paragraph::new("")), Arc::new(Paragraph::new("六六"))]);
        assert_eq!(values(&mut r), [0, 4, 4, 0, 1, 7]);
        assert_eq!(texts(&r, 1..6), ["一", "五", "", "六六"]);
        assert!(r.changes() > before);
    }

    #[test]
    fn a_long_paragraph_edited_is_laid_out_from_what_it_was() {
        let long = |s: &str| Arc::new(Paragraph::new(s.repeat(LONG / 3)));
        let short = Arc::new(Paragraph::new("短"));
        let (a, b) = (long("あ"), long("い"));
        let doc = Document::from_arcs(vec![a.clone(), short.clone(), b.clone()]);
        let mut r = Rows::new([("", &doc)], est());
        let lay_out = |r: &mut Rows| {
            for row in 1..r.len() {
                r.set_layout(row, Arc::new(ParagraphLayout::default()));
            }
        };
        let was = |r: &mut Rows, row| r.take_was(row).map(|w| w.para.text.chars().next());
        lay_out(&mut r);
        // Typed into, then broken in two, then joined.
        r.sync_range(0, 0, 1, &[long("う")]);
        assert_eq!(was(&mut r, 1), Some(Some('あ')));
        lay_out(&mut r);
        r.sync_range(0, 0, 1, &[long("え"), long("お")]);
        assert_eq!((was(&mut r, 1), was(&mut r, 2)), (Some(Some('う')), Some(Some('う'))));
        lay_out(&mut r);
        r.sync_range(0, 2, 2, &[long("か")]);
        assert_eq!(was(&mut r, 3), Some(Some('い')));
        lay_out(&mut r);
        r.sync_range(0, 0, 1, &[short]);
        assert!(was(&mut r, 1).is_none(), "a short one is laid out whole");
        // Edited again before it was laid out, and set in another style.
        r.sync_range(0, 1, 1, &[long("き")]);
        r.sync_range(0, 1, 1, &[long("く")]);
        assert_eq!(was(&mut r, 2), Some(Some('お')));
        lay_out(&mut r);
        r.sync_range(0, 1, 1, &[long("け")]);
        r.invalidate(est());
        assert!(was(&mut r, 2).is_none());
    }

    #[test]
    fn warnings_are_found_once_for_each_set_of_checks() {
        let mut r = Rows::new([("", &notation::read_document("雨…え？次"))], est());
        let spacing = Checks { spacing: true, ..Default::default() };
        let marks = Checks { paired_marks: true, ..Default::default() };
        let found = r.warnings(1, &spacing);
        assert_eq!(found.len(), 1);
        assert!(Arc::ptr_eq(&found, &r.warnings(1, &spacing)));
        let other = r.warnings(1, &marks);
        assert_ne!((other[0].start, other[0].rule), (found[0].start, found[0].rule));
        r.sync(0, &notation::read_document("雨"));
        assert!(r.warnings(1, &marks).is_empty());
    }

    #[test]
    fn a_row_edited_again_and_again_is_held_once() {
        let mut r = Rows::new([("", &notation::read_document("一\n二\n三"))], est());
        let lay_out = |r: &mut Rows| {
            for row in 0..r.len() {
                r.set_layout(row, Arc::new(ParagraphLayout::default()));
            }
        };
        lay_out(&mut r);
        let mut text = "二".to_string();
        for _ in 0..5 {
            text.push('あ');
            r.sync(0, &notation::read_document(&format!("一\n{text}\n三")));
            r.set_title(0, &text);
            lay_out(&mut r);
        }
        r.held.sort_unstable();
        assert_eq!(r.held, [0, 1, 2, 3]);
        // The rows after a paragraph put in are held where they are now.
        r.sync_range(0, 0, 0, &[Arc::new(Paragraph::new("零"))]);
        r.held.sort_unstable();
        assert_eq!(r.held, [0, 2, 3, 4]);
    }
}
