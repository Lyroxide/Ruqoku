//! A detached pane is another view of this project, not another workspace.
//! GPUI focus, input handlers and subscriptions belong to a window. Rebuild
//! the view there from its PaneState, keeping the same live document models.

use std::rc::Rc;

use gpui_kit::component::{WindowExt, input as text_input};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, Entity, EventEmitter, IntoElement, Render, Subscription, Window, div,
    prelude::*, px,
};
use ruqoku_core::collections::{CollectionRef, Subject};
use ruqoku_core::keymap::{COMMANDS, Platform, Scope};
use ruqoku_core::layout::{Dir, Layout};
use ruqoku_core::project::ItemId;
use ruqoku_core::save_queue::SaveStatus;
use ruqoku_core::workspace::{MIN_PANE_WINDOW, PaneState, ViewKind, WindowLayout, WindowState, WorkspaceState};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::{self, context::WORKSPACE};

use super::{Workspace, make_slot};
use crate::actions::*;
use crate::finder::{Finder, FinderEvent, FinderKind};
use crate::notices::{Line, Notices};
use crate::pane::{Around, Pane, PaneEvent};
use crate::project::ProjectModel;
use crate::scale::{self, TypeScale};
use crate::toolbar::fit::{GiveWayOrder, Part, Ruler};
use crate::widgets::IconButton;
use crate::{app, placement, theme, widgets};

pub(super) enum Detached {
    // Reserve its slot immediately. Identity distinguishes two requests
    // for the same document, even across a layout switch while opening.
    Opening(Rc<WindowLayout>),
    Open { handle: AnyWindowHandle, view: Entity<PaneWindow>, _subs: Vec<Subscription> },
}

impl Detached {
    pub(super) fn opening(&self) -> bool {
        matches!(self, Self::Opening(_))
    }

    fn handle(&self) -> Option<AnyWindowHandle> {
        match self {
            Self::Opening(_) => None,
            Self::Open { handle, .. } => Some(*handle),
        }
    }

    fn snapshot(&self, cx: &App, named: bool) -> WindowLayout {
        match self {
            Self::Opening(saved) => {
                let mut saved = (**saved).clone();
                if named {
                    for p in saved.layout.panes_mut() {
                        p.item = None;
                        p.carets.clear();
                        p.continuous_caret = None;
                    }
                }
                saved
            }
            Self::Open { view, .. } => {
                let view = view.read(cx);
                let pane = view.pane.read(cx);
                let state = if named { pane.layout_state() } else { pane.state(cx) };
                WindowLayout::detached(state, Some(view.bounds))
            }
        }
    }

    fn commit(&self, cx: &mut App) {
        if let Self::Open { handle, view, .. } = self {
            let pane = view.read(cx).pane.clone();
            let _ = handle.update(cx, |_, w, cx| pane.update(cx, |p, cx| p.commit_composition(w, cx)));
        }
    }

    fn close(self, cx: &mut App) {
        if let Some(handle) = self.handle() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }
}

impl Workspace {
    // A platform can also dispose of a window directly. In particular the
    // application may still hold the workspace after its window is gone.
    pub(super) fn watch_windows(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let main = window.window_handle();
        let owner = cx.weak_entity();
        cx.on_window_closed(move |cx, id| {
            let Some(owner) = owner.upgrade() else { return };
            cx.defer(move |cx| {
                if main.window_id() == id {
                    owner.update(cx, |ws, cx| ws.close_detached(cx));
                } else {
                    let _ = main.update(cx, |_, w, cx| {
                        owner.update(cx, |ws, cx| {
                            let before = ws.detached.len();
                            ws.detached.retain(|entry| entry.handle().is_none_or(|h| h.window_id() != id));
                            if before != ws.detached.len() {
                                ws.activated(w, cx);
                                ws.save_state(cx);
                            }
                        });
                    });
                }
            });
        })
    }

    pub(crate) fn owns_pane_window(&self, handle: AnyWindowHandle) -> bool {
        self.detached.iter().any(|entry| entry.handle() == Some(handle))
    }

    pub fn detached_panes(&self, cx: &App) -> Vec<(AnyWindowHandle, Entity<Pane>)> {
        self.detached
            .iter()
            .filter_map(|entry| match entry {
                Detached::Opening(_) => None,
                Detached::Open { handle, view, .. } => Some((*handle, view.read(cx).pane.clone())),
            })
            .collect()
    }

    pub(super) fn all_panes(&self, cx: &App) -> Vec<Entity<Pane>> {
        let mut panes = self.panes();
        panes.extend(self.detached_panes(cx).into_iter().map(|(_, pane)| pane));
        panes
    }

    pub(super) fn pane_window(&self, pane: &Entity<Pane>, cx: &App) -> Option<AnyWindowHandle> {
        self.detached_panes(cx).into_iter().find(|(_, p)| p == pane).map(|(handle, _)| handle)
    }

    pub(super) fn detached_layouts(&self, cx: &App, named: bool) -> Vec<WindowLayout> {
        self.detached.iter().map(|entry| entry.snapshot(cx, named)).collect()
    }

    pub(super) fn commit_detached(&self, cx: &mut App) {
        for entry in &self.detached {
            entry.commit(cx);
        }
    }

    pub(super) fn refresh_window_status(&self, cx: &mut App) {
        for entry in &self.detached {
            if let Detached::Open { view, .. } = entry {
                view.update(cx, |_, cx| cx.notify());
            }
        }
    }

    // Only after a successful flush or when switching layouts. Don't save
    // this empty list over the session we just wrote before closing.
    pub(crate) fn close_detached(&mut self, cx: &mut App) {
        self.window_save = None;
        for entry in self.detached.drain(..) {
            entry.close(cx);
        }
    }

    pub(super) fn move_to_window(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_at(i) else { return };
        if !pane.read(cx).movable() {
            self.notices.update(cx, |n, cx| n.text(cx.t("pane.cannot_move"), cx));
            return;
        }
        let last = self.layout.count() == 1;
        if last && !self.can_add_pane() {
            self.notices.update(cx, |n, cx| n.text(cx.t("pane.full_split"), cx));
            return;
        }
        self.leave_for_chrome(window, cx);
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let state = pane.read(cx).state(cx);
        self.open_detached(WindowLayout::detached(state, None), true, window, cx);
        if last {
            self.layout =
                Layout::single(make_slot(&self.project, &self.notices, &PaneState::default(), &self.state, window, cx));
            self.activated(window, cx);
            self.restore_focus(window, cx);
            self.save_state(cx);
        } else {
            self.close_pane(i, window, cx);
        }
    }

    pub(super) fn open_in_window(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_add_pane() {
            self.notices.update(cx, |n, cx| n.text(cx.t("pane.full_split"), cx));
            return;
        }
        let view = match items.as_slice() {
            [] => return,
            [one] => self.view_for(one, cx),
            _ => ViewKind::Continuous,
        };
        let state = PaneState { view: Some(view), subject: items, ..Default::default() };
        self.restore_detached_window(WindowLayout::detached(state, None), true, window, cx);
        self.activated(window, cx);
        self.save_state(cx);
    }

    pub(super) fn restore_detached(
        &mut self,
        saved: impl IntoIterator<Item = WindowLayout>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for layout in saved {
            if !self.can_add_pane() {
                break;
            }
            self.restore_detached_window(layout, false, window, cx);
        }
    }

    fn restore_detached_window(
        &mut self,
        mut saved: WindowLayout,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.project.read(cx).project();
        let [pane] = &mut saved.layout.panes_mut()[..] else { return };
        match pane.resolved_subject() {
            None => return,
            Some((_, Subject::Collection(CollectionRef::User(id)))) if project.collection(&id).is_none() => return,
            Some((_, Subject::Collection(_))) => {}
            Some((_, Subject::Items(mut ids))) => {
                ids.retain(|id| project.opens_in_pane(id) && !project.in_trash(id));
                if ids.is_empty() {
                    return;
                }
                pane.subject = ids;
            }
        }
        self.open_detached(saved, focus, window, cx);
    }

    fn open_detached(&mut self, saved: WindowLayout, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let room = window.display(cx).map(|display| display.visible_bounds());
        let bounds = placement::pane_bounds(saved.bounds, room, self.detached.len(), cx);
        let mut options = app::window_options(bounds, MIN_PANE_WINDOW);
        options.focus = focus;
        let saved = Rc::new(saved);
        self.detached.push(Detached::Opening(saved.clone()));
        let project = self.project.clone();
        let notices = self.notices.clone();
        let workspace = WorkspaceState {
            cards: self.state.cards,
            card_face: self.state.card_face.clone(),
            outline: self.state.outline.clone(),
            ..Default::default()
        };
        let initial = saved.clone();
        let opening = gpui_kit::open_window(options, cx, move |w, cx| {
            let state = initial.layout.get(0).unwrap();
            let pane = cx.new(|cx| Pane::new(project.clone(), notices.clone(), state, &workspace, w, cx));
            pane.update(cx, |p, cx| {
                p.set_detached();
                p.restore(state, w, cx);
                p.focus(w, cx);
            });
            cx.new(|cx| PaneWindow::new(project, pane, notices, w, cx))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = opening.await;
            let handle = result.as_ref().ok().map(|(handle, _)| *handle);
            let attached = this
                .update_in(cx, |ws, window, cx| {
                    let Some(index) = ws
                        .detached
                        .iter()
                        .position(|e| matches!(e, Detached::Opening(entry) if Rc::ptr_eq(entry, &saved)))
                    else {
                        return false;
                    };
                    match result {
                        Ok((handle, view)) => {
                            let pane = view.read(cx).pane.clone();
                            let subs = vec![
                                cx.subscribe_in(&pane, window, Self::on_pane_event),
                                cx.subscribe_in(&view, window, Self::on_window_request),
                            ];
                            ws.detached[index] = Detached::Open { handle, view, _subs: subs };
                            app::refresh_active(cx);
                            ws.save_state(cx);
                        }
                        Err(error) => {
                            tracing::error!(%error, "could not open pane window");
                            ws.put_back(index, window, cx);
                            ws.notices.update(cx, |n, cx| n.error(cx.t("pane.window_failed"), cx));
                        }
                    }
                    true
                })
                .unwrap_or(false);
            if !attached && let Some(handle) = handle {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
        })
        .detach();
    }

    fn on_window_request(
        &mut self,
        view: &Entity<PaneWindow>,
        request: &Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            Request::Moved => self.schedule_window_save(cx),
            Request::Save => self.save_now(&SaveNow, window, cx),
            Request::BringAllBack => self.bring_all_back(window, cx),
            Request::Open(item) => {
                let pane = view.read(cx).pane.clone();
                let Some(handle) = self.pane_window(&pane, cx) else { return };
                let (item, kind) = (item.clone(), self.view_for(item, cx));
                let _ = handle.update(cx, |_, w, cx| {
                    pane.update(cx, |p, cx| {
                        match kind {
                            ViewKind::Editor => p.open(&item, w, cx),
                            ViewKind::Continuous => p.open_continuous(vec![item], w, cx),
                            ViewKind::Cards | ViewKind::Outline => p.open_board(kind, vec![item], None, w, cx),
                        }
                        p.focus(w, cx);
                    })
                });
            }
            Request::Return | Request::Close => {
                let Some(handle) = self.pane_window(&view.read(cx).pane, cx) else { return };
                if matches!(request, Request::Return) {
                    self.return_pane(handle, window, cx);
                } else {
                    self.close_pane_window(handle, window, cx);
                }
            }
        }
    }

    pub(crate) fn close_pane_window(&mut self, handle: AnyWindowHandle, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.detached.iter().position(|e| e.handle() == Some(handle)) else { return };
        let entry = self.detached.remove(i);
        entry.commit(cx);
        entry.close(cx);
        self.activated(window, cx);
        self.save_state(cx);
    }

    pub(super) fn return_pane(&mut self, handle: AnyWindowHandle, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.detached.iter().position(|e| e.handle() == Some(handle)) {
            self.put_back(i, window, cx);
        }
    }

    pub(super) fn bring_all_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.detached.is_empty() {
            self.put_back(0, window, cx);
        }
    }

    fn put_back(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for_chrome(window, cx);
        let entry = self.detached.remove(i);
        entry.commit(cx);
        let saved = entry.snapshot(cx, false);
        entry.close(cx);
        let state = saved.layout.get(0).unwrap();
        let index = if self.layout.count() == 1 && self.active_pane().read(cx).view_kind().is_none() {
            self.layout = Layout::single(make_slot(&self.project, &self.notices, state, &self.state, window, cx));
            self.active_pane().update(cx, |p, cx| p.restore(state, window, cx));
            0
        } else {
            // Split the largest pane along its longer side. Use the layout,
            // not the last frame, since several panes can return at once.
            let (at, rect) = self
                .layout
                .rects()
                .into_iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| (a.w * a.h).total_cmp(&(b.w * b.h)))
                .expect("the main window always has a pane");
            let edge = if rect.w >= rect.h { Dir::Right } else { Dir::Down };
            self.insert_pane(at, edge, state, window, cx).expect("reserved pane slot")
        };
        window.activate_window();
        self.focus_tile(index, window, cx);
    }
}

enum Request {
    Save,
    Close,
    Return,
    BringAllBack,
    Moved,
    Open(ItemId),
}

pub(super) struct PaneWindow {
    project: Entity<ProjectModel>,
    pane: Entity<Pane>,
    notices: Entity<Notices>,
    bounds: WindowState,
    finder: Option<(Entity<Finder>, Subscription)>,
    commands: Vec<Box<dyn gpui_kit::Action>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Request> for PaneWindow {}

impl PaneWindow {
    fn new(
        project: Entity<ProjectModel>,
        pane: Entity<Pane>,
        notices: Entity<Notices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| this.update(cx, |_, cx| cx.emit(Request::Close)).is_err());
        let subs = vec![
            cx.observe(&pane, |_, _, cx| cx.notify()),
            cx.observe(&project, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |_, _, cx| {
                app::refresh_active(cx);
                cx.notify();
            }),
            cx.observe_window_bounds(window, |this, w, cx| {
                let now = placement::state_of(w);
                if this.bounds != now {
                    this.bounds = now;
                    cx.emit(Request::Moved);
                }
            }),
        ];
        let commands = COMMANDS
            .iter()
            .filter(|c| {
                matches!(c.scope, Scope::Workspace | Scope::Global | Scope::Tree)
                    || (c.scope == Scope::Editor && c.palette && c.id.starts_with("ruqoku::"))
            })
            .filter_map(|c| cx.build_action(c.id, None).ok())
            .filter(|action| !action.as_any().is::<Quit>())
            .collect();
        Self { project, pane, notices, bounds: placement::state_of(window), finder: None, commands, _subs: subs }
    }

    fn open_finder(&mut self, kind: FinderKind, window: &mut Window, cx: &mut Context<Self>) {
        let finder = cx.new(|cx| Finder::new(kind, &self.project, window, cx));
        let sub = cx.subscribe_in(&finder, window, |this: &mut Self, _, ev: &FinderEvent, window, cx| {
            this.finder = None;
            this.pane.update(cx, |p, cx| p.focus(window, cx));
            match ev {
                FinderEvent::Open { item, other_pane: false } if !this.pane.read(cx).is_locked() => {
                    cx.emit(Request::Open(item.clone()));
                }
                FinderEvent::Open { item, .. } => {
                    this.pane.update(cx, |_, cx| cx.emit(PaneEvent::OpenInOther(item.clone())));
                }
                FinderEvent::RevealRoot(folder) => {
                    this.pane.update(cx, |_, cx| cx.emit(PaneEvent::Reveal(folder.clone())));
                }
                FinderEvent::Search(words) => {
                    this.pane.update(cx, |_, cx| cx.emit(PaneEvent::SearchProject(words.clone(), None)));
                }
                FinderEvent::Run(id) => match cx.build_action(id, None) {
                    Ok(action) if window.is_action_available(&*action, cx) => window.dispatch_action(action, cx),
                    _ => main_only(window, cx),
                },
                FinderEvent::Layout(_) => main_only(window, cx),
                _ => {}
            }
            cx.notify();
        });
        self.finder = Some((finder, sub));
        cx.notify();
    }

    fn find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        Workspace::find_in_pane(&self.pane, replace, None, None, window, cx);
    }

    fn save_part(&self, c: &theme::Chrome, window: &Window, cx: &App) -> Part {
        const LONGEST: f32 = 180.0;
        let status = self.project.read(cx).queue().status();
        let words = match &status {
            SaveStatus::Saved => cx.t("save.saved"),
            SaveStatus::Saving => cx.t("save.saving"),
            SaveStatus::Failed(_) | SaveStatus::Conflict(_) => String::new(),
        };
        let ruler = Ruler::new(window, cx);
        let calm = !words.is_empty();
        let width = if calm { (ruler.word(&words) + 23.0).min(LONGEST) } else { LONGEST };
        let shown = || {
            let status = Workspace::save_indicator(&status, c, cx);
            div().ui_small().text_color(c.muted).child(status)
        };
        let part = Part::new(width, shown().max_w(px(width)));
        if calm {
            part.or_nothing(GiveWayOrder::Readout)
        } else {
            part.or(GiveWayOrder::Tool, 16.0, shown().w(px(16.0)).overflow_hidden())
        }
    }

    fn search_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (words, opts) = Workspace::leave_bar(&self.pane, window, cx);
        self.pane.update(cx, |_, cx| cx.emit(PaneEvent::SearchProject(words.unwrap_or_default(), opts)));
    }
}

// These shortcuts need the workspace's inspector, finder or tree. Never
// dispatch them to the main window's (possibly different) active document.
fn main_only(window: &mut Window, cx: &mut App) {
    window.push_notification(cx.t("pane.main_only"), cx);
}

impl Render for PaneWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.project.read(cx).project();
        let title = project.manifest().title.clone();
        let subject = Workspace::pane_title(self.pane.read(cx), project, cx);
        let caption = format!("{subject} - {title} - Ruqoku");
        if window.window_title() != caption {
            window.set_window_title(&caption);
        }
        if window.is_window_active() {
            let line = Line::in_pane(&self.pane, cx);
            self.notices.update(cx, |n, _| n.keep_clear(line));
        }
        let c = theme::chrome(cx);
        let bar = {
            let back = widgets::bar_icon("return-pane")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Request::Return)))
                .icon_key_tip(
                    gpui_kit::assets::IconName::PictureInPicture2,
                    cx.t("cmd.return_pane_to_main"),
                    "ruqoku::ReturnPaneToMain",
                    cx,
                );
            let around = Around {
                first: vec![Part::new(scale::CONTROL.as_f32(), back).or_nothing(GiveWayOrder::Tool)],
                readout: vec![self.save_part(&c, window, cx)],
                last: Vec::new(),
                opacity: 1.0,
                item_menu: None,
                landing: false,
            };
            let parts = self.pane.update(cx, |p, cx| p.bar(around, window, cx));
            crate::toolbar::bar(false, parts, window, cx)
        };
        let content = div()
            .key_context(WORKSPACE)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c.bg)
            .text_color(c.fg)
            .on_action(cx.listener(|_, _: &CloseWindow, _, cx| cx.emit(Request::Close)))
            .on_action(cx.listener(|_, _: &ClosePane, _, cx| cx.emit(Request::Close)))
            .on_action(cx.listener(|_, _: &ReturnPaneToMain, _, cx| cx.emit(Request::Return)))
            .on_action(cx.listener(|_, _: &BringAllPanesBack, _, cx| cx.emit(Request::BringAllBack)))
            .on_action(cx.listener(|_, _: &SaveNow, _, cx| cx.emit(Request::Save)))
            .on_action(cx.listener(|this, _: &DismissNotices, _, cx| this.notices.update(cx, |n, cx| n.clear(cx))))
            .on_action(cx.listener(|this, _: &QuickOpen, w, cx| this.open_finder(FinderKind::Items, w, cx)))
            .on_action(cx.listener(|this, _: &CommandPalette, w, cx| this.open_finder(FinderKind::Commands, w, cx)))
            .on_action(cx.listener(|this, _: &PreviousDocument, w, cx| {
                this.pane.update(cx, |p, cx| p.step_document(false, w, cx))
            }))
            .on_action(
                cx.listener(|this, _: &NextDocument, w, cx| this.pane.update(cx, |p, cx| p.step_document(true, w, cx))),
            )
            .on_action(cx.listener(|this, _: &ToggleLockPane, _, cx| {
                this.pane.update(cx, |p, cx| p.set_locked(!p.is_locked(), cx))
            }))
            .on_action(cx.listener(|this, _: &NextWarning, w, cx| {
                this.pane.update(cx, |p, cx| {
                    p.next_warning(cx);
                    p.focus(w, cx);
                })
            }))
            .on_action(cx.listener(|this, _: &RevealInTree, _, cx| {
                this.pane.update(cx, |p, cx| {
                    if let Some(item) = p.inspected_items(cx).into_iter().next() {
                        cx.emit(PaneEvent::Reveal(item));
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &Find, w, cx| this.find(false, w, cx)))
            .on_action(cx.listener(|this, _: &Replace, w, cx| this.find(true, w, cx)))
            .on_action(cx.listener(|this, _: &FindInProject, w, cx| this.search_project(w, cx)))
            .on_action(cx.listener(|this, _: &ShowProofread, _, cx| {
                this.pane.update(cx, |_, cx| cx.emit(PaneEvent::ShowProofread))
            }))
            .on_action(cx.listener(|this, _: &text_input::Search, w, cx| this.find(false, w, cx)))
            .on_action(cx.listener(|this, _: &text_input::Replace, w, cx| match keymap::platform(cx) {
                Platform::Mac => this.search_project(w, cx),
                Platform::Other => this.find(true, w, cx),
            }))
            .on_action(cx.listener(|this, _: &FindNext, w, cx| Workspace::step_in_pane(&this.pane, true, w, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, w, cx| Workspace::step_in_pane(&this.pane, false, w, cx)))
            .on_action(cx.listener(|this, _: &ruqoku_editor::actions::ToggleWritingMode, _, cx| {
                this.pane.update(cx, |p, cx| p.toggle_mode(cx))
            }))
            .on_action(
                cx.listener(|this, _: &ToggleModeLock, _, cx| this.pane.update(cx, |p, cx| p.toggle_mode_lock(cx))),
            )
            .on_action(
                cx.listener(|this, _: &ToggleContinuous, w, cx| this.pane.update(cx, |p, cx| p.toggle_view(w, cx))),
            )
            .on_action(cx.listener(|this, _: &ViewCards, w, cx| {
                this.pane.update(cx, |p, cx| p.view_board(ViewKind::Cards, w, cx))
            }))
            .on_action(cx.listener(|this, _: &ViewOutline, w, cx| {
                this.pane.update(cx, |p, cx| p.view_board(ViewKind::Outline, w, cx))
            }))
            .on_action(cx.listener(|this, _: &GoBack, w, cx| this.pane.update(cx, |p, cx| p.go(false, w, cx))))
            .on_action(cx.listener(|this, _: &GoForward, w, cx| this.pane.update(cx, |p, cx| p.go(true, w, cx))))
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .child(self.pane.clone())
                    .when(window.is_window_active(), |d| d.child(self.notices.clone())),
            )
            .children(self.finder.as_ref().map(|(finder, _)| finder.clone()));
        let mut root = div().size_full();
        for action in &self.commands {
            root = root.on_boxed_action(&**action, |_, w, cx| main_only(w, cx));
        }
        root.child(content)
    }
}
