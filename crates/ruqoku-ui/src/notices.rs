use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{IconName, Sizable};
use gpui_kit::{
    Context, EventEmitter, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::ItemId;
use ruqoku_editor::Translate;

use crate::theme::chrome;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    pub item: ItemId,
    pub pos: Pos,
}

pub struct Notice {
    pub id: u64,
    pub text: String,
    pub detail: Vec<(String, Option<Jump>)>,
    pub error: bool,
    pub action: Option<NoticeAction>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeAction {
    SaveRepairs,
    OpenFolder(PathBuf),
}

impl NoticeAction {
    pub fn key(&self) -> &'static str {
        match self {
            NoticeAction::SaveRepairs => "load.save_repairs",
            NoticeAction::OpenFolder(_) => "export.open_folder",
        }
    }
}

pub enum NoticeEvent {
    Show(Jump),
    /// The writer pressed a notice's button; the notice goes.
    Action(NoticeAction),
}

const SHOWN: usize = 4;
const LINGER: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Notices {
    list: Vec<Notice>,
    next: u64,
}

impl EventEmitter<NoticeEvent> for Notices {}

impl Notices {
    /// A message that goes by itself.
    pub fn text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.post_with(text.into(), Vec::new(), false, false, None, cx);
    }

    /// An error, shown until dismissed.
    pub fn error(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.post_with(text.into(), Vec::new(), true, true, None, cx);
    }

    pub fn post_with(
        &mut self,
        text: String,
        detail: Vec<(String, Option<Jump>)>,
        error: bool,
        sticky: bool,
        action: Option<NoticeAction>,
        cx: &mut Context<Self>,
    ) {
        self.next += 1;
        let id = self.next;
        self.list.push(Notice { id, text, detail, error, action });
        if self.list.len() > SHOWN {
            self.list.remove(0);
        }
        if !sticky {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LINGER).await;
                let _ = this.update(cx, |n: &mut Notices, cx| n.dismiss(id, cx));
            })
            .detach();
        }
        cx.notify();
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.list.retain(|n| n.id != id);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.list.clear();
        cx.notify();
    }

    /// The notices shown, oldest first.
    pub fn list(&self) -> &[Notice] {
        &self.list
    }
}

impl Render for Notices {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let show = cx.t("notice.show");
        let mut col = div().absolute().bottom(px(64.0)).right(px(16.0)).flex().flex_col().gap_2().w(px(360.0));
        for n in &self.list {
            let id = n.id;
            let mut card = div()
                .p_3()
                .flex()
                .flex_col()
                .gap_1()
                .bg(c.bg)
                .border_1()
                .border_color(if n.error { c.danger } else { c.border })
                .rounded(px(8.0))
                .shadow_lg()
                .text_sm()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .child(div().text_color(if n.error { c.danger } else { c.fg }).child(n.text.clone()))
                        .child(
                            Button::new(SharedString::from(format!("notice-x-{id}")))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(move |n, _, _, cx| n.dismiss(id, cx))),
                        ),
                );
            let mut detail = div()
                .id(SharedString::from(format!("notice-detail-{id}")))
                .max_h(px(240.0))
                .overflow_y_scroll()
                .occlude()
                .flex()
                .flex_col()
                .gap_1();
            for (k, (text, jump)) in n.detail.iter().enumerate() {
                let mut row =
                    div().flex().gap_2().text_xs().text_color(c.muted).child(div().flex_1().child(text.clone()));
                if let Some(j) = jump.clone() {
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("notice-{id}-{k}")))
                            .cursor_pointer()
                            .text_color(c.accent)
                            .child(show.clone())
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(NoticeEvent::Show(j.clone())))),
                    );
                }
                detail = detail.child(row);
            }
            if !n.detail.is_empty() {
                card = card.child(detail);
            }
            if let Some(a) = n.action.clone() {
                card = card.child(
                    div().pt_1().flex().justify_end().child(
                        Button::new(SharedString::from(format!("notice-action-{id}")))
                            .small()
                            .label(cx.t(a.key()))
                            .on_click(cx.listener(move |n, _, _, cx| {
                                n.dismiss(id, cx);
                                cx.emit(NoticeEvent::Action(a.clone()));
                            })),
                    ),
                );
            }
            col = col.child(card);
        }
        col
    }
}
