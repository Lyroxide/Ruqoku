//! How the panel draws a folder: its heading, a row for each item, and the
//! marks at the end of a row.

use std::collections::HashSet;
use std::ops::Range;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::input::{self as text_input, Escape};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, AppContext, ClickEvent, Context, Div, DragMoveEvent, ExternalPaths, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{DropAt, ItemId, ItemKind, display_title};
use ruqoku_core::settings::{TreeBadge, TreeLabel};
use ruqoku_core::targets::TargetStatus;
use ruqoku_editor::{EditorConfig, Translate};

use super::{DraggedItems, FOLDER_GAP, ROW_HEIGHT, TreeEvent, TreeView, context_menu};
use crate::popup::ContextMenuExt;
use crate::scale::{self, TypeScale};
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

/// From the edge of a row to what is on it.
const LEAD: f32 = 4.0;
/// The room a row's triangle has.
const TWIST: f32 = 18.0;
/// The marks at the end of a row.
const MARK: f32 = 17.0;

#[derive(Clone)]
enum RowBadge {
    Text(String),
    Status { name: String, rank: usize, count: usize },
    Target { status: TargetStatus, label: String },
}

/// How far in a row at `depth` starts.
fn indent(depth: usize) -> f32 {
    LEAD + depth as f32 * widgets::INDENT
}

/// A mark at the end of a row that says something of the item.
fn mark(id: String, icon: AssetIcon, label: String, ink: Hsla) -> impl IntoElement {
    let icon = Icon::from(icon).with_size(px(MARK)).text_color(ink);
    let mark = div().debug_selector(|| id.clone()).child(icon);
    widgets::tip(SharedString::from(id), mark, label).flex_none()
}

impl TreeView {
    fn badges(&mut self, rows: &[(ItemId, usize)], cx: &mut Context<Self>) -> Vec<Option<RowBadge>> {
        match Self::badge(cx) {
            TreeBadge::None => vec![None; rows.len()],
            TreeBadge::Status => {
                let p = self.project.read(cx).project();
                let statuses = &p.manifest().statuses;
                let of = |id: &ItemId| {
                    let status = p.item(id)?.status.as_deref()?;
                    let rank = statuses.iter().position(|s| s.id == status)?;
                    Some(RowBadge::Status { name: statuses[rank].name.clone(), rank, count: statuses.len() })
                };
                rows.iter().map(|(id, _)| of(id)).collect()
            }
            TreeBadge::Chars => self.project.update(cx, |m, cx| {
                let basis = m.project().manifest().primary_count;
                let (mut out, mut unknown) = (Vec::with_capacity(rows.len()), Vec::new());
                for (id, _) in rows {
                    let docs: Vec<ItemId> =
                        m.project().subtree(id).into_iter().filter(|d| m.project().is_document(d)).collect();
                    let (mut sum, mut known) = (0, true);
                    for d in &docs {
                        match m.counts(d, cx) {
                            Some(c) => sum += c.primary(basis),
                            None => {
                                known = false;
                                unknown.push(d.clone());
                            }
                        }
                    }
                    out.push((known && !docs.is_empty()).then(|| RowBadge::Text(i18n::format_int(sum))));
                }
                if !unknown.is_empty() {
                    m.ensure_counted(&unknown, cx);
                }
                out
            }),
            TreeBadge::Target => self.project.update(cx, |m, cx| {
                let basis = m.project().manifest().primary_count;
                let (mut out, mut unknown) = (Vec::with_capacity(rows.len()), Vec::new());
                for (id, _) in rows {
                    let target = m.project().item(id).filter(|it| it.kind.has_text()).and_then(|it| it.target);
                    let Some(t) = target else {
                        out.push(None);
                        continue;
                    };
                    match m.counts(id, cx) {
                        Some(c) => {
                            let status = TargetStatus::progress(c.primary(basis), t.chars(), t.max_chars());
                            out.push(Some(RowBadge::Target { status, label: format!("{}%", status.percent()) }));
                        }
                        None => {
                            unknown.push(id.clone());
                            out.push(None);
                        }
                    }
                }
                if !unknown.is_empty() {
                    m.ensure_counted(&unknown, cx);
                }
                out
            }),
        }
    }

    pub(super) fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let focused = self.focus.contains_focused(window, cx);
        // The chosen row is a shade stronger while the keys go to the tree.
        let fill = if focused && !c.eink { c.selected_hover } else { c.selected };
        // Among several chosen rows the accent's fill goes only to the one
        // the inspector shows; the others join it in a neutral band, so a
        // pane of several items doesn't paint the tree in the accent from end
        // to end, and the one in hand needs no ring of its own beside the
        // ring on its card or row in the pane. The band steps back while the
        // tree isn't where the keys go, to a trace that still joins the rows.
        let band = c.fg.opacity(if c.dark { 0.1 } else { 0.065 } * if focused { 1.0 } else { 0.55 });
        let several = self.focal().is_some();
        let dragging = cx.has_active_drag();
        // Whether the rows just above and below the range are chosen, so a
        // run of chosen rows joins into one band across the range's edges.
        // The first row is the folder itself, which is the panel's heading.
        let from = range.start;
        let range = range.start + 1..range.end + 1;
        let (edges, rows) = {
            let all = self.rows(cx);
            let id_at = |i: Option<usize>| i.and_then(|i| all.get(i)).map(|(id, _)| id.clone());
            let edges = [id_at(range.start.checked_sub(1).filter(|&i| i > 0)), id_at(Some(range.end))];
            (edges, all.get(range).unwrap_or_default().to_vec())
        };
        let [above, below] = edges.map(|id| id.is_some_and(|id| self.selection.contains(&id)));
        let chosen_at: Vec<bool> = rows.iter().map(|(id, _)| self.selection.contains(id)).collect();
        let badges = self.badges(&rows, cx);
        let trash = self.project.read(cx).project().manifest().trash.clone();
        let in_trash = self.root == trash;
        if !in_trash {
            self.read_memos(&rows, cx);
        }
        let tint = cx.global::<EditorConfig>().settings().tree_label == TreeLabel::Tint;
        let (filtering, query) = (self.filtering(), self.filter_text.trim().to_string());
        let selection = self.selection(cx);
        let weak = cx.entity().downgrade();
        let memo_marks: Vec<Option<AnyElement>> =
            rows.iter().map(|(id, _)| if in_trash { None } else { self.memo_mark(id, &c, cx) }).collect();
        let m = self.project.read(cx);
        let capturing: HashSet<ItemId> =
            rows.iter().map(|(id, _)| id).filter(|id| m.is_capturing(id)).cloned().collect();
        let p = m.project();
        let mut out = Vec::with_capacity(rows.len());
        for (k, (((id, depth), badge), memos)) in rows.into_iter().zip(badges).zip(memo_marks).enumerate() {
            // Every place in the range is filled, so that no row takes the
            // place of the one before it.
            let Some(it) = p.item(&id) else {
                out.push(div().into_any_element());
                continue;
            };
            let depth = depth - 1;
            let gap = if from + k > 0 && it.kind == ItemKind::Folder { FOLDER_GAP } else { 0.0 };
            let expanded = self.open_rows.contains(&id);
            let has_children = if filtering { expanded } else { !p.children(&id).is_empty() };
            let selected = chosen_at[k];
            // A run of chosen rows is one band: only its ends are rounded.
            let joins_above = selected && if k == 0 { above } else { chosen_at[k - 1] };
            let joins_below = selected && chosen_at.get(k + 1).copied().unwrap_or(below);
            let ground = match (selected, several, self.focal() == Some(&id)) {
                (false, ..) => None,
                (true, true, false) => Some(band),
                _ => Some(fill),
            };
            // What is on the row in the colours of its ground.
            let inked = ground == Some(fill);
            let on = if inked { c.chosen() } else { c.clone() };
            // What the active pane shows has a short line of the accent at
            // the edge: a mark of another kind than a chosen row's ground, so
            // the two never read as two selections. A chosen row has the
            // ground already.
            let open = !selected && (self.current.as_ref() == Some(&id) || self.shown.contains(&id));
            let in_trash_top = it.parent.as_ref() == Some(&trash);
            let names = it.recognise_names && p.recognises_names(&id);
            let locked = it.locked && it.kind.has_text();
            let left_out = !it.include_in_export;
            let renaming = self.renaming.as_ref().filter(|r| r.item == id);
            let chevron = {
                let id2 = id.clone();
                let twist = div().w(px(TWIST)).h_full().flex_none().flex().items_center().justify_center();
                if has_children {
                    let icon = if expanded { IconName::ChevronDown } else { IconName::ChevronRight };
                    twist
                        .id(SharedString::from(format!("tw-{id}")))
                        .debug_selector(|| format!("tw-{id}"))
                        .child(Icon::new(icon).with_size(px(14.0)).text_color(on.faint))
                        .when(!filtering, |d| {
                            d.cursor_pointer().on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.toggle_expanded(&id2, cx)
                            }))
                        })
                        .into_any_element()
                } else {
                    twist.into_any_element()
                }
            };
            let title: AnyElement = match renaming {
                Some(r) => div()
                    .flex_1()
                    .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_rename(window, cx)))
                    .on_action(|_: &text_input::Enter, _, _| {})
                    .child(Styled::h(widgets::input(&r.input), scale::SEGMENT).aria_label(lang.t("cmd.tree_rename")))
                    .into_any_element(),
                None => {
                    let dim =
                        it.title.trim().is_empty() || filtering && !ruqoku_core::fuzzy::contains(&query, &it.title);
                    div()
                        .flex_1()
                        .truncate()
                        .when(left_out, |d| d.text_color(on.fg.opacity(0.6)))
                        .when(dim, |d| d.text_color(on.muted))
                        .child(display_title(it, lang))
                        .into_any_element()
                }
            };
            let (label_ink, row_tint) = if tint {
                (None, widgets::item_label_color(p, it).map(|color| c.label(color)))
            } else {
                (widgets::item_icon_color(p, it, &c), None)
            };
            let icon_ink = match label_ink {
                // On e-paper a chosen row has one ink.
                Some(ink) if inked && !c.eink => widgets::blend_hsla(on.fg, ink, 0.6),
                Some(ink) if !inked => ink,
                _ if selected => on.fg,
                _ => on.muted,
            };
            let dragged: Vec<ItemId> = if selected { selection.clone() } else { vec![id.clone()] };
            let label = match dragged.as_slice() {
                [one] => p.item(one).map(|it| display_title(it, lang)).unwrap_or_default(),
                many => lang.t_args("tree.n_items", &[("n", &i18n::format_int(many.len()))]),
            };
            let drop_at = self.drop.as_ref().filter(|(d, _)| dragging && *d == id).map(|(_, at)| *at);
            let badge = badge.map(|b| match b {
                RowBadge::Text(text) => {
                    div().max_w(px(96.0)).truncate().ui_small().text_color(on.muted).child(text).into_any_element()
                }
                RowBadge::Status { name, rank, count } => {
                    let shown = widgets::status_mark(&on, rank, count, px(MARK));
                    let holder = div().debug_selector(|| format!("tree-status-{id}")).child(shown);
                    widgets::tip(SharedString::from(format!("tree-status-{id}")), holder, name).into_any_element()
                }
                RowBadge::Target { status, label } => div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(widgets::target_bar(status, Some(34.0), 4.0, &on))
                    .child(div().ui_small().text_color(widgets::target_tone(status, &on)).child(label))
                    .into_any_element(),
            });
            // What assistive technology hears of the marks.
            let said: Vec<String> = [
                (locked, "doc.locked"),
                (names, "tree.recognises_names"),
                (left_out, "tree.not_exported"),
            ]
            .into_iter()
            .filter(|(is, _)| *is)
            .map(|(_, key)| lang.t(key))
            .collect();
            let comma = if lang == i18n::Lang::Ja { "、" } else { ", " };
            let (id_click, id_middle, id_right, id_menu) = (id.clone(), id.clone(), id.clone(), id.clone());
            let start = indent(depth);
            let mut row = div()
                .id(SharedString::from(format!("tr-{id}")))
                .debug_selector(|| format!("tr-{id}"))
                .role(Role::TreeItem)
                .aria_label(display_title(it, lang))
                .when(!said.is_empty(), |d| d.aria_description(said.join(comma)))
                .aria_selected(selected)
                .when(self.cursor.as_ref() == Some(&id), |d| d.aria_active_descendant())
                .aria_level(depth + 1)
                .when(has_children, |d| d.aria_expanded(expanded))
                .relative()
                .w_full()
                .h(px(ROW_HEIGHT))
                .pl(px(start))
                .pr_2()
                .rounded(px(widgets::CONTROL_RADIUS))
                .when(joins_above, |d| d.rounded_t_none())
                .when(joins_below, |d| d.rounded_b_none())
                .flex()
                .items_center()
                .gap_1p5()
                .ui_list()
                .text_color(on.fg)
                .cursor_pointer()
                .when_some(ground, |d, fill| d.bg(fill))
                // The band crosses the space over a folder too.
                .when_some(ground.filter(|_| joins_above && gap > 0.0), |d, fill| {
                    d.child(div().absolute().left_0().right_0().top(px(-gap)).h(px(gap)).bg(fill))
                })
                .when_some(row_tint.filter(|_| !selected), |d, col| d.bg(col.opacity(0.22)))
                .when(!selected, |d| d.hover(|d| d.bg(c.hover)))
                .when(inked, |d| d.hover(|d| d.bg(c.selected_hover)))
                .when(drop_at == Some(DropAt::Into), |d| d.border_1().border_color(c.accent))
                .when(open, |d| {
                    d.child(
                        div()
                            .debug_selector(|| format!("tree-open-{id}"))
                            .absolute()
                            .left_0()
                            .top(px((ROW_HEIGHT - 16.0) / 2.0))
                            .w(px(2.0))
                            .h(px(16.0))
                            .bg(c.accent),
                    )
                })
                .child(chevron)
                .child(if capturing.contains(&id) {
                    div()
                        .debug_selector(|| format!("tree-capturing-{id}"))
                        .child(Spinner::new().small().color(on.muted))
                        .into_any_element()
                } else {
                    Icon::new(widgets::item_icon(p, it, expanded))
                        .with_size(scale::ICON)
                        .text_color(icon_ink)
                        .into_any_element()
                })
                .child(title)
                .children(memos)
                .when(names, |d| {
                    let label = lang.t("tree.recognises_names");
                    d.child(mark(format!("tree-names-{id}"), AssetIcon::IdCard, label, on.muted))
                })
                .when(left_out, |d| {
                    let label = lang.t("tree.not_exported");
                    d.child(mark(format!("tree-left-out-{id}"), AssetIcon::EyeOff, label, on.muted))
                })
                .when(locked, |d| {
                    d.child(mark(format!("tree-locked-{id}"), AssetIcon::Lock, lang.t("doc.locked"), on.muted))
                })
                .children(badge.map(|b| div().flex_none().child(b)))
                .on_click(cx.listener(move |this, ev, window, cx| this.click(&id_click, ev, window, cx)))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        this.select_only(&id_middle, cx);
                        cx.emit(TreeEvent::OpenInNext(id_middle.clone()));
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        this.focus.focus(window, cx);
                        if !this.selection.contains(&id_right) {
                            this.select_only(&id_right, cx);
                        }
                    }),
                )
                .on_drag(DraggedItems::new(dragged, label), |d: &DraggedItems, _, _, cx| cx.new(|_| d.clone()));
            if let Some(at @ (DropAt::Before | DropAt::After)) = drop_at {
                let line = div().absolute().left(px(start)).right_0().h(px(2.0)).bg(c.accent);
                row = row.child(if at == DropAt::Before { line.top_0() } else { line.bottom_0() });
            }
            if in_trash_top {
                let id_r = id.clone();
                row = row.child(
                    widgets::mini_icon(SharedString::from(format!("restore-{id}")))
                        .text_color(on.muted)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.restore(std::slice::from_ref(&id_r), cx)
                        }))
                        .icon_tip(IconName::Undo2, lang.t("tree.restore")),
                );
            }
            // Keep keyboard focus on the tree while directing Shift+F10
            // to the same menu (and the same row) as a right click.
            if self.cursor.as_ref() == Some(&id) {
                row = row.child(div().absolute().track_focus(&self.menu_target));
            }
            let menu_of = weak.clone();
            let row = row.context_menu(move |menu, window, cx| {
                context_menu(&menu_of, &id_menu, None, menu, window, cx)
            });
            out.push(self.place(id, gap, cx).child(row).into_any_element());
        }
        out
    }

    /// Where a row stands, with the space over it, which takes what is
    /// dropped there to the place before the row.
    fn place(&self, id: ItemId, gap: f32, cx: &Context<Self>) -> Div {
        let (id_move, id_file_move, id_file_drop) = (id.clone(), id.clone(), id.clone());
        div()
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT + gap))
            .pt(px(gap))
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                this.drag_over_row(&id_move, ev, cx)
            }))
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                this.drag_over_row(&id_file_move, ev, cx)
            }))
            .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                match this.drop.clone().filter(|(t, _)| *t == id_file_drop) {
                    Some((_, at)) => this.import_files(&id_file_drop, at, files.paths().to_vec(), cx),
                    None => {
                        this.hover = None;
                        cx.notify();
                    }
                }
            }))
            .on_drop(cx.listener(move |this, d: &DraggedItems, _, cx| {
                match this.drop.clone().filter(|(t, _)| *t == id) {
                    Some((_, at)) => this.drop_on(&id, at, &d.items, cx),
                    None => {
                        this.hover = None;
                        cx.notify();
                    }
                }
            }))
    }

    /// The panel's heading: the folder's name, which is a row of the tree like
    /// those under it, and the buttons for a new document or folder.
    pub(super) fn heading(&mut self, cx: &mut Context<Self>) -> Div {
        let (lang, c) = (cx.lang(), chrome(cx));
        let id = self.root.clone();
        let p = self.project.read(cx).project();
        let name = p.item(&id).map(|it| display_title(it, lang)).unwrap_or_default();
        let selected = self.selection.contains(&id);
        let into = cx.has_active_drag() && self.drop.as_ref().is_some_and(|(d, _)| *d == id);
        // As the heading of what is shown it goes without saying that the
        // folder is chosen, until other rows are chosen with it.
        let chosen = into || selected && self.selection.len() > 1;
        let trash = id == p.manifest().trash;
        let title = match &self.renaming {
            Some(r) if r.item == id => div()
                .flex_1()
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_rename(window, cx)))
                .on_action(|_: &text_input::Enter, _, _| {})
                .child(widgets::input(&r.input).aria_label(lang.t("cmd.tree_rename")))
                .into_any_element(),
            _ => {
                let (click, right, files, dropped, menu) =
                    (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
                let weak = cx.entity().downgrade();
                let label = name.clone();
                div()
                    .id(SharedString::from(format!("tr-{id}")))
                    .debug_selector(|| format!("tr-{id}"))
                    .role(Role::TreeItem)
                    .aria_label(label)
                    .aria_selected(selected)
                    .aria_expanded(true)
                    .when(self.cursor.as_ref() == Some(&id), |d| {
                        d.aria_active_descendant().child(div().absolute().track_focus(&self.menu_target))
                    })
                    .relative()
                    .min_w_0()
                    .px_1()
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .cursor_pointer()
                    .hover(|d| d.bg(if chosen { c.selected_hover } else { c.hover }))
                    .when(chosen, |d| d.bg(c.selected).text_color(c.selected_ink))
                    .child(widgets::bold(div().ui_panel().truncate(), cx).child(name))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.click(&click, ev, window, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.focus.focus(window, cx);
                            this.select_only(&right, cx);
                        }),
                    )
                    .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                        this.drag_over_heading(ev, cx)
                    }))
                    .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                        this.drag_over_heading(ev, cx)
                    }))
                    .on_drop(cx.listener(move |this, d: &ExternalPaths, _, cx| {
                        this.import_files(&files, DropAt::Into, d.paths().to_vec(), cx)
                    }))
                    .on_drop(cx.listener(move |this, d: &DraggedItems, _, cx| {
                        if this.drop.is_some() {
                            this.drop_on(&dropped, DropAt::Into, &d.items, cx)
                        }
                    }))
                    .context_menu(move |m, window, cx| context_menu(&weak, &menu, None, m, window, cx))
                    .into_any_element()
            }
        };
        let tools = div()
            .flex_none()
            .flex()
            .items_center()
            .mr(px(-6.0))
            .child(
                widgets::bar_icon("tree-toggle-filter")
                    .debug_selector(|| "tree-toggle-filter".into())
                    .text_color(if self.filter_visible { c.chosen().accent_text } else { c.muted })
                    .selected(self.filter_visible)
                    .toggled(self.filter_visible)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.filter_visible {
                            this.set_filter("", window, cx);
                            this.escape_filter(window, cx);
                        } else {
                            this.filter_visible = true;
                            this.filter.update(cx, |input, cx| input.focus(window, cx));
                            cx.notify();
                        }
                    }))
                    .icon_tip(AssetIcon::ListFilter, lang.t("tree.filter")),
            )
            .when(!trash, |d| {
                d.child(
                    widgets::bar_icon("tree-new-doc")
                        .debug_selector(|| "tree-new-doc".into())
                        .text_color(c.muted)
                        .on_click(cx.listener(|this, _, window, cx| this.create_here(ItemKind::Text, window, cx)))
                        .icon_key_tip(IconName::Plus, lang.t("item.new_document"), "ruqoku::NewDocument", cx),
                )
                .child(
                    widgets::bar_icon("tree-new-folder")
                        .text_color(c.muted)
                        .on_click(cx.listener(|this, _, window, cx| this.create_here(ItemKind::Folder, window, cx)))
                        .icon_key_tip(
                            Icon::from(AssetIcon::FolderPlus),
                            lang.t("item.new_folder"),
                            "ruqoku::NewFolder",
                            cx,
                        ),
                )
            });
        widgets::panel_head(&c).h(px(self.head)).child(title).child(tools)
    }
}
