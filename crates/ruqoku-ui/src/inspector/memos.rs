use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{
    Bounds, DragMoveEvent, Empty, EntityId, ExternalPaths, MouseDownEvent, PathPromptOptions, Pixels, Point, canvas,
    fill, point, size,
};
use ruqoku_core::memos::{SEPARATOR, encode, parse};
use ruqoku_core::project::{AssetName, NewImage};

use super::*;

pub(super) struct Memo {
    pub input: Entity<TextareaState>,
    images: Vec<AssetName>,
    // The first input also follows an empty web bookmark's Notes field.
    visible: bool,
    importing: usize,
    _subs: [Subscription; 2],
}

impl Memo {
    fn id(&self) -> EntityId {
        self.input.entity_id()
    }
}

#[derive(Default)]
pub(super) struct Memos {
    // Keep the whole notes file for each floating memo, not just its
    // paragraph: editing it must preserve its siblings after navigation.
    pub books: HashMap<ItemId, Vec<Memo>>,
    floating: Vec<(EntityId, Point<Pixels>)>,
    grab: Point<Pixels>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    thumbnails: HashMap<AssetName, Thumb>,
}

impl Memos {
    fn floating(&self, key: EntityId) -> bool {
        self.floating.iter().any(|(id, _)| *id == key)
    }

    fn find(&self, key: EntityId) -> Option<(&ItemId, usize)> {
        self.books.iter().find_map(|(id, memos)| memos.iter().position(|m| m.id() == key).map(|i| (id, i)))
    }

    fn text(&self, id: &ItemId, cx: &App) -> String {
        self.books[id].iter().map(|m| encode(&m.input.read(cx).value(), &m.images)).collect::<Vec<_>>().join(SEPARATOR)
    }
}

struct DragMemo {
    key: EntityId,
    offset: Cell<Point<Pixels>>,
}

struct MoveMemo(EntityId);

struct Preview(String);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        div()
            .font(crate::app::interface_font(cx))
            .w(px(250.0))
            .p_3()
            .bg(c.card)
            .rounded_md()
            .shadow_md()
            .ui_body()
            .text_color(c.fg)
            .child(div().truncate().child(self.0.clone()))
    }
}

impl Inspector {
    fn new_memo(&self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) -> Memo {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12));
        let item = id.clone();
        let placeholder = widgets::placeholder(&input, "inspector.memo_hint", window, cx);
        let change = cx.subscribe(&input, move |this, input, ev: &InputEvent, cx| match ev {
            InputEvent::Change => this.save_memos(&item, cx),
            InputEvent::Focus => input.update(cx, |s, cx| s.set_selection_focus(None, cx)),
            _ => {}
        });
        Memo { input, images: Vec::new(), visible: true, importing: 0, _subs: [placeholder, change] }
    }

    pub(super) fn sync_memos(&mut self, id: &ItemId, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.memos.books.contains_key(id) && self.memos.text(id, cx) == text {
            return;
        }
        let mut old = self.memos.books.remove(id).unwrap_or_default().into_iter();
        let mut rows = Vec::new();
        for part in text.split(SEPARATOR) {
            let mut memo = old.next().unwrap_or_else(|| self.new_memo(id, window, cx));
            let parsed = parse(part);
            if memo.input.read(cx).value().as_ref() != parsed.text {
                memo.input.update(cx, |s, cx| s.set_value(parsed.text.to_owned(), window, cx));
            }
            memo.visible = !text.is_empty() || self.memos.floating(memo.id());
            memo.images = parsed.images;
            for image in &memo.images {
                self.load_thumbnail(image.clone(), cx);
            }
            rows.push(memo);
        }
        self.memos.books.insert(id.clone(), rows);
        self.prune_memos(cx);
        self.memos_changed(cx);
    }

    pub(super) fn prune_memos(&mut self, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let current = self.one().cloned();
        let Memos { books, floating, .. } = &mut self.memos;
        books.retain(|id, book| {
            p.item(id).is_some()
                && (Some(id) == current.as_ref()
                    || book.iter().any(|m| m.importing > 0 || floating.iter().any(|(key, _)| *key == m.id())))
        });
        let before = floating.len();
        floating.retain(|(key, _)| books.values().flatten().any(|m| m.id() == *key));
        if before != floating.len() {
            cx.emit(InspectorEvent::FloatingChanged);
        }
    }

    fn memos_changed(&self, cx: &mut Context<Self>) {
        if !self.memos.floating.is_empty() {
            cx.emit(InspectorEvent::FloatingChanged);
        }
        cx.notify();
    }

    fn save_memos(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if !self.memos.books.contains_key(id) || self.project.read(cx).project().item(id).is_none() {
            return;
        }
        let text = self.memos.text(id, cx);
        self.project.update(cx, |p, cx| p.save_plain(id, TextKind::Notes, &text, cx));
        if self.one() == Some(id) {
            self.modified = Some((id.clone(), Some(Timestamp::now())));
        }
        self.memos_changed(cx);
    }

    fn memo_row(&self, index: usize, cx: &App) -> usize {
        // The synopsis and memo heading always precede the rows; roots omit the pickers.
        index + 2 + usize::from(self.metadata_items(cx).next().is_some())
    }

    fn add_memo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<EntityId> {
        let id = self.texts_of.clone()?;
        let book = self.memos.books.get(&id)?;
        if book
            .last()
            .is_none_or(|m| !m.input.read(cx).value().is_empty() || !m.images.is_empty() || self.memos.floating(m.id()))
        {
            let memo = self.new_memo(&id, window, cx);
            self.memos.books.get_mut(&id)?.push(memo);
        }
        let book = self.memos.books.get_mut(&id)?;
        let i = book.len() - 1;
        book[i].visible = true;
        let input = book[i].input.clone();
        self.scroll.scroll_to_item(self.memo_row(i, cx));
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
        Some(input.entity_id())
    }

    fn delete_memo(&mut self, key: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let confirm = widgets::confirm(&cx.t("inspector.delete_memo"), None, "inspector.delete", window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if !confirm.await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let Some((id, index)) = this.memos.find(key) else { return };
                let id = id.clone();
                this.memos.books.get_mut(&id).unwrap().remove(index);
                if this.memos.books[&id].is_empty() {
                    let mut blank = this.new_memo(&id, window, cx);
                    blank.visible = false;
                    this.memos.books.insert(id.clone(), vec![blank]);
                }
                if this.one() == Some(&id) {
                    this.notes = this.memos.books[&id][0].input.clone();
                }
                this.save_memos(&id, cx);
                this.prune_memos(cx);
            });
        })
        .detach();
    }

    pub(super) fn reveal_memo(&self, mut line: usize, cx: &App) -> Option<(Entity<TextareaState>, usize)> {
        for (i, memo) in self.memos.books.get(self.one()?)?.iter().enumerate() {
            let lines = memo.input.read(cx).value().split('\n').count();
            if line < lines {
                self.scroll.scroll_to_item(self.memo_row(i, cx));
                return Some((memo.input.clone(), line));
            }
            line -= lines;
        }
        None
    }

    fn choose_images(&mut self, key: EntityId, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("inspector.attach").into());
        let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = files.await {
                let _ = this.update(cx, |this, cx| this.attach(key, paths, cx));
            }
        })
        .detach();
    }

    fn attach(&mut self, key: EntityId, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some((id, index)) = self.memos.find(key) else { return };
        let id = id.clone();
        self.memos.books.get_mut(&id).unwrap()[index].importing += 1;
        cx.spawn(async move |this, cx| {
            for path in paths {
                let result = cx.background_spawn(async move { NewImage::from_file(&path, false) }).await;
                let _ = this.update(cx, |this, cx| {
                    let Some((_, index)) = this.memos.find(key) else { return };
                    match result.and_then(|image| this.project.read(cx).project().store_memo_image(image)) {
                        Ok(name) => {
                            this.memos.books.get_mut(&id).unwrap()[index].images.push(name.clone());
                            this.load_thumbnail(name, cx);
                            this.save_memos(&id, cx);
                        }
                        Err(e) => this.notices.update(cx, |n, cx| n.error(e.message(cx.lang()), cx)),
                    }
                });
            }
            let _ = this.update(cx, |this, cx| {
                if let Some((_, index)) = this.memos.find(key) {
                    this.memos.books.get_mut(&id).unwrap()[index].importing -= 1;
                    this.prune_memos(cx);
                }
            });
        })
        .detach();
    }

    fn load_thumbnail(&mut self, name: AssetName, cx: &mut Context<Self>) {
        if self.memos.thumbnails.contains_key(&name) {
            return;
        }
        self.memos.thumbnails.insert(name.clone(), Thumb::Pending);
        let source = self.project.read(cx).project().memo_image(&name);
        let task = cx.background_spawn(async move { source.thumbnail(640) });
        cx.spawn(async move |this, cx| {
            let thumb = task.await.map(Thumb::Ready).unwrap_or_else(Thumb::Failed);
            let _ = this.update(cx, |this, cx| {
                this.memos.thumbnails.insert(name, thumb);
                this.memos_changed(cx);
            });
        })
        .detach();
    }

    fn place_memo(&mut self, key: EntityId, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.memos.floating.retain(|(k, _)| *k != key);
        if let Some(at) = at {
            self.memos.floating.push((key, at));
        }
        self.prune_memos(cx);
        cx.emit(InspectorEvent::FloatingChanged);
        cx.notify();
    }

    fn drop_memo(&mut self, drag: &DragMemo, window: &mut Window, cx: &mut Context<Self>) {
        let position = window.mouse_position() - self.memos.bounds.get().origin - drag.offset.get();
        self.place_memo(drag.key, Some(position), cx);
    }

    fn move_sheet(&mut self, key: EntityId, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let sheets = &mut self.memos.floating;
        let Some(i) = sheets.iter().rposition(|(id, _)| *id == key) else { return };
        sheets[i].1 = pointer - self.memos.bounds.get().origin - self.memos.grab;
        // Bring the sheet to the front without changing the order of the others.
        sheets[i..].rotate_left(1);
        cx.emit(InspectorEvent::FloatingChanged);
    }

    fn grip(&self, memo: &Memo, origin: Option<Point<Pixels>>, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = memo.id();
        let c = chrome(cx);
        let grip = div()
            .id("memo-grip")
            .cursor_grab()
            .flex()
            .items_center()
            .justify_center()
            .h(px(30.0))
            .text_color(c.accent_text)
            .hover(|d| d.bg(c.selected).rounded_md());
        if let Some(origin) = origin {
            let inspector = cx.weak_entity();
            return grip
                .debug_selector(|| "floating-grip".into())
                .flex_1()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                        // Measure at press, not after the pointer crosses the drag threshold.
                        this.memos.grab = ev.position - this.memos.bounds.get().origin - origin;
                    }),
                )
                .on_drag(MoveMemo(key), move |_, _, window, cx| {
                    let _ = inspector.update(cx, |this, cx| this.move_sheet(key, window.mouse_position(), cx));
                    cx.new(|_| Empty)
                })
                .child(div().w(px(38.0)).h(px(3.0)).rounded_full().bg(c.muted.opacity(0.5)));
        }
        let text = memo.input.read(cx).value().to_string();
        let label = if text.is_empty() { cx.t("inspector.memos") } else { text };
        let tip = cx.t("inspector.float_memo");
        grip.debug_selector(|| "memo-grip".into())
            .w(px(24.0))
            .flex_none()
            .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
            .on_drag(DragMemo { key, offset: Cell::default() }, move |drag, offset, _, cx| {
                drag.offset.set(offset);
                cx.new(|_| Preview(label.clone()))
            })
            .child(Icon::new(IconName::FileText).small())
    }

    fn menu(&self, key: EntityId, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let weak = cx.weak_entity();
        let tip = lang.t("inspector.memo_menu");
        widgets::tip(
            "memo-menu",
            widgets::button("memo-menu")
                .ghost()
                .small()
                .icon(gpui_kit::assets::IconName::EllipsisVertical)
                .accessibility_label(tip.clone())
                .dropdown_menu(move |menu, _, _| {
                    let (attach, float, delete) = (weak.clone(), weak.clone(), weak.clone());
                    menu.item(PopupMenuItem::new(lang.t("inspector.attach")).on_click(move |_, _, cx| {
                        let _ = attach.update(cx, |this, cx| this.choose_images(key, cx));
                    }))
                    .item(PopupMenuItem::new(lang.t("inspector.float_memo")).on_click(move |_, _, cx| {
                        let _ = float.update(cx, |this, cx| {
                            let shift = px(20.0 + (this.memos.floating.len() % 8) as f32 * 24.0);
                            this.place_memo(key, Some(point(shift, shift)), cx);
                        });
                    }))
                    .separator()
                    .item(PopupMenuItem::new(lang.t("inspector.delete")).on_click(move |_, w, cx| {
                        let _ = delete.update(cx, |this, cx| this.delete_memo(key, w, cx));
                    }))
                }),
            tip,
        )
    }

    fn memo_content(&self, memo: &Memo, cx: &mut Context<Self>) -> Div {
        let key = memo.id();
        let c = chrome(cx);
        let mut contents = div().flex().flex_col().flex_1().min_w_0().child(
            Textarea::new(&memo.input)
                .small()
                .aria_label(cx.t("inspector.memos"))
                .bg(gpui_kit::transparent_black())
                .border_0()
                .px_1()
                .py_1(),
        );
        for (i, image) in memo.images.iter().enumerate() {
            let frame = div()
                .relative()
                .mx_1()
                .my_1()
                .h(px(132.0))
                .flex_none()
                .rounded_md()
                .bg(c.surround)
                .flex()
                .items_center()
                .justify_center();
            let frame = match self.memos.thumbnails.get(image) {
                Some(Thumb::Ready(path)) => frame.child(
                    img(path.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .debug_selector(|| "memo-image".into())
                        .object_fit(ObjectFit::Contain),
                ),
                Some(Thumb::Failed(_)) => {
                    frame.child(Icon::new(gpui_kit::assets::IconName::ImageOff).text_color(c.muted))
                }
                _ => frame,
            };
            contents = contents.child(
                frame.child(
                    div().absolute().top_1().right_1().rounded_md().bg(c.card).child(
                        widgets::button(("detach", i))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let Some((id, index)) = this.memos.find(key) else { return };
                                let id = id.clone();
                                this.memos.books.get_mut(&id).unwrap()[index].images.remove(i);
                                this.save_memos(&id, cx);
                            }))
                            .icon_tip(IconName::Close, cx.t("inspector.detach")),
                    ),
                ),
            );
        }
        contents
    }

    fn memo_frame(&self, memo: &Memo, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = memo.id();
        let c = chrome(cx);
        let focused = memo.input.read(cx).focus_handle(cx).is_focused(window);
        div()
            .id(("memo", key))
            .flex_none()
            .rounded(px(7.0))
            .bg(c.card)
            .border_1()
            .border_color(if focused { c.accent_text } else { c.card_edge })
            .hover(|d| d.border_color(c.accent_text.opacity(0.6)))
            .drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(c.selected).border_color(c.accent_text))
            .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                this.attach(key, files.paths().to_vec(), cx);
            }))
    }

    fn dock_button(&self, key: EntityId, cx: &mut Context<Self>) -> impl IntoElement {
        widgets::button("dock-memo")
            .ghost()
            .small()
            .debug_selector(|| "dock-memo".into())
            .on_click(cx.listener(move |this, _, _, cx| this.place_memo(key, None, cx)))
            .icon_tip(Icon::empty().path(crate::app::PANEL_RIGHT), cx.t("inspector.dock_memo"))
    }

    pub(super) fn memo_rows(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(book) = self.texts_of.as_ref().and_then(|id| self.memos.books.get(id)) else { return Vec::new() };
        let c = chrome(cx);
        let count = book.iter().filter(|m| m.visible).count();
        let mut rows = vec![
            widgets::strong(div().pt_2().px_1().flex_none().flex().items_center().gap_2().ui_body())
                .child(Icon::empty().path(crate::app::MEMOS).small().text_color(c.accent_text))
                .child(cx.t("inspector.memos"))
                .child(div().ui_small().text_color(c.muted).child(format!("({count})")))
                .into_any_element(),
        ];
        for (i, memo) in book.iter().filter(|m| m.visible).enumerate() {
            let key = memo.id();
            let floating = self.memos.floating(key);
            let row = self
                .memo_frame(memo, window, cx)
                .debug_selector(move || format!("memo-{i}"))
                .flex()
                .map(|d| if floating { d.items_center() } else { d.items_start() })
                .px_1()
                .py_1()
                .shadow_sm()
                .child(self.grip(memo, None, cx));
            let row = if floating {
                let text = memo.input.read(cx).value().to_string();
                row.child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .px_1()
                        .truncate()
                        .ui_body()
                        .line_height(px(18.0))
                        .text_color(c.muted)
                        .child(if text.is_empty() { cx.t("inspector.dock_memo") } else { text }),
                )
                .child(self.dock_button(key, cx))
            } else {
                row.child(self.memo_content(memo, cx)).child(self.menu(key, cx))
            };
            rows.push(row.into_any_element());
        }
        let add = cx.t("inspector.add_memo");
        rows.push(
            div()
                .id("add-memo")
                .debug_selector(|| "add-memo".into())
                .role(Role::Button)
                .aria_label(add.clone())
                .relative()
                .h(px(40.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .gap_1p5()
                .cursor_pointer()
                .ui_small()
                .text_color(c.accent_text)
                .hover(|s| s.bg(c.selected))
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(c.selected))
                .on_drop(cx.listener(|this, files: &ExternalPaths, w, cx| {
                    cx.stop_propagation();
                    if let Some(key) = this.add_memo(w, cx) {
                        this.attach(key, files.paths().to_vec(), cx);
                    }
                }))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.add_memo(window, cx);
                }))
                .child(dotted_border(c.accent_text.opacity(0.65)))
                .child(Icon::new(IconName::Plus).small())
                .child(add)
                .into_any_element(),
        );
        rows
    }

    // This surface is mounted by the workspace, even when the inspector
    // itself isn't in the element tree.
    pub(crate) fn memo_surface(
        &self,
        panes: AnyElement,
        covered: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let bounds = self.memos.bounds.clone();
        let area = bounds.get();
        let floating = !self.memos.floating.is_empty();
        let probe = canvas(
            move |rect, window, _| {
                if bounds.replace(rect) != rect && floating {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .right(px(covered));
        let mut surface = div()
            .id("memo-surface")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .overflow_hidden()
            .child(panes)
            .child(probe)
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<MoveMemo>, _, cx| {
                this.move_sheet(ev.drag(cx).0, ev.event.position, cx);
            }))
            .on_drop(cx.listener(Self::drop_memo));
        let c = chrome(cx);
        for &(key, position) in &self.memos.floating {
            let Some((id, index)) = self.memos.find(key) else { continue };
            let memo = &self.memos.books[id][index];
            let width = px(294.0).min(area.size.width);
            let height = px(382.0).min(area.size.height);
            let left = position.x.clamp(px(0.0), (area.size.width - width).max(px(0.0)));
            let top = position.y.clamp(px(0.0), (area.size.height - px(155.0)).max(px(0.0)));
            let note = self
                .memo_frame(memo, window, cx)
                .debug_selector(|| "floating-memo".into())
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .max_h(height.min(area.size.height - top))
                .shadow_lg()
                .occlude()
                .overflow_hidden()
                .flex()
                .flex_col()
                // A memo dragged out of the inspector can land on another sheet.
                .on_drop(cx.listener(Self::drop_memo))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .pr_1()
                        .child(self.grip(memo, Some(point(left, top)), cx))
                        .child(
                            widgets::button("float-attach")
                                .ghost()
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| this.choose_images(key, cx)))
                                .icon_tip(gpui_kit::assets::IconName::Image, cx.t("inspector.attach")),
                        )
                        .child(self.dock_button(key, cx)),
                )
                .child(
                    div().id("memo-paper").relative().min_h_0().overflow_y_scroll().child(
                        div()
                            .min_h(px(122.0))
                            .relative()
                            .pl_6()
                            .pr_2()
                            .pb_3()
                            .child(ruling(c.muted.opacity(0.14), c.accent_text.opacity(0.33)))
                            .child(self.memo_content(memo, cx)),
                    ),
                );
            surface = surface.child(note);
        }
        surface
    }
}

fn ruling(line: Hsla, margin: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let mut y = bounds.top() + px(25.0);
            while y < bounds.bottom() {
                window.paint_quad(fill(Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.0))), line));
                y += px(20.0);
            }
            let at = bounds.origin + point(px(19.0), px(0.0));
            window.paint_quad(fill(Bounds::new(at, size(px(1.0), bounds.size.height)), margin));
        },
    )
    .absolute()
    .inset_0()
}

fn dotted_border(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let mut dot = |x, y| {
                let rect = Bounds::new(point(x, y), size(px(2.0), px(2.0)));
                window.paint_quad(fill(rect, color).corner_radii(px(1.0)));
            };
            let w = b.size.width - px(2.0);
            let h = b.size.height - px(2.0);
            let n = (w.as_f32() / 5.0).round().max(1.0) as usize;
            for i in 1..n {
                let x = b.left() + w * (i as f32 / n as f32);
                dot(x, b.top());
                dot(x, b.top() + h);
            }
            for i in 1..8 {
                let y = b.top() + h * (i as f32 / 8.0);
                dot(b.left(), y);
                dot(b.left() + w, y);
            }
        },
    )
    .absolute()
    .inset_0()
}
