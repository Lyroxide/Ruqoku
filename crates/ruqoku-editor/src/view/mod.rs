mod a11y;
mod ahead;
mod changes;
mod editing;
mod element;
mod find;
mod frame;
mod geom;
mod heads;
mod input;
mod links;
mod mouse;
mod names;
mod nav;
mod page;
mod place;
mod pos;
mod rows;
mod ruling;
mod trace;

pub use element::{InvisibleKind, InvisibleMark};
pub use find::{FindMatch, FindQuery};
pub use heads::HeadNote;
pub use links::{LinkAt, Meant};
pub use names::{NameAt, NameLine, NameMark};
pub use page::{Head, HeadMode};
pub use pos::{DocPos, ViewSelection};

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    HoverListenerMode, IntoElement, KeyContext, MouseButton, Pixels, Point, Render, Role, SharedString, Subscription,
    Window, div, prelude::*,
};

use ruqoku_core::assists;
use ruqoku_core::buffer::{Delta, TextLock};
use ruqoku_core::doc::{Document, ExplicitMark, Mark, Pos};
use ruqoku_core::history::Selection;
use ruqoku_core::names::NameIndex;
use ruqoku_core::project::WritingMode;
use ruqoku_text::Affinity;

use crate::actions::*;
use crate::backdrop::{self, EditorPaper};
use crate::comment::CommentPopover;
use crate::config::{EditorConfig, Translate};
use crate::ime::Composition;
use crate::keymap::context;
use crate::look::Look;
use crate::model::{DocEvent, DocModel};
use crate::ruby::RubyPopover;

use element::EditorElement;
use geom::Geom;
use rows::{Estimate, Rows, Splice};

#[derive(Clone, Debug)]
pub enum EditorEvent {
    Hint(String),
    SelectionChanged,
    ModeChanged(WritingMode),
    ZoomChanged(f32),
    /// The writer moved the view: with the wheel, the page keys, by taking
    /// the caret out of it, or by asking for a place
    /// ([`EditorView::reveal`]). The view never announces a move made by
    /// [`EditorView::scroll_to`], [`EditorView::jump_to`] or
    /// [`EditorView::set_selection`].
    Scrolled,
    HeadingClicked(ruqoku_core::project::ItemId),
    OpenAlone(ruqoku_core::project::ItemId),
    /// The pointer came to rest on a link or a name the text underlines, or
    /// left the one it rested on (`None`).
    Pointed(Option<Meant>),
    /// The writer clicked a link or a name the text underlines with the
    /// secondary modifier held, to follow the link or open the name's page.
    Open(Meant),
    /// The writer holds the secondary modifier over a name the text
    /// underlines, or has let go of it (`None`).
    Traced(Option<NameAt>),
    /// The writer pressed a note in the margin: the comments it stands for,
    /// or none for the synopsis of `item`.
    NoteOpened { item: ruqoku_core::project::ItemId, comments: Vec<String> },
    /// A command changed all of a document: `before` is to be kept as an
    /// automatic snapshot.
    Snapshot {
        item: ruqoku_core::project::ItemId,
        before: Document,
        reason: ruqoku_core::project::Reason,
    },
}

/// A place along the text that survives rewrapping: a paragraph of one of
/// the documents shown, and how far into it from 0 at its start to 1 at its
/// end. A document's title, when shown, belongs to its first paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollPos {
    pub src: usize,
    pub para: usize,
    pub into: f32,
}

/// The text as last painted, in window coordinates, for what the host lays
/// over it or draws about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageBox {
    pub mode: WritingMode,
    /// The part of the window the lines are drawn in, between their first
    /// and last characters.
    pub text: Bounds<Pixels>,
    /// From one line to the next, a whole number of pixels.
    pub pitch: f32,
    /// The edge of the first whole line in view: its right in vertical
    /// writing, its top in horizontal.
    pub first_line: f32,
    pub caret: Option<Bounds<Pixels>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Writer,
    Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Granularity {
    Char,
    Word,
    Para,
}

struct Source {
    model: Entity<DocModel>,
    version: u64,
    mapped: u64,
}

#[derive(Clone, Debug)]
struct Composing {
    src: usize,
    comp: Composition,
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
    mode_locked: bool,
    zoom: f32,
    scroll: f32,
    autoscroll: Option<By>,
    composing: Option<Composing>,
    /// Display scale, element origin, caret box and composition when the
    /// platform last placed the input method's panel.
    ime_anchor: Option<(f32, Point<Pixels>, Option<Bounds<Pixels>>, Option<Composition>)>,
    comp_layout: Option<frame::Composed>,
    comp_rows: Vec<usize>,
    layout_key: u64,
    ahead: ahead::Ahead,
    geom: Option<Rc<Geom>>,
    blink_on: bool,
    is_focused: bool,
    last_input: Instant,
    selecting: Option<(Granularity, Range<DocPos>)>,
    #[cfg(target_os = "linux")]
    primary: Option<gpui_kit::Task<()>>,
    ruby: Option<Entity<RubyPopover>>,
    comment: Option<Entity<CommentPopover>>,
    active_comment: Option<String>,
    broken_links: Arc<HashSet<String>>,
    group: Option<(ruqoku_core::history::Group, std::ops::RangeInclusive<usize>)>,
    find: Option<find::Find>,
    saved_passage: Option<Range<DocPos>>,
    changes: changes::Changes,
    names: Arc<NameIndex>,
    traced: Option<Arc<HashSet<ruqoku_core::project::ItemId>>>,
    synopses: Vec<Option<SharedString>>,
    heads: heads::Heads,
    first_uses: Vec<names::FirstUses>,
    painted_names: Vec<NameMark>,
    painted_links: Vec<LinkAt>,
    pointed: links::Pointed,
    trace: trace::Trace,
    reading: place::Reading,
    look: Option<Look>,
    paper: Option<Entity<EditorPaper>>,
    a11y: a11y::Cache,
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
    /// A view of several documents in sequence: the Continuous view, laid
    /// out by the same path as a single document.
    ///
    /// # Panics
    /// If `docs` is empty: a view shows at least one document, and the shell
    /// handles an empty subject.
    pub fn with_sources(
        docs: Vec<Entity<DocModel>>,
        mode: WritingMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        assert!(!docs.is_empty(), "a view shows at least one document");
        let focus = cx.focus_handle();
        let mut subs = Vec::new();
        subs.push(cx.observe_global::<EditorConfig>(|_: &mut Self, cx| cx.notify()));
        subs.push(cx.observe_keystrokes(|this: &mut Self, ev, _, cx| this.on_any_key(ev, cx)));
        subs.push(cx.on_blur(&focus, window, |this: &mut Self, _, cx| {
            this.is_focused = false;
            this.on_blur(cx);
        }));
        subs.push(cx.on_focus(&focus, window, |this: &mut Self, _, cx| {
            this.is_focused = true;
            this.blink_on = true;
            cx.notify();
        }));
        subs.push(cx.observe_window_activation(window, |_, _, cx| cx.notify()));
        let mut v = EditorView {
            focus,
            sources: Vec::new(),
            rows: Rows::new([], Estimate::default()),
            sel: ViewSelection::default(),
            aff: Affinity::Downstream,
            goal: None,
            mode,
            mode_locked: false,
            zoom: 1.0,
            scroll: 0.0,
            autoscroll: Some(By::Host),
            composing: None,
            ime_anchor: None,
            comp_layout: None,
            comp_rows: Vec::new(),
            layout_key: 0,
            ahead: Default::default(),
            geom: None,
            blink_on: true,
            is_focused: false,
            last_input: Instant::now() - BLINK,
            selecting: None,
            #[cfg(target_os = "linux")]
            primary: None,
            ruby: None,
            comment: None,
            active_comment: None,
            broken_links: Arc::default(),
            group: None,
            find: None,
            saved_passage: None,
            changes: changes::Changes::default(),
            names: Arc::new(NameIndex::default()),
            first_uses: Vec::new(),
            painted_names: Vec::new(),
            painted_links: Vec::new(),
            traced: None,
            synopses: Vec::new(),
            heads: heads::Heads::default(),
            pointed: links::Pointed::Nothing,
            trace: trace::Trace::default(),
            reading: place::Reading::default(),
            look: None,
            paper: None,
            a11y: a11y::Cache::default(),
            source_subs: Vec::new(),
            _subs: subs,
        };
        v.attach(docs, cx);
        v.start_blink(cx);
        v
    }

    /// Replaces the documents shown — reordered, added or removed members of
    /// the subject — keeping the caret on the same text, and the same text in
    /// view, where its document is still shown.
    pub fn set_sources(&mut self, docs: Vec<Entity<DocModel>>, cx: &mut Context<Self>) {
        assert!(!docs.is_empty(), "a view shows at least one document");
        self.composing = None;
        self.selecting = None;
        self.goal = None;
        let old: Vec<_> = self.sources.iter().map(|s| s.model.entity_id()).collect();
        let still_at = |p: DocPos| {
            let src = docs.iter().position(|d| d.entity_id() == old[p.src])?;
            Some(DocPos::new(src, p.pos))
        };
        let remap = |sel: ViewSelection| {
            let head = still_at(sel.head);
            let anchor = still_at(sel.anchor);
            if let (Some(a), Some(h)) = (anchor, head) {
                let start = a.src.min(h.src);
                let ids = &old[sel.start().src..=sel.end().src];
                if a.src.abs_diff(h.src) + 1 == ids.len()
                    && docs[start..=a.src.max(h.src)].iter().map(Entity::entity_id).eq(ids.iter().copied())
                {
                    return ViewSelection::new(a, h);
                }
            }
            ViewSelection::caret(head.or(anchor).unwrap_or_default())
        };
        let sel = remap(self.sel);
        if let Some(w) = self.find.as_mut().and_then(|f| f.query.within.as_mut()).or(self.saved_passage.as_mut()) {
            let range = remap(ViewSelection::new(w.start, w.end));
            *w = range.start()..range.end();
        }
        self.reading.remap(still_at);
        self.attach(docs, cx);
        self.painted_names.clear();
        self.painted_links.clear();
        self.pointed.forget();
        self.sel = ViewSelection::new(self.clamp(sel.anchor, cx), self.clamp(sel.head, cx));
        if let Some(f) = &mut self.find {
            f.invalidate();
        }
        if self.reading.held().is_none() {
            self.autoscroll = Some(By::Host);
        }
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
                    cx.subscribe(d, move |this: &mut Self, _, ev: &DocEvent, cx| match ev {
                        DocEvent::Edited(delta) => {
                            this.follow(src, delta, cx);
                            this.sync_source_delta(src, delta, cx);
                            this.sync(cx);
                            cx.notify();
                        }
                        DocEvent::Reset { delta, .. } => {
                            this.follow(src, delta, cx);
                            this.sync(cx);
                            cx.notify();
                        }
                        _ => {}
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
        self.rows = Rows::new(models.iter().map(|m| (m.title(), m.doc())), Estimate::default());
        self.layout_key = 0;
        self.ahead = Default::default();
        self.comp_layout = None;
        self.comp_rows.clear();
        self.a11y.forget();
        self.first_uses.clear();
        self.heads.put_away();
    }

    fn start_blink(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;
                let Ok(()) = this.update(cx, |v: &mut EditorView, cx| {
                    if !v.is_focused {
                        return;
                    }
                    let cfg = cx.global::<EditorConfig>();
                    let blink = cfg.settings().caret_blink && !cfg.colors().eink && !cx.reduce_motion();
                    if v.last_input.elapsed() < BLINK || !blink {
                        if !v.blink_on {
                            v.blink_on = true;
                            cx.notify();
                        }
                    } else {
                        v.blink_on = !v.blink_on;
                        cx.notify();
                    }
                }) else {
                    break;
                };
            }
        })
        .detach();
    }

    pub fn source_count(&self) -> usize {
        self.sources.len()
    }

    pub fn source(&self, src: usize) -> &Entity<DocModel> {
        &self.sources[src].model
    }

    pub fn caret_source(&self) -> &Entity<DocModel> {
        &self.sources[self.sel.head.src].model
    }

    fn doc<'a>(&self, src: usize, cx: &'a App) -> &'a Document {
        self.sources[src].model.read(cx).doc()
    }

    fn read_only(&self, src: usize, cx: &App) -> bool {
        !self.sources[src].model.read(cx).buffer().is_editable()
    }

    /// Whether an edit of `src` is refused; a locked document says why.
    fn refuses_edit(&mut self, src: usize, cx: &mut Context<Self>) -> bool {
        let doc = self.source(src).read(cx);
        match doc.buffer().lock() {
            Some(TextLock::Manual) if self.sources.len() > 1 && !doc.title().is_empty() => {
                cx.emit(EditorEvent::Hint(cx.t_args("doc.locked_named", &[("title", doc.title())])));
            }
            Some(TextLock::Manual) => self.hint("doc.locked_hint", cx),
            Some(TextLock::Trash) => self.hint("tree.error.in_trash", cx),
            None => return !doc.buffer().is_editable(),
        }
        true
    }

    fn refuses_selection(&mut self, sel: ViewSelection, cx: &mut Context<Self>) -> bool {
        (sel.start().src..=sel.end().src).any(|src| self.refuses_edit(src, cx))
    }

    fn follow(&mut self, src: usize, delta: &Delta, cx: &App) {
        let mapped = &mut self.sources[src].mapped;
        if delta.to <= *mapped {
            return;
        }
        let continues = delta.from == *mapped;
        *mapped = delta.to;
        if continues {
            delta.map_all(self.positions_in(src));
            if let Some(find) = &mut self.find {
                find.edited(src, delta);
            }
        }
        self.clamp_if_caught_up(src, delta.to, cx);
    }

    fn clamp_if_caught_up(&mut self, src: usize, version: u64, cx: &App) {
        let m = self.sources[src].model.read(cx);
        if m.buffer().version() == version {
            let doc = m.doc();
            for p in self.positions_in(src) {
                *p = doc.clamp(*p);
            }
        }
    }

    fn positions_in(&mut self, src: usize) -> impl Iterator<Item = &mut Pos> {
        let replaces = self.composing.as_mut().and_then(|c| c.replaces.as_mut());
        let within = self.find.as_mut().and_then(|f| f.query.within.as_mut()).or(self.saved_passage.as_mut());
        [&mut self.sel.anchor, &mut self.sel.head]
            .into_iter()
            .chain(replaces.into_iter().flat_map(|r| [&mut r.anchor, &mut r.head]))
            .chain(self.selecting.as_mut().into_iter().flat_map(|(_, r)| [&mut r.start, &mut r.end]))
            .chain(within.into_iter().flat_map(|r| [&mut r.start, &mut r.end]))
            .chain(self.reading.positions())
            .filter(move |p| p.src == src)
            .map(|p| &mut p.pos)
    }

    fn sync_source_delta(&mut self, src: usize, delta: &Delta, cx: &App) {
        let version = self.sources[src].model.read(cx).buffer().version();
        if self.sources[src].version != delta.from || version != delta.to {
            return;
        }
        self.sources[src].version = version;
        self.restore_comp_rows();
        for ch in delta.changes() {
            let anchor = self.anchor_row();
            let s = self.rows.sync_range(src, ch.start, ch.old.len(), &ch.new);
            self.after_splice(src, s, anchor);
        }
        if self.composing.as_ref().is_some_and(|c| c.src == src) {
            self.composing = None;
        }
    }

    fn sync(&mut self, cx: &App) {
        for src in 0..self.sources.len() {
            let m = self.sources[src].model.read(cx);
            let (version, doc) = (m.buffer().version(), m.doc());
            let heading = self.rows.heading_row(src);
            if self.rows.row(heading).para.text != m.title() {
                self.anchor_change(heading, 1, |r| r.set_title(src, m.title()));
            }
            if version == self.sources[src].version {
                continue;
            }
            self.sources[src].version = version;
            self.restore_comp_rows();
            let anchor = self.anchor_row();
            if let Some(s) = self.rows.sync(src, doc) {
                self.after_splice(src, s, anchor);
            }
            if self.composing.as_ref().is_some_and(|c| c.src == src) {
                self.composing = None;
            }
        }
    }

    fn after_splice(&mut self, src: usize, s: Splice, anchor: Option<usize>) {
        if anchor.is_some_and(|a| s.at + s.removed <= a) {
            self.move_on(s.new_extent - s.old_extent);
        }
        if let Some(uses) = self.first_uses.get_mut(src) {
            uses.forget_from(s.at - self.rows.para_row(src, 0));
        }
    }

    fn layers_that_need_the_text_drawn(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        [self.margin_layer(cx).into_any_element(), self.way_back(cx).into_any_element()]
    }

    fn keeps_its_place(&self) -> bool {
        self.autoscroll.is_none()
    }

    fn anchor_row(&self) -> Option<usize> {
        (self.scroll > 0.0 && self.keeps_its_place()).then(|| self.rows.at(self.scroll))
    }

    fn anchor_change(&mut self, row: usize, count: usize, f: impl FnOnce(&mut Rows)) {
        let above = self.anchor_row().is_some_and(|a| row + count <= a);
        let before = self.rows.start(row + count);
        f(&mut self.rows);
        if above {
            self.move_on(self.rows.start(row + count) - before);
        }
    }

    fn move_on(&mut self, by: f32) {
        self.scroll += by;
        self.reading.moved_on(by);
    }

    fn set_row_extent(&mut self, row: usize, v: f32) {
        if self.rows.extent(row) != v {
            self.anchor_change(row, 1, |r| r.set_extent(row, v));
        }
    }

    pub fn selection(&self) -> ViewSelection {
        self.sel
    }

    pub fn set_active_comment(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.active_comment != id {
            self.active_comment = id;
            cx.notify();
        }
    }

    /// Draws the links of `broken`, by their notes' ids, as broken.
    pub fn set_broken_links(&mut self, broken: Arc<HashSet<String>>, cx: &mut Context<Self>) {
        if self.broken_links != broken {
            self.broken_links = broken;
            cx.notify();
        }
    }

    /// Forgets the link or name the pointer was last told to rest on. The
    /// next move of the pointer tells of what it rests on again, even the
    /// same name; a pointer left where it was tells nothing.
    pub fn forget_pointed(&mut self) {
        self.pointed.forget();
    }

    pub fn broken_links(&self) -> &HashSet<String> {
        &self.broken_links
    }

    pub fn active_comment(&self) -> Option<&str> {
        self.active_comment.as_deref()
    }

    pub fn comment_at_caret(&self, cx: &App) -> Option<String> {
        let h = self.sel.head;
        let m = self.source(h.src).read(cx);
        let comments = m.comments();
        let selected = self.active_comment().and_then(|id| {
            comments.iter().find(|c| {
                c.id == id && self.sel.anchor.src == h.src && self.sel.anchor.pos == c.start && h.pos == c.end
            })
        });
        let found = selected
            .or_else(|| comments.iter().find(|c| c.done() != Some(true) && c.contains_pos(h.pos)))
            .or_else(|| comments.iter().find(|c| c.contains_pos(h.pos)))?;
        Some(found.id.clone())
    }

    pub fn comment_popover(&self) -> Option<&Entity<CommentPopover>> {
        self.comment.as_ref()
    }

    /// The selection's part in each document it touches, in order.
    pub fn selected_ranges(&self, cx: &App) -> Vec<(usize, Range<Pos>)> {
        if self.sel.is_empty() {
            return Vec::new();
        }
        let (a, b) = (self.sel.start(), self.sel.end());
        (a.src..=b.src).map(|src| (src, self.range_in(src, cx))).collect()
    }

    fn range_in(&self, src: usize, cx: &App) -> Range<Pos> {
        self.part_in(&(self.sel.start()..self.sel.end()), src, cx)
    }

    fn sel_in(&self, src: usize) -> Option<Selection> {
        self.sel.in_one().filter(|&(s, _)| s == src).map(|(_, sel)| sel)
    }

    pub fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    pub fn set_selection(&mut self, sel: ViewSelection, cx: &mut Context<Self>) {
        let sel = ViewSelection::new(self.clamp(sel.anchor, cx), self.clamp(sel.head, cx));
        self.change_selection(sel, Affinity::Downstream, cx);
        self.autoscroll = Some(By::Host);
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// Scrolls to an offset; the next frame keeps it within the text. It may
    /// be before the start, where typewriter scrolling left it.
    pub fn set_scroll(&mut self, s: f32) {
        self.scroll = if s.is_finite() { s } else { 0.0 };
        self.autoscroll = None;
        self.reading.stop();
        self.reading.let_go();
        self.reading.scroll_must_show_caret = false;
    }

    /// The place at the view's leading edge: its top in horizontal writing,
    /// its right in vertical writing.
    pub fn scroll_pos(&self) -> ScrollPos {
        let (src, para) = self.para_at_block(self.scroll);
        let (start, extent) = self.para_span(src, para);
        let into = if extent > 0.0 { ((self.scroll - start) / extent).clamp(0.0, 1.0) } else { 0.0 };
        ScrollPos { src, para, into }
    }

    /// Scrolls `pos` to the view's leading edge, as far as the text lets it.
    /// A paragraph past the end of its document is that document's end. Once
    /// no more of these come, the view goes on to a whole line.
    pub fn scroll_to(&mut self, pos: ScrollPos, cx: &mut Context<Self>) {
        self.sync(cx);
        let src = pos.src.min(self.sources.len() - 1);
        let last = self.rows.paras(src) - 1;
        let (para, into) = if pos.para > last { (last, 1.0) } else { (pos.para, pos.into.clamp(0.0, 1.0)) };
        self.layout_of(src, para, cx);
        let (start, extent) = self.para_span(src, para);
        self.set_scroll(start + into * extent);
        self.rest_soon(false, cx);
        cx.notify();
    }

    /// The margin the notes about the text are written in, as last painted.
    /// `None` before that, and in a look, which has none.
    pub fn head(&self) -> Option<Head> {
        Some(self.geom.as_ref()?.page.as_ref()?.head)
    }

    /// Marks every use of the names of `pages`, or of none.
    pub fn set_traced(&mut self, pages: Option<Arc<HashSet<ruqoku_core::project::ItemId>>>, cx: &mut Context<Self>) {
        if self.traced != pages {
            self.traced = pages;
            cx.notify();
        }
    }

    /// The synopses written at the head of the documents, one for each source.
    pub fn set_synopses(&mut self, synopses: Vec<Option<SharedString>>, cx: &mut Context<Self>) {
        if self.synopses != synopses {
            self.synopses = synopses;
            cx.notify();
        }
    }

    fn para_span(&self, src: usize, para: usize) -> (f32, f32) {
        let row = self.rows.para_row(src, para);
        let start = self.rows.start(if para == 0 { self.rows.heading_row(src) } else { row });
        (start, self.rows.start(row) + self.rows.extent(row) - start)
    }

    /// Puts the caret back where the writer left it, scrolled to `scroll` if
    /// that shows it. Otherwise, and with typewriter scrolling on, its line
    /// is in the middle. A caret left at the very start was never put there,
    /// so it is not the place to go back to.
    pub fn restore_caret(&mut self, sel: ViewSelection, scroll: f32, cx: &mut Context<Self>) {
        self.set_selection(sel, cx);
        let placed = sel != ViewSelection::default();
        self.reading.caret_was_placed = placed;
        if !self.typewriter(cx) {
            self.set_scroll(scroll);
            self.reading.scroll_must_show_caret = placed;
        }
    }

    /// Leaves the view just opened at the scroll it was given, though the
    /// caret isn't in it: the reader was here a moment ago.
    pub fn stay_where_left(&mut self) {
        self.reading.scroll_must_show_caret = false;
    }

    /// The zoom a new view starts at, before anyone listens for changes.
    pub fn with_zoom(mut self, z: f32) -> Self {
        self.zoom = Self::clamp_zoom(z);
        self
    }

    pub fn with_paper(mut self, paper: Entity<EditorPaper>, cx: &mut Context<Self>) -> Self {
        self._subs.push(cx.observe(&paper, |_, _, cx| cx.notify()));
        self.paper = Some(paper);
        self
    }

    fn regular_paper<'a>(&self, cx: &'a App) -> Option<&'a EditorPaper> {
        if self.look.is_some() {
            return None;
        }
        Some(self.paper.as_ref()?.read(cx))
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

    pub fn look(&self) -> Option<&Look> {
        self.look.as_ref()
    }

    /// Paints in focus mode's appearance, or with `None` as the editor
    /// settings say. The caret stays where it is and in view.
    pub fn set_look(&mut self, look: Option<Look>, cx: &mut Context<Self>) {
        if self.look != look {
            self.look = look;
            self.autoscroll = Some(By::Host);
            cx.notify();
        }
    }

    fn typewriter(&self, cx: &App) -> bool {
        match &self.look {
            Some(l) => l.typewriter,
            None => cx.global::<EditorConfig>().settings().typewriter_scrolling,
        }
    }

    pub fn mode_locked(&self) -> bool {
        self.mode_locked
    }

    pub fn set_mode_lock(&mut self, lock: Option<WritingMode>, fallback: WritingMode, cx: &mut Context<Self>) {
        if self.mode_locked != lock.is_some() || lock.is_some_and(|mode| mode != self.mode) {
            self.mode_locked = lock.is_some();
            self.apply_mode(lock.unwrap_or(fallback), cx);
        }
    }

    pub fn set_mode(&mut self, mode: WritingMode, cx: &mut Context<Self>) {
        if !self.mode_locked && self.mode != mode {
            self.apply_mode(mode, cx);
            cx.emit(EditorEvent::ModeChanged(mode));
        }
    }

    fn apply_mode(&mut self, mode: WritingMode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            self.goal = None;
        }
        cx.notify();
    }

    pub fn set_zoom(&mut self, z: f32, cx: &mut Context<Self>) {
        self.zoom = Self::clamp_zoom(z);
        cx.emit(EditorEvent::ZoomChanged(self.zoom));
        cx.notify();
    }

    pub fn jump_to(&mut self, p: DocPos, cx: &mut Context<Self>) {
        self.set_selection(ViewSelection::caret(p), cx);
    }

    fn on_blur(&mut self, cx: &mut Context<Self>) {
        self.stop_tracing(cx);
        self.commit_composition(cx);
        let h = self.sel.head;
        self.caret_leave(h.src, h.pos.para, cx);
        self.source(h.src).update(cx, |m, cx| {
            m.close_group();
            cx.emit(DocEvent::Flush);
        });
        cx.notify();
    }

    fn touch(&mut self, cx: &mut Context<Self>) {
        self.goal = None;
        self.last_input = Instant::now();
        self.blink_on = true;
        self.autoscroll = Some(By::Writer);
        self.halt(cx);
        self.reading.caret_was_placed = true;
        self.pointed.forget();
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    fn change_selection(&mut self, sel: ViewSelection, aff: Affinity, cx: &mut Context<Self>) {
        let old = self.sel.head;
        self.sel = sel;
        self.aff = aff;
        self.source(old.src).update(cx, |m, _| m.close_group());
        if (sel.head.src, sel.head.pos.para) != (old.src, old.pos.para) {
            self.caret_leave(old.src, old.pos.para, cx);
        }
        self.touch(cx);
        #[cfg(target_os = "linux")]
        {
            self.primary = (self.selecting.is_none() && !self.sel.is_empty()).then(|| {
                let selection = self.sel;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    let _ = this.update(cx, |v, cx| {
                        if v.sel == selection {
                            v.write_primary(cx);
                        }
                    });
                })
            });
        }
    }

    #[cfg(target_os = "linux")]
    fn write_primary(&self, cx: &mut App) {
        if !self.sel.is_empty() {
            let text = ruqoku_core::notation::write_fragment(&self.selected_fragment(cx));
            cx.write_to_primary(gpui_kit::ClipboardItem::new_string(text));
        }
    }

    fn caret_leave(&mut self, src: usize, para: usize, cx: &mut Context<Self>) {
        let m = self.source(src).read(cx);
        if !m.buffer().is_editable() || para >= m.doc().len() {
            return;
        }
        let local = self.sel_in(src).unwrap_or(Selection::caret(Pos::new(para, 0)));
        let caret_stays = (self.sel.head.src, self.sel.head.pos.para) == (src, para);
        let siblings =
            self.sources.iter().enumerate().filter(|&(i, _)| i != src).map(|(_, s)| s.model.read(cx).buffer());
        let plan = if caret_stays {
            assists::on_blur(m.buffer(), para, local, siblings)
        } else {
            assists::on_caret_leave(m.buffer(), para, local, siblings)
        };
        self.edit_doc(src, cx, |b| b.run(plan, local));
    }

    fn marks<A>(mark: ExplicitMark) -> impl Fn(&mut Self, &A, &mut Window, &mut Context<Self>) {
        move |v, _, _, cx| v.set_mark(Mark::Explicit(mark), cx)
    }

    fn hint(&mut self, key: &str, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Hint(cx.t(key)));
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.is_focused = self.focus.is_focused(window) && window.is_window_active();
        let vertical = self.mode == WritingMode::Vertical;
        let mut ctx = KeyContext::default();
        if self.ruby.is_none() && self.comment.is_none() {
            ctx.add(context::EDITOR);
            if vertical {
                ctx.add(context::VERTICAL);
            }
            if self.composing.is_some() {
                ctx.add(context::COMPOSING);
            }
        }
        let bg = crate::colors::hsla(cx.global::<EditorConfig>().colors().page);
        let backdrop = self.regular_paper(cx).and_then(|paper| {
            let backdrop = paper.visible_backdrop()?;
            let image = paper.image.clone();
            Some(backdrop::layer(backdrop, move |_, _| image).debug_selector(|| "editor-backdrop".into()))
        });
        let exposed = window.is_a11y_active().then(|| self.exposed(cx));
        let root = div()
            .id("rq-editor")
            .role(Role::MultilineTextInput)
            .when_some(exposed, |d, e| d.a11y_synthetic_children(move |b| e.push(b)))
            .key_context(ctx)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .when(self.look.is_none(), |d| d.bg(bg))
            .children(backdrop)
            .map(|root| Self::on_moves(root, cx))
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
            .on_action(cx.listener(Self::add_comment_action))
            .on_action(cx.listener(|v, _: &MarkStandard, _, cx| v.set_mark(Mark::Standard, cx)))
            .on_action(cx.listener(Self::marks::<MarkSesameFilled>(ExplicitMark::SesameFilled)))
            .on_action(cx.listener(Self::marks::<MarkSesameOpen>(ExplicitMark::SesameOpen)))
            .on_action(cx.listener(Self::marks::<MarkDotFilled>(ExplicitMark::DotFilled)))
            .on_action(cx.listener(Self::marks::<MarkDotOpen>(ExplicitMark::DotOpen)))
            .on_action(cx.listener(Self::marks::<MarkCircleFilled>(ExplicitMark::CircleFilled)))
            .on_action(cx.listener(Self::marks::<MarkCircleOpen>(ExplicitMark::CircleOpen)))
            .on_action(cx.listener(Self::marks::<MarkDoubleCircleFilled>(ExplicitMark::DoubleCircleFilled)))
            .on_action(cx.listener(Self::marks::<MarkDoubleCircleOpen>(ExplicitMark::DoubleCircleOpen)))
            .on_action(cx.listener(Self::marks::<MarkTriangleFilled>(ExplicitMark::TriangleFilled)))
            .on_action(cx.listener(Self::marks::<MarkTriangleOpen>(ExplicitMark::TriangleOpen)))
            .on_action(cx.listener(Self::quick_fix))
            .on_action(cx.listener(Self::remove_all_period_warnings))
            .on_action(cx.listener(Self::format_indentation))
            .on_action(cx.listener(Self::tidy_manuscript))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::zoom_reset))
            .on_action(cx.listener(Self::toggle_mode))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_move(cx.listener(Self::point_at_passage))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_hover(cx.listener(|v, hovered: &bool, _, cx| {
                if !*hovered {
                    v.point_at(None, cx);
                    v.trace_to(None, cx);
                    v.leave_passages(cx);
                }
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_scroll(cx.listener(Self::on_scroll))
            .on_modifiers_changed(cx.listener(Self::on_modifiers))
            .child(EditorElement { view: cx.entity() })
            .children(self.ruby.clone())
            .children(self.comment.clone());
        div().size_full().relative().child(root).children(self.layers_that_need_the_text_drawn(cx))
    }
}
