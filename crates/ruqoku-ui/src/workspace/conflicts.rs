use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Escape;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Stateful, Styled, Window, div, px,
};

use ruqoku_core::compare::{self, Comparison};
use ruqoku_core::doc::Document;
use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemId, MANIFEST, Scan, TextKind, WritingMode, display_title};
use ruqoku_core::recovery;
use ruqoku_core::workspace::ComparePresentation;
use ruqoku_editor::actions::InsertTab;
use ruqoku_editor::keymap::context::CHOOSER;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::{ConflictCompare, Workspace};
use crate::actions::ChooserCancel;
use crate::diff_view::{DiffView, Labels};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets::{self, IconButton, Named};

struct Heights {
    in_horizontal_writing: f32,
    in_vertical_writing: f32,
}

const RECOVERY_HEIGHTS: Heights = Heights { in_horizontal_writing: 330.0, in_vertical_writing: 460.0 };

const CONFLICT_HEIGHTS: Heights = Heights { in_horizontal_writing: 430.0, in_vertical_writing: 520.0 };

/// Room for the name of each text, two lines on what is marked in it, and a
/// few of its own.
const LEAST_HEIGHT: f32 = 240.0;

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
        self.all_panes(cx)
            .iter()
            .filter_map(|pane| {
                let e = pane.read(cx).editor()?.read(cx);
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
                } else if q.use_theirs(&path) {
                    self.project.update(cx, |m, _| m.look_again(path));
                } else {
                    self.notices.update(cx, |n, cx| n.error(cx.t("save.tree_conflict"), cx));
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
                let labels = |lang: Lang| Labels {
                    older: lang.t("recovery.on_disk"),
                    newer: lang.t("recovery.recovered"),
                    by_age: true,
                };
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
        let paper = self.project.read(cx).paper.clone();
        cx.new(|cx| {
            DiffView::new(comparison, "", labels, ComparePresentation::SideBySide, mode, 1.0, paper, window, cx)
        })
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
        let title = lang.t("recovery.title");
        let explain = div().flex_none().text_color(c.muted).child(lang.t("recovery.explain"));
        let mut body = dialog_texts("recovery-texts").child(explain);
        let mut foot = None;
        let only = self.recovery.len() == 1;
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
            let answers = answers(
                widgets::button(("recovery-use", i))
                    .primary()
                    .named(lang.t("recovery.use"))
                    .on_click(cx.listener(move |ws, _, window, cx| ws.settle_recovery(i, true, window, cx))),
                widgets::button(("recovery-discard", i))
                    .named(lang.t("recovery.discard"))
                    .on_click(cx.listener(move |ws, _, window, cx| ws.settle_recovery(i, false, window, cx))),
            );
            let heading = div().flex_1().min_w_0().truncate().ui_title().face(Typeface::Serif, cx).child(heading);
            let mut section = div()
                .min_h(px(LEAST_HEIGHT + 36.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(heading)
                        .child(status.flex_none().text_color(c.muted)),
                )
                .child(framed(diff, RECOVERY_HEIGHTS, c, cx));
            // One text is answered at the dialog's foot, where answers stand;
            // of several, each has its own under it.
            if only {
                foot = Some(widgets::footer_bar(c).justify_end().child(answers));
            } else {
                section = section.flex_none().child(answers);
            }
            body = body.child(section);
        }
        // Nothing but an answer closes it, so its header has no button for that.
        let panel = dialog_panel("recovery", title.clone(), &focus, c)
            .on_action(|_: &ChooserCancel, _, _| {})
            .on_action(|_: &Escape, _, _| {})
            .child(widgets::header(c, title, div(), cx))
            .child(body)
            .children(foot);
        Some(
            widgets::centred_modal(
                "recovery-backdrop",
                move |_, window, cx| keep_keyboard_in(&focus, window, cx),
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
                    let labels = |lang: Lang| Labels {
                        older: lang.t("conflict.mine"),
                        newer: lang.t("conflict.theirs"),
                        by_age: false,
                    };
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
        p.item_for_path(path)
            .and_then(|id| p.item(&id).map(|it| display_title(it, cx.lang())))
            .unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    }

    pub fn conflict_dialog(&self) -> Option<(&PathBuf, &Entity<DiffView>)> {
        self.compare.as_ref().map(|c| (&c.path, &c.view))
    }

    pub fn recovery(&self) -> Vec<(&ItemId, &Entity<DiffView>)> {
        self.recovery.iter().map(|(r, d)| (&r.id, d)).collect()
    }

    fn close_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compare = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_compare(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cmp = self.compare.as_ref()?;
        let lang = cx.lang();
        let (mine, theirs) = (cmp.path.clone(), cmp.path.clone());
        let title = lang.t_args("conflict.title", &[("title", &cmp.title)]);
        let status = widgets::readout("conflict-status", cmp.view.read(cx).status(lang), false);
        let explain = div().flex_none().text_color(c.muted).child(lang.t("conflict.explain"));
        let texts = dialog_texts("compare-texts").child(explain).child(framed(&cmp.view, CONFLICT_HEIGHTS, c, cx));
        let answers = answers(
            widgets::button("compare-mine")
                .debug_selector(|| "compare-mine".into())
                .primary()
                .named(lang.t("save.keep_mine"))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.resolve_conflict(mine.clone(), true, cx);
                    ws.restore_focus(window, cx);
                })),
            widgets::button("compare-theirs")
                .debug_selector(|| "compare-theirs".into())
                .named(lang.t("save.use_theirs"))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.resolve_conflict(theirs.clone(), false, cx);
                    ws.restore_focus(window, cx);
                })),
        );
        // Tab goes from the texts to the answers, and only then here.
        let close = widgets::bar_icon("compare-close")
            .tab_index(1)
            .on_click(cx.listener(|ws, _, window, cx| ws.close_conflict(window, cx)))
            .icon_tip(IconName::Close, lang.t("conflict.close"));
        let panel = dialog_panel("compare", title.clone(), &self.compare_focus, c)
            .on_action(cx.listener(|ws, _: &ChooserCancel, window, cx| ws.close_conflict(window, cx)))
            .on_action(cx.listener(|ws, _: &Escape, window, cx| ws.close_conflict(window, cx)))
            .child(widgets::header(c, title, close, cx))
            .child(texts)
            .child(
                widgets::footer_bar(c)
                    .child(status.flex_1().min_w_0().text_color(c.muted))
                    .child(answers.flex_none()),
            );
        Some(
            widgets::centred_modal(
                "compare-backdrop",
                cx.listener(|ws, _, window, cx| ws.close_conflict(window, cx)),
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

/// The two texts in a box as tall as they read well in, or less where the
/// window is short.
fn framed(diff: &Entity<DiffView>, heights: Heights, c: &Chrome, cx: &App) -> Div {
    let height = match diff.read(cx).keyboard_editor().read(cx).mode() {
        WritingMode::Horizontal => heights.in_horizontal_writing,
        WritingMode::Vertical => heights.in_vertical_writing,
    };
    div()
        .h(px(height))
        .min_h(px(LEAST_HEIGHT))
        .rounded(px(widgets::CONTROL_RADIUS - 1.0))
        .border_1()
        .border_color(c.border)
        .overflow_hidden()
        .child(diff.clone())
}

/// The two answers of a dialog at the end of their line, `first` at the very
/// end. Tab comes to `first` first.
fn answers(first: Button, other: Button) -> Div {
    div().flex().flex_row_reverse().gap_2().child(first).child(other)
}

/// What stands between a dialog's header and its foot. The texts in it give
/// way before it scrolls.
fn dialog_texts(id: &'static str) -> Stateful<Div> {
    widgets::dialog_body(id).gap(px(14.0)).line_height(px(24.0))
}

fn keep_keyboard_in(panel: &FocusHandle, window: &mut Window, cx: &mut App) {
    if !panel.contains_focused(window, cx) {
        panel.focus(window, cx);
    }
}

fn tab_leaves_the_text(_: &InsertTab, window: &mut Window, cx: &mut App) {
    window.focus_next(cx);
    cx.stop_propagation();
}

fn dialog_panel(id: &'static str, title: String, focus: &FocusHandle, c: &Chrome) -> Stateful<Div> {
    let keep = focus.clone();
    widgets::dialog(id, title, widgets::DIALOG_WIDE, c)
        .key_context(CHOOSER)
        .track_focus(focus)
        .capture_action(tab_leaves_the_text)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| keep_keyboard_in(&keep, window, cx))
}
