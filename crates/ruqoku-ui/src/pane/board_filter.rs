use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{AppContext, Context, Div, Entity, Subscription, Window, div, prelude::*, px};

use ruqoku_core::i18n;
use ruqoku_core::search::BoardFilter;
use ruqoku_editor::Translate;

use super::{Pane, PaneContent};
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

const FIELD: f32 = 340.0;

pub(super) struct FilterBar {
    input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl Pane {
    pub(crate) fn open_board_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bar = self.board_filter.get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx));
            let subs = vec![
                widgets::placeholder(&input, "board.filter_hint", window, cx),
                cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => this.apply_board_filter(cx),
                    InputEvent::PressEnter { .. } => this.focus(window, cx),
                    _ => {}
                }),
            ];
            FilterBar { input, _subs: subs }
        });
        widgets::focus_all(&bar.input, window, cx);
        cx.notify();
    }

    pub(super) fn toggle_board_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.board_filter.is_some() {
            self.close_board_filter(window, cx);
        } else {
            self.open_board_filter(window, cx);
        }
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
        widgets::pressed(widgets::bar_icon("board-filter-toggle"), open, cx)
            .debug_selector(|| "board-filter-toggle".into())
            .on_click(cx.listener(|this, _, window, cx| this.toggle_board_filter(window, cx)))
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
            widgets::strip(&c, 10.0, 7.0)
                .debug_selector(|| "board-filter".into())
                .gap(px(10.0))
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
