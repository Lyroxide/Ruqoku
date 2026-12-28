use std::collections::HashSet;

use gpui_kit::{
    AnyElement, App, Bounds, Context, DragMoveEvent, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Role, SharedString, StatefulInteractiveElement, Styled, canvas, div,
    prelude::*, px,
};

use ruqoku_core::cards::{self, CardArrangement, LaneAssignment, LaneDef, LaneId, LanePlace, LanesPlan, Rect};
use ruqoku_core::collections;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, Place};
use ruqoku_editor::{Translate, tategaki};

use super::face::{CardDraw, drop_bar};
use super::grid::flat;
use super::{CardDrop, CardsView};
use crate::scale::TypeScale;
use crate::theme::{Chrome, parse_hex};
use crate::tree::DraggedItems;

const DOT: f32 = 10.0;

impl CardsView {
    fn build_lanes_assignment(&self, cx: &App) -> LaneAssignment {
        let unassigned = cx.t("cards.unassigned");
        let p = self.project.read(cx).project();
        cards::build_lanes(p, &self.cards, &self.board.lanes, &unassigned)
    }

    fn plan(&self, lanes: &LaneAssignment) -> LanesPlan {
        let width = self.effective_viewport().0;
        cards::plan_lanes(&lanes.card_lanes, lanes.lanes.len(), self.layout, width, self.rtl)
    }

    pub(super) fn lanes_plan(&self, cx: &App) -> LanesPlan {
        self.plan(&self.build_lanes_assignment(cx))
    }

    pub(super) fn scroll_lane_card_into_view(&self, index: usize, plan: &LanesPlan) {
        let Some(&(_, y, _, h)) = plan.rects.get(index) else { return };
        let named = plan.lanes.iter().find(|l| l.cards.first() == Some(&index)).map_or(y, |l| l.name.1.min(y));
        self.scroll_vertical_range_into_view(named, y + h - named);
    }

    pub(super) fn board_rects(&self, cx: &App) -> Vec<Rect> {
        if self.board.arrangement == CardArrangement::Lanes { self.lanes_plan(cx).rects } else { self.grid_rects() }
    }

    fn drag_over_lanes(
        &mut self,
        items: &[ItemId],
        pos: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let next = if self.filter.is_some() || !bounds.contains(&pos) {
            None
        } else {
            let assignment = self.build_lanes_assignment(cx);
            self.plan(&assignment).place_at(flat(self.board_local(pos))).map(|(lane, place_in_lane)| {
                let manuscript_slot = self.can_reorder(cx).then(|| {
                    let from = items.first().and_then(|id| self.cards.iter().position(|c| c == id));
                    let slot = cards::lane_slot(&assignment.card_lanes, lane, place_in_lane, from);
                    slot.or_else(|| from.is_none().then_some(self.cards.len()))
                });
                CardDrop::Lane { lane, place_in_lane, manuscript_slot: manuscript_slot.flatten() }
            })
        };
        if self.drop != next {
            self.drop = next;
            cx.notify();
        }
    }

    /// Drops `items` into `lane_idx` (and optionally manuscript/collection insertion `slot`)
    /// in Lanes view.
    pub fn drop_in_lanes(&mut self, lane_idx: usize, slot: Option<usize>, items: &[ItemId], cx: &mut Context<Self>) {
        self.drop = None;
        if self.filter.is_some() || items.is_empty() {
            cx.notify();
            return;
        }
        let assignment = self.build_lanes_assignment(cx);
        let Some(target_lane) = assignment.lanes.get(lane_idx) else {
            cx.notify();
            return;
        };
        let any_lane_change = items.iter().any(|id| match self.cards.iter().position(|c| c == id) {
            Some(idx) => assignment.card_lanes.get(idx).copied() != Some(lane_idx),
            None => true,
        });
        let meta_changes = if any_lane_change {
            let manifest = self.project.read(cx).project().manifest();
            cards::lane_meta_changes(manifest, &self.board.lanes, &target_lane.id)
        } else {
            Vec::new()
        };

        if let Some(container) = self.container.clone() {
            let place = slot.and_then(|s| self.lane_container_place(&container, s, items));
            if place.is_some() || !meta_changes.is_empty() {
                let result = self
                    .project
                    .update(cx, |p, cx| p.command(cx, |s| s.move_and_set_meta(items, place, &meta_changes)));
                self.dropped(result, items, cx);
            }
        } else if let Some(col_id) = self.manual_collection_id(cx) {
            let order = slot.map_or_else(Vec::new, |s| {
                let moving_set: HashSet<&ItemId> = items.iter().collect();
                let insert_at = (0..s.min(self.cards.len())).filter(|&i| !moving_set.contains(&self.cards[i])).count();
                let current = self.project.read(cx).project().manual_collection_members(&col_id);
                collections::drop_order(&current, items, |_| Some(insert_at))
            });
            let result = self
                .project
                .update(cx, |p, cx| p.command(cx, |s| s.place_in_collection(&col_id, items, &order, &meta_changes)));
            self.dropped(result, items, cx);
        } else {
            let on_board: Vec<ItemId> = items.iter().filter(|id| self.cards.contains(id)).cloned().collect();
            if !on_board.is_empty() && !meta_changes.is_empty() {
                let result = self
                    .project
                    .update(cx, |p, cx| p.command(cx, |s| s.move_and_set_meta(&on_board, None, &meta_changes)));
                self.dropped(result, &on_board, cx);
            }
        }
        cx.notify();
    }

    fn lane_container_place(&self, container: &ItemId, slot: usize, items: &[ItemId]) -> Option<Place> {
        let moving_set: HashSet<&ItemId> = items.iter().collect();
        let all_on_board = items.iter().all(|id| self.cards.contains(id));
        let remaining: Vec<&ItemId> = self.cards.iter().filter(|id| !moving_set.contains(id)).collect();
        let insert_at = (0..slot.min(self.cards.len()))
            .filter(|&i| !moving_set.contains(&self.cards[i]))
            .count();

        if all_on_board && collections::drop_order(&self.cards, items, |_| Some(insert_at)) == self.cards {
            return None;
        }

        if let Some(target) = remaining.get(insert_at) {
            Some(Place::Before((*target).clone()))
        } else {
            Some(Place::LastIn(container.clone()))
        }
    }

    fn lane_name(&self, index: usize, lane: &LaneDef, place: &LanePlace, over: bool, c: &Chrome) -> AnyElement {
        let (x, y, w, h) = place.name;
        let ink = match (over, &lane.id) {
            (true, _) => c.accent_text,
            (false, LaneId::Unassigned) => c.muted,
            (false, LaneId::Value(_)) => c.fg,
        };
        let count = i18n::format_int(place.cards.len());
        let label = SharedString::from(format!("{} {count}", lane.name));
        let dot = lane.color.as_deref().and_then(parse_hex).map(|color| {
            div().flex_none().size(px(DOT)).rounded_full().bg(c.label(color))
        });
        let name = div()
            .id(SharedString::from(format!("cards-lane-header-{index}")))
            .debug_selector(move || format!("cards-lane-header-{index}"))
            .role(Role::Heading)
            .aria_label(label)
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .flex();
        let count = div().flex_none().ui_small().text_color(c.muted).child(count);
        if self.layout.form.is_slip() {
            let em = 16.0;
            let taken = 8.0 + 20.0 + if dot.is_some() { DOT + 8.0 } else { 0.0 };
            let length = (cards::ems(&lane.name) * em * 1.1).clamp(em, (h - taken).max(em));
            let text = tategaki(lane.name.clone()).em(px(em)).pitch(px(w)).ink(ink).columns(1);
            name.flex_col()
                .items_center()
                .gap(px(8.0))
                .children(dot)
                .child(div().flex_none().child(text.h(px(length)).w(px(w))))
                .child(count)
                .into_any_element()
        } else {
            name.when(self.rtl, |d| d.flex_row_reverse())
                .items_center()
                .pb(px(8.0))
                .gap(px(8.0))
                .children(dot)
                .child(div().min_w_0().truncate().ui_list().text_color(ink).child(lane.name.clone()))
                .child(count)
                .into_any_element()
        }
    }

    pub(super) fn render_lanes(&self, moves: f32, all: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let assignment = self.build_lanes_assignment(cx);
        let plan = self.plan(&assignment);
        let slips = self.layout.form.is_slip();
        let count = self.cards.len();
        let (view_w, view_h) = (self.effective_viewport().0, self.viewport_h());
        let total_h = plan.height.max(view_h);
        let drop = match &self.drop {
            Some(CardDrop::Lane { lane, place_in_lane, manuscript_slot }) => {
                Some((*lane, *place_in_lane, manuscript_slot.is_some()))
            }
            _ => None,
        };

        let mut names = Vec::with_capacity(assignment.lanes.len());
        for (i, (lane, place)) in assignment.lanes.iter().zip(&plan.lanes).enumerate() {
            let over = drop.is_some_and(|(at, ..)| at == i);
            if slips && i > 0 {
                let side = self.layout.lanes_pad().0;
                let rule = div().absolute().left(px(side)).right(px(side)).top(px(place.top)).h(px(1.0)).bg(c.border);
                names.push(rule.into_any_element());
            }
            if over {
                let film = div().absolute().left_0().right_0().top(px(place.top)).h(px(place.height));
                let film = if c.eink { film.border_1().border_color(c.fg) } else { film.bg(c.accent.opacity(0.08)) };
                names.push(film.into_any_element());
            }
            names.push(self.lane_name(i, lane, place, over, c));
        }

        let mut shown = Vec::new();
        for i in self.drawn_rows(&plan.rects, total_h, all) {
            let draw = CardDraw { rect: plan.rects[i], scale: 1.0, drop_at: None };
            shown.extend(self.render_card(&self.cards[i], draw, c, cx));
        }
        let mark = drop.filter(|&(_, _, placed)| placed).and_then(|(lane, place, _)| plan.mark(lane, place));
        let bar = mark.map(|(x, y, h)| drop_bar(x, y, h, c));

        let measure = self.board_bounds.clone();
        let probe = canvas(move |bounds, _, _| measure.set(bounds), |_, _, _, _| {}).absolute().inset_0();
        let sheet = self.sheet_over(&plan.rects, 1.0, (0.0, 0.0, view_w, total_h), moves, c, cx);
        let board = div()
            .id("cards-lanes-board")
            .relative()
            .w_full()
            .h(px(total_h))
            .child(probe)
            .children(names)
            .children((count == 0).then(|| self.render_empty_hint(cx.lang(), c)))
            .children(shown)
            .children(bar)
            .children(self.render_rubber_band(c))
            .children(sheet)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::board_mouse_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.board_mouse_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.board_mouse_up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.board_mouse_up(cx)))
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                let items = ev.drag(cx).items.clone();
                this.drag_over_lanes(&items, ev.event.position, ev.bounds, cx);
            }))
            .on_drop(cx.listener(|this, d: &DraggedItems, _, cx| {
                if let Some(CardDrop::Lane { lane, manuscript_slot, .. }) = this.drop.clone() {
                    this.drop_in_lanes(lane, manuscript_slot, &d.items, cx);
                } else {
                    cx.notify();
                }
            }));

        div()
            .id("cards-scroll")
            .size_full()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.scroll)
            .child(board)
            .into_any_element()
    }
}
