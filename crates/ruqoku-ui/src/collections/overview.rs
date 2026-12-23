use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::component::{Disableable, Icon, IconName};
use gpui_kit::{
    Context, Div, ExternalPaths, InteractiveElement, ObjectFit, ParentElement, PathPromptOptions, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Task, div, img, prelude::*, px,
};
use ruqoku_core::project::{AssetName, ItemId, ItemKind, NewImage, Project, TextKind, display_title};
use ruqoku_core::targets::TargetStatus;
use ruqoku_core::text::next_boundary;
use ruqoku_core::{i18n, memos};
use ruqoku_editor::tategaki::{Align, tategaki};
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::{CollectionsEvent, CollectionsPanel};
use crate::popup::{ContextMenuExt, PopupMenuItem};
use crate::project::Thumb;
use crate::scale::{COUNT, TypeScale};
use crate::theme::{Chrome, chrome, over};
use crate::widgets::{self, IconButton};

/// How many portraits a folder shows at a time.
const PAGE: usize = 3;
/// The cover, and the room its title keeps from its edges.
const COVER: (f32, f32) = (58.0, 82.0);
const COVER_ROOM: f32 = 7.0;
/// A character's picture.
const PORTRAIT: (f32, f32) = (52.0, 66.0);

#[derive(Default)]
pub(super) struct Artwork {
    sections_at: Option<u64>,
    sections: Vec<Section>,
    pages: HashMap<ItemId, usize>,
    portraits: HashMap<ItemId, Option<AssetName>>,
    reading: HashMap<ItemId, Task<()>>,
    thumbnails: HashMap<AssetName, Thumb>,
    importing: Option<Task<()>>,
}

struct Section {
    folder: ItemId,
    people: Option<Vec<ItemId>>,
}

impl Artwork {
    /// Each document appears once, under its nearest portrait folder. Keep
    /// the walk out of redraws while thumbnails arrive or the writer types.
    fn refresh_sections(&mut self, p: &Project) {
        if self.sections_at == Some(p.revision()) {
            return;
        }
        self.sections_at = Some(p.revision());
        self.sections.clear();
        let m = p.manifest();
        for root in p.roots().into_iter().filter(|id| *id != m.manuscript) {
            let mut stack = vec![(root, None::<usize>)];
            while let Some((id, mut owner)) = stack.pop() {
                let Some(it) = p.item(&id) else { continue };
                let portraits = it.portraits && p.is_reference_folder(&id);
                if it.kind == ItemKind::Root || portraits {
                    if portraits {
                        owner = Some(self.sections.len());
                    }
                    self.sections.push(Section { folder: id.clone(), people: portraits.then(Vec::new) });
                } else if it.kind == ItemKind::Text
                    && let Some(owner) = owner
                {
                    self.sections[owner].people.as_mut().unwrap().push(id.clone());
                }
                if id != m.trash {
                    stack.extend(p.children(&id).iter().rev().map(|child| (child.clone(), owner)));
                }
            }
        }
        self.pages.retain(|id, _| p.item(id).is_some_and(|it| it.portraits));
    }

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
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Div {
        let lang = cx.lang();
        let stats = self.project.update(cx, |m, cx| m.manuscript_stats(cx));
        let m = self.project.read(cx).project().manifest();
        let (title, author, target, cover) = (m.title.clone(), m.author.clone(), m.targets.manuscript, m.cover.clone());
        let path = cover.clone().and_then(|name| self.thumbnail(name, cx));
        let tip = lang.t("collection.choose_cover");
        let weak = cx.weak_entity();
        // A book without a picture is bound in the theme's colour, darkened
        // with the page where the page is dark.
        let (cloth, ink) = if c.dark && !c.eink {
            (over(c.primary.opacity(0.3), c.bg), c.fg)
        } else {
            (c.primary, c.on_primary)
        };
        let shade = gpui_kit::black().opacity(if c.dark { 0.4 } else { 0.18 });
        let shadow = gpui_kit::BoxShadow::new(px(0.0), px(2.0), shade).blur_radius(px(5.0));
        let book = div()
            .id("project-cover")
            .debug_selector(|| "project-cover".into())
            .role(Role::Button)
            .aria_label(tip.clone())
            .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
            .relative()
            .flex_none()
            .w(px(COVER.0))
            .h(px(COVER.1))
            .rounded(px(2.0))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(if c.eink { c.fg } else { cloth })
            .bg(cloth)
            .when(!c.eink, |d| d.shadow(vec![shadow]))
            .hover(|d| d.border_color(c.accent_text))
            .cursor_pointer()
            .map(|d| match path {
                Some(path) => {
                    let picture = img(path).grayscale(c.eink).object_fit(ObjectFit::Cover);
                    d.child(picture.absolute().inset_0().size_full())
                }
                None => d.child(
                    tategaki(title.clone())
                        .face(Typeface::Serif)
                        .em(COUNT)
                        .pitch(px(18.0))
                        .ink(ink)
                        .columns(2)
                        .align(Align::Centre)
                        .h(px(COVER.1 - 2.0 * COVER_ROOM)),
                ),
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
        let name = div().ui_title().face(Typeface::Serif, cx).truncate().child(title);
        let mut details = div().flex_1().min_w_0().flex().flex_col().gap_1().child(name);
        if !author.is_empty() {
            details = details.child(div().ui_small().truncate().text_color(c.muted).child(author));
        }
        if let Some(stats) = stats {
            let n = stats.counts.primary(self.project.read(cx).project().manifest().primary_count);
            let summary = if let Some(target) = target {
                let progress = TargetStatus::progress(n, target.get(), None);
                details = details.child(widgets::target_bar(progress, None, 4., c));
                format!("{} / {}", i18n::format_int(n), lang.format_chars(target.get()))
            } else {
                let documents = i18n::format_int(stats.documents);
                lang.t_args("collection.extent", &[("n", &documents), ("chars", &lang.format_chars(n))])
            };
            details = details.child(div().truncate().ui_small().text_color(c.muted).child(summary));
        }
        div().flex_none().flex().items_center().p_2().gap_3().child(book).child(details)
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

    /// The project's other folders, each a row that leads to it in the tree.
    /// One that shows portraits is a heading over them.
    pub(super) fn references(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        self.art.refresh_sections(p);
        let mut links = div().flex_none().flex().flex_col();
        for section in 0..self.art.sections.len() {
            let Section { folder, people } = &self.art.sections[section];
            let p = self.project.read(cx).project();
            let Some(item) = p.item(folder) else { continue };
            let title = display_title(item, lang);
            let id = folder.clone();
            let icon = widgets::item_icon(p, item, false);
            let row = div()
                .id(SharedString::from(format!("col-root-{id}")))
                .debug_selector(|| format!("col-root-{id}"))
                .role(Role::Button)
                .aria_label(title.clone())
                .flex_none()
                .h(px(widgets::LIST_ROW))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .ui_list()
                .rounded(px(widgets::CONTROL_RADIUS))
                .cursor_pointer()
                .hover(|d| d.bg(c.hover))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(CollectionsEvent::Reveal(id.clone()))));
            let Some(people) = people else {
                let row = row
                    .when(item.kind != ItemKind::Root, |d| d.pl_5())
                    .child(Icon::new(icon).size(px(17.0)).flex_none().text_color(c.muted))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(widgets::count_badge(p.children(folder).len(), c));
                links = links.child(row);
                continue;
            };
            let (folder, people) = (folder.clone(), people.clone());
            let last = people.len().saturating_sub(1) / PAGE;
            let page = self.art.pages.entry(folder.clone()).or_default();
            *page = (*page).min(last);
            let page = *page;
            let mut head = row
                .mt(px(6.0))
                .child(div().flex_1().min_w_0().truncate().child(title))
                .child(widgets::count_badge(people.len(), c));
            if last > 0 {
                for (next, key, icon) in [
                    (false, "collection.prev_characters", IconName::ChevronLeft),
                    (true, "collection.next_characters", IconName::ChevronRight),
                ] {
                    let id = folder.clone();
                    let end = page == if next { last } else { 0 };
                    head = head.child(
                        widgets::mini_icon(key)
                            .debug_selector(|| format!("{key}-{id}"))
                            .disabled(end)
                            .when(!end, |b| b.text_color(c.muted))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                let page = this.art.pages.entry(id.clone()).or_default();
                                *page = if next { *page + 1 } else { page.saturating_sub(1) };
                                cx.notify();
                            }))
                            .icon_tip(icon, lang.t(key)),
                    );
                }
            }
            links = links.child(head);
            if people.is_empty() {
                links = links.child(
                    div().flex_none().px_2().pb_2().ui_small().text_color(c.muted).child(lang.t("collection.empty")),
                );
                continue;
            }
            let mut gallery = div().flex_none().flex().items_start().gap_1().px_1().pb_2();
            for id in people.iter().skip(page * PAGE).take(PAGE) {
                gallery = gallery.children(self.portrait_tile(id, c, cx));
            }
            links = links.child(gallery);
        }
        links
    }

    /// A character's picture over their name, or the first letter of the name
    /// while there is none.
    fn portrait_tile(&mut self, id: &ItemId, c: &Chrome, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let name = display_title(self.project.read(cx).project().item(id)?, cx.lang());
        let picture = self.portrait(id, cx);
        let face = div()
            .relative()
            .flex_none()
            .w(px(PORTRAIT.0))
            .h(px(PORTRAIT.1))
            .rounded(px(widgets::CONTROL_RADIUS))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(c.track)
            .when(c.eink, |d| d.border_1().border_color(c.border))
            .map(|d| match picture {
                Some(path) => {
                    let picture = img(path).grayscale(c.eink).object_fit(ObjectFit::Cover);
                    d.debug_selector(|| format!("portrait-image-{id}"))
                        .child(picture.absolute().inset_0().size_full())
                }
                None => {
                    let letter = name[..next_boundary(&name, 0)].to_string();
                    d.ui_heading().face(Typeface::Serif, cx).text_color(c.muted).child(letter)
                }
            });
        let open = id.clone();
        Some(
            div()
                .id(SharedString::from(format!("portrait-{id}")))
                .debug_selector(|| format!("portrait-{id}"))
                .role(Role::Button)
                .aria_label(name.clone())
                .flex_1()
                .min_w_0()
                .max_w(px(84.0))
                .p_1()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .rounded(px(widgets::CONTROL_RADIUS))
                .cursor_pointer()
                .hover(|d| d.bg(c.hover))
                .child(face)
                .child(div().w_full().text_center().truncate().ui_small().child(name))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(CollectionsEvent::OpenItem { item: open.clone(), focus: true })
                })),
        )
    }
}
