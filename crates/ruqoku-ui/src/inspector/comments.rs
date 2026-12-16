use std::ops::Range;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, MouseButton, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::*, px,
};

use ruqoku_core::comments::{self, Comment};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::ItemId;
use ruqoku_editor::Translate;

use super::{Inspector, InspectorEvent};
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CommentFilter {
    #[default]
    All,
    Open,
    Resolved,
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
    editing: Option<EditingComment>,
    pub active: Option<String>,
}

impl Inspector {
    pub fn comments_list(&self) -> &[Comment] {
        &self.comments.list
    }

    pub fn set_active_comment(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.comments.active != id {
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
                m.set_comment_resolved(comment_id, next, cx);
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

        let total = self.comments.list.len();
        let open_count = self.comments.list.iter().filter(|cm| cm.done() != Some(true)).count();
        let resolved_count = total - open_count;

        let filter = self.comments.filter;
        let filter_pill = |which: CommentFilter, label: String, count: usize, cx: &mut Context<Self>| {
            let chosen = filter == which;
            widgets::button(SharedString::from(format!("comment-filter-{which:?}")))
                .ghost()
                .small()
                .toggled(chosen)
                .label(format!("{label} ({})", i18n::format_int(count)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.comments.filter = which;
                    cx.notify();
                }))
        };
        let filter_bar = (total > 0).then(|| {
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(filter_pill(CommentFilter::All, lang.t("inspector.comments_all"), total, cx))
                .child(filter_pill(CommentFilter::Open, lang.t("inspector.comments_open"), open_count, cx))
                .child(filter_pill(CommentFilter::Resolved, lang.t("inspector.comments_resolved"), resolved_count, cx))
        });

        let visible: Vec<Comment> = self
            .comments
            .list
            .iter()
            .filter(|cm| match filter {
                CommentFilter::All => true,
                CommentFilter::Open => cm.done() != Some(true),
                CommentFilter::Resolved => cm.done() == Some(true),
            })
            .cloned()
            .collect();

        let mut list = div().flex().flex_col().gap_2();
        if visible.is_empty() {
            // The live shortcut, as the writer may have changed it; the
            // command's name where it has none.
            let key = widgets::shortcut_label(cx, "rq_editor::AddComment").unwrap_or_else(|| lang.t("cmd.add_comment"));
            let msg = if total == 0 {
                lang.t_args("inspector.no_comments", &[("key", key.as_str())])
            } else {
                lang.t("inspector.no_comments_filtered")
            };
            list = list.child(div().ui_small().text_color(c.muted).py_1().child(msg));
        }

        let editing_id = self.comments.editing.as_ref().map(|e| e.id.clone());
        let editing_input = self.comments.editing.as_ref().map(|e| e.input.clone());

        for (i, cm) in visible.iter().enumerate() {
            let active = self.comments.active.as_deref() == Some(cm.id.as_str());
            let is_editing = editing_id.as_deref() == Some(cm.id.as_str());
            let jump_id = cm.id.clone();
            let jump_range = cm.range();
            let toggle_id = cm.id.clone();
            let edit_id = cm.id.clone();
            let del_id = cm.id.clone();
            let when = lang.format_timestamp(cm.created);
            let para_badge = format!("P{}", cm.start.para + 1);
            let quote = if cm.quote.is_empty() {
                lang.t("inspector.comment_empty_line")
            } else {
                match lang {
                    Lang::Ja => format!("「{}」", cm.quote),
                    Lang::En => format!("“{}”", cm.quote),
                }
            };
            let resolved = cm.done() == Some(true);
            let amber: gpui_kit::Hsla = gpui_kit::rgb(0xC48A00).into();
            let body_el = if is_editing
                && let Some(input) = editing_input.clone()
            {
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_action(cx.listener(|this, _: &Escape, _, cx| this.cancel_edit_comment(cx)))
                    .child(Input::new(&input).small().aria_label(lang.t("inspector.edit_comment")))
                    .into_any_element()
            } else {
                div()
                    .ui_body()
                    .text_color(if resolved { c.muted } else { c.fg })
                    .child(cm.body.clone())
                    .into_any_element()
            };
            let resolve_tip =
                if resolved { lang.t("inspector.reopen_comment") } else { lang.t("inspector.resolve_comment") };
            let resolve_icon = if resolved {
                Icon::new(gpui_kit::assets::IconName::RotateCcw)
            } else {
                Icon::new(IconName::Check)
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("comment-{}", cm.id)))
                    .debug_selector(move || format!("comment-card-{i}"))
                    .role(Role::Button)
                    .aria_label(format!("{para_badge} {quote}: {}", cm.body))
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
                                    .bg(if resolved { c.hover } else { amber.opacity(0.18) })
                                    .text_color(if resolved { c.muted } else { amber })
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
                                d.child(
                                    div()
                                        .flex_none()
                                        .ui_small()
                                        .text_color(c.muted)
                                        .child(lang.t("inspector.comment_done_badge")),
                                )
                            }),
                    )
                    .child(body_el)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().truncate().ui_small().text_color(c.muted).child(when))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .child(
                                        widgets::button(SharedString::from(format!("cm-r-{}", cm.id)))
                                            .debug_selector(move || format!("comment-resolve-{i}"))
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_comment_resolved(&toggle_id, cx);
                                            }))
                                            .icon_tip(resolve_icon, resolve_tip),
                                    )
                                    .child(
                                        widgets::button(SharedString::from(format!("cm-e-{}", cm.id)))
                                            .debug_selector(move || format!("comment-edit-{i}"))
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.start_edit_comment(edit_id.clone(), window, cx);
                                            }))
                                            .icon_tip(
                                                gpui_kit::assets::IconName::PenLine,
                                                lang.t("inspector.edit_comment"),
                                            ),
                                    )
                                    .child(
                                        widgets::button(SharedString::from(format!("cm-d-{}", cm.id)))
                                            .debug_selector(move || format!("comment-delete-{i}"))
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.delete_comment(del_id.clone(), cx);
                                            }))
                                            .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete")),
                                    ),
                            ),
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
}
