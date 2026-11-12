//! The editor view: one document in one writing mode (§5), painted by a
//! custom element (§20.4) and fed by the platform input handler (§20.5).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontId, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder,
    Pixels, Point, Render, ScrollDelta, ScrollEvent, SharedString, Style as GStyle, Subscription, TextAlign,
    TextRun, UTF16Selection, Window, div, fill, font, outline, point, prelude::*, px, relative, rgb,
};

use ruqoku_core::assists;
use ruqoku_core::doc::{Document, ExplicitMark, Mark, Paragraph, Pos};
use ruqoku_core::edit::{self, InsertMode};
use ruqoku_core::history::{Selection, StepKind};
use ruqoku_core::i18n;
use ruqoku_core::notation;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::TabInserts;
use ruqoku_core::text;
use ruqoku_core::warnings;
use ruqoku_text::layout::ParagraphLayout;
use ruqoku_text::{Affinity, Engine, GlyphKind, Style};

use crate::actions::*;
use crate::config::{self, EditorConfig};
use crate::ime::{self, Composition, Target, Utf16Map};
use crate::model::{DocEvent, DocModel};
use crate::ruby::{RubyPopover, RubyPopoverEvent};

/// Events for the surrounding shell.
#[derive(Clone, Debug)]
pub enum EditorEvent {
    /// A brief hint to show (RB-3, RB-9).
    Hint(String),
    /// Caret or selection moved.
    SelectionChanged,
    ModeChanged(WritingMode),
    ZoomChanged(f32),
    Blurred,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Granularity {
    Char,
    Word,
    Para,
}

#[derive(Default)]
struct LayoutCache {
    style_key: u64,
    entries: HashMap<usize, (Arc<Paragraph>, Arc<ParagraphLayout>)>,
    composed: Option<(Composition, usize, Arc<ParagraphLayout>)>,
    title: Option<(String, u64, Arc<ParagraphLayout>)>,
}

/// Geometry of the last frame, for events and the input handler.
#[derive(Clone)]
struct Geom {
    #[allow(dead_code)]
    bounds: Bounds<Pixels>,
    mode: WritingMode,
    style: Style,
    /// Screen x (horizontal) or y (vertical) of inline 0.
    origin_inline: f32,
    /// Screen y (horizontal) or x (vertical) of block 0.
    origin_block: f32,
    viewport: f32,
    /// Block start of every paragraph, plus the end (document coordinates).
    starts: Vec<f32>,
    title_extent: f32,
}

impl Geom {
    fn point(&self, inline: f32, block: f32, scroll: f32) -> Point<Pixels> {
        match self.mode {
            WritingMode::Horizontal => point(px(self.origin_inline + inline), px(self.origin_block + block - scroll)),
            WritingMode::Vertical => point(px(self.origin_block - (block - scroll)), px(self.origin_inline + inline)),
        }
    }

    fn rect(&self, i0: f32, i1: f32, b0: f32, b1: f32, scroll: f32) -> Bounds<Pixels> {
        let a = self.point(i0, b0, scroll);
        let b = self.point(i1, b1, scroll);
        Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
    }

    /// (inline, document block) for a screen point.
    fn unmap(&self, p: Point<Pixels>, scroll: f32) -> (f32, f32) {
        match self.mode {
            WritingMode::Horizontal => (p.x.as_f32() - self.origin_inline, p.y.as_f32() - self.origin_block + scroll),
            WritingMode::Vertical => (p.y.as_f32() - self.origin_inline, self.origin_block - p.x.as_f32() + scroll),
        }
    }

    fn para_at(&self, block: f32) -> usize {
        let n = self.starts.len().saturating_sub(1);
        self.starts[..n].partition_point(|&s| s <= block).saturating_sub(1)
    }
}

pub struct EditorView {
    focus: FocusHandle,
    pub doc: Entity<DocModel>,
    sel: Selection,
    aff: Affinity,
    goal: Option<f32>,
    pub mode: WritingMode,
    pub zoom: f32,
    scroll: f32,
    autoscroll: bool,
    comp: Option<Composition>,
    /// The multi-paragraph selection the current composition replaces when
    /// committed; until then the document is unchanged (IM-4, IM-8).
    comp_replaces: Option<Selection>,
    cache: LayoutCache,
    geom: Option<Geom>,
    lens16: (u64, Vec<usize>),
    blink_on: bool,
    last_input: Instant,
    selecting: Option<Granularity>,
    drag_origin: Option<Range<Pos>>,
    ruby: Option<Entity<RubyPopover>>,
    seen_version: u64,
    cfg_gen: u64,
    _subs: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for EditorView {}

impl Focusable for EditorView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

const BLINK: Duration = Duration::from_millis(530);

impl EditorView {
    pub fn new(doc: Entity<DocModel>, mode: WritingMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let mut subs = Vec::new();
        subs.push(cx.observe(&doc, |this: &mut Self, _, cx| {
            this.on_doc_changed(cx);
            cx.notify();
        }));
        subs.push(cx.observe_global::<EditorConfig>(|this: &mut Self, cx| {
            let g = cx.global::<EditorConfig>().generation;
            if g != this.cfg_gen {
                this.cfg_gen = g;
                this.autoscroll = true;
                cx.notify();
            }
        }));
        subs.push(cx.on_blur(&focus, window, |this: &mut Self, window, cx| this.on_blur(window, cx)));
        subs.push(cx.on_focus(&focus, window, |this: &mut Self, _, cx| {
            this.blink_on = true;
            cx.notify();
        }));
        let version = doc.read(cx).buffer.version;
        let mut v = EditorView {
            focus,
            doc,
            sel: Selection::caret(Pos::default()),
            aff: Affinity::Downstream,
            goal: None,
            mode,
            zoom: 1.0,
            scroll: 0.0,
            autoscroll: true,
            comp: None,
            comp_replaces: None,
            cache: LayoutCache::default(),
            geom: None,
            lens16: (u64::MAX, Vec::new()),
            blink_on: true,
            last_input: Instant::now(),
            selecting: None,
            drag_origin: None,
            ruby: None,
            seen_version: version,
            cfg_gen: cx.global::<EditorConfig>().generation,
            _subs: subs,
        };
        v.start_blink(cx);
        v
    }

    fn start_blink(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;
                let Ok(keep) = this.update(cx, |v: &mut EditorView, cx| {
                    let blink = cx.global::<EditorConfig>().settings.caret_blink;
                    if v.last_input.elapsed() < BLINK || !blink {
                        if !v.blink_on {
                            v.blink_on = true;
                            cx.notify();
                        }
                    } else {
                        v.blink_on = !v.blink_on;
                        cx.notify();
                    }
                    true
                }) else {
                    break;
                };
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ state access

    pub fn selection(&self) -> Selection {
        self.sel
    }

    pub fn is_composing(&self) -> bool {
        self.comp.is_some()
    }

    pub fn set_selection(&mut self, sel: Selection, cx: &mut Context<Self>) {
        let doc = self.doc.read(cx).doc();
        let sel = Selection::new(doc.clamp(sel.anchor), doc.clamp(sel.head));
        self.change_selection(sel, Affinity::Downstream, cx);
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    pub fn set_scroll(&mut self, s: f32) {
        self.scroll = s.max(0.0);
        self.autoscroll = false;
    }

    pub fn set_mode(&mut self, mode: WritingMode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            self.goal = None;
            self.autoscroll = true;
            cx.emit(EditorEvent::ModeChanged(mode));
            cx.notify();
        }
    }

    pub fn set_zoom(&mut self, z: f32, cx: &mut Context<Self>) {
        let z = (z * 10.0).round() / 10.0;
        self.zoom = z.clamp(0.5, 3.0);
        self.autoscroll = true;
        cx.emit(EditorEvent::ZoomChanged(self.zoom));
        cx.notify();
    }

    fn on_doc_changed(&mut self, cx: &mut Context<Self>) {
        let m = self.doc.read(cx);
        let v = m.buffer.version;
        if v != self.seen_version {
            // Another view (or a command from outside) changed the text: keep the selection valid.
            let doc = m.doc();
            self.sel = Selection::new(doc.clamp(self.sel.anchor), doc.clamp(self.sel.head));
            self.seen_version = v;
        }
    }

    fn on_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // IM-5: losing focus commits the composition in place.
        if self.comp.is_some() {
            self.commit_composition(window, cx);
        }
        // TA-9: a pane change counts as the caret leaving the paragraph.
        let para = self.sel.head.para;
        self.caret_leave(para, cx);
        self.doc.update(cx, |m, cx| {
            m.buffer.history.close_group();
            cx.emit(DocEvent::Flush);
        });
        cx.emit(EditorEvent::Blurred);
        cx.notify();
    }

    /// Commits any composition (AS-8: before a flush on quit).
    pub fn commit_composition(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.comp.take() {
            self.sel = self.comp_target(&c);
            self.insert_text(&c.text, true, cx);
        }
    }

    /// The text a committed composition replaces.
    fn comp_target(&mut self, c: &Composition) -> Selection {
        self.comp_replaces.take().unwrap_or(Selection::new(Pos::new(c.para, c.range.start), Pos::new(c.para, c.range.end)))
    }

    // ------------------------------------------------------------ editing core

    fn touch(&mut self, cx: &mut Context<Self>) {
        self.last_input = Instant::now();
        self.blink_on = true;
        self.autoscroll = true;
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    fn run_plan(&mut self, plan: assists::Plan, cx: &mut Context<Self>) {
        let before = self.sel;
        let after = self.doc.update(cx, |m, cx| {
            let s = m.buffer.run(plan, before);
            cx.emit(DocEvent::Edited);
            cx.notify();
            s
        });
        self.seen_version = self.doc.read(cx).buffer.version;
        self.sel = after;
        self.aff = Affinity::Downstream;
        self.goal = None;
        self.touch(cx);
    }

    fn insert_text(&mut self, s: &str, from_ime: bool, cx: &mut Context<Self>) {
        if self.doc.read(cx).buffer.read_only {
            return;
        }
        let s = notation::normalize_line_endings(s);
        let m = self.doc.read(cx);
        let plan = assists::on_insert(m.doc(), self.sel, &s, from_ime, &m.buffer.assist, &m.assist);
        self.run_plan(plan, cx);
    }

    fn replace_with(&mut self, kind: StepKind, frag: Vec<Paragraph>, mode: InsertMode, cx: &mut Context<Self>) {
        let before = self.sel;
        let r = self.doc.update(cx, |m, cx| {
            let e = m.buffer.replace(kind, before.range(), &frag, mode, before);
            if e.is_some() {
                cx.emit(DocEvent::Edited);
                cx.notify();
            }
            e
        });
        if let Some(e) = r {
            self.seen_version = self.doc.read(cx).buffer.version;
            self.sel = Selection::caret(e.inserted_end);
            self.goal = None;
            self.touch(cx);
        }
    }

    fn change_selection(&mut self, sel: Selection, aff: Affinity, cx: &mut Context<Self>) {
        let old = self.sel.head.para;
        self.sel = sel;
        self.aff = aff;
        self.doc.update(cx, |m, _| m.buffer.history.close_group());
        if sel.head.para != old {
            self.caret_leave(old, cx);
        }
        self.touch(cx);
        #[cfg(target_os = "linux")]
        if !self.sel.is_empty() {
            let frag = self.doc.read(cx).doc().fragment(self.sel.range());
            cx.write_to_primary(ClipboardItem::new_string(notation::write_fragment(&frag)));
        }
    }

    /// TA-9 when the caret leaves `para`.
    fn caret_leave(&mut self, para: usize, cx: &mut Context<Self>) {
        let m = self.doc.read(cx);
        if m.buffer.read_only || para >= m.doc().len() {
            return;
        }
        let plan = assists::on_caret_leave(m.doc(), para, self.sel, &m.buffer.assist, &m.assist);
        if plan.event.is_empty() && plan.assists.is_empty() {
            self.doc.update(cx, |m, _| m.buffer.assist = plan.state);
            return;
        }
        let before = self.sel;
        self.doc.update(cx, |m, cx| {
            m.buffer.run(plan, before);
            cx.emit(DocEvent::Edited);
            cx.notify();
        });
        self.seen_version = self.doc.read(cx).buffer.version;
        let doc = self.doc.read(cx).doc();
        self.sel = Selection::new(doc.clamp(self.sel.anchor), doc.clamp(self.sel.head));
    }

    fn hint(&mut self, key: &str, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Hint(i18n::t(key)));
    }

    // ------------------------------------------------------------ layout

    fn compute_style(&self, cfg: &EditorConfig, bounds: Bounds<Pixels>) -> (Style, f32, f32) {
        let s = &cfg.settings;
        let ap = s.appearance(self.mode);
        let size = (ap.size * self.zoom).round().max(4.0);
        let chain = cfg.engine.fonts.chain(&ap.font, 400);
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
        (style, margin, size)
    }

    fn layout_para(&mut self, i: usize, doc: &Document, engine: &Engine, style: &Style) -> Arc<ParagraphLayout> {
        if let Some(c) = self.comp.as_ref().filter(|c| c.para == i) {
            let ptr = Arc::as_ptr(doc.para_arc(i)) as usize;
            if let Some((cc, p, l)) = &self.cache.composed {
                if cc == c && *p == ptr {
                    return l.clone();
                }
            }
            let (cp, _) = c.composed_paragraph(doc);
            let l = Arc::new(engine.layout(&cp, style));
            self.cache.composed = Some((c.clone(), ptr, l.clone()));
            return l;
        }
        let arc = doc.para_arc(i);
        let ptr = Arc::as_ptr(arc) as usize;
        if let Some((_, l)) = self.cache.entries.get(&ptr) {
            return l.clone();
        }
        let l = Arc::new(engine.layout(arc, style));
        self.cache.entries.insert(ptr, (arc.clone(), l.clone()));
        l
    }

    fn cached_extent(&self, i: usize, doc: &Document, style: &Style) -> f32 {
        if self.hidden(i) {
            return 0.0;
        }
        if self.comp.as_ref().is_some_and(|c| c.para == i) {
            if let Some((_, _, l)) = &self.cache.composed {
                return l.extent();
            }
        }
        let arc = doc.para_arc(i);
        match self.cache.entries.get(&(Arc::as_ptr(arc) as usize)) {
            Some((_, l)) => l.extent(),
            None => {
                let cpl = (style.line_length / style.size.max(1.0)).max(1.0);
                let chars = arc.text.chars().count() as f32;
                (chars / cpl).ceil().max(1.0) * style.pitch
            }
        }
    }

    /// The layout of paragraph `i` with the last frame's style.
    fn layout_of(&mut self, i: usize, cx: &mut Context<Self>) -> Option<Arc<ParagraphLayout>> {
        let g = self.geom.clone()?;
        let engine = cx.global::<EditorConfig>().engine.clone();
        let doc = self.doc.read(cx).doc().clone();
        if i >= doc.len() {
            return None;
        }
        Some(self.layout_para(i, &doc, &engine, &g.style))
    }

    /// Whether paragraph `i` is hidden by a composition spanning paragraphs.
    fn hidden(&self, i: usize) -> bool {
        self.comp.as_ref().is_some_and(|c| c.hides(i))
    }

    /// The offset in the paragraph's layout text for a document position (composition aware).
    fn layout_offset(&self, p: Pos) -> usize {
        match &self.comp {
            Some(c) if c.para == p.para => {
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

    fn prepare_frame(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Frame {
        let cfg = cx.global::<EditorConfig>();
        let engine = cfg.engine.clone();
        let (style, margin, _) = self.compute_style(cfg, bounds);
        let settings = cfg.settings.clone();
        let palette = if cfg.dark { settings.palette_dark } else { settings.palette_light };
        let (bg, ink, secondary) = palette.colors();
        let accent = settings.accent.rgb();
        let key = style.key();
        if self.cache.style_key != key {
            self.cache.entries.clear();
            self.cache.composed = None;
            self.cache.title = None;
            self.cache.style_key = key;
        }
        config::register_pending_fonts(cx);
        let m = self.doc.read(cx);
        let doc = m.doc().clone();
        let title = m.title.clone();
        let warn_closing = m.warn_closing.clone();
        let n = doc.len();

        // Title above the text (ED-38).
        let mut title_extent = 0.0;
        let mut title_layout = None;
        if settings.show_title && !title.trim().is_empty() {
            let mut ts = style.clone();
            ts.size = (style.size * 1.3).round();
            ts.pitch = (ts.size * 1.6).round();
            let tkey = ts.key();
            let l = match &self.cache.title {
                Some((t, k, l)) if *t == title && *k == tkey => l.clone(),
                _ => {
                    let l = Arc::new(engine.layout(&Paragraph::new(title.clone()), &ts));
                    self.cache.title = Some((title.clone(), tkey, l.clone()));
                    l
                }
            };
            title_extent = l.extent() + style.pitch;
            title_layout = Some(l);
        }

        let (origin_inline, origin_block, viewport) = match self.mode {
            WritingMode::Horizontal => {
                (bounds.left().as_f32() + (bounds.size.width.as_f32() - style.line_length) / 2.0, bounds.top().as_f32() + margin * 0.5, bounds.size.height.as_f32())
            }
            WritingMode::Vertical => (bounds.top().as_f32() + margin, bounds.right().as_f32() - margin * 0.5, bounds.size.width.as_f32()),
        };

        // Anchor the scroll position to a paragraph so corrections above do not jump (AR-6).
        let anchor = self.geom.as_ref().filter(|g| g.starts.len() == n + 1 && g.mode == self.mode).map(|g| {
            let i = g.para_at(self.scroll);
            (i, self.scroll - g.starts[i])
        });

        // Extents (laid out or estimated) and visible layouts.
        let mut starts = Vec::with_capacity(n + 1);
        let mut acc = title_extent;
        for i in 0..n {
            starts.push(acc);
            acc += self.cached_extent(i, &doc, &style);
        }
        starts.push(acc);
        if let Some((i, off)) = anchor {
            if !self.autoscroll {
                self.scroll = starts[i] + off;
            }
        }
        let visible = |starts: &[f32], scroll: f32| -> Range<usize> {
            let lo = scroll - viewport * 0.5;
            let hi = scroll + viewport * 1.5;
            let a = starts[..n].partition_point(|&s| s <= lo).saturating_sub(1);
            let b = starts[..n].partition_point(|&s| s < hi);
            a..b.max(a + 1).min(n)
        };
        // Lay out visible paragraphs, then refresh the extents.
        let mut changed = false;
        let vis = visible(&starts, self.scroll);
        for i in vis.clone() {
            if self.hidden(i) {
                continue;
            }
            let before = starts[i + 1] - starts[i];
            let l = self.layout_para(i, &doc, &engine, &style);
            if (l.extent() - before).abs() > 0.01 {
                changed = true;
            }
        }
        // Caret paragraph is always laid out (ED-20).
        let caret_para = self.sel.head.para.min(n.saturating_sub(1));
        let caret_layout = self.layout_para(caret_para, &doc, &engine, &style);
        // Idle work: lay out more paragraphs within a small budget (AR-7).
        let t0 = Instant::now();
        let mut pending = false;
        for i in 0..n {
            if t0.elapsed() > Duration::from_millis(3) {
                pending = true;
                break;
            }
            let ptr = Arc::as_ptr(doc.para_arc(i)) as usize;
            if !self.cache.entries.contains_key(&ptr) && self.comp.as_ref().is_none_or(|c| c.para != i) {
                self.layout_para(i, &doc, &engine, &style);
                changed = true;
            }
        }
        if changed {
            let mut acc = title_extent;
            for i in 0..n {
                starts[i] = acc;
                acc += self.cached_extent(i, &doc, &style);
            }
            starts[n] = acc;
            if let Some((i, off)) = anchor {
                if !self.autoscroll {
                    self.scroll = starts[i] + off;
                }
            }
        }
        // Scroll the caret into view with two lines of margin (ED-20).
        let caret_off = self.layout_offset(self.sel.head);
        let caret_off = match &self.comp {
            Some(c) if c.para == self.sel.head.para => {
                c.range.start + c.selected.as_ref().map(|s| s.end).unwrap_or(c.text.len()).min(c.text.len())
            }
            _ => caret_off,
        };
        let caret = caret_layout.caret(caret_off, self.aff);
        let total = starts[n] + margin;
        if self.autoscroll {
            let cb0 = starts[caret_para] + caret.line as f32 * style.pitch;
            let cb1 = cb0 + style.pitch;
            let m2 = (style.pitch * 2.0).min(viewport / 3.0);
            if cb0 - m2 < self.scroll {
                self.scroll = cb0 - m2;
            } else if cb1 + m2 > self.scroll + viewport - margin {
                self.scroll = cb1 + m2 - viewport + margin;
            }
            self.autoscroll = false;
        }
        let max_scroll = (total - viewport + margin).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        let vis = visible(&starts, self.scroll);
        let geom = Geom { bounds, mode: self.mode, style: style.clone(), origin_inline, origin_block, viewport, starts, title_extent };

        // Prune layouts of paragraphs no longer in the document.
        if self.cache.entries.len() > n + 64 {
            let live: std::collections::HashSet<usize> = doc.paragraphs().iter().map(|a| Arc::as_ptr(a) as usize).collect();
            self.cache.entries.retain(|k, _| live.contains(k));
        }

        // ---- build the frame
        let to_hsla = |c: u32| -> Hsla { rgb(c).into() };
        let ink_c = to_hsla(ink);
        let mut f = Frame {
            bg: to_hsla(bg),
            ink: ink_c,
            secondary: to_hsla(secondary),
            accent: to_hsla(accent),
            selection: {
                let mut h: Hsla = rgb(accent).into();
                h.a = if palette.is_dark() { 0.35 } else { 0.22 };
                h
            },
            warning: if palette.is_dark() { rgb(0xE0A040).into() } else { rgb(0xC07020).into() },
            draws: Vec::new(),
            quads: Vec::new(),
            lines: Vec::new(),
            caret: None,
            caret_width: settings.caret_width,
            vertical: self.mode == WritingMode::Vertical,
            pending_layout: pending,
        };
        let cull = Bounds::from_corners(
            point(bounds.left() - px(style.size * 2.0), bounds.top() - px(style.size * 2.0)),
            point(bounds.right() + px(style.size * 2.0), bounds.bottom() + px(style.size * 2.0)),
        );
        let fonts_cfg: HashMap<ruqoku_text::FaceId, FontId> = {
            let cfg = cx.global::<EditorConfig>();
            style.chain.iter().chain(cfg.engine.fonts.faces().iter().map(|f| &f.id)).filter_map(|&id| cfg.fonts.font_id(id).map(|fid| (id, fid))).collect()
        };
        let scroll = self.scroll;
        let ctx = GlyphCtx { geom: &geom, cull, fonts: &fonts_cfg, ink: ink_c, scroll };
        if let Some(tl) = &title_layout {
            emit_glyphs(&mut f, tl, 0.0, &ctx, cx);
        }
        let sel_range = self.sel.range();
        let composing_para = self.comp.as_ref().map(|c| c.para);
        for i in vis.clone() {
            if self.hidden(i) {
                continue;
            }
            let l = self.layout_para(i, &doc, &engine, &style);
            let pb = geom.starts[i];
            emit_glyphs(&mut f, &l, pb, &ctx, cx);
            // Selection (not shown while composing).
            if self.comp.is_none() && !self.sel.is_empty() && i >= sel_range.start.para && i <= sel_range.end.para {
                let a = if i == sel_range.start.para { sel_range.start.off } else { 0 };
                let b = if i == sel_range.end.para { sel_range.end.off } else { doc.para(i).text.len() };
                for (line, i0, i1) in l.range_rects(a..b) {
                    let b0 = pb + line as f32 * style.pitch;
                    f.quads.push((geom.rect(i0, i1, b0, b0 + style.pitch, self.scroll), f.selection));
                }
                // The paragraph break itself.
                if i < sel_range.end.para {
                    let last = l.line_count() - 1;
                    let ext = l.lines.get(last).map(|x| x.extent).unwrap_or(0.0);
                    let b0 = pb + last as f32 * style.pitch;
                    f.quads.push((geom.rect(ext, ext + style.size * 0.5, b0, b0 + style.pitch, self.scroll), f.selection));
                }
            }
            // Composition underline (IM-2): thin, thick for the active clause; on the em-box end side.
            if composing_para == Some(i) {
                let c = self.comp.as_ref().unwrap();
                let base = c.range.start;
                let em_end_off = 1.5;
                for (line, i0, i1) in l.range_rects(base..base + c.text.len()) {
                    let (_, e1) = l.line_em(line);
                    let b = pb + e1 + em_end_off;
                    f.lines.push((geom.point(i0, b, self.scroll), geom.point(i1, b, self.scroll), 1.0, ink_c, false));
                }
                if let Some(s) = &c.selected {
                    if s.end > s.start {
                        for (line, i0, i1) in l.range_rects(base + s.start..base + s.end) {
                            let (_, e1) = l.line_em(line);
                            let b = pb + e1 + em_end_off;
                            f.lines.push((geom.point(i0, b, self.scroll), geom.point(i1, b, self.scroll), 2.5, ink_c, false));
                        }
                    }
                }
            } else if !warn_closing.is_empty() {
                // Convention warnings (TA-13), wavy, on the em-box end side.
                let mut ws = Vec::new();
                warnings::paragraph_warnings(&doc.para(i).text, i, &warn_closing, &mut ws);
                for w in ws {
                    for (line, i0, i1) in l.range_rects(w.start..w.end) {
                        let (_, e1) = l.line_em(line);
                        let b = pb + e1 + 2.0;
                        f.lines.push((geom.point(i0, b, self.scroll), geom.point(i1, b, self.scroll), 1.0, f.warning, true));
                    }
                }
            }
        }
        // Caret.
        let focused = self.focus.is_focused(window);
        if focused && (self.blink_on || self.comp.is_some()) {
            let pb = geom.starts[caret_para];
            let w = settings.caret_width;
            let r = match caret.in_cell {
                Some((b, i0, i1)) => geom.rect(i0, i1, pb + b - w / 2.0, pb + b + w / 2.0, self.scroll),
                None => geom.rect(caret.inline - w / 2.0, caret.inline + w / 2.0, pb + caret.block0, pb + caret.block1, self.scroll),
            };
            f.caret = Some((r, f.accent));
        }
        let _ = window;
        self.geom = Some(geom);
        f
    }

    // ------------------------------------------------------------ positions

    fn doc_len(&self, cx: &App) -> usize {
        self.doc.read(cx).doc().len()
    }

    fn para_text_len(&self, i: usize, cx: &App) -> usize {
        self.doc.read(cx).doc().para(i).text.len()
    }

    fn prev_char(&self, p: Pos, cx: &App) -> Pos {
        let doc = self.doc.read(cx).doc();
        if p.off > 0 {
            Pos::new(p.para, text::prev_boundary(&doc.para(p.para).text, p.off))
        } else if p.para > 0 {
            Pos::new(p.para - 1, doc.para(p.para - 1).text.len())
        } else {
            p
        }
    }

    fn next_char(&self, p: Pos, cx: &App) -> Pos {
        let doc = self.doc.read(cx).doc();
        let len = doc.para(p.para).text.len();
        if p.off < len {
            Pos::new(p.para, text::next_boundary(&doc.para(p.para).text, p.off))
        } else if p.para + 1 < doc.len() {
            Pos::new(p.para + 1, 0)
        } else {
            p
        }
    }

    fn word_bounds(&self, para: usize, cx: &App) -> Vec<usize> {
        let doc = self.doc.read(cx).doc();
        let t = &doc.para(para).text;
        if t.is_empty() {
            return vec![0];
        }
        icu_segmenter::WordSegmenter::new_auto(Default::default()).segment_str(t).collect()
    }

    fn prev_word(&self, p: Pos, cx: &App) -> Pos {
        if p.off == 0 {
            return self.prev_char(p, cx);
        }
        let doc = self.doc.read(cx).doc();
        let t = &doc.para(p.para).text;
        let b = self.word_bounds(p.para, cx);
        let mut k = b.partition_point(|&x| x < p.off).saturating_sub(1);
        // Skip whitespace-only segments.
        while k > 0 && t[b[k]..b[(k + 1).min(b.len() - 1)]].chars().all(char::is_whitespace) && b[k] > 0 {
            k -= 1;
        }
        Pos::new(p.para, b[k])
    }

    fn next_word(&self, p: Pos, cx: &App) -> Pos {
        let doc = self.doc.read(cx).doc();
        let t = &doc.para(p.para).text;
        if p.off >= t.len() {
            return self.next_char(p, cx);
        }
        let b = self.word_bounds(p.para, cx);
        let mut k = b.partition_point(|&x| x <= p.off);
        while k + 1 < b.len() && t[b[k - 1]..b[k]].chars().all(char::is_whitespace) {
            k += 1;
        }
        Pos::new(p.para, b[k.min(b.len() - 1)])
    }

    fn word_at(&self, p: Pos, cx: &App) -> Range<Pos> {
        let b = self.word_bounds(p.para, cx);
        let k = b.partition_point(|&x| x <= p.off);
        let s = b[k.saturating_sub(1)];
        let e = *b.get(k).unwrap_or(&s);
        Pos::new(p.para, s)..Pos::new(p.para, e)
    }

    /// One line up (`dir < 0`) or down, keeping the goal position (ED-12).
    fn line_move(&mut self, p: Pos, dir: i32, cx: &mut Context<Self>) -> (Pos, Affinity) {
        let Some(l) = self.layout_of(p.para, cx) else { return (p, self.aff) };
        let c = l.caret(self.layout_offset(p), self.aff);
        let goal = *self.goal.get_or_insert(c.inline);
        let target = c.line as i32 + dir;
        let n = self.doc_len(cx);
        if target >= 0 && (target as usize) < l.line_count() {
            let (off, aff) = l.hit_line(target as usize, goal, None);
            return (Pos::new(p.para, off), aff);
        }
        if dir < 0 {
            if p.para == 0 {
                return (Pos::new(0, 0), Affinity::Downstream);
            }
            let Some(pl) = self.layout_of(p.para - 1, cx) else { return (p, self.aff) };
            let (off, aff) = pl.hit_line(pl.line_count() - 1, goal, None);
            (Pos::new(p.para - 1, off), aff)
        } else {
            if p.para + 1 >= n {
                return (Pos::new(p.para, self.para_text_len(p.para, cx)), Affinity::Downstream);
            }
            let Some(nl) = self.layout_of(p.para + 1, cx) else { return (p, self.aff) };
            let (off, aff) = nl.hit_line(0, goal, None);
            (Pos::new(p.para + 1, off), aff)
        }
    }

    fn line_edge(&mut self, p: Pos, end: bool, cx: &mut Context<Self>) -> (Pos, Affinity) {
        let Some(l) = self.layout_of(p.para, cx) else { return (p, self.aff) };
        let c = l.caret(p.off, self.aff);
        let r = l.line_range(c.line);
        if end {
            let last = c.line + 1 >= l.line_count();
            (Pos::new(p.para, r.end), if last { Affinity::Downstream } else { Affinity::Upstream })
        } else {
            (Pos::new(p.para, r.start), Affinity::Downstream)
        }
    }

    fn page_move(&mut self, p: Pos, dir: f32, cx: &mut Context<Self>) -> (Pos, Affinity) {
        let Some(g) = self.geom.clone() else { return (p, self.aff) };
        let Some(l) = self.layout_of(p.para, cx) else { return (p, self.aff) };
        let c = l.caret(p.off, self.aff);
        let block = g.starts[p.para] + c.line as f32 * g.style.pitch + g.style.pitch / 2.0 + dir * (g.viewport - g.style.pitch * 2.0);
        let block = block.clamp(0.0, *g.starts.last().unwrap() - 1.0);
        self.scroll = (self.scroll + dir * (g.viewport - g.style.pitch * 2.0)).max(0.0);
        let goal = *self.goal.get_or_insert(c.inline);
        let pi = g.para_at(block).min(self.doc_len(cx) - 1);
        let Some(pl) = self.layout_of(pi, cx) else { return (p, self.aff) };
        let (off, aff) = pl.hit(goal, block - g.starts[pi]);
        (Pos::new(pi, off), aff)
    }

    fn hit(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<(Pos, Affinity)> {
        let g = self.geom.clone()?;
        let (inline, block) = g.unmap(pos, self.scroll);
        let n = self.doc_len(cx);
        if n == 0 {
            return None;
        }
        if block < g.title_extent {
            return Some((Pos::new(0, 0), Affinity::Downstream));
        }
        let i = g.para_at(block).min(n - 1);
        let l = self.layout_of(i, cx)?;
        let (off, aff) = l.hit(inline, block - g.starts[i]);
        Some((Pos::new(i, off.min(self.para_text_len(i, cx))), aff))
    }

    fn ruby_at_point(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) -> Option<(usize, usize)> {
        let g = self.geom.clone()?;
        let (inline, block) = g.unmap(pos, self.scroll);
        let i = g.para_at(block).min(self.doc_len(cx).saturating_sub(1));
        let l = self.layout_of(i, cx)?;
        l.ruby_at(inline, block - g.starts[i]).map(|s| (i, s))
    }

    // ------------------------------------------------------------ movement actions

    fn mv(&mut self, extend: bool, f: impl FnOnce(&mut Self, Pos, &mut Context<Self>) -> (Pos, Affinity), keep_goal: bool, cx: &mut Context<Self>) {
        if self.comp.is_some() {
            return;
        }
        if !keep_goal {
            self.goal = None;
        }
        let head = self.sel.head;
        let (p, aff) = f(self, head, cx);
        let sel = if extend { Selection::new(self.sel.anchor, p) } else { Selection::caret(p) };
        self.change_selection(sel, aff, cx);
    }

    fn mv_char(&mut self, extend: bool, forward: bool, cx: &mut Context<Self>) {
        if !extend && !self.sel.is_empty() {
            let p = if forward { self.sel.end() } else { self.sel.start() };
            self.goal = None;
            self.change_selection(Selection::caret(p), Affinity::Downstream, cx);
            return;
        }
        self.mv(extend, |v, p, cx| (if forward { v.next_char(p, cx) } else { v.prev_char(p, cx) }, Affinity::Downstream), false, cx);
    }

    fn prev_char_a(&mut self, _: &PrevChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(false, false, cx);
    }
    fn next_char_a(&mut self, _: &NextChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(false, true, cx);
    }
    fn sel_prev_char(&mut self, _: &SelectPrevChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(true, false, cx);
    }
    fn sel_next_char(&mut self, _: &SelectNextChar, _: &mut Window, cx: &mut Context<Self>) {
        self.mv_char(true, true, cx);
    }
    fn prev_line(&mut self, _: &PrevLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_move(p, -1, cx), true, cx);
    }
    fn next_line(&mut self, _: &NextLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_move(p, 1, cx), true, cx);
    }
    fn sel_prev_line(&mut self, _: &SelectPrevLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_move(p, -1, cx), true, cx);
    }
    fn sel_next_line(&mut self, _: &SelectNextLine, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_move(p, 1, cx), true, cx);
    }
    fn prev_word_a(&mut self, _: &PrevWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.prev_word(p, cx), Affinity::Downstream), false, cx);
    }
    fn next_word_a(&mut self, _: &NextWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.next_word(p, cx), Affinity::Downstream), false, cx);
    }
    fn sel_prev_word(&mut self, _: &SelectPrevWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.prev_word(p, cx), Affinity::Downstream), false, cx);
    }
    fn sel_next_word(&mut self, _: &SelectNextWord, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.next_word(p, cx), Affinity::Downstream), false, cx);
    }
    fn para_step(&self, p: Pos, forward: bool, cx: &App) -> Pos {
        if forward {
            if p.para + 1 < self.doc_len(cx) { Pos::new(p.para + 1, 0) } else { Pos::new(p.para, self.para_text_len(p.para, cx)) }
        } else if p.off > 0 {
            Pos::new(p.para, 0)
        } else if p.para > 0 {
            Pos::new(p.para - 1, 0)
        } else {
            p
        }
    }
    fn prev_para(&mut self, _: &PrevPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.para_step(p, false, cx), Affinity::Downstream), false, cx);
    }
    fn next_para(&mut self, _: &NextPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| (v.para_step(p, true, cx), Affinity::Downstream), false, cx);
    }
    fn sel_prev_para(&mut self, _: &SelectPrevPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.para_step(p, false, cx), Affinity::Downstream), false, cx);
    }
    fn sel_next_para(&mut self, _: &SelectNextPara, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| (v.para_step(p, true, cx), Affinity::Downstream), false, cx);
    }
    fn line_start(&mut self, _: &LineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_edge(p, false, cx), false, cx);
    }
    fn line_end(&mut self, _: &LineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.line_edge(p, true, cx), false, cx);
    }
    fn sel_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_edge(p, false, cx), false, cx);
    }
    fn sel_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.line_edge(p, true, cx), false, cx);
    }
    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |_, _, _| (Pos::new(0, 0), Affinity::Downstream), false, cx);
    }
    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, _, cx| (v.doc.read(cx).doc().end(), Affinity::Downstream), false, cx);
    }
    fn sel_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |_, _, _| (Pos::new(0, 0), Affinity::Downstream), false, cx);
    }
    fn sel_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, _, cx| (v.doc.read(cx).doc().end(), Affinity::Downstream), false, cx);
    }
    fn page_back(&mut self, _: &PageBack, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.page_move(p, -1.0, cx), true, cx);
    }
    fn page_forward(&mut self, _: &PageForward, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(false, |v, p, cx| v.page_move(p, 1.0, cx), true, cx);
    }
    fn sel_page_back(&mut self, _: &SelectPageBack, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.page_move(p, -1.0, cx), true, cx);
    }
    fn sel_page_forward(&mut self, _: &SelectPageForward, _: &mut Window, cx: &mut Context<Self>) {
        self.mv(true, |v, p, cx| v.page_move(p, 1.0, cx), true, cx);
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let end = self.doc.read(cx).doc().end();
        self.change_selection(Selection::new(Pos::new(0, 0), end), Affinity::Downstream, cx);
    }

    // ------------------------------------------------------------ editing actions

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        let m = self.doc.read(cx);
        if m.buffer.read_only {
            return;
        }
        let plan = assists::on_backspace(m.doc(), self.sel, &m.buffer.assist, &m.assist);
        self.run_plan(plan, cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        let m = self.doc.read(cx);
        if m.buffer.read_only {
            return;
        }
        let plan = assists::on_delete(m.doc(), self.sel, &m.buffer.assist, &m.assist);
        self.run_plan(plan, cx);
    }

    fn delete_word(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let h = self.sel.head;
            let p = if forward { self.next_word(h, cx) } else { self.prev_word(h, cx) };
            self.sel = Selection::new(h, p);
        }
        if !self.sel.is_empty() {
            self.replace_with(StepKind::Delete, vec![Paragraph::default()], InsertMode::Typed, cx);
        }
    }

    fn delete_word_back(&mut self, _: &DeleteWordBack, _: &mut Window, cx: &mut Context<Self>) {
        self.delete_word(false, cx);
    }

    fn delete_word_forward(&mut self, _: &DeleteWordForward, _: &mut Window, cx: &mut Context<Self>) {
        self.delete_word(true, cx);
    }

    fn new_paragraph(&mut self, _: &NewParagraph, _: &mut Window, cx: &mut Context<Self>) {
        let m = self.doc.read(cx);
        if m.buffer.read_only {
            return;
        }
        let plan = assists::on_paragraph_break(m.doc(), self.sel, &m.buffer.assist, &m.assist);
        self.run_plan(plan, cx);
    }

    fn insert_tab(&mut self, _: &InsertTab, _: &mut Window, cx: &mut Context<Self>) {
        match cx.global::<EditorConfig>().settings.assists.tab_inserts {
            TabInserts::FullWidthSpace => self.insert_text("\u{3000}", false, cx),
            TabInserts::Tab => self.insert_text("\t", false, cx),
            TabInserts::Nothing => {}
        }
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.doc.update(cx, |m, cx| {
            let s = m.buffer.undo();
            if s.is_some() {
                cx.emit(DocEvent::Edited);
                cx.notify();
            }
            s
        });
        if let Some(s) = r {
            self.seen_version = self.doc.read(cx).buffer.version;
            self.sel = s;
            self.touch(cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.doc.update(cx, |m, cx| {
            let s = m.buffer.redo();
            if s.is_some() {
                cx.emit(DocEvent::Edited);
                cx.notify();
            }
            s
        });
        if let Some(s) = r {
            self.seen_version = self.doc.read(cx).buffer.version;
            self.sel = s;
            self.touch(cx);
        }
    }

    fn clipboard_item(&self, cx: &App) -> Option<ClipboardItem> {
        if self.sel.is_empty() {
            return None;
        }
        let frag = self.doc.read(cx).doc().fragment(self.sel.range());
        let s = notation::write_fragment(&frag);
        // ED-24: plain text in canonical notation plus the private format.
        Some(ClipboardItem::new_string_with_json_metadata(s.clone(), serde_json::json!({ "format": "ruqoku/1", "notation": s })))
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.clipboard_item(cx) {
            cx.write_to_clipboard(item);
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.clipboard_item(cx) {
            cx.write_to_clipboard(item);
            self.replace_with(StepKind::Cut, vec![Paragraph::default()], InsertMode::Typed, cx);
        }
    }

    fn copy_plain_reading(&mut self, _: &CopyPlainReading, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            return;
        }
        let frag = self.doc.read(cx).doc().fragment(self.sel.range());
        let s: Vec<String> = frag.iter().map(|p| p.text.clone()).collect();
        cx.write_to_clipboard(ClipboardItem::new_string(s.join("\n")));
    }

    fn fragment_from(item: &ClipboardItem) -> Option<Vec<Paragraph>> {
        for e in item.entries() {
            if let ClipboardEntry::String(s) = e {
                if let Some(v) = s.metadata_json::<serde_json::Value>() {
                    if v.get("format").and_then(|f| f.as_str()) == Some("ruqoku/1") {
                        if let Some(n) = v.get("notation").and_then(|n| n.as_str()) {
                            return Some(notation::parse_fragment(n));
                        }
                    }
                }
                // ED-25: plain text from elsewhere is read as canonical notation.
                return Some(notation::parse_fragment(&notation::normalize_line_endings(s.text())));
            }
        }
        None
    }

    fn paste_item(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        let Some(frag) = Self::fragment_from(&item) else { return };
        let start_para = self.sel.start().para;
        let count = frag.len();
        self.replace_with(StepKind::Paste, frag, InsertMode::Paste, cx);
        // TA-12: optionally indent pasted paragraphs.
        if count > 1 && self.doc.read(cx).indent_pasted {
            let sup = self.doc.read(cx).assist.indent_suppressing.clone();
            let before = self.sel;
            // The step records the caret mapped through the indentation, so redo restores a valid one.
            let after = self.doc.update(cx, |m, cx| {
                let after = m.buffer.command(StepKind::Assist, before, |d| {
                    let (ch, _, after) = edit::format_indentation(d, start_para..start_para + count, &sup, before);
                    (ch, after, after)
                });
                cx.emit(DocEvent::Edited);
                cx.notify();
                after
            });
            if let Some(a) = after {
                self.sel = a;
            }
            self.seen_version = self.doc.read(cx).buffer.version;
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            self.paste_item(item, cx);
        }
    }

    fn paste_without_assists(&mut self, _: &PasteWithoutAssists, _: &mut Window, cx: &mut Context<Self>) {
        // TA-18: no assist or conversion of any kind — the text is inserted literally.
        let Some(item) = cx.read_from_clipboard() else { return };
        let Some(t) = item.text() else { return };
        let frag: Vec<Paragraph> = notation::normalize_line_endings(&t).split('\n').map(Paragraph::new).collect();
        self.replace_with(StepKind::Paste, frag, InsertMode::Paste, cx);
    }

    // ------------------------------------------------------------ span commands

    fn ruby(&mut self, _: &Ruby, window: &mut Window, cx: &mut Context<Self>) {
        if self.comp.is_some() || self.doc.read(cx).buffer.read_only {
            return;
        }
        let doc = self.doc.read(cx).doc().clone();
        match edit::ruby_target(&doc, self.sel.range()) {
            Ok(t) => self.open_ruby_popover(t, window, cx),
            Err(e) => self.hint(e.key(), cx),
        }
    }

    pub fn open_ruby_popover(&mut self, target: edit::RubyTarget, window: &mut Window, cx: &mut Context<Self>) {
        // Select the target so it is visible while editing.
        self.sel = Selection::new(Pos::new(target.para, target.range.start), Pos::new(target.para, target.range.end));
        let base = self.doc.read(cx).doc().para(target.para).text[target.range.clone()].to_string();
        let sites = cx.global::<EditorConfig>().sites.clone();
        let anchor = self.anchor_for(Pos::new(target.para, target.range.end), cx);
        let vertical = self.mode == WritingMode::Vertical;
        let pop = cx.new(|cx| RubyPopover::new(target, base, sites, anchor, vertical, window, cx));
        cx.subscribe_in(&pop, window, |this: &mut Self, _, ev: &RubyPopoverEvent, window, cx| {
            match ev {
                RubyPopoverEvent::Confirm(target, text) => this.apply_ruby(target.clone(), text.clone(), cx),
                RubyPopoverEvent::Cancel => {}
            }
            this.ruby = None;
            this.focus.focus(window, cx);
            cx.notify();
        })
        .detach();
        pop.update(cx, |p, cx| p.focus(window, cx));
        self.ruby = Some(pop);
        cx.notify();
    }

    /// A screen point beside the caret for choosers (EX-1).
    pub fn caret_anchor(&mut self, cx: &mut Context<Self>) -> Option<Point<Pixels>> {
        self.geom.as_ref()?;
        let p = self.sel.head;
        Some(self.anchor_for(p, cx))
    }

    /// Moves the caret to a position and scrolls it into view (jump links, EX-3).
    pub fn jump_to(&mut self, p: Pos, cx: &mut Context<Self>) {
        let doc = self.doc.read(cx).doc();
        let p = doc.clamp(p);
        self.change_selection(Selection::caret(p), Affinity::Downstream, cx);
    }

    /// Where to put a popover: below the selection in horizontal writing, left of it in vertical (RB-1).
    fn anchor_for(&mut self, p: Pos, cx: &mut Context<Self>) -> Point<Pixels> {
        let Some(g) = self.geom.clone() else { return point(px(0.0), px(0.0)) };
        let Some(l) = self.layout_of(p.para, cx) else { return point(px(0.0), px(0.0)) };
        let c = l.caret(p.off, Affinity::Upstream);
        let pb = g.starts[p.para];
        match self.mode {
            WritingMode::Horizontal => g.point(c.inline, pb + c.block1 + 6.0, self.scroll),
            WritingMode::Vertical => g.point(c.inline, pb + c.block1 + 6.0, self.scroll) - point(px(260.0), px(0.0)),
        }
    }

    fn apply_ruby(&mut self, target: edit::RubyTarget, text: String, cx: &mut Context<Self>) {
        let before = self.sel;
        let res = self.doc.update(cx, |m, cx| {
            let r = m.buffer.command(StepKind::Span, before, |d| match edit::apply_ruby(d, &target, &text) {
                Ok(c) => (vec![c], Selection::caret(Pos::new(target.para, target.range.end)), Ok(())),
                Err(e) => (Vec::new(), before, Err(e)),
            });
            cx.emit(DocEvent::Edited);
            cx.notify();
            r
        });
        match res {
            Some(Ok(())) => {
                self.seen_version = self.doc.read(cx).buffer.version;
                self.sel = Selection::caret(Pos::new(target.para, target.range.end));
                self.touch(cx);
            }
            Some(Err(e)) => self.hint(e.key(), cx),
            None => {}
        }
    }

    fn emphasis(&mut self, _: &Emphasis, _: &mut Window, cx: &mut Context<Self>) {
        if self.comp.is_some() || self.doc.read(cx).buffer.read_only {
            return;
        }
        let before = self.sel;
        if self.sel.is_empty() {
            // RB-9: remove the span at the caret, or hint.
            let caret = self.sel.head;
            let r = self.doc.update(cx, |m, cx| {
                let r = m.buffer.command(StepKind::Span, before, |d| match edit::remove_emphasis_at(d, caret) {
                    Some(c) => (vec![c], before, true),
                    None => (Vec::new(), before, false),
                });
                cx.emit(DocEvent::Edited);
                cx.notify();
                r
            });
            if r != Some(true) {
                self.hint("emphasis.select_first", cx);
            }
        } else {
            let r = self.doc.update(cx, |m, cx| {
                let r = m.buffer.command(StepKind::Span, before, |d| {
                    let o = edit::toggle_emphasis(d, before.range());
                    (o.changes, before, o.skipped_ruby)
                });
                cx.emit(DocEvent::Edited);
                cx.notify();
                r
            });
            if r == Some(true) {
                self.hint("emphasis.skipped_ruby", cx);
            }
        }
        self.seen_version = self.doc.read(cx).buffer.version;
        self.touch(cx);
    }

    fn set_mark(&mut self, mark: Mark, cx: &mut Context<Self>) {
        if self.comp.is_some() || self.doc.read(cx).buffer.read_only {
            return;
        }
        let before = self.sel;
        self.doc.update(cx, |m, cx| {
            m.buffer.command(StepKind::Span, before, |d| {
                let o = edit::set_emphasis_mark(d, before.range(), mark);
                (o.changes, before, ())
            });
            cx.emit(DocEvent::Edited);
            cx.notify();
        });
        self.seen_version = self.doc.read(cx).buffer.version;
        self.touch(cx);
    }

    /// The emphasis mark at the caret (RB-11 tick).
    pub fn current_mark(&self, cx: &App) -> Option<Mark> {
        edit::current_mark(self.doc.read(cx).doc(), self.sel.head)
    }

    fn quick_fix(&mut self, _: &QuickFix, _: &mut Window, cx: &mut Context<Self>) {
        let m = self.doc.read(cx);
        let closing = m.warn_closing.clone();
        if closing.is_empty() {
            return;
        }
        let h = self.sel.head;
        let mut ws = Vec::new();
        warnings::paragraph_warnings(&m.doc().para(h.para).text, h.para, &closing, &mut ws);
        let Some(w) = ws.into_iter().find(|w| h.off >= w.start && h.off <= w.end + 3) else {
            self.hint("warning.none_at_caret", cx);
            return;
        };
        self.sel = Selection::new(Pos::new(w.para, w.start), Pos::new(w.para, w.end));
        self.replace_with(StepKind::Command, vec![Paragraph::default()], InsertMode::Typed, cx);
    }

    fn remove_all_period_warnings(&mut self, _: &RemoveAllPeriodWarnings, _: &mut Window, cx: &mut Context<Self>) {
        let closing = self.doc.read(cx).warn_closing.clone();
        let before = self.sel;
        self.doc.update(cx, |m, cx| {
            m.buffer.command(StepKind::Command, before, |d| {
                let ws = warnings::document_warnings(d, &closing);
                let mut changes = Vec::new();
                for w in ws.iter().rev() {
                    let e = edit::delete(d, Pos::new(w.para, w.start)..Pos::new(w.para, w.end));
                    changes.push(e.change);
                }
                (changes, before, ())
            });
            cx.emit(DocEvent::Edited);
            cx.notify();
        });
        let doc = self.doc.read(cx).doc();
        self.sel = Selection::new(doc.clamp(self.sel.anchor), doc.clamp(self.sel.head));
        self.seen_version = self.doc.read(cx).buffer.version;
        self.touch(cx);
    }

    /// Moves the caret to the next convention warning (TA-15).
    pub fn goto_next_warning(&mut self, cx: &mut Context<Self>) {
        let m = self.doc.read(cx);
        let ws = warnings::document_warnings(m.doc(), &m.warn_closing);
        let from = Pos::new(self.sel.head.para, self.sel.head.off + 1);
        if let Some(w) = warnings::next_warning(&ws, from).or_else(|| ws.first().copied()) {
            self.change_selection(Selection::caret(w.pos()), Affinity::Downstream, cx);
        }
    }

    fn format_indentation(&mut self, _: &FormatIndentation, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.doc_len(cx);
        let range = if self.sel.is_empty() { 0..n } else { self.sel.start().para..self.sel.end().para + 1 };
        let sup = self.doc.read(cx).assist.indent_suppressing.clone();
        let before = self.sel;
        let r = self.doc.update(cx, |m, cx| {
            let r = m.buffer.command(StepKind::Command, before, |d| {
                let (ch, count, after) = edit::format_indentation(d, range, &sup, before);
                (ch, after, (count, after))
            });
            cx.emit(DocEvent::Edited);
            cx.notify();
            r
        });
        self.seen_version = self.doc.read(cx).buffer.version;
        if let Some((c, after)) = r {
            self.sel = after;
            cx.emit(EditorEvent::Hint(i18n::t_args("format.indent_done", &[("n", &i18n::format_int(c))])));
        }
        self.touch(cx);
    }

    fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom + 0.1, cx);
    }
    fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom - 0.1, cx);
    }
    fn zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(1.0, cx);
    }
    fn toggle_mode(&mut self, _: &ToggleWritingMode, _: &mut Window, cx: &mut Context<Self>) {
        let m = self.mode.toggled();
        self.set_mode(m, cx);
    }
    fn show_character_palette(&mut self, _: &ShowCharacterPalette, window: &mut Window, _: &mut Context<Self>) {
        window.show_character_palette();
    }

    // ------------------------------------------------------------ mouse

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.comp.is_some() {
            // IM-5: clicking elsewhere commits the composition in place.
            self.commit_composition(window, cx);
        }
        self.focus.focus(window, cx);
        if ev.button == MouseButton::Middle {
            #[cfg(target_os = "linux")]
            if let Some((p, _)) = self.hit(ev.position, cx) {
                if let Some(item) = cx.read_from_primary() {
                    self.sel = Selection::caret(p);
                    self.paste_item(item, cx);
                }
            }
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        if ev.click_count == 2 {
            if let Some((para, span)) = self.ruby_at_point(ev.position, cx) {
                // ED-15: double-click on ruby text opens the popover for that span.
                let doc = self.doc.read(cx).doc().clone();
                let sp = &doc.para(para).spans[span];
                let range = Pos::new(para, sp.start)..Pos::new(para, sp.end);
                if let Ok(t) = edit::ruby_target(&doc, range) {
                    self.open_ruby_popover(t, window, cx);
                }
                return;
            }
        }
        let Some((p, aff)) = self.hit(ev.position, cx) else { return };
        self.goal = None;
        match ev.click_count {
            1 => {
                let sel = if ev.modifiers.shift { Selection::new(self.sel.anchor, p) } else { Selection::caret(p) };
                self.selecting = Some(Granularity::Char);
                self.drag_origin = Some(p..p);
                self.change_selection(sel, aff, cx);
            }
            2 => {
                let w = self.word_at(p, cx);
                self.selecting = Some(Granularity::Word);
                self.drag_origin = Some(w.clone());
                self.change_selection(Selection::new(w.start, w.end), Affinity::Downstream, cx);
            }
            _ => {
                let len = self.para_text_len(p.para, cx);
                let r = Pos::new(p.para, 0)..Pos::new(p.para, len);
                self.selecting = Some(Granularity::Para);
                self.drag_origin = Some(r.clone());
                self.change_selection(Selection::new(r.start, r.end), Affinity::Downstream, cx);
            }
        }
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(gr) = self.selecting else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = None;
            return;
        }
        let Some((p, aff)) = self.hit(ev.position, cx) else { return };
        let origin = self.drag_origin.clone().unwrap_or(p..p);
        let sel = match gr {
            Granularity::Char => Selection::new(origin.start, p),
            Granularity::Word => {
                let w = self.word_at(p, cx);
                if p < origin.start { Selection::new(origin.end, w.start) } else { Selection::new(origin.start, w.end) }
            }
            Granularity::Para => {
                let len = self.para_text_len(p.para, cx);
                if p < origin.start { Selection::new(origin.end, Pos::new(p.para, 0)) } else { Selection::new(origin.start, Pos::new(p.para, len)) }
            }
        };
        if sel != self.sel {
            self.change_selection(sel, aff, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = None;
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let pitch = self.geom.as_ref().map(|g| g.style.pitch).unwrap_or(32.0);
        let d = ev.delta.pixel_delta(px(pitch));
        let delta = match self.mode {
            WritingMode::Horizontal => -d.y.as_f32(),
            // ED-19: in vertical writing the wheel's vertical axis scrolls horizontally;
            // wheel down moves forward (leftward). A horizontal gesture scrolls naturally.
            WritingMode::Vertical => {
                if d.x.as_f32().abs() > d.y.as_f32().abs() {
                    d.x.as_f32()
                } else {
                    -d.y.as_f32()
                }
            }
        };
        if matches!(ev.delta, ScrollDelta::Lines(_)) || delta != 0.0 {
            self.scroll = (self.scroll + delta).max(0.0);
            self.autoscroll = false;
            cx.notify();
        }
    }

    // ------------------------------------------------------------ IME support

    fn lens16(&mut self, cx: &App) -> Vec<usize> {
        let m = self.doc.read(cx);
        let v = m.buffer.version;
        if self.lens16.0 != v || self.lens16.1.len() != m.doc().len() {
            self.lens16 = (v, ime::paragraph_lengths(m.doc()));
        }
        self.lens16.1.clone()
    }

    fn rect_for_pos(&mut self, p: Pos, layout_off: usize, cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let g = self.geom.clone()?;
        let l = self.layout_of(p.para, cx)?;
        let c = l.caret(layout_off, Affinity::Downstream);
        let pb = g.starts[p.para];
        Some(g.rect(c.inline, c.inline + g.style.size, pb + c.block0, pb + c.block1, self.scroll))
    }
}

struct GlyphCtx<'a> {
    geom: &'a Geom,
    cull: Bounds<Pixels>,
    fonts: &'a HashMap<ruqoku_text::FaceId, FontId>,
    ink: Hsla,
    scroll: f32,
}

/// Turns a paragraph layout's glyphs into draw commands (AR-12 for sideways glyphs, TY-24 for emoji).
fn emit_glyphs(f: &mut Frame, l: &ParagraphLayout, pb: f32, c: &GlyphCtx, cx: &mut App) {
    let (geom, scroll) = (c.geom, c.scroll);
    for g in &l.glyphs {
        let color = c.ink;
        match &g.kind {
            GlyphKind::Upright => {
                let o = geom.point(g.inline, pb + g.block, scroll);
                if !c.cull.contains(&o) {
                    continue;
                }
                if let Some(fid) = c.fonts.get(&g.face) {
                    f.draws.push(Draw::Glyph { origin: o, font: *fid, glyph: g.glyph, size: g.size, color });
                }
            }
            GlyphKind::Sideways => {
                let o = geom.point(g.inline, pb + g.block, scroll);
                if !c.cull.contains(&o) {
                    continue;
                }
                if let Some(rg) = config::rotated_glyph(cx, g.face, g.glyph) {
                    let face = cx.global::<EditorConfig>().engine.fonts.face(g.face);
                    let s = g.size / face.upem;
                    let b = geom.rect(
                        g.inline + rg.x_min * s,
                        g.inline + rg.x_max * s,
                        pb + g.block - rg.y_max * s,
                        pb + g.block - rg.y_min * s,
                        scroll,
                    );
                    f.draws.push(Draw::Svg { bounds: b, key: rg.key.clone(), data: rg.svg.clone(), color });
                }
            }
            GlyphKind::Emoji(cluster) => {
                let b = geom.rect(g.inline, g.inline + g.size, pb + g.block, pb + g.block + g.size, scroll);
                if !c.cull.intersects(&b) {
                    continue;
                }
                f.draws.push(Draw::EmojiText { bounds: b, size: g.size, text: SharedString::from(cluster.to_string()) });
            }
            GlyphKind::Tofu(ch) => {
                let b = geom.rect(
                    g.inline + g.size * 0.08,
                    g.inline + g.size * 0.92,
                    pb + g.block + g.size * 0.08,
                    pb + g.block + g.size * 0.92,
                    scroll,
                );
                f.draws.push(Draw::Tofu { bounds: b, ch: *ch });
            }
        }
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let lens = self.lens16(cx);
        let doc = self.doc.read(cx).doc().clone();
        let comp = self.comp.clone();
        let m = Utf16Map::new(&doc, &lens, comp.as_ref());
        let r = range.start.min(m.len())..range.end.min(m.len());
        *adjusted = Some(r.clone());
        Some(m.text(r))
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let lens = self.lens16(cx);
        let doc = self.doc.read(cx).doc().clone();
        let comp = self.comp.clone();
        let m = Utf16Map::new(&doc, &lens, comp.as_ref());
        if let Some(c) = &comp {
            let s = c.selected.clone().unwrap_or(c.text.len()..c.text.len());
            return Some(UTF16Selection { range: m.marked_to_u16(s.start)..m.marked_to_u16(s.end), reversed: false });
        }
        let a = m.pos_to_u16(self.sel.start());
        let b = m.pos_to_u16(self.sel.end());
        Some(UTF16Selection { range: a..b, reversed: self.sel.head < self.sel.anchor })
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let c = self.comp.as_ref()?;
        let doc = self.doc.read(cx).doc();
        let lens = ime::paragraph_lengths(doc);
        let m = Utf16Map::new(doc, &lens, Some(c));
        Some(m.marked_to_u16(0)..m.marked_to_u16(c.text.len()))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The marked text becomes final.
        self.commit_composition(window, cx);
        window.notify_text_input_changed(&self.focus);
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.comp.take() {
            // IM-4: committing is an insertion like any other.
            self.sel = self.comp_target(&c);
            self.insert_text(text, true, cx);
        } else {
            if let Some(r) = range {
                let lens = self.lens16(cx);
                let doc = self.doc.read(cx).doc().clone();
                let m = Utf16Map::new(&doc, &lens, None);
                let a = m.u16_to_pos(r.start);
                let b = m.u16_to_pos(r.end);
                self.sel = Selection::new(a, b);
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
        if self.doc.read(cx).buffer.read_only {
            return;
        }
        if new_text.is_empty() {
            // Cancelled: offsets return to the document's (IM-8).
            self.comp = None;
            if let Some(sel) = self.comp_replaces.take() {
                self.sel = sel;
            }
            cx.notify();
            window.notify_text_input_changed(&self.focus);
            return;
        }
        let (para, prange, through) = match &self.comp {
            Some(c) => (c.para, c.range.clone(), c.through),
            None => {
                let mut sel = self.sel;
                if let Some(r) = range {
                    let lens = self.lens16(cx);
                    let doc = self.doc.read(cx).doc().clone();
                    let m = Utf16Map::new(&doc, &lens, None);
                    sel = Selection::new(m.u16_to_pos(r.start), m.u16_to_pos(r.end));
                }
                let (a, b) = (sel.start(), sel.end());
                if a.para != b.para {
                    // A multi-paragraph selection: the composition stands in
                    // for its part of the first paragraph, and the commit
                    // replaces the whole selection. The caret, and scrolling,
                    // follow the composition meanwhile.
                    self.comp_replaces = Some(sel);
                    self.sel = Selection::caret(a);
                    (a.para, a.off..self.doc.read(cx).doc().para(a.para).len(), Some(b))
                } else {
                    self.comp_replaces = None;
                    (a.para, a.off..b.off, None)
                }
            }
        };
        let selected = new_selected.map(|r| {
            let a = text::utf16_to_byte(new_text, r.start);
            let b = text::utf16_to_byte(new_text, r.end);
            a.min(b)..a.max(b)
        });
        self.comp = Some(Composition { para, range: prange, through, text: new_text.to_string(), selected });
        self.last_input = Instant::now();
        self.blink_on = true;
        self.autoscroll = true;
        cx.notify();
        window.notify_text_input_changed(&self.focus);
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let lens = self.lens16(cx);
        let doc = self.doc.read(cx).doc().clone();
        let comp = self.comp.clone();
        let m = Utf16Map::new(&doc, &lens, comp.as_ref());
        // IM-3: the active clause when known, otherwise the given range.
        let (start, end) = match (&comp, comp.as_ref().and_then(|c| c.selected.clone())) {
            (Some(c), Some(s)) if s.end > s.start => (Target::Marked(s.start), Target::Marked(s.end.min(c.text.len()))),
            _ => (m.u16_to_target(range.start), m.u16_to_target(range.end)),
        };
        let to_layout = |t: Target, this: &Self| -> (Pos, usize) {
            match t {
                // The rest of a spanning composition's last paragraph is laid
                // out after the marked text.
                Target::Doc(p) if this.hidden(p.para) => {
                    let c = this.comp.as_ref().unwrap();
                    let skip = c.through.map_or(0, |e| p.off.saturating_sub(e.off));
                    (Pos::new(c.para, c.range.start), c.range.start + c.text.len() + skip)
                }
                Target::Doc(p) => (p, this.layout_offset(p)),
                Target::Marked(b) => {
                    let c = this.comp.as_ref().unwrap();
                    (Pos::new(c.para, c.range.start), c.range.start + b)
                }
            }
        };
        let (pa, la) = to_layout(start, self);
        let (pb_, lb) = to_layout(end, self);
        let a = self.rect_for_pos(pa, la, cx)?;
        if pb_.para == pa.para {
            if let Some(b) = self.rect_for_pos(pb_, lb, cx) {
                // Same line: the union; otherwise the first cell.
                let g = self.geom.as_ref()?;
                let same_line = match g.mode {
                    WritingMode::Horizontal => (a.top() - b.top()).abs() < px(1.0),
                    WritingMode::Vertical => (a.left() - b.left()).abs() < px(1.0),
                };
                if same_line {
                    return Some(match g.mode {
                        WritingMode::Horizontal => Bounds::from_corners(a.origin, point(b.left().max(a.right()), a.bottom())),
                        WritingMode::Vertical => Bounds::from_corners(a.origin, point(a.right(), b.top().max(a.bottom()))),
                    });
                }
            }
        }
        Some(a)
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let (pos, _) = self.hit(p, cx)?;
        let lens = self.lens16(cx);
        let doc = self.doc.read(cx).doc().clone();
        let comp = self.comp.clone();
        let m = Utf16Map::new(&doc, &lens, comp.as_ref());
        Some(m.pos_to_u16(pos))
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let lens = self.lens16(cx);
        let doc = self.doc.read(cx).doc().clone();
        let comp = self.comp.clone();
        Some(Utf16Map::new(&doc, &lens, comp.as_ref()).len())
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        if self.comp.is_some() {
            return;
        }
        let lens = self.lens16(cx);
        let doc = self.doc.read(cx).doc().clone();
        let m = Utf16Map::new(&doc, &lens, None);
        let sel = Selection::new(m.u16_to_pos(range.start), m.u16_to_pos(range.end));
        self.change_selection(sel, Affinity::Downstream, cx);
    }

    fn accepts_text_input(&self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        !self.doc.read(cx).buffer.read_only
    }
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vertical = self.mode == WritingMode::Vertical;
        let ctx = match (vertical, self.comp.is_some()) {
            (true, true) => "RqEditor vertical composing",
            (true, false) => "RqEditor vertical",
            (false, true) => "RqEditor composing",
            (false, false) => "RqEditor",
        };
        let dark = cx.global::<EditorConfig>().dark;
        let s = &cx.global::<EditorConfig>().settings;
        let (bg, _, _) = (if dark { s.palette_dark } else { s.palette_light }).colors();
        let mut root = div()
            .id("rq-editor")
            .key_context(ctx)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(bg))
            .cursor(if vertical { CursorStyle::IBeamCursorForVerticalLayout } else { CursorStyle::IBeam })
            .on_action(cx.listener(Self::prev_char_a))
            .on_action(cx.listener(Self::next_char_a))
            .on_action(cx.listener(Self::sel_prev_char))
            .on_action(cx.listener(Self::sel_next_char))
            .on_action(cx.listener(Self::prev_line))
            .on_action(cx.listener(Self::next_line))
            .on_action(cx.listener(Self::sel_prev_line))
            .on_action(cx.listener(Self::sel_next_line))
            .on_action(cx.listener(Self::prev_word_a))
            .on_action(cx.listener(Self::next_word_a))
            .on_action(cx.listener(Self::sel_prev_word))
            .on_action(cx.listener(Self::sel_next_word))
            .on_action(cx.listener(Self::prev_para))
            .on_action(cx.listener(Self::next_para))
            .on_action(cx.listener(Self::sel_prev_para))
            .on_action(cx.listener(Self::sel_next_para))
            .on_action(cx.listener(Self::line_start))
            .on_action(cx.listener(Self::line_end))
            .on_action(cx.listener(Self::sel_line_start))
            .on_action(cx.listener(Self::sel_line_end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::sel_doc_start))
            .on_action(cx.listener(Self::sel_doc_end))
            .on_action(cx.listener(Self::page_back))
            .on_action(cx.listener(Self::page_forward))
            .on_action(cx.listener(Self::sel_page_back))
            .on_action(cx.listener(Self::sel_page_forward))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_back))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::new_paragraph))
            .on_action(cx.listener(Self::insert_tab))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_without_assists))
            .on_action(cx.listener(Self::copy_plain_reading))
            .on_action(cx.listener(Self::ruby))
            .on_action(cx.listener(Self::emphasis))
            .on_action(cx.listener(|v, _: &MarkStandard, _, cx| v.set_mark(Mark::Standard, cx)))
            .on_action(cx.listener(|v, _: &MarkSesameFilled, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::SesameFilled), cx)))
            .on_action(cx.listener(|v, _: &MarkSesameOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::SesameOpen), cx)))
            .on_action(cx.listener(|v, _: &MarkDotFilled, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::DotFilled), cx)))
            .on_action(cx.listener(|v, _: &MarkDotOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::DotOpen), cx)))
            .on_action(cx.listener(|v, _: &MarkCircleFilled, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::CircleFilled), cx)))
            .on_action(cx.listener(|v, _: &MarkCircleOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::CircleOpen), cx)))
            .on_action(cx.listener(|v, _: &MarkDoubleCircleFilled, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::DoubleCircleFilled), cx)))
            .on_action(cx.listener(|v, _: &MarkDoubleCircleOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::DoubleCircleOpen), cx)))
            .on_action(cx.listener(|v, _: &MarkTriangleFilled, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::TriangleFilled), cx)))
            .on_action(cx.listener(|v, _: &MarkTriangleOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::TriangleOpen), cx)))
            .on_action(cx.listener(Self::quick_fix))
            .on_action(cx.listener(Self::remove_all_period_warnings))
            .on_action(cx.listener(Self::format_indentation))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::zoom_reset))
            .on_action(cx.listener(Self::toggle_mode))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(EditorElement { view: cx.entity() });
        if let Some(p) = &self.ruby {
            root = root.child(p.clone());
        }
        root
    }
}

// ---------------------------------------------------------------- element

enum Draw {
    Glyph { origin: Point<Pixels>, font: FontId, glyph: u32, size: f32, color: Hsla },
    Svg { bounds: Bounds<Pixels>, key: SharedString, data: Arc<[u8]>, color: Hsla },
    EmojiText { bounds: Bounds<Pixels>, size: f32, text: SharedString },
    Tofu { bounds: Bounds<Pixels>, ch: char },
}

pub struct Frame {
    bg: Hsla,
    ink: Hsla,
    secondary: Hsla,
    accent: Hsla,
    selection: Hsla,
    warning: Hsla,
    draws: Vec<Draw>,
    quads: Vec<(Bounds<Pixels>, Hsla)>,
    /// (from, to, thickness, colour, wavy)
    lines: Vec<(Point<Pixels>, Point<Pixels>, f32, Hsla, bool)>,
    caret: Option<(Bounds<Pixels>, Hsla)>,
    caret_width: f32,
    vertical: bool,
    pending_layout: bool,
}

struct EditorElement {
    view: Entity<EditorView>,
}

impl IntoElement for EditorElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = (Frame, Hitbox);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = GStyle::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Frame, Hitbox) {
        let frame = self.view.update(cx, |v, cx| v.prepare_frame(bounds, window, cx));
        if frame.pending_layout {
            window.request_animation_frame();
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        (frame, hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut (Frame, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (f, hitbox) = state;
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
        window.set_cursor_style(if f.vertical { CursorStyle::IBeamCursorForVerticalLayout } else { CursorStyle::IBeam }, hitbox);
        window.paint_quad(fill(bounds, f.bg));
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            for (b, c) in &f.quads {
                window.paint_quad(fill(*b, *c));
            }
            for d in &f.draws {
                match d {
                    Draw::Glyph { origin, font, glyph, size, color } => {
                        let _ = window.paint_glyph(*origin, *font, gpui_kit::GlyphId(*glyph), px(*size), *color);
                    }
                    Draw::Svg { bounds, key, data, color } => {
                        let _ = window.paint_svg(*bounds, key.clone(), Some(data), gpui_kit::TransformationMatrix::unit(), *color, cx);
                    }
                    Draw::EmojiText { bounds, size, text } => {
                        let run = TextRun {
                            len: text.len(),
                            font: font(config::emoji_family()),
                            color: f.ink,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(text.clone(), px(*size * 0.85), &[run], None);
                        let w = line.width;
                        let origin = point(bounds.left() + (bounds.size.width - w) / 2.0, bounds.top());
                        let _ = line.paint(origin, bounds.size.height, TextAlign::Left, None, window, cx);
                    }
                    Draw::Tofu { bounds, ch } => {
                        window.paint_quad(outline(*bounds, f.secondary, gpui_kit::BorderStyle::Solid));
                        let hex = SharedString::from(format!("{:04X}", *ch as u32));
                        let fs = (bounds.size.width.as_f32() / 3.2).max(5.0);
                        let run = TextRun {
                            len: hex.len(),
                            font: font(".SystemUIFont"),
                            color: f.secondary,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(hex, px(fs), &[run], None);
                        let origin = point(bounds.left() + (bounds.size.width - line.width) / 2.0, bounds.top() + (bounds.size.height - px(fs * 1.2)) / 2.0);
                        let _ = line.paint(origin, px(fs * 1.2), TextAlign::Left, None, window, cx);
                    }
                }
            }
            for (a, b, t, color, wavy) in &f.lines {
                paint_line(window, *a, *b, *t, *color, *wavy, f.vertical);
            }
            if let Some((r, c)) = f.caret {
                window.paint_quad(fill(r, c));
            }
        });
        let _ = (f.caret_width, f.accent);
    }
}

fn paint_line(window: &mut Window, a: Point<Pixels>, b: Point<Pixels>, t: f32, color: Hsla, wavy: bool, vertical: bool) {
    if !wavy {
        let r = if vertical {
            Bounds::from_corners(point(a.x - px(t / 2.0), a.y.min(b.y)), point(a.x + px(t / 2.0), a.y.max(b.y)))
        } else {
            Bounds::from_corners(point(a.x.min(b.x), a.y - px(t / 2.0)), point(a.x.max(b.x), a.y + px(t / 2.0)))
        };
        window.paint_quad(fill(r, color));
        return;
    }
    // A zigzag along the line.
    let mut pb = PathBuilder::stroke(px(t));
    let len = if vertical { (b.y - a.y).as_f32().abs() } else { (b.x - a.x).as_f32().abs() };
    let step = 2.5f32;
    let n = (len / step).max(1.0) as usize;
    for k in 0..=n {
        let d = k as f32 * step;
        let off = if k % 2 == 0 { -1.2 } else { 1.2 };
        let p = if vertical { point(a.x + px(off), a.y.min(b.y) + px(d)) } else { point(a.x.min(b.x) + px(d), a.y + px(off)) };
        if k == 0 {
            pb.move_to(p);
        } else {
            pb.line_to(p);
        }
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}
