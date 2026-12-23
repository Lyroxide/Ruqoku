//! Settings ▸ Keyboard: every command with its shortcuts, listed the way the
//! menus are, and changing them by pressing the new keys.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Disableable, Icon, IconName};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, IntoElement, ParentElement, Render, Role, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::fuzzy;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{Binding, COMMANDS, Command, Keymap, Keys, Overrides, Problem, Scope};
use ruqoku_core::save_queue::Folder;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::{self, ActiveKeymap};

use crate::page::{Body, Stroke, StrokeGroup};
use crate::scale::{self, TypeScale};
use crate::settings_page::{AppFiles, GUTTER, SettingsPage};
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};
use crate::widgets::Named;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub command: &'static Command,
    pub scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recording {
    Search,
    Add(Row),
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub row: Row,
    pub keys: Vec<Keys>,
    pub rivals: Vec<Row>,
    resolved: Overrides,
}

impl Conflict {
    fn new(row: Row, keys: Vec<Keys>, rival_bindings: &[&Binding], resolved: Overrides) -> Conflict {
        let mut rivals = Vec::new();
        for b in rival_bindings {
            let r = Row { command: b.command, scope: b.scope };
            if !rivals.contains(&r) {
                rivals.push(r);
            }
        }
        Conflict { row, keys, rivals, resolved }
    }
}

/// A menu's commands. A command in two menus counts for the first.
struct Menu {
    title: &'static str,
    commands: Vec<&'static Command>,
}

/// Every command, by the menu it is in, and at the end those in none.
fn menus() -> Vec<Menu> {
    let mut left: Vec<&'static Command> = COMMANDS.iter().collect();
    let mut take = |ids: &[&str]| {
        let mut taken = Vec::new();
        for id in ids {
            if let Some(at) = left.iter().position(|c| c.id == *id) {
                taken.push(left.remove(at));
            }
        }
        taken
    };
    let mut menus: Vec<Menu> =
        crate::menus::commands().into_iter().map(|(title, ids)| Menu { title, commands: take(&ids) }).collect();
    menus.push(Menu { title: "shortcuts.no_menu", commands: left });
    menus.retain(|m| !m.commands.is_empty());
    menus
}

pub struct ShortcutEditor {
    menus: Vec<Menu>,
    /// The page these stand on, which finds each menu by its place.
    body: Body,
    /// The search of the whole page, under which only what it finds is shown.
    /// An empty one finds everything.
    page_search: Option<String>,
    query: Entity<InputState>,
    by_keys: Option<Keys>,
    recording: Option<Recording>,
    conflict: Option<Conflict>,
    focus: gpui_kit::FocusHandle,
    intercept: Option<Subscription>,
    _subs: Vec<Subscription>,
}

fn active(cx: &App) -> &Keymap {
    cx.global::<ActiveKeymap>().keymap()
}

fn locked(cx: &App) -> Option<&Problem> {
    active(cx).problems().iter().find(|p| matches!(p, Problem::Unreadable(_)))
}

impl ShortcutEditor {
    pub(crate) fn new(body: Body, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx));
        let focus = cx.focus_handle();
        let subs = vec![
            widgets::placeholder(&query, "shortcuts.search", window, cx),
            cx.subscribe(&query, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.on_blur(&focus, window, |this, _, cx| this.stop_recording(cx)),
        ];
        ShortcutEditor {
            menus: menus(),
            body,
            page_search: None,
            query,
            by_keys: None,
            recording: None,
            conflict: None,
            focus,
            intercept: None,
            _subs: subs,
        }
    }

    pub fn query(&self) -> &Entity<InputState> {
        &self.query
    }

    pub fn recording(&self) -> Option<Recording> {
        self.recording
    }

    pub fn conflict(&self) -> Option<&Conflict> {
        self.conflict.as_ref()
    }

    /// The commands listed, each once for every place it has shortcuts for.
    pub fn rows(&self, cx: &App) -> Vec<Row> {
        self.menus.iter().flat_map(|m| self.rows_of(m, cx)).collect()
    }

    /// The rows of `menu` that answer the search.
    fn rows_of(&self, menu: &Menu, cx: &App) -> Vec<Row> {
        let k = active(cx);
        let named = |q: &str, key: &str| Lang::ALL.iter().any(|l| fuzzy::contains(q, &l.t(key)));
        let own = self.query.read(cx).value().to_string();
        let (q, by_keys) = match &self.page_search {
            Some(q) if named(q, menu.title) => ("", None),
            Some(q) => (q.as_str(), None),
            None => (own.as_str(), self.by_keys.as_ref()),
        };
        menu.commands
            .iter()
            .filter(|c| named(q, c.label))
            .copied()
            .flat_map(|c| k.scopes_of(c).into_iter().map(move |scope| Row { command: c, scope }))
            .filter(|r| {
                by_keys.is_none_or(|keys| k.keys_of(r.command, r.scope).iter().any(|b| b.starts_with(keys)))
            })
            .collect()
    }

    /// Shows only what the search of the whole page finds, while there is one.
    pub(crate) fn search_within(&mut self, q: Option<&str>) {
        self.page_search = q.map(str::to_string);
    }

    /// Has the menu at `at` listed, for the page to go to: a search of this
    /// list that leaves it out ends.
    pub(crate) fn uncover(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.page_search = None;
        if self.menus.get(at).is_none_or(|m| !self.rows_of(m, cx).is_empty()) {
            return;
        }
        self.by_keys = None;
        self.query.update(cx, |q, cx| q.set_value("", window, cx));
        cx.notify();
    }

    /// A stroke for each menu, for the page's band.
    pub(crate) fn strokes(&self, cx: &App) -> Vec<StrokeGroup> {
        let k = active(cx);
        let stroke = |m: &Menu| Stroke {
            length: m.commands.iter().map(|c| k.scopes_of(c).len()).sum::<usize>() as f32 / 24.0,
            changed: m.commands.iter().any(|c| Scope::ALL.iter().any(|s| k.overrides().has(*s, c))),
            found: if self.page_search.is_some() { self.rows_of(m, cx).len() } else { 0 },
        };
        self.menus.iter().map(|m| StrokeGroup { name: cx.t(m.title), strokes: vec![stroke(m)] }).collect()
    }

    pub fn record(&mut self, what: Recording, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(what, Recording::Add(_)) && locked(cx).is_some() {
            return;
        }
        self.recording = Some(what);
        self.conflict = None;
        self.focus.focus(window, cx);
        let this = cx.entity().downgrade();
        let handle = window.window_handle();
        self.intercept = Some(cx.intercept_keystrokes(move |ev, window, cx| {
            if window.window_handle() != handle || ev.keystroke.is_modifier_key() {
                return;
            }
            let Some(this) = this.upgrade() else { return };
            cx.stop_propagation();
            let text = ev.keystroke.unparse(cx.platform_info().os);
            this.update(cx, |this, cx| this.pressed(&text, cx));
        }));
        cx.notify();
    }

    pub fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_some() {
            self.intercept = None;
            cx.notify();
        }
    }

    fn pressed(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(what) = self.recording else { return };
        if text == "escape" {
            self.stop_recording(cx);
            return;
        }
        let Ok(keys) = Keys::parse(text, active(cx).platform()) else { return };
        self.stop_recording(cx);
        match what {
            Recording::Search => self.by_keys = Some(keys),
            Recording::Add(row) => {
                let k = active(cx);
                if k.keys_of(row.command, row.scope).contains(&keys) {
                    return;
                }
                let rivals = k.rivals(row.command, row.scope, &keys);
                let o = k.adding(row.command, row.scope, &keys);
                if rivals.is_empty() {
                    self.apply(o, cx);
                } else {
                    self.conflict = Some(Conflict::new(row, vec![keys.clone()], &rivals, o));
                }
            }
        }
    }

    pub fn reassign(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.conflict.take() {
            self.apply(c.resolved, cx);
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.conflict.take().is_some() {
            cx.notify();
        }
    }

    pub fn clear_search_keys(&mut self, cx: &mut Context<Self>) {
        self.by_keys = None;
        cx.notify();
    }

    pub fn remove(&mut self, row: Row, keys: &Keys, cx: &mut Context<Self>) {
        let o = active(cx).removing(row.command, row.scope, keys);
        self.apply(o, cx);
    }

    pub fn reset(&mut self, row: Row, cx: &mut Context<Self>) {
        self.stop_recording(cx);
        let command = row.command;
        let mut o = active(cx).overrides().clone();
        o.reset(command);
        let after = Keymap::new(keymap::platform(cx), &o);
        let rivals = after.rivals_of(command);
        if rivals.is_empty() {
            self.apply(o, cx);
            return;
        }
        let mut keys: Vec<Keys> = Vec::new();
        for b in after.bindings_for(command.id) {
            if !after.rivals(command, b.scope, &b.keys).is_empty() && !keys.contains(&b.keys) {
                keys.push(b.keys.clone());
            }
        }
        self.conflict = Some(Conflict::new(row, keys, &rivals, after.without(&rivals)));
        cx.notify();
    }

    pub fn reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let confirmed =
            widgets::confirm(&lang.t("shortcuts.reset_all_confirm"), None, "shortcuts.reset_all", window, cx);
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this: &mut Self, cx| this.apply(Overrides::default(), cx));
            }
        })
        .detach();
    }

    fn apply(&mut self, overrides: Overrides, cx: &mut Context<Self>) {
        if locked(cx).is_some() {
            return;
        }
        self.conflict = None;
        self.stop_recording(cx);
        let files = cx.global::<AppFiles>();
        files.queue.write_now(&files.keymap, Folder::Create, overrides.text().into_bytes());
        keymap::install(Keymap::new(keymap::platform(cx), &overrides), cx);
        crate::menus::install(cx);
        cx.refresh_windows();
        cx.notify();
    }

    fn render_row(&self, i: usize, row: Row, locked: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (bound, changed) = {
            let k = active(cx);
            (k.keys_of(row.command, row.scope), Scope::ALL.iter().any(|s| k.overrides().has(*s, row.command)))
        };
        let platform = widgets::key_platform(cx);
        let mut keys = div().flex().flex_wrap().justify_end().gap_2();
        for (j, ks) in bound.into_iter().enumerate() {
            let mut chip = div()
                .id(SharedString::from(format!("sc-{i}-key-{j}")))
                .role(Role::Group)
                .aria_label(ks.label(platform))
                .flex()
                .items_center()
                .child(widgets::key_caps(&ks, platform, c));
            if !locked {
                chip = chip.child(
                    widgets::button(SharedString::from(format!("sc-{i}-del-{j}")))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| this.remove(row, &ks, cx)))
                        .icon_tip(IconName::Close, lang.t("shortcuts.remove")),
                );
            }
            keys = keys.child(chip);
        }
        let add = if self.recording == Some(Recording::Add(row)) {
            let press = widgets::readout("sc-press", lang.t("shortcuts.press"), false);
            press.ui_body().text_color(c.accent_text).into_any_element()
        } else {
            widgets::button(SharedString::from(format!("sc-{i}-add")))
                .ghost()
                .disabled(locked)
                .on_click(cx.listener(move |this, _, window, cx| this.record(Recording::Add(row), window, cx)))
                .icon_tip(IconName::Plus, lang.t("shortcuts.add"))
                .into_any_element()
        };
        div()
            .id(SharedString::from(format!("sc-row-{i}")))
            .debug_selector(move || format!("sc-row-{i}"))
            .role(Role::Group)
            .aria_label(lang.t(row.command.label))
            .aria_description(lang.t(row.scope.label()))
            .min_h(px(SettingsPage::ROW_H))
            .px(px(GUTTER))
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .child(div().flex_1().min_w_0().ui_body().child(lang.t(row.command.label)))
            .child(div().w(px(132.0)).flex_none().ui_small().text_color(c.muted).child(lang.t(row.scope.label())))
            .child(div().w(scale::CONTROL).flex_none().when(changed && !locked, |d| {
                d.child(
                    widgets::bar_icon(SharedString::from(format!("sc-{i}-reset")))
                        .text_color(c.muted)
                        .on_click(cx.listener(move |this, _, _, cx| this.reset(row, cx)))
                        .icon_tip(Lucide::Undo2, lang.t("shortcuts.reset")),
                )
            }))
            .child(div().w(px(200.0)).flex_none().child(keys))
            .child(add)
            .into_any_element()
    }

    /// A search of its own by name or by the keys, and the way back to every
    /// default.
    fn tools(&self, nothing_to_reset: bool, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let by_keys = match &self.by_keys {
            Some(keys) => div()
                .flex()
                .items_center()
                .child(widgets::key_caps(keys, widgets::key_platform(cx), c))
                .child(
                    widgets::button("sc-clear-keys")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.clear_search_keys(cx)))
                        .icon_tip(IconName::Close, lang.t("shortcuts.clear_keys")),
                )
                .into_any_element(),
            None if self.recording == Some(Recording::Search) => {
                widgets::readout("sc-press", lang.t("shortcuts.press"), false)
                    .ui_body()
                    .text_color(c.accent_text)
                    .into_any_element()
            }
            None => widgets::button("sc-by-keys")
                .outline()
                .named(lang.t("shortcuts.by_keys"))
                .on_click(cx.listener(|this, _, window, cx| this.record(Recording::Search, window, cx)))
                .into_any_element(),
        };
        let search = Icon::new(IconName::Search).text_color(c.muted);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().child(SettingsPage::field(&self.query).prefix(search)))
            .child(by_keys)
            .child(
                widgets::button("sc-reset-all")
                    .ghost()
                    .named(lang.t("shortcuts.reset_all"))
                    .disabled(nothing_to_reset)
                    .on_click(cx.listener(|this, _, window, cx| this.reset_all(window, cx))),
            )
    }

    fn render_conflict(&self, conflict: &Conflict, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let names: Vec<String> = conflict
            .rivals
            .iter()
            .map(|r| format!("{} ({})", lang.t(r.command.label), lang.t(r.scope.label())))
            .collect();
        let platform = widgets::key_platform(cx);
        let keys: Vec<String> = conflict.keys.iter().map(|k| k.label(platform)).collect();
        let msg = lang.t_args(
            "shortcuts.conflict",
            &[("keys", &keys.join(", ")), ("commands", &names.join(lang.t("shortcuts.list_sep").as_str()))],
        );
        div()
            .px(px(GUTTER))
            .py_2()
            .flex()
            .items_center()
            .gap_2()
            .child(widgets::readout("sc-conflict", msg, true).flex_1().ui_body().text_color(c.warning))
            .child(
                widgets::button("sc-reassign")
                    .named(lang.t("shortcuts.reassign"))
                    .on_click(cx.listener(|this, _, _, cx| this.reassign(cx))),
            )
            .child(
                widgets::button("sc-cancel")
                    .ghost()
                    .named(lang.t("common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
            .into_any_element()
    }
}

impl Render for ShortcutEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let k = active(cx);
        let locked_now = locked(cx).is_some();
        let unchanged = k.overrides().is_empty();
        let searching = self.page_search.is_some();
        let mut col = div().track_focus(&self.focus).flex().flex_col().gap(px(26.0));
        let problems: Vec<String> = k.problems().iter().map(|p| p.to_string()).collect();
        // Under a search too it says why no shortcut can be changed.
        if !problems.is_empty() && (!searching || locked_now) {
            let mut lines: Vec<AnyElement> = Vec::new();
            for (n, p) in problems.into_iter().enumerate() {
                let problem = widgets::readout(format!("sc-problem-{n}"), p, false);
                lines.push(SettingsPage::line().child(problem.ui_body().text_color(c.warning)).into_any_element());
            }
            if locked_now {
                let locked = widgets::readout("sc-locked", lang.t("shortcuts.locked"), false);
                lines.push(SettingsPage::line().child(locked.ui_body().text_color(c.muted)).into_any_element());
            }
            col = col.child(SettingsPage::group(&c, Some(lang.t("shortcuts.problems")), lines));
        }
        if !searching {
            col = col.child(self.tools(locked_now || unchanged, &c, cx));
        }
        let conflict = self.conflict.clone();
        let mut i = 0;
        let mut empty = true;
        for (at, menu) in self.menus.iter().enumerate() {
            let rows = self.rows_of(menu, cx);
            if rows.is_empty() {
                continue;
            }
            empty = false;
            let mut lines: Vec<AnyElement> = Vec::new();
            for row in rows {
                lines.push(self.render_row(i, row, locked_now, &c, cx));
                i += 1;
                if let Some(cf) = conflict.as_ref().filter(|cf| cf.row == row) {
                    lines.push(self.render_conflict(cf, &c, cx));
                }
            }
            let card = SettingsPage::card(&c, lines);
            let title = SettingsPage::group_title(cx.t(menu.title));
            let group = div().flex().flex_col().child(title);
            col = col.child(if searching {
                group.child(card)
            } else {
                self.body.stop(at, group.child(self.body.row(at, card, &c, cx)))
            });
        }
        if empty {
            let note = SettingsPage::note(&c, lang.t("shortcuts.nothing"));
            col = col.child(SettingsPage::card(&c, [note]));
        }
        col
    }
}
