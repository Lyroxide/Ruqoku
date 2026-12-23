use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Background, Bounds, Context, FontId, Hsla, Pixels, Point, Window, point, px, rgb};

use ruqoku_core::comments::{Comment, Kind};
use ruqoku_core::doc::Pos;
use ruqoku_core::names::NameMatch;
use ruqoku_core::focus::Dimming;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::BoundaryStyle;
use ruqoku_core::warnings;
use ruqoku_text::layout::{GlyphKind, Layer, PGlyph, ParagraphLayout};
use ruqoku_text::{Engine, FaceId, Style};

use super::element::{Frame, InvisibleDraw, InvisibleKind, InvisibleMark, Wave};
use super::geom::{self, Geom, Scrolled};
use super::heads::Passage;
use super::page::{self, Page, Room};
use super::place::{Held, around_caret};
use super::rows::{Estimate, RowRef};
use super::ruling::Ruling;
use super::{By, DocPos, EditorEvent, EditorView};
use crate::colors::hsla;
use crate::config::{self, EditorConfig};
use crate::glyphs::{Draw, GlyphCtx, emit_glyphs};
use crate::ime::Composition;
use crate::look::Look;
use crate::note_ink;
use crate::typeface::Typeface;

/// The type of the text, and the page it is laid out for.
struct Measure {
    style: Style,
    line_spacing: f32,
    /// `None` with a look, which has these two instead: the margin round the
    /// text, and how much paper is beside it on either side.
    page: Option<Page>,
    margin: f32,
    pad: f32,
}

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

    /// Whether the margin has anything written in it.
    fn has_notes(&self, cx: &App) -> bool {
        let on = &cx.global::<EditorConfig>().settings().head_notes;
        let synopsis = || on.synopsis && self.synopses.iter().flatten().any(|s| !s.trim().is_empty());
        let noted = |s: &super::Source| s.model.read(cx).comments().iter().any(|c| page::shown(on, &c.kind));
        self.look.is_none() && (synopsis() || self.sources.iter().any(noted))
    }

    fn measure(&self, cfg: &EditorConfig, bounds: Bounds<Pixels>, scale: f32, notes: bool) -> Measure {
        let s = cfg.settings();
        let ap = s.appearance(self.mode);
        let look = self.look.as_ref();
        let (width, height) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let framed = look.is_some_and(|l| l.frame_trim.is_some());
        // A look's text grows with a screen past 1000 × 1600 px, so a
        // large display holds a page rather than a column in a field of
        // backdrop.
        let screen = |l: &Look| {
            let scale = if framed {
                // The host has already taken the frame and toolbar out of
                // these bounds. Scale from the remaining writing surface.
                (width / 1050.0).min(height / 720.0).clamp(0.75, 2.2)
            } else {
                (height / 1000.0).min(width / 1600.0).clamp(1.0, 1.6)
            };
            l.size.unwrap_or(ap.size) * scale
        };
        let size = (look.map_or(ap.size, screen) * self.zoom).round().max(4.0);
        let line_spacing = look.and_then(|l| l.line_spacing).unwrap_or(ap.line_spacing);
        // Whole pixels of the screen too, or lines would drift off them.
        let pitch = ((size * line_spacing).round() * scale).round() / scale;
        let cell = size * (1.0 + ap.letter_spacing);
        let (page, line_length, margin, pad) = match look {
            None => {
                let page = Page::new(&Room {
                    mode: self.mode,
                    width,
                    height,
                    cell,
                    pitch,
                    chars: ap.line_length.clamp(10, 80) as f32,
                    fit: ap.fit,
                    notes,
                    low: s.head_notes.low,
                    marks_only: s.head_notes.marks_only,
                    scale,
                });
                (Some(page), page.length, 0.0, 0.0)
            }
            Some(l) => {
                let margin = if framed { size } else { (size * 2.0).max(24.0) };
                let pad = l.margin * size;
                let avail = match self.mode {
                    WritingMode::Horizontal if framed => width - 2.0 * pad,
                    WritingMode::Vertical if framed => height - 2.0 * pad,
                    // Beside horizontal lines, margins in proportion to the
                    // screen, so the text still sits on a page rather than
                    // running to its edges.
                    WritingMode::Horizontal => width - 2.0 * (margin.max(width * 0.08) + pad),
                    WritingMode::Vertical => height - 2.0 * (margin + pad),
                };
                let chars = (avail / cell).floor().clamp(1.0, l.line_length.clamp(10, 80) as f32);
                (None, chars * cell, margin, pad)
            }
        };
        // Nothing scrolls along a line, so punctuation hangs past its end only where the view
        // has room for it and for the caret after it. A line as long as the writer fixed it is
        // divided the same way in any view.
        let along = if self.mode == WritingMode::Horizontal { width } else { height };
        let past = page.map_or((along - line_length) / 2.0, |p| along - p.start - p.length);
        let fixed = look.is_none() && !ap.fit;
        let hanging = s.hanging && (fixed || past >= cell + s.caret_width / 2.0);
        let family = look.and_then(|l| l.family.as_ref()).unwrap_or(&ap.font);
        let style = Style {
            mode: self.mode,
            chain: cfg.font_chain(family, 400),
            size,
            pitch,
            letter_spacing: ap.letter_spacing,
            line_length,
            strictness: s.strictness,
            hanging,
            tcy: s.tcy,
            standard_mark: s.standard_mark(self.mode),
        };
        Measure { style, line_spacing, page, margin, pad }
    }

    /// A title in bold serif letters, each of its lines two of the text's.
    fn title_style(style: &Style, chain: Vec<FaceId>) -> Style {
        Style {
            chain,
            size: (style.size * 1.6).round(),
            pitch: style.pitch * 2.0,
            letter_spacing: 0.02,
            ..style.clone()
        }
    }

    /// Where `m` puts the text in a view at `bounds`.
    fn place(
        &self,
        m: Measure,
        title: Vec<FaceId>,
        show_title: bool,
        typewriter: bool,
        bounds: Bounds<Pixels>,
        scale: f32,
    ) -> Geom {
        let snap = |v: f32| (v * scale).round() / scale;
        let hair = geom::hair(scale);
        let edge = |v: Pixels| snap(v.as_f32());
        let (left, top, right) = (edge(bounds.left()), edge(bounds.top()), edge(bounds.right()));
        let (width, height) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let (along, across) = match self.mode {
            WritingMode::Horizontal => ((left, width), (top, height)),
            WritingMode::Vertical => ((top, height), (right, width)),
        };
        // A look has the lines it shows in the middle of the view, with what
        // is left over blank at both ends.
        let pitch = m.style.pitch;
        let (blank, viewport) = match &m.page {
            Some(p) => (0.0, p.shown),
            None => page::centred_lines(across.1, pitch, typewriter),
        };
        let mut g = Geom {
            mode: self.mode,
            title_style: Self::title_style(&m.style, title),
            band: if self.sources.len() > 1 { m.style.pitch } else { 0.0 },
            show_title,
            origin_inline: match &m.page {
                Some(p) => along.0 + p.start,
                None => along.0 + (along.1 - m.style.line_length) / 2.0,
            },
            origin_block: 0.0,
            lead: 0.0,
            viewport,
            before: 0.0,
            after: 0.0,
            margin: m.margin,
            page: m.page,
            lift: geom::lift(&m.style, m.line_spacing, hair),
            breaks_beside_ruby: geom::breaks_beside_ruby(&m.style, m.line_spacing, hair),
            scale,
            style: m.style,
        };
        let (into_the_band, overhang) = (g.box_start(0), g.overhang());
        // The lines themselves are in the middle, whatever shows before them.
        let blank = snap((blank - overhang).max(0.0));
        (g.before, g.after) = match &g.page {
            Some(p) => (p.lead, p.trail),
            None => {
                let lines = |v: f32| (v / pitch).round().max(0.0) * pitch;
                (lines(m.margin * 0.5 + into_the_band - blank), lines(m.margin * 1.5).max(pitch))
            }
        };
        // The box round the first line starts on a whole pixel, and so do
        // the rules after it.
        g.lead = snap(g.before + overhang) - into_the_band;
        g.origin_block = match self.mode {
            WritingMode::Horizontal => across.0 + blank + g.lead,
            WritingMode::Vertical => across.0 - blank - g.lead,
        };
        g
    }

    fn estimate(g: &Geom) -> Estimate {
        let per_line = (g.style.line_length / g.style.size.max(1.0)).max(1.0);
        // One line of it, and the empty one after.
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

    /// The scroll that has the line ending at `line_end` in the middle of
    /// the view, or as near to it as whole lines come.
    fn centred(g: &Geom, line_end: f32) -> f32 {
        g.whole_lines(g.centre(line_end) - g.viewport / 2.0)
    }

    pub(super) fn scroll_limits(&self, g: &Geom, typewriter: bool) -> (f32, f32) {
        let total = self.rows.total();
        let flow = g.page.as_ref().map_or(total, |p| total.max(p.least()));
        let end = (g.before + flow + g.after - g.viewport).max(0.0);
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
        let start = self.rows.start(caret_row);
        if typewriter && self.selecting.is_none() {
            self.scroll = Self::centred(g, start + (line + 1) as f32 * pitch);
            return;
        }
        let lines = |v: f32| (v / pitch).round();
        let h = self.sel.head;
        let on_the_first_line = h.pos.para == 0 && line == 0;
        let title = on_the_first_line.then(|| lines(self.rows.start(self.rows.heading_row(h.src))));
        let (least, most) = around_caret(lines(g.before), lines(start) + line as f32, g.viewport / pitch, title);
        self.scroll = self.scroll.clamp(least * pitch, most * pitch);
    }

    /// The caret among the text and what is being composed in it.
    pub(super) fn caret_offset(&self) -> usize {
        let h = self.sel.head;
        match self.comp_at(h.src, h.pos.para) {
            Some(c) => c.range.start + c.selected.as_ref().map(|s| s.end).unwrap_or(c.text.len()).min(c.text.len()),
            None => self.layout_offset(h.src, h.pos),
        }
    }

    /// Where the caret's line is in the view, if it has been laid out.
    fn caret_across(&self, g: &Geom) -> Option<f32> {
        let h = self.sel.head;
        if h.pos.para >= self.rows.paras(h.src) {
            return None;
        }
        let row = self.rows.para_row(h.src, h.pos.para);
        let line = self.rows.row(row).layout.as_ref()?.caret(self.caret_offset(), self.aff).line;
        Some(self.across(row, line, g))
    }

    /// Lays the rows in view out and scrolls: to the words that were in view
    /// before the lines broke anew, to the caret, or to a place asked for.
    fn settle(&mut self, g: &Geom, kept: Option<Held>, covered: bool, engine: &Engine, cx: &mut Context<Self>) {
        let typewriter = self.typewriter(cx);
        let h = self.sel.head;
        let caret_row = self.rows.para_row(h.src, h.pos.para);
        let line = self.layout_row(caret_row, g, engine, cx).map(|l| l.caret(self.caret_offset(), self.aff).line);
        let announced = self.autoscroll == Some(By::Writer) || self.reading.sought.is_some();
        if self.autoscroll.is_some() {
            self.halt(cx);
        }
        let shown = self.scroll;
        for _ in 0..4 {
            let before = (self.scroll, self.rows.total());
            for row in self.visible_rows(g.viewport) {
                self.layout_row(row, g, engine, cx);
            }
            if let Some(held) = &kept {
                self.put_back(held, g, engine, cx);
            }
            if let Some(line) = line {
                if self.autoscroll.is_some() {
                    self.scroll_to_caret(caret_row, line, g, typewriter);
                } else if self.reading.opening || covered {
                    self.uncover_caret(self.across(caret_row, line, g), g);
                }
            }
            let (min, max) = self.scroll_limits(g, typewriter);
            self.seek(g, engine, (min, max), cx);
            self.scroll = self.scroll.clamp(min, max);
            if (self.scroll, self.rows.total()) == before {
                break;
            }
        }
        let followed = self.autoscroll.take().is_some();
        (self.reading.opening, self.reading.sought) = (false, None);
        self.reading.followed = typewriter;
        if announced && self.scroll != shown {
            self.pointed.forget();
            cx.emit(EditorEvent::Scrolled);
        }
        let across = line.map(|line| self.across(caret_row, line, g));
        self.hold(g, across, kept.filter(|_| !followed));
    }

    pub(super) fn prepare_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        self.glide_on(cx);
        let typewriter = self.typewriter(cx);
        let notes = self.has_notes(cx);
        let scale = window.scale_factor();
        let title_chain = Typeface::SerifBold.chain(cx);
        let cfg = cx.global::<EditorConfig>();
        let engine = cfg.engine().clone();
        let measure = self.measure(cfg, bounds, scale, notes);
        let pad = measure.pad;
        let settings = cfg.settings();
        let caret_width = settings.caret_width;
        let highlight_line = settings.highlight_current_line;
        let ruled_lines = settings.ruled_lines;
        let (show_invisibles, show_fullwidth_spaces) = (settings.show_invisibles, settings.show_fullwidth_spaces);
        let (underline_names, every_name) = (settings.underline_names, settings.underline_every_name);
        let look = self.look.clone();
        let dark = look.as_ref().map_or(cfg.dark(), |l| l.is_dark());
        let colors = *cfg.colors_of(dark);
        let (bg, ink_c, secondary_c, dim_c) = match &look {
            Some(l) => (None, l.ink, l.secondary(), l.dimmed()),
            None => (Some(hsla(colors.page)), hsla(colors.ink), hsla(colors.ink3), hsla(colors.ink)),
        };
        let accent =
            look.as_ref().and_then(|l| l.frame_trim).map_or_else(|| hsla(colors.accent), |trim| rgb(trim).into());
        let multi = self.sources.len() > 1;
        let show_title = if multi { settings.continuous_titles } else { settings.show_title };
        let boundary = settings.continuous_boundary;
        let g = Rc::new(self.place(measure, title_chain, show_title, typewriter, bounds, scale));
        let key = {
            let mut h = DefaultHasher::new();
            (g.style.key(), g.title_style.key(), g.show_title, g.band.to_bits()).hash(&mut h);
            h.finish()
        };
        // The first frame has nothing in view to go by yet.
        let before = self.geom.replace(Rc::clone(&g));
        let relaid = self.layout_key != key;
        if relaid {
            // Scrolled and laid out anew in one frame: the words to go back
            // to are the ones scrolled to.
            if let Some(old) = &before
                && self.layout_key != 0
                && self.reading.is_behind(self.layout_key, self.scroll)
            {
                self.hold(old, self.caret_across(old), None);
            }
            self.layout_key = key;
            self.comp_rows.clear();
            let anchor = self.anchor_row().filter(|_| before.is_some()).map(|a| (a, self.scroll - self.rows.start(a)));
            self.rows.invalidate(Self::estimate(&g));
            if let Some((a, off)) = anchor {
                self.scroll = self.rows.start(a) + off;
            }
            self.scroll = g.whole_lines(self.scroll);
            self.reading.stop();
            self.comp_layout = None;
            self.idle_row = 0;
        }
        let kept = self.reading.held().filter(|_| relaid && before.is_some());
        let resized = before.as_ref().is_some_and(|old| old.viewport != g.viewport || old.mode != g.mode);
        // With typewriter scrolling, a view that changes size (the window
        // going full screen for focus mode) keeps the caret's line in its
        // middle, unless the reader is elsewhere.
        if typewriter && self.selecting.is_none() {
            let switched_on = before.is_some() && !self.reading.followed;
            if switched_on || ((resized || relaid) && self.reading.holds_the_caret()) {
                self.autoscroll.get_or_insert(By::Host);
            }
        }
        let covered = resized && !relaid && self.reading.holds_the_caret();
        config::register_pending_fonts(cx);
        self.sync(cx);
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
        let near = self.visible_rows(g.viewport);
        self.rows.evict_layouts(near.start.saturating_sub(40)..near.end + 40, caret_row);
        let caret_off = self.caret_offset();
        let caret = caret_layout.as_ref().map(|l| l.caret(caret_off, self.aff));
        self.settle(&g, kept, covered, &engine, cx);
        let margin = self.write_margin(&g, &engine, &colors, cx);
        pending |= self.reading.is_gliding();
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

        // From `i0` to `i1` along the lines, and the whole view across them.
        let sheet = |i0: f32, i1: f32| {
            match self.mode {
                WritingMode::Horizontal => {
                    Bounds::from_corners(point(px(i0), bounds.top()), point(px(i1), bounds.bottom()))
                }
                WritingMode::Vertical => {
                    Bounds::from_corners(point(bounds.left(), px(i0)), point(bounds.right(), px(i1)))
                }
            }
            .intersect(&bounds)
        };
        let backdrop = self.regular_paper(cx).filter(|p| p.visible_backdrop().is_some());
        let paper = match (&look, &g.page) {
            (Some(l), _) if l.frame_trim.is_some() => None,
            (Some(l), _) if l.sheet => {
                Some((sheet(g.origin_inline - pad, g.origin_inline + g.style.line_length + pad), l.paper))
            }
            (Some(l), _) => Some((bounds, l.paper)),
            (None, page) => bg.map(|c| match backdrop.zip(page.as_ref()) {
                Some((paper, p)) => {
                    let from = g.origin_inline - p.start;
                    let opacity = f32::from(paper.appearance.paper_opacity) / 100.0;
                    (sheet(from + p.paper.0, from + p.paper.1), c.opacity(opacity))
                }
                None => (bounds, c),
            }),
        };
        // The part of the view with lines in it. Past the last whole one the
        // page stays blank. A look is blank before the first one too, and has
        // room there for the rule that line starts at.
        let rule = if look.is_some() { g.hair() } else { 0.0 };
        let clip = match self.mode {
            WritingMode::Horizontal => {
                let top = g.origin_block - g.lead;
                Bounds::from_corners(
                    point(bounds.left(), px(top - rule)),
                    point(bounds.right(), px(top + g.viewport)),
                )
            }
            WritingMode::Vertical => {
                let right = g.origin_block + g.lead;
                Bounds::from_corners(
                    point(px(right - g.viewport), bounds.top()),
                    point(px(right + rule), bounds.bottom()),
                )
            }
        }
        .intersect(&bounds);
        let mut f = Frame {
            bg: paper,
            casts_shadow: !colors.eink,
            clip,
            rules: Vec::new(),
            ink: ink_c,
            selection: hsla(colors.pick),
            warning: hsla(colors.warning),
            inserted: hsla(colors.link.line),
            deleted: hsla(colors.danger),
            draws: Vec::new(),
            quads: Vec::new(),
            invisibles: Vec::new(),
            names: Vec::new(),
            links: Vec::new(),
            name_ink: hsla(colors.name),
            lines: Vec::new(),
            waves: Vec::new(),
            passages: Vec::new(),
            margin,
            caret: None,
            vertical: self.mode == WritingMode::Vertical,
            scale,
            pending_layout: pending,
        };
        let around = px(g.style.size * 2.0);
        let cull = Bounds::from_corners(
            point(clip.left() - around, clip.top() - around),
            point(clip.right() + around, clip.bottom() + around),
        );
        let reg_count = cx.global::<EditorConfig>().engine().fonts.face_count();
        let faces = || g.style.chain.iter().chain(&g.title_style.chain).copied();
        if self.fonts_cache.0 != reg_count || faces().any(|id| !self.fonts_cache.1.contains_key(&id)) {
            let cfg = cx.global::<EditorConfig>();
            let map: HashMap<FaceId, FontId> = faces()
                .chain(cfg.engine().fonts.faces().iter().map(|f| f.id))
                .filter_map(|id| config::font_id(cx, id).map(|fid| (id, fid)))
                .collect();
            self.fonts_cache = (reg_count, Rc::new(map));
        }
        let fonts = Rc::clone(&self.fonts_cache.1);
        // On whole pixels, where the ruled lines are.
        let scroll = g.snap(self.scroll);
        let ctx = GlyphCtx { place: Scrolled { geom: &g, scroll }, cull, fonts: &fonts };
        let pitch = g.style.pitch;
        let vis = self.visible_rows(g.viewport);
        let ruling = Ruling {
            ink: match &look {
                Some(l) => l.ruled.then(|| Hsla { a: 0.16, ..ink_c }),
                None => ruled_lines.then(|| hsla(colors.rule)),
            },
            edge: hsla(colors.edge),
            endless: look.is_some() || typewriter,
            spaced: boundary == BoundaryStyle::Space,
        };
        f.rules = self.rule_page(&g, &ruling, vis.clone(), scroll);
        if highlight_line
            && self.sel.is_empty()
            && self.focus.is_focused(window)
            && let Some(c) = &caret
        {
            // The box between the rules on either side of the line.
            let b0 = self.rows.start(caret_row) + c.line as f32 * pitch + g.box_start(0);
            let past = g.page.as_ref().map_or(g.margin * 0.5, Page::pad);
            let mut band = ink_c;
            band.a = if dark { 0.08 } else { 0.05 };
            f.fill(g.band(-past, g.style.line_length + past, (b0, b0 + pitch - g.hair()), scroll), band);
        }
        if underline_names && !every_name {
            // The last paragraph in view of each document.
            let mut read_to: Vec<(usize, usize)> = Vec::new();
            for row in vis.clone() {
                let RowRef::Para(src, para) = self.rows.locate(row) else { continue };
                match read_to.last_mut() {
                    Some((s, last)) if *s == src => *last = para,
                    _ => read_to.push((src, para)),
                }
            }
            for (src, last) in read_to {
                f.pending_layout |= !self.read_first_uses(src, last, cx);
            }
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
        let active = crate::colors::find_colors(&colors, true);
        let other = crate::colors::find_colors(&colors, false);
        let mut active_quads = Vec::new();
        let mut matches = Vec::new();
        let pick_ink = hsla(colors.pick_ink);
        let normal_ink = |glyph: &PGlyph, color| match glyph.kind {
            GlyphKind::Tofu(_) => secondary_c,
            GlyphKind::Emoji(_) => ink_c,
            _ => color,
        };
        for row in vis {
            let pb = self.rows.start(row);
            let (src, i) = match self.rows.locate(row) {
                RowRef::Heading(src) => {
                    let band = g.band_before(src);
                    let title = self.layout_row(row, &g, &engine, cx);
                    // Between documents, so none above the first. The ruled
                    // lines on either side of the empty one do as well.
                    let ruled_off = title.is_some() && ruling.ink.is_some() && look.is_none();
                    if boundary == BoundaryStyle::Line && band > 0.0 && !ruled_off {
                        let color = if look.is_some() { secondary_c } else { hsla(colors.line_firm) };
                        // Halfway between the rules, and so between the texts.
                        let b0 = pb + g.rule(0).0 + band / 2.0;
                        f.fill(g.line(0.0, g.style.line_length, b0, g.pixels(1.0), scroll), color);
                    }
                    if let Some(l) = title {
                        let unwritten = self.rows.paras(src) == 1 && self.rows.row(row + 1).para.text.is_empty();
                        let color = match lit {
                            Some(_) => dim_c,
                            None if unwritten => secondary_c,
                            None => ink_c,
                        };
                        let pb = pb + band + g.title_shift();
                        emit_glyphs(&mut f.draws, &l, pb, |g| normal_ink(g, color), &ctx, cx);
                    }
                    continue;
                }
                RowRef::Para(src, i) => (src, i),
            };
            let Some(l) = self.layout_row(row, &g, &engine, cx) else { continue };
            let marks_names = (underline_names || self.traced.is_some()) && self.comp_at(src, i).is_none();
            let names = marks_names.then(|| self.names_in(row, src, cx));
            let comp = self.comp_at(src, i);
            if show_invisibles || show_fullwidth_spaces {
                let mut faint = secondary_c;
                faint.a = if dark { 0.45 } else { 0.42 };
                let composed = comp.map(|c| c.composed_paragraph(self.doc(src, cx)).0.text);
                let text = composed.as_deref().unwrap_or(&self.rows.row(row).para.text);
                emit_invisibles(&mut f, &l, text, pb, faint, show_invisibles, &g, cull, scroll);
            }
            // Marks on words are as wide as the characters and a hair more,
            // clear of the readings and of the next line.
            let on_line = |line: usize, i0: f32, i1: f32| {
                let (b0, b1) = g.marked(l.line_em(line));
                g.band(i0, i1, (pb + b0, pb + b1), scroll)
            };
            let break_rect = || {
                let last = l.line_count() - 1;
                let ext = l.lines.get(last).map(|x| x.extent).unwrap_or(0.0);
                on_line(last, ext, ext + g.style.size * 0.5)
            };
            let active_comments: &[usize] =
                vis_comments.iter().find(|(s, _)| *s == src).map_or(&[], |(_, v)| v.as_slice());
            if let Some(found) = &names {
                let comments = self.source(src).read(cx).comments();
                let para_len = self.rows.row(row).para.text.len();
                link_spans_in_para(comments, active_comments, i, para_len, &mut link_spans);
                let marked = |m: &NameMatch| {
                    self.name_line(m, DocPos::new(src, Pos::new(i, m.range.start)), underline_names, every_name)
                };
                super::names::emit_names(&mut f, found, &link_spans, src, i, &l, pb, &ctx, marked);
            }
            if src == 0 && comp.is_none() {
                self.changes.paint(&mut f, i, &self.rows.row(row).para, &l, pb, &ctx);
            }
            if comp.is_none() && !active_comments.is_empty() {
                let comments = self.source(src).read(cx).comments();
                let para_len = self.rows.row(row).para.text.len();
                for &k in active_comments {
                    let c = &comments[k];
                    let is_active =
                        self.active_comment.as_deref() == Some(c.id.as_str()) || self.heads.lights(src, &c.id);
                    if !c.touches_para(i) {
                        continue;
                    }
                    let noted = self.heads.has(src, &c.id);
                    let passage = |bounds| Passage { src, id: c.id.clone(), bounds };
                    let broken = c.target().is_some() && self.broken_links.contains(&c.id);
                    let ink = note_ink::of(&c.kind, &colors);
                    let texture = note_ink::texture(&c.kind, &colors);
                    let mut wash = hsla(if is_active { ink.active } else { ink.fill });
                    // What is settled steps back, but can still be found.
                    if c.kind == (Kind::Revision { resolved: true }) && !is_active {
                        wash.a *= 0.55;
                    }
                    if c.start == c.end {
                        let caret = l.caret(c.start.off.min(para_len), ruqoku_text::Affinity::Downstream);
                        let (_, e1) = l.line_em(caret.line);
                        let half = (g.style.size * 0.22).max(3.0);
                        let (i0, i1) = ((caret.inline - half).max(0.0), caret.inline + half);
                        if noted {
                            f.passages.push(passage(on_line(caret.line, i0, i1)));
                        }
                        let thick = g.thick_after(g.pixels(if is_active { 3.5 } else { 2.5 }));
                        f.lines.push((g.line(i0, i1, pb + g.after(e1, thick), thick, scroll), hsla(ink.line)));
                    } else {
                        let a = if i == c.start.para { c.start.off.min(para_len) } else { 0 };
                        let b_off = if i == c.end.para { c.end.off.min(para_len) } else { para_len };
                        if a < b_off {
                            for (line, i0, i1) in l.range_rects(a..b_off) {
                                f.wash(on_line(line, i0, i1), wash, texture);
                                if noted {
                                    f.passages.push(passage(on_line(line, i0, i1)));
                                }
                                if broken {
                                    let (_, e1) = l.line_em(line);
                                    let b = pb + e1 + 2.0;
                                    f.waves.push(Wave {
                                        from: g.point(i0, b, scroll),
                                        to: g.point(i1, b, scroll),
                                        thickness: 1.4,
                                        color: hsla(ink.line.film(0.6)),
                                    });
                                }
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
                    let (quads, color): (_, Background) = if current {
                        (&mut active_quads, active.fill.into())
                    } else {
                        (&mut f.quads, other.fill.into())
                    };
                    let start = if m.start.pos.para == i { m.start.pos.off } else { 0 };
                    let end = if m.end.pos.para == i { m.end.pos.off } else { self.rows.row(row).para.text.len() };
                    mark_cells(&mut matches, &l, start..end, m.ruby.is_some(), current);
                    match m.ruby {
                        None => {
                            for (line, i0, i1) in l.range_rects(start..end) {
                                quads.push((on_line(line, i0, i1), color));
                            }
                            if i < m.end.pos.para {
                                quads.push((break_rect(), color));
                            }
                        }
                        Some(span) => {
                            for rb in l.rubies.iter().filter(|rb| rb.span == span) {
                                let pb = pb - g.lift;
                                let across = (pb + rb.block0, pb + rb.block1);
                                let r = g.band(rb.inline0, rb.inline1, across, scroll);
                                quads.push((r, color));
                            }
                        }
                    }
                    k += 1;
                }
            }
            let picked = (!selected_base && self.composing.is_none() && !self.sel.is_empty() && self.sel.touches(src))
                .then(|| self.range_in(src, cx))
                .filter(|r| i >= r.start.para && i <= r.end.para)
                .map(|r| {
                    let end = if i == r.end.para { r.end.off } else { self.rows.row(row).para.text.len() };
                    (if i == r.start.para { r.start.off } else { 0 }..end, i < r.end.para || src < self.sel.end().src)
                });
            let caret_para = (src, i) == (h.src, h.pos.para);
            let picked_cells = picked.as_ref().map_or(0..0, |(r, _)| cells_in(&l, r.clone()));
            let ink_of = |glyph: &PGlyph| {
                let at = glyph.cluster as usize;
                let found = matches.get(at).and_then(|cell| match glyph.layer {
                    Layer::Base => cell.base,
                    Layer::Ruby => cell.ruby,
                    Layer::Mark => None,
                });
                // The selection's colour lies over every match but the current
                // one. Readings stand outside what is picked out.
                if found != Some(true) && glyph.layer == Layer::Base && picked_cells.contains(&at) {
                    return normal_ink(glyph, pick_ink);
                }
                if let Some(current) = found {
                    return if current { active.ink } else { other.ink };
                }
                let cluster = l.clusters.get(at);
                let lit = match &lit {
                    None => true,
                    Some(_) if !caret_para => false,
                    Some(Lit::Paragraph) => true,
                    Some(Lit::Line(n)) => cluster.is_none_or(|c| c.line == *n),
                    Some(Lit::Text(r)) => cluster.is_none_or(|c| r.contains(&(c.start as usize))),
                };
                normal_ink(glyph, if lit { ink_c } else { dim_c })
            };
            emit_glyphs(&mut f.draws, &l, pb, ink_of, &ctx, cx);
            if let Some((r, goes_on)) = picked {
                for (line, i0, i1) in l.range_rects(r) {
                    f.fill(on_line(line, i0, i1), f.selection);
                }
                if goes_on {
                    f.fill(break_rect(), f.selection);
                }
            }
            if let Some(c) = comp {
                let base = c.range.start;
                // The marked text underlined, and the clause being converted more heavily.
                let selected = c.selected.clone().filter(|s| s.end > s.start).map(|s| (s, 2.5));
                for (r, thickness) in std::iter::once((0..c.text.len(), 1.0)).chain(selected) {
                    for (line, i0, i1) in l.range_rects(base + r.start..base + r.end) {
                        let (_, e1) = l.line_em(line);
                        let thick = g.thick_after(g.pixels(thickness));
                        f.lines.push((g.line(i0, i1, pb + g.after(e1, thick), thick, scroll), ink_c));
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
                        f.waves.push(Wave {
                            from: g.point(i0, b, scroll),
                            to: g.point(i1, b, scroll),
                            thickness: 1.0,
                            color: f.warning,
                        });
                    }
                }
            }
        }
        // Adjacent digit matches can share a horizontal-in-vertical cell.
        // The current match wins, just as it does for the glyphs.
        f.quads.extend(active_quads);
        let caret_rect = caret.as_ref().map(|c| {
            let pb = self.rows.start(caret_row);
            let half = caret_width / 2.0;
            match c.in_cell {
                Some((b, i0, i1)) => g.rect(i0, i1, pb + b - half, pb + b + half, scroll),
                None => {
                    let middle = pb + (c.block0 + c.block1) / 2.0;
                    // A little past the characters on either side.
                    let reach = g.style.size * 0.65;
                    g.rect(c.inline - half, c.inline + half, middle - reach, middle + reach, scroll)
                }
            }
        });
        let across = caret.as_ref().map(|c| self.across(caret_row, c.line, &g));
        self.note_caret(across, caret_rect, &g, cx);
        if self.focus.is_focused(window) && (self.blink_on || self.composing.is_some()) {
            f.caret = caret_rect.map(|r| (r, accent));
        }
        f
    }
}

#[derive(Clone, Copy, Default)]
struct MatchCell {
    base: Option<bool>,
    ruby: Option<bool>,
}

fn mark_cells(cells: &mut Vec<MatchCell>, l: &ParagraphLayout, range: Range<usize>, ruby: bool, current: bool) {
    let marked = cells_in(l, range);
    if marked.is_empty() {
        return;
    }
    cells.resize(l.clusters.len(), MatchCell::default());
    for cell in &mut cells[marked] {
        let hit = if ruby { &mut cell.ruby } else { &mut cell.base };
        *hit = Some(current || *hit == Some(true));
    }
}

/// The clusters that a colour laid under `range` is under.
fn cells_in(l: &ParagraphLayout, range: Range<usize>) -> Range<usize> {
    let clusters = &l.clusters;
    let mut a = clusters.partition_point(|c| c.end as usize <= range.start);
    let mut b = clusters.partition_point(|c| (c.start as usize) < range.end);
    if a >= b {
        return 0..0;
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
    a..b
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
