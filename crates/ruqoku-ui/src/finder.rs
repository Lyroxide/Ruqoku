use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Escape, Input, InputState};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::comments::Target as LinkTarget;
use ruqoku_core::doc::Pos;
use ruqoku_core::search::{self, Field, Matcher, Query};
use ruqoku_core::fuzzy;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{COMMANDS, Keys};
use ruqoku_core::names::{Name, NameIndex};
use ruqoku_core::project::{ItemId, ItemKind, display_title};
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_editor::keymap::ActiveKeymap;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderKind {
    Items,
    Commands,
    SaveLayout,
    ApplyLayout,
    DeleteLayout,
    /// The project's names, to write one at the caret.
    Names,
    /// The folders marked for names, to make a name page in one.
    NameFolders,
    /// The project's foreshadowing and documents, to link a phrase to one.
    LinkTargets,
    /// Project pictures to place between paragraphs.
    Illustrations,
}

impl FinderKind {
    pub(crate) fn is_layout(self) -> bool {
        matches!(self, Self::SaveLayout | Self::ApplyLayout | Self::DeleteLayout)
    }
}

#[derive(Clone, Debug)]
pub enum FinderEvent {
    Open {
        item: ItemId,
        range: Option<Range<Pos>>,
        other_pane: bool,
    },
    /// Run a command by its action name.
    Run(&'static str),
    Layout(String),
    Insert(Name),
    /// An item chosen from those listed, for what the list was opened for.
    Chosen(ItemId),
    /// What a phrase is to link to.
    Link(LinkTarget),
    Dismissed,
}

#[derive(Clone, PartialEq)]
enum Target {
    Item(ItemId),
    Line { item: ItemId, range: Range<Pos>, highlight: Range<usize> },
    Command(&'static str),
    Layout(String),
    NewLayout,
    Name(Name),
    Chosen(ItemId),
    Link(LinkTarget),
}

#[derive(Clone)]
struct Entry {
    target: Target,
    label: String,
    note: String,
    /// What is read out after the label: an item's folder, a command's keys.
    detail: String,
    /// A command's live shortcut, drawn as key caps.
    keys: Option<Keys>,
    /// A label plus extra terms, only for commands and notes.
    search: Option<String>,
}

impl Entry {
    fn layout(name: &str, detail: String, target: Target) -> Self {
        Self { label: name.to_owned(), detail, target, note: String::new(), keys: None, search: None }
    }
}

const ROW: f32 = widgets::LIST_ROW;
/// Whole rows, so the last one shown isn't cut through by the edge.
const MAX_ROWS: usize = 13;

pub struct Finder {
    kind: FinderKind,
    entries: Vec<Entry>,
    lines: Option<Task<()>>,
    shown: Vec<(usize, Vec<usize>)>,
    index: usize,
    project: Entity<ProjectModel>,
    query: String,
    input: Entity<InputState>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    notes_seen: u64,
    names: Arc<NameIndex>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<FinderEvent> for Finder {}

impl Focusable for Finder {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Finder {
    pub fn new(kind: FinderKind, project: &Entity<ProjectModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let names = project.read(cx).names().clone();
        let entries = entries_for(kind, project, &names, cx);
        let placeholder = match kind {
            FinderKind::Items => "finder.items",
            FinderKind::Commands => "finder.commands",
            FinderKind::SaveLayout => "layout.name",
            FinderKind::ApplyLayout | FinderKind::DeleteLayout => "layout.filter",
            FinderKind::Names => "finder.names",
            FinderKind::NameFolders => "finder.name_folders",
            FinderKind::LinkTargets => "finder.link_targets",
            FinderKind::Illustrations => "finder.illustrations",
        };
        let input = cx.new(|cx| InputState::new(window, cx));
        let mut shown = cx.lang();
        let model = project.clone();
        // Enter reaches `ChooserConfirm` once the field passes it on, and
        // `Alt+Enter`, which the field leaves alone, `ChooserConfirmAside`.
        let subs = vec![
            widgets::placeholder(&input, placeholder, window, cx),
            cx.observe_global_in::<EditorConfig>(window, move |this: &mut Self, _, cx| {
                if cx.lang() != shown {
                    shown = cx.lang();
                    this.rebuild(cx);
                }
            }),
            cx.observe(&model, move |this: &mut Self, project, cx| {
                let stale = {
                    let m = project.read(cx);
                    match kind {
                        FinderKind::LinkTargets => m.notes_version() != this.notes_seen,
                        FinderKind::Names => !Arc::ptr_eq(m.names(), &this.names),
                        _ => false,
                    }
                };
                if stale {
                    this.rebuild(cx);
                }
            }),
            // Text still being composed narrows the list too, and the field
            // tells of it only by redrawing.
            cx.observe_in(&input, window, |this: &mut Self, input, _, cx| {
                if input.read(cx).value() != this.query {
                    this.refilter(cx)
                }
            }),
        ];
        input.update(cx, |s, cx| s.focus(window, cx));
        let notes_seen = model.read(cx).notes_version();
        let mut f = Finder {
            kind,
            entries,
            lines: None,
            shown: Vec::new(),
            index: 0,
            project: model,
            query: String::new(),
            input,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            notes_seen,
            names,
            _subs: subs,
        };
        f.refilter(cx);
        f
    }

    pub fn kind(&self) -> FinderKind {
        self.kind
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// The rows shown, in order, each as its label, its note and its detail.
    pub fn rows(&self) -> Vec<[&str; 3]> {
        self.shown
            .iter()
            .map(|(i, _)| {
                let e = &self.entries[*i];
                [e.label.as_str(), e.note.as_str(), e.detail.as_str()]
            })
            .collect()
    }

    pub fn set_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
        self.refilter(cx);
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        self.filter(cx);
        self.index = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let held = self.shown.get(self.index).map(|(i, _)| self.entries[*i].target.clone());
        self.notes_seen = self.project.read(cx).notes_version();
        self.names = self.project.read(cx).names().clone();
        self.entries = entries_for(self.kind, &self.project, &self.names, cx);
        self.filter(cx);
        let found = held.and_then(|t| self.shown.iter().position(|(i, _)| self.entries[*i].target == t));
        self.index = found.unwrap_or(self.index).min(self.shown.len().saturating_sub(1));
        self.scroll.scroll_to_item(self.index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        self.lines = None;
        while self.entries.last().is_some_and(|e| matches!(e.target, Target::Line { .. } | Target::NewLayout)) {
            self.entries.pop();
        }
        let q = self.input.read(cx).value().to_string();
        self.shown = if self.kind == FinderKind::Names {
            self.names.look_up(&q).into_iter().map(|i| (i, Vec::new())).collect()
        } else {
            fuzzy::rank(&q, &self.entries, |e| e.search.as_deref().unwrap_or(&e.label))
                .into_iter()
                .map(|(i, mut m)| {
                    let e = &self.entries[i];
                    if e.search.is_some() && !m.positions.is_empty() {
                        let n = e.label.chars().count();
                        m.positions.retain(|&p| p < n);
                    }
                    (i, m.positions)
                })
                .collect()
        };
        // Layout names are exact, even when fuzzy matching folds two
        // names together. Enter on a new name must not replace a match.
        let name = q.trim();
        if !name.is_empty() && (self.kind.is_layout() || self.kind == FinderKind::Commands) {
            if let Some(row) = self.shown.iter().position(|(i, _)| self.entries[*i].label == name) {
                self.shown[..=row].rotate_right(1);
            } else if self.kind == FinderKind::SaveLayout {
                self.entries.push(Entry::layout(name, cx.t("sheet.save"), Target::NewLayout));
                self.shown.insert(0, (self.entries.len() - 1, Vec::new()));
            }
        }
        self.query = q;
        if self.kind == FinderKind::Items && !self.query.trim().is_empty() {
            self.find_lines(cx);
        }
    }

    fn find_lines(&mut self, cx: &mut Context<Self>) {
        const LIMIT: usize = 200;
        let mut query = Query::literal(self.query.trim());
        query.opts.fold_kana = true;
        let Ok(matcher) = Matcher::new(&query) else { return };
        let matcher = Arc::new(matcher);
        // Keep titles immediately usable. Dropping this task on the next
        // keystroke also skips preparing file paths for later batches.
        let titles = self.entries.len();
        self.lines = Some(cx.spawn(async move |this, cx| {
            let mut remaining = LIMIT;
            for start in (0..titles).step_by(search::BATCH) {
                let Ok(batch) = this.read_with(cx, |this, cx| {
                    let model = this.project.read(cx);
                    this.entries[start..titles.min(start + search::BATCH)]
                        .iter()
                        .filter_map(|entry| {
                            let Target::Item(id) = &entry.target else { return None };
                            if !model.project().is_document(id) {
                                return None;
                            }
                            Some((entry.label.clone(), crate::search::text_source(model, id, &[Field::Text], cx)?))
                        })
                        .collect()
                }) else {
                    return;
                };
                let matcher = matcher.clone();
                let lines =
                    cx.background_executor().spawn(async move { line_entries(batch, &matcher, remaining) }).await;
                remaining -= lines.len();
                if !lines.is_empty()
                    && this
                        .update(cx, |this, cx| {
                            for entry in lines {
                                this.shown.push((this.entries.len(), Vec::new()));
                                this.entries.push(entry);
                            }
                            cx.notify();
                        })
                        .is_err()
                {
                    break;
                }
                if remaining == 0 {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.lines = None;
                cx.notify();
            });
        }));
    }

    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = self.shown.len() as isize;
        if n > 0 {
            self.index = (self.index as isize + d).rem_euclid(n) as usize;
            self.scroll.scroll_to_item(self.index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn confirm(&mut self, index: usize, other_pane: bool, cx: &mut Context<Self>) {
        let Some((i, _)) = self.shown.get(index) else { return };
        match &self.entries[*i].target {
            Target::Item(id) => cx.emit(FinderEvent::Open { item: id.clone(), range: None, other_pane }),
            Target::Line { item, range, .. } => {
                cx.emit(FinderEvent::Open { item: item.clone(), range: Some(range.clone()), other_pane })
            }
            Target::Command(c) => cx.emit(FinderEvent::Run(c)),
            Target::Layout(name) => cx.emit(FinderEvent::Layout(name.clone())),
            Target::NewLayout => cx.emit(FinderEvent::Layout(self.entries[*i].label.clone())),
            Target::Name(n) => cx.emit(FinderEvent::Insert(n.clone())),
            Target::Chosen(id) => cx.emit(FinderEvent::Chosen(id.clone())),
            Target::Link(t) => cx.emit(FinderEvent::Link(t.clone())),
        }
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = chrome(cx);
        let platform = widgets::key_platform(cx);
        let mut out = Vec::with_capacity(range.len());
        for row in range {
            let Some((i, hits)) = self.shown.get(row) else { break };
            let e = &self.entries[*i];
            let mut label = div().flex().min_w_0().truncate();
            if let Target::Line { highlight, .. } = &e.target {
                label = label.child(crate::search::marked(e.label.clone(), highlight.clone(), &c));
            } else {
                for (k, ch) in e.label.chars().enumerate() {
                    let s = div().child(ch.to_string());
                    label = label.child(if hits.contains(&k) { s.text_color(c.accent_text) } else { s });
                }
            }
            if !e.note.is_empty() {
                label = label.child(div().pl_3().text_color(c.muted).child(e.note.clone()));
            }
            let described = [e.note.as_str(), e.detail.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
            out.push(
                div()
                    .id(SharedString::from(format!("finder-{i}")))
                    .debug_selector(move || format!("finder-{i}").into())
                    .role(Role::ListBoxOption)
                    .aria_label(e.label.clone())
                    .aria_selected(row == self.index)
                    .when(!described.is_empty(), |d| d.aria_description(described.join(" ")))
                    .h(px(ROW))
                    .w_full()
                    .px_3()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .when(row == self.index, |d| d.bg(c.selected))
                    .hover(|d| d.bg(c.hover))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(label)
                    .child(match &e.keys {
                        Some(keys) => widgets::key_caps(keys, platform, &c),
                        None => div()
                            .flex_none()
                            .when(matches!(e.target, Target::Line { .. }), |d| d.max_w(px(230.)).truncate())
                            .ui_small()
                            .text_color(c.muted)
                            .child(e.detail.clone()),
                    })
                    .on_click(cx.listener(move |this, ev: &gpui_kit::ClickEvent, _, cx| {
                        this.confirm(row, ev.modifiers().alt, cx)
                    }))
                    .into_any_element(),
            );
        }
        out
    }
}

fn line_entries(batch: Vec<(String, search::TextSource)>, matcher: &Matcher, limit: usize) -> Vec<Entry> {
    let mut lines = Vec::new();
    for (title, source) in batch {
        let Ok(item) = source.matching_lines(matcher, 12, limit - lines.len()) else { continue };
        for hit in item.hits {
            lines.push(Entry {
                target: Target::Line { item: item.id.clone(), range: hit.positions(), highlight: hit.highlight },
                label: hit.excerpt,
                detail: title.clone(),
                note: String::new(),
                keys: None,
                search: None,
            });
            if lines.len() == limit {
                return lines;
            }
        }
    }
    lines
}

fn entries_for(kind: FinderKind, project: &Entity<ProjectModel>, names: &NameIndex, cx: &mut App) -> Vec<Entry> {
    match kind {
        FinderKind::Items => item_entries(project, cx.lang(), cx),
        FinderKind::Commands | FinderKind::SaveLayout | FinderKind::ApplyLayout | FinderKind::DeleteLayout => {
            let mut entries = if kind == FinderKind::Commands { command_entries(cx.lang(), cx) } else { Vec::new() };
            let detail = cx.t(match kind {
                FinderKind::SaveLayout => "sheet.update",
                FinderKind::DeleteLayout => "sheet.delete",
                _ => "layout.apply",
            });
            if let Some(layouts) = project.read(cx).saved_layouts() {
                entries.extend(
                    layouts.keys().map(|name| Entry::layout(name, detail.clone(), Target::Layout(name.clone()))),
                );
            }
            entries
        }
        FinderKind::Names => name_entries(project, names, cx.lang(), cx),
        FinderKind::NameFolders => folder_entries(project, cx.lang(), cx),
        FinderKind::LinkTargets => link_entries(project, cx.lang(), cx),
        FinderKind::Illustrations => item_entries(project, cx.lang(), cx)
            .into_iter()
            .filter_map(|mut e| {
                let Target::Item(id) = e.target else { return None };
                if project.read(cx).project().item(&id)?.kind != ItemKind::Image {
                    return None;
                }
                e.target = Target::Chosen(id);
                Some(e)
            })
            .collect(),
    }
}

fn link_entries(project: &Entity<ProjectModel>, lang: Lang, cx: &mut App) -> Vec<Entry> {
    let planted = project.update(cx, |m, cx| m.foreshadowing(cx));
    let p = project.read(cx).project();
    let kind = lang.t("comment.kind_foreshadowing");
    let notes = planted.iter().filter_map(|f| {
        let title = display_title(p.item(&f.doc)?, lang);
        let label = crate::inspector::quoted(&f.note.quote, lang);
        Some(Entry {
            search: Some(format!("{label} {} {title}", f.note.body)),
            note: f.note.body.clone(),
            detail: format!("{kind}　{title}"),
            keys: None,
            label,
            target: Target::Link(LinkTarget::Note { doc: f.doc.clone(), note: f.note.id.clone() }),
        })
    });
    let docs = item_entries(project, lang, cx).into_iter().filter_map(|mut e| match e.target {
        Target::Item(id) if project.read(cx).project().is_document(&id) => {
            e.target = Target::Link(LinkTarget::Document(id));
            Some(e)
        }
        _ => None,
    });
    let notes: Vec<Entry> = notes.collect();
    notes.into_iter().chain(docs).collect()
}

fn folder_entries(project: &Entity<ProjectModel>, lang: Lang, cx: &App) -> Vec<Entry> {
    let p = project.read(cx).project();
    p.name_folders()
        .into_iter()
        .filter_map(|id| {
            let label = display_title(p.item(&id)?, lang);
            let mut path = p.path_titles(&id, lang);
            path.pop();
            Some(Entry {
                search: None,
                note: String::new(),
                detail: path.join(" / "),
                keys: None,
                label,
                target: Target::Chosen(id),
            })
        })
        .collect()
}

fn name_entries(project: &Entity<ProjectModel>, names: &NameIndex, lang: Lang, cx: &App) -> Vec<Entry> {
    let p = project.read(cx).project();
    names
        .names()
        .iter()
        .map(|n| Entry {
            label: n.text.clone(),
            note: match (&n.reading, n.canonical_ruby()) {
                (_, Some(r)) => format!("《{r}》"),
                (Some(r), None) => r.clone(),
                (None, None) => String::new(),
            },
            detail: p.item(&n.page).map(|it| display_title(it, lang)).unwrap_or_default(),
            keys: None,
            search: None,
            target: Target::Name(n.clone()),
        })
        .collect()
}

fn item_entries(project: &Entity<ProjectModel>, lang: Lang, cx: &App) -> Vec<Entry> {
    let p = project.read(cx).project();
    let mut out = Vec::new();
    for root in p.roots() {
        if p.in_trash(&root) {
            continue;
        }
        for id in p.subtree(&root) {
            let Some(it) = p.item(&id) else { continue };
            if !p.is_document(&id) && !it.kind.is_reference() {
                continue;
            }
            let label = display_title(it, lang);
            let mut path = p.path_titles(&id, lang);
            path.pop();
            out.push(Entry {
                search: None,
                note: String::new(),
                detail: path.join(" / "),
                keys: None,
                label,
                target: Target::Item(id),
            });
        }
    }
    out
}

fn command_entries(lang: Lang, cx: &App) -> Vec<Entry> {
    let other = if lang == Lang::Ja { Lang::En } else { Lang::Ja };
    let keymap = cx.try_global::<ActiveKeymap>().map(|k| k.keymap());
    let platform = widgets::key_platform(cx);
    COMMANDS
        .iter()
        .filter(|c| c.palette)
        .map(|c| {
            let label = lang.t(c.label);
            let keys = keymap.and_then(|k| k.bindings_for(c.id).next().map(|b| b.keys.clone()));
            Entry {
                search: Some(format!("{label} {}", other.t(c.label))),
                note: String::new(),
                detail: keys.as_ref().map(|k| k.label(platform)).unwrap_or_default(),
                keys,
                label,
                target: Target::Command(c.id),
            }
        })
        .collect()
}

impl Render for Finder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let list_label = cx.t(match self.kind {
            FinderKind::Items => "cmd.quick_open",
            FinderKind::Commands => "cmd.command_palette",
            FinderKind::SaveLayout => "cmd.save_layout",
            FinderKind::ApplyLayout => "cmd.apply_layout",
            FinderKind::DeleteLayout => "cmd.delete_layout",
            FinderKind::Names => "cmd.insert_name",
            FinderKind::NameFolders => "cmd.add_name_page",
            FinderKind::LinkTargets => "cmd.add_link",
            FinderKind::Illustrations => "cmd.insert_illustration",
        });
        let list = if self.shown.is_empty() {
            div()
                .id("finder-list")
                .role(Role::ListBox)
                .aria_label(list_label.clone())
                .px_3()
                .py_2()
                .ui_body()
                .text_color(c.muted)
                .child(cx.t(if self.lines.is_some() {
                    "search.searching"
                } else if self.kind == FinderKind::Illustrations && self.entries.is_empty() {
                    "illustration.no_images"
                } else if self.kind.is_layout() && self.entries.is_empty() {
                    "layout.none"
                } else {
                    "finder.nothing"
                }))
                .into_any_element()
        } else {
            let h = self.shown.len().min(MAX_ROWS) as f32 * ROW;
            div()
                .id("finder-list")
                .role(Role::ListBox)
                .aria_label(list_label.clone())
                .h(px(h))
                .child(
                    uniform_list(
                        "finder-rows",
                        self.shown.len(),
                        cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .into_any_element()
        };
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(this.index, false, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirmAside, _, cx| this.confirm(this.index, true, cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(FinderEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(FinderEvent::Dismissed)))
            .occlude()
            .w(px(560.0))
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(10.0))
            .shadow_lg()
            .ui_body()
            .when(self.kind.is_layout(), |d| {
                d.child(div().px_2().pt_1().ui_small().text_color(c.muted).child(list_label))
            })
            .child(Input::new(&self.input).small())
            .when(self.kind != FinderKind::SaveLayout || !self.shown.is_empty(), |d| d.child(list));
        widgets::modal(
            "finder-backdrop",
            widgets::MODAL_TOP,
            false,
            false,
            cx.listener(|_, _, _, cx| cx.emit(FinderEvent::Dismissed)),
            panel,
        )
    }
}
