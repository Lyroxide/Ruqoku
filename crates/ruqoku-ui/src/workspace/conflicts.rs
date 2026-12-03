use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Escape;
use gpui_kit::component::Sizable;
use gpui_kit::{
    AnyElement, App, AppContext, Context, FocusHandle, Global, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, div, px,
};

use ruqoku_core::project::{ItemId, MANIFEST, Scan, TextKind, display_title};
use ruqoku_core::recovery;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use super::{ConflictCompare, Workspace};
use crate::actions::ChooserCancel;
use crate::compare::{Aligned, Comparison};
use crate::theme::Chrome;
use crate::widgets;

struct ConflictModalFocus {
    compare: FocusHandle,
    recovery: FocusHandle,
    recovery_focused: bool,
}

impl Global for ConflictModalFocus {}

fn modal_focus(cx: &mut App) -> (FocusHandle, FocusHandle) {
    if let Some(f) = cx.try_global::<ConflictModalFocus>() {
        return (f.compare.clone(), f.recovery.clone());
    }
    let compare = cx.focus_handle();
    let recovery = cx.focus_handle();
    cx.set_global(ConflictModalFocus {
        compare: compare.clone(),
        recovery: recovery.clone(),
        recovery_focused: false,
    });
    (compare, recovery)
}

fn focus_in_windows(focus: FocusHandle, cx: &mut App) {
    for w in cx.windows() {
        let _ = cx.update_window(w, |_, window, cx| focus.focus(window, cx));
    }
}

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

    fn settle_recovery(&mut self, i: usize, use_it: bool, cx: &mut Context<Self>) {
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
        cx.notify();
    }

    pub(super) fn render_recovery(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.recovery.is_empty() {
            if cx.try_global::<ConflictModalFocus>().is_some_and(|f| f.recovery_focused) {
                cx.global_mut::<ConflictModalFocus>().recovery_focused = false;
            }
            return None;
        }
        let (_, focus) = modal_focus(cx);
        if !cx.global::<ConflictModalFocus>().recovery_focused {
            cx.global_mut::<ConflictModalFocus>().recovery_focused = true;
            let focus_later = focus.clone();
            cx.spawn(async move |_, cx| {
                cx.update(|cx| focus_in_windows(focus_later, cx));
            })
            .detach();
        }
        let lang = cx.lang();
        let mut list = div().flex().flex_col().gap_4();
        for (i, (r, view)) in self.recovery.iter().enumerate() {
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
            let labels = [lang.t("recovery.recovered"), lang.t("recovery.on_disk")];
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(heading))
                    .child(view.render(labels, px(240.0), c))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new(("recovery-use", i))
                                    .primary()
                                    .small()
                                    .label(lang.t("recovery.use"))
                                    .on_click(cx.listener(move |ws, _, window, cx| {
                                        ws.settle_recovery(i, true, cx);
                                        if ws.recovery.is_empty() {
                                            ws.restore_focus(window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new(("recovery-discard", i))
                                    .ghost()
                                    .small()
                                    .label(lang.t("recovery.discard"))
                                    .on_click(cx.listener(move |ws, _, window, cx| {
                                        ws.settle_recovery(i, false, cx);
                                        if ws.recovery.is_empty() {
                                            ws.restore_focus(window, cx);
                                        }
                                    })),
                            ),
                    ),
            );
        }
        let body = div().text_lg().child(lang.t("recovery.title"));
        let explain = div().text_sm().text_color(c.muted).child(lang.t("recovery.explain"));
        let focus_panel = focus.clone();
        let focus_backdrop = focus.clone();
        let panel = dialog_panel("recovery", c, body, explain, list.into_any_element())
            .key_context(CHOOSER)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| focus_panel.focus(window, cx))
            .on_action(|_: &ChooserCancel, _, _| {})
            .on_action(|_: &Escape, _, _| {});
        Some(
            widgets::modal(
                "recovery-backdrop",
                40.0,
                true,
                true,
                move |_, window, cx| focus_backdrop.focus(window, cx),
                panel,
            )
            .into_any_element(),
        )
    }

    pub fn open_compare(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let mine = self.queue(cx).pending_bytes(&path).unwrap_or_default();
        let title = self.conflict_title(&path, cx);
        let p = path.clone();
        let aligned = cx.background_spawn(async move {
            let theirs = std::fs::read(&p).unwrap_or_default();
            Aligned::new(&String::from_utf8_lossy(&mine), &String::from_utf8_lossy(&theirs))
        });
        cx.spawn(async move |ws, cx| {
            let aligned = aligned.await;
            let focus = ws.update(cx, |ws, cx| {
                if ws.queue(cx).conflicts().contains(&path) {
                    ws.compare = Some(ConflictCompare { path, title, view: Comparison::new(aligned) });
                    cx.notify();
                    Some(modal_focus(cx).0)
                } else {
                    None
                }
            });
            if let Ok(Some(focus)) = focus {
                cx.update(|cx| focus_in_windows(focus, cx));
            }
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

    pub fn compare(&self) -> Option<(&PathBuf, usize)> {
        self.compare.as_ref().map(|c| (&c.path, c.view.differences()))
    }

    pub fn recovery(&self) -> Vec<(ItemId, usize)> {
        self.recovery.iter().map(|(r, v)| (r.id.clone(), v.differences())).collect()
    }

    pub(super) fn render_compare(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cmp = self.compare.as_ref()?;
        let lang = cx.lang();
        let labels = [lang.t("conflict.mine"), lang.t("conflict.theirs")];
        let (mine, theirs) = (cmp.path.clone(), cmp.path.clone());
        let title = cmp.title.clone();
        let diff_view = cmp.view.render(labels, px(400.0), c);
        let (focus, _) = modal_focus(cx);
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new("compare-mine")
                    .primary()
                    .small()
                    .label(lang.t("save.keep_mine"))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.resolve_conflict(mine.clone(), true, cx);
                        ws.restore_focus(window, cx);
                    })),
            )
            .child(
                Button::new("compare-theirs")
                    .small()
                    .label(lang.t("save.use_theirs"))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.resolve_conflict(theirs.clone(), false, cx);
                        ws.restore_focus(window, cx);
                    })),
            )
            .child(div().flex_1())
            .child(Button::new("compare-close").ghost().small().label(lang.t("conflict.close")).on_click(cx.listener(
                |ws, _, window, cx| {
                    ws.compare = None;
                    ws.restore_focus(window, cx);
                    cx.notify();
                },
            )));
        let content = div().flex().flex_col().gap_3().child(diff_view).child(buttons);
        let head = div().text_lg().child(lang.t_args("conflict.title", &[("title", &title)]));
        let explain = div().text_sm().text_color(c.muted).child(lang.t("conflict.explain"));
        let focus_panel = focus.clone();
        let panel = dialog_panel("compare", c, head, explain, content.into_any_element())
            .key_context(CHOOSER)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| focus_panel.focus(window, cx))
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
                40.0,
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
        .child(head)
        .child(explain)
        .child(content)
}
