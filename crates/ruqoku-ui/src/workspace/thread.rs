//! Following one piece of foreshadowing: the passage that plants it and the
//! passage that pays it off, side by side in place of the panes. The panes
//! wait undrawn and are as they were once the thread is let go, which going
//! anywhere else does as well.

mod ends;
mod passage;
mod view;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EntityId, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Styled, Subscription, Window, canvas, div,
};

use ruqoku_core::collections::Subject;
use ruqoku_core::doc::Pos;
use ruqoku_core::project::ItemId;
use ruqoku_core::workspace::ViewKind;
use ruqoku_editor::actions::ToggleWritingMode;
use ruqoku_editor::{Translate, ViewSelection};

use self::view::{Look, ThreadEvent, ThreadView};
use super::Workspace;
use crate::actions::*;
use crate::widgets;

pub(super) struct Following {
    view: Entity<ThreadView>,
    /// Where the keys were before, and whether that was in the active pane.
    before: Option<FocusHandle>,
    in_pane: bool,
    /// What the panes were on, and after how many changes to the texts.
    left: Whereabouts,
    edits: u64,
    _sub: Subscription,
}

/// What the panes are on. Once it differs the writer went somewhere, from
/// whichever part of the window.
#[derive(Clone, Debug, PartialEq)]
struct Whereabouts {
    active: usize,
    panes: Vec<PaneOn>,
}

#[derive(Clone, Debug, PartialEq)]
struct PaneOn {
    pane: EntityId,
    subject: Option<Subject>,
    view: Option<ViewKind>,
    /// None while the text is being read.
    selected: Option<ViewSelection>,
}

impl PaneOn {
    fn is_as(&self, before: &PaneOn) -> bool {
        let selected = match (self.selected, before.selected) {
            (Some(now), Some(then)) => now == then,
            _ => true,
        };
        selected && self.pane == before.pane && self.subject == before.subject && self.view == before.view
    }
}

impl Whereabouts {
    fn are_as(&self, before: &Whereabouts) -> bool {
        self.active == before.active
            && self.panes.len() == before.panes.len()
            && self.panes.iter().zip(&before.panes).all(|(now, then)| now.is_as(then))
    }

    /// Takes the carets from `now` in the panes that are on the same text. They
    /// move along with it when it is changed in another window.
    fn carry_carets(&mut self, now: &Whereabouts) {
        for (then, now) in self.panes.iter_mut().zip(&now.panes) {
            if then.pane == now.pane && then.subject == now.subject {
                then.selected = now.selected;
            }
        }
    }
}

/// Closes the thread before each of these commands, which are about the text
/// in the pane or go somewhere from it.
macro_rules! leaving {
    ($root:expr, $cx:expr, $($command:ty),+ $(,)?) => {{
        let root = $root;
        $(let root = root.capture_action($cx.listener(|ws: &mut Workspace, _: &$command, window, cx| {
            ws.leave_thread(window, cx);
        }));)+
        root
    }};
}

impl Workspace {
    /// The foreshadowing note followed, if one is.
    pub(super) fn following(&self, cx: &App) -> Option<String> {
        self.thread.as_ref().map(|t| t.view.read(cx).id().to_string())
    }

    /// The view that shows the thread followed, in place of the panes.
    pub(super) fn thread_view(&self) -> Option<&Entity<ThreadView>> {
        self.thread.as_ref().map(|t| &t.view)
    }

    /// The documents of the two ends, and what of each is in view.
    pub(super) fn thread_in_view(&self, cx: &App) -> Option<Vec<(ItemId, Pos, Pos)>> {
        self.thread.as_ref().map(|t| t.view.read(cx).in_view(cx))
    }

    /// Shows both ends of a piece of foreshadowing. Asked for the one shown
    /// already, it goes back to the panes.
    pub(super) fn open_thread(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.following(cx).as_deref() == Some(id) {
            self.leave_thread(window, cx);
            return;
        }
        if !view::threads(&self.project, cx).iter().any(|t| t.id() == id) {
            return;
        }
        self.leave_for_chrome(window, cx);
        self.trace_kept(None, cx);
        if let Some(t) = &self.thread {
            let view = t.view.clone();
            return view.update(cx, |v, cx| v.follow(id.to_string(), window, cx));
        }
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let before = window.focused(cx);
        let in_pane = pane.read(cx).pane_focused(window, cx);
        let (look, left) = (self.thread_look(cx), self.whereabouts(cx));
        let project = self.project.clone();
        let view = cx.new(|cx| ThreadView::new(project, id.to_string(), look, window, cx));
        let sub = cx.subscribe_in(&view, window, Self::on_thread_event);
        view.read(cx).focus_handle(cx).focus(window, cx);
        self.thread = Some(Following { view, before, in_pane, left, edits: 0, _sub: sub });
        cx.notify();
    }

    /// Follows the foreshadowing at the caret, from the passage that plants it
    /// or from one that pays it off.
    pub(super) fn follow_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.thread_at_caret(cx) {
            Some(id) => self.open_thread(&id, window, cx),
            None => {
                let msg = cx.t("thread.none_here");
                self.notices.update(cx, |n, cx| n.text(msg, cx));
            }
        }
    }

    fn thread_at_caret(&self, cx: &mut Context<Self>) -> Option<String> {
        let here: Vec<String> = {
            let editor = self.active_pane().read(cx).editor()?.read(cx);
            let caret = editor.selection().head;
            let notes = editor.source(caret.src).read(cx).comments();
            notes.iter().filter(|c| c.contains_pos(caret.pos)).map(|c| c.id.clone()).collect()
        };
        let threads = view::threads(&self.project, cx);
        here.iter().find_map(|note| ends::thread_of(&threads, note)).map(|t| t.id().to_string())
    }

    /// Lets the thread go, and gives the keys back to where they were if they
    /// are in it. False when none was followed.
    pub(super) fn leave_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.thread.take() else { return false };
        if t.view.read(cx).has_keys(window, cx) {
            let there = |keys: &FocusHandle| {
                if t.in_pane { self.whereabouts(cx).are_as(&t.left) } else { self.focus.contains(keys, window) }
            };
            match t.before.as_ref().filter(|keys| there(keys)) {
                Some(keys) => keys.focus(window, cx),
                None => self.restore_focus(window, cx),
            }
        }
        cx.notify();
        true
    }

    /// Gives the keys to the thread followed. False when there is none.
    pub(super) fn focus_thread(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(t) = &self.thread else { return false };
        t.view.read(cx).focus_handle(cx).focus(window, cx);
        true
    }

    /// Lets the thread go once the writer went elsewhere.
    pub(super) fn check_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.thread.is_none() {
            return;
        }
        let (look, now) = (self.thread_look(cx), self.whereabouts(cx));
        let Some(t) = &mut self.thread else { return };
        let (edits, given) = (t.view.read(cx).edits(), t.view.read(cx).given());
        if t.edits != edits {
            t.edits = edits;
            t.left.carry_carets(&now);
        }
        let moved = self.focus_mode.is_some() || !now.are_as(&t.left);
        let keys_in_pane = self.panes().iter().any(|p| {
            let pane = p.read(cx);
            pane.pane_focused(window, cx) || pane.focus_handle(cx).is_focused(window)
        });
        // The tools over the page give the pane the keys when they turn it to
        // the other direction, which the thread follows.
        if moved || (keys_in_pane && given == look) {
            self.leave_thread(window, cx);
            // This is asked while the window is drawn. The band hears of it
            // after that.
            cx.defer_in(window, |_, _, cx| cx.notify());
        } else if keys_in_pane {
            self.focus_thread(window, cx);
        }
    }

    /// The two ends, where the panes stand otherwise.
    pub(super) fn render_thread(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = self.thread.as_ref()?.view.clone();
        let look = self.thread_look(cx);
        view.update(cx, |v, cx| v.set_look(look, cx));
        // The pane has a place among what takes the keys even now. A command
        // sent to it from the tools over the page would be lost otherwise.
        let pane = self.active_pane().read(cx);
        let keys = pane.content_focus(cx).unwrap_or_else(|| pane.focus_handle(cx));
        let stand_in = canvas(move |_, window, cx| window.set_focus_handle(&keys, cx), |_, _, _, _| {});
        let area = div().flex_1().min_w_0().h_full().relative();
        Some(area.child(stand_in.absolute().size_0()).child(view).into_any_element())
    }

    /// Has the commands that are about the panes close the thread first.
    pub(super) fn leaving_thread(&self, root: Div, cx: &Context<Self>) -> Div {
        if self.thread.is_none() {
            return root;
        }
        let root = root.capture_action(cx.listener(|ws, _: &ToggleWritingMode, window, cx| {
            if ws.active_pane().read(cx).mode(cx).is_some() {
                ws.with_active(window, cx, |p, _, cx| p.toggle_mode(cx));
                cx.stop_propagation();
                cx.notify();
            }
        }));
        leaving!(
            root,
            cx,
            GoBack,
            GoForward,
            PreviousDocument,
            NextDocument,
            FindNext,
            FindPrevious,
            NextWarning,
            SplitAtCaret,
            SplitWithTitle,
            Merge,
            InsertName,
            AddLink,
            InsertIllustration,
            ToggleContinuous,
            ViewCards,
            ViewOutline,
        )
    }

    fn on_thread_event(
        &mut self,
        view: &Entity<ThreadView>,
        ev: &ThreadEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.thread.as_ref().is_none_or(|t| t.view != *view) {
            return;
        }
        match ev {
            ThreadEvent::Turned => cx.notify(),
            ThreadEvent::Looked => self.band_looked(cx),
            ThreadEvent::Close => {
                self.leave_thread(window, cx);
            }
            ThreadEvent::GoTo { doc, note } => {
                self.leave_thread(window, cx);
                self.go_to_note(doc, note, window, cx);
            }
            ThreadEvent::Select { doc, range } => {
                self.leave_thread(window, cx);
                self.select_text(doc, range.clone(), window, cx);
            }
            ThreadEvent::Choose => {
                self.leave_thread(window, cx);
                let keys = widgets::shortcut_label(cx, "ruqoku::AddLink");
                let keys = keys.map(|k| cx.t_args("thread.keys", &[("keys", &k)])).unwrap_or_default();
                let msg = cx.t_args("thread.how", &[("keys", &keys)]);
                self.notices.update(cx, |n, cx| n.text(msg, cx));
            }
        }
    }

    /// The direction the text of the band runs in, and the size of the text in
    /// the active pane.
    fn thread_look(&mut self, cx: &App) -> Look {
        let mode = self.binding(cx);
        Look { mode, zoom: self.active_pane().read(cx).layout_state().zoom }
    }

    fn whereabouts(&self, cx: &App) -> Whereabouts {
        let on = |pane: Entity<crate::pane::Pane>| {
            let p = pane.read(cx);
            PaneOn { pane: pane.entity_id(), subject: p.pane_subject(), view: p.view_kind(), selected: p.selection(cx) }
        };
        Whereabouts { active: self.active, panes: self.panes().into_iter().map(on).collect() }
    }
}

#[cfg(test)]
mod tests {
    use ruqoku_editor::DocPos;

    use super::*;

    fn on(subject: &ItemId, selected: Option<usize>) -> Whereabouts {
        let selected = selected.map(|para| ViewSelection::caret(DocPos::new(0, Pos::new(para, 0))));
        let pane = PaneOn {
            pane: EntityId::from(1u64),
            subject: Some(Subject::Items(vec![subject.clone()])),
            view: Some(ViewKind::Editor),
            selected,
        };
        Whereabouts { active: 0, panes: vec![pane] }
    }

    #[test]
    fn a_pane_that_moved_or_shows_another_text_is_elsewhere() {
        let (here, there) = (ItemId::generate(), ItemId::generate());
        let before = on(&here, Some(3));
        assert!(on(&here, Some(3)).are_as(&before));
        assert!(!on(&here, Some(4)).are_as(&before), "the caret went");
        assert!(!on(&there, Some(3)).are_as(&before), "another text");
        assert!(on(&here, None).are_as(&before), "a text being read again has no caret yet");
        assert!(!Whereabouts { active: 1, ..before.clone() }.are_as(&before));
        assert!(!Whereabouts { panes: Vec::new(), ..before.clone() }.are_as(&before));
    }

    #[test]
    fn a_caret_that_moved_with_its_text_went_nowhere() {
        let (here, there) = (ItemId::generate(), ItemId::generate());
        let mut before = on(&here, Some(3));
        before.carry_carets(&on(&here, Some(5)));
        assert!(on(&here, Some(5)).are_as(&before));
        before.carry_carets(&on(&there, Some(6)));
        assert!(!on(&there, Some(6)).are_as(&before), "another text is still elsewhere");
    }
}
