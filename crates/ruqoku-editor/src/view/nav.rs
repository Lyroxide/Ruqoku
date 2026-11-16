//! Positions, hit testing and caret movement (§5.5). Movement crosses from
//! one document to the next as if they were one text; only editing respects
//! the boundaries (CV-4).

use std::ops::Range;

use gpui_kit::{App, Context, Pixels, Point, Window, point, px};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::WritingMode;
use ruqoku_core::text;
use ruqoku_text::Affinity;

use super::rows::RowRef;
use super::{DocPos, EditorView, ViewSelection};
use crate::actions::*;

impl EditorView {
    /// The end of the last document.
    pub(super) fn view_end(&self, cx: &App) -> DocPos {
        let last = self.sources.len() - 1;
        DocPos::new(last, self.doc(last, cx).end())
    }

    pub(super) fn clamp(&self, p: DocPos, cx: &App) -> DocPos {
        if p.src >= self.sources.len() {
            return self.view_end(cx);
        }
        DocPos::new(p.src, self.doc(p.src, cx).clamp(p.pos))
    }

    fn para_len(&self, src: usize, para: usize, cx: &App) -> usize {
        self.doc(src, cx).para(para).text.len()
    }

    /// The paragraph before one, in this document or at the end of the previous one.
    fn para_before(&self, src: usize, para: usize) -> Option<(usize, usize)> {
        if para > 0 {
            Some((src, para - 1))
        } else if src > 0 {
            Some((src - 1, self.rows.paras(src - 1) - 1))
        } else {
            None
        }
    }

    /// The paragraph after one, in this document or at the start of the next one.
    fn para_after(&self, src: usize, para: usize) -> Option<(usize, usize)> {
        if para + 1 < self.rows.paras(src) {
            Some((src, para + 1))
        } else if src + 1 < self.sources.len() {
            Some((src + 1, 0))
        } else {
            None
        }
    }

    pub(super) fn prev_char(&self, p: DocPos, cx: &App) -> DocPos {
        if p.pos.off > 0 {
            let t = &self.doc(p.src, cx).para(p.pos.para).text;
            DocPos::new(p.src, Pos::new(p.pos.para, text::prev_boundary(t, p.pos.off)))
        } else if let Some((s, i)) = self.para_before(p.src, p.pos.para) {
            DocPos::new(s, Pos::new(i, self.para_len(s, i, cx)))
        } else {
            p
        }
    }

    pub(super) fn next_char(&self, p: DocPos, cx: &App) -> DocPos {
        let t = &self.doc(p.src, cx).para(p.pos.para).text;
        if p.pos.off < t.len() {
            DocPos::new(p.src, Pos::new(p.pos.para, text::next_boundary(t, p.pos.off)))
        } else if let Some((s, i)) = self.para_after(p.src, p.pos.para) {
            DocPos::new(s, Pos::new(i, 0))
        } else {
            p
        }
    }

    fn word_bounds(&self, src: usize, para: usize, cx: &App) -> Vec<usize> {
        let t = &self.doc(src, cx).para(para).text;
        if t.is_empty() {
            return vec![0];
        }
        icu_segmenter::WordSegmenter::new_auto(Default::default()).segment_str(t).collect()
    }

    pub(super) fn prev_word(&self, p: DocPos, cx: &App) -> DocPos {
        if p.pos.off == 0 {
            return self.prev_char(p, cx);
        }
        let t = &self.doc(p.src, cx).para(p.pos.para).text;
        let b = self.word_bounds(p.src, p.pos.para, cx);
        let mut k = b.partition_point(|&x| x < p.pos.off).saturating_sub(1);
        // Skip whitespace-only segments.
        while k > 0 && t[b[k]..b[(k + 1).min(b.len() - 1)]].chars().all(char::is_whitespace) && b[k] > 0 {
            k -= 1;
        }
        DocPos::new(p.src, Pos::new(p.pos.para, b[k]))
    }

    pub(super) fn next_word(&self, p: DocPos, cx: &App) -> DocPos {
        let t = &self.doc(p.src, cx).para(p.pos.para).text;
        if p.pos.off >= t.len() {
            return self.next_char(p, cx);
        }
        let b = self.word_bounds(p.src, p.pos.para, cx);
        let mut k = b.partition_point(|&x| x <= p.pos.off);
        while k + 1 < b.len() && t[b[k - 1]..b[k]].chars().all(char::is_whitespace) {
            k += 1;
        }
        DocPos::new(p.src, Pos::new(p.pos.para, b[k.min(b.len() - 1)]))
    }

    pub(super) fn word_at(&self, p: DocPos, cx: &App) -> Range<DocPos> {
        let b = self.word_bounds(p.src, p.pos.para, cx);
        let k = b.partition_point(|&x| x <= p.pos.off);
        let s = b[k.saturating_sub(1)];
        let e = *b.get(k).unwrap_or(&s);
        DocPos::new(p.src, Pos::new(p.pos.para, s))..DocPos::new(p.src, Pos::new(p.pos.para, e))
    }

    pub(super) fn para_range(&self, p: DocPos, cx: &App) -> Range<DocPos> {
        let len = self.para_len(p.src, p.pos.para, cx);
        DocPos::new(p.src, Pos::new(p.pos.para, 0))..DocPos::new(p.src, Pos::new(p.pos.para, len))
    }

    /// One line up (`dir < 0`) or down, keeping the goal position (ED-12).
    fn line_move(&mut self, p: DocPos, dir: i32, cx: &mut Context<Self>) -> (DocPos, Affinity) {
        let Some(l) = self.layout_of(p.src, p.pos.para, cx) else { return (p, self.aff) };
        let c = l.caret(self.layout_offset(p.src, p.pos), self.aff);
        let goal = *self.goal.get_or_insert(c.inline);
        let target = c.line as i32 + dir;
        if target >= 0 && (target as usize) < l.line_count() {
            let (off, aff) = l.hit_line(target as usize, goal, None);
            return (DocPos::new(p.src, Pos::new(p.pos.para, off)), aff);
        }
        let next = if dir < 0 { self.para_before(p.src, p.pos.para) } else { self.para_after(p.src, p.pos.para) };
        let Some((s, i)) = next else {
            let edge = if dir < 0 { 0 } else { self.para_len(p.src, p.pos.para, cx) };
            return (DocPos::new(p.src, Pos::new(p.pos.para, edge)), Affinity::Downstream);
        };
        let Some(nl) = self.layout_of(s, i, cx) else { return (p, self.aff) };
        let line = if dir < 0 { nl.line_count() - 1 } else { 0 };
        let (off, aff) = nl.hit_line(line, goal, None);
        (DocPos::new(s, Pos::new(i, off)), aff)
    }

    fn line_edge(&mut self, p: DocPos, end: bool, cx: &mut Context<Self>) -> (DocPos, Affinity) {
        let Some(l) = self.layout_of(p.src, p.pos.para, cx) else { return (p, self.aff) };
        let c = l.caret(p.pos.off, self.aff);
        let r = l.line_range(c.line);
        let at = |off| DocPos::new(p.src, Pos::new(p.pos.para, off));
        if end {
            let last = c.line + 1 >= l.line_count();
            (at(r.end), if last { Affinity::Downstream } else { Affinity::Upstream })
        } else {
            (at(r.start), Affinity::Downstream)
        }
    }

    /// The paragraph at a block offset; a heading counts as the start of its document.
    fn para_at_block(&self, block: f32) -> (usize, usize) {
        match self.rows.locate(self.rows.at(block)) {
            RowRef::Heading(src) => (src, 0),
            RowRef::Para(src, i) => (src, i),
        }
    }

    fn page_move(&mut self, p: DocPos, dir: f32, cx: &mut Context<Self>) -> (DocPos, Affinity) {
        let Some(g) = self.geom.clone() else { return (p, self.aff) };
        let Some(l) = self.layout_of(p.src, p.pos.para, cx) else { return (p, self.aff) };
        let c = l.caret(p.pos.off, self.aff);
        let page = dir * (g.viewport - g.style.pitch * 2.0);
        let start = self.rows.start(self.rows.para_row(p.src, p.pos.para));
        let block =
            (start + c.line as f32 * g.style.pitch + g.style.pitch / 2.0 + page).clamp(0.0, self.rows.total() - 1.0);
        self.scroll = (self.scroll + page).max(self.min_scroll(cx));
        let goal = *self.goal.get_or_insert(c.inline);
        let (s, i) = self.para_at_block(block);
        let Some(pl) = self.layout_of(s, i, cx) else { return (p, self.aff) };
        let (off, aff) = pl.hit(goal, block - self.rows.start(self.rows.para_row(s, i)));
        (DocPos::new(s, Pos::new(i, off)), aff)
    }

    /// The position under a screen point; a heading gives the start of its document.
    pub(super) fn hit(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<(DocPos, Affinity)> {
        let g = self.geom.clone()?;
        self.sync(cx);
        let (inline, block) = g.unmap(pos, self.scroll);
        let row = self.rows.at(block);
        match self.rows.locate(row) {
            RowRef::Heading(src) => Some((DocPos::new(src, Pos::default()), Affinity::Downstream)),
            RowRef::Para(src, i) => {
                let l = self.layout_of(src, i, cx)?;
                let (off, aff) = l.hit(inline, block - self.rows.start(row));
                Some((DocPos::new(src, Pos::new(i, off.min(self.para_len(src, i, cx)))), aff))
            }
        }
    }

    /// The document whose heading is under a screen point (CV-8).
    pub(super) fn heading_at(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<usize> {
        let g = self.geom.clone()?;
        self.sync(cx);
        let (_, block) = g.unmap(pos, self.scroll);
        match self.rows.locate(self.rows.at(block)) {
            RowRef::Heading(src) => Some(src),
            RowRef::Para(..) => None,
        }
    }

    /// The ruby span under a screen point: (source, paragraph, span index).
    pub(super) fn ruby_at_point(
        &mut self,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<(usize, usize, usize)> {
        let g = self.geom.clone()?;
        let (inline, block) = g.unmap(pos, self.scroll);
        let row = self.rows.at(block);
        let RowRef::Para(src, i) = self.rows.locate(row) else { return None };
        let l = self.layout_of(src, i, cx)?;
        l.ruby_at(inline, block - self.rows.start(row)).map(|s| (src, i, s))
    }

    /// Where to put a popover: below the selection in horizontal writing, left of it in vertical (RB-1).
    pub(super) fn anchor_for(&mut self, p: DocPos, cx: &mut Context<Self>) -> Point<Pixels> {
        let Some(g) = self.geom.clone() else { return point(px(0.0), px(0.0)) };
        let Some(l) = self.layout_of(p.src, p.pos.para, cx) else { return point(px(0.0), px(0.0)) };
        let c = l.caret(p.pos.off, Affinity::Upstream);
        let pb = self.rows.start(self.rows.para_row(p.src, p.pos.para));
        match self.mode {
            WritingMode::Horizontal => g.point(c.inline, pb + c.block1 + 6.0, self.scroll),
            WritingMode::Vertical => g.point(c.inline, pb + c.block1 + 6.0, self.scroll) - point(px(260.0), px(0.0)),
        }
    }

    // ------------------------------------------------------------ movement actions

    fn mv(
        &mut self,
        extend: bool,
        f: impl FnOnce(&mut Self, DocPos, &mut Context<Self>) -> (DocPos, Affinity),
        keep_goal: bool,
        cx: &mut Context<Self>,
    ) {
        if self.composing.is_some() {
            return;
        }
        self.sync(cx);
        if !keep_goal {
            self.goal = None;
        }
        let head = self.sel.head;
        let (p, aff) = f(self, head, cx);
        let sel = if extend { ViewSelection::new(self.sel.anchor, p) } else { ViewSelection::caret(p) };
        self.change_selection(sel, aff, cx);
    }

    fn mv_char(&mut self, extend: bool, forward: bool, cx: &mut Context<Self>) {
        if !extend && !self.sel.is_empty() {
            let p = if forward { self.sel.end() } else { self.sel.start() };
            self.goal = None;
            self.change_selection(ViewSelection::caret(p), Affinity::Downstream, cx);
            return;
        }
        self.mv(
            extend,
            |v, p, cx| (if forward { v.next_char(p, cx) } else { v.prev_char(p, cx) }, Affinity::Downstream),
            false,
            cx,
        );
    }

    fn para_step(&self, p: DocPos, forward: bool, cx: &App) -> DocPos {
        if forward {
            match self.para_after(p.src, p.pos.para) {
                Some((s, i)) => DocPos::new(s, Pos::new(i, 0)),
                None => DocPos::new(p.src, Pos::new(p.pos.para, self.para_len(p.src, p.pos.para, cx))),
            }
        } else if p.pos.off > 0 {
            DocPos::new(p.src, Pos::new(p.pos.para, 0))
        } else if let Some((s, i)) = self.para_before(p.src, p.pos.para) {
            DocPos::new(s, Pos::new(i, 0))
        } else {
            p
        }
    }

    pub(super) fn prev_char_a(&mut self, _: &PrevChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(false, false, cx);
    }
    pub(super) fn next_char_a(&mut self, _: &NextChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(false, true, cx);
    }
    pub(super) fn sel_prev_char(&mut self, _: &SelectPrevChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(true, false, cx);
    }
    pub(super) fn sel_next_char(&mut self, _: &SelectNextChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(true, true, cx);
    }
    pub(super) fn prev_line(&mut self, _: &PrevLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_move(p, -1, cx), true, cx);
    }
    pub(super) fn next_line(&mut self, _: &NextLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_move(p, 1, cx), true, cx);
    }
    pub(super) fn sel_prev_line(&mut self, _: &SelectPrevLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_move(p, -1, cx), true, cx);
    }
    pub(super) fn sel_next_line(&mut self, _: &SelectNextLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_move(p, 1, cx), true, cx);
    }
    pub(super) fn prev_word_a(&mut self, _: &PrevWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.prev_word(p, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn next_word_a(&mut self, _: &NextWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.next_word(p, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn sel_prev_word(&mut self, _: &SelectPrevWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.prev_word(p, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn sel_next_word(&mut self, _: &SelectNextWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.next_word(p, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn prev_para(&mut self, _: &PrevPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.para_step(p, false, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn next_para(&mut self, _: &NextPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.para_step(p, true, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn sel_prev_para(&mut self, _: &SelectPrevPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.para_step(p, false, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn sel_next_para(&mut self, _: &SelectNextPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.para_step(p, true, cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn line_start(&mut self, _: &LineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_edge(p, false, cx), false, cx);
    }
    pub(super) fn line_end(&mut self, _: &LineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_edge(p, true, cx), false, cx);
    }
    pub(super) fn sel_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_edge(p, false, cx), false, cx);
    }
    pub(super) fn sel_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_edge(p, true, cx), false, cx);
    }
    pub(super) fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |_, _, _| (DocPos::default(), Affinity::Downstream), false, cx);
    }
    pub(super) fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, _, cx| (v.view_end(cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn sel_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |_, _, _| (DocPos::default(), Affinity::Downstream), false, cx);
    }
    pub(super) fn sel_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, _, cx| (v.view_end(cx), Affinity::Downstream), false, cx);
    }
    pub(super) fn page_back(&mut self, _: &PageBack, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.page_move(p, -1.0, cx), true, cx);
    }
    pub(super) fn page_forward(&mut self, _: &PageForward, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.page_move(p, 1.0, cx), true, cx);
    }
    pub(super) fn sel_page_back(&mut self, _: &SelectPageBack, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.page_move(p, -1.0, cx), true, cx);
    }
    pub(super) fn sel_page_forward(&mut self, _: &SelectPageForward, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.page_move(p, 1.0, cx), true, cx);
    }
    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let end = self.view_end(cx);
        self.change_selection(ViewSelection::new(DocPos::default(), end), Affinity::Downstream, cx);
    }
}
