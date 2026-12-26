use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Escape;
use gpui_kit::component::IconName;
use gpui_kit::{
    AnyElement, Context, Div, Entity, FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, Styled, Subscription, WeakEntity, Window, div, pattern_slash, prelude::*, px,
};

use ruqoku_core::collections::MatchMode;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{ItemId, ItemKind, Manifest, VALUE_COLORS, display_title};
use ruqoku_core::util;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use super::{
    CollectionEditor, CollectionEditorKind, CollectionsPanel, RuleField, RuleOp, RuleRow, ValueKindControl,
    containers_in_tree, field_label, kind_label, name_pages_in_tree, op_label, valid_ops, value_control_kind,
};
use crate::actions::ChooserCancel;
use crate::popup::{DropdownMenu, PopupMenuItem};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome, parse_hex};
use crate::widgets::{self, IconButton, Named};

const SWATCH: f32 = 20.0;
const RING: f32 = 27.0;

pub struct CollectionForm {
    panel: Entity<CollectionsPanel>,
    focus: FocusHandle,
    open: bool,
    _sub: Subscription,
}

impl CollectionForm {
    pub fn new(panel: Entity<CollectionsPanel>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&panel, |this: &mut Self, panel, cx| {
            let open = panel.read(cx).is_editing();
            if open || this.open {
                this.open = open;
                cx.notify();
            }
        });
        CollectionForm { panel, focus: cx.focus_handle(), open: false, _sub: sub }
    }
}

impl Render for CollectionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        let form = self.panel.update(cx, |panel, cx| panel.render_form(focus, cx));
        form.unwrap_or_else(|| gpui_kit::Empty.into_any_element())
    }
}

impl CollectionsPanel {
    fn render_form(&self, focus: FocusHandle, cx: &Context<Self>) -> Option<AnyElement> {
        let ed = self.editing.as_ref()?;
        let (lang, c) = (cx.lang(), chrome(cx));
        let title = lang.t(match (&ed.id, &ed.kind) {
            (Some(_), _) => "collection.edit",
            (None, CollectionEditorKind::Manual) => "collection.new_manual",
            (None, CollectionEditorKind::Rules { .. }) => "collection.new_rules",
        });
        let name = lang.t("collection.name_placeholder");
        let field = widgets::input(&ed.name).aria_label(name.clone());
        let colours = self.swatches(ed.color.as_deref(), &c, cx);
        let body = widgets::dialog_body("col-editor-body")
            .gap(px(10.0))
            .child(widgets::field_row(name, field, &c))
            .child(widgets::named_row("col-editor-colour", lang.t("settings.colour"), colours, &c))
            .children(self.render_rules(ed, &c, cx));
        let refused = ed.error.map(|key| lang.t(key));
        let failed = refused.is_some();
        let panel = widgets::dialog("col-editor", title.clone(), widgets::DIALOG, &c)
            .key_context(CHOOSER)
            .track_focus(&focus)
            .on_action(widgets::confirm_unless_button_focused(
                &focus,
                |this: &mut Self, _, cx| {
                    this.save_edit(cx);
                },
                cx,
            ))
            .on_action(cx.listener(|this, _: &ChooserCancel, _, cx| this.cancel_edit(cx)))
            .on_action(cx.listener(|this, _: &Escape, _, cx| this.cancel_edit(cx)))
            .on_action(widgets::keep_enter_in_field)
            .child(widgets::header(
                &c,
                title,
                widgets::close_button("col-edit-close", cx, cx.listener(|this, _, _, cx| this.cancel_edit(cx))),
                cx,
            ))
            .child(body)
            .child(widgets::footer(
                &c,
                refused.unwrap_or_default(),
                failed,
                widgets::button("col-edit-cancel")
                    .debug_selector(|| "col-edit-cancel".into())
                    .named(lang.t("common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_edit(cx))),
                widgets::button("col-edit-save")
                    .debug_selector(|| "col-edit-save".into())
                    .primary()
                    .named(lang.t("collection.save"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_edit(cx);
                    })),
            ));
        let modal = widgets::centred_modal(
            "col-editor-backdrop",
            cx.listener(|this, _, _, cx| this.cancel_edit(cx)),
            panel,
        );
        Some(modal.into_any_element())
    }

    fn swatches(&self, current: Option<&str>, c: &Chrome, cx: &Context<Self>) -> Div {
        let swatch = |id: String, name: String, value: Option<&'static str>, ink: Option<Hsla>| {
            let chosen = match (current, value) {
                (None, None) => true,
                (Some(current), Some(value)) => current.eq_ignore_ascii_case(value),
                _ => false,
            };
            let dot = div().size(px(SWATCH)).rounded_full().map(|d| match ink {
                Some(ink) => d.bg(ink),
                None => d.border_1().border_color(c.edge).bg(pattern_slash(c.faint, 1.0, 4.0)),
            });
            let ring = div()
                .size(px(RING))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .border(px(1.5))
                .border_color(if chosen { c.fg } else { c.fg.opacity(0.0) })
                .child(dot);
            let selector = id.clone();
            widgets::button(SharedString::from(id))
                .debug_selector(move || selector)
                .ghost()
                .w(scale::CONTROL)
                .px_0()
                .role(Role::RadioButton)
                .toggled(chosen)
                .accessibility_label(name)
                .child(ring)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(ed) = this.editing.as_mut() {
                        ed.color = value.map(str::to_string);
                        cx.notify();
                    }
                }))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .ml(px(-6.0))
            .child(swatch("col-color-none".into(), cx.t("settings.clear_colour"), None, None))
            .children(VALUE_COLORS.iter().enumerate().filter_map(|(i, &hex)| {
                let ink = parse_hex(hex)?;
                Some(swatch(format!("col-color-{i}"), hex.to_string(), Some(hex), Some(ink)))
            }))
    }

    fn render_rules(&self, ed: &CollectionEditor, c: &Chrome, cx: &Context<Self>) -> Option<Div> {
        let CollectionEditorKind::Rules { match_mode, rules } = &ed.kind else { return None };
        let lang = cx.lang();
        let mode = widgets::form_choices(
            "col-match-mode",
            [
                (MatchMode::All, lang.t("collection.match_all"), true),
                (MatchMode::Any, lang.t("collection.match_any"), true),
            ],
            *match_mode,
            cx,
            |this: &mut Self, mode, _, cx| {
                if let Some(ed) = this.editing.as_mut()
                    && let CollectionEditorKind::Rules { match_mode, .. } = &mut ed.kind
                {
                    *match_mode = mode;
                    cx.notify();
                }
            },
        );
        let p = self.project.read(cx).project();
        let title = |id: &ItemId| p.item(id).map(|it| display_title(it, lang)).unwrap_or_default();
        let choices = Choices {
            manifest: p.manifest(),
            containers: containers_in_tree(p, lang),
            name_pages: name_pages_in_tree(p).map(|id| (id.clone(), title(&id))).collect(),
        };
        let mut rows = Vec::with_capacity(rules.len());
        for (idx, row) in rules.iter().enumerate() {
            rows.push(render_rule_row(idx, row, &choices, lang, c, cx));
        }
        let add = widgets::button("col-add-rule")
            .debug_selector(|| "col-add-rule".into())
            .ghost()
            .icon(IconName::Plus)
            .named(lang.t("collection.add_rule"))
            .on_click(cx.listener(|this, _, window, cx| this.add_rule_row(window, cx)));
        Some(
            div()
                .flex_none()
                .pt(px(8.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.0))
                .child(mode)
                .children(rows)
                .child(div().ml(px(-6.0)).child(add)),
        )
    }
}

struct Choices<'a> {
    manifest: &'a Manifest,
    containers: Vec<(ItemId, String)>,
    name_pages: Vec<(ItemId, String)>,
}

fn render_rule_row(
    idx: usize,
    row: &RuleRow,
    choices: &Choices<'_>,
    lang: Lang,
    c: &Chrome,
    cx: &Context<CollectionsPanel>,
) -> Div {
    let manifest = choices.manifest;
    let weak = cx.weak_entity();
    let cell = || div().flex_1().min_w_0();
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            cell()
                .debug_selector(move || format!("col-rule-field-{idx}"))
                .child(field_menu(idx, &row.field, manifest, weak.clone(), lang, cx)),
        )
        .child(
            cell()
                .debug_selector(move || format!("col-rule-op-{idx}"))
                .child(op_menu(idx, row, manifest, weak.clone(), lang, cx)),
        )
        .child(cell().children(value_control(idx, row, choices, weak, lang, c, cx)))
        .child(
            widgets::bar_icon(SharedString::from(format!("col-rule-del-{idx}")))
                .on_click(cx.listener(move |this, _, _, cx| this.remove_rule_row(idx, cx)))
                .icon_tip(IconName::Close, lang.t("collection.remove_rule"))
                .flex_none(),
        )
}

fn field_menu(
    idx: usize,
    current: &RuleField,
    manifest: &Manifest,
    weak: WeakEntity<CollectionsPanel>,
    lang: Lang,
    cx: &Context<CollectionsPanel>,
) -> impl IntoElement + use<> {
    let built_in = [
        RuleField::Title,
        RuleField::Text,
        RuleField::Synopsis,
        RuleField::Notes,
        RuleField::Label,
        RuleField::Status,
        RuleField::Keywords,
        RuleField::Names,
        RuleField::Kind,
        RuleField::Characters,
        RuleField::Target,
        RuleField::Created,
        RuleField::Modified,
        RuleField::Location,
        RuleField::IncludeInExport,
    ]
    .map(|f| (f.clone(), field_label(&f, manifest, lang)));
    let custom: Vec<(RuleField, String)> =
        manifest.custom_fields.iter().map(|cf| (RuleField::Custom(cf.id.clone()), cf.name.clone())).collect();
    let id = SharedString::from(format!("col-rule-field-{idx}"));
    let current = current.clone();
    widgets::field_select(id, field_label(&current, manifest, lang), None, cx).dropdown_menu(move |mut menu, _, _| {
        let entry = |field: &RuleField, label: &str| {
            let (weak, picked) = (weak.clone(), field.clone());
            PopupMenuItem::new(label.to_string()).checked(*field == current).on_click(move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| this.set_rule_field(idx, picked.clone(), window, cx));
            })
        };
        for (field, label) in &built_in {
            menu = menu.item(entry(field, label));
        }
        if !custom.is_empty() {
            menu = menu.separator();
        }
        for (field, label) in &custom {
            menu = menu.item(entry(field, label));
        }
        menu
    })
}

fn op_menu(
    idx: usize,
    row: &RuleRow,
    manifest: &Manifest,
    weak: WeakEntity<CollectionsPanel>,
    lang: Lang,
    cx: &Context<CollectionsPanel>,
) -> impl IntoElement + use<> {
    let current = row.op;
    let ops: Vec<(RuleOp, String)> =
        valid_ops(&row.field, manifest).iter().map(|&op| (op, op_label(op, lang))).collect();
    let id = SharedString::from(format!("col-rule-op-{idx}"));
    widgets::field_select(id, op_label(current, lang), None, cx).dropdown_menu(move |mut menu, _, _| {
        for (op, label) in &ops {
            let (weak, op) = (weak.clone(), *op);
            menu = menu.item(PopupMenuItem::new(label.clone()).checked(op == current).on_click(
                move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| this.set_rule_op(idx, op, window, cx));
                },
            ));
        }
        menu
    })
}

struct ChoiceValue {
    stored: String,
    name: String,
    color: Option<Hsla>,
}

fn value_control(
    idx: usize,
    row: &RuleRow,
    choices: &Choices<'_>,
    weak: WeakEntity<CollectionsPanel>,
    lang: Lang,
    c: &Chrome,
    cx: &Context<CollectionsPanel>,
) -> Option<AnyElement> {
    let manifest = choices.manifest;
    let value = |stored: &str, name: &str, color| ChoiceValue { stored: stored.into(), name: name.into(), color };
    let items = |of: &[(ItemId, String)]| -> Vec<ChoiceValue> {
        of.iter().map(|(id, name)| value(id.as_str(), name, None)).collect()
    };
    let values: Vec<ChoiceValue> = match value_control_kind(&row.field, row.op, manifest) {
        ValueKindControl::None => return None,
        ValueKindControl::Text | ValueKindControl::Number => {
            return Some(widgets::input(&row.input).into_any_element());
        }
        ValueKindControl::Date => {
            return Some(widgets::input(&row.input).aria_label(lang.t("date.placeholder")).into_any_element());
        }
        ValueKindControl::Days => {
            let unit = lang.t("collection.days_unit");
            return Some(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(div().flex_1().min_w_0().child(widgets::input(&row.input).aria_label(unit.clone())))
                    .child(div().flex_none().ui_body().text_color(c.muted).child(unit))
                    .into_any_element(),
            );
        }
        ValueKindControl::Label => {
            manifest.labels.iter().map(|l| value(&l.id, &l.name, parse_hex(&l.color))).collect()
        }
        ValueKindControl::Status => manifest.statuses.iter().map(|s| value(&s.id, &s.name, None)).collect(),
        ValueKindControl::Keyword => {
            manifest.keywords.iter().map(|k| value(&k.id, &k.name, parse_hex(&k.color))).collect()
        }
        ValueKindControl::Kind => {
            [ItemKind::Text, ItemKind::Folder, ItemKind::Image, ItemKind::Pdf, ItemKind::Webpage]
                .into_iter()
                .map(|k| value(&util::name_of(&k), &kind_label(k, lang), None))
                .collect()
        }
        ValueKindControl::Location => items(&choices.containers),
        ValueKindControl::NamePage => items(&choices.name_pages),
        ValueKindControl::Choice(field) => manifest
            .custom_field(&field)
            .map(|cf| {
                let options = cf.kind.options().iter();
                options.map(|o| value(&o.id, &o.name, o.color.as_deref().and_then(parse_hex))).collect()
            })
            .unwrap_or_default(),
    };
    let chosen = values.iter().find(|v| v.stored == row.choice);
    let label = chosen.map_or_else(|| lang.t("collection.choose_value"), |v| v.name.trim().to_string());
    let dot = chosen.and_then(|v| v.color);
    let current = row.choice.clone();
    let id = SharedString::from(format!("col-rule-val-{idx}"));
    let menu = widgets::field_select(id, label, dot, cx).dropdown_menu(move |mut menu, _, _| {
        for ChoiceValue { stored, name, color } in &values {
            let (weak, value) = (weak.clone(), stored.clone());
            let item = PopupMenuItem::new(name.clone()).dot(*color);
            menu = menu.item(item.checked(*stored == current).on_click(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| this.set_rule_choice(idx, value.clone(), cx));
            }));
        }
        menu
    });
    Some(menu.into_any_element())
}
