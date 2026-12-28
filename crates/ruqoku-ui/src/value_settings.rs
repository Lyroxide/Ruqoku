use std::collections::HashMap;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Disableable, IconName, Sizable, Size};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Hsla, IntoElement, ParentElement, Render, Role, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{StoreError, ValueKind, value_colors};
use ruqoku_editor::Translate;

use crate::popup::{DropdownMenu, PopupMenuItem};
use crate::project::ProjectModel;
use crate::scale::{self, TypeScale};
use crate::settings_page::{NameField, SettingsPage, move_buttons, sync_color};
use crate::theme::{Chrome, chrome, parse_hex, to_hex};
use crate::widgets::Named;
use crate::widgets::{self, Confirm, IconButton};

const KINDS: [ValueKind; 3] = [ValueKind::Label, ValueKind::Status, ValueKind::Keyword];

struct Row {
    name: NameField,
    color: Option<Entity<ColorPickerState>>,
    _subs: Vec<Subscription>,
}

pub struct ValueSettings {
    project: Entity<ProjectModel>,
    label_title: NameField,
    status_title: NameField,
    rows: HashMap<(ValueKind, String), Row>,
    error: Option<(ValueKind, String, &'static str)>,
    _subs: Vec<Subscription>,
}

impl ValueSettings {
    pub fn new(project: &Entity<ProjectModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = project.read(cx).project().manifest();
        let (label, status) = (m.label_title.clone(), m.status_title.clone());
        let label_title = cx.new(|cx| InputState::new(window, cx).default_value(label));
        let status_title = cx.new(|cx| InputState::new(window, cx).default_value(status));
        let mut subs = vec![cx.observe_in(project, window, |this: &mut Self, _, window, cx| {
            this.sync_rows(window, cx);
            cx.notify();
        })];
        for (input, kind) in [(&label_title, ValueKind::Label), (&status_title, ValueKind::Status)] {
            subs.push(cx.subscribe_in(input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.commit_title(kind, window, cx);
                }
            }));
        }
        let mut this = ValueSettings {
            project: project.clone(),
            label_title: NameField::new(label_title, cx),
            status_title: NameField::new(status_title, cx),
            rows: HashMap::new(),
            error: None,
            _subs: subs,
        };
        this.sync_rows(window, cx);
        this
    }

    pub fn name_field(&self, kind: ValueKind, id: &str) -> Option<Entity<InputState>> {
        self.rows.get(&(kind, id.to_string())).map(|r| r.name.input.clone())
    }

    pub fn title_field(&self, kind: ValueKind) -> Entity<InputState> {
        match kind {
            ValueKind::Status => self.status_title.input.clone(),
            _ => self.label_title.input.clone(),
        }
    }

    pub fn error(&self, cx: &App) -> Option<String> {
        self.error.as_ref().map(|(_, _, key)| cx.t(key))
    }

    pub fn commit_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_title(ValueKind::Label, window, cx);
        self.commit_title(ValueKind::Status, window, cx);
        let keys: Vec<(ValueKind, String)> = self.rows.keys().cloned().collect();
        for (kind, id) in keys {
            self.commit_name(kind, &id, false, window, cx);
        }
    }

    fn sync_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let m = self.project.read(cx).project().manifest();
        let titles = (m.label_title.clone(), m.status_title.clone());
        let rows: Vec<_> = KINDS
            .into_iter()
            .flat_map(|kind| {
                m.values(kind)
                    .into_iter()
                    .map(move |(id, name, color)| ((kind, id.to_owned()), name.to_owned(), color.map(str::to_owned)))
            })
            .collect();
        self.label_title.follow(&titles.0, window, cx);
        self.status_title.follow(&titles.1, window, cx);
        let mut old = std::mem::take(&mut self.rows);
        for (key, name, color) in rows {
            let row = if let Some(mut row) = old.remove(&key) {
                row.name.follow(&name, window, cx);
                if let Some(picker) = &row.color {
                    sync_color(picker, color.as_deref(), window, cx);
                }
                row
            } else {
                self.make_row(key.0, &key.1, name, color, window, cx)
            };
            self.rows.insert(key, row);
        }
        if self.error.as_ref().is_some_and(|(k, id, _)| !self.rows.contains_key(&(*k, id.clone()))) {
            self.error = None;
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
        Row { name: NameField::new(input, cx), color, _subs: subs }
    }

    fn commit_title(&mut self, kind: ValueKind, window: &mut Window, cx: &mut Context<Self>) {
        let m = self.project.read(cx).project().manifest();
        let (field, now, default) = if kind == ValueKind::Status {
            (&mut self.status_title, m.status_title.clone(), "field.status")
        } else {
            (&mut self.label_title, m.label_title.clone(), "field.label")
        };
        let _ = field.commit(&now, window, cx, |typed, cx| {
            let title = if typed.is_empty() { cx.t(default) } else { typed.to_owned() };
            self.project.update(cx, |p, cx| {
                p.update_manifest(cx, |m| match kind {
                    ValueKind::Status => m.status_title = title,
                    _ => m.label_title = title,
                })
            });
            Ok(())
        });
    }

    pub fn commit_name(
        &mut self,
        kind: ValueKind,
        id: &str,
        offer_merge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.rows.get_mut(&(kind, id.to_owned())) else { return };
        let m = self.project.read(cx).project().manifest();
        let Some(now) = m.values(kind).into_iter().find(|v| v.0 == id).map(|v| v.1.to_owned()) else { return };
        let mut other = None;
        let result = row.name.commit(&now, window, cx, |typed, cx| {
            self.project.update(cx, |p, cx| {
                if kind == ValueKind::Keyword && offer_merge {
                    other = p.project().manifest().value_named(kind, typed).filter(|o| *o != id).map(str::to_owned);
                }
                p.values(cx, |p| p.rename_value(kind, id, typed))
            })
        });
        match (result, other) {
            (Ok(()) | Err(StoreError::EmptyName), _) => self.clear_error(kind, id),
            (Err(StoreError::NameTaken), Some(into)) => self.merge(id.to_owned(), into, window, cx),
            (Err(e), _) => self.error = Some((kind, id.to_owned(), e.key())),
        }
        cx.notify();
    }

    fn recolor(&mut self, kind: ValueKind, id: &str, color: Hsla, cx: &mut Context<Self>) {
        let hex = to_hex(color);
        match self.project.update(cx, |p, cx| p.values(cx, |p| p.recolor_value(kind, id, &hex))) {
            Ok(()) => self.clear_error(kind, id),
            Err(e) => self.error = Some((kind, id.to_string(), e.key())),
        }
    }

    pub fn add(&mut self, kind: ValueKind, window: &mut Window, cx: &mut Context<Self>) -> String {
        let base = cx.t(if kind == ValueKind::Status { "settings.new_status" } else { "settings.new_label" });
        let id = self.project.update(cx, |p, cx| {
            let m = p.project().manifest();
            let (name, color) = (m.fresh_name(kind, &base), m.fresh_color(kind));
            p.values(cx, |p| p.add_value(kind, &name, color))
        });
        self.sync_rows(window, cx);
        if let Some(input) = self.name_field(kind, &id) {
            widgets::focus_all(&input, window, cx);
        }
        id
    }

    pub fn shift(&mut self, kind: ValueKind, id: &str, by: isize, cx: &mut Context<Self>) {
        let at = self.project.read(cx).project().manifest().values(kind).iter().position(|v| v.0 == id);
        let Some(to) = at.and_then(|at| at.checked_add_signed(by)) else { return };
        let _ = self.project.update(cx, |p, cx| p.values(cx, |p| p.move_value(kind, id, to)));
    }

    pub fn delete(&mut self, kind: ValueKind, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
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
        let confirmed = widgets::confirm(Confirm::Destroy, &msg, Some(&detail), "inspector.delete", window, cx);
        widgets::once_confirmed(confirmed, cx, move |this, cx| this.remove(kind, &id, cx));
    }

    fn remove(&mut self, kind: ValueKind, id: &str, cx: &mut Context<Self>) {
        match self.project.update(cx, |p, cx| p.values(cx, |p| p.remove_value(kind, id))) {
            Ok(()) => self.clear_error(kind, id),
            Err(e) => self.error = Some((kind, id.to_string(), e.key())),
        }
    }

    pub fn merge(&mut self, from: String, into: String, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let name = |id: &str| p.manifest().keyword(id).map(|k| k.name.clone());
        let (Some(from_name), Some(into_name)) = (name(&from), name(&into)) else { return };
        let users = p.value_usage(ValueKind::Keyword).get(&from).copied().unwrap_or(0);
        let lang = cx.lang();
        let names = [("from", from_name.as_str()), ("into", into_name.as_str())];
        let msg = lang.t_args("settings.merge_confirm", &names);
        let n = i18n::format_int(users);
        let detail = lang.t_args("settings.merge_detail", &[names[0], names[1], ("n", n.as_str())]);
        let confirmed = widgets::confirm(Confirm::Proceed, &msg, Some(&detail), "settings.merge", window, cx);
        widgets::once_confirmed(confirmed, cx, move |this, cx| {
            if let Err(e) = this.project.update(cx, |p, cx| p.values(cx, |p| p.merge_keywords(&from, &into))) {
                this.error = Some((ValueKind::Keyword, from.clone(), e.key()));
            }
        });
    }

    fn clear_error(&mut self, kind: ValueKind, id: &str) {
        if self.error.as_ref().is_some_and(|(k, i, _)| *k == kind && i == id) {
            self.error = None;
        }
    }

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
        let featured: Vec<Hsla> = value_colors(kind).iter().filter_map(|c| parse_hex(c)).collect();
        let mut line = SettingsPage::line();
        if let Some(state) = &row.color {
            line = line.child(
                // As tall as the field beside it, so the swatch and the
                // name share a top and a bottom.
                ColorPicker::new(state)
                    .with_size(Size::Size(scale::CONTROL))
                    .featured_colors(featured)
                    .accessibility_label(lang.t("settings.colour")),
            );
        }
        let name = widgets::input(&row.name.input).aria_label(lang.t("settings.value_name"));
        line = line.child(div().flex_1().min_w_0().child(name));
        if kind == ValueKind::Keyword {
            let n = i18n::format_int(usage.get(id).copied().unwrap_or(0));
            let others: Vec<(String, String)> = values.iter().filter(|(o, _)| o != id).cloned().collect();
            line = line.child(
                div().flex_none().ui_body().text_color(c.muted).child(lang.t_args("tree.n_items", &[("n", &n)])),
            );
            let (weak, from) = (cx.entity().downgrade(), id.to_string());
            line = line.child(
                widgets::button(key("merge"))
                    .ghost()
                    .named(lang.t("settings.merge_into"))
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
        }
        let mut icons = widgets::icon_run();
        if kind != ValueKind::Keyword {
            let moving = id.to_owned();
            icons =
                icons.children(move_buttons([key("up"), key("down")], index, values.len(), cx, move |this, by, cx| {
                    this.shift(kind, &moving, by, cx);
                }));
        }
        let gone = id.to_owned();
        line = line.child(
            icons.child(
                widgets::button(key("delete"))
                    .ghost()
                    .on_click(cx.listener(move |this, _, window, cx| this.delete(kind, gone.clone(), window, cx)))
                    .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete")),
            ),
        );
        let error = self.error.as_ref().filter(|(k, i, _)| *k == kind && i == id).map(|(_, _, key)| lang.t(key));
        div()
            .child(line)
            .when_some(error, |d, msg| {
                let alert = widgets::readout(SharedString::from(format!("error-{id}")), msg, true);
                d.child(alert.px(px(crate::settings_page::GUTTER)).pb_3().ui_body().text_color(c.danger))
            })
            .into_any_element()
    }

    fn render_kind(&self, kind: ValueKind, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let m = p.manifest();
        let usage = if kind == ValueKind::Keyword { p.value_usage(kind) } else { HashMap::new() };
        let values: Vec<(String, String)> =
            m.values(kind).into_iter().map(|(id, name, _)| (id.to_string(), name.to_string())).collect();
        let title = match kind {
            ValueKind::Label => m.label_title.clone(),
            ValueKind::Status => m.status_title.clone(),
            ValueKind::Keyword => lang.t("field.keywords"),
        };
        let mut out = Vec::new();
        if kind != ValueKind::Keyword {
            let field = widgets::input(&self.title_field(kind)).aria_label(lang.t("settings.field_title"));
            let field = div().w(px(SettingsPage::TEXT_W)).child(field);
            out.push(SettingsPage::row("field-title", lang.t("settings.field_title"), field));
        }
        for i in 0..values.len() {
            out.push(self.render_value(kind, i, &values, &usage, c, cx));
        }
        if kind == ValueKind::Keyword {
            if values.is_empty() {
                out.push(SettingsPage::note(c, lang.t("settings.no_keywords")));
            }
        } else {
            let label = lang.t(if kind == ValueKind::Status { "settings.add_status" } else { "settings.add_label" });
            out.push(
                SettingsPage::line()
                    .child(
                        widgets::button(SharedString::from(format!("add-{kind:?}")))
                            .ghost()
                            .icon(IconName::Plus)
                            .named(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add(kind, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        let id = SharedString::from(format!("values-{kind:?}"));
        let group = SettingsPage::group(c, Some(title.clone()), out);
        div().id(id).role(Role::Group).aria_label(title).child(group).into_any_element()
    }
}

impl Render for ValueSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let mut col = div().flex().flex_col().gap(px(26.0));
        for kind in KINDS {
            col = col.child(self.render_kind(kind, &c, cx));
        }
        col
    }
}
