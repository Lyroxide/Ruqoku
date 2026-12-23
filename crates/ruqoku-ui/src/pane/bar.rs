//! What a pane puts in the toolbar of its window: the way back and forward,
//! where it is in the project, and the tools of the view it shows. Panes side
//! by side share one toolbar, which belongs to the active one, and each has a
//! small header with its name.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::input::{self as text_input, Escape};
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, AppContext, Context, Div, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use ruqoku_editor::{Translate, Typeface, Typeset};

use super::{DraggedPane, Pane, PaneContent, Viewer};
use crate::scale::{self, TypeScale};
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

/// The header of a pane that has others beside it.
pub(super) const HEADER: f32 = 36.0;
/// The accent line under the active one's.
const MARK: f32 = 2.0;

pub(crate) struct PaneBar {
    pub nav: AnyElement,
    pub place: AnyElement,
    pub tools: AnyElement,
}

impl Pane {
    pub(crate) fn bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PaneBar {
        let nav = div()
            .flex_none()
            .flex()
            .child(self.nav_button(false, cx))
            .child(self.nav_button(true, cx))
            .into_any_element();
        PaneBar { nav, place: self.place(cx), tools: self.tools(window, cx) }
    }

    fn nav_button(&self, forward: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, icon, tip, command, enabled) = if forward {
            ("pane-forward", AssetIcon::ArrowRight, "pane.forward", "ruqoku::GoForward", self.can_go_forward())
        } else {
            ("pane-back", AssetIcon::ArrowLeft, "pane.back", "ruqoku::GoBack", self.can_go_back())
        };
        widgets::bar_icon(id)
            .disabled(!enabled)
            .on_click(cx.listener(move |this, _, window, cx| {
                // Buttons don't take focus, so the pane takes it.
                this.focus(window, cx);
                this.go(forward, window, cx);
            }))
            .icon_key_tip(icon, cx.t(tip), command, cx)
    }

    /// Where the pane is, and the way to anywhere else, in one field: the
    /// chapter's name goes up to the chapter, the rest opens the list of titles.
    fn place(&self, cx: &mut Context<Self>) -> AnyElement {
        let (lang, c) = (cx.lang(), chrome(cx));
        if let Some(t) = &self.title_edit {
            return div()
                .flex_1()
                .max_w(px(420.0))
                // Enter and Esc end the edit, and go no further.
                .on_action(|_: &text_input::Enter, _, _| {})
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_title(window, cx)))
                .child(widgets::input(&t.input).aria_label(lang.t("cmd.tree_rename")))
                .into_any_element();
        }
        let (ancestors, name) = self.crumb_path(cx);
        let name = if name.is_empty() { lang.t("tree.pane_empty") } else { name };
        // The top-level folder is on the spine already.
        let ups = ancestors.into_iter().skip(1).enumerate().map(|(i, (id, title))| {
            let selector = format!("pane-ancestor-{i}");
            div()
                .flex_none()
                .max_w(px(200.0))
                .flex()
                .items_center()
                .text_color(c.muted)
                .child(
                    div()
                        .id(SharedString::from(format!("crumb-{id}")))
                        .debug_selector(move || selector.clone())
                        .role(Role::Button)
                        .aria_label(title.clone())
                        .cursor_pointer()
                        .h(px(26.0))
                        .px_1()
                        .flex()
                        .items_center()
                        .rounded(px(3.0))
                        .hover(|d| d.bg(c.hover).text_color(c.fg))
                        .child(div().truncate().child(title))
                        .on_click(cx.listener(move |this, _, window, cx| this.click_crumb(&id, window, cx))),
                )
                .child(div().flex_none().px(px(2.0)).text_color(c.faint).child("・"))
        });
        let ups: Vec<_> = ups.collect();
        let here = div()
            .id("pane-title")
            .debug_selector(|| "pane-title".into())
            .role(Role::Button)
            .aria_label(name.clone())
            .aria_description(lang.t("cmd.quick_open"))
            .cursor_pointer()
            .flex_1()
            .min_w_0()
            .h(px(26.0))
            .px_1()
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(3.0))
            .hover(|d| d.bg(c.hover))
            .child(div().flex_1().min_w_0().truncate().ui_title().face(Typeface::Serif, cx).child(name))
            .child(Icon::from(AssetIcon::ChevronDown).small().text_color(c.muted))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::QuickOpen), cx));
        div()
            .debug_selector(|| "pane-path".into())
            .flex_1()
            .min_w(px(180.0))
            .max_w(px(420.0))
            .h(scale::CONTROL)
            .pl_2()
            .pr(px(5.0))
            .ml(px(2.0))
            .flex()
            .items_center()
            .rounded(px(3.0))
            .bg(c.track)
            .ui_body()
            .children(ups)
            .child(here)
            .into_any_element()
    }

    /// Marks that say something about the document itself.
    fn badges(&self, cx: &mut Context<Self>) -> Div {
        let (lang, c) = (cx.lang(), chrome(cx));
        let (read_only, locked) = match self.editor() {
            Some(e) => {
                let b = e.read(cx).caret_source().read(cx).buffer();
                (b.is_read_only(), b.is_locked())
            }
            None => (false, false),
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .when(locked, |d| {
                d.child(div().flex_none().debug_selector(|| "doc-locked".into()).child(
                    widgets::bar_icon("doc-locked")
                        .on_click(cx.listener(|this, _, _, cx| this.unlock(cx)))
                        .icon_tip(AssetIcon::Lock, lang.t("doc.unlock_tip")),
                ))
            })
            .when(read_only, |d| {
                d.child(
                    widgets::text_button("doc-read-only", lang.t("doc.read_only"))
                        .debug_selector(|| "doc-read-only".into())
                        .ui_small()
                        .text_color(c.warning)
                        .aria_description(lang.t("doc.rewrite_utf8"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            // The badge stands outside the pane; the text takes the keys once it can be edited.
                            this.focus(window, cx);
                            this.confirm_rewrite_utf8(window, cx)
                        })),
                )
            })
            .when(self.locked, |d| {
                d.child(div().ui_small().text_color(c.accent_text).child(lang.t("pane.locked")))
            })
    }

    fn tools(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        let lang = cx.lang();
        let row = div().flex_none().flex().items_center().gap(px(5.0)).child(self.badges(cx));
        let row = match &self.content {
            PaneContent::Cards { view, .. } => {
                let controls = self.cards_controls(view.clone(), &c, cx);
                row.child(controls).child(self.board_filter_button(cx))
            }
            PaneContent::Outline { view, .. } => {
                let controls = self.outline_controls(view.clone(), cx);
                row.child(controls).child(self.board_filter_button(cx))
            }
            PaneContent::Compare { view, .. } => {
                let mode = view.read(cx).keyboard_editor(cx).map(|e| e.read(cx).mode());
                row.children(mode.map(|m| self.mode_button(m, cx)))
            }
            PaneContent::Viewer { view, .. } => {
                let controls = match view.clone() {
                    Viewer::Image(v) => v.update(cx, |v, cx| v.header_controls(cx)),
                    Viewer::Pdf(v) => v.update(cx, |v, cx| v.header_controls(window, cx)),
                    Viewer::Page(_) => None,
                };
                row.children(controls)
            }
            PaneContent::Editor { .. } | PaneContent::Continuous { .. } => match self.editor().cloned() {
                Some(editor) => {
                    let (mode, fixed) = (editor.read(cx).mode(), editor.read(cx).mode_locked());
                    row.child(self.mode_button(mode, cx)).when(!self.is_continuous(), |d| {
                        d.child(
                            widgets::bar_icon("mode-lock")
                                .selected(fixed)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.focus(window, cx);
                                    this.toggle_mode_lock(cx);
                                }))
                                .icon_key_tip(
                                    if fixed { AssetIcon::Lock } else { AssetIcon::LockOpen },
                                    lang.t("cmd.toggle_mode_lock"),
                                    "ruqoku::ToggleModeLock",
                                    cx,
                                ),
                        )
                    })
                }
                None => row,
            },
            PaneContent::Empty => row,
        };
        let viewer = matches!(self.content, PaneContent::Viewer { .. } | PaneContent::Empty);
        row.when(!viewer, |d| d.child(self.view_switch(cx))).child(self.pane_menu(cx)).into_any_element()
    }

    /// The strip over a pane that has others beside it: a grip to move it by,
    /// its name and the buttons that concern it alone.
    pub(super) fn header(&self, cx: &mut Context<Self>) -> Div {
        let (lang, c) = (cx.lang(), chrome(cx));
        let (_, name) = self.crumb_path(cx);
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
