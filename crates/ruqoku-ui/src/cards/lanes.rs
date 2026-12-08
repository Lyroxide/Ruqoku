use std::collections::HashSet;

use gpui_kit::{
    AnyElement, Bounds, Context, DragMoveEvent, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, point, prelude::*, px,
};

use ruqoku_core::cards::{self, GridMove, LaneAssignment, LaneId};
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, Place};
use ruqoku_editor::Translate;

use crate::theme::{Chrome, parse_hex};
use crate::tree::DraggedItems;

use super::{BOARD_PAD, CardDraw, CardDrop, CardsView, RubberBand};

const LANE_HEADER_WIDTH: f32 = 152.0;

impl CardsView {
    fn build_lanes_assignment(&self, cx: &gpui_kit::App) -> LaneAssignment {
        let unassigned = cx.t("cards.unassigned");
        let p = self.project.read(cx).project();
        cards::build_lanes(p, &self.cards, &self.board.lanes, &unassigned)
    }

    pub(super) fn step_lanes_selection(&mut self, dir: GridMove, extend: bool, cx: &mut Context<Self>) {
        let assignment = self.build_lanes_assignment(cx);
        let rtl = Self::is_rtl(cx);
        let cur = self.cursor.as_ref().and_then(|c| self.cards.iter().position(|id| id == c));
        let next_idx = match cur {
            Some(i) => cards::lane_step_index(i, &assignment.card_lanes, dir, rtl),
            None => 0,
        };
        let id = self.cards[next_idx].clone();
        self.scroll_lane_card_into_view(next_idx, cx);
        if extend {
            self.select_range(&id, cx);
        } else {
            self.select_only(&id, cx);
        }
    }

    pub(super) fn scroll_lane_card_into_view(&self, index: usize, cx: &gpui_kit::App) {
        let assignment = self.build_lanes_assignment(cx);
        let Some(&lane_idx) = assignment.card_lanes.get(index) else { return };
        let rtl = Self::is_rtl(cx);
        let (x, y, w, h) = cards::lane_card_rect(index, self.cards.len(), lane_idx, self.layout, BOARD_PAD, rtl);

        let viewport_h = self.viewport_height.get().max(self.scroll.bounds().size.height.as_f32());
        self.scroll_vertical_range_into_view(y, h, viewport_h);

        let viewport_w = self.lanes_scroll_x.bounds().size.width.as_f32();
        let avail_w = if viewport_w > 0.0 {
            viewport_w
        } else {
            (self.effective_viewport_width() - LANE_HEADER_WIDTH).max(0.0)
        };
        if avail_w > 0.0 {
            let off = self.lanes_scroll_x.offset();
            let visible_left = -off.x.as_f32();
            let visible_right = visible_left + avail_w;
            let left = (x - BOARD_PAD).max(0.0);
            let right = x + w + BOARD_PAD;
            let new_x = if left < visible_left {
                -left
            } else if right > visible_right {
                -(right - avail_w).max(0.0)
            } else {
                off.x.as_f32()
            };
            if (new_x - off.x.as_f32()).abs() > 0.5 {
                self.lanes_scroll_x.set_offset(point(px(new_x), off.y));
            }
        }
    }

    fn lanes_board_local(&self, window_pos: Point<Pixels>) -> Point<Pixels> {
        let origin = self.lanes_board_bounds.get().origin;
        point(window_pos.x - origin.x, window_pos.y - origin.y)
    }

    fn drag_over_lanes(&mut self, pos: Point<Pixels>, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let next = if !bounds.contains(&pos) {
            None
        } else {
            let local = self.lanes_board_local(pos);
            let assignment = self.build_lanes_assignment(cx);
            let (_, card_h) = self.layout.card_size();
            let rtl = Self::is_rtl(cx);
            cards::lane_at_y(local.y.as_f32(), assignment.lanes.len(), card_h).map(|lane| {
                let slot = self
                    .can_reorder(cx)
                    .then(|| cards::lane_drop_slot(local.x.as_f32(), self.cards.len(), self.layout, BOARD_PAD, rtl));
                CardDrop::Lane { lane, slot }
            })
        };
        if self.drop != next {
            self.drop = next;
            cx.notify();
        }
    }

    /// Drops `items` into `lane_idx` (and optionally manuscript/collection insertion `slot`)
    /// in Lanes view (CD-6, CD-8, CD-9, MD-7).
    pub fn drop_in_lanes(&mut self, lane_idx: usize, slot: Option<usize>, items: &[ItemId], cx: &mut Context<Self>) {
        self.drop = None;
        if items.is_empty() {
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

        enum LaneDropMode {
            Container(ItemId),
            ManualCollection(String),
            MetadataOnly,
        }

        let mode = if let Some(container) = self.container.clone() {
            LaneDropMode::Container(container)
        } else if let Some(col_id) = self.manual_collection_id(cx) {
            LaneDropMode::ManualCollection(col_id)
        } else {
            LaneDropMode::MetadataOnly
        };

        match mode {
            LaneDropMode::Container(container) => {
                let place = slot.and_then(|s| self.lane_container_place(&container, s, items));
                if place.is_some() || !meta_changes.is_empty() {
                    match self
                        .project
                        .update(cx, |p, cx| p.command(cx, |s| s.move_and_set_meta(items, place, &meta_changes)))
                    {
                        Ok(()) => {
                            self.refresh_cards(cx);
                            self.select_kept(items, cx);
                        }
                        Err(e) => self.refused(e, cx),
                    }
                }
            }
            LaneDropMode::ManualCollection(col_id) => {
                let mut ok = true;
                if let Some(s) = slot {
                    let moving_set: HashSet<&ItemId> = items.iter().collect();
                    let insert_at = (0..s.min(self.cards.len()))
                        .filter(|&i| !moving_set.contains(&self.cards[i]))
                        .count();
                    let _ = self.project.update(cx, |p, cx| p.add_to_collection(&col_id, items, cx));
                    let current = self.project.read(cx).project().manual_collection_members(&col_id);
                    let moving: Vec<ItemId> = current.iter().filter(|id| moving_set.contains(*id)).cloned().collect();
                    if !moving.is_empty() {
                        let mut remaining: Vec<ItemId> =
                            current.iter().filter(|id| !moving_set.contains(*id)).cloned().collect();
                        let pos = insert_at.min(remaining.len());
                        remaining.splice(pos..pos, moving);
                        if remaining != current
                            && let Err(e) =
                                self.project.update(cx, |p, cx| p.reorder_collection_items(&col_id, &remaining, cx))
                        {
                            self.refused(e, cx);
                            ok = false;
                        }
                    }
                }
                if ok && !meta_changes.is_empty() {
                    if let Err(e) = self
                        .project
                        .update(cx, |p, cx| p.command(cx, |s| s.move_and_set_meta(items, None, &meta_changes)))
                    {
                        self.refused(e, cx);
                        ok = false;
                    }
                }
                if ok {
                    self.refresh_cards(cx);
                    self.select_kept(items, cx);
                }
            }
            LaneDropMode::MetadataOnly => {
                let on_board: Vec<ItemId> = items.iter().filter(|id| self.cards.contains(id)).cloned().collect();
                if !on_board.is_empty() && !meta_changes.is_empty() {
                    match self
                        .project
                        .update(cx, |p, cx| p.command(cx, |s| s.move_and_set_meta(&on_board, None, &meta_changes)))
                    {
                        Ok(()) => {
                            self.refresh_cards(cx);
                            self.select_kept(&on_board, cx);
                        }
                        Err(e) => self.refused(e, cx),
                    }
                }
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

        if all_on_board {
            let moving_in_order: Vec<ItemId> =
                self.cards.iter().filter(|id| moving_set.contains(id)).cloned().collect();
            let mut proposed: Vec<ItemId> = remaining.iter().map(|id| (*id).clone()).collect();
            let pos = insert_at.min(proposed.len());
            proposed.splice(pos..pos, moving_in_order);
            if proposed == self.cards {
                return None;
            }
        }

        if let Some(target) = remaining.get(insert_at) {
            Some(Place::Before((*target).clone()))
        } else {
            Some(Place::LastIn(container.clone()))
        }
    }

    fn lanes_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        self.focus.focus(window, cx);
        let local = self.lanes_board_local(ev.position);
        let assignment = self.build_lanes_assignment(cx);
        let rtl = Self::is_rtl(cx);
        if cards::lane_card_at_point(
            &assignment.card_lanes,
            self.layout,
            BOARD_PAD,
            rtl,
            (local.x.as_f32(), local.y.as_f32()),
        )
        .is_some()
        {
            return;
        }
        let additive = ev.modifiers.secondary(cx) || ev.modifiers.shift;
        if !additive {
            self.clear_selection(cx);
        }
        self.rubber_band = Some(RubberBand {
            start: local,
            current: local,
            base: if additive { self.selection.clone() } else { Vec::new() },
            additive,
        });
        cx.notify();
    }

    fn lanes_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            if self.rubber_band.take().is_some() {
                cx.notify();
            }
            return;
        }
        let local = self.lanes_board_local(ev.position);
        let Some(rb) = &mut self.rubber_band else { return };
        rb.current = local;
        let (start, current, base, additive) = (rb.start, rb.current, rb.base.clone(), rb.additive);
        let assignment = self.build_lanes_assignment(cx);
        let rtl = Self::is_rtl(cx);
        let indices = cards::lane_cards_in_rect(
            &assignment.card_lanes,
            self.layout,
            BOARD_PAD,
            rtl,
            (start.x.as_f32(), start.y.as_f32()),
            (current.x.as_f32(), current.y.as_f32()),
        );
        self.apply_rubber_band_indices(indices, base, additive, cx);
        cx.notify();
    }

    pub(super) fn render_lanes(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let rtl = Self::is_rtl(cx);
        let (_, card_h) = self.layout.card_size();
        let lane_h = cards::lane_height(card_h);
        let assignment = self.build_lanes_assignment(cx);
        let count = self.cards.len();
        let lane_count = assignment.lanes.len();
        let (board_w, board_h) = cards::lane_board_size(count, lane_count, self.layout, BOARD_PAD);
        let viewport_w = self.effective_viewport_width();
        let viewport_h = self.viewport_height.get().max(self.scroll.bounds().size.height.as_f32());
        let avail_w = (viewport_w - LANE_HEADER_WIDTH).max(1.0);
        let total_h = board_h.max(viewport_h);
        let dragging = cx.has_active_drag();
        let drop_lane = match &self.drop {
            Some(CardDrop::Lane { lane, slot }) if dragging => Some((*lane, *slot)),
            _ => None,
        };

        let mut lane_counts = vec![0usize; lane_count];
        for &li in &assignment.card_lanes {
            if let Some(slot) = lane_counts.get_mut(li) {
                *slot += 1;
            }
        }

        let mut header_rows = Vec::with_capacity(lane_count);
        let mut band_els = Vec::with_capacity(lane_count);
        for (li, lane) in assignment.lanes.iter().enumerate() {
            let parsed_color = lane.color.as_deref().and_then(parse_hex);
            let bar_color = parsed_color.unwrap_or(c.border);
            let is_drop = drop_lane.is_some_and(|(dl, _)| dl == li);
            let is_unassigned = lane.id == LaneId::Unassigned;

            header_rows.push(
                div()
                    .id(SharedString::from(format!("cards-lane-header-{li}")))
                    .h(px(lane_h))
                    .w_full()
                    .border_b_1()
                    .border_color(c.border.opacity(0.6))
                    .flex()
                    .items_center()
                    .when(is_drop, |d| d.bg(c.accent.opacity(0.10)))
                    .child(div().w(px(4.0)).h_full().flex_none().bg(bar_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2p5()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_unassigned { c.muted } else { c.fg })
                                    .child(lane.name.clone()),
                            )
                            .child(div().text_xs().text_color(c.muted).child(i18n::format_int(lane_counts[li]))),
                    ),
            );

            band_els.push(
                div()
                    .absolute()
                    .left_0()
                    .top(px(li as f32 * lane_h))
                    .w_full()
                    .h(px(lane_h))
                    .border_b_1()
                    .border_color(if is_drop { c.accent.opacity(0.7) } else { c.border.opacity(0.45) })
                    .when_some(parsed_color, |d, col| d.bg(col.opacity(0.06)))
                    .when(is_drop, |d| d.bg(c.accent.opacity(0.08)).border_t_1().border_color(c.accent.opacity(0.7))),
            );
        }

        let card_ids = self.cards.clone();
        let mut rendered_cards = Vec::with_capacity(card_ids.len());
        for (i, id) in card_ids.iter().enumerate() {
            let li = assignment.card_lanes[i];
            let rect = cards::lane_card_rect(i, count, li, self.layout, BOARD_PAD, rtl);
            if let Some(el) = self.render_card_box(id, CardDraw { rect, scale: 1.0, drop_at: None, rtl }, c, cx) {
                rendered_cards.push(el);
            }
        }

        let drop_guides: Vec<AnyElement> = match drop_lane {
            Some((target_lane, Some(slot))) => {
                let bx = cards::lane_drop_bar_x(slot, count, self.layout, BOARD_PAD, rtl);
                let guide = div()
                    .absolute()
                    .left(px(bx - 0.5))
                    .top_0()
                    .w(px(1.0))
                    .h(px(board_h))
                    .bg(c.accent.opacity(0.35))
                    .into_any_element();
                let bar = div()
                    .absolute()
                    .left(px(bx - 1.5))
                    .top(px(target_lane as f32 * lane_h + 4.0))
                    .w(px(3.0))
                    .h(px((lane_h - 8.0).max(4.0)))
                    .rounded_full()
                    .bg(c.accent)
                    .into_any_element();
                vec![guide, bar]
            }
            _ => Vec::new(),
        };

        let lb_measure = self.lanes_board_bounds.clone();
        let lanes_board_probe = canvas(
            move |bounds, _, _| {
                lb_measure.set(bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let empty_hint = (count == 0).then(|| Self::render_empty_hint(lang, c));
        let rubber_band_overlay = self.render_rubber_band(c);

        let lanes_board = div()
            .id("cards-lanes-board")
            .relative()
            .w(px(board_w.max(avail_w)))
            .h(px(total_h))
            .child(lanes_board_probe)
            .children(band_els)
            .children(empty_hint)
            .children(rendered_cards)
            .children(drop_guides)
            .children(rubber_band_overlay)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::lanes_mouse_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.lanes_mouse_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.board_mouse_up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.board_mouse_up(cx)))
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                this.drag_over_lanes(ev.event.position, ev.bounds, cx);
            }))
            .on_drop(cx.listener(|this, d: &DraggedItems, _, cx| {
                cx.stop_propagation();
                if let Some(CardDrop::Lane { lane, slot }) = this.drop.clone() {
                    this.drop_in_lanes(lane, slot, &d.items, cx);
                } else {
                    cx.notify();
                }
            }));

        let row = div()
            .id("cards-lanes-row")
            .flex()
            .w_full()
            .h(px(total_h))
            .child(
                div()
                    .id("cards-lane-headers")
                    .w(px(LANE_HEADER_WIDTH))
                    .flex_none()
                    .h_full()
                    .border_r_1()
                    .border_color(c.border)
                    .bg(c.bg)
                    .flex()
                    .flex_col()
                    .children(header_rows),
            )
            .child(
                div()
                    .id("cards-lanes-scroll-x")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.lanes_scroll_x)
                    .child(lanes_board),
            );

        div()
            .id("cards-scroll")
            .size_full()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.scroll)
            .child(row)
            .into_any_element()
    }
}
