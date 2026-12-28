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
use ruqoku_core::project::{
    COMMENTS_FILE, ConflictError, ConflictVersion, ItemId, MANIFEST, ReadError, Scan, TextKind, WritingMode,
    decode_text, display_title,
};
use ruqoku_core::recovery::{self, RecoveredText, Resolution};
use ruqoku_core::workspace::ComparePresentation;
use ruqoku_editor::actions::InsertTab;
use ruqoku_editor::keymap::context::CHOOSER;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::Workspace;
use crate::actions::{ChooserCancel, ShowProofread};
use crate::diff_view::{DiffView, Labels};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets::{self, IconButton, Named};

pub(super) struct RecoveryCompare {
    text: RecoveredText,
    view: Entity<DiffView>,
    notice: Option<String>,
}

pub(super) struct ConflictCompare {
    path: PathBuf,
    title: String,
    version: ConflictVersion,
    kind: Option<TextKind>,
    refreshed: bool,
    view: Entity<DiffView>,
}

struct Heights {
    in_horizontal_writing: f32,
    in_vertical_writing: f32,
}

const RECOVERY_HEIGHTS: Heights = Heights { in_horizontal_writing: 330.0, in_vertical_writing: 460.0 };

const CONFLICT_HEIGHTS: Heights = Heights { in_horizontal_writing: 430.0, in_vertical_writing: 520.0 };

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
        let editing = self.uncommitted_inputs(cx);
        let note = self.inspector.read(cx).editing_note().cloned();
        let repairs = self.project.update(cx, |m, cx| m.apply_scan(scan, &editing, note.as_ref(), cx));
        self.rescan_report(&repairs, cx);
        cx.notify();
    }

    fn uncommitted_inputs(&self, cx: &App) -> HashSet<(ItemId, TextKind)> {
        self.all_panes(cx)
            .iter()
            .filter_map(|pane| {
                let pane = pane.read(cx);
                if let Some(board) = pane.cards() {
                    return board.read(cx).dirty_synopsis(cx).map(|id| (id.clone(), TextKind::Synopsis));
                }
                let e = pane.editor()?.read(cx);
                e.is_composing().then(|| (e.caret_source().read(cx).item().clone(), TextKind::Body))
            })
            .collect()
    }

    pub fn resolve_conflict(&mut self, path: PathBuf, keep_mine: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.compare.as_ref().filter(|c| c.path == path).map(|c| &c.version);
        let result = self.project.update(cx, |m, cx| m.settle_conflict(path.clone(), keep_mine, shown, cx));
        if shown.is_some() {
            self.close_conflict(window, cx);
        }
        let message = match result {
            Ok(()) => {
                if self.queue(cx).conflicts().is_empty() {
                    self.notices.update(cx, |n, cx| n.clear_conflict(cx));
                }
                return cx.notify();
            }
            Err(ConflictError::Changed) => return self.show_comparison(path, true, window, cx),
            Err(ConflictError::Read(e)) => e.message(cx.lang()),
            Err(ConflictError::CannotLoad) => cx.t("conflict.cannot_load"),
            Err(ConflictError::WouldLoseFiles) => cx.t("save.tree_conflict"),
        };
        self.notices.update(cx, |n, cx| n.conflict(message, true, cx));
    }

    pub(super) fn offer_recovered(&mut self, refresh: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.project.read(cx).project().root().to_path_buf();
        let current = refresh.and_then(|i| self.recovery.get(i));
        let replacing = current.map(|c| c.view.clone());
        let only = current.map(|c| (c.text.id.clone(), c.text.kind));
        let found = cx.background_spawn(async move {
            recovery::pending(&root)
                .into_iter()
                .filter(|r| only.as_ref().is_none_or(|(id, kind)| *id == r.id && *kind == r.kind))
                .map(|r| {
                    let read = reader_for(r.kind);
                    let comparison = compare::diff(&read(r.on_disk.as_deref().unwrap_or_default()), &read(&r.text));
                    (r, Arc::new(comparison))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |ws, cx| {
            let found = found.await;
            let _ = ws.update_in(cx, |ws, window, cx| {
                let at = match &replacing {
                    Some(old) => {
                        let Some(i) = ws.recovery.iter().position(|c| c.view == *old) else { return };
                        ws.recovery.remove(i);
                        i
                    }
                    None if found.is_empty() => return,
                    None => 0,
                };
                for (i, (text, comparison)) in found.into_iter().enumerate() {
                    let unavailable = text.on_disk.is_none();
                    let labels = move |lang: Lang| Labels {
                        older: lang.t(if unavailable { "recovery.unavailable" } else { "recovery.on_disk" }),
                        newer: lang.t("recovery.recovered"),
                        by_age: false,
                    };
                    let view = ws.dialog_diff(comparison, labels, window, cx);
                    let notice = if unavailable {
                        Some(cx.t("recovery.read_failed"))
                    } else {
                        replacing.is_some().then(|| cx.t("conflict.changed"))
                    };
                    ws.recovery.insert(at + i, RecoveryCompare { text, view, notice });
                }
                ws.focus_recovery(at, window, cx);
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
        let Some(entry) = self.recovery.get_mut(i) else { return };
        let r = &entry.text;
        match self.project.read(cx).project().resolve_recovery(r, use_it) {
            Ok(Resolution::Changed) => return self.offer_recovered(Some(i), window, cx),
            Ok(Resolution::Busy) => {
                entry.notice = Some(cx.t("recovery.busy"));
                return cx.notify();
            }
            Err(error) => {
                entry.notice = Some(error.message(cx.lang()));
                return cx.notify();
            }
            Ok(Resolution::Used(text)) => {
                self.project.update(cx, |m, cx| m.apply_texts(&[(r.id.clone(), r.kind, text)], cx));
            }
            Ok(Resolution::Discarded) => {}
        }
        self.dismiss_recovery(i, window, cx);
    }

    fn dismiss_recovery(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.recovery.remove(i);
        self.focus_recovery(i, window, cx);
    }

    fn focus_recovery(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.recovery.get(i).or(self.recovery.last()).map(|c| c.view.read(cx).focus_handle(cx));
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
        let mut explain = lang.t("recovery.explain");
        if self.recovery.iter().any(|c| c.text.kind == TextKind::Body) {
            explain.push_str(&lang.t("recovery.snapshot"));
        }
        if self.recovery.iter().any(|c| c.text.kind != TextKind::Body) {
            explain.push_str(&lang.t("recovery.original"));
        }
        let explain = div().flex_none().text_color(c.muted).child(explain);
        let mut body = dialog_texts("recovery-texts").child(explain);
        let mut foot = None;
        let only = self.recovery.len() == 1;
        for (i, RecoveryCompare { text: r, view: diff, notice }) in self.recovery.iter().enumerate() {
            let p = self.project.read(cx).project();
            let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
            let heading = text_title(title, r.kind, lang);
            let status = widgets::readout(("recovery-status", i), diff.read(cx).status(lang), false);
            let mut answers = answers(
                widgets::button(("recovery-use", i))
                    .primary()
                    .named(lang.t("recovery.use"))
                    .on_click(cx.listener(move |ws, _, window, cx| ws.settle_recovery(i, true, window, cx))),
                widgets::button(("recovery-discard", i))
                    .named(lang.t("recovery.discard"))
                    .on_click(cx.listener(move |ws, _, window, cx| ws.settle_recovery(i, false, window, cx))),
            );
            if notice.is_some() {
                answers = answers.flex_wrap().child(
                    widgets::button(("recovery-later", i))
                        .named(lang.t("recovery.later"))
                        .on_click(cx.listener(move |ws, _, window, cx| ws.dismiss_recovery(i, window, cx))),
                );
            }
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
                .children(notice.iter().cloned())
                .child(framed(diff, RECOVERY_HEIGHTS, c, cx));
            if only {
                foot = Some(widgets::footer_bar(c).justify_end().child(answers));
            } else {
                section = section.flex_none().child(answers);
            }
            body = body.child(section);
        }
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
        self.show_comparison(path, false, window, cx);
    }

    fn show_comparison(&mut self, path: PathBuf, refreshed: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(mine) = self.queue(cx).pending(&path) else { return };
        let root = self.project.read(cx).project().root().to_owned();
        let (title, kind) = self.conflict_title(&path, cx);
        let p = path.clone();
        let compared = cx.background_spawn(async move {
            let (version, pair) = ConflictVersion::read(&root, &p, mine)?;
            let [mine, theirs] = pair.map(|bytes| match kind {
                Some(kind) => reader_for(kind)(&decode_text(kind, bytes)),
                None => plain_lines(&String::from_utf8_lossy(&bytes)),
            });
            Ok::<_, ReadError>((version, Arc::new(compare::diff(&mine, &theirs))))
        });
        cx.spawn_in(window, async move |ws, cx| {
            let comparison = compared.await;
            let _ = ws.update_in(cx, |ws, window, cx| {
                if ws.queue(cx).conflicts().contains(&path) {
                    let (version, comparison) = match comparison {
                        Ok(d) => d,
                        Err(e) => {
                            ws.notices.update(cx, |n, cx| n.conflict(e.message(cx.lang()), true, cx));
                            return;
                        }
                    };
                    let labels = |lang: Lang| Labels {
                        older: lang.t("conflict.mine"),
                        newer: lang.t("conflict.theirs"),
                        by_age: false,
                    };
                    let view = ws.dialog_diff(comparison, labels, window, cx);
                    view.read(cx).focus_handle(cx).focus(window, cx);
                    ws.compare = Some(ConflictCompare { path, title, version, kind, refreshed, view });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn conflict_title(&self, path: &std::path::Path, cx: &App) -> (String, Option<TextKind>) {
        let p = self.project.read(cx).project();
        if path == p.root().join(MANIFEST) {
            return (p.manifest().title.clone(), None);
        }
        let Some(item) = p.item_for_path(path).and_then(|id| p.item(&id)) else {
            return (path.file_name().unwrap_or_default().to_string_lossy().into_owned(), None);
        };
        let lang = cx.lang();
        let title = display_title(item, lang);
        let kind = TextKind::ALL.into_iter().find(|&kind| p.content_path(&item.id, kind) == path);
        let heading = match kind {
            Some(kind) => text_title(title, kind, lang),
            None if path.ends_with(COMMENTS_FILE) => {
                lang.t_args("recovery.item_kind", &[("title", &title), ("kind", &lang.t("inspector.comments"))])
            }
            None => title,
        };
        (heading, kind)
    }

    pub fn conflict_dialog(&self) -> Option<(&PathBuf, &Entity<DiffView>)> {
        self.compare.as_ref().map(|c| (&c.path, &c.view))
    }

    pub fn recovery(&self) -> Vec<(&ItemId, &Entity<DiffView>)> {
        self.recovery.iter().map(|c| (&c.text.id, &c.view)).collect()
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
        let mut explain = div().flex_none().text_color(c.muted);
        if cmp.refreshed {
            explain = explain.child(div().text_color(c.fg).child(lang.t("conflict.changed")));
        }
        let explain = explain.child(lang.t(if cmp.kind == Some(TextKind::Body) {
            "conflict.snapshot"
        } else {
            "conflict.original"
        }));
        let texts = dialog_texts("compare-texts").child(explain).child(framed(&cmp.view, CONFLICT_HEIGHTS, c, cx));
        let answers = answers(
            widgets::button("compare-mine")
                .debug_selector(|| "compare-mine".into())
                .primary()
                .named(lang.t("save.keep_mine"))
                .on_click(cx.listener(move |ws, _, window, cx| ws.resolve_conflict(mine.clone(), true, window, cx))),
            widgets::button("compare-theirs")
                .debug_selector(|| "compare-theirs".into())
                .named(lang.t("save.use_theirs"))
                .on_click(cx.listener(move |ws, _, window, cx| ws.resolve_conflict(theirs.clone(), false, window, cx))),
        );
        let close = widgets::bar_icon("compare-close")
            .tab_index(1)
            .on_click(cx.listener(|ws, _, window, cx| ws.close_conflict(window, cx)))
            .icon_tip(IconName::Close, lang.t("common.close"));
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

fn text_title(title: String, kind: TextKind, lang: Lang) -> String {
    let label = match kind {
        TextKind::Body => return title,
        TextKind::Synopsis => "inspector.synopsis",
        TextKind::Notes => "inspector.notes",
    };
    lang.t_args("recovery.item_kind", &[("title", &title), ("kind", &lang.t(label))])
}

fn reader_for(kind: TextKind) -> fn(&str) -> Document {
    match kind {
        TextKind::Body => notation::read_document,
        TextKind::Synopsis | TextKind::Notes => plain_lines,
    }
}

fn plain_lines(text: &str) -> Document {
    Document::from_plain(&notation::document_text(text))
}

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

fn answers(first: Button, other: Button) -> Div {
    div().flex().flex_row_reverse().gap_2().child(first).child(other)
}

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

fn f7_stays_in_the_dialog(_: &ShowProofread, _: &mut Window, _: &mut App) {}

fn dialog_panel(id: &'static str, title: String, focus: &FocusHandle, c: &Chrome) -> Stateful<Div> {
    let keep = focus.clone();
    widgets::dialog(id, title, widgets::DIALOG_WIDE, c)
        .key_context(CHOOSER)
        .track_focus(focus)
        .capture_action(tab_leaves_the_text)
        .on_action(f7_stays_in_the_dialog)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| keep_keyboard_in(&keep, window, cx))
}
