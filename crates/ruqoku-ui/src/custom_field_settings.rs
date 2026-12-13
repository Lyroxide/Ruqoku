use std::collections::{HashMap, HashSet};

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Hsla, IntoElement, ParentElement, Render, Role, SharedString,
    Styled, Subscription, WeakEntity, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{ChoiceOption, CustomField, CustomFieldKind, CustomFieldType, StoreError, VALUE_COLORS};
use ruqoku_editor::Translate;

use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::settings_page::SettingsPage;
use crate::theme::{Chrome, chrome, parse_hex, to_hex};
use crate::widgets::{self, IconButton};

struct FieldRow {
    name: Entity<InputState>,
    _subs: Vec<Subscription>,
}

struct OptionRow {
    name: Entity<InputState>,
    color: Entity<ColorPickerState>,
    _subs: Vec<Subscription>,
}

fn option_error_key(field_id: &str, opt_id: &str) -> String {
    format!("{field_id}/{opt_id}")
}

pub struct CustomFieldSettings {
    project: WeakEntity<ProjectModel>,
    field_rows: HashMap<String, FieldRow>,
    option_rows: HashMap<(String, String), OptionRow>,
    error: Option<(String, &'static str)>,
    _subs: Vec<Subscription>,
}

impl CustomFieldSettings {
    pub fn new(project: &Entity<ProjectModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe_in(project, window, |this: &mut Self, _, window, cx| {
            this.sync_rows(window, cx);
            cx.notify();
        })];
        let mut this = CustomFieldSettings {
            project: project.downgrade(),
            field_rows: HashMap::new(),
            option_rows: HashMap::new(),
            error: None,
            _subs: subs,
        };
        this.sync_rows(window, cx);
        this
    }

    pub fn field_name_input(&self, id: &str) -> Option<Entity<InputState>> {
        self.field_rows.get(id).map(|r| r.name.clone())
    }

    pub fn option_name_input(&self, field_id: &str, opt_id: &str) -> Option<Entity<InputState>> {
        self.option_rows.get(&(field_id.to_string(), opt_id.to_string())).map(|r| r.name.clone())
    }

    pub fn error(&self, cx: &App) -> Option<String> {
        self.error.as_ref().map(|(_, key)| cx.t(key))
    }

    pub fn commit_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field_ids: Vec<String> = self.field_rows.keys().cloned().collect();
        for id in field_ids {
            self.commit_field_name(&id, window, cx);
        }
        let option_keys: Vec<(String, String)> = self.option_rows.keys().cloned().collect();
        for (field_id, opt_id) in option_keys {
            self.commit_option_name(&field_id, &opt_id, window, cx);
        }
    }

    fn sync_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let fields: Vec<CustomField> = project.read(cx).project().manifest().custom_fields.clone();

        let mut live_fields = HashSet::new();
        let mut live_options = HashSet::new();
        let mut missing_fields = Vec::new();
        let mut missing_options = Vec::new();
        let mut color_syncs = Vec::new();

        for field in &fields {
            live_fields.insert(field.id.clone());
            if !self.field_rows.contains_key(&field.id) {
                missing_fields.push((field.id.clone(), field.name.clone()));
            }
            if let CustomFieldKind::Choice(options) = &field.kind {
                for opt in options {
                    let key = (field.id.clone(), opt.id.clone());
                    live_options.insert(key.clone());
                    if let Some(existing) = self.option_rows.get(&key) {
                        color_syncs.push((existing.color.clone(), opt.color.clone()));
                    } else {
                        missing_options.push((field.id.clone(), opt.id.clone(), opt.name.clone(), opt.color.clone()));
                    }
                }
            }
        }

        self.field_rows.retain(|id, _| live_fields.contains(id));
        self.option_rows.retain(|k, _| live_options.contains(k));
        if self.error.as_ref().is_some_and(|(target, _)| match target.split_once('/') {
            Some((f, o)) => !live_options.contains(&(f.to_string(), o.to_string())),
            None => !live_fields.contains(target),
        }) {
            self.error = None;
        }

        for (id, name) in missing_fields {
            let row = self.make_field_row(&id, name, window, cx);
            self.field_rows.insert(id, row);
        }
        for (field_id, opt_id, name, color) in missing_options {
            let row = self.make_option_row(&field_id, &opt_id, name, color, window, cx);
            self.option_rows.insert((field_id, opt_id), row);
        }
        for (picker, opt_color) in color_syncs {
            match opt_color.as_deref().and_then(|hex| parse_hex(hex).map(|h| (hex, h))) {
                Some((hex, hsla)) => {
                    if !picker.read(cx).value().map(to_hex).is_some_and(|cur| cur.eq_ignore_ascii_case(hex)) {
                        picker.update(cx, |s, cx| s.set_value(hsla, window, cx));
                    }
                }
                None => {
                    if picker.read(cx).value().is_some() {
                        picker.update(cx, |s, cx| s.clear_value(window, cx));
                    }
                }
            }
        }
    }

    fn make_field_row(&mut self, id: &str, name: String, window: &mut Window, cx: &mut Context<Self>) -> FieldRow {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let owned = id.to_string();
        let subs = vec![cx.subscribe_in(&input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.commit_field_name(&owned, window, cx);
            }
        })];
        FieldRow { name: input, _subs: subs }
    }

    fn make_option_row(
        &mut self,
        field_id: &str,
        opt_id: &str,
        name: String,
        color: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> OptionRow {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let (f_name, o_name) = (field_id.to_string(), opt_id.to_string());
        let mut subs = vec![cx.subscribe_in(&input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.commit_option_name(&f_name, &o_name, window, cx);
            }
        })];
        let color_state = cx.new(|cx| {
            let s = ColorPickerState::new(window, cx);
            match color.as_deref().and_then(parse_hex) {
                Some(h) => s.default_value(h),
                None => s,
            }
        });
        let (f_color, o_color) = (field_id.to_string(), opt_id.to_string());
        subs.push(cx.subscribe(&color_state, move |this: &mut Self, _, ev: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(c) = ev;
            this.recolor_option(&f_color, &o_color, *c, cx);
        }));
        OptionRow { name: input, color: color_state, _subs: subs }
    }

    pub fn add_field(&mut self, kind: CustomFieldType, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let project = self.project.upgrade()?;
        let base = cx.t("settings.new_custom_field");
        let res = project.update(cx, |p, cx| {
            let name = p.project().manifest().fresh_custom_field_name(&base);
            p.values(cx, |p| p.add_custom_field(&name, kind))
        });
        let Ok(id) = res else { return None };
        self.sync_rows(window, cx);
        if let Some(input) = self.field_name_input(&id) {
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        }
        cx.notify();
        Some(id)
    }

    pub fn commit_field_name(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(row)) = (self.project.upgrade(), self.field_rows.get(id)) else {
            return;
        };
        let input = row.name.clone();
        let raw = input.read(cx).value().to_string();
        let typed = raw.trim().to_string();
        let Some(now) = project.read(cx).project().manifest().custom_field(id).map(|f| f.name.clone()) else {
            return;
        };
        if raw == now || typed == now {
            if raw != now {
                input.update(cx, |s, cx| s.set_value(now, window, cx));
            }
            self.clear_error(id);
            return;
        }
        match project.update(cx, |p, cx| p.values(cx, |p| p.rename_custom_field(id, &typed))) {
            Ok(()) => {
                if raw != typed {
                    input.update(cx, |s, cx| s.set_value(typed, window, cx));
                }
                self.clear_error(id);
            }
            Err(e) => {
                input.update(cx, |s, cx| s.set_value(now, window, cx));
                match e {
                    StoreError::EmptyName => self.clear_error(id),
                    e => self.error = Some((id.to_string(), e.key())),
                }
            }
        }
        cx.notify();
    }

    pub fn shift_field(&mut self, id: &str, by: isize, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let at = project.read(cx).project().manifest().custom_fields.iter().position(|f| f.id == id);
        let Some(to) = at.and_then(|at| at.checked_add_signed(by)) else { return };
        let _ = project.update(cx, |p, cx| p.values(cx, |p| p.move_custom_field(id, to)));
        cx.notify();
    }

    pub fn delete_field(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let p = project.read(cx).project();
        let users = p.custom_field_usage().get(&id).copied().unwrap_or(0);
        let Some(name) = p.manifest().custom_field(&id).map(|f| f.name.clone()) else { return };
        if users == 0 {
            self.remove_field(&id, cx);
            return;
        }
        let lang = cx.lang();
        let msg = lang.t_args("settings.delete_value", &[("name", &name)]);
        let detail = lang.t_args("settings.delete_custom_field_detail", &[("n", &i18n::format_int(users))]);
        let confirmed = widgets::confirm(&msg, Some(&detail), "inspector.delete", window, cx);
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this: &mut Self, cx| this.remove_field(&id, cx));
            }
        })
        .detach();
    }

    fn remove_field(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        match project.update(cx, |p, cx| p.values(cx, |p| p.remove_custom_field(id))) {
            Ok(()) => self.clear_error(id),
            Err(e) => self.error = Some((id.to_string(), e.key())),
        }
        cx.notify();
    }

    pub fn add_option(&mut self, field_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let project = self.project.upgrade()?;
        let base = cx.t("settings.new_option");
        let res = project.update(cx, |p, cx| {
            let m = p.project().manifest();
            let name = m.fresh_choice_option_name(field_id, &base);
            let color = m.fresh_choice_option_color(field_id);
            p.values(cx, |p| p.add_choice_option(field_id, &name, Some(color)))
        });
        let Ok(opt_id) = res else { return None };
        self.sync_rows(window, cx);
        if let Some(input) = self.option_name_input(field_id, &opt_id) {
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        }
        cx.notify();
        Some(opt_id)
    }

    pub fn commit_option_name(&mut self, field_id: &str, opt_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = (field_id.to_string(), opt_id.to_string());
        let (Some(project), Some(row)) = (self.project.upgrade(), self.option_rows.get(&key)) else {
            return;
        };
        let input = row.name.clone();
        let raw = input.read(cx).value().to_string();
        let typed = raw.trim().to_string();
        let Some(now) = project
            .read(cx)
            .project()
            .manifest()
            .custom_field(field_id)
            .and_then(|f| f.option(opt_id))
            .map(|o| o.name.clone())
        else {
            return;
        };
        let err_key = option_error_key(field_id, opt_id);
        if raw == now || typed == now {
            if raw != now {
                input.update(cx, |s, cx| s.set_value(now, window, cx));
            }
            self.clear_error(&err_key);
            return;
        }
        match project.update(cx, |p, cx| p.values(cx, |p| p.rename_choice_option(field_id, opt_id, &typed))) {
            Ok(()) => {
                if raw != typed {
                    input.update(cx, |s, cx| s.set_value(typed, window, cx));
                }
                self.clear_error(&err_key);
            }
            Err(e) => {
                input.update(cx, |s, cx| s.set_value(now, window, cx));
                match e {
                    StoreError::EmptyName => self.clear_error(&err_key),
                    e => self.error = Some((err_key, e.key())),
                }
            }
        }
        cx.notify();
    }

    pub fn recolor_option(&mut self, field_id: &str, opt_id: &str, color: Option<Hsla>, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let hex = color.map(to_hex);
        let err_key = option_error_key(field_id, opt_id);
        match project.update(cx, |p, cx| p.values(cx, |p| p.recolor_choice_option(field_id, opt_id, hex.as_deref()))) {
            Ok(()) => self.clear_error(&err_key),
            Err(e) => self.error = Some((err_key, e.key())),
        }
        cx.notify();
    }

    pub fn set_default_option_color(&mut self, field_id: &str, opt_id: &str, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let fresh = project.read(cx).project().manifest().fresh_choice_option_color(field_id);
        self.recolor_option(field_id, opt_id, parse_hex(fresh), cx);
    }

    pub fn shift_option(&mut self, field_id: &str, opt_id: &str, by: isize, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let at = project
            .read(cx)
            .project()
            .manifest()
            .custom_field(field_id)
            .and_then(|f| f.kind.options().iter().position(|o| o.id == opt_id));
        let Some(to) = at.and_then(|at| at.checked_add_signed(by)) else { return };
        let _ = project.update(cx, |p, cx| p.values(cx, |p| p.move_choice_option(field_id, opt_id, to)));
        cx.notify();
    }

    pub fn delete_option(&mut self, field_id: String, opt_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let p = project.read(cx).project();
        let users = p.choice_option_usage(&field_id).get(&opt_id).copied().unwrap_or(0);
        let Some(name) = p.manifest().custom_field(&field_id).and_then(|f| f.option(&opt_id)).map(|o| o.name.clone())
        else {
            return;
        };
        if users == 0 {
            self.remove_option(&field_id, &opt_id, cx);
            return;
        }
        let lang = cx.lang();
        let msg = lang.t_args("settings.delete_value", &[("name", &name)]);
        let detail = lang.t_args("settings.delete_detail", &[("n", &i18n::format_int(users))]);
        let confirmed = widgets::confirm(&msg, Some(&detail), "inspector.delete", window, cx);
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this: &mut Self, cx| this.remove_option(&field_id, &opt_id, cx));
            }
        })
        .detach();
    }

    fn remove_option(&mut self, field_id: &str, opt_id: &str, cx: &mut Context<Self>) {
        let Some(project) = self.project.upgrade() else { return };
        let err_key = option_error_key(field_id, opt_id);
        match project.update(cx, |p, cx| p.values(cx, |p| p.remove_choice_option(field_id, opt_id))) {
            Ok(()) => self.clear_error(&err_key),
            Err(e) => self.error = Some((err_key, e.key())),
        }
        cx.notify();
    }

    fn clear_error(&mut self, target: &str) {
        if self.error.as_ref().is_some_and(|(t, _)| t == target) {
            self.error = None;
        }
    }

    fn render_option(
        &self,
        field_id: &str,
        index: usize,
        options: &[ChoiceOption],
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        let opt = &options[index];
        let Some(row) = self.option_rows.get(&(field_id.to_string(), opt.id.clone())) else {
            return div().into_any_element();
        };
        let key = |what: &str| SharedString::from(format!("cfo-{what}-{field_id}-{}", opt.id));
        let featured: Vec<Hsla> = VALUE_COLORS.iter().filter_map(|hex| parse_hex(hex)).collect();

        let mut line = div().py_0p5().flex().items_center().gap_2();
        if opt.color.is_some() {
            let (f_clear, o_clear) = (field_id.to_string(), opt.id.clone());
            line = line
                .child(
                    ColorPicker::new(&row.color)
                        .small()
                        .featured_colors(featured)
                        .accessibility_label(lang.t("settings.colour")),
                )
                .child(
                    widgets::button(key("clear-color"))
                        .ghost()
                        .small()
                        .icon_tip(IconName::Close, lang.t("settings.clear_colour"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.recolor_option(&f_clear, &o_clear, None, cx);
                        })),
                );
        } else {
            let (f_set, o_set) = (field_id.to_string(), opt.id.clone());
            line = line.child(
                widgets::button(key("set-color"))
                    .ghost()
                    .small()
                    .icon_tip(IconName::Palette, lang.t("settings.set_colour"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_default_option_color(&f_set, &o_set, cx);
                    })),
            );
        }

        let (f_up, o_up) = (field_id.to_string(), opt.id.clone());
        let (f_down, o_down) = (field_id.to_string(), opt.id.clone());
        let (f_del, o_del) = (field_id.to_string(), opt.id.clone());
        line = line
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&row.name).small().aria_label(lang.t("settings.option_name"))),
            )
            // At the icon pitch, as every run of icon buttons is.
            .child(
                widgets::icon_run()
                    .child(
                        widgets::button(key("up"))
                            .ghost()
                            .small()
                            .icon_tip(IconName::ArrowUp, lang.t("settings.move_up"))
                            .disabled(index == 0)
                            .on_click(cx.listener(move |this, _, _, cx| this.shift_option(&f_up, &o_up, -1, cx))),
                    )
                    .child(
                        widgets::button(key("down"))
                            .ghost()
                            .small()
                            .icon_tip(IconName::ArrowDown, lang.t("settings.move_down"))
                            .disabled(index + 1 == options.len())
                            .on_click(cx.listener(move |this, _, _, cx| this.shift_option(&f_down, &o_down, 1, cx))),
                    )
                    .child(
                        widgets::button(key("delete"))
                            .ghost()
                            .small()
                            .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.delete_option(f_del.clone(), o_del.clone(), window, cx);
                            })),
                    ),
            );

        let err_key = option_error_key(field_id, &opt.id);
        let error = self.error.as_ref().filter(|(t, _)| *t == err_key).map(|(_, k)| lang.t(k));
        div()
            .child(line)
            .when_some(error, |d, msg| {
                let alert = widgets::readout(key("error"), msg, true);
                d.child(alert.pb_1().ui_small().text_color(c.danger))
            })
            .into_any_element()
    }

    fn render_field(&self, index: usize, fields: &[CustomField], c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let field = &fields[index];
        let Some(row) = self.field_rows.get(&field.id) else {
            return div().into_any_element();
        };
        let key = |what: &str| SharedString::from(format!("cf-{what}-{}", field.id));
        let (up, down, del) = (field.id.clone(), field.id.clone(), field.id.clone());

        let badge = div()
            .flex_none()
            .px_1p5()
            .py_0p5()
            .rounded(px(4.0))
            .bg(c.sidebar)
            .border_1()
            .border_color(c.border)
            .ui_small()
            .text_color(c.muted)
            .child(lang.t(field.kind.field_type().key()));

        let line = div()
            .py_1()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&row.name).small().aria_label(lang.t("settings.custom_field_name"))),
            )
            .child(badge)
            .child(
                widgets::icon_run()
                    .child(
                        widgets::button(key("up"))
                            .ghost()
                            .small()
                            .icon_tip(IconName::ArrowUp, lang.t("settings.move_up"))
                            .disabled(index == 0)
                            .on_click(cx.listener(move |this, _, _, cx| this.shift_field(&up, -1, cx))),
                    )
                    .child(
                        widgets::button(key("down"))
                            .ghost()
                            .small()
                            .icon_tip(IconName::ArrowDown, lang.t("settings.move_down"))
                            .disabled(index + 1 == fields.len())
                            .on_click(cx.listener(move |this, _, _, cx| this.shift_field(&down, 1, cx))),
                    )
                    .child(
                        widgets::button(key("delete"))
                            .ghost()
                            .small()
                            .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete"))
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.delete_field(del.clone(), window, cx)),
                            ),
                    ),
            );

        let error = self.error.as_ref().filter(|(t, _)| *t == field.id).map(|(_, k)| lang.t(k));
        let options_section = match &field.kind {
            CustomFieldKind::Choice(options) => {
                let mut opts_col = div().pl_4().pb_1().flex().flex_col().gap_1();
                if options.is_empty() {
                    opts_col =
                        opts_col.child(div().py_1().ui_body().text_color(c.muted).child(lang.t("settings.no_options")));
                } else {
                    for i in 0..options.len() {
                        opts_col = opts_col.child(self.render_option(&field.id, i, options, c, cx));
                    }
                }
                let f_add = field.id.clone();
                opts_col = opts_col.child(
                    div().py_0p5().child(
                        widgets::button(key("add-opt"))
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .label(lang.t("settings.add_option"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add_option(&f_add, window, cx);
                            })),
                    ),
                );
                Some(opts_col)
            }
            _ => None,
        };

        div()
            .border_b_1()
            .border_color(c.border)
            .child(line)
            .when_some(error, |d, msg| {
                let alert = widgets::readout(key("error"), msg, true);
                d.child(alert.pb_1().ui_small().text_color(c.danger))
            })
            .children(options_section)
            .into_any_element()
    }
}

impl Render for CustomFieldSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(project) = self.project.upgrade() else {
            return div().into_any_element();
        };
        let fields: Vec<CustomField> = project.read(cx).project().manifest().custom_fields.clone();
        let title = lang.t("settings.custom_fields");
        let mut out: Vec<AnyElement> = vec![SettingsPage::heading(&c, title.clone())];
        if fields.is_empty() {
            out.push(
                div()
                    .py_2()
                    .ui_body()
                    .text_color(c.muted)
                    .child(lang.t("settings.no_custom_fields"))
                    .into_any_element(),
            );
        } else {
            for i in 0..fields.len() {
                out.push(self.render_field(i, &fields, &c, cx));
            }
        }
        let weak = cx.entity().downgrade();
        let types: Vec<(CustomFieldType, String)> =
            CustomFieldType::ALL.iter().map(|&t| (t, lang.t(t.key()))).collect();
        out.push(
            div()
                .py_1()
                .child(
                    widgets::button("add-custom-field")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .label(lang.t("settings.add_custom_field"))
                        .dropdown_menu(move |mut menu, _, _| {
                            for (kind, label) in &types {
                                let (weak, kind) = (weak.clone(), *kind);
                                menu = menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.add_field(kind, window, cx);
                                    });
                                }));
                            }
                            menu
                        }),
                )
                .into_any_element(),
        );
        div()
            .id("custom-fields-section")
            .role(Role::Group)
            .aria_label(title)
            .flex()
            .flex_col()
            .children(out)
            .into_any_element()
    }
}
