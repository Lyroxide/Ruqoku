//! The front half of the obi: the title of the book begun last, set as large
//! as it will go, what the writer last wrote in it, and the button that goes
//! on from there. Before there is any book, an invitation to begin one.

use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, IntoElement, ParentElement, Role, Styled, Window, div, prelude::*, px,
};

use ruqoku_core::blurb::{self, Second};
use ruqoku_core::i18n::Lang;
use ruqoku_core::targets;
use ruqoku_core::text::grapheme_count;
use ruqoku_core::timestamp::Timestamp;
use ruqoku_editor::tategaki::Align;
use ruqoku_editor::{EditorConfig, Translate, Typeface, tategaki};

use super::cover::{self, Rank, section, tag, tool};
use super::room::Room;
use super::setting::{Fitted, Hand, TITLE, side_by_side};
use super::{Book, StartEvent, StartScreen, burst, label, shelf};
use crate::theme::{Chrome, Jacket, chrome};
use crate::widgets;

const TITLE_SIZES: [f32; 11] = [66.0, 58.0, 51.0, 45.0, 40.0, 35.0, 30.0, 26.0, 23.0, 20.0, 18.0];
/// How large a subtitle is beside its title, and the space between them, in
/// its own ems.
const SUBTITLE: f32 = 0.62;
const BEFORE_SUBTITLE: f32 = 0.3;

/// The line last written.
const QUOTE: Hand = Hand { face: Typeface::Serif, leading: 1.95, spacing: 0.0 };
const QUOTE_SIZE: f32 = 20.0;
/// The scene it is from: its size, its pitch, and how far it is from the line.
const CITE: (f32, f32, f32) = (14.0, 21.0, 12.0);
/// Fewer characters than these aren't worth quoting.
const LEAST_QUOTED: usize = 8;

/// The least room for the bubble and the button.
const SIDE: f32 = 190.0;

/// What the obi says before there is a book.
const INVITATION: [&str; 3] = ["さあ、", "最初の", "一行を。"];
const LEAD: [&str; 2] = ["縦書きも、ルビも、傍点も。", "あとは、書くだけ。"];

pub(super) fn front(
    s: &StartScreen,
    room: &Room,
    j: &Jacket,
    shown: f32,
    cx: &mut Context<StartScreen>,
) -> Div {
    match s.front() {
        Some(book) => writing(s, book, room, j, shown, cx),
        None => invitation(s, room, j, shown, cx),
    }
}

/// The book to go on with.
fn writing(
    s: &StartScreen,
    book: &Book,
    room: &Room,
    j: &Jacket,
    shown: f32,
    cx: &mut Context<StartScreen>,
) -> Div {
    let c = chrome(cx);
    let lang = cx.lang();
    let title = headline(&book.title, room, cx);
    let tagged = if room.small_print() { 30.0 + room.gap() } else { 0.0 };
    let inner = room.half() - 2.0 * room.margin();
    let free = inner - tagged - title.wide - 2.0 * room.gap() - SIDE;
    let quotation = quotation(book, free, room, &c, cx);

    let config = cx.global::<EditorConfig>().settings();
    let today = targets::history_day(Timestamp::now(), config.day_start_hour);
    let said = blurb::blurb(book.chars, &book.details.targets, today, lang);
    let bubble = burst::element(said.first, said.second, shown, room, j, cx);
    let line = said.line.unwrap_or_else(|| shelf::opened(book.opened, Timestamp::now().local_date(), lang));
    let label = lang.t(if book.chars == 0 { "cover.start_writing" } else { "cover.keep_writing" });
    let open = main_button("cover-open", room, j, cx)
        .accessibility_label(format!("{label}: {}", book.title))
        .child(cover::word(label, 17.0, room))
        .child(cover::icon(IconName::ArrowRight, room))
        .on_click(cx.listener(|s, _, window, cx| s.carry_on(window, cx)));
    let acts = acts(room)
        .child(open)
        // A narrow and low window has room for the buttons alone.
        .when(!(room.front_only() && room.low()), |d| {
            d.child(
                div()
                    .id("cover-line")
                    .role(Role::Label)
                    .aria_value(line.clone())
                    .mt(room.px(3.0))
                    .max_w(room.px(220.0))
                    .text_size(room.em(14.0))
                    .line_height(room.px(22.0))
                    .children(line.lines().map(|l| div().child(l.to_owned()))),
            )
        })
        .when(room.front_only(), |d| d.child(more(s, room, j, cx)));
    section(room)
        .when(room.small_print(), |d| d.child(tag("いま書いている物語", room, j)))
        .child(title.element(book, room, &c, cx))
        .children(quotation)
        .child(side(bubble, acts, room))
}

/// Before the first book.
fn invitation(s: &StartScreen, room: &Room, j: &Jacket, shown: f32, cx: &mut Context<StartScreen>) -> Div {
    let lang = cx.lang();
    let tall = room.copy();
    // How wide the longer of the two buttons is.
    let acts_wide = if lang == Lang::Ja { 206.0 } else { 184.0 };
    let free = room.half() - 2.0 * room.margin() - acts_wide - room.gap();
    let size = [54.0, 46.0, 40.0, 34.0, 28.0]
        .into_iter()
        .find(|size| 3.0 * TITLE.leading * size <= free && 4.1 * size <= tall)
        .unwrap_or(24.0);
    // The lead's longer line has thirteen characters.
    let lead = (tall / 13.0).floor().min(19.0);
    let left = free - 3.0 * TITLE.leading * size - room.gap();
    let invite = INVITATION.map(str::to_owned);
    let new = main_button("start-new", room, j, cx)
        .accessibility_label(lang.t("start.new"))
        .child(cover::icon(IconName::Plus, room))
        .child(cover::word(lang.t("start.new"), 17.0, room))
        .on_click(cx.listener(|s, _, window, cx| s.show_new_form(window, cx)));
    let acts = acts(room).child(new);
    let acts = if room.front_only() {
        acts.child(more(s, room, j, cx))
    } else {
        acts.child(
            tool("start-open", Rank::Other, room, j, cx)
                .debug_selector(|| "start-open".into())
                .accessibility_label(lang.t("start.open"))
                .child(cover::icon(IconName::FolderOpen, room))
                .child(cover::word(lang.t("start.open"), 16.0, room))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(StartEvent::OpenDialog))),
        )
    };
    let bubble = burst::element("あなたの", Second::Words("新刊です。"), shown, room, j, cx);
    section(room)
        .child(
            side_by_side(&invite, &TITLE, size, tall, room)
                .id("cover-invitation")
                .role(Role::Label)
                .aria_value(INVITATION.concat()),
        )
        .when(lead >= 15.0 && left >= 2.0 * QUOTE.leading * lead, |d| {
            d.child(
                side_by_side(&LEAD.map(str::to_owned), &QUOTE, lead, tall, room)
                    .id("cover-lead")
                    .role(Role::Label)
                    .aria_value(LEAD.concat()),
            )
        })
        .child(side(bubble, acts, room))
}

/// The bubble over the buttons.
fn side(bubble: AnyElement, acts: Div, room: &Room) -> Div {
    let least = room.px(if room.low() { 8.0 } else { 14.0 });
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_start()
        .justify_between()
        .gap(least)
        .child(bubble)
        .child(acts)
}

fn acts(room: &Room) -> Div {
    div().flex_none().flex().flex_col().items_start().gap(room.px(9.0))
}

fn main_button(id: &'static str, room: &Room, j: &Jacket, cx: &App) -> Button {
    tool(id, Rank::Main, room, j, cx)
        .debug_selector(move || id.into())
        .h(room.px(if room.low() { 42.0 } else { 46.0 }))
        .px(room.px(22.0))
}

/// Everything the back would hold, for a window that shows the front alone.
fn more(s: &StartScreen, room: &Room, j: &Jacket, cx: &mut Context<StartScreen>) -> AnyElement {
    let lang = cx.lang();
    let start = cx.weak_entity();
    let (others, label, begun) = (s.others(), s.label(), s.front().is_some());
    let name = lang.t("cover.more");
    tool("cover-more", Rank::Other, room, j, cx)
        .debug_selector(|| "cover-more".into())
        .accessibility_label(name.clone())
        .child(cover::word(name, 16.0, room))
        .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, window, cx| {
            let act = |key: &str, f: fn(&mut StartScreen, &mut Window, &mut Context<StartScreen>)| {
                let start = start.clone();
                PopupMenuItem::new(lang.t(key)).on_click(move |_, window, cx| {
                    let _ = start.update(cx, |s, cx| f(s, window, cx));
                })
            };
            let menu = shelf::listing(menu, &others, &start, window, cx).separator();
            let menu = if begun { menu.item(act("start.new", StartScreen::show_new_form)) } else { menu };
            let menu = menu
                .item(act("start.open", |_, _, cx| cx.emit(StartEvent::OpenDialog)))
                .item(act("start.sample", StartScreen::show_sample))
                .separator();
            match &label {
                Some(label) => label::items(menu, label, &start, cx),
                None => menu,
            }
        })
        .into_any_element()
}

/// A title, and the subtitle it ends in.
struct Headline {
    main: Fitted,
    sub: Option<(Hand, Fitted)>,
    wide: f32,
}

/// The title as large as there is room for: a good quarter of the front, and
/// all of the obi's height.
fn headline(title: &str, room: &Room, cx: &mut App) -> Headline {
    let (wide, tall) = ((room.half() * 0.28).max(96.0), room.copy());
    let (main, sub) = blurb::title_parts(title);
    let columns = |wide: f32, pitch: f32| (wide / pitch).floor().max(0.0) as usize;
    for size in TITLE_SIZES {
        let most = columns(wide, size * TITLE.leading).max(1);
        let Some(set) = TITLE.columns(main, size, most, tall, cx) else { continue };
        let main = Fitted { size, columns: set };
        let taken = main.wide(&TITLE);
        let Some(sub) = sub else { return Headline { main, sub: None, wide: taken } };
        // Small kanji close up in the bold.
        let small = (size * SUBTITLE).max(14.0);
        let face = if small < 18.0 { Typeface::Serif } else { Typeface::SerifBold };
        let hand = Hand { face, leading: 1.35, spacing: 0.02 };
        let before = BEFORE_SUBTITLE * small;
        let most = columns(wide - taken - before, small * hand.leading);
        if most > 0 && let Some(set) = hand.columns(sub, small, most, tall, cx) {
            let sub = Fitted { size: small, columns: set };
            let wide = taken + before + sub.wide(&hand);
            return Headline { main, sub: Some((hand, sub)), wide };
        }
    }
    let main = TITLE.fit(title, &TITLE_SIZES[TITLE_SIZES.len() - 1..], wide, tall, cx);
    let wide = main.wide(&TITLE);
    Headline { main, sub: None, wide }
}

impl Headline {
    /// The title opens the book, as the button does, and has the menu that
    /// the other books have.
    fn element(&self, book: &Book, room: &Room, c: &Chrome, cx: &mut Context<StartScreen>) -> AnyElement {
        let tall = room.copy();
        let clear = c.obi.opacity(0.0);
        let bare = ButtonCustomVariant::new(cx).color(clear).foreground(c.obi_ink).hover_foreground(c.obi_ink);
        let sub = self.sub.as_ref().map(|(hand, sub)| {
            side_by_side(&sub.columns, hand, sub.size, tall, room).mr(room.px(BEFORE_SUBTITLE * sub.size))
        });
        let set = div()
            .flex()
            .flex_row_reverse()
            .child(side_by_side(&self.main.columns, &TITLE, self.main.size, tall, room))
            .children(sub);
        let button = widgets::button("cover-title")
            .custom(bare.hover(clear).active(clear))
            .debug_selector(|| "cover-title".into())
            .rounded(px(0.0))
            .px_0()
            .h(room.px(tall))
            .accessibility_label(book.title.clone())
            .cursor_pointer()
            .child(set)
            .on_click(cx.listener(|s, _, window, cx| s.carry_on(window, cx)));
        let (named, start) = (book.clone(), cx.weak_entity());
        div()
            .id("cover-title-menu")
            .flex_none()
            .child(widgets::tip("cover-title", button, book.title.clone()))
            .context_menu(move |menu, _, cx| shelf::about(menu, &named, &start, cx))
            .into_any_element()
    }
}

/// The line last written, in 「」, as much of its end as there is room for, and
/// the scene it is from.
fn quotation(book: &Book, free: f32, room: &Room, c: &Chrome, cx: &mut App) -> Option<AnyElement> {
    let line = &book.details.last_line;
    if !room.quotation() || line.is_empty() {
        return None;
    }
    let tall = room.copy();
    let (size, pitch, before) = CITE;
    let place = Some(&book.details.place).filter(|place| room.cite() && !place.is_empty());
    let free = free - if place.is_some() { pitch + before } else { 0.0 };
    let most = (free / (QUOTE_SIZE * QUOTE.leading)).floor();
    if most < 1.0 {
        return None;
    }
    let whole = grapheme_count(line);
    let mut keep = whole;
    let (said, columns) = loop {
        let said = format!("「{}」", blurb::shortened(line, keep));
        if let Some(columns) = QUOTE.columns(&said, QUOTE_SIZE, most as usize, tall, cx) {
            break (said, columns);
        }
        keep = keep.checked_sub(3).filter(|keep| *keep >= LEAST_QUOTED)?;
    };
    let ink = if c.dark || c.eink { c.obi_ink } else { c.obi_ink.opacity(0.86) };
    let cite = place.map(|place| {
        tategaki(place.clone())
            .id("cover-place")
            .em(room.em(size))
            .pitch(room.px(pitch))
            .columns(1)
            .align(Align::Bottom)
            .ink(ink)
            .h(room.px(tall))
    });
    let quoted = side_by_side(&columns, &QUOTE, QUOTE_SIZE, tall, room);
    Some(
        div()
            .flex_none()
            .flex()
            .flex_row_reverse()
            .gap(room.px(before))
            .child(quoted.id("cover-quotation").role(Role::Label).aria_value(said))
            .children(cite)
            .into_any_element(),
    )
}
