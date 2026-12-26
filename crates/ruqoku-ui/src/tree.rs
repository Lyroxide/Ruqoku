pub(crate) mod icon_picker;
mod memos;
mod rows;

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{self as text_input, Escape, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable, VirtualListScrollHandle, v_virtual_list};
use gpui_kit::{
    App, AppContext, Bounds, ClickEvent, ClipboardEntry, Context, DragMoveEvent, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Role,
    ScrollStrategy, SharedString, Size, Styled, Subscription, Task, WeakEntity, Window, div, point, prelude::*, px,
    size,
};

use ruqoku_core::collections::CollectionKind;
use ruqoku_core::i18n;
use ruqoku_core::images::ImageError;
use ruqoku_core::import;
use ruqoku_core::memos::MemoRef;
use ruqoku_core::project::{
    DropAt, Item, ItemId, ItemKind, MetaChange, NewImage, NewPdf, NewReference, Nudge, Outcome, Place, Project,
    StoreError, TemplateDefault, TextKind,
};
use ruqoku_core::settings::TreeBadge;
use ruqoku_core::web::WebUrl;
use ruqoku_editor::keymap::context::TREE;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::*;
use crate::notices::Notices;
use crate::popup::{PopupMenu, PopupMenuItem, ShowContextMenu};
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::theme::{chrome, parse_hex};
use crate::widgets::{self, act};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeCommand {
    Snapshot,
    /// Asks for the title first.
    SnapshotTitled,
    SnapshotAllEpisodes,
    Merge,
    CopyForPosting,
    Export,
    EmptyTrash,
    Duplicate,
    DeletePermanently,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneTarget {
    Existing(usize),
    New,
    NewWindow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    Open { item: ItemId, focus: bool },
    OpenInNext(ItemId),
    OpenIn { items: Vec<ItemId>, target: PaneTarget },
    OpenContinuous(Vec<ItemId>),
    OpenCards(Vec<ItemId>),
    OpenOutline(Vec<ItemId>),
    SelectionChanged,
    Run(TreeCommand, Vec<ItemId>),
    ExpansionChanged,
    CreatedCollection(String),
    /// An icon is wanted for these items.
    PickIcon(Vec<ItemId>),
    /// A memo is to lie on the page.
    TakeMemo(MemoRef),
}

pub type PaneList = Rc<dyn Fn(&App) -> (Vec<String>, bool)>;

pub(crate) enum References {
    Images {
        paths: Vec<PathBuf>,
        link: bool,
    },
    Pdfs(Vec<PathBuf>),
    /// Files from a drop or paste, which can mix pictures and PDFs.
    Files(Vec<PathBuf>),
    Bytes { title: String, bytes: Vec<u8> },
}

/// Text files read for import, each with its name.
type ReadTexts = Vec<(String, Result<Vec<import::Imported>, String>)>;
type ReadReferences = Vec<(String, Result<NewReference, String>)>;

/// Verify files off the UI thread. An extension only chooses the reader;
/// a PDF still has to open successfully before it becomes an item.
fn read_references(input: References, lang: i18n::Lang) -> ReadReferences {
    let mixed = matches!(input, References::Files(_));
    let link = matches!(input, References::Images { link: true, .. });
    let pdfs = matches!(input, References::Pdfs(_));
    let paths = match input {
        References::Images { paths, .. } | References::Pdfs(paths) | References::Files(paths) => paths,
        References::Bytes { title, bytes } => {
            let made = NewImage::copy(&title, bytes).map(NewReference::Image).map_err(|e| e.message(lang));
            return vec![(title, made)];
        }
    };
    paths
        .iter()
        .map(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let pdf = pdfs || (mixed && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")));
            let made = if pdf {
                NewPdf::from_file(path).map(NewReference::Pdf).map_err(|e| e.message(lang))
            } else {
                NewImage::from_file(path, link).map(NewReference::Image).map_err(|e| {
                    if mixed && e == ImageError::Unsupported {
                        lang.t("tree.import_files_only")
                    } else {
                        e.message(lang)
                    }
                })
            };
            (name, made)
        })
        .collect()
}

/// Reads text files for import. Run off the UI thread.
fn read_texts(paths: Vec<PathBuf>, numbered_title: String) -> ReadTexts {
    let options = import::Options { numbered_title, ..Default::default() };
    paths
        .into_iter()
        .map(|path| {
            let f = import::read_file(&path);
            (f.name, f.read.map(|(text, _)| import::read(&text, &f.title, &options)))
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct DraggedItems {
    pub items: Vec<ItemId>,
    label: SharedString,
}

impl DraggedItems {
    pub fn new(items: Vec<ItemId>, label: impl Into<SharedString>) -> Self {
        DraggedItems { items, label: label.into() }
    }
}

impl Render for DraggedItems {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        widgets::lifted(div(), &c)
            .font(crate::app::interface_font(cx))
            .px_2()
            .py_1()
            .ui_body()
            .text_color(c.fg)
            .child(self.label.clone())
    }
}

const HOVER_EXPAND: Duration = Duration::from_millis(600);
const SCROLL_BAND: f32 = 24.0;
const EDGE_SCROLL_EVERY: Duration = Duration::from_millis(50);
const ROW_HEIGHT: f32 = widgets::LIST_ROW;
/// The space over a folder that isn't the first row.
const FOLDER_GAP: f32 = 8.0;

struct Renaming {
    item: ItemId,
    input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

pub struct TreeView {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    menu_target: FocusHandle,
    expanded: HashSet<ItemId>,
    selection: Vec<ItemId>,
    cursor: Option<ItemId>,
    anchor: Option<ItemId>,
    current: Option<ItemId>,
    /// The container the active pane lays out and the cards or rows chosen
    /// in it, marked so the tree says what the pane shows.
    shown: Vec<ItemId>,
    /// The one item the inspector shows, set apart among several chosen
    /// rows so the tree says which of them the inspector and the pane are on.
    inspected: Option<ItemId>,
    renaming: Option<Renaming>,
    /// The top-level folder it lists: the heading of the panel, and the first
    /// of [`TreeView::rows`].
    root: ItemId,
    rows: Vec<(ItemId, usize)>,
    open_rows: HashSet<ItemId>,
    rows_at: Option<u64>,
    /// The height of each row but the folder's own, with the space over it.
    heights: Rc<Vec<Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    /// How tall the heading is, so that its line runs on from the page's.
    head: f32,
    memos: memos::Marks,
    filter: Entity<InputState>,
    filter_text: String,
    filter_visible: bool,
    drop: Option<(ItemId, DropAt)>,
    hover: Option<(ItemId, Task<()>)>,
    edge_step: f32,
    edge_scrolling: bool,
    panes: Option<PaneList>,
    recount: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<TreeEvent> for TreeView {}

impl Focusable for TreeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TreeView {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        expanded: &[ItemId],
        root: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut open: HashSet<ItemId> = expanded.iter().cloned().collect();
        if open.is_empty() {
            let p = project.read(cx).project();
            for r in p.roots() {
                if r != p.manifest().trash {
                    open.insert(r.clone());
                }
                for c in p.children(&r) {
                    open.insert(c.clone());
                }
            }
        }
        let root = {
            let p = project.read(cx).project();
            root.filter(|r| p.roots().contains(r)).unwrap_or_else(|| p.manifest().manuscript.clone())
        };
        let filter = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            widgets::placeholder(&filter, "tree.filter", window, cx),
            cx.observe(&project, |this: &mut Self, _, cx| {
                let p = this.project.read(cx).project();
                if p.item(&this.root).is_none() {
                    this.root = p.manifest().manuscript.clone();
                    this.rows_at = None;
                }
                // What has gone to another folder would stay chosen unseen.
                let here = |id: &ItemId| p.root_of(id).as_ref() == Some(&this.root);
                this.cursor = this.cursor.take().filter(here);
                this.anchor = this.anchor.take().filter(here);
                this.keep_to_rows(cx);
                cx.notify()
            }),
            cx.subscribe(&project, |this: &mut Self, _, ev: &ProjectEvent, cx| this.on_project_event(ev, cx)),
            cx.observe_global::<EditorConfig>(|_, cx| cx.notify()),
            cx.subscribe_in(&filter, window, |this: &mut Self, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.filter_typed(cx);
                }
            }),
        ];
        TreeView {
            project,
            notices,
            focus: cx.focus_handle(),
            menu_target: cx.focus_handle(),
            expanded: open,
            selection: Vec::new(),
            cursor: None,
            anchor: None,
            current: None,
            shown: Vec::new(),
            inspected: None,
            renaming: None,
            root,
            rows: Vec::new(),
            open_rows: HashSet::new(),
            rows_at: None,
            heights: Rc::default(),
            scroll: VirtualListScrollHandle::new(),
            head: widgets::PANEL_HEAD,
            memos: memos::Marks::default(),
            filter,
            filter_text: String::new(),
            filter_visible: false,
            drop: None,
            hover: None,
            edge_step: 0.0,
            edge_scrolling: false,
            panes: None,
            recount: None,
            _subs: subs,
        }
    }

    pub fn set_panes(&mut self, panes: PaneList) {
        self.panes = Some(panes);
    }

    pub fn filter_input(&self) -> &Entity<InputState> {
        &self.filter
    }

    /// The top-level folder the panel lists.
    pub fn root(&self) -> &ItemId {
        &self.root
    }

    /// Lists the top-level folder `root`. The document being written in stays
    /// chosen there, or the folder itself when that is elsewhere. A closed
    /// folder is chosen for what is in it, and nothing while the filter hides
    /// the document.
    pub fn set_root(&mut self, root: &ItemId, cx: &mut Context<Self>) {
        if !self.turn_to(root, cx) {
            return;
        }
        let p = self.project.read(cx).project();
        let here = self.current.clone().filter(|c| p.root_of(c).as_ref() == Some(root));
        let mut id = here.unwrap_or_else(|| root.clone());
        if !self.filtering() {
            let shown: HashSet<ItemId> = self.rows(cx).iter().map(|(r, _)| r.clone()).collect();
            let p = self.project.read(cx).project();
            while !shown.contains(&id)
                && let Some(folder) = p.item(&id).and_then(|it| it.parent.clone())
            {
                id = folder;
            }
        }
        self.select_only(&id, cx);
        self.keep_to_rows(cx);
        self.scroll_to(&id, cx);
    }

    /// Whether the panel now lists another folder than before.
    fn turn_to(&mut self, root: &ItemId, cx: &mut Context<Self>) -> bool {
        if self.root == *root || !self.project.read(cx).project().roots().contains(root) {
            return false;
        }
        self.root = root.clone();
        self.rows_at = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.emit(TreeEvent::ExpansionChanged);
        cx.notify();
        true
    }

    pub fn visible_rows(&mut self, cx: &App) -> Vec<(ItemId, usize)> {
        self.rows(cx).to_vec()
    }

    fn badge(cx: &App) -> TreeBadge {
        cx.global::<EditorConfig>().settings().tree_badge
    }

    fn badge_needs_counts(cx: &App) -> bool {
        matches!(Self::badge(cx), TreeBadge::Chars | TreeBadge::Target)
    }

    fn on_project_event(&mut self, ev: &ProjectEvent, cx: &mut Context<Self>) {
        if let ProjectEvent::PlainChanged(id, TextKind::Notes, notes) = ev {
            return self.notes_changed(id, notes, cx);
        }
        if !Self::badge_needs_counts(cx) {
            return;
        }
        match ev {
            ProjectEvent::Counted => cx.notify(),
            ProjectEvent::TextChanged(_) if self.recount.is_none() => {
                self.recount = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    let _ = this.update(cx, |t: &mut TreeView, cx| {
                        t.recount = None;
                        cx.notify();
                    });
                }));
            }
            _ => {}
        }
    }

    pub fn selection(&self, cx: &App) -> Vec<ItemId> {
        self.project.read(cx).project().in_tree_order(&self.selection)
    }

    pub fn expanded(&self) -> Vec<ItemId> {
        let mut v: Vec<ItemId> = self.expanded.iter().cloned().collect();
        v.sort();
        v
    }

    pub fn set_current(&mut self, item: Option<ItemId>, cx: &mut Context<Self>) {
        if self.current == item {
            return;
        }
        self.current = item.clone();
        if let Some(id) = item {
            self.unfold(&id, cx);
            let p = self.project.read(cx).project();
            // The panel may be open on another folder, to look something up
            // while writing. It stays there.
            if p.root_of(&id).as_ref() == Some(&self.root) {
                let inside =
                    self.selection.iter().any(|s| *s == id || p.members(std::slice::from_ref(s)).contains(&id));
                if !inside {
                    self.select_only(&id, cx);
                    self.keep_to_rows(cx);
                }
                self.scroll_to(&id, cx);
            }
        }
        cx.notify();
    }

    pub fn set_inspected(&mut self, item: Option<ItemId>, cx: &mut Context<Self>) {
        if self.inspected != item {
            self.inspected = item;
            cx.notify();
        }
    }

    /// How tall the panel's heading is.
    pub(crate) fn set_head(&mut self, head: f32, cx: &mut Context<Self>) {
        if self.head != head {
            self.head = head;
            cx.notify();
        }
    }

    /// The chosen row set apart as the one inspected, when several are chosen.
    pub fn focal(&self) -> Option<&ItemId> {
        self.inspected.as_ref().filter(|id| self.selection.len() > 1 && self.selection.contains(id))
    }

    pub fn set_shown(&mut self, items: Vec<ItemId>, cx: &mut Context<Self>) {
        if self.shown != items {
            self.shown = items;
            cx.notify();
        }
    }

    fn command<R>(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        self.project.update(cx, |p, cx| p.command(cx, f))
    }

    fn rows(&mut self, cx: &App) -> &[(ItemId, usize)] {
        let p = self.project.read(cx).project();
        if self.rows_at != Some(p.revision()) {
            struct Walk<'a> {
                p: &'a Project,
                expanded: &'a HashSet<ItemId>,
                kept: Option<HashSet<ItemId>>,
                rows: Vec<(ItemId, usize)>,
                open: HashSet<ItemId>,
            }
            fn walk(w: &mut Walk, id: &ItemId, depth: usize) {
                w.rows.push((id.clone(), depth));
                let children: Vec<ItemId> = match &w.kept {
                    Some(k) => w.p.children(id).iter().filter(|c| k.contains(*c)).cloned().collect(),
                    None if depth == 0 || w.expanded.contains(id) => w.p.children(id).to_vec(),
                    None => Vec::new(),
                };
                if !children.is_empty() {
                    w.open.insert(id.clone());
                }
                for c in &children {
                    walk(w, c, depth + 1);
                }
            }
            let query = self.filter_text.trim();
            let kept = (!query.is_empty()).then(|| p.filtered(query));
            let mut w = Walk { p, expanded: &self.expanded, kept, rows: Vec::new(), open: HashSet::new() };
            walk(&mut w, &self.root, 0);
            let tall = |(k, (id, _)): (usize, &(ItemId, usize))| {
                let folder = k > 0 && p.item(id).is_some_and(|it| it.kind == ItemKind::Folder);
                size(px(0.0), px(ROW_HEIGHT + if folder { FOLDER_GAP } else { 0.0 }))
            };
            self.heights = Rc::new(w.rows.iter().skip(1).enumerate().map(tall).collect());
            (self.rows, self.open_rows) = (w.rows, w.open);
            self.rows_at = Some(p.revision());
        }
        &self.rows
    }

    pub fn filtering(&self) -> bool {
        !self.filter_text.trim().is_empty()
    }

    fn filter_typed(&mut self, cx: &mut Context<Self>) {
        let text = self.filter.read(cx).value().to_string();
        if text == self.filter_text {
            return;
        }
        let was = self.filtering();
        self.filter_text = text;
        self.rows_at = None;
        if was && !self.filtering() {
            for id in self.selection.clone() {
                self.unfold(&id, cx);
            }
            if let Some(c) = self.cursor.clone() {
                self.reveal(&c, cx);
                self.scroll_to(&c, cx);
                if self.selection.is_empty() {
                    self.select_only(&c, cx);
                }
            }
        } else {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.keep_to_rows(cx);
        }
        cx.notify();
    }

    /// Leaves chosen only what the list shows, as a command would take the rest with it unseen.
    /// The keys go to a row that is still chosen. With none left they stay with the item they
    /// were on, which is chosen again when the filter is cleared.
    fn keep_to_rows(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            return;
        }
        self.rows(cx);
        let shown: HashSet<&ItemId> = self.rows.iter().map(|(r, _)| r).collect();
        let before = self.selection.len();
        self.selection.retain(|id| shown.contains(id));
        if let Some(first) = self.selection.first() {
            for at in [&mut self.cursor, &mut self.anchor] {
                if !at.as_ref().is_some_and(|id| shown.contains(id)) {
                    *at = Some(first.clone());
                }
            }
        }
        if self.selection.len() != before {
            cx.emit(TreeEvent::SelectionChanged);
        }
    }

    /// What a command takes: what is chosen, and nothing the list doesn't show.
    fn chosen(&mut self, cx: &mut Context<Self>) -> Vec<ItemId> {
        self.keep_to_rows(cx);
        self.selection(cx)
    }

    /// The row the keys are on, unless the filter hides it.
    fn cursor_row(&mut self, cx: &App) -> Option<ItemId> {
        let c = self.cursor.clone()?;
        (!self.filtering() || self.rows(cx).iter().any(|(r, _)| *r == c)).then_some(c)
    }

    pub fn set_filter(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_visible = true;
        cx.notify();
        let text = text.to_string();
        self.filter.update(cx, |s, cx| s.set_value(text, window, cx));
        self.filter_typed(cx);
    }

    fn leave_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.filter_text.trim().to_string();
        // The folder the panel lists heads it whether or not anything matches.
        let root = self.root.clone();
        let rows: Vec<_> = self.rows(cx).iter().filter(|(r, _)| *r != root).cloned().collect();
        if rows.is_empty() {
            return;
        }
        let in_sight = self.cursor.as_ref().is_some_and(|c| rows.iter().any(|(r, _)| r == c));
        if !in_sight {
            let p = self.project.read(cx).project();
            let first = rows
                .iter()
                .find(|(r, _)| p.item(r).is_some_and(|it| ruqoku_core::fuzzy::contains(&query, &it.title)))
                .or(rows.first())
                .map(|(r, _)| r.clone());
            if let Some(f) = first {
                self.select_only(&f, cx);
                self.scroll_to(&f, cx);
            }
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn escape_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter_text.is_empty() {
            self.filter_visible = false;
            self.focus.focus(window, cx);
            cx.notify();
        } else {
            self.set_filter("", window, cx);
        }
    }

    fn expansion_changed(&mut self, cx: &mut Context<Self>) {
        self.rows_at = None;
        cx.emit(TreeEvent::ExpansionChanged);
        cx.notify();
    }

    /// The folder `id` was closed. It is chosen itself when all that was chosen went out of
    /// sight in it.
    fn closed(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.expansion_changed(cx);
        let chosen = !self.selection.is_empty();
        self.keep_to_rows(cx);
        if chosen && self.selection.is_empty() {
            self.select_only(id, cx);
        }
    }

    fn scroll_to(&mut self, id: &ItemId, cx: &App) {
        // The folder itself is the panel's heading, over the list.
        if let Some(i) = self.rows(cx).iter().skip(1).position(|(r, _)| r == id) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    pub(crate) fn show_item(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.filtering() {
            self.set_filter("", window, cx);
        }
        self.select_and_show(id, cx);
    }

    pub fn select_and_show(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.reveal(id, cx);
        self.select_only(id, cx);
        self.keep_to_rows(cx);
        self.scroll_to(id, cx);
    }

    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
    }

    pub fn select_only(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let changed = self.selection.as_slice() != std::slice::from_ref(id);
        self.selection = vec![id.clone()];
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        if changed {
            cx.emit(TreeEvent::SelectionChanged);
        }
        cx.notify();
    }

    fn select(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.select_only(id, cx);
        if *id != self.project.read(cx).project().manifest().trash {
            cx.emit(TreeEvent::Open { item: id.clone(), focus: false });
        }
    }

    pub fn toggle_selected(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        match self.selection.iter().position(|s| s == id) {
            Some(i) => {
                self.selection.remove(i);
            }
            None => self.selection.push(id.clone()),
        }
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        cx.emit(TreeEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_range(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let anchor = self.anchor.clone().unwrap_or_else(|| id.clone());
        let rows = self.rows(cx);
        let (Some(a), Some(b)) =
            (rows.iter().position(|(r, _)| *r == anchor), rows.iter().position(|(r, _)| r == id))
        else {
            return self.select_only(id, cx);
        };
        let (lo, hi) = (a.min(b), a.max(b));
        self.selection = rows[lo..=hi].iter().map(|(r, _)| r.clone()).collect();
        self.cursor = Some(id.clone());
        cx.emit(TreeEvent::SelectionChanged);
        cx.notify();
    }

    fn click(&mut self, id: &ItemId, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.modifiers();
        if ev.click_count() >= 2 && !m.modified() {
            self.start_rename(id, window, cx);
            return;
        }
        self.focus.focus(window, cx);
        if m.alt {
            self.select_only(id, cx);
            cx.emit(TreeEvent::OpenInNext(id.clone()));
        } else if m.secondary(cx) {
            self.toggle_selected(id, cx);
        } else if m.shift {
            self.select_range(id, cx);
        } else {
            self.select(id, cx);
        }
    }

    fn targets(&self, id: &ItemId, cx: &App) -> Vec<ItemId> {
        if self.selection.contains(id) { self.selection(cx) } else { vec![id.clone()] }
    }

    /// Turns to the folder `id` is in and opens the ones above it.
    fn reveal(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if let Some(root) = self.project.read(cx).project().root_of(id) {
            self.turn_to(&root, cx);
        }
        self.unfold(id, cx);
    }

    fn unfold(&mut self, id: &ItemId, cx: &App) {
        let p = self.project.read(cx).project();
        let mut cur = p.item(id).and_then(|i| i.parent.clone());
        while let Some(a) = cur {
            if self.expanded.insert(a.clone()) {
                self.rows_at = None;
            }
            cur = p.item(&a).and_then(|i| i.parent.clone());
        }
    }

    /// Turns to the folder the first of `ids` is in and chooses those that are there. The others
    /// are opened up to, but not chosen, as nothing would show that they are.
    pub fn select_items(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        if let Some((first, others)) = ids.split_first() {
            self.reveal(first, cx);
            for id in others {
                self.unfold(id, cx);
            }
        }
        let p = self.project.read(cx).project();
        self.selection = ids.iter().filter(|id| p.root_of(id).as_ref() == Some(&self.root)).cloned().collect();
        self.cursor = self.selection.first().cloned();
        self.anchor = self.cursor.clone();
        self.keep_to_rows(cx);
        if let Some(f) = self.cursor.clone() {
            self.scroll_to(&f, cx);
        }
        cx.emit(TreeEvent::SelectionChanged);
    }

    /// What the panel's own commands go by: the row the keys are on or the document being written
    /// in, as long as it is in the folder listed, and else that folder.
    pub(crate) fn anchor_here(&self, cx: &App) -> ItemId {
        let p = self.project.read(cx).project();
        let here = |id: &&ItemId| p.root_of(id).as_ref() == Some(&self.root);
        [&self.cursor, &self.current].into_iter().flatten().find(here).unwrap_or(&self.root).clone()
    }

    pub fn new_item_place(&self, editing: Option<ItemId>, cx: &App) -> Place {
        let p = self.project.read(cx).project();
        let anchor = editing.or_else(|| self.cursor.clone()).or_else(|| self.current.clone());
        let manuscript = Place::LastIn(p.manifest().manuscript.clone());
        let Some(a) = anchor.filter(|a| !p.in_trash(a)) else { return manuscript };
        match p.item(&a) {
            Some(it) if it.kind == ItemKind::Root => Place::LastIn(a),
            Some(it) if it.parent.is_some() => Place::After(a),
            _ => manuscript,
        }
    }

    /// Where references added by command or paste go: after the selected item, last in a
    /// selected root or last in the root listed, the first of them where an item of `kind`
    /// can go; otherwise last in Research.
    pub fn reference_place(&self, kind: ItemKind, cx: &App) -> Place {
        let p = self.project.read(cx).project();
        let place = |id: &ItemId| match p.item(id)?.kind {
            ItemKind::Root => Some(Place::LastIn(id.clone())),
            _ => Some(Place::After(id.clone())),
        };
        [self.cursor.as_ref().or(self.current.as_ref()), Some(&self.root)]
            .into_iter()
            .flatten()
            .filter_map(place)
            .find(|place| p.check_place(kind, place).is_ok())
            .unwrap_or_else(|| Place::LastIn(p.manifest().research.clone()))
    }

    pub fn create(&mut self, kind: ItemKind, editing: Option<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.new_item_place(editing, cx);
        self.create_placed(kind, place, None, window, cx);
    }

    /// Creates an item in the folder listed.
    fn create_here(&mut self, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) {
        let anchor = self.anchor_here(cx);
        self.create(kind, Some(anchor), window, cx);
    }

    pub(crate) fn create_placed(
        &mut self,
        kind: ItemKind,
        place: Place,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.command(cx, |s| match key {
            Some(key) => s.create_document("", place, TemplateDefault::Set(key.into()), None),
            None => s.create_item(kind, "", place),
        }) {
            Ok(id) => {
                self.select_and_show(&id, cx);
                if kind == ItemKind::Text {
                    cx.emit(TreeEvent::Open { item: id.clone(), focus: false });
                }
                self.start_rename(&id, window, cx);
                cx.emit(TreeEvent::ExpansionChanged);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn start_rename(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        if p.is_fixed_root(id) || p.in_trash(id) && p.item(id).is_some_and(|i| i.kind == ItemKind::Root) {
            return;
        }
        let Some(title) = p.item(id).map(|it| it.title.clone()) else { return };
        // A field in a row that isn't drawn would take the keys unseen.
        if self.rows(cx).iter().any(|(r, _)| r == id) {
            self.scroll_to(id, cx);
        } else {
            self.show_item(id, window, cx);
        }
        let placeholder = cx.t("item.untitled");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(title));
        let subs = vec![cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.commit_rename(true, window, cx),
            InputEvent::Blur => this.finish_rename(window, cx),
            _ => {}
        })];
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.renaming = Some(Renaming { item: id.clone(), input, _subs: subs });
        cx.notify();
    }

    fn commit_rename(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.renaming.take() else { return };
        let new = r.input.read(cx).value().trim().to_string();
        self.rename(&r.item, &new, cx);
        if refocus {
            if self.current.as_ref() == Some(&r.item) {
                cx.emit(TreeEvent::Open { item: r.item, focus: true });
            } else {
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    /// Ends a rename under way as leaving its field does. The list takes the
    /// keys if the field has them still, as when the window goes to the
    /// background: no shortcut would work from there.
    pub(crate) fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.renaming else { return };
        let had_keys = r.input.read(cx).focus_handle(cx).is_focused(window);
        self.commit_rename(false, window, cx);
        if had_keys {
            self.focus.focus(window, cx);
        }
    }

    pub(crate) fn rename(&mut self, id: &ItemId, name: &str, cx: &mut Context<Self>) {
        let old = self.project.read(cx).project().item(id).map(|i| i.title.clone()).unwrap_or_default();
        if name != old
            && let Err(e) = self.command(cx, |s| s.rename(id, name))
        {
            self.refused(e, cx);
        }
    }

    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn trash(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let ids: Vec<ItemId> = ids.iter().filter(|id| p.is_collectible(id)).cloned().collect();
        if ids.is_empty() {
            return;
        }
        let idx = self.rows(cx).iter().position(|(r, _)| ids.contains(r));
        match self.command(cx, |s| s.move_to_trash(&ids)) {
            Ok(()) => {
                let rows = self.rows(cx);
                let next = idx.and_then(|i| rows.get(i.min(rows.len().saturating_sub(1)))).map(|r| r.0.clone());
                match next {
                    Some(n) => self.select_only(&n, cx),
                    None => {
                        self.selection.clear();
                        cx.emit(TreeEvent::SelectionChanged);
                    }
                }
                self.notices.update(cx, |n, cx| n.done(cx.t("tree.trashed"), cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    pub fn restore(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let mut back = Vec::new();
        for id in ids {
            match self.command(cx, |s| s.restore_from_trash(id)) {
                Ok(()) => back.push(id.clone()),
                Err(e) => self.refused(e, cx),
            }
        }
        if !back.is_empty() {
            self.select_items(&back, cx);
        }
        cx.notify();
    }

    fn undo(&mut self, _: &TreeUndo, _: &mut Window, cx: &mut Context<Self>) {
        self.step_back(false, cx);
    }

    fn redo(&mut self, _: &TreeRedo, _: &mut Window, cx: &mut Context<Self>) {
        self.step_back(true, cx);
    }

    /// Undoes the last change to the tree, or does it again.
    pub(crate) fn step_back(&mut self, again: bool, cx: &mut Context<Self>) {
        let r = self.project.update(cx, |p, cx| p.undo_tree(again, cx));
        self.show_outcome(r, cx);
    }

    pub fn rename_new(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.select_and_show(id, cx);
        self.start_rename(id, window, cx);
    }

    fn show_outcome(&mut self, r: Option<Result<Outcome, StoreError>>, cx: &mut Context<Self>) {
        match r {
            None => return,
            Some(Ok(o)) => {
                let p = self.project.read(cx).project();
                // What happened to another top-level folder shows on its tab.
                let elsewhere = |s: &ItemId| *s != self.root && p.item(s).is_some_and(|it| it.kind == ItemKind::Root);
                if let Some(s) =
                    o.subject.filter(|s| p.item(s).is_some() && !elsewhere(s) && (*s == self.root || !p.in_trash(s)))
                {
                    self.select_and_show(&s, cx);
                    cx.emit(TreeEvent::ExpansionChanged);
                }
            }
            Some(Err(e)) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn nudge(&mut self, nudge: Nudge, cx: &mut Context<Self>) {
        if let Some(s) = self.cursor_row(cx) {
            self.nudge_item(&s, nudge, cx);
        }
    }

    pub(crate) fn nudge_item(&mut self, id: &ItemId, nudge: Nudge, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let root = p.item(id).is_some_and(|it| it.kind == ItemKind::Root);
        let Some(place) = p.nudge_place(id, nudge) else { return };
        match self.command(cx, |p| p.move_items(std::slice::from_ref(id), place)) {
            // A top-level folder moves along the spine. The panel stays as it is.
            Ok(()) if root => {}
            Ok(()) => {
                self.reveal(id, cx);
                self.scroll_to(id, cx);
                cx.emit(TreeEvent::ExpansionChanged);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// Moves a top-level folder to the `gap`th gap between them.
    pub(crate) fn move_root(&mut self, id: &ItemId, gap: usize, cx: &mut Context<Self>) {
        let Some(place) = self.project.read(cx).project().root_place(id, gap) else { return };
        if let Err(e) = self.command(cx, |p| p.move_items(std::slice::from_ref(id), place)) {
            self.refused(e, cx);
        }
        cx.notify();
    }

    pub fn drop_on(&mut self, target: &ItemId, at: DropAt, items: &[ItemId], cx: &mut Context<Self>) {
        self.drop = None;
        self.hover = None;
        if items.contains(target) {
            cx.notify();
            return;
        }
        let p = self.project.read(cx).project();
        let roots = items.iter().any(|id| p.item(id).is_some_and(|it| it.kind == ItemKind::Root));
        let r = if roots {
            match at {
                DropAt::Before => self.command(cx, |p| p.move_items(items, Place::Before(target.clone()))),
                DropAt::After => self.command(cx, |p| p.move_items(items, Place::After(target.clone()))),
                DropAt::Into => Err(StoreError::Root),
            }
        } else if *target == p.manifest().trash {
            self.command(cx, |s| s.move_to_trash(items))
        } else {
            match p.drop_place(target, at, self.open_rows.contains(target)) {
                Some(place) => self.command(cx, |s| s.move_items(items, place)),
                None => Err(StoreError::CannotHold),
            }
        };
        match r {
            Ok(()) => {
                let moved = self.project.read(cx).project().in_tree_order(items);
                if roots || !moved.iter().any(|id| self.project.read(cx).project().in_trash(id)) {
                    self.select_items(&moved, cx);
                }
                cx.emit(TreeEvent::ExpansionChanged);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn drag_over_row<T: 'static>(&mut self, id: &ItemId, ev: &DragMoveEvent<T>, cx: &mut Context<Self>) {
        let (b, pos) = (ev.bounds, ev.event.position);
        if !b.contains(&pos) {
            return;
        }
        // The space over a folder is the place before it.
        let fraction = 1.0 - (b.bottom() - pos.y).as_f32() / ROW_HEIGHT;
        let p = self.project.read(cx).project();
        let Some(it) = p.item(id) else { return };
        // A top-level folder only has a place on the spine.
        let from_spine = ev
            .dragged_item()
            .downcast_ref::<DraggedItems>()
            .is_some_and(|d| d.items.iter().any(|id| p.item(id).is_some_and(|it| it.kind == ItemKind::Root)));
        if from_spine {
            self.hover = None;
            if self.drop.take().is_some() {
                cx.notify();
            }
            return;
        }
        let at = DropAt::at(fraction, it.kind.can_have_children(), it.parent.is_none());
        let collapsed = !self.filtering() && !self.open_rows.contains(id) && !p.children(id).is_empty();
        if self.drop.as_ref() != Some(&(id.clone(), at)) {
            self.drop = Some((id.clone(), at));
            cx.notify();
        }
        if at == DropAt::Into && collapsed {
            if self.hover.as_ref().is_none_or(|(h, _)| h != id) {
                let target = id.clone();
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HOVER_EXPAND).await;
                    let _ = this.update(cx, |t: &mut TreeView, cx| {
                        let still = t.drop.as_ref().is_some_and(|(d, _)| *d == target);
                        if still && cx.has_active_drag() && t.expanded.insert(target.clone()) {
                            t.expansion_changed(cx);
                        }
                    });
                });
                self.hover = Some((id.clone(), task));
            }
        } else {
            self.hover = None;
        }
    }

    /// Files dropped on a row: only documents can go in the Manuscript.
    pub fn import_files(&mut self, target: &ItemId, at: DropAt, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.drop = None;
        self.hover = None;
        cx.notify();
        let p = self.project.read(cx).project();
        if *target == p.manifest().trash || p.in_trash(target) {
            return self.refused(StoreError::BadPlace, cx);
        }
        let Some(place) = p.drop_place(target, at, self.open_rows.contains(target)) else {
            return self.refused(StoreError::CannotHold, cx);
        };
        let (txt, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| import::is_text_file(p));
        let refusal = if files.is_empty() { None } else { p.check_place(ItemKind::Image, &place).err() };
        self.bring_in(txt, files, place.clone(), refusal.is_none().then_some(place), cx);
        if let Some(e) = refusal {
            self.refused(e, cx);
        }
    }

    /// Files pasted in the tree: text files go where a new document would,
    /// and pictures and PDFs where the reference commands put them.
    fn paste_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let (txt, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| import::is_text_file(p));
        let text_place = self.new_item_place(Some(self.anchor_here(cx)), cx);
        let place = self.reference_place(ItemKind::Image, cx);
        self.bring_in(txt, files, text_place, Some(place), cx);
    }

    /// At a shared destination, references follow the imported documents.
    fn bring_in(
        &mut self,
        txt: Vec<PathBuf>,
        files: Vec<PathBuf>,
        text_place: Place,
        reference_place: Option<Place>,
        cx: &mut Context<Self>,
    ) {
        let files = if reference_place.is_some() { files } else { Vec::new() };
        if txt.is_empty() && files.is_empty() {
            return;
        }
        let numbered_title = cx.t("import.numbered_title");
        let lang = cx.lang();
        let work = cx.background_spawn(async move {
            (read_texts(txt, numbered_title), read_references(References::Files(files), lang))
        });
        cx.spawn(async move |this, cx| {
            let (read, made) = work.await;
            let _ = this.update(cx, |t: &mut TreeView, cx| {
                let mut ids = t.import_read(read, text_place.clone(), cx);
                if let Some(place) = reference_place {
                    let place = match ids.last() {
                        Some(last) if place == text_place => Place::After(last.clone()),
                        _ => place,
                    };
                    ids.extend(t.finish_references(made, place, cx));
                }
                t.added(&ids, cx);
            });
        })
        .detach();
    }

    /// Adds the references at `place`: each is checked off
    /// the UI thread, a refused one gets a notice naming it, and the rest are
    /// added as one undoable step and selected. The task gives the new items.
    pub(crate) fn add_references(
        &mut self,
        files: References,
        place: Place,
        cx: &mut Context<Self>,
    ) -> Task<Vec<ItemId>> {
        let lang = cx.lang();
        let made = cx.background_spawn(async move { read_references(files, lang) });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |t: &mut TreeView, cx| {
                let ids = t.finish_references(made, place, cx);
                t.added(&ids, cx);
                ids
            })
            .unwrap_or_default()
        })
    }

    fn finish_references(&mut self, made: ReadReferences, place: Place, cx: &mut Context<Self>) -> Vec<ItemId> {
        let lang = cx.lang();
        let mut files = Vec::new();
        for (file, made) in made {
            match made {
                Ok(item) => files.push(item),
                Err(error) => {
                    let msg = lang.t_args("image.not_added", &[("file", &file), ("error", &error)]);
                    self.notices.update(cx, |n, cx| n.error(msg, cx));
                }
            }
        }
        if files.is_empty() {
            return Vec::new();
        }
        match self.command(cx, |p| p.add_references(files, place)) {
            Ok(o) => o.items,
            Err(e) => {
                self.refused(e, cx);
                Vec::new()
            }
        }
    }

    fn added(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        if !ids.is_empty() {
            self.select_items(ids, cx);
            cx.emit(TreeEvent::ExpansionChanged);
        }
        cx.notify();
    }

    /// Adds the web pages at `urls`, in order, where the web-page command
    /// puts them, as one step; each is captured, and all end up
    /// selected.
    pub fn add_web_pages(&mut self, urls: Vec<WebUrl>, cx: &mut Context<Self>) -> Vec<ItemId> {
        if urls.is_empty() {
            return Vec::new();
        }
        let place = self.reference_place(ItemKind::Webpage, cx);
        match self.command(cx, |p| p.add_web_pages(urls, place)) {
            Ok(o) => {
                self.project.update(cx, |m, cx| o.items.iter().for_each(|id| m.capture(id, cx)));
                self.added(&o.items, cx);
                o.items
            }
            Err(e) => {
                self.refused(e, cx);
                Vec::new()
            }
        }
    }

    /// Pastes a picture, files, or web addresses one to a line, from the
    /// clipboard as items.
    fn paste(&mut self, _: &TreePaste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(clip) = cx.read_from_clipboard() else { return };
        for entry in clip.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let pictures = References::Bytes { title: cx.t("image.pasted_title"), bytes: image.bytes.clone() };
                    let place = self.reference_place(ItemKind::Image, cx);
                    self.add_references(pictures, place, cx).detach();
                    return;
                }
                ClipboardEntry::ExternalPaths(paths) => return self.paste_files(paths.paths().to_vec(), cx),
                ClipboardEntry::String(text) => {
                    if let Some(urls) = web_addresses(text.text()) {
                        self.add_web_pages(urls, cx);
                        return;
                    }
                }
            }
        }
    }

    pub fn finish_import(&mut self, read: ReadTexts, place: Place, cx: &mut Context<Self>) {
        let ids = self.import_read(read, place, cx);
        self.added(&ids, cx);
    }

    /// Imports what was read as documents at `place`, as one step, and gives
    /// the new items.
    fn import_read(&mut self, read: ReadTexts, place: Place, cx: &mut Context<Self>) -> Vec<ItemId> {
        let lang = cx.lang();
        let mut docs = Vec::new();
        for (name, r) in read {
            match r {
                Ok(parts) => docs.extend(parts.into_iter().map(|d| (d.title, d.doc))),
                Err(e) => {
                    let msg = lang.t_args("tree.import_failed", &[("file", &name), ("error", &e)]);
                    self.notices.update(cx, |n, cx| n.error(msg, cx));
                }
            }
        }
        if docs.is_empty() {
            return Vec::new();
        }
        match self.command(cx, |p| p.import_documents(docs, place)) {
            Ok(o) => {
                let msg = lang.t_args("tree.imported", &[("n", &i18n::format_int(o.items.len()))]);
                self.notices.update(cx, |n, cx| n.done(msg, cx));
                o.items
            }
            Err(e) => {
                self.refused(e, cx);
                Vec::new()
            }
        }
    }

    fn drag_over_heading<T: 'static>(&mut self, ev: &DragMoveEvent<T>, cx: &mut Context<Self>) {
        let root = self.root.clone();
        if ev.bounds.contains(&ev.event.position) {
            self.drag_over_row(&root, ev, cx);
        } else if self.drop.as_ref().is_some_and(|(id, _)| *id == root) {
            self.drop = None;
            cx.notify();
        }
    }

    fn drag_over_tree(&mut self, pos: Point<Pixels>, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        if !b.contains(&pos) {
            self.edge_step = 0.0;
            // The heading, over the list, looks after itself.
            if self.drop.as_ref().is_some_and(|(id, _)| *id != self.root) {
                self.drop = None;
                self.hover = None;
                cx.notify();
            }
            return;
        }
        self.edge_step = if pos.y < b.top() + px(SCROLL_BAND) {
            ROW_HEIGHT / 2.0
        } else if pos.y > b.bottom() - px(SCROLL_BAND) {
            -ROW_HEIGHT / 2.0
        } else {
            0.0
        };
        if self.edge_step != 0.0 && !self.edge_scrolling {
            self.edge_scrolling = true;
            cx.spawn(async move |this, cx| {
                loop {
                    let go = this.update(cx, |t: &mut TreeView, cx| {
                        if t.edge_step == 0.0 || !cx.has_active_drag() {
                            t.edge_scrolling = false;
                            return false;
                        }
                        let handle = t.scroll.base_handle().clone();
                        let (off, max) = (handle.offset(), handle.max_offset());
                        let y = (off.y.as_f32() + t.edge_step).clamp(-max.y.as_f32(), 0.0);
                        if y != off.y.as_f32() {
                            handle.set_offset(point(off.x, px(y)));
                            t.drop = None;
                            t.hover = None;
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(go, Ok(true)) {
                        break;
                    }
                    cx.background_executor().timer(EDGE_SCROLL_EVERY).await;
                }
            })
            .detach();
        }
    }

    fn step(&mut self, d: isize, extend: bool, cx: &mut Context<Self>) {
        let cursor = self.cursor.clone();
        let rows = self.rows(cx);
        if rows.is_empty() {
            return;
        }
        let i = cursor.and_then(|s| rows.iter().position(|(r, _)| *r == s));
        let j = match i {
            Some(i) => (i as isize + d).clamp(0, rows.len() as isize - 1) as usize,
            None => 0,
        };
        let id = rows[j].0.clone();
        self.scroll.scroll_to_item(j.saturating_sub(1), ScrollStrategy::Nearest);
        if extend {
            self.select_range(&id, cx);
        } else {
            self.select_only(&id, cx);
        }
    }

    fn expand(&mut self, _: &TreeExpand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.cursor.clone() else { return };
        let filtering = self.filtering();
        let first = if filtering {
            let rows = self.rows(cx);
            let i = rows.iter().position(|(r, _)| *r == s);
            i.and_then(|i| rows.get(i + 1).filter(|(_, d)| *d > rows[i].1)).map(|(r, _)| r.clone())
        } else {
            self.project.read(cx).project().children(&s).first().cloned()
        };
        let Some(first) = first else { return };
        if !filtering && s != self.root && self.expanded.insert(s) {
            self.expansion_changed(cx);
        } else {
            self.select_only(&first, cx);
            self.scroll_to(&first, cx);
        }
    }

    fn collapse(&mut self, _: &TreeCollapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.cursor_row(cx) else { return };
        if !self.filtering() && s != self.root && self.expanded.remove(&s) {
            self.closed(&s, cx);
        } else if let Some(p) = self.project.read(cx).project().item(&s).and_then(|i| i.parent.clone()) {
            self.select_only(&p, cx);
            self.scroll_to(&p, cx);
        }
    }

    fn open(&mut self, _: &TreeOpen, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.cursor_row(cx) else { return };
        if self.project.read(cx).project().opens_in_pane(&s) {
            cx.emit(TreeEvent::Open { item: s, focus: true });
        } else {
            self.toggle_expanded(&s, cx);
        }
    }

    fn toggle_expanded(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if self.expanded.remove(id) {
            self.closed(id, cx);
        } else {
            self.expanded.insert(id.clone());
            self.expansion_changed(cx);
        }
    }

    pub(crate) fn set_meta(&mut self, ids: &[ItemId], change: MetaChange, cx: &mut Context<Self>) {
        if let Err(e) = self.command(cx, |p| p.set_meta(ids, change)) {
            self.refused(e, cx);
        }
        cx.notify();
    }

    pub fn include_with_descendants(&mut self, ids: &[ItemId], include: bool, cx: &mut Context<Self>) {
        let all = with_descendants(self.project.read(cx).project(), ids);
        self.set_meta(&all, MetaChange::IncludeInExport(include), cx);
    }

    pub fn add_to_collection(&mut self, col_id: &str, ids: &[ItemId], cx: &mut Context<Self>) {
        let (name, collectible): (String, Vec<ItemId>) = {
            let p = self.project.read(cx).project();
            let name = p.collection(col_id).map(|c| c.name.clone()).unwrap_or_default();
            let items = ids.iter().filter(|id| p.is_collectible(id)).cloned().collect();
            (name, items)
        };
        if collectible.is_empty() {
            return;
        }
        match self.project.update(cx, |p, cx| p.add_to_collection(col_id, &collectible, cx)) {
            Ok(0) => {
                let msg = cx.t_args("collection.already_in", &[("name", &name)]);
                self.notices.update(cx, |n, cx| n.text(msg, cx));
            }
            Ok(n) => {
                let msg = cx.t_args("collection.added", &[("n", &i18n::format_int(n)), ("name", &name)]);
                self.notices.update(cx, |n, cx| n.done(msg, cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    pub fn new_collection_with(&mut self, ids: &[ItemId], cx: &mut Context<Self>) -> Option<String> {
        let base = cx.t("collection.new_name");
        let (name, collectible): (String, Vec<ItemId>) = {
            let p = self.project.read(cx).project();
            let items: Vec<ItemId> = ids.iter().filter(|id| p.is_collectible(id)).cloned().collect();
            let existing: HashSet<&str> = p.collections().iter().map(|c| c.name.as_str()).collect();
            let name = if !existing.contains(base.as_str()) {
                base
            } else {
                (2usize..)
                    .map(|n| format!("{base} {n}"))
                    .find(|cand| !existing.contains(cand.as_str()))
                    .expect("a free collection name")
            };
            (name, items)
        };
        if collectible.is_empty() {
            return None;
        }
        match self
            .project
            .update(cx, |p, cx| p.create_collection(&name, None, CollectionKind::Manual { items: collectible }, cx))
        {
            Ok(id) => {
                cx.emit(TreeEvent::CreatedCollection(id.clone()));
                cx.notify();
                Some(id)
            }
            Err(e) => {
                self.refused(e, cx);
                None
            }
        }
    }

    fn create_at(&mut self, id: &ItemId, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) {
        self.select_only(id, cx);
        self.create(kind, None, window, cx);
    }
}

/// What a top-level folder's menu does its own way when it opens on the
/// spine, where the panel may be closed or list another folder.
#[derive(Clone)]
pub(crate) struct OnSpine {
    /// Opens the panel on the folder, to show what is about to be made in it.
    pub open: Rc<dyn Fn(&mut Window, &mut App)>,
    /// Renames the folder on its tab.
    pub rename: Rc<dyn Fn(&mut Window, &mut App)>,
    /// Where the commands go that the workspace answers.
    pub focus: FocusHandle,
}

pub(crate) fn context_menu(
    tree: &WeakEntity<TreeView>,
    id: &ItemId,
    spine: Option<&OnSpine>,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(t) = tree.upgrade() else { return menu };
    let lang = cx.lang();
    let targets = if spine.is_some() { vec![id.clone()] } else { t.read(cx).targets(id, cx) };
    let project = t.read(cx).project.clone();
    let p = project.read(cx).project();
    if p.item(id).is_none() {
        return menu;
    }
    let manifest = p.manifest().clone();
    let emit = |ev: TreeEvent| act(tree, move |_, _, cx| cx.emit(ev.clone()));
    let pick_icon = PopupMenuItem::new(lang.t("tree.icon")).on_click(emit(TreeEvent::PickIcon(targets.clone())));
    if *id == manifest.trash {
        let empty = p.children(id).is_empty();
        return menu.item(pick_icon).separator().item(
            widgets::menu_item(lang.t("tree.empty_trash"), "ruqoku::EmptyTrash", cx)
                .disabled(empty)
                .on_click(emit(TreeEvent::Run(TreeCommand::EmptyTrash, Vec::new()))),
        );
    }
    if p.in_trash(id) {
        let tops: Vec<ItemId> = targets
            .iter()
            .filter(|t| p.item(t).and_then(|i| i.parent.as_ref()) == Some(&manifest.trash))
            .cloned()
            .collect();
        return menu
            .item(
                widgets::menu_item(lang.t("cmd.tree_restore"), "ruqoku::TreeRestore", cx)
                    .disabled(tops.is_empty())
                    .on_click(act(tree, move |t, _, cx| t.restore(&tops, cx))),
            )
            .separator()
            .item(
                PopupMenuItem::new(lang.t("tree.delete_permanently"))
                    .on_click(emit(TreeEvent::Run(TreeCommand::DeletePermanently, targets.clone()))),
            );
    }
    let (panes, can_add) = t.read(cx).panes.as_ref().map(|f| f(cx)).unwrap_or_default();
    let menu = if !panes.is_empty() && targets.iter().any(|t| p.opens_in_pane(t)) {
        let (tree3, ids3) = (tree.clone(), targets.clone());
        let new_pane = lang.t("tree.open_in_new_pane");
        let new_window = lang.t("tree.open_in_new_window");
        let labels: Vec<String> = panes
            .iter()
            .enumerate()
            .map(|(i, title)| lang.t_args("tree.open_in_pane", &[("n", &(i + 1).to_string()), ("title", title)]))
            .collect();
        menu.submenu(lang.t("tree.open_in"), window, cx, move |m, _, _| {
            let open = |target: PaneTarget| {
                let items = ids3.clone();
                act(&tree3, move |_, _, cx| cx.emit(TreeEvent::OpenIn { items: items.clone(), target }))
            };
            let mut m = m;
            for (i, label) in labels.iter().enumerate() {
                m = m.item(PopupMenuItem::new(label.clone()).on_click(open(PaneTarget::Existing(i))));
            }
            m.separator()
                .item(PopupMenuItem::new(new_pane.clone()).disabled(!can_add).on_click(open(PaneTarget::New)))
                .item(PopupMenuItem::new(new_window.clone()).disabled(!can_add).on_click(open(PaneTarget::NewWindow)))
        })
        .separator()
    } else {
        menu
    };
    let p = project.read(cx).project();
    let one = targets.len() == 1;
    let root = targets.iter().any(|t| p.item(t).is_some_and(|i| i.kind == ItemKind::Root));
    let texts: Vec<ItemId> = targets.iter().filter(|t| p.is_document(t)).cloned().collect();
    let all_kind = |k: ItemKind| targets.iter().all(|t| p.item(t).is_some_and(|i| i.kind == k));
    let duplicate = p.duplicate_plan(&targets).err().map(|e| lang.t(e.key()));
    let merge = p.merge_plan(&targets).err().map(|e| lang.t(e.key()));
    // References have no manuscript text to read in a view or send off.
    let viewed: Vec<ItemId> = targets
        .iter()
        .filter(|t| p.item(t).is_some_and(|i| !i.kind.is_reference()))
        .cloned()
        .collect();
    let subtree = with_descendants(p, &targets);
    let episodes = episode_folder(p, &targets)
        .map(|_| subtree.iter().any(|id| p.item(id).is_some_and(|it| it.kind == ItemKind::Text)));
    let any_included = subtree.iter().any(|d| p.item(d).is_some_and(|i| i.include_in_export));
    let any_excluded = subtree.iter().any(|d| p.item(d).is_some_and(|i| !i.include_in_export));
    let label_now = widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.label.clone()));
    let status_now = widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.status.clone()));
    let dir = p.item_path(id);
    let collectible: Vec<ItemId> = targets.iter().filter(|t| p.is_collectible(t)).cloned().collect();
    let manuals: Vec<(String, String, Option<gpui_kit::Hsla>)> = p
        .collections()
        .iter()
        .filter(|c| matches!(c.kind, CollectionKind::Manual { .. }))
        .map(|c| (c.id.clone(), c.name.clone(), c.color.as_deref().and_then(parse_hex)))
        .collect();
    let (i1, i2, i3) = (id.clone(), id.clone(), id.clone());
    let mut menu = menu
        .item(widgets::menu_item(lang.t("item.new_document"), "ruqoku::NewDocument", cx).on_click(making(
            tree,
            spine,
            move |t, w, cx| t.create_at(&i1, ItemKind::Text, w, cx),
        )));
    // In a top-level folder a new document is a child already.
    if one && !root && p.item(id).is_some_and(|it| it.kind.can_have_children()) {
        let parent = id.clone();
        menu = menu.item(PopupMenuItem::new(lang.t("sheet.child")).on_click(making(tree, spine, move |t, w, cx| {
            t.create_placed(ItemKind::Text, Place::LastIn(parent.clone()), None, w, cx);
        })));
    }
    if one && !texts.is_empty() && (!all_kind(ItemKind::Folder)
        || project.read(cx).current_body(id, cx).is_ok_and(|doc| !doc.is_empty()))
    {
        let save = dispatch(tree, spine, id, SaveDocumentTemplate);
        menu = menu.item(PopupMenuItem::new(lang.t("sheet.save_doc")).on_click(save));
    }
    menu = menu
        .item(PopupMenuItem::new(lang.t("sheet.create")).on_click(dispatch(tree, spine, id, NewFromTemplate)))
        .item(
            widgets::menu_item(lang.t("item.new_folder"), "ruqoku::NewFolder", cx)
                .on_click(making(tree, spine, move |t, w, cx| t.create_at(&i2, ItemKind::Folder, w, cx))),
        )
        .item(
            widgets::menu_item(lang.t("cmd.import_image"), "ruqoku::ImportImage", cx)
                .on_click(dispatch(tree, spine, id, ImportImage)),
        )
        .item(
            widgets::menu_item(lang.t("cmd.link_image"), "ruqoku::LinkImage", cx)
                .on_click(dispatch(tree, spine, id, LinkImage)),
        )
        .item(
            widgets::menu_item(lang.t("cmd.import_pdf"), "ruqoku::ImportPdf", cx)
                .on_click(dispatch(tree, spine, id, ImportPdf)),
        )
        .item(
            widgets::menu_item(lang.t("cmd.add_web_page"), "ruqoku::AddWebPage", cx)
                .on_click(dispatch(tree, spine, id, AddWebPage)),
        )
        .separator();
    if one && !p.is_fixed_root(id) {
        let item = widgets::menu_item(lang.t("cmd.tree_rename"), "ruqoku::TreeRename", cx);
        menu = menu.item(match spine.map(|s| s.rename.clone()) {
            Some(rename) => item.on_click(move |_, window, cx| rename(window, cx)),
            None => item.on_click(act(tree, move |t, w, cx| t.start_rename(&i3, w, cx))),
        });
    }
    if !root {
        let item = with_reason(lang.t("tree.duplicate"), "ruqoku::Duplicate", duplicate, cx);
        menu = menu.item(item.on_click(emit(TreeEvent::Run(TreeCommand::Duplicate, targets.clone()))));
    }
    if !root && all_kind(ItemKind::Text) {
        let ids = targets.clone();
        menu = menu.item(widgets::menu_item(lang.t("tree.convert_folder"), "ruqoku::ConvertItem", cx).on_click(act(
            tree,
            move |t, _, cx| t.set_meta(&ids, MetaChange::Kind(ItemKind::Folder), cx),
        )));
    } else if !root && all_kind(ItemKind::Folder) {
        let ids = targets.clone();
        menu = menu.item(widgets::menu_item(lang.t("tree.convert_document"), "ruqoku::ConvertItem", cx).on_click(
            act(tree, move |t, _, cx| t.set_meta(&ids, MetaChange::Kind(ItemKind::Text), cx)),
        ));
    }
    if let Some((ids, lock)) = lock_change(p, &targets) {
        let label = lang.t(if lock { "tree.lock" } else { "tree.unlock" });
        menu = menu.item(
            widgets::menu_item(label, "ruqoku::ToggleLockDocument", cx)
                .on_click(act(tree, move |t, _, cx| t.set_meta(&ids, MetaChange::Locked(lock), cx))),
        );
    }
    if let Some(mark) = names_change(p, &targets) {
        let ids = targets.clone();
        menu = menu.item(
            PopupMenuItem::new(lang.t("tree.recognise_names"))
                .checked(!mark)
                .on_click(act(tree, move |t, _, cx| t.set_meta(&ids, MetaChange::RecogniseNames(mark), cx))),
        );
        let ids = targets.clone();
        let show = !ids.iter().all(|id| p.item(id).is_some_and(|it| it.portraits));
        menu = menu.item(
            PopupMenuItem::new(lang.t("tree.portraits"))
                .checked(!show)
                .on_click(act(tree, move |t, _, cx| t.set_meta(&ids, MetaChange::Portraits(show), cx))),
        );
    }
    menu = menu.separator().item(pick_icon);
    if one && root {
        let nudge = |label: &str, cmd: &str, nudge: Nudge, cx: &App| {
            let id = id.clone();
            widgets::menu_item(lang.t(label), cmd, cx)
                .disabled(p.nudge_place(&id, nudge).is_none())
                .on_click(act(tree, move |t, _, cx| t.nudge_item(&id, nudge, cx)))
        };
        menu = menu
            .separator()
            .item(nudge("tree.move_up", "ruqoku::TreeMoveUp", Nudge::Up, cx))
            .item(nudge("tree.move_down", "ruqoku::TreeMoveDown", Nudge::Down, cx));
    }
    if one && !root {
        menu = TreeView::memo_menu(tree, id, menu, window, cx);
    }
    if !root {
        let (tree, ids) = (tree.clone(), targets.clone());
        let pick = move |change: MetaChange, cx: &mut App| {
            let _ = tree.update(cx, |t, cx| t.set_meta(&ids, change, cx));
        };
        let none = lang.t("meta.none");
        let (pick1, none1) = (pick.clone(), none.clone());
        let labels: Vec<_> = manifest.labels.iter().map(|l| (l.id.clone(), l.name.clone())).collect();
        menu = menu.submenu(manifest.label_title.clone(), window, cx, move |m, _, _| {
            widgets::value_menu(
                m,
                &none1,
                &labels,
                widgets::MenuCheck::from_shared(label_now.as_ref()),
                MetaChange::Label,
                pick1.clone(),
            )
        });
        let statuses: Vec<_> = manifest.statuses.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        menu = menu.submenu(manifest.status_title.clone(), window, cx, move |m, _, _| {
            widgets::value_menu(
                m,
                &none,
                &statuses,
                widgets::MenuCheck::from_shared(status_now.as_ref()),
                MetaChange::Status,
                pick.clone(),
            )
        });
    }
    if !collectible.is_empty() {
        let new_label = lang.t("collection.new_manual_ellipsis");
        let (tree_col, ids_col) = (tree.clone(), collectible);
        menu = menu.submenu(lang.t("collection.add_to"), window, cx, move |mut m, _, _| {
            for (col_id, name, color) in &manuals {
                let (col_id, ids) = (col_id.clone(), ids_col.clone());
                let item = PopupMenuItem::new(name.clone()).dot(*color);
                m = m.item(item.on_click(act(&tree_col, move |t, _, cx| t.add_to_collection(&col_id, &ids, cx))));
            }
            if !manuals.is_empty() {
                m = m.separator();
            }
            let ids_new = ids_col.clone();
            m.item(PopupMenuItem::new(new_label.clone()).on_click(act(&tree_col, move |t, _, cx| {
                t.new_collection_with(&ids_new, cx);
            })))
        });
    }
    if any_included {
        let ids = targets.clone();
        menu = menu.item(
            PopupMenuItem::new(lang.t("tree.exclude_descendants"))
                .on_click(act(tree, move |t, _, cx| t.include_with_descendants(&ids, false, cx))),
        );
    }
    if any_excluded {
        let ids = targets.clone();
        menu = menu.item(
            PopupMenuItem::new(lang.t("tree.include_descendants"))
                .on_click(act(tree, move |t, _, cx| t.include_with_descendants(&ids, true, cx))),
        );
    }
    menu = menu.separator();
    if !texts.is_empty() {
        menu = menu
            .item(
                widgets::menu_item(lang.t("cmd.take_snapshot"), "ruqoku::TakeSnapshot", cx)
                    .on_click(emit(TreeEvent::Run(TreeCommand::Snapshot, texts.clone()))),
            )
            .item(
                widgets::menu_item(lang.t("cmd.take_snapshot_titled"), "ruqoku::TakeSnapshotTitled", cx)
                    .on_click(emit(TreeEvent::Run(TreeCommand::SnapshotTitled, texts.clone()))),
            );
    }
    if let Some(has_episodes) = episodes {
        menu = menu.item(
            widgets::menu_item(lang.t("cmd.snapshot_all_episodes"), "ruqoku::SnapshotAllEpisodes", cx)
                .disabled(!has_episodes)
                .on_click(emit(TreeEvent::Run(TreeCommand::SnapshotAllEpisodes, targets.clone()))),
        );
    }
    if !viewed.is_empty() {
        menu = menu
            .item(
                PopupMenuItem::new(lang.t("tree.open_continuous"))
                    .on_click(emit(TreeEvent::OpenContinuous(viewed.clone()))),
            )
            .item(PopupMenuItem::new(lang.t("tree.open_cards")).on_click(emit(TreeEvent::OpenCards(viewed.clone()))))
            .item(
                PopupMenuItem::new(lang.t("tree.open_outline"))
                    .on_click(emit(TreeEvent::OpenOutline(viewed.clone()))),
            )
            .separator()
            .item(
                widgets::menu_item(lang.t("cmd.copy_for_posting"), "ruqoku::CopyForPosting", cx)
                    .on_click(emit(TreeEvent::Run(TreeCommand::CopyForPosting, viewed.clone()))),
            )
            .item(
                widgets::menu_item(lang.t("cmd.export"), "ruqoku::Export", cx)
                    .on_click(emit(TreeEvent::Run(TreeCommand::Export, viewed.clone()))),
            );
    }
    if !root {
        let item = with_reason(lang.t("cmd.merge"), "ruqoku::Merge", merge, cx);
        menu = menu.item(item.on_click(emit(TreeEvent::Run(TreeCommand::Merge, targets.clone()))));
    }
    menu = menu.separator();
    if one {
        menu = menu.item(PopupMenuItem::new(lang.t("tree.reveal")).on_click(move |_, _, cx| cx.reveal_path(&dir)));
    }
    if !root {
        let ids = targets.clone();
        menu = menu.item(
            widgets::menu_item(lang.t("cmd.tree_trash"), "ruqoku::TreeTrash", cx)
                .on_click(act(tree, move |t, _, cx| t.trash(&ids, cx))),
        );
    }
    menu
}

/// A menu click that makes something in a folder and names it in the panel.
fn making(
    tree: &WeakEntity<TreeView>,
    spine: Option<&OnSpine>,
    f: impl Fn(&mut TreeView, &mut Window, &mut Context<TreeView>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let (tree, open) = (tree.clone(), spine.map(|s| s.open.clone()));
    move |_, window, cx| {
        if let Some(open) = &open {
            open(window, cx);
        }
        let _ = tree.update(cx, |t, cx| f(t, window, cx));
    }
}

/// A menu click that runs `action` as if pressed with the tree focused, so
/// that it applies to the tree's selection.
fn dispatch<A: gpui_kit::Action + Clone>(
    tree: &WeakEntity<TreeView>,
    spine: Option<&OnSpine>,
    id: &ItemId,
    action: A,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let (tree, spine, id) = (tree.clone(), spine.cloned(), id.clone());
    move |_, window, cx| {
        match &spine {
            Some(spine) => {
                (spine.open)(window, cx);
                let _ = tree.update(cx, |t, cx| t.select_only(&id, cx));
                spine.focus.focus(window, cx);
            }
            None => {
                let _ = tree.update(cx, |t, cx| t.focus.focus(window, cx));
            }
        }
        window.dispatch_action(Box::new(action.clone()), cx);
    }
}

fn with_reason(label: String, cmd_id: &str, reason: Option<String>, cx: &App) -> PopupMenuItem {
    match reason {
        None => widgets::menu_item(label, cmd_id, cx),
        Some(why) => {
            let said = format!("{label}. {why}");
            PopupMenuItem::element(move |_, cx| {
                let c = chrome(cx);
                div()
                    .py_0p5()
                    .flex()
                    .flex_col()
                    .child(label.clone())
                    .child(div().ui_small().text_color(c.muted).child(why.clone()))
            })
            .accessibility_label(said)
            .disabled(true)
        }
    }
}

/// What locking `items` does: the documents and folders among them, and
/// whether they lock, or unlock because every one is locked already. None
/// when no item has text.
pub fn lock_change(p: &Project, items: &[ItemId]) -> Option<(Vec<ItemId>, bool)> {
    let texts: Vec<ItemId> = items.iter().filter(|id| p.is_document(id)).cloned().collect();
    let lock = texts.iter().any(|id| !p.is_locked(id));
    (!texts.is_empty()).then_some((texts, lock))
}

/// What marking `items` to recognise names does: true when they are
/// marked, false when they are unmarked because every one is marked
/// already. None unless each is a root or folder outside the Manuscript
/// and the Trash.
pub fn names_change(p: &Project, items: &[ItemId]) -> Option<bool> {
    let marked = |id: &ItemId| p.item(id).is_some_and(|it| it.recognise_names);
    (!items.is_empty() && items.iter().all(|id| p.is_reference_folder(id))).then(|| !items.iter().all(marked))
}

pub(crate) fn episode_folder<'a>(p: &'a Project, ids: &[ItemId]) -> Option<&'a Item> {
    let [id] = ids else { return None };
    let item = p.item(id)?;
    (matches!(item.kind, ItemKind::Root | ItemKind::Folder) && p.in_manuscript(id)).then_some(item)
}

fn with_descendants(p: &Project, ids: &[ItemId]) -> Vec<ItemId> {
    let mut seen = HashSet::new();
    ids.iter().flat_map(|id| p.subtree(id)).filter(|d| p.is_document(d) && seen.insert(d.clone())).collect()
}

impl Render for TreeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let count = self.rows(cx).len() - 1;
        let list = v_virtual_list(cx.entity(), "tree-rows", self.heights.clone(), |this, range, window, cx| {
            this.render_rows(range, window, cx)
        })
        .track_scroll(&self.scroll)
        .size_full()
        .px_2()
        .pt(px(10.0))
        .pb_6();
        let heading = self.heading(cx);
        let filter = div()
            .px_3()
            .pt(px(14.0))
            .on_action(cx.listener(|this, _: &text_input::Enter, window, cx| this.leave_filter(window, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape_filter(window, cx)))
            .capture_action(cx.listener(|this, _: &text_input::MoveDown, window, cx| {
                cx.stop_propagation();
                this.leave_filter(window, cx)
            }))
            .child(
                // A filter's lines and not a magnifier, so it isn't taken for
                // a third way into the search beside the palette and the tab.
                widgets::input(&self.filter)
                    .cleanable(true)
                    .prefix(Icon::from(gpui_kit::assets::IconName::ListFilter).small().text_color(c.muted)),
            );
        let nothing = (count == 0).then(|| {
            let trash = self.root == self.project.read(cx).project().manifest().trash;
            let what = match (self.filtering(), trash) {
                (true, _) => "tree.filter_none",
                (false, true) => "trash.already_empty",
                (false, false) => "collection.empty",
            };
            div().px(px(22.0)).py(px(20.0)).ui_body().text_color(c.muted).child(lang.t(what))
        });
        let (focus, menu_target) = (self.focus.clone(), self.menu_target.clone());
        let forwarding = std::cell::Cell::new(false);
        div()
            .id("tree-view")
            .role(Role::Group)
            .key_context(TREE)
            .track_focus(&self.focus)
            .on_action(move |action: &ShowContextMenu, window, cx| {
                // An unpainted row can pass the action back to the tree.
                if !focus.is_focused(window) || forwarding.replace(true) {
                    cx.propagate();
                    return;
                }
                menu_target.dispatch_action(action, window, cx);
                forwarding.set(false);
            })
            .on_action(cx.listener(|this, _: &TreeUp, _, cx| this.step(-1, false, cx)))
            .on_action(cx.listener(|this, _: &TreeDown, _, cx| this.step(1, false, cx)))
            .on_action(cx.listener(|this, _: &TreeSelectUp, _, cx| this.step(-1, true, cx)))
            .on_action(cx.listener(|this, _: &TreeSelectDown, _, cx| this.step(1, true, cx)))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|this, _: &SnapshotAllEpisodes, _, cx| {
                let ids = this.chosen(cx);
                cx.emit(TreeEvent::Run(TreeCommand::SnapshotAllEpisodes, ids));
            }))
            .on_action(cx.listener(|this, _: &TreeRename, window, cx| {
                if let Some(s) = this.cursor.clone() {
                    this.start_rename(&s, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TreeTrash, _, cx| {
                let ids = this.chosen(cx);
                this.trash(&ids, cx)
            }))
            .on_action(cx.listener(|this, _: &TreeRestore, _, cx| {
                let ids = this.chosen(cx);
                this.restore(&ids, cx)
            }))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|this, _: &TreeMoveUp, _, cx| this.nudge(Nudge::Up, cx)))
            .on_action(cx.listener(|this, _: &TreeMoveDown, _, cx| this.nudge(Nudge::Down, cx)))
            .on_action(cx.listener(|this, _: &TreeIndent, _, cx| this.nudge(Nudge::Indent, cx)))
            .on_action(cx.listener(|this, _: &TreeOutdent, _, cx| this.nudge(Nudge::Outdent, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .child(heading)
            .when(self.filter_visible, |d| d.child(filter))
            .children(nothing)
            .child(
                div()
                    .id("tree-list")
                    .role(Role::Tree)
                    .aria_label(cx.t("tree.title"))
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                        this.drag_over_tree(ev.event.position, ev.bounds, cx)
                    }))
                    .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                        this.drag_over_tree(ev.event.position, ev.bounds, cx)
                    }))
                    .child(list),
            )
    }
}

/// The web addresses `text` holds one to a line, blank lines aside, when
/// every line is one.
pub fn web_addresses(text: &str) -> Option<Vec<WebUrl>> {
    let urls: Option<Vec<WebUrl>> =
        text.lines().map(str::trim).filter(|l| !l.is_empty()).map(WebUrl::parse).collect();
    urls.filter(|u| !u.is_empty())
}
