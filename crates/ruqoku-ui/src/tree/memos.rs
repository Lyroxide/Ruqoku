//! The paper mark on the row of an item that has memos: a click or a drag
//! takes one out onto the page. The notes are read in the background as their
//! rows come into view.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::Side;
use gpui_kit::{
    Anchor, AnyElement, AppContext, ClickEvent, Context, Empty, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, WeakEntity, div, px,
};

use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::memos::{MemoRef, SEPARATOR, parse};
use ruqoku_core::project::{ItemId, TextKind};
use ruqoku_editor::Translate;

use super::{TreeEvent, TreeView};
use crate::inspector::paper::{CarriedMemo, gist};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets::{self, act};

/// How much of a memo is kept to tell it from the others.
const KEPT: usize = 200;
/// How much of it a menu shows.
const SHOWN: usize = 26;

/// The start of a memo that has something on it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Start {
    /// Its place in the notes, empty memos counted.
    index: usize,
    text: String,
    pictures: bool,
}

fn starts(notes: &str) -> Vec<Start> {
    notes
        .split(SEPARATOR)
        .enumerate()
        .filter_map(|(index, part)| {
            let memo = parse(part);
            let text: String = memo.text.trim_start().chars().take(KEPT).collect();
            let pictures = !memo.images.is_empty();
            (pictures || !text.is_empty()).then_some(Start { index, text, pictures })
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Marks {
    /// The memos of the items whose rows have been in view. `None` while an
    /// item's notes are being read.
    of: HashMap<ItemId, Option<Vec<Start>>>,
    /// The memos that lie on the page or in the band.
    out: HashSet<MemoRef>,
}

impl Marks {
    fn of(&self, id: &ItemId) -> &[Start] {
        self.of.get(id).and_then(|found| found.as_deref()).unwrap_or_default()
    }
}

impl TreeView {
    /// Which memos are out, so that a row whose memos all are shows an empty
    /// outline in place of the paper.
    pub(crate) fn set_memos_out(&mut self, out: HashSet<MemoRef>, cx: &mut Context<Self>) {
        if self.memos.out != out {
            self.memos.out = out;
            cx.notify();
        }
    }

    pub(super) fn notes_changed(&mut self, id: &ItemId, notes: &str, cx: &mut Context<Self>) {
        let now = starts(notes);
        // An item whose row has not been in view is read when it is.
        if let Some(known) = self.memos.of.get_mut(id)
            && known.as_ref() != Some(&now)
        {
            *known = Some(now);
            cx.notify();
        }
    }

    pub(super) fn read_memos(&mut self, rows: &[(ItemId, usize)], cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let files: Vec<_> = rows
            .iter()
            .filter(|(id, _)| !self.memos.of.contains_key(id) && p.item(id).is_some())
            .map(|(id, _)| (id.clone(), p.plain_file(id, TextKind::Notes)))
            .collect();
        if files.is_empty() {
            return;
        }
        for (id, _) in &files {
            self.memos.of.insert(id.clone(), None);
        }
        let read = cx.background_spawn(async move {
            // Notes that can't be read have no mark. The details say why.
            let found = |notes: String| starts(&notes);
            files.into_iter().map(|(id, file)| (id, file.read().map(found).unwrap_or_default())).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |tree: &mut TreeView, cx| {
                for (id, found) in read {
                    // What was written meanwhile is newer than what was read.
                    if let Some(known) = tree.memos.of.get_mut(&id).filter(|known| known.is_none()) {
                        *known = Some(found);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The mark on the row of `id`, if it has memos.
    pub(super) fn memo_mark(&self, id: &ItemId, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let memos = self.memos.of(id);
        let first = MemoRef::new(id.clone(), memos.first()?.index);
        let n = memos.len();
        let taken = memos.iter().all(|m| self.memos.out.contains(&MemoRef::new(id.clone(), m.index)));
        let (paper, held) = if c.dark { (0.45, 0.7) } else { (0.48, 0.68) };
        let clear = c.chart.opacity(0.0);
        let fill = if taken { clear } else { widgets::blend_hsla(c.bg, c.chart, paper) };
        let hover = if taken { c.hover } else { widgets::blend_hsla(c.bg, c.chart, held) };
        let edge = if taken { c.fg.opacity(0.38) } else { clear };
        let lang = cx.lang();
        let label = lang.t_args("tree.memos_n", &[("n", &i18n::format_int(n))]);
        let name = SharedString::from(format!("tree-memos-{id}"));
        let selector = name.clone();
        let mark = if n == 1 {
            let at = first.clone();
            div()
                .id(name.clone())
                .debug_selector(move || selector.to_string())
                .role(Role::Button)
                .aria_label(label)
                .w(px(11.0))
                .h(px(15.0))
                .rounded(px(1.0))
                .bg(fill)
                .border_1()
                .border_dashed()
                .border_color(edge)
                .cursor_grab()
                .hover(move |d| d.bg(hover))
                // The row under it is neither chosen nor opened.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(TreeEvent::TakeMemo(at.clone()));
                }))
                .on_drag(CarriedMemo(first), |_, _, _, cx| cx.new(|_| Empty))
                .into_any_element()
        } else {
            let look = ButtonCustomVariant::new(cx).color(clear).foreground(c.fg).hover(hover).active(hover);
            let (weak, of) = (cx.weak_entity(), id.clone());
            let button = widgets::button(name.clone())
                .debug_selector(move || selector.to_string())
                .custom(look)
                .accessibility_label(label)
                .min_w(px(11.0))
                .h(px(15.0))
                .px(px(3.0))
                .rounded(px(1.0))
                .bg(fill)
                .border_1()
                .border_dashed()
                .border_color(edge)
                .child(div().ui_count().line_height(px(15.0)).child(i18n::format_int(n)))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                    let lang = cx.lang();
                    match weak.upgrade() {
                        Some(tree) => memo_items(&weak, &tree.read(cx).memos, &of, lang, menu),
                        None => menu,
                    }
                });
            div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(button).into_any_element()
        };
        Some(widgets::tip(name, mark, lang.t("tree.memo_out")).flex_none().into_any_element())
    }

    /// The memos of `id` in its row's menu, for the keyboard.
    pub(super) fn memo_menu(
        tree: &WeakEntity<TreeView>,
        id: &ItemId,
        menu: PopupMenu,
        window: &mut gpui_kit::Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(view) = tree.upgrade() else { return menu };
        let lang = cx.lang();
        let found: Vec<usize> = view.read(cx).memos.of(id).iter().map(|m| m.index).collect();
        match found.as_slice() {
            [] => menu,
            [one] => {
                let at = MemoRef::new(id.clone(), *one);
                menu.item(
                    PopupMenuItem::new(lang.t("tree.memo_out"))
                        .on_click(act(tree, move |_, _, cx| cx.emit(TreeEvent::TakeMemo(at.clone())))),
                )
            }
            _ => {
                let (tree, id) = (tree.clone(), id.clone());
                menu.submenu(lang.t("tree.memo_out"), window, cx, move |menu, _, cx| match tree.upgrade() {
                    Some(view) => memo_items(&tree, &view.read(cx).memos, &id, lang, menu),
                    None => menu,
                })
            }
        }
    }
}

/// An entry for each memo of `id`, by its first words. Those that are out are
/// ticked; one of them comes to the front.
fn memo_items(tree: &WeakEntity<TreeView>, marks: &Marks, id: &ItemId, lang: Lang, menu: PopupMenu) -> PopupMenu {
    let mut menu = menu.check_side(Side::Right);
    for memo in marks.of(id) {
        let at = MemoRef::new(id.clone(), memo.index);
        let out = marks.out.contains(&at);
        menu = menu.item(
            PopupMenuItem::new(gist(&memo.text, memo.pictures, SHOWN, lang))
                .checked(out)
                .on_click(act(tree, move |_, _, cx| cx.emit(TreeEvent::TakeMemo(at.clone())))),
        );
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memo_counts_once_something_is_on_it() {
        assert!(starts("").is_empty());
        assert!(starts(" \n").is_empty());
        let notes = format!("{SEPARATOR}石段は百十八段{SEPARATOR}  鍵は真鍮");
        let found: Vec<(usize, String)> = starts(&notes).into_iter().map(|m| (m.index, m.text)).collect();
        // The empty one before them keeps its number.
        assert_eq!(found, [(1, "石段は百十八段".to_owned()), (2, "鍵は真鍮".to_owned())]);
    }

    #[test]
    fn a_memo_of_pictures_alone_counts() {
        let name = format!("{}.png", "a".repeat(64));
        let found = starts(&format!("\n![](../../memo-images/{name})"));
        assert_eq!(found, [Start { index: 0, text: String::new(), pictures: true }]);
    }
}
