//! The editor view (§5): documents shown as one text in one writing mode,
//! painted by a custom element (§20.4) and fed by the platform input handler
//! (§20.5).
//!
//! The view shows a sequence of **sources**, each a shared [`DocModel`]. The
//! Editor view is the view of one source; the Continuous view is the same
//! view over several, with a heading between them, and adds no second layout
//! path (AR-9). Positions are qualified by source ([`DocPos`]), every edit is
//! applied to the document that owns the text (CV-3), and the rows of all
//! sources share one extent tree (AR-6).
//!
//! - `rows`: the row index and extent tree
//! - `pos`: positions and selections across documents
//! - `geom`: mapping between layout coordinates and the screen
//! - `frame`: style, layout and building a frame
//! - `nav`: positions, hit testing and caret movement
//! - `editing`: commands that change text
//! - `find`: find and replace (§5.12)
//! - `mouse`: pointer and wheel
//! - `input`: the platform input handler and composition (§5.7)
//! - `element`: painting

mod editing;
mod element;
mod find;
mod frame;
mod geom;
mod input;
mod mouse;
mod nav;
mod pos;
mod rows;

pub use find::{FindMatch, FindQuery};
pub use pos::{DocPos, ViewSelection};

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, ClipboardItem, Context, CursorStyle, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, KeyContext,
    MouseButton, Render, Subscription, Window, div, prelude::*, rgb,
};

use ruqoku_core::assists;
use ruqoku_core::buffer::Delta;
use ruqoku_core::doc::{Document, ExplicitMark, Mark, Pos};
use ruqoku_core::history::Selection;
use ruqoku_core::notation;
use ruqoku_core::project::WritingMode;
use ruqoku_text::Affinity;
use ruqoku_text::layout::ParagraphLayout;

use crate::actions::*;
use crate::config::{EditorConfig, Translate};
use crate::ime::Composition;
use crate::keymap::context;
use crate::model::{DocEvent, DocModel};
use crate::ruby::RubyPopover;

use element::EditorElement;
use geom::Geom;
use rows::{Estimate, Rows};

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
    /// A document's boundary title was clicked: select it in the tree (CV-8).
    HeadingClicked(ruqoku_core::project::ItemId),
    /// A document's boundary title was double-clicked: open it alone (CV-8).
    OpenAlone(ruqoku_core::project::ItemId),
    /// A command changed all of a document: `before` is to be kept as an
    /// automatic snapshot (SN-3).
    Snapshot {
        item: ruqoku_core::project::ItemId,
        before: Document,
        reason: ruqoku_core::project::Reason,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Granularity {
    Char,
    Word,
    Para,
}

/// A document the view shows.
struct Source {
    model: Entity<DocModel>,
    /// The buffer version the rows were last brought up to.
    version: u64,
    /// The buffer version the view's positions in the document refer to.
    mapped: u64,
}

/// A composition in progress (AR-16), in one document.
#[derive(Clone, Debug)]
struct Composing {
    src: usize,
    comp: Composition,
    /// The selection the commit replaces when it spans paragraphs or
    /// documents; until then nothing changes (IM-4, IM-8).
    replaces: Option<ViewSelection>,
}

pub struct EditorView {
    focus: FocusHandle,
    sources: Vec<Source>,
    rows: Rows,
    sel: ViewSelection,
    aff: Affinity,
    goal: Option<f32>,
    mode: WritingMode,
    zoom: f32,
    scroll: f32,
    autoscroll: bool,
    composing: Option<Composing>,
    /// The composed paragraph's layout, for the composition and paragraph it was made from.
    comp_layout: Option<(Composition, usize, Arc<ParagraphLayout>)>,
    /// Rows whose shown extent the composition overrides.
    comp_rows: Vec<usize>,
    /// The style and settings the rows are laid out for.
    layout_key: u64,
    /// Where idle layout resumes (AR-7).
    idle_row: usize,
    /// Shared so events can hold it while they borrow the view.
    geom: Option<Rc<Geom>>,
    /// UTF-16 paragraph lengths of one source at one version (AR-15).
    lens16: Option<(usize, u64, Vec<usize>)>,
    blink_on: bool,
    last_input: Instant,
    selecting: Option<Granularity>,
    drag_origin: Option<Range<DocPos>>,
    ruby: Option<Entity<RubyPopover>>,
    /// An edit across documents under way: its group and the sources it
    /// touches (ED-53).
    group: Option<(ruqoku_core::history::Group, std::ops::RangeInclusive<usize>)>,
    /// The query whose matches are highlighted (§5.12).
    find: Option<find::Find>,
    cfg_gen: u64,
    source_subs: Vec<Subscription>,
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
    /// The Editor view of one document.
    pub fn new(doc: Entity<DocModel>, mode: WritingMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_sources(vec![doc], mode, window, cx)
    }

    /// A view of several documents in sequence (the Continuous view, AR-9).
    ///
    /// # Panics
    /// If `docs` is empty: a view shows at least one document (CV-1 leaves an
    /// empty subject to the shell).
    pub fn with_sources(
        docs: Vec<Entity<DocModel>>,
        mode: WritingMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        assert!(!docs.is_empty(), "a view shows at least one document");
        let focus = cx.focus_handle();
        let mut subs = Vec::new();
        subs.push(cx.observe_global::<EditorConfig>(|this: &mut Self, cx| {
            let g = cx.global::<EditorConfig>().generation();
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
        let mut v = EditorView {
            focus,
            sources: Vec::new(),
            rows: Rows::new([], Estimate::default()),
            sel: ViewSelection::default(),
            aff: Affinity::Downstream,
            goal: None,
            mode,
            zoom: 1.0,
            scroll: 0.0,
            autoscroll: true,
            composing: None,
            comp_layout: None,
            comp_rows: Vec::new(),
            layout_key: 0,
            idle_row: 0,
            geom: None,
            lens16: None,
            blink_on: true,
            last_input: Instant::now(),
            selecting: None,
            drag_origin: None,
            ruby: None,
            group: None,
            find: None,
            cfg_gen: cx.global::<EditorConfig>().generation(),
            source_subs: Vec::new(),
            _subs: subs,
        };
        v.attach(docs, cx);
        v.start_blink(cx);
        v
    }

    /// Replaces the documents shown — reordered, added or removed members of
    /// the subject — keeping the caret on the same text where its document
    /// is still shown (CV-10).
    pub fn set_sources(&mut self, docs: Vec<Entity<DocModel>>, cx: &mut Context<Self>) {
        assert!(!docs.is_empty(), "a view shows at least one document");
        self.composing = None;
        let remap = |p: DocPos, old: &[Source]| -> DocPos {
            let id = old[p.src].model.entity_id();
            match docs.iter().position(|d| d.entity_id() == id) {
                Some(src) => DocPos::new(src, p.pos),
                None => DocPos::default(),
            }
        };
        let sel = ViewSelection::new(remap(self.sel.anchor, &self.sources), remap(self.sel.head, &self.sources));
        let within = self.find.as_ref().and_then(|f| f.query.within.clone());
        let within = within.map(|w| remap(w.start, &self.sources)..remap(w.end, &self.sources));
        self.attach(docs, cx);
        let sel = ViewSelection::new(self.clamp(sel.anchor, cx), self.clamp(sel.head, cx));
        self.sel = sel;
        if let Some(f) = &mut self.find {
            f.query.within = within;
            f.invalidate();
        }
        self.autoscroll = true;
        cx.notify();
    }

    fn attach(&mut self, docs: Vec<Entity<DocModel>>, cx: &mut Context<Self>) {
        self.source_subs = docs
            .iter()
            .enumerate()
            .flat_map(|(src, d)| {
                [
                    cx.observe(d, |this: &mut Self, _, cx| {
                        this.sync(cx);
                        cx.notify();
                    }),
                    cx.subscribe(d, move |this: &mut Self, _, ev: &DocEvent, cx| {
                        if let DocEvent::Edited(delta) = ev {
                            this.follow(src, delta, cx);
                            this.sync(cx);
                            cx.notify();
                        }
                    }),
                ]
            })
            .collect();
        self.sources = docs
            .into_iter()
            .map(|model| {
                let version = model.read(cx).buffer().version();
                Source { model, version, mapped: version }
            })
            .collect();
        let models: Vec<&DocModel> = self.sources.iter().map(|s| s.model.read(cx)).collect();
        // Estimated for now; the first frame knows the style and re-estimates.
        self.rows = Rows::new(models.iter().map(|m| (m.title(), m.doc())), Estimate::default());
        self.layout_key = 0;
        self.idle_row = 0;
        self.comp_layout = None;
        self.comp_rows.clear();
        self.lens16 = None;
    }

    fn start_blink(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;
                let Ok(keep) = this.update(cx, |v: &mut EditorView, cx| {
                    let blink = cx.global::<EditorConfig>().settings().caret_blink;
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

    // ------------------------------------------------------------ sources

    pub fn source_count(&self) -> usize {
        self.sources.len()
    }

    pub fn source(&self, src: usize) -> &Entity<DocModel> {
        &self.sources[src].model
    }

    /// The document holding the caret (CV-8: the tree and inspector follow it).
    pub fn caret_source(&self) -> &Entity<DocModel> {
        &self.sources[self.sel.head.src].model
    }

    fn model(&self, src: usize) -> &Entity<DocModel> {
        &self.sources[src].model
    }

    fn doc<'a>(&self, src: usize, cx: &'a App) -> &'a Document {
        self.sources[src].model.read(cx).doc()
    }

    fn read_only(&self, src: usize, cx: &App) -> bool {
        self.sources[src].model.read(cx).buffer().is_read_only()
    }

    /// Moves this view's positions in one document through an edit made to
    /// it, so that each stays on its text: a pane keeps its own caret while
    /// another pane edits the same document (§3.4). A position at an
    /// insertion point stays before the inserted text.
    fn follow(&mut self, src: usize, delta: &Delta, cx: &App) {
        let mapped = &mut self.sources[src].mapped;
        if delta.to <= *mapped {
            // Already followed: this view made the edit.
            return;
        }
        let continues = delta.from == *mapped;
        *mapped = delta.to;
        if continues {
            delta.map_all(self.positions_in(src), false);
        }
        // Positions are kept inside the text once every edit so far is
        // followed: until then a later delta of the same update (a paste,
        // then its indentation) still maps them. After a missed edit they
        // are only kept inside the text.
        let m = self.sources[src].model.read(cx);
        if m.buffer().version() == delta.to {
            let doc = m.doc();
            for p in self.positions_in(src) {
                *p = doc.clamp(*p);
            }
        }
    }

    /// The view's positions in one document: the selection, the text a
    /// composition replaces, where a drag began and the range a search is
    /// kept within.
    fn positions_in(&mut self, src: usize) -> impl Iterator<Item = &mut Pos> {
        let replaces = self.composing.as_mut().and_then(|c| c.replaces.as_mut());
        let within = self.find.as_mut().and_then(|f| f.query.within.as_mut());
        [&mut self.sel.anchor, &mut self.sel.head]
            .into_iter()
            .chain(replaces.into_iter().flat_map(|r| [&mut r.anchor, &mut r.head]))
            .chain(self.drag_origin.as_mut().into_iter().flat_map(|r| [&mut r.start, &mut r.end]))
            .chain(within.into_iter().flat_map(|r| [&mut r.start, &mut r.end]))
            .filter(move |p| p.src == src)
            .map(|p| &mut p.pos)
    }

    /// Brings the rows up to date with every source's text and title. An
    /// edit above the viewport does not move the text on screen (AR-6); the
    /// view's positions follow edits in `follow`.
    fn sync(&mut self, cx: &App) {
        for src in 0..self.sources.len() {
            let m = self.sources[src].model.read(cx);
            let (version, doc) = (m.buffer().version(), m.doc());
            let heading = self.rows.heading_row(src);
            if self.rows.row(heading).para.text != m.title() {
                self.anchor_change(heading, 1, |r| {
                    r.set_title(src, m.title());
                });
            }
            if version == self.sources[src].version {
                continue;
            }
            self.sources[src].version = version;
            // Overrides are re-applied by the next frame, at the rows' new indices.
            self.restore_comp_rows();
            let anchor = self.anchor_row();
            if let Some(s) = self.rows.sync(src, doc) {
                if anchor.is_some_and(|a| s.at + s.removed <= a) {
                    self.scroll += s.new_extent - s.old_extent;
                }
                self.idle_row = self.idle_row.min(s.at);
            }
            if self.composing.as_ref().is_some_and(|c| c.src == src) {
                // The text under a composition changed: it no longer applies.
                self.composing = None;
            }
        }
    }

    /// The row the top of the viewport is anchored to, unless the view is at
    /// the top or about to scroll to the caret.
    fn anchor_row(&self) -> Option<usize> {
        (self.scroll > 0.0 && !self.autoscroll).then(|| self.rows.at(self.scroll))
    }

    /// Runs `f`, which may change the extents of `count` rows from `row`, and
    /// keeps the text at the top of the viewport in place if they lie above it.
    fn anchor_change(&mut self, row: usize, count: usize, f: impl FnOnce(&mut Rows)) {
        let above = self.anchor_row().is_some_and(|a| row + count <= a);
        let before = self.rows.start(row + count);
        f(&mut self.rows);
        if above {
            self.scroll += self.rows.start(row + count) - before;
        }
    }

    /// Sets a row's shown extent, keeping the viewport anchored (AR-6).
    fn set_row_extent(&mut self, row: usize, v: f32) {
        if self.rows.extent(row) != v {
            self.anchor_change(row, 1, |r| r.set_extent(row, v));
        }
    }

    // ------------------------------------------------------------ state access

    pub fn selection(&self) -> ViewSelection {
        self.sel
    }

    /// The selection's part in each document it touches, in order (CV-5).
    pub fn selected_ranges(&self, cx: &App) -> Vec<(usize, Range<Pos>)> {
        if self.sel.is_empty() {
            return Vec::new();
        }
        let (a, b) = (self.sel.start(), self.sel.end());
        (a.src..=b.src).map(|src| (src, self.range_in(src, cx))).collect()
    }

    /// The part of the selection in one document.
    fn range_in(&self, src: usize, cx: &App) -> Range<Pos> {
        let (a, b) = (self.sel.start(), self.sel.end());
        let start = if a.src == src { a.pos } else { Pos::default() };
        let end = if b.src == src { b.pos } else { self.doc(src, cx).end() };
        start..end
    }

    pub fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    pub fn set_selection(&mut self, sel: ViewSelection, cx: &mut Context<Self>) {
        let sel = ViewSelection::new(self.clamp(sel.anchor, cx), self.clamp(sel.head, cx));
        self.change_selection(sel, Affinity::Downstream, cx);
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// Scrolls to an offset; the next frame keeps it within the text. It may
    /// be before the start, where typewriter scrolling left it (ED-21).
    pub fn set_scroll(&mut self, s: f32) {
        self.scroll = if s.is_finite() { s } else { 0.0 };
        self.autoscroll = false;
    }

    /// The zoom a new view starts at, before anyone listens for changes.
    pub fn with_zoom(mut self, z: f32) -> Self {
        self.zoom = Self::clamp_zoom(z);
        self
    }

    fn clamp_zoom(z: f32) -> f32 {
        ((z * 10.0).round() / 10.0).clamp(0.5, 3.0)
    }

    pub fn mode(&self) -> WritingMode {
        self.mode
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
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
        self.zoom = Self::clamp_zoom(z);
        self.autoscroll = true;
        cx.emit(EditorEvent::ZoomChanged(self.zoom));
        cx.notify();
    }

    /// Moves the caret to a position and scrolls it into view (jump links, EX-3).
    pub fn jump_to(&mut self, p: DocPos, cx: &mut Context<Self>) {
        let p = self.clamp(p, cx);
        self.change_selection(ViewSelection::caret(p), Affinity::Downstream, cx);
    }

    /// A screen point beside the caret for choosers (EX-1).
    pub fn caret_anchor(&mut self, cx: &mut Context<Self>) -> Option<gpui_kit::Point<gpui_kit::Pixels>> {
        self.geom.as_ref()?;
        let p = self.sel.head;
        Some(self.anchor_for(p, cx))
    }

    /// The emphasis mark at the caret (RB-11 tick).
    pub fn current_mark(&self, cx: &App) -> Option<Mark> {
        let h = self.sel.head;
        ruqoku_core::edit::current_mark(self.doc(h.src, cx), h.pos)
    }

    fn on_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // IM-5: losing focus commits the composition in place.
        if self.composing.is_some() {
            self.commit_composition(window, cx);
        }
        // TA-9: a pane change counts as the caret leaving the paragraph.
        let h = self.sel.head;
        self.caret_leave(h.src, h.pos.para, cx);
        self.model(h.src).update(cx, |m, cx| {
            m.close_group();
            cx.emit(DocEvent::Flush);
        });
        cx.emit(EditorEvent::Blurred);
        cx.notify();
    }

    fn touch(&mut self, cx: &mut Context<Self>) {
        self.last_input = Instant::now();
        self.blink_on = true;
        self.autoscroll = true;
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    fn change_selection(&mut self, sel: ViewSelection, aff: Affinity, cx: &mut Context<Self>) {
        let old = self.sel.head;
        self.sel = sel;
        self.aff = aff;
        self.model(old.src).update(cx, |m, _| m.close_group());
        if (sel.head.src, sel.head.pos.para) != (old.src, old.pos.para) {
            self.caret_leave(old.src, old.pos.para, cx);
        }
        self.touch(cx);
        #[cfg(target_os = "linux")]
        if !self.sel.is_empty() {
            let frag = self.selected_fragment(cx);
            cx.write_to_primary(ClipboardItem::new_string(notation::write_fragment(&frag)));
        }
    }

    /// TA-9 when the caret leaves a paragraph.
    fn caret_leave(&mut self, src: usize, para: usize, cx: &mut Context<Self>) {
        if src >= self.sources.len() {
            return;
        }
        let m = self.model(src).read(cx);
        if m.buffer().is_read_only() || para >= m.doc().len() {
            return;
        }
        // The plan maps the selection through its change; one in another document is unaffected.
        let local = match self.sel.in_one() {
            Some((s, sel)) if s == src => sel,
            _ => Selection::caret(Pos::new(para, 0)),
        };
        let plan = assists::on_caret_leave(m.doc(), para, local, m.buffer().assist_state(), &m.config().assist);
        // A plan that changes no text only moves the assist state on.
        self.edit_doc(src, cx, |b| b.run(plan, local));
    }

    fn hint(&mut self, key: &str, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Hint(cx.t(key)));
    }
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vertical = self.mode == WritingMode::Vertical;
        let mut ctx = KeyContext::default();
        ctx.add(context::EDITOR);
        if vertical {
            ctx.add(context::VERTICAL);
        }
        if self.composing.is_some() {
            ctx.add(context::COMPOSING);
        }
        let dark = cx.global::<EditorConfig>().dark();
        let s = cx.global::<EditorConfig>().settings();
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
            .on_action(
                cx.listener(|v, _: &MarkSesameFilled, _, cx| {
                    v.set_mark(Mark::Explicit(ExplicitMark::SesameFilled), cx)
                }),
            )
            .on_action(
                cx.listener(|v, _: &MarkSesameOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::SesameOpen), cx)),
            )
            .on_action(
                cx.listener(|v, _: &MarkDotFilled, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::DotFilled), cx)),
            )
            .on_action(cx.listener(|v, _: &MarkDotOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::DotOpen), cx)))
            .on_action(
                cx.listener(|v, _: &MarkCircleFilled, _, cx| {
                    v.set_mark(Mark::Explicit(ExplicitMark::CircleFilled), cx)
                }),
            )
            .on_action(
                cx.listener(|v, _: &MarkCircleOpen, _, cx| v.set_mark(Mark::Explicit(ExplicitMark::CircleOpen), cx)),
            )
            .on_action(cx.listener(|v, _: &MarkDoubleCircleFilled, _, cx| {
                v.set_mark(Mark::Explicit(ExplicitMark::DoubleCircleFilled), cx)
            }))
            .on_action(cx.listener(|v, _: &MarkDoubleCircleOpen, _, cx| {
                v.set_mark(Mark::Explicit(ExplicitMark::DoubleCircleOpen), cx)
            }))
            .on_action(cx.listener(|v, _: &MarkTriangleFilled, _, cx| {
                v.set_mark(Mark::Explicit(ExplicitMark::TriangleFilled), cx)
            }))
            .on_action(
                cx.listener(|v, _: &MarkTriangleOpen, _, cx| {
                    v.set_mark(Mark::Explicit(ExplicitMark::TriangleOpen), cx)
                }),
            )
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
