//! Style, the layout of rows, and building a frame (§20.3, AR-5 to AR-7).

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Bounds, Context, FontId, Hsla, Pixels, Window, point, px, rgb};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::BoundaryStyle;
use ruqoku_core::warnings;
use ruqoku_text::layout::ParagraphLayout;
use ruqoku_text::{Engine, FaceId, Style};

use super::element::{Frame, GlyphCtx, emit_glyphs};
use super::geom::Geom;
use super::rows::{Estimate, RowRef};
use super::{DocPos, EditorView};
use crate::config::{self, EditorConfig};

impl EditorView {
    fn compute_style(&self, cfg: &EditorConfig, bounds: Bounds<Pixels>) -> (Style, f32) {
        let s = cfg.settings();
        let ap = s.appearance(self.mode);
        let size = (ap.size * self.zoom).round().max(4.0);
        let chain = cfg.engine().fonts.chain(&ap.font, self.mode, 400);
        let margin = (size * 2.0).max(24.0);
        let avail = match self.mode {
            WritingMode::Horizontal => bounds.size.width.as_f32() - 2.0 * margin,
            WritingMode::Vertical => bounds.size.height.as_f32() - 2.0 * margin,
        };
        let cell = size * (1.0 + ap.letter_spacing);
        let n = ap.line_length.clamp(10, 80) as f32;
        let chars = if ap.fit { (avail / cell).floor().clamp(1.0, n) } else { n };
        let style = Style {
            mode: self.mode,
            chain,
            size,
            pitch: (size * ap.line_spacing).round(),
            letter_spacing: ap.letter_spacing,
            line_length: chars * cell,
            strictness: s.strictness,
            hanging: s.hanging,
            tcy: s.tcy,
            standard_mark: s.standard_mark(self.mode),
        };
        (style, margin)
    }

    /// Titles in heading rows: larger, on a wider pitch (ED-38).
    fn title_style(style: &Style) -> Style {
        let mut ts = style.clone();
        ts.size = (style.size * 1.3).round();
        ts.pitch = (ts.size * 1.6).round();
        ts
    }

    fn estimate(g: &Geom) -> Estimate {
        let per_line = (g.style.line_length / g.style.size.max(1.0)).max(1.0);
        let title = if g.show_title { g.title_style.pitch + g.style.pitch } else { 0.0 };
        Estimate { per_line, pitch: g.style.pitch, heading: g.band + title, bare_heading: g.band }
    }

    /// Lays out a row that has no layout yet, records the extent it is shown
    /// with, and returns the layout shown: the composed paragraph for the
    /// composition's row (AR-16), none for a hidden row or a heading without
    /// a title.
    pub(super) fn layout_row(
        &mut self,
        row: usize,
        g: &Geom,
        engine: &Engine,
        cx: &App,
    ) -> Option<Arc<ParagraphLayout>> {
        match self.rows.locate(row) {
            RowRef::Heading(_) => {
                let title = self.rows.row(row).para.clone();
                if !g.show_title || title.text.trim().is_empty() {
                    self.set_row_extent(row, g.band);
                    return None;
                }
                let l = self.cached_layout(row, || engine.layout(&title, &g.title_style));
                self.set_row_extent(row, g.band + l.extent() + g.style.pitch);
                Some(l)
            }
            RowRef::Para(src, para) => {
                if let Some(c) = self.composing.as_ref().filter(|c| c.src == src) {
                    if c.comp.hides(para) {
                        self.set_row_extent(row, 0.0);
                        return None;
                    }
                    if c.comp.para == para {
                        let l = self.composed_layout(row, g, engine, cx);
                        self.set_row_extent(row, l.extent());
                        return Some(l);
                    }
                }
                let p = self.rows.row(row).para.clone();
                let l = self.cached_layout(row, || engine.layout(&p, &g.style));
                self.set_row_extent(row, l.extent());
                Some(l)
            }
        }
    }

    fn cached_layout(&mut self, row: usize, f: impl FnOnce() -> ParagraphLayout) -> Arc<ParagraphLayout> {
        if let Some(l) = &self.rows.row(row).layout {
            return l.clone();
        }
        let l = Arc::new(f());
        self.rows.set_layout(row, l.clone());
        l
    }

    /// The layout of the composing paragraph with the marked text in place.
    fn composed_layout(&mut self, row: usize, g: &Geom, engine: &Engine, cx: &App) -> Arc<ParagraphLayout> {
        let c = self.composing.as_ref().expect("composing");
        let ptr = Arc::as_ptr(&self.rows.row(row).para) as usize;
        if let Some((cc, p, l)) = &self.comp_layout
            && *cc == c.comp
            && *p == ptr
        {
            return l.clone();
        }
        let (cp, _) = c.comp.composed_paragraph(self.doc(c.src, cx));
        let l = Arc::new(engine.layout(&cp, &g.style));
        self.comp_layout = Some((c.comp.clone(), ptr, l.clone()));
        l
    }

    /// The layout shown for a paragraph, with the last frame's style.
    pub(super) fn layout_of(&mut self, src: usize, para: usize, cx: &App) -> Option<Arc<ParagraphLayout>> {
        let g = self.geom.clone()?;
        self.sync(cx);
        if src >= self.sources.len() || para >= self.rows.paras(src) {
            return None;
        }
        let engine = cx.global::<EditorConfig>().engine().clone();
        self.layout_row(self.rows.para_row(src, para), &g, &engine, cx)
    }

    /// Whether a paragraph is hidden by a composition spanning paragraphs.
    pub(super) fn hidden(&self, src: usize, para: usize) -> bool {
        self.composing.as_ref().is_some_and(|c| c.src == src && c.comp.hides(para))
    }

    /// The offset in a paragraph's shown layout for a document position (composition aware).
    pub(super) fn layout_offset(&self, src: usize, p: Pos) -> usize {
        match &self.composing {
            Some(c) if c.src == src && c.comp.para == p.para => {
                let c = &c.comp;
                if p.off <= c.range.start {
                    p.off
                } else if p.off >= c.range.end {
                    p.off - (c.range.end - c.range.start) + c.text.len()
                } else {
                    c.range.start
                }
            }
            _ => p.off,
        }
    }

    /// The rows a composition changes on screen: its paragraph and the ones it hides.
    fn wanted_comp_rows(&self) -> Vec<usize> {
        let Some(c) = &self.composing else { return Vec::new() };
        let last = c.comp.through.map_or(c.comp.para, |t| t.para);
        (c.comp.para..=last).filter(|&p| p < self.rows.paras(c.src)).map(|p| self.rows.para_row(c.src, p)).collect()
    }

    /// Gives rows the composition no longer changes their own extents back.
    pub(super) fn restore_comp_rows(&mut self) {
        for row in std::mem::take(&mut self.comp_rows) {
            if row < self.rows.len() && matches!(self.rows.locate(row), RowRef::Para(..)) {
                let v = self.rows.natural_extent(row);
                self.set_row_extent(row, v);
            }
        }
    }

    fn apply_comp_rows(&mut self, g: &Geom, engine: &Engine, cx: &App) {
        let want = self.wanted_comp_rows();
        if want != self.comp_rows {
            self.restore_comp_rows();
        }
        for &row in &want {
            self.layout_row(row, g, engine, cx);
        }
        self.comp_rows = want;
    }

    /// Rows in the viewport, plus a margin of half a viewport before and a viewport after (AR-7).
    fn visible_rows(&self, viewport: f32) -> Range<usize> {
        let a = self.rows.at(self.scroll - viewport * 0.5);
        let b = self.rows.at(self.scroll + viewport * 1.5);
        a..(b + 1).min(self.rows.len())
    }

    /// The scroll offset that puts the glyphs of the line ending at block
    /// offset `line_end` at the centre of the viewport (ED-21). A line's
    /// glyphs fill the last em of its pitch.
    fn centred(g: &Geom, line_end: f32) -> f32 {
        line_end - g.style.size / 2.0 + g.margin * 0.5 - g.viewport / 2.0
    }

    /// How far the view scrolls: from the top to two margins past the end.
    /// With typewriter scrolling (ED-21), far enough either way for the
    /// first and the last line to reach the centre.
    fn scroll_limits(&self, g: &Geom, typewriter: bool) -> (f32, f32) {
        let total = self.rows.total();
        let end = (total + 2.0 * g.margin - g.viewport).max(0.0);
        if !typewriter {
            return (0.0, end);
        }
        (Self::centred(g, g.style.pitch).min(0.0), end.max(Self::centred(g, total)))
    }

    /// The least scroll offset, with the last frame's geometry.
    pub(super) fn min_scroll(&self, cx: &App) -> f32 {
        let typewriter = cx.global::<EditorConfig>().settings().typewriter_scrolling;
        self.geom.as_ref().map_or(0.0, |g| self.scroll_limits(g, typewriter).0)
    }

    /// Scrolls so the caret has two lines of margin (ED-20), or, with
    /// typewriter scrolling, so its line is at the centre (ED-21). Not while
    /// the pointer selects: the text would move from under it.
    fn scroll_to_caret(&mut self, caret_row: usize, line: usize, g: &Geom, typewriter: bool) {
        let pitch = g.style.pitch;
        let cb0 = self.rows.start(caret_row) + line as f32 * pitch;
        if typewriter && self.selecting.is_none() {
            self.scroll = Self::centred(g, cb0 + pitch);
            return;
        }
        let cb1 = cb0 + pitch;
        let m2 = (pitch * 2.0).min(g.viewport / 3.0);
        // On a document's first line, its heading comes into view with it.
        let h = self.sel.head;
        let top = if h.pos.para == 0 && line == 0 {
            (cb0 - m2).min(self.rows.start(self.rows.heading_row(h.src)))
        } else {
            cb0 - m2
        };
        if top < self.scroll {
            self.scroll = top;
        } else if cb1 + m2 > self.scroll + g.viewport - g.margin {
            self.scroll = cb1 + m2 - g.viewport + g.margin;
        }
    }

    pub(super) fn prepare_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let cfg = cx.global::<EditorConfig>();
        let engine = cfg.engine().clone();
        let (style, margin) = self.compute_style(cfg, bounds);
        let settings = cfg.settings();
        let palette = if cfg.dark() { settings.palette_dark } else { settings.palette_light };
        let caret_width = settings.caret_width;
        let (highlight_line, typewriter) = (settings.highlight_current_line, settings.typewriter_scrolling);
        let (bg, ink, secondary) = palette.colors();
        let accent = settings.accent.rgb();
        let multi = self.sources.len() > 1;
        // CV-2: the boundaries between documents have settings of their own;
        // the Editor view's title above the text has its own (ED-38).
        let show_title = if multi { settings.continuous_titles } else { settings.show_title };
        let boundary_line = multi && settings.continuous_boundary == BoundaryStyle::Line;
        let (origin_inline, origin_block, viewport) = match self.mode {
            WritingMode::Horizontal => (
                bounds.left().as_f32() + (bounds.size.width.as_f32() - style.line_length) / 2.0,
                bounds.top().as_f32() + margin * 0.5,
                bounds.size.height.as_f32(),
            ),
            WritingMode::Vertical => {
                (bounds.top().as_f32() + margin, bounds.right().as_f32() - margin * 0.5, bounds.size.width.as_f32())
            }
        };
        let g = Rc::new(Geom {
            mode: self.mode,
            title_style: Self::title_style(&style),
            band: if multi { style.pitch } else { 0.0 },
            style,
            show_title,
            origin_inline,
            origin_block,
            viewport,
            margin,
        });
        let key = {
            let mut h = DefaultHasher::new();
            (g.style.key(), g.title_style.key(), g.show_title, g.band.to_bits()).hash(&mut h);
            h.finish()
        };
        if self.layout_key != key {
            self.layout_key = key;
            self.comp_rows.clear();
            // Reflow keeps the row at the top of the viewport in place (AR-6).
            let anchor = self.anchor_row().map(|a| (a, self.scroll - self.rows.start(a)));
            self.rows.invalidate(Self::estimate(&g));
            if let Some((a, off)) = anchor {
                self.scroll = self.rows.start(a) + off;
            }
            self.comp_layout = None;
            self.idle_row = 0;
        }
        config::register_pending_fonts(cx);
        self.sync(cx);
        self.geom = Some(Rc::clone(&g));
        self.apply_comp_rows(&g, &engine, cx);

        // The caret's paragraph is always laid out (ED-20).
        let h = self.sel.head;
        let caret_row = self.rows.para_row(h.src, h.pos.para);
        let caret_layout = self.layout_row(caret_row, &g, &engine, cx);
        // Idle work: lay out further rows within a small budget (AR-7).
        let t0 = Instant::now();
        let mut pending = false;
        while let Some(row) = self.rows.next_unlaid(self.idle_row) {
            if t0.elapsed() > Duration::from_millis(3) {
                pending = true;
                break;
            }
            self.layout_row(row, &g, &engine, cx);
            self.idle_row = row + 1;
        }
        if !pending {
            // Measured everything: rows far from the viewport let go of glyphs.
            let near = self.visible_rows(viewport);
            self.rows.evict_layouts(near.start.saturating_sub(50)..near.end + 50, caret_row);
        }
        let caret_off = match &self.composing {
            Some(c) if c.src == h.src && c.comp.para == h.pos.para => {
                let c = &c.comp;
                c.range.start + c.selected.as_ref().map(|s| s.end).unwrap_or(c.text.len()).min(c.text.len())
            }
            _ => self.layout_offset(h.src, h.pos),
        };
        let caret = caret_layout.as_ref().map(|l| l.caret(caret_off, self.aff));
        // Lay out the rows on screen, then scroll the caret into view; repeat
        // while either moves the other.
        for _ in 0..3 {
            let before = (self.scroll, self.rows.total());
            for row in self.visible_rows(viewport) {
                self.layout_row(row, &g, &engine, cx);
            }
            if self.autoscroll
                && let Some(c) = &caret
            {
                self.scroll_to_caret(caret_row, c.line, &g, typewriter);
            }
            let (min_scroll, max_scroll) = self.scroll_limits(&g, typewriter);
            self.scroll = self.scroll.clamp(min_scroll, max_scroll);
            if (self.scroll, self.rows.total()) == before {
                break;
            }
        }
        self.autoscroll = false;
        self.refresh_find(cx);
        let current_match = self.current_match(cx);

        // ---- build the frame
        let to_hsla = |c: u32| -> Hsla { rgb(c).into() };
        let (ink_c, secondary_c) = (to_hsla(ink), to_hsla(secondary));
        let mut f = Frame {
            bg: to_hsla(bg),
            ink: ink_c,
            secondary: secondary_c,
            selection: {
                let mut h: Hsla = rgb(accent).into();
                h.a = if palette.is_dark() { 0.35 } else { 0.22 };
                h
            },
            warning: if palette.is_dark() { rgb(0xE0A040).into() } else { rgb(0xC07020).into() },
            found: {
                let mut h: Hsla = rgb(if palette.is_dark() { 0xC9A227 } else { 0xF2C94C }).into();
                h.a = if palette.is_dark() { 0.35 } else { 0.5 };
                h
            },
            found_current: {
                let mut h: Hsla = rgb(if palette.is_dark() { 0xE0782F } else { 0xF2994A }).into();
                h.a = if palette.is_dark() { 0.55 } else { 0.6 };
                h
            },
            draws: Vec::new(),
            quads: Vec::new(),
            lines: Vec::new(),
            caret: None,
            vertical: self.mode == WritingMode::Vertical,
            pending_layout: pending,
        };
        let cull = Bounds::from_corners(
            point(bounds.left() - px(g.style.size * 2.0), bounds.top() - px(g.style.size * 2.0)),
            point(bounds.right() + px(g.style.size * 2.0), bounds.bottom() + px(g.style.size * 2.0)),
        );
        let fonts: HashMap<FaceId, FontId> = {
            let cfg = cx.global::<EditorConfig>();
            g.style
                .chain
                .iter()
                .chain(cfg.engine().fonts.faces().iter().map(|f| &f.id))
                .filter_map(|&id| cfg.fonts().font_id(id).map(|fid| (id, fid)))
                .collect()
        };
        let scroll = self.scroll;
        let ctx = GlyphCtx { geom: &g, cull, fonts: &fonts, scroll };
        let pitch = g.style.pitch;
        // Highlight current line (§5.13): a faint band behind the caret's line,
        // where the writer is typing: in the focused view, with no selection.
        if highlight_line
            && self.sel.is_empty()
            && self.focus.is_focused(window)
            && let Some(c) = &caret
        {
            // One pitch, centred on the line's glyphs.
            let mid = self.rows.start(caret_row) + (c.block0 + c.block1) / 2.0;
            let (pad, half) = (g.margin * 0.5, pitch / 2.0);
            let mut band = ink_c;
            band.a = if palette.is_dark() { 0.08 } else { 0.05 };
            f.quads.push((g.rect(-pad, g.style.line_length + pad, mid - half, mid + half, scroll), band));
        }
        for row in self.visible_rows(viewport) {
            let pb = self.rows.start(row);
            let (src, i) = match self.rows.locate(row) {
                RowRef::Heading(_) => {
                    if boundary_line {
                        // CV-2: a boundary is a hairline across the line, in the secondary
                        // ink, or with the "extra space only" style the band left blank.
                        let b = pb + g.band / 2.0;
                        f.lines.push((
                            g.point(0.0, b, scroll),
                            g.point(g.style.line_length, b, scroll),
                            1.0,
                            secondary_c,
                            false,
                        ));
                    }
                    if let Some(l) = self.layout_row(row, &g, &engine, cx) {
                        emit_glyphs(&mut f, &l, pb + g.band, if multi { secondary_c } else { ink_c }, &ctx, cx);
                    }
                    continue;
                }
                RowRef::Para(src, i) => (src, i),
            };
            let Some(l) = self.layout_row(row, &g, &engine, cx) else { continue };
            emit_glyphs(&mut f, &l, pb, ink_c, &ctx, cx);
            // Find matches (ED-32), under the selection; a reading's on its ruby
            // (ED-35). Not in a paragraph being composed, whose layout differs.
            if let Some(fd) = &self.find
                && !self.composing.as_ref().is_some_and(|c| c.src == src && c.comp.para == i)
            {
                let ms = &fd.matches;
                let mut k = ms.partition_point(|m| m.start < DocPos::new(src, Pos::new(i, 0)));
                while let Some(m) = ms.get(k)
                    && m.start.src == src
                    && m.start.pos.para == i
                {
                    let color = if current_match == Some(k) { f.found_current } else { f.found };
                    match m.ruby {
                        None => {
                            for (line, i0, i1) in l.range_rects(m.start.pos.off..m.end.pos.off) {
                                let b0 = pb + line as f32 * pitch;
                                f.quads.push((g.rect(i0, i1, b0, b0 + pitch, scroll), color));
                            }
                        }
                        Some(span) => {
                            for rb in l.rubies.iter().filter(|rb| rb.span == span) {
                                let r = g.rect(rb.inline0, rb.inline1, pb + rb.block0, pb + rb.block1, scroll);
                                f.quads.push((r, color));
                            }
                        }
                    }
                    k += 1;
                }
            }
            // Selection (not shown while composing).
            if self.composing.is_none() && !self.sel.is_empty() && self.sel.touches(src) {
                let r = self.range_in(src, cx);
                if i >= r.start.para && i <= r.end.para {
                    let a = if i == r.start.para { r.start.off } else { 0 };
                    let b = if i == r.end.para { r.end.off } else { self.rows.row(row).para.text.len() };
                    for (line, i0, i1) in l.range_rects(a..b) {
                        let b0 = pb + line as f32 * pitch;
                        f.quads.push((g.rect(i0, i1, b0, b0 + pitch, scroll), f.selection));
                    }
                    // The paragraph break itself, when the selection goes on past it.
                    if i < r.end.para || src < self.sel.end().src {
                        let last = l.line_count() - 1;
                        let ext = l.lines.get(last).map(|x| x.extent).unwrap_or(0.0);
                        let b0 = pb + last as f32 * pitch;
                        f.quads.push((g.rect(ext, ext + g.style.size * 0.5, b0, b0 + pitch, scroll), f.selection));
                    }
                }
            }
            if let Some(c) = self.composing.as_ref().filter(|c| c.src == src && c.comp.para == i) {
                // Composition underline (IM-2): thin, thick for the active clause; on the em-box end side.
                let c = &c.comp;
                let base = c.range.start;
                let em_end_off = 1.5;
                for (line, i0, i1) in l.range_rects(base..base + c.text.len()) {
                    let (_, e1) = l.line_em(line);
                    let b = pb + e1 + em_end_off;
                    f.lines.push((g.point(i0, b, scroll), g.point(i1, b, scroll), 1.0, ink_c, false));
                }
                if let Some(s) = c.selected.as_ref().filter(|s| s.end > s.start) {
                    for (line, i0, i1) in l.range_rects(base + s.start..base + s.end) {
                        let (_, e1) = l.line_em(line);
                        let b = pb + e1 + em_end_off;
                        f.lines.push((g.point(i0, b, scroll), g.point(i1, b, scroll), 2.5, ink_c, false));
                    }
                }
            } else {
                // Convention warnings (TA-13), wavy, on the em-box end side.
                let closing = &self.model(src).read(cx).config().warn_closing;
                if !closing.is_empty() {
                    let mut ws = Vec::new();
                    warnings::paragraph_warnings(&self.rows.row(row).para.text, i, closing, &mut ws);
                    for w in ws {
                        for (line, i0, i1) in l.range_rects(w.start..w.end) {
                            let (_, e1) = l.line_em(line);
                            let b = pb + e1 + 2.0;
                            f.lines.push((g.point(i0, b, scroll), g.point(i1, b, scroll), 1.0, f.warning, true));
                        }
                    }
                }
            }
        }
        // Caret.
        if self.focus.is_focused(window)
            && (self.blink_on || self.composing.is_some())
            && let Some(c) = caret
        {
            let pb = self.rows.start(caret_row);
            let w = caret_width;
            let r = match c.in_cell {
                Some((b, i0, i1)) => g.rect(i0, i1, pb + b - w / 2.0, pb + b + w / 2.0, scroll),
                None => g.rect(c.inline - w / 2.0, c.inline + w / 2.0, pb + c.block0, pb + c.block1, scroll),
            };
            f.caret = Some((r, to_hsla(accent)));
        }
        f
    }
}
