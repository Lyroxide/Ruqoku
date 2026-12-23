//! What is written on the memos and what is pinned to them, and their cards
//! in the details. A memo that is out, on the page or in the band, leaves a
//! line here that says where it went; its slip is the workspace's.

use std::path::PathBuf;

use async_channel::Receiver;
use gpui_kit::{Empty, EntityId, EntityInputHandler, ExternalPaths, PathPromptOptions, WeakEntity};
use ruqoku_core::images::ImageError;
use ruqoku_core::memos::{MemoRef, SEPARATOR, encode, parse};
use ruqoku_core::project::{AssetName, NewImage};
use ruqoku_editor::Typeface;

use super::paper::{self, CarriedMemo, Lift, MemoAct, Picture};
use super::*;
use crate::workspace::deferred::Deferred;

/// How many lines a memo shows on its card before it scrolls.
pub(crate) const CARD_LINES: usize = 12;

pub(super) struct Memo {
    pub input: Entity<TextareaState>,
    images: Vec<AssetName>,
    // The first input also follows an empty web bookmark's Notes field.
    visible: bool,
    importing: usize,
    /// How many lines the field grows to before it scrolls.
    lines: usize,
    _subs: [Subscription; 2],
}

impl Memo {
    fn id(&self) -> EntityId {
        self.input.entity_id()
    }

    fn is_blank(&self, cx: &App) -> bool {
        self.input.read(cx).value().is_empty() && self.images.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Memos {
    // Keep the whole notes file of each item with a memo out, not just its
    // paragraph: editing it must preserve its siblings after navigation.
    pub books: HashMap<ItemId, Vec<Memo>>,
    reading: HashSet<ItemId>,
    /// An item whose memos stay read though none is shown: one of them is
    /// just coming out, or was deleted and may come back.
    kept: Option<ItemId>,
    /// Items one of whose deleted memos is on its way back. The others stay
    /// read until it is there.
    awaited: HashSet<ItemId>,
    /// Pictures that are being read for memos.
    imports: Deferred,
    /// The memos that are out, and whether each is tucked into the band.
    out: HashMap<MemoRef, bool>,
    pictures: HashMap<AssetName, Picture>,
}

impl Memos {
    fn find(&self, key: EntityId) -> Option<MemoRef> {
        self.books.iter().find_map(|(id, memos)| {
            memos.iter().position(|m| m.id() == key).map(|i| MemoRef::new(id.clone(), i))
        })
    }

    fn at(&self, at: &MemoRef) -> Option<&Memo> {
        self.books.get(&at.item)?.get(at.index)
    }

    fn at_mut(&mut self, at: &MemoRef) -> Option<&mut Memo> {
        self.books.get_mut(&at.item)?.get_mut(at.index)
    }

    fn text(&self, id: &ItemId, cx: &App) -> String {
        let book = self.books.get(id).map(Vec::as_slice).unwrap_or_default();
        book.iter().map(|m| encode(&m.input.read(cx).value(), &m.images)).collect::<Vec<_>>().join(SEPARATOR)
    }

    fn picture(&self, name: &AssetName) -> Picture {
        self.pictures.get(name).cloned().unwrap_or_else(|| Picture::without_image(Thumb::Pending))
    }
}

/// What a slip shows of its memo.
pub(crate) struct Written {
    pub input: Entity<TextareaState>,
    pub pictures: Vec<Picture>,
}

/// The writing of a memo in horizontal lines, flush with its box.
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
            lines: CARD_LINES,
            _subs: [placeholder, change],
        }
    }

    pub(super) fn sync_memos(&mut self, id: &ItemId, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.memos.books.contains_key(id) && self.memos.text(id, cx) == text {
            return;
        }
        let mut old = self.memos.books.remove(id).unwrap_or_default().into_iter();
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
        self.memos.books.insert(id.clone(), rows);
        self.prune_memos(cx);
        self.memos_changed(cx);
    }

    /// Lets go of the memos that nothing shows.
    pub(super) fn prune_memos(&mut self, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let current = self.one().cloned();
        let Memos { books, out, kept, awaited, .. } = &mut self.memos;
        books.retain(|id, book| {
            p.item(id).is_some()
                && (Some(id) == current.as_ref()
                    || Some(id) == kept.as_ref()
                    || awaited.contains(id)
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

    /// Takes in what an input method still composes in the synopsis or on a
    /// memo. A field tells of its text only once that is settled.
    pub(super) fn commit_composing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.synopsis.read(cx).is_composing() {
            self.synopsis.update(cx, |s, cx| s.unmark_text(window, cx));
            self.save_synopsis(cx);
        }
        let mut composing = Vec::new();
        for (id, book) in &self.memos.books {
            let inputs = book.iter().map(|m| &m.input);
            composing.extend(inputs.filter(|i| i.read(cx).is_composing()).map(|i| (id.clone(), i.clone())));
        }
        for (id, input) in composing {
            input.update(cx, |s, cx| s.unmark_text(window, cx));
            self.save_memos(&id, cx);
        }
    }

    /// Runs `then` once the memos of `id` are read, which may be at once.
    fn with_memos(
        &mut self,
        id: &ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.memos.books.contains_key(id) {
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
                if !this.memos.books.contains_key(&id) {
                    match notes {
                        Ok(text) => this.sync_memos(&id, &text, window, cx),
                        Err(e) => return this.read_failed(&e, cx),
                    }
                }
                if this.memos.books.contains_key(&id) {
                    then(this, window, cx);
                }
            });
        })
        .detach();
    }

    /// Reads the memos of an item for a deleted one to go back among. None
    /// when they are read already; else the task tells whether they could be.
    pub(crate) fn read_memos(
        &mut self,
        id: &ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<bool>> {
        if self.memos.books.contains_key(id) {
            return None;
        }
        self.memos.awaited.insert(id.clone());
        // When they can't be read, the sender goes unused.
        let (done, read) = async_channel::bounded(1);
        self.with_memos(id, window, cx, move |_, _, _| {
            let _ = done.try_send(());
        });
        let id = id.clone();
        Some(cx.spawn(async move |this, cx| {
            let read = read.recv().await.is_ok();
            if !read {
                let _ = this.update(cx, |this, _| this.memos.awaited.remove(&id));
            }
            read
        }))
    }

    /// Which memos are out, each with whether it is tucked into the band.
    pub(crate) fn set_memos_out(&mut self, out: Vec<(MemoRef, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        let out: HashMap<MemoRef, bool> = out.into_iter().collect();
        if self.memos.out == out {
            return;
        }
        self.memos.out = out;
        let items: HashSet<ItemId> = self.memos.out.keys().map(|at| at.item.clone()).collect();
        for id in items {
            if !self.memos.books.contains_key(&id) && self.memos.reading.insert(id.clone()) {
                self.with_memos(&id, window, cx, |_, _, _| {});
            }
        }
        // One that came home shows as many lines as a card does.
        let home: Vec<MemoRef> = self
            .memos
            .books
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

    /// Whether the memos of an item are read.
    pub(crate) fn has_memos_of(&self, id: &ItemId) -> bool {
        self.memos.books.contains_key(id)
    }

    pub(crate) fn written(&self, at: &MemoRef) -> Option<Written> {
        let memo = self.memos.at(at)?;
        let pictures = memo.images.iter().map(|name| self.memos.picture(name)).collect();
        Some(Written { input: memo.input.clone(), pictures })
    }

    /// The file of one of a memo's pictures, for showing it large.
    pub(crate) fn memo_image(&self, at: &MemoRef, i: usize) -> Option<AssetName> {
        self.memos.at(at)?.images.get(i).cloned()
    }

    /// Lets a memo's field grow to so many lines before it scrolls.
    pub(crate) fn fit_memo(&mut self, at: &MemoRef, lines: usize, cx: &mut Context<Self>) {
        let Some(memo) = self.memos.at_mut(at).filter(|m| m.lines != lines) else { return };
        memo.lines = lines;
        memo.input.update(cx, |s, cx| s.set_auto_grow(1, lines.max(1), cx));
    }

    /// Lights the panel up while a memo is held over it.
    pub(crate) fn set_taking(&mut self, taking: bool, cx: &mut Context<Self>) {
        if self.taking != taking {
            self.taking = taking;
            cx.notify();
        }
    }

    fn memo_row(index: usize) -> usize {
        // The synopsis and the heading of the memos always precede the rows.
        index + 2
    }

    fn add_memo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<MemoRef> {
        let id = self.texts_of.clone()?;
        let last = self.memos.books.get(&id)?.len().checked_sub(1);
        let last = last.map(|i| MemoRef::new(id.clone(), i));
        let blank = |at: &MemoRef| {
            !self.memos.out.contains_key(at) && self.memos.at(at).is_some_and(|m| m.is_blank(cx))
        };
        if !last.as_ref().is_some_and(blank) {
            let memo = self.new_memo(&id, window, cx);
            self.memos.books.get_mut(&id)?.push(memo);
        }
        let index = self.memos.books.get(&id)?.len() - 1;
        let at = MemoRef::new(id, index);
        let memo = self.memos.at_mut(&at)?;
        memo.visible = true;
        let input = memo.input.clone();
        self.scroll.scroll_to_item(Self::memo_row(index));
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
        Some(at)
    }

    /// The notes field of the item shown is its first memo.
    fn follow_first(&mut self, id: &ItemId) {
        if self.texts_of.as_ref() == Some(id)
            && let Some(first) = self.memos.books.get(id).and_then(|book| book.first())
        {
            self.notes = first.input.clone();
        }
    }

    /// Takes a memo out of its notes. Returns what was on it.
    pub(crate) fn remove_memo(&mut self, at: &MemoRef, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let gone = encode(&self.memos.at(at)?.input.read(cx).value(), &self.memos.at(at)?.images);
        self.memos.books.get_mut(&at.item)?.remove(at.index);
        if self.memos.books.get(&at.item).is_some_and(Vec::is_empty) {
            let mut blank = self.new_memo(&at.item, window, cx);
            blank.visible = false;
            self.memos.books.insert(at.item.clone(), vec![blank]);
        }
        self.memos.kept = Some(at.item.clone());
        self.follow_first(&at.item);
        self.save_memos(&at.item, cx);
        Some(gone)
    }

    /// Puts a memo that was deleted back among the others of its item, which
    /// must have been read. Returns the number it has there.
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
        let book = self.memos.books.get_mut(&at.item)?;
        // The field an item without memos keeps gives way to it.
        book.retain(|m| m.visible);
        let index = at.index.min(book.len());
        book.insert(index, memo);
        self.memos.kept = Some(at.item.clone());
        self.memos.awaited.remove(&at.item);
        self.follow_first(&at.item);
        self.save_memos(&at.item, cx);
        Some(index)
    }

    /// Finds the memo a line of an item's notes is on, and the line on it.
    fn memo_of_line(&self, id: &ItemId, mut line: usize, cx: &App) -> Option<(usize, usize)> {
        for (i, memo) in self.memos.books.get(id)?.iter().enumerate() {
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
        Some((self.memos.books.get(id)?.get(index)?.input.clone(), line))
    }

    /// Selects what a search found in the notes of `id`, a `line` of them and
    /// a range on it, where the memo it is on is now: on its card while
    /// `cards` says those of the item shown are in sight, and else on its
    /// slip, which is asked for to be put on the page.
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
        self.memos.kept = Some(id.clone());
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
        let Some(key) = self.memos.at(at).map(Memo::id) else { return };
        let prompt = Some(cx.t("inspector.attach").into());
        let files = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = files.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(at) = this.memos.find(key) {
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
        // Its number may change while the pictures are read; its field doesn't.
        let key = memo.id();
        // One after another, so that they are pinned in the order they came.
        let mut before = None::<Receiver<()>>;
        for path in paths {
            let (file, earlier) = (path.clone(), before.take());
            let import = cx.spawn(async move |this, cx| {
                if let Some(earlier) = earlier {
                    let _ = earlier.recv().await;
                }
                let result = cx.background_spawn(async move { NewImage::from_file(&file, false) }).await;
                let _ = this.update(cx, |this, cx| {
                    let Some(at) = this.memos.find(key) else { return };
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

    /// Holds the task that reads the picture at `path` and pins it to a memo.
    /// What is returned closes when it is over.
    pub(crate) fn import(&mut self, path: PathBuf, task: Task<()>, cx: &mut Context<Self>) -> Receiver<()> {
        self.project.read(cx).queue().expect_write();
        self.memos.imports.add(path, task, cx)
    }

    /// The pictures that are being read for memos.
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

    /// The part of a card a memo is taken by, onto the page or into the band.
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

    /// A memo at home, to be written on and to be taken by its grip or by any
    /// other part of the paper.
    fn card(&self, at: &MemoRef, memo: &Memo, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = chrome(cx);
        let focused = memo.input.read(cx).focus_handle(cx).is_focused(window);
        let (onto, landing) = (at.clone(), c.landing());
        paper::sheet(div(), Lift::Card, focused, &c)
            .id(("memo", memo.id()))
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
                            // Dragging along the words selects them.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(writing(&memo.input, cx.t("inspector.memos"), cx)),
                    )
                    .children(self.card_pictures(at, memo, cx)),
            )
            .child(self.card_menu(at, cx))
    }

    /// What a memo that is out leaves at home: how it begins, where it is,
    /// and the way back.
    fn away(&self, at: &MemoRef, memo: &Memo, tucked: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = chrome(cx);
        let lang = cx.lang();
        let gist = paper::gist(&memo.input.read(cx).value(), !memo.images.is_empty(), 40, lang);
        let act = ask(cx.weak_entity(), at.clone());
        div()
            .id(("memo", memo.id()))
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
        let Some(book) = self.memos.books.get(&id) else { return Vec::new() };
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

/// Asks the workspace to do something with a memo.
fn ask(inspector: WeakEntity<Inspector>, at: MemoRef) -> impl Fn(MemoAct, &mut Window, &mut App) + Clone + 'static {
    move |act, _, cx| {
        let _ = inspector.update(cx, |_, cx| cx.emit(InspectorEvent::Memo(at.clone(), act)));
    }
}
