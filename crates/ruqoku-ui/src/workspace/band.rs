//! The band round the foot of the book: the whole Manuscript as one strip,
//! with how much of it is written under the spine at one end, and at the
//! other what the writer keeps an eye on.

mod book;
mod excerpt;
mod key;
mod marks;
mod names;
mod paint;
mod readout;
mod slip;
mod strip;
mod trace;

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{AnyElement, App, BoxShadow, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::{ItemId, ItemKind, WritingMode};
use ruqoku_core::settings::BandHeight;
use ruqoku_editor::{DocPos, EditorConfig, NameAt};

use super::Workspace;
use super::spine::ink_edge;
use crate::theme::Chrome;
use crate::widgets;

pub(super) use strip::Band;

/// A window lower than this has a thin band, unless the writer chose another.
const LOW_WINDOW: f32 = 850.0;

/// Where things stand on the band, from its top: where they begin and how
/// tall they are.
#[derive(Clone, Copy, Debug)]
struct Rows {
    height: f32,
    /// The top of the bars, and the tallest of them.
    top: f32,
    tallest: f32,
    /// The frame round what is in view, and the caret.
    frame: (f32, f32),
    chapters: (f32, f32),
    /// The names of the scenes.
    names: (f32, f32),
}

impl Rows {
    fn of(tall: BandHeight) -> Rows {
        match tall {
            BandHeight::Full => Rows {
                height: 116.0,
                top: 42.0,
                tallest: 40.0,
                frame: (35.0, 53.0),
                chapters: (9.0, 98.0),
                names: (90.0, 20.0),
            },
            BandHeight::Low => Rows {
                height: 88.0,
                top: 29.0,
                tallest: 30.0,
                frame: (22.0, 41.0),
                chapters: (4.0, 80.0),
                names: (64.0, 20.0),
            },
            BandHeight::Slim => Rows {
                height: 56.0,
                top: 13.0,
                tallest: 19.0,
                frame: (9.0, 27.0),
                chapters: (12.0, 20.0),
                names: (35.0, 18.0),
            },
        }
    }

    /// Where the notes stand, a little over the bars.
    fn foot(self) -> f32 {
        self.top - 4.0
    }
}

/// How tall the band is: what the writer chose, or what the window has room
/// for.
fn tall(window: &Window, cx: &App) -> BandHeight {
    let low = window.viewport_size().height < px(LOW_WINDOW);
    let chosen = EditorConfig::global(cx).settings().band_height;
    chosen.unwrap_or(if low { BandHeight::Slim } else { BandHeight::Full })
}

/// How much of the window's foot the band takes.
pub(crate) fn height(window: &Window, cx: &App) -> f32 {
    Rows::of(tall(window, cx)).height
}

/// What the band shows of the workspace it stands in.
#[derive(Default)]
struct Seen {
    /// The book is bound on the right.
    right: bool,
    /// How much of its ink the band has while the writer types.
    fade: f32,
    /// Something of the workspace's stands over the band.
    covered: bool,
    /// What the active pane is on.
    here: Option<ItemId>,
    caret: Option<(ItemId, Pos)>,
    panes: Vec<InView>,
    /// The foreshadowing followed. Its two ends are in view then in place of
    /// the panes, and no caret.
    following: Option<String>,
}

/// The text a pane shows of its documents, from a place in the first to one
/// in the last.
struct InView {
    active: bool,
    docs: Vec<ItemId>,
    from: Pos,
    to: Pos,
}

impl InView {
    /// The stretch of the band it is, from the binding. None for what isn't
    /// in the Manuscript, and while nothing is written there.
    fn on(&self, book: &book::Book) -> Option<Range<f32>> {
        if !book.written() {
            return None;
        }
        let last = self.docs.len().saturating_sub(1);
        let spans = self.docs.iter().enumerate().filter_map(|(i, id)| {
            let scene = book.scene_of(id)?;
            let span = book.plan.scenes.get(scene)?;
            let lines = &book.scenes[scene].lines;
            if lines.is_empty() {
                return Some((span.x, span.x + span.width));
            }
            let from = if i == 0 { book.plan.at(scene, lines.at(self.from))? } else { span.x };
            let to = if i == last { book.plan.at(scene, lines.at(self.to))? } else { span.x + span.written };
            Some((from, to))
        });
        spans.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).map(|(from, to)| from..to)
    }
}

impl Workspace {
    pub(super) fn render_band(&self, c: &Chrome, window: &Window, cx: &App) -> AnyElement {
        let shade = gpui_kit::black().opacity(0.13);
        div()
            .debug_selector(|| "band".into())
            .flex_none()
            .w_full()
            .h(px(height(window, cx)))
            .relative()
            .bg(c.obi)
            // The band is wrapped round the page, so it lies on it. On
            // electronic paper a line says so.
            .when(!c.dark && !c.eink, |d| {
                d.shadow(vec![BoxShadow::new(px(0.0), px(-1.0), shade).blur_radius(px(4.0))])
            })
            .child(widgets::panel(&self.band, window))
            .when(c.eink, |d| d.child(ink_edge(c, |line, tall| line.top_0().left_0().right_0().h(px(tall)))))
            .into_any_element()
    }

    fn seen(&mut self, cx: &App) -> Seen {
        let right = self.binding(cx) == WritingMode::Vertical;
        let active = self.active_pane().clone();
        let pane = active.read(cx);
        let caret = pane.caret(cx).map(|(id, at)| (id, Pos::new(at.para, at.off)));
        let on = caret.as_ref().map(|(id, _)| id.clone());
        let here = on.or_else(|| pane.item().cloned()).or_else(|| pane.subject().into_iter().next());
        let in_view = |p: gpui_kit::Entity<crate::pane::Pane>| {
            let editor = p.read(cx).editor()?.read(cx);
            let (from, to) = editor.visible_text()?;
            let docs = (from.src..=to.src).map(|i| editor.source(i).read(cx).item().clone()).collect();
            Some(InView { active: p == active, docs, from: from.pos, to: to.pos })
        };
        let end = |(doc, from, to): (ItemId, Pos, Pos)| InView { active: true, docs: vec![doc], from, to };
        let panes = match self.thread_in_view(cx) {
            Some(ends) => ends.into_iter().map(end).collect(),
            None => self.all_panes(cx).into_iter().filter_map(in_view).collect(),
        };
        let following = self.following(cx);
        let caret = caret.filter(|_| following.is_none());
        Seen { right, fade: self.writing_fade(), covered: self.stats.is_some(), here, caret, panes, following }
    }

    /// A pane shows another part of the text, or its caret moved.
    pub(super) fn band_looked(&mut self, cx: &mut Context<Self>) {
        self.band.update(cx, |_, cx| cx.notify());
    }

    /// The workspace changed, which the band is drawn from. Called whenever
    /// it says so.
    pub(super) fn sync_band(&mut self, cx: &mut Context<Self>) {
        let away = self.focus_mode.is_some();
        self.band.update(cx, |b, cx| {
            if away {
                b.put_away();
            }
            cx.notify();
        });
        // A page opened meanwhile has the names in it marked as well.
        self.mark_traced(cx);
    }

    /// The secondary modifier is held over a name in the text (`Some`), or
    /// let go.
    pub(super) fn trace_held(&mut self, at: Option<&NameAt>, cx: &mut Context<Self>) {
        let shown = self.focus_mode.is_none();
        let page = at.filter(|_| shown).and_then(|at| at.pages().into_iter().next());
        self.band.update(cx, |b, cx| b.hold(page, cx));
        self.mark_traced(cx);
    }

    /// Shows where a page's names are until Escape. Asked for the one shown
    /// already, or for none, it ends that.
    pub(super) fn trace_kept(&mut self, page: Option<ItemId>, cx: &mut Context<Self>) {
        let page = page.filter(|_| self.focus_mode.is_none());
        self.band.update(cx, |b, cx| b.keep(page, cx));
        self.mark_traced(cx);
    }

    /// Ends what [`trace_kept`](Self::trace_kept) began; false when nothing
    /// was shown.
    pub(super) fn end_trace(&mut self, cx: &mut Context<Self>) -> bool {
        let shown = self.band.read(cx).traced(cx).is_some();
        if shown {
            self.trace_kept(None, cx);
        }
        shown
    }

    /// Marks every use of the name that is shown in the text of every pane.
    fn mark_traced(&mut self, cx: &mut Context<Self>) {
        let traced = self.band.read(cx).traced(cx).map(|page| Arc::new(HashSet::from([page])));
        for pane in self.all_panes(cx) {
            let Some(editor) = pane.read(cx).editor().cloned() else { continue };
            editor.update(cx, |e, cx| e.set_traced(traced.clone(), cx));
        }
    }

    /// The pane to show a document in, which it shows once this is done: the
    /// active one if it has it already, or the first that isn't locked.
    fn turn_pane_to(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.inspect_result = None;
        self.leave_thread(window, cx);
        if self.active_pane().read(cx).shows(id) {
            return Some(self.active);
        }
        let kind = self.project.read(cx).project().item(id)?.kind;
        let i = self.unlocked_pane(window, cx)?;
        self.pane_at(i)?.update(cx, |p, cx| match kind {
            _ if p.shows(id) => {}
            ItemKind::Folder => p.open_continuous(vec![id.clone()], window, cx),
            _ => p.open(id, window, cx),
        });
        self.activate_pane(i, window, cx);
        Some(i)
    }

    /// Goes to a document from the band: to `at` in it with the caret, or as
    /// a click on it in the panel would.
    fn go_to_place(
        &mut self,
        id: &ItemId,
        at: Option<Pos>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = at else { return self.open_from_sidebar(id, focus, true, window, cx) };
        let Some(pane) = self.turn_pane_to(id, window, cx).and_then(|i| self.pane_at(i)) else { return };
        pane.update(cx, |p, cx| {
            p.jump_to(id, at, cx);
            if focus {
                p.focus(window, cx);
            }
        });
    }

    /// Brings a place into view without the caret, in the active pane or in
    /// another that has the document; false when none has.
    fn look_at(&mut self, id: &ItemId, at: Pos, cx: &mut Context<Self>) -> bool {
        let mut panes = self.all_panes(cx);
        panes.insert(0, self.active_pane().clone());
        for pane in panes {
            let Some(editor) = pane.read(cx).editor().cloned() else { continue };
            let found = {
                let e = editor.read(cx);
                (0..e.source_count()).find(|&i| e.source(i).read(cx).item() == id).map(|src| {
                    let at = e.source(src).read(cx).doc().clamp(at);
                    DocPos::new(src, at)
                })
            };
            if let Some(at) = found {
                editor.update(cx, |e, cx| e.reveal(at, cx));
                return true;
            }
        }
        false
    }

    /// Goes to the words a note is about, and turns to the note.
    pub(super) fn go_to_note(&mut self, doc: &ItemId, note: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.turn_pane_to(doc, window, cx).and_then(|i| self.pane_at(i)) else { return };
        pane.update(cx, |p, cx| {
            p.go_to_note(doc, note.to_string(), cx);
            p.focus(window, cx);
        });
    }
}
