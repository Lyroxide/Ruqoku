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

const LOW_WINDOW: f32 = 850.0;

#[derive(Clone, Copy, Debug)]
struct Rows {
    height: f32,
    top: f32,
    tallest: f32,
    frame: Row,
    chapters: Row,
    names: Row,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    top: f32,
    height: f32,
}

impl Rows {
    fn of(tall: BandHeight) -> Rows {
        match tall {
            BandHeight::Full => Rows {
                height: 116.0,
                top: 42.0,
                tallest: 40.0,
                frame: Row { top: 35.0, height: 53.0 },
                chapters: Row { top: 9.0, height: 98.0 },
                names: Row { top: 90.0, height: 20.0 },
            },
            BandHeight::Low => Rows {
                height: 88.0,
                top: 29.0,
                tallest: 30.0,
                frame: Row { top: 22.0, height: 41.0 },
                chapters: Row { top: 4.0, height: 80.0 },
                names: Row { top: 64.0, height: 20.0 },
            },
            BandHeight::Slim => Rows {
                height: 56.0,
                top: 13.0,
                tallest: 19.0,
                frame: Row { top: 9.0, height: 27.0 },
                chapters: Row { top: 12.0, height: 20.0 },
                names: Row { top: 35.0, height: 18.0 },
            },
        }
    }

    fn notes_baseline(self) -> f32 {
        self.top - 4.0
    }
}

fn tall(window: &Window, cx: &App) -> BandHeight {
    let low = window.viewport_size().height < px(LOW_WINDOW);
    let chosen = EditorConfig::global(cx).settings().band_height;
    chosen.unwrap_or(if low { BandHeight::Slim } else { BandHeight::Full })
}

pub(super) fn full_height() -> f32 {
    Rows::of(BandHeight::Full).height
}

pub(crate) fn height(window: &Window, cx: &App) -> f32 {
    Rows::of(tall(window, cx)).height
}

#[derive(Default)]
struct Seen {
    bound_right: bool,
    fade: f32,
    covered: bool,
    here: Option<ItemId>,
    caret: Option<(ItemId, Pos)>,
    panes: Vec<InView>,
    following: Option<String>,
}

struct InView {
    active: bool,
    docs: Vec<ItemId>,
    from: Pos,
    to: Pos,
}

impl InView {
    fn on(&self, book: &book::Book) -> Vec<Range<f32>> {
        if !book.written() {
            return Vec::new();
        }
        let last = self.docs.len().saturating_sub(1);
        book.plan.stretches(self.docs.iter().enumerate().filter_map(|(i, id)| {
            let scene = book.scene_of(id)?;
            let lines = &book.scenes[scene].lines;
            let from = if i == 0 { lines.at(self.from) } else { 0.0 };
            let to = if i == last { lines.at(self.to) } else { lines.len() as f32 };
            Some((scene, from..to))
        }))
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
            .when(!c.dark && !c.eink, |d| {
                d.shadow(vec![BoxShadow::new(px(0.0), px(-1.0), shade).blur_radius(px(4.0))])
            })
            .child(widgets::panel(&self.band, window))
            .when(c.eink, |d| d.child(ink_edge(c, |line, tall| line.top_0().left_0().right_0().h(px(tall)))))
            .into_any_element()
    }

    fn seen(&mut self, cx: &App) -> Seen {
        let bound_right = self.binding(cx) == WritingMode::Vertical;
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
        let (fade, covered) = (self.writing_fade(), self.stats.is_some());
        Seen { bound_right, fade, covered, here, caret, panes, following }
    }

    pub(super) fn band_looked(&mut self, cx: &mut Context<Self>) {
        self.band.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn sync_band(&mut self, cx: &mut Context<Self>) {
        let away = self.focus_mode.is_some();
        self.band.update(cx, |b, cx| {
            if away {
                b.put_away();
            }
            cx.notify();
        });
        self.mark_traced(cx);
    }

    pub(super) fn trace_held(&mut self, at: Option<&NameAt>, cx: &mut Context<Self>) {
        let shown = self.focus_mode.is_none();
        let page = at.filter(|_| shown).and_then(|at| at.pages().into_iter().next());
        self.band.update(cx, |b, cx| b.hold(page, cx));
        self.mark_traced(cx);
    }

    pub(super) fn toggle_kept_trace(&mut self, page: Option<ItemId>, cx: &mut Context<Self>) {
        let page = page.filter(|_| self.focus_mode.is_none());
        self.band.update(cx, |b, cx| b.toggle_kept(page, cx));
        self.mark_traced(cx);
    }

    pub(super) fn end_trace(&mut self, cx: &mut Context<Self>) -> bool {
        let shown = self.band.read(cx).traced(cx).is_some();
        if shown {
            self.toggle_kept_trace(None, cx);
        }
        shown
    }

    fn mark_traced(&mut self, cx: &mut Context<Self>) {
        let traced = self.band.read(cx).traced(cx).map(|page| Arc::new(HashSet::from([page])));
        for pane in self.all_panes(cx) {
            let Some(editor) = pane.read(cx).editor().cloned() else { continue };
            editor.update(cx, |e, cx| e.set_traced(traced.clone(), cx));
        }
    }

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

    pub(super) fn go_to_note(&mut self, doc: &ItemId, note: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.turn_pane_to(doc, window, cx).and_then(|i| self.pane_at(i)) else { return };
        pane.update(cx, |p, cx| {
            p.go_to_note(doc, note.to_string(), cx);
            p.focus(window, cx);
        });
    }
}
