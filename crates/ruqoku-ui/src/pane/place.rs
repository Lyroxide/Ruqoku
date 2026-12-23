//! Where a pane is in the project, and the way to anywhere else, in one field
//! on the toolbar: a chapter's name goes up to the chapter, the document's own
//! opens the list of titles.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::input::{self as text_input, Escape};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Role,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px, relative,
};

use ruqoku_core::collections::Subject;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, ItemKind, MetaChange, Project, display_title};
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::{DraggedPane, Pane, PaneContent, PaneEvent, collection_name};
use crate::actions::QuickOpen;
use crate::popup::{ContextMenuExt, PopupMenu, PopupMenuItem};
use crate::scale::{self, TypeScale};
use crate::theme::chrome;
use crate::toolbar::fit::{self, Ruler};
use crate::tree::{DraggedItems, TreeCommand, lock_change};
use crate::widgets::{self, act};

/// Fills the menu on the name of an item. The main window has the tree's own.
pub(crate) type ItemMenu = Rc<dyn Fn(&ItemId, PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// How tall the names in the field are.
const NAME: f32 = 26.0;
/// Of the field's width, the most that one chapter's name takes.
const CHAPTER: f32 = 0.55;

/// What a name above the document's leads up to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Up {
    Item(ItemId),
    /// The list of collections, for a collection read as one text.
    Collections,
}

/// Where a pane is in the project.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Place {
    /// What stands above, outermost first, without the top-level folder,
    /// which the spine shows.
    pub ups: Vec<(Up, String)>,
    pub name: String,
    /// The item that `name` is of, where it is of one.
    pub item: Option<ItemId>,
}

/// `id` and the folders above it, outermost first.
fn chain(p: &Project, id: &ItemId, lang: i18n::Lang) -> Vec<(ItemId, String)> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut at = p.item(id);
    while let Some(item) = at {
        if !seen.insert(item.id.clone()) {
            break;
        }
        chain.push((item.id.clone(), display_title(item, lang)));
        at = item.parent.as_ref().and_then(|parent| p.item(parent));
    }
    chain.reverse();
    chain
}

impl Place {
    fn of_item(p: &Project, id: &ItemId, lang: i18n::Lang) -> Place {
        let mut above = chain(p, id, lang);
        let Some((item, name)) = above.pop() else { return Place::default() };
        Place { ups: Self::below_root(above), name, item: Some(item) }
    }

    /// Several items: the folders they all sit in lead to them. They go by
    /// their count alone, since called the selected items they read as the
    /// cards chosen in the pane.
    fn of_items(p: &Project, ids: &[ItemId], lang: i18n::Lang) -> Place {
        let mut common: Option<Vec<(ItemId, String)>> = None;
        for id in ids {
            let mut above = chain(p, id, lang);
            above.pop();
            common = Some(match common {
                None => above,
                Some(mut common) => {
                    let shared = common.iter().zip(&above).take_while(|(a, b)| a.0 == b.0).count();
                    common.truncate(shared);
                    common
                }
            });
        }
        let name = lang.t_args("pane.n_gathered", &[("n", &i18n::format_int(ids.len()))]);
        Place { ups: Self::below_root(common.unwrap_or_default()), name, item: None }
    }

    fn below_root(above: Vec<(ItemId, String)>) -> Vec<(Up, String)> {
        above.into_iter().skip(1).map(|(id, title)| (Up::Item(id), title)).collect()
    }
}

impl Pane {
    /// Where the pane is. A continuous text is where its caret is.
    pub(super) fn whereabouts(&self, cx: &App) -> Place {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        match &self.content {
            PaneContent::Empty => Place::default(),
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } | PaneContent::Viewer { item, .. } => {
                Place::of_item(p, item, lang)
            }
            PaneContent::Continuous { subject: Subject::Collection(col), item, .. } => {
                let collection = collection_name(col, p, lang).unwrap_or_default();
                match item {
                    Some(item) => {
                        let ups = vec![(Up::Collections, collection)];
                        Place { ups, ..Place::of_item(p, item, lang) }
                    }
                    None => Place { name: collection, ..Place::default() },
                }
            }
            PaneContent::Continuous { item: Some(item), .. } => Place::of_item(p, item, lang),
            PaneContent::Continuous { subject, .. }
            | PaneContent::Cards { subject, .. }
            | PaneContent::Outline { subject, .. } => match subject {
                Subject::Collection(col) => {
                    Place { name: collection_name(col, p, lang).unwrap_or_default(), ..Place::default() }
                }
                Subject::Items(items) => match items.as_slice() {
                    [one] => Place::of_item(p, one, lang),
                    many => Place::of_items(p, many, lang),
                },
            },
        }
    }

    /// Stands in the field while something is dragged that the view in the
    /// pane would keep for itself: dropped here it opens in the pane.
    pub(super) fn landing(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        let under = c.hover;
        div()
            .id("pane-landing")
            .debug_selector(|| "pane-landing".into())
            .w(px(width))
            .h(scale::CONTROL)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .rounded(px(3.0))
            .border_1()
            .border_dashed()
            .border_color(c.accent_text)
            .ui_body()
            .text_color(c.accent_text)
            .child(Icon::from(AssetIcon::FileText).small())
            .child(cx.t("pane.open_here"))
            .drag_over::<DraggedItems>(move |s, _, _, _| s.bg(under))
            .on_drop(cx.listener(|_, d: &DraggedItems, _, cx| cx.emit(PaneEvent::Dropped(d.items.clone()))))
            .into_any_element()
    }

    /// The field, `width` wide.
    pub(super) fn place(
        &self,
        width: f32,
        ruler: &Ruler,
        item_menu: Option<ItemMenu>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (lang, c) = (cx.lang(), chrome(cx));
        if let Some(t) = &self.title_edit {
            return div()
                .w(px(width))
                // Enter and Esc end the edit, and go no further.
                .on_action(|_: &text_input::Enter, _, _| {})
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_title(window, cx)))
                .child(widgets::input(&t.input).aria_label(lang.t("cmd.tree_rename")))
                .into_any_element();
        }
        let place = self.whereabouts(cx);
        let name = if place.name.is_empty() { lang.t("tree.pane_empty") } else { place.name };
        // The name is set larger than the words that the ruler measures.
        let name_width = ruler.word(&name) * 17.0 / 15.0 + 8.0;
        let widths: Vec<f32> = place.ups.iter().map(|(_, title)| ruler.word(title) + 8.0).collect();
        let left_out = widths.len() - fit::chapters_shown(width, &widths, name_width);
        let mut names = Vec::new();
        for (i, (up, title)) in place.ups.into_iter().enumerate().skip(left_out) {
            let whole = title.clone();
            names.push(
                div()
                    .id(("pane-ancestor", i))
                    .debug_selector(move || format!("pane-ancestor-{i}"))
                    .role(Role::Button)
                    .aria_label(title.clone())
                    .cursor_pointer()
                    .min_w_0()
                    .max_w(relative(CHAPTER))
                    .h(px(NAME))
                    .px_1()
                    .flex()
                    .items_center()
                    .rounded(px(3.0))
                    .text_color(c.muted)
                    .hover(|d| d.bg(c.hover).text_color(c.fg))
                    .tooltip(move |window, cx| widgets::tooltip(whole.clone(), cx).build(window, cx))
                    .child(div().min_w_0().truncate().child(title))
                    .on_click(cx.listener(move |this, _, window, cx| match &up {
                        Up::Item(id) => this.click_crumb(id, window, cx),
                        Up::Collections => cx.emit(PaneEvent::ShowCollections),
                    }))
                    .into_any_element(),
            );
            names.push(div().flex_none().px(px(2.0)).text_color(c.faint).child("・").into_any_element());
        }
        let here = div()
            .id("pane-title")
            .debug_selector(|| "pane-title".into())
            .role(Role::Button)
            .aria_label(name.clone())
            .aria_description(lang.t("pane.go_to"))
            .cursor_pointer()
            .w_full()
            .h(px(NAME))
            .px_1()
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(3.0))
            .hover(|d| d.bg(c.hover))
            .child(div().flex_1().min_w_0().truncate().ui_title().face(Typeface::Serif, cx).child(name))
            .child(Icon::from(AssetIcon::ChevronDown).small().text_color(c.muted))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(QuickOpen), cx))
            // A pane that is alone has no header to be taken by. A press that
            // is let through would move the window.
            .when(!self.detached, |d| {
                d.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_drag(DraggedPane(cx.entity_id()), |d, _, _, cx| cx.new(|_| *d))
            });
        let field = div()
            .id("pane-path")
            .debug_selector(|| "pane-path".into())
            .w(px(width))
            .min_w_0()
            .h(scale::CONTROL)
            .pl_2()
            .pr(px(5.0))
            .flex()
            .items_center()
            .rounded(px(3.0))
            .bg(c.track)
            .ui_body()
            .children(names)
            .child(
                widgets::tip("pane-title", here, lang.t("pane.go_to"))
                    .with_keys("ruqoku::QuickOpen", cx)
                    .flex_1()
                    // The larger part of a narrow field is the document's.
                    .min_w(px(name_width.min(width * 0.45) + fit::CHEVRON)),
            );
        let Some(item) = place.item else { return field.into_any_element() };
        let pane = cx.entity().downgrade();
        field
            .context_menu(move |menu, window, cx| match &item_menu {
                Some(fill) => fill(&item, menu, window, cx),
                None => match pane.upgrade() {
                    Some(pane) => own_menu(&pane, &item, menu, cx),
                    None => menu,
                },
            })
            .into_any_element()
    }
}

/// The menu on the name in a pane's own window, which has no tree: what can be
/// done with the item from there.
fn own_menu(pane: &Entity<Pane>, item: &ItemId, menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let weak = pane.downgrade();
    let lang = cx.lang();
    let project = pane.read(cx).project.clone();
    let p = project.read(cx).project();
    let Some(it) = p.item(item) else { return menu };
    let emit = |ev: PaneEvent| act(&weak, move |_, _, cx| cx.emit(ev.clone()));
    let run = |command: TreeCommand| emit(PaneEvent::Run(command, item.clone()));
    let root = it.kind == ItemKind::Root;
    let mut menu = menu;
    if !p.is_fixed_root(item) {
        menu = menu.item(
            widgets::menu_item(lang.t("cmd.tree_rename"), "ruqoku::TreeRename", cx)
                .on_click(act(&weak, |p, window, cx| p.edit_title(window, cx))),
        );
    }
    if let Some((ids, lock)) = lock_change(p, std::slice::from_ref(item)) {
        let label = lang.t(if lock { "tree.lock" } else { "tree.unlock" });
        menu = menu.item(widgets::menu_item(label, "ruqoku::ToggleLockDocument", cx).on_click(act(
            &weak,
            move |p, _, cx| p.set_item_lock(&ids, lock, cx),
        )));
    }
    menu = menu
        .separator()
        .item(
            PopupMenuItem::new(lang.t("cards.open_other_pane"))
                .on_click(emit(PaneEvent::OpenInOther(item.clone()))),
        )
        .item(
            widgets::menu_item(lang.t("cmd.reveal_in_tree"), "ruqoku::RevealInTree", cx)
                .on_click(emit(PaneEvent::Reveal(item.clone()))),
        );
    if p.is_document(item) {
        menu = menu.item(
            widgets::menu_item(lang.t("cmd.take_snapshot"), "ruqoku::TakeSnapshot", cx)
                .on_click(run(TreeCommand::Snapshot)),
        );
    }
    if !root {
        menu = menu.item(
            widgets::menu_item(lang.t("tree.duplicate"), "ruqoku::Duplicate", cx)
                .disabled(p.duplicate_plan(std::slice::from_ref(item)).is_err())
                .on_click(run(TreeCommand::Duplicate)),
        );
        menu = menu.separator().item(
            widgets::menu_item(lang.t("cmd.tree_trash"), "ruqoku::TreeTrash", cx)
                .on_click(emit(PaneEvent::Trash(item.clone()))),
        );
    }
    menu
}

impl Pane {
    pub(super) fn set_item_lock(&mut self, items: &[ItemId], locked: bool, cx: &mut Context<Self>) {
        let done = self.project.update(cx, |p, cx| p.command(cx, |s| s.set_meta(items, MetaChange::Locked(locked))));
        if let Err(e) = done {
            self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
        }
    }
}
