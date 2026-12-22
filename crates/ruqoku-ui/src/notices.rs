use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{IconName, Sizable};
use gpui_kit::accesskit::Live;
use gpui_kit::{
    Context, EventEmitter, InteractiveElement, IntoElement, MouseMoveEvent, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, div, px,
};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::ItemId;
use ruqoku_editor::Translate;

use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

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
    sticky: bool,
    linger: Option<Task<()>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeAction {
    SaveRepairs,
    OpenFolder(PathBuf),
    UndoTree,
    /// Open a page beside the text.
    OpenPage(ItemId),
    OpenSettings,
}

impl NoticeAction {
    pub fn key(&self) -> &'static str {
        match self {
            NoticeAction::SaveRepairs => "load.save_repairs",
            NoticeAction::OpenFolder(_) => "export.open_folder",
            NoticeAction::UndoTree => "cmd.undo",
            NoticeAction::OpenPage(_) => "name_page.open",
            NoticeAction::OpenSettings => "cmd.open_settings",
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
    hovered: bool,
}

impl EventEmitter<NoticeEvent> for Notices {}

impl Notices {
    /// A message that goes by itself.
    /// The same message again, as each key typed into a locked document
    /// gives, keeps the one shown for longer rather than stacking up.
    pub fn text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        if let Some(last) = self.list.last_mut()
            && last.text == text
            && !last.error
            && last.detail.is_empty()
            && last.action.is_none()
        {
            last.linger = (!self.hovered).then(|| Self::linger(last.id, cx));
            return;
        }
        self.post_with(text, Vec::new(), false, false, None, cx);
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
        let linger = (!sticky && !self.hovered).then(|| Self::linger(id, cx));
        self.list.push(Notice { id, text, detail, error, action, sticky, linger });
        if self.list.len() > SHOWN {
            self.list.remove(0);
        }
        cx.notify();
    }

    fn linger(id: u64, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINGER).await;
            let _ = this.update(cx, |n: &mut Notices, cx| n.dismiss(id, cx));
        })
    }

    pub fn hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        for n in self.list.iter_mut().filter(|n| !n.sticky) {
            n.linger = (!hovered).then(|| Self::linger(n.id, cx));
        }
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.list.retain(|n| n.id != id);
        if self.list.is_empty() {
            self.hovered = false;
        }
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.list.clear();
        self.hovered = false;
        cx.notify();
    }

    /// The notices shown, oldest first.
    pub fn list(&self) -> &[Notice] {
        &self.list
    }
}

impl Render for Notices {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let show = cx.t("notice.show");
        let dismiss = cx.t("notice.dismiss");
        let mut col = div()
            .id("notices")
            .absolute()
            .bottom(px(64.0))
            .right(px(16.0))
            .flex()
            .flex_col()
            .gap_2()
            .w(px(360.0).min(window.viewport_size().width - px(32.0)))
            .occlude()
            .on_mouse_move(cx.listener(|n, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button.is_none() && !cx.has_active_drag() {
                    n.hover(true, cx);
                }
            }))
            .on_hover(cx.listener(|n, hovered: &bool, _, cx| {
                if !*hovered {
                    n.hover(false, cx);
                }
            }));
        for n in &self.list {
            let id = n.id;
            let headline = div().id("text").role(Role::Label).aria_value(n.text.clone());
            let headline = widgets::announce(headline, if n.error { Live::Assertive } else { Live::Polite });
            let mut card = div()
                .id(SharedString::from(format!("notice-{id}")))
                .role(if n.error { Role::Alert } else { Role::Status })
                .p_3()
                .flex()
                .flex_col()
                .gap_1()
                .bg(c.bg)
                .border_1()
                .border_color(if n.error { c.danger } else { c.border })
                .rounded(px(8.0))
                .shadow_lg()
                .ui_body()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .child(headline.flex_1().min_w_0().text_color(if n.error { c.danger } else { c.fg }).child(n.text.clone()))
                        .child(
                            widgets::button(SharedString::from(format!("notice-x-{id}")))
                                .ghost()
                                .small()
                                .on_click(cx.listener(move |n, _, _, cx| n.dismiss(id, cx)))
                                .icon_tip(IconName::Close, dismiss.clone()),
                        ),
                );
            let mut detail = div()
                .id(SharedString::from(format!("notice-detail-{id}")))
                .max_h(px(240.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1();
            for (k, (text, jump)) in n.detail.iter().enumerate() {
                let line = div()
                    .id(SharedString::from(format!("line-{k}")))
                    .role(Role::Label)
                    .aria_value(text.clone())
                    .flex_1()
                    .min_w_0()
                    .child(text.clone());
                let mut row = div().flex().gap_2().ui_small().text_color(c.muted).child(line);
                if let Some(j) = jump.clone() {
                    row = row.child(
                        widgets::text_button(SharedString::from(format!("notice-{id}-{k}")), show.clone())
                            .aria_description(text.clone())
                            .text_color(c.accent_text)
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
                        widgets::button(SharedString::from(format!("notice-action-{id}")))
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
