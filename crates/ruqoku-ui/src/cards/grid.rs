//! The cards in rows, one after another as the manuscript has them.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, Bounds, Context, DragMoveEvent, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Role, StatefulInteractiveElement, Styled, Window,
    canvas, div, point, prelude::*, px,
};

use ruqoku_core::cards::{self, CardGrid, Rect};
use ruqoku_core::i18n;
use ruqoku_core::project::{DropAt, display_title};
use ruqoku_editor::{Translate, Typeface, Typeset, tategaki};

use super::face::{CardDraw, drawn, drop_bar};
use super::{BOARD_PAD, CardDrop, CardsView};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::tree::DraggedItems;
use crate::widgets::CONTROL_RADIUS;

pub(super) fn flat(p: Point<Pixels>) -> (f32, f32) {
    (p.x.as_f32(), p.y.as_f32())
}

impl CardsView {
    pub(super) fn card_grid(&self) -> CardGrid {
        self.layout.grid(self.effective_viewport().0, self.rtl)
    }

    fn grid_rects(&self) -> Vec<Rect> {
        self.card_grid().rects(&self.run_sizes(), self.cards.len())
    }

    pub(super) fn scroll_card_into_view(&self, index: usize) {
        let cols = self.card_grid().cols;
        let Some(&(_, y, _, h)) = self.grid_rects().get(index) else { return };
        let sizes = self.run_sizes();
        // A run's first row brings its heading into view with it.
        let mut start = 0;
        let first_row = sizes.len() > 1
            && sizes.iter().any(|&n| {
                let hit = (start..start + n.min(cols)).contains(&index);
                start += n;
                hit
            });
        let over = if first_row { cards::RUN_HEADING } else { 0.0 };
        self.scroll_vertical_range_into_view(y - over, h + over);
    }

    fn board_local(&self, window_pos: Point<Pixels>) -> Point<Pixels> {
        let origin = self.board_bounds.get().origin;
        point(window_pos.x - origin.x, window_pos.y - origin.y)
    }

    fn drag_over_grid(&mut self, pos: Point<Pixels>, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let manual = self.manual_collection_id(cx).is_some();
        if self.container.is_none() && !manual {
            return;
        }
        let next = bounds.contains(&pos).then(|| {
            match self.card_grid().drag_target(self.cards.len(), flat(self.board_local(pos))) {
                Some((i, fraction)) => {
                    let id = self.cards[i].clone();
                    let can_hold = !manual
                        && self.project.read(cx).project().item(&id).is_some_and(|it| it.kind.can_have_children());
                    CardDrop::GridCard(id, cards::drop_zone(fraction, can_hold, self.rtl))
                }
                None => CardDrop::GridEnd,
            }
        });
        if self.drop != next {
            self.drop = next;
            cx.notify();
        }
    }

    fn board_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        self.focus.focus(window, cx);
        let local = self.board_local(ev.position);
        if cards::card_at(&self.grid_rects(), flat(local)).is_none() {
            self.start_rubber_band(ev, local, cx);
        }
    }

    fn board_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((start, current)) = self.drag_rubber_band(ev, self.board_local(ev.position), cx) else { return };
        let touched = cards::cards_within(&self.grid_rects(), flat(start), flat(current));
        self.apply_rubber_band_indices(touched, cx);
        cx.notify();
    }

    /// Each run's heading in a grid whose cards come from several folders:
    /// the folder's title, with the number of its cards shown and their
    /// characters, and a hairline on to the end of the run's rows.
    fn run_headings(&self, grid: &CardGrid, runs: &[usize], c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if runs.len() < 2 {
            return Vec::new();
        }
        let lang = cx.lang();
        let basis = self.project.read(cx).project().manifest().primary_count;
        let mut start = 0;
        let mut out = Vec::with_capacity(runs.len());
        for ((parent, n), top) in self.runs.iter().zip(grid.run_tops(runs)) {
            let chars: usize = self.cards[start..start + n]
                .iter()
                .map(|id| self.project.update(cx, |m, cx| m.counts(id, cx)).unwrap_or_default().primary(basis))
                .sum();
            start += n;
            let p = self.project.read(cx).project();
            let title = parent.as_ref().and_then(|id| p.item(id)).map(|it| display_title(it, lang)).unwrap_or_default();
            let note = |text: String| div().flex_none().ui_small().text_color(c.muted).child(text);
            out.push(
                div()
                    .absolute()
                    .left(px(grid.pad.0))
                    .top(px(top))
                    .w(px(grid.width() - 2.0 * grid.pad.0))
                    .h(px(cards::RUN_HEADING - 12.0))
                    .flex()
                    .when(self.rtl, |d| d.flex_row_reverse())
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div().min_w_0().truncate().ui_title().face(Typeface::Serif, cx).text_color(c.fg).child(title),
                    )
                    .child(note(lang.t_args("cards.n_cards", &[("n", &i18n::format_int(*n))])))
                    .child(note(lang.format_chars(chars)))
                    .child(div().flex_1().h(px(1.0)).bg(c.border))
                    .into_any_element(),
            );
        }
        out
    }

    /// Where the next card would be: an outline to click for a new one.
    fn new_card_tile(&self, rect: Rect, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let label = cx.t("cards.new_card");
        let (x, y, w, h) = rect;
        let (film, edge, ink) = (c.hover, c.field_edge, if c.eink { c.fg } else { c.muted });
        let plus = Icon::from(AssetIcon::Plus).size(px(16.0)).text_color(ink);
        let words = if self.layout.form.is_slip() {
            let em = 15.0;
            let length = (cards::ems(&label) * em * 1.1).min(h - 72.0);
            let text = tategaki(label.clone()).em(px(em)).pitch(px(24.0)).ink(ink).columns(1);
            div().flex().flex_col().items_center().gap(px(8.0)).child(plus).child(text.h(px(length)).w(px(24.0)))
        } else {
            div().flex().items_center().gap(px(7.0)).child(plus).child(div().ui_body().child(label.clone()))
        };
        div()
            .id("cards-new-tile")
            .debug_selector(|| "cards-new-tile".into())
            .role(Role::Button)
            .aria_label(label)
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.0))
            .border_1()
            .border_dashed()
            .border_color(c.border)
            .text_color(ink)
            .cursor_pointer()
            .hover(move |d| d.bg(film).border_color(edge))
            .child(words)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.add_card(None, window, cx)))
            .into_any_element()
    }

    pub(super) fn render_grid(&self, moves: f32, all: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let grid = self.card_grid();
        let runs = self.run_sizes();
        let count = self.cards.len();
        let rects = grid.rects(&runs, count);
        // Only a folder's own cards end in a place for the next. Elsewhere, or
        // among the cards a filter leaves, there is no telling where it would go.
        let adds = self.container.is_some() && self.filter.is_none();
        let view_h = self.viewport_h();
        let content_h = grid.height(&runs, count + usize::from(adds)).max(view_h);
        let view_w = self.effective_viewport().0;
        let inset = grid.inset(view_w, self.layout.form.is_slip());

        let dragging = cx.has_active_drag();
        let can_reorder = self.can_reorder(cx);
        let target = match &self.drop {
            Some(CardDrop::GridCard(id, at)) if dragging => Some((id.clone(), *at)),
            _ => None,
        };
        let keep = self.edited_card().and_then(|id| self.cards.iter().position(|i| i == id));
        let mut shown = Vec::new();
        for i in drawn(&rects, self.scrolled(content_h), self.sight_h(), keep, all) {
            let id = &self.cards[i];
            let drop_at = target.as_ref().filter(|(over, _)| over == id).map(|(_, at)| *at);
            shown.extend(self.render_card(id, CardDraw { rect: rects[i], scale: 1.0, drop_at }, c, cx));
        }
        let to_end = dragging && can_reorder && self.drop == Some(CardDrop::GridEnd);
        let mark = match &target {
            Some((id, at @ (DropAt::Before | DropAt::After))) => {
                self.cards.iter().position(|i| i == id).map(|i| (rects[i], *at == DropAt::After))
            }
            _ if to_end => rects.last().map(|&rect| (rect, true)),
            _ => None,
        };
        let bar = mark.map(|(rect, after)| drop_bar(grid.gap_beside(rect, after), rect.1, rect.3, c));
        let frame = (to_end && count == 0).then(|| {
            div().absolute().inset(px(BOARD_PAD)).rounded(px(CONTROL_RADIUS)).border_2().border_color(c.accent)
        });

        let measure = self.board_bounds.clone();
        let probe = canvas(move |bounds, _, _| measure.set(bounds), |_, _, _, _| {}).absolute().inset_0();
        let headings = self.run_headings(&grid, &runs, c, cx);
        let tile = adds.then(|| self.new_card_tile(grid.rect(count), c, cx));
        let sheet = self.sheet_over(&rects, 1.0, (-inset, 0.0, view_w, content_h), moves, c, cx);
        // The pointer finds its card through `board_local`, within this.
        let board = div()
            .absolute()
            .top_0()
            .left(px(inset))
            .w(px(grid.width()))
            .h(px(content_h))
            .child(probe)
            .children(headings)
            .children(tile)
            .children(shown)
            .children(frame)
            .children(bar)
            .children(self.render_rubber_band(c))
            .children(sheet);
        let content = div()
            .id("cards-board-content")
            .relative()
            .w_full()
            .h(px(content_h))
            .children((count == 0 && !adds).then(|| self.render_empty_hint(cx.lang(), c)))
            .child(board)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::board_mouse_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.board_mouse_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.board_mouse_up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.board_mouse_up(cx)))
            .when(can_reorder, |d| {
                d.on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                    this.drag_over_grid(ev.event.position, ev.bounds, cx);
                }))
                .on_drop(cx.listener(|this, d: &DraggedItems, _, cx| {
                    cx.stop_propagation();
                    match this.drop.clone() {
                        Some(CardDrop::GridCard(target, at)) => this.drop_items(Some((&target, at)), &d.items, cx),
                        Some(CardDrop::GridEnd) => this.drop_items(None, &d.items, cx),
                        _ => cx.notify(),
                    }
                }))
            });

        div()
            .id("cards-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(content)
            .into_any_element()
    }
}
