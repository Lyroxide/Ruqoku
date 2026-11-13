//! The platform input handler (IM-1, AR-15, AR-16). The input method works in
//! one document — the composition's, or the one holding the caret — and sees
//! it as UTF-16 text with the marked text in place (IM-8, IM-9).

use std::ops::Range;
use std::time::Instant;

use gpui_kit::{App, Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point, px};

use ruqoku_core::doc::Pos;
use ruqoku_core::history::Selection;
use ruqoku_core::project::WritingMode;
use ruqoku_core::text;
use ruqoku_text::Affinity;

use super::{Composing, DocPos, EditorView, ViewSelection};
use crate::ime::{self, Composition, Target, Utf16Map};

impl EditorView {
    /// The document the input method works in.
    fn ime_src(&self) -> usize {
        self.composing.as_ref().map_or(self.sel.head.src, |c| c.src)
    }

    /// The cached UTF-16 paragraph lengths, when they are current for `src`.
    fn fresh_lens16(&self, src: usize, cx: &App) -> Option<&[usize]> {
        let m = self.model(src).read(cx);
        match &self.lens16 {
            Some((s, v, l)) if *s == src && *v == m.buffer().version() && l.len() == m.doc().len() => Some(l),
            _ => None,
        }
    }

    fn ensure_lens16(&mut self, src: usize, cx: &App) {
        if self.fresh_lens16(src, cx).is_none() {
            let m = self.model(src).read(cx);
            self.lens16 = Some((src, m.buffer().version(), ime::paragraph_lengths(m.doc())));
        }
    }

    /// The UTF-16 view of a document; `ensure_lens16` first.
    fn utf16<'a>(&'a self, src: usize, composed: bool, cx: &'a App) -> Utf16Map<'a> {
        let lens = &self.lens16.as_ref().expect("lengths").2;
        let comp = self.composing.as_ref().filter(|c| composed && c.src == src).map(|c| &c.comp);
        Utf16Map::new(self.doc(src, cx), lens, comp)
    }

    /// Commits any composition (AS-8: before a flush on quit).
    pub fn commit_composition(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.composing.take() {
            self.sel = Self::comp_target(&c);
            self.insert_text(&c.comp.text, true, cx);
        }
    }

    /// The text a committed composition replaces.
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
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let src = self.ime_src();
        self.ensure_lens16(src, cx);
        let m = self.utf16(src, true, cx);
        let r = range.start.min(m.len())..range.end.min(m.len());
        *adjusted = Some(r.clone());
        Some(m.text(r))
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let src = self.ime_src();
        self.ensure_lens16(src, cx);
        let m = self.utf16(src, true, cx);
        if let Some(c) = &self.composing {
            let s = c.comp.selected.clone().unwrap_or(c.comp.text.len()..c.comp.text.len());
            return Some(UTF16Selection { range: m.marked_to_u16(s.start)..m.marked_to_u16(s.end), reversed: false });
        }
        // A selection crossing documents is seen in part, within this one.
        let r = self.range_in(src, cx);
        Some(UTF16Selection {
            range: m.pos_to_u16(r.start)..m.pos_to_u16(r.end),
            reversed: self.sel.head < self.sel.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let c = self.composing.as_ref()?;
        let doc = self.doc(c.src, cx);
        // This query cannot fill the cache, so it counts afresh only when the cache is stale.
        let counted;
        let lens = match self.fresh_lens16(c.src, cx) {
            Some(l) => l,
            None => {
                counted = ime::paragraph_lengths(doc);
                &counted
            }
        };
        let m = Utf16Map::new(doc, lens, Some(&c.comp));
        Some(m.marked_to_u16(0)..m.marked_to_u16(c.comp.text.len()))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The marked text becomes final.
        self.commit_composition(window, cx);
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
            // IM-4: committing is an insertion like any other.
            self.sel = Self::comp_target(&c);
            self.insert_text(text, true, cx);
        } else {
            if let Some(r) = range {
                let src = self.ime_src();
                self.ensure_lens16(src, cx);
                let m = self.utf16(src, false, cx);
                let sel = Selection::new(m.u16_to_pos(r.start), m.u16_to_pos(r.end));
                self.sel = ViewSelection::local(src, sel);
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
        if self.read_only(self.ime_src(), cx) {
            return;
        }
        if new_text.is_empty() {
            // Cancelled: offsets return to the document's (IM-8).
            if let Some(sel) = self.composing.take().and_then(|c| c.replaces) {
                self.sel = sel;
            }
            cx.notify();
            window.notify_text_input_changed(&self.focus);
            return;
        }
        let (src, para, prange, through, replaces) = match &self.composing {
            Some(c) => (c.src, c.comp.para, c.comp.range.clone(), c.comp.through, c.replaces),
            None => {
                let mut sel = self.sel;
                if let Some(r) = range {
                    let src = self.ime_src();
                    self.ensure_lens16(src, cx);
                    let m = self.utf16(src, false, cx);
                    sel = ViewSelection::local(src, Selection::new(m.u16_to_pos(r.start), m.u16_to_pos(r.end)));
                }
                let (a, b) = (sel.start(), sel.end());
                // A selection crossing documents is replaced in part in the first (CV-4).
                let end = if b.src == a.src { b.pos } else { self.doc(a.src, cx).end() };
                if a.src != b.src || a.pos.para != end.para {
                    // The composition stands in for the selection's part of
                    // the first paragraph, and the commit replaces the whole
                    // selection. The caret, and scrolling, follow the
                    // composition meanwhile.
                    self.sel = ViewSelection::caret(a);
                    let len = self.doc(a.src, cx).para(a.pos.para).len();
                    if end.para == a.pos.para {
                        (a.src, a.pos.para, a.pos.off..end.off, None, Some(sel))
                    } else {
                        (a.src, a.pos.para, a.pos.off..len, Some(end), Some(sel))
                    }
                } else {
                    (a.src, a.pos.para, a.pos.off..b.pos.off, None, None)
                }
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
        self.autoscroll = true;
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
        self.ensure_lens16(src, cx);
        let comp = self.composing.as_ref().filter(|c| c.src == src).map(|c| c.comp.clone());
        // IM-3: the active clause when known, otherwise the given range.
        let (start, end) = match (&comp, comp.as_ref().and_then(|c| c.selected.clone())) {
            (Some(c), Some(s)) if s.end > s.start => (Target::Marked(s.start), Target::Marked(s.end.min(c.text.len()))),
            _ => {
                let m = self.utf16(src, true, cx);
                (m.u16_to_target(range.start), m.u16_to_target(range.end))
            }
        };
        let to_layout = |t: Target, this: &Self| -> (Pos, usize) {
            match (t, &comp) {
                // The rest of a spanning composition's last paragraph is laid
                // out after the marked text.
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
            // Same line: the union; otherwise the first cell.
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
        let src = self.ime_src();
        // Only points in the input method's document have an index.
        if pos.src != src {
            return None;
        }
        self.ensure_lens16(src, cx);
        Some(self.utf16(src, true, cx).pos_to_u16(pos.pos))
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let src = self.ime_src();
        self.ensure_lens16(src, cx);
        Some(self.utf16(src, true, cx).len())
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        if self.composing.is_some() {
            return;
        }
        let src = self.ime_src();
        self.ensure_lens16(src, cx);
        let m = self.utf16(src, false, cx);
        let sel = ViewSelection::local(src, Selection::new(m.u16_to_pos(range.start), m.u16_to_pos(range.end)));
        self.change_selection(sel, Affinity::Downstream, cx);
    }

    fn accepts_text_input(&self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        !self.read_only(self.ime_src(), cx)
    }
}
