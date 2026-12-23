//! The view of one piece of foreshadowing: the passage that plants it and a
//! passage that pays it off as two pages side by side, under a bar that goes
//! from one thread of the book to the next. It keeps up with the notes and
//! the texts while it is open.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Render, Role, Stateful, Styled, StyledText,
    Subscription, Task, Window, canvas, div, prelude::*, px,
};

use ruqoku_core::comments::{Comment, Kind};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{BodyFile, ItemId, Project, WritingMode, display_title};
use ruqoku_editor::actions::{InsertTab, NewParagraph};
use ruqoku_editor::keymap::context::COMPARE;
use ruqoku_editor::{EditorEvent, PageBox, Translate, Typeface, Typeset};

use super::ends::{self, End, Hit, Thread};
use super::passage::{Page, Passage, Shown};
use crate::actions::{CloseFind, NextChange, OtherVersion, PreviousChange};
use crate::inspector::quoted;
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton, Named};
use crate::workspace::slips::Ground;

/// The two ends, by their place in [`ThreadView::ends`].
const PLANTED: usize = 0;
const PAYOFF: usize = 1;

/// The line over a page that says which scene it is, and how much lower the
/// small words on it stand than their middle would have them, so that they
/// share a baseline with the title.
const HEADING: f32 = 24.0;
const ON_BASELINE: f32 = 2.0;

/// How the pages are set: as the pane they lie over is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::workspace) struct Look {
    pub mode: WritingMode,
    pub zoom: f32,
}

pub(in crate::workspace) enum ThreadEvent {
    /// Back to where the writer was.
    Close,
    /// To the passage a note is about, with the caret.
    GoTo { doc: ItemId, note: String },
    /// To words found further on, selected.
    Select { doc: ItemId, range: Range<Pos> },
    /// To the text, to choose the passage that pays the thread off.
    Choose,
    /// Another thread is shown, or it changed.
    Turned,
    /// A page shows another part of its text.
    Looked,
}

/// What the places further on were looked for by.
#[derive(PartialEq)]
struct Sought {
    words: String,
    doc: ItemId,
    from: Pos,
    revision: u64,
    edits: u64,
}

/// Where the words of a thread nothing pays off come up again.
#[derive(Default)]
struct Ahead {
    sought: Option<Sought>,
    /// None until they have been looked for.
    hits: Option<Vec<Hit>>,
    _looking: Option<Task<()>>,
}

enum Text {
    Open(Document),
    File(BodyFile),
}

pub(in crate::workspace) struct ThreadView {
    pub(super) project: Entity<ProjectModel>,
    /// The foreshadowing note followed.
    id: String,
    threads: Vec<Thread>,
    at: usize,
    /// The payoff chosen to be shown, by its link.
    chosen: Option<String>,
    pub(super) ends: [Option<Passage>; 2],
    /// The end the keys were in last.
    pub(super) side: usize,
    pub(super) look: Look,
    /// The look the pane gave last. The zoom may have changed here since.
    given: Look,
    pub(super) focus: FocusHandle,
    /// How wide the view was when last drawn, and where each end's page was,
    /// or what stands in its place.
    width: Rc<Cell<Option<Pixels>>>,
    grounds: [Rc<Cell<Bounds<Pixels>>>; 2],
    /// How many passages were shown so far.
    pub(super) opened: u64,
    ahead: Ahead,
    /// Moves on with every change to a text.
    edits: u64,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ThreadEvent> for ThreadView {}

impl Focusable for ThreadView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        let page = self.page(self.side).or_else(|| self.page(PLANTED));
        page.map_or_else(|| self.focus.clone(), |p| p.editor.read(cx).focus_handle(cx))
    }
}

/// Every thread of the book in its order, as the notes stand now.
pub(in crate::workspace) fn threads(project: &Entity<ProjectModel>, cx: &mut App) -> Vec<Thread> {
    project.update(cx, |m, cx| {
        let planted = m.foreshadowing(cx);
        let mut threads = Vec::with_capacity(planted.len());
        for t in planted.iter() {
            let Some(note) = now(m, &t.doc, &t.note, cx) else { continue };
            if !matches!(note.kind, Kind::Foreshadowing { .. }) {
                continue;
            }
            let links = if t.payoffs == 0 { Vec::new() } else { m.payoffs_of(&t.doc, &note.id, cx) };
            let payoffs = links.iter().filter_map(|l| {
                let note = now(m, &l.doc, &l.link, cx)?;
                Some(End { doc: l.doc.clone(), note })
            });
            let payoffs = payoffs.collect();
            threads.push(Thread { planted: End { doc: t.doc.clone(), note }, payoffs });
        }
        threads
    })
}

/// A note as it stands in the document when that is open, where its place
/// moves with the text. None once it was deleted there.
fn now(m: &ProjectModel, doc: &ItemId, note: &Comment, cx: &App) -> Option<Comment> {
    match m.open_doc(doc) {
        Some(open) => open.read(cx).comments().iter().find(|c| c.id == note.id).cloned(),
        None => Some(note.clone()),
    }
}

/// The folder right under the root that a document is in, as its chapter.
fn chapter(p: &Project, id: &ItemId, lang: Lang) -> Option<String> {
    let above: Vec<&ItemId> = p.ancestors(id).collect();
    let chapter = above.len().checked_sub(2).map(|i| above[i])?;
    p.item(chapter).map(|it| display_title(it, lang))
}

impl ThreadView {
    pub(super) fn new(
        project: Entity<ProjectModel>,
        id: String,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe_in(&project, window, |this: &mut Self, _, window, cx| this.refresh(window, cx)),
            cx.subscribe_in(&project, window, |this: &mut Self, _, ev: &ProjectEvent, window, cx| match ev {
                ProjectEvent::TextChanged(_) => {
                    this.edits += 1;
                    this.refresh(window, cx);
                }
                ProjectEvent::CommentsChanged(_) => this.refresh(window, cx),
                _ => {}
            }),
        ];
        let mut view = ThreadView {
            project,
            id,
            threads: Vec::new(),
            at: 0,
            chosen: None,
            ends: [None, None],
            side: PLANTED,
            look,
            given: look,
            focus: cx.focus_handle(),
            width: Rc::default(),
            grounds: Default::default(),
            opened: 0,
            ahead: Ahead::default(),
            edits: 0,
            _subs: subs,
        };
        view.refresh(window, cx);
        view
    }

    /// The foreshadowing note followed.
    pub(in crate::workspace) fn id(&self) -> &str {
        &self.id
    }

    /// Whether the keys are in the view.
    pub(in crate::workspace) fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            || [PLANTED, PAYOFF].into_iter().filter_map(|which| self.page(which)).any(|p| {
                p.editor.read(cx).focus_handle(cx).is_focused(window)
            })
    }

    pub(super) fn page(&self, which: usize) -> Option<&Page> {
        self.ends[which].as_ref()?.page()
    }

    /// The documents of the two pages, and from where to where each is in
    /// view.
    pub(in crate::workspace) fn in_view(&self, cx: &App) -> Vec<(ItemId, Pos, Pos)> {
        let pages = [PLANTED, PAYOFF].into_iter().filter_map(|which| self.page(which));
        let shown = pages.filter_map(|page| {
            let editor = page.editor.read(cx);
            let (from, to) = editor.visible_text()?;
            Some((editor.source(0).read(cx).item().clone(), from.pos, to.pos))
        });
        shown.collect()
    }

    /// The two ends as the slips that lie on them know them, as last painted.
    pub(in crate::workspace) fn grounds(&self, cx: &App) -> Vec<Ground> {
        let ground = |which: usize| {
            let passage = self.ends[which].as_ref();
            let page = self.page(which).and_then(|p| p.editor.read(cx).page_box());
            Ground {
                nth: which,
                bounds: self.grounds[which].get(),
                // Nothing is written here, so no slip makes way for a caret.
                page: page.map(|p| PageBox { caret: None, ..p }),
                active: which == self.side,
                passage: passage.and_then(|p| Some((p.nth, p.seen()?))),
            }
        };
        [PLANTED, PAYOFF].map(ground).into()
    }

    /// Whether an end is still being read, or was never painted.
    pub(in crate::workspace) fn is_opening(&self) -> bool {
        self.ends.iter().flatten().any(|p| matches!(p.shown, Shown::Reading))
            || self.grounds.iter().any(|g| g.get().size.width <= px(0.0))
    }

    /// Whether the end `which` is a page of `item`.
    pub(in crate::workspace) fn shows(&self, which: usize, item: &ItemId) -> bool {
        self.ends[which].as_ref().is_some_and(|p| p.end.doc == *item)
    }

    /// Keeps where the end `which` is, below its heading.
    fn watch(&self, which: usize) -> impl IntoElement + use<> {
        let ground = self.grounds[which].clone();
        canvas(move |bounds, _, _| ground.set(bounds), |_, _, _, _| {}).absolute().inset_0()
    }

    /// How often a text changed since the view was opened.
    pub(super) fn edits(&self) -> u64 {
        self.edits
    }

    /// The look the pane gave last.
    pub(super) fn given(&self) -> Look {
        self.given
    }

    /// Follows the pane under the view when its direction or its zoom changed.
    pub(super) fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        if self.given == look {
            return;
        }
        (self.given, self.look) = (look, look);
        for which in [PLANTED, PAYOFF] {
            let Some(editor) = self.page(which).map(|p| p.editor.clone()) else { continue };
            editor.update(cx, |e, cx| {
                e.set_mode(look.mode, cx);
                if e.zoom() != look.zoom {
                    e.set_zoom(look.zoom, cx);
                }
            });
        }
        cx.notify();
    }

    pub(super) fn page_event(&mut self, which: usize, ev: &EditorEvent, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::Scrolled => cx.emit(ThreadEvent::Looked),
            EditorEvent::ModeChanged(mode) => {
                self.look.mode = *mode;
                if let Some(other) = self.page(1 - which).map(|p| p.editor.clone()) {
                    other.update(cx, |e, cx| e.set_mode(*mode, cx));
                }
                cx.notify();
            }
            EditorEvent::ZoomChanged(zoom) => {
                self.look.zoom = *zoom;
                let other = self.page(1 - which).map(|p| p.editor.clone());
                if let Some(other) = other.filter(|e| e.read(cx).zoom() != *zoom) {
                    other.update(cx, |e, cx| e.set_zoom(*zoom, cx));
                }
            }
            _ => {}
        }
    }

    /// Takes the threads as they are in the book now. The view closes with
    /// the note it follows.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let threads = threads(&self.project, cx);
        let Some(at) = threads.iter().position(|t| t.id() == self.id) else {
            // It may be in a document whose notes are being read.
            if !self.project.read(cx).reading_notes() {
                cx.emit(ThreadEvent::Close);
            }
            return;
        };
        let changed = self.threads != threads;
        (self.threads, self.at) = (threads, at);
        let thread = &self.threads[at];
        let planted = thread.planted.clone();
        let payoff = thread.shown(self.chosen.as_deref()).map(|i| thread.payoffs[i].clone());
        self.show(PLANTED, Some(planted), window, cx);
        self.show(PAYOFF, payoff, window, cx);
        self.look_ahead(cx);
        if changed {
            cx.emit(ThreadEvent::Turned);
        }
        cx.notify();
    }

    /// Follows another thread, each of its ends on a page of its own.
    pub(super) fn follow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.id != id {
            (self.id, self.chosen) = (id, None);
            self.refresh(window, cx);
            cx.emit(ThreadEvent::Turned);
        }
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let to = ends::step(self.at, self.threads.len(), forward);
        if let Some(id) = self.threads.get(to).map(|t| t.id().to_string()) {
            self.follow(id, window, cx);
        }
    }

    /// Shows another of the places that pay the thread off.
    fn choose(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.threads.get(self.at).and_then(|t| t.payoffs.get(i)).map(|p| p.note.id.clone());
        if link.is_some() {
            self.chosen = link;
            self.refresh(window, cx);
        }
    }

    fn other_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let there = self.page(1 - self.side).map(|p| p.editor.read(cx).focus_handle(cx));
        if let Some(there) = there {
            there.focus(window, cx);
        }
    }

    fn go_to(&mut self, which: usize, cx: &mut Context<Self>) {
        if let Some(p) = &self.ends[which] {
            cx.emit(ThreadEvent::GoTo { doc: p.end.doc.clone(), note: p.end.note.id.clone() });
        }
    }

    /// Looks for the words of a thread that nothing pays off in the rest of
    /// the book, in the background.
    fn look_ahead(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.threads.get(self.at) else { return };
        let words = ends::sought(&thread.planted.note.quote).to_string();
        if !thread.payoffs.is_empty() || words.is_empty() {
            self.ahead = Ahead::default();
            return;
        }
        let (doc, from) = (thread.planted.doc.clone(), thread.planted.note.end);
        let m = self.project.read(cx);
        let p = m.project();
        let sought = Sought { words, doc, from, revision: p.revision(), edits: self.edits };
        let before = self.ahead.sought.as_ref();
        if before == Some(&sought) {
            return;
        }
        // The places found stay while the same words are looked for again.
        let same = before.is_some_and(|b| b.words == sought.words && b.doc == sought.doc);
        let mut order = p.subtree(&p.manifest().manuscript);
        order.retain(|id| p.is_document(id));
        match order.iter().position(|id| *id == sought.doc) {
            Some(i) => drop(order.drain(..i)),
            // Nothing in the book comes after a text outside it.
            None => order = vec![sought.doc.clone()],
        }
        let texts = order.into_iter().map(|id| {
            let text = match m.open_doc(&id) {
                Some(open) => Text::Open(open.read(cx).doc().clone()),
                None => Text::File(p.body_file(&id)),
            };
            (id, text)
        });
        let texts: Vec<(ItemId, Text)> = texts.collect();
        let words = sought.words.clone();
        let found = cx.background_spawn(async move {
            let mut hits = Vec::new();
            for (i, (id, text)) in texts.into_iter().enumerate() {
                let text = match text {
                    Text::Open(doc) => Some(doc),
                    Text::File(file) => file.read().map(|b| b.doc).ok(),
                };
                if let Some(doc) = text {
                    ends::look(&id, &doc, &words, if i == 0 { from } else { Pos::default() }, &mut hits);
                }
                if hits.len() >= ends::MOST {
                    break;
                }
            }
            hits
        });
        let looking = cx.spawn(async move |this, cx| {
            let hits = found.await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.ahead.hits = Some(hits);
                cx.notify();
            });
        });
        let hits = self.ahead.hits.take().filter(|_| same);
        self.ahead = Ahead { sought: Some(sought), hits, _looking: Some(looking) };
    }
}

/// The middle of an end that has no page to show.
fn middle(c: &Chrome) -> Div {
    div().flex_1().min_h_0().flex().items_center().justify_center().bg(c.surround)
}

impl ThreadView {
    fn render_bar(&self, thread: &Thread, c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let count = self.threads.len();
        // The arrows point the way the text runs: what comes later is to the
        // left in vertical writing, and to the right in horizontal.
        let (back, on) = match self.look.mode {
            WritingMode::Vertical => (IconName::ChevronRight, IconName::ChevronLeft),
            WritingMode::Horizontal => (IconName::ChevronLeft, IconName::ChevronRight),
        };
        let step = |id: &'static str, icon: IconName, tip: &str, command: &str, forward: bool, cx: &mut Context<Self>| {
            widgets::bar_icon(id)
                .debug_selector(move || id.into())
                .disabled(count < 2)
                .on_click(cx.listener(move |this, _, window, cx| this.step(forward, window, cx)))
                .icon_key_tip(icon, cx.t(tip), command, cx)
        };
        let (i, n) = (i18n::format_int(self.at + 1), i18n::format_int(count));
        let nth = lang.t_args("thread.nth", &[("i", &i), ("n", &n)]);
        let nth = widgets::readout("thread-nth", nth, false)
            .debug_selector(|| "thread-nth".into())
            .min_w(px(44.0))
            .text_center()
            .ui_small()
            .text_color(c.muted);
        let through = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(step("thread-prev", back, "thread.previous", "ruqoku::PreviousChange", false, cx))
            .child(nth)
            .child(step("thread-next", on, "thread.next", "ruqoku::NextChange", true, cx));
        let leave = widgets::tool("thread-back")
            .debug_selector(|| "thread-back".into())
            .flex_none()
            .named(lang.t("thread.back"))
            .child(widgets::key_cap("Esc", c, 20.0).ml_1())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ThreadEvent::Close)));
        div()
            .id("thread-bar")
            .debug_selector(|| "thread-bar".into())
            .role(Role::Group)
            .aria_label(format!("{}　{}", lang.t("comment.kind_foreshadowing"), thread.words()))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(14.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .ui_body()
            .child(Icon::new(AssetIcon::Sprout).with_size(scale::ICON).flex_none().text_color(c.foreshadowing.line))
            .child(div().flex_none().child(lang.t("comment.kind_foreshadowing")))
            .child(div().flex_1().min_w_0().truncate().face(Typeface::Pencil, cx).child(thread.words()))
            .child(through)
            .child(leave)
    }

    /// Which end it is, the scene and its chapter, and the way there.
    fn render_heading(&self, which: usize, end: &End, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let (title, chapter) = {
            let p = self.project.read(cx).project();
            let title = p.item(&end.doc).map(|it| display_title(it, lang)).unwrap_or_default();
            (title, chapter(p, &end.doc, lang))
        };
        let id = if which == PLANTED { "thread-go-planted" } else { "thread-go-payoff" };
        let go = widgets::text_link(id, lang.t("thread.go"), c)
            .debug_selector(move || id.into())
            .text_color(c.fg)
            .on_click(cx.listener(move |this, _, _, cx| this.go_to(which, cx)));
        let small = || div().relative().top(px(ON_BASELINE)).ui_small();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(20.0))
            .pt(px(12.0))
            .line_height(px(HEADING))
            .child(small().flex_none().text_color(c.foreshadowing.text).child(name_of(which, lang)))
            .child(widgets::bold(div().ui_panel().min_w_0().truncate(), cx).child(title))
            .children(chapter.map(|t| small().min_w_0().truncate().text_color(c.muted).child(t)))
            .child(div().flex_1())
            .child(go.relative().top(px(ON_BASELINE)))
    }

    /// The places that pay the thread off, when there are several.
    fn render_payoffs(&self, thread: &Thread, cx: &mut Context<Self>) -> Option<Div> {
        let shown = thread.shown(self.chosen.as_deref()).filter(|_| thread.payoffs.len() > 1)?;
        let lang = cx.lang();
        let options: Vec<(usize, String, bool)> = {
            let p = self.project.read(cx).project();
            let title = |end: &End| p.item(&end.doc).map(|it| display_title(it, lang)).unwrap_or_default();
            let label = |(i, end): (usize, &End)| (i, format!("{}　{}", i18n::format_int(i + 1), title(end)), true);
            thread.payoffs.iter().enumerate().map(label).collect()
        };
        let n = i18n::format_int(options.len());
        let list = widgets::choices("thread-payoffs", options, shown, cx, |this: &mut Self, i, window, cx| {
            this.choose(i, window, cx)
        });
        let list = list.debug_selector(|| "thread-payoffs".into());
        let list = list.aria_label(lang.t_args("thread.payoffs", &[("n", &n)]));
        Some(div().flex_none().flex().px(px(20.0)).pt(px(6.0)).child(list))
    }

    fn render_end(&self, which: usize, thread: &Thread, c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let id = if which == PLANTED { "thread-planted" } else { "thread-payoff" };
        let section = div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Group)
            .aria_label(name_of(which, lang))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(c.bg);
        let ground = self.watch(which);
        let Some(passage) = &self.ends[which] else {
            return section.child(self.render_open(thread, c, cx).relative().child(ground));
        };
        let heading = self.render_heading(which, &passage.end, c, cx);
        let choice = (which == PAYOFF).then(|| self.render_payoffs(thread, cx)).flatten();
        let body = match &passage.shown {
            Shown::Page(page) => div()
                .flex_1()
                .min_h_0()
                // Tab goes on to the next button, as it writes nothing here,
                // and Enter goes to the passage.
                .capture_action(cx.listener(|_, _: &InsertTab, window, cx| {
                    window.focus_next(cx);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(move |this, _: &NewParagraph, _, cx| {
                    this.go_to(which, cx);
                    cx.stop_propagation();
                }))
                .child(page.editor.clone())
                .child(passage.mark(page, c, cx)),
            Shown::Reading => div().flex_1().min_h_0(),
            Shown::Gone => {
                let id = if which == PLANTED { "thread-planted-gone" } else { "thread-payoff-gone" };
                let quote = quoted(&passage.end.note.quote, lang);
                let why = lang.t_args("thread.gone_detail", &[("quote", &quote)]);
                middle(c).child(widgets::standstill(id, lang.t("thread.gone"), why, [], c, cx))
            }
            Shown::Failed(error) => {
                let (id, again) = if which == PLANTED {
                    ("thread-planted-failed", "thread-planted-again")
                } else {
                    ("thread-payoff-failed", "thread-payoff-again")
                };
                let again = widgets::button(again)
                    .named(lang.t("thread.again"))
                    .on_click(cx.listener(move |this, _, window, cx| this.read(which, window, cx)))
                    .into_any_element();
                middle(c).child(widgets::standstill(id, lang.t("thread.failed"), error.clone(), [again], c, cx))
            }
        };
        section.child(heading).children(choice).child(body.relative().child(ground))
    }

    /// The second place of a thread that no link says is paid off: where its
    /// words come up again, and how to say which passage it is.
    fn render_open(&self, thread: &Thread, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let done = thread.planted.note.done() == Some(true);
        let heading = lang.t(if done { "thread.done" } else { "thread.open" });
        let quote = quoted(ends::sought(&thread.planted.note.quote), lang);
        let why = match &self.ahead.hits {
            Some(hits) if hits.is_empty() => Some("thread.no_hits"),
            Some(_) => Some("thread.hits"),
            None => None,
        };
        let why = why.map(|key| lang.t_args(key, &[("quote", &quote)])).unwrap_or_default();
        let hits = self.ahead.hits.iter().flatten().enumerate();
        let rows: Vec<AnyElement> = hits.map(|(i, hit)| self.render_hit(i, hit, c, cx).into_any_element()).collect();
        let choose = widgets::button("thread-choose")
            .debug_selector(|| "thread-choose".into())
            .named(lang.t("thread.choose"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ThreadEvent::Choose)))
            .into_any_element();
        let why = div().flex().flex_col().gap_2().child(why).when(!rows.is_empty(), |d| {
            // The rows' own padding lets their words stand under the line above.
            d.child(div().mx(px(-8.0)).flex().flex_col().children(rows))
        });
        middle(c).child(widgets::standstill("thread-open", heading, why, [choose], c, cx))
    }

    fn render_hit(&self, i: usize, hit: &Hit, c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let item = self.project.read(cx).project().item(&hit.doc);
        let title = item.map(|it| display_title(it, lang)).unwrap_or_default();
        let lead = format!("{title}　{}", hit.before);
        let words = lead.len()..lead.len() + hit.words.len();
        let text = format!("{lead}{}{}", hit.words, hit.after);
        let named = HighlightStyle { color: Some(c.fg), ..Default::default() };
        let found = HighlightStyle {
            background_color: Some(c.found_other.fill),
            color: Some(c.found_other.ink),
            ..Default::default()
        };
        let ground = c.hover;
        let (doc, range) = (hit.doc.clone(), hit.range.clone());
        div()
            .id(("thread-hit", i))
            .debug_selector(move || format!("thread-hit-{i}"))
            .role(Role::Button)
            .aria_label(text.clone())
            .tab_index(0)
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(widgets::CONTROL_RADIUS))
            .cursor_pointer()
            .hover(move |d| d.bg(ground))
            .focus_visible(move |d| d.bg(ground))
            .child(StyledText::new(text).with_highlights([(0..title.len(), named), (words, found)]))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ThreadEvent::Select { doc: doc.clone(), range: range.clone() })
            }))
    }
}

/// What an end is called.
fn name_of(which: usize, lang: Lang) -> String {
    lang.t(if which == PLANTED { "thread.planted" } else { "thread.payoff" })
}

impl Render for ThreadView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let mode = self.look.mode;
        let (width, weak) = (self.width.clone(), cx.weak_entity());
        // Whether there is room for the pages beside each other is known only
        // once the view is laid out.
        let probe = canvas(
            move |bounds, window, _| {
                let stacked = |w: Option<Pixels>| ends::stacked(w.map(|w| w.as_f32()), mode);
                let was = stacked(width.replace(Some(bounds.size.width)));
                if was != stacked(width.get()) {
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let Some(thread) = self.threads.get(self.at).cloned() else { return div().size_full().bg(c.bg) };
        let stacked = ends::stacked(self.width.get().map(|w| w.as_f32()), mode);
        // The planting is where reading begins: at the right in vertical
        // writing, at the left or over the other in horizontal.
        let pair = div()
            .flex_1()
            .min_h_0()
            .flex()
            .map(|d| match (stacked, mode) {
                (true, _) => d.flex_col(),
                (false, WritingMode::Vertical) => d.flex_row_reverse(),
                (false, WritingMode::Horizontal) => d,
            })
            .gap_px()
            .bg(c.border)
            .child(self.render_end(PLANTED, &thread, &c, cx))
            .child(self.render_end(PAYOFF, &thread, &c, cx));
        div()
            .debug_selector(|| "thread".into())
            .key_context(COMPARE)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NextChange, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChange, window, cx| this.step(false, window, cx)))
            .on_action(cx.listener(|this, _: &OtherVersion, window, cx| this.other_end(window, cx)))
            .on_action(cx.listener(|_, _: &CloseFind, _, cx| cx.emit(ThreadEvent::Close)))
            .on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    cx.emit(ThreadEvent::Close);
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c.bg)
            .child(probe)
            .child(self.render_bar(&thread, &c, cx))
            .child(pair)
    }
}
