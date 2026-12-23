//! The back half of the obi: the other books, one to a column as on the flap
//! of a paperback, and the ways to begin or open another.

use std::path::PathBuf;

use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, IntoElement, ParentElement, SharedString, Stateful, Styled, WeakEntity,
    Window, div, prelude::*, px,
};

use ruqoku_core::i18n::{Lang, format_int};
use ruqoku_core::project::sample;
use ruqoku_core::timestamp::{Day, Timestamp};
use ruqoku_editor::{Translate, Typeface, tategaki};

use super::cover::{self, Rank, section, tag, tool};
use super::room::Room;
use super::setting::{Hand, side_by_side};
use super::{Book, StartEvent, StartScreen};
use crate::menus;
use crate::scale::TypeScale;
use crate::theme::{Chrome, Jacket, chrome};
use crate::widgets;

/// The titles on the list, and the small line beside each.
const TITLE: Hand = Hand { face: Typeface::Serif, leading: 1.3, spacing: 0.0 };
const TITLE_SIZE: f32 = 19.0;
const NOTE_SIZE: f32 = 14.0;
const NOTE_PITCH: f32 = 20.0;
/// Over and under a book's column, and beside it.
const INSET: (f32, f32) = (8.0, 9.0);
/// The column that says how many more there are.
const MORE: f32 = 46.0;
/// The most books a menu names itself.
const NAMED: usize = 8;

/// The sample's title where there is no other book to name.
const STORY: Hand = Hand { face: Typeface::SerifBold, leading: 1.3, spacing: 0.0 };
const STORY_SIZE: f32 = 30.0;
const SYNOPSIS: (f32, f32) = (17.0, 33.0);

pub(super) fn back(s: &StartScreen, room: &Room, j: &Jacket, cx: &mut Context<StartScreen>) -> Div {
    let c = chrome(cx);
    let lang = cx.lang();
    let others = s.others();
    let whole = s.form.is_some() || s.front().is_some();
    // How wide the longest of the three buttons is.
    let acts_wide = if lang == Lang::Ja { 206.0 } else { 184.0 };
    let tagged = if room.small_print() { 16.0 + 14.0 + room.gap() } else { 0.0 };
    let free = room.half() - 2.0 * room.margin() - tagged - acts_wide - room.gap();
    let known = s.front().is_some_and(|b| *b.title == *sample::title());
    let (name, list) = if !others.is_empty() {
        ("書きかけの物語", Some(books(others, free, room, &c, cx)))
    } else if known {
        ("", None)
    } else {
        ("まずは、読むだけでも", Some(story(free, room, cx)))
    };
    let act = |id: &'static str, icon: IconName, key: &str, cx: &mut Context<StartScreen>| {
        tool(id, Rank::Other, room, j, cx)
            .debug_selector(move || id.into())
            .accessibility_label(cx.t(key))
            .child(cover::icon(icon, room))
            .child(cover::word(cx.t(key), 16.0, room))
    };
    let acts = div()
        .flex_none()
        .flex()
        .flex_col()
        .items_start()
        .justify_end()
        .gap(room.px(9.0))
        .when(whole, |d| {
            d.child(
                act("start-new", IconName::Plus, "start.new", cx)
                    .on_click(cx.listener(|s, _, window, cx| s.show_new_form(window, cx))),
            )
            .child(
                act("start-open", IconName::FolderOpen, "start.open", cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(StartEvent::OpenDialog))),
            )
        })
        .child(
            act("start-sample", IconName::BookOpen, "start.sample", cx)
                .on_click(cx.listener(|s, _, window, cx| s.show_sample(window, cx))),
        );
    section(room)
        .when(room.small_print() && !name.is_empty(), |d| d.child(tag(name, room, j)))
        .children(list)
        .child(div().flex_1())
        .child(acts)
}

/// The sample, for whoever has nothing else to go on with.
fn story(free: f32, room: &Room, cx: &mut App) -> AnyElement {
    let tall = room.copy();
    let title = STORY.fit(sample::title(), &[STORY_SIZE, 26.0, 22.0], free.max(40.0), tall, cx);
    let (size, pitch) = SYNOPSIS;
    let columns = ((free - title.wide(&STORY) - room.gap()) / pitch).floor();
    div()
        .flex_none()
        .flex()
        .flex_row_reverse()
        .gap(room.px(room.gap()))
        .child(side_by_side(&title.columns, &STORY, title.size, tall, room))
        .when(columns >= 2.0, |d| {
            d.child(
                tategaki(sample::synopsis())
                    .id("cover-synopsis")
                    .face(Typeface::Serif)
                    .em(room.em(size))
                    .pitch(room.px(pitch))
                    .columns(columns as usize)
                    .h(room.px(tall)),
            )
        })
        .into_any_element()
}

/// As many of the books as there is room for, the newest on the right.
fn books(others: Vec<Book>, free: f32, room: &Room, c: &Chrome, cx: &mut Context<StartScreen>) -> AnyElement {
    let start = cx.weak_entity();
    let today = Timestamp::now().local_date();
    let tall = room.copy() - 2.0 * INSET.0;
    let titles: Vec<Vec<String>> = others
        .iter()
        .map(|b| {
            let whole = TITLE.columns(&b.title, TITLE_SIZE, 2, tall, cx);
            whole.unwrap_or_else(|| TITLE.cut(&b.title, TITLE_SIZE, 2, tall, cx))
        })
        .collect();
    let widths: Vec<f32> = titles.iter().map(|t| width(t.len())).collect();
    let shown = fitting(&widths, free);
    let columns: Vec<AnyElement> = others[..shown]
        .iter()
        .zip(&titles)
        .zip(&widths)
        .map(|((book, title), wide)| column(book, title, *wide, tall, today, &start, room, c, cx))
        .collect();
    let hidden = others[shown..].to_vec();
    div()
        .flex_none()
        .flex()
        .flex_row_reverse()
        .items_stretch()
        .children(columns)
        .when(!hidden.is_empty(), |d| d.child(more(hidden, tall, &start, room, c, cx)))
        .into_any_element()
}

/// The width of a book's column, whose title takes so many.
fn width(columns: usize) -> f32 {
    2.0 * INSET.1 + (columns.max(1) as f32 * TITLE_SIZE * TITLE.leading).ceil() + 3.0 + NOTE_PITCH + 1.0
}

/// How many books of these widths have room, the column for the rest of them
/// included.
fn fitting(widths: &[f32], free: f32) -> usize {
    if widths.iter().sum::<f32>() <= free {
        return widths.len();
    }
    let mut taken = MORE;
    widths
        .iter()
        .take_while(|wide| {
            taken += **wide;
            taken <= free
        })
        .count()
}

#[allow(clippy::too_many_arguments)]
fn column(
    book: &Book,
    title: &[String],
    wide: f32,
    tall: f32,
    today: Day,
    start: &WeakEntity<StartScreen>,
    room: &Room,
    c: &Chrome,
    cx: &mut Context<StartScreen>,
) -> AnyElement {
    let lang = cx.lang();
    let id = SharedString::from(format!("recent-{}", book.path.display()));
    let small = if c.dark || c.eink { 1.0 } else { 0.88 };
    let faint = if book.here { 1.0 } else if c.dark || c.eink { 0.9 } else { 0.74 };
    let note = |text: String| tategaki(text).em(room.em(NOTE_SIZE)).pitch(room.px(NOTE_PITCH)).columns(1);
    let content = div()
        .flex()
        .flex_row_reverse()
        .gap(room.px(3.0))
        .h(room.px(tall))
        .child(side_by_side(title, &TITLE, TITLE_SIZE, tall, room).opacity(faint))
        .child(
            div()
                .flex_none()
                .h_full()
                .flex()
                .flex_col()
                .justify_between()
                .opacity(small)
                .child(note(ago(book, today)))
                .child(note(format!("{}字", format_int(book.chars)))),
        );
    let opened = if book.here { opened(book.opened, today, lang) } else { lang.t("start.missing") };
    let tip = format!("{}\n{}\n{opened}", book.title, book.path.display());
    let selector = id.clone();
    let button = plain(id.clone(), wide - 1.0, room, c, cx)
        .debug_selector(move || selector.to_string())
        .accessibility_label(format!("{} ({opened}, {})", book.title, lang.format_chars(book.chars)))
        .child(content);
    let button = if book.here {
        let path = book.path.clone();
        let button = button.on_click(cx.listener(move |s: &mut StartScreen, _, window, cx| {
            s.leave(StartEvent::Open(path.clone()), window, cx);
        }));
        widgets::tip(id.clone(), button, tip)
    } else {
        let (book, start) = (book.clone(), start.clone());
        let button = button
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, cx| about(menu, &book, &start, cx));
        widgets::tip(id.clone(), button, tip)
    };
    let (book, start) = (book.clone(), start.clone());
    ruled(SharedString::from(format!("{id}-column")), c)
        .child(button)
        .context_menu(move |menu, _, cx| about(menu, &book, &start, cx))
        .into_any_element()
}

/// The column that stands for the books there is no room for.
fn more(
    hidden: Vec<Book>,
    tall: f32,
    start: &WeakEntity<StartScreen>,
    room: &Room,
    c: &Chrome,
    cx: &mut Context<StartScreen>,
) -> AnyElement {
    let said = format!("ほか{}作", hidden.len());
    let start = start.clone();
    let button = plain("start-more".into(), MORE - 1.0, room, c, cx)
        .debug_selector(|| "start-more".into())
        .accessibility_label(cx.lang().t_args("cover.more_books", &[("n", &format_int(hidden.len()))]))
        .child(TITLE.column(&said, TITLE_SIZE, room).h(room.px(tall)))
        .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, window, cx| {
            listing(menu, &hidden, &start, window, cx)
        });
    ruled("start-more-column".into(), c).child(button).into_any_element()
}

/// A column's box, with the rule on its left.
fn ruled(id: SharedString, c: &Chrome) -> Stateful<Div> {
    let ink = if c.eink { c.obi_ink } else { c.obi_ink.opacity(0.32) };
    div().id(id).flex_none().border_l_1().border_color(ink)
}

/// A button without an edge or a ground of its own, as tall as the copy.
fn plain(id: SharedString, wide: f32, room: &Room, c: &Chrome, cx: &App) -> Button {
    let hover = c.obi_open.opacity(if c.eink { 1.0 } else { 0.6 });
    widgets::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(c.obi.opacity(0.0))
                .foreground(c.obi_ink)
                .hover_foreground(c.obi_ink)
                .hover(hover)
                .active(hover),
        )
        .rounded(px(0.0))
        .px_0()
        .w(room.px(wide))
        .h(room.px(room.copy()))
}

/// What can be done with a book besides opening it.
pub(super) fn about(menu: PopupMenu, book: &Book, start: &WeakEntity<StartScreen>, cx: &App) -> PopupMenu {
    let lang = cx.lang();
    let path = book.path.clone();
    let menu = if book.here {
        let folder = path.clone();
        menu.item(PopupMenuItem::new(lang.t("tree.reveal")).on_click(move |_, _, cx| cx.reveal_path(&folder)))
    } else {
        let (missing, shown) = (lang.t("start.missing"), path.display().to_string());
        let named = format!("{missing}: {shown}");
        let (start, lost) = (start.clone(), path.clone());
        menu.item(
            PopupMenuItem::element(move |_, cx| {
                let c = chrome(cx);
                div()
                    .w(px(300.0))
                    .py(px(4.0))
                    .flex()
                    .flex_col()
                    .whitespace_normal()
                    .ui_small()
                    .line_height(px(22.0))
                    .child(div().text_color(c.fg).child(missing.clone()))
                    .child(div().text_color(c.muted).child(shown.clone()))
            })
            .accessibility_label(named)
            .disabled(true),
        )
        .separator()
        .item(PopupMenuItem::new(lang.t("cover.find_folder")).on_click(move |_, window, cx| {
            let lost = lost.clone();
            let _ = start.update(cx, |s, cx| s.find_folder(lost, window, cx));
        }))
    };
    menu.item(removal(lang.t("start.remove"), path, start))
}

/// Takes a book off the list. The screen gets the keys, since the button that
/// had them may go with the book.
fn removal(label: String, path: PathBuf, start: &WeakEntity<StartScreen>) -> PopupMenuItem {
    let start = start.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = start.update(cx, |s, cx| s.restore_focus(window, cx));
        menus::update_recent(cx, |recent| recent.remove(&path));
    })
}

/// Books as a menu, for those that have no column of their own.
pub(super) fn listing(
    mut menu: PopupMenu,
    books: &[Book],
    start: &WeakEntity<StartScreen>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    if books.len() > NAMED {
        let (rest, start) = (books[NAMED..].to_vec(), start.clone());
        let label = cx.lang().t_args("cover.more_books", &[("n", &format_int(rest.len()))]);
        return listing(menu, &books[..NAMED], &start.clone(), window, cx)
            .submenu(label, window, cx, move |menu, window, cx| listing(menu, &rest, &start, window, cx));
    }
    for book in books {
        let (book, start) = (book.clone(), start.clone());
        menu = if book.here {
            let path = book.path.clone();
            menu.item(PopupMenuItem::new(book.title.clone()).on_click(move |_, window, cx| {
                let event = StartEvent::Open(path.clone());
                let _ = start.update(cx, |s, cx| s.leave(event, window, cx));
            }))
        } else {
            menu.submenu(book.title.clone(), window, cx, move |menu, _, cx| about(menu, &book, &start, cx))
        };
    }
    let here: Vec<Book> = books.iter().filter(|b| b.here).cloned().collect();
    if here.is_empty() {
        return menu;
    }
    let (remove, start) = (cx.t("start.remove"), start.clone());
    menu.separator().submenu(remove, window, cx, move |menu, _, _| {
        here.iter().fold(menu, |menu, book| menu.item(removal(book.title.to_string(), book.path.clone(), &start)))
    })
}

/// When a book was last open, as it is printed beside its title.
fn ago(book: &Book, today: Day) -> String {
    let day = book.opened.local_date();
    if !book.here {
        "フォルダなし".into()
    } else if day == today {
        "今日".into()
    } else if Some(day) == today.previous_day() {
        "昨日".into()
    } else if day.year() == today.year() {
        format!("{}月{}日", day.month() as u8, day.day())
    } else {
        format!("{}年{}月", day.year(), day.month() as u8)
    }
}

/// When a book was last open, in the interface's words.
pub(super) fn opened(at: Timestamp, today: Day, lang: Lang) -> String {
    let day = at.local_date();
    let (h, m, _) = at.to_local().to_hms();
    let when = if day == today {
        format!("{} {h:02}:{m:02}", lang.t("date.today"))
    } else if Some(day) == today.previous_day() {
        format!("{} {h:02}:{m:02}", lang.t("start.yesterday"))
    } else {
        lang.format_date(day.year(), day.month() as u8, day.day())
    };
    lang.t_args("cover.opened", &[("when", &when)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn books_without_room_share_the_last_column() {
        let widths = [width(1), width(2), width(1)];
        let all = widths.iter().sum::<f32>();
        assert_eq!(fitting(&widths, all), 3);
        assert_eq!(fitting(&widths, all - 1.0), 2, "the third makes room for the column that names it");
        assert_eq!(fitting(&widths, widths[0] + MORE), 1);
        assert_eq!(fitting(&widths, 20.0), 0);
        assert_eq!(fitting(&[], 0.0), 0);
    }
}
