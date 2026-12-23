use std::ops::Range;

use gpui_kit::{App, Bounds, Pixels};

use ruqoku_core::doc::Pos;
use ruqoku_core::history::Selection;
use ruqoku_text::Affinity;
use ruqoku_text::layout::{Layer, ParagraphLayout};

use super::EditorView;
use super::geom::Geom;
use super::rows::RowRef;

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

    pub fn touches(&self, src: usize) -> bool {
        (self.start().src..=self.end().src).contains(&src)
    }
}

/// Where text is in the window as last painted, for what the host lays over
/// it. Only the lines in view are looked at, however long a paragraph is.
impl EditorView {
    /// What of a stretch of document `src` is in view: a box round the
    /// characters on each line. A stretch with nothing in it is the cell it
    /// stands before.
    pub fn boxes_in_view(&mut self, src: usize, range: &Range<Pos>, cx: &App) -> Vec<Bounds<Pixels>> {
        if range.is_empty() {
            let cell = self.cell_in_view(DocPos::new(src, range.start), cx);
            return cell.map(|(cell, _)| cell).into_iter().collect();
        }
        let Some(g) = self.geom.clone() else { return Vec::new() };
        let top = self.scroll - g.lead;
        let rows = self.rows.at(top)..(self.rows.at(top + g.viewport) + 1).min(self.rows.len());
        let mut out = Vec::new();
        for row in rows {
            let RowRef::Para(here, para) = self.rows.locate(row) else { continue };
            if here != src || !(range.start.para..=range.end.para).contains(&para) {
                continue;
            }
            let Some(l) = self.layout_of(src, para, cx) else { continue };
            let start = if para == range.start.para { self.layout_offset(src, range.start) } else { 0 };
            let end = if para == range.end.para { self.layout_offset(src, range.end) } else { usize::MAX };
            for line in self.lines_in_view(row, &l, &g) {
                let on = l.line_range(line);
                let words = l.range_rects(start.max(on.start)..end.min(on.end));
                out.extend(words.into_iter().map(|(_, i0, i1)| self.box_at(row, (i0, i1), l.line_em(line), &g)));
            }
        }
        out
    }

    /// The cell of the character at `at`, if its line is in view, and what
    /// stands beside that line in the gap before it: a box for each reading,
    /// and for each character with a mark of emphasis.
    pub fn cell_in_view(&mut self, at: DocPos, cx: &App) -> Option<(Bounds<Pixels>, Vec<Bounds<Pixels>>)> {
        let l = self.layout_of(at.src, at.pos.para, cx)?;
        let g = self.geom.clone()?;
        let off = self.layout_offset(at.src, at.pos);
        let (line, from) = match l.range_rects(off..off + 1).first() {
            Some(&(line, from, _)) => (line, from),
            None => {
                let end = l.caret(off, Affinity::Downstream);
                (end.line, end.inline)
            }
        };
        let row = self.rows.para_row(at.src, at.pos.para);
        if !self.lines_in_view(row, &l, &g).contains(&line) {
            return None;
        }
        let (em, past) = (l.line_em(line), from + g.style.size);
        let gap = (em.0 - g.lift - g.style.ruby_size(), em.0 - g.lift);
        let readings = beside(&l, line).into_iter().map(|ends| self.box_at(row, ends, gap, &g)).collect();
        Some((self.box_at(row, (from, past), em, &g), readings))
    }

    /// The box from `i0` to `i1` along the lines and between two places
    /// across them in a row, scrolled as the text is painted.
    fn box_at(&self, row: usize, (i0, i1): (f32, f32), (b0, b1): (f32, f32), g: &Geom) -> Bounds<Pixels> {
        let start = self.rows.start(row);
        g.rect(i0, i1, start + b0, start + b1, g.snap(self.scroll))
    }

    /// The lines of a row whose characters are in view, all of them or part.
    fn lines_in_view(&self, row: usize, l: &ParagraphLayout, g: &Geom) -> Range<usize> {
        const LEAST: f32 = 0.5;
        let top = self.scroll - g.lead - self.rows.start(row);
        let first = ((top + LEAST) / l.pitch).floor().max(0.0) as usize;
        let past = ((top + g.viewport - LEAST - l.line_em(0).0) / l.pitch).ceil().max(0.0) as usize;
        first..past.min(l.line_count())
    }
}

/// From where to where along a line its readings and marks of emphasis stand.
fn beside(l: &ParagraphLayout, line: usize) -> Vec<(f32, f32)> {
    let first = l.rubies.partition_point(|rb| (rb.line as usize) < line);
    let readings = l.rubies[first..].iter().take_while(|rb| rb.line as usize == line);
    // The marks are the last of the glyphs.
    let marks = &l.glyphs[l.glyphs.partition_point(|m| m.layer != Layer::Mark)..];
    let marked = marks.iter().filter_map(|m| l.clusters.get(m.cluster as usize)).filter(|c| c.line as usize == line);
    readings.map(|rb| (rb.inline0, rb.inline1)).chain(marked.map(|c| (c.inline0, c.inline1))).collect()
}
