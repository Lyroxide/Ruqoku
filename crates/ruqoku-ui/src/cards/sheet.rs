use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::component::input::{self as text_input, Escape, InputState, Textarea, TextareaState};
use gpui_kit::{
    AnyElement, Context, Div, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use ruqoku_core::cards::{self, CardArrangement, Rect};
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::face::{CardDraw, label_tone};
use super::{CardEdit, CardsView};
use crate::motion;
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets;

const LINE: f32 = 25.0;

fn key(id: &ItemId) -> u64 {
    let mut key = DefaultHasher::new();
    id.as_str().hash(&mut key);
    key.finish()
}

impl CardsView {
    pub(super) fn sheet_travel_left(&mut self, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let opened = self.edited_card().map(key);
        let left = motion::change("card-sheet", opened, motion::PANEL, window, cx);
        if opened.is_some() {
            self.folding = None;
            return left;
        }
        let closed = self.folding.as_ref().map(key);
        let left = motion::change("card-sheet-back", closed, motion::PANEL, window, cx);
        if left == 0.0 {
            self.folding = None;
        }
        left
    }

    fn sheet_card(&self) -> Option<&ItemId> {
        self.edited_card().or(self.folding.as_ref())
    }

    pub(super) fn sheet_over(
        &self,
        rects: &[Rect],
        scale: f32,
        within: Rect,
        moves: f32,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.sheet_card()?;
        let card = *rects.get(self.cards.iter().position(|i| i == id)?)?;
        if self.edits_in_place(CardDraw { rect: card, scale, drop_at: None }) {
            None
        } else if self.edited_card().is_some() {
            self.render_sheet(card, within, moves, c, cx)
        } else {
            (moves > 0.0).then(|| self.render_folding_sheet(card, within, moves, c).into_any_element())
        }
    }

    fn sheet_place(&self, card: Rect, within: Rect) -> Rect {
        let open = cards::sheet_rect(card, within, self.rtl);
        if self.board.arrangement != CardArrangement::Freeform {
            return open;
        }
        let (x, y) = cards::clear_of(open, within, &self.memos_in_view()).unwrap_or((open.0, open.1));
        (x, y, open.2, open.3)
    }

    fn render_folding_sheet(&self, card: Rect, within: Rect, left: f32, c: &Chrome) -> Div {
        let (x, y, w, h) = cards::unfolding(card, self.sheet_place(card, within), 1.0 - left);
        let sheet = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        widgets::lifted(sheet, c).border_2().border_color(c.accent).opacity(left)
    }

    pub(super) fn title_field(&self, id: &ItemId, input: &Entity<InputState>, cx: &mut Context<Self>) -> Div {
        let item = id.clone();
        div()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(move |this, _: &text_input::IndentInline, window, cx| {
                cx.stop_propagation();
                this.start_synopsis_edit(&item, window, cx);
            }))
            .on_action(widgets::keep_enter_in_field)
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
            .child(widgets::input(input).aria_label(cx.t("cmd.cards_rename")))
    }

    pub(super) fn synopsis_field(&self, input: &Entity<TextareaState>, cx: &mut Context<Self>) -> Div {
        div()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, action: &text_input::Enter, window, cx| {
                if action.secondary {
                    cx.stop_propagation();
                    this.commit_edit(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
            .child(
                Textarea::new(input)
                    .appearance(false)
                    .bordered(false)
                    .h_full()
                    .face(Typeface::Pencil, cx)
                    .aria_label(cx.t("inspector.synopsis")),
            )
    }

    fn render_sheet(
        &self,
        card: Rect,
        within: Rect,
        folded: f32,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.edited_card()?.clone();
        let lang = cx.lang();
        let open = self.sheet_place(card, within);
        let (x, y, w, h) = cards::unfolding(card, open, folded);

        let (title, untitled, edge) = {
            let p = self.project.read(cx).project();
            let it = p.item(&id)?;
            let color = widgets::item_label_color(p, it).map(|ink| label_tone(ink, c));
            (SharedString::from(display_title(it, lang)), it.title.trim().is_empty(), color)
        };
        let (head, body): (AnyElement, AnyElement) = match &self.editing {
            Some(CardEdit::Title { input, .. }) => {
                let (text, lead) = self.card_text(&id);
                let empty = lead || text.is_empty();
                let hint = lang.t("inspector.synopsis_hint");
                let item = id.clone();
                let body = div()
                    .id("card-sheet-synopsis")
                    .debug_selector(|| "card-sheet-synopsis".into())
                    .role(Role::Button)
                    .aria_label(lang.t("cards.edit_synopsis"))
                    .size_full()
                    .px(px(8.0))
                    .overflow_hidden()
                    .cursor_text()
                    .ui_body()
                    .line_height(px(LINE))
                    .face(Typeface::Pencil, cx)
                    .text_color(if empty { c.faint } else { c.fg })
                    .child(if empty { hint } else { text })
                    .on_click(cx.listener(move |this, _, window, cx| this.start_synopsis_edit(&item, window, cx)));
                (self.title_field(&id, input, cx).into_any_element(), body.into_any_element())
            }
            Some(CardEdit::Synopsis { input, .. }) => {
                let item = id.clone();
                let head = div()
                    .id("card-sheet-title")
                    .debug_selector(|| "card-sheet-title".into())
                    .role(Role::Button)
                    .aria_label(lang.t("cmd.cards_rename"))
                    .h(crate::scale::CONTROL)
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .cursor_text()
                    .ui_title()
                    .face(Typeface::Serif, cx)
                    .text_color(if untitled { c.muted } else { c.fg })
                    .child(div().min_w_0().truncate().child(title.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| this.start_rename(&item, window, cx)));
                (head.into_any_element(), self.synopsis_field(input, cx).size_full().into_any_element())
            }
            _ => return None,
        };

        let page = div()
            .absolute()
            .top_0()
            .bottom_0()
            .map(|d| if self.rtl { d.right_0() } else { d.left_0() })
            .w(px(open.2 - 4.0))
            .pt(px(14.0))
            .pb(px(10.0))
            .px(px(8.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .opacity(1.0 - folded)
            .child(div().flex_none().child(head))
            .child(div().flex_1().min_h_0().child(body));
        let sheet = div()
            .id("card-sheet")
            .debug_selector(|| "card-sheet".into())
            .role(Role::Group)
            .aria_label(title)
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .occlude()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        let sheet = widgets::lifted(sheet, c)
            .border_2()
            .border_color(c.accent)
            .child(page)
            .when_some(edge, |d, ink| d.child(div().absolute().top_0().left_0().right_0().h(px(4.0)).bg(ink)));
        Some(sheet.into_any_element())
    }
}
