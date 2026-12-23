//! Memos that are out of the details: slips of paper on the page, and ends
//! that show above the edge of the band. A slip lies on whole lines, makes way
//! for the others, and turns to glass while the caret is under it.

mod columns;
mod draw;
mod ends;
mod place;
mod zoom;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Bounds, Context, CursorStyle, DragMoveEvent, Entity, EntityId, FocusHandle, Focusable, MouseMoveEvent, Pixels,
    Point, ScrollHandle, Subscription, Task, Window, canvas, point, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::memos::{self, Deletions, MemoRef, OutMemo, OwnSize, Spot};
use ruqoku_core::project::{ItemId, TextKind, WritingMode};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::{PageBox, Translate};

use self::place::{Desk, Laid, PICTURE, PICTURE_GAP, Page, Rect, SOURCE, STRIP, Want};
use self::zoom::Zoom;
use super::Workspace;
use super::deferred::Deferred;
use crate::inspector::{CarriedMemo, MemoAct, Written};
use crate::notices::{NoticeAction, NoticeKind};

/// From one line to the next where the page has none of its own.
const PITCH: f32 = 44.0;
/// How long the page must have been still before the slips go onto its lines
/// again after it was scrolled.
const STILL: Duration = Duration::from_millis(160);
/// How long the pointer rests on a slip of glass before it clears.
const REST: Duration = Duration::from_millis(180);

/// The far corner of a slip, by which it is pulled to a size.
pub(super) struct PulledMemo(MemoRef);

/// What a memo is being held over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    Page,
    Band,
    /// The details, where its card is.
    Home,
}

struct Held {
    memo: MemoRef,
    pointer: Point<Pixels>,
    /// Where on the slip it was taken hold of, if it was one already.
    grab: Option<Point<Pixels>>,
    over: Over,
}

struct Pulled {
    memo: MemoRef,
    from: Point<Pixels>,
    rect: Rect,
    was: Option<OwnSize>,
}

/// What a memo that is out keeps from one frame to the next.
struct Hands {
    /// All of its slip, the writing and the buttons too.
    whole: FocusHandle,
    /// The strip a slip is moved by, or the end that shows above the band.
    strip: FocusHandle,
    /// How far writing in columns has been scrolled, and where the caret was
    /// at the time.
    scrolled: f32,
    caret: Option<usize>,
    /// Writing in lines scrolls by itself.
    scroll: ScrollHandle,
    picking: Rc<Cell<Option<usize>>>,
}

/// A page the slips can lie on, as last painted: a pane's, or an end of the
/// thread that is shown in place of the panes.
pub(super) struct Ground {
    /// Which pane or which end it is.
    pub nth: usize,
    pub bounds: Bounds<Pixels>,
    /// None until its text has been painted, and where there is none.
    pub page: Option<PageBox>,
    /// It is the one the keys go to.
    pub active: bool,
    /// The words it was opened to show, with a number of their own.
    pub passage: Option<(u64, Bounds<Pixels>)>,
}

/// Everything the places of the slips depend on, whatever order they lie in.
#[derive(PartialEq)]
struct Room {
    desk: Desk,
    slips: HashMap<MemoRef, ((f32, f32), Spot)>,
}

#[derive(Default)]
pub(super) struct Slips {
    /// Where the panes are in the window.
    area: Rc<Cell<Bounds<Pixels>>>,
    /// The page the slips were laid on last.
    desk: Desk,
    /// Where its lines were seen last while they moved, the wait until they
    /// rest, and that they now do.
    lines: Vec<f32>,
    resting: Option<Task<()>>,
    rested: bool,
    waited: bool,
    room: Option<Room>,
    laid: HashMap<MemoRef, Rect>,
    hands: HashMap<EntityId, Hands>,
    sets: columns::Sets,
    /// Where on a slip the button of the mouse went down.
    grab: Option<(MemoRef, Point<Pixels>)>,
    held: Option<Held>,
    pulled: Option<Pulled>,
    /// The caret has moved since a slip was last touched, so that those it
    /// comes under turn to glass.
    glass: bool,
    under: Vec<MemoRef>,
    caret: Option<(ItemId, usize, usize)>,
    rest: Option<Task<()>>,
    /// The slip that was asked for, which jumps once to show itself.
    called: Option<(MemoRef, Instant)>,
    /// The tucked memo that is being read.
    peek: Option<MemoRef>,
    zoom: Option<(Entity<Zoom>, Subscription)>,
    deleted: Deletions,
    /// Deleted memos that wait for the others of their item to be read, to go
    /// back among them.
    pub(super) restoring: Deferred,
}

/// How far the writing on a memo and its pictures reach across the lines,
/// when each line may be so long.
fn reach(sets: &columns::Sets, written: &Written, mode: WritingMode, length: f32, cx: &App) -> f32 {
    let pictures: f32 = written
        .pictures
        .iter()
        .map(|p| PICTURE_GAP + if mode == WritingMode::Vertical { PICTURE } else { length * p.tall })
        .sum();
    SOURCE + sets.of(&written.input, mode, length, cx).width() + pictures
}

impl Workspace {
    /// Puts a memo on the page, or calls it to the front when it is there.
    /// The scene and the caret stay as they are.
    pub fn show_memo(&mut self, item: ItemId, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.do_memo(&MemoRef::new(item, index), MemoAct::Out, window, cx);
    }

    /// Shows the memo a search found with the words selected: a `range` of a
    /// `line` of the item's notes. It is shown on its card when that is in
    /// sight in the details, and on the page otherwise.
    pub fn show_memo_match(
        &mut self,
        item: &ItemId,
        line: usize,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = self.focus.clone();
        let cards = self.state.inspector_visible && self.inspector.read(cx).tab() == InspectorTab::Details;
        self.inspector.update(cx, |i, cx| i.show_match(item, line, range, cards, focus, window, cx));
    }

    /// The memos that are out, and whether each is tucked into the band.
    pub fn memos_out(&self) -> &[OutMemo] {
        &self.state.memos
    }

    pub(super) fn do_memo(&mut self, at: &MemoRef, act: MemoAct, window: &mut Window, cx: &mut Context<Self>) {
        let inspector = self.inspector.read(cx);
        let known = !inspector.has_memos_of(&at.item) || inspector.written(at).is_some();
        if self.project.read(cx).project().item(&at.item).is_none() || !known {
            return;
        }
        self.slips.peek = None;
        let inside = self.slips_focused(window, cx);
        let leaves = !matches!(act, MemoAct::Out);
        match act {
            MemoAct::AddImage => return self.inspector.update(cx, |i, cx| i.choose_images(at, cx)),
            MemoAct::Detach(n) => return self.inspector.update(cx, |i, cx| i.detach_image(at, n, cx)),
            MemoAct::Enlarge(n) => return self.enlarge(at, n, window, cx),
            MemoAct::Out => {
                self.leave_for_chrome(window, cx);
                let mut entry = self.lift_out(at);
                if entry.tucked || !self.slips.laid.contains_key(at) {
                    (entry.tucked, entry.waiting) = (false, false);
                    self.slips.room = None;
                }
                self.state.memos.push(entry);
                self.slips.glass = false;
                self.slips.called = Some((at.clone(), cx.background_executor().now()));
            }
            MemoAct::Home => self.state.memos.retain(|o| o.memo != *at),
            MemoAct::Tuck => self.tuck(at),
            MemoAct::TuckAll => {
                for o in &mut self.state.memos {
                    (o.tucked, o.waiting) = (true, false);
                }
            }
            MemoAct::Delete => self.delete_memo(at, window, cx),
        }
        self.memos_moved(window, cx);
        if inside && leaves {
            self.restore_focus(window, cx);
        }
        self.keep_focus(window, cx);
    }

    /// Takes a memo's entry off the list, or makes it one.
    fn lift_out(&mut self, at: &MemoRef) -> OutMemo {
        match self.state.memos.iter().position(|o| o.memo == *at) {
            Some(i) => self.state.memos.remove(i),
            None => OutMemo::new(at.clone()),
        }
    }

    /// Into the band. A slip keeps its place on the page for when it comes
    /// out again.
    fn tuck(&mut self, at: &MemoRef) {
        match self.state.memos.iter_mut().find(|o| o.memo == *at) {
            Some(o) => (o.tucked, o.waiting) = (true, false),
            None => {
                let mut entry = OutMemo::new(at.clone());
                entry.tucked = true;
                self.state.memos.push(entry);
            }
        }
    }

    fn delete_memo(&mut self, at: &MemoRef, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.inspector.update(cx, |i, cx| i.remove_memo(at, window, cx)) else { return };
        let entry = memos::forget(&mut self.state.memos, at);
        self.slips.room = None;
        let key = self.slips.deleted.add(at.clone(), text, entry);
        let action = Some(NoticeAction::UndoMemo(key));
        self.notices.update(cx, |n, cx| {
            n.post_with(cx.t("memo.deleted"), Vec::new(), NoticeKind::Done, false, action, cx);
        });
    }

    /// Brings back the memo a notice said was deleted, once the others of its
    /// item are read. Until it is among them it can still be asked for.
    pub(super) fn undo_memo(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(gone) = self.slips.deleted.want(key) else { return };
        let (at, text) = (gone.memo.clone(), gone.text.clone());
        if self.project.read(cx).project().item(&at.item).is_none() {
            return;
        }
        if let Some(read) = self.inspector.update(cx, |i, cx| i.read_memos(&at.item, window, cx)) {
            let work = cx.spawn_in(window, async move |ws, cx| {
                let read = read.await;
                let _ = ws.update_in(cx, |ws, window, cx| match read {
                    true => ws.undo_memo(key, window, cx),
                    false => ws.offer_undo(key, cx),
                });
            });
            let notes = self.project.read(cx).project().content_path(&at.item, TextKind::Notes);
            self.queue(cx).expect_write();
            self.slips.restoring.add(notes, work, cx);
            return;
        }
        let Some(index) = self.inspector.update(cx, |i, cx| i.insert_memo(&at, &text, window, cx)) else { return };
        let Some(back) = self.slips.deleted.restored(key, index) else { return };
        memos::remember(&mut self.state.memos, &back.memo, back.entry);
        self.slips.room = None;
        self.memos_moved(window, cx);
    }

    /// Says that a deleted memo could not go back, and lets the writer try
    /// again.
    fn offer_undo(&mut self, key: u64, cx: &mut Context<Self>) {
        let Some(gone) = self.slips.deleted.get(key) else { return };
        if self.project.read(cx).project().item(&gone.memo.item).is_none() {
            return;
        }
        let (text, action) = (cx.t("memo.not_restored"), Some(NoticeAction::UndoMemo(key)));
        self.notices.update(cx, |n, cx| {
            // Closing tries again while this still stands.
            if !n.list().iter().any(|n| n.text == text && n.action == action) {
                n.post_with(text, Vec::new(), NoticeKind::Error, true, action, cx);
            }
        });
    }

    /// The deleted memos that were asked back and could not go, each with the
    /// file of the notes it goes among.
    pub(super) fn not_restored(&self, cx: &App) -> Vec<(u64, PathBuf)> {
        let p = self.project.read(cx).project();
        let gone = self.slips.deleted.wanted().filter(|d| !d.text.is_empty() && p.item(&d.memo.item).is_some());
        gone.map(|d| (d.key, p.content_path(&d.memo.item, TextKind::Notes)))
            .filter(|(_, notes)| !self.slips.restoring.under_way().any(|reads| reads == notes))
            .collect()
    }

    fn enlarge(&mut self, at: &MemoRef, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.inspector.read(cx).memo_image(at, n) else { return };
        let source = self.project.read(cx).project().memo_image(&name);
        let zoom = cx.new(|cx| Zoom::new(source, cx));
        let closed = cx.subscribe_in(&zoom, window, |ws: &mut Self, _, _: &zoom::Closed, window, cx| {
            ws.slips.zoom = None;
            ws.restore_focus(window, cx);
            cx.notify();
        });
        zoom.read(cx).focus_handle(cx).focus(window, cx);
        self.slips.zoom = Some((zoom, closed));
        cx.notify();
    }

    /// Gives the keys to the picture that lies over the page. False when
    /// there is none.
    pub(super) fn focus_zoom(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((zoom, _)) = &self.slips.zoom else { return false };
        zoom.read(cx).focus_handle(cx).focus(window, cx);
        true
    }

    /// Takes the picture away once the keys went to the text under it, which
    /// would be written on unseen.
    pub(super) fn check_zoom(&mut self, window: &Window, cx: &App) {
        if self.slips.zoom.is_none() {
            return;
        }
        let in_text = self.panes().iter().any(|p| p.read(cx).pane_focused(window, cx))
            || self.thread_view().is_some_and(|view| view.read(cx).has_keys(window, cx));
        if in_text {
            self.slips.zoom = None;
        }
    }

    /// Tells the details which memos are out. One being carried is, too.
    pub(super) fn tell_memos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.slips.held.as_ref().map(|h| h.memo.clone());
        let rest = self.state.memos.iter().filter(|o| Some(&o.memo) != held.as_ref());
        let mut out: Vec<(MemoRef, bool)> = rest.map(|o| (o.memo.clone(), o.tucked)).collect();
        out.extend(held.map(|memo| (memo, false)));
        self.inspector.update(cx, |i, cx| i.set_memos_out(out, window, cx));
        cx.notify();
    }

    fn memos_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tell_memos(window, cx);
        self.schedule_window_save(cx);
    }

    /// What is written on a memo that is out has changed, or was read. One
    /// that has gone from its notes meanwhile goes from the page as well.
    pub(super) fn memos_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inspector = self.inspector.read(cx);
        let before = self.state.memos.len();
        self.state
            .memos
            .retain(|o| !inspector.has_memos_of(&o.memo.item) || inspector.written(&o.memo).is_some());
        if self.state.memos.len() != before {
            self.memos_moved(window, cx);
        }
        let live: HashSet<EntityId> = self
            .state
            .memos
            .iter()
            .filter_map(|o| Some(self.inspector.read(cx).written(&o.memo)?.input.entity_id()))
            .collect();
        self.slips.hands.retain(|key, _| live.contains(key));
        self.slips.sets.retain(&live);
        cx.notify();
    }

    fn hands(&mut self, key: EntityId, cx: &App) -> &mut Hands {
        self.slips.hands.entry(key).or_insert_with(|| Hands {
            whole: cx.focus_handle(),
            strip: cx.focus_handle().tab_stop(true),
            scrolled: 0.0,
            caret: None,
            scroll: ScrollHandle::new(),
            picking: Rc::default(),
        })
    }

    fn slips_focused(&self, window: &Window, cx: &App) -> bool {
        self.slips.hands.values().any(|h| h.whole.contains_focused(window, cx) || h.strip.is_focused(window))
    }

    /// Gives the keys back to the text when what had them is no longer drawn,
    /// or no shortcut would work.
    fn keep_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ws = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = ws.update(cx, |ws, cx| {
                    if !ws.focus.contains_focused(window, cx) {
                        ws.restore_focus(window, cx);
                    }
                });
            });
        });
    }

    fn to_front(&mut self, at: &MemoRef, cx: &mut Context<Self>) {
        let Some(i) = self.state.memos.iter().position(|o| o.memo == *at) else { return };
        if i + 1 < self.state.memos.len() {
            let entry = self.state.memos.remove(i);
            self.state.memos.push(entry);
            self.schedule_window_save(cx);
        }
    }

    /// A memo that can be shown, with what is written on it. None while its
    /// notes are being read, and once its item was put in the trash, unless
    /// the writer looks at the item there.
    fn on_page(&self, at: &MemoRef, cx: &App) -> Option<Written> {
        let (project, inspector) = (self.project.read(cx).project(), self.inspector.read(cx));
        if project.item(&at.item).is_none() || project.in_trash(&at.item) && !inspector.items().contains(&at.item) {
            return None;
        }
        inspector.written(at)
    }

    /// The panes that show text, or the ends of a thread while one is
    /// followed. The panes aren't drawn then.
    fn pages(&self, cx: &App) -> Vec<Ground> {
        let mut pages = match self.thread_view() {
            Some(view) => view.read(cx).grounds(cx),
            None => {
                let panes = self.layout.panes().into_iter().enumerate();
                panes
                    .filter_map(|(nth, slot)| {
                        let pane = slot.pane.read(cx);
                        let page = pane.editor()?.read(cx).page_box();
                        Some(Ground { nth, bounds: pane.bounds(), page, active: nth == self.active, passage: None })
                    })
                    .collect::<Vec<_>>()
            }
        };
        pages.retain(|g| g.bounds.size.width > px(0.0));
        pages
    }

    /// The pages as the slips over them know them, as last painted.
    fn desk(&self, mode: WritingMode, cx: &App) -> Desk {
        let area = self.slips.area.get();
        let vertical = mode == WritingMode::Vertical;
        let rect = |b: Bounds<Pixels>| {
            let x = if vertical { area.right() - b.right() } else { b.left() - area.left() };
            let y = b.top() - area.top();
            Rect::new(x.as_f32(), y.as_f32(), b.size.width.as_f32(), b.size.height.as_f32())
        };
        let pages = self.pages(cx).into_iter().map(|ground| {
            let pane = rect(ground.bounds);
            let passage = ground.passage.map(|(id, at)| (id, rect(at)));
            let Some(b) = ground.page.filter(|b| b.mode == mode && b.pitch >= 1.0) else {
                let first = if vertical { pane.x } else { pane.y };
                return Page { pitch: PITCH, first: first.rem_euclid(PITCH), text: pane, pane, caret: None, passage };
            };
            let edge = if vertical { area.right().as_f32() - b.first_line } else { b.first_line - area.top().as_f32() };
            // Whole lines away it is the same ruling, and an eighth of a
            // pixel is no movement.
            let first = (edge.rem_euclid(b.pitch) * 8.0).round() / 8.0;
            let first = if first >= b.pitch { 0.0 } else { first };
            let caret = b.caret.filter(|_| ground.active).map(rect);
            Page { pitch: b.pitch, first, text: rect(b.text), pane, caret, passage }
        });
        Desk { vertical, w: area.size.width.as_f32(), h: area.size.height.as_f32(), pages: pages.collect() }
    }

    /// The page among those of [`Self::desk`] that a new slip belongs to.
    fn page_of(&self, item: &ItemId, cx: &App) -> usize {
        let (panes, pages) = (self.layout.panes(), self.pages(cx));
        let shows = |g: &Ground| match self.thread_view() {
            Some(view) => view.read(cx).shows(g.nth, item),
            None => panes[g.nth].pane.read(cx).shows(item),
        };
        pages.iter().position(shows).or_else(|| pages.iter().position(|g| g.active)).unwrap_or(0)
    }

    fn waits_for_page(&self, cx: &App) -> bool {
        let opening = match self.thread_view() {
            Some(view) => view.read(cx).is_opening(),
            None => self.active_pane().read(cx).is_loading(),
        };
        self.slips.area.get().size.width <= px(0.0) || opening
    }

    /// Finds the slips their places. They are only worked out again when the
    /// page, a slip's size or a chosen place changed, so that one that made
    /// way for another doesn't jump about with the caret.
    fn lay_slips(&mut self, mode: WritingMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits_for_page(cx) {
            return;
        }
        // Text that was just opened has its page after this frame. Until then
        // the slips stay as they are.
        let unpainted = self.pages(cx).iter().any(|g| g.page.is_none());
        if unpainted && !self.slips.waited {
            self.slips.waited = true;
            let view = cx.entity_id();
            return window.on_next_frame(move |_, cx| cx.notify(view));
        }
        self.slips.waited = unpainted;
        let mut desk = self.desk(mode, cx);
        let alike = desk.alike(&self.slips.desk);
        if alike {
            // A slip that is off a passage stays where it is when the reader
            // scrolls on from there.
            for (now, was) in desk.pages.iter_mut().zip(&self.slips.desk.pages) {
                now.passage = was.passage;
            }
        }
        if !alike || std::mem::take(&mut self.slips.rested) {
            self.slips.lines = desk.lines();
        } else {
            for (now, was) in desk.pages.iter_mut().zip(&self.slips.desk.pages) {
                now.first = was.first;
            }
        }
        self.slips.desk = desk.clone();
        if self.slips.held.is_none() {
            self.find_room(&desk, mode, window, cx);
        }
        let under = self.slips.laid.iter().filter(|(_, r)| desk.caret_under(r)).map(|(m, _)| m.clone());
        self.slips.under = if self.slips.glass { under.collect() } else { Vec::new() };
    }

    fn find_room(&mut self, desk: &Desk, mode: WritingMode, window: &mut Window, cx: &mut Context<Self>) {
        let mut wants = Vec::new();
        for i in 0..self.state.memos.len() {
            let entry = &self.state.memos[i];
            if entry.tucked && !entry.waiting {
                continue;
            }
            let Some(written) = self.on_page(&entry.memo, cx) else { continue };
            let mut spot = *entry.spot(mode);
            let size = desk.size(&mut spot, |length| reach(&self.slips.sets, &written, mode, length, cx));
            let page = self.page_of(&entry.memo.item, cx);
            let caret = desk.pages.get(page).and_then(|p| p.caret);
            let near = caret.map_or(0.0, |c| if desk.vertical { c.x } else { c.y });
            self.state.memos[i].spot_mut(mode).height = spot.height;
            wants.push((i, Want { size, at: spot.at, foot: spot.foot, page, near }));
        }
        if let Some(pulled) = &self.slips.pulled {
            // Its near corner stays put, and the others wait until it is let go.
            let size = wants.iter().find(|(i, _)| self.state.memos[*i].memo == pulled.memo).map(|(_, w)| w.size);
            if let (Some((w, h)), Some(rect)) = (size, self.slips.laid.get_mut(&pulled.memo)) {
                (rect.w, rect.h) = (w, h);
            }
            return;
        }
        let room = |memos: &[OutMemo]| {
            let slips = wants.iter().map(|(i, w)| (memos[*i].memo.clone(), (w.size, *memos[*i].spot(mode))));
            Room { desk: desk.without_carets(), slips: slips.collect() }
        };
        if self.slips.room.as_ref() == Some(&room(&self.state.memos)) {
            return;
        }
        let laid = desk.make_room(&wants.iter().map(|(_, w)| *w).collect::<Vec<_>>());
        self.slips.laid.clear();
        let (mut sent, mut moved) = (0, false);
        for ((i, want), laid) in wants.iter().zip(laid) {
            let entry = &mut self.state.memos[*i];
            let (x, y) = match laid {
                Laid::Chosen(x, y) | Laid::Aside(x, y) => (x, y),
                Laid::New(x, y) => {
                    let spot = entry.spot_mut(mode);
                    (spot.at, spot.foot) = (Some((x, y)), desk.on_foot(want.size, (x, y)));
                    moved = true;
                    (x, y)
                }
                Laid::NoRoom => {
                    sent += usize::from(!entry.tucked);
                    (entry.tucked, entry.waiting) = (true, true);
                    continue;
                }
            };
            moved |= std::mem::take(&mut entry.tucked);
            entry.waiting = false;
            self.slips.laid.insert(entry.memo.clone(), Rect::new(x, y, want.size.0, want.size.1));
        }
        self.slips.room = Some(room(&self.state.memos));
        if sent > 0 || moved {
            cx.defer_in(window, move |ws, window, cx| {
                ws.memos_moved(window, cx);
                if sent > 0 {
                    let text = cx.t_args("memo.no_room", &[("n", &i18n::format_int(sent))]);
                    ws.notices.update(cx, |n, cx| n.text(text, cx));
                }
            });
        }
    }

    /// Whether the page as it was just painted is no longer the one the slips
    /// were laid on.
    fn page_moved(&self, mode: WritingMode, cx: &App) -> bool {
        if self.state.memos.is_empty() || self.waits_for_page(cx) {
            return false;
        }
        let now = self.desk(mode, cx);
        now.lines() != self.slips.lines || self.slips_turn(&now)
    }

    /// Whether other slips than those that did have the caret under them, or
    /// the page has a new shape.
    fn slips_turn(&self, now: &Desk) -> bool {
        let s = &self.slips;
        !now.alike(&s.desk) || s.glass && s.laid.iter().any(|(m, r)| now.caret_under(r) != s.under.contains(m))
    }

    fn follow_page(&mut self, mode: WritingMode, cx: &mut Context<Self>) {
        let now = self.desk(mode, cx);
        if self.slips_turn(&now) {
            cx.notify();
        }
        let lines = now.lines();
        if lines != self.slips.lines {
            self.slips.lines = lines;
            self.slips.resting = Some(cx.spawn(async move |ws, cx| {
                cx.background_executor().timer(STILL).await;
                let _ = ws.update(cx, |ws, cx| {
                    ws.slips.rested = true;
                    cx.notify();
                });
            }));
        }
    }

    /// Lies over the panes to see where they are and what became of the page
    /// under the slips. It is painted after them.
    fn watch_page(&self, mode: WritingMode, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (area, view, ws) = (self.slips.area.clone(), cx.entity_id(), cx.weak_entity());
        let glass = !self.slips.under.is_empty();
        canvas(
            move |b, window, _| {
                if area.replace(b) != b {
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            },
            move |_, _, window, cx| {
                let Some(entity) = ws.upgrade() else { return };
                if entity.read(cx).page_moved(mode, cx) {
                    // The frame may never come, and a workspace held until
                    // then would keep its closed project locked.
                    let ws = ws.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = ws.update(cx, |ws, cx| ws.follow_page(mode, cx));
                    });
                }
                if glass {
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            let _ = ws.update(cx, |ws, cx| ws.over_glass(ev.position, cx));
                        }
                    });
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// The caret of the active pane moved, or its text did.
    pub(super) fn slips_looked(&mut self, cx: &mut Context<Self>) {
        let caret = self.active_pane().read(cx).caret(cx).map(|(id, c)| (id, c.para, c.off));
        if caret != self.slips.caret {
            self.slips.caret = caret;
            self.slips.rest = None;
            if !self.slips.laid.is_empty() {
                self.slips.glass = true;
                cx.notify();
            }
        }
    }

    /// A slip of glass clears once the pointer has come to rest on it.
    /// Brushing the mouse across it does nothing.
    fn over_glass(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let area = self.slips.area.get();
        let x = if self.slips.desk.vertical { area.right() - at.x } else { at.x - area.left() };
        let (x, y) = (x.as_f32(), (at.y - area.top()).as_f32());
        if !self.slips.under.iter().filter_map(|m| self.slips.laid.get(m)).any(|r| r.holds(x, y)) {
            self.slips.rest = None;
        } else if self.slips.rest.is_none() {
            self.slips.rest = Some(cx.spawn(async move |ws, cx| {
                cx.background_executor().timer(REST).await;
                let _ = ws.update(cx, |ws, cx| {
                    ws.slips.glass = false;
                    ws.slips.rest = None;
                    cx.notify();
                });
            }));
        }
    }

    /// The top left corner of what lies at `r`, in the window.
    fn corner(&self, r: &Rect) -> Point<Pixels> {
        let area = self.slips.area.get();
        let left = if self.slips.desk.vertical { area.right() - px(r.right()) } else { area.left() + px(r.x) };
        point(left, area.top() + px(r.y))
    }

    /// A press on a slip. It comes to the front, and the caret stays in the
    /// text unless it was on a slip already.
    fn touch(&mut self, at: &MemoRef, pointer: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.slips.grab = self.slips.laid.get(at).map(|r| (at.clone(), pointer - self.corner(r)));
        self.slips.glass = false;
        if !self.slips_focused(window, cx) {
            window.prevent_default();
        }
        self.to_front(at, cx);
        cx.notify();
    }

    /// Moves a slip by a line, or makes it one larger or smaller.
    fn nudge(&mut self, at: &MemoRef, (dx, dy): (f32, f32), resize: bool, cx: &mut Context<Self>) {
        let Some(r) = self.slips.laid.get(at).copied() else { return };
        let mode = self.binding(cx);
        let desk = &self.slips.desk;
        let step = if desk.pages.is_empty() { 20.0 } else { desk.pitch() };
        let out = if desk.vertical { -dx } else { dx };
        let by = (out * step, dy * step);
        let Some(entry) = self.state.memos.iter_mut().find(|o| o.memo == *at) else { return };
        let spot = entry.spot_mut(mode);
        let size = (r.w, r.h);
        if resize {
            spot.own = Some(desk.pulled(size, (r.x, r.y), by));
            spot.at = Some((r.x, r.y));
        } else {
            let to = desk.settle(size, (r.x + by.0, r.y + by.1));
            (spot.at, spot.foot) = (Some(to), desk.on_foot(size, to));
        }
        self.schedule_window_save(cx);
        cx.notify();
    }

    fn size_by_itself(&mut self, at: &MemoRef, cx: &mut Context<Self>) {
        let mode = self.binding(cx);
        if let Some(entry) = self.state.memos.iter_mut().find(|o| o.memo == *at) {
            let spot = entry.spot_mut(mode);
            (spot.own, spot.height) = (None, None);
            self.schedule_window_save(cx);
            cx.notify();
        }
    }

    pub(super) fn carry_memo(
        &mut self,
        ev: &DragMoveEvent<CarriedMemo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let memo = ev.drag(cx).0.clone();
        let pointer = ev.event.position;
        let over = self.held_over(pointer);
        if self.slips.held.as_ref().is_none_or(|h| h.memo != memo) {
            let grab = self.slips.grab.take().filter(|(m, _)| *m == memo).map(|(_, at)| at);
            self.slips.held = Some(Held { memo, pointer, grab, over });
            self.slips.peek = None;
            self.slips.glass = false;
            cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
            if self.slips_focused(window, cx) {
                self.restore_focus(window, cx);
            }
            self.tell_memos(window, cx);
            self.keep_focus(window, cx);
        }
        if let Some(held) = &mut self.slips.held {
            (held.pointer, held.over) = (pointer, over);
        }
        self.inspector.update(cx, |i, cx| i.set_taking(over == Over::Home, cx));
        cx.notify();
    }

    fn held_over(&self, at: Point<Pixels>) -> Over {
        let area = self.slips.area.get();
        let beside = if self.slips.desk.vertical { at.x < area.left() } else { at.x > area.right() };
        if at.y > area.bottom() {
            Over::Band
        } else if self.state.inspector_visible && beside && at.y >= area.top() {
            Over::Home
        } else {
            Over::Page
        }
    }

    /// The slip in the hand as it would lie under the pointer.
    fn carried(&self, mode: WritingMode, cx: &App) -> Option<(Spot, Rect)> {
        let held = self.slips.held.as_ref()?;
        let written = self.on_page(&held.memo, cx)?;
        let entry = self.state.memos.iter().find(|o| o.memo == held.memo);
        let mut spot = entry.map(|o| *o.spot(mode)).unwrap_or_default();
        let reach = |length: f32| reach(&self.slips.sets, &written, mode, length, cx);
        let (w, h) = self.slips.desk.size(&mut spot, reach);
        let corner = held.pointer - held.grab.unwrap_or(point(px(w / 2.0), px(STRIP / 2.0)));
        let area = self.slips.area.get();
        let x = if mode == WritingMode::Vertical { area.right() - corner.x - px(w) } else { corner.x - area.left() };
        Some((spot, Rect::new(x.as_f32(), (corner.y - area.top()).as_f32(), w, h)))
    }

    pub(super) fn pull_memo(&mut self, ev: &DragMoveEvent<PulledMemo>, _: &mut Window, cx: &mut Context<Self>) {
        let memo = ev.drag(cx).0.clone();
        let pointer = ev.event.position;
        let mode = self.binding(cx);
        let Some(rect) = self.slips.laid.get(&memo).copied() else { return };
        let Some(entry) = self.state.memos.iter_mut().find(|o| o.memo == memo) else { return };
        let spot = entry.spot_mut(mode);
        let was = spot.own;
        let pulled = self.slips.pulled.get_or_insert_with(|| Pulled { memo, from: pointer, rect, was });
        let by = pointer - pulled.from;
        let out = if mode == WritingMode::Vertical { -by.x } else { by.x };
        let r = pulled.rect;
        let own = self.slips.desk.pulled((r.w, r.h), (r.x, r.y), (out.as_f32(), by.y.as_f32()));
        if spot.own != Some(own) {
            spot.own = Some(own);
            cx.notify();
        }
    }

    /// The button of the mouse went up: what was carried or pulled stays as
    /// it is.
    pub(super) fn let_go_of_memo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.slips.grab = None;
        if self.slips.held.is_none() && self.slips.pulled.is_none() {
            return;
        }
        let mode = self.binding(cx);
        if let Some(pulled) = self.slips.pulled.take()
            && let Some(r) = self.slips.laid.get(&pulled.memo).copied()
            && let Some(entry) = self.state.memos.iter_mut().find(|o| o.memo == pulled.memo)
        {
            let to = self.slips.desk.settle((r.w, r.h), (r.x, r.y));
            let spot = entry.spot_mut(mode);
            (spot.at, spot.foot) = (Some(to), self.slips.desk.on_foot((r.w, r.h), to));
        }
        let carried = self.carried(mode, cx);
        if let Some(Held { memo, over, .. }) = self.slips.held.take() {
            self.inspector.update(cx, |i, cx| i.set_taking(false, cx));
            match over {
                Over::Home => self.state.memos.retain(|o| o.memo != memo),
                Over::Band => self.tuck(&memo),
                Over::Page => {
                    let mut entry = self.lift_out(&memo);
                    (entry.tucked, entry.waiting) = (false, false);
                    if let Some((mut spot, r)) = carried {
                        let to = self.slips.desk.settle((r.w, r.h), (r.x, r.y));
                        (spot.at, spot.foot) = (Some(to), self.slips.desk.on_foot((r.w, r.h), to));
                        *entry.spot_mut(mode) = spot;
                    }
                    self.state.memos.push(entry);
                }
            }
            self.keep_focus(window, cx);
        }
        self.slips.room = None;
        self.memos_moved(window, cx);
    }

    /// Whether a memo is being carried or pulled to a size.
    pub(super) fn holds_memo(&self) -> bool {
        self.slips.held.is_some() || self.slips.pulled.is_some()
    }

    /// Everything goes back to where it was before the memo was taken hold of.
    pub(super) fn put_memo_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.binding(cx);
        if let Some(pulled) = self.slips.pulled.take()
            && let Some(entry) = self.state.memos.iter_mut().find(|o| o.memo == pulled.memo)
        {
            entry.spot_mut(mode).own = pulled.was;
        }
        if self.slips.held.take().is_some() {
            self.inspector.update(cx, |i, cx| i.set_taking(false, cx));
        }
        self.slips.room = None;
        cx.defer_in(window, |ws, window, cx| ws.tell_memos(window, cx));
    }
}
