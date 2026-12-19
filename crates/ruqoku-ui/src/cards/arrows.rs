use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Hsla, MouseButton, MouseDownEvent, PathBuilder, Pixels, Point, SharedString,
    WeakEntity, Window, canvas, div, point, prelude::*, px,
};

use ruqoku_core::cards::{BoardKey, CardArrangement, CardArrow};
use ruqoku_core::project::{CardLinkChange, ItemId};
use ruqoku_editor::Translate;

use super::{CardEdit, CardsView};
use crate::scale;
use crate::theme::Chrome;
use crate::widgets::{self, act};

type Rect = (f32, f32, f32, f32);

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
        if self.freeform.arrow.take().is_none() {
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

    fn connect(&mut self, arrow: Arrow, cx: &mut Context<Self>) {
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
                if let Some(line) = CardArrow::between(rect, other, reciprocal) {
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
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>) {
        if arrows.is_empty() {
            return (None, None);
        }
        let selected = self.freeform.arrow.clone();
        let (ink, accent) = (c.muted, c.accent);
        // A label in a very short gap can only be read in front of the
        // cards. Raise just the selected one and leave the line clickable.
        let zoom = self.freeform.zoom.clamp(0.6, 1.0);
        let mut raised = None;
        let mut labels = Vec::new();
        for (i, arrow) in arrows.iter().enumerate() {
            if arrow.label.is_empty() {
                continue;
            }
            let active = selected.as_ref() == Some(&arrow.arrow);
            let dx = (arrow.line.end.0 - arrow.line.start.0).abs();
            let dy = (arrow.line.end.1 - arrow.line.start.1).abs();
            let width = if dy > 20.0 + 22.0 * zoom { 168.0 * zoom } else { (dx - 24.0).min(168.0 * zoom) };
            if width >= 28.0 * zoom {
                labels.push(self.arrow_label(i, arrow, width, false, c, cx));
            } else if active {
                raised = Some(self.arrow_label(i, arrow, 168.0, true, c, cx));
            }
        }
        let lines = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                for a in arrows.iter() {
                    let active = selected.as_ref() == Some(&a.arrow);
                    paint_arrow(window, bounds.origin, a.line, if active { accent } else { ink }, active);
                }
            },
        )
        .absolute()
        .inset_0();
        (Some(div().absolute().inset_0().child(lines).children(labels).into_any_element()), raised)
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
        let zoom = if raised { 1.0 } else { self.freeform.zoom.clamp(0.6, 1.0) };
        let height = (22.0 * zoom).round();
        let active = self.freeform.arrow.as_ref() == Some(&draw.arrow);
        let dx = draw.line.end.0 - draw.line.start.0;
        let dy = draw.line.end.1 - draw.line.start.1;
        // Keep opposite labels on the outside of their parallel lines.
        let side = draw.reciprocal && dy.abs() > 20.0 + height && dy.abs() > dx.abs() * 0.5;
        let left = if side && dy > 0.0 {
            x - width + 5.0
        } else if side {
            x - 5.0
        } else {
            x - width * 0.5
        };
        let top = if raised { if y > 38.0 { y - 36.0 } else { y + 14.0 } } else { y - height * 0.5 };
        let arrow = draw.arrow.clone();
        let right = arrow.clone();
        let weak = cx.entity().downgrade();
        let label = SharedString::from(draw.label.clone());
        let chip = div()
            .id(("arrow-label", index))
            .debug_selector(|| "arrow-label".into())
            .max_w(px(width))
            .h(px(height))
            .px(px(6.0 * zoom))
            .rounded(px(4.0 * zoom))
            .border_1()
            .border_color(if active { c.accent } else { c.field_edge })
            .bg(c.raised)
            .text_color(if active { c.accent_text } else { c.fg })
            .text_size(scale::SMALL * zoom)
            .line_height(px(height - 2.0))
            .truncate()
            .cursor_pointer()
            .child(label.clone())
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
            .left(px(left))
            .top(px(top))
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
                .child(Input::new(input).small().aria_label(cx.t("cards.arrow_label")))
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
    let head = (len * 0.65).min(10.0);
    let (bx, by) = (end_x - head * ux, end_y - head * uy);
    let mut shaft = PathBuilder::stroke(px(if active { 2.5 } else { 1.75 }));
    shaft.move_to(at(x, y));
    shaft.line_to(at(bx + ux, by + uy));
    if let Ok(path) = shaft.build() {
        window.paint_path(path, ink);
    }
    let mut tip = PathBuilder::fill();
    tip.move_to(at(end_x, end_y));
    tip.line_to(at(bx + uy * head * 0.5, by - ux * head * 0.5));
    tip.line_to(at(bx - uy * head * 0.5, by + ux * head * 0.5));
    tip.close();
    if let Ok(path) = tip.build() {
        window.paint_path(path, ink);
    }
}
