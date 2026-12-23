//! What a pane puts in the toolbar of its window: the way back and forward,
//! where it is in the project, and the tools of the view it shows. Panes side
//! by side share one toolbar, which belongs to the active one, and each has a
//! small header with its name.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use ruqoku_editor::Translate;
use ruqoku_editor::actions as ed;

use super::place::ItemMenu;
use super::{DraggedPane, Pane, PaneContent, Viewer, run_in_editor};
use crate::popup::{PopupMenu, PopupMenuItem};
use crate::scale::{self, TypeScale};
use crate::theme::chrome;
use crate::toolbar::fit::{self, Part, Ruler, Turn};
use crate::widgets::{self, IconButton, act};

/// The header of a pane that has others beside it.
pub(super) const HEADER: f32 = 36.0;
/// The accent line under the active one's.
const MARK: f32 = 2.0;

/// What a window puts on its toolbar round what the pane does.
pub(crate) struct Around {
    /// Before the way back and forward.
    pub first: Vec<Part>,
    /// Before the pane's own tools.
    pub readout: Vec<Part>,
    /// After the … menu, at the end.
    pub last: Vec<Part>,
    /// How much of its ink all but the place field is in.
    pub ink: f32,
    /// The menu of an item, where the window has more to offer than the pane.
    pub item_menu: Option<ItemMenu>,
    /// The place field is where what is being dragged can be dropped.
    pub landing: bool,
}

impl Pane {
    /// The pane's part of its window's toolbar, with what the window puts
    /// `around` it. The place field takes the room that the rest leaves it;
    /// where that is too little, the tools give way in their turn, and what
    /// has to go moves into the … menu.
    pub(crate) fn bar(&mut self, around: Around, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ruler = Ruler::new(window, cx);
        let across = window.viewport_size().width.as_f32();
        let room = crate::toolbar::room(window);
        let least = fit::place_least(across);
        let Around { first, readout, last, ink, item_menu, landing } = around;
        let mut parts = first;
        parts.push(self.way_part(cx));
        let before = parts.len();
        parts.extend(readout);
        parts.extend(self.badges(&ruler, cx));
        parts.extend(self.tools(&ruler, window, cx));
        parts.extend(self.view_part(&ruler, cx));
        let after = parts.len();
        parts.extend(last);
        // The … menu, and the gap before the room between the place and the tools.
        let rest = scale::CONTROL.as_f32() + 2.0 * fit::GAP;
        let fitted = fit::fit(parts, room - rest - least);
        let width = (room - rest - fitted.width).clamp(least, fit::place_width(across, self.is_cards()));
        let shown = |part: Option<AnyElement>| part.map(|part| div().flex_none().opacity(ink).child(part));
        let mut parts = fitted.parts.into_iter();
        let start: Vec<Div> = parts.by_ref().take(before).filter_map(shown).collect();
        let tools: Vec<Div> = parts.by_ref().take(after - before).filter_map(shown).collect();
        let end: Vec<Div> = parts.filter_map(shown).collect();
        let menu = self.pane_menu(widgets::bar_icon("pane-menu"), fitted.rows, cx);
        let place = if landing { self.landing(width, cx) } else { self.place(width, &ruler, item_menu, cx) };
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(fit::GAP))
            .children(start)
            .child(place)
            .child(div().flex_1())
            .children(tools)
            .child(widgets::tip("pane-menu", menu, cx.t("pane.menu")).opacity(ink))
            .children(end)
            .into_any_element()
    }

    /// The way back and forward.
    fn way_part(&self, cx: &mut Context<Self>) -> Part {
        let ways = |forward: bool| {
            if forward {
                ("pane-forward", AssetIcon::ArrowRight, "pane.forward", "ruqoku::GoForward")
            } else {
                ("pane-back", AssetIcon::ArrowLeft, "pane.back", "ruqoku::GoBack")
            }
        };
        let open = [self.can_go_back(), self.can_go_forward()];
        let buttons = [false, true].map(|forward| {
            let (id, icon, tip, command) = ways(forward);
            widgets::bar_icon(id)
                .disabled(!open[usize::from(forward)])
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Buttons don't take focus, so the pane takes it.
                    this.focus(window, cx);
                    this.go(forward, window, cx);
                }))
                .icon_key_tip(icon, cx.t(tip), command, cx)
        });
        let pane = cx.entity().downgrade();
        Part::new(2.0 * scale::CONTROL.as_f32(), div().flex().children(buttons)).or_rows(
            Turn::Way,
            move |menu, _, cx| {
                [false, true].into_iter().fold(menu, |menu, forward| {
                    let (_, _, label, command) = ways(forward);
                    menu.item(
                        widgets::menu_item(cx.t(label), command, cx)
                            .disabled(!open[usize::from(forward)])
                            .on_click(act(&pane, move |p, window, cx| {
                                p.focus(window, cx);
                                p.go(forward, window, cx);
                            })),
                    )
                })
            },
        )
    }

    /// Marks that say something about the document itself.
    fn badges(&self, ruler: &Ruler, cx: &mut Context<Self>) -> Vec<Part> {
        let (lang, c) = (cx.lang(), chrome(cx));
        let (read_only, locked) = match self.editor() {
            Some(e) => {
                let b = e.read(cx).caret_source().read(cx).buffer();
                (b.is_read_only(), b.is_locked())
            }
            None => (false, false),
        };
        let mut parts = Vec::new();
        if locked {
            let button = widgets::bar_icon("doc-locked")
                .on_click(cx.listener(|this, _, _, cx| this.unlock(cx)))
                .icon_tip(AssetIcon::Lock, lang.t("doc.unlock_tip"));
            let badge = div().debug_selector(|| "doc-locked".into()).child(button);
            parts.push(Part::new(scale::CONTROL.as_f32(), badge));
        }
        if read_only {
            let label = lang.t("doc.read_only");
            let pane = cx.entity().downgrade();
            let badge = widgets::text_button("doc-read-only", label.clone())
                .debug_selector(|| "doc-read-only".into())
                .ui_small()
                .text_color(c.warning)
                .aria_description(lang.t("doc.rewrite_utf8"))
                .on_click(cx.listener(|this, _, window, cx| {
                    // The badge stands outside the pane; the text takes the keys once it can be edited.
                    this.focus(window, cx);
                    this.confirm_rewrite_utf8(window, cx)
                }));
            parts.push(Part::new(ruler.word(&label), badge).or_rows(Turn::Tool, move |menu, _, cx| {
                menu.item(PopupMenuItem::new(cx.t("doc.rewrite_utf8")).on_click(act(&pane, |p, window, cx| {
                    p.focus(window, cx);
                    p.confirm_rewrite_utf8(window, cx);
                })))
            }));
        }
        // Panes side by side show their locks in their headers.
        if self.locked && !self.can_close {
            let label = lang.t("pane.locked");
            let badge = div().ui_small().text_color(c.accent_text).child(label.clone());
            parts.push(Part::new(ruler.word(&label), badge).or_nothing(Turn::Readout));
        }
        parts
    }

    /// The tools of what the pane shows.
    fn tools(&mut self, ruler: &Ruler, window: &mut Window, cx: &mut Context<Self>) -> Vec<Part> {
        match &self.content {
            PaneContent::Cards { .. } | PaneContent::Outline { .. } => {
                let c = chrome(cx);
                self.board_parts(ruler, &c, cx)
            }
            PaneContent::Compare { view, .. } => {
                let mode = view.read(cx).keyboard_editor(cx).map(|e| e.read(cx).mode());
                mode.map(|m| self.mode_part(m, ruler, cx)).into_iter().collect()
            }
            PaneContent::Viewer { view, .. } => viewer_part(&view.clone(), ruler, window, cx).into_iter().collect(),
            PaneContent::Editor { .. } | PaneContent::Continuous { .. } => match self.editor().cloned() {
                Some(editor) => self.text_parts(&editor, ruler, cx),
                None => Vec::new(),
            },
            PaneContent::Empty => Vec::new(),
        }
    }

    /// How much of the pane its header takes: nothing where it is alone.
    pub(crate) fn header_height(&self) -> Pixels {
        px(if self.can_close && !self.detached { HEADER } else { 0.0 })
    }

    /// The strip over a pane that has others beside it: a grip to move it by,
    /// its name and the buttons that concern it alone.
    pub(super) fn header(&self, cx: &mut Context<Self>) -> Div {
        let (lang, c) = (cx.lang(), chrome(cx));
        let name = self.whereabouts(cx).name;
        let name = if name.is_empty() { lang.t("tree.pane_empty") } else { name };
        let drag = DraggedPane(cx.entity_id());
        let tip = lang.t("pane.drag");
        div()
            .debug_selector(|| "pane-header".into())
            .relative()
            .flex_none()
            .h(px(HEADER))
            .pl_1()
            .pr_1p5()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(c.border)
            .bg(if self.marked { c.bg } else { c.sidebar })
            .child(
                div()
                    .id("pane-grip")
                    .debug_selector(|| "pane-grip".into())
                    .flex_none()
                    .size(scale::MINI)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .text_color(c.faint)
                    .hover(|d| d.bg(c.hover).text_color(c.fg))
                    .cursor_grab()
                    .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
                    .on_drag(drag, |d, _, _, cx| cx.new(|_| *d))
                    .child(Icon::from(AssetIcon::GripVertical).small()),
            )
            .child(
                div()
                    .id("pane-name")
                    .debug_selector(|| "pane-name".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .ui_body()
                    .text_color(if self.marked { c.fg } else { c.muted })
                    .on_drag(drag, |d, _, _, cx| cx.new(|_| *d))
                    .child(name),
            )
            .child(
                widgets::mini_icon("pane-lock")
                    .toggled(self.locked)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_locked(!this.locked, cx);
                        this.focus(window, cx);
                    }))
                    .icon_tip(
                        if self.locked { AssetIcon::Lock } else { AssetIcon::LockOpen },
                        lang.t("pane.lock"),
                    ),
            )
            .child(widgets::tip(
                "pane-more",
                self.pane_menu(widgets::mini_icon("pane-more"), Vec::new(), cx),
                lang.t("pane.menu"),
            ))
            .child(
                widgets::mini_icon("pane-close")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(super::PaneEvent::Close)))
                    .icon_tip(IconName::Close, lang.t("pane.close")),
            )
            .when(self.marked, |d| {
                d.child(div().absolute().left_0().right_0().bottom(px(-1.0)).h(px(MARK)).bg(c.accent))
            })
    }
}

/// The controls of a picture or a PDF, which the viewer draws as one.
fn viewer_part(viewer: &Viewer, ruler: &Ruler, window: &mut Window, cx: &mut Context<Pane>) -> Option<Part> {
    const ICON: f32 = 32.0;
    let focus: FocusHandle = viewer.focus_handle(cx);
    let zoom = move |menu: PopupMenu, fit: &str, cx: &App| {
        menu.item(
            widgets::menu_item(cx.t("book.zoom_in"), "rq_editor::ZoomIn", cx)
                .on_click(run_in_editor(&focus, ed::ZoomIn)),
        )
        .item(
            widgets::menu_item(cx.t("book.zoom_out"), "rq_editor::ZoomOut", cx)
                .on_click(run_in_editor(&focus, ed::ZoomOut)),
        )
        .item(
            widgets::menu_item(cx.t(fit), "rq_editor::ZoomReset", cx).on_click(run_in_editor(&focus, ed::ZoomReset)),
        )
    };
    match viewer {
        Viewer::Image(view) => {
            let controls = view.update(cx, |v, cx| v.header_controls(cx))?;
            // Two steps of the zoom with the level between them, the pair of
            // sizes, two turns and the way out.
            let sizes = ruler.word(&cx.t("image.fit")) + ruler.word(&cx.t("image.actual_size")) + 4.0 * 8.0 + 5.0;
            // Between them, in a wide window, how large the picture is.
            let size = if window.viewport_size().width < px(1180.0) { 0.0 } else { 96.0 };
            let width = 5.0 * ICON + 44.0 + sizes + size + 7.0 * 4.0;
            let view = view.clone();
            Some(Part::new(width, controls).or_rows(Turn::Tool, move |menu, _, cx| {
                let (actual, left, right) = (view.clone(), view.clone(), view.clone());
                zoom(menu, "image.fit", cx)
                    .item(PopupMenuItem::new(cx.t("image.actual_size")).on_click(move |_, _, cx| {
                        actual.update(cx, |v, cx| v.actual_size(cx));
                    }))
                    .separator()
                    .item(PopupMenuItem::new(cx.t("cmd.rotate_image_left")).on_click(move |_, _, cx| {
                        left.update(cx, |v, cx| v.rotate(false, cx));
                    }))
                    .item(PopupMenuItem::new(cx.t("cmd.rotate_image_right")).on_click(move |_, _, cx| {
                        right.update(cx, |v, cx| v.rotate(true, cx));
                    }))
            }))
        }
        Viewer::Pdf(view) => {
            let controls = view.update(cx, |v, cx| v.header_controls(window, cx))?;
            // Seven buttons, with the page before the number of pages and the
            // zoom between them, in three groups.
            let pages = view.read(cx).page_count();
            let field = if pages >= 1000 { 62.0 } else { 48.0 };
            let of = 8.0 + ruler.word(&format!("/ {pages}"));
            let width = 7.0 * ICON + field + of + 44.0 + 2.0 * 9.0 + 11.0 * 2.0;
            let focus = viewer.focus_handle(cx);
            Some(Part::new(width, controls).or_rows(Turn::Tool, move |menu, _, cx| {
                let menu = menu
                    .item(
                        PopupMenuItem::new(cx.t("book.previous")).on_click(run_in_editor(&focus, ed::PageBack)),
                    )
                    .item(PopupMenuItem::new(cx.t("book.next")).on_click(run_in_editor(&focus, ed::PageForward)))
                    .separator();
                zoom(menu, "pdf.fit_width", cx)
            }))
        }
        Viewer::Page(_) => None,
    }
}
