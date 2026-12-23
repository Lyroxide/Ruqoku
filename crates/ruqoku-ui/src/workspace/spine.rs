//! The book's spine: its title, the project's top-level folders as tabs, and
//! under a short line the two panels that aren't folders. It stands on the
//! side the text begins on, as a real binding does.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Context, Div, DragMoveEvent, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, linear_color_stop, linear_gradient,
    prelude::*, px,
};

use ruqoku_core::project::{ItemId, WritingMode, display_title};
use ruqoku_editor::{Translate, Typeface, tategaki};

use super::{Workspace, WorkspaceEvent};
use crate::scale;
use crate::search::SidebarTab;
use crate::theme::Chrome;
use crate::tree::DraggedItems;
use crate::widgets::{self, IconButton};

/// How wide the spine is. The end of the band under it is as wide.
pub(super) const SPINE: f32 = 62.0;
const TAB: f32 = 40.0;
const TAB_LONGEST: f32 = 176.0;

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
            return self.toggle_tree(&crate::actions::ToggleTree, window, cx);
        }
        if let Some(root) = root {
            self.tree.update(cx, |t, cx| t.set_root(&root, cx));
        }
        self.show_sidebar(tab, window, cx);
    }

    pub(super) fn render_spine(&mut self, right: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let trash = p.manifest().trash.clone();
        let title = p.manifest().title.clone();
        let roots: Vec<(ItemId, String)> = p
            .roots()
            .into_iter()
            .filter(|r| *r != trash)
            .filter_map(|r| p.item(&r).map(|it| (r.clone(), display_title(it, lang))))
            .collect();
        let writing = self.active_pane().read(cx).item().and_then(|id| p.root_of(id));
        let open = self.state.tree_visible.then_some(self.sidebar);
        let listed = (open == Some(SidebarTab::Tree)).then(|| self.tree.read(cx).root().clone());

        let title = div()
            .id("spine-title")
            .debug_selector(|| "spine-title".into())
            .flex_none()
            .w(px(58.0))
            .min_h(px(90.0))
            .flex()
            .flex_col()
            .items_center()
            .py_3()
            .mb_2()
            .child(tategaki(title).face(Typeface::SerifBold).em(px(23.0)).spacing(0.12).ink(c.fg).columns(1));
        let folders = roots.into_iter().map(|(id, name)| {
            let (on, here) = (listed.as_ref() == Some(&id), writing.as_ref() == Some(&id));
            let selector = format!("spine-{id}");
            let turned = id.clone();
            tab(SharedString::from(selector), name, on, here, c)
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.turn_to(SidebarTab::Tree, Some(turned.clone()), window, cx)
                }))
                .on_drag_move(cx.listener(move |ws, ev: &DragMoveEvent<DraggedItems>, window, cx| {
                    if ev.bounds.contains(&ev.event.position) && ws.tree.read(cx).root() != &id {
                        ws.tree.update(cx, |t, cx| t.set_root(&id, cx));
                        ws.show_sidebar(SidebarTab::Tree, window, cx);
                    }
                }))
        });
        let folders: Vec<_> = folders.collect();
        let others = [
            (SidebarTab::Collections, "spine-collections", "collection.title"),
            (SidebarTab::Search, "spine-search", "search.title"),
        ]
        .map(|(which, id, key)| {
            tab(id.into(), lang.t(key), open == Some(which), false, c)
                .on_click(cx.listener(move |ws, _, window, cx| ws.turn_to(which, None, window, cx)))
                .when(which == SidebarTab::Collections, |d| {
                    d.on_drag_move(cx.listener(|ws, ev: &DragMoveEvent<DraggedItems>, window, cx| {
                        if ev.bounds.contains(&ev.event.position) && ws.sidebar != SidebarTab::Collections {
                            ws.show_sidebar(SidebarTab::Collections, window, cx);
                        }
                    }))
                })
        });
        let foot = div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.0))
            .child(
                widgets::bar_icon("spine-trash")
                    .toggled(listed.as_ref() == Some(&trash))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.turn_to(SidebarTab::Tree, Some(trash.clone()), window, cx)
                    }))
                    .icon_tip(Icon::from(AssetIcon::Trash), lang.t("root.trash")),
            )
            .child(
                widgets::bar_icon("spine-settings")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::OpenSettings)))
                    .icon_key_tip(IconName::Settings, lang.t("settings.title"), "ruqoku::OpenSettings", cx),
            );
        div()
            .id("spine")
            .debug_selector(|| "spine".into())
            .role(Role::Navigation)
            .relative()
            .flex_none()
            .w(px(SPINE))
            .h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.0))
            .pt_3()
            .pb(px(10.0))
            .bg(c.spine)
            .child(fold(right, c))
            .child(title)
            .children(folders)
            .child(div().flex_none().w(px(24.0)).h(px(1.0)).my_2().bg(c.fg.opacity(0.22)))
            .children(others)
            .child(div().flex_1())
            .child(foot)
            .into_any_element()
    }
}

/// The shade where the paper goes over the edge of the spine. Electronic paper
/// has a line instead.
pub(super) fn fold(right: bool, c: &Chrome) -> Div {
    let strip = div().absolute().top_0().bottom_0();
    let strip = if right { strip.left_0() } else { strip.right_0() };
    if c.eink {
        return strip.w(px(1.0)).bg(c.edge);
    }
    let shade: gpui_kit::Hsla = gpui_kit::black().opacity(if c.dark { 0.3 } else { 0.11 });
    let angle = if right { 90.0 } else { 270.0 };
    strip.w(px(8.0)).bg(linear_gradient(
        angle,
        linear_color_stop(shade, 0.0),
        linear_color_stop(shade.opacity(0.0), 1.0),
    ))
}

/// One tab. `on` is the panel that is open; `here` marks the folder the caret
/// is in when that is another one.
fn tab(id: SharedString, name: String, on: bool, here: bool, c: &Chrome) -> Stateful<Div> {
    let ink = if on || here { c.fg } else { c.muted };
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(name.clone())
        .aria_selected(on)
        .relative()
        .flex_none()
        .w(px(TAB))
        .max_h(px(TAB_LONGEST))
        .pt(px(11.0))
        .pb(px(10.0))
        .flex()
        .flex_col()
        .items_center()
        .rounded(px(3.0))
        .cursor_pointer()
        .text_color(ink)
        .when(on, |d| d.bg(c.bg).child(mark(px(0.0), px(TAB), px(3.0), c)))
        .when(here && !on, |d| d.child(mark(px(3.0), px(14.0), px(2.0), c)))
        .when(!on, |d| d.hover(|d| d.bg(c.hover).text_color(c.fg)))
        .child(tategaki(name).em(scale::LIST).spacing(0.08).columns(1))
}

fn mark(top: Pixels, width: Pixels, height: Pixels, c: &Chrome) -> Div {
    div().absolute().top(top).left((px(TAB) - width) / 2.0).w(width).h(height).bg(c.accent)
}
