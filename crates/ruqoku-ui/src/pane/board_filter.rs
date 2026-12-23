//! The bar over the cards or the outline that leaves only what matches a few
//! words.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Selectable, Sizable};
use gpui_kit::{AppContext, Context, Div, Entity, Subscription, Window, div, prelude::*, px};

use ruqoku_core::i18n;
use ruqoku_core::search::BoardFilter;
use ruqoku_editor::Translate;

use super::{Pane, PaneContent};
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

/// How wide the field is where the pane has the room.
const FIELD: f32 = 340.0;

pub(super) struct FilterBar {
    input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl Pane {
    pub(crate) fn open_board_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.board_filter.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx));
            let subs = vec![
                widgets::placeholder(&input, "board.filter_hint", window, cx),
                cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => this.apply_board_filter(cx),
                    InputEvent::PressEnter { .. } => this.focus(window, cx),
                    _ => {}
                }),
            ];
            self.board_filter = Some(FilterBar { input, _subs: subs });
        }
        if let Some(bar) = &self.board_filter {
            bar.input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        cx.notify();
    }

    fn close_board_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.board_filter = None;
        self.apply_board_filter(cx);
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn apply_board_filter(&self, cx: &mut Context<Self>) {
        let query = self.board_filter.as_ref().and_then(|bar| BoardFilter::new(&bar.input.read(cx).value()));
        match &self.content {
            PaneContent::Cards { view, .. } => view.update(cx, |v, cx| v.set_filter(query, cx)),
            PaneContent::Outline { view, .. } => view.update(cx, |v, cx| v.set_filter(query, cx)),
            _ => {}
        }
    }

    pub(super) fn board_filter_button(&self, cx: &mut Context<Self>) -> widgets::KeyTip {
        let open = self.board_filter.is_some();
        widgets::bar_icon("board-filter-toggle")
            .debug_selector(|| "board-filter-toggle".into())
            .selected(open)
            .toggled(open)
            .on_click(cx.listener(|this, _, window, cx| {
                if this.board_filter.is_some() {
                    this.close_board_filter(window, cx);
                } else {
                    this.open_board_filter(window, cx);
                }
            }))
            .icon_key_tip(AssetIcon::ListFilter, cx.t("board.filter"), "ruqoku::Find", cx)
    }

    pub(super) fn render_board_filter(&self, cx: &mut Context<Self>) -> Option<Div> {
        let bar = self.board_filter.as_ref()?;
        let c = chrome(cx);
        let counts = match &self.content {
            PaneContent::Cards { view, .. } => view.read(cx).filter_counts(),
            PaneContent::Outline { view, .. } => view.read(cx).filter_counts(),
            _ => return None,
        };
        let status = counts.map(|(n, total)| {
            let text = cx
                .lang()
                .t_args("board.filter_count", &[("n", &i18n::format_int(n)), ("total", &i18n::format_int(total))]);
            div().flex_none().ui_small().text_color(c.muted).child(widgets::readout("board-filter-count", text, false))
        });
        Some(
            div()
                .debug_selector(|| "board-filter".into())
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.0))
                .px(px(10.0))
                .py(px(7.0))
                .border_b_1()
                .border_color(c.border)
                .bg(c.bg)
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_board_filter(window, cx)))
                .child(
                    div().w(px(FIELD)).min_w_0().child(
                        widgets::input(&bar.input)
                            .cleanable(true)
                            .aria_label(cx.t("board.filter"))
                            .prefix(Icon::from(AssetIcon::ListFilter).small().text_color(c.muted)),
                    ),
                )
                .children(status)
                .child(div().flex_1())
                .child(
                    widgets::bar_icon("board-filter-close")
                        .on_click(cx.listener(|this, _, window, cx| this.close_board_filter(window, cx)))
                        .icon_tip(IconName::Close, cx.t("common.close")),
                ),
        )
    }
}
