use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Escape;
use gpui_kit::component::Sizable;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, px,
};

use ruqoku_core::compare::{self, Comparison};
use ruqoku_core::doc::Document;
use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemId, MANIFEST, Scan, TextKind, WritingMode, display_title};
use ruqoku_core::recovery;
use ruqoku_core::workspace::ComparePresentation;
use ruqoku_editor::Translate;
use ruqoku_editor::actions::InsertTab;
use ruqoku_editor::keymap::context::CHOOSER;

use super::{ConflictCompare, Workspace};
use crate::actions::ChooserCancel;
use crate::diff_view::{DiffView, Labels};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets;

struct Heights {
    in_horizontal_writing: f32,
    in_vertical_writing: f32,
}

const RECOVERY_HEIGHTS: Heights = Heights { in_horizontal_writing: 280.0, in_vertical_writing: 460.0 };

const CONFLICT_HEIGHTS: Heights = Heights { in_horizontal_writing: 400.0, in_vertical_writing: 520.0 };

impl Workspace {
    pub(super) fn check_outside(&mut self, cx: &mut Context<Self>) {
        let Some((scanner, batch)) = self.project.update(cx, |m, _| m.take_batch()) else { return };
        let scan = cx.background_spawn(async move { scanner.scan(&batch) });
        cx.spawn(async move |ws, cx| {
            let scan = scan.await;
            let _ = ws.update(cx, |ws, cx| ws.outside_changed(scan, cx));
        })
        .detach();
    }

    pub fn outside_changed(&mut self, scan: Scan, cx: &mut Context<Self>) {
        let composing = self.composing(cx);
        let repairs = self.project.update(cx, |m, cx| m.apply_scan(scan, &composing, cx));
        self.rescan_report(&repairs, cx);
        cx.notify();
    }

    fn composing(&self, cx: &App) -> HashSet<ItemId> {
        self.layout
            .panes()
            .iter()
            .filter_map(|s| {
                let e = s.pane.read(cx).editor()?.read(cx);
                e.is_composing().then(|| e.caret_source().read(cx).item().clone())
            })
            .collect()
    }

    pub fn resolve_conflict(&mut self, path: PathBuf, keep_mine: bool, cx: &mut Context<Self>) {
        if self.compare.as_ref().is_some_and(|c| c.path == path) {
            self.compare = None;
        }
        match self.project.read(cx).project().text_at(&path) {
            Some((id, kind)) => {
                self.project.update(cx, |m, cx| {
                    if let Some(t) = m.project().resolve_conflict(&id, kind, keep_mine) {
                        m.apply_texts(&[(id, kind, t)], cx);
                    }
                });
            }
            None => {
                let q = self.queue(cx);
                if keep_mine {
                    q.keep_mine(&path)
                } else {
                    q.use_theirs(&path);
                    self.project.update(cx, |m, _| m.look_again(path));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn offer_recovered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.project.read(cx).project().root().to_path_buf();
        let found = cx.background_spawn(async move {
            let compared = |r: recovery::RecoveredText| {
                let read = reader_for(r.kind);
                let comparison = Arc::new(compare::diff(&read(&r.on_disk), &read(&r.text)));
                (r, comparison)
            };
            recovery::pending(&root).into_iter().map(compared).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |ws, cx| {
            let found = found.await;
            let _ = ws.update_in(cx, |ws, window, cx| {
                let labels =
                    |lang: Lang| Labels { older: lang.t("recovery.on_disk"), newer: lang.t("recovery.recovered") };
                let shown: Vec<_> = found
                    .into_iter()
                    .map(|(r, comparison)| (r, ws.dialog_diff(comparison, labels, window, cx)))
                    .collect();
                if let Some((_, first)) = shown.first() {
                    first.read(cx).focus_handle(cx).focus(window, cx);
                }
                ws.recovery = shown;
                cx.notify();
            });
        })
        .detach();
    }

    fn dialog_diff(
        &self,
        comparison: Arc<Comparison>,
        labels: impl Fn(Lang) -> Labels + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DiffView> {
        let mode = self.project.read(cx).project().manifest().default_mode;
        let untitled = "";
        cx.new(|cx| DiffView::new(comparison, untitled, labels, ComparePresentation::SideBySide, mode, 1.0, window, cx))
    }

    fn settle_recovery(&mut self, i: usize, use_it: bool, window: &mut Window, cx: &mut Context<Self>) {
        if i >= self.recovery.len() {
            return;
        }
        let (r, _) = self.recovery.remove(i);
        if use_it {
            self.project.update(cx, |m, cx| {
                let t = m.project().use_recovered(&r);
                m.apply_texts(&[(r.id.clone(), r.kind, t)], cx);
            });
        } else if let Err(e) = recovery::discard(&r) {
            tracing::warn!(error = %e, "could not remove a recovery file");
        }
        let next = self.recovery.get(i).or(self.recovery.last()).map(|(_, d)| d.read(cx).focus_handle(cx));
        match next {
            Some(f) => f.focus(window, cx),
            None => self.restore_focus(window, cx),
        }
        cx.notify();
    }

    pub(super) fn render_recovery(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.recovery.is_empty() {
            return None;
        }
        let focus = self.recovery_focus.clone();
        let lang = cx.lang();
        let mut list = div().flex().flex_col().gap_4();
        for (i, (r, diff)) in self.recovery.iter().enumerate() {
            let p = self.project.read(cx).project();
            let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
            let heading = match r.kind {
                TextKind::Body => title,
                TextKind::Synopsis => {
                    let kind = lang.t("inspector.synopsis");
                    lang.t_args("recovery.item_kind", &[("title", &title), ("kind", &kind)])
                }
                TextKind::Notes => {
                    let kind = lang.t("inspector.notes");
                    lang.t_args("recovery.item_kind", &[("title", &title), ("kind", &kind)])
                }
            };
            let status = widgets::readout(("recovery-status", i), diff.read(cx).status(lang), false);
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(heading))
                            .child(status.flex_none().ui_small().text_color(c.muted)),
                    )
                    .child(framed(diff, RECOVERY_HEIGHTS, c, cx))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                widgets::button(("recovery-use", i))
                                    .primary()
                                    .small()
                                    .label(lang.t("recovery.use"))
                                    .on_click(cx.listener(move |ws, _, window, cx| {
                                        ws.settle_recovery(i, true, window, cx)
                                    })),
                            )
                            .child(
                                widgets::button(("recovery-discard", i))
                                    .ghost()
                                    .small()
                                    .label(lang.t("recovery.discard"))
                                    .on_click(cx.listener(move |ws, _, window, cx| {
                                        ws.settle_recovery(i, false, window, cx)
                                    })),
                            ),
                    ),
            );
        }
        let body = div().ui_heading().child(lang.t("recovery.title"));
        let explain = div().ui_body().text_color(c.muted).child(lang.t("recovery.explain"));
        let focus_panel = focus.clone();
        let focus_backdrop = focus.clone();
        let panel = dialog_panel("recovery", c, body, explain, list.into_any_element())
            .key_context(CHOOSER)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| keep_keyboard_in(&focus_panel, window, cx))
            .on_action(|_: &ChooserCancel, _, _| {})
            .on_action(|_: &Escape, _, _| {});
        Some(
            widgets::modal(
                "recovery-backdrop",
                widgets::MODAL_TOP,
                true,
                true,
                move |_, window, cx| keep_keyboard_in(&focus_backdrop, window, cx),
                panel,
            )
            .into_any_element(),
        )
    }

    pub fn open_compare(&mut self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let mine = self.queue(cx).pending_bytes(&path).unwrap_or_default();
        let title = self.conflict_title(&path, cx);
        let read: fn(&str) -> Document = match self.project.read(cx).project().text_at(&path) {
            Some((_, kind)) => reader_for(kind),
            None => plain_lines,
        };
        let p = path.clone();
        let compared = cx.background_spawn(async move {
            let theirs = std::fs::read(&p).unwrap_or_default();
            let [mine, theirs] = [mine, theirs].map(|bytes| read(&String::from_utf8_lossy(&bytes)));
            Arc::new(compare::diff(&mine, &theirs))
        });
        cx.spawn_in(window, async move |ws, cx| {
            let comparison = compared.await;
            let _ = ws.update_in(cx, |ws, window, cx| {
                if ws.queue(cx).conflicts().contains(&path) {
                    let labels =
                        |lang: Lang| Labels { older: lang.t("conflict.mine"), newer: lang.t("conflict.theirs") };
                    let view = ws.dialog_diff(comparison, labels, window, cx);
                    view.read(cx).focus_handle(cx).focus(window, cx);
                    ws.compare = Some(ConflictCompare { path, title, view });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn conflict_title(&self, path: &std::path::Path, cx: &App) -> String {
        let p = self.project.read(cx).project();
        if path == p.root().join(MANIFEST) {
            return p.manifest().title.clone();
        }
        let item = path.strip_prefix(p.root().join("items")).ok().and_then(|rel| rel.iter().next());
        item.and_then(|n| ItemId::parse(&n.to_string_lossy()))
            .and_then(|id| p.item(&id).map(|it| display_title(it, cx.lang())))
            .unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    }

    pub fn conflict_dialog(&self) -> Option<(&PathBuf, &Entity<DiffView>)> {
        self.compare.as_ref().map(|c| (&c.path, &c.view))
    }

    pub fn recovery(&self) -> Vec<(&ItemId, &Entity<DiffView>)> {
        self.recovery.iter().map(|(r, d)| (&r.id, d)).collect()
    }

    pub(super) fn render_compare(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cmp = self.compare.as_ref()?;
        let lang = cx.lang();
        let (mine, theirs) = (cmp.path.clone(), cmp.path.clone());
        let title = cmp.title.clone();
        let status = widgets::readout("conflict-status", cmp.view.read(cx).status(lang), false);
        let diff_view = framed(&cmp.view, CONFLICT_HEIGHTS, c, cx);
        let focus = self.compare_focus.clone();
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                widgets::button("compare-mine")
                    .primary()
                    .small()
                    .label(lang.t("save.keep_mine"))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.resolve_conflict(mine.clone(), true, cx);
                        ws.restore_focus(window, cx);
                    })),
            )
            .child(
                widgets::button("compare-theirs")
                    .small()
                    .label(lang.t("save.use_theirs"))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.resolve_conflict(theirs.clone(), false, cx);
                        ws.restore_focus(window, cx);
                    })),
            )
            .child(div().flex_1())
            .child(widgets::button("compare-close").ghost().small().label(lang.t("conflict.close")).on_click(cx.listener(
                |ws, _, window, cx| {
                    ws.compare = None;
                    ws.restore_focus(window, cx);
                    cx.notify();
                },
            )));
        let content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(status.ui_small().text_color(c.muted))
            .child(diff_view)
            .child(buttons);
        let head = div().ui_heading().child(lang.t_args("conflict.title", &[("title", &title)]));
        let explain = div().ui_body().text_color(c.muted).child(lang.t("conflict.explain"));
        let focus_panel = focus.clone();
        let panel = dialog_panel("compare", c, head, explain, content.into_any_element())
            .key_context(CHOOSER)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| keep_keyboard_in(&focus_panel, window, cx))
            .on_action(cx.listener(|ws, _: &ChooserCancel, window, cx| {
                ws.compare = None;
                ws.restore_focus(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|ws, _: &Escape, window, cx| {
                ws.compare = None;
                ws.restore_focus(window, cx);
                cx.notify();
            }));
        Some(
            widgets::modal(
                "compare-backdrop",
                widgets::MODAL_TOP,
                true,
                true,
                cx.listener(|ws, _, window, cx| {
                    ws.compare = None;
                    ws.restore_focus(window, cx);
                    cx.notify();
                }),
                panel,
            )
            .into_any_element(),
        )
    }
}

fn reader_for(kind: TextKind) -> fn(&str) -> Document {
    match kind {
        TextKind::Body => notation::read_document,
        TextKind::Synopsis | TextKind::Notes => plain_lines,
    }
}

fn plain_lines(text: &str) -> Document {
    let text = notation::normalize_line_endings(text);
    Document::from_plain(text.strip_suffix('\n').unwrap_or(&text))
}

fn framed(diff: &Entity<DiffView>, heights: Heights, c: &Chrome, cx: &App) -> gpui_kit::Div {
    let height = match diff.read(cx).keyboard_editor().read(cx).mode() {
        WritingMode::Horizontal => heights.in_horizontal_writing,
        WritingMode::Vertical => heights.in_vertical_writing,
    };
    div().flex_none().h(px(height)).rounded_md().border_1().border_color(c.border).overflow_hidden().child(diff.clone())
}

fn keep_keyboard_in(panel: &gpui_kit::FocusHandle, window: &mut Window, cx: &mut App) {
    if !panel.contains_focused(window, cx) {
        panel.focus(window, cx);
    }
}

fn tab_leaves_the_text(_: &InsertTab, window: &mut Window, cx: &mut App) {
    window.focus_next(cx);
    cx.stop_propagation();
}

fn dialog_panel(
    id: &'static str,
    c: &Chrome,
    head: gpui_kit::Div,
    explain: gpui_kit::Div,
    content: AnyElement,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .debug_selector(|| id.to_string())
        .occlude()
        .w(px(880.0))
        .max_w(gpui_kit::relative(0.94))
        .max_h(gpui_kit::relative(0.9))
        .overflow_y_scroll()
        .p_4()
        .rounded_lg()
        .bg(c.bg)
        .border_1()
        .border_color(c.border)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap_3()
        .capture_action(tab_leaves_the_text)
        .child(head)
        .child(explain)
        .child(content)
}
