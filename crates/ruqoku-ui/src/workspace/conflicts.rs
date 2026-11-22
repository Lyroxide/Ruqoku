//! Changes made outside Ruqoku (§14.3), conflicts (AS-12) and crash recovery (AS-10).

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::Sizable;
use gpui_kit::{
    AnyElement, App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};

use ruqoku_core::project::{ItemId, MANIFEST, Scan, display_title};
use ruqoku_core::recovery;
use ruqoku_editor::Translate;

use super::{ConflictCompare, Workspace};
use crate::compare::{Aligned, Comparison};
use crate::theme::Chrome;

impl Workspace {
    /// Scans a batch of outside changes on the background executor (AR-21)
    /// and takes what it found.
    pub(super) fn check_outside(&mut self, cx: &mut Context<Self>) {
        let Some((scanner, batch)) = self.project.update(cx, |m, _| m.take_batch()) else { return };
        let scan = cx.background_spawn(async move { scanner.scan(&batch) });
        cx.spawn(async move |ws, cx| {
            let scan = scan.await;
            let _ = ws.update(cx, |ws, cx| ws.outside_changed(scan, cx));
        })
        .detach();
    }

    /// AS-13, AS-18: the tree follows, open documents with nothing pending
    /// reload, and what needed repairing is reported.
    pub fn outside_changed(&mut self, scan: Scan, cx: &mut Context<Self>) {
        let composing = self.composing(cx);
        let repairs = self.project.update(cx, |m, cx| m.apply_scan(scan, &composing, cx));
        self.rescan_report(&repairs, cx);
        cx.notify();
    }

    /// The documents with a composition in progress in some pane: they
    /// count as having pending changes (IM-10).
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

    /// AS-12: keep this version of a file another program changed, or
    /// take the one on disk; the version given up becomes a snapshot.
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
            // Not a text: metadata keeps this version, or the tree takes theirs
            // with the next batch, which may have come and gone while it was held.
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

    /// AS-10: texts a crash saved, each in full beside the text on disk.
    pub(super) fn render_recovery(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.recovery.is_empty() {
            return None;
        }
        let lang = cx.lang();
        let mut list = div().flex().flex_col().gap_4();
        for (i, (r, view)) in self.recovery.iter().enumerate() {
            let p = self.project.read(cx).project();
            let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
            let labels = [lang.t("recovery.recovered"), lang.t("recovery.on_disk")];
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(title))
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
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.settle_recovery(i, true, cx))),
                            )
                            .child(
                                Button::new(("recovery-discard", i))
                                    .ghost()
                                    .small()
                                    .label(lang.t("recovery.discard"))
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.settle_recovery(i, false, cx))),
                            ),
                    ),
            );
        }
        let body = div().text_lg().child(lang.t("recovery.title"));
        let explain = div().text_sm().text_color(c.muted).child(lang.t("recovery.explain"));
        Some(dialog("recovery", c, body, explain, list.into_any_element()))
    }

    /// "Compare" on a file changed outside Ruqoku (AS-12): mine beside
    /// theirs, both read and aligned in the background (AR-21).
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
            let _ = ws.update(cx, |ws, cx| {
                // Unless the conflict was settled while the versions were read.
                if ws.queue(cx).conflicts().contains(&path) {
                    ws.compare = Some(ConflictCompare { path, title, view: Comparison::new(aligned) });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// What a conflicting file belongs to: its item's title, or the project's.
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

    /// The file "Compare" shows, and how many of its rows differ (AS-12).
    pub fn compare(&self) -> Option<(&PathBuf, usize)> {
        self.compare.as_ref().map(|c| (&c.path, c.view.differences()))
    }

    /// The texts the recovery dialog offers, and how many of their rows
    /// differ from the text on disk (AS-10).
    pub fn recovery(&self) -> Vec<(ItemId, usize)> {
        self.recovery.iter().map(|(r, v)| (r.id.clone(), v.differences())).collect()
    }

    pub(super) fn render_compare(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cmp = self.compare.as_ref()?;
        let lang = cx.lang();
        let labels = [lang.t("conflict.mine"), lang.t("conflict.theirs")];
        let (mine, theirs) = (cmp.path.clone(), cmp.path.clone());
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new("compare-mine")
                    .primary()
                    .small()
                    .label(lang.t("save.keep_mine"))
                    .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(mine.clone(), true, cx))),
            )
            .child(
                Button::new("compare-theirs")
                    .small()
                    .label(lang.t("save.use_theirs"))
                    .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(theirs.clone(), false, cx))),
            )
            .child(div().flex_1())
            .child(Button::new("compare-close").ghost().small().label(lang.t("conflict.close")).on_click(cx.listener(
                |ws, _, _, cx| {
                    ws.compare = None;
                    cx.notify();
                },
            )));
        let content = div().flex().flex_col().gap_3().child(cmp.view.render(labels, px(400.0), c)).child(buttons);
        let head = div().text_lg().child(lang.t_args("conflict.title", &[("title", &cmp.title)]));
        let explain = div().text_sm().text_color(c.muted).child(lang.t("conflict.explain"));
        Some(dialog("compare", c, head, explain, content.into_any_element()))
    }
}

/// A dialog over the window: a heading, an explanation and its content.
fn dialog(id: &'static str, c: &Chrome, head: gpui_kit::Div, explain: gpui_kit::Div, content: AnyElement) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::black().opacity(0.3))
        .child(
            div()
                .id(id)
                .w(px(880.0))
                .max_w(gpui_kit::relative(0.94))
                .max_h(gpui_kit::relative(0.9))
                .overflow_y_scroll()
                .p_4()
                .rounded_lg()
                .bg(c.bg)
                .border_1()
                .border_color(c.border)
                .flex()
                .flex_col()
                .gap_3()
                .child(head)
                .child(explain)
                .child(content),
        )
        .into_any_element()
}
