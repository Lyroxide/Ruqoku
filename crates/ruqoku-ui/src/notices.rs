use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::accesskit::Live;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Hsla, InteractiveElement, IntoElement, MouseMoveEvent, ParentElement,
    Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled, Task, Window, canvas, div, prelude::*, px,
};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::{ItemId, WritingMode};
use ruqoku_editor::{PageBox, Translate};

use crate::pane::Pane;
use crate::scale::{self, TypeScale};
use crate::theme::{self, Chrome, chrome};
use crate::widgets::{self, IconButton, Named};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    pub item: ItemId,
    pub pos: Pos,
}

/// What a notice tells, which its icon shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    /// What was asked for is done.
    Done,
    /// Something to know, such as why nothing was done.
    Information,
    Error,
}

pub struct Notice {
    pub id: u64,
    pub text: String,
    pub detail: Vec<(String, Option<Jump>)>,
    pub kind: NoticeKind,
    pub action: Option<NoticeAction>,
    sticky: bool,
    linger: Option<Task<()>>,
    pub focus: FocusHandle,
    /// Whether one of its buttons had the keys when it was drawn last.
    focused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeAction {
    SaveRepairs,
    OpenFolder(PathBuf),
    /// Undo a change to the tree, by its number, while nothing was changed
    /// after it.
    UndoTree(u64),
    /// Open a page beside the text.
    OpenPage(ItemId),
    OpenSettings,
    /// Bring back a deleted memo, by the number of its deletion.
    UndoMemo(u64),
}

impl NoticeAction {
    pub fn key(&self) -> &'static str {
        match self {
            NoticeAction::SaveRepairs => "load.save_repairs",
            NoticeAction::OpenFolder(_) => "export.open_folder",
            NoticeAction::UndoTree(_) | NoticeAction::UndoMemo(_) => "cmd.undo",
            NoticeAction::OpenPage(_) => "name_page.open",
            NoticeAction::OpenSettings => "cmd.open_settings",
        }
    }
}

pub enum NoticeEvent {
    Show(Jump),
    /// The writer pressed a notice's button; the notice goes.
    Action(NoticeAction),
    /// The button that had the keys is gone, and something else has to have
    /// them.
    KeysLeft,
}

const SHOWN: usize = 4;
const LINGER: Duration = Duration::from_secs(5);

/// The widest a notice grows before its text goes on to a second line.
const WIDEST: f32 = 640.0;
/// How far the notices stay from the sides of their room, from its foot, and
/// from the line being written.
const SIDE: f32 = 16.0;
const FOOT: f32 = 14.0;
const CLEAR: f32 = 10.0;
/// The tallest a notice's list of details grows before it scrolls.
const DETAIL: f32 = 200.0;

#[derive(Default)]
pub struct Notices {
    list: Vec<Notice>,
    next: u64,
    hovered: bool,
    /// Where they were drawn last, for telling whether they would lie on the
    /// line being written.
    room: Option<Bounds<Pixels>>,
    line: Option<Line>,
}

/// The line the caret is on, across the whole of its pane's page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub vertical: bool,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Line {
    /// The line being written in `pane`, in the window's coordinates.
    pub fn in_pane(pane: &Entity<Pane>, cx: &App) -> Option<Line> {
        Self::on_page(&pane.read(cx).editor()?.read(cx).page_box()?)
    }

    fn on_page(page: &PageBox) -> Option<Line> {
        let (caret, text, half) = (page.caret?.center(), page.text, page.pitch / 2.0);
        let mut line = Line {
            vertical: page.mode == WritingMode::Vertical,
            left: text.left().as_f32(),
            top: text.top().as_f32(),
            right: text.right().as_f32(),
            bottom: text.bottom().as_f32(),
        };
        if line.vertical {
            (line.left, line.right) = (caret.x.as_f32() - half, caret.x.as_f32() + half);
        } else {
            (line.top, line.bottom) = (caret.y.as_f32() - half, caret.y.as_f32() + half);
        }
        Some(line)
    }
}

/// Which part of the width the notices stand in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Whole,
    /// Up against the line being written, on its left or its right.
    LeftOfLine,
    RightOfLine,
}

/// The room between the notices and each edge of where they are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    part: Part,
    left: f32,
    right: f32,
    bottom: f32,
}

/// Where notices of about `size` stand in a room `width` by `height`: in the
/// middle of its foot, unless they would lie on the line being written. Then
/// they stand beside a vertical line and above a horizontal one.
fn place((width, height): (f32, f32), size: (f32, f32), line: Option<Line>) -> Place {
    let mut place = Place { part: Part::Whole, left: SIDE, right: SIDE, bottom: FOOT };
    let Some(line) = line else { return place };
    let (from, to) = ((width - size.0) / 2.0 - CLEAR, (width + size.0) / 2.0 + CLEAR);
    let (top, foot) = (height - FOOT - size.1 - CLEAR, height);
    let covered = line.right > from && line.left < to && line.bottom > top && line.top < foot;
    if !covered {
        return place;
    }
    if !line.vertical {
        // A line at the very top of a low window leaves nowhere to go.
        if line.top - CLEAR >= size.1 {
            place.bottom = height - line.top + CLEAR;
        }
        return place;
    }
    let (before, after) = (line.left - CLEAR - SIDE, width - SIDE - line.right - CLEAR);
    // The side the middle is on is the shorter way.
    let left = if line.left + line.right >= width {
        before >= size.0 || before >= after
    } else {
        after < size.0 && before > after
    };
    if left {
        place.part = Part::LeftOfLine;
        place.right = width - line.left + CLEAR;
    } else {
        place.part = Part::RightOfLine;
        place.left = line.right + CLEAR;
    }
    place
}

/// About how wide `text` is in the size notices are set in, to choose their
/// place before they are laid out. Kana and kanji fill their square and Latin
/// letters about half of it.
fn width_of(text: &str) -> f32 {
    text.chars().map(|c| if c.is_ascii() { 8.0 } else { 15.0 }).sum()
}

/// About how much room a notice takes, `action` being the words on its button.
fn size_of(text: &str, detail: &[(String, Option<Jump>)], action: Option<&str>) -> (f32, f32) {
    let button = action.map_or(0.0, |a| width_of(a) + 24.0);
    let beside = 14.0 + scale::ICON.as_f32() + 9.0 + button + scale::MINI.as_f32() + 19.0;
    let longest = detail.iter().map(|(t, _)| width_of(t)).fold(width_of(text), f32::max);
    let width = (beside + longest).min(WIDEST);
    let lines = |text: &str| (width_of(text) / (width - beside)).ceil().max(1.0);
    let detail: f32 = detail.iter().map(|(t, _)| lines(t) * 22.0 + 2.0).sum();
    (width, 16.0 + lines(text) * 24.0 + detail.min(DETAIL))
}

impl EventEmitter<NoticeEvent> for Notices {}

impl Notices {
    /// Something to know, which goes by itself.
    pub fn text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.passing(text.into(), NoticeKind::Information, cx);
    }

    /// Says that what was asked for is done, and goes by itself.
    pub fn done(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.passing(text.into(), NoticeKind::Done, cx);
    }

    /// The same message again, as each key typed into a locked document
    /// gives, keeps the one shown for longer rather than stacking up.
    fn passing(&mut self, text: String, kind: NoticeKind, cx: &mut Context<Self>) {
        if let Some(last) = self.list.last_mut()
            && last.text == text
            && last.kind == kind
            && last.detail.is_empty()
            && last.action.is_none()
        {
            last.linger = (!self.hovered && !last.focused).then(|| Self::linger(last.id, cx));
            return;
        }
        self.post_with(text, Vec::new(), kind, false, None, cx);
    }

    /// Says that `step` is done, the last change to the tree, and offers to
    /// undo it.
    pub fn undoable(&mut self, text: impl Into<String>, step: Option<u64>, cx: &mut Context<Self>) {
        self.post_with(text.into(), Vec::new(), NoticeKind::Done, false, step.map(NoticeAction::UndoTree), cx);
    }

    /// Takes the offer to undo from every notice but that of `step`, which
    /// undo would revert next. It would undo something else.
    pub fn keep_undo(&mut self, step: Option<u64>, cx: &mut Context<Self>) {
        for n in &mut self.list {
            if matches!(n.action, Some(NoticeAction::UndoTree(of)) if Some(of) != step) {
                n.action = None;
                if std::mem::take(&mut n.focused) {
                    cx.emit(NoticeEvent::KeysLeft);
                }
                cx.notify();
            }
        }
    }

    /// An error, shown until dismissed.
    pub fn error(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.post_with(text.into(), Vec::new(), NoticeKind::Error, true, None, cx);
    }

    pub fn post_with(
        &mut self,
        text: String,
        detail: Vec<(String, Option<Jump>)>,
        kind: NoticeKind,
        sticky: bool,
        action: Option<NoticeAction>,
        cx: &mut Context<Self>,
    ) {
        self.next += 1;
        let id = self.next;
        let linger = (!sticky && !self.hovered).then(|| Self::linger(id, cx));
        let focus = cx.focus_handle();
        self.list.push(Notice { id, text, detail, kind, action, sticky, linger, focus, focused: false });
        if self.list.len() > SHOWN {
            // The one the keys are on is being read.
            let oldest = self.list.iter().find(|n| !n.focused).unwrap_or(&self.list[0]).id;
            self.remove(|n| n.id == oldest, cx);
        }
        cx.notify();
    }

    fn remove(&mut self, gone: impl Fn(&Notice) -> bool, cx: &mut Context<Self>) {
        let focused = self.list.iter().any(|n| n.focused && gone(n));
        self.list.retain(|n| !gone(n));
        if self.list.is_empty() {
            self.hovered = false;
        }
        if focused {
            cx.emit(NoticeEvent::KeysLeft);
        }
        cx.notify();
    }

    fn linger(id: u64, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINGER).await;
            let _ = this.update(cx, |n: &mut Notices, cx| n.dismiss(id, cx));
        })
    }

    pub fn hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        for n in self.list.iter_mut().filter(|n| !n.sticky && !n.focused) {
            n.linger = (!hovered).then(|| Self::linger(n.id, cx));
        }
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.remove(|n| n.id == id, cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.remove(|_| true, cx);
    }

    /// A notice stays while the keys are on one of its buttons, as it does
    /// under the pointer.
    fn follow_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        for n in &mut self.list {
            let focused = n.focus.contains_focused(window, cx);
            if std::mem::replace(&mut n.focused, focused) != focused && !n.sticky {
                n.linger = (!focused && !self.hovered).then(|| Self::linger(n.id, cx));
            }
        }
    }

    /// The notices shown, oldest first.
    pub fn list(&self) -> &[Notice] {
        &self.list
    }
}

/// What a notice is drawn in: near black on paper, a lighter grey than the
/// menus in the dark, so that it stands apart from the page and the band.
struct Ink {
    ground: Hsla,
    words: Hsla,
    small: Hsla,
    link: Hsla,
    error: Hsla,
}

impl Ink {
    fn new(c: &Chrome) -> Ink {
        let (ground, words) = match (c.eink, c.dark) {
            (true, _) => (c.raised, c.fg),
            (_, true) => (theme::over(gpui_kit::white().opacity(0.08), c.raised), c.fg),
            (_, false) => (c.fg, c.raised),
        };
        let light = c.dark || !c.eink;
        let read = |color| theme::readable(color, &[ground], light);
        Ink { ground, words, small: words.opacity(0.78), link: read(c.accent), error: read(c.danger) }
    }
}

impl Notices {
    /// Keeps the notices off the line being written from the next frame on.
    pub fn keep_clear(&mut self, line: Option<Line>) {
        self.line = line;
    }

    fn card(&self, n: &Notice, ink: &Ink, c: &Chrome, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = n.id;
        let error = n.kind == NoticeKind::Error;
        let style = |ink: Hsla, cx: &App| {
            ButtonCustomVariant::new(cx).foreground(ink).hover(ink.opacity(0.14)).active(ink.opacity(0.24))
        };
        let words = div().id("text").role(Role::Label).aria_value(n.text.clone()).child(n.text.clone());
        let words = widgets::announce(words, if error { Live::Assertive } else { Live::Polite });
        let icon = Icon::from(match n.kind {
            NoticeKind::Done => AssetIcon::Check,
            NoticeKind::Information => AssetIcon::Info,
            NoticeKind::Error => AssetIcon::TriangleAlert,
        });
        let show = cx.t("notice.show");
        let detail = n.detail.iter().enumerate().map(|(k, (text, jump))| {
            let line = div()
                .id(SharedString::from(format!("line-{k}")))
                .role(Role::Label)
                .aria_value(text.clone())
                .flex_auto()
                .min_w_0()
                .child(text.clone());
            let link = jump.clone().map(|j| {
                widgets::text_button(SharedString::from(format!("notice-{id}-{k}")), show.clone())
                    .aria_description(text.clone())
                    .flex_none()
                    .text_color(ink.link)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(NoticeEvent::Show(j.clone()))))
            });
            div().flex().gap_2().ui_small().line_height(px(22.0)).text_color(ink.small).child(line).children(link)
        });
        let detail = (!n.detail.is_empty()).then(|| {
            div()
                .id(SharedString::from(format!("notice-detail-{id}")))
                .max_h(px(DETAIL))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(detail)
        });
        let action = n.action.clone().map(|a| {
            widgets::button(SharedString::from(format!("notice-action-{id}")))
                .custom(style(ink.link, cx))
                .h(scale::SEGMENT)
                .my(px(-2.0))
                .flex_none()
                .debug_selector(move || format!("notice-action-{id}"))
                .named(cx.t(a.key()))
                .on_click(cx.listener(move |n, _, _, cx| {
                    n.dismiss(id, cx);
                    cx.emit(NoticeEvent::Action(a.clone()));
                }))
        });
        let dismiss = widgets::mini_icon(SharedString::from(format!("notice-x-{id}")))
            .custom(style(ink.words, cx))
            .on_click(cx.listener(move |n, _, _, cx| n.dismiss(id, cx)))
            .icon_tip(IconName::Close, cx.t("notice.dismiss"));
        widgets::lifted(div().id(SharedString::from(format!("notice-{id}"))), c)
            .debug_selector(move || format!("notice-{id}"))
            // A click on the text of a notice leaves the keys where they are.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .track_focus(&n.focus)
            .role(if error { Role::Alert } else { Role::Status })
            .max_w(px(WIDEST))
            .bg(ink.ground)
            .text_color(ink.words)
            .when(!c.eink, |d| d.border_color(ink.ground))
            .pl(px(14.0))
            .pr(px(10.0))
            .py(px(8.0))
            .flex()
            .items_start()
            .gap(px(9.0))
            .ui_body()
            .line_height(px(24.0))
            .cursor_default()
            .child(
                div()
                    .flex_none()
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .when(error, |d| d.text_color(ink.error))
                    .child(icon.size(scale::ICON)),
            )
            .child(div().flex_auto().min_w_0().child(words).children(detail))
            .children(action)
            .child(div().flex_none().child(dismiss))
    }
}

/// Laid over the whole of the box it is a child of, whose foot the notices
/// stand on. Only the notices themselves take the pointer.
impl Render for Notices {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let _ = this.update(cx, |n, _| n.room = Some(bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        self.follow_keys(window, cx);
        let over = div().absolute().inset_0().child(measure);
        if self.list.is_empty() {
            return over;
        }
        let c = chrome(cx);
        let ink = Ink::new(&c);
        let sizes = self.list.iter().map(|n| {
            size_of(&n.text, &n.detail, n.action.as_ref().map(|a| cx.t(a.key())).as_deref())
        });
        let size = sizes.fold((0.0_f32, -8.0_f32), |(w, h), n| (w.max(n.0), h + n.1 + 8.0));
        let room = self.room.unwrap_or(Bounds { origin: Default::default(), size: window.viewport_size() });
        let (x, y) = (room.origin.x.as_f32(), room.origin.y.as_f32());
        let line = self.line.map(|l| Line {
            left: l.left - x,
            top: l.top - y,
            right: l.right - x,
            bottom: l.bottom - y,
            ..l
        });
        let place = place((room.size.width.as_f32(), room.size.height.as_f32()), size, line);
        let cards: Vec<_> = self.list.iter().map(|n| self.card(n, &ink, &c, cx).into_any_element()).collect();
        let column = div()
            .id("notices")
            .debug_selector(|| "notices".into())
            .max_w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .occlude()
            .on_mouse_move(cx.listener(|n, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button.is_none() && !cx.has_active_drag() {
                    n.hover(true, cx);
                }
            }))
            .on_hover(cx.listener(|n, hovered: &bool, _, cx| {
                if !*hovered {
                    n.hover(false, cx);
                }
            }))
            .map(|d| match place.part {
                Part::Whole => d.items_center(),
                Part::LeftOfLine => d.items_end(),
                Part::RightOfLine => d.items_start(),
            })
            .children(cards);
        over.child(
            div()
                .absolute()
                .left(px(place.left))
                .right(px(place.right))
                .bottom(px(place.bottom))
                .flex()
                .map(|d| match place.part {
                    Part::Whole => d.justify_center(),
                    Part::LeftOfLine => d.justify_end(),
                    Part::RightOfLine => d.justify_start(),
                })
                .child(column),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: (f32, f32) = (960.0, 500.0);
    const TOAST: (f32, f32) = (300.0, 40.0);

    fn column(x: f32) -> Option<Line> {
        Some(Line { vertical: true, left: x - 18.0, top: 20.0, right: x + 18.0, bottom: 490.0 })
    }

    fn row(y: f32) -> Option<Line> {
        Some(Line { vertical: false, left: 100.0, top: y - 18.0, right: 860.0, bottom: y + 18.0 })
    }

    #[test]
    fn notices_stand_in_the_middle_of_the_foot() {
        let middle = Place { part: Part::Whole, left: SIDE, right: SIDE, bottom: FOOT };
        for line in [None, column(100.0), column(800.0), row(60.0), row(400.0)] {
            assert_eq!(place(ROOM, TOAST, line), middle, "{line:?}");
        }
        // The page of a pane above another ends before the notices begin.
        let above = column(480.0).map(|l| Line { bottom: 300.0, ..l });
        assert_eq!(place(ROOM, TOAST, above), middle);
    }

    #[test]
    fn notices_keep_off_the_line_being_written() {
        // Beside a vertical line, on the side that moves them least.
        let right = place(ROOM, TOAST, column(560.0));
        assert_eq!((right.part, ROOM.0 - right.right), (Part::LeftOfLine, 560.0 - 18.0 - CLEAR));
        let left = place(ROOM, TOAST, column(400.0));
        assert_eq!((left.part, left.left), (Part::RightOfLine, 400.0 + 18.0 + CLEAR));
        // Above a horizontal one.
        let low = place(ROOM, TOAST, row(470.0));
        assert_eq!(low.part, Part::Whole);
        assert_eq!(ROOM.1 - low.bottom, 470.0 - 18.0 - CLEAR);
    }

    #[test]
    fn a_wide_notice_takes_the_side_with_more_room() {
        let wide = (600.0, 40.0);
        assert_eq!(place(ROOM, wide, column(620.0)).part, Part::LeftOfLine);
        assert_eq!(place(ROOM, wide, column(330.0)).part, Part::RightOfLine);
        // A line near the top of a low window leaves nothing above it.
        let low = (960.0, 120.0);
        assert_eq!(place(low, (300.0, 90.0), row(60.0)).bottom, FOOT);
    }

    #[test]
    fn a_long_message_is_counted_as_more_lines() {
        let short = size_of("保存しました", &[], None);
        assert!(short.0 < 200.0 && short.1 == 40.0, "{short:?}");
        assert!(size_of("保存しました", &[], Some("元に戻す")).0 > short.0);
        let long = size_of(&"長い知らせ".repeat(20), &[], None);
        assert_eq!(long.0, WIDEST);
        assert!(long.1 > 60.0, "{long:?}");
    }
}
