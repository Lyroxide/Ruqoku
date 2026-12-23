//! The freeform board: cards wherever the writer put them, with arrows between
//! them.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Bounds, Context, CursorStyle, DragMoveEvent, InteractiveElement, IntoElement, KeyDownEvent,
    KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, ScrollEvent,
    Styled, Window, canvas, div, point, px,
};

use ruqoku_core::cards::{self, BoardKey, FreeformBoard, GridMove};
use ruqoku_core::project::{CardPos, ItemId, Place};
use ruqoku_editor::Translate;

use crate::popup::ContextMenuExt;
use crate::theme::Chrome;
use crate::tree::DraggedItems;

use super::arrows::{Arrow, DrawnArrow, arrow_menu};
use super::face::CardDraw;
use super::{BOARD_PAD, CardsView, FreeformFit, FreeformInteraction};

/// What is left free round a memo that lies over the board.
const AIR: f32 = 8.0;

impl CardsView {
    fn all_freeform_positions(&self, cx: &App) -> Vec<CardPos> {
        let p = self.project.read(cx).project();
        let board_key = BoardKey::for_subject(&self.subject);
        cards::freeform_resolve_positions(
            p,
            &self.all_cards,
            &board_key,
            &self.freeform.ephemeral,
            FreeformBoard {
                layout: self.layout,
                pad: BOARD_PAD,
                viewport_w: self.effective_viewport().0,
                rtl: self.rtl,
            },
        )
    }

    pub(super) fn resolve_freeform_positions(&self, cx: &App) -> Vec<CardPos> {
        let positions = self.all_freeform_positions(cx);
        if self.filter.is_none() {
            return positions;
        }
        // Visible cards form a subsequence. Resolve the whole board first so
        // that a filtered-out card never gives up its unpinned position.
        let mut visible = self.cards.iter().peekable();
        self.all_cards.iter().zip(positions)
            .filter_map(|(id, pos)| visible.next_if_eq(&id).map(|_| pos))
            .collect()
    }

    pub fn freeform_positions(&self, cx: &App) -> Vec<(ItemId, CardPos)> {
        self.cards.iter().cloned().zip(self.resolve_freeform_positions(cx)).collect()
    }

    pub fn freeform_zoom(&self) -> f32 {
        self.freeform.zoom
    }

    fn zoom_freeform_around(&mut self, next_zoom: f32, screen_anchor: (f32, f32), cx: &mut Context<Self>) {
        self.freeform.fit = FreeformFit::Manual;
        let next = if next_zoom.is_finite() {
            next_zoom.clamp(cards::FREEFORM_ZOOM.0, cards::FREEFORM_ZOOM.1)
        } else {
            1.0
        };
        if (next - self.freeform.zoom).abs() < 1e-4 {
            return;
        }
        let old = self.freeform.zoom;
        let (sx, sy) = screen_anchor;
        let bx = (sx - self.freeform.pan.0) / old;
        let by = (sy - self.freeform.pan.1) / old;
        self.freeform.zoom = next;
        self.freeform.pan = (sx - bx * next, sy - by * next);
        cx.notify();
    }

    pub fn set_freeform_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let (vw, vh) = self.effective_viewport();
        self.zoom_freeform_around(zoom, (vw * 0.5, vh * 0.5), cx);
    }

    pub fn zoom_freeform(&mut self, factor: f32, cx: &mut Context<Self>) {
        if factor.is_finite() && factor > 0.0 {
            self.set_freeform_zoom(self.freeform.zoom * factor, cx);
        }
    }

    pub fn reset_freeform_zoom(&mut self, cx: &mut Context<Self>) {
        self.set_freeform_zoom(1.0, cx);
    }

    fn fit_positions(&mut self, positions: &[CardPos]) {
        let (pan_x, pan_y, zoom) =
            cards::freeform_fit_viewport(positions, self.layout, self.effective_viewport(), BOARD_PAD);
        self.freeform.pan = (pan_x, pan_y);
        self.freeform.zoom = zoom;
    }

    pub(super) fn fit_to_pane(&mut self, cx: &App) {
        // The window manager can resize a newly opened pane. Follow its
        // measurements until the user moves the board or changes the zoom.
        if self.freeform.fit != FreeformFit::Manual && !self.all_cards.is_empty() {
            self.fit_positions(&self.all_freeform_positions(cx));
            self.freeform.fit = FreeformFit::Fitted;
        }
    }

    pub fn fit_freeform(&mut self, cx: &mut Context<Self>) {
        self.fit_positions(&self.resolve_freeform_positions(cx));
        self.freeform.fit = if self.filter.is_some() { FreeformFit::Manual } else { FreeformFit::Fitted };
        cx.notify();
    }

    pub fn freeform_pan(&self) -> (f32, f32) {
        self.freeform.pan
    }

    pub fn move_freeform_cards(&mut self, moves: &[(ItemId, CardPos)], cx: &mut Context<Self>) {
        if self.filter.is_some() || moves.is_empty() {
            return;
        }
        self.freeform.fit = FreeformFit::Manual;
        let board_key = BoardKey::for_subject(&self.subject);
        let storage_key = board_key.storage_key();
        let derived_to_pin: Vec<(ItemId, CardPos)> = {
            let p = self.project.read(cx).project();
            self.freeform_positions(cx)
                .into_iter()
                .filter(|(id, _)| {
                    !moves.iter().any(|(m, _)| m == id)
                        && match &storage_key {
                            Some(key) => p.item(id).is_some_and(|it| it.card_position(key).is_none()),
                            None => !self.freeform.ephemeral.contains_key(id),
                        }
                })
                .collect()
        };
        let moves = &[moves, derived_to_pin.as_slice()].concat();
        match storage_key {
            Some(storage_key) => {
                let unchanged = {
                    let p = self.project.read(cx).project();
                    moves.iter().all(|(id, pos)| {
                        p.item(id).and_then(|it| it.card_position(&storage_key)) == Some(*pos)
                    })
                };
                if unchanged {
                    return;
                }
                if let Err(e) =
                    self.project.update(cx, |p, cx| p.command(cx, |s| s.set_card_positions(&storage_key, moves)))
                {
                    self.refused(e, cx);
                }
                cx.notify();
            }
            None => {
                for (id, pos) in moves {
                    self.freeform.ephemeral.insert(id.clone(), *pos);
                }
                cx.notify();
            }
        }
    }

    pub fn tidy_freeform(&mut self, cx: &mut Context<Self>) {
        if self.filter.is_some() || self.cards.is_empty() {
            return;
        }
        let positions = self.resolve_freeform_positions(cx);
        let tidied = cards::freeform_tidy(&positions, self.layout, BOARD_PAD, self.rtl);
        let moves: Vec<(ItemId, CardPos)> = self.cards.iter().cloned().zip(tidied).collect();
        self.move_freeform_cards(&moves, cx);
    }

    pub(super) fn step_freeform_selection(&mut self, dir: GridMove, extend: bool, cx: &mut Context<Self>) {
        let positions = self.resolve_freeform_positions(cx);
        let cur = self.cursor.as_ref().and_then(|c| self.cards.iter().position(|id| id == c));
        let next_idx = match cur {
            Some(i) => cards::freeform_step_index(i, &positions, dir),
            None => 0,
        };
        let id = self.cards[next_idx].clone();
        if let Some(&pos) = positions.get(next_idx) {
            self.pan_freeform_pos_into_view(pos, cx);
        }
        if extend {
            self.select_range(&id, cx);
        } else {
            self.select_only(&id, cx);
        }
    }

    pub(super) fn pan_freeform_pos_into_view(&mut self, pos: CardPos, cx: &mut Context<Self>) {
        let (vw, vh) = self.effective_viewport();
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        let (card_w, card_h) = self.layout.card_size();
        let zoom = self.freeform.zoom;
        let sx = pos.x_f32() * zoom + self.freeform.pan.0;
        let sy = pos.y_f32() * zoom + self.freeform.pan.1;
        let sw = card_w * zoom;
        let sh = card_h * zoom;
        let margin = BOARD_PAD;
        let mut dx = 0.0f32;
        let mut dy = 0.0f32;
        if sx < margin {
            dx = margin - sx;
        } else if sx + sw > vw - margin {
            dx = (vw - margin) - (sx + sw);
        }
        if sy < margin {
            dy = margin - sy;
        } else if sy + sh > vh - margin {
            dy = (vh - margin) - (sy + sh);
        }
        if dx.abs() > 0.5 || dy.abs() > 0.5 {
            // Not under a memo either, if there is room beside it.
            let view = (margin, margin, vw - 2.0 * margin, vh - 2.0 * margin);
            let (x, y) = (sx + dx, sy + dy);
            let (x, y) = cards::clear_of((x, y, sw, sh), view, &self.slips_in_view()).unwrap_or((x, y));
            self.freeform.fit = FreeformFit::Manual;
            self.freeform.pan.0 += x - sx;
            self.freeform.pan.1 += y - sy;
            cx.notify();
        }
    }

    /// Takes in where memos lie in the window.
    pub(crate) fn set_slips(&mut self, slips: Vec<Bounds<Pixels>>) {
        self.slips = slips;
    }

    pub(crate) fn slips(&self) -> &[Bounds<Pixels>] {
        &self.slips
    }

    /// The memos over the board where it is drawn, each with some air.
    pub(super) fn slips_in_view(&self) -> Vec<cards::Rect> {
        let view = self.freeform_bounds.get();
        let over = self.slips.iter().filter(|s| s.intersects(&view));
        over.map(|s| {
            let at = s.origin - view.origin;
            let (w, h) = (s.size.width.as_f32(), s.size.height.as_f32());
            (at.x.as_f32() - AIR, at.y.as_f32() - AIR, w + 2.0 * AIR, h + 2.0 * AIR)
        })
        .collect()
    }

    /// What they cover of the board itself, as it is panned and zoomed now.
    pub(super) fn slips_on_board(&self) -> Vec<cards::Rect> {
        let (zoom, (pan_x, pan_y)) = (self.freeform.zoom.max(cards::FREEFORM_ZOOM.0), self.freeform.pan);
        let over = self.slips_in_view().into_iter();
        over.map(|(x, y, w, h)| ((x - pan_x) / zoom, (y - pan_y) / zoom, w / zoom, h / zoom)).collect()
    }

    pub(super) fn freeform_local(&self, window_pos: Point<Pixels>) -> Point<Pixels> {
        let origin = self.freeform_bounds.get().origin;
        point(window_pos.x - origin.x, window_pos.y - origin.y)
    }

    fn screen_to_board(&self, local: Point<Pixels>) -> (f32, f32) {
        let z = self.freeform.zoom.max(cards::FREEFORM_ZOOM.0);
        ((local.x.as_f32() - self.freeform.pan.0) / z, (local.y.as_f32() - self.freeform.pan.1) / z)
    }

    fn freeform_scroll(&mut self, ev: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.freeform.order_preview.is_some() {
            return;
        }
        let d = ev.delta.pixel_delta(px(20.0));
        if ev.modifiers.secondary(cx) {
            let dy = d.y.as_f32();
            if dy.abs() > 0.01 {
                let local = self.freeform_local(ev.position);
                let factor = (1.0 + dy * 0.004).clamp(0.7, 1.4);
                self.zoom_freeform_around(
                    self.freeform.zoom * factor,
                    (local.x.as_f32(), local.y.as_f32()),
                    cx,
                );
            }
        } else {
            let (mut dx, mut dy) = (d.x.as_f32(), d.y.as_f32());
            if ev.modifiers.shift && dx.abs() < 0.01 {
                dx = dy;
                dy = 0.0;
            }
            if dx.abs() > 0.01 || dy.abs() > 0.01 {
                self.freeform.fit = FreeformFit::Manual;
                self.freeform.pan.0 += dx;
                self.freeform.pan.1 += dy;
                cx.notify();
            }
        }
    }

    fn freeform_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        arrows: &[DrawnArrow],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_edit(false, window, cx);
        self.focus.focus(window, cx);
        let local = self.freeform_local(ev.position);
        let board_pt = self.screen_to_board(local);
        let positions = self.resolve_freeform_positions(cx);
        if cards::freeform_card_at_point(&positions, self.layout, board_pt).is_some() {
            return;
        }
        if let Some(arrow) = DrawnArrow::pick(arrows, local) {
            self.select_arrow(arrow, cx);
            if ev.button == MouseButton::Left && ev.click_count == 2 {
                self.edit_arrow_label(window, cx);
            }
        } else if ev.button == MouseButton::Left {
            self.start_rubber_band(ev, local, cx);
        } else if self.freeform.arrow.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn freeform_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key != "space" || ev.keystroke.modifiers.modified() || !self.focus.is_focused(window) {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        if !ev.is_held && matches!(self.freeform.interaction, FreeformInteraction::Idle) && self.rubber_band.is_none() {
            self.freeform.space_held = true;
            cx.notify();
        }
    }

    pub(super) fn freeform_key_up(&mut self, ev: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key == "space" && self.freeform.space_held {
            self.freeform.space_held = false;
            self.end_pan(MouseButton::Left, cx);
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn release_pan(&mut self, cx: &mut Context<Self>) {
        let panning = matches!(self.freeform.interaction, FreeformInteraction::Panning { .. });
        if panning || self.freeform.space_held {
            self.freeform.space_held = false;
            if panning {
                self.freeform.interaction = FreeformInteraction::Idle;
            }
            cx.notify();
        }
    }

    fn start_pan(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Middle && !(ev.button == MouseButton::Left && self.freeform.space_held) {
            return;
        }
        // Capture before a card, label or the background can start its own drag.
        cx.stop_propagation();
        window.prevent_default();
        self.commit_edit(false, window, cx);
        self.focus.focus(window, cx);
        self.freeform.fit = FreeformFit::Manual;
        self.freeform.interaction =
            FreeformInteraction::Panning { button: ev.button, start_window: ev.position, start_pan: self.freeform.pan };
        cx.notify();
    }

    fn freeform_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let local = self.freeform_local(ev.position);
        if let FreeformInteraction::Connecting { pointer, .. } = &mut self.freeform.interaction {
            if ev.pressed_button == Some(MouseButton::Left) {
                *pointer = local;
            } else {
                self.freeform.interaction = FreeformInteraction::Idle;
            }
            cx.notify();
            return;
        }
        if let FreeformInteraction::Panning { button, start_window, start_pan } = self.freeform.interaction {
            if ev.pressed_button == Some(button) {
                self.freeform.pan = (
                    start_pan.0 + (ev.position.x - start_window.x).as_f32(),
                    start_pan.1 + (ev.position.y - start_window.y).as_f32(),
                );
                cx.notify();
            } else {
                self.freeform.interaction = FreeformInteraction::Idle;
                cx.notify();
            }
            return;
        }
        let Some((start, current)) = self.drag_rubber_band(ev, local, cx) else { return };
        let a_board = self.screen_to_board(start);
        let b_board = self.screen_to_board(current);
        let positions = self.resolve_freeform_positions(cx);
        let indices = cards::freeform_cards_in_rect(&positions, self.layout, a_board, b_board);
        self.apply_rubber_band_indices(indices, cx);
        cx.notify();
    }

    fn freeform_mouse_up(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        if let FreeformInteraction::Connecting { from, .. } = &self.freeform.interaction {
            let from = from.clone();
            self.freeform.interaction = FreeformInteraction::Idle;
            let point = self.screen_to_board(self.freeform_local(ev.position));
            let positions = self.resolve_freeform_positions(cx);
            if let Some(i) = cards::freeform_card_at_point(&positions, self.layout, point) {
                self.connect(Arrow { from, to: self.cards[i].clone() }, cx);
            }
            cx.notify();
        }
        self.board_mouse_up(cx);
    }

    fn end_pan(&mut self, released: MouseButton, cx: &mut Context<Self>) {
        if matches!(self.freeform.interaction, FreeformInteraction::Panning { button, .. } if button == released) {
            self.freeform.interaction = FreeformInteraction::Idle;
            cx.notify();
        }
    }

    fn drag_over_freeform(&mut self, ev: &DragMoveEvent<DraggedItems>, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            return;
        }
        let dragged = ev.drag(cx);
        let all_on_board = !dragged.items.is_empty() && dragged.items.iter().all(|id| self.cards.contains(id));
        if all_on_board {
            self.freeform.arrow = None;
            self.freeform.external_drop_pos = None;
            let zoom = self.freeform.zoom.max(cards::FREEFORM_ZOOM.0);
            match &mut self.freeform.interaction {
                FreeformInteraction::DraggingCards { start_window, delta, .. } => {
                    let dx = (ev.event.position.x - start_window.x).as_f32() / zoom;
                    let dy = (ev.event.position.y - start_window.y).as_f32() / zoom;
                    *delta = (dx, dy);
                }
                _ => {
                    let start_window = self.freeform.grab.as_ref().map(|(_, p)| *p).unwrap_or(ev.event.position);
                    let resolved = self.resolve_freeform_positions(cx);
                    let items: Vec<(ItemId, CardPos)> = dragged
                        .items
                        .iter()
                        .filter_map(|id| {
                            let idx = self.cards.iter().position(|c| c == id)?;
                            Some((id.clone(), *resolved.get(idx)?))
                        })
                        .collect();
                    let dx = (ev.event.position.x - start_window.x).as_f32() / zoom;
                    let dy = (ev.event.position.y - start_window.y).as_f32() / zoom;
                    self.freeform.interaction = FreeformInteraction::DraggingCards {
                        items,
                        start_window,
                        delta: (dx, dy),
                    };
                }
            }
            cx.notify();
        } else {
            let local = self.freeform_local(ev.event.position);
            self.freeform.external_drop_pos = Some(self.screen_to_board(local));
        }
    }

    fn drop_in_freeform(&mut self, d: &DraggedItems, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            return;
        }
        self.freeform.grab = None;
        let ext_pos = self.freeform.external_drop_pos.take();
        if let FreeformInteraction::DraggingCards { items, delta: (dx, dy), .. } =
            std::mem::replace(&mut self.freeform.interaction, FreeformInteraction::Idle)
        {
            let moves: Vec<(ItemId, CardPos)> = items
                .into_iter()
                .filter_map(|(id, p0)| {
                    let pos = CardPos::new((p0.x() + f64::from(dx)).round(), (p0.y() + f64::from(dy)).round())?;
                    Some((id, pos))
                })
                .collect();
            self.move_freeform_cards(&moves, cx);
            cx.notify();
            return;
        }

        if d.items.is_empty() || d.items.iter().all(|id| self.cards.contains(id)) {
            cx.notify();
            return;
        }
        if !self.can_reorder(cx) {
            cx.notify();
            return;
        }

        let (card_w, card_h) = self.layout.card_size();
        let gap = self.layout.gaps().0;
        let (bx, by) = ext_pos.unwrap_or_else(|| {
            let (vw, vh) = self.effective_viewport();
            self.screen_to_board(point(px(vw * 0.5), px(vh * 0.5)))
        });
        let base_x = (bx - card_w * 0.5).round();
        let base_y = (by - card_h * 0.5).round();
        let step_x = if self.rtl { -(card_w + gap) } else { card_w + gap };

        let mut moved_ok = false;
        if let Some(col_id) = self.manual_collection_id(cx) {
            match self.project.update(cx, |p, cx| p.add_to_collection(&col_id, &d.items, cx)) {
                Ok(_) => moved_ok = true,
                Err(e) => self.refused(e, cx),
            }
        } else if let Some(container) = self.container.clone() {
            match self.project.update(cx, |p, cx| p.command(cx, |s| s.move_items(&d.items, Place::LastIn(container)))) {
                Ok(()) => moved_ok = true,
                Err(e) => self.refused(e, cx),
            }
        }
        if moved_ok {
            self.refresh_cards(cx);
            let moves: Vec<(ItemId, CardPos)> = d
                .items
                .iter()
                .filter(|id| self.cards.contains(id))
                .enumerate()
                .filter_map(|(i, id)| {
                    let pos = CardPos::new(f64::from((base_x + i as f32 * step_x).round()), f64::from(base_y))?;
                    Some((id.clone(), pos))
                })
                .collect();
            self.move_freeform_cards(&moves, cx);
            self.select_kept(&d.items, cx);
        }
        cx.notify();
    }

    pub(super) fn render_freeform(&mut self, moves: f32, all: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let (card_w, card_h) = self.layout.card_size();
        let zoom = self.freeform.zoom;
        let (pan_x, pan_y) = self.freeform.pan;
        let positions = self.resolve_freeform_positions(cx);

        let live_drag: Vec<(ItemId, CardPos)> = match &self.freeform.interaction {
            FreeformInteraction::DraggingCards { items, delta: (dx, dy), .. } => items
                .iter()
                .filter_map(|(id, p0)| {
                    Some((id.clone(), CardPos::new(p0.x() + f64::from(*dx), p0.y() + f64::from(*dy))?))
                })
                .collect(),
            _ => Vec::new(),
        };

        let card_ids = self.cards.clone();
        // One set of screen rectangles for the cards, arrows and labels,
        // including the temporary positions under the pointer during a drag.
        let rects: Vec<_> = card_ids
            .iter()
            .zip(positions)
            .map(|(id, base_pos)| {
                let pos = live_drag.iter().find(|(did, _)| did == id).map(|(_, p)| *p).unwrap_or(base_pos);
                let sx = pos.x_f32() * zoom + pan_x;
                let sy = pos.y_f32() * zoom + pan_y;
                (sx, sy, card_w * zoom, card_h * zoom)
            })
            .collect();
        let arrows = Rc::new(self.drawn_arrows(&rects, cx));
        if self.freeform.arrow.as_ref().is_some_and(|a| !arrows.iter().any(|d| &d.arrow == a)) && self.editing.is_none()
        {
            self.freeform.arrow = None;
        }
        let (lines, label) = self.render_arrows(arrows.clone(), &rects, c, cx);
        let editor = self.arrow_editor(&arrows, cx);
        let handle = self.arrow_handle(&rects, c, cx);
        let right_arrows = arrows.clone();
        let weak = cx.entity().downgrade();
        let (view_w, view_h) = self.effective_viewport();
        // Those a little way out are drawn too, so none is cut in two as it
        // comes in, and one being written on keeps its field.
        let mut near = cards::cards_within(&rects, (-64.0, -64.0), (view_w + 64.0, view_h + 64.0));
        if all {
            near = (0..rects.len()).collect();
        } else if let Some(edited) = self.edited_card()
            && let Some(i) = card_ids.iter().position(|id| id == edited)
            && !near.contains(&i)
        {
            near.push(i);
        }
        let mut rendered_cards = Vec::with_capacity(near.len());
        for i in near {
            let draw = CardDraw { rect: rects[i], scale: zoom, drop_at: None };
            rendered_cards.extend(self.render_card(&card_ids[i], draw, c, cx));
        }
        let sheet = self.sheet_over(&rects, zoom, (0.0, 0.0, view_w, view_h), moves, c, cx);

        let fb_measure = self.freeform_bounds.clone();
        let freeform_probe = canvas(
            move |bounds, _, _| {
                fb_measure.set(bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let empty_hint = card_ids.is_empty().then(|| self.render_empty_hint(cx.lang(), c));
        let rubber_band_overlay = self.render_rubber_band(c);
        let panning = matches!(self.freeform.interaction, FreeformInteraction::Panning { .. });
        let hand = (panning || self.freeform.space_held).then(|| {
            div().absolute().inset_0().cursor(if panning { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
        });

        div()
            .id("cards-freeform-canvas")
            .debug_selector(|| "cards-freeform-canvas".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .child(freeform_probe)
            .children(empty_hint)
            .children(lines)
            .children(rendered_cards)
            .children(label)
            .children(handle)
            .children(rubber_band_overlay)
            .children(editor)
            .children(sheet)
            .children(hand)
            .on_scroll(cx.listener(Self::freeform_scroll))
            .capture_any_mouse_down(cx.listener(Self::start_pan))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev, w, cx| this.freeform_mouse_down(ev, &arrows, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev, w, cx| this.freeform_mouse_down(ev, &right_arrows, w, cx)),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.freeform_mouse_move(ev, cx)))
            .capture_any_mouse_up(cx.listener(|this, ev: &MouseUpEvent, _, cx| this.end_pan(ev.button, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| this.freeform_mouse_up(ev, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if matches!(this.freeform.interaction, FreeformInteraction::Connecting { .. }) {
                        this.cancel_arrow(cx);
                    }
                    this.end_pan(MouseButton::Left, cx);
                    this.board_mouse_up(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| this.end_pan(ev.button, cx)),
            )
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                this.drag_over_freeform(ev, cx);
            }))
            .on_drop(cx.listener(|this, d: &DraggedItems, _, cx| {
                cx.stop_propagation();
                this.drop_in_freeform(d, cx);
            }))
            .context_menu(move |menu, _, cx| arrow_menu(&weak, menu, cx))
            .into_any_element()
    }
}
