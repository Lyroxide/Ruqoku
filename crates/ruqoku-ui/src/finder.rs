use std::ops::Range;

use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::fuzzy;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{COMMANDS, Keys};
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
    /// What is read out after the label: an item's folder, a command's keys.
    detail: String,
    /// A command's live shortcut, drawn as key caps (SH-11).
    keys: Option<Keys>,
    search: String,
}

const ROW: f32 = widgets::LIST_ROW;
/// Whole rows, so the last one shown isn't cut through by the edge.
const MAX_ROWS: usize = 13;

pub struct Finder {
    kind: FinderKind,
    entries: Vec<Entry>,
    shown: Vec<(usize, Vec<usize>)>,
    index: usize,
    input: Entity<InputState>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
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
        let mut f = Finder {
            kind,
            entries,
            shown: Vec::new(),
            index: 0,
            input,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        };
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
            .map(|(i, m)| {
                let n = self.entries[i].label.chars().count();
                (i, m.positions.into_iter().filter(|&p| p < n).collect())
            })
            .collect();
        self.index = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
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
            Target::Command(c) => cx.emit(FinderEvent::Run(c)),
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
            for (k, ch) in e.label.chars().enumerate() {
                let s = div().child(ch.to_string());
                label = label.child(if hits.contains(&k) { s.text_color(c.accent_text) } else { s });
            }
            out.push(
                div()
                    .id(SharedString::from(format!("finder-{i}")))
                    .role(Role::ListBoxOption)
                    .aria_label(e.label.clone())
                    .aria_selected(row == self.index)
                    .when(!e.detail.is_empty(), |d| d.aria_description(e.detail.clone()))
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
                        None => div().flex_none().ui_small().text_color(c.muted).child(e.detail.clone()),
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
            let Some(it) = p.item(&id) else { continue };
            if !p.is_document(&id) && !matches!(it.kind, ItemKind::Image | ItemKind::Webpage) {
                continue;
            }
            let label = display_title(it, lang);
            let mut path = p.path_titles(&id, lang);
            path.pop();
            out.push(Entry {
                search: label.clone(),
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
                search: format!("{label} {}", other.t(c.label)),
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
        });
        let list = if self.shown.is_empty() {
            div()
                .id("finder-list")
                .role(Role::ListBox)
                .aria_label(list_label)
                .px_3()
                .py_2()
                .ui_body()
                .text_color(c.muted)
                .child(cx.t("finder.nothing"))
                .into_any_element()
        } else {
            let h = self.shown.len().min(MAX_ROWS) as f32 * ROW;
            div()
                .id("finder-list")
                .role(Role::ListBox)
                .aria_label(list_label)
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
            .child(Input::new(&self.input).small())
            .child(list);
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
