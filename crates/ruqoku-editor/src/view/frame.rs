use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Bounds, Context, FontId, Hsla, Pixels, Point, Window, point, px, rgb};

use ruqoku_core::comments::Comment;
use ruqoku_core::doc::Pos;
use ruqoku_core::focus::Dimming;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::BoundaryStyle;
use ruqoku_core::warnings;
use ruqoku_text::layout::{GlyphKind, Layer, PGlyph, ParagraphLayout};
use ruqoku_text::{Engine, FaceId, Style};

use super::element::{Draw, Frame, GlyphCtx, InvisibleDraw, InvisibleKind, InvisibleMark, emit_glyphs};
use super::geom::Geom;
use super::rows::{Estimate, RowRef};
use super::{By, DocPos, EditorEvent, EditorView};
use crate::config::{self, EditorConfig};
use crate::ime::Composition;
use crate::look::Look;
use crate::note_ink;

/// What a look's dimming leaves at full ink in the caret's paragraph.
enum Lit {
    Paragraph,
    Line(u32),
    /// Layout offsets.
    Text(Range<usize>),
}

impl EditorView {
    /// Where a frame painted at `bounds` draws each glyph, and in what ink.
    /// Tests read dimming from it; painting never calls it.
    pub fn glyph_ink(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(Point<Pixels>, Hsla)> {
        let f = self.prepare_frame(bounds, window, cx);
        f.draws
            .into_iter()
            .filter_map(|d| match d {
                Draw::Glyph { origin, color, .. } => Some((origin, color)),
                Draw::Svg { bounds, color, .. } => Some((bounds.origin, color)),
                Draw::EmojiText { .. } | Draw::Tofu { .. } => None,
            })
            .collect()
    }

    /// The invisible-character marks a frame painted at `bounds` draws.
    /// Tests read them; painting never calls it.
    pub fn invisible_marks(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<InvisibleMark> {
        self.prepare_frame(bounds, window, cx).invisibles.into_iter().map(|d| d.mark).collect()
    }

    /// The text's style, the margin around it, and with a look the paper
    /// beside it on either side.
    fn compute_style(&self, cfg: &EditorConfig, bounds: Bounds<Pixels>) -> (Style, f32, f32) {
        let s = cfg.settings();
        let ap = s.appearance(self.mode);
        let look = self.look.as_ref();
        let framed = look.is_some_and(|l| l.frame_trim.is_some());
        // A look's text grows with a screen past 1000 × 1600 px, so a
        // large display holds a page rather than a column in a field of
        // backdrop.
        let screen = |l: &Look| {
            let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
            let scale = if framed {
                // The host has already taken the frame and toolbar out of
                // these bounds. Scale from the remaining writing surface.
                (w / 1050.0).min(h / 720.0).clamp(0.75, 2.2)
            } else {
                (h / 1000.0).min(w / 1600.0).clamp(1.0, 1.6)
            };
            l.size.unwrap_or(ap.size) * scale
        };
        let size = (look.map_or(ap.size, screen) * self.zoom).round().max(4.0);
        let family = look.and_then(|l| l.family.as_ref()).unwrap_or(&ap.font);
        let chain = cfg.font_chain(family, 400);
        let margin = if framed { size } else { (size * 2.0).max(24.0) };
        let pad = look.map_or(0.0, |l| l.margin * size);
        let avail = match self.mode {
            WritingMode::Horizontal if framed => bounds.size.width.as_f32() - 2.0 * pad,
            WritingMode::Vertical if framed => bounds.size.height.as_f32() - 2.0 * pad,
            // Beside horizontal lines, margins in proportion to the pane, so
            // the text of a half-width pane still sits on a page rather than
            // running to its edges.
            WritingMode::Horizontal => {
                let width = bounds.size.width.as_f32();
                width - 2.0 * (margin.max(width * 0.08) + pad)
            }
            WritingMode::Vertical => bounds.size.height.as_f32() - 2.0 * (margin + pad),
        };
        let cell = size * (1.0 + ap.letter_spacing);
        let (n, fit) = match look {
            Some(l) => (l.line_length, true),
            None => (ap.line_length, ap.fit),
        };
        let n = n.clamp(10, 80) as f32;
        let chars = if fit { (avail / cell).floor().clamp(1.0, n) } else { n };
        let line_spacing = look.and_then(|l| l.line_spacing).unwrap_or(ap.line_spacing);
        let style = Style {
            mode: self.mode,
            chain,
            size,
            pitch: (size * line_spacing).round(),
            letter_spacing: ap.letter_spacing,
            line_length: chars * cell,
            strictness: s.strictness,
            hanging: s.hanging,
            tcy: s.tcy,
            standard_mark: s.standard_mark(self.mode),
        };
        (style, margin, pad)
    }

    /// The title is half again the body's size, in the body's own
    /// face, so scale alone sets it apart.
    fn title_style(style: &Style) -> Style {
        let mut ts = style.clone();
        ts.size = (style.size * 1.5).round();
        ts.pitch = (ts.size * 1.6).round();
        ts
    }

    fn estimate(g: &Geom) -> Estimate {
        let per_line = (g.style.line_length / g.style.size.max(1.0)).max(1.0);
        let title = if g.show_title { g.title_style.pitch + g.style.pitch } else { 0.0 };
        Estimate { per_line, pitch: g.style.pitch, heading: g.band + title, bare_heading: g.band }
    }

    pub(super) fn layout_row(
        &mut self,
        row: usize,
        g: &Geom,
        engine: &Engine,
        cx: &App,
    ) -> Option<Arc<ParagraphLayout>> {
        match self.rows.locate(row) {
            RowRef::Heading(src) => {
                let title = self.rows.row(row).para.clone();
                let band = g.band_before(src);
                if !g.show_title || title.text.trim().is_empty() {
                    self.set_row_extent(row, band);
                    return None;
                }
                let l = self.cached_layout(row, || engine.layout(&title, &g.title_style));
                self.set_row_extent(row, band + l.extent() + g.style.pitch);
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

    /// Measures an off-screen row's extent for the idle background pass
    /// without retaining its glyph layout in memory.
    fn measure_row(&mut self, row: usize, g: &Geom, engine: &Engine, cx: &App) {
        match self.rows.locate(row) {
            RowRef::Heading(src) => {
                let title = self.rows.row(row).para.clone();
                let band = g.band_before(src);
                if !g.show_title || title.text.trim().is_empty() {
                    self.rows.set_measured(row, band);
                    self.set_row_extent(row, band);
                    return;
                }
                let ext = engine.layout(&title, &g.title_style).extent();
                self.rows.set_measured(row, ext);
                self.set_row_extent(row, band + ext + g.style.pitch);
            }
            RowRef::Para(src, para) => {
                if let Some(c) = self.composing.as_ref().filter(|c| c.src == src) {
                    if c.comp.hides(para) {
                        self.rows.set_measured(row, 0.0);
                        self.set_row_extent(row, 0.0);
                        return;
                    }
                    if c.comp.para == para {
                        let l = self.composed_layout(row, g, engine, cx);
                        self.set_row_extent(row, l.extent());
                        return;
                    }
                }
                let p = self.rows.row(row).para.clone();
                let ext = engine.layout(&p, &g.style).extent();
                self.rows.set_measured(row, ext);
                self.set_row_extent(row, ext);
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

    pub(super) fn layout_of(&mut self, src: usize, para: usize, cx: &App) -> Option<Arc<ParagraphLayout>> {
        let g = self.geom.clone()?;
        self.sync(cx);
        if src >= self.sources.len() || para >= self.rows.paras(src) {
            return None;
        }
        let engine = cx.global::<EditorConfig>().engine().clone();
        self.layout_row(self.rows.para_row(src, para), &g, &engine, cx)
    }

    pub(super) fn hidden(&self, src: usize, para: usize) -> bool {
        self.composing.as_ref().is_some_and(|c| c.src == src && c.comp.hides(para))
    }

    /// The composition in paragraph `para` of `src`, if there is one.
    fn comp_at(&self, src: usize, para: usize) -> Option<&Composition> {
        self.composing.as_ref().filter(|c| c.src == src && c.comp.para == para).map(|c| &c.comp)
    }

    pub(super) fn layout_offset(&self, src: usize, p: Pos) -> usize {
        match self.comp_at(src, p.para) {
            Some(c) => {
                if p.off <= c.range.start {
                    p.off
                } else if p.off >= c.range.end {
                    p.off - (c.range.end - c.range.start) + c.text.len()
                } else {
                    c.range.start
                }
            }
            None => p.off,
        }
    }

    fn wanted_comp_rows(&self) -> Vec<usize> {
        let Some(c) = &self.composing else { return Vec::new() };
        let last = c.comp.through.map_or(c.comp.para, |t| t.para);
        (c.comp.para..=last).filter(|&p| p < self.rows.paras(c.src)).map(|p| self.rows.para_row(c.src, p)).collect()
    }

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

    fn visible_rows(&self, viewport: f32) -> Range<usize> {
        let a = self.rows.at(self.scroll - viewport * 0.5);
        let b = self.rows.at(self.scroll + viewport * 1.5);
        a..(b + 1).min(self.rows.len())
    }

    fn centred(g: &Geom, line_end: f32) -> f32 {
        line_end - g.style.size / 2.0 + g.lead - g.viewport / 2.0
    }

    fn scroll_limits(&self, g: &Geom, typewriter: bool) -> (f32, f32) {
        let total = self.rows.total();
        let end = (total + 2.0 * g.margin - g.viewport).max(0.0);
        if !typewriter {
            return (0.0, end);
        }
        (Self::centred(g, g.style.pitch).min(0.0), end.max(Self::centred(g, total)))
    }

    pub(super) fn scroll_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        let typewriter = self.typewriter(cx);
        let (min, max) = self.geom.as_ref().map_or((0.0, f32::INFINITY), |g| self.scroll_limits(g, typewriter));
        let before = self.scroll;
        self.scroll = (self.scroll + delta).clamp(min, max);
        if self.scroll != before {
            self.pointed.forget();
            cx.emit(EditorEvent::Scrolled);
        }
    }

    fn scroll_to_caret(&mut self, caret_row: usize, line: usize, g: &Geom, typewriter: bool) {
        let pitch = g.style.pitch;
        let cb0 = self.rows.start(caret_row) + line as f32 * pitch;
        if typewriter && self.selecting.is_none() {
            self.scroll = Self::centred(g, cb0 + pitch);
            return;
        }
        let cb1 = cb0 + pitch;
        let m2 = (pitch * 2.0).min(g.viewport / 3.0);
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
        let typewriter = self.typewriter(cx);
        let cfg = cx.global::<EditorConfig>();
        let engine = cfg.engine().clone();
        let (style, margin, pad) = self.compute_style(cfg, bounds);
        let settings = cfg.settings();
        let palette = self.palette(cx);
        let caret_width = settings.caret_width;
        let highlight_line = settings.highlight_current_line;
        let (show_invisibles, show_fullwidth_spaces) = (settings.show_invisibles, settings.show_fullwidth_spaces);
        let underline_names = settings.underline_names;
        let to_hsla = |c: u32| -> Hsla { rgb(c).into() };
        let look = self.look.clone();
        let (bg, ink_c, secondary_c, dim_c, dark) = match &look {
            Some(l) => (None, l.ink, l.secondary(), l.dimmed(), l.is_dark()),
            None => {
                let (bg, ink, secondary) = palette.colors();
                (Some(to_hsla(bg)), to_hsla(ink), to_hsla(secondary), to_hsla(ink), palette.is_dark())
            }
        };
        let accent = look.as_ref().and_then(|l| l.frame_trim).unwrap_or_else(|| settings.accent.rgb());
        let multi = self.sources.len() > 1;
        let show_title = if multi { settings.continuous_titles } else { settings.show_title };
        let boundary_line = multi && settings.continuous_boundary == BoundaryStyle::Line;
        // The first column (the title) stands a full margin in from the
        // pane's right edge, clear of the inspector beside it.
        let lead = if self.mode == WritingMode::Vertical && look.is_none() { margin } else { margin * 0.5 };
        let (origin_inline, origin_block, viewport) = match self.mode {
            WritingMode::Horizontal => (
                bounds.left().as_f32() + (bounds.size.width.as_f32() - style.line_length) / 2.0,
                bounds.top().as_f32() + lead,
                bounds.size.height.as_f32(),
            ),
            // Columns centred in the pane's height, as lines are in its width,
            // so a page shorter than the pane has even margins above and below.
            WritingMode::Vertical => (
                if look.is_some() {
                    bounds.top().as_f32() + (bounds.size.height.as_f32() - style.line_length) / 2.0
                } else {
                    bounds.top().as_f32() + ((bounds.size.height.as_f32() - style.line_length) / 2.0).max(margin)
                },
                bounds.right().as_f32() - lead,
                bounds.size.width.as_f32(),
            ),
        };
        let g = Rc::new(Geom {
            mode: self.mode,
            title_style: Self::title_style(&style),
            band: if multi { style.pitch } else { 0.0 },
            style,
            show_title,
            origin_inline,
            origin_block,
            lead,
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
            let anchor = self.anchor_row().map(|a| (a, self.scroll - self.rows.start(a)));
            self.rows.invalidate(Self::estimate(&g));
            if let Some((a, off)) = anchor {
                self.scroll = self.rows.start(a) + off;
            }
            self.comp_layout = None;
            self.idle_row = 0;
        }
        // With typewriter scrolling, a view that changes size (the window
        // going full screen for focus mode) keeps the caret's line in its
        // middle.
        if typewriter
            && self.selecting.is_none()
            && self.geom.as_ref().is_some_and(|old| old.viewport != g.viewport || old.mode != g.mode)
        {
            self.autoscroll.get_or_insert(By::Host);
        }
        config::register_pending_fonts(cx);
        self.sync(cx);
        self.geom = Some(Rc::clone(&g));
        self.apply_comp_rows(&g, &engine, cx);

        let h = self.sel.head;
        let caret_row = self.rows.para_row(h.src, h.pos.para);
        let caret_layout = self.layout_row(caret_row, &g, &engine, cx);
        let mut pending = false;
        if self.last_input.elapsed() >= Duration::from_millis(80) && self.autoscroll.is_none() {
            let t0 = Instant::now();
            while let Some(row) = self.rows.next_unlaid(self.idle_row) {
                if t0.elapsed() > Duration::from_millis(1) {
                    pending = true;
                    break;
                }
                self.measure_row(row, &g, &engine, cx);
                self.idle_row = row + 1;
            }
        }
        let near = self.visible_rows(viewport);
        self.rows.evict_layouts(near.start.saturating_sub(40)..near.end + 40, caret_row);
        let caret_off = match self.comp_at(h.src, h.pos.para) {
            Some(c) => c.range.start + c.selected.as_ref().map(|s| s.end).unwrap_or(c.text.len()).min(c.text.len()),
            None => self.layout_offset(h.src, h.pos),
        };
        let caret = caret_layout.as_ref().map(|l| l.caret(caret_off, self.aff));
        let (for_writer, shown) = (self.autoscroll == Some(By::Writer), self.scroll);
        for _ in 0..3 {
            let before = (self.scroll, self.rows.total());
            let vis = self.visible_rows(viewport);
            for row in vis {
                self.layout_row(row, &g, &engine, cx);
            }
            if self.autoscroll.is_some()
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
        self.autoscroll = None;
        if for_writer && self.scroll != shown {
            self.pointed.forget();
            cx.emit(EditorEvent::Scrolled);
        }
        self.refresh_find(cx);
        let current_match = self.current_match(cx);
        let selected_base = self.find.as_ref().zip(current_match).is_some_and(|(f, i)| f.matches[i].ruby.is_none());
        let lit = match look.as_ref().map(|l| l.dimming) {
            None | Some(Dimming::None) => None,
            Some(Dimming::Paragraph) => Some(Lit::Paragraph),
            Some(Dimming::Line) => Some(caret.as_ref().map_or(Lit::Paragraph, |c| Lit::Line(c.line as u32))),
            Some(Dimming::Sentence) => {
                let composed =
                    self.comp_at(h.src, h.pos.para).map(|c| c.composed_paragraph(self.doc(h.src, cx)).0.text);
                let text = composed.as_deref().unwrap_or(&self.rows.row(caret_row).para.text);
                Some(Lit::Text(ruqoku_core::text::sentence_at(text, caret_off)))
            }
        };

        let sheet = |pad: f32| {
            let (i0, i1) = (g.origin_inline - pad, g.origin_inline + g.style.line_length + pad);
            match self.mode {
                WritingMode::Horizontal => Bounds::from_corners(
                    point(px(i0), bounds.top()),
                    point(px(i1), bounds.bottom()),
                ),
                WritingMode::Vertical => Bounds::from_corners(
                    point(bounds.left(), px(i0)),
                    point(bounds.right(), px(i1)),
                ),
            }
            .intersect(&bounds)
        };
        let backdrop = self.regular_paper(cx).filter(|p| p.visible_backdrop().is_some());
        let paper = match &look {
            Some(l) if l.frame_trim.is_some() => None,
            Some(l) => Some((if l.sheet { sheet(pad) } else { bounds }, l.paper)),
            None => bg.map(|c| match backdrop {
                Some(p) => (sheet(margin * 0.5), c.opacity(f32::from(p.appearance.paper_opacity) / 100.0)),
                None => (bounds, c),
            }),
        };
        let mut f = Frame {
            bg: paper,
            ink: ink_c,
            selection: if dark {
                crate::colors::dark_selection(to_hsla(accent), ink_c)
            } else {
                to_hsla(accent).opacity(0.22)
            },
            warning: if dark { rgb(0xE0A040).into() } else { rgb(0xC07020).into() },
            inserted: rgb(if dark { 0x3FB950 } else { 0x1A7F37 }).into(),
            deleted: rgb(if dark { 0xF85149 } else { 0xCF222E }).into(),
            draws: Vec::new(),
            quads: Vec::new(),
            invisibles: Vec::new(),
            names: Vec::new(),
            links: Vec::new(),
            name_ink: {
                let mut h: Hsla = rgb(if dark { 0x86A8D4 } else { 0x4F79A8 }).into();
                h.a = 0.9;
                h
            },
            lines: Vec::new(),
            caret: None,
            vertical: self.mode == WritingMode::Vertical,
            // No deeper than the lead, the room text at rest keeps from the
            // edge it starts at, so only scrolled text ever fades.
            edge_fade: if look.is_some() || backdrop.is_some() { 0.0 } else { g.lead.min(48.0) },
            pending_layout: pending,
        };
        let cull = Bounds::from_corners(
            point(bounds.left() - px(g.style.size * 2.0), bounds.top() - px(g.style.size * 2.0)),
            point(bounds.right() + px(g.style.size * 2.0), bounds.bottom() + px(g.style.size * 2.0)),
        );
        let reg_count = cx.global::<EditorConfig>().engine().fonts.face_count();
        if self.fonts_cache.0 != reg_count
            || g.style.chain.iter().any(|id| !self.fonts_cache.1.contains_key(id))
        {
            let cfg = cx.global::<EditorConfig>();
            let map: HashMap<FaceId, FontId> = g
                .style
                .chain
                .iter()
                .copied()
                .chain(cfg.engine().fonts.faces().iter().map(|f| f.id))
                .filter_map(|id| config::font_id(cx, id).map(|fid| (id, fid)))
                .collect();
            self.fonts_cache = (reg_count, Rc::new(map));
        }
        let fonts = Rc::clone(&self.fonts_cache.1);
        let scroll = self.scroll;
        let ctx = GlyphCtx { geom: &g, cull, fonts: &fonts, scroll };
        let pitch = g.style.pitch;
        let vis = self.visible_rows(viewport);
        if look.as_ref().is_some_and(|l| l.ruled) {
            self.rule_page(&mut f, &g, vis.clone());
        }
        if highlight_line
            && self.sel.is_empty()
            && self.focus.is_focused(window)
            && let Some(c) = &caret
        {
            let mid = self.rows.start(caret_row) + (c.block0 + c.block1) / 2.0;
            let (pad, half) = (g.margin * 0.5, pitch / 2.0);
            let mut band = ink_c;
            band.a = if dark { 0.08 } else { 0.05 };
            f.quads.push((g.rect(-pad, g.style.line_length + pad, mid - half, mid + half, scroll), band));
        }
        let mut vis_comments: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut findings = Vec::new();
        for row in vis.clone() {
            let RowRef::Para(src, para) = self.rows.locate(row) else { continue };
            if self.source(src).read(cx).comments().is_empty() {
                continue;
            }
            if let Some((_, list)) = vis_comments.iter_mut().find(|(s, _)| *s == src) {
                list.push(para);
            } else {
                vis_comments.push((src, vec![para]));
            }
        }
        for (src, paras) in &mut vis_comments {
            let lo = paras.iter().copied().min().unwrap_or(0);
            let hi = paras.iter().copied().max().unwrap_or(0);
            let comments = self.source(*src).read(cx).comments();
            let end = comments.partition_point(|c| c.start.para <= hi);
            paras.clear();
            paras.extend((0..end).filter(|&k| comments[k].end.para >= lo));
        }
        let mut link_spans: Vec<Range<usize>> = Vec::new();
        let active = crate::colors::find_colors(dark, true);
        let other = crate::colors::find_colors(dark, false);
        let mut active_quads = Vec::new();
        let mut matches = Vec::new();
        let normal_ink = |glyph: &PGlyph, color| match glyph.kind {
            GlyphKind::Tofu(_) => secondary_c,
            GlyphKind::Emoji(_) => ink_c,
            _ => color,
        };
        for row in vis {
            let pb = self.rows.start(row);
            let (src, i) = match self.rows.locate(row) {
                RowRef::Heading(src) => {
                    // The hairline goes between documents, so none above the first.
                    if boundary_line && src > 0 {
                        let b = pb + g.band_before(src) / 2.0;
                        f.lines.push(super::element::Stroke {
                            from: g.point(0.0, b, scroll),
                            to: g.point(g.style.line_length, b, scroll),
                            thickness: 1.0,
                            color: secondary_c,
                            wavy: false,
                        });
                    }
                    if let Some(l) = self.layout_row(row, &g, &engine, cx) {
                        let color = if lit.is_some() { dim_c } else { ink_c };
                        emit_glyphs(&mut f, &l, pb + g.band_before(src), |g| normal_ink(g, color), &ctx, cx);
                    }
                    continue;
                }
                RowRef::Para(src, i) => (src, i),
            };
            let Some(l) = self.layout_row(row, &g, &engine, cx) else { continue };
            let names = (underline_names && self.comp_at(src, i).is_none()).then(|| self.names_in(row, src, cx));
            let comp = self.comp_at(src, i);
            if show_invisibles || show_fullwidth_spaces {
                let mut faint = secondary_c;
                faint.a = if dark { 0.45 } else { 0.42 };
                let composed = comp.map(|c| c.composed_paragraph(self.doc(src, cx)).0.text);
                let text = composed.as_deref().unwrap_or(&self.rows.row(row).para.text);
                emit_invisibles(&mut f, &l, text, pb, faint, show_invisibles, &g, cull, scroll);
            }
            let break_rect = |height: f32| {
                let last = l.line_count() - 1;
                let ext = l.lines.get(last).map(|x| x.extent).unwrap_or(0.0);
                let end = pb + (last + 1) as f32 * pitch;
                g.rect(ext, ext + g.style.size * 0.5, end - height, end, scroll)
            };
            let active_comments: &[usize] =
                vis_comments.iter().find(|(s, _)| *s == src).map_or(&[], |(_, v)| v.as_slice());
            if let Some(found) = &names {
                let comments = self.source(src).read(cx).comments();
                let para_len = self.rows.row(row).para.text.len();
                link_spans_in_para(comments, active_comments, i, para_len, &mut link_spans);
                super::names::emit_names(&mut f, found, &link_spans, src, i, &l, pb, &ctx);
            }
            if src == 0 && comp.is_none() {
                self.changes.paint(&mut f, i, &self.rows.row(row).para, &l, pb, &ctx);
            }
            if comp.is_none() && !active_comments.is_empty() {
                let comments = self.source(src).read(cx).comments();
                let para_len = self.rows.row(row).para.text.len();
                for &k in active_comments {
                    let c = &comments[k];
                    let is_active = self.active_comment.as_deref() == Some(c.id.as_str());
                    if (c.done() == Some(true) && !is_active) || !c.touches_para(i) {
                        continue;
                    }
                    let wash = note_ink::wash(&c.kind, dark).map(|mut w| {
                        w.a = if is_active {
                            if dark { 0.30 } else { 0.32 }
                        } else if dark {
                            0.16
                        } else {
                            0.17
                        };
                        w
                    });
                    let link = c.target().is_some();
                    let broken = link && self.broken_links.contains(&c.id);
                    let mut underline = note_ink::line(&c.kind, dark);
                    underline.a = if broken {
                        0.6
                    } else if is_active {
                        0.95
                    } else if link {
                        0.85
                    } else {
                        0.72
                    };
                    let thickness = match (link, is_active) {
                        (true, true) => 2.4,
                        (true, false) => 1.8,
                        (false, true) => 2.0,
                        (false, false) => 1.4,
                    };
                    if c.start == c.end {
                        let caret = l.caret(c.start.off.min(para_len), ruqoku_text::Affinity::Downstream);
                        let (_, e1) = l.line_em(caret.line);
                        let b = pb + e1 + 2.0;
                        let half = (g.style.size * 0.22).max(3.0);
                        f.lines.push(super::element::Stroke {
                            from: g.point((caret.inline - half).max(0.0), b, scroll),
                            to: g.point(caret.inline + half, b, scroll),
                            thickness: if is_active { 3.5 } else { 2.5 },
                            color: underline,
                            wavy: false,
                        });
                    } else {
                        let a = if i == c.start.para { c.start.off.min(para_len) } else { 0 };
                        let b_off = if i == c.end.para { c.end.off.min(para_len) } else { para_len };
                        if a < b_off {
                            for (line, i0, i1) in l.range_rects(a..b_off) {
                                let b0 = pb + line as f32 * pitch;
                                if let Some(wash) = wash {
                                    f.quads.push((g.rect(i0, i1, b0, b0 + pitch, scroll), wash));
                                }
                                let (_, e1) = l.line_em(line);
                                let ul = pb + e1 + 2.0;
                                f.lines.push(super::element::Stroke {
                                    from: g.point(i0, ul, scroll),
                                    to: g.point(i1, ul, scroll),
                                    thickness,
                                    color: underline,
                                    wavy: broken,
                                });
                                if let Some(target) = c.target() {
                                    f.links.push(super::links::LinkMark {
                                        start: DocPos::new(src, c.start),
                                        end: DocPos::new(src, c.end),
                                        note_id: c.id.clone(),
                                        target: target.clone(),
                                        hit_area: super::names::hit_area(&g, &l, line, i0, i1, pb, scroll),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            matches.clear();
            if let Some(fd) = &self.find
                && comp.is_none()
            {
                let ms = &fd.matches;
                let mut k = ms.partition_point(|m| m.start < DocPos::new(src, Pos::new(i, 0)));
                if fd.query.matcher.multiline()
                    && let Some(prev) = ms[..k].iter().rposition(|m| m.ruby.is_none())
                    && ms[prev].end.src == src
                    && ms[prev].end.pos.para >= i
                {
                    k = prev;
                }
                while let Some(m) = ms.get(k)
                    && m.start.src == src
                    && m.start.pos.para <= i
                {
                    if m.end.pos.para < i {
                        k += 1;
                        continue;
                    }
                    let current = current_match == Some(k);
                    let (quads, color) =
                        if current { (&mut active_quads, active.fill) } else { (&mut f.quads, other.fill) };
                    let start = if m.start.pos.para == i { m.start.pos.off } else { 0 };
                    let end = if m.end.pos.para == i { m.end.pos.off } else { self.rows.row(row).para.text.len() };
                    mark_cells(&mut matches, &l, start..end, m.ruby.is_some(), current);
                    match m.ruby {
                        None => {
                            for (line, i0, i1) in l.range_rects(start..end) {
                                let (a, b) = l.line_em(line);
                                quads.push((g.rect(i0, i1, pb + a, pb + b, scroll), color));
                            }
                            if i < m.end.pos.para {
                                quads.push((break_rect(l.size), color));
                            }
                        }
                        Some(span) => {
                            for rb in l.rubies.iter().filter(|rb| rb.span == span) {
                                let r = g.rect(rb.inline0, rb.inline1, pb + rb.block0, pb + rb.block1, scroll);
                                quads.push((r, color));
                            }
                        }
                    }
                    k += 1;
                }
            }
            let caret_para = (src, i) == (h.src, h.pos.para);
            let ink_of = |glyph: &PGlyph| {
                if let Some(cell) = matches.get(glyph.cluster as usize) {
                    let hit = match glyph.layer {
                        Layer::Base => cell.base,
                        Layer::Ruby => cell.ruby,
                        Layer::Mark => None,
                    };
                    if let Some(current) = hit {
                        return if current { active.ink } else { other.ink };
                    }
                }
                let cluster = l.clusters.get(glyph.cluster as usize);
                let lit = match &lit {
                    None => true,
                    Some(_) if !caret_para => false,
                    Some(Lit::Paragraph) => true,
                    Some(Lit::Line(n)) => cluster.is_none_or(|c| c.line == *n),
                    Some(Lit::Text(r)) => cluster.is_none_or(|c| r.contains(&(c.start as usize))),
                };
                normal_ink(glyph, if lit { ink_c } else { dim_c })
            };
            emit_glyphs(&mut f, &l, pb, ink_of, &ctx, cx);
            if !selected_base && self.composing.is_none() && !self.sel.is_empty() && self.sel.touches(src) {
                let r = self.range_in(src, cx);
                if i >= r.start.para && i <= r.end.para {
                    let a = if i == r.start.para { r.start.off } else { 0 };
                    let b = if i == r.end.para { r.end.off } else { self.rows.row(row).para.text.len() };
                    for (line, i0, i1) in l.range_rects(a..b) {
                        let b0 = pb + line as f32 * pitch;
                        f.quads.push((g.rect(i0, i1, b0, b0 + pitch, scroll), f.selection));
                    }
                    if i < r.end.para || src < self.sel.end().src {
                        f.quads.push((break_rect(pitch), f.selection));
                    }
                }
            }
            if let Some(c) = comp {
                let base = c.range.start;
                let em_end_off = 1.5;
                // The marked text underlined, and the clause being converted more heavily.
                let selected = c.selected.clone().filter(|s| s.end > s.start).map(|s| (s, 2.5));
                for (r, thickness) in std::iter::once((0..c.text.len(), 1.0)).chain(selected) {
                    for (line, i0, i1) in l.range_rects(base + r.start..base + r.end) {
                        let (_, e1) = l.line_em(line);
                        let b = pb + e1 + em_end_off;
                        f.lines.push(super::element::Stroke {
                            from: g.point(i0, b, scroll),
                            to: g.point(i1, b, scroll),
                            thickness,
                            color: ink_c,
                            wavy: false,
                        });
                    }
                }
            } else {
                let checks = &self.source(src).read(cx).config().checks;
                findings.clear();
                warnings::paragraph_warnings(&self.rows.row(row).para, i, checks, &mut findings);
                for w in &findings {
                    for (line, i0, i1) in l.range_rects(w.start..w.end) {
                        let (_, e1) = l.line_em(line);
                        let b = pb + e1 + 2.0;
                        f.lines.push(super::element::Stroke {
                            from: g.point(i0, b, scroll),
                            to: g.point(i1, b, scroll),
                            thickness: 1.0,
                            color: f.warning,
                            wavy: true,
                        });
                    }
                }
            }
        }
        // Adjacent digit matches can share a horizontal-in-vertical cell.
        // The current match wins, just as it does for the glyphs.
        f.quads.extend(active_quads);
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

    /// Align rules to the actual text, not the screen. A continuous
    /// manuscript can restart the pitch after each differently sized title.
    fn rule_page(&self, f: &mut Frame, g: &Geom, visible: Range<usize>) {
        let pitch = g.style.pitch;
        let top = self.scroll - g.lead;
        let bottom = top + g.viewport;
        let overhang = g.style.size * 0.35;
        let color = Hsla { a: 0.16, ..f.ink };
        let mut rule = |b: f32| {
            let rect = g.rect(-overhang, g.style.line_length + overhang, b, b + 1.0, self.scroll);
            f.quads.push((rect, color));
        };
        let mut at = -pitch;
        while at > top {
            rule(at);
            at -= pitch;
        }
        for row in visible {
            if let RowRef::Para(..) = self.rows.locate(row) {
                let start = self.rows.start(row);
                let end = if row + 1 == self.rows.len() { bottom } else { start + self.rows.extent(row) };
                let first = ((top - start) / pitch).ceil().max(1.0);
                let last = ((bottom.min(end) - start) / pitch).floor();
                for n in first as usize..=last.max(0.0) as usize {
                    rule(start + pitch * n as f32);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct MatchCell {
    base: Option<bool>,
    ruby: Option<bool>,
}

fn mark_cells(cells: &mut Vec<MatchCell>, l: &ParagraphLayout, range: Range<usize>, ruby: bool, current: bool) {
    let clusters = &l.clusters;
    let mut a = clusters.partition_point(|c| c.end as usize <= range.start);
    let mut b = clusters.partition_point(|c| (c.start as usize) < range.end);
    if a >= b {
        return;
    }
    // A horizontal-in-vertical number shares one highlight rectangle.
    let same_cell = |i: usize| {
        let (x, y) = (&clusters[i - 1], &clusters[i]);
        x.tcy.is_some() && y.tcy.is_some() && x.line == y.line && x.inline0 == y.inline0
    };
    while a > 0 && same_cell(a) {
        a -= 1;
    }
    while b < clusters.len() && same_cell(b) {
        b += 1;
    }
    cells.resize(clusters.len(), MatchCell::default());
    for cell in &mut cells[a..b] {
        let hit = if ruby { &mut cell.ruby } else { &mut cell.base };
        *hit = Some(current || *hit == Some(true));
    }
}

fn link_spans_in_para(
    comments: &[Comment],
    visible: &[usize],
    para: usize,
    para_len: usize,
    spans: &mut Vec<Range<usize>>,
) {
    spans.clear();
    for c in visible.iter().map(|&k| &comments[k]) {
        if c.target().is_some() && c.start < c.end && c.touches_para(para) {
            let start = if c.start.para == para { c.start.off.min(para_len) } else { 0 };
            let end = if c.end.para == para { c.end.off.min(para_len) } else { para_len };
            spans.push(start..end);
        }
    }
}

fn inset(a: f32, b: f32, pad: f32) -> (f32, f32) {
    let span = b - a;
    let p = pad.min((span - 2.0).max(0.0) / 2.0);
    (a + p, (b - p).max(a + p + 1.0))
}

#[allow(clippy::too_many_arguments, reason = "internal helper taking frame and layout geometry")]
fn emit_invisibles(
    f: &mut Frame,
    l: &ParagraphLayout,
    text: &str,
    pb: f32,
    color: Hsla,
    show_all: bool,
    g: &Geom,
    cull: Bounds<Pixels>,
    scroll: f32,
) {
    let size = l.size;
    for cb in &l.clusters {
        let Some(cluster) = text.get(cb.start as usize..cb.end as usize) else { continue };
        match cluster {
            "\u{3000}" => {
                let (e0, e1) = l.line_em(cb.line as usize);
                let pad = (size * 0.16).max(1.5);
                let (i0, i1) = inset(cb.inline0, cb.inline1, pad);
                let (b0, b1) = inset(pb + e0, pb + e1, pad);
                let bounds = g.rect(i0, i1, b0, b1, scroll);
                if cull.intersects(&bounds) {
                    f.invisibles.push(InvisibleDraw {
                        mark: InvisibleMark { kind: InvisibleKind::FullWidthSpace, bounds },
                        color,
                        polylines: Vec::new(),
                    });
                }
            }
            " " if show_all => {
                let (e0, e1) = l.line_em(cb.line as usize);
                let im = (cb.inline0 + cb.inline1) / 2.0;
                let bm = pb + (e0 + e1) / 2.0;
                let r = (size * 0.085).clamp(1.25, 2.5);
                let bounds = g.rect(im - r, im + r, bm - r, bm + r, scroll);
                if cull.intersects(&bounds) {
                    f.invisibles.push(InvisibleDraw {
                        mark: InvisibleMark { kind: InvisibleKind::HalfWidthSpace, bounds },
                        color,
                        polylines: Vec::new(),
                    });
                }
            }
            "\t" if show_all => {
                let (e0, e1) = l.line_em(cb.line as usize);
                let bm = pb + (e0 + e1) / 2.0;
                let cell = (cb.inline1 - cb.inline0).max(4.0);
                let len = (cell * 0.55).min(size * 0.85).max(4.0);
                let a = (cb.inline0 + cb.inline1 - len) / 2.0;
                let b = a + len;
                let w = (size * 0.18).clamp(2.5, 4.5);
                let bounds = g.rect(a, b, bm - w, bm + w, scroll);
                if cull.intersects(&bounds) {
                    let polylines = vec![
                        vec![g.point(a, bm, scroll), g.point(b, bm, scroll)],
                        vec![g.point(b - w, bm - w, scroll), g.point(b, bm, scroll), g.point(b - w, bm + w, scroll)],
                    ];
                    f.invisibles.push(InvisibleDraw {
                        mark: InvisibleMark { kind: InvisibleKind::Tab, bounds },
                        color,
                        polylines,
                    });
                }
            }
            _ => {}
        }
    }
    if show_all {
        let last = l.line_count().saturating_sub(1);
        let ext = l.lines.get(last).map_or(0.0, |x| x.extent);
        let (e0, e1) = l.line_em(last);
        let i0 = ext + size * 0.14;
        let i1 = i0 + (size * 0.42).max(5.0);
        let b0 = pb + e0 + size * 0.20;
        let b1 = pb + e1 - size * 0.24;
        let w = (size * 0.15).clamp(2.0, 4.0);
        let bounds = g.rect(i0, i1, b0.min(b1 - w), (b1 + w).max(b0 + 1.0), scroll);
        if cull.intersects(&bounds) {
            let polylines = vec![
                vec![g.point(i1, b0, scroll), g.point(i1, b1, scroll), g.point(i0, b1, scroll)],
                vec![g.point(i0 + w, b1 - w, scroll), g.point(i0, b1, scroll), g.point(i0 + w, b1 + w, scroll)],
            ];
            f.invisibles.push(InvisibleDraw {
                mark: InvisibleMark { kind: InvisibleKind::ParagraphEnd, bounds },
                color,
                polylines,
            });
        }
    }
}
