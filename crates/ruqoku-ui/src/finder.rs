use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Escape, InputState};
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, Hsla,
    InteractiveElement, IntoElement, MouseDownEvent, ParentElement, Pixels, Render, Role, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, StyledText, Subscription, UnderlineStyle,
    UniformListScrollHandle, Window, div, prelude::*, px, relative, uniform_list,
};

use ruqoku_core::comments::Target as LinkTarget;
use ruqoku_core::fuzzy;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::keymap::{COMMANDS, Keys};
use ruqoku_core::names::{Name, NameIndex};
use ruqoku_core::project::{ItemId, ItemKind, Project, display_title};
use ruqoku_core::workspace::SavedLayout;
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_editor::keymap::ActiveKeymap;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton, ItemIcon, Named};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderKind {
    /// The titles to go to. A `>` typed first turns the list to the commands.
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
        other_pane: bool,
    },
    /// Look for these words in the project's text.
    Search(String),
    /// Run a command by its action name.
    Run(&'static str),
    Layout(String),
    DeleteLayout(String),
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
    Search(String),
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

/// How far down the window the list hangs, and the most of the window its
/// rows take, as shares of the window's height.
const TOP: f32 = 0.11;
const TALL: f32 = 0.52;

/// Whole rows, so the last one shown isn't cut through by the edge.
fn rows_shown(rows: usize, tall: f32) -> usize {
    rows.min((tall / ROW).floor().max(3.0) as usize)
}

/// The list the words typed ask for, and the words without what asks for it.
/// A Japanese input method writes the sign full width.
fn asked(kind: FinderKind, typed: &str) -> (FinderKind, &str) {
    match typed.strip_prefix(['>', '＞']) {
        Some(rest) if kind == FinderKind::Items => (FinderKind::Commands, rest.trim_start()),
        _ => (kind, typed),
    }
}

/// The bytes of `label` the characters at `hits` take, neighbours joined.
fn marks(label: &str, hits: &[usize]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (_, (at, c)) in label.char_indices().enumerate().filter(|(k, _)| hits.contains(k)) {
        let end = at + c.len_utf8();
        match out.last_mut() {
            Some(last) if last.end == at => last.end = end,
            _ => out.push(at..end),
        }
    }
    out
}

/// What a saved layout holds, in a few words.
fn layout_about(layout: &SavedLayout, lang: Lang) -> String {
    let panes = layout.windows.iter().map(|w| w.layout.count()).sum::<usize>();
    let panes = lang.t_args("layout.panes", &[("n", &i18n::format_int(panes))]);
    if layout.inspector_visible {
        [panes, lang.t("inspector.details")].join(&lang.t("common.list_sep"))
    } else {
        panes
    }
}

pub struct Finder {
    kind: FinderKind,
    /// The list shown: `kind`, or the commands while a `>` asks for them.
    mode: FinderKind,
    entries: Vec<Entry>,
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
            FinderKind::Items => Some("finder.items"),
            FinderKind::Commands => Some("finder.commands"),
            // The field is named beside it.
            FinderKind::SaveLayout => None,
            FinderKind::ApplyLayout | FinderKind::DeleteLayout => Some("layout.filter"),
            FinderKind::Names => Some("finder.names"),
            FinderKind::NameFolders => Some("finder.name_folders"),
            FinderKind::LinkTargets => Some("finder.link_targets"),
            FinderKind::Illustrations => Some("finder.illustrations"),
        };
        let input = cx.new(|cx| InputState::new(window, cx));
        let mut shown = cx.lang();
        let model = project.clone();
        // Enter reaches `ChooserConfirm` once the field passes it on, and
        // `Alt+Enter`, which the field leaves alone, `ChooserConfirmAside`.
        let mut subs = vec![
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
        subs.extend(placeholder.map(|key| widgets::placeholder(&input, key, window, cx)));
        input.update(cx, |s, cx| s.focus(window, cx));
        let notes_seen = model.read(cx).notes_version();
        let mut f = Finder {
            kind,
            mode: kind,
            entries,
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
        self.entries = entries_for(self.mode, &self.project, &self.names, cx);
        self.filter(cx);
        let found = held.and_then(|t| self.shown.iter().position(|(i, _)| self.entries[*i].target == t));
        self.index = found.unwrap_or(self.index).min(self.shown.len().saturating_sub(1));
        self.scroll.scroll_to_item(self.index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().to_string();
        let (mode, q) = asked(self.kind, &typed);
        if mode != self.mode {
            self.mode = mode;
            self.entries = entries_for(mode, &self.project, &self.names, cx);
        }
        while self.entries.last().is_some_and(|e| matches!(e.target, Target::Search(_) | Target::NewLayout)) {
            self.entries.pop();
        }
        self.shown = if mode == FinderKind::Names {
            self.names.look_up(q).into_iter().map(|i| (i, Vec::new())).collect()
        } else {
            fuzzy::rank(q, &self.entries, |e| e.search.as_deref().unwrap_or(&e.label))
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
        if !name.is_empty() && (mode.is_layout() || mode == FinderKind::Commands) {
            if let Some(row) = self.shown.iter().position(|(i, _)| self.entries[*i].label == name) {
                self.shown[..=row].rotate_right(1);
            } else if mode == FinderKind::SaveLayout {
                self.entries.push(Entry::layout(name, cx.t("sheet.save"), Target::NewLayout));
                self.shown.insert(0, (self.entries.len() - 1, Vec::new()));
            }
        }
        // The list goes to titles. The same words are looked for in the text
        // from its last row, which is all there is when no title has them.
        if mode == FinderKind::Items && !name.is_empty() {
            const SEARCH: &str = "ruqoku::FindInProject";
            self.shown.push((self.entries.len(), Vec::new()));
            self.entries.push(Entry {
                label: cx.t_args("finder.search_text", &[("words", name)]),
                note: String::new(),
                detail: widgets::shortcut_label(cx, SEARCH).unwrap_or_default(),
                keys: widgets::shortcut(cx, SEARCH),
                search: None,
                target: Target::Search(name.to_owned()),
            });
        }
        self.query = typed;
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
            Target::Item(id) => cx.emit(FinderEvent::Open { item: id.clone(), other_pane }),
            Target::Search(words) => cx.emit(FinderEvent::Search(words.clone())),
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
        let p = self.project.read(cx).project();
        let deletes = self.mode == FinderKind::ApplyLayout;
        let mut out = Vec::with_capacity(range.len());
        for row in range {
            let Some((i, hits)) = self.shown.get(row) else { break };
            let i = *i;
            let e = &self.entries[i];
            let chosen = row == self.index;
            let ink = if chosen { c.chosen() } else { c.clone() };
            let mark = HighlightStyle {
                color: Some(ink.accent_text),
                underline: c.eink.then_some(UnderlineStyle { thickness: px(1.0), color: None, wavy: false }),
                ..Default::default()
            };
            let marked = marks(&e.label, hits).into_iter().map(|r| (r, mark));
            let label = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(div().min_w_0().truncate().child(StyledText::new(e.label.clone()).with_highlights(marked)))
                .when(!e.note.is_empty(), |d| {
                    d.child(div().min_w_0().truncate().ui_small().text_color(ink.muted).child(e.note.clone()))
                });
            let hint = match &e.target {
                // Its page's title says something only of an alias.
                Target::Name(_) if e.detail == e.label || e.detail.is_empty() => String::new(),
                Target::Name(_) => cx.t_args("finder.alias_of", &[("title", &e.detail)]),
                _ => e.detail.clone(),
            };
            let described: Vec<_> =
                [e.note.as_str(), e.detail.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
            let icon = (self.mode != FinderKind::Commands).then(|| self.icon(e, p, &ink)).flatten();
            let layout = match &e.target {
                Target::Layout(name) if deletes => Some(name.clone()),
                _ => None,
            };
            let onward = matches!(e.target, Target::Search(_)) && row > 0;
            out.push(
                div()
                    .id(SharedString::from(format!("finder-{i}")))
                    .debug_selector(move || format!("finder-{i}"))
                    .role(Role::ListBoxOption)
                    .aria_label(e.label.clone())
                    .aria_selected(chosen)
                    .when(!described.is_empty(), |d| d.aria_description(described.join(" ")))
                    .relative()
                    .h(px(ROW))
                    .w_full()
                    .pl(px(9.0))
                    .pr(px(if deletes { 5.0 } else { 9.0 }))
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .cursor_pointer()
                    .text_color(ink.fg)
                    .map(|d| if chosen { d.bg(c.selected) } else { d.hover(|d| d.bg(c.hover)) })
                    .when(onward, |d| {
                        d.child(div().absolute().top_0().left_0().right_0().h(px(1.0)).bg(c.border_faint))
                    })
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .children(icon)
                    .child(label)
                    .child(match &e.keys {
                        Some(keys) => widgets::key_caps(keys, platform, &c),
                        // The nearest folder ends a path, so a long one is cut at its start.
                        None => div()
                            .flex_none()
                            .max_w(px(270.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_start()
                            .ui_small()
                            .text_color(ink.muted)
                            .child(hint),
                    })
                    .children(layout.map(|name| {
                        widgets::mini_icon(SharedString::from(format!("finder-delete-{i}")))
                            .debug_selector(move || format!("finder-delete-{i}"))
                            .text_color(ink.muted)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(FinderEvent::DeleteLayout(name.clone()));
                            }))
                            .icon_tip(AssetIcon::Trash, cx.t("sheet.delete"))
                    }))
                    .on_click(cx.listener(move |this, ev: &gpui_kit::ClickEvent, _, cx| {
                        this.confirm(row, ev.modifiers().alt, cx)
                    }))
                    .into_any_element(),
            );
        }
        out
    }

    /// What stands before a row's words, an item's in the colour of its label.
    fn icon(&self, e: &Entry, p: &Project, ink: &Chrome) -> Option<Icon> {
        let of = |id: &ItemId| {
            let it = p.item(id)?;
            let tint = widgets::item_icon_color(p, it, ink).filter(|_| !ink.eink);
            Some((widgets::item_icon(p, it, false), tint.unwrap_or(ink.muted)))
        };
        let drawn = |icon: AssetIcon| Some((ItemIcon::Drawn(icon), ink.muted));
        let (icon, tint): (ItemIcon, Hsla) = match &e.target {
            Target::Item(id) | Target::Chosen(id) | Target::Link(LinkTarget::Document(id)) => of(id)?,
            Target::Name(name) => of(&name.page)?,
            Target::Link(_) => drawn(AssetIcon::Sprout)?,
            Target::Search(_) => drawn(AssetIcon::Search)?,
            Target::Layout(_) => drawn(AssetIcon::PanelsTopLeft)?,
            Target::NewLayout => drawn(AssetIcon::Plus)?,
            Target::Command(_) => return None,
        };
        Some(Icon::new(icon).with_size(crate::scale::ICON).flex_none().text_color(tint))
    }

    /// The rows, as many as fit in `tall`.
    fn list(&self, tall: f32, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let list = div().id("finder-list").debug_selector(|| "finder-list".into()).role(Role::ListBox).aria_label(cx.t(
            match self.mode {
                FinderKind::Items => "cmd.quick_open",
                FinderKind::Commands => "cmd.command_palette",
                FinderKind::SaveLayout => "cmd.save_layout",
                FinderKind::ApplyLayout => "cmd.apply_layout",
                FinderKind::DeleteLayout => "cmd.delete_layout",
                FinderKind::Names => "cmd.insert_name",
                FinderKind::NameFolders => "cmd.add_name_page",
                FinderKind::LinkTargets => "cmd.add_link",
                FinderKind::Illustrations => "cmd.insert_illustration",
            },
        ));
        if self.shown.is_empty() {
            let nothing = match self.mode {
                FinderKind::Illustrations if self.entries.is_empty() => "illustration.no_images",
                mode if mode.is_layout() && self.entries.is_empty() => "layout.none",
                _ => "finder.nothing",
            };
            return list
                .min_h(px(ROW))
                .px(px(9.0))
                .flex()
                .items_center()
                .ui_body()
                .text_color(c.muted)
                .child(cx.t(nothing))
                .into_any_element();
        }
        list.h(px(rows_shown(self.shown.len(), tall) as f32 * ROW))
            .ui_list()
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
    }

    /// What the keys do, under the titles.
    fn hints(&self, c: &Chrome, cx: &App) -> Div {
        let platform = widgets::key_platform(cx);
        let hint = |keys: Option<Keys>, does: &str| {
            keys.map(|keys| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(widgets::key_caps(&keys, platform, c))
                    .child(cx.t(does))
            })
        };
        div()
            .px(px(9.0))
            .pt(px(6.0))
            .pb(px(3.0))
            .flex()
            .flex_wrap()
            .gap_x(px(16.0))
            .gap_y(px(4.0))
            .ui_small()
            .text_color(c.muted)
            .children(hint(Keys::parse(">", platform).ok(), "finder.hint_commands"))
            .children(hint(widgets::shortcut(cx, "ruqoku::ChooserConfirmAside"), "finder.hint_aside"))
    }

    /// A list over the page: the field, and under it the rows.
    fn render_list(&self, height: Pixels, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let icon = match self.mode {
            FinderKind::Commands => AssetIcon::Terminal,
            FinderKind::Items => AssetIcon::CornerDownLeft,
            _ => AssetIcon::Search,
        };
        let height = f32::from(height);
        div()
            .w(px(620.0))
            .max_w(relative(0.92))
            .p(px(8.0))
            .flex()
            .flex_col()
            .child(
                widgets::input(&self.input)
                    .h(px(40.0))
                    .ui_list()
                    .prefix(Icon::from(icon).with_size(crate::scale::ICON).text_color(c.muted)),
            )
            .child(div().py(px(6.0)).child(self.list(height * TALL, c, cx)))
            .when(self.mode == FinderKind::Items, |d| d.child(self.hints(c, cx)))
    }

    /// The saved layouts, or the name to save this one under, as a dialog.
    fn render_layouts(&self, height: Pixels, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let saving = self.kind == FinderKind::SaveLayout;
        let title = cx.t(match self.kind {
            FinderKind::SaveLayout => "cmd.save_layout",
            FinderKind::DeleteLayout => "cmd.delete_layout",
            _ => "cmd.apply_layout",
        });
        let field = widgets::input(&self.input);
        let field = if saving {
            widgets::field_row(cx.t("layout.name"), field.aria_label(cx.t("layout.name")), c)
        } else {
            div().child(field.prefix(Icon::from(AssetIcon::Search).with_size(crate::scale::ICON).text_color(c.muted)))
        };
        let close = widgets::close_button(
            "finder-close",
            cx,
            cx.listener(|_, _, _, cx| cx.emit(FinderEvent::Dismissed)),
        );
        let lists = !saving || !self.shown.is_empty();
        // The header, the field and the footer take what is left.
        let tall = (f32::from(height) - 300.0).min(360.0);
        let list = lists.then(|| div().pt(px(8.0)).child(self.list(tall, c, cx)));
        let replaces = self.shown.get(self.index).is_some_and(|(i, _)| self.entries[*i].target != Target::NewLayout);
        let answers = saving.then(|| {
            widgets::footer_bar(c)
                .child(div().flex_1())
                .child(
                    widgets::button("finder-cancel")
                        .named(cx.t("common.cancel"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(FinderEvent::Dismissed))),
                )
                .child(
                    widgets::button("finder-save")
                        .debug_selector(|| "finder-save".into())
                        .primary()
                        .disabled(self.shown.is_empty())
                        .named(cx.t(if replaces { "sheet.update" } else { "sheet.save" }))
                        .on_click(cx.listener(|this, _, _, cx| this.confirm(this.index, false, cx))),
                )
        });
        div()
            .w(px(if saving { widgets::DIALOG_SMALL } else { widgets::DIALOG }))
            .max_w(relative(0.94))
            .flex()
            .flex_col()
            .child(widgets::header(c, title, close, cx))
            .child(div().px(px(20.0)).pt(px(14.0)).pb(px(14.0)).flex().flex_col().child(field).children(list))
            .children(answers)
    }
}

fn entries_for(kind: FinderKind, project: &Entity<ProjectModel>, names: &NameIndex, cx: &mut App) -> Vec<Entry> {
    match kind {
        FinderKind::Items => item_entries(project, cx.lang(), cx),
        FinderKind::Commands | FinderKind::SaveLayout | FinderKind::ApplyLayout | FinderKind::DeleteLayout => {
            let mut entries = if kind == FinderKind::Commands { command_entries(cx.lang(), cx) } else { Vec::new() };
            let lang = cx.lang();
            // Among the commands a layout says what choosing it does, and in a
            // list of its own what it holds.
            let does = match kind {
                FinderKind::Commands => Some("layout.apply"),
                FinderKind::SaveLayout => Some("sheet.update"),
                _ => None,
            };
            if let Some(layouts) = project.read(cx).saved_layouts() {
                entries.extend(layouts.iter().map(|(name, layout)| {
                    let detail = does.map_or_else(|| layout_about(layout, lang), |key| lang.t(key));
                    Entry::layout(name, detail, Target::Layout(name.clone()))
                }));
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
                detail: path.join(" › "),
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
                detail: path.join(" › "),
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let height = window.viewport_size().height;
        let layouts = self.kind.is_layout();
        let panel = if layouts { self.render_layouts(height, &c, cx) } else { self.render_list(height, &c, cx) };
        let panel = widgets::lifted(panel, &c)
            .debug_selector(|| "finder".into())
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(this.index, false, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirmAside, _, cx| this.confirm(this.index, true, cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(FinderEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(FinderEvent::Dismissed)))
            .occlude()
            .cursor_default()
            .ui_body();
        let dismiss = cx.listener(|_, _: &MouseDownEvent, _, cx| cx.emit(FinderEvent::Dismissed));
        if layouts {
            widgets::centred_modal("finder-backdrop", dismiss, panel)
        } else {
            widgets::modal("finder-backdrop", (f32::from(height) * TOP).round(), true, true, dismiss, panel)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greater_than_sign_asks_for_the_commands() {
        use FinderKind::{Commands, Items, Names};
        assert_eq!(asked(Items, "> 保存"), (Commands, "保存"));
        assert_eq!(asked(Items, "＞保存"), (Commands, "保存"), "full width too");
        assert_eq!(asked(Items, "保存>"), (Items, "保存>"));
        assert_eq!(asked(Names, ">"), (Names, ">"), "only from the titles");
    }

    #[test]
    fn neighbouring_matches_are_marked_as_one() {
        assert_eq!(marks("蔦の奥へ", &[0, 1, 3]), [0..6, 9..12]);
        assert!(marks("chapter", &[]).is_empty());
    }

    #[test]
    fn the_rows_shown_are_whole_and_never_fewer_than_three() {
        assert_eq!(rows_shown(2, 500.0), 2);
        assert_eq!(rows_shown(200, 312.0), 9);
        assert_eq!(rows_shown(200, 40.0), 3);
    }
}
