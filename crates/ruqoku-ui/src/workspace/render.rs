use std::num::NonZeroUsize;

use gpui_kit::component::input as text_input;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{Icon, IconName, InteractiveElementExt, Sizable};
use gpui_kit::accesskit::Live;
use gpui_kit::{
    AnyElement, App, AppContext, Axis, Context, DragMoveEvent, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, Role, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use ruqoku_core::export::Profile;
use ruqoku_core::i18n;
use ruqoku_core::project::ItemKind;
use ruqoku_core::save_queue::SaveStatus;
use ruqoku_core::layout::{self, Node};
use ruqoku_core::keymap::{Keys, Platform};
use ruqoku_core::targets::TargetStatus;
use ruqoku_core::workspace::{ViewKind, WorkspaceState};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::{self, context::WORKSPACE};

use super::{ResizeInspector, ResizeSplit, ResizeTree, Slot, Workspace, WorkspaceEvent};
use crate::actions::*;
use crate::app;
use crate::finder::FinderKind;
use crate::motion;
use crate::scale::TypeScale;
use crate::search::SidebarTab;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, HoverPill, IconButton, panel};

const INSPECTOR_OVERLAY_BELOW: f32 = 1100.0;
const INSPECTOR_NAMES_TABS: f32 = 400.0;

impl Workspace {
    fn render_title_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let title = self.title(cx);
        let tree_visible = self.state.tree_visible;
        let inspector_visible = self.state.inspector_visible;
        // Four icon controls (24 px), two hairline dividers with 4 px margins (9 px),
        // six 4 px gaps, and 8 px trailing padding.
        const END_CONTROLS_W: f32 = 146.0;
        let (search_w, compact_menus) =
            widgets::title_bar_search_layout(320.0, 220.0, 160.0, END_CONTROLS_W, window, cx);
        // Centred on the window at every resolution. A press in it edits the
        // text rather than moving the window.
        let empty = self.title_search.read(cx).value().is_empty();
        let search = div()
            .debug_selector(|| "title-search".into())
            .capture_action(crate::search::paste_passage(&self.title_search, self.search.read(cx).regex()))
            .relative()
            .w(px(search_w))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // The field reports Enter and passes it on; taken here, so that
            // it is not typed as text over a selection.
            .on_action(|_: &text_input::Enter, _, _| {})
            .child(
                text_input::Input::new(&self.title_search)
                    .small()
                    .aria_label(self.title_label(cx)),
            )
            .when(empty, |d| d.child(self.title_hint(title, cx)));
        let end = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                crate::widgets::bar_icon("tb-tree")
                    .toggled(tree_visible)
                    .on_click(cx.listener(|ws, _, window, cx| ws.toggle_tree(&ToggleTree, window, cx)))
                    .icon_key_tip(
                        Icon::empty().path(if tree_visible { app::PANEL_LEFT_SHOWN } else { app::PANEL_LEFT }),
                        lang.t("tree.toggle"),
                        "ruqoku::ToggleTree",
                        cx,
                    ),
            )
            .child(
                crate::widgets::bar_icon("tb-inspector")
                    .toggled(inspector_visible)
                    .on_click(
                        cx.listener(|ws, _, window, cx| ws.toggle_inspector(&ToggleInspector, window, cx)),
                    )
                    .icon_key_tip(
                        Icon::empty().path(if inspector_visible {
                            app::PANEL_RIGHT_SHOWN
                        } else {
                            app::PANEL_RIGHT
                        }),
                        lang.t("inspector.toggle"),
                        "ruqoku::ToggleInspector",
                        cx,
                    ),
            )
            // The two panels' switches, then the app's own, then
            // the way out of the project, each group parted.
            .child(div().flex_none().w(px(1.0)).h(px(16.0)).mx_1().bg(crate::theme::chrome(cx).border))
            .child(
                crate::widgets::bar_icon("tb-settings")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::OpenSettings)))
                    .icon_key_tip(IconName::Settings, lang.t("settings.title"), "ruqoku::OpenSettings", cx),
            )
            .child(div().flex_none().w(px(1.0)).h(px(16.0)).mx_1().bg(crate::theme::chrome(cx).border))
            .child(
                // Leaving the project, drawn as a way out: a folder
                // would read as opening one.
                crate::widgets::bar_icon("tb-close")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::Close)))
                    .icon_key_tip(
                        Icon::from(gpui_kit::assets::IconName::LogOut),
                        lang.t("project.close"),
                        "ruqoku::CloseProject",
                        cx,
                    ),
            );
        widgets::title_bar_centered(search, compact_menus, end, window, cx).into_any_element()
    }

    /// The empty search field's placeholder, drawn over it: the field
    /// names the project it searches, and how to reach the commands. A
    /// placeholder of the field's own would cut a long title's end and the
    /// hint with it, so here the title alone gives way, to an ellipsis.
    fn title_hint(&self, title: String, cx: &App) -> impl IntoElement {
        let (lang, c) = (cx.lang(), chrome(cx));
        let phrase = lang.t("search.title_hint");
        let (before, after) = phrase.split_once("{title}").unwrap_or((phrase.as_str(), ""));
        let part = |text: &str| div().flex_none().child(text.to_string());
        let platform = widgets::key_platform(cx);
        let command = Keys::parse(">", platform).ok().map(|k| widgets::key_caps_sized(&k, platform, &c, 18.0));
        div()
            .absolute()
            .inset_0()
            // Where the field's own text starts: its padding inside its edge.
            .px(px(9.0))
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .whitespace_nowrap()
            .ui_body()
            .text_color(c.muted)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(!before.is_empty(), |d| d.child(part(before)))
                    .child(div().min_w_0().truncate().child(title))
                    .when(!after.is_empty(), |d| d.child(part(after))),
            )
            .child(div().flex_none().flex().items_center().gap_1().children(command).child(lang.t("search.command_hint")))
    }

    /// `covered` is how much of the panes' trailing edge the inspector lies
    /// over. The panes keep their size under it but are drawn only
    /// beside it, and an editor keeps its text to the part that is drawn.
    fn render_panes(&self, covered: f32, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let panes = div().flex_1().min_w_0().h_full().flex();
        let node = self.render_node(self.layout.root(), Vec::new(), c, cx);
        let root = self.tile_area(div().flex().size_full().child(node), covered, c, cx);
        if covered == 0.0 {
            return panes.child(root).into_any_element();
        }
        let full_size = div().absolute().inset_0().right(px(-covered)).flex().child(root);
        panes
            .relative()
            .child(div().absolute().inset_0().right(px(covered)).overflow_hidden().child(full_size))
            .into_any_element()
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

    fn sidebar_tabs(&self, c: &Chrome, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::assets::IconName as Glyph;
        let compact = self.tree_width() < 236.0;
        let mut tabs = widgets::panel_tabs().id("sidebar-tabs").role(Role::RadioGroup).w_full();
        for (tab, id, key, icon) in [
            (SidebarTab::Tree, "sidebar-tree", "tree.title", Glyph::Network),
            (SidebarTab::Collections, "sidebar-collections", "collection.title", Glyph::Layers),
            (SidebarTab::Search, "sidebar-search", "search.title", Glyph::Search),
        ] {
            let selected = self.sidebar == tab;
            let label = cx.t(key);
            let button = widgets::button(id)
                .small()
                .role(Role::RadioButton)
                .toggled(selected)
                .when(compact, |b| b.icon(icon).accessibility_label(label.clone()))
                .when(!compact, |b| b.icon(Icon::new(icon).small()).label(label.clone()))
                .when(self.tree_width() < 266.0, |b| b.ui_small())
                .on_click(cx.listener(move |ws, _, w, cx| ws.show_sidebar(tab, w, cx)));
            let tab = widgets::panel_tab(button, selected, cx).debug_selector(move || id.to_owned()).when(
                tab == SidebarTab::Collections && !selected,
                |d| {
                    d.on_drag_move(cx.listener(|ws, ev: &DragMoveEvent<crate::tree::DraggedItems>, w, cx| {
                        if ev.bounds.contains(&ev.event.position) {
                            ws.show_sidebar(SidebarTab::Collections, w, cx);
                        }
                    }))
                },
            );
            tabs = tabs.child(if compact {
                widgets::tip(id, tab, label).h_full().flex_grow(1.0).into_any_element()
            } else {
                tab.into_any_element()
            });
        }
        div().h(px(widgets::BAND)).flex_none().px_1().border_b_1().border_color(c.border).child(tabs)
    }

    /// The title bar, the tree, the panes, the inspector and the status bar.
    fn render_body(&mut self, c: &Chrome, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let title_bar = self.render_title_bar(window, cx);
        let overlay = window.viewport_size().width.as_f32() < INSPECTOR_OVERLAY_BELOW;
        let sidebar = self.state.tree_visible.then_some(self.sidebar);
        let left = motion::change("sidebar", sidebar.map(|_| ()), motion::PANEL, window, cx);
        let remaining = motion::change("sidebar-tab", Some(self.sidebar), motion::PANEL, window, cx);
        let right = motion::change("inspector", self.state.inspector_visible.then_some(()), motion::PANEL, window, cx);
        let slide = |amount: f32, content: AnyElement| {
            div().size_full().relative().left(px(16.0 * amount)).opacity(1.0 - amount.abs()).child(content)
        };
        let narrow = self.inspector_width() < INSPECTOR_NAMES_TABS;
        self.inspector.update(cx, |i, cx| i.set_narrow(narrow, cx));
        let inspector = self.state.inspector_visible.then(|| {
            div()
                .debug_selector(|| "inspector".into())
                .w(px(self.inspector_width()))
                .flex_none()
                .h_full()
                .when(overlay, |d| d.absolute().top_0().right_0().shadow_lg().occlude())
                .when(!overlay, |d| d.relative())
                .child(slide(right, panel(&self.inspector, window)))
                .child(
                    resize_handle::<ResizeInspector, ResizeInspector>("inspector-edge", Axis::Horizontal)
                        .inside(HandleEdge::Leading)
                        .on_drag(ResizeInspector, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_double_click(cx.listener(|ws, _, _, cx| {
                            ws.state.inspector_width = WorkspaceState::default().inspector_width;
                            ws.save_state(cx);
                            cx.notify();
                        })),
                )
        });
        let tree = sidebar.map(|tab| {
            let content = match tab {
                SidebarTab::Tree => panel(&self.tree, window),
                SidebarTab::Collections => panel(&self.collections, window),
                SidebarTab::Search => panel(&self.search, window),
            };
            let sidebar = div()
                .size_full()
                .flex()
                .flex_col()
                .bg(c.sidebar)
                .border_r_1()
                .border_color(c.border)
                .child(self.sidebar_tabs(c, cx))
                .child(motion::rise(div().flex_1().min_h_0().child(content), remaining));
            div()
                .debug_selector(|| "tree".into())
                .relative()
                .w(px(self.tree_width()))
                .flex_none()
                .h_full()
                .on_drag_move(cx.listener(Self::drag_tree_edge))
                .child(slide(-left, sidebar.into_any_element()))
                .child(
                    resize_handle::<ResizeTree, ResizeTree>("tree-edge", Axis::Horizontal)
                        .inside(HandleEdge::Trailing)
                        .on_drag(ResizeTree, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_double_click(cx.listener(|ws, _, _, cx| ws.reset_tree_width(cx))),
                )
        });
        let covered = if overlay && self.state.inspector_visible { self.inspector_width() } else { 0.0 };
        let panes = self.render_panes(covered, c, cx);
        let panes = self.inspector.update(cx, |i, cx| i.memo_surface(panes, covered, window, cx));
        let status = self.render_status_bar(c, cx);
        let main = div()
            .flex_1()
            .min_h_0()
            .flex()
            .relative()
            .on_drag_move(cx.listener(Self::drag_inspector_edge))
            .when_some(tree, |d, t| d.child(t))
            .child(panes)
            .when_some(inspector, |d, i| d.child(i));
        vec![title_bar, main.into_any_element(), status]
    }

    /// The session's characters, and its progress to the session target.
    pub(super) fn session_readout(&mut self, c: &Chrome, cx: &mut Context<Self>) -> (String, Option<gpui_kit::Div>) {
        let lang = cx.lang();
        let session_count = self.project.read(cx).session_count();
        let session_target = self.project.update(cx, |p, cx| p.effective_session_target(cx)).filter(|&t| t > 0);
        match session_target {
            Some(goal) => (
                lang.t_args(
                    "status.session_target",
                    &[("n", &widgets::format_signed_int(session_count)), ("target", &lang.format_chars(goal))],
                ),
                Some(widgets::target_bar(
                    TargetStatus::progress(session_count.max(0) as usize, goal, None),
                    Some(72.0),
                    4.0,
                    c,
                )),
            ),
            None => (lang.t_args("status.session", &[("n", &widgets::format_signed_chars(lang, session_count))]), None),
        }
    }

    pub(super) fn save_indicator(status: &SaveStatus, c: &Chrome, cx: &App) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let (text, color, failing) = match status {
            SaveStatus::Saved => (lang.t("save.saved"), c.muted, false),
            SaveStatus::Saving => (lang.t("save.saving"), c.muted, false),
            SaveStatus::Failed(f) => (lang.t_args("save.failed", &[("error", &f.error.message(lang))]), c.danger, true),
            SaveStatus::Conflict(_) => (lang.t("save.conflict"), c.warning, false),
        };
        div()
            .id("save-status")
            .role(Role::Status)
            .aria_label(text.clone())
            .when(failing, |d| widgets::announce(d, Live::Assertive))
            .text_color(color)
            .truncate()
            .child(text)
    }

    fn render_status_bar(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let status = self.project.read(cx).queue().status();
        let indicator = Self::save_indicator(&status, c, cx);
        let failing = matches!(status, SaveStatus::Failed(_));
        let conflict = match status {
            SaveStatus::Conflict(p) => Some(p),
            _ => None,
        };
        let ms_count = self.manuscript_chars(cx);
        let ms_target = self.project.read(cx).project().manifest().targets.manuscript.map(NonZeroUsize::get);
        // The figures alone: the manuscript's bar is in the statistics
        // popover, so the one bar in the status bar is the document's.
        let manuscript = match ms_count {
            Some(n) => match ms_target {
                Some(goal) => lang.t_args(
                    "status.manuscript_target",
                    &[("n", &i18n::format_int(n)), ("target", &lang.format_chars(goal))],
                ),
                None => lang.t_args("status.manuscript", &[("n", &lang.format_chars(n))]),
            },
            None => lang.t("status.counting"),
        };
        let (session_text, session_bar) = self.session_readout(c, cx);
        let pane = self.active_pane().clone();
        let item = pane.read(cx).item().cloned();
        let (readout, zoom) = pane.update(cx, |p, cx| p.status_readout(c, cx));
        let warnings = item.map_or(0, |id| self.project.update(cx, |p, cx| p.warnings(&id, cx)));
        let mut left = div().flex().items_center().gap_4().child(indicator);
        if failing {
            left = left.child(
                widgets::text_button("save-copy", lang.t("save.copy_elsewhere"))
                    .text_color(c.accent_text)
                    .on_click(cx.listener(|ws, _, window, cx| ws.save_copy_elsewhere(window, cx))),
            );
        }
        if let Some(path) = conflict {
            let (theirs, compare) = (path.clone(), path.clone());
            left = left
                .child(
                    widgets::text_button("conflict-mine", lang.t("save.keep_mine"))
                        .text_color(c.accent_text)
                        .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(path.clone(), true, cx))),
                )
                .child(
                    widgets::text_button("conflict-theirs", lang.t("save.use_theirs"))
                        .text_color(c.accent_text)
                        .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(theirs.clone(), false, cx))),
                )
                .child(
                    widgets::text_button("conflict-compare", lang.t("save.compare"))
                        .text_color(c.accent_text)
                        .on_click(cx.listener(move |ws, _, window, cx| ws.open_compare(compare.clone(), window, cx))),
                );
        }
        // The active pane's own figures follow the project's save state,
        // parted from it by a rule; the project's counts close the bar.
        // Its first figure is the one being written to, so it alone is set
        // in the body colour.
        // On the frame's grey the panels' hairline all but vanishes, so the
        // bar's rules take a step more ink.
        let rule = || widgets::group_rule(c).h(px(12.0)).bg(c.muted.opacity(0.35));
        if !readout.is_empty() {
            left = left.child(rule());
            for (i, piece) in readout.into_iter().enumerate() {
                left = left.child(div().when(i == 0, |d| d.text_color(c.fg)).child(piece));
            }
        }
        if warnings > 0 {
            left = left.child(
                widgets::text_button(
                    "status-warnings",
                    lang.t_args("status.warnings", &[("n", &i18n::format_int(warnings))]),
                )
                .aria_description(lang.t("cmd.next_warning"))
                .text_color(c.warning)
                .on_click(cx.listener(|ws, _, window, cx| ws.next_warning(&NextWarning, window, cx))),
            );
        }
        let mut right = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_4()
            .child(
                div()
                    .id("status-session")
                    .role(Role::Button)
                    .aria_label(session_text.clone())
                    .aria_description(lang.t("cmd.open_statistics"))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .hover_pill(c)
                    .child(session_text)
                    .children(session_bar)
                    .on_click(cx.listener(|ws, _, window, cx| ws.toggle_statistics(window, cx))),
            )
            .child(
                div()
                    .id("status-manuscript")
                    .role(Role::Button)
                    .aria_label(manuscript.clone())
                    .aria_description(lang.t("cmd.open_statistics"))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .hover_pill(c)
                    .child(manuscript)
                    .on_click(cx.listener(|ws, _, window, cx| ws.toggle_statistics(window, cx))),
            );
        // The counts are read while writing; the zoom and language are
        // set now and then, so a rule parts them.
        right = right.child(rule());
        if let Some(zoom) = zoom {
            right = right.child(zoom);
        }
        // A globe says what the language's name is there for.
        right = right.child(
            div()
                .id("status-lang")
                .role(Role::Button)
                .aria_label(lang.native_name())
                .aria_description(lang.t("settings.language"))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1()
                .hover_pill(c)
                .child(Icon::from(gpui_kit::assets::IconName::Globe).small())
                .child(lang.native_name())
                .on_click(cx.listener(|_, _, _, cx| crate::app::toggle_language(cx))),
        );
        div()
            .debug_selector(|| "status-bar".into())
            .h(px(widgets::FOOTER_BAND))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(c.border)
            .bg(c.sidebar)
            .ui_small()
            .text_color(c.muted)
            .gap_4()
            .child(left.min_w_0().overflow_hidden())
            .child(right)
            .into_any_element()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.tile_preview = None;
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
        let chooser = self.chooser.as_ref().map(|(ch, _)| ch.clone());
        let replace = self.replace.as_ref().map(|r| r.preview.clone());
        let ruby_review = self.ruby_review().cloned();
        div()
            .key_context(WORKSPACE)
            .capture_key_down(cx.listener(|ws, e: &gpui_kit::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && ws.tile_preview.is_some() {
                    cx.stop_active_drag(window);
                    ws.tile_preview = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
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
            .on_action(cx.listener(|ws, _: &TakeSnapshotTitled, w, cx| ws.ask_snapshot_title(w, cx)))
            .on_action(cx.listener(Self::toggle_inspector))
            .on_action(cx.listener(Self::open_comments))
            .on_action(cx.listener(Self::open_snapshots))
            .on_action(cx.listener(Self::open_related))
            .on_action(cx.listener(Self::show_foreshadowing))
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
                let from = if focused { c.bg } else { gpui_kit::rgb(crate::focus::preset(cx).paper).into() };
                d.child(div().absolute().inset_0().bg(from.opacity(remaining)))
            })
            .when(!cx.active_window().is_some_and(|h| self.owns_pane_window(h)), |d| d.child(self.notices.clone()))
            .when_some(stats, |d, s| d.child(s))
            .when_some(chooser, |d, ch| d.child(ch))
            .when_some(replace, |d, r| d.child(r))
            .when_some(ruby_review, |d, r| d.child(r))
            .when_some(finder, |d, f| d.child(f))
            .when_some(snapshot_prompt, |d, p| d.child(p))
            .when_some(web_prompt, |d, p| d.child(p))
            .when_some(templates, |d, p| d.child(p))
            .when_some(import, |d, p| d.child(p))
            .when_some(export, |d, p| d.child(p))
            .when_some(history, |d, h| d.child(h))
            .when_some(compare, |d, r| d.child(r))
            .when_some(recovery, |d, r| d.child(r))
    }
}
