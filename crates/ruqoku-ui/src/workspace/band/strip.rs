//! The strip along the band, the whole Manuscript from the end the book is
//! bound at, and what the pointer and the keys do on it. It is a view of its
//! own, so that scrolling and typing draw the band again and not the panels.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{
    AnyElement, App, Bounds, Context, CursorStyle, Entity, EntityId, FocusHandle, HitboxBehavior, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, Role, Styled, Subscription, WeakEntity, Window, canvas, div, point,
    prelude::*, px, size,
};

use ruqoku_core::band::Spot;
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::i18n;
use ruqoku_core::project::ItemId;
use ruqoku_core::settings::BandHeight;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::book::{Book, Margin, Notes, Shelf, Tick};
use super::excerpt::excerpt;
use super::marks::{self, Drawn, Room, Thread, Words};
use super::names::item_menu;
use super::paint::Drawing;
use super::slip::{self, Texts};
use super::trace::{Tracing, Uses};
use super::{InView, Rows, Seen};
use crate::motion;
use crate::pane::Pane;
use crate::popup::ContextMenuExt;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::workspace::Workspace;

/// How long what rests takes to come up under the pointer.
const RISE: Duration = Duration::from_millis(120);
/// How far a press goes before it is a drag.
const DRAG: f32 = 5.0;
/// The room beside the strip.
const ASIDE: f32 = 12.0;

/// A note on the band, by its place among the [`Notes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    /// Foreshadowing.
    Thread(usize),
    /// A revision note.
    Tick(usize),
}

struct Press {
    at: Point<Pixels>,
    /// It has gone far enough to be a drag, which only looks.
    looked: bool,
}

/// What a point of the strip stands for.
struct Place {
    scene: usize,
    /// None where nothing is written.
    at: Option<Range<Pos>>,
    /// The characters left to the scene's target there.
    left: usize,
}

/// Where the notes stand, as long as nothing they go by changes.
struct Placed {
    book: Rc<Book>,
    notes: Rc<Notes>,
    right: bool,
    here: Option<usize>,
    following: Option<String>,
    room: Room,
    drawn: Rc<[Drawn]>,
}

pub(crate) struct Band {
    ws: WeakEntity<Workspace>,
    this: WeakEntity<Band>,
    project: Entity<ProjectModel>,
    focus: FocusHandle,
    pub(super) seen: Seen,
    shelf: Shelf,
    margin: Margin,
    tracing: Tracing,
    texts: Texts,
    placed: Option<Placed>,
    /// The strip, as it was last drawn.
    area: Bounds<Pixels>,
    /// The scene the caret is in, and where in it.
    caret: Option<(usize, Pos)>,
    /// Where the pointer is, while it is on the strip and on no name there.
    pub(super) pointer: Option<Point<Pixels>>,
    /// The pointer is on the strip or on a name there.
    pointed: bool,
    press: Option<Press>,
    /// The scene a menu is asked for by the pointer.
    asked: Option<ItemId>,
    menu: Option<FocusHandle>,
    pub(super) key: Option<FocusHandle>,
    /// The pane the readouts are of. It says so when they change.
    pane: Option<(EntityId, Subscription)>,
}

impl Band {
    pub(crate) fn new(ws: WeakEntity<Workspace>, project: Entity<ProjectModel>, cx: &mut Context<Self>) -> Band {
        Band {
            ws,
            this: cx.weak_entity(),
            project,
            focus: cx.focus_handle().tab_stop(true),
            seen: Seen::default(),
            shelf: Shelf::default(),
            margin: Margin::default(),
            tracing: Tracing::default(),
            texts: Texts::default(),
            placed: None,
            area: Bounds::default(),
            caret: None,
            pointer: None,
            pointed: false,
            press: None,
            asked: None,
            menu: None,
            key: None,
            pane: None,
        }
    }

    pub(super) fn workspace(&self) -> &WeakEntity<Workspace> {
        &self.ws
    }

    pub(super) fn itself(&self) -> &WeakEntity<Band> {
        &self.this
    }

    pub(super) fn project(&self) -> &Entity<ProjectModel> {
        &self.project
    }

    /// What the band was last drawn from.
    pub(super) fn book(&self) -> Option<&Rc<Book>> {
        self.shelf.book()
    }

    pub(super) fn texts(&mut self) -> &mut Texts {
        &mut self.texts
    }

    pub(super) fn caret(&self) -> Option<(usize, Pos)> {
        self.caret
    }

    /// Runs `f` on the workspace once the band is done with the event, since
    /// what it does may well ask the band something.
    pub(super) fn on_workspace(
        &self,
        window: &Window,
        cx: &mut App,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        let ws = self.ws.clone();
        window.defer(cx, move |window, cx| {
            let _ = ws.update(cx, |ws, cx| f(ws, window, cx));
        });
    }

    /// Goes to a document: to `at` in it with the caret, or as a click on it
    /// in the panel would.
    pub(super) fn go_to(&mut self, id: ItemId, at: Option<Pos>, focus: bool, window: &Window, cx: &mut Context<Self>) {
        self.pointer = None;
        cx.notify();
        self.on_workspace(window, cx, move |ws, window, cx| ws.go_to_place(&id, at, focus, window, cx));
    }

    /// The page whose names are shown.
    pub(crate) fn traced(&self, cx: &App) -> Option<ItemId> {
        self.tracing.page(&self.project, cx)
    }

    /// Shows a page's names for as long as the writer holds the modifier.
    pub(crate) fn hold(&mut self, page: Option<ItemId>, cx: &mut Context<Self>) {
        self.tracing.hold(page);
        cx.notify();
    }

    /// Shows a page's names until they are let go. Asked for twice, they are.
    pub(crate) fn keep(&mut self, page: Option<ItemId>, cx: &mut Context<Self>) {
        self.tracing.keep(page);
        cx.notify();
    }

    pub(super) fn is_held(&self) -> bool {
        self.tracing.is_held()
    }

    pub(super) fn end_trace(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.on_workspace(window, cx, |ws, window, cx| {
            ws.trace_kept(None, cx);
            ws.restore_focus(window, cx);
        });
    }

    /// Closes what is open on the band, which is about to go from the window.
    pub(crate) fn put_away(&mut self) {
        (self.pointer, self.press, self.pointed, self.key) = (None, None, false, None);
        self.tracing.keep(None);
    }

    pub(super) fn menu_opened(&mut self, menu: FocusHandle, cx: &mut Context<Self>) {
        (self.menu, self.pointer) = (Some(menu), None);
        cx.notify();
    }

    /// Something stands over the band that the pointer is for.
    fn is_covered(&self, window: &Window, cx: &App) -> bool {
        self.seen.covered || self.key.is_some() || self.menu.as_ref().is_some_and(|m| m.contains_focused(window, cx))
    }

    fn watch(&mut self, pane: &Entity<Pane>, cx: &mut Context<Self>) {
        if self.pane.as_ref().is_none_or(|(id, _)| *id != pane.entity_id()) {
            self.pane = Some((pane.entity_id(), cx.observe(pane, |_, _, cx| cx.notify())));
        }
    }

    fn bring(&mut self, width: f32, cx: &mut Context<Self>) -> Rc<Book> {
        let lang = cx.lang();
        let book = self.shelf.bring(&self.project, self.seen.here.as_ref(), width, lang, cx);
        self.caret = self.seen.caret.as_ref().and_then(|(id, pos)| Some((book.scene_of(id)?, *pos)));
        book
    }

    /// Where the name that is shown is used, if one is.
    pub(super) fn shown_uses(&mut self, cx: &mut Context<Self>) -> Option<(Rc<Uses>, Rc<Book>)> {
        let book = self.shelf.book()?.clone();
        Some((self.tracing.uses(&self.project, &book, cx)?, book))
    }

    /// Decides where the notes stand.
    fn place(&mut self, book: &Rc<Book>, notes: &Rc<Notes>, here: Option<usize>, room: Room) -> Rc<[Drawn]> {
        let right = self.seen.right;
        let following = &self.seen.following;
        let same = |p: &&Placed| {
            Rc::ptr_eq(&p.book, book)
                && Rc::ptr_eq(&p.notes, notes)
                && (p.right, p.here, p.room) == (right, here, room)
                && p.following == *following
        };
        if let Some(placed) = self.placed.as_ref().filter(same) {
            return placed.drawn.clone();
        }
        let across = |x: f32| if right { room.width - x } else { x };
        let threads: Vec<Thread> = notes
            .planted
            .iter()
            .map(|p| Thread {
                planted: across(book.x(&p.from)),
                quote: p.from.quote.clone(),
                payoffs: p.payoffs.iter().map(|to| (across(book.x(to)), to.quote.clone())).collect(),
                done: p.done,
                near: here.is_some_and(|h| p.from.scene == h || p.payoffs.iter().any(|to| to.scene == h)),
                on: following.as_ref() == Some(&p.from.id),
            })
            .collect();
        let chapters = book.plan.chapters.iter().zip(book.chapters.iter());
        let named = chapters.filter(|(span, c)| span.named && c.id.is_some());
        let names: Vec<f32> = named.map(|(span, _)| across(span.x + 10.0)).collect();
        let drawn: Rc<[Drawn]> = marks::place(&threads, &names, room).into();
        let (book, notes, following) = (book.clone(), notes.clone(), following.clone());
        self.placed = Some(Placed { book, notes, right, here, following, room, drawn: drawn.clone() });
        drawn
    }

    /// How far a point is from the end the book is bound at.
    fn off_binding(&self, at: Point<Pixels>) -> f32 {
        let x = (at.x - self.area.left()).as_f32();
        let width = self.shelf.book().map_or(0.0, |b| b.plan.width);
        (if self.seen.right { width - x } else { x }).clamp(0.0, width)
    }

    fn mark_at(&self, at: Point<Pixels>, cx: &App) -> Option<Mark> {
        let p = self.placed.as_ref().filter(|_| self.traced(cx).is_none())?;
        let at = ((at.x - self.area.left()).as_f32(), (at.y - self.area.top()).as_f32());
        let across = |x: f32| if p.right { p.room.width - x } else { x };
        let shown = p.following.is_none();
        let hit = |t: &Rc<Tick>| shown && marks::hits_tick(at, across(p.book.x(&t.words)), p.room);
        let tick = p.notes.ticks.iter().position(hit);
        let thread = || p.drawn.iter().find(|d| d.hit(at, p.room)).map(|d| Mark::Thread(d.thread));
        tick.map(Mark::Tick).or_else(thread)
    }

    /// What is written at a point of the strip.
    fn text_at(&self, at: Point<Pixels>) -> Option<Place> {
        let book = self.shelf.book()?;
        let text = |scene: usize, line: f32| {
            Place { scene, at: book.scenes[scene].lines.place(line).map(|p| p..p), left: 0 }
        };
        Some(match book.plan.find(self.off_binding(at))? {
            Spot::Text { scene, line } => text(scene, line),
            // Beside a text that has all it is meant to is its end.
            Spot::Unwritten { scene, left: 0 } => text(scene, book.scenes[scene].lines.len() as f32),
            Spot::Unwritten { scene, left } => Place { scene, at: None, left },
        })
    }

    /// The use of the name that is shown nearest to the point, or else what is
    /// written there.
    fn place_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> Option<Place> {
        let x = self.off_binding(at);
        let near = self.shown_uses(cx).and_then(|(uses, book)| {
            uses.near(x, &book).map(|u| Place { scene: u.scene, at: Some(u.at.clone()), left: 0 })
        });
        near.or_else(|| self.text_at(at))
    }

    fn scene_id(&self, scene: usize) -> Option<ItemId> {
        Some(self.shelf.book()?.scenes.get(scene)?.id.clone())
    }

    fn pressed(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_covered(window, cx) {
            return;
        }
        // The keys stay in the text until the press has gone somewhere.
        window.prevent_default();
        match ev.button {
            MouseButton::Left => {
                self.press = Some(Press { at: ev.position, looked: false });
                self.pointer = Some(ev.position);
            }
            MouseButton::Right => {
                self.asked = self.place_at(ev.position, cx).and_then(|p| self.scene_id(p.scene));
                self.pointer = None;
            }
            _ => return,
        }
        cx.notify();
    }

    fn moved(&mut self, ev: &MouseMoveEvent, free: bool, window: &Window, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            self.press = None;
        }
        let at = ev.position;
        if let Some(press) = &mut self.press {
            press.looked |= (at.x - press.at.x).abs() > px(DRAG);
            if press.looked {
                self.pointer = Some(at);
                if let Some(Place { scene, at: Some(at), .. }) = self.text_at(at)
                    && let Some(id) = self.scene_id(scene)
                {
                    self.on_workspace(window, cx, move |ws, window, cx| {
                        ws.leave_thread(window, cx);
                        ws.look_at(&id, at.start, cx);
                    });
                }
            }
            cx.notify();
            return;
        }
        let (pointer, pointed) = (free.then_some(at), self.area.contains(&at));
        if self.pointer != pointer || self.pointed != pointed {
            (self.pointer, self.pointed) = (pointer, pointed);
            cx.notify();
        }
    }

    fn released(&mut self, ev: &MouseUpEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(press) = self.press.take().filter(|_| ev.button == MouseButton::Left) else { return };
        cx.notify();
        if !press.looked
            && let Some(mark) = self.mark_at(press.at, cx)
        {
            return self.open_mark(mark, window, cx);
        }
        let place = if press.looked { self.text_at(ev.position) } else { self.place_at(ev.position, cx) };
        let Some(place) = place else { return };
        let Some(id) = self.scene_id(place.scene) else { return };
        match place.at {
            // The drag has shown it, unless it is on no page yet.
            Some(at) if press.looked => self.on_workspace(window, cx, move |ws, window, cx| {
                if !ws.look_at(&id, at.start, cx) {
                    ws.go_to_place(&id, Some(at.start), true, window, cx);
                }
            }),
            at => self.go_to(id, at.map(|at| at.start), true, window, cx),
        }
    }

    fn open_mark(&mut self, mark: Mark, window: &Window, cx: &mut Context<Self>) {
        let notes = self.margin.notes().clone();
        self.pointer = None;
        match mark {
            Mark::Thread(i) => {
                let Some(id) = notes.planted.get(i).map(|p| p.from.id.clone()) else { return };
                self.on_workspace(window, cx, move |ws, window, cx| ws.open_thread(&id, window, cx));
            }
            Mark::Tick(i) => {
                let Some((doc, id)) = notes.ticks.get(i).map(|t| (t.doc.clone(), t.words.id.clone())) else { return };
                self.on_workspace(window, cx, move |ws, window, cx| ws.go_to_note(&doc, &id, window, cx));
            }
        }
    }

    /// The arrows go from scene to scene, the way the book does, and the keys
    /// stay here until Enter or Escape takes them back to the text.
    fn key_down(&mut self, ev: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let Some(book) = self.shelf.book().cloned() else { return };
        let last = book.scenes.len().checked_sub(1);
        let here = self.seen.here.as_ref().and_then(|id| book.scene_of(id));
        let on = |by: isize| match here {
            Some(i) => i.checked_add_signed(by).filter(|i| Some(*i) <= last),
            None if by > 0 => last.map(|_| 0),
            None => last,
        };
        let forward = if self.seen.right { "left" } else { "right" };
        let to = match ev.keystroke.key.as_str() {
            key @ ("left" | "right") => on(if key == forward { 1 } else { -1 }),
            "down" => on(1),
            "up" => on(-1),
            "home" => last.map(|_| 0),
            "end" => last,
            "enter" => {
                cx.stop_propagation();
                return self.on_workspace(window, cx, |ws, window, cx| ws.restore_focus(window, cx));
            }
            "escape" if self.traced(cx).is_none() => {
                cx.stop_propagation();
                return self.on_workspace(window, cx, |ws, window, cx| ws.restore_focus(window, cx));
            }
            _ => return,
        };
        cx.stop_propagation();
        if let Some(scene) = to.and_then(|i| book.scenes.get(i)) {
            let at = (!scene.lines.is_empty()).then(Pos::default);
            self.go_to(scene.id.clone(), at, false, window, cx);
        }
    }

    /// Draws the strip over `area`, which is known only once the readouts have
    /// taken the room they need.
    fn strip(&mut self, area: Bounds<Pixels>, lit: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        let tall = super::tall(window, cx);
        let (rows, slim) = (Rows::of(tall), tall == BandHeight::Slim);
        let (right, fade) = (self.seen.right, self.seen.fade);
        let width = area.size.width.as_f32().floor().max(0.0);
        self.area = area;
        let book = self.bring(width, cx);
        let notes = self.margin.bring(&self.project, &book, cx);
        let uses = self.tracing.uses(&self.project, &book, cx);
        let here = self.seen.here.as_ref().and_then(|id| book.scene_of(id));
        let words = match tall {
            BandHeight::Full => Words::Apart,
            BandHeight::Low => Words::InLine(right),
            BandHeight::Slim => Words::None,
        };
        let drawn = self.place(&book, &notes, here, Room { width, foot: rows.foot(), words });
        let covered = self.is_covered(window, cx) || cx.has_active_drag();
        let dragging = self.press.as_ref().is_some_and(|p| p.looked);
        let pointer = self.pointer.filter(|_| !covered);
        let hovered = pointer.filter(|_| !dragging).and_then(|at| self.mark_at(at, cx));
        // The active pane's frame lies over the others'.
        let shown = |p: &InView| p.on(&book).into_iter().map(|part| (p.active, part)).collect::<Vec<_>>();
        let mut frames: Vec<(bool, Range<f32>)> = self.seen.panes.iter().flat_map(shown).collect();
        frames.sort_by_key(|(active, _)| !active);
        let d = Rc::new(Drawing {
            c: c.clone(),
            rows,
            slim,
            right,
            caret: self.seen.caret.as_ref().and_then(|(id, pos)| book.x_of(id, *pos)),
            here,
            frames,
            uses,
            hovered,
            following: self.seen.following.is_some(),
            lit,
            fade,
            drawn,
            notes,
            book: book.clone(),
        });
        let layer = |paint: fn(&Drawing, Point<Pixels>, &mut Window)| {
            let d = d.clone();
            canvas(|_, _, _| {}, move |bounds, _, window, _| paint(&d, bounds.origin, window)).absolute().inset_0()
        };
        let scenes: Vec<AnyElement> =
            book.plan.names(here).iter().map(|name| self.scene_name(name, &d, cx)).collect();
        let labels = labels(&d);
        let over = pointer.and_then(|at| self.over(at, hovered, &c, cx));
        let nothing = (!book.written()).then(|| {
            let words = div().ui_list().face(Typeface::Serif, cx).child(cx.t("band.nothing_written"));
            div().absolute().inset_0().flex().items_center().justify_center().child(words)
        });
        // Shown to who came here by the keys.
        let ring = (self.focus.is_focused(window) && window.last_input_was_keyboard())
            .then(|| div().absolute().inset_0().rounded(px(3.0)).border_2().border_color(c.obi_ink));
        let (ws, band) = (self.ws.clone(), self.this.clone());
        div()
            .id("band-strip")
            .debug_selector(|| "band-strip".into())
            .role(Role::Slider)
            .aria_label(cx.t("band.place"))
            .when_some(here, |e, i| {
                let (at, n) = (i18n::format_int(i + 1), i18n::format_int(book.scenes.len()));
                let value = cx.t_args("band.scene_of", &[("i", &at), ("n", &n), ("title", &book.scenes[i].title)]);
                e.aria_value(value)
            })
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|b, ev: &KeyDownEvent, window, cx| b.key_down(ev, window, cx)))
            .relative()
            .w(px(width))
            .h(area.size.height)
            .child(sensor(cx.entity(), hovered.is_some()))
            .child(layer(Drawing::paint_lines))
            .children(self.chapter_names(&d))
            .children(scenes)
            .child(layer(Drawing::paint_marks))
            .children(labels)
            .child(layer(Drawing::paint_caret))
            .children(nothing)
            .children(ring)
            .children(over)
            .context_menu(move |menu, window, cx| {
                let Some(b) = band.upgrade() else { return menu };
                let id = b.update(cx, |b, _| b.asked.take().or_else(|| b.seen.here.clone()));
                match id {
                    Some(id) => item_menu(&ws, &band, &id, menu, window, cx),
                    None => menu,
                }
            })
            .into_any_element()
    }

    /// The slip over the band for what the pointer is at.
    fn over(
        &mut self,
        at: Point<Pixels>,
        hovered: Option<Mark>,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let lang = cx.lang();
        let stands = point(at.x, self.area.top());
        let book = self.shelf.book()?.clone();
        if let Some(mark) = hovered {
            return Some(slip::note(note_words(mark, self.margin.notes(), &book, cx), stands, c));
        }
        let place = self.place_at(at, cx)?;
        let scene = &book.scenes[place.scene];
        let span = &book.plan.scenes[place.scene];
        let words = match place.at {
            Some(at) => {
                let read = self.texts.read(&scene.id, &scene.lines, &self.project, cx, |doc: &Document| {
                    excerpt(doc, at.start, at.end)
                });
                slip::Words::Text(read?)
            }
            None if place.left > 0 => {
                slip::Words::Unwritten(lang.t_args("band.to_go", &[("n", &i18n::format_int(place.left))]))
            }
            None => slip::Words::Unwritten(lang.t("band.unwritten")),
        };
        let chapter = book.chapters.get(span.chapter).filter(|c| c.id.is_some()).map(|c| c.title.clone());
        Some(slip::slip(chapter, scene.title.clone(), words, self.seen.right, stands, c, cx))
    }

    /// How much the pointer brings up what rests, on its way there or back.
    fn lit(&self, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let pointed = (self.pointed || self.press.is_some()) && !self.is_covered(window, cx);
        let remaining = motion::change("band-lit", Some(pointed), RISE, window, cx);
        if pointed { 1.0 - remaining } else { remaining }
    }
}

/// What the pointer is told of a note.
fn note_words(mark: Mark, notes: &Notes, book: &Book, cx: &App) -> String {
    let lang = cx.lang();
    match mark {
        Mark::Thread(i) => {
            let p = &notes.planted[i];
            let mut paid: Vec<&str> = p.payoffs.iter().map(|to| book.scenes[to.scene].title.as_str()).collect();
            paid.dedup();
            let paid = paid.join(&lang.t("band.and"));
            let key = match (paid.is_empty(), p.done) {
                (false, _) => "band.thread_paid",
                (true, true) => "band.thread_done",
                (true, false) => "band.thread_open",
            };
            lang.t_args(key, &[("quote", &p.from.quote), ("scene", &paid)])
        }
        Mark::Tick(i) => lang.t_args("band.revision", &[("quote", &notes.ticks[i].words.quote)]),
    }
}

/// The words of the foreshadowing, each on a ground of its own so that no
/// line runs through it.
fn labels(d: &Drawing) -> Vec<AnyElement> {
    if d.uses.is_some() {
        return Vec::new();
    }
    let c = &d.c;
    let rest = if c.dark && !c.eink { 1.0 } else { 0.8 + 0.2 * d.lit };
    let mut out = Vec::new();
    for thread in d.drawn.iter().rev() {
        let hovered = d.hovered == Some(Mark::Thread(thread.thread));
        let Some(label) = thread.label.as_ref().filter(|_| thread.main || hovered) else { continue };
        let ink = if hovered || thread.on { 1.0 } else { rest * d.calm() };
        out.push(
            div()
                .absolute()
                .left(px(label.x - label.half))
                .top(px(label.y - 13.0))
                .w(px(2.0 * label.half))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .bg(d.ground(label.x))
                .ui_count()
                .whitespace_nowrap()
                .text_color(c.obi_ink.opacity(ink))
                .child(label.text.clone())
                .into_any_element(),
        );
    }
    out
}

/// Listens to the pointer under everything else on the strip. The names lie
/// over it and answer for themselves.
fn sensor(band: Entity<Band>, on_mark: bool) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let style = if on_mark { CursorStyle::PointingHand } else { CursorStyle::Crosshair };
            window.set_cursor_style(style, &hitbox);
            window.on_mouse_event({
                let (band, hitbox) = (band.clone(), hitbox.clone());
                move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble() && hitbox.is_hovered(window) {
                        band.update(cx, |b, cx| b.pressed(ev, window, cx));
                    }
                }
            });
            window.on_mouse_event({
                let band = band.clone();
                move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        let free = hitbox.is_hovered(window);
                        band.update(cx, |b, cx| b.moved(ev, free, window, cx));
                    }
                }
            });
            window.on_mouse_event({
                let band = band.clone();
                move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase.bubble() {
                        band.update(cx, |b, cx| b.released(ev, window, cx));
                    }
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase.bubble() {
                    band.update(cx, |b, cx| {
                        if b.pointed || b.pointer.is_some() {
                            (b.pointer, b.pointed) = (None, false);
                            cx.notify();
                        }
                    });
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

impl Render for Band {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.ws.upgrade() else { return div() };
        let c = chrome(cx);
        let tall = super::tall(window, cx);
        self.seen = ws.update(cx, |ws, cx| ws.seen(cx));
        let pane = ws.read(cx).active_pane().clone();
        self.watch(&pane, cx);
        let right = self.seen.right;
        let lit = self.lit(window, cx);
        self.bring(self.area.size.width.as_f32().floor().max(0.0), cx);
        let readouts = ws.update(cx, |ws, cx| ws.render_readouts(tall, &c, window, cx));
        // They keep their room under what stands in for them, so that the
        // strip doesn't move.
        let traced = self.shown_uses(cx).map(|(uses, _)| {
            self.count_box(&uses, self.caret, right, tall == BandHeight::Slim, &c, cx)
        });
        let readouts = div()
            .relative()
            .flex_none()
            .h_full()
            .max_w(gpui_kit::relative(0.6))
            .opacity(self.seen.fade)
            .child(readouts.when(traced.is_some(), |d| d.invisible()))
            .children(traced);
        let band = cx.entity();
        let strip = canvas(
            move |bounds, window, cx| {
                let mut strip = band.update(cx, |b, cx| b.strip(bounds, lit, window, cx));
                let room = size(bounds.size.width.into(), bounds.size.height.into());
                strip.prepaint_as_root(bounds.origin, room, window, cx);
                strip
            },
            |_, mut strip, window, cx| strip.paint(window, cx),
        );
        div()
            .size_full()
            .flex()
            // Laid out from the binding, turned round when it is on the right.
            .when(right, |d| d.flex_row_reverse())
            .ui_body()
            .text_color(c.obi_ink)
            .child(self.render_share(tall, &c, cx))
            .child(strip.flex_1().min_w_0().h_full().mx(px(ASIDE)))
            .child(readouts)
            .children(self.render_key(Rows::of(tall).height, &c, window, cx))
    }
}
