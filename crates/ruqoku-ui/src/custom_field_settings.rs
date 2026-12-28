use std::collections::{HashMap, HashSet};

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{IconName, Sizable, Size};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Hsla, IntoElement, ParentElement, Render, Role, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{ChoiceOption, CustomField, CustomFieldKind, CustomFieldType, StoreError, VALUE_COLORS};
use ruqoku_editor::Translate;

use crate::popup::{DropdownMenu, PopupMenuItem};
use crate::project::ProjectModel;
use crate::scale::{self, TypeScale};
use crate::settings_page::{NameField, SettingsPage, move_buttons, sync_color};
use crate::theme::{Chrome, chrome, parse_hex, to_hex};
use crate::widgets::Named;
use crate::widgets::{self, Confirm, IconButton};

struct FieldRow {
    name: NameField,
    _subs: Vec<Subscription>,
}

struct OptionRow {
    name: NameField,
    color: Entity<ColorPickerState>,
    _subs: Vec<Subscription>,
}

fn option_error_key(field_id: &str, opt_id: &str) -> String {
    format!("{field_id}/{opt_id}")
}

pub struct CustomFieldSettings {
    project: Entity<ProjectModel>,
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
            project: project.clone(),
            field_rows: HashMap::new(),
            option_rows: HashMap::new(),
            error: None,
            _subs: subs,
        };
        this.sync_rows(window, cx);
        this
    }

    pub fn field_name_input(&self, id: &str) -> Option<Entity<InputState>> {
        self.field_rows.get(id).map(|r| r.name.input.clone())
    }

    pub fn option_name_input(&self, field_id: &str, opt_id: &str) -> Option<Entity<InputState>> {
        self.option_rows.get(&(field_id.to_string(), opt_id.to_string())).map(|r| r.name.input.clone())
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
        let fields: Vec<CustomField> = self.project.read(cx).project().manifest().custom_fields.clone();

        let mut live_fields = HashSet::new();
        let mut live_options = HashSet::new();
        for field in &fields {
            live_fields.insert(field.id.clone());
            if let Some(row) = self.field_rows.get_mut(&field.id) {
                row.name.follow(&field.name, window, cx);
            } else {
                let row = self.make_field_row(&field.id, field.name.clone(), window, cx);
                self.field_rows.insert(field.id.clone(), row);
            }
            for opt in field.kind.options() {
                let key = (field.id.clone(), opt.id.clone());
                if let Some(row) = self.option_rows.get_mut(&key) {
                    row.name.follow(&opt.name, window, cx);
                    sync_color(&row.color, opt.color.as_deref(), window, cx);
                } else {
                    let row = self.make_option_row(&field.id, &opt.id, opt.name.clone(), opt.color.clone(), window, cx);
                    self.option_rows.insert(key.clone(), row);
                }
                live_options.insert(key);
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
    }

    fn make_field_row(&mut self, id: &str, name: String, window: &mut Window, cx: &mut Context<Self>) -> FieldRow {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let owned = id.to_string();
        let subs = vec![cx.subscribe_in(&input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.commit_field_name(&owned, window, cx);
            }
        })];
        FieldRow { name: NameField::new(input, cx), _subs: subs }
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
        OptionRow { name: NameField::new(input, cx), color: color_state, _subs: subs }
    }

    pub fn add_field(&mut self, kind: CustomFieldType, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let base = cx.t("settings.new_custom_field");
        let res = self.project.update(cx, |p, cx| {
            let name = p.project().manifest().fresh_custom_field_name(&base);
            p.values(cx, |p| p.add_custom_field(&name, kind))
        });
        let Ok(id) = res else { return None };
        self.sync_rows(window, cx);
        if let Some(input) = self.field_name_input(&id) {
            widgets::focus_all(&input, window, cx);
        }
        Some(id)
    }

    pub fn commit_field_name(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.field_rows.get_mut(id) else { return };
        let Some(now) = self.project.read(cx).project().manifest().custom_field(id).map(|f| f.name.clone()) else {
            return;
        };
        match row.name.commit(&now, window, cx, |typed, cx| {
            self.project.update(cx, |p, cx| p.values(cx, |p| p.rename_custom_field(id, typed)))
        }) {
            Ok(()) | Err(StoreError::EmptyName) => self.clear_error(id),
            Err(e) => self.error = Some((id.to_owned(), e.key())),
        }
        cx.notify();
    }

    pub fn shift_field(&mut self, id: &str, by: isize, cx: &mut Context<Self>) {
        let at = self.project.read(cx).project().manifest().custom_fields.iter().position(|f| f.id == id);
        let Some(to) = at.and_then(|at| at.checked_add_signed(by)) else { return };
        let _ = self.project.update(cx, |p, cx| p.values(cx, |p| p.move_custom_field(id, to)));
    }

    pub fn delete_field(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let users = p.custom_field_usage(&id);
        let Some(name) = p.manifest().custom_field(&id).map(|f| f.name.clone()) else { return };
        if users == 0 {
            self.remove_field(&id, cx);
            return;
        }
        let lang = cx.lang();
        let msg = lang.t_args("settings.delete_value", &[("name", &name)]);
        let detail = lang.t_args("settings.delete_custom_field_detail", &[("n", &i18n::format_int(users))]);
        let confirmed = widgets::confirm(Confirm::Destroy, &msg, Some(&detail), "inspector.delete", window, cx);
        widgets::once_confirmed(confirmed, cx, move |this, cx| this.remove_field(&id, cx));
    }

    fn remove_field(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.project.update(cx, |p, cx| p.values(cx, |p| p.remove_custom_field(id))) {
            Ok(()) => self.clear_error(id),
            Err(e) => self.error = Some((id.to_string(), e.key())),
        }
    }

    pub fn add_option(&mut self, field_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let base = cx.t("settings.new_option");
        let res = self.project.update(cx, |p, cx| {
            let m = p.project().manifest();
            let name = m.fresh_choice_option_name(field_id, &base);
            let color = m.fresh_choice_option_color(field_id);
            p.values(cx, |p| p.add_choice_option(field_id, &name, Some(color)))
        });
        let Ok(opt_id) = res else { return None };
        self.sync_rows(window, cx);
        if let Some(input) = self.option_name_input(field_id, &opt_id) {
            widgets::focus_all(&input, window, cx);
        }
        Some(opt_id)
    }

    pub fn commit_option_name(&mut self, field_id: &str, opt_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = (field_id.to_string(), opt_id.to_string());
        let Some(row) = self.option_rows.get_mut(&key) else { return };
        let Some(now) = self
            .project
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
        match row.name.commit(&now, window, cx, |typed, cx| {
            self.project.update(cx, |p, cx| p.values(cx, |p| p.rename_choice_option(field_id, opt_id, typed)))
        }) {
            Ok(()) | Err(StoreError::EmptyName) => self.clear_error(&err_key),
            Err(e) => self.error = Some((err_key, e.key())),
        }
        cx.notify();
    }

    pub fn recolor_option(&mut self, field_id: &str, opt_id: &str, color: Option<Hsla>, cx: &mut Context<Self>) {
        let hex = color.map(to_hex);
        let err_key = option_error_key(field_id, opt_id);
        match self
            .project
            .update(cx, |p, cx| p.values(cx, |p| p.recolor_choice_option(field_id, opt_id, hex.as_deref())))
        {
            Ok(()) => self.clear_error(&err_key),
            Err(e) => self.error = Some((err_key, e.key())),
        }
    }

    pub fn set_default_option_color(&mut self, field_id: &str, opt_id: &str, cx: &mut Context<Self>) {
        let fresh = self.project.read(cx).project().manifest().fresh_choice_option_color(field_id);
        self.recolor_option(field_id, opt_id, parse_hex(fresh), cx);
    }

    pub fn shift_option(&mut self, field_id: &str, opt_id: &str, by: isize, cx: &mut Context<Self>) {
        let at = self
            .project
            .read(cx)
            .project()
            .manifest()
            .custom_field(field_id)
            .and_then(|f| f.kind.options().iter().position(|o| o.id == opt_id));
        let Some(to) = at.and_then(|at| at.checked_add_signed(by)) else { return };
        let _ = self.project.update(cx, |p, cx| p.values(cx, |p| p.move_choice_option(field_id, opt_id, to)));
    }

    pub fn delete_option(&mut self, field_id: String, opt_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let users = p.choice_option_usage(&field_id, &opt_id);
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
        let confirmed = widgets::confirm(Confirm::Destroy, &msg, Some(&detail), "inspector.delete", window, cx);
        widgets::once_confirmed(confirmed, cx, move |this, cx| this.remove_option(&field_id, &opt_id, cx));
    }

    fn remove_option(&mut self, field_id: &str, opt_id: &str, cx: &mut Context<Self>) {
        let err_key = option_error_key(field_id, opt_id);
        match self.project.update(cx, |p, cx| p.values(cx, |p| p.remove_choice_option(field_id, opt_id))) {
            Ok(()) => self.clear_error(&err_key),
            Err(e) => self.error = Some((err_key, e.key())),
        }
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

        let mut line = div().flex().items_center().gap_2();
        if opt.color.is_some() {
            let (f_clear, o_clear) = (field_id.to_string(), opt.id.clone());
            line = line
                .child(
                    ColorPicker::new(&row.color)
                        .with_size(Size::Size(scale::CONTROL))
                        .featured_colors(featured)
                        .accessibility_label(lang.t("settings.colour")),
                )
                .child(
                    widgets::button(key("clear-color"))
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.recolor_option(&f_clear, &o_clear, None, cx);
                        }))
                        .icon_tip(IconName::Close, lang.t("settings.clear_colour")),
                );
        } else {
            let (f_set, o_set) = (field_id.to_string(), opt.id.clone());
            line = line.child(
                widgets::button(key("set-color"))
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_default_option_color(&f_set, &o_set, cx);
                    }))
                    .icon_tip(IconName::Palette, lang.t("settings.set_colour")),
            );
        }

        let (field, option) = (field_id.to_owned(), opt.id.clone());
        let (f_del, o_del) = (field_id.to_string(), opt.id.clone());
        line = line
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(widgets::input(&row.name.input).aria_label(lang.t("settings.option_name"))),
            )
            .child(
                widgets::icon_run()
                    .children(move_buttons([key("up"), key("down")], index, options.len(), cx, move |this, by, cx| {
                        this.shift_option(&field, &option, by, cx);
                    }))
                    .child(
                        widgets::button(key("delete"))
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.delete_option(f_del.clone(), o_del.clone(), window, cx);
                            }))
                            .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete")),
                    ),
            );

        let err_key = option_error_key(field_id, &opt.id);
        let error = self.error.as_ref().filter(|(t, _)| *t == err_key).map(|(_, k)| lang.t(k));
        div()
            .child(line)
            .when_some(error, |d, msg| {
                let alert = widgets::readout(key("error"), msg, true);
                d.child(alert.pt_1().ui_body().text_color(c.danger))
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
        let (moving, del) = (field.id.clone(), field.id.clone());

        let badge = div()
            .flex_none()
            .px_2()
            .py_0p5()
            .rounded_full()
            .border_1()
            .border_color(c.field_edge)
            .ui_body()
            .text_color(c.muted)
            .child(lang.t(field.kind.field_type().key()));

        let line = SettingsPage::line()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(widgets::input(&row.name.input).aria_label(lang.t("settings.field_title"))),
            )
            .child(badge)
            .child(
                widgets::icon_run()
                    .children(move_buttons([key("up"), key("down")], index, fields.len(), cx, move |this, by, cx| {
                        this.shift_field(&moving, by, cx);
                    }))
                    .child(
                        widgets::button(key("delete"))
                            .ghost()
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.delete_field(del.clone(), window, cx)),
                            )
                            .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete")),
                    ),
            );

        let error = self.error.as_ref().filter(|(t, _)| *t == field.id).map(|(_, k)| lang.t(k));
        let options_section = match &field.kind {
            CustomFieldKind::Choice(options) => {
                // Stepped in under the field's name, as its options.
                let mut opts_col = div().pl_10().pr_4().pb_3().flex().flex_col().gap_2();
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
                    div().child(
                        widgets::button(key("add-opt"))
                            .ghost()
                            .icon(IconName::Plus)
                            .named(lang.t("settings.add_option"))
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
            .child(line)
            .when_some(error, |d, msg| {
                let alert = widgets::readout(key("error"), msg, true);
                d.child(alert.px(px(crate::settings_page::GUTTER)).pb_3().ui_body().text_color(c.danger))
            })
            .children(options_section)
            .into_any_element()
    }
}

impl Render for CustomFieldSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let fields: Vec<CustomField> = self.project.read(cx).project().manifest().custom_fields.clone();
        let title = lang.t("settings.custom_fields");
        let mut out: Vec<AnyElement> = Vec::new();
        if fields.is_empty() {
            out.push(SettingsPage::note(&c, lang.t("settings.no_custom_fields")));
        } else {
            for i in 0..fields.len() {
                out.push(self.render_field(i, &fields, &c, cx));
            }
        }
        let weak = cx.entity().downgrade();
        let types: Vec<(CustomFieldType, String)> =
            CustomFieldType::ALL.iter().map(|&t| (t, lang.t(t.key()))).collect();
        out.push(
            SettingsPage::line()
                .child(
                    widgets::button("add-custom-field")
                        .ghost()
                        .icon(IconName::Plus)
                        .named(lang.t("settings.add_custom_field"))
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
            .aria_label(title.clone())
            .child(SettingsPage::group(&c, Some(title), out))
            .into_any_element()
    }
}
