//! The label on the back of the jacket: the book's number and its price in
//! characters, as barcodes that can be read, and what can be done with them.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, ClipboardItem, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement,
    Styled, WeakEntity, Window, canvas, div, fill, point, px, size,
};

use ruqoku_core::fsx;
use ruqoku_core::i18n::{Lang, format_int};
use ruqoku_core::rqbn::{self, BookNumber, Ean13, MODULES};
use ruqoku_core::settings::paths;
use ruqoku_editor::Translate;

use super::cover;
use super::room::Room;
use super::{StartEvent, StartScreen};
use crate::scale::TypeScale;
use crate::theme::{self, Jacket, chrome};
use crate::widgets;

/// How far its corner is from those of the back.
const FROM_EDGE: (f32, f32) = (44.0, 40.0);
const FROM_EDGE_NARROW: (f32, f32) = (26.0, 26.0);
/// How wide and how tall a barcode is drawn: two pixels to a module.
const BARS: (f32, f32) = (190.0, 50.0);
/// The width of the menu's text.
const MENU: f32 = 290.0;

/// What the label says.
#[derive(Clone)]
pub(super) struct Label {
    pub number: BookNumber,
    pub chars: usize,
    /// What the price is plus.
    pub extra: &'static str,
    /// The book, unless it is still to be begun.
    pub book: Option<PathBuf>,
}

pub(super) fn element(label: Label, room: &Room, j: &Jacket, cx: &mut Context<StartScreen>) -> AnyElement {
    let c = chrome(cx);
    let lang = cx.lang();
    let start = cx.weak_entity();
    let codes = div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(room.px(8.0))
        .child(barcode(label.number.code(), room, j.label_ink))
        .child(barcode(rqbn::price_code(label.chars), room, j.label_ink));
    let price = room.small_print().then(|| {
        let n = format_int(label.chars);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(room.px(6.0))
            .text_size(room.em(14.0))
            .line_height(room.px(21.0))
            .child(div().text_size(room.em(15.0)).child(format!("RQBN {}", label.number)))
            .child(format!("C0093　{n}字E"))
            .child(format!("定価：本体{n}字＋{}", label.extra))
    });
    let name = lang.t("cover.number_tip");
    let hover = theme::over(j.label_ink.opacity(0.06), j.label);
    let button = widgets::button("cover-number")
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(j.label_ink)
                .hover_foreground(j.label_ink)
                .hover(hover)
                .active(hover),
        )
        .debug_selector(|| "cover-number".into())
        .rounded(px(0.0))
        .h(room.px(169.0))
        .pt(room.px(15.0))
        .pb(room.px(12.0))
        .px(room.px(18.0))
        .accessibility_label(format!("{name}: {}", label.number))
        .child(div().flex().items_center().gap(room.px(16.0)).child(codes).children(price));
    let menu = cover::paper(button, j, c.eink).dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, cx| {
        items(menu, &label, &start, cx)
    });
    let (right, bottom) = if room.w > 1120.0 { FROM_EDGE } else { FROM_EDGE_NARROW };
    div()
        .absolute()
        .right(room.px(right))
        .bottom(room.px(bottom))
        .child(widgets::tip("cover-number", menu, name))
        .into_any_element()
}

/// The label's menu: what the number means, and what to do with it.
pub(super) fn items(menu: PopupMenu, label: &Label, start: &WeakEntity<StartScreen>, cx: &App) -> PopupMenu {
    let lang = cx.lang();
    let (number, meaning) = (label.number.to_string(), meaning(label, lang));
    let menu = menu
        .item(
            PopupMenuItem::element({
                let (number, meaning) = (number.clone(), meaning.clone());
                move |_, cx| {
                    let c = chrome(cx);
                    div()
                        .w(px(MENU))
                        .py(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .whitespace_normal()
                        .child(div().ui_panel().line_height(px(28.0)).text_color(c.fg).child(number.clone()))
                        .child(div().ui_small().line_height(px(24.0)).text_color(c.muted).child(meaning.clone()))
                }
            })
            .accessibility_label(format!("{number}. {meaning}"))
            .disabled(true),
        )
        .separator()
        .item(PopupMenuItem::new(lang.t("cover.copy_number")).on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(number.clone()));
            window.push_notification(cx.t("cover.number_copied"), cx);
        }))
        .item(PopupMenuItem::new(lang.t("cover.save_barcode")).on_click({
            let label = label.clone();
            move |_, window, cx| save(&label, window, cx)
        }));
    let Some(book) = label.book.clone() else { return menu };
    let start = start.clone();
    menu.separator().item(PopupMenuItem::new(lang.t("cmd.open_writing_history")).on_click(move |_, window, cx| {
        let book = book.clone();
        let _ = start.update(cx, |s, cx| s.leave(StartEvent::History(book), window, cx));
    }))
}

fn meaning(label: &Label, lang: Lang) -> String {
    if label.book.is_none() {
        return lang.t("cover.number_new");
    }
    let at = label.number.begun();
    let (h, m, s) = at.to_hms();
    let day = lang.format_date(at.year(), at.month() as u8, at.day());
    format!("{}\n{day} {h:02}:{m:02}:{s:02}", lang.t("cover.number_is"))
}

/// Both codes as a picture, wherever the writer wants it.
fn save(label: &Label, window: &mut Window, cx: &mut App) {
    let lang = cx.lang();
    let (name, picture) = (format!("RQBN-{}.svg", label.number), rqbn::svg(&label.number, label.chars));
    let asked = cx.prompt_for_new_path(&paths::documents_dir(), Some(&name));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(path))) = asked.await else { return };
            let to = path.clone();
            let saved = cx.background_executor().spawn(async move { fsx::write_atomic(&to, picture.as_bytes()) }).await;
            let said = match saved {
                Ok(()) => lang.t_args("cover.barcode_saved", &[("path", &path.display().to_string())]),
                Err(e) => lang.t_args("cover.barcode_failed", &[("error", &e.to_string())]),
            };
            let _ = cx.update(|window, cx| window.push_notification(said, cx));
        })
        .detach();
}

/// A code's bars with its digits under them, spaced out as a printer sets
/// them.
fn barcode(code: Ean13, room: &Room, ink: Hsla) -> Div {
    let bars: Rc<[_]> = code.bars().into();
    let drawn = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let module = bounds.size.width / MODULES as f32;
            for bar in bars.iter() {
                let corner = bounds.origin + point(module * bar.start as f32, px(0.0));
                window.paint_quad(fill(Bounds::new(corner, size(module * bar.len() as f32, bounds.size.height)), ink));
            }
        },
    );
    let digits = code.to_string();
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(room.px(4.0))
        .child(drawn.w(room.px(BARS.0)).h(room.px(BARS.1)))
        .child(
            div()
                .flex()
                .text_size(room.em(13.0))
                .line_height(room.px(13.0))
                .children(digits.chars().map(|d| div().w(room.px(12.0)).text_center().child(d.to_string()))),
        )
}
