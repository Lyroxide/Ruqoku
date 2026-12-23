use std::ops::Range;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, MouseButton, ObjectFit, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, Window, div, img, prelude::*, px,
};

use ruqoku_core::comments::{self, Comment, Kind, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::links::Reach;
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::{EditorConfig, Translate, note_ink};

use super::{Inspector, InspectorEvent};
use crate::project::{LinkFrom, Thumb};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CommentFilter {
    #[default]
    All,
    Open,
    Resolved,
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
    pub active: Option<String>,
}

impl Inspector {
    pub fn comments_list(&self) -> &[Comment] {
        &self.comments.list
    }

    /// Marks note `id` as the one at the caret, listing its kind.
    pub fn set_active_comment(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.comments.active != id {
            if let Some(c) = id.as_ref().and_then(|id| self.comments.list.iter().find(|c| c.id == *id)) {
                self.comments.kind = KindFilter::of(&c.kind);
            }
            self.comments.active = id;
            cx.notify();
        }
    }

    pub(super) fn reset_comments(&mut self) {
        self.comments.list.clear();
        self.comments.of = None;
        self.comments.reading = None;
        self.comments.editing = None;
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
            cx.notify();
            return;
        }
        let file = p.comments_file(&id);
        let read = cx.background_spawn(async move { file.read() });
        self.comments.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                if this.one() != Some(&id) {
                    return;
                }
                match result {
                    Ok(list) => {
                        this.comments.list = list;
                        this.comments.of = Some(id);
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
        let sub = cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::PressEnter { .. } | InputEvent::Blur => this.commit_edit_comment(cx),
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

    pub(super) fn render_comments(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(item_id) = self.one().cloned() else {
            return super::note(lang.t("inspector.no_comments_here"), &c);
        };
        if !self.project.read(cx).project().is_document(&item_id) {
            return super::note(lang.t("inspector.no_comments_here"), &c);
        }
        let colors = *cx.global::<EditorConfig>().colors();

        let total = self.comments.list.len();
        let kind = self.comments.kind;
        let of_kind: Vec<&Comment> = self.comments.list.iter().filter(|cm| kind.holds(cm)).collect();
        let open_count = of_kind.iter().filter(|cm| cm.done() == Some(false)).count();
        let done_count = of_kind.iter().filter(|cm| cm.done() == Some(true)).count();

        let kind_pill = |which: KindFilter, cx: &mut Context<Self>| {
            let count = self.comments.list.iter().filter(|cm| which.holds(cm)).count();
            widgets::button(SharedString::from(format!("comment-kind-{which:?}")))
                .debug_selector(move || format!("kind-filter-{which:?}"))
                .ghost()
                .small()
                .selected(kind == which)
                .toggled(kind == which)
                .label(format!("{} ({})", lang.t(which.label_key()), i18n::format_int(count)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.comments.kind = which;
                    cx.notify();
                }))
        };
        let filter = self.comments.filter;
        let filter_pill = |which: CommentFilter, label: String, count: usize, cx: &mut Context<Self>| {
            let chosen = filter == which;
            widgets::button(SharedString::from(format!("comment-filter-{which:?}")))
                .debug_selector(move || format!("state-filter-{which:?}"))
                .ghost()
                .small()
                .selected(chosen)
                .toggled(chosen)
                .label(format!("{label} ({})", i18n::format_int(count)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.comments.filter = which;
                    cx.notify();
                }))
        };
        let row = || div().flex_none().flex().flex_wrap().items_center().gap_1();
        let filter_bar = (total > 0).then(|| {
            let kinds = KindFilter::ALL.into_iter().fold(row(), |r, k| r.child(kind_pill(k, cx)));
            let states = matches!(kind, KindFilter::Revision | KindFilter::Foreshadowing).then(|| {
                let (open, done) = match kind {
                    KindFilter::Foreshadowing => ("inspector.foreshadowing_open", "inspector.comments_paid_off"),
                    _ => ("inspector.comments_open", "inspector.comments_resolved"),
                };
                row()
                    .child(filter_pill(CommentFilter::All, lang.t("inspector.comments_all"), of_kind.len(), cx))
                    .child(filter_pill(CommentFilter::Open, lang.t(open), open_count, cx))
                    .child(filter_pill(CommentFilter::Resolved, lang.t(done), done_count, cx))
            });
            div().flex_none().flex().flex_col().gap_1().child(kinds).children(states)
        });

        let visible: Vec<Comment> = of_kind
            .iter()
            .filter(|cm| match (filter, cm.done()) {
                (_, None) | (CommentFilter::All, _) => true,
                (CommentFilter::Open, Some(done)) => !done,
                (CommentFilter::Resolved, Some(done)) => done,
            })
            .map(|cm| (*cm).clone())
            .collect();

        let mut list = div().flex().flex_col().gap_2();
        if visible.is_empty() {
            // The live shortcut, as the writer may have changed it; the
            // command's name where it has none.
            let (action, name, empty) = match kind {
                KindFilter::Links => ("ruqoku::AddLink", "cmd.add_link", "inspector.no_links"),
                KindFilter::Illustrations => ("ruqoku::InsertIllustration", "cmd.insert_illustration", "illustration.none"),
                KindFilter::Foreshadowing => ("rq_editor::AddComment", "cmd.add_comment", "inspector.no_foreshadowing"),
                KindFilter::Revision => ("rq_editor::AddComment", "cmd.add_comment", "inspector.no_comments"),
            };
            let key = widgets::shortcut_label(cx, action).unwrap_or_else(|| lang.t(name));
            let msg = if of_kind.is_empty() {
                lang.t_args(empty, &[("key", key.as_str())])
            } else {
                lang.t("inspector.no_comments_filtered")
            };
            list = list.child(div().ui_small().text_color(c.muted).py_1().child(msg));
        }

        let editing_id = self.comments.editing.as_ref().map(|e| e.id.clone());
        let editing_input = self.comments.editing.as_ref().map(|e| e.input.clone());
        let arriving: std::sync::Arc<[LinkFrom]> = match kind {
            KindFilter::Foreshadowing => self.project.update(cx, |m, cx| m.links_arriving(&item_id, cx)),
            _ => std::sync::Arc::from([]),
        };

        for (i, cm) in visible.iter().enumerate() {
            let active = self.comments.active.as_deref() == Some(cm.id.as_str());
            let is_editing = editing_id.as_deref() == Some(cm.id.as_str());
            let jump_id = cm.id.clone();
            let jump_range = cm.range();
            let toggle_id = cm.id.clone();
            let switch_id = cm.id.clone();
            let edit_id = cm.id.clone();
            let del_id = cm.id.clone();
            let when = lang.format_timestamp(cm.created);
            let para_badge = format!("P{}", cm.start.para + 1);
            let quote = if cm.quote.is_empty() {
                lang.t("inspector.comment_empty_line")
            } else {
                quoted(&cm.quote, lang)
            };
            let resolved = cm.done() == Some(true);
            let foreshadowing = matches!(cm.kind, Kind::Foreshadowing { .. });
            let illustration = matches!(cm.kind, Kind::Illustration(_));
            let edit_label = lang.t(if illustration { "illustration.edit_alt" } else { "inspector.edit_comment" });
            let ink = crate::theme::hsla(note_ink::of(&cm.kind, &colors).line);
            let body_el = if is_editing
                && let Some(input) = editing_input.clone()
            {
                Some(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_action(cx.listener(|this, _: &Escape, _, cx| this.cancel_edit_comment(cx)))
                        .child(Input::new(&input).small().aria_label(edit_label.clone()))
                        .into_any_element(),
                )
            } else {
                (!cm.body.is_empty()).then(|| {
                    div()
                        .ui_body()
                        .text_color(if resolved { c.muted } else { c.fg })
                        .child(cm.body.clone())
                        .into_any_element()
                })
            };
            let target = cm.target().cloned();
            let end = match &cm.kind {
                Kind::Illustration(id) => Some(self.illustration(id, &c, cx)),
                _ => target.as_ref().map(|t| self.link_end(t, i, &c, cx)),
            };
            let payoffs = foreshadowing.then(|| {
                let pays_off = |t: &&LinkFrom| t.link.target().and_then(|t| t.note()) == Some(cm.id.as_str());
                let mine: Vec<&LinkFrom> = arriving.iter().filter(pays_off).collect();
                self.payoffs(&mine, resolved, i, &c, cx)
            });
            let done_badge = match cm.kind {
                Kind::Foreshadowing { .. } => "inspector.paid_off_badge",
                _ => "inspector.comment_done_badge",
            };
            let (resolve_tip, resolve_icon) = match (foreshadowing, resolved) {
                (_, true) => (
                    lang.t(if foreshadowing { "inspector.reopen_foreshadowing" } else { "inspector.reopen_comment" }),
                    Icon::new(gpui_kit::assets::IconName::RotateCcw),
                ),
                (true, false) => (lang.t("inspector.pay_off"), Icon::new(IconName::Check)),
                (false, false) => (lang.t("inspector.resolve_comment"), Icon::new(IconName::Check)),
            };
            let kind_label = match cm.kind {
                Kind::Revision { .. } => lang.t("comment.kind_revision"),
                Kind::Foreshadowing { .. } => lang.t("comment.kind_foreshadowing"),
                Kind::Link(_) => lang.t("inspector.link"),
                Kind::Illustration(_) => lang.t("illustration.kind"),
            };
            let mut actions = div()
                .flex()
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            if let Some(target) = target.clone() {
                actions = actions.child(
                    widgets::button(SharedString::from(format!("cm-f-{}", cm.id)))
                        .debug_selector(move || format!("comment-follow-{i}"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Follow(target.clone()))))
                        .icon_tip(gpui_kit::assets::IconName::ArrowUpRight, lang.t("inspector.follow_link")),
                );
            } else if !illustration {
                let switch_tip =
                    lang.t(if foreshadowing { "inspector.to_revision" } else { "inspector.to_foreshadowing" });
                actions = actions
                    .child(
                        widgets::button(SharedString::from(format!("cm-k-{}", cm.id)))
                            .debug_selector(move || format!("comment-switch-{i}"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| this.switch_comment_kind(&switch_id, cx)))
                            .icon_tip(gpui_kit::assets::IconName::ArrowRightLeft, switch_tip),
                    )
                    .child(
                        widgets::button(SharedString::from(format!("cm-r-{}", cm.id)))
                            .debug_selector(move || format!("comment-resolve-{i}"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_comment_resolved(&toggle_id, cx);
                            }))
                            .icon_tip(resolve_icon, resolve_tip),
                    );
            }
            actions = actions
                .child(
                    widgets::button(SharedString::from(format!("cm-e-{}", cm.id)))
                        .debug_selector(move || format!("comment-edit-{i}"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_edit_comment(edit_id.clone(), window, cx);
                        }))
                        .icon_tip(gpui_kit::assets::IconName::PenLine, edit_label),
                )
                .child(
                    widgets::button(SharedString::from(format!("cm-d-{}", cm.id)))
                        .debug_selector(move || format!("comment-delete-{i}"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.delete_comment(del_id.clone(), cx);
                        }))
                        .icon_tip(
                            gpui_kit::assets::IconName::Trash,
                            lang.t(if illustration { "illustration.remove" } else { "inspector.delete" }),
                        ),
                );
            list = list.child(
                div()
                    .id(SharedString::from(format!("comment-{}", cm.id)))
                    .debug_selector(move || format!("comment-card-{i}"))
                    .role(Role::Button)
                    .aria_label(match cm.body.as_str() {
                        "" => format!("{kind_label} {para_badge} {quote}"),
                        body => format!("{kind_label} {para_badge} {quote}: {body}"),
                    })
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .p_2()
                    .rounded(px(7.0))
                    .shadow_sm()
                    .cursor_pointer()
                    .border_1()
                    .bg(c.card)
                    .border_color(if active { c.accent_text } else { c.card_edge })
                    .when(active, |d| d.bg(crate::theme::over(c.selected, c.card)))
                    .when(!active, |d| d.hover(|d| d.border_color(c.accent_text.opacity(0.6))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.jump_to_comment(jump_id.clone(), jump_range.clone(), cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_none()
                                    .px_1p5()
                                    .py(px(1.0))
                                    .rounded_sm()
                                    .ui_small()
                                    .bg(if resolved { c.hover } else { ink.opacity(0.18) })
                                    .text_color(if resolved { c.muted } else { ink })
                                    .child(para_badge),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .ui_small()
                                    .text_color(c.muted)
                                    .child(quote),
                            )
                            .when(resolved, |d| {
                                d.child(div().flex_none().ui_small().text_color(c.muted).child(lang.t(done_badge)))
                            }),
                    )
                    .children(body_el)
                    .children(end)
                    .children(payoffs)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().truncate().ui_small().text_color(c.muted).child(when))
                            .child(actions),
                    ),
            );
        }

        let add_item = item_id.clone();
        div()
            .id("inspector-comments")
            .size_full()
            .overflow_y_scroll()
            .px_3()
            .py_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                widgets::button("comment-add")
                    .debug_selector(|| "comment-add".into())
                    .primary()
                    .w_full()
                    .icon(Icon::empty().path(crate::app::COMMENT))
                    .label(lang.t("cmd.add_comment"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(InspectorEvent::AddComment(add_item.clone()));
                    })),
            )
            .children(filter_bar)
            .child(div().flex_none().h(px(1.0)).bg(c.border))
            .child(list)
            .into_any_element()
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
            Some(Thumb::Ready(path)) => img(path).w_full().h(px(128.0)).object_fit(ObjectFit::Contain).into_any_element(),
            Some(Thumb::Pending) => div().h(px(128.0)).bg(c.hover).into_any_element(),
            Some(Thumb::Failed(err)) => warning(err.message(lang)),
            None => warning(lang.t("image.missing")),
        }
    }

    fn link_end(&mut self, target: &Target, i: usize, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (reach, note) = self.project.update(cx, |m, cx| m.end_of(target, cx));
        let p = self.project.read(cx).project();
        let title = p.item(target.doc()).map(|it| display_title(it, lang)).unwrap_or_default();
        let (text, color) = match reach {
            Reach::Whole => match &note {
                Some(n) => {
                    let quote = quoted(&n.quote, lang);
                    (lang.t_args("link.to_note", &[("quote", &quote), ("title", &title)]), c.fg)
                }
                None => (title, c.fg),
            },
            Reach::Trashed => (lang.t_args("link.trashed", &[("title", &title)]), c.warning),
            Reach::Gone => (lang.t("link.gone"), c.warning),
        };
        use gpui_kit::assets::IconName::{Link, Unlink};
        let icon = if reach.is_broken() { Unlink } else { Link };
        div()
            .id(SharedString::from(format!("comment-target-{i}")))
            .debug_selector(move || format!("comment-target-{i}"))
            .role(Role::Label)
            .aria_label(text.clone())
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .ui_small()
            .text_color(color)
            .child(Icon::new(icon).small())
            .child(div().min_w_0().flex_1().truncate().child(text))
            .into_any_element()
    }

    fn payoffs(&mut self, links: &[&LinkFrom], paid: bool, i: usize, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let heading = div()
            .flex()
            .items_center()
            .gap_1p5()
            .ui_small()
            .text_color(c.muted)
            .child(lang.t("inspector.payoffs"))
            .child(widgets::count_badge(links.len(), c));
        let mut rows = div()
            .id(SharedString::from(format!("comment-payoffs-{i}")))
            .debug_selector(move || format!("comment-payoffs-{i}"))
            .role(Role::Group)
            .aria_label(format!("{} {}", lang.t("inspector.payoffs"), i18n::format_int(links.len())))
            .flex()
            .flex_col()
            .gap_0p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(heading);
        if links.is_empty() && !paid {
            rows = rows.child(div().ui_small().text_color(c.muted).child(lang.t("inspector.no_payoffs")));
        }
        for (k, t) in links.iter().enumerate() {
            let title = p.item(&t.doc).map(|it| display_title(it, lang)).unwrap_or_default();
            let text = format!("{}　{title}", quoted(&t.link.quote, lang));
            let target = Target::Note { doc: t.doc.clone(), note: t.link.id.clone() };
            rows = rows.child(
                widgets::button(SharedString::from(format!("payoff-{i}-{k}")))
                    .debug_selector(move || format!("payoff-{i}-{k}"))
                    .ghost()
                    .small()
                    .w_full()
                    .accessibility_label(text.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(gpui_kit::assets::IconName::CornerDownRight).small().text_color(c.muted))
                            .child(div().flex_1().min_w_0().ui_small().truncate().child(text)),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(InspectorEvent::Follow(target.clone())))),
            );
        }
        rows.into_any_element()
    }
}

/// `text` in the quotation marks of `lang`.
pub fn quoted(text: &str, lang: Lang) -> String {
    match lang {
        Lang::Ja => format!("「{text}」"),
        Lang::En => format!("“{text}”"),
    }
}
