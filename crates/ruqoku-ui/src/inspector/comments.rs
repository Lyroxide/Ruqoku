use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, Hsla, MouseButton,
    ObjectFit, ParentElement, Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, Task, Window, div, img, prelude::*, px,
};

use ruqoku_core::comments::{self, Comment, Kind, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::links::Reach;
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::{Inspector, InspectorEvent, ink_when_picked, picked, word_button};
use crate::popup::{DropdownMenu, PopupMenuItem};
use crate::project::{LinkFrom, Thumb};
use crate::scale::TypeScale;
use crate::theme::{Chrome, NoteInk, chrome};
use crate::widgets;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CommentFilter {
    #[default]
    All,
    Open,
    Resolved,
}

impl CommentFilter {
    fn holds(self, c: &Comment) -> bool {
        match (self, c.done()) {
            (_, None) | (CommentFilter::All, _) => true,
            (CommentFilter::Open, Some(done)) => !done,
            (CommentFilter::Resolved, Some(done)) => done,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum KindFilter {
    #[default]
    Revision,
    Foreshadowing,
    Links,
    Illustrations,
}

impl KindFilter {
    const ALL: [KindFilter; 4] = [
        KindFilter::Revision,
        KindFilter::Foreshadowing,
        KindFilter::Links,
        KindFilter::Illustrations,
    ];

    fn of(kind: &Kind) -> KindFilter {
        match kind {
            Kind::Revision { .. } => KindFilter::Revision,
            Kind::Foreshadowing { .. } => KindFilter::Foreshadowing,
            Kind::Link(_) => KindFilter::Links,
            Kind::Illustration(_) => KindFilter::Illustrations,
        }
    }

    fn holds(self, c: &Comment) -> bool {
        KindFilter::of(&c.kind) == self
    }

    fn label_key(self) -> &'static str {
        match self {
            KindFilter::Revision => "inspector.kind_revision",
            KindFilter::Foreshadowing => "inspector.kind_foreshadowing",
            KindFilter::Links => "inspector.kind_links",
            KindFilter::Illustrations => "illustration.kind",
        }
    }

    fn icon(self) -> AssetIcon {
        match self {
            KindFilter::Revision => AssetIcon::PencilLine,
            KindFilter::Foreshadowing => AssetIcon::Sprout,
            KindFilter::Links => AssetIcon::Link,
            KindFilter::Illustrations => AssetIcon::Image,
        }
    }

    fn ink(self, c: &Chrome) -> NoteInk {
        match self {
            KindFilter::Revision => c.revision,
            KindFilter::Foreshadowing => c.foreshadowing,
            KindFilter::Links => c.link,
            KindFilter::Illustrations => c.illustration,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteAct {
    Edit,
    Resolve,
    Switch,
    Follow,
    Delete,
}

struct EditingComment {
    id: String,
    input: Entity<InputState>,
    _sub: Subscription,
}

#[derive(Default)]
pub(super) struct CommentsState {
    pub list: Vec<Comment>,
    pub of: Option<ItemId>,
    reading: Option<Task<()>>,
    filter: CommentFilter,
    kind: KindFilter,
    editing: Option<EditingComment>,
    active: Option<String>,
    scroll: ScrollHandle,
    turning: bool,
    /// Whether the keyboard goes to the notes once they are read.
    waiting: bool,
    focused: Option<(Stop, FocusHandle)>,
}

/// What the **Comments** command can give the keyboard to.
#[derive(Clone, PartialEq)]
enum Stop {
    Note(String),
    Kind(KindFilter),
}

impl CommentsState {
    pub(super) fn shows(&self, image: &ItemId) -> bool {
        self.list.iter().any(|c| matches!(&c.kind, Kind::Illustration(id) if id == image))
    }
}

impl Inspector {
    pub fn comments_list(&self) -> &[Comment] {
        &self.comments.list
    }

    /// Marks note `id` as the one at the caret, and turns the list to it.
    pub fn set_active_comment(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.comments.active != id {
            self.comments.active = id;
            self.turn_to_active();
            cx.notify();
        }
    }

    pub(crate) fn show_comment(&mut self, id: String, cx: &mut Context<Self>) {
        let CommentsState { list, filter, .. } = &mut self.comments;
        if !list.iter().any(|c| c.id == id && filter.holds(c)) {
            *filter = CommentFilter::All;
        }
        self.comments.active = Some(id);
        self.turn_to_active();
        cx.notify();
    }

    fn turn_to_active(&mut self) {
        let CommentsState { list, kind, active, turning, .. } = &mut self.comments;
        *turning = active.is_some();
        if let Some(c) = list.iter().find(|c| Some(&c.id) == active.as_ref()) {
            *kind = KindFilter::of(&c.kind);
        }
    }

    pub(super) fn reset_comments(&mut self) {
        self.comments.list.clear();
        self.comments.of = None;
        self.comments.reading = None;
        self.comments.editing = None;
        self.comments.turning = false;
        self.comments.scroll = ScrollHandle::new();
    }

    /// Gives the keyboard to the note at the caret, or else to the first one
    /// listed, or to the kind of note when there is none. While they are being
    /// read the inspector holds it.
    pub(crate) fn focus_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.comments.waiting = self.comments.of.as_ref() != self.one();
        if self.comments.waiting || self.visible_tab(cx) != InspectorTab::Comments {
            return self.focus.focus(window, cx);
        }
        let CommentsState { list, kind, filter, active, scroll, .. } = &self.comments;
        let listed: Vec<&Comment> = list.iter().filter(|c| kind.holds(c) && filter.holds(c)).collect();
        let at = listed.iter().position(|c| Some(&c.id) == active.as_ref()).unwrap_or(0);
        scroll.scroll_to_item(at);
        let stop = listed.get(at).map_or(Stop::Kind(*kind), |c| Stop::Note(c.id.clone()));
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        focus.focus(window, cx);
        self.comments.focused = Some((stop, focus));
        cx.notify();
    }

    fn pass_keyboard_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.comments.waiting) && self.focus.is_focused(window) {
            self.focus_comments(window, cx);
        }
    }

    fn focus_of(&self, stop: &Stop) -> Option<&FocusHandle> {
        self.comments.focused.as_ref().filter(|(at, _)| at == stop).map(|(_, focus)| focus)
    }

    pub(super) fn load_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let m = self.project.read(cx);
        let p = m.project();
        let Some(id) = self.one().filter(|id| p.is_document(id)).cloned() else {
            self.reset_comments();
            return;
        };
        if let Some(doc) = m.open_doc(&id) {
            self.comments.list = doc.read(cx).comments().to_vec();
            self.comments.of = Some(id);
            self.comments.reading = None;
            if let Some(ed) = &self.comments.editing
                && !self.comments.list.iter().any(|c| c.id == ed.id)
            {
                self.comments.editing = None;
            }
            if self.comments.turning {
                self.turn_to_active();
            }
            self.pass_keyboard_on(window, cx);
            cx.notify();
            return;
        }
        let file = p.comments_file(&id);
        let read = cx.background_spawn(async move { file.read() });
        self.comments.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| {
                if this.one() != Some(&id) {
                    return;
                }
                match result {
                    Ok(list) => {
                        this.comments.list = list;
                        this.comments.of = Some(id);
                        if this.comments.turning {
                            this.turn_to_active();
                        }
                        this.pass_keyboard_on(window, cx);
                        cx.notify();
                    }
                    Err(e) => this.read_failed(&e, cx),
                }
            });
        }));
    }

    fn toggle_comment_resolved(&mut self, comment_id: &str, cx: &mut Context<Self>) {
        let Some(item_id) = self.one().cloned() else { return };
        let next = match self.comments.list.iter().find(|c| c.id == comment_id) {
            Some(c) => c.done() != Some(true),
            None => return,
        };
        if let Some(doc) = self.project.read(cx).open_doc(&item_id).cloned() {
            doc.update(cx, |m, cx| {
                m.set_comment_done(comment_id, next, cx);
            });
            self.comments.list = doc.read(cx).comments().to_vec();
        } else {
            if let Some(c) = self.comments.list.iter_mut().find(|c| c.id == comment_id) {
                c.set_done(next);
            }
            let list = self.comments.list.clone();
            self.project.update(cx, |p, cx| p.save_comments(&item_id, &list, cx));
        }
        cx.notify();
    }

    fn switch_comment_kind(&mut self, comment_id: &str, cx: &mut Context<Self>) {
        let Some(item_id) = self.one().cloned() else { return };
        let Some(next) = self.comments.list.iter().find(|c| c.id == comment_id).and_then(|c| match c.kind {
            Kind::Revision { resolved } => Some(Kind::Foreshadowing { paid_off: resolved }),
            Kind::Foreshadowing { paid_off } => Some(Kind::Revision { resolved: paid_off }),
            Kind::Link(_) | Kind::Illustration(_) => None,
        }) else {
            return;
        };
        self.comments.kind = KindFilter::of(&next);
        if let Some(doc) = self.project.read(cx).open_doc(&item_id).cloned() {
            doc.update(cx, |m, cx| m.set_comment_kind(comment_id, next, cx));
            self.comments.list = doc.read(cx).comments().to_vec();
        } else {
            if let Some(c) = self.comments.list.iter_mut().find(|c| c.id == comment_id) {
                c.kind = next;
            }
            let list = self.comments.list.clone();
            self.project.update(cx, |p, cx| p.save_comments(&item_id, &list, cx));
        }
        cx.notify();
    }

    fn delete_comment(&mut self, comment_id: String, cx: &mut Context<Self>) {
        let Some(item_id) = self.one().cloned() else { return };
        if self.comments.editing.as_ref().is_some_and(|e| e.id == comment_id) {
            self.comments.editing = None;
        }
        if self.comments.active.as_deref() == Some(comment_id.as_str()) {
            self.comments.active = None;
        }
        if let Some(doc) = self.project.read(cx).open_doc(&item_id).cloned() {
            doc.update(cx, |m, cx| {
                m.remove_comment(&comment_id, cx);
            });
            self.comments.list = doc.read(cx).comments().to_vec();
        } else {
            self.comments.list.retain(|c| c.id != comment_id);
            let list = self.comments.list.clone();
            self.project.update(cx, |p, cx| p.save_comments(&item_id, &list, cx));
        }
        cx.notify();
    }

    fn start_edit_comment(&mut self, comment_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.comments.list.iter().find(|c| c.id == comment_id).map(|c| c.body.clone()) else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current));
        let sub = cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                this.commit_edit_comment(cx);
                // The field goes, and no shortcut would work from it.
                this.focus.focus(window, cx);
            }
            InputEvent::Blur => this.commit_edit_comment(cx),
            _ => {}
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.comments.editing = Some(EditingComment { id: comment_id, input, _sub: sub });
        cx.notify();
    }

    fn commit_edit_comment(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.comments.editing.take() else { return };
        let body = ed.input.read(cx).value().trim().to_string();
        if body.is_empty() {
            cx.notify();
            return;
        }
        let Some(item_id) = self.one().cloned() else {
            cx.notify();
            return;
        };
        if let Some(doc) = self.project.read(cx).open_doc(&item_id).cloned() {
            doc.update(cx, |m, cx| {
                m.update_comment(&ed.id, body.clone(), cx);
            });
            self.comments.list = doc.read(cx).comments().to_vec();
        } else {
            if let Some(c) = self.comments.list.iter_mut().find(|c| c.id == ed.id) {
                c.body = body;
            }
            comments::sort_comments(&mut self.comments.list);
            let list = self.comments.list.clone();
            self.project.update(cx, |p, cx| p.save_comments(&item_id, &list, cx));
        }
        cx.notify();
    }

    pub(super) fn finish_edit_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.comments.editing else { return };
        let Some(id) = self.one().filter(|id| self.project.read(cx).project().item(id).is_some()).cloned() else {
            return;
        };
        let focused = ed.input.read(cx).focus_handle(cx).is_focused(window);
        self.commit_edit_comment(cx);
        self.save_comments_now(&id, cx);
        if focused {
            // The field goes, and no shortcut would work from it.
            self.focus.focus(window, cx);
        }
    }

    fn save_comments_now(&self, id: &ItemId, cx: &App) {
        let m = self.project.read(cx);
        if let Some(doc) = m.open_doc(id) {
            m.project().save_comments(id, doc.read(cx).comments());
        }
    }

    fn cancel_edit_comment(&mut self, cx: &mut Context<Self>) {
        if self.comments.editing.take().is_some() {
            cx.notify();
        }
    }

    fn jump_to_comment(&mut self, id: String, range: Range<Pos>, cx: &mut Context<Self>) {
        let Some(item) = self.one().cloned() else { return };
        self.comments.active = Some(id.clone());
        cx.emit(InspectorEvent::JumpComment { item, comment_id: id, range });
        cx.notify();
    }

    fn do_with_note(&mut self, id: &str, act: NoteAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            NoteAct::Edit => self.start_edit_comment(id.to_string(), window, cx),
            NoteAct::Resolve => self.toggle_comment_resolved(id, cx),
            NoteAct::Switch => self.switch_comment_kind(id, cx),
            NoteAct::Follow => {
                if let Some(target) = self.comments.list.iter().find(|c| c.id == id).and_then(Comment::target) {
                    cx.emit(InspectorEvent::Follow(target.clone()));
                }
            }
            NoteAct::Delete => self.delete_comment(id.to_string(), cx),
        }
    }

    pub(super) fn render_comments(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let document = self.one().filter(|id| self.project.read(cx).project().is_document(id)).cloned();
        let Some(item_id) = document else {
            return super::note(lang.t("inspector.no_comments_here"), &c);
        };
        let (kind, filter) = (self.comments.kind, self.comments.filter);
        let of_kind: Vec<Comment> = self.comments.list.iter().filter(|cm| kind.holds(cm)).cloned().collect();
        let visible: Vec<&Comment> = of_kind.iter().filter(|cm| filter.holds(cm)).collect();
        if self.comments.turning
            && let Some(at) = visible.iter().position(|cm| Some(&cm.id) == self.comments.active.as_ref())
        {
            self.comments.scroll.scroll_to_item(at);
            self.comments.turning = false;
        }
        let arriving: Arc<[LinkFrom]> = match kind {
            KindFilter::Foreshadowing => self.project.update(cx, |m, cx| m.links_arriving(&item_id, cx)),
            _ => Arc::from([]),
        };

        let mut list = div()
            .id("inspector-comments")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.comments.scroll)
            .px(px(16.0))
            .pb(px(24.0))
            .flex()
            .flex_col()
            .gap(px(8.0));
        for (i, cm) in visible.iter().enumerate() {
            list = list.child(self.note_entry(i, cm, &arriving, &c, cx));
        }
        if visible.is_empty() {
            // The live shortcut, as the writer may have changed it; the
            // command's name where it has none.
            let (action, name, empty) = match kind {
                KindFilter::Links => ("ruqoku::AddLink", "cmd.add_link", "inspector.no_links"),
                KindFilter::Illustrations => {
                    ("ruqoku::InsertIllustration", "cmd.insert_illustration", "illustration.none")
                }
                KindFilter::Foreshadowing => ("rq_editor::AddComment", "cmd.add_comment", "inspector.no_foreshadowing"),
                KindFilter::Revision => ("rq_editor::AddComment", "cmd.add_comment", "inspector.no_comments"),
            };
            let key = widgets::shortcut_label(cx, action).unwrap_or_else(|| lang.t(name));
            let msg = if of_kind.is_empty() {
                lang.t_args(empty, &[("key", key.as_str())])
            } else {
                lang.t("inspector.no_comments_filtered")
            };
            list = list
                .child(div().flex_none().py(px(4.0)).ui_body().line_height(px(24.0)).text_color(c.muted).child(msg));
        }
        if matches!(kind, KindFilter::Revision | KindFilter::Foreshadowing) {
            list = list.child(
                div().flex_none().flex().ml(px(-6.0)).child(
                    widgets::tool("comment-add")
                        .debug_selector(|| "comment-add".into())
                        .with_size(px(20.0))
                        .h(px(28.0))
                        .px(px(6.0))
                        .icon(IconName::Plus)
                        .text_color(c.muted)
                        .accessibility_label(lang.t("cmd.add_comment"))
                        .child(div().ui_body().child(lang.t("cmd.add_comment")))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(InspectorEvent::AddComment(item_id.clone()));
                        })),
                ),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.note_filters(&of_kind, &c, cx))
            .child(list)
            .into_any_element()
    }

    fn note_filters(&self, of_kind: &[Comment], c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let kind = self.comments.kind;
        let mut kinds = div().flex().flex_wrap().items_center().gap(px(5.0));
        for which in KindFilter::ALL {
            let count = self.comments.list.iter().filter(|cm| which.holds(cm)).count();
            let press = cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx| {
                this.comments.kind = which;
                this.comments.scroll = ScrollHandle::new();
                cx.notify();
            });
            let focus = self.focus_of(&Stop::Kind(which));
            kinds = kinds.child(kind_chip(which, count, kind == which, focus, cx, press));
        }
        let names = match kind {
            KindFilter::Revision => Some(("inspector.comments_open", "inspector.comments_resolved")),
            KindFilter::Foreshadowing => Some(("inspector.foreshadowing_open", "inspector.comments_paid_off")),
            KindFilter::Links | KindFilter::Illustrations => None,
        };
        let states = names.map(|(open, done)| {
            let mut track = widgets::segment_track(c);
            for (which, name) in [
                (CommentFilter::All, "inspector.comments_all"),
                (CommentFilter::Open, open),
                (CommentFilter::Resolved, done),
            ] {
                let count = i18n::format_int(of_kind.iter().filter(|cm| which.holds(cm)).count());
                let chosen = self.comments.filter == which;
                let name = lang.t(name);
                let button = widgets::button(SharedString::from(format!("comment-filter-{which:?}")))
                    .debug_selector(move || format!("state-filter-{which:?}"))
                    .px(px(10.0))
                    .toggled(chosen)
                    .accessibility_label(format!("{name} ({count})"))
                    .child(div().ui_small().child(format!("{name} {count}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.comments.filter = which;
                        cx.notify();
                    }));
                track = track.child(widgets::segment(button, chosen, cx).h(px(24.0)));
            }
            div().flex().child(track)
        });
        div()
            .flex_none()
            .px(px(16.0))
            .pt(px(14.0))
            .pb(px(10.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kinds)
            .children(states)
    }

    fn note_entry(
        &mut self,
        i: usize,
        cm: &Comment,
        arriving: &[LinkFrom],
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lang = cx.lang();
        let active = self.comments.active.as_deref() == Some(cm.id.as_str());
        let resolved = cm.done() == Some(true);
        let on = if active { ink_when_picked(c) } else { c.clone() };
        let para = i18n::format_int(cm.start.para + 1);
        let quote = match cm.quote.as_str() {
            "" => lang.t("inspector.comment_empty_line"),
            quote => quoted(quote, lang),
        };
        let kind_label = match cm.kind {
            Kind::Revision { .. } => lang.t("comment.kind_revision"),
            Kind::Foreshadowing { .. } => lang.t("comment.kind_foreshadowing"),
            Kind::Link(_) => lang.t("inspector.link"),
            Kind::Illustration(_) => lang.t("illustration.kind"),
        };
        let said = match cm.body.as_str() {
            "" => format!("{kind_label} P{para} {quote}"),
            body => format!("{kind_label} P{para} {quote}: {body}"),
        };
        let place = lang.t_args("inspector.note_place", &[("n", &para), ("when", &lang.format_timestamp(cm.created))]);
        let fill = if resolved { c.faint } else { KindFilter::of(&cm.kind).ink(c).line };
        let group = SharedString::from(format!("comment-{}", cm.id));
        let ink = on.fg;
        let quote = div()
            .ui_small()
            .line_height(px(23.0))
            .text_color(on.muted)
            .group_hover(group.clone(), move |d| d.text_color(ink).underline())
            .line_clamp(3)
            .child(quote);
        let ends = match &cm.kind {
            Kind::Illustration(id) => Some(self.illustration(id, &on, cx)),
            Kind::Link(target) => Some(self.link_end(target, i, &on, cx)),
            Kind::Foreshadowing { .. } => Some(self.payoffs(cm, arriving, i, &on, cx)),
            Kind::Revision { .. } => None,
        };
        let badge = resolved.then(|| {
            let badge = match cm.kind {
                Kind::Foreshadowing { .. } => "inspector.paid_off_badge",
                _ => "inspector.comment_done_badge",
            };
            div()
                .flex_none()
                .px(px(6.0))
                .border_1()
                .border_color(on.border)
                .rounded(px(widgets::CONTROL_RADIUS))
                .ui_small()
                .line_height(px(20.0))
                .text_color(on.muted)
                .child(lang.t(badge))
        });
        let (jump_id, jump_range) = (cm.id.clone(), cm.range());
        div()
            .id(group.clone())
            .group(group)
            .debug_selector(move || format!("comment-card-{i}"))
            .role(Role::Button)
            .aria_label(said)
            .aria_selected(active)
            .tab_index(0)
            .when_some(self.focus_of(&Stop::Note(cm.id.clone())), |d, focus| d.track_focus(focus))
            .mx(px(-6.0))
            .px(px(6.0))
            .pt(px(4.0))
            .pb(px(10.0))
            .flex_none()
            .flex()
            .items_start()
            .gap(px(8.0))
            .rounded(px(1.0))
            .border_b_1()
            .border_color(c.border_faint)
            .cursor_pointer()
            .when(active, |d| picked(d, c))
            .focus_visible(|d| d.border_1().px(px(5.0)).pt(px(3.0)).border_color(c.accent))
            .tooltip(move |w, cx| widgets::tooltip(place.clone(), cx).build(w, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.jump_to_comment(jump_id.clone(), jump_range.clone(), cx);
            }))
            .child(number(i, fill, c))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.0))
                    .child(quote)
                    .children(self.note_body(cm, &on, cx))
                    .children(ends)
                    .children(badge),
            )
            .child(self.note_menu(i, cm, cx))
    }

    fn note_body(&self, cm: &Comment, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(editing) = self.comments.editing.as_ref().filter(|e| e.id == cm.id) {
            return Some(
                div()
                    .w_full()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_action(cx.listener(|this, _: &Escape, window, cx| {
                        this.cancel_edit_comment(cx);
                        this.focus.focus(window, cx);
                    }))
                    .child(
                        widgets::input(&editing.input)
                            .face(Typeface::Pencil, cx)
                            .aria_label(cx.t(edit_label(&cm.kind))),
                    )
                    .into_any_element(),
            );
        }
        let ink = if cm.done() == Some(true) { c.muted } else { c.fg };
        (!cm.body.is_empty()).then(|| {
            div()
                .w_full()
                .face(Typeface::Pencil, cx)
                .ui_list()
                .line_height(px(28.0))
                .text_color(ink)
                .child(cm.body.clone())
                .into_any_element()
        })
    }

    fn note_menu(&self, i: usize, cm: &Comment, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tip = cx.t("inspector.memo_menu");
        let (id, kind, weak) = (cm.id.clone(), cm.kind.clone(), cx.weak_entity());
        let button = widgets::mini_icon("comment-menu")
            .debug_selector(move || format!("comment-menu-{i}"))
            .icon(AssetIcon::Ellipsis)
            .accessibility_label(tip.clone())
            .dropdown_menu(move |menu, _, cx| {
                let item = |key: &str, act: NoteAct| {
                    let (weak, id) = (weak.clone(), id.clone());
                    PopupMenuItem::new(cx.t(key)).on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.do_with_note(&id, act, window, cx));
                    })
                };
                let edit = item(edit_label(&kind), NoteAct::Edit);
                let delete = item("inspector.delete", NoteAct::Delete).danger();
                match kind {
                    Kind::Revision { resolved } => menu
                        .item(edit)
                        .item(item(
                            if resolved { "inspector.reopen_comment" } else { "inspector.resolve_comment" },
                            NoteAct::Resolve,
                        ))
                        .item(item("inspector.to_foreshadowing", NoteAct::Switch))
                        .separator()
                        .item(delete),
                    Kind::Foreshadowing { paid_off } => menu
                        .item(edit)
                        .item(item(
                            if paid_off { "inspector.reopen_foreshadowing" } else { "inspector.pay_off" },
                            NoteAct::Resolve,
                        ))
                        .item(item("inspector.to_revision", NoteAct::Switch))
                        .separator()
                        .item(delete),
                    Kind::Link(_) => {
                        menu.item(item("inspector.follow_link", NoteAct::Follow)).item(edit).separator().item(delete)
                    }
                    Kind::Illustration(_) => {
                        menu.item(edit).separator().item(item("illustration.remove", NoteAct::Delete).danger())
                    }
                }
            });
        div()
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(widgets::tip("comment-menu", button, tip))
    }

    fn illustration(&self, id: &ItemId, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let warning = |message: String| div().ui_small().text_color(c.warning).child(message).into_any_element();
        if p.in_trash(id) {
            let title = p.item(id).map(|it| display_title(it, lang)).unwrap_or_default();
            return warning(lang.t_args("link.trashed", &[("title", &title)]));
        }
        match self.project.update(cx, |m, cx| m.thumb(id, cx)) {
            Some(Thumb::Ready(path)) => {
                let picture = img(path).grayscale(c.eink).object_fit(ObjectFit::Contain);
                picture.w_full().h(px(128.0)).into_any_element()
            }
            Some(Thumb::Pending) => div().w_full().h(px(128.0)).bg(c.track).into_any_element(),
            Some(Thumb::Failed(err)) => warning(err.message(lang)),
            None => warning(lang.t("image.missing")),
        }
    }

    fn link_end(&mut self, target: &Target, i: usize, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (reach, note) = self.project.update(cx, |m, cx| m.end_of(target, cx));
        let p = self.project.read(cx).project();
        let title = p.item(target.doc()).map(|it| display_title(it, lang)).unwrap_or_default();
        let text = match reach {
            Reach::Whole => match &note {
                Some(n) => {
                    let quote = quoted(&n.quote, lang);
                    lang.t_args("link.to_note", &[("quote", &quote), ("title", &title)])
                }
                None => title,
            },
            Reach::Trashed => lang.t_args("link.trashed", &[("title", &title)]),
            Reach::Gone => lang.t("link.gone"),
        };
        let (icon, ink) =
            if reach.is_broken() { (AssetIcon::Unlink, c.warning) } else { (AssetIcon::Link, c.accent_text) };
        let to = target.clone();
        way(format!("comment-follow-{i}"), icon, text, ink, c)
            .aria_description(lang.t("inspector.follow_link"))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Follow(to.clone()))))
            .into_any_element()
    }

    fn payoffs(
        &mut self,
        cm: &Comment,
        arriving: &[LinkFrom],
        i: usize,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        let links: Vec<&LinkFrom> =
            arriving.iter().filter(|t| t.link.target().and_then(Target::note) == Some(cm.id.as_str())).collect();
        let p = self.project.read(cx).project();
        let titles: Vec<String> =
            links.iter().map(|t| p.item(&t.doc).map(|it| display_title(it, lang)).unwrap_or_default()).collect();
        let mut rows = div()
            .id(SharedString::from(format!("comment-payoffs-{i}")))
            .debug_selector(move || format!("comment-payoffs-{i}"))
            .role(Role::Group)
            .aria_label(format!("{} {}", lang.t("inspector.payoffs"), i18n::format_int(links.len())))
            .w_full()
            .flex()
            .flex_col()
            .items_start()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (k, (t, title)) in links.iter().zip(&titles).enumerate() {
            let quote = quoted(&t.link.quote, lang);
            let text = lang.t_args("inspector.payoff_at", &[("title", title), ("quote", &quote)]);
            let target = Target::Note { doc: t.doc.clone(), note: t.link.id.clone() };
            rows = rows.child(
                way(format!("payoff-{i}-{k}"), AssetIcon::CornerDownLeft, text, c.accent_text, c)
                    .aria_label(format!("{quote}　{title}"))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Follow(target.clone())))),
            );
        }
        let waiting = links.is_empty() && cm.done() != Some(true);
        let id = cm.id.clone();
        rows.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .when(waiting, |d| {
                    d.child(div().min_w_0().ui_small().text_color(c.muted).child(lang.t("inspector.no_payoffs")))
                })
                .child(
                    word_button(SharedString::from(format!("note-follow-{i}")), lang.t("inspector.follow_thread"), c)
                        .debug_selector(move || format!("note-follow-{i}"))
                        .aria_description(lang.t("inspector.follow_thread_tip"))
                        .when(!waiting, |d| d.ml(px(-6.0)))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Thread(id.clone())))),
                ),
        )
        .into_any_element()
    }
}

fn edit_label(kind: &Kind) -> &'static str {
    match kind {
        Kind::Illustration(_) => "illustration.edit_alt",
        _ => "inspector.edit_comment",
    }
}

pub(super) fn number(i: usize, fill: Hsla, c: &Chrome) -> Div {
    div()
        .flex_none()
        .mt(px(2.0))
        .size(px(21.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .ui_count()
        .line_height(px(21.0))
        .bg(fill)
        .text_color(if c.dark || c.eink { c.bg } else { gpui_kit::white() })
        .child((i + 1).to_string())
}

pub(super) fn way(id: String, icon: AssetIcon, text: String, ink: Hsla, c: &Chrome) -> Stateful<Div> {
    let (selector, accent) = (id.clone(), c.accent);
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(text.clone())
        .tab_index(0)
        .max_w_full()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(5.0))
        .py(px(2.0))
        .rounded(px(2.0))
        .cursor_pointer()
        .ui_small()
        .line_height(px(22.0))
        .text_color(ink)
        .hover(|d| d.underline())
        .focus_visible(move |d| d.underline().text_decoration_color(accent))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().h(px(22.0)).flex_none().flex().items_center().child(Icon::new(icon).size(px(14.0))))
        .child(div().min_w_0().child(text))
}

fn kind_chip(
    which: KindFilter,
    count: usize,
    chosen: bool,
    focus: Option<&FocusHandle>,
    cx: &App,
    press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let c = chrome(cx);
    let name = cx.t(which.label_key());
    let (fill, hover, ink) = match (chosen, c.eink) {
        (true, false) => (c.selected, c.selected_hover, c.selected_ink),
        (true, true) => (c.hover, c.hover, c.fg),
        (false, _) => (c.selected.opacity(0.0), c.hover, c.muted),
    };
    let edge = match (chosen, c.eink) {
        (true, true) => Some(c.fg),
        (true, false) => None,
        (false, _) => Some(c.border),
    };
    let look = ButtonCustomVariant::new(cx)
        .color(fill)
        .foreground(ink)
        .hover(hover)
        .hover_foreground(if chosen { ink } else { c.fg })
        .active(if chosen { fill } else { c.hover });
    let count = i18n::format_int(count);
    let button = widgets::button(SharedString::from(format!("comment-kind-{which:?}")))
        .debug_selector(move || format!("kind-filter-{which:?}"))
        .custom(look)
        .with_size(px(20.0))
        .h(px(if edge.is_some() { 23.0 } else { 25.0 }))
        .px(px(8.0))
        .gap(px(4.0))
        .icon(which.icon())
        .accessibility_label(format!("{name} ({count})"))
        .child(div().ui_small().child(format!("{name} {count}")))
        .selected(chosen)
        .toggled(chosen)
        .when_some(focus, |button, focus| button.track_focus(focus))
        .on_click(press);
    // A button takes its edge away under the pointer, so it has none itself.
    div()
        .flex_none()
        .rounded(px(widgets::CONTROL_RADIUS))
        .when_some(edge, |d, edge| d.border_1().border_color(edge))
        .child(button)
}

/// `text` in the quotation marks of `lang`.
pub fn quoted(text: &str, lang: Lang) -> String {
    match lang {
        Lang::Ja => format!("「{text}」"),
        Lang::En => format!("“{text}”"),
    }
}

#[cfg(test)]
mod tests {
    use ruqoku_core::doc::Document;

    use super::*;

    #[test]
    fn a_link_is_neither_open_nor_done_and_is_always_listed() {
        let doc = Document::from_plain("石段は百十八段");
        let note = |kind: Kind| Comment::new(&doc, Pos::new(0, 0)..Pos::new(0, 6), kind, String::new());
        let link = note(Kind::Link(Target::Document(ItemId::generate())));
        let done = note(Kind::Revision { resolved: true });
        for filter in [CommentFilter::All, CommentFilter::Open, CommentFilter::Resolved] {
            assert!(filter.holds(&link));
        }
        assert!(CommentFilter::Resolved.holds(&done) && !CommentFilter::Open.holds(&done));
        assert!(KindFilter::Links.holds(&link) && !KindFilter::Revision.holds(&link));
    }
}
