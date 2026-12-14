use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{ExternalPaths, ObjectFit, PathPromptOptions, Task, img, linear_color_stop, linear_gradient};
use ruqoku_core::memos;
use ruqoku_core::project::{AssetName, NewImage, TextKind};
use ruqoku_core::targets::TargetStatus;

use super::*;
use crate::project::Thumb;
use crate::tree::{character_root, root_icon};

const PAGE: usize = 3;

#[derive(Default)]
pub(super) struct Artwork {
    page: usize,
    portraits: HashMap<ItemId, Option<AssetName>>,
    reading: HashMap<ItemId, Task<()>>,
    thumbnails: HashMap<AssetName, Thumb>,
    importing: Option<Task<()>>,
}

impl Artwork {
    pub(super) fn notes_changed(&mut self, id: &ItemId, notes: &str) {
        // Cancel the old read so it can't overwrite a newly attached picture.
        if self.reading.remove(id).is_some() || self.portraits.contains_key(id) {
            self.portraits.insert(id.clone(), memos::first_image(notes));
        }
    }
}

impl CollectionsPanel {
    fn choose_cover(&mut self, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("collection.choose_cover").into());
        let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = files.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.import_cover(path, cx));
            }
        })
        .detach();
    }

    fn import_cover(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let read = cx.background_spawn(async move { NewImage::from_file(&path, false) });
        self.art.importing = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                match result.and_then(|image| this.project.read(cx).project().store_memo_image(image)) {
                    Ok(name) => this.project.update(cx, |p, cx| p.update_manifest(cx, |m| m.cover = Some(name))),
                    Err(e) => this.notices.update(cx, |n, cx| n.error(e.message(cx.lang()), cx)),
                }
            });
        }));
    }

    fn thumbnail(&mut self, name: AssetName, cx: &mut Context<Self>) -> Option<PathBuf> {
        match self.art.thumbnails.get(&name) {
            Some(Thumb::Ready(path)) => return Some(path.clone()),
            Some(_) => return None,
            None => {}
        }
        self.art.thumbnails.insert(name.clone(), Thumb::Pending);
        let source = self.project.read(cx).project().memo_image(&name);
        let read = cx.background_spawn(async move { source.thumbnail(256) });
        cx.spawn(async move |this, cx| {
            let thumb = read.await.map(Thumb::Ready).unwrap_or_else(Thumb::Failed);
            let _ = this.update(cx, |this, cx| {
                this.art.thumbnails.insert(name, thumb);
                cx.notify();
            });
        })
        .detach();
        None
    }

    pub(super) fn project_heading(
        &mut self,
        new_collection: impl IntoElement,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let lang = cx.lang();
        let stats = self.project.update(cx, |m, cx| m.manuscript_stats(cx));
        let m = self.project.read(cx).project().manifest();
        let (title, author, target, cover) = (m.title.clone(), m.author.clone(), m.targets.manuscript, m.cover.clone());
        let path = cover.clone().and_then(|name| self.thumbnail(name, cx));
        let tip = lang.t("collection.choose_cover");
        let weak = cx.weak_entity();
        let book = div()
            .id("project-cover")
            .debug_selector(|| "project-cover".into())
            .role(Role::Button)
            .aria_label(tip.clone())
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .flex_none()
            .w(px(46.))
            .h(px(66.))
            .rounded(px(4.))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(c.accent.opacity(0.35))
            .bg(c.sidebar)
            .hover(|d| d.border_color(c.accent_text))
            .cursor_pointer()
            .map(|d| match path {
                Some(path) => d.child(img(path).size_full().object_fit(ObjectFit::Cover)),
                None => d.child(Icon::new(Glyph::ImagePlus).with_size(px(21.)).text_color(c.accent_text)),
            })
            .on_click(cx.listener(|this, _, _, cx| this.choose_cover(cx)))
            .drag_over::<ExternalPaths>(move |d, _, _, cx| d.border_color(chrome(cx).accent_text))
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                if let Some(path) = files.paths().first() {
                    this.import_cover(path.clone(), cx);
                }
            }))
            .context_menu(move |menu, _, _| {
                let choose = weak.clone();
                let clear = weak.clone();
                menu.item(PopupMenuItem::new(lang.t("collection.choose_cover")).on_click(move |_, _, cx| {
                    let _ = choose.update(cx, |this, cx| this.choose_cover(cx));
                }))
                .item(
                    PopupMenuItem::new(lang.t("collection.remove_cover")).disabled(cover.is_none()).on_click(
                        move |_, _, cx| {
                            let _ = clear.update(cx, |this, cx| {
                                this.art.importing = None;
                                this.project.update(cx, |p, cx| p.update_manifest(cx, |m| m.cover = None));
                            });
                        },
                    ),
                )
            });
        let mut details = div().flex_1().min_w_0().flex().flex_col().gap_1().child(
            div()
                .flex()
                .items_center()
                .child(widgets::strong(div().ui_body().flex_1().min_w_0().truncate()).child(title))
                .child(new_collection),
        );
        if !author.is_empty() {
            details = details.child(div().ui_small().truncate().text_color(c.muted).child(author));
        }
        if let Some(stats) = stats {
            let n = stats.counts.no_whitespace;
            let summary = if let Some(target) = target {
                let progress = TargetStatus::progress(n, target.get(), None);
                details = details.child(widgets::target_bar(progress, None, 4., c));
                format!("{} / {}", i18n::format_int(n), lang.format_chars(target.get()))
            } else {
                lang.t_args("status.manuscript", &[("n", &lang.format_chars(n))])
            };
            details = details.child(div().truncate().ui_small().text_color(c.muted).child(summary));
        }
        div()
            .flex_none()
            .flex()
            .items_center()
            .p_2()
            .gap_2p5()
            .rounded(px(7.))
            .border_1()
            .border_color(c.card_edge)
            .bg(linear_gradient(
                115.,
                linear_color_stop(crate::theme::over(c.accent.opacity(0.14), c.bg), 0.),
                linear_color_stop(c.bg, 1.),
            ))
            .child(book)
            .child(details)
    }

    fn portrait(&mut self, id: &ItemId, cx: &mut Context<Self>) -> Option<PathBuf> {
        if let Some(name) = self.art.portraits.get(id) {
            return name.clone().and_then(|name| self.thumbnail(name, cx));
        }
        if !self.art.reading.contains_key(id) {
            let notes = self.project.read(cx).project().plain_file(id, TextKind::Notes);
            let read = cx.background_spawn(async move { memos::first_image(&notes.read().ok()?) });
            let id = id.clone();
            self.art.reading.insert(
                id.clone(),
                cx.spawn(async move |this, cx| {
                    let image = read.await;
                    let _ = this.update(cx, |this, cx| {
                        this.art.reading.remove(&id);
                        this.art.portraits.insert(id, image);
                        cx.notify();
                    });
                }),
            );
        }
        None
    }

    pub(super) fn references(&mut self, c: &Chrome, cx: &mut Context<Self>) -> gpui_kit::Div {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let roots = p.roots();
        let mut links = div().flex_none().flex().flex_col().gap_1();
        for root in roots.iter().skip(1) {
            let p = self.project.read(cx).project();
            let Some(item) = p.item(root) else { continue };
            let title = display_title(item, lang);
            let id = root.clone();
            let mut row = div()
                .id(SharedString::from(format!("col-root-{id}")))
                .role(Role::Button)
                .aria_label(title.clone())
                .h(px(32.))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(c.hover))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(CollectionsEvent::Reveal(id.clone()))))
                .child(Icon::new(root_icon(&roots, root)).small().text_color(c.accent_text))
                .child(div().flex_1().min_w_0().truncate().ui_body().child(title));
            if Some(root) != character_root(&roots) {
                links = links.child(row.child(widgets::count_badge(p.children(root).len(), c)));
                continue;
            }
            let people: Vec<_> = p
                .subtree(root)
                .into_iter()
                .filter_map(|id| {
                    let it = p.item(&id)?;
                    (it.kind == ItemKind::Text).then(|| (id, display_title(it, lang)))
                })
                .collect();
            let last = people.len().saturating_sub(1) / PAGE;
            self.art.page = self.art.page.min(last);
            row = row.child(widgets::count_badge(people.len(), c));
            if last > 0 {
                for (next, key, icon) in [
                    (false, "collection.prev_characters", IconName::ChevronLeft),
                    (true, "collection.next_characters", IconName::ChevronRight),
                ] {
                    row = row.child(
                        widgets::bar_icon(key)
                            .icon_tip(icon, lang.t(key))
                            .disabled(self.art.page == if next { last } else { 0 })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.art.page = if next { this.art.page + 1 } else { this.art.page.saturating_sub(1) };
                                cx.notify();
                            })),
                    );
                }
            }
            links = links.child(row);
            if people.is_empty() {
                continue;
            }
            let mut gallery = div().flex_none().flex().gap_1p5().px_1().pb_2();
            for (id, name) in people.into_iter().skip(self.art.page * PAGE).take(PAGE) {
                let portrait = self.portrait(&id, cx);
                let tile = div()
                    .id(SharedString::from(format!("portrait-{id}")))
                    .debug_selector(|| format!("portrait-{id}"))
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(116.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded_md()
                    .border_1()
                    .border_color(c.card_edge)
                    .bg(c.bg)
                    .hover(|d| d.border_color(c.accent_text))
                    .child(
                        div()
                            .w_full()
                            .h(px(57.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(c.accent.opacity(0.075))
                            .map(|d| match portrait {
                                Some(path) => d
                                    .debug_selector(|| format!("portrait-image-{id}"))
                                    .child(img(path).size_full().object_fit(ObjectFit::Cover)),
                                None => d.child(Icon::new(Glyph::User).with_size(px(24.)).text_color(c.muted)),
                            }),
                    )
                    .child(div().w_full().px_1().py_0p5().text_center().truncate().ui_small().child(name))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(CollectionsEvent::OpenItem { item: id.clone(), focus: true })
                    }));
                gallery = gallery.child(tile);
            }
            links = links.child(gallery);
        }
        links.border_t_1().border_color(c.border).pt_1()
    }
}
