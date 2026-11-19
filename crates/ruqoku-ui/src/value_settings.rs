//! Labels, statuses and keywords in Project settings (§7.1 to §7.3, §15):
//! the titles of the label and status fields (MD-2); labels and statuses
//! added, renamed, recoloured, reordered and deleted (MD-1, MD-3); keywords
//! with how many items have each, recoloured, renamed, merged and deleted
//! (MD-4, MD-5).
//!
//! Names are taken when their field loses the focus or Enter is pressed. A
//! deletion that takes a value off items, and every merge, asks first.
//! Neither is undone from the tree: the core drops the tree's undo history.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, Hsla, IntoElement, ParentElement, PromptLevel, Render, SharedString,
    Styled, Subscription, WeakEntity, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{StoreError, VALUE_COLORS, ValueKind};
use ruqoku_editor::Translate;

use crate::project::ProjectModel;
use crate::settings_page::SettingsPage;
use crate::theme::{Chrome, chrome, parse_hex, to_hex};

const KINDS: [ValueKind; 3] = [ValueKind::Label, ValueKind::Status, ValueKind::Keyword];

/// The fields one value is edited with.
struct Row {
    name: Entity<InputState>,
    /// Labels and keywords only.
    color: Option<Entity<ColorPickerState>>,
    _subs: Vec<Subscription>,
}

pub struct ValueSettings {
    project: WeakEntity<ProjectModel>,
    label_title: Entity<InputState>,
    status_title: Entity<InputState>,
    rows: HashMap<(ValueKind, String), Row>,
    /// Why a change was refused, shown under the value it was about.
    error: Option<(ValueKind, String, String)>,
    _subs: Vec<Subscription>,
}

impl ValueSettings {
    pub fn new(project: &Entity<ProjectModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = project.read(cx).project().manifest();
        let (label, status) = (m.label_title.clone(), m.status_title.clone());
        let label_title = cx.new(|cx| InputState::new(window, cx).default_value(label));
        let status_title = cx.new(|cx| InputState::new(window, cx).default_value(status));
        let mut subs = vec![
            // Values added or removed elsewhere get or lose their fields.
            cx.observe_in(project, window, |this: &mut Self, _, window, cx| {
                this.sync_rows(window, cx);
                cx.notify();
            }),
        ];
        for (input, kind) in [(&label_title, ValueKind::Label), (&status_title, ValueKind::Status)] {
            subs.push(cx.subscribe_in(input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.commit_title(kind, window, cx);
                }
            }));
        }
        let mut this = ValueSettings {
            project: project.downgrade(),
            label_title,
            status_title,
            rows: HashMap::new(),
            error: None,
            _subs: subs,
        };
        this.sync_rows(window, cx);
        this
    }

    /// The field a value's name is typed in.
    pub fn name_field(&self, kind: ValueKind, id: &str) -> Option<Entity<InputState>> {
        self.rows.get(&(kind, id.to_string())).map(|r| r.name.clone())
    }

    /// The field the label or status field's own title is typed in (MD-2).
    pub fn title_field(&self, kind: ValueKind) -> Entity<InputState> {
        match kind {
            ValueKind::Status => self.status_title.clone(),
            _ => self.label_title.clone(),
        }
    }

    /// The explanation shown for the last change refused.
    pub fn error(&self) -> Option<&str> {
        self.error.as_ref().map(|(_, _, msg)| msg.as_str())
    }

    /// Takes what the fields hold that was not taken yet, when the settings
    /// close. A keyword renamed to another's name is not merged this way.
    pub fn commit_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_title(ValueKind::Label, window, cx);
        self.commit_title(ValueKind::Status, window, cx);
        let keys: Vec<(ValueKind, String)> = self.rows.keys().cloned().collect();
        for (kind, id) in keys {
            self.commit_name(kind, &id, false, window, cx);
        }
    }

    /// Gives each value of the project its fields, and drops those of
    /// values that are gone.
    fn sync_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let m = project.read(cx).project().manifest();
        let mut live = HashSet::new();
        let mut missing = Vec::new();
        for kind in KINDS {
            for (id, name, color) in m.values(kind) {
                let key = (kind, id.to_string());
                if !self.rows.contains_key(&key) {
                    missing.push((key.clone(), name.to_string(), color.map(str::to_string)));
                }
                live.insert(key);
            }
        }
        self.rows.retain(|k, _| live.contains(k));
        if self.error.as_ref().is_some_and(|(k, id, _)| !live.contains(&(*k, id.clone()))) {
            self.error = None;
        }
        for (key, name, color) in missing {
            let row = self.make_row(key.0, &key.1, name, color, window, cx);
            self.rows.insert(key, row);
        }
    }

    fn make_row(
        &mut self,
        kind: ValueKind,
        id: &str,
        name: String,
        color: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Row {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let owned = id.to_string();
        let mut subs = vec![cx.subscribe_in(&input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.commit_name(kind, &owned, true, window, cx);
            }
        })];
        let color = color.map(|c| {
            let state = cx.new(|cx| {
                let s = ColorPickerState::new(window, cx);
                match parse_hex(&c) {
                    Some(h) => s.default_value(h),
                    None => s,
                }
            });
            let owned = id.to_string();
            subs.push(cx.subscribe(&state, move |this: &mut Self, _, ev: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(c)) = ev else { return };
                this.recolor(kind, &owned, *c, cx);
            }));
            state
        });
        Row { name: input, color, _subs: subs }
    }

    /// MD-2: the field's title as typed. An empty one is the default again.
    fn commit_title(&mut self, kind: ValueKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let input = self.title_field(kind);
        let typed = input.read(cx).value().to_string();
        let m = project.read(cx).project().manifest();
        let now = if kind == ValueKind::Status { m.status_title.clone() } else { m.label_title.clone() };
        if now == typed {
            return;
        }
        let mut title = typed.trim().to_string();
        if title.is_empty() {
            title = cx.t(if kind == ValueKind::Status { "field.status" } else { "field.label" });
        }
        if title != typed {
            input.update(cx, |s, cx| s.set_value(title.clone(), window, cx));
        }
        if now != title {
            project.update(cx, |p, cx| {
                p.update_manifest(cx, |m| match kind {
                    ValueKind::Status => m.status_title = title,
                    _ => m.label_title = title,
                })
            });
        }
    }

    /// Renames a value to what its field holds. Refused, the field shows the
    /// name kept and says why, except that a keyword given another's name
    /// may be merged into it when `offer_merge`.
    pub fn commit_name(
        &mut self,
        kind: ValueKind,
        id: &str,
        offer_merge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(project), Some(row)) = (self.project.upgrade(), self.rows.get(&(kind, id.to_string()))) else {
            return;
        };
        let input = row.name.clone();
        let raw = input.read(cx).value().to_string();
        let typed = raw.trim().to_string();
        let m = project.read(cx).project().manifest();
        let Some(now) = m.values(kind).into_iter().find(|v| v.0 == id).map(|v| v.1.to_string()) else { return };
        let other = m.value_named(kind, &typed).filter(|o| *o != id).map(str::to_string);
        if raw == now || typed == now {
            return;
        }
        match project.update(cx, |p, cx| p.values(cx, |p| p.rename_value(kind, id, &typed))) {
            Ok(()) => self.clear_error(kind, id),
            Err(e) => {
                input.update(cx, |s, cx| s.set_value(now, window, cx));
                match (e, other) {
                    (StoreError::NameTaken, Some(into)) if kind == ValueKind::Keyword && offer_merge => {
                        self.merge(id.to_string(), into, window, cx)
                    }
                    // An empty name keeps the one it had, as the project title does.
                    (StoreError::EmptyName, _) => {}
                    (e, _) => self.error = Some((kind, id.to_string(), cx.t(e.key()))),
                }
            }
        }
        cx.notify();
    }

    fn recolor(&mut self, kind: ValueKind, id: &str, color: Hsla, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let hex = to_hex(color);
        match project.update(cx, |p, cx| p.values(cx, |p| p.recolor_value(kind, id, &hex))) {
            Ok(()) => self.clear_error(kind, id),
            Err(e) => self.error = Some((kind, id.to_string(), cx.t(e.key()))),
        }
        cx.notify();
    }

    /// Adds a label or status with a name and colour no other has, and puts
    /// the focus in its name with the name selected, to type over.
    pub fn add(&mut self, kind: ValueKind, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let project = self.project.upgrade()?;
        let base = cx.t(if kind == ValueKind::Status { "settings.new_status" } else { "settings.new_label" });
        let id = project.update(cx, |p, cx| {
            let m = p.project().manifest();
            let (name, color) = (m.fresh_name(kind, &base), m.fresh_color(kind));
            let color = if kind == ValueKind::Status { "" } else { color };
            p.values(cx, |p| p.add_value(kind, &name, color))
        });
        self.sync_rows(window, cx);
        if let Some(input) = self.name_field(kind, &id) {
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        }
        cx.notify();
        Some(id)
    }

    /// Moves a label or status `by` places up (negative) or down.
    pub fn shift(&mut self, kind: ValueKind, id: &str, by: isize, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let at = project.read(cx).project().manifest().values(kind).iter().position(|v| v.0 == id);
        let Some(to) = at.and_then(|at| at.checked_add_signed(by)) else { return };
        let _ = project.update(cx, |p, cx| p.values(cx, |p| p.move_value(kind, id, to)));
        cx.notify();
    }

    /// Deletes a value, after the writer confirms when items have it (MD-1).
    pub fn delete(&mut self, kind: ValueKind, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let p = project.read(cx).project();
        let users = p.value_usage(kind).get(&id).copied().unwrap_or(0);
        let Some(name) = p.manifest().values(kind).into_iter().find(|v| v.0 == id).map(|v| v.1.to_string()) else {
            return;
        };
        if users == 0 {
            self.remove(kind, &id, cx);
            return;
        }
        let lang = cx.lang();
        let msg = lang.t_args("settings.delete_value", &[("name", &name)]);
        let detail = lang.t_args("settings.delete_detail", &[("n", &i18n::format_int(users))]);
        let answers = [lang.t("inspector.delete"), lang.t("common.cancel")];
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        let rx = window.prompt(PromptLevel::Warning, &msg, Some(&detail), &answers, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(0) = rx.await {
                let _ = this.update(cx, |this: &mut Self, cx| this.remove(kind, &id, cx));
            }
        })
        .detach();
    }

    fn remove(&mut self, kind: ValueKind, id: &str, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        match project.update(cx, |p, cx| p.values(cx, |p| p.remove_value(kind, id))) {
            Ok(()) => self.clear_error(kind, id),
            Err(e) => self.error = Some((kind, id.to_string(), cx.t(e.key()))),
        }
        cx.notify();
    }

    /// Merges keyword `from` into keyword `into` after the writer confirms
    /// (MD-5).
    pub fn merge(&mut self, from: String, into: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let p = project.read(cx).project();
        let name = |id: &str| p.manifest().keyword(id).map(|k| k.name.clone());
        let (Some(from_name), Some(into_name)) = (name(&from), name(&into)) else { return };
        let users = p.value_usage(ValueKind::Keyword).get(&from).copied().unwrap_or(0);
        let lang = cx.lang();
        let names = [("from", from_name.as_str()), ("into", into_name.as_str())];
        let msg = lang.t_args("settings.merge_confirm", &names);
        let n = i18n::format_int(users);
        let detail = lang.t_args("settings.merge_detail", &[names[0], names[1], ("n", n.as_str())]);
        let answers = [lang.t("settings.merge"), lang.t("common.cancel")];
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        let rx = window.prompt(PromptLevel::Warning, &msg, Some(&detail), &answers, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(0) = rx.await {
                let _ = this.update(cx, |this: &mut Self, cx| {
                    let Some(project) = this.project.upgrade() else { return };
                    if let Err(e) = project.update(cx, |p, cx| p.values(cx, |p| p.merge_keywords(&from, &into))) {
                        this.error = Some((ValueKind::Keyword, from.clone(), cx.t(e.key())));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn clear_error(&mut self, kind: ValueKind, id: &str) {
        if self.error.as_ref().is_some_and(|(k, i, _)| *k == kind && i == id) {
            self.error = None;
        }
    }

    // ------------------------------------------------------------ rendering

    /// The value at `index` of `values` (ID, name): its colour, its name
    /// and what can be done with it.
    fn render_value(
        &self,
        kind: ValueKind,
        index: usize,
        values: &[(String, String)],
        usage: &HashMap<String, usize>,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        let id = values[index].0.as_str();
        let Some(row) = self.rows.get(&(kind, id.to_string())) else { return div().into_any_element() };
        let key = |what: &str| SharedString::from(format!("{what}-{kind:?}-{id}"));
        let featured: Vec<Hsla> = VALUE_COLORS.iter().filter_map(|c| parse_hex(c)).collect();
        let mut line = div().py_1().flex().items_center().gap_2();
        if let Some(state) = &row.color {
            line = line.child(
                ColorPicker::new(state)
                    .xsmall()
                    .featured_colors(featured)
                    .accessibility_label(lang.t("settings.colour")),
            );
        }
        line = line.child(div().flex_1().min_w_0().child(Input::new(&row.name).xsmall()));
        if kind == ValueKind::Keyword {
            let n = i18n::format_int(usage.get(id).copied().unwrap_or(0));
            let others: Vec<(String, String)> = values.iter().filter(|(o, _)| o != id).cloned().collect();
            line = line.child(
                div().flex_none().text_xs().text_color(c.muted).child(lang.t_args("tree.n_items", &[("n", &n)])),
            );
            let (weak, from) = (cx.entity().downgrade(), id.to_string());
            line = line.child(
                Button::new(key("merge"))
                    .ghost()
                    .xsmall()
                    .label(lang.t("settings.merge_into"))
                    .disabled(others.is_empty())
                    .dropdown_menu(move |mut menu, _, _| {
                        for (into, name) in &others {
                            let (weak, from, into) = (weak.clone(), from.clone(), into.clone());
                            menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| this.merge(from.clone(), into.clone(), window, cx));
                            }));
                        }
                        menu
                    }),
            );
        } else {
            let (up, down) = (id.to_string(), id.to_string());
            line = line
                .child(
                    Button::new(key("up"))
                        .ghost()
                        .xsmall()
                        .icon(IconName::ArrowUp)
                        .tooltip(lang.t("settings.move_up"))
                        .disabled(index == 0)
                        .on_click(cx.listener(move |this, _, _, cx| this.shift(kind, &up, -1, cx))),
                )
                .child(
                    Button::new(key("down"))
                        .ghost()
                        .xsmall()
                        .icon(IconName::ArrowDown)
                        .tooltip(lang.t("settings.move_down"))
                        .disabled(index + 1 == values.len())
                        .on_click(cx.listener(move |this, _, _, cx| this.shift(kind, &down, 1, cx))),
                );
        }
        let gone = id.to_string();
        line = line.child(
            Button::new(key("delete"))
                .ghost()
                .xsmall()
                .icon(IconName::Delete)
                .tooltip(lang.t("inspector.delete"))
                .on_click(cx.listener(move |this, _, window, cx| this.delete(kind, gone.clone(), window, cx))),
        );
        let error = self.error.as_ref().filter(|(k, i, _)| *k == kind && i == id).map(|(_, _, msg)| msg.clone());
        div()
            .border_b_1()
            .border_color(c.border)
            .child(line)
            .when_some(error, |d, msg| d.child(div().pb_1().text_xs().text_color(c.danger).child(msg)))
            .into_any_element()
    }

    fn render_kind(&self, kind: ValueKind, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let Some(project) = self.project.upgrade() else { return Vec::new() };
        let p = project.read(cx).project();
        let m = p.manifest();
        let usage = if kind == ValueKind::Keyword { p.value_usage(kind) } else { HashMap::new() };
        let values: Vec<(String, String)> =
            m.values(kind).into_iter().map(|(id, name, _)| (id.to_string(), name.to_string())).collect();
        let title = match kind {
            ValueKind::Label => m.label_title.clone(),
            ValueKind::Status => m.status_title.clone(),
            ValueKind::Keyword => lang.t("inspector.keywords"),
        };
        let mut out = vec![SettingsPage::heading(c, title)];
        if kind != ValueKind::Keyword {
            let field = Input::new(&self.title_field(kind)).xsmall();
            out.push(SettingsPage::row(c, lang.t("settings.field_title"), div().w(px(200.0)).child(field)));
        }
        for i in 0..values.len() {
            out.push(self.render_value(kind, i, &values, &usage, c, cx));
        }
        if kind == ValueKind::Keyword {
            if values.is_empty() {
                out.push(
                    div().py_2().text_sm().text_color(c.muted).child(lang.t("settings.no_keywords")).into_any_element(),
                );
            }
        } else {
            let label = lang.t(if kind == ValueKind::Status { "settings.add_status" } else { "settings.add_label" });
            out.push(
                div()
                    .py_1()
                    .child(
                        Button::new(SharedString::from(format!("add-{kind:?}")))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add(kind, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        out
    }
}

impl Render for ValueSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let mut col = div().flex().flex_col();
        for kind in KINDS {
            col = col.children(self.render_kind(kind, &c, cx));
        }
        col
    }
}
