//! The arrows between cards on the freeform board.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Hsla, MouseButton, MouseDownEvent, PathBuilder, Pixels, Point, Role,
    SharedString, WeakEntity, Window, canvas, div, point, prelude::*, px,
};

use ruqoku_core::cards::{BoardKey, CardArrangement, CardArrow, Rect, contains_point, freeform_connected_group};
use ruqoku_core::project::{CardLinkChange, ItemId};
use ruqoku_editor::Translate;

use super::{CardEdit, CardsView, FreeformInteraction};
use crate::scale;
use crate::theme::Chrome;
use crate::widgets::{self, act};

/// How long an arrow's head is, and how far the arrow keeps from its cards.
const ARROW_HEAD: f32 = 8.0;
const ARROW_GAP: f32 = 9.0;
const LABEL_HEIGHT: f32 = 22.0;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Arrow {
    pub from: ItemId,
    pub to: ItemId,
}

impl Arrow {
    fn reversed(&self) -> Self {
        Self { from: self.to.clone(), to: self.from.clone() }
    }
}

pub(super) struct DrawnArrow {
    pub arrow: Arrow,
    line: CardArrow,
    label: String,
    reciprocal: bool,
}

impl DrawnArrow {
    pub(super) fn pick(arrows: &[Self], local: Point<Pixels>) -> Option<Arrow> {
        let p = (local.x.as_f32(), local.y.as_f32());
        arrows
            .iter()
            .map(|a| (a, a.line.distance(p)))
            .filter(|(_, d)| *d <= 6.0)
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(a, _)| a.arrow.clone())
    }
}

impl CardsView {
    fn arrow_board(&self) -> Option<String> {
        if self.board.arrangement != CardArrangement::Freeform {
            return None;
        }
        BoardKey::for_subject(&self.subject).storage_key()
    }

    pub(super) fn connected_group(&self, target: &ItemId, cx: &App) -> Option<Vec<ItemId>> {
        let board = self.arrow_board()?;
        let anchor = self.anchor.as_ref()?;
        freeform_connected_group(self.project.read(cx).project(), &board, &self.cards, anchor, target)
    }

    pub(super) fn has_arrow(&self, arrow: &Arrow, cx: &App) -> bool {
        let Some(board) = self.arrow_board() else { return false };
        self.project.read(cx).project().item(&arrow.from).is_some_and(|it| it.card_link(&board, &arrow.to).is_some())
    }

    pub(super) fn select_arrow(&mut self, arrow: Arrow, cx: &mut Context<Self>) {
        self.clear_selection(cx);
        self.freeform.arrow = Some(arrow);
        self.rubber_band = None;
        cx.notify();
    }

    pub(super) fn cancel_arrow(&mut self, cx: &mut Context<Self>) {
        if matches!(self.freeform.interaction, FreeformInteraction::Connecting { .. }) {
            self.freeform.interaction = FreeformInteraction::Idle;
        } else if self.freeform.arrow.take().is_none() {
            cx.propagate();
            return;
        }
        cx.notify();
    }

    fn change_arrow(&mut self, arrow: Arrow, change: CardLinkChange, cx: &mut Context<Self>) {
        let Some(board) = self.arrow_board() else { return };
        if !self.cards.contains(&arrow.from) || !self.cards.contains(&arrow.to) {
            return;
        }
        let selected = match &change {
            CardLinkChange::Remove => None,
            CardLinkChange::Set(_) => Some(arrow.clone()),
            CardLinkChange::Reverse => Some(arrow.reversed()),
        };
        match self
            .project
            .update(cx, |m, cx| m.command(cx, |p| p.change_card_link(&board, &arrow.from, &arrow.to, change)))
        {
            Ok(()) => match selected {
                Some(next) => self.select_arrow(next, cx),
                None => self.clear_selection(cx),
            },
            Err(e) => self.refused(e, cx),
        }
    }

    pub(super) fn can_connect(&self, cx: &App) -> bool {
        let [from, to] = self.selection.as_slice() else { return false };
        self.arrow_board().is_some() && !self.has_arrow(&Arrow { from: from.clone(), to: to.clone() }, cx)
    }

    pub(super) fn connect_selection(&mut self, cx: &mut Context<Self>) {
        // The selection vector retains click order, unlike selection(),
        // which returns cards in manuscript order.
        if let [from, to] = self.selection.as_slice() {
            self.connect(Arrow { from: from.clone(), to: to.clone() }, cx);
        }
    }

    pub(super) fn connect(&mut self, arrow: Arrow, cx: &mut Context<Self>) {
        if arrow.from != arrow.to && !self.has_arrow(&arrow, cx) {
            self.change_arrow(arrow, CardLinkChange::Set(String::new()), cx);
        }
    }

    pub(super) fn reverse_arrow(&mut self, cx: &mut Context<Self>) {
        if let Some(arrow) = self.freeform.arrow.clone()
            && !self.has_arrow(&arrow.reversed(), cx)
        {
            self.change_arrow(arrow, CardLinkChange::Reverse, cx);
        }
    }

    pub(super) fn remove_arrow(&mut self, cx: &mut Context<Self>) {
        if let Some(arrow) = self.freeform.arrow.clone() {
            self.change_arrow(arrow, CardLinkChange::Remove, cx);
        }
    }

    pub(super) fn edit_arrow_label(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(arrow) = self.freeform.arrow.clone() else { return };
        let Some(board) = self.arrow_board() else { return };
        let p = self.project.read(cx).project();
        let Some(link) = p.item(&arrow.from).and_then(|it| it.card_link(&board, &arrow.to)) else { return };
        let label = link.label.clone();
        let hint = cx.t("cards.arrow_label");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(label));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.commit_edit(true, window, cx),
            InputEvent::Blur => this.commit_edit(false, window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.editing = Some(CardEdit::Arrow { arrow, input, _sub: sub });
        cx.notify();
    }

    pub(super) fn commit_arrow_label(&mut self, arrow: Arrow, label: &str, cx: &mut Context<Self>) {
        let Some(board) = self.arrow_board() else { return };
        let p = self.project.read(cx).project();
        if p.item(&arrow.from).and_then(|it| it.card_link(&board, &arrow.to)).is_some_and(|l| l.label != label) {
            self.change_arrow(arrow, CardLinkChange::Set(label.into()), cx);
        }
    }

    pub(super) fn arrow_handle(
        &self,
        rects: &[Rect],
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let [id] = self.selection.as_slice() else { return None };
        if self.editing.is_some()
            || self.freeform.space_held
            || !matches!(self.freeform.interaction, FreeformInteraction::Idle)
        {
            return None;
        }
        self.arrow_board()?;
        let (x, y, w, h) = rects[self.cards.iter().position(|i| i == id)?];
        let from = id.clone();
        let hint = cx.t("cards.arrow_handle");
        let hover = widgets::blend_hsla(c.raised, c.accent, 0.22);
        // Keep the centre of the edge clear for horizontal arrowheads.
        let handle_y = (h * 0.25).clamp(11.0, 28.0);
        Some(
            div()
                .id("arrow-handle")
                .debug_selector(|| "arrow-handle".into())
                .role(Role::Button)
                .aria_label(hint.clone())
                .absolute()
                .left(px(x + if self.rtl { -12.0 } else { w - 10.0 }))
                .top(px(y + handle_y - 11.0))
                .size(px(22.0))
                .occlude()
                .rounded_full()
                .border_2()
                .border_color(c.accent)
                .bg(c.raised)
                .text_color(c.accent_text)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .child(Icon::from(AssetIcon::ArrowUpRight).size(px(14.0)))
                .tooltip(move |window, cx| widgets::tooltip(hint.clone(), cx).build(window, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.focus.focus(window, cx);
                        this.freeform.interaction = FreeformInteraction::Connecting {
                            from: from.clone(),
                            pointer: this.freeform_local(ev.position),
                        };
                        cx.notify();
                    }),
                )
                .into_any_element(),
        )
    }

    // Grow with the cards when zooming in. Below 100%, shrink half as
    // quickly, so a label can still be made out in the 25% overview.
    fn arrow_scale(&self) -> f32 {
        let zoom = self.freeform.zoom;
        if zoom < 1.0 { (1.0 + zoom) * 0.5 } else { zoom }
    }

    fn arrow_line(&self, from: Rect, to: Rect, reciprocal: bool) -> Option<CardArrow> {
        // Half a label and a little breathing room on each side.
        let offset = if reciprocal { (LABEL_HEIGHT * 0.5 + 3.0) * self.arrow_scale() } else { 0.0 };
        Some(CardArrow::between(from, to, offset)?.apart(ARROW_GAP * self.arrow_scale()))
    }

    pub(super) fn drawn_arrows(&self, rects: &[Rect], cx: &App) -> Vec<DrawnArrow> {
        let mut arrows = Vec::new();
        let Some(board) = self.arrow_board() else { return arrows };
        let project = self.project.read(cx).project();
        let visible: HashMap<_, _> = self.cards.iter().zip(rects.iter().copied()).collect();
        for (id, &rect) in self.cards.iter().zip(rects) {
            let Some(data) = project.item(id).and_then(|it| it.card_boards.get(&board)) else { continue };
            for link in &data.links {
                let Some(&other) = visible.get(&link.to) else { continue };
                let reciprocal = project.item(&link.to).is_some_and(|it| it.card_link(&board, id).is_some());
                if let Some(line) = self.arrow_line(rect, other, reciprocal) {
                    arrows.push(DrawnArrow {
                        arrow: Arrow { from: id.clone(), to: link.to.clone() },
                        line,
                        label: link.label.clone(),
                        reciprocal,
                    });
                }
            }
        }
        arrows
    }

    pub(super) fn render_arrows(
        &self,
        arrows: Rc<Vec<DrawnArrow>>,
        rects: &[Rect],
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>) {
        let preview = self.arrow_preview(rects, cx);
        if arrows.is_empty() && preview.is_none() {
            return (None, None);
        }
        let selected = self.freeform.arrow.clone();
        let (ink, accent) = (c.muted, c.accent);
        // A label in a very short gap can only be read in front of the
        // cards. Raise just the selected one and leave the line clickable.
        let scale = self.arrow_scale();
        let max_width = 192.0 * scale;
        let mut raised = None;
        let mut labels = Vec::new();
        for (i, arrow) in arrows.iter().enumerate() {
            if arrow.label.is_empty()
                || matches!(&self.editing, Some(CardEdit::Arrow { arrow: editing, .. }) if editing == &arrow.arrow)
            {
                continue;
            }
            let active = selected.as_ref() == Some(&arrow.arrow);
            let dx = (arrow.line.end.0 - arrow.line.start.0).abs();
            let dy = (arrow.line.end.1 - arrow.line.start.1).abs();
            let width = if dy > 2.0 * ARROW_HEAD + LABEL_HEIGHT * scale {
                max_width
            } else {
                dx.min(max_width)
            };
            if width >= 32.0 * scale {
                labels.push(self.arrow_label(i, arrow, width, false, c, cx));
            } else if active {
                raised = Some(self.arrow_label(i, arrow, max_width, true, c, cx));
            }
        }
        let lines = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                for a in arrows.iter() {
                    let active = selected.as_ref() == Some(&a.arrow);
                    paint_arrow(window, bounds.origin, a.line, if active { accent } else { ink }, active);
                }
                if let Some(line) = preview {
                    paint_arrow(window, bounds.origin, line, accent, true);
                }
            },
        )
        .absolute()
        .inset_0();
        (Some(div().absolute().inset_0().child(lines).children(labels).into_any_element()), raised)
    }

    fn arrow_preview(&self, rects: &[Rect], cx: &App) -> Option<CardArrow> {
        let FreeformInteraction::Connecting { from, pointer } = &self.freeform.interaction else { return None };
        let start = rects[self.cards.iter().position(|id| id == from)?];
        let p = (pointer.x.as_f32(), pointer.y.as_f32());
        // On a target show where the tip will land, not a line disappearing
        // behind the card. Over empty space the tip follows the pointer.
        let Some(i) = rects.iter().rposition(|&r| contains_point(r, p)) else {
            return CardArrow::toward(start, p);
        };
        let arrow = Arrow { from: from.clone(), to: self.cards[i].clone() };
        if self.has_arrow(&arrow, cx) {
            return None;
        }
        self.arrow_line(start, rects[i], self.has_arrow(&arrow.reversed(), cx))
    }

    fn arrow_label(
        &self,
        index: usize,
        draw: &DrawnArrow,
        width: f32,
        raised: bool,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (x, y) = draw.line.midpoint();
        let zoom = self.arrow_scale();
        // Centre the text on an even line starting at a whole pixel.
        let height = (LABEL_HEIGHT * zoom * 0.5).round() * 2.0;
        let font_size = (scale::COUNT * zoom).round();
        let active = self.freeform.arrow.as_ref() == Some(&draw.arrow);
        let dx = draw.line.end.0 - draw.line.start.0;
        let dy = draw.line.end.1 - draw.line.start.1;
        // Keep opposite labels on the outside of their parallel lines.
        let side = draw.reciprocal && dy.abs() > 2.0 * ARROW_HEAD + height && dy.abs() > dx.abs() * 0.5;
        let left = if side && dy > 0.0 {
            x - width + 5.0 * zoom
        } else if side {
            x - 5.0 * zoom
        } else {
            x - width * 0.5
        };
        // Over the line where that runs across, and on it where it climbs.
        let top = if side || (!raised && dy.abs() > dx.abs()) {
            y - height * 0.5
        } else if !raised {
            y - height - 2.0
        } else if y > height + 14.0 {
            y - height - 12.0
        } else {
            y + 12.0
        };
        let arrow = draw.arrow.clone();
        let right = arrow.clone();
        let weak = cx.entity().downgrade();
        let label = SharedString::from(draw.label.clone());
        let chip = div()
            .id(("arrow-label", index))
            .debug_selector(|| "arrow-label".into())
            .max_w(px(width))
            .h(px(height))
            .px(px((5.0 * zoom).round()))
            .rounded(px(3.0 * zoom))
            // The board's own ground, so a line never runs through a word.
            // One in front of the cards is raised with an edge of its own.
            .border_1()
            .border_color(if active { c.accent } else { c.surround })
            .bg(if raised { c.raised } else { c.surround })
            .text_color(if active { c.accent_text } else { c.fg })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(div().min_w_0().truncate().text_size(font_size).line_height(px(height - 2.0)).child(label.clone()))
            .tooltip(move |window, cx| widgets::tooltip(label.clone(), cx).build(window, cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.commit_edit(false, window, cx);
                    this.focus.focus(window, cx);
                    this.select_arrow(right.clone(), cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(false, window, cx);
                    this.focus.focus(window, cx);
                    this.select_arrow(arrow.clone(), cx);
                    if ev.click_count == 2 {
                        this.edit_arrow_label(window, cx);
                    }
                }),
            );
        div()
            .absolute()
            .left(px(left.round()))
            .top(px(top.round()))
            .w(px(width))
            .flex()
            .when(!side, |d| d.justify_center())
            .when(side && dy > 0.0, |d| d.justify_end())
            .child(chip.context_menu(move |menu, _, cx| arrow_menu(&weak, menu, cx)))
            .into_any_element()
    }

    pub(super) fn arrow_editor(&self, arrows: &[DrawnArrow], cx: &mut Context<Self>) -> Option<AnyElement> {
        let CardEdit::Arrow { arrow, input, .. } = self.editing.as_ref()? else { return None };
        let (vw, vh) = self.effective_viewport();
        let (x, y) = arrows.iter().find(|a| &a.arrow == arrow).map_or((vw * 0.5, vh * 0.5), |a| a.line.midpoint());
        let width = (vw - 16.0).clamp(32.0, 208.0);
        Some(
            div()
                .id("arrow-editor")
                .debug_selector(|| "arrow-editor".into())
                .absolute()
                .left(px((x - width * 0.5).clamp(8.0, (vw - width - 8.0).max(8.0))))
                .top(px((y - 12.0).clamp(6.0, (vh - 30.0).max(6.0))))
                .w(px(width))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                .child(crate::widgets::input(input).aria_label(cx.t("cards.arrow_label")))
                .into_any_element(),
        )
    }
}

pub(super) fn arrow_menu(view: &WeakEntity<CardsView>, menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let Some(cards) = view.upgrade() else { return menu };
    let Some(arrow) = &cards.read(cx).freeform.arrow else { return menu };
    let opposite = cards.read(cx).has_arrow(&arrow.reversed(), cx);
    menu.item(PopupMenuItem::new(cx.t("cards.arrow_edit")).on_click(act(view, |v, w, cx| v.edit_arrow_label(w, cx))))
        .item(
            widgets::menu_item(cx.t("cmd.cards_reverse_arrow"), "ruqoku::CardsReverseArrow", cx)
                .disabled(opposite)
                .on_click(act(view, |v, _, cx| v.reverse_arrow(cx))),
        )
        .separator()
        .item(PopupMenuItem::new(cx.t("cards.arrow_remove")).on_click(act(view, |v, _, cx| v.remove_arrow(cx))))
}

fn paint_arrow(window: &mut Window, origin: Point<Pixels>, line: CardArrow, ink: Hsla, active: bool) {
    let ((x, y), (end_x, end_y)) = (line.start, line.end);
    let (dx, dy) = (end_x - x, end_y - y);
    let len = dx.hypot(dy);
    if len < 1.0 || !len.is_finite() {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let at = |x, y| origin + point(px(x), px(y));
    let mut shaft = PathBuilder::stroke(px(if active { 2.2 } else { 1.4 }));
    shaft.move_to(at(x, y));
    shaft.line_to(at(end_x, end_y));
    // Two strokes that meet at the tip, open towards where it comes from.
    let head = (len * 0.5).min(ARROW_HEAD);
    let (bx, by) = (end_x - head * ux, end_y - head * uy);
    let mut tip = PathBuilder::stroke(px(if active { 2.2 } else { 1.6 }));
    tip.move_to(at(bx + uy * head * 0.5, by - ux * head * 0.5));
    tip.line_to(at(end_x, end_y));
    tip.line_to(at(bx - uy * head * 0.5, by + ux * head * 0.5));
    for stroke in [shaft, tip] {
        if let Ok(path) = stroke.build() {
            window.paint_path(path, ink);
        }
    }
}
