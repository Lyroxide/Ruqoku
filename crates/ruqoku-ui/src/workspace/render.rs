
use std::rc::Rc;

use gpui_kit::component::input as text_input;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{InteractiveElementExt, Selectable};
use gpui_kit::{
    AnyElement, App, AppContext, Axis, Context, DragMoveEvent, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use ruqoku_core::export::Profile;
use ruqoku_core::project::{ItemId, ItemKind, WritingMode};
use ruqoku_core::layout::{self, Node};
use ruqoku_core::keymap::Platform;
use ruqoku_core::workspace::{INSPECTOR_WIDTHS, ViewKind, WorkspaceState};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::{self, context::WORKSPACE};

use super::spine::SPINE;
use super::{ResizeInspector, ResizeSplit, ResizeTree, Slot, TREE_WIDTHS, Workspace, WorkspaceEvent};
use crate::actions::*;
use crate::finder::FinderKind;
use crate::motion;
use crate::notices::{self, Notices};
use crate::pane::{Around, ItemMenu};
use crate::popup::PopupMenu;
use crate::scale;
use crate::search::SidebarTab;
use crate::theme::{Chrome, chrome};
use crate::toolbar::fit::{Part, Ruler, Turn};
use crate::tree::{self, OnSpine};
use crate::widgets::{self, IconButton, Named, panel};

/// What two open panels leave of the page at the least.
const PAGE: f32 = 240.0;

/// The widths of the panel and the details side by side in a window `window`
/// wide. Both give way when what was chosen for them would leave no room to
/// write in.
fn panel_widths(window: f32, side: f32, details: f32) -> (f32, f32) {
    let least = TREE_WIDTHS.0 + INSPECTOR_WIDTHS.0;
    let (chosen, room) = (side + details, panels_room(window));
    if chosen <= room {
        return (side, details);
    }
    let kept = (room - least) / (chosen - least);
    let width = |chosen: f32, least: f32| (least + (chosen - least) * kept).floor();
    (width(side, TREE_WIDTHS.0), width(details, INSPECTOR_WIDTHS.0))
}

/// What the panel and the details have between them in a window `window` wide.
fn panels_room(window: f32) -> f32 {
    (window - SPINE - PAGE).floor().max(TREE_WIDTHS.0 + INSPECTOR_WIDTHS.0)
}

/// The width of a panel whose edge is pulled to make it `to` wide, and of the
/// other, which was drawn `other` wide when the edge was taken hold of. The
/// other gives way where the page would, so that the edge stays under the
/// pointer.
pub(super) fn pulled_widths(
    window: f32,
    to: f32,
    other: f32,
    limits: (f32, f32),
    others_limits: (f32, f32),
) -> (f32, f32) {
    let room = panels_room(window);
    let width = to.clamp(limits.0, limits.1.min(room - others_limits.0));
    (width, other.min(room - width))
}

impl Workspace {
    /// The bar along the top: the way back, where the active pane is and its
    /// tools. The button for the details stands at the end over its panel.
    fn render_toolbar(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = self.writing_fade();
        let details = self.details_part(window, cx);
        let (first, last) = if right { (vec![details], Vec::new()) } else { (Vec::new(), vec![details]) };
        let (item_menu, landing) = (Some(self.item_menu(cx)), self.landing);
        let around = Around { first, readout: Vec::new(), last, ink, item_menu, landing };
        let bar = self.active_pane().clone().update(cx, |p, cx| p.bar(around, window, cx));
        crate::toolbar::bar_in_ink(true, ink, bar, window, cx).into_any_element()
    }

    /// The button for the panel of details, its word going before anything
    /// of the pane's does.
    fn details_part(&self, window: &Window, cx: &mut Context<Self>) -> Part {
        let (c, open) = (chrome(cx), self.state.inspector_visible);
        let word = cx.t("inspector.details");
        let button = |alone: bool, cx: &mut Context<Self>| {
            let button = if alone { widgets::bar_icon("tb-inspector") } else { widgets::tool("tb-inspector") };
            button
                .debug_selector(|| "tb-inspector".into())
                .icon(gpui_kit::assets::IconName::ScrollText)
                .selected(open)
                .toggled(open)
                .when(open, |b| b.bg(c.selected).text_color(widgets::chosen_ink(&c)))
                .map(|b| if alone { b.accessibility_label(word.clone()) } else { b.named(word.clone()) })
                .on_click(cx.listener(|ws, _, window, cx| ws.toggle_inspector(&ToggleInspector, window, cx)))
                .key_tip(cx.t("inspector.toggle"), "ruqoku::ToggleInspector", cx)
        };
        let width = Ruler::new(window, cx).button(&word, true);
        Part::new(width, button(false, cx)).or(Turn::Word, scale::CONTROL.as_f32(), button(true, cx))
    }

    /// The menu on a name in the place field: the panel's own, though that
    /// may be closed or show another folder. The name is changed where it
    /// stands.
    fn item_menu(&self, cx: &Context<Self>) -> ItemMenu {
        let (ws, tree, focus) = (cx.weak_entity(), self.tree.downgrade(), self.focus.clone());
        Rc::new(move |id: &ItemId, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let on_workspace = |f: fn(&mut Workspace, &ItemId, &mut Window, &mut Context<Workspace>)| {
                let (ws, id) = (ws.clone(), id.clone());
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    let _ = ws.update(cx, |ws, cx| f(ws, &id, window, cx));
                })
            };
            let on_bar = OnSpine {
                open: on_workspace(|ws, id, window, cx| ws.reveal_in_tree(id, window, cx)),
                rename: on_workspace(|ws, _, window, cx| {
                    ws.active_pane().clone().update(cx, |p, cx| p.edit_title(window, cx));
                }),
                focus: focus.clone(),
            };
            tree::context_menu(&tree, id, Some(&on_bar), menu, window, cx)
        })
    }

    /// The notices, for the box on whose foot they stand, unless a pane's own
    /// window is in front and shows them itself.
    fn render_notices(&self, cx: &mut Context<Self>) -> Option<Entity<Notices>> {
        if cx.active_window().is_some_and(|h| self.owns_pane_window(h)) {
            return None;
        }
        let line = notices::Line::in_pane(self.active_pane(), cx);
        self.notices.update(cx, |n, _| n.keep_clear(line));
        Some(self.notices.clone())
    }

    fn render_panes(&self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let node = self.render_node(self.layout.root(), Vec::new(), c, cx);
        let root = self.tile_area(div().flex().size_full().child(node), c, cx);
        div().flex_1().min_w_0().h_full().flex().child(root).into_any_element()
    }

    fn render_node(&self, node: &Node<Slot>, path: layout::Path, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let (axis, ratio, first, second) = match node {
            Node::Pane(s) => return s.pane.clone().into_any_element(),
            Node::Split { axis, ratio, first, second } => (*axis, *ratio, first, second),
        };
        let mut p1 = path.clone();
        p1.push(false);
        let mut p2 = path.clone();
        p2.push(true);
        let a = self.render_node(first, p1, c, cx);
        let b = self.render_node(second, p2, c, cx);
        let row = axis == layout::Axis::Row;
        let id = format!("divider-{}", path.iter().map(|s| if *s { '1' } else { '0' }).collect::<String>());
        let (drag_path, eq_path) = (path.clone(), path.clone());
        // A hairline like every other rule, with a handle wider than it to
        // take hold of.
        let handle = div()
            .id(gpui_kit::SharedString::from(id))
            .absolute()
            .when(row, |d| d.top_0().bottom_0().left(px(-3.0)).w(px(7.0)).cursor_col_resize())
            .when(!row, |d| d.left_0().right_0().top(px(-3.0)).h(px(7.0)).cursor_row_resize())
            .on_drag(ResizeSplit { path: path.clone() }, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .on_double_click(cx.listener(move |ws, _, _, cx| {
                ws.layout.set_ratio(&eq_path, 0.5);
                ws.save_state(cx);
                cx.notify();
            }));
        let divider = div()
            .flex_none()
            .relative()
            .bg(c.border)
            .when(row, |d| d.w(px(1.0)).h_full())
            .when(!row, |d| d.h(px(1.0)).w_full())
            .child(handle);
        let first_cell = div()
            .flex()
            .flex_none()
            .min_w_0()
            .min_h_0()
            .when(row, |d| d.h_full().w(gpui_kit::relative(ratio)))
            .when(!row, |d| d.w_full().h(gpui_kit::relative(ratio)))
            .child(a);
        let second_cell = div().flex().flex_1().min_w_0().min_h_0().child(b);
        div()
            .size_full()
            .flex()
            .when(!row, |d| d.flex_col())
            .on_drag_move(cx.listener(move |ws, ev: &DragMoveEvent<ResizeSplit>, _, cx| {
                ws.drag_divider(&drag_path, axis, ev, cx)
            }))
            .child(first_cell)
            .child(divider)
            .child(second_cell)
            .into_any_element()
    }

    /// The toolbar, then the book: the spine on the side it is bound on, its
    /// panel beside it, the page, and the details at the far side; and the band.
    fn render_body(&mut self, c: &Chrome, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let binding = self.binding(cx);
        self.project.update(cx, |p, cx| p.bind(binding, cx));
        let right = binding == WritingMode::Vertical;
        let toolbar = self.render_toolbar(right, window, cx);
        let sidebar = self.state.tree_visible.then_some(self.sidebar);
        let opening = motion::change("sidebar", sidebar.map(|_| ()), motion::PANEL, window, cx);
        let remaining = motion::change("sidebar-tab", Some(self.sidebar), motion::PANEL, window, cx);
        let details = motion::change("inspector", self.state.inspector_visible.then_some(()), motion::PANEL, window, cx);
        // Panels come out from the side they stand at.
        let slide = |amount: f32, content: AnyElement| {
            div().size_full().relative().left(px(16.0 * amount)).opacity(1.0 - amount.abs()).child(content)
        };
        let (side_width, details_width) = match sidebar.is_some() && self.state.inspector_visible {
            true => panel_widths(window.viewport_size().width.as_f32(), self.tree_width(), self.inspector_width()),
            false => (self.tree_width(), self.inspector_width()),
        };
        let head = self.panel_head(cx);
        self.inspector.update(cx, |i, cx| i.set_place(head, right, cx));
        let memos = self.state.memos.iter().map(|out| out.memo.clone()).collect();
        self.tree.update(cx, |t, cx| {
            t.set_head(head, cx);
            t.set_memos_out(memos, cx);
        });
        let inner = |right: bool| if right { HandleEdge::Leading } else { HandleEdge::Trailing };
        let resize_tree = ResizeTree { details: self.state.inspector_visible.then_some(details_width) };
        let resize_inspector = ResizeInspector { side: sidebar.is_some().then_some(side_width) };
        let inspector = self.state.inspector_visible.then(|| {
            div()
                .debug_selector(|| "inspector".into())
                .w(px(details_width))
                .flex_none()
                .h_full()
                .relative()
                .child(slide(if right { -details } else { details }, panel(&self.inspector, window)))
                .child(
                    resize_handle::<ResizeInspector, ResizeInspector>("inspector-edge", Axis::Horizontal)
                        .inside(inner(!right))
                        .on_drag(resize_inspector, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_double_click(cx.listener(|ws, _, _, cx| {
                            ws.state.inspector_width = WorkspaceState::default().inspector_width;
                            ws.save_state(cx);
                            cx.notify();
                        })),
                )
        });
        let side = sidebar.map(|tab| {
            let content = match tab {
                SidebarTab::Tree => panel(&self.tree, window),
                SidebarTab::Collections => panel(&self.collections, window),
                SidebarTab::Search => panel(&self.search, window),
            };
            let name = match tab {
                SidebarTab::Tree => None,
                SidebarTab::Collections => Some("collection.title"),
                SidebarTab::Search => Some("search.title"),
            };
            let sidebar = div()
                .size_full()
                .flex()
                .flex_col()
                .bg(c.sidebar)
                .border_color(c.border)
                .map(|d| if right { d.border_l_1() } else { d.border_r_1() })
                .children(name.map(|key| {
                    widgets::panel_head(c).h(px(head)).child(widgets::panel_name(cx.t(key), cx))
                }))
                .child(motion::rise(div().flex_1().min_h_0().child(content), remaining));
            div()
                .debug_selector(|| "tree".into())
                .relative()
                .w(px(side_width))
                .flex_none()
                .h_full()
                .on_drag_move(cx.listener(Self::drag_tree_edge))
                .child(slide(if right { opening } else { -opening }, sidebar.into_any_element()))
                .child(
                    resize_handle::<ResizeTree, ResizeTree>("tree-edge", Axis::Horizontal)
                        .inside(inner(right))
                        .on_drag(resize_tree, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_double_click(cx.listener(|ws, _, _, cx| ws.reset_tree_width(cx))),
                )
        });
        let panes = self.render_thread(cx).unwrap_or_else(|| self.render_panes(c, cx));
        let panes = self.render_slips(panes, c, window, cx);
        let ends = self.render_ends(right, c, window, cx);
        let spine = self.render_spine(right, c, window, cx);
        let band = self.render_band(c, window, cx);
        // Laid out from the spine outwards, turned round when it is on the right.
        let main = div()
            .flex_1()
            .min_h_0()
            .flex()
            .when(right, |d| d.flex_row_reverse())
            .relative()
            .on_drag_move(cx.listener(Self::drag_inspector_edge))
            .on_drag_move(cx.listener(Self::carry_memo))
            .on_drag_move(cx.listener(Self::pull_memo))
            .child(spine)
            .children(side)
            .child(panes)
            .children(inspector)
            .child(self.head_probe(head, cx))
            .children(ends)
            .children(self.render_notices(cx));
        vec![toolbar, main.into_any_element(), band]
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.tile_preview = None;
            self.landing = false;
        }
        self.check_thread(window, cx);
        self.check_zoom(window, cx);
        self.step_writing(window, cx);
        // Focus mode shows the text alone.
        let searching =
            self.focus_mode.is_none() && self.state.tree_visible && self.sidebar == SidebarTab::Search;
        for pane in self.panes() {
            pane.update(cx, |p, cx| p.set_search_beside(searching, window, cx));
        }
        let c = chrome(cx);
        let focused = self.focus_mode.is_some();
        let remaining = motion::change("focus-transition", Some(focused), motion::PANEL, window, cx);
        let body = if focused {
            vec![self.render_focus_mode(window, cx)]
        } else {
            self.render_body(&c, window, cx)
        };
        let recovery = self.render_recovery(&c, cx);
        let compare = self.render_compare(&c, cx);
        let finder = self.finder.as_ref().map(|(f, _)| f.clone());
        let snapshot_prompt = self.snapshot_prompt.as_ref().map(|(p, _)| p.clone());
        let web_prompt = self.web_prompt.as_ref().map(|(p, _)| p.clone());
        let templates = self.templates.as_ref().map(|(p, _)| p.clone());
        let import = self.import.as_ref().map(|p| p.dialog.clone());
        let export = self.export.as_ref().map(|(d, _)| d.clone());
        let history = self.history.as_ref().map(|(h, _)| h.clone());
        let stats = self.stats.as_ref().map(|(s, _)| s.clone());
        if let Some(stats) = &stats {
            let left = self.binding(cx) == WritingMode::Vertical;
            let foot = if focused { super::focus_mode::BAR_ZONE } else { super::band::height(window, cx) };
            stats.update(cx, |s, _| s.stand(left, foot));
        }
        let chooser = self.chooser.as_ref().map(|(ch, _)| ch.clone());
        let replace = self.replace.as_ref().map(|r| r.preview.clone());
        let ruby_review = self.ruby_review().cloned();
        div()
            .key_context(WORKSPACE)
            .capture_key_down(cx.listener(|ws, e: &gpui_kit::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && (ws.tile_preview.is_some() || ws.landing || ws.holds_memo()) {
                    cx.stop_active_drag(window);
                    ws.tile_preview = None;
                    ws.put_memo_back(window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            // Esc ends the search for a name on the band, or lets go of the
            // foreshadowing followed, when nothing inside used it.
            .on_key_down(cx.listener(|ws, e: &gpui_kit::KeyDownEvent, window, cx| {
                let escape = e.keystroke.key == "escape" && !e.keystroke.modifiers.modified();
                if escape && (ws.end_trace(cx) || ws.leave_thread(window, cx)) {
                    cx.stop_propagation();
                }
            }))
            .map(|d| self.leaving_thread(d, cx))
            .on_mouse_move(cx.listener(|ws, e: &MouseMoveEvent, _, cx| ws.pointer_at(e.position, cx)))
            .track_focus(&self.focus)
            .on_action(cx.listener(|ws, _: &ToggleFocusMode, w, cx| ws.toggle_focus_mode(w, cx)))
            .on_action(cx.listener(|ws, _: &ShowFocusBar, w, cx| ws.show_focus_bar(w, cx)))
            // Esc leaves focus mode when nothing inside used it.
            .on_action(cx.listener(|ws, _: &CloseFind, w, cx| {
                if ws.in_focus_mode() {
                    ws.leave_focus_mode(w, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(Self::save_now))
            .on_action(cx.listener(Self::toggle_tree))
            .on_action(cx.listener(|ws, _: &SplitRight, window, cx| ws.split(ws.active, layout::Dir::Right, window, cx)))
            .on_action(cx.listener(|ws, _: &SplitDown, window, cx| ws.split(ws.active, layout::Dir::Down, window, cx)))
            .on_action(cx.listener(|ws, _: &ClosePane, window, cx| ws.close_pane(ws.active, window, cx)))
            .on_action(cx.listener(|ws, _: &MovePaneToWindow, w, cx| ws.move_to_window(ws.active, w, cx)))
            .on_action(cx.listener(|ws, _: &BringAllPanesBack, w, cx| ws.bring_all_back(w, cx)))
            .on_action(cx.listener(|ws, _: &SaveLayout, w, cx| ws.open_finder(FinderKind::SaveLayout, w, cx)))
            .on_action(cx.listener(|ws, _: &ApplyLayout, w, cx| ws.open_finder(FinderKind::ApplyLayout, w, cx)))
            .on_action(cx.listener(|ws, _: &DeleteLayout, w, cx| ws.open_finder(FinderKind::DeleteLayout, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneLeft, w, cx| ws.focus_neighbour(layout::Dir::Left, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneRight, w, cx| ws.focus_neighbour(layout::Dir::Right, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneUp, w, cx| ws.focus_neighbour(layout::Dir::Up, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneDown, w, cx| ws.focus_neighbour(layout::Dir::Down, w, cx)))
            .on_action(cx.listener(|ws, _: &SwapPaneLeft, w, cx| ws.swap_neighbour(layout::Dir::Left, w, cx)))
            .on_action(cx.listener(|ws, _: &SwapPaneRight, w, cx| ws.swap_neighbour(layout::Dir::Right, w, cx)))
            .on_action(cx.listener(|ws, _: &SwapPaneUp, w, cx| ws.swap_neighbour(layout::Dir::Up, w, cx)))
            .on_action(cx.listener(|ws, _: &SwapPaneDown, w, cx| ws.swap_neighbour(layout::Dir::Down, w, cx)))
            .on_action(cx.listener(|ws, _: &ToggleLockPane, w, cx| {
                ws.with_active(w, cx, |p, _, cx| {
                    let locked = !p.is_locked();
                    p.set_locked(locked, cx);
                })
            }))
            .on_action(cx.listener(|ws, _: &GoBack, w, cx| ws.with_active(w, cx, |p, w, cx| p.go(false, w, cx))))
            .on_action(cx.listener(|ws, _: &GoForward, w, cx| ws.with_active(w, cx, |p, w, cx| p.go(true, w, cx))))
            .on_action(cx.listener(|ws, _: &PreviousDocument, w, cx| {
                ws.with_active(w, cx, |p, w, cx| p.step_document(false, w, cx))
            }))
            .on_action(cx.listener(|ws, _: &NextDocument, w, cx| {
                ws.with_active(w, cx, |p, w, cx| p.step_document(true, w, cx))
            }))
            .on_action(cx.listener(|ws, _: &SplitAtCaret, w, cx| ws.split_document(false, w, cx)))
            .on_action(cx.listener(|ws, _: &SplitWithTitle, w, cx| ws.split_document(true, w, cx)))
            .on_action(cx.listener(|ws, _: &Merge, w, cx| ws.merge_documents(w, cx)))
            .on_action(cx.listener(|ws, _: &TakeSnapshot, w, cx| {
                let items = ws.subject(false, w, cx);
                ws.take_snapshots(items, "", w, cx)
            }))
            .on_action(cx.listener(|ws, _: &TakeSnapshotTitled, w, cx| {
                let items = ws.subject(false, w, cx);
                ws.ask_snapshot_title(items, w, cx)
            }))
            .on_action(cx.listener(Self::toggle_inspector))
            .on_action(cx.listener(Self::open_comments))
            .on_action(cx.listener(Self::open_snapshots))
            .on_action(cx.listener(Self::open_related))
            .on_action(cx.listener(Self::show_foreshadowing))
            .on_action(cx.listener(|ws, _: &FollowForeshadowing, w, cx| ws.follow_at_caret(w, cx)))
            .on_action(cx.listener(|_, _: &OpenTargets, _, cx| cx.emit(WorkspaceEvent::OpenTargets)))
            .on_action(cx.listener(|ws, _: &OpenStatistics, window, cx| ws.toggle_statistics(window, cx)))
            .on_action(cx.listener(|ws, _: &OpenWritingHistory, window, cx| ws.open_writing_history(window, cx)))
            .on_action(cx.listener(|ws, _: &ResetSession, _, cx| ws.reset_session(cx)))
            .on_action(cx.listener(Self::toggle_typewriter))
            .on_action(cx.listener(Self::toggle_invisibles))
            .on_action(cx.listener(Self::toggle_name_underlines))
            .on_action(cx.listener(|ws, _: &ruqoku_editor::actions::ToggleWritingMode, w, cx| {
                ws.with_active(w, cx, |p, _, cx| p.toggle_mode(cx))
            }))
            .on_action(cx.listener(|ws, _: &EmptyTrash, w, cx| ws.delete_for_good(None, w, cx)))
            .on_action(cx.listener(|ws, _: &Duplicate, w, cx| {
                let items = ws.subject(false, w, cx);
                if !items.is_empty() {
                    ws.duplicate_items(items, w, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &ConvertItem, w, cx| {
                let items = ws.subject(false, w, cx);
                ws.convert_items(items, cx);
            }))
            .on_action(cx.listener(|ws, _: &ToggleModeLock, w, cx| {
                ws.with_active(w, cx, |p, _, cx| p.toggle_mode_lock(cx))
            }))
            .on_action(cx.listener(|ws, _: &ToggleLockDocument, w, cx| {
                let items = ws.subject(false, w, cx);
                ws.toggle_lock(&items, cx);
            }))
            .on_action(cx.listener(|ws, _: &ToggleContinuous, w, cx| ws.toggle_continuous(w, cx)))
            .on_action(cx.listener(|ws, _: &ViewCards, w, cx| ws.view_board(ViewKind::Cards, w, cx)))
            .on_action(cx.listener(|ws, _: &ViewOutline, w, cx| ws.view_board(ViewKind::Outline, w, cx)))
            .on_action(cx.listener(|ws, _: &QuickOpen, w, cx| ws.open_finder(FinderKind::Items, w, cx)))
            .on_action(cx.listener(|ws, _: &RevealInTree, w, cx| {
                if let Some(id) = ws.reveal_target(w, cx) {
                    ws.reveal_in_tree(&id, w, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &CommandPalette, w, cx| ws.open_finder(FinderKind::Commands, w, cx)))
            .on_action(cx.listener(|ws, _: &InsertName, w, cx| ws.choose_name(w, cx)))
            .on_action(cx.listener(|ws, _: &AddLink, w, cx| ws.choose_link_target(w, cx)))
            .on_action(cx.listener(|ws, _: &InsertIllustration, w, cx| ws.choose_illustration(w, cx)))
            .on_action(cx.listener(|ws, _: &RubyNamesInDocument, w, cx| ws.review_name_ruby(false, w, cx)))
            .on_action(cx.listener(|ws, _: &RubyNamesInManuscript, w, cx| ws.review_name_ruby(true, w, cx)))
            .on_action(cx.listener(|ws, _: &AddNamePage, w, cx| ws.add_name_page(w, cx)))
            .on_action(cx.listener(|ws, _: &Find, w, cx| ws.find(false, w, cx)))
            .on_action(cx.listener(|ws, _: &Replace, w, cx| ws.find(true, w, cx)))
            .on_action(cx.listener(|ws, _: &FindNext, w, cx| ws.find_step(true, w, cx)))
            .on_action(cx.listener(|ws, _: &FindPrevious, w, cx| ws.find_step(false, w, cx)))
            .on_action(cx.listener(|ws, _: &FindInProject, w, cx| ws.find_in_project(w, cx)))
            .on_action(cx.listener(|ws, _: &ShowCollections, w, cx| ws.show_sidebar(SidebarTab::Collections, w, cx)))
            // A text field takes these keys first, and hands them on when it
            // does not search itself: Mod+F, and Ctrl+H, or Cmd+Shift+F on macOS.
            .on_action(cx.listener(|ws, _: &text_input::Search, w, cx| ws.find(false, w, cx)))
            .on_action(cx.listener(|ws, _: &text_input::Replace, w, cx| match keymap::platform(cx) {
                Platform::Mac => ws.find_in_project(w, cx),
                Platform::Other => ws.find(true, w, cx),
            }))
            .on_action(cx.listener(|ws, _: &CopyForPosting, window, cx| ws.open_chooser(window, cx)))
            .on_action(cx.listener(|ws, _: &Export, window, cx| ws.open_export(None, window, cx)))
            .on_action(cx.listener(|ws, _: &PrintPreview, window, cx| ws.toggle_preview(window, cx)))
            .on_action(cx.listener(|ws, _: &ImportTextFiles, window, cx| ws.import_text_files(window, cx)))
            .on_action(cx.listener(|ws, _: &ImportImage, window, cx| ws.import_images(false, window, cx)))
            .on_action(cx.listener(|ws, _: &LinkImage, window, cx| ws.import_images(true, window, cx)))
            .on_action(cx.listener(|ws, _: &ImportPdf, window, cx| ws.import_pdfs(window, cx)))
            .on_action(cx.listener(|ws, _: &AddWebPage, window, cx| ws.ask_web_page(window, cx)))
            .on_action(cx.listener(|ws, _: &RotateImageLeft, _, cx| ws.rotate_image(false, cx)))
            .on_action(cx.listener(|ws, _: &RotateImageRight, _, cx| ws.rotate_image(true, cx)))
            .on_action(cx.listener(Self::next_warning))
            .on_action(cx.listener(|ws, _: &CopyKakuyomu, window, cx| ws.copy_direct(Profile::Kakuyomu, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyNarou, window, cx| ws.copy_direct(Profile::Narou, window, cx)))
            .on_action(
                cx.listener(|ws, _: &CopyAlphaPolis, window, cx| ws.copy_direct(Profile::AlphaPolis, window, cx)),
            )
            .on_action(cx.listener(|ws, _: &CopyHameln, window, cx| ws.copy_direct(Profile::Hameln, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyPixiv, window, cx| ws.copy_direct(Profile::Pixiv, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyNovelUp, window, cx| ws.copy_direct(Profile::NovelUp, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyTales, window, cx| ws.copy_direct(Profile::Tales, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyNote, window, cx| ws.copy_direct(Profile::Note, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyEverystar, window, cx| ws.copy_direct(Profile::Everystar, window, cx)))
            .on_action(
                cx.listener(|ws, _: &CopyPlainReadings, window, cx| ws.copy_direct(Profile::PlainReadings, window, cx)),
            )
            .on_action(cx.listener(|ws, _: &CopyPlainText, window, cx| ws.copy_direct(Profile::PlainText, window, cx)))
            .on_action(cx.listener(|ws, _: &NewDocument, window, cx| ws.create(ItemKind::Text, window, cx)))
            .on_action(
                cx.listener(|ws, _: &NewFromTemplate, w, cx| ws.templates(crate::templates::Mode::Create, w, cx)),
            )
            .on_action(
                cx.listener(|ws, _: &SaveDocumentTemplate, w, cx| {
                    ws.templates(crate::templates::Mode::Document, w, cx)
                }),
            )
            .on_action(
                cx.listener(|ws, _: &SaveProjectTemplate, w, cx| ws.templates(crate::templates::Mode::Project, w, cx)),
            )
            .on_action(cx.listener(|ws, _: &NewFolder, window, cx| ws.create(ItemKind::Folder, window, cx)))
            .on_action(cx.listener(|ws, _: &DismissNotices, _, cx| ws.notices.update(cx, |n, cx| n.clear(cx))))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_resize_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_resize_drag))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c.bg)
            .text_color(c.fg)
            .children(body)
            .when(remaining > 0.0, |d| {
                let worn = crate::focus::worn(crate::focus::preset(cx), cx);
                let from = if focused { c.bg } else { gpui_kit::rgb(worn.paper).into() };
                d.child(div().absolute().inset_0().bg(from.opacity(remaining)))
            })
            .when(focused, |d| {
                // Over the strip the bar comes out in.
                let above_bar = div().absolute().top_0().left_0().right_0().bottom(px(super::focus_mode::BAR_ZONE));
                d.child(above_bar.children(self.render_notices(cx)))
            })
            .when_some(stats, |d, s| d.child(s))
            .when_some(chooser, |d, ch| d.child(ch))
            .when_some(replace, |d, r| d.child(r))
            .when_some(ruby_review, |d, r| d.child(r))
            .when_some(finder, |d, f| d.child(f))
            .when_some(snapshot_prompt, |d, p| d.child(p))
            .when_some(web_prompt, |d, p| d.child(p))
            .child(self.collection_form.clone())
            .when_some(templates, |d, p| d.child(p))
            .when_some(import, |d, p| d.child(p))
            .when_some(export, |d, p| d.child(p))
            .when_some(history, |d, h| d.child(h))
            .when_some(compare, |d, r| d.child(r))
            .when_some(recovery, |d, r| d.child(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_wide_panels_leave_a_page_in_a_small_window() {
        assert_eq!(panel_widths(1520.0, 480.0, 520.0), (480.0, 520.0));
        assert_eq!(panel_widths(960.0, 304.0, 336.0), (304.0, 336.0), "as they come, they fit in the smallest");
        let (side, details) = panel_widths(960.0, 480.0, 520.0);
        assert!((160.0..480.0).contains(&side) && (300.0..520.0).contains(&details), "{side} and {details}");
        assert!(960.0 - SPINE - side - details >= PAGE, "{side} and {details}");
        assert_eq!(panel_widths(300.0, 480.0, 520.0), (160.0, 300.0), "never narrower than they can be dragged");
    }

    #[test]
    fn a_pulled_edge_stays_where_it_is_pulled_to() {
        let drawn = panel_widths(960.0, 480.0, 520.0);
        let side = |to: f32| pulled_widths(960.0, to, drawn.1, TREE_WIDTHS, INSPECTOR_WIDTHS);
        let details = |to: f32| pulled_widths(960.0, to, drawn.0, INSPECTOR_WIDTHS, TREE_WIDTHS);
        for by in [-40.0, -1.0, 0.0, 1.0, 8.0, 40.0] {
            let (a, b) = side(drawn.0 + by);
            assert_eq!(a, drawn.0 + by, "{by}");
            assert_eq!(panel_widths(960.0, a, b), (a, b), "{by}: drawn as they are kept");
            let (b, a) = details(drawn.1 + by);
            assert_eq!(b, drawn.1 + by, "{by}");
            assert_eq!(panel_widths(960.0, a, b), (a, b), "{by}: drawn as they are kept");
        }
        assert_eq!(side(200.0), (200.0, drawn.1), "the other takes no more than it had");
        assert_eq!(side(900.0), (358.0, 300.0), "and is never pushed under its least");
        assert_eq!(pulled_widths(1520.0, 900.0, 520.0, TREE_WIDTHS, INSPECTOR_WIDTHS), (480.0, 520.0));
        assert_eq!(pulled_widths(300.0, 900.0, 300.0, TREE_WIDTHS, INSPECTOR_WIDTHS), (160.0, 300.0));
    }
}
