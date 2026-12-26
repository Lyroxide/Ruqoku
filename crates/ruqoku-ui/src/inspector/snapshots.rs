//! The versions of a document that are kept: taking one, the list of them,
//! and comparing and restoring them.

use gpui_kit::assets::IconName as AssetIcon;

use super::*;
use crate::theme::Chrome;

/// How far into the current text a snapshot is behind or ahead of it.
fn difference(now: usize, then: usize, lang: i18n::Lang) -> String {
    match now as i64 - then as i64 {
        0 => lang.t("inspector.same"),
        d if d > 0 => format!("+{}", i18n::format_int(d as usize)),
        d => format!("−{}", i18n::format_int(d.unsigned_abs() as usize)),
    }
}

impl Inspector {
    pub(super) fn list_snapshots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        self.listed_at = Some(p.revision());
        let Some(id) = self.one().filter(|id| p.is_document(id)).cloned() else {
            self.snapshots.clear();
            self.snapshots_of = None;
            return;
        };
        let (queue, snaps) = (p.queue().clone(), p.snapshots(&id));
        let read = cx.background_spawn(async move {
            let _ = queue.flush(Duration::from_secs(3));
            snaps.list()
        });
        self.listing = Some(cx.spawn_in(window, async move |this, cx| {
            let list = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                if this.one() == Some(&id) {
                    this.selected.retain(|s| list.iter().any(|i| i.id == *s));
                    this.snapshots = list;
                    this.snapshots_of = Some(id);
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn take_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        if !self.project.read(cx).project().is_document(&id) {
            return;
        }
        let title = self.snapshot_title.read(cx).value().trim().to_string();
        self.snapshot_title.update(cx, |s, cx| s.set_value("", window, cx));
        let m = self.project.read(cx);
        m.queue().flush_soon();
        let open = m.open_doc(&id).map(|d| d.read(cx).doc().clone());
        let file = m.project().body_file(&id);
        let read = cx.background_spawn(async move {
            match open {
                Some(d) => Ok(d),
                None => file.read().map(|b| b.doc),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let doc = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| match doc {
                Ok(doc) => {
                    let info =
                        this.project.read(cx).project().take_snapshot(&id, &doc, SnapshotKind::Manual, &title, None);
                    if this.snapshots_of.as_ref() == Some(&id) {
                        this.snapshots.insert(0, info);
                    } else {
                        this.list_snapshots(window, cx);
                    }
                    this.notices.update(cx, |n, cx| n.done(cx.t("snapshot.taken"), cx));
                    cx.notify();
                }
                Err(e) => this.read_failed(&e, cx),
            });
        })
        .detach();
    }

    /// Lists the snapshots again after a command that took some without
    /// changing any item, such as a replace in project.
    pub fn snapshots_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == InspectorTab::Snapshots && self.listed_at.is_some() {
            self.list_snapshots(window, cx);
        }
    }

    /// A snapshot taken elsewhere (the tree, a key): listed if it is of the
    /// document shown.
    pub fn snapshot_taken(&mut self, id: &ItemId, info: SnapshotInfo, cx: &mut Context<Self>) {
        if self.snapshots_of.as_ref() == Some(id) {
            self.snapshots.insert(0, info);
            cx.notify();
        }
    }

    /// Asks for the compare view of two versions of the document shown,
    /// as a snapshot's Compare button and Compare the two do.
    pub fn compare(&mut self, versions: Versions, cx: &mut Context<Self>) {
        if let Some(item) = self.one().cloned() {
            cx.emit(InspectorEvent::Compare { item, versions });
        }
    }

    /// The snapshots selected in the list, in the order they were selected.
    pub fn selected_snapshots(&self) -> &[SnapshotId] {
        &self.selected
    }

    fn select_only(&mut self, id: &SnapshotId, cx: &mut Context<Self>) {
        self.selected = vec![id.clone()];
        cx.notify();
    }

    fn toggle_selected(&mut self, id: &SnapshotId, cx: &mut Context<Self>) {
        if let Some(i) = self.selected.iter().position(|s| s == id) {
            self.selected.remove(i);
        } else {
            self.selected.push(id.clone());
        }
        cx.notify();
    }

    fn selected_pair(&self) -> Option<Versions> {
        let chosen: Vec<&SnapshotInfo> = self.snapshots.iter().filter(|s| self.selected.contains(&s.id)).collect();
        match chosen[..] {
            [a, b] => Some(Versions::between(a.clone(), b.clone())),
            _ => None,
        }
    }

    /// Restores a snapshot of a document, as the Restore buttons of
    /// the snapshot list and of the compare view do.
    pub fn restore_snapshot(&mut self, id: ItemId, snap: SnapshotId, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let snaps = p.snapshots(&id);
        let open = self.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone());
        let file = p.body_file(&id);
        let read = cx.background_spawn(async move {
            let current = match open {
                Some(d) => (d, None),
                None => file.read_version().map(|(body, version)| (body.doc, Some(version)))?,
            };
            Ok::<_, ruqoku_core::project::ReadError>((current, snaps.read(&snap)?, snap))
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| {
                let ((current, version), snapshot, snap) = match r {
                    Ok(t) => t,
                    Err(e) => return this.read_failed(&e, cx),
                };
                let open = this.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone());
                // The file changed while it was read, and what it has now is
                // what the automatic snapshot is to keep.
                if open.is_none()
                    && !version.is_some_and(|v| this.project.update(cx, |m, cx| m.take_body(&id, &v, cx)))
                {
                    return this.restore_snapshot(id, snap, window, cx);
                }
                let current = open.unwrap_or(current);
                let r = this
                    .project
                    .update(cx, |m, cx| m.command_with_texts(cx, |p| p.restore_snapshot(&id, &current, snapshot)));
                match r {
                    Ok(_) => {
                        this.restored = this.project.read(cx).project().next_undo().map(|e| (id.clone(), e));
                        this.notices.update(cx, |n, cx| n.done(cx.t("snapshot.restored"), cx));
                        this.list_snapshots(window, cx);
                    }
                    Err(e) => this.refused(e, cx),
                }
            });
        })
        .detach();
    }

    /// Whether the snapshots tab offers Undo restore for the document shown:
    /// its last restore is what the tree's undo would revert next.
    pub fn can_undo_restore(&self, cx: &App) -> bool {
        let next = self.project.read(cx).project().next_undo();
        self.restored.as_ref().is_some_and(|(id, e)| Some(id) == self.one() && next == Some(*e))
    }

    /// Undoes the last restore while [`Self::can_undo_restore`]; returns
    /// whether it did.
    pub(super) fn undo_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.can_undo_restore(cx) {
            return false;
        }
        let r = self.project.update(cx, |p, cx| p.undo_tree(false, cx));
        self.restored = None;
        match r {
            Some(Ok(_)) => {
                self.list_snapshots(window, cx);
                cx.notify();
            }
            Some(Err(e)) => self.refused(e, cx),
            None => cx.notify(),
        }
        true
    }

    fn delete_snapshot(&mut self, snap: SnapshotId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        let lang = cx.lang();
        let confirmed = widgets::confirm(&lang.t("inspector.delete_snapshot"), None, "inspector.delete", window, cx);
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this: &mut Inspector, cx| {
                    this.project.read(cx).project().delete_snapshot(&id, &snap);
                    this.snapshots.retain(|s| s.id != snap);
                    this.selected.retain(|s| *s != snap);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The field a snapshot is given its title in, with the word that takes
    /// it at its end.
    fn title_field(&self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let mark = Icon::empty().path(crate::app::SNAPSHOT).size(px(16.0)).flex_none().text_color(c.muted);
        let take = word_button("snap-take", cx.t("inspector.take"), c)
            .debug_selector(|| "snap-take".into())
            .aria_label(cx.t("cmd.take_snapshot"))
            .on_click(cx.listener(|this, _, window, cx| this.take_snapshot(window, cx)));
        div()
            .flex_none()
            .on_action(|_: &text_input::Enter, _, _| {})
            .child(
                widgets::input(&self.snapshot_title)
                    .aria_label(cx.t("inspector.snapshot_title"))
                    .prefix(mark)
                    .suffix(take),
            )
            .into_any_element()
    }

    /// What can be done with one snapshot. The one chosen has them as words,
    /// the others as icons that come up under the pointer.
    fn snapshot_tools(&self, i: usize, s: &SnapshotInfo, open: bool, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let id = |what: &str| SharedString::from(format!("snap-{what}-{}", s.id.as_str()));
        let (compared, restored, deleted) = (s.clone(), s.id.clone(), s.id.clone());
        let compare = cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx| {
            this.compare(Versions::against_current(compared.clone()), cx)
        });
        let restore = cx.listener(move |this: &mut Self, _: &ClickEvent, window: &mut Window, cx| {
            if let Some(id) = this.one().cloned() {
                this.restore_snapshot(id, restored.clone(), window, cx)
            }
        });
        let delete = cx.listener(move |this: &mut Self, _: &ClickEvent, window: &mut Window, cx| {
            this.delete_snapshot(deleted.clone(), window, cx)
        });
        let (compare_name, restore_name) = (lang.t("inspector.compare"), lang.t("inspector.restore"));
        let row = div().flex().items_center().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if open {
            return row
                .flex_wrap()
                .gap(px(6.0))
                .pt(px(8.0))
                .child(
                    widgets::button(id("c"))
                        .debug_selector(move || format!("snap-compare-{i}"))
                        .primary()
                        .named(compare_name)
                        .on_click(compare),
                )
                .child(
                    widgets::button(id("r"))
                        .debug_selector(move || format!("snap-restore-{i}"))
                        .named(restore_name)
                        .on_click(restore),
                )
                .child(
                    widgets::bar_icon(id("d"))
                        .debug_selector(move || format!("snap-delete-{i}"))
                        .on_click(delete)
                        .icon_tip(AssetIcon::Trash, lang.t("inspector.delete")),
                );
        }
        // While they are out of sight the keyboard passes them by.
        let shown = self.selected.contains(&s.id);
        row.flex_none()
            .child(
                widgets::mini_icon(id("c"))
                    .debug_selector(move || format!("snap-compare-{i}"))
                    .tab_stop(shown)
                    .on_click(compare)
                    .icon_tip(IconName::Eye, compare_name),
            )
            .child(
                widgets::mini_icon(id("r"))
                    .debug_selector(move || format!("snap-restore-{i}"))
                    .tab_stop(shown)
                    .on_click(restore)
                    .icon_tip(IconName::Undo2, restore_name),
            )
            .child(
                widgets::mini_icon(id("d"))
                    .debug_selector(move || format!("snap-delete-{i}"))
                    .tab_stop(shown)
                    .on_click(delete)
                    .icon_tip(AssetIcon::Trash, lang.t("inspector.delete")),
            )
    }

    fn snapshot_row(
        &self,
        i: usize,
        s: &SnapshotInfo,
        now: Option<usize>,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lang = cx.lang();
        let selected = self.selected.contains(&s.id);
        let open = selected && self.selected.len() == 1;
        let on = if selected { ink_when_picked(c) } else { c.clone() };
        let title = snapshot_title(s, lang);
        let when = s.taken.map(|t| lang.format_timestamp_short(t));
        let kind = lang.t(match s.kind {
            SnapshotKind::Manual => "inspector.snapshot_manual",
            SnapshotKind::Auto => "inspector.snapshot_auto",
        });
        let chars = lang.format_chars(s.chars);
        let size = match now.map(|n| difference(n, s.chars, lang)) {
            Some(diff) => {
                lang.t_args("inspector.snapshot_detail_diff", &[("chars", &chars), ("diff", &diff), ("kind", &kind)])
            }
            None => lang.t_args("inspector.snapshot_detail", &[("chars", &chars), ("kind", &kind)]),
        };
        let detail = when.iter().chain([&size]).cloned().collect::<Vec<_>>().join("　");
        let group = SharedString::from(format!("snap-{}", s.id.as_str()));
        let (pressed, asked) = (s.id.clone(), s.id.clone());
        let inspector = cx.weak_entity();
        let tools = self.snapshot_tools(i, s, open, cx);
        let heading = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().ui_body().text_color(on.fg).child(title.clone()));
        // They come up beside the title, so that the line below has the whole
        // width. Those of a row that is one of several stay in sight.
        let (heading, below) = if open {
            (heading, Some(tools))
        } else {
            let shown = group.clone();
            let tools = tools.when(!selected, |t| t.opacity(0.0).group_hover(shown, |t| t.opacity(1.0)));
            (heading.child(tools), None)
        };
        // A long line breaks between the time and the size.
        let facts = div()
            .flex()
            .flex_wrap()
            .gap_x(px(12.0))
            .ui_small()
            .line_height(px(20.0))
            .whitespace_nowrap()
            .text_color(on.muted)
            .children(when.map(|when| div().child(when)))
            .child(div().child(size));
        let words = div().debug_selector(move || format!("snap-row-{i}")).child(heading).child(facts);
        div()
            .id(group.clone())
            .group(group.clone())
            .role(Role::ListItem)
            .aria_label(title)
            .aria_description(detail)
            .aria_selected(selected)
            .tab_index(0)
            .flex_none()
            .px(px(9.0))
            .py(px(8.0))
            .rounded(px(widgets::CONTROL_RADIUS))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .cursor_pointer()
            .map(|d| if selected { picked(d, c) } else { d.hover(|d| d.bg(c.hover)) })
            .focus_visible(|d| d.border_color(c.accent))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.modifiers().secondary(cx) {
                    this.toggle_selected(&pressed, cx)
                } else {
                    this.select_only(&pressed, cx)
                }
            }))
            // A screen reader's click carries no modifier, so toggling is the
            // only way it can select two.
            .on_a11y_action(accesskit::Action::Click, move |_, _, cx| {
                let _ = inspector.update(cx, |this, cx| this.toggle_selected(&asked, cx));
            })
            .child(words)
            .children(below)
    }

    /// How two are compared, and the button for it once two are chosen.
    fn compare_bar(&self, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let key = if cx.platform_info().is_mac() { "⌘" } else { "Ctrl" };
        let hint = match self.selected.len() {
            0 | 1 => lang.t_args("inspector.compare_hint", &[("key", key)]),
            2 => lang.t("inspector.compare_ready"),
            n => lang.t_args("inspector.compare_too_many", &[("n", &i18n::format_int(n))]),
        };
        let pair = self.selected_pair().is_some();
        div()
            .flex_none()
            .mx(px(16.0))
            .py(px(10.0))
            .min_h(px(53.0))
            .border_t_1()
            .border_color(c.border)
            .flex()
            .items_center()
            .gap_2()
            .child(
                widgets::readout("snap-selection", hint, false)
                    .flex_1()
                    .min_w_0()
                    .ui_small()
                    .line_height(px(20.0))
                    .text_color(c.muted),
            )
            .when(pair, |d| {
                d.child(
                    widgets::button("snap-compare")
                        .debug_selector(|| "snap-compare".into())
                        .primary()
                        .flex_none()
                        .named(lang.t("inspector.compare_two"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(versions) = this.selected_pair() {
                                this.compare(versions, cx)
                            }
                        })),
                )
            })
    }

    pub(super) fn render_snapshots(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(id) = self.one().filter(|id| self.project.read(cx).project().is_document(id)).cloned() else {
            let msg =
                if self.items.len() > 1 { lang.t("inspector.several") } else { lang.t("inspector.no_snapshots_here") };
            return note(msg, &c);
        };
        let basis = self.project.read(cx).project().manifest().primary_count;
        let now = self.project.update(cx, |m, cx| m.counts(&id, cx)).map(|c| c.primary(basis));
        let none = self.snapshots_of.as_ref() == Some(&id) && self.snapshots.is_empty();
        let mut list = div()
            .id("snap-list")
            .role(Role::List)
            .aria_label(lang.t("inspector.snapshots"))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.0));
        for (i, s) in self.snapshots.iter().enumerate() {
            list = list.child(self.snapshot_row(i, s, now, &c, cx));
        }
        let restored = self.can_undo_restore(cx).then(|| {
            div()
                .id("snap-restored-bar")
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .pl(px(10.0))
                .pr(px(4.0))
                .py(px(4.0))
                .rounded(px(widgets::CONTROL_RADIUS))
                .map(|d| if c.eink { d.border_1().border_color(c.fg) } else { d.bg(c.track) })
                .child(div().flex_1().min_w_0().ui_small().child(lang.t("snapshot.restored")))
                .child(
                    word_button("snap-undo-restore", lang.t("inspector.undo_restore"), &c)
                        .debug_selector(|| "snap-undo-restore".into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.undo_restore(window, cx);
                        })),
                )
        });
        let bar = (self.snapshots.len() >= 2).then(|| self.compare_bar(&c, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("inspector-snapshots")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(16.0))
                    .pt(px(14.0))
                    .pb(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.title_field(&c, cx))
                    .children(restored)
                    .when(none, |d| {
                        let none = lang.t("inspector.no_snapshots");
                        d.child(div().px(px(10.0)).py_2().ui_body().text_color(c.muted).child(none))
                    })
                    .child(list),
            )
            .children(bar)
            .into_any_element()
    }
}

/// What a snapshot is called: the title it was given, or why it was taken.
pub(crate) fn snapshot_title(s: &SnapshotInfo, lang: i18n::Lang) -> String {
    if let Some(r) = s.reason {
        if s.title.is_empty() { lang.t(r.key()) } else { format!("{} · {}", lang.t(r.key()), s.title) }
    } else if !s.title.is_empty() {
        s.title.clone()
    } else {
        lang.t("inspector.manual_snapshot")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_says_what_was_written_since() {
        assert_eq!(difference(1_640, 1_602, i18n::Lang::Ja), "+38");
        assert_eq!(difference(1_600, 2_800, i18n::Lang::Ja), "−1,200");
        assert_eq!(difference(12, 12, i18n::Lang::Ja), "現在と同じ");
    }
}
