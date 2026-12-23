//! Memos tucked into the band. The end of each shows above the band's edge,
//! from its far end on, where nothing on the band is a place in the book. The
//! pointer on one shows the memo to read, and a press takes it out.

use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{
    AnyElement, Context, Div, Empty, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement,
    Styled, Window, deferred, div, prelude::*, px,
};

use ruqoku_core::memos::MemoRef;
use ruqoku_core::project::WritingMode;
use ruqoku_editor::{Translate, Typeface, Typeset, tategaki};

use super::Over;
use super::columns;
use super::draw::{Slip, picture_height};
use super::place::{LINE, PICTURE, PICTURE_GAP, Rect, WIDTH};
use crate::inspector::{CarriedMemo, Lift, MemoAct, gist, memo_menu, picture, sheet};
use crate::scale::{self, TypeScale};
use crate::theme::Chrome;
use crate::workspace::Workspace;
use crate::workspace::spine::SPINE;

/// How far an end shows, and how far one that is pointed at does.
const SHOWS: f32 = 24.0;
const COMES: f32 = 30.0;
const WIDEST: f32 = 168.0;
const NARROWEST: f32 = 40.0;
const GAP: f32 = 6.0;
/// The room from the ends of the band.
const SIDE: f32 = 14.0;
/// How many characters of a memo its end tells.
const GIST: usize = 24;
/// The paper that comes up to be read, in vertical writing.
const PEEK_HIGH: f32 = 364.0;
const PEEK_WIDE: f32 = 520.0;
const PEEK_PAPER: (f32, f32) = (12.0, 14.0);

fn end() -> Div {
    div().relative().flex_shrink(1.0).flex_basis(px(WIDEST)).min_w(px(NARROWEST))
}

impl Workspace {
    pub(in crate::workspace) fn render_ends(
        &mut self,
        right: bool,
        c: &Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let held = self.slips.held.as_ref().map(|h| (h.memo.clone(), h.over));
        let is_held = |at: &MemoRef| held.as_ref().is_some_and(|(memo, _)| memo == at);
        let tucked = self.state.memos.iter().filter(|o| o.tucked && !is_held(&o.memo));
        let tucked: Vec<MemoRef> = tucked.map(|o| o.memo.clone()).collect();
        let mut ends = Vec::new();
        for at in &tucked {
            if let Some(slip) = self.slip_of(at, Rect::default(), cx) {
                ends.push(self.render_end(&slip, right, c, window, cx));
            }
        }
        // While a memo is in the hand, a place there says it can go in.
        if let Some((at, over)) = held {
            let going = (over == Over::Band).then(|| self.slip_of(&at, Rect::default(), cx)).flatten();
            let words = match &going {
                Some(slip) => {
                    let text = slip.written.input.read(cx).value();
                    gist(&text, !slip.written.pictures.is_empty(), GIST, cx.lang())
                }
                None => cx.t("memo.tuck"),
            };
            let here = going.is_some();
            let place = end()
                .debug_selector(|| "memo-place".into())
                .h(px(if here { COMES } else { SHOWS }))
                .px(px(9.0))
                .rounded_t(px(2.0))
                .border_1()
                .border_dashed()
                .border_color(if here { c.accent } else { c.fg.opacity(if c.eink { 1.0 } else { 0.4 }) })
                .bg(if here || c.eink { c.memo } else { c.memo.opacity(0.7) })
                .ui_count()
                .line_height(px(SHOWS - 2.0))
                .text_color(if here { c.fg } else { c.muted })
                .when(!here, |d| d.text_center())
                .child(div().truncate().child(words));
            ends.push(place.into_any_element());
        }
        if ends.is_empty() {
            return None;
        }
        let (near, far) = (px(SPINE + SIDE), px(SIDE));
        let row = div().absolute().bottom_0().flex().items_end().gap(px(GAP)).opacity(self.writing_fade());
        let row = if right { row.left(far).right(near) } else { row.left(near).right(far).flex_row_reverse() };
        Some(row.children(ends).into_any_element())
    }

    fn render_end(
        &mut self,
        slip: &Slip,
        right: bool,
        c: &Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        let i = slip.at.index;
        let key = slip.written.input.entity_id();
        let strip = self.hands(key, cx).strip.clone();
        let keyed = strip.is_focused(window) && window.last_input_was_keyboard();
        let open = (keyed || self.slips.peek.as_ref() == Some(&slip.at)) && !cx.has_active_drag();
        let text = slip.written.input.read(cx).value();
        let words = gist(&text, !slip.written.pictures.is_empty(), GIST, lang);
        let several = self.state.memos.iter().filter(|o| !o.tucked).count() > 1;
        let act = Self::memo_actor(&slip.at, cx);
        let (take, pointed) = (act.clone(), slip.at.clone());
        let paper = sheet(div(), Lift::Card, keyed, c)
            .id("memo-end")
            .debug_selector(move || format!("memo-end-{i}"))
            .role(Role::Button)
            .aria_label(lang.t_args("memo.take_out", &[("title", &slip.title)]))
            .aria_description(words.clone())
            .track_focus(&strip)
            .w_full()
            .h(px(if open { COMES } else { SHOWS }))
            .px(px(9.0))
            .cursor_grab()
            .ui_small()
            .line_height(px(SHOWS))
            .face(Typeface::Pencil, cx)
            .on_click(move |_, window, cx| take(MemoAct::Out, window, cx))
            .on_hover(cx.listener(move |ws, on: &bool, _, cx| {
                if *on {
                    ws.slips.peek = Some(pointed.clone());
                } else if ws.slips.peek.as_ref() == Some(&pointed) {
                    ws.slips.peek = None;
                }
                cx.notify();
            }))
            .on_drag(CarriedMemo(slip.at.clone()), |_, _, _, cx| cx.new(|_| Empty))
            .child(div().truncate().child(words))
            .context_menu(move |menu, _, cx| memo_menu(menu, Some(true), several, cx.lang(), act.clone()));
        let peek = open.then(|| deferred(self.peek(slip, right, c, cx)));
        end().id(("memo-end", key)).child(paper).children(peek).into_any_element()
    }

    /// All of a tucked memo, to be read without taking it out.
    fn peek(&self, slip: &Slip, right: bool, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let text = slip.written.input.read(cx).value();
        let pictures = &slip.written.pictures;
        let paper = sheet(div(), Lift::Held, false, c)
            .debug_selector(|| "memo-peek".into())
            .absolute()
            .bottom(px(COMES))
            .px(px(PEEK_PAPER.0))
            .py(px(PEEK_PAPER.1))
            .overflow_hidden();
        if !right {
            let pictures =
                pictures.iter().map(|p| picture(p, c).mt(px(PICTURE_GAP)).w_full().aspect_ratio(1.0 / p.tall));
            let title = div().ui_count().line_height(px(20.0)).mb_1().text_color(c.muted).truncate();
            return paper
                .right_0()
                .w(px(WIDTH))
                .child(title.child(slip.title.clone()))
                .child(div().ui_list().line_height(px(LINE)).face(Typeface::Pencil, cx).child(text))
                .children(pictures);
        }
        let length = PEEK_HIGH - PEEK_PAPER.1 * 2.0;
        let width = columns::lines(&text, WritingMode::Vertical, length, cx) as f32 * LINE;
        let all = 20.0 + width + pictures.len() as f32 * (PICTURE + PICTURE_GAP) + PEEK_PAPER.0 * 2.0;
        let pictures = pictures
            .iter()
            .map(|p| picture(p, c).mr(px(PICTURE_GAP)).w(px(PICTURE)).h(px(picture_height(p, length))));
        let title = tategaki(slip.title.clone()).em(scale::COUNT).pitch(px(20.0)).columns(1).ink(c.muted);
        paper
            .left_0()
            .h(px(PEEK_HIGH))
            .w(px(all.min(PEEK_WIDE)))
            .flex()
            .flex_row_reverse()
            .items_start()
            .child(title.flex_none().h(px(length)))
            .child(columns::read(&text, c.fg).w(px(width)).h(px(length)))
            .children(pictures)
    }
}
