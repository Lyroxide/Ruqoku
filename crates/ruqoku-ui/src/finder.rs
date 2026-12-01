use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::*, px,
};

use ruqoku_core::fuzzy;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::COMMANDS;
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_editor::keymap::ActiveKeymap;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::project::ProjectModel;
use crate::theme::chrome;
use crate::widgets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderKind {
    Items,
    Commands,
}

#[derive(Clone, Debug)]
pub enum FinderEvent {
    Open { item: ItemId, other_pane: bool },
    /// Run a command by its action name.
    Run(&'static str),
    Dismissed,
}

#[derive(Clone)]
enum Target {
    Item(ItemId),
    Command(&'static str),
}

#[derive(Clone)]
struct Entry {
    target: Target,
    label: String,
    detail: String,
    search: String,
}

const ROWS: usize = 50;

pub struct Finder {
    kind: FinderKind,
    entries: Vec<Entry>,
    shown: Vec<(usize, Vec<usize>)>,
    index: usize,
    input: Entity<InputState>,
    focus: FocusHandle,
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
        let entries = entries_for(kind, project, cx);
        let placeholder = match kind {
            FinderKind::Items => "finder.items",
            FinderKind::Commands => "finder.commands",
        };
        let input = cx.new(|cx| InputState::new(window, cx));
        let mut shown = cx.lang();
        let project = project.clone();
        // Enter reaches `ChooserConfirm` once the field passes it on, and
        // `Alt+Enter`, which the field leaves alone, `ChooserConfirmAside`.
        let subs = vec![
            widgets::placeholder(&input, placeholder, window, cx),
            cx.observe_global_in::<EditorConfig>(window, move |this: &mut Self, _, cx| {
                if cx.lang() != shown {
                    shown = cx.lang();
                    this.entries = entries_for(kind, &project, cx);
                    this.refilter(cx);
                }
            }),
            cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    this.refilter(cx)
                }
            }),
        ];
        input.update(cx, |s, cx| s.focus(window, cx));
        let mut f = Finder { kind, entries, shown: Vec::new(), index: 0, input, focus: cx.focus_handle(), _subs: subs };
        f.refilter(cx);
        f
    }

    pub fn kind(&self) -> FinderKind {
        self.kind
    }

    pub fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn set_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
        self.refilter(cx);
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let q = self.input.read(cx).value().to_string();
        let ranked = fuzzy::rank(&q, &self.entries, |e| &e.search);
        self.shown = ranked
            .into_iter()
            .take(ROWS)
            .map(|(i, m)| {
                let n = self.entries[i].label.chars().count();
                (i, m.positions.into_iter().filter(|&p| p < n).collect())
            })
            .collect();
        self.index = 0;
        cx.notify();
    }

    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = self.shown.len() as isize;
        if n > 0 {
            self.index = (self.index as isize + d).rem_euclid(n) as usize;
            cx.notify();
        }
    }

    fn confirm(&mut self, index: usize, other_pane: bool, cx: &mut Context<Self>) {
        let Some((i, _)) = self.shown.get(index) else { return };
        match &self.entries[*i].target {
            Target::Item(id) => cx.emit(FinderEvent::Open { item: id.clone(), other_pane }),
            Target::Command(c) => cx.emit(FinderEvent::Run(c)),
        }
    }
}

fn entries_for(kind: FinderKind, project: &Entity<ProjectModel>, cx: &App) -> Vec<Entry> {
    match kind {
        FinderKind::Items => item_entries(project, cx.lang(), cx),
        FinderKind::Commands => command_entries(cx.lang(), cx),
    }
}

fn item_entries(project: &Entity<ProjectModel>, lang: Lang, cx: &App) -> Vec<Entry> {
    let p = project.read(cx).project();
    let mut out = Vec::new();
    for root in p.roots() {
        if p.in_trash(&root) {
            continue;
        }
        for id in p.subtree(&root) {
            if !p.is_document(&id) {
                continue;
            }
            let Some(it) = p.item(&id) else { continue };
            let label = display_title(it, lang);
            let mut path = p.path_titles(&id, lang);
            path.pop();
            out.push(Entry { search: label.clone(), detail: path.join(" / "), label, target: Target::Item(id) });
        }
    }
    out
}

fn command_entries(lang: Lang, cx: &App) -> Vec<Entry> {
    let other = if lang == Lang::Ja { Lang::En } else { Lang::Ja };
    let keymap = cx.try_global::<ActiveKeymap>().map(|k| k.keymap());
    COMMANDS
        .iter()
        .filter(|c| c.palette)
        .map(|c| {
            let label = lang.t(c.label);
            let keys = keymap
                .and_then(|k| k.bindings_for(c.id).next().map(|b| b.keys.to_string()))
                .unwrap_or_default();
            Entry { search: format!("{label} {}", other.t(c.label)), detail: keys, label, target: Target::Command(c.id) }
        })
        .collect()
}

impl Render for Finder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let mut list = div()
            .id("finder-list")
            .role(Role::ListBox)
            .aria_label(cx.t(match self.kind {
                FinderKind::Items => "cmd.quick_open",
                FinderKind::Commands => "cmd.command_palette",
            }))
            .flex()
            .flex_col()
            .max_h(px(380.0))
            .overflow_hidden();
        if self.shown.is_empty() {
            list = list.child(div().px_3().py_2().text_sm().text_color(c.muted).child(cx.t("finder.nothing")));
        }
        for (row, (i, hits)) in self.shown.iter().enumerate() {
            let e = &self.entries[*i];
            let mut label = div().flex().min_w_0().truncate();
            for (k, ch) in e.label.chars().enumerate() {
                let s = div().child(ch.to_string());
                label = label.child(if hits.contains(&k) { s.text_color(c.accent) } else { s });
            }
            list = list.child(
                div()
                    .id(SharedString::from(format!("finder-{i}")))
                    .role(Role::ListBoxOption)
                    .aria_label(e.label.clone())
                    .aria_selected(row == self.index)
                    .when(!e.detail.is_empty(), |d| d.aria_description(e.detail.clone()))
                    .px_3()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .when(row == self.index, |d| d.bg(c.selected))
                    .hover(|d| d.bg(c.hover))
                    .flex()
                    .justify_between()
                    .gap_3()
                    .child(label)
                    .child(div().flex_none().text_xs().text_color(c.muted).child(e.detail.clone()))
                    .on_click(cx.listener(move |this, ev: &gpui_kit::ClickEvent, _, cx| {
                        this.confirm(row, ev.modifiers().alt, cx)
                    })),
            );
        }
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(this.index, false, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirmAside, _, cx| this.confirm(this.index, true, cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(FinderEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(FinderEvent::Dismissed)))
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
            .text_sm()
            .child(Input::new(&self.input))
            .child(list);
        widgets::modal(
            "finder-backdrop",
            64.0,
            false,
            false,
            cx.listener(|_, _, _, cx| cx.emit(FinderEvent::Dismissed)),
            panel,
        )
    }
}
