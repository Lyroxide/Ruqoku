use crate::{actions::*, project::ProjectModel, scale::TypeScale, theme::chrome, widgets};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::{Context, Entity, EventEmitter, FocusHandle, Subscription, Window, div, prelude::*, px};
use ruqoku_core::project::{
    CaptureOptions, DocumentTarget, DocumentTemplate, ItemId, ItemKind, MetaChange, Place, ProjectBlueprint,
    TargetDefault, TemplateDefault,
};
use ruqoku_editor::{Translate, keymap::context::CHOOSER};

pub struct Defaults {
    project: Entity<ProjectModel>,
    id: ItemId,
    chars: Entity<InputState>,
    limit: Entity<InputState>,
    synced: TargetDefault,
    error: Option<&'static str>,
    _subs: Vec<Subscription>,
}

impl Defaults {
    pub fn new(project: Entity<ProjectModel>, id: ItemId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let chars = cx.new(|cx| InputState::new(window, cx));
        let limit = cx.new(|cx| InputState::new(window, cx));
        let mut subs = vec![cx.observe_in(&project, window, |this: &mut Self, _, window, cx| {
            this.sync(window, cx);
            cx.notify();
        })];
        for input in [&chars, &limit] {
            subs.push(cx.subscribe(input, |this: &mut Self, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.commit(cx);
                }
            }));
        }
        let mut state = Self { project, id, chars, limit, error: None, synced: TargetDefault::Inherit, _subs: subs };
        state.sync(window, cx);
        state
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(it) = self.project.read(cx).project().item(&self.id) else { return };
        if self.synced == it.defaults.target {
            return;
        }
        self.synced = it.defaults.target;
        self.error = None;
        let (chars, limit) = match self.synced {
            TargetDefault::Set(t) => (t.chars().to_string(), t.max_chars().map(|n| n.to_string()).unwrap_or_default()),
            _ => Default::default(),
        };
        self.chars.update(cx, |s, cx| s.set_value(chars, window, cx));
        self.limit.update(cx, |s, cx| s.set_value(limit, window, cx));
    }

    fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut ruqoku_core::project::DocumentDefaults)) {
        let p = self.project.read(cx).project();
        let Some(it) = p.item(&self.id) else { return };
        let mut d = it.defaults.clone();
        if d.template.key().is_some_and(|key| p.document_template(key).is_none()) {
            d.template = TemplateDefault::Set("blank".into());
        }
        edit(&mut d);
        if d != it.defaults {
            self.error = self
                .project
                .update(cx, |m, cx| {
                    m.command(cx, |p| p.set_meta(std::slice::from_ref(&self.id), MetaChange::Defaults(d)))
                })
                .err()
                .map(|e| e.key());
            cx.notify();
        }
    }

    pub(crate) fn commit(&mut self, cx: &mut Context<Self>) {
        let raw = self.chars.read(cx).value();
        let max = self.limit.read(cx).value();
        self.error = None;
        if raw.is_empty() && max.is_empty() && !matches!(self.synced, TargetDefault::Set(_)) {
            return;
        }
        let n = if raw.is_empty() { Some(0) } else { widgets::parse_count(&raw) };
        let upper = widgets::parse_count(&max);
        if n.is_none() || (!max.is_empty() && (upper.is_none() || upper < n || n == Some(0))) {
            self.error = Some("sheet.invalid");
        } else {
            let t = DocumentTarget::new(n.unwrap_or_default(), upper).map_or(TargetDefault::Off, TargetDefault::Set);
            if t != self.synced {
                self.change(cx, |d| d.target = t);
            }
        }
        cx.notify();
    }
}

impl Render for Defaults {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let Some(it) = p.item(&self.id) else { return div() };
        let sheets = p.document_templates();
        let effective = it.parent.as_ref().map(|id| p.document_defaults(id)).unwrap_or_default();
        let name = sheets
            .iter()
            .find(|t| Some(t.key.as_str()) == effective.template.key())
            .map(|t| t.name.clone())
            .unwrap_or_else(|| cx.t("template.blank"));
        let current =
            it.defaults.template.key().map(|k| sheets.iter().position(|t| t.key == k).unwrap_or(sheets.len()));
        let mut options = vec![(None, format!("{} ({name})", cx.t("sheet.inherit")))];
        options.extend(sheets.iter().enumerate().map(|(i, t)| (Some(i), t.name.clone())));
        if current == Some(sheets.len()) {
            options.push((current, cx.t("sheet.missing")));
        }
        let inherited = match effective.target {
            TargetDefault::Set(t) => Some(t),
            TargetDefault::Inherit => it
                .defaults
                .template
                .key()
                .or(effective.template.key())
                .and_then(|k| sheets.iter().find(|t| t.key == k))
                .and_then(|t| t.target()),
            TargetDefault::Off => None,
        };
        let hint = inherited.map(|t| t.chars().to_string()).unwrap_or_else(|| cx.t("sheet.none"));
        let mode = match it.defaults.target {
            TargetDefault::Inherit => 0,
            TargetDefault::Off => 1,
            TargetDefault::Set(_) => 2,
        };
        let keys: Vec<_> = sheets.into_iter().map(|t| t.key).collect();
        div()
            .pt_2()
            .flex()
            .flex_col()
            .gap_1()
            .flex_shrink_0()
            .child(widgets::section_label(cx.t("sheet.defaults"), &c))
            .child(div().debug_selector(|| "default-sheet-field".into()).child(widgets::menu_choice(
                "default-sheet",
                options,
                current,
                cx,
                move |this, i, _, cx| {
                    if i != current {
                        this.change(cx, |d| {
                            d.template =
                                i.map_or(TemplateDefault::Inherit, |idx| TemplateDefault::Set(keys[idx].clone()))
                        });
                    }
                },
            )))
            .child(div().ui_small().text_color(c.muted).child(cx.t("sheet.target_mode")))
            .child(widgets::menu_choice(
                "default-target",
                vec![
                    (0, format!("{} ({hint})", cx.t("sheet.inherit"))),
                    (1, cx.t("sheet.none")),
                    (2, cx.t("sheet.custom")),
                ],
                mode,
                cx,
                |this, i, window, cx| {
                    if i == 2 {
                        this.chars.update(cx, |s, cx| s.focus(window, cx));
                    } else {
                        this.change(cx, |d| {
                            d.target = if i == 0 { TargetDefault::Inherit } else { TargetDefault::Off }
                        });
                    }
                },
            ))
            .child(div().flex().gap_2().children(
                [(&self.chars, "inspector.target"), (&self.limit, "inspector.target_max")].map(|(input, key)| {
                    div().flex_1().min_w_0().ui_small().child(cx.t(key)).child(
                        div()
                            .debug_selector(move || format!("default-{key}").into())
                            .child(Input::new(input).small().aria_label(cx.t(key))),
                    )
                }),
            ))
            .when_some(self.error, |d, key| {
                d.child(
                    div().debug_selector(|| "default-error".into()).ui_small().text_color(c.danger).child(cx.t(key)),
                )
            })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Create,
    Document,
    Project,
}

pub struct Closed(pub Option<String>);

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Save,
    Rename,
    Duplicate,
    Delete,
}

pub struct Dialog {
    project: Entity<ProjectModel>,
    source: Option<ItemId>,
    mode: Mode,
    name: Entity<InputState>,
    description: Entity<InputState>,
    sheets: Vec<DocumentTemplate>,
    library: Vec<(ItemId, ProjectBlueprint)>,
    library_incomplete: bool,
    selected: Option<usize>,
    options: CaptureOptions,
    confirm: Option<Operation>,
    error: Option<String>,
    focus: FocusHandle,
    _enter: Subscription,
}

impl EventEmitter<Closed> for Dialog {}

impl Dialog {
    pub fn new(
        mode: Mode,
        project: Entity<ProjectModel>,
        source: Option<ItemId>,
        place: &Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let p = project.read(cx).project();
        let (sheets, library) = match mode {
            Mode::Project => (vec![], ProjectBlueprint::list(&ProjectBlueprint::library())),
            Mode::Create => (p.document_templates(), Default::default()),
            Mode::Document => (p.manifest().templates.clone(), Default::default()),
        };
        let selected = (mode == Mode::Create).then(|| {
            let default = p.default_template_at(place).unwrap_or_default();
            sheets.iter().position(|t| Some(t.key.as_str()) == default.key()).unwrap_or(0)
        });
        let initial = match mode {
            Mode::Create => sheets[selected.unwrap()].name.clone(),
            Mode::Document => source.as_ref().and_then(|id| p.item(id)).map(|it| it.title.clone()).unwrap_or_default(),
            Mode::Project => p.manifest().title.clone(),
        };
        let name = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let description = cx.new(|cx| InputState::new(window, cx));
        let focus = cx.focus_handle();
        if mode == Mode::Create {
            focus.focus(window, cx);
        } else {
            name.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        }
        let enter = cx.subscribe_in(&name, window, |this: &mut Self, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.run(this.confirm.unwrap_or(Operation::Save), w, cx);
            }
        });
        Self {
            project,
            source,
            mode,
            name,
            description,
            sheets,
            library: library.entries,
            library_incomplete: library.incomplete,
            selected,
            options: CaptureOptions::default(),
            confirm: None,
            error: None,
            focus,
            _enter: enter,
        }
    }

    fn select(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        let (name, desc) = match index {
            Some(i) if self.mode == Mode::Project => {
                (self.library[i].1.name.clone(), self.library[i].1.description.clone())
            }
            Some(i) => (self.sheets[i].name.clone(), String::new()),
            None => Default::default(),
        };
        self.name.update(cx, |s, cx| s.set_value(name, w, cx));
        self.description.update(cx, |s, cx| s.set_value(desc, w, cx));
        self.error = None;
        self.confirm = None;
        cx.notify();
    }

    fn run(&mut self, op: Operation, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Create && op == Operation::Save {
            cx.emit(Closed(self.selected.map(|i| self.sheets[i].key.clone())));
            return;
        }
        if self.selected.is_some() && matches!(op, Operation::Delete | Operation::Save) && self.confirm != Some(op) {
            self.confirm = Some(op);
            self.focus.focus(window, cx);
        } else {
            self.confirm = None;
            match self.save(op, cx) {
                Ok(key) if self.mode == Mode::Create => {
                    self.sheets = self.project.read(cx).project().document_templates();
                    let index = self.sheets.iter().position(|t| Some(&t.key) == key.as_ref()).unwrap_or(0);
                    self.select(Some(index), window, cx);
                    self.focus.focus(window, cx);
                }
                Ok(_) => cx.emit(Closed(None)),
                Err(error) => self.error = Some(error),
            }
        }
        cx.notify();
    }

    fn save(&self, op: Operation, cx: &mut Context<Self>) -> Result<Option<String>, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        let lang = cx.lang();
        let err = |e: ruqoku_core::project::StoreError| lang.t(e.key());
        if name.is_empty() && op != Operation::Delete {
            return Err(err(ruqoku_core::project::StoreError::EmptyName));
        }
        if self.mode == Mode::Project {
            let dir = ProjectBlueprint::library();
            let selected = self.selected.map(|i| &self.library[i]);
            let io = |e: std::io::Error| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    lang.t("tree.error.name_taken")
                } else {
                    lang.t(if op == Operation::Delete { "sheet.delete_failed" } else { "sheet.write_failed" })
                }
            };
            let description = self.description.read(cx).value().to_string();
            let data = match op {
                Operation::Delete => {
                    return ProjectBlueprint::delete(&dir, &selected.unwrap().0).map(|_| None).map_err(io);
                }
                Operation::Save => {
                    let m = self.project.read(cx);
                    m.project().capture_project(&name, &description, &self.options, &m.open_texts(cx)).map_err(err)?
                }
                _ => {
                    let mut data = selected.unwrap().1.clone();
                    data.name = name;
                    data.description = description;
                    data
                }
            };
            return data
                .save(&dir, selected.filter(|_| op != Operation::Duplicate).map(|s| &s.0))
                .map(|_| None)
                .map_err(io);
        }
        let selected = self.selected.map(|i| &self.sheets[i]);
        let seed = match op {
            Operation::Delete => {
                return self
                    .project
                    .update(cx, |m, cx| m.values(cx, |p| p.delete_document_template(&selected.unwrap().key)))
                    .map(|_| None)
                    .map_err(err);
            }
            Operation::Save => {
                let m = self.project.read(cx);
                let id = self
                    .source
                    .as_ref()
                    .filter(|id| m.project().is_document(id))
                    .ok_or_else(|| lang.t("sheet.document"))?;
                let doc = m.current_body(id, cx).map_err(|e| e.message(lang))?;
                m.project().capture_document(id, &doc).map_err(err)?
            }
            _ => selected.unwrap().clone(),
        };
        let replace = selected.filter(|_| op != Operation::Duplicate).map(|s| s.key.as_str());
        self.project
            .update(cx, |m, cx| m.values(cx, |p| p.save_document_template(seed, &name, replace)))
            .map(Some)
            .map_err(err)
    }

    fn capture_options(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let o = &self.options;
        let mut body = div().flex().flex_col().gap_1();
        for (key, checked) in [
            ("sheet.folders", o.folders),
            ("sheet.sheets", o.defaults),
            ("sheet.schema", o.schema),
            ("sheet.settings", o.settings),
            ("sheet.collections", o.collections),
            ("sheet.titles", o.titles),
        ] {
            if key == "sheet.collections" && !o.schema {
                continue;
            }
            body = body.child(Checkbox::new(key).checked(checked).label(cx.t(key)).on_click(cx.listener(
                move |this, v: &bool, _, cx| {
                    let o = &mut this.options;
                    match key {
                        "sheet.folders" => o.folders = *v,
                        "sheet.sheets" => o.defaults = *v,
                        "sheet.schema" => o.schema = *v,
                        "sheet.settings" => o.settings = *v,
                        "sheet.collections" => o.collections = *v,
                        _ => o.titles = *v,
                    }
                    cx.notify();
                },
            )));
        }
        body = body.child(widgets::section_label(cx.t("sheet.content"), &chrome(cx)));
        let p = self.project.read(cx).project();
        let mut list = div().id("template-folders").max_h(px(135.)).overflow_y_scroll().flex().flex_col().gap_1();
        for root in p.roots() {
            if root == p.manifest().trash {
                continue;
            }
            for id in p.subtree(&root) {
                let Some(it) = p.item(&id) else { continue };
                if !matches!(it.kind, ItemKind::Root | ItemKind::Folder) {
                    continue;
                }
                let path = p.path_titles(&id, cx.lang()).join(" / ");
                let inherited = p.ancestors(&id).any(|a| o.contents.contains(a));
                list = list.child(
                    Checkbox::new(gpui_kit::SharedString::from(id.to_string()))
                        .label(path)
                        .checked(inherited || o.contents.contains(&id))
                        .disabled(inherited)
                        .on_click(cx.listener(move |this, v: &bool, _, cx| {
                            if *v {
                                this.options.contents.insert(id.clone());
                            } else {
                                this.options.contents.remove(&id);
                            }
                            cx.notify();
                        })),
                );
            }
        }
        body.child(list)
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let project = self.mode == Mode::Project;
        let creating = self.mode == Mode::Create;
        let mut choices = vec![];
        if !creating {
            choices.push((None, cx.t("sheet.new")));
        }
        if project {
            choices.extend(self.library.iter().enumerate().map(|(i, (_, b))| (Some(i), b.name.clone())));
        } else {
            choices.extend(self.sheets.iter().enumerate().map(|(i, t)| (Some(i), t.name.clone())));
        }
        let sheet = self.selected.and_then(|i| self.sheets.get(i));
        let builtin = sheet.is_some_and(|t| t.builtin());
        let mut panel = div()
            .id("template-dialog")
            .debug_selector(|| "template-dialog".into())
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(Closed(None))))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(Closed(None))))
            .on_action(cx.listener(|this, _: &ChooserConfirm, w, cx| {
                this.run(this.confirm.unwrap_or(Operation::Save), w, cx);
            }))
            .on_action(|_: &Enter, _, _| {})
            .occlude()
            .w(px(510.))
            .max_h(window.viewport_size().height - px(100.))
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.))
            .shadow_lg()
            .ui_body()
            .child(widgets::section_label(
                cx.t(match self.mode {
                    Mode::Project => "sheet.save_project",
                    Mode::Create => "sheet.create",
                    Mode::Document => "sheet.save_doc",
                }),
                &c,
            ))
            .child(div().debug_selector(|| "template-picker".into()).child(widgets::menu_choice(
                "pick-template",
                choices,
                self.selected,
                cx,
                |this, i, w, cx| this.select(i, w, cx),
            )));
        if let Some(t) = sheet {
            let preview = t.preview();
            if !preview.is_empty() {
                panel = panel
                    .child(div().id("sheet-preview").max_h(px(165.)).overflow_y_scroll().ui_small().child(preview));
            }
        }
        panel = panel.child(div().ui_small().text_color(c.muted).child(cx.t("sheet.name"))).child(
            div()
                .debug_selector(|| "sheet-name".into())
                .child(Input::new(&self.name).small().aria_label(cx.t("sheet.name"))),
        );
        if project {
            panel = panel
                .child(div().ui_small().text_color(c.muted).child(cx.t("sheet.description")))
                .child(Input::new(&self.description).small().aria_label(cx.t("sheet.description")))
                .child(self.capture_options(cx));
        }
        if self.selected.is_some() {
            let mut ops = div().flex().gap_2();
            for (op, key) in [
                (Operation::Rename, "sheet.rename"),
                (Operation::Duplicate, "sheet.duplicate"),
                (Operation::Delete, "sheet.delete"),
            ] {
                if builtin && op != Operation::Duplicate {
                    continue;
                }
                ops = ops.child(
                    widgets::button(key)
                        .debug_selector(move || key.into())
                        .small()
                        .outline()
                        .label(cx.t(key))
                        .on_click(cx.listener(move |this, _, w, cx| this.run(op, w, cx))),
                );
            }
            panel = panel.child(ops);
        }
        if self.library_incomplete {
            panel = panel.child(div().ui_small().text_color(c.danger).child(cx.t("sheet.unreadable")));
        }
        if let Some(e) = &self.error {
            panel = panel.child(div().ui_small().text_color(c.danger).child(e.clone()));
        }
        let action = self.confirm.unwrap_or(Operation::Save);
        if self.confirm.is_some() {
            panel = panel.child(div().text_color(c.danger).child(cx.t(if action == Operation::Delete {
                if project { "sheet.confirm_project" } else { "sheet.confirm_delete" }
            } else {
                "sheet.confirm_update"
            })));
        }
        let label = if action == Operation::Delete {
            "sheet.delete"
        } else if creating {
            "sheet.use"
        } else if self.selected.is_some() {
            "sheet.update"
        } else {
            "sheet.save"
        };
        panel = panel.child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    widgets::button("cancel-template")
                        .ghost()
                        .label(cx.t("common.cancel"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed(None)))),
                )
                .child(
                    widgets::button("commit-template")
                        .primary()
                        .label(cx.t(label))
                        .on_click(cx.listener(move |this, _, w, cx| this.run(action, w, cx))),
                ),
        );
        widgets::modal(
            "templates-backdrop",
            widgets::MODAL_TOP,
            true,
            false,
            cx.listener(|_, _, _, cx| cx.emit(Closed(None))),
            panel,
        )
    }
}
