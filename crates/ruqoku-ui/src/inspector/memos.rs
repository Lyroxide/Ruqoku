use std::path::PathBuf;

use gpui_kit::{Empty, EntityId, EntityInputHandler, ExternalPaths, PathPromptOptions, WeakEntity};
use ruqoku_core::images::ImageError;
use ruqoku_core::memos::{MemoRef, SEPARATOR, encode, parse};
use ruqoku_core::project::{AssetName, NewImage};
use ruqoku_editor::Typeface;

use super::paper::{self, CarriedMemo, Lift, MemoAct, Picture};
use super::*;
use crate::workspace::deferred::{Deferred, Finished};

pub(crate) const CARD_LINES: usize = 12;
const ROWS_BEFORE_MEMOS: usize = 2;

pub(super) struct Memo {
    pub input: Entity<TextareaState>,
    images: Vec<AssetName>,
    // The first input also follows an empty web bookmark's Notes field.
    visible: bool,
    importing: usize,
    max_lines: usize,
    _subs: [Subscription; 2],
}

impl Memo {
    fn field_id(&self) -> EntityId {
        self.input.entity_id()
    }

    fn is_blank(&self, cx: &App) -> bool {
        self.input.read(cx).value().is_empty() && self.images.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Memos {
    pub whole_notes: HashMap<ItemId, Vec<Memo>>,
    reading: HashSet<ItemId>,
    spared_from_pruning: Option<ItemId>,
    awaiting_restore: HashSet<ItemId>,
    imports: Deferred,
    out: HashMap<MemoRef, bool>,
    pictures: HashMap<AssetName, Picture>,
}

impl Memos {
    fn find(&self, field: EntityId) -> Option<MemoRef> {
        self.whole_notes.iter().find_map(|(id, memos)| {
            memos.iter().position(|m| m.field_id() == field).map(|i| MemoRef::new(id.clone(), i))
        })
    }

    fn at(&self, at: &MemoRef) -> Option<&Memo> {
        self.whole_notes.get(&at.item)?.get(at.index)
    }

    fn at_mut(&mut self, at: &MemoRef) -> Option<&mut Memo> {
        self.whole_notes.get_mut(&at.item)?.get_mut(at.index)
    }

    fn text(&self, id: &ItemId, cx: &App) -> String {
        let book = self.whole_notes.get(id).map(Vec::as_slice).unwrap_or_default();
        book.iter().map(|m| encode(&m.input.read(cx).value(), &m.images)).collect::<Vec<_>>().join(SEPARATOR)
    }

    fn picture(&self, name: &AssetName) -> Picture {
        self.pictures.get(name).cloned().unwrap_or_else(|| Picture::without_image(Thumb::Pending))
    }
}

pub(crate) enum MemosRead {
    Already,
    /// Ends with whether they could be read.
    Reading(Task<bool>),
}

pub(crate) struct Written {
    pub input: Entity<TextareaState>,
    pub pictures: Vec<Picture>,
}

pub(crate) fn writing(input: &Entity<TextareaState>, label: String, cx: &App) -> Div {
    let field = Textarea::new(input)
        .with_size(gpui_kit::component::Size::XSmall)
        .appearance(false)
        .aria_label(label)
        .face(Typeface::Pencil, cx)
        .ui_list()
        .line_height(px(28.0));
    // The field keeps this much of its box on each side to itself.
    div().mx(px(-4.0)).child(field)
}

impl Inspector {
    fn new_memo(&self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) -> Memo {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, CARD_LINES));
        let item = id.clone();
        let placeholder = widgets::placeholder(&input, "inspector.memo_hint", window, cx);
        let change = cx.subscribe(&input, move |this, input, ev: &InputEvent, cx| match ev {
            InputEvent::Change => this.save_memos(&item, cx),
            InputEvent::Focus => input.update(cx, |s, cx| s.set_selection_focus(None, cx)),
            _ => {}
        });
        Memo {
            input,
            images: Vec::new(),
            visible: true,
            importing: 0,
            max_lines: CARD_LINES,
            _subs: [placeholder, change],
        }
    }

    pub(super) fn sync_memos(&mut self, id: &ItemId, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.memos.whole_notes.contains_key(id) && self.memos.text(id, cx) == text {
            return;
        }
        let mut old = self.memos.whole_notes.remove(id).unwrap_or_default().into_iter();
        let mut rows = Vec::new();
        for (i, part) in text.split(SEPARATOR).enumerate() {
            let mut memo = old.next().unwrap_or_else(|| self.new_memo(id, window, cx));
            let parsed = parse(part);
            if memo.input.read(cx).value().as_ref() != parsed.text {
                memo.input.update(cx, |s, cx| s.set_value(parsed.text.to_owned(), window, cx));
            }
            memo.visible = !text.is_empty() || self.memos.out.contains_key(&MemoRef::new(id.clone(), i));
            memo.images = parsed.images;
            for image in &memo.images {
                self.load_picture(image.clone(), cx);
            }
            rows.push(memo);
        }
        self.memos.whole_notes.insert(id.clone(), rows);
        self.prune_memos(cx);
        self.memos_changed(cx);
    }

    pub(super) fn prune_memos(&mut self, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let current = self.one().cloned();
        let Memos { whole_notes, out, spared_from_pruning, awaiting_restore, .. } = &mut self.memos;
        whole_notes.retain(|id, book| {
            p.item(id).is_some()
                && (Some(id) == current.as_ref()
                    || Some(id) == spared_from_pruning.as_ref()
                    || awaiting_restore.contains(id)
                    || out.keys().any(|at| at.item == *id)
                    || book.iter().any(|m| m.importing > 0))
        });
    }

    fn memos_changed(&self, cx: &mut Context<Self>) {
        if !self.memos.out.is_empty() {
            cx.emit(InspectorEvent::MemosChanged);
        }
        cx.notify();
    }

    fn save_memos(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if !self.memos.whole_notes.contains_key(id) || self.project.read(cx).project().item(id).is_none() {
            return;
        }
        let text = self.memos.text(id, cx);
        self.project.update(cx, |p, cx| p.save_plain(id, TextKind::Notes, &text, cx));
        if self.one() == Some(id) {
            self.modified = Some((id.clone(), Some(Timestamp::now())));
        }
        self.memos_changed(cx);
    }

    /// Takes in what an input method still composes in the synopsis or on a
    /// memo. A field tells of its text only once that is settled.
    pub(super) fn commit_composing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.synopsis.read(cx).is_composing() {
            self.synopsis.update(cx, |s, cx| s.unmark_text(window, cx));
            self.save_synopsis(cx);
        }
        let mut composing = Vec::new();
        for (id, book) in &self.memos.whole_notes {
            let inputs = book.iter().map(|m| &m.input);
            composing.extend(inputs.filter(|i| i.read(cx).is_composing()).map(|i| (id.clone(), i.clone())));
        }
        for (id, input) in composing {
            input.update(cx, |s, cx| s.unmark_text(window, cx));
            self.save_memos(&id, cx);
        }
    }

    fn with_memos(
        &mut self,
        id: &ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.memos.whole_notes.contains_key(id) {
            return then(self, window, cx);
        }
        let project = self.project.read(cx).project();
        if project.item(id).is_none() {
            return;
        }
        let (id, file) = (id.clone(), project.plain_file(id, TextKind::Notes));
        self.memos.reading.insert(id.clone());
        let read = cx.background_spawn(async move { file.read() });
        cx.spawn_in(window, async move |this, cx| {
            let notes = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.memos.reading.remove(&id);
                if this.project.read(cx).project().item(&id).is_none() {
                    return;
                }
                if !this.memos.whole_notes.contains_key(&id) {
                    match notes {
                        Ok(text) => this.sync_memos(&id, &text, window, cx),
                        Err(e) => return this.read_failed(&e, cx),
                    }
                }
                if this.memos.whole_notes.contains_key(&id) {
                    then(this, window, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn read_memos(
        &mut self,
        id: &ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MemosRead {
        if self.memos.whole_notes.contains_key(id) {
            return MemosRead::Already;
        }
        self.memos.awaiting_restore.insert(id.clone());
        let (done, read) = async_channel::bounded(1);
        self.with_memos(id, window, cx, move |_, _, _| {
            let _ = done.try_send(());
        });
        let id = id.clone();
        MemosRead::Reading(cx.spawn(async move |this, cx| {
            let were_read = read.recv().await.is_ok();
            if !were_read {
                let _ = this.update(cx, |this, _| this.memos.awaiting_restore.remove(&id));
            }
            were_read
        }))
    }

    pub(crate) fn set_memos_out(&mut self, out: Vec<(MemoRef, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        let out: HashMap<MemoRef, bool> = out.into_iter().collect();
        if self.memos.out == out {
            return;
        }
        self.memos.out = out;
        let items: HashSet<ItemId> = self.memos.out.keys().map(|at| at.item.clone()).collect();
        for id in items {
            if !self.memos.whole_notes.contains_key(&id) && self.memos.reading.insert(id.clone()) {
                self.with_memos(&id, window, cx, |_, _, _| {});
            }
        }
        let home: Vec<MemoRef> = self
            .memos.whole_notes
            .iter()
            .flat_map(|(id, book)| (0..book.len()).map(move |i| MemoRef::new(id.clone(), i)))
            .filter(|at| !self.memos.out.contains_key(at))
            .collect();
        for at in home {
            self.fit_memo(&at, CARD_LINES, cx);
        }
        self.prune_memos(cx);
        cx.notify();
    }

    pub(crate) fn has_memos_of(&self, id: &ItemId) -> bool {
        self.memos.whole_notes.contains_key(id)
    }

    pub(crate) fn written(&self, at: &MemoRef) -> Option<Written> {
        let memo = self.memos.at(at)?;
        let pictures = memo.images.iter().map(|name| self.memos.picture(name)).collect();
        Some(Written { input: memo.input.clone(), pictures })
    }

    pub(crate) fn memo_image(&self, at: &MemoRef, i: usize) -> Option<AssetName> {
        self.memos.at(at)?.images.get(i).cloned()
    }

    pub(crate) fn fit_memo(&mut self, at: &MemoRef, max_lines: usize, cx: &mut Context<Self>) {
        let Some(memo) = self.memos.at_mut(at).filter(|m| m.max_lines != max_lines) else { return };
        memo.max_lines = max_lines;
        memo.input.update(cx, |s, cx| s.set_auto_grow(1, max_lines.max(1), cx));
    }

    pub(crate) fn set_taking(&mut self, taking: bool, cx: &mut Context<Self>) {
        if self.taking != taking {
            self.taking = taking;
            cx.notify();
        }
    }

    fn memo_row(index: usize) -> usize {
        ROWS_BEFORE_MEMOS + index
    }

    fn add_memo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<MemoRef> {
        let id = self.texts_of.clone()?;
        let last = self.memos.whole_notes.get(&id)?.len().checked_sub(1);
        let last = last.map(|i| MemoRef::new(id.clone(), i));
        let blank = |at: &MemoRef| {
            !self.memos.out.contains_key(at) && self.memos.at(at).is_some_and(|m| m.is_blank(cx))
        };
        if !last.as_ref().is_some_and(blank) {
            let memo = self.new_memo(&id, window, cx);
            self.memos.whole_notes.get_mut(&id)?.push(memo);
        }
        let index = self.memos.whole_notes.get(&id)?.len() - 1;
        let at = MemoRef::new(id, index);
        let memo = self.memos.at_mut(&at)?;
        memo.visible = true;
        let input = memo.input.clone();
        self.scroll.scroll_to_item(Self::memo_row(index));
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
        Some(at)
    }

    fn follow_first(&mut self, id: &ItemId) {
        if self.texts_of.as_ref() == Some(id)
            && let Some(first) = self.memos.whole_notes.get(id).and_then(|book| book.first())
        {
            self.notes = first.input.clone();
        }
    }

    pub(crate) fn remove_memo(&mut self, at: &MemoRef, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let gone = encode(&self.memos.at(at)?.input.read(cx).value(), &self.memos.at(at)?.images);
        self.memos.whole_notes.get_mut(&at.item)?.remove(at.index);
        if self.memos.whole_notes.get(&at.item).is_some_and(Vec::is_empty) {
            let mut blank = self.new_memo(&at.item, window, cx);
            blank.visible = false;
            self.memos.whole_notes.insert(at.item.clone(), vec![blank]);
        }
        self.memos.spared_from_pruning = Some(at.item.clone());
        self.follow_first(&at.item);
        self.save_memos(&at.item, cx);
        Some(gone)
    }

    pub(crate) fn insert_memo(
        &mut self,
        at: &MemoRef,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let mut memo = self.new_memo(&at.item, window, cx);
        let parsed = parse(text);
        memo.input.update(cx, |s, cx| s.set_value(parsed.text.to_owned(), window, cx));
        memo.images = parsed.images;
        for image in &memo.images {
            self.load_picture(image.clone(), cx);
        }
        let book = self.memos.whole_notes.get_mut(&at.item)?;
        book.retain(|m| m.visible);
        let index = at.index.min(book.len());
        book.insert(index, memo);
        self.memos.spared_from_pruning = Some(at.item.clone());
        self.memos.awaiting_restore.remove(&at.item);
        self.follow_first(&at.item);
        self.save_memos(&at.item, cx);
        Some(index)
    }

    fn memo_of_line(&self, id: &ItemId, mut line: usize, cx: &App) -> Option<(usize, usize)> {
        for (i, memo) in self.memos.whole_notes.get(id)?.iter().enumerate() {
            let lines = memo.input.read(cx).value().split('\n').count();
            if line < lines {
                return Some((i, line));
            }
            line -= lines;
        }
        None
    }

    pub(super) fn reveal_memo(&self, line: usize, cx: &App) -> Option<(Entity<TextareaState>, usize)> {
        let id = self.one()?;
        let (index, line) = self.memo_of_line(id, line, cx)?;
        self.scroll.scroll_to_item(Self::memo_row(index));
        Some((self.memos.whole_notes.get(id)?.get(index)?.input.clone(), line))
    }

    pub(crate) fn show_match(
        &mut self,
        id: &ItemId,
        line: usize,
        range: Range<usize>,
        cards: bool,
        shown_while: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.memos.spared_from_pruning = Some(id.clone());
        let item = id.clone();
        self.with_memos(id, window, cx, move |this, window, cx| {
            this.unreveal(cx);
            let Some((index, on)) = this.memo_of_line(&item, line, cx) else { return };
            let at = MemoRef::new(item, index);
            if cards && this.texts_of.as_ref() == Some(&at.item) && !this.memos.out.contains_key(&at) {
                return this.reveal(at.item, TextKind::Notes, line, range, shown_while, window, cx);
            }
            let Some(memo) = this.memos.at(&at) else { return };
            memo.input.clone().update(cx, |s, cx| select(s, on, range, shown_while, cx));
            cx.emit(InspectorEvent::Memo(at, MemoAct::Out));
        });
    }

    pub(crate) fn choose_images(&mut self, at: &MemoRef, cx: &mut Context<Self>) {
        let Some(field) = self.memos.at(at).map(Memo::field_id) else { return };
        let prompt = Some(cx.t("inspector.attach").into());
        let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = files.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(at) = this.memos.find(field) {
                        this.attach(&at, paths, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn attach(&mut self, at: &MemoRef, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(memo) = self.memos.at_mut(at) else { return };
        memo.importing += paths.len();
        let field = memo.field_id();
        let mut before = None::<Finished>;
        for path in paths {
            let (file, earlier) = (path.clone(), before.take());
            let import = cx.spawn(async move |this, cx| {
                if let Some(earlier) = earlier {
                    earlier.wait().await;
                }
                let result = cx.background_spawn(async move { NewImage::from_file(&file, false) }).await;
                let _ = this.update(cx, |this, cx| {
                    let Some(at) = this.memos.find(field) else { return };
                    match result.and_then(|image| this.project.read(cx).project().store_memo_image(image)) {
                        Ok(name) => {
                            if let Some(memo) = this.memos.at_mut(&at) {
                                memo.images.push(name.clone());
                            }
                            this.load_picture(name, cx);
                            this.save_memos(&at.item, cx);
                        }
                        Err(e) => this.notices.update(cx, |n, cx| n.error(e.message(cx.lang()), cx)),
                    }
                    if let Some(memo) = this.memos.at_mut(&at) {
                        memo.importing -= 1;
                        this.prune_memos(cx);
                    }
                });
            });
            before = Some(self.import(path, import, cx));
        }
    }

    pub(crate) fn import(&mut self, path: PathBuf, task: Task<()>, cx: &mut Context<Self>) -> Finished {
        self.project.read(cx).queue().expect_write();
        self.memos.imports.add(path, task, cx)
    }

    pub(crate) fn imports(&self) -> &Deferred {
        &self.memos.imports
    }

    pub(crate) fn detach_image(&mut self, at: &MemoRef, i: usize, cx: &mut Context<Self>) {
        let Some(memo) = self.memos.at_mut(at).filter(|m| i < m.images.len()) else { return };
        memo.images.remove(i);
        self.save_memos(&at.item, cx);
    }

    fn load_picture(&mut self, name: AssetName, cx: &mut Context<Self>) {
        if self.memos.pictures.contains_key(&name) {
            return;
        }
        self.memos.pictures.insert(name.clone(), Picture::without_image(Thumb::Pending));
        let source = self.project.read(cx).project().memo_image(&name);
        let task = cx.background_spawn(async move {
            let path = source.thumbnail(640)?;
            let tall = image::image_dimensions(&path).ok().map(|(w, h)| h.max(1) as f32 / w.max(1) as f32);
            Ok::<_, ImageError>((path, tall))
        });
        cx.spawn(async move |this, cx| {
            let picture = match task.await {
                Ok((path, tall)) => Picture { thumb: Thumb::Ready(path), tall: tall.unwrap_or(1.0) },
                Err(e) => Picture::without_image(Thumb::Failed(e)),
            };
            let _ = this.update(cx, |this, cx| {
                this.memos.pictures.insert(name, picture);
                this.memos_changed(cx);
            });
        })
        .detach();
    }

    fn grip(&self, at: &MemoRef, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = chrome(cx);
        let tip = cx.t("memo.drag_out");
        let act = ask(cx.weak_entity(), at.clone());
        div()
            .id("memo-grip")
            .debug_selector(|| "memo-grip".into())
            .role(Role::Button)
            .aria_label(cx.t("memo.out"))
            .tab_index(0)
            .flex_none()
            .w(px(24.0))
            .h(px(30.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(2.0))
            .cursor_grab()
            .text_color(c.faint)
            .hover(|d| d.text_color(c.fg))
            .focus_visible(|d| d.bg(c.hover).text_color(c.fg))
            .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
            .on_click(move |_, window, cx| act(MemoAct::Out, window, cx))
            .on_drag(CarriedMemo(at.clone()), |_, _, _, cx| cx.new(|_| Empty))
            .child(Icon::new(gpui_kit::assets::IconName::GripVertical).size(px(16.0)))
    }

    fn card_menu(&self, at: &MemoRef, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let act = ask(cx.weak_entity(), at.clone());
        let tip = cx.t("inspector.memo_menu");
        let several = self.memos.out.values().filter(|tucked| !**tucked).count() > 1;
        widgets::tip(
            "memo-menu",
            widgets::mini_icon("memo-menu")
                .debug_selector(|| "memo-menu".into())
                .icon(gpui_kit::assets::IconName::Ellipsis)
                .accessibility_label(tip.clone())
                .dropdown_menu(move |menu, _, cx| paper::memo_menu(menu, None, several, cx.lang(), act.clone())),
            tip,
        )
    }

    fn card_pictures(&self, at: &MemoRef, memo: &Memo, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = chrome(cx);
        let act = ask(cx.weak_entity(), at.clone());
        let pictures = memo.images.iter().map(|name| self.memos.picture(name)).enumerate();
        pictures
            .map(|(i, picture)| {
                paper::pinned(&picture, i, &c, act.clone(), cx.lang())
                    .mt_2()
                    .w_full()
                    .aspect_ratio(1.0 / picture.tall)
                    .into_any_element()
            })
            .collect()
    }

    fn card(&self, at: &MemoRef, memo: &Memo, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = chrome(cx);
        let focused = memo.input.read(cx).focus_handle(cx).is_focused(window);
        let (onto, landing) = (at.clone(), c.landing());
        paper::sheet(div(), Lift::Card, focused, &c)
            .id(("memo", memo.field_id()))
            .flex()
            .items_start()
            .pt(px(5.0))
            .pr(px(4.0))
            .pb(px(6.0))
            .cursor_grab()
            .drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(landing))
            .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                this.attach(&onto, files.paths().to_vec(), cx);
            }))
            .on_drag(CarriedMemo(at.clone()), |_, _, _, cx| cx.new(|_| Empty))
            .child(self.grip(at, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .pt(px(2.0))
                    .pr(px(2.0))
                    .child(
                        div()
                            .cursor_text()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(writing(&memo.input, cx.t("inspector.memos"), cx)),
                    )
                    .children(self.card_pictures(at, memo, cx)),
            )
            .child(self.card_menu(at, cx))
    }

    fn away(&self, at: &MemoRef, memo: &Memo, tucked: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = chrome(cx);
        let lang = cx.lang();
        let gist = paper::gist(&memo.input.read(cx).value(), !memo.images.is_empty(), 40, lang);
        let act = ask(cx.weak_entity(), at.clone());
        div()
            .id(("memo", memo.field_id()))
            .flex()
            .items_center()
            .pt(px(5.0))
            .pr(px(8.0))
            .pb(px(6.0))
            .rounded(px(2.0))
            .border_1()
            .border_color(if c.eink { c.fg } else { c.memo_line })
            .cursor_grab()
            .on_drag(CarriedMemo(at.clone()), |_, _, _, cx| cx.new(|_| Empty))
            .child(self.grip(at, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(c.muted)
                    .child(div().truncate().ui_body().line_height(px(28.0)).face(Typeface::Pencil, cx).child(gist))
                    .child(div().ui_small().line_height(px(18.0)).child(lang.t(if tucked {
                        "memo.is_tucked"
                    } else {
                        "memo.is_out"
                    }))),
            )
            .child(
                word_button("memo-home", lang.t("memo.bring_home"), &c)
                    .debug_selector(|| "memo-home".into())
                    .aria_description(lang.t("memo.home"))
                    .on_click(move |_, window, cx| act(MemoAct::Home, window, cx)),
            )
    }

    pub(super) fn memo_rows(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(id) = self.texts_of.clone() else { return Vec::new() };
        let Some(book) = self.memos.whole_notes.get(&id) else { return Vec::new() };
        let c = chrome(cx);
        let mut rows = vec![section_head(cx.t("inspector.memos"), &c).into_any_element()];
        for (i, memo) in book.iter().enumerate().filter(|(_, m)| m.visible) {
            let at = MemoRef::new(id.clone(), i);
            let card = match self.memos.out.get(&at) {
                Some(tucked) => self.away(&at, memo, *tucked, cx),
                None => self.card(&at, memo, window, cx),
            };
            rows.push(card.flex_none().mb(px(10.0)).debug_selector(move || format!("memo-{i}")).into_any_element());
        }
        let (add, landing) = (cx.t("inspector.add_memo"), c.landing());
        rows.push(
            div()
                .id("add-memo")
                .debug_selector(|| "add-memo".into())
                .role(Role::Button)
                .aria_label(add.clone())
                .tab_index(0)
                .flex_none()
                .min_h(px(38.0))
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .rounded(px(2.0))
                .border_1()
                .border_dashed()
                .border_color(if c.eink { c.fg } else { c.border })
                .cursor_pointer()
                .ui_body()
                .text_color(c.muted)
                .hover(|d| d.bg(c.hover).text_color(c.fg))
                .focus_visible(|d| d.border_color(c.accent).text_color(c.fg))
                .drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(landing))
                .on_drop(cx.listener(|this, files: &ExternalPaths, w, cx| {
                    cx.stop_propagation();
                    if let Some(at) = this.add_memo(w, cx) {
                        this.attach(&at, files.paths().to_vec(), cx);
                    }
                }))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.add_memo(window, cx);
                }))
                .child(Icon::new(IconName::Plus).size(px(16.0)))
                .child(add)
                .into_any_element(),
        );
        rows
    }
}

fn ask(inspector: WeakEntity<Inspector>, at: MemoRef) -> impl Fn(MemoAct, &mut Window, &mut App) + Clone + 'static {
    move |act, _, cx| {
        let _ = inspector.update(cx, |_, cx| cx.emit(InspectorEvent::Memo(at.clone(), act)));
    }
}
