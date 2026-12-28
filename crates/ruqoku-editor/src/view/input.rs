use std::ops::Range;
use std::time::Instant;

use gpui_kit::{App, Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point, px};

use ruqoku_core::doc::Pos;
use ruqoku_core::history::Selection;
use ruqoku_core::project::WritingMode;
use ruqoku_core::text;
use ruqoku_text::Affinity;

use super::{By, Composing, DocPos, EditorView, ViewSelection};
use crate::ime::{Composition, Target, Utf16Map};

impl EditorView {
    fn ime_src(&self) -> usize {
        self.composing.as_ref().map_or(self.sel.head.src, |c| c.src)
    }

    fn with_utf16<R>(&self, cx: &App, f: impl FnOnce(Utf16Map<'_>) -> R) -> R {
        let m = self.source(self.ime_src()).read(cx);
        let comp = self.composing.as_ref().map(|c| &c.comp);
        m.with_utf16_index(|index| f(Utf16Map::from_index(m.doc(), index, comp)))
    }

    fn selection_at(&self, range: Range<usize>, cx: &App) -> ViewSelection {
        let src = self.ime_src();
        let local = self.with_utf16(cx, |m| Selection::new(m.u16_to_pos(range.start), m.u16_to_pos(range.end)));
        ViewSelection::local(src, local)
    }

    pub fn commit_composition(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.composing.take() {
            self.sel = Self::comp_target(&c);
            self.insert_text(&c.comp.text, true, cx);
        }
    }

    fn comp_target(c: &Composing) -> ViewSelection {
        let p = |off| DocPos::new(c.src, Pos::new(c.comp.para, off));
        c.replaces.unwrap_or(ViewSelection::new(p(c.comp.range.start), p(c.comp.range.end)))
    }

    fn rect_for_pos(&mut self, src: usize, p: Pos, layout_off: usize, cx: &App) -> Option<Bounds<Pixels>> {
        let g = self.geom.clone()?;
        let l = self.layout_of(src, p.para, cx)?;
        let c = l.caret(layout_off, Affinity::Downstream);
        let pb = self.rows.start(self.rows.para_row(src, p.para));
        Some(g.rect(c.inline, c.inline + g.style.size, pb + c.block0, pb + c.block1, self.scroll))
    }

    /// Where the input method's panel goes in vertical writing. Platforms
    /// open it below the rectangle they are given, or above it when the
    /// screen has no room below. Below a single character it would cover the
    /// marked text running down the column, so this is the whole marked text
    /// with the caret's box after it, and the panel clears both.
    fn vertical_composition_bounds(&mut self, src: usize, c: &Composition, cx: &App) -> Option<Bounds<Pixels>> {
        let (a, b) = (c.range.start, c.range.start + c.text.len());
        let end = self.rect_for_pos(src, Pos::new(c.para, a), b, cx)?;
        // GPUI on Windows keeps only the point halfway down the rectangle's
        // left edge, and the panel opens there: that point must be past the
        // marked text, not in the middle of it.
        if cfg!(target_os = "windows") {
            return Some(end);
        }
        let g = self.geom.clone()?;
        let l = self.layout_of(src, c.para, cx)?;
        let pb = self.rows.start(self.rows.para_row(src, c.para));
        Some(l.range_rects(a..b).into_iter().fold(end, |r, (line, i0, i1)| {
            let (b0, b1) = l.line_em(line);
            r.union(&g.rect(i0, i1, pb + b0, pb + b1, self.scroll))
        }))
    }

    /// Whether the caret or the composition moved on screen since the last
    /// frame, so the platform must place the input method's panel again.
    /// Windows places it only when told, or else leaves it where the
    /// composition began; macOS asks the editor for its place again.
    pub(super) fn ime_anchor_moved(&mut self, origin: Point<Pixels>, scale: f32, focused: bool, cx: &App) -> bool {
        if !focused {
            self.ime_anchor = None;
            return false;
        }
        let h = self.sel.head;
        let caret = self.rect_for_pos(h.src, h.pos, self.layout_offset(h.src, h.pos), cx);
        // Crossing displays can change device coordinates without moving
        // the caret by a single logical pixel.
        let anchor = (scale, origin, caret, self.composing.as_ref().map(|c| c.comp.clone()));
        self.ime_anchor.replace(anchor.clone()) != Some(anchor)
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let (r, text) = self.with_utf16(cx, |m| {
            let r = range.start.min(m.len())..range.end.min(m.len());
            let text = m.text(r.clone());
            (r, text)
        });
        *adjusted = Some(r);
        Some(text)
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let src = self.ime_src();
        if let Some(s) =
            self.composing.as_ref().map(|c| c.comp.selected.clone().unwrap_or(c.comp.text.len()..c.comp.text.len()))
        {
            let range = self.with_utf16(cx, |m| m.marked_to_u16(s.start)..m.marked_to_u16(s.end));
            return Some(UTF16Selection { range, reversed: false });
        }
        let r = self.range_in(src, cx);
        let reversed = self.sel.head < self.sel.anchor;
        if r.start.para == 0 && r.end.para == 0 {
            let p0 = &self.doc(src, cx).para(0).text;
            let range = text::byte_to_utf16(p0, r.start.off)..text::byte_to_utf16(p0, r.end.off);
            return Some(UTF16Selection { range, reversed });
        }
        let range = self.with_utf16(cx, |m| m.pos_to_u16(r.start)..m.pos_to_u16(r.end));
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let c = self.composing.as_ref()?;
        Some(self.with_utf16(cx, |m| m.marked_to_u16(0)..m.marked_to_u16(c.comp.text.len())))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(cx);
        window.notify_text_input_changed(&self.focus);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(c) = self.composing.take() {
            self.sel = Self::comp_target(&c);
            self.insert_text(text, true, cx);
        } else {
            if self.refuses_selection(self.sel, cx) {
                return;
            }
            if let Some(r) = range {
                self.sel = self.selection_at(r, cx);
            }
            self.insert_text(text, false, cx);
        }
        window.notify_text_input_changed(&self.focus);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if new_text.is_empty() {
            if let Some(sel) = self.composing.take().and_then(|c| c.replaces) {
                self.sel = sel;
            }
            cx.notify();
            window.notify_text_input_changed(&self.focus);
            return;
        }
        let selection = self.composing.as_ref().and_then(|c| c.replaces).unwrap_or(self.sel);
        if self.refuses_selection(selection, cx) {
            self.composing = None;
            self.sel = selection;
            return;
        }
        let (src, para, prange, through, replaces) = match &self.composing {
            Some(c) => (c.src, c.comp.para, c.comp.range.clone(), c.comp.through, c.replaces),
            None => {
                let sel = range.map_or(self.sel, |r| self.selection_at(r, cx));
                let (a, b) = (sel.start(), sel.end());
                let end = if b.src == a.src { b.pos } else { self.doc(a.src, cx).end() };
                let through = (a.pos.para != end.para).then_some(end);
                let to = if through.is_some() { self.doc(a.src, cx).para(a.pos.para).len() } else { end.off };
                let spans = a.src != b.src || through.is_some();
                if spans {
                    self.sel = ViewSelection::caret(a);
                }
                (a.src, a.pos.para, a.pos.off..to, through, spans.then_some(sel))
            }
        };
        let selected = new_selected.map(|r| {
            let a = text::utf16_to_byte(new_text, r.start);
            let b = text::utf16_to_byte(new_text, r.end);
            a.min(b)..a.max(b)
        });
        let comp = Composition { para, range: prange, through, text: new_text.to_string(), selected };
        self.composing = Some(Composing { src, comp, replaces });
        self.last_input = Instant::now();
        self.blink_on = true;
        self.autoscroll = Some(By::Writer);
        cx.notify();
        window.notify_text_input_changed(&self.focus);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let src = self.ime_src();
        let comp = self.composing.as_ref().map(|c| c.comp.clone());
        if let Some(c) = &comp
            && self.geom.as_ref()?.mode == WritingMode::Vertical
        {
            return self.vertical_composition_bounds(src, c, cx);
        }
        let (start, end) = match (&comp, comp.as_ref().and_then(|c| c.selected.clone())) {
            (Some(c), Some(s)) if s.end > s.start => (Target::Marked(s.start), Target::Marked(s.end.min(c.text.len()))),
            (None, _) => {
                let p0 = &self.doc(src, cx).para(0).text;
                let p0_len = text::utf16_len(p0);
                if range.start <= p0_len && range.end <= p0_len {
                    (
                        Target::Doc(Pos::new(0, text::utf16_to_byte(p0, range.start))),
                        Target::Doc(Pos::new(0, text::utf16_to_byte(p0, range.end))),
                    )
                } else {
                    self.with_utf16(cx, |m| (m.u16_to_target(range.start), m.u16_to_target(range.end)))
                }
            }
            _ => self.with_utf16(cx, |m| (m.u16_to_target(range.start), m.u16_to_target(range.end))),
        };
        let to_layout = |t: Target, this: &Self| -> (Pos, usize) {
            match (t, &comp) {
                (Target::Doc(p), Some(c)) if this.hidden(src, p.para) => {
                    let skip = c.through.map_or(0, |e| p.off.saturating_sub(e.off));
                    (Pos::new(c.para, c.range.start), c.range.start + c.text.len() + skip)
                }
                (Target::Doc(p), _) => (p, this.layout_offset(src, p)),
                (Target::Marked(b), Some(c)) => (Pos::new(c.para, c.range.start), c.range.start + b),
                (Target::Marked(_), None) => (Pos::default(), 0),
            }
        };
        let (pa, la) = to_layout(start, self);
        let (pb, lb) = to_layout(end, self);
        let a = self.rect_for_pos(src, pa, la, cx)?;
        if pb.para == pa.para
            && let Some(b) = self.rect_for_pos(src, pb, lb, cx)
        {
            let g = self.geom.as_ref()?;
            let same_line = match g.mode {
                WritingMode::Horizontal => (a.top() - b.top()).abs() < px(1.0),
                WritingMode::Vertical => (a.left() - b.left()).abs() < px(1.0),
            };
            if same_line {
                return Some(match g.mode {
                    WritingMode::Horizontal => {
                        Bounds::from_corners(a.origin, point(b.left().max(a.right()), a.bottom()))
                    }
                    WritingMode::Vertical => Bounds::from_corners(a.origin, point(a.right(), b.top().max(a.bottom()))),
                });
            }
        }
        Some(a)
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let (pos, _) = self.hit(p, cx)?;
        if pos.src != self.ime_src() {
            return None;
        }
        Some(self.with_utf16(cx, |m| m.pos_to_u16(pos.pos)))
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        Some(self.with_utf16(cx, |m| m.len()))
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        if self.composing.is_some() {
            return;
        }
        let sel = self.selection_at(range, cx);
        self.change_selection(sel, Affinity::Downstream, cx);
    }

    fn accepts_text_input(&self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        (self.sel.start().src..=self.sel.end().src).all(|src| !self.read_only(src, cx))
    }
}
