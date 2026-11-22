//! The shortcut editor, Settings ▸ Keyboard (§16.3). Every command is
//! listed with its context and keys, found by its name in either language or
//! by pressing keys (SH-20). Keys are added by pressing them, and keys
//! another command has are shown before they are taken from it (SH-21). Keys
//! are removed one by one, and a command or the whole keymap is reset
//! (SH-22). Changes go to `keymap.toml` as overrides (SH-23) and are
//! installed at once, so the palette and everything else that shows keys
//! follow (SH-24).
//!
//! While keys are recorded, a keystroke interceptor takes the next key press
//! before any binding can act on it.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, PromptLevel, Render, SharedString,
    Styled, Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::fuzzy;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{Binding, COMMANDS, Command, Keymap, Keys, Overrides, Problem, Scope};
use ruqoku_core::save_queue::Folder;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::{self, ActiveKeymap};

use crate::settings_page::{AppFiles, SettingsPage};
use crate::theme::{Chrome, chrome};

/// A command in one scope: a row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub command: &'static Command,
    pub scope: Scope,
}

/// What the next key press is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recording {
    /// The keys to search by (SH-20).
    Search,
    /// Keys to add to a row (SH-21).
    Add(Row),
}

/// Keys pressed for a row, or put back by resetting its command, that other
/// commands have, waiting for Reassign or Cancel (SH-21).
#[derive(Clone, Debug)]
pub struct Conflict {
    pub row: Row,
    pub keys: Vec<Keys>,
    /// The rows that have them.
    pub with: Vec<Row>,
    /// What Reassign applies.
    resolved: Overrides,
}

impl Conflict {
    /// Shown under `row` when `rivals` compete with its `keys`; `resolved`
    /// takes them from the rivals.
    fn new(row: Row, keys: Vec<Keys>, rivals: &[&Binding], resolved: Overrides) -> Conflict {
        let mut with = Vec::new();
        for b in rivals {
            let r = Row { command: b.command, scope: b.scope };
            if !with.contains(&r) {
                with.push(r);
            }
        }
        Conflict { row, keys, with, resolved }
    }
}

pub struct ShortcutEditor {
    query: Entity<InputState>,
    by_keys: Option<Keys>,
    recording: Option<Recording>,
    conflict: Option<Conflict>,
    focus: gpui_kit::FocusHandle,
    /// Held while recording.
    intercept: Option<Subscription>,
    _subs: Vec<Subscription>,
}

fn active(cx: &App) -> &Keymap {
    cx.global::<ActiveKeymap>().keymap()
}

/// Why keys cannot be changed here: `keymap.toml` could not be read, and
/// writing it would lose what it holds.
fn locked(cx: &App) -> Option<&Problem> {
    active(cx).problems().iter().find(|p| matches!(p, Problem::Unreadable(_)))
}

impl ShortcutEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t("shortcuts.search");
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let focus = cx.focus_handle();
        let subs = vec![
            cx.subscribe(&query, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            // A click elsewhere, such as into the search field, ends recording,
            // so what is typed there is not taken as keys.
            cx.on_blur(&focus, window, |this, _, cx| this.stop(cx)),
        ];
        ShortcutEditor { query, by_keys: None, recording: None, conflict: None, focus, intercept: None, _subs: subs }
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

    /// The rows shown, in the command table's order: the commands whose name
    /// in either language holds the query, with keys beginning with those
    /// searched by (SH-20).
    pub fn rows(&self, cx: &App) -> Vec<Row> {
        let k = active(cx);
        let q = self.query.read(cx).value().to_string();
        COMMANDS
            .iter()
            .filter(|c| Lang::ALL.iter().any(|l| fuzzy::contains(&q, &l.t(c.label))))
            .flat_map(|c| k.scopes_of(c).into_iter().map(move |scope| Row { command: c, scope }))
            .filter(|r| {
                self.by_keys
                    .as_ref()
                    .is_none_or(|keys| k.keys_of(r.command, r.scope).iter().any(|b| b.starts_with(keys)))
            })
            .collect()
    }

    /// Takes the next key press for `what`.
    pub fn record(&mut self, what: Recording, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(what, Recording::Add(_)) && locked(cx).is_some() {
            return;
        }
        self.recording = Some(what);
        self.conflict = None;
        // Away from the search field, so the key types nothing there.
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

    /// Stops taking key presses.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_some() {
            self.intercept = None;
            cx.notify();
        }
    }

    /// A key press while recording, in the framework's syntax. Esc cancels;
    /// a key the keymap has no name for is passed over.
    fn pressed(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(what) = self.recording else { return };
        if text == "escape" {
            self.stop(cx);
            return;
        }
        let Ok(keys) = Keys::parse(text, active(cx).platform()) else { return };
        self.stop(cx);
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

    /// Gives the conflict's keys to its row, taking them from the others.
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

    /// Puts the command of `row` back to its default keys in every scope.
    /// Defaults that another command has been given since are shown under
    /// `row` first (SH-21).
    pub fn reset(&mut self, row: Row, cx: &mut Context<Self>) {
        self.stop(cx);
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

    /// Puts every key back to its default, once the writer confirms.
    pub fn reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let answers = [lang.t("shortcuts.reset_all"), lang.t("common.cancel")];
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        let rx = window.prompt(PromptLevel::Warning, &lang.t("shortcuts.reset_all_confirm"), None, &answers, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(0) = rx.await {
                let _ = this.update(cx, |this: &mut Self, cx| this.apply(Overrides::default(), cx));
            }
        })
        .detach();
    }

    /// Writes `overrides` to `keymap.toml` and installs them.
    fn apply(&mut self, overrides: Overrides, cx: &mut Context<Self>) {
        if locked(cx).is_some() {
            return;
        }
        self.conflict = None;
        self.stop(cx);
        let files = cx.global::<AppFiles>();
        files.queue.write_now(&files.keymap, Folder::Create, overrides.text().into_bytes());
        keymap::install(Keymap::new(keymap::platform(cx), &overrides), cx);
        cx.notify();
    }

    // ------------------------------------------------------------ rendering

    fn render_row(&self, i: usize, row: Row, locked: bool, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (bound, changed) = {
            let k = active(cx);
            (k.keys_of(row.command, row.scope), Scope::ALL.iter().any(|s| k.overrides().has(*s, row.command)))
        };
        let mut keys = div().flex().flex_wrap().justify_end().gap_1();
        for (j, ks) in bound.into_iter().enumerate() {
            let label = ks.to_string();
            let mut chip = div()
                .flex()
                .items_center()
                .pl_1()
                .rounded(px(4.0))
                .border_1()
                .border_color(c.border)
                .text_xs()
                .child(label);
            if !locked {
                chip = chip.child(
                    Button::new(SharedString::from(format!("sc-{i}-del-{j}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(lang.t("shortcuts.remove"))
                        .on_click(cx.listener(move |this, _, _, cx| this.remove(row, &ks, cx))),
                );
            } else {
                chip = chip.pr_1();
            }
            keys = keys.child(chip);
        }
        let add = if self.recording == Some(Recording::Add(row)) {
            div().text_xs().text_color(c.accent).child(lang.t("shortcuts.press")).into_any_element()
        } else {
            Button::new(SharedString::from(format!("sc-{i}-add")))
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .tooltip(lang.t("shortcuts.add"))
                .disabled(locked)
                .on_click(cx.listener(move |this, _, window, cx| this.record(Recording::Add(row), window, cx)))
                .into_any_element()
        };
        div()
            .py_1()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .child(div().flex_1().min_w_0().text_sm().child(lang.t(row.command.label)))
            .child(div().w(px(120.0)).flex_none().text_xs().text_color(c.muted).child(lang.t(row.scope.label())))
            .child(div().w(px(200.0)).flex_none().child(keys))
            .child(add)
            .child(div().w(px(24.0)).flex_none().when(changed && !locked, |d| {
                d.child(
                    Button::new(SharedString::from(format!("sc-{i}-reset")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Undo)
                        .tooltip(lang.t("shortcuts.reset"))
                        .on_click(cx.listener(move |this, _, _, cx| this.reset(row, cx))),
                )
            }))
            .into_any_element()
    }

    fn render_conflict(&self, conflict: &Conflict, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let names: Vec<String> = conflict
            .with
            .iter()
            .map(|r| format!("{} ({})", lang.t(r.command.label), lang.t(r.scope.label())))
            .collect();
        let keys: Vec<String> = conflict.keys.iter().map(Keys::to_string).collect();
        let msg = lang.t_args(
            "shortcuts.conflict",
            &[("keys", &keys.join(", ")), ("commands", &names.join(lang.t("shortcuts.list_sep").as_str()))],
        );
        div()
            .py_1()
            .pl_4()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().text_xs().text_color(c.warning).child(msg))
            .child(
                Button::new("sc-reassign")
                    .xsmall()
                    .label(lang.t("shortcuts.reassign"))
                    .on_click(cx.listener(|this, _, _, cx| this.reassign(cx))),
            )
            .child(
                Button::new("sc-cancel")
                    .ghost()
                    .xsmall()
                    .label(lang.t("common.cancel"))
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
        let mut col = div().track_focus(&self.focus).flex().flex_col();
        // AR-18: what keymap.toml held that was not applied.
        let problems: Vec<String> = k.problems().iter().map(|p| p.to_string()).collect();
        if !problems.is_empty() {
            col = col.child(SettingsPage::heading(&c, lang.t("shortcuts.problems")));
            for p in problems {
                col = col.child(div().text_xs().text_color(c.warning).child(p));
            }
            if locked_now {
                col = col.child(div().pt_1().text_xs().text_color(c.muted).child(lang.t("shortcuts.locked")));
            }
        }
        let by_keys = match &self.by_keys {
            Some(keys) => div()
                .flex()
                .items_center()
                .pl_1()
                .rounded(px(4.0))
                .border_1()
                .border_color(c.border)
                .text_xs()
                .child(keys.to_string())
                .child(
                    Button::new("sc-clear-keys")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(lang.t("shortcuts.clear_keys"))
                        .on_click(cx.listener(|this, _, _, cx| this.clear_search_keys(cx))),
                )
                .into_any_element(),
            None if self.recording == Some(Recording::Search) => {
                div().text_xs().text_color(c.accent).child(lang.t("shortcuts.press")).into_any_element()
            }
            None => Button::new("sc-by-keys")
                .ghost()
                .xsmall()
                .label(lang.t("shortcuts.by_keys"))
                .on_click(cx.listener(|this, _, window, cx| this.record(Recording::Search, window, cx)))
                .into_any_element(),
        };
        col = col.child(
            div()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(Input::new(&self.query).xsmall()))
                .child(by_keys)
                .child(
                    Button::new("sc-reset-all")
                        .ghost()
                        .xsmall()
                        .label(lang.t("shortcuts.reset_all"))
                        .disabled(locked_now || unchanged)
                        .on_click(cx.listener(|this, _, window, cx| this.reset_all(window, cx))),
                ),
        );
        let rows = self.rows(cx);
        if rows.is_empty() {
            col = col.child(div().py_2().text_sm().text_color(c.muted).child(lang.t("shortcuts.nothing")));
        }
        let conflict = self.conflict.clone();
        for (i, row) in rows.into_iter().enumerate() {
            col = col.child(self.render_row(i, row, locked_now, &c, cx));
            if let Some(cf) = conflict.as_ref().filter(|cf| cf.row == row) {
                col = col.child(self.render_conflict(cf, &c, cx));
            }
        }
        col
    }
}
