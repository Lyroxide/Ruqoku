use crate::widgets::{self, Named};
use crate::{
    actions::*,
    project::ProjectModel,
    scale::{self, TypeScale},
    theme::{Chrome, chrome},
};
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::component::{Disableable, Icon};
use gpui_kit::{
    AnyElement, Context, Div, Entity, EventEmitter, FocusHandle, Role, SharedString, Subscription, Window, div,
    prelude::*, px,
};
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
                            .child(crate::widgets::input(input).aria_label(cx.t(key))),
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

/// How many lines of the document the dialog shows when it is saved as a
/// template.
const PREVIEW_LINES: usize = 60;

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
    /// An operation begun with its button, which waits for a name or for a
    /// yes.
    pending: Option<Operation>,
    /// Whether the document being saved was called for from the list of
    /// templates to make a document from, which it goes back to.
    returns: bool,
    /// The first lines of the document being saved.
    text: String,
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
                this.run(this.pending.unwrap_or(Operation::Save), w, cx);
            }
        });
        let mut this = Self {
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
            pending: None,
            returns: false,
            text: String::new(),
            error: None,
            focus,
            _enter: enter,
        };
        if mode == Mode::Document {
            this.text = this.source_text(cx);
        }
        this
    }

    /// Whether the list starts with a place for a new template.
    fn makes_new(&self) -> bool {
        self.mode != Mode::Create
    }

    fn count(&self) -> usize {
        if self.mode == Mode::Project { self.library.len() } else { self.sheets.len() }
    }

    fn select(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        let (name, desc) = match index {
            Some(i) if self.mode == Mode::Project => {
                (self.library[i].1.name.clone(), self.library[i].1.description.clone())
            }
            Some(i) => (self.sheets[i].name.clone(), String::new()),
            None => (self.title(cx), String::new()),
        };
        self.name.update(cx, |s, cx| s.set_value(name, w, cx));
        self.description.update(cx, |s, cx| s.set_value(desc, w, cx));
        self.error = None;
        self.pending = None;
        cx.notify();
    }

    fn step(&mut self, down: bool, w: &mut Window, cx: &mut Context<Self>) {
        // The place for a new one comes before the others.
        let first = usize::from(self.makes_new());
        let n = first + self.count();
        if n == 0 {
            return;
        }
        let at = self.selected.map_or(0, |i| i + first);
        let next = if down { (at + 1) % n } else { (at + n - 1) % n };
        self.select(next.checked_sub(first), w, cx);
    }

    /// The name to type first, chosen whole so that typing replaces it.
    fn ask_name(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |s, cx| {
            if let Some(name) = name {
                s.set_value(name, window, cx);
            }
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    /// From the list of templates to saving the document in hand as one.
    fn save_as_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Document;
        self.returns = true;
        self.sheets = self.project.read(cx).project().manifest().templates.clone();
        self.text = self.source_text(cx);
        self.select(None, window, cx);
        self.ask_name(None, window, cx);
    }

    /// Back to the list, at the template of `key`.
    fn return_to_list(&mut self, key: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Create;
        self.returns = false;
        self.sheets = self.project.read(cx).project().document_templates();
        let index = self.sheets.iter().position(|t| Some(t.key.as_str()) == key).unwrap_or(0);
        self.select(Some(index), window, cx);
        self.focus.focus(window, cx);
    }

    /// The name of what is being saved.
    fn title(&self, cx: &Context<Self>) -> String {
        let p = self.project.read(cx).project();
        if self.mode == Mode::Project {
            return p.manifest().title.clone();
        }
        self.source.as_ref().and_then(|id| p.item(id)).map(|it| it.title.clone()).unwrap_or_default()
    }

    /// The first lines of the document being saved.
    fn source_text(&self, cx: &Context<Self>) -> String {
        let body = self.source_document(cx).and_then(|id| self.project.read(cx).current_body(id, cx).ok());
        let text = body.map(|doc| doc.plain_text()).unwrap_or_default();
        text.lines().take(PREVIEW_LINES).collect::<Vec<_>>().join("\n")
    }

    /// The document that can be saved as a template.
    fn source_document(&self, cx: &Context<Self>) -> Option<&ItemId> {
        self.source.as_ref().filter(|id| self.project.read(cx).project().is_document(id))
    }

    /// Escape and Cancel take back an operation that waits for an answer, and
    /// close the dialog when there is none.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            self.select(self.selected, window, cx);
            self.focus.focus(window, cx);
        } else if self.returns {
            self.return_to_list(None, window, cx);
        } else {
            cx.emit(Closed(None));
        }
    }

    fn run(&mut self, op: Operation, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Create && op == Operation::Save {
            cx.emit(Closed(self.selected.map(|i| self.sheets[i].key.clone())));
            return;
        }
        let begun = self.pending == Some(op);
        let naming = matches!(op, Operation::Rename | Operation::Duplicate);
        if self.selected.is_some() && !begun && !naming {
            self.pending = Some(op);
            self.focus.focus(window, cx);
        } else if self.mode == Mode::Create && !begun {
            // Its name is asked for only now; elsewhere it is always in view.
            self.pending = Some(op);
            self.error = None;
            let copy = self.name.read(cx).value().to_string();
            let copy = (op == Operation::Duplicate).then(|| cx.t_args("tree.copy_title", &[("title", &copy)]));
            self.ask_name(copy, window, cx);
        } else {
            match self.save(op, cx) {
                Ok(key) if self.mode == Mode::Create || self.returns => {
                    self.return_to_list(key.as_deref(), window, cx);
                }
                Ok(_) => cx.emit(Closed(None)),
                Err(error) => {
                    self.error = Some(error);
                    // A name can be mended where it is; a yes is asked again.
                    self.pending = self.pending.filter(|_| naming);
                }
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
        let mut body = div().flex().flex_col().gap(px(6.0)).pt(px(5.0));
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
        let c = chrome(cx);
        body = body.child(widgets::section_label(cx.t("sheet.content"), &c).pt(px(8.0)));
        let p = self.project.read(cx).project();
        let mut list = div()
            .id("template-folders")
            .max_h(px(150.0))
            .overflow_y_scroll()
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(widgets::CONTROL_RADIUS))
            .border_1()
            .border_color(c.border_faint)
            .bg(c.well)
            .flex()
            .flex_col()
            .gap(px(6.0));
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

/// What stands before a template's name.
fn icon_of(sheet: &DocumentTemplate) -> AssetIcon {
    match sheet.key.as_str() {
        "blank" => AssetIcon::File,
        "character" => AssetIcon::User,
        "location" => AssetIcon::MapPin,
        "beats" => AssetIcon::ListOrdered,
        _ => AssetIcon::FileText,
    }
}

impl Dialog {
    fn row(&self, at: Option<usize>, icon: AssetIcon, name: String, c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let chosen = self.selected == at;
        let ink = if chosen { c.chosen() } else { c.clone() };
        let id: SharedString = at.map_or("template-new".into(), |i| format!("template-{i}").into());
        let selector = id.to_string();
        div()
            .id(id)
            .debug_selector(move || selector)
            .role(Role::ListBoxOption)
            .aria_label(name.clone())
            .aria_selected(chosen)
            .h(px(widgets::LIST_ROW))
            .flex_none()
            .px(px(5.0))
            .rounded(px(widgets::CONTROL_RADIUS))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .text_color(ink.fg)
            .map(|d| if chosen { d.bg(c.selected) } else { d.hover(|d| d.bg(c.hover)) })
            .child(Icon::from(icon).size(scale::ICON).flex_none().text_color(ink.muted))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .on_click(cx.listener(move |this, _, w, cx| {
                if this.selected != at {
                    this.select(at, w, cx);
                }
            }))
            .into_any_element()
    }

    /// The templates, the app's own above the writer's.
    fn list(&self, c: &Chrome, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mut rows: Vec<AnyElement> = Vec::new();
        if self.makes_new() {
            rows.push(self.row(None, AssetIcon::Plus, cx.t("sheet.new"), c, cx));
        }
        let own: Vec<AnyElement> = if self.mode == Mode::Project {
            let named = self.library.iter().enumerate();
            named.map(|(i, (_, b))| self.row(Some(i), AssetIcon::BookOpen, b.name.clone(), c, cx)).collect()
        } else {
            let mut own = Vec::new();
            for (i, t) in self.sheets.iter().enumerate() {
                let row = self.row(Some(i), icon_of(t), t.name.clone(), c, cx);
                if t.builtin() { rows.push(row) } else { own.push(row) }
            }
            own
        };
        let adds = (self.mode == Mode::Create && self.source_document(cx).is_some()).then(|| {
            widgets::button("template-add")
                .debug_selector(|| "template-add".into())
                .ghost()
                .icon(AssetIcon::Plus)
                .named(cx.t("sheet.new"))
                .self_start()
                .text_color(c.muted)
                .px(px(5.0))
                .on_click(cx.listener(|this, _, w, cx| this.save_as_new(w, cx)))
        });
        let heading = (!own.is_empty() || adds.is_some())
            .then(|| widgets::section_label(cx.t("sheet.library"), c).pt(px(10.0)).pb(px(4.0)));
        div()
            .id("template-list")
            .debug_selector(|| "template-list".into())
            .role(Role::ListBox)
            .aria_label(cx.t("sheet.library"))
            .w(px(240.0))
            .flex_none()
            .flex()
            .flex_col()
            .children(rows)
            .children(heading)
            .children(own)
            .children(adds)
    }

    /// The text a new document starts with, or that of the one being saved.
    fn preview(&self) -> String {
        self.selected.and_then(|i| self.sheets.get(i)).map_or_else(|| self.text.clone(), |sheet| sheet.preview())
    }

    /// The buttons that work on the chosen template, at the footer's start.
    fn operations(&self, cx: &Context<Self>) -> Div {
        let builtin = self.selected.and_then(|i| self.sheets.get(i)).is_some_and(|t| t.builtin());
        let ops = [
            (Operation::Duplicate, "sheet.duplicate"),
            (Operation::Rename, "sheet.rename"),
            (Operation::Delete, "sheet.delete"),
        ];
        let ops = ops.into_iter().filter(|(op, _)| {
            self.selected.is_some() && self.pending.is_none() && (!builtin || *op == Operation::Duplicate)
        });
        div().flex_1().min_w_0().flex().flex_wrap().gap_2().children(ops.map(|(op, key)| {
            widgets::button(key)
                .debug_selector(move || key.into())
                .named(cx.t(key))
                .on_click(cx.listener(move |this, _, w, cx| this.run(op, w, cx)))
        }))
    }
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let project = self.mode == Mode::Project;
        let creating = self.mode == Mode::Create;
        let naming = matches!(self.pending, Some(Operation::Rename | Operation::Duplicate));
        let field = |id: &'static str, key: &str, input: &Entity<InputState>| {
            let name = cx.t(key);
            let input = widgets::input(input).aria_label(name.clone());
            widgets::field_row(name, input, &c).debug_selector(move || id.into())
        };
        let mut form = div().flex_1().min_w_0().flex().flex_col().gap(px(9.0));
        if !creating || naming {
            form = form.child(field("sheet-name", "sheet.name", &self.name));
        }
        if project {
            form = form
                .child(field("sheet-description", "sheet.description", &self.description))
                .child(self.capture_options(cx));
        } else {
            form = form.child(
                widgets::sample(&c, cx)
                    .id("sheet-preview")
                    .debug_selector(|| "sheet-preview".into())
                    .h(px(if creating && !naming { 320.0 } else { 279.0 }))
                    .overflow_y_scroll()
                    .child(self.preview()),
            );
        }
        let action = self.pending.unwrap_or(Operation::Save);
        let asks = match action {
            Operation::Delete if project => Some("sheet.confirm_project"),
            Operation::Delete => Some("sheet.confirm_delete"),
            Operation::Save if self.pending.is_some() => Some("sheet.confirm_update"),
            _ => None,
        };
        let label = match action {
            Operation::Delete => "sheet.delete",
            Operation::Rename => "sheet.rename",
            Operation::Duplicate => "sheet.duplicate",
            Operation::Save if creating => "sheet.use",
            Operation::Save if self.selected.is_some() => "sheet.update",
            Operation::Save => "sheet.save",
        };
        let wrong = self.error.clone().or_else(|| self.library_incomplete.then(|| cx.t("sheet.unreadable")));
        let wrong = wrong.map(|e| {
            widgets::readout("template-error", e, true)
                .debug_selector(|| "template-error".into())
                .flex_none()
                .px(px(20.0))
                .pb(px(12.0))
                .line_height(px(22.0))
                .text_color(c.danger)
        });
        let title = cx.t(match self.mode {
            Mode::Project => "sheet.save_project",
            Mode::Create => "sheet.create",
            Mode::Document => "sheet.save_doc",
        });
        let commit = widgets::button("commit-template")
            .debug_selector(|| "commit-template".into())
            .map(|b| if action == Operation::Delete { b.danger() } else { b.primary() })
            .named(cx.t(label))
            .on_click(cx.listener(move |this, _, w, cx| this.run(action, w, cx)));
        let cancel = widgets::button("cancel-template")
            .debug_selector(|| "cancel-template".into())
            .named(cx.t("common.cancel"))
            .on_click(cx.listener(|this, _, w, cx| this.cancel(w, cx)));
        let footer = match asks {
            Some(key) => widgets::footer(&c, cx.t(key), true, cancel, commit),
            None => widgets::footer_bar(&c).child(self.operations(cx)).child(cancel).child(commit),
        };
        let name = title.trim_end_matches('…').to_string();
        let panel = widgets::dialog("template-dialog", name, widgets::DIALOG_WIDE, &c)
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserUp, w, cx| this.step(false, w, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, w, cx| this.step(true, w, cx)))
            .on_action(cx.listener(|this, _: &ChooserCancel, w, cx| this.cancel(w, cx)))
            .on_action(cx.listener(|this, _: &Escape, w, cx| this.cancel(w, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirm, w, cx| {
                // A button that has the keyboard answers Enter itself.
                if this.focus.is_focused(w) {
                    this.run(this.pending.unwrap_or(Operation::Save), w, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(|_: &Enter, _, _| {})
            .child(widgets::header(
                &c,
                title,
                widgets::close_button("template-close", cx, cx.listener(|_, _, _, cx| cx.emit(Closed(None)))),
                cx,
            ))
            .child(
                widgets::dialog_body("template-body")
                    .child(div().flex().items_start().gap(px(20.0)).child(self.list(&c, cx)).child(form)),
            )
            .children(wrong)
            .child(footer);
        widgets::centred_modal("templates-backdrop", cx.listener(|_, _, _, cx| cx.emit(Closed(None))), panel)
    }
}
