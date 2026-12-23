//! The book's spine: its title, the project's top-level folders as tabs, and
//! under a short line the two panels that aren't folders. It stands on the
//! side the text begins on, as a real binding does.

mod fit;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::input::{self as text_input, Escape, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    Action, Anchor, AnyElement, App, AppContext, Bounds, Context, DismissEvent, Div, DragMoveEvent, Entity,
    ExternalPaths, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Role, SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription,
    WeakEntity, Window, anchored, canvas, deferred, div, linear_color_stop, linear_gradient, point, prelude::*, px,
};

use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{DropAt, Item, ItemId, MetaChange, Nudge, Project, WritingMode, display_title, stamps};
use ruqoku_core::recent::RecentList;
use ruqoku_core::settings::InterfaceFont;
use ruqoku_editor::keymap::context::TREE;
use ruqoku_editor::{EditorConfig, PageBox, Tategaki, Translate, tategaki};

use super::{Workspace, WorkspaceEvent};
use crate::actions::*;
use crate::popup::{ContextMenuExt, PopupMenu, PopupMenuItem};
use crate::scale::TypeScale;
use crate::search::SidebarTab;
use crate::settings_page::update_settings;
use crate::theme::Chrome;
use crate::tree::icon_picker::{IconPicker, Picked};
use crate::tree::{DraggedItems, OnSpine, TreeView, context_menu};
use crate::widgets::{self, IconButton, ItemIcon};

/// From the inner edge of the line over the page's columns to their text.
const PAGE_PAD: f32 = 9.0;
/// How wide the spine is. The end of the band under it is as wide.
pub(crate) const SPINE: f32 = 62.0;
const TAB: f32 = 40.0;
const TITLE: f32 = 58.0;
const ICON: f32 = 20.0;
const RECENT: usize = 6;

pub(super) struct Spine {
    /// Where it was last drawn, and how much of the window's height it leaves
    /// to the bars over and under it.
    at: Rc<Cell<Bounds<Pixels>>>,
    rest: Rc<Cell<f32>>,
    fitted: Option<(fit::Wanted, InterfaceFont, Rc<fit::Fit>)>,
    tabs: HashMap<ItemId, FocusHandle>,
    /// The folder held by the pointer, and the gap it would go to with the
    /// place of the mark that shows it.
    lifted: Option<ItemId>,
    gap: Option<(usize, f32)>,
    renaming: Option<Renaming>,
    menu: Option<OpenMenu>,
    /// The press that closed a menu landed on the tab it hangs from, so the
    /// click that follows doesn't open it again.
    closing: Option<Opener>,
    icons: Option<(Entity<IconPicker>, Subscription)>,
}

impl Default for Spine {
    fn default() -> Self {
        Spine {
            at: Rc::default(),
            // Until it has been drawn once: the toolbar and the band.
            rest: Rc::new(Cell::new(widgets::TOOLBAR + 116.0)),
            fitted: None,
            tabs: HashMap::new(),
            lifted: None,
            gap: None,
            renaming: None,
            menu: None,
            closing: None,
            icons: None,
        }
    }
}

struct Renaming {
    id: ItemId,
    input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

/// What a menu on the spine hangs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opener {
    Title,
    Rest,
    Folder,
}

struct OpenMenu {
    from: Opener,
    menu: Entity<PopupMenu>,
    at: Point<Pixels>,
    anchor: Anchor,
    /// Where the keys went before it opened.
    back: Option<FocusHandle>,
    _sub: Subscription,
}

/// A top-level folder as its tab shows it.
#[derive(Clone)]
struct Folder {
    id: ItemId,
    name: String,
    icon: ItemIcon,
    /// Its name and its tab always stay.
    fixed: bool,
}

/// The top-level folders in their order. The trash is none of them: it stands
/// at the foot. A folder nobody gave an icon is stamped with a character of
/// its name, since a column of the same folder icon would tell nothing.
fn folders(p: &Project, lang: Lang) -> Vec<Folder> {
    let m = p.manifest();
    let roots: Vec<ItemId> = p.roots().into_iter().filter(|r| *r != m.trash).collect();
    let items: Vec<&Item> = roots.iter().filter_map(|r| p.item(r)).collect();
    let names: Vec<String> = items.iter().map(|it| display_title(it, lang)).collect();
    let chosen: Vec<Option<ItemIcon>> = items.iter().map(|it| widgets::chosen_icon(it)).collect();
    let taken = chosen.iter().filter_map(|icon| match icon {
        Some(ItemIcon::Stamp(c)) => Some(*c),
        _ => None,
    });
    let bare = names.iter().zip(&chosen).filter(|(_, icon)| icon.is_none()).map(|(name, _)| name.as_str());
    let mut stamps = stamps(bare, taken).into_iter();
    let icons: Vec<ItemIcon> =
        chosen.iter().map(|icon| icon.unwrap_or_else(|| ItemIcon::Stamp(stamps.next().unwrap_or('？')))).collect();
    items
        .into_iter()
        .zip(names)
        .zip(icons)
        .map(|((it, name), icon)| Folder { id: it.id.clone(), name, icon, fixed: p.is_fixed_root(&it.id) })
        .collect()
}

/// Tells the fit how long a text is in the interface's own faces.
struct Setter<'a>(&'a mut App);

impl fit::Measure for Setter<'_> {
    fn measure(&mut self, text: &str, hand: fit::Hand, length: Option<f32>) -> (usize, f32) {
        let (columns, longest) = set(text, hand).measure(length.map(px), self.0);
        (columns, longest.as_f32())
    }
}

fn set(text: &str, hand: fit::Hand) -> Tategaki {
    tategaki(text.to_owned()).face(hand.face).em(px(hand.em)).spacing(hand.spacing).pitch(px(hand.pitch))
}

impl Spine {
    fn fit(&mut self, wanted: fit::Wanted, cx: &mut App) -> Rc<fit::Fit> {
        let font = cx.global::<EditorConfig>().settings().interface_font;
        if let Some((as_wanted, set_in, fit)) = &self.fitted
            && *as_wanted == wanted
            && *set_in == font
        {
            return fit.clone();
        }
        let fit = Rc::new(fit::fit(&wanted, &mut Setter(cx)));
        self.fitted = Some((wanted, font, fit.clone()));
        fit
    }
}

impl Workspace {
    /// The side the book is bound on: the one the text begins on. It follows
    /// the panes that show text, once they agree, and the project's own
    /// direction before any has.
    pub(super) fn binding(&mut self, cx: &App) -> WritingMode {
        let mut modes = self.panes().into_iter().filter_map(|p| p.read(cx).mode(cx));
        if let Some(first) = modes.next()
            && modes.all(|m| m == first)
        {
            self.state.binding = Some(first);
        }
        self.state.binding.unwrap_or(self.project.read(cx).project().manifest().default_mode)
    }

    /// A click on a tab: its panel opens, or closes when it is the one open.
    fn turn_to(&mut self, tab: SidebarTab, root: Option<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        let same = root.as_ref().is_none_or(|r| self.tree.read(cx).root() == r);
        if self.state.tree_visible && self.sidebar == tab && same {
            return self.toggle_tree(&ToggleTree, window, cx);
        }
        match root {
            Some(root) => self.show_folder(&root, window, cx),
            None => self.show_sidebar(tab, window, cx),
        }
    }

    /// Opens the panel on a top-level folder.
    fn show_folder(&mut self, root: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.tree.update(cx, |t, cx| t.set_root(root, cx));
        self.show_sidebar(SidebarTab::Tree, window, cx);
    }

    /// Moves a folder among the others and stays on its tab.
    fn nudge_folder(&mut self, id: &ItemId, nudge: Nudge, cx: &mut Context<Self>) {
        self.tree.update(cx, |t, cx| t.nudge_item(id, nudge, cx));
        cx.notify();
    }

    /// Moves the keys from one folder's tab to the next, past those that have
    /// none for now.
    fn step_tab(&mut self, from: &ItemId, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, _, fit)) = &self.spine.fitted else { return };
        let shown = folders(self.project.read(cx).project(), cx.lang()).into_iter().zip(&fit.folders);
        let shown: Vec<ItemId> = shown.filter(|(_, height)| height.is_some()).map(|(f, _)| f.id).collect();
        let Some(at) = shown.iter().position(|id| id == from) else { return };
        let to = if down { shown.get(at + 1) } else { at.checked_sub(1).and_then(|i| shown.get(i)) };
        if let Some(tab) = to.and_then(|id| self.spine.tabs.get(id)) {
            tab.focus(window, cx);
            cx.notify();
        }
    }

    /// What was dropped goes into the folder of the tab it is over, and a tab
    /// itself to the gap the mark shows.
    fn drop_on_spine(&mut self, tab: Option<&ItemId>, items: &[ItemId], window: &mut Window, cx: &mut Context<Self>) {
        let gap = self.spine.gap.take();
        if let Some(id) = self.spine.lifted.take() {
            if let Some((gap, _)) = gap {
                self.tree.update(cx, |t, cx| t.move_root(&id, gap, cx));
                if let Some(tab) = self.spine.tabs.get(&id) {
                    tab.focus(window, cx);
                }
            }
        } else if let Some(tab) = tab {
            let trash = *tab == self.project.read(cx).project().manifest().trash;
            self.tree.update(cx, |t, cx| match trash {
                true => t.trash(items, cx),
                false => t.drop_on(tab, DropAt::Into, items, cx),
            });
        }
        cx.notify();
    }

    /// Items or files held over a folder's tab open its panel, to drop them
    /// at a place in it.
    fn hold_over(
        &mut self,
        id: &ItemId,
        at: Point<Pixels>,
        tab: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.state.tree_visible && self.sidebar == SidebarTab::Tree && self.tree.read(cx).root() == id;
        if tab.contains(&at) && self.spine.lifted.is_none() && !open {
            self.show_folder(id, window, cx);
        }
    }

    fn rename_folder(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.end_rename(true, false, window, cx);
        let p = self.project.read(cx).project();
        if p.is_fixed_root(id) {
            return;
        }
        let Some(title) = p.item(id).map(|it| it.title.clone()) else { return };
        let placeholder = cx.t("item.untitled");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(title));
        let subs = vec![cx.subscribe_in(&input, window, |ws: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => ws.end_rename(true, true, window, cx),
            InputEvent::Blur => ws.finish_folder_rename(window, cx),
            _ => {}
        })];
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.spine.renaming = Some(Renaming { id: id.clone(), input, _subs: subs });
        cx.notify();
    }

    fn end_rename(&mut self, keep: bool, by_key: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.spine.renaming.take() else { return };
        let name = r.input.read(cx).value().trim().to_string();
        if keep && !name.is_empty() {
            self.tree.update(cx, |t, cx| t.rename(&r.id, &name, cx));
        }
        if by_key && let Some(tab) = self.spine.tabs.get(&r.id) {
            tab.focus(window, cx);
        }
        cx.notify();
    }

    /// Ends a rename under way as leaving its field does. The tab takes the
    /// keys if the field has them still, as when the window goes to the
    /// background: no shortcut would work from there.
    pub(super) fn finish_folder_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.spine.renaming else { return };
        let had_keys = r.input.read(cx).focus_handle(cx).is_focused(window);
        self.end_rename(true, had_keys, window, cx);
    }

    /// The icons and stamps `items` can take, at the pointer.
    pub(super) fn pick_icon(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        let (project, at, back) = (self.project.clone(), window.mouse_position(), window.focused(cx));
        let picker = cx.new(|cx| IconPicker::new(project, items.clone(), at, window, cx));
        let sub = cx.subscribe_in(&picker, window, move |ws: &mut Self, picker, ev: &Picked, window, cx| {
            // A press outside may have moved the keys already.
            if picker.focus_handle(cx).contains_focused(window, cx)
                && let Some(back) = &back
            {
                back.focus(window, cx);
            }
            ws.spine.icons = None;
            if let Picked::Icon(icon) = ev {
                ws.tree.update(cx, |t, cx| t.set_meta(&items, MetaChange::Icon(icon.clone()), cx));
            }
            cx.notify();
        });
        self.spine.icons = Some((picker, sub));
        cx.notify();
    }

    fn open_project_menu(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let spine = self.spine.at.get();
        let p = self.project.read(cx).project();
        let (title, here) = (p.manifest().title.clone(), p.root().to_path_buf());
        let focus = self.focus.clone();
        let (at, anchor) = beside(spine, spine.top() + px(8.0), right);
        open_menu(&cx.weak_entity(), Opener::Title, at, anchor, window, cx, move |menu, window, cx| {
            let lang = cx.lang();
            let back = window.focused(cx).unwrap_or(focus);
            let run = |action: Box<dyn Action>| {
                let back = back.clone();
                move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                    back.focus(window, cx);
                    window.dispatch_action(action.boxed_clone(), cx);
                }
            };
            let item = |icon: AssetIcon, key: &str, action: Box<dyn Action>, cx: &App| {
                widgets::menu_item(lang.t(key), action.name(), cx).icon(icon).on_click(run(action))
            };
            let mut menu = menu
                .max_w(px(360.0))
                .label(title)
                .item(item(AssetIcon::Settings2, "cmd.open_project_settings", Box::new(OpenProjectSettings), cx))
                .item(item(AssetIcon::Target, "cmd.open_targets", Box::new(OpenTargets), cx))
                .item(item(AssetIcon::ChartNoAxesColumn, "cmd.open_statistics", Box::new(OpenStatistics), cx))
                .item(item(AssetIcon::CalendarDays, "cmd.open_writing_history", Box::new(OpenWritingHistory), cx))
                .item(item(AssetIcon::Share, "cmd.export", Box::new(Export), cx))
                .item(item(AssetIcon::Printer, "cmd.print_preview", Box::new(PrintPreview), cx))
                .separator();
            let recent = crate::menus::recent(cx).projects.into_iter();
            let mut recent = recent.filter(|p| p.path != here && RecentList::exists(p)).take(RECENT).peekable();
            if recent.peek().is_some() {
                menu = menu.label(lang.t("start.recent"));
                for p in recent {
                    let open = run(Box::new(OpenRecentProject { path: p.path }));
                    menu = menu.item(PopupMenuItem::new(p.title).icon(AssetIcon::Book).on_click(open));
                }
                menu = menu.separator();
            }
            menu.item(item(AssetIcon::Plus, "cmd.new_project", Box::new(NewProject), cx))
                .item(item(AssetIcon::FolderOpen, "cmd.open_project", Box::new(OpenProject), cx))
                .item(item(AssetIcon::House, "cmd.close_project", Box::new(CloseProject), cx))
        });
    }

    /// The folders the spine has no tab for. One of them opens like a tab,
    /// and has a tab as long as it is open.
    fn open_rest(&mut self, hidden: Vec<Folder>, y: f32, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let spine = self.spine.at.get();
        let (at, anchor) = beside(spine, spine.top() + px(y), right);
        let weak = cx.weak_entity();
        open_menu(&cx.weak_entity(), Opener::Rest, at, anchor, window, cx, move |menu, _, _| {
            hidden.into_iter().fold(menu, |menu, f| {
                let (over, id, name) = (weak.clone(), f.id.clone(), SharedString::from(f.name));
                let label = name.clone();
                let item = PopupMenuItem::element(move |_, _| {
                    let (over, id) = (over.clone(), id.clone());
                    div()
                        .flex_1()
                        .child(gpui_kit::Text::new("label".into(), label.clone()))
                        .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            let (ws, id) = (over.clone(), id.clone());
                            let menu = move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                                folder_menu(&ws, &id, menu, window, cx)
                            };
                            open_menu(&over, Opener::Folder, ev.position, Anchor::TopLeft, window, cx, menu);
                        })
                });
                let (ws, id) = (weak.clone(), f.id);
                menu.item(item.accessibility_label(name).icon(f.icon).on_click(widgets::act(
                    &ws,
                    move |ws, window, cx| ws.turn_to(SidebarTab::Tree, Some(id.clone()), window, cx),
                )))
            })
        });
    }

    pub(super) fn render_spine(
        &mut self,
        right: bool,
        c: &Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        if !cx.has_active_drag() {
            self.spine.lifted = None;
            self.spine.gap = None;
        }
        let p = self.project.read(cx).project();
        let (title, trash) = (p.manifest().title.clone(), p.manifest().trash.clone());
        let trash_icon = p.item(&trash).map(|it| widgets::item_icon(p, it, false));
        let writing = self.active_pane().read(cx).item().and_then(|id| p.root_of(id));
        let mut folders = folders(p, lang);
        if let Some(r) = &self.spine.renaming
            && let Some(f) = folders.iter_mut().find(|f| f.id == r.id)
        {
            // Its tab grows with the name as it is typed.
            let typed = r.input.read(cx).value();
            if !typed.trim().is_empty() {
                f.name = typed.trim().to_string();
            }
        }
        let open = self.state.tree_visible.then_some(self.sidebar);
        let listed = (open == Some(SidebarTab::Tree)).then(|| self.tree.read(cx).root().clone());
        self.spine.tabs.retain(|id, _| folders.iter().any(|f| f.id == *id));
        for f in &folders {
            let tab = || cx.focus_handle().tab_index(0).tab_stop(true);
            self.spine.tabs.entry(f.id.clone()).or_insert_with(tab);
        }

        let icons = cx.global::<EditorConfig>().settings().spine_icons;
        let height = window.viewport_size().height.as_f32();
        let names = ["collection.title", "search.title"].map(|key| lang.t(key));
        let stays = |f: &Folder| {
            let id = Some(&f.id);
            f.fixed
                || listed.as_ref() == id
                || writing.as_ref() == id
                || self.spine.lifted.as_ref() == id
                || self.spine.renaming.as_ref().is_some_and(|r| r.id == f.id)
                || self.spine.tabs.get(&f.id).is_some_and(|tab| tab.is_focused(window))
        };
        let wanted = fit::Wanted {
            height: (height - self.spine.rest.get()).max(0.0),
            low: height <= fit::LOW,
            icons,
            title: title.clone(),
            folders: folders.iter().map(|f| fit::Folder { name: f.name.clone(), stays: stays(f) }).collect(),
            others: names.clone(),
            more: lang.t("spine.more"),
        };
        let fit = self.spine.fit(wanted, cx);
        let s = fit.spacing;

        let menu_from = |opener| self.spine.menu.as_ref().is_some_and(|m| m.from == opener);
        let title = self.spine_title(&title, &fit, right, menu_from(Opener::Title), c, cx);
        let rest_open = menu_from(Opener::Rest);
        let (mut tabs, mut hidden) = (Vec::with_capacity(folders.len()), Vec::new());
        for (f, height) in folders.into_iter().zip(&fit.folders) {
            let Some(height) = *height else {
                hidden.push(f);
                continue;
            };
            let on = listed.as_ref() == Some(&f.id);
            let look = Look { on, here: !on && writing.as_ref() == Some(&f.id), height };
            tabs.push(self.folder_tab(f, look, icons, &s, right, c, cx));
        }
        let rest = fit.more.map(|height| {
            let count = i18n::format_int(hidden.len());
            let label = lang.t_args("spine.more_n", &[("n", &count)]);
            let look = Look { on: false, here: false, height };
            let y = fit.more_top();
            let name = lang.t("spine.more");
            let tab = tab("spine-more".into(), &label, look, c);
            let tab = if icons {
                tab.justify_center().child(Icon::from(AssetIcon::Ellipsis).with_size(px(ICON)))
            } else {
                tab.pt(px(s.tab.0)).child(set(&name, s.hand).columns(1)).child(
                    div()
                        .mt(px(fit::COUNT_GAP))
                        .h(px(fit::COUNT))
                        .flex()
                        .items_center()
                        .ui_body()
                        .child(count),
                )
            };
            tab.tab_index(0)
                .when(rest_open, |d| d.bg(c.selected).text_color(c.selected_ink))
                .tooltip(move |w, cx| widgets::tooltip(label.clone(), cx).build(w, cx))
                .on_mouse_down(MouseButton::Left, cx.listener(|ws, _: &MouseDownEvent, window, _| {
                    window.prevent_default();
                    ws.spine.closing = ws.spine.menu.as_ref().map(|m| m.from);
                }))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    if ws.spine.closing.take() != Some(Opener::Rest) {
                        ws.open_rest(hidden.clone(), y, right, window, cx);
                    }
                }))
        });
        let others = [
            (SidebarTab::Collections, "spine-collections", AssetIcon::Layers),
            (SidebarTab::Search, "spine-search", AssetIcon::Search),
        ];
        let others = others.into_iter().zip(&names).zip(fit.others).map(|(((which, id, icon), name), height)| {
            let look = Look { on: open == Some(which), here: false, height };
            tab(id.into(), name, look, c)
                .map(|d| face(d, name, fit.drawn.then_some(icon), height, &s))
                .tab_index(0)
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |ws, _, window, cx| ws.turn_to(which, None, window, cx)))
                .when(which == SidebarTab::Collections, |d| {
                    d.on_drag_move(cx.listener(|ws, ev: &DragMoveEvent<DraggedItems>, window, cx| {
                        let closed = !ws.state.tree_visible || ws.sidebar != SidebarTab::Collections;
                        if ev.bounds.contains(&ev.event.position) && ws.spine.lifted.is_none() && closed {
                            ws.show_sidebar(SidebarTab::Collections, window, cx);
                        }
                    }))
                })
        });
        let others: Vec<_> = others.collect();
        let lifted = self.spine.lifted.is_some();
        let (into_trash, turned) = (trash.clone(), trash.clone());
        let held = c.landing();
        let foot = div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.0))
            .child(
                div()
                    .id("spine-trash-drop")
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .when(!lifted, |d| d.drag_over::<DraggedItems>(move |s, _, _, _| s.bg(held)))
                    .on_drop(cx.listener(move |ws, d: &DraggedItems, window, cx| {
                        ws.drop_on_spine(Some(&into_trash), &d.items, window, cx)
                    }))
                    .child(
                        widgets::pressed(widgets::bar_icon("spine-trash"), listed.as_ref() == Some(&trash), cx)
                            .debug_selector(|| "spine-trash".into())
                            .on_click(cx.listener(move |ws, _, window, cx| {
                                ws.turn_to(SidebarTab::Tree, Some(turned.clone()), window, cx)
                            }))
                            .icon_tip(
                                trash_icon.map_or_else(|| Icon::from(AssetIcon::Trash), Icon::from),
                                lang.t("root.trash"),
                            ),
                    ),
            )
            .child(
                widgets::bar_icon("spine-settings")
                    .debug_selector(|| "spine-settings".into())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::OpenSettings)))
                    .icon_key_tip(IconName::Settings, lang.t("settings.title"), "ruqoku::OpenSettings", cx),
            );
        let menu = self.spine.menu.as_ref().map(|m| {
            let menu = anchored().position(m.at).anchor(m.anchor).snap_to_window_with_margin(px(8.0));
            div().absolute().child(deferred(menu.child(m.menu.clone())).with_priority(POPUP_PRIORITY))
        });
        let picker = self.spine.icons.as_ref().map(|(picker, _)| div().absolute().child(picker.clone()));
        let gap = self.spine.gap.filter(|_| lifted).map(|(_, y)| {
            div()
                .debug_selector(|| "spine-gap".into())
                .absolute()
                .top(px(y))
                .left(px((SPINE - TAB) / 2.0))
                .w(px(TAB))
                .h(px(fit::MARK))
                .rounded(px(2.0))
                .bg(c.accent)
        });
        let standing = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(s.gap))
            .pt(px(s.top))
            .pb(px(s.bottom))
            .opacity(self.writing_fade())
            .child(title)
            .children(tabs)
            .children(rest)
            .child(div().flex_none().w(px(24.0)).h(px(fit::RULE)).my(px(s.rule)).bg(c.fg.opacity(0.22)))
            .children(others)
            .child(div().flex_1())
            .child(foot);
        div()
            .id("spine")
            .debug_selector(|| "spine".into())
            .role(Role::Navigation)
            .relative()
            .flex_none()
            .w(px(SPINE))
            .h_full()
            .overflow_hidden()
            .bg(c.spine)
            .on_drag_move(cx.listener(|ws, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                let inside = ws.spine.lifted.is_some() && ev.bounds.contains(&ev.event.position);
                let y = (ev.event.position.y - ev.bounds.top()).as_f32();
                let gap = ws.spine.fitted.as_ref().filter(|_| inside).map(|(_, _, fit)| fit.gap_at(y));
                if ws.spine.gap != gap {
                    ws.spine.gap = gap;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|ws, d: &DraggedItems, window, cx| ws.drop_on_spine(None, &d.items, window, cx)))
            .child(self.probe(cx))
            .child(fold(right, c))
            .child(standing)
            .children(gap)
            .children(menu)
            .children(picker)
            .context_menu(|menu, _, cx| as_icons(menu, cx))
            .into_any_element()
    }

    /// Notes how tall the spine came out, and has it fitted anew when that
    /// isn't what it was fitted for.
    fn probe(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (at, rest, view) = (self.spine.at.clone(), self.spine.rest.clone(), cx.entity_id());
        canvas(
            move |bounds, window, _| {
                at.set(bounds);
                let now = (window.viewport_size().height - bounds.size.height).as_f32();
                if (now - rest.replace(now)).abs() > 0.5 {
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// A folder is being carried to another place on the spine.
    pub(super) fn carries_folder(&self) -> bool {
        self.spine.lifted.is_some()
    }

    /// How tall the headings of the side panels are.
    pub(super) fn panel_head(&self, cx: &App) -> f32 {
        let page = self.layout.panes().first().and_then(|s| s.pane.read(cx).editor()?.read(cx).page_box());
        page.map_or(widgets::PANEL_HEAD, |page| head_beside(&page))
    }

    /// Has the panels drawn again when the page has moved from under the line
    /// their headings were drawn on. It goes after the page.
    pub(super) fn head_probe(&self, head: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let workspace = cx.weak_entity();
        canvas(
            move |_, window, cx| {
                let Some(ws) = workspace.upgrade() else { return };
                if (ws.read(cx).panel_head(cx) - head).abs() > 0.1 {
                    window.on_next_frame(move |_, cx| cx.notify(ws.entity_id()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }

    fn spine_title(
        &self,
        title: &str,
        fit: &fit::Fit,
        right: bool,
        open: bool,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &fit.spacing;
        let column = |part: &fit::Set, ink: Hsla| {
            set(&part.text, part.hand).columns(part.columns).h(px(part.height)).flex_none().ink(ink)
        };
        let sub = fit.title.sub.as_ref().map(|sub| div().mt(px(fit::SUB_DROP)).child(column(sub, c.muted)));
        let name = SharedString::from(title.to_owned());
        let tip = name.clone();
        let whole = fit.title.whole;
        div()
            .id("spine-title")
            .debug_selector(|| "spine-title".into())
            .role(Role::Button)
            .aria_label(name)
            .aria_description(cx.t("spine.project_menu"))
            .aria_expanded(open)
            .tab_index(0)
            .flex_none()
            .w(px(TITLE))
            .h(px(fit.title_height()))
            .mb(px(s.after))
            .pt(px(s.title.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(fit::ARROW_GAP))
            .rounded(px(3.0))
            .cursor_pointer()
            .when(open, |d| d.bg(c.hover))
            .hover(|d| d.bg(c.hover))
            .focus_visible(|d| d.bg(c.hover).border_1().border_color(c.accent))
            .when(!whole, |d| d.tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx)))
            .child(
                div()
                    .flex()
                    .flex_row_reverse()
                    .justify_center()
                    .items_start()
                    .child(column(&fit.title.main, c.fg))
                    .children(sub),
            )
            .child(Icon::from(IconName::ChevronDown).with_size(px(fit::ARROW)).text_color(c.faint))
            .on_mouse_down(MouseButton::Left, cx.listener(|ws, _: &MouseDownEvent, window, _| {
                window.prevent_default();
                ws.spine.closing = ws.spine.menu.as_ref().map(|m| m.from);
            }))
            .on_click(cx.listener(move |ws, _, window, cx| {
                if ws.spine.closing.take() != Some(Opener::Title) {
                    ws.open_project_menu(right, window, cx);
                }
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn folder_tab(
        &self,
        folder: Folder,
        look: Look,
        icons: bool,
        s: &fit::Spacing,
        right: bool,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Folder { id, name, icon, .. } = folder;
        let lifted = self.spine.lifted.as_ref();
        let renaming = self.spine.renaming.as_ref().filter(|r| r.id == id);
        let selector = SharedString::from(format!("spine-{id}"));
        let dragged = DraggedItems::new(vec![id.clone()], name.clone());
        let weak = cx.weak_entity();
        let held = c.landing();
        let act = |f: fn(&mut Workspace, &ItemId, &mut Window, &mut Context<Workspace>)| {
            let id = id.clone();
            move |ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| f(ws, &id, window, cx)
        };
        let up = act(|ws, id, _, cx| ws.nudge_folder(id, Nudge::Up, cx));
        let down = act(|ws, id, _, cx| ws.nudge_folder(id, Nudge::Down, cx));
        let before = act(|ws, id, window, cx| ws.step_tab(id, false, window, cx));
        let next = act(|ws, id, window, cx| ws.step_tab(id, true, window, cx));
        let rename = act(|ws, id, window, cx| ws.rename_folder(id, window, cx));
        let turn = act(|ws, id, window, cx| ws.turn_to(SidebarTab::Tree, Some(id.clone()), window, cx));
        let by_key = turn.clone();
        let (over, files_over, into, files_into, lift, menu_of) =
            (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
        let (lifter, menu_ws) = (weak.clone(), weak);
        let field = renaming.map(|r| {
            let field = div()
                .id("spine-rename")
                .debug_selector(|| "spine-rename".into())
                .occlude()
                .w(px(220.0))
                .p(px(4.0))
                .on_action(cx.listener(|ws, _: &Escape, window, cx| ws.end_rename(false, true, window, cx)))
                .on_action(|_: &text_input::Enter, _, _| {})
                .child(widgets::input(&r.input).aria_label(cx.t("cmd.tree_rename")));
            let field = widgets::lifted(field, c);
            let corner = if right { Anchor::TopRight } else { Anchor::TopLeft };
            div()
                .absolute()
                .top_0()
                .map(|d| if right { d.left(px(-8.0)) } else { d.right(px(-8.0)) })
                .child(
                    deferred(anchored().anchor(corner).snap_to_window_with_margin(px(8.0)).child(field))
                        .with_priority(POPUP_PRIORITY),
                )
        });
        tab(selector, &name, look, c)
            .map(|d| face(d, &name, icons.then_some(icon), look.height, s))
            .when(look.here, |d| d.child(mark(s.here, 14.0, 2.0, c)))
            .when(renaming.is_some(), |d| {
                let edge = div().absolute().inset_0().rounded(px(3.0)).border_2().border_color(c.accent);
                d.bg(c.bg).text_color(c.fg).child(edge)
            })
            .children(field)
            .when(lifted == Some(&id), |d| d.opacity(0.35))
            .when_some(self.spine.tabs.get(&id), |d, focus| d.track_focus(focus))
            .key_context(TREE)
            .on_action(cx.listener(move |ws, _: &TreeMoveUp, window, cx| up(ws, window, cx)))
            .on_action(cx.listener(move |ws, _: &TreeMoveDown, window, cx| down(ws, window, cx)))
            .on_action(cx.listener(move |ws, _: &TreeUp, window, cx| before(ws, window, cx)))
            .on_action(cx.listener(move |ws, _: &TreeDown, window, cx| next(ws, window, cx)))
            .on_action(cx.listener(move |ws, _: &TreeRename, window, cx| rename(ws, window, cx)))
            .on_action(cx.listener(move |ws, _: &TreeOpen, window, cx| by_key(ws, window, cx)))
            .on_action(cx.listener(|ws, _: &TreeUndo, _, cx| {
                ws.tree.update(cx, |t, cx| t.step_back(false, cx));
                cx.notify();
            }))
            .on_action(cx.listener(|ws, _: &TreeRedo, _, cx| {
                ws.tree.update(cx, |t, cx| t.step_back(true, cx));
                cx.notify();
            }))
            // The keys stay where the writer works: a press only opens the
            // panel, or takes hold of the tab.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(cx.listener(move |ws, _, window, cx| turn(ws, window, cx)))
            .on_drag(dragged, move |d: &DraggedItems, _, _, cx| {
                let _ = lifter.update(cx, |ws, cx| {
                    ws.spine.lifted = Some(lift.clone());
                    cx.notify();
                });
                cx.new(|_| d.clone())
            })
            .on_drag_move(cx.listener(move |ws, ev: &DragMoveEvent<DraggedItems>, window, cx| {
                ws.hold_over(&over, ev.event.position, ev.bounds, window, cx)
            }))
            .on_drag_move(cx.listener(move |ws, ev: &DragMoveEvent<ExternalPaths>, window, cx| {
                ws.hold_over(&files_over, ev.event.position, ev.bounds, window, cx)
            }))
            .when(lifted.is_none(), |d| {
                d.drag_over::<DraggedItems>(move |s, _, _, _| s.bg(held))
                    .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(held))
            })
            .on_drop(cx.listener(move |ws, d: &DraggedItems, window, cx| {
                ws.drop_on_spine(Some(&into), &d.items, window, cx)
            }))
            .on_drop(cx.listener(move |ws, d: &ExternalPaths, _, cx| {
                let paths = d.paths().to_vec();
                ws.tree.update(cx, |t, cx| t.import_files(&files_into, DropAt::Into, paths, cx))
            }))
            .context_menu(move |menu, window, cx| folder_menu(&menu_ws, &menu_of, menu, window, cx))
            .into_any_element()
    }
}

/// The place for a menu next to the spine, over the page.
fn beside(spine: Bounds<Pixels>, y: Pixels, right: bool) -> (Point<Pixels>, Anchor) {
    if right {
        (point(spine.left() - px(4.0), y), Anchor::TopRight)
    } else {
        (point(spine.right() + px(4.0), y), Anchor::TopLeft)
    }
}

/// Opens a menu that isn't a tab's own right-click menu, in place of the one
/// that is open. It is built once the workspace is done with the event, since
/// what fills it reads the workspace.
fn open_menu(
    ws: &WeakEntity<Workspace>,
    from: Opener,
    at: Point<Pixels>,
    anchor: Anchor,
    window: &mut Window,
    cx: &mut App,
    fill: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) {
    let ws = ws.clone();
    window.defer(cx, move |window, cx| {
        let Some(ws) = ws.upgrade() else { return };
        let replaced = ws.read(cx).spine.menu.as_ref().map(|m| m.back.clone());
        let back = replaced.unwrap_or_else(|| window.focused(cx));
        let context = back.clone();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            let menu = menu.commands();
            let menu = match context {
                Some(context) => menu.action_context(context),
                None => menu,
            };
            fill(menu, window, cx)
        });
        menu.focus_handle(cx).focus(window, cx);
        ws.update(cx, |ws, cx| {
            let _sub = cx.subscribe(&menu, |ws: &mut Workspace, menu, _: &DismissEvent, cx| {
                if ws.spine.menu.as_ref().is_some_and(|m| m.menu == menu) {
                    ws.spine.menu = None;
                    cx.notify();
                }
            });
            ws.spine.menu = Some(OpenMenu { from, menu, at, anchor, back, _sub });
            cx.notify();
        });
    });
}

/// All that the tree offers for a top-level folder, and how the spine shows
/// them.
fn folder_menu(
    ws: &WeakEntity<Workspace>,
    id: &ItemId,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(this) = ws.upgrade() else { return menu };
    let (tree, focus): (WeakEntity<TreeView>, _) = {
        let ws = this.read(cx);
        (ws.tree.downgrade(), ws.focus.clone())
    };
    let on_workspace = |f: fn(&mut Workspace, &ItemId, &mut Window, &mut Context<Workspace>)| {
        let (ws, id) = (ws.clone(), id.clone());
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = ws.update(cx, |ws, cx| f(ws, &id, window, cx));
        })
    };
    let on_spine = OnSpine {
        open: on_workspace(|ws, id, window, cx| ws.show_folder(id, window, cx)),
        rename: on_workspace(|ws, id, window, cx| ws.rename_folder(id, window, cx)),
        focus,
    };
    as_icons(context_menu(&tree, id, Some(&on_spine), menu, window, cx).separator(), cx)
}

fn as_icons(menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let on = cx.global::<EditorConfig>().settings().spine_icons;
    menu.item(
        PopupMenuItem::new(cx.t("spine.icons"))
            .checked(on)
            .on_click(move |_, _, cx| update_settings(cx, |s| s.spine_icons = !on)),
    )
}

/// The shade where the paper goes over the edge of the spine. Electronic paper
/// has a line instead.
pub(super) fn fold(right: bool, c: &Chrome) -> Div {
    let strip = |d: Div, wide: f32| {
        let d = d.top_0().bottom_0().w(px(wide));
        if right { d.left_0() } else { d.right_0() }
    };
    if c.eink {
        return ink_edge(c, strip);
    }
    let shade: Hsla = gpui_kit::black().opacity(if c.dark { 0.3 } else { 0.11 });
    let angle = if right { 90.0 } else { 270.0 };
    strip(div().absolute(), 8.0).bg(linear_gradient(
        angle,
        linear_color_stop(shade, 0.0),
        linear_color_stop(shade.opacity(0.0), 1.0),
    ))
}

/// The edge that electronic paper has for a shade: a line in ink, a pixel and
/// a half wide. Only whole pixels are drawn, so the half is a paler one.
/// `lay` puts a line of a width at the edge.
pub(super) fn ink_edge(c: &Chrome, lay: impl Fn(Div, f32) -> Div) -> Div {
    let line = |wide: f32, ink: Hsla| lay(div().absolute(), wide).bg(ink);
    div().absolute().inset_0().child(line(2.0, c.edge.opacity(0.5))).child(line(1.0, c.edge))
}

/// `on` is the tab of the panel that is open; `here` marks the folder being
/// written in when that is another one.
#[derive(Clone, Copy)]
struct Look {
    on: bool,
    here: bool,
    height: f32,
}

fn tab(id: SharedString, name: &str, look: Look, c: &Chrome) -> Stateful<Div> {
    let ink = if look.on || look.here { c.fg } else { c.muted };
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(name.to_owned())
        .aria_selected(look.on)
        .relative()
        .flex_none()
        .w(px(TAB))
        .h(px(look.height))
        .flex()
        .flex_col()
        .items_center()
        .rounded(px(3.0))
        .cursor_pointer()
        .text_color(ink)
        .when(look.on, |d| d.bg(c.bg).child(mark(0.0, TAB, 3.0, c)))
        .when(!look.on, |d| d.hover(|d| d.bg(c.hover).text_color(c.fg)))
        .focus_visible(|d| d.bg(c.selected).text_color(c.selected_ink))
}

/// What a tab shows: its name from top to bottom, or its icon, which names it
/// under the pointer.
fn face(
    tab: Stateful<Div>,
    name: &str,
    icon: Option<impl Into<Icon>>,
    height: f32,
    s: &fit::Spacing,
) -> Stateful<Div> {
    let tip = SharedString::from(name.to_owned());
    let named = |d: Stateful<Div>| d.tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx));
    match icon {
        Some(icon) => named(tab.justify_center().child(icon.into().with_size(px(ICON)))),
        None => {
            let room = height - s.tab.0 - s.tab.1;
            tab.pt(px(s.tab.0)).child(set(name, s.hand).columns(1).h(px(room)))
        }
    }
}

fn mark(top: f32, width: f32, height: f32, c: &Chrome) -> Div {
    div().absolute().top(px(top)).left(px((TAB - width) / 2.0)).w(px(width)).h(px(height)).bg(c.accent)
}

/// The height of a side panel's heading beside `page`. Its line runs on from
/// the one over the page's columns where that is close enough, so that the
/// page and the panels share one. Elsewhere it has a height of its own.
fn head_beside(page: &PageBox) -> f32 {
    let line = page.text.top().as_f32() - PAGE_PAD - widgets::TOOLBAR;
    if page.mode == WritingMode::Vertical && (44.0..78.0).contains(&line) { line } else { widgets::PANEL_HEAD }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::*;

    #[test]
    fn a_panels_line_runs_on_from_the_pages_where_the_two_are_near() {
        let page = |mode, top: f32| PageBox {
            mode,
            text: Bounds { origin: point(px(40.0), px(top)), size: size(px(900.0), px(600.0)) },
            pitch: 44.0,
            first_line: 900.0,
            caret: None,
        };
        let head = |mode, top| head_beside(&page(mode, top));
        assert_eq!(head(WritingMode::Vertical, 46.0 + 9.0 + 51.5), 51.5);
        // Under the notes the line is far down, and with no margin at the top.
        assert_eq!(head(WritingMode::Vertical, 220.0), widgets::PANEL_HEAD);
        assert_eq!(head(WritingMode::Vertical, 82.0), widgets::PANEL_HEAD);
        assert_eq!(head(WritingMode::Horizontal, 46.0 + 9.0 + 51.5), widgets::PANEL_HEAD);
    }
}
