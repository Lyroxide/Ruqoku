use std::cell::Cell;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Global, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Toggled, WeakEntity, Window, div, point, prelude::*, px, rgb,
};

use ruqoku_core::doc::ExplicitMark;
use ruqoku_core::font::FamilyId;
use ruqoku_core::fuzzy;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{CustomFieldType, WritingMode};
use ruqoku_core::save_queue::{Folder, SaveQueue};
use ruqoku_core::settings::{
    Accent, AppSettings, AssistSettings, BoundaryStyle, CardLabel, DAY_START_HOUR, GridDirection, ModeAppearance,
    Palette, READING_SPEED, SNAPSHOT_LIMIT, TabInserts, Tcy, ThemeChoice, TreeBadge, TreeLabel, paths,
};
use ruqoku_core::targets::{ProjectTargets, SessionTarget, Weekday, WeekdaySet};
use ruqoku_core::text::Strictness;
use ruqoku_core::timestamp;
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_editor::keymap::context::SETTINGS;
use ruqoku_text::{
    FaceInfo, IssueSeverity, SystemFontEntry, faces_in_file, import_font_file, remove_imported_family,
};

use crate::actions::*;
use crate::custom_field_settings::CustomFieldSettings;
use crate::fonts_ui::{self, SystemCatalogue};
use crate::project::ProjectModel;
use crate::scale::{self, TypeScale};
use crate::shortcuts::ShortcutEditor;
use crate::theme::{Chrome, chrome};
use crate::value_settings::ValueSettings;
use crate::widgets::{self, IconButton, KeyTipped};

mod about;
mod presets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    General,
    Editor,
    Writing,
    Views,
    Targets,
    Focus,
    Keyboard,
    Project,
}

impl Category {
    const ALL: [Category; 8] = [
        Category::General,
        Category::Editor,
        Category::Writing,
        Category::Views,
        Category::Targets,
        Category::Focus,
        Category::Keyboard,
        Category::Project,
    ];

    fn key(self) -> &'static str {
        match self {
            Category::General => "settings.general",
            Category::Editor => "settings.editor",
            Category::Writing => "settings.writing",
            Category::Views => "settings.views",
            Category::Targets => "settings.targets",
            Category::Focus => "settings.focus",
            Category::Keyboard => "settings.keyboard",
            Category::Project => "settings.project",
        }
    }

    fn icon(self) -> Icon {
        use gpui_kit::assets::IconName as Lucide;
        match self {
            Category::General => IconName::Settings2.into(),
            Category::Editor => Lucide::Type.into(),
            Category::Writing => Lucide::PenLine.into(),
            Category::Views => Lucide::LayoutGrid.into(),
            Category::Targets => Lucide::Target.into(),
            Category::Focus => Lucide::Focus.into(),
            Category::Keyboard => Lucide::Keyboard.into(),
            Category::Project => IconName::BookOpen.into(),
        }
    }

    fn is_app_setting(self) -> bool {
        !matches!(self, Category::Keyboard | Category::Project)
    }

    /// The tab `by` places along the bar from this one, wrapping at its ends.
    fn step(self, by: isize) -> Category {
        let n = Category::ALL.len() as isize;
        let at = Category::ALL.iter().position(|&k| k == self).unwrap_or(0) as isize;
        Category::ALL[(at + by).rem_euclid(n) as usize]
    }
}

/// Whose font a font picker chooses.
#[derive(Clone)]
enum FontTarget {
    Mode(WritingMode),
    /// A focus-mode preset's, which can be the editor's.
    Preset(String),
}

/// One row of a group, and the words a search finds it by.
struct Entry {
    terms: Vec<String>,
    element: AnyElement,
}

/// Settings that belong together, under one title and on one card. A
/// group that isn't a card draws itself: a notice over the cards, or an
/// editor with titles and cards of its own.
struct Group {
    title: Option<&'static str>,
    entries: Vec<Entry>,
    card: bool,
    /// An unseen element over the title, which finds where the group stands.
    marker: Option<AnyElement>,
}

impl Group {
    fn titled(title: &'static str, entries: Vec<Entry>) -> Self {
        Group { title: Some(title), entries, card: true, marker: None }
    }

    fn untitled(entries: Vec<Entry>) -> Self {
        Group { title: None, entries, card: true, marker: None }
    }

    fn bare(entry: Entry) -> Self {
        Group { title: None, entries: vec![entry], card: false, marker: None }
    }

    fn marked(mut self, marker: AnyElement) -> Self {
        self.marker = Some(marker);
        self
    }
}

fn terms_of(keys: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(keys.len() * Lang::ALL.len());
    for k in keys {
        for l in Lang::ALL {
            out.push(l.t(k));
        }
    }
    out
}

fn matches_terms(q: &str, terms: &[String]) -> bool {
    let q = q.trim();
    q.is_empty() || terms.iter().any(|t| fuzzy::contains(q, t))
}

/// The groups that answer `q`: a group whose title matches keeps every
/// row, any other keeps the rows that match, and a group left with no
/// rows goes.
fn filter_groups(groups: Vec<Group>, q: &str) -> Vec<Group> {
    if q.trim().is_empty() {
        return groups;
    }
    groups
        .into_iter()
        .filter_map(|mut g| {
            if !g.title.is_some_and(|t| matches_terms(q, &terms_of(&[t]))) {
                g.entries.retain(|e| matches_terms(q, &e.terms));
            }
            (!g.entries.is_empty()).then_some(g)
        })
        .collect()
}

fn f32_changed(a: f32, b: f32) -> bool {
    (a - b).abs() > 1e-4
}

#[derive(Clone, Copy)]
enum ProjectField {
    Title,
    Author,
    Separator,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionTargetMode {
    None,
    Fixed,
    Daily,
}

struct PendingCollection {
    path: PathBuf,
    file_name: String,
    faces: Vec<(FaceInfo, bool)>,
}

pub enum SettingsEvent {
    Close,
    AppSettingsChanged,
    Notice(String, bool),
}

pub struct SettingsPage {
    focus: FocusHandle,
    category: Category,
    mode: WritingMode,
    project: Option<WeakEntity<ProjectModel>>,
    search: Entity<InputState>,
    /// The body's scroll, which goes back to the top for another tab or
    /// another search.
    scroll: ScrollHandle,
    /// Whether the next frame scrolls the body to General ▸ About.
    reveal_about: Rc<Cell<bool>>,
    font_search: Entity<InputState>,
    preset_font_search: Entity<InputState>,
    /// The focus-mode preset shown; `None`: the default one.
    preset: Option<String>,
    preset_editor: Option<presets::PresetEditor>,
    preset_error: Option<String>,
    preset_list: FocusHandle,
    /// The writing mode of the active pane, which a preset's "Same as
    /// editor" follows.
    pane_mode: Option<WritingMode>,
    show_all_system_fonts: bool,
    font_validation: Option<(String, Vec<(IssueSeverity, String)>)>,
    font_notice: Option<(String, bool)>,
    pending_collection: Option<PendingCollection>,
    fonts_dir_override: Option<PathBuf>,
    pairs: Entity<InputState>,
    closing: Entity<InputState>,
    proj_pairs: Option<Entity<InputState>>,
    proj_closing: Option<Entity<InputState>>,
    title: Option<Entity<InputState>>,
    author: Option<Entity<InputState>>,
    separator: Option<Entity<InputState>>,
    ms_target: Option<Entity<InputState>>,
    deadline: Option<Entity<InputState>>,
    deadline_invalid: bool,
    session_fixed: Option<Entity<InputState>>,
    values: Option<Entity<ValueSettings>>,
    custom_fields: Option<Entity<CustomFieldSettings>>,
    shortcuts: Entity<ShortcutEditor>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsPage {}

impl Focusable for SettingsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub struct AppFiles {
    pub queue: Arc<SaveQueue>,
    pub settings: SettingsFile,
    pub keymap: PathBuf,
}

pub enum SettingsFile {
    Writable(PathBuf),
    Unreadable { path: PathBuf, error: String },
}

impl AppFiles {
    pub fn load(settings: PathBuf, keymap: PathBuf) -> (AppFiles, AppSettings) {
        let (values, err) = AppSettings::load_from(&settings);
        let settings = match err {
            None => SettingsFile::Writable(settings),
            Some(e) => {
                tracing::warn!(error = %e, "settings could not be read; using defaults");
                SettingsFile::Unreadable { path: settings, error: e.to_string().trim_end().to_string() }
            }
        };
        (AppFiles { queue: Arc::new(SaveQueue::new()), settings, keymap }, values)
    }
}

impl Global for AppFiles {}

pub fn update_settings(cx: &mut App, f: impl FnOnce(&mut AppSettings)) {
    cx.global_mut::<EditorConfig>().update_settings(f);
    let files = cx.global::<AppFiles>();
    if let SettingsFile::Writable(path) = &files.settings {
        match cx.global::<EditorConfig>().settings().to_toml() {
            Ok(s) => files.queue.write_now(path, Folder::Create, s.into_bytes()),
            Err(e) => tracing::error!(error = %e, "could not save settings"),
        }
    }
    cx.refresh_windows();
}

fn modes(lang: Lang) -> Vec<(WritingMode, String)> {
    vec![(WritingMode::Vertical, lang.t("mode.vertical")), (WritingMode::Horizontal, lang.t("mode.horizontal"))]
}

impl SettingsPage {
    pub fn new(project: Option<WeakEntity<ProjectModel>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = cx.global::<EditorConfig>().settings().clone();
        let search = cx.new(|cx| InputState::new(window, cx));
        let font_search = cx.new(|cx| InputState::new(window, cx));
        let preset_font_search = cx.new(|cx| InputState::new(window, cx));
        let pairs = cx.new(|cx| InputState::new(window, cx).default_value(s.assists.pairs.clone()));
        let closing = cx.new(|cx| InputState::new(window, cx).default_value(s.assists.warn_closing.clone()));
        let mut subs = vec![
            widgets::placeholder(&search, "settings.search", window, cx),
            cx.subscribe(&search, |this: &mut Self, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.scroll.set_offset(point(px(0.0), px(0.0)));
                    cx.notify();
                }
            }),
            widgets::placeholder(&font_search, "fonts.search_placeholder", window, cx),
            cx.subscribe(&font_search, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            widgets::placeholder(&preset_font_search, "fonts.search_placeholder", window, cx),
            cx.subscribe(&preset_font_search, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            fonts_ui::observe_catalogue(cx),
            cx.observe_global::<crate::updates::UpdateCheck>(|_, cx| cx.notify()),
        ];
        subs.push(cx.subscribe(&pairs, |this: &mut Self, i, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let v = i.read(cx).value().to_string();
                if v.chars().count() % 2 == 0 {
                    update_settings(cx, |s| s.assists.pairs = v);
                    this.changed(cx);
                }
            }
        }));
        subs.push(cx.subscribe(&closing, |this: &mut Self, i, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let v = i.read(cx).value().to_string();
                update_settings(cx, |s| s.assists.warn_closing = v);
                this.changed(cx);
            }
        }));
        let (mut title, mut author, mut separator, mut values, mut custom_fields) = (None, None, None, None, None);
        let (mut proj_pairs, mut proj_closing) = (None, None);
        let (mut ms_target, mut deadline, mut session_fixed) = (None, None, None);
        if let Some(p) = project.as_ref().and_then(|p| p.upgrade()) {
            let m = p.read(cx).project().manifest().clone();
            let pa = p.read(cx).effective_assists(cx);
            let t = cx.new(|cx| InputState::new(window, cx).default_value(m.title.clone()));
            let a = cx.new(|cx| InputState::new(window, cx).default_value(m.author.clone()));
            let sep =
                cx.new(|cx| InputState::new(window, cx).placeholder("＊＊＊").default_value(m.separator_line.clone()));
            for (input, field) in [
                (&t, ProjectField::Title),
                (&a, ProjectField::Author),
                (&sep, ProjectField::Separator),
            ] {
                subs.push(cx.subscribe(input, move |this: &mut Self, i, ev: &InputEvent, cx| {
                    if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.commit_field(field, &i, cx);
                    }
                }));
            }
            let ms_val = m.targets.manuscript.map(|n| n.get().to_string()).unwrap_or_default();
            let ms_in = cx.new(|cx| InputState::new(window, cx).default_value(ms_val));
            subs.push(widgets::placeholder(&ms_in, "target.chars_placeholder", window, cx));
            subs.push(cx.subscribe(&ms_in, |this: &mut Self, i, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.commit_ms_target(&i, cx);
                }
            }));
            let dl_val = m.targets.deadline.map(timestamp::format_day).unwrap_or_default();
            let dl_in = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD").default_value(dl_val));
            subs.push(cx.subscribe(&dl_in, |this: &mut Self, i, ev: &InputEvent, cx| match ev {
                InputEvent::Change => {
                    let raw = i.read(cx).value().trim().to_string();
                    this.deadline_invalid = !raw.is_empty() && timestamp::parse_day(&raw).is_none();
                    cx.notify();
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.commit_deadline(&i, cx),
                _ => {}
            }));
            let sf_val = match m.targets.session {
                Some(SessionTarget::Fixed(n)) => n.get().to_string(),
                _ => String::new(),
            };
            let sf_in = cx.new(|cx| InputState::new(window, cx).default_value(sf_val));
            subs.push(widgets::placeholder(&sf_in, "target.chars_placeholder", window, cx));
            subs.push(cx.subscribe(&sf_in, |this: &mut Self, i, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.commit_session_fixed(&i, cx);
                }
            }));
            let pp = cx.new(|cx| InputState::new(window, cx).default_value(pa.pairs.clone()));
            let pc = cx.new(|cx| InputState::new(window, cx).default_value(pa.warn_closing.clone()));
            subs.push(cx.subscribe(&pp, |this: &mut Self, i, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let Some(p) = this.project.as_ref().and_then(|p| p.upgrade()) else { return };
                    if p.read(cx).project().manifest().use_app_assists {
                        return;
                    }
                    let v = i.read(cx).value().to_string();
                    if v.chars().count() % 2 == 0 {
                        this.update_project_assists(cx, |a| a.pairs = v);
                    }
                }
            }));
            subs.push(cx.subscribe(&pc, |this: &mut Self, i, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    let Some(p) = this.project.as_ref().and_then(|p| p.upgrade()) else { return };
                    if p.read(cx).project().manifest().use_app_assists {
                        return;
                    }
                    let v = i.read(cx).value().to_string();
                    this.update_project_assists(cx, |a| a.warn_closing = v);
                }
            }));
            title = Some(t);
            author = Some(a);
            separator = Some(sep);
            ms_target = Some(ms_in);
            deadline = Some(dl_in);
            session_fixed = Some(sf_in);
            values = Some(cx.new(|cx| ValueSettings::new(&p, window, cx)));
            custom_fields = Some(cx.new(|cx| CustomFieldSettings::new(&p, window, cx)));
            proj_pairs = Some(pp);
            proj_closing = Some(pc);
        }
        SettingsPage {
            focus: cx.focus_handle(),
            category: Category::General,
            mode: WritingMode::Vertical,
            project,
            search,
            scroll: ScrollHandle::new(),
            reveal_about: Rc::default(),
            font_search,
            preset_font_search,
            preset: None,
            preset_editor: None,
            preset_error: None,
            preset_list: cx.focus_handle().tab_stop(true),
            pane_mode: None,
            show_all_system_fonts: false,
            font_validation: None,
            font_notice: None,
            pending_collection: None,
            fonts_dir_override: None,
            pairs,
            closing,
            proj_pairs,
            proj_closing,
            title,
            author,
            separator,
            ms_target,
            deadline,
            deadline_invalid: false,
            session_fixed,
            values,
            custom_fields,
            shortcuts: cx.new(|cx| ShortcutEditor::new(window, cx)),
            _subs: subs,
        }
    }

    fn commit_field(&mut self, field: ProjectField, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        let raw = input.read(cx).value().to_string();
        let v = raw.trim().to_string();
        let m = p.read(cx).project().manifest();
        let now = match field {
            ProjectField::Title => &m.title,
            ProjectField::Author => &m.author,
            ProjectField::Separator => &m.separator_line,
        };
        if *now == raw || *now == v || (matches!(field, ProjectField::Title) && v.is_empty()) {
            return;
        }
        self.update_project(cx, |m| match field {
            ProjectField::Title => m.title = v,
            ProjectField::Author => m.author = v,
            ProjectField::Separator => m.separator_line = v,
        });
    }

    fn update_project_targets(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ProjectTargets)) {
        if let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) {
            p.update(cx, |p, cx| p.update_targets(cx, f));
            cx.notify();
        }
    }

    fn commit_ms_target(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        let raw = input.read(cx).value().trim().to_string();
        let next = if raw.is_empty() {
            Some(None)
        } else {
            widgets::parse_count(&raw).map(NonZeroUsize::new)
        };
        if let Some(val) = next
            && p.read(cx).project().manifest().targets.manuscript != val
        {
            self.update_project_targets(cx, |t| t.manuscript = val);
        }
    }

    fn commit_deadline(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        let raw = input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.deadline_invalid = false;
            if p.read(cx).project().manifest().targets.deadline.is_some() {
                self.update_project_targets(cx, |t| t.deadline = None);
            }
            cx.notify();
            return;
        }
        match timestamp::parse_day(&raw) {
            Some(day) => {
                self.deadline_invalid = false;
                if p.read(cx).project().manifest().targets.deadline != Some(day) {
                    self.update_project_targets(cx, |t| t.deadline = Some(day));
                }
                cx.notify();
            }
            None => {
                self.deadline_invalid = true;
                cx.notify();
            }
        }
    }

    fn commit_session_fixed(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        if !matches!(p.read(cx).project().manifest().targets.session, Some(SessionTarget::Fixed(_))) {
            return;
        }
        let raw = input.read(cx).value().trim().to_string();
        let next = if raw.is_empty() {
            Some(None)
        } else {
            widgets::parse_count(&raw).map(SessionTarget::fixed)
        };
        if let Some(val) = next
            && p.read(cx).project().manifest().targets.session != val
        {
            self.update_project_targets(cx, |t| t.session = val);
        }
    }

    pub fn commit_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = [
            (ProjectField::Title, self.title.clone()),
            (ProjectField::Author, self.author.clone()),
            (ProjectField::Separator, self.separator.clone()),
        ];
        for (field, input) in fields {
            if let Some(input) = input {
                self.commit_field(field, &input, cx);
            }
        }
        if let Some(i) = self.ms_target.clone() {
            self.commit_ms_target(&i, cx);
        }
        if let Some(i) = self.deadline.clone() {
            self.commit_deadline(&i, cx);
        }
        if let Some(i) = self.session_fixed.clone() {
            self.commit_session_fixed(&i, cx);
        }
        if let Some(v) = &self.values {
            v.update(cx, |v, cx| v.commit_all(window, cx));
        }
        if let Some(cf) = &self.custom_fields {
            cf.update(cx, |cf, cx| cf.commit_all(window, cx));
        }
        self.commit_preset_name(window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pending(window, cx);
        cx.emit(SettingsEvent::Close);
    }

    pub fn values(&self) -> Option<&Entity<ValueSettings>> {
        self.values.as_ref()
    }

    pub fn custom_fields(&self) -> Option<&Entity<CustomFieldSettings>> {
        self.custom_fields.as_ref()
    }

    pub fn category(&self) -> Category {
        self.category
    }

    pub fn set_category(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        self.show(category, window, cx);
    }

    pub fn show_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::Project, window, cx);
    }

    pub fn show_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::Keyboard, window, cx);
    }

    pub fn show_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::Editor, window, cx);
    }

    pub fn show_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::Targets, window, cx);
    }

    pub fn font_search(&self) -> &Entity<InputState> {
        &self.font_search
    }

    pub fn show_all_system_fonts(&self) -> bool {
        self.show_all_system_fonts
    }

    pub fn set_show_all_system_fonts(&mut self, all: bool, cx: &mut Context<Self>) {
        self.show_all_system_fonts = all;
        cx.notify();
    }

    pub fn set_fonts_dir(&mut self, dir: PathBuf) {
        self.fonts_dir_override = Some(dir);
    }

    fn fonts_dir(&self) -> PathBuf {
        self.fonts_dir_override.clone().unwrap_or_else(paths::fonts_dir)
    }

    pub fn font_validation(&self) -> Option<&(String, Vec<(IssueSeverity, String)>)> {
        self.font_validation.as_ref()
    }

    pub fn font_notice(&self) -> Option<&(String, bool)> {
        self.font_notice.as_ref()
    }

    pub fn pending_collection_faces(&self) -> Option<Vec<(FaceInfo, bool)>> {
        self.pending_collection.as_ref().map(|c| c.faces.clone())
    }

    pub fn toggle_collection_face(&mut self, index: usize, checked: bool, cx: &mut Context<Self>) {
        if let Some(col) = &mut self.pending_collection
            && let Some(entry) = col.faces.get_mut(index)
        {
            entry.1 = checked;
            cx.notify();
        }
    }

    pub fn cancel_collection_import(&mut self, cx: &mut Context<Self>) {
        self.pending_collection = None;
        cx.notify();
    }

    pub fn confirm_collection_import(&mut self, cx: &mut Context<Self>) {
        let Some(col) = self.pending_collection.take() else { return };
        let indices: Vec<u32> = col.faces.iter().filter(|(_, on)| *on).map(|(f, _)| f.index).collect();
        if indices.is_empty() {
            cx.notify();
            return;
        }
        self.do_import_font(&col.path, Some(&indices), cx);
    }

    pub fn import_font_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let lang = cx.lang();
        if !fonts_ui::is_supported_font_file(&path) {
            let reason = lang.t("fonts.error.not_a_font");
            let msg = lang.t_args("fonts.import_refused", &[("reason", &reason)]);
            self.emit_font_notice(msg, true, cx);
            return;
        }
        match faces_in_file(&path) {
            Ok(faces) if faces.len() > 1 => {
                let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                self.pending_collection =
                    Some(PendingCollection { path, file_name, faces: faces.into_iter().map(|f| (f, true)).collect() });
                self.font_notice = None;
                cx.notify();
            }
            Ok(_) => self.do_import_font(&path, None, cx),
            Err(e) => {
                let reason = fonts_ui::font_error_reason(&e, lang);
                let msg = lang.t_args("fonts.import_refused", &[("reason", &reason)]);
                self.emit_font_notice(msg, true, cx);
            }
        }
    }

    fn do_import_font(&mut self, path: &Path, selected: Option<&[u32]>, cx: &mut Context<Self>) {
        let dir = self.fonts_dir();
        let registry = cx.global::<EditorConfig>().engine().fonts.clone();
        let lang = cx.lang();
        match import_font_file(path, &dir, selected, &registry) {
            Ok(summaries) => {
                let names: Vec<String> = summaries.iter().map(|s| s.family.clone()).collect();
                let joined = names.join(", ");
                let mut issues: Vec<(IssueSeverity, String)> = Vec::new();
                for summary in &summaries {
                    for item in fonts_ui::validation_messages(&summary.validation, lang) {
                        if !issues.contains(&item) {
                            issues.push(item);
                        }
                    }
                }
                self.font_validation = (!issues.is_empty()).then_some((joined.clone(), issues));
                let msg = lang.t_args("fonts.import_ok", &[("name", &joined)]);
                self.emit_font_notice(msg, false, cx);
                cx.refresh_windows();
            }
            Err(e) => {
                let reason = fonts_ui::font_error_reason(&e, lang);
                let msg = lang.t_args("fonts.import_refused", &[("reason", &reason)]);
                self.emit_font_notice(msg, true, cx);
            }
        }
    }

    pub fn remove_imported_font(&mut self, id: FamilyId, cx: &mut Context<Self>) {
        let dir = self.fonts_dir();
        let registry = cx.global::<EditorConfig>().engine().fonts.clone();
        let display = fonts_ui::display_family_id(&id, &registry);
        let lang = cx.lang();
        match remove_imported_family(&id, &dir, &registry) {
            Ok(_) => {
                let was_used = {
                    let s = cx.global::<EditorConfig>().settings();
                    s.vertical.font == id || s.horizontal.font == id
                };
                if was_used {
                    update_settings(cx, |s| {
                        if s.vertical.font == id {
                            s.vertical.font = ModeAppearance::default_for(WritingMode::Vertical).font;
                        }
                        if s.horizontal.font == id {
                            s.horizontal.font = ModeAppearance::default_for(WritingMode::Horizontal).font;
                        }
                    });
                    let msg = lang.t_args("fonts.removed_fallback", &[("name", &display)]);
                    self.emit_font_notice(msg, false, cx);
                    self.changed(cx);
                } else {
                    let msg = lang.t_args("fonts.removed", &[("name", &display)]);
                    self.emit_font_notice(msg, false, cx);
                    cx.refresh_windows();
                }
            }
            Err(e) => {
                let reason = fonts_ui::font_error_reason(&e, lang);
                self.emit_font_notice(reason, true, cx);
            }
        }
    }

    fn select_system_font_entry(&mut self, target: &FontTarget, entry: SystemFontEntry, cx: &mut Context<Self>) {
        let lang = cx.lang();
        match fonts_ui::register_system_font(&entry, cx) {
            Ok((id, validation)) => {
                self.set_font(target, Some(id), cx);
                let msgs = fonts_ui::validation_messages(&validation, lang);
                let label = format!("{} ({})", entry.family, entry.style);
                self.font_validation = (!msgs.is_empty()).then_some((label, msgs));
            }
            Err(e) => {
                let reason = fonts_ui::font_error_reason(&e, lang);
                self.emit_font_notice(reason, true, cx);
            }
        }
    }

    fn prompt_add_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("fonts.add").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut v))) = rx.await
                && let Some(p) = v.pop()
            {
                let _ = this.update(cx, |page: &mut SettingsPage, cx| page.import_font_path(p, cx));
            }
        })
        .detach();
    }

    fn emit_font_notice(&mut self, msg: String, is_error: bool, cx: &mut Context<Self>) {
        self.font_notice = Some((msg.clone(), is_error));
        cx.emit(SettingsEvent::Notice(msg, is_error));
        cx.notify();
    }

    pub fn search(&self) -> &Entity<InputState> {
        &self.search
    }

    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn shortcuts(&self) -> &Entity<ShortcutEditor> {
        &self.shortcuts
    }

    fn show(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        self.shortcuts.update(cx, |s, cx| s.stop_recording(cx));
        if !self.search.read(cx).value().is_empty() {
            self.clear_search(window, cx);
        }
        self.category = category;
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    /// Puts the keys in the search field, its text selected, so typing
    /// replaces the last search.
    fn focus_search(&mut self, _: &FocusSettingsSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    fn next_tab(&mut self, _: &NextSettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show(self.category.step(1), window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousSettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show(self.category.step(-1), window, cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::AppSettingsChanged);
        cx.notify();
    }

    fn set(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut AppSettings)) {
        update_settings(cx, f);
        self.changed(cx);
    }

    fn update_project(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ruqoku_core::project::Manifest)) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        p.update(cx, |p, cx| p.update_manifest(cx, f));
        cx.notify();
    }

    fn update_project_assists(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut AssistSettings),
    ) {
        let app = cx.global::<EditorConfig>().settings().assists.clone();
        self.update_project(cx, |m| {
            let mut next = m.assists.clone().unwrap_or_else(|| m.effective_assists(&app));
            f(&mut next);
            m.assists = Some(next);
        });
    }

    fn set_use_app_assists(&mut self, use_app: bool, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.global::<EditorConfig>().settings().assists.clone();
        let sync = if !use_app {
            self.project.as_ref().and_then(|p| p.upgrade()).map(|p| {
                let m = p.read(cx).project().manifest();
                m.assists.clone().unwrap_or_else(|| m.effective_assists(&app))
            })
        } else {
            None
        };
        self.update_project(cx, |m| {
            m.use_app_assists = use_app;
            if !use_app && m.assists.is_none() {
                m.assists = Some(m.effective_assists(&app));
            }
        });
        if let Some(pa) = sync {
            if let Some(i) = self.proj_pairs.clone() {
                i.update(cx, |i, cx| i.set_value(pa.pairs.clone(), window, cx));
            }
            if let Some(i) = self.proj_closing.clone() {
                i.update(cx, |i, cx| i.set_value(pa.warn_closing.clone(), window, cx));
            }
        }
    }

    /// The width of a text field in a setting's row, and of a number's or
    /// a date's, so the fields down the page share their edges.
    pub(crate) const TEXT_W: f32 = 320.0;
    pub(crate) const NUMBER_W: f32 = 200.0;

    /// A row's height at the least: a control's, with room above and below.
    pub(crate) const ROW_H: f32 = 56.0;

    /// The widest the column of cards grows, and how far it and the header
    /// keep from the window's sides.
    const COLUMN_W: f32 = 800.0;
    const MARGIN: f32 = 32.0;

    /// A tab's height in the tab bar, and its width when it shows its icon
    /// alone.
    const TAB_H: f32 = 36.0;

    /// A text field at the page's size.
    pub(crate) fn field(state: &Entity<InputState>) -> Input {
        // A large field's text and padding, at the page's field height.
        Input::new(state).large().h(scale::PAGE_FIELD).py_0()
    }

    /// The title over a group's card, in line with the rows' labels.
    pub(crate) fn group_title(text: String) -> Div {
        widgets::strong(div().ui_page().px_4().pb_2().child(text))
    }

    /// A card of settings: `rows` on one surface a step off the page,
    /// parted by hairlines that stop short of its edges.
    pub(crate) fn card(c: &Chrome, rows: impl IntoIterator<Item = AnyElement>) -> Div {
        let mut card = div().flex().flex_col().rounded(px(10.0)).border_1().border_color(c.card_edge).bg(c.card);
        for (i, row) in rows.into_iter().enumerate() {
            if i > 0 {
                card = card.child(div().flex_none().mx_4().h(px(1.0)).bg(c.card_edge));
            }
            card = card.child(row);
        }
        card
    }

    /// A group of settings: its title, if it has one, over its card.
    pub(crate) fn group(c: &Chrome, title: Option<String>, rows: impl IntoIterator<Item = AnyElement>) -> Div {
        div().flex().flex_col().children(title.map(Self::group_title)).child(Self::card(c, rows))
    }

    /// A line of a card that isn't a setting's row, as a list's item or a
    /// note: the rows' padding, at a row's height.
    pub(crate) fn line() -> Div {
        div().min_h(px(Self::ROW_H)).px_4().py_2().flex().items_center().gap_3()
    }

    /// A note on a card in place of its rows, as when there is nothing to list.
    pub(crate) fn note(c: &Chrome, text: String) -> AnyElement {
        Self::line().ui_page().text_color(c.muted).child(text).into_any_element()
    }

    /// A notice over the cards that a file could not be read: what, why in
    /// the file's own words, and what that means for changes made here.
    fn unreadable_notice(c: &Chrome, heading: String, error: String, after: String, cx: &App) -> Div {
        let mono = gpui_kit::component::ActiveTheme::theme(cx).mono_font_family.clone();
        div()
            .px_4()
            .py_3()
            .rounded(px(10.0))
            .border_1()
            .border_color(c.warning.opacity(0.5))
            .bg(c.warning.opacity(0.08))
            .flex()
            .flex_col()
            .gap_1()
            .ui_body()
            .child(div().ui_page().text_color(c.warning).child(heading))
            .child(div().text_color(c.warning).font_family(mono).child(error))
            .child(div().text_color(c.muted).child(after))
    }

    /// A setting's row: its label, and its control at the right, on the edge
    /// every control down the card ends on.
    pub(crate) fn row(c: &Chrome, id: &str, label: String, control: impl IntoElement) -> AnyElement {
        let _ = c;
        Self::row_full(id, label, None, control, None)
    }

    /// A row with `hint`, a line under the label that says more, and
    /// `lead`, which stands before the control.
    fn row_full(
        id: &str,
        label: String,
        hint: Option<AnyElement>,
        control: impl IntoElement,
        lead: Option<AnyElement>,
    ) -> AnyElement {
        let selector = format!("row-{id}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Group)
            .aria_label(label.clone())
            .min_h(px(Self::ROW_H))
            .px_4()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_6()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().ui_page().child(label))
                    .children(hint),
            )
            .child(div().flex_none().flex().items_center().gap_2().children(lead).child(control))
            .into_any_element()
    }

    /// The button that puts a setting back to its default.
    fn reset_button(
        id: &str,
        cx: &mut Context<Self>,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        widgets::button(SharedString::from(format!("{id}-reset")))
            .ghost()
            .large()
            .icon_tip(IconName::Undo, cx.t("settings.reset"))
            .on_click(cx.listener(move |this, _, window, cx| on_reset(this, window, cx)))
            .into_any_element()
    }

    /// A row whose setting can go back to its default. The reset button
    /// comes before the control, so the control stays on the card's edge
    /// whether the button shows or not.
    fn row_with_reset(
        c: &Chrome,
        id: &str,
        label: String,
        control: impl IntoElement,
        changed: bool,
        cx: &mut Context<Self>,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        Self::row_with_hint(c, id, label, None, control, changed, cx, on_reset)
    }

    /// A [`row_with_reset`](Self::row_with_reset) with a line under its label.
    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn row_with_hint(
        c: &Chrome,
        id: &str,
        label: String,
        hint: Option<(String, bool)>,
        control: impl IntoElement,
        changed: bool,
        cx: &mut Context<Self>,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let reset = changed.then(|| Self::reset_button(id, cx, on_reset));
        let hint = hint.map(|(text, warn)| {
            div().ui_body().text_color(if warn { c.warning } else { c.muted }).child(text).into_any_element()
        });
        Self::row_full(id, label, hint, control, reset)
    }

    fn choice<T: Copy + PartialEq + 'static>(
        id: &str,
        options: Vec<(T, String)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let options = options.into_iter().map(|(v, label)| (v, label, true));
        widgets::page_choices(id, options, current, cx, move |this, v, _, cx| on(this, v, cx))
            .justify_end()
            .into_any_element()
    }

    fn mark_choice<T: Copy + PartialEq + 'static>(
        id: &str,
        options: Vec<(T, char, String)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let options = options.into_iter().map(|(v, mark, name)| (v, mark.to_string(), Some(name), true));
        widgets::page_named_choices(id, options, current, cx, move |this, v, _, cx| on(this, v, cx))
            .justify_end()
            .into_any_element()
    }

    fn toggle(
        id: &str,
        name: &str,
        checked: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        Self::toggle_in(id, name, checked, cx, move |this, v, _, cx| on(this, v, cx))
    }

    fn toggle_in(
        id: &str,
        name: &str,
        checked: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let entity = cx.entity().downgrade();
        Switch::new(SharedString::from(id.to_string()))
            .large()
            .accessibility_label(name.to_string())
            .checked(checked)
            .on_click(move |v: &bool, window: &mut Window, cx: &mut App| {
                let v = *v;
                if let Some(e) = entity.upgrade() {
                    e.update(cx, |this, cx| on(this, v, window, cx));
                }
            })
            .into_any_element()
    }

    fn stepper(
        id: &str,
        name: &str,
        value: String,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, i32, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let on2 = on.clone();
        let lang = cx.lang();
        let c = chrome(cx);
        let (minus, plus) = (format!("{id}-minus"), format!("{id}-plus"));
        // On a segmented control's track, so it reads as one control of the
        // card's height, as the fields and segments above and below it do.
        widgets::segment_track(&c)
            .child(
                widgets::button(SharedString::from(minus.clone()))
                    .debug_selector(|| minus)
                    .large()
                    .ghost()
                    .size(scale::PAGE_SEGMENT)
                    .icon_tip(IconName::Minus, lang.t_args("settings.decrease", &[("name", name)]))
                    .on_click(cx.listener(move |this, _, _, cx| on(this, -1, cx))),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id}-value")))
                    .role(Role::Label)
                    .aria_value(value.clone())
                    // A segment's height, so the track keeps a control's, and
                    // room for "40 chars", so the steppers down a card line up.
                    .h(scale::PAGE_SEGMENT)
                    .min_w(px(84.0))
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .whitespace_nowrap()
                    .ui_page()
                    .child(value),
            )
            .child(
                widgets::button(SharedString::from(plus.clone()))
                    .debug_selector(|| plus)
                    .large()
                    .ghost()
                    .size(scale::PAGE_SEGMENT)
                    .icon_tip(IconName::Plus, lang.t_args("settings.increase", &[("name", name)]))
                    .on_click(cx.listener(move |this, _, _, cx| on2(this, 1, cx))),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn choice_row<T: Copy + PartialEq + 'static>(
        c: &Chrome,
        key: &str,
        id: &str,
        options: Vec<(T, String)>,
        current: T,
        default: T,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, T) + Clone + 'static,
    ) -> Entry {
        let mut terms = terms_of(&[key]);
        terms.extend(options.iter().map(|(_, label)| label.clone()));
        let write_reset = write.clone();
        let control = Self::choice(id, options, current, cx, move |this, v, cx| this.set(cx, |s| write(s, v)));
        let element = Self::row_with_reset(
            c,
            id,
            cx.t(key),
            control,
            current != default,
            cx,
            move |this, _, cx| this.set(cx, |s| write_reset(s, default)),
        );
        Entry { terms, element }
    }

    fn toggle_row(
        c: &Chrome,
        key: &str,
        id: &str,
        on: bool,
        default: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, bool) + Clone + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let write_reset = write.clone();
        let control = Self::toggle(id, &name, on, cx, move |this, v, cx| this.set(cx, |s| write(s, v)));
        let element = Self::row_with_reset(
            c,
            id,
            name,
            control,
            on != default,
            cx,
            move |this, _, cx| this.set(cx, |s| write_reset(s, default)),
        );
        Entry { terms: terms_of(&[key]), element }
    }

    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn stepper_row(
        c: &Chrome,
        key: &str,
        id: &str,
        value: String,
        changed: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, i32) + Clone + 'static,
        reset: impl Fn(&mut AppSettings) + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let control = Self::stepper(id, &name, value, cx, move |this, d, cx| this.set(cx, |s| write(s, d)));
        let element =
            Self::row_with_reset(c, id, name, control, changed, cx, move |this, _, cx| this.set(cx, |s| reset(s)));
        Entry { terms: terms_of(&[key]), element }
    }

    fn proj_assist_toggle(
        c: &Chrome,
        key: &str,
        id: &str,
        on: bool,
        app_default: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AssistSettings, bool) + Clone + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let write_reset = write.clone();
        let control = Self::toggle(id, &name, on, cx, move |this, v, cx| {
            this.update_project_assists(cx, |a| write(a, v));
        });
        let element = Self::row_with_reset(c, id, name, control, on != app_default, cx, move |this, _, cx| {
            this.update_project_assists(cx, |a| write_reset(a, app_default));
        });
        Entry { terms: terms_of(&[key]), element }
    }

    fn general(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let lang = cx.lang();
        let langs: Vec<(Lang, String)> = Lang::ALL.iter().map(|l| (*l, l.native_name().to_string())).collect();
        let themes = vec![
            (ThemeChoice::System, lang.t("theme.system")),
            (ThemeChoice::Light, lang.t("theme.light")),
            (ThemeChoice::Dark, lang.t("theme.dark")),
        ];
        let mut accents = div().id("accents").role(Role::RadioGroup).flex().items_center().gap_1();
        for (i, a) in Accent::ALL.iter().enumerate() {
            let a = *a;
            let sel = s.accent == a;
            // The chosen colour wears a ring a little way out from it, so
            // the ring reads against every swatch, dark or light.
            accents = accents.child(
                div()
                    .id(SharedString::from(format!("accent-{i}")))
                    .role(Role::RadioButton)
                    .aria_label(lang.t(a.key()))
                    .aria_toggled(if sel { Toggled::True } else { Toggled::False })
                    .size(px(32.0))
                    .p(px(2.0))
                    .rounded_full()
                    .border_2()
                    .border_color(if sel { c.fg } else { gpui_kit::transparent_black() })
                    .when(!sel, |d| d.hover(|d| d.border_color(c.field_edge)))
                    .cursor_pointer()
                    .child(div().size(px(24.0)).rounded_full().bg(rgb(a.rgb())))
                    .on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.accent = a))),
            );
        }
        let mut lang_terms = terms_of(&["settings.language"]);
        lang_terms.extend(langs.iter().map(|(_, n)| n.clone()));
        let mut accent_terms = terms_of(&["settings.accent"]);
        for a in Accent::ALL {
            for l in Lang::ALL {
                accent_terms.push(l.t(a.key()));
            }
        }
        let (min, max) = SNAPSHOT_LIMIT;
        let interface = vec![
            Entry {
                terms: lang_terms,
                element: Self::row_with_reset(
                    c,
                    "lang",
                    lang.t("settings.language"),
                    Self::choice("lang", langs, lang, cx, |this, l, cx| this.set(cx, |s| s.language = Some(l))),
                    s.language != def.language,
                    cx,
                    |this, _, cx| this.set(cx, |s| s.language = None),
                ),
            },
            Self::choice_row(c, "settings.theme", "theme", themes, s.theme, def.theme, cx, |s, v| s.theme = v),
            Entry {
                terms: accent_terms,
                element: Self::row_with_reset(
                    c,
                    "accent",
                    lang.t("settings.accent"),
                    accents,
                    s.accent != def.accent,
                    cx,
                    move |this, _, cx| this.set(cx, |s| s.accent = def.accent),
                ),
            },
        ];
        let startup = vec![Self::toggle_row(
            c,
            "settings.reopen_last",
            "reopen",
            s.reopen_last,
            def.reopen_last,
            cx,
            |s, v| s.reopen_last = v,
        )];
        let snapshots = vec![
            Self::toggle_row(
                c,
                "settings.snapshot_daily",
                "snap-daily",
                s.snapshot_daily,
                def.snapshot_daily,
                cx,
                |s, v| s.snapshot_daily = v,
            ),
            Self::stepper_row(
                c,
                "settings.snapshot_limit",
                "snap-limit",
                i18n::format_int(s.snapshot_limit as usize),
                s.snapshot_limit != def.snapshot_limit,
                cx,
                move |s, d| s.snapshot_limit = s.snapshot_limit.saturating_add_signed(d).clamp(min, max),
                move |s| s.snapshot_limit = def.snapshot_limit,
            ),
        ];
        vec![
            Group::titled("settings.interface", interface),
            Group::titled("settings.startup", startup),
            Group::titled("inspector.snapshots", snapshots),
        ]
        .into_iter()
        .chain(self.about_groups(c, cx))
        .collect()
    }

    fn render_validation_banner(c: &Chrome, name: &str, issues: &[(IssueSeverity, String)]) -> AnyElement {
        let mut box_el = div()
            .p_2()
            .rounded(px(6.0))
            .bg(c.sidebar)
            .border_1()
            .border_color(c.border)
            .flex()
            .flex_col()
            .gap_1()
            .child(div().ui_small().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(name.to_string()));
        for (sev, text) in issues {
            let color = match sev {
                IssueSeverity::Warning => c.warning,
                IssueSeverity::Note => c.muted,
            };
            box_el = box_el.child(div().ui_small().text_color(color).child(text.clone()));
        }
        box_el.into_any_element()
    }

    /// Sets the font the picker for `target` chose: `None` is the editor's,
    /// which only a preset can take.
    fn set_font(&mut self, target: &FontTarget, id: Option<FamilyId>, cx: &mut Context<Self>) {
        self.font_validation = None;
        match (target, id) {
            (FontTarget::Mode(mode), Some(id)) => self.set(cx, |s| s.appearance_mut(*mode).font = id),
            (FontTarget::Mode(_), None) => {}
            (FontTarget::Preset(preset), id) => self.edit_preset(preset, cx, |p| p.font = id),
        }
    }

    fn font_picker_entry(
        &mut self,
        c: &Chrome,
        target: FontTarget,
        current: Option<FamilyId>,
        default: Option<FamilyId>,
        cx: &mut Context<Self>,
    ) -> Entry {
        let lang = cx.lang();
        let registry = cx.global::<EditorConfig>().engine().fonts.clone();
        let families = registry.families();
        let (search, pre) = match &target {
            FontTarget::Mode(_) => (self.font_search.clone(), "font"),
            FontTarget::Preset(_) => (self.preset_font_search.clone(), "pfont"),
        };
        let fq = search.read(cx).value().trim().to_string();
        let editors = cx.global::<EditorConfig>().settings().appearance(self.mode).font.clone();
        let current_label = match &current {
            Some(id) => fonts_ui::display_family_id(id, &registry),
            None => lang.t("focus.same_as_editor"),
        };
        let preview_family = fonts_ui::ensure_gpui_family(current.as_ref().unwrap_or(&editors), cx);
        let is = |id: &FamilyId| current.as_ref() == Some(id);

        let bundled: Vec<_> = families
            .iter()
            .filter(|f| matches!(f.id, FamilyId::Bundled(_)) && (fq.is_empty() || fuzzy::contains(&fq, &f.name)))
            .cloned()
            .collect();
        let imported: Vec<_> = families
            .iter()
            .filter(|f| matches!(f.id, FamilyId::Imported(_)) && (fq.is_empty() || fuzzy::contains(&fq, &f.name)))
            .cloned()
            .collect();
        let (sys_loading, sys_loaded, sys_families) = match cx.try_global::<SystemCatalogue>() {
            Some(state) => {
                let fams: Vec<_> = state
                    .catalogue
                    .families(self.show_all_system_fonts)
                    .into_iter()
                    .filter(|fam| {
                        fq.is_empty()
                            || fuzzy::contains(&fq, &fam.family)
                            || fam.styles.iter().any(|st| fuzzy::contains(&fq, &st.style))
                    })
                    .collect();
                (state.loading, state.loaded, fams)
            }
            None => (false, false, Vec::new()),
        };

        let mut font_terms = terms_of(&[
            "settings.font",
            "fonts.section.bundled",
            "fonts.section.imported",
            "fonts.section.system",
            "fonts.show_all_system",
        ]);
        font_terms.extend(families.iter().map(|f| f.name.clone()));

        let changed = current != default;
        let reset_target = target.clone();
        // Before the font's name, as in every other row, so the name stays on
        // the page's edge.
        let reset = changed.then(|| {
            widgets::button(SharedString::from(format!("{pre}-reset")))
                .ghost()
                .large()
                .icon_tip(IconName::Undo, lang.t("settings.reset"))
                .on_click(cx.listener(move |this, _, _, cx| this.set_font(&reset_target, default.clone(), cx)))
        });

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().ui_page().child(lang.t("settings.font")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(reset)
                    .child(div().ui_page().text_color(c.muted).child(current_label)),
            );

        let show_all_label = lang.t("fonts.show_all_system");
        let show_all_id = format!("{pre}-show-all");
        let show_all_switch = Self::toggle(&show_all_id, &show_all_label, self.show_all_system_fonts, cx, |this, v, cx| {
            this.set_show_all_system_fonts(v, cx);
        });
        let controls = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(
                    Self::field(&search).cleanable(true).prefix(Icon::new(IconName::Search).text_color(c.muted)),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().ui_body().text_color(c.muted).child(show_all_label))
                    .child(show_all_switch),
            );

        let mut sections = div()
            .id(SharedString::from(format!("{pre}-picker-list")))
            .flex()
            .flex_col()
            .gap_2()
            .max_h(px(260.0))
            .overflow_y_scroll();

        if let FontTarget::Preset(_) = &target {
            let t = target.clone();
            sections = sections.child(
                div().flex().child(
                    widgets::button(SharedString::from(format!("{pre}-editor")))
                        .small()
                        .ghost()
                        .selected(current.is_none())
                        .label(lang.t("focus.same_as_editor"))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_font(&t, None, cx))),
                ),
            );
        }

        if !bundled.is_empty() || fq.is_empty() {
            let mut row = div().flex().flex_wrap().gap_1();
            for (i, fam) in bundled.iter().enumerate() {
                let (id, t) = (fam.id.clone(), target.clone());
                row = row.child(
                    widgets::button(SharedString::from(format!("{pre}-bundled-{i}")))
                        .small()
                        .ghost()
                        .selected(is(&id))
                        .label(fam.name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| this.set_font(&t, Some(id.clone()), cx))),
                );
            }
            sections = sections.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().ui_small().text_color(c.muted).child(lang.t("fonts.section.bundled")))
                    .child(row),
            );
        }

        if !imported.is_empty() || fq.is_empty() {
            let mut body = div().flex().flex_wrap().gap_1();
            if imported.is_empty() {
                body = body.child(div().ui_body().text_color(c.muted).child(lang.t("fonts.none_imported")));
            } else {
                let badge = lang.t("fonts.badge.imported");
                for (i, fam) in imported.iter().enumerate() {
                    let (id, t) = (fam.id.clone(), target.clone());
                    body = body.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                widgets::button(SharedString::from(format!("{pre}-imported-{i}")))
                                    .small()
                                    .ghost()
                                    .selected(is(&id))
                                    .label(fam.name.clone())
                                    .on_click(cx.listener(move |this, _, _, cx| this.set_font(&t, Some(id.clone()), cx))),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .rounded(px(3.0))
                                    .bg(c.sidebar)
                                    .border_1()
                                    .border_color(c.border)
                                    .ui_small()
                                    .text_color(c.muted)
                                    .child(badge.clone()),
                            ),
                    );
                }
            }
            sections = sections.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().ui_small().text_color(c.muted).child(lang.t("fonts.section.imported")))
                    .child(body),
            );
        }

        if !sys_families.is_empty() || fq.is_empty() || (sys_loading && !sys_loaded) {
            let mut sys_body = div().flex().flex_col().gap_1();
            if sys_loading && !sys_loaded {
                sys_body = sys_body.child(div().ui_small().text_color(c.muted).child(lang.t("fonts.scanning")));
            } else if sys_families.is_empty() {
                sys_body = sys_body.child(div().ui_body().text_color(c.muted).child(lang.t("fonts.none_matching")));
            } else {
                for (fi, fam) in sys_families.iter().enumerate() {
                    let mut style_row = div().flex().flex_wrap().items_center().gap_1();
                    for (si, entry) in fam.styles.iter().enumerate() {
                        let btn = match &entry.readable {
                            Ok(()) => {
                                let style_label =
                                    if entry.style.is_empty() { entry.weight.to_string() } else { entry.style.clone() };
                                let sel = matches!(
                                    &current,
                                    Some(FamilyId::System { family, style })
                                    if family.eq_ignore_ascii_case(&entry.family)
                                        && style.as_deref().is_none_or(|s| s.eq_ignore_ascii_case(&entry.style))
                                );
                                let (entry_click, t) = (entry.clone(), target.clone());
                                widgets::button(SharedString::from(format!("{pre}-sys-{fi}-{si}")))
                                    .small()
                                    .ghost()
                                    .selected(sel)
                                    .label(style_label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_system_font_entry(&t, entry_click.clone(), cx);
                                    }))
                            }
                            Err(err) => {
                                let reason = lang.t(err.key());
                                let label = if entry.style.is_empty() {
                                    reason
                                } else {
                                    format!("{} ({reason})", entry.style)
                                };
                                widgets::button(SharedString::from(format!("{pre}-sys-{fi}-{si}")))
                                    .small()
                                    .ghost()
                                    .disabled(true)
                                    .label(label)
                            }
                        };
                        style_row = style_row.child(btn);
                    }
                    sys_body = sys_body.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().ui_small().child(fam.family.clone()))
                            .child(style_row),
                    );
                }
            }
            sections = sections.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().ui_small().text_color(c.muted).child(lang.t("fonts.section.system")))
                    .child(sys_body),
            );
        }

        if !fq.is_empty() && bundled.is_empty() && imported.is_empty() && sys_families.is_empty() {
            sections = sections.child(div().ui_body().text_color(c.muted).child(lang.t("fonts.none_matching")));
        }

        let validation =
            self.font_validation.as_ref().map(|(name, issues)| Self::render_validation_banner(c, name, issues));

        let element = div()
            .id(SharedString::from(format!("row-{pre}")))
            .role(Role::Group)
            .aria_label(lang.t("settings.font"))
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .child(fonts_ui::render_dual_preview(c, preview_family, lang))
            .children(validation)
            .child(controls)
            .child(sections)
            .into_any_element();

        Entry { terms: font_terms, element }
    }

    fn editor(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let mode = self.mode;
        let ap = s.appearance(mode).clone();
        let def_ap = ModeAppearance::default_for(mode);
        let palettes: Vec<(Palette, String)> = Palette::ALL.iter().map(|p| (*p, lang.t(p.key()))).collect();
        let mode_terms = terms_of(&[
            "settings.mode_for",
            "mode.vertical",
            "mode.horizontal",
            "settings.font",
            "settings.size",
            "settings.line_spacing",
            "settings.letter_spacing",
            "settings.line_length",
            "settings.fit",
        ]);
        let font_entry =
            self.font_picker_entry(c, FontTarget::Mode(mode), Some(ap.font.clone()), Some(def_ap.font.clone()), cx);
        let main = vec![
            Entry {
                terms: mode_terms,
                element: Self::row(
                    c,
                    "emode",
                    lang.t("settings.mode_for"),
                    Self::choice("emode", modes(lang), mode, cx, |this, m, cx| {
                        this.mode = m;
                        cx.notify();
                    }),
                ),
            },
            font_entry,
            Self::stepper_row(
                c,
                "settings.size",
                "size",
                format!("{}px", ap.size),
                f32_changed(ap.size, def_ap.size),
                cx,
                move |s, d| s.appearance_mut(mode).size += d as f32,
                move |s| s.appearance_mut(mode).size = def_ap.size,
            ),
            Self::stepper_row(
                c,
                "settings.line_spacing",
                "lsp",
                format!("{:.1}", ap.line_spacing),
                f32_changed(ap.line_spacing, def_ap.line_spacing),
                cx,
                move |s, d| {
                    let a = s.appearance_mut(mode);
                    a.line_spacing = ((a.line_spacing + d as f32 * 0.1) * 10.0).round() / 10.0;
                },
                move |s| s.appearance_mut(mode).line_spacing = def_ap.line_spacing,
            ),
            Self::stepper_row(
                c,
                "settings.letter_spacing",
                "lts",
                format!("{:.2}", ap.letter_spacing),
                f32_changed(ap.letter_spacing, def_ap.letter_spacing),
                cx,
                move |s, d| {
                    let a = s.appearance_mut(mode);
                    a.letter_spacing = ((a.letter_spacing + d as f32 * 0.05) * 100.0).round() / 100.0;
                },
                move |s| s.appearance_mut(mode).letter_spacing = def_ap.letter_spacing,
            ),
            Self::stepper_row(
                c,
                "settings.line_length",
                "llen",
                lang.t_args("settings.chars_n", &[("n", &ap.line_length.to_string())]),
                ap.line_length != def_ap.line_length,
                cx,
                move |s, d| {
                    let a = s.appearance_mut(mode);
                    a.line_length = (a.line_length as i32 + d).max(1) as u32;
                },
                move |s| s.appearance_mut(mode).line_length = def_ap.line_length,
            ),
            Self::toggle_row(c, "settings.fit", "fit", ap.fit, def_ap.fit, cx, move |s, v| {
                s.appearance_mut(mode).fit = v
            }),
        ];
        let palette = vec![
            Self::choice_row(
                c,
                "settings.palette_light",
                "pal-l",
                palettes.clone(),
                s.palette_light,
                def.palette_light,
                cx,
                |s, p| s.palette_light = p,
            ),
            Self::choice_row(
                c,
                "settings.palette_dark",
                "pal-d",
                palettes,
                s.palette_dark,
                def.palette_dark,
                cx,
                |s, p| s.palette_dark = p,
            ),
        ];
        let caret = vec![
            Self::toggle_row(c, "settings.caret_blink", "blink", s.caret_blink, def.caret_blink, cx, |s, v| {
                s.caret_blink = v
            }),
            Self::stepper_row(
                c,
                "settings.caret_width",
                "cw",
                format!("{}px", s.caret_width),
                f32_changed(s.caret_width, def.caret_width),
                cx,
                |s, d| s.caret_width = (s.caret_width + d as f32).clamp(1.0, 4.0),
                move |s| s.caret_width = def.caret_width,
            ),
            Self::toggle_row(
                c,
                "settings.highlight_line",
                "hline",
                s.highlight_current_line,
                def.highlight_current_line,
                cx,
                |s, v| s.highlight_current_line = v,
            ),
            Self::toggle_row(c, "settings.show_title", "stitle", s.show_title, def.show_title, cx, |s, v| {
                s.show_title = v
            }),
            Self::toggle_row(
                c,
                "settings.typewriter",
                "typewriter",
                s.typewriter_scrolling,
                def.typewriter_scrolling,
                cx,
                |s, v| s.typewriter_scrolling = v,
            ),
            Self::toggle_row(
                c,
                "settings.show_invisibles",
                "invisibles",
                s.show_invisibles,
                def.show_invisibles,
                cx,
                |s, v| s.show_invisibles = v,
            ),
            Self::toggle_row(
                c,
                "settings.show_fullwidth_spaces",
                "fwspace",
                s.show_fullwidth_spaces,
                def.show_fullwidth_spaces,
                cx,
                |s, v| s.show_fullwidth_spaces = v,
            ),
        ];
        vec![
            Group::untitled(main),
            Group::titled("settings.palette", palette),
            Group::titled("settings.caret", caret),
            Group::titled("settings.imported_fonts", self.imported_fonts(c, cx)),
        ]
    }

    fn writing(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        vec![
            Group::titled("settings.typesetting", self.typesetting(c, cx)),
            Group::titled("settings.assists", self.assists(c, cx)),
        ]
    }

    fn typesetting(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let strict = vec![
            (Strictness::Strict, lang.t("settings.strict")),
            (Strictness::Normal, lang.t("settings.normal")),
            (Strictness::Loose, lang.t("settings.loose")),
        ];
        let tcy = vec![
            (Tcy::Off, lang.t("settings.tcy_off")),
            (Tcy::TwoDigits, lang.t("settings.tcy_2")),
            (Tcy::UpToThreeDigits, lang.t("settings.tcy_3")),
        ];
        let marks: Vec<(ExplicitMark, char, String)> =
            ExplicitMark::ALL.iter().map(|m| (*m, m.char(), lang.t(m.key()))).collect();
        vec![
            Self::choice_row(c, "settings.strictness", "strict", strict, s.strictness, def.strictness, cx, |s, v| {
                s.strictness = v
            }),
            Self::toggle_row(c, "settings.hanging", "hang", s.hanging, def.hanging, cx, |s, v| s.hanging = v),
            Self::choice_row(c, "settings.tcy", "tcy", tcy, s.tcy, def.tcy, cx, |s, v| s.tcy = v),
            Entry {
                terms: terms_of(&["settings.mark_vertical"]),
                element: Self::row_with_reset(
                    c,
                    "mv",
                    lang.t("settings.mark_vertical"),
                    Self::mark_choice("mv", marks.clone(), s.standard_mark_vertical, cx, |this, v, cx| {
                        this.set(cx, |s| s.standard_mark_vertical = v)
                    }),
                    s.standard_mark_vertical != def.standard_mark_vertical,
                    cx,
                    move |this, _, cx| this.set(cx, |s| s.standard_mark_vertical = def.standard_mark_vertical),
                ),
            },
            Entry {
                terms: terms_of(&["settings.mark_horizontal"]),
                element: Self::row_with_reset(
                    c,
                    "mh",
                    lang.t("settings.mark_horizontal"),
                    Self::mark_choice("mh", marks, s.standard_mark_horizontal, cx, |this, v, cx| {
                        this.set(cx, |s| s.standard_mark_horizontal = v)
                    }),
                    s.standard_mark_horizontal != def.standard_mark_horizontal,
                    cx,
                    move |this, _, cx| this.set(cx, |s| s.standard_mark_horizontal = def.standard_mark_horizontal),
                ),
            },
        ]
    }

    fn assists(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let a = cx.global::<EditorConfig>().settings().assists.clone();
        let def = AssistSettings::default();
        let tabs = vec![
            (TabInserts::FullWidthSpace, lang.t("settings.tab_fullwidth")),
            (TabInserts::Tab, lang.t("settings.tab_tab")),
            (TabInserts::Nothing, lang.t("settings.tab_nothing")),
        ];
        let def_pairs = def.pairs.clone();
        let def_closing = def.warn_closing.clone();
        vec![
            Self::toggle_row(
                c,
                "settings.bracket_pairing",
                "pairing",
                a.bracket_pairing,
                def.bracket_pairing,
                cx,
                |s, v| s.assists.bracket_pairing = v,
            ),
            Entry {
                terms: terms_of(&["settings.pairs"]),
                element: Self::row_with_reset(
                    c,
                    "pairs",
                    lang.t("settings.pairs"),
                    div()
                        .w(px(Self::TEXT_W))
                        .child(Self::field(&self.pairs).aria_label(lang.t("settings.pairs"))),
                    a.pairs != def.pairs,
                    cx,
                    move |this, window, cx| {
                        let v = def_pairs.clone();
                        this.pairs.update(cx, |i, cx| i.set_value(v.clone(), window, cx));
                        this.set(cx, |s| s.assists.pairs = v);
                    },
                ),
            },
            Self::toggle_row(
                c,
                "settings.wrap_selection",
                "wrap",
                a.wrap_selection,
                def.wrap_selection,
                cx,
                |s, v| s.assists.wrap_selection = v,
            ),
            Self::toggle_row(
                c,
                "settings.convert_notation",
                "conv",
                a.convert_notation,
                def.convert_notation,
                cx,
                |s, v| s.assists.convert_notation = v,
            ),
            Self::toggle_row(
                c,
                "settings.indent_manuscript",
                "indm",
                a.indent_manuscript,
                def.indent_manuscript,
                cx,
                |s, v| s.assists.indent_manuscript = v,
            ),
            Self::toggle_row(
                c,
                "settings.indent_elsewhere",
                "inde",
                a.indent_elsewhere,
                def.indent_elsewhere,
                cx,
                |s, v| s.assists.indent_elsewhere = v,
            ),
            Self::toggle_row(
                c,
                "settings.indent_pasted",
                "indp",
                a.indent_pasted,
                def.indent_pasted,
                cx,
                |s, v| s.assists.indent_pasted = v,
            ),
            Self::toggle_row(c, "settings.warn_period", "warn", a.warn_period, def.warn_period, cx, |s, v| {
                s.assists.warn_period = v
            }),
            Entry {
                terms: terms_of(&["settings.warn_closing"]),
                element: Self::row_with_reset(
                    c,
                    "closing",
                    lang.t("settings.warn_closing"),
                    div()
                        .w(px(Self::TEXT_W))
                        .child(Self::field(&self.closing).aria_label(lang.t("settings.warn_closing"))),
                    a.warn_closing != def.warn_closing,
                    cx,
                    move |this, window, cx| {
                        let v = def_closing.clone();
                        this.closing.update(cx, |i, cx| i.set_value(v.clone(), window, cx));
                        this.set(cx, |s| s.assists.warn_closing = v);
                    },
                ),
            },
            Self::choice_row(c, "settings.tab_inserts", "tab", tabs, a.tab_inserts, def.tab_inserts, cx, |s, v| {
                s.assists.tab_inserts = v
            }),
        ]
    }

    fn views(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let labels =
            vec![(TreeLabel::Icon, lang.t("settings.tree_label_icon")), (TreeLabel::Tint, lang.t("settings.tree_label_tint"))];
        let status = match self.project.as_ref().and_then(|p| p.upgrade()) {
            Some(p) => p.read(cx).project().manifest().status_title.clone(),
            None => lang.t("field.status"),
        };
        let badges = vec![
            (TreeBadge::None, lang.t("meta.none")),
            (TreeBadge::Chars, lang.t("settings.tree_badge_chars")),
            (TreeBadge::Status, status),
            (TreeBadge::Target, lang.t("settings.tree_badge_target")),
        ];
        let boundaries = vec![
            (BoundaryStyle::Line, lang.t("settings.boundary_line")),
            (BoundaryStyle::Space, lang.t("settings.boundary_space")),
        ];
        let card_labels = vec![
            (CardLabel::Stripe, lang.t("settings.cards_label_stripe")),
            (CardLabel::Tint, lang.t("settings.cards_label_tint")),
        ];
        let card_directions = vec![
            (GridDirection::LeftToRight, lang.t("settings.cards_ltr")),
            (GridDirection::RightToLeft, lang.t("settings.cards_rtl")),
        ];
        let continuous = vec![
            Self::toggle_row(
                c,
                "settings.continuous_titles",
                "cv-titles",
                s.continuous_titles,
                def.continuous_titles,
                cx,
                |s, v| s.continuous_titles = v,
            ),
            Self::choice_row(
                c,
                "settings.continuous_boundary",
                "cv-boundary",
                boundaries,
                s.continuous_boundary,
                def.continuous_boundary,
                cx,
                |s, v| s.continuous_boundary = v,
            ),
            Self::toggle_row(
                c,
                "settings.tree_click_scrolls",
                "cv-tree-scrolls",
                s.tree_click_scrolls,
                def.tree_click_scrolls,
                cx,
                |s, v| s.tree_click_scrolls = v,
            ),
        ];
        let cards = vec![
            Self::choice_row(
                c,
                "settings.cards_label",
                "cards-label",
                card_labels,
                s.cards_label,
                def.cards_label,
                cx,
                |s, v| s.cards_label = v,
            ),
            Self::choice_row(
                c,
                "settings.cards_direction",
                "cards-direction",
                card_directions,
                s.cards_direction,
                def.cards_direction,
                cx,
                |s, v| s.cards_direction = v,
            ),
        ];
        let tree = vec![
            Self::choice_row(
                c,
                "settings.tree_label",
                "tree-label",
                labels,
                s.tree_label,
                def.tree_label,
                cx,
                |s, v| s.tree_label = v,
            ),
            Self::choice_row(
                c,
                "settings.tree_badge",
                "tree-badge",
                badges,
                s.tree_badge,
                def.tree_badge,
                cx,
                |s, v| s.tree_badge = v,
            ),
        ];
        vec![
            Group::titled("pane.view_continuous", continuous),
            Group::titled("pane.view_cards", cards),
            Group::titled("tree.title", tree),
        ]
    }

    fn targets(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let (day_min, day_max) = DAY_START_HOUR;
        let (speed_min, speed_max) = READING_SPEED;
        let app = vec![
            Self::toggle_row(
                c,
                "settings.notify_target",
                "tg-notify",
                s.notify_target,
                def.notify_target,
                cx,
                |s, v| s.notify_target = v,
            ),
            Self::stepper_row(
                c,
                "settings.day_start_hour",
                "tg-day-start",
                format!("{:02}:00", s.day_start_hour),
                s.day_start_hour != def.day_start_hour,
                cx,
                move |s, d| {
                    let next = (s.day_start_hour as i32 + d).clamp(day_min as i32, day_max as i32) as u8;
                    s.day_start_hour = next;
                },
                move |s| s.day_start_hour = def.day_start_hour,
            ),
            Self::toggle_row(
                c,
                "settings.restart_session_on_day_change",
                "tg-restart-day",
                s.restart_session_on_day_change,
                def.restart_session_on_day_change,
                cx,
                |s, v| s.restart_session_on_day_change = v,
            ),
            Self::stepper_row(
                c,
                "settings.reading_speed",
                "tg-reading-speed",
                i18n::format_int(s.reading_speed as usize),
                s.reading_speed != def.reading_speed,
                cx,
                move |s, d| {
                    let next = (s.reading_speed as i32 + d * 50).clamp(speed_min as i32, speed_max as i32) as u32;
                    s.reading_speed = next;
                },
                move |s| s.reading_speed = def.reading_speed,
            ),
        ];

        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else {
            let none = Entry {
                terms: terms_of(&["settings.no_project"]),
                element: Self::note(c, lang.t("settings.no_project")),
            };
            return vec![Group::untitled(app), Group::titled("settings.project_targets", vec![none])];
        };
        let mut out = Vec::new();

        let targets = p.read(cx).project().manifest().targets.clone();
        let ms_count = p.update(cx, |m, cx| m.manuscript_count(cx));
        let remaining_days = p.read(cx).remaining_writing_days(cx);
        let daily_needed = p.update(cx, |m, cx| m.daily_needed(cx));
        let session_count = p.read(cx).session_count(cx);

        if let Some(ms_in) = self.ms_target.clone() {
            let ms_reset = ms_in.clone();
            out.push(Entry {
                terms: terms_of(&["target.manuscript", "settings.targets"]),
                element: Self::row_with_reset(
                    c,
                    "tg-manuscript",
                    lang.t("target.manuscript"),
                    div()
                        .w(px(Self::NUMBER_W))
                        .child(Self::field(&ms_in).aria_label(lang.t("target.manuscript"))),
                    targets.manuscript.is_some(),
                    cx,
                    move |this, window, cx| {
                        ms_reset.update(cx, |i, cx| i.set_value("", window, cx));
                        this.update_project_targets(cx, |t| t.manuscript = None);
                    },
                ),
            });
        }

        if let Some(dl_in) = self.deadline.clone() {
            let dl_reset = dl_in.clone();
            let hint: Option<(String, bool)> = if self.deadline_invalid {
                Some((lang.t("target.deadline_invalid"), true))
            } else if let Some(dl) = targets.deadline {
                let date = timestamp::format_day(dl);
                match (targets.manuscript, remaining_days, ms_count) {
                    (_, None, _) => Some((lang.t_args("target.deadline_passed", &[("date", &date)]), true)),
                    (Some(goal), Some(_), Some(cur)) if cur >= goal.get() => {
                        Some((lang.t_args("target.deadline_met", &[("date", &date)]), false))
                    }
                    (Some(_), Some(0), _) => Some((lang.t_args("target.deadline_no_days", &[("date", &date)]), true)),
                    (Some(_), Some(days), _) => {
                        let daily = daily_needed.unwrap_or(0);
                        Some((
                            lang.t_args(
                                "target.deadline_pace",
                                &[
                                    ("date", &date),
                                    ("days", &i18n::format_int(days)),
                                    ("daily", &lang.format_chars(daily)),
                                ],
                            ),
                            false,
                        ))
                    }
                    _ => None,
                }
            } else {
                None
            };
            let control =
                div().w(px(Self::NUMBER_W)).child(Self::field(&dl_in).aria_label(lang.t("target.deadline")));
            out.push(Entry {
                terms: terms_of(&["target.deadline", "settings.targets"]),
                element: Self::row_with_hint(
                    c,
                    "tg-deadline",
                    lang.t("target.deadline"),
                    hint,
                    control,
                    targets.deadline.is_some(),
                    cx,
                    move |this, window, cx| {
                        this.deadline_invalid = false;
                        dl_reset.update(cx, |i, cx| i.set_value("", window, cx));
                        this.update_project_targets(cx, |t| t.deadline = None);
                    },
                ),
            });
        }

        // A segmented control any number of whose days can be chosen, each
        // chosen one raised as a chosen segment is.
        let mut days_row = widgets::segment_track(c).id("tg-writing-days").role(Role::Group);
        for (i, day) in Weekday::ALL.into_iter().enumerate() {
            let on = targets.writing_days.contains(day);
            let b = widgets::button(SharedString::from(format!("tg-day-{i}"))).large().px_3().min_w(px(40.0));
            days_row = days_row.child(
                widgets::segment(b, on, cx)
                    .h(scale::PAGE_SEGMENT)
                    .label(lang.t(day.key()))
                    .toggled(on)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_project_targets(cx, |t| t.writing_days.toggle(day));
                    })),
            );
        }
        out.push(Entry {
            terms: terms_of(&["target.writing_days", "settings.targets"]),
            element: Self::row_with_reset(
                c,
                "tg-writing-days",
                lang.t("target.writing_days"),
                days_row,
                targets.writing_days != WeekdaySet::ALL,
                cx,
                |this, _, cx| this.update_project_targets(cx, |t| t.writing_days = WeekdaySet::ALL),
            ),
        });

        let session_mode = match targets.session {
            None => SessionTargetMode::None,
            Some(SessionTarget::Fixed(_)) => SessionTargetMode::Fixed,
            Some(SessionTarget::Daily) => SessionTargetMode::Daily,
        };
        let mode_options = vec![
            (SessionTargetMode::None, lang.t("meta.none"), true),
            (SessionTargetMode::Fixed, lang.t("target.session_fixed"), true),
            (SessionTargetMode::Daily, lang.t("target.session_daily"), true),
        ];
        let sf_for_mode = self.session_fixed.clone();
        let mode_control = widgets::page_choices("tg-session-mode", mode_options, session_mode, cx, move |this, m, window, cx| {
            match m {
                SessionTargetMode::None => this.update_project_targets(cx, |t| t.session = None),
                SessionTargetMode::Fixed => {
                    let existing = sf_for_mode
                        .as_ref()
                        .and_then(|i| widgets::parse_count(i.read(cx).value().as_ref()))
                        .filter(|&n| n > 0)
                        .unwrap_or(1000);
                    if let Some(i) = &sf_for_mode {
                        i.update(cx, |s, cx| s.set_value(existing.to_string(), window, cx));
                    }
                    this.update_project_targets(cx, |t| t.session = SessionTarget::fixed(existing));
                }
                SessionTargetMode::Daily => {
                    this.update_project_targets(cx, |t| t.session = Some(SessionTarget::Daily));
                }
            }
        })
        .justify_end();

        // The fixed count's field before the choices, on one line, so the
        // row keeps its height whichever is chosen.
        let mut session_col = div().flex().items_center().gap_2();
        let mut session_hint = None;
        match session_mode {
            SessionTargetMode::Fixed => {
                if let Some(sf_in) = &self.session_fixed {
                    session_col = session_col.child(
                        div().w(px(120.0)).child(Self::field(sf_in).aria_label(lang.t("target.session_fixed"))),
                    );
                }
            }
            SessionTargetMode::Daily => {
                let note = match daily_needed {
                    Some(n) => lang.t_args("target.daily_live", &[("n", &lang.format_chars(n))]),
                    None => lang.t("target.daily_needs_deadline"),
                };
                session_hint = Some((note, false));
            }
            SessionTargetMode::None => {}
        }
        let session_col = session_col.child(mode_control);
        out.push(Entry {
            terms: terms_of(&[
                "target.session_target",
                "target.session_fixed",
                "target.session_daily",
                "settings.targets",
            ]),
            element: Self::row_with_hint(
                c,
                "tg-session",
                lang.t("target.session_target"),
                session_hint,
                session_col,
                targets.session.is_some(),
                cx,
                |this, _, cx| this.update_project_targets(cx, |t| t.session = None),
            ),
        });

        let session_label = widgets::format_signed_chars(lang, session_count);
        let reset_msg = lang.t("target.session_reset");
        out.push(Entry {
            terms: terms_of(&["target.session", "cmd.reset_session"]),
            element: Self::row_full(
                "tg-reset-session",
                lang.t("target.session"),
                Some(div().ui_body().text_color(c.muted).child(session_label).into_any_element()),
                widgets::button("tg-reset-session-btn")
                    .large()
                    .outline()
                    .label(lang.t("cmd.reset_session"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = this.project.as_ref().and_then(|p| p.upgrade()) {
                            p.update(cx, |p, cx| p.reset_session(cx));
                            cx.emit(SettingsEvent::Notice(reset_msg.clone(), false));
                            cx.notify();
                        }
                    })),
                None,
            ),
        });

        vec![Group::untitled(app), Group::titled("settings.project_targets", out)]
    }

    fn project(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else {
            let none = Entry {
                terms: terms_of(&["settings.no_project"]),
                element: Self::note(c, lang.t("settings.no_project")),
            };
            return vec![Group::untitled(vec![none])];
        };
        let m = p.read(cx).project().manifest().clone();
        let app_assists = cx.global::<EditorConfig>().settings().assists.clone();
        let pa = p.read(cx).effective_assists(cx);
        let mut narou: Vec<(char, char, String)> = vec![('・', '・', lang.t("mark.middle_dot"))];
        narou.extend(ExplicitMark::ALL.iter().map(|x| (x.char(), x.char(), lang.t(x.key()))));
        let mut out = Vec::new();
        let mut groups = Vec::new();
        if let Some(t) = &self.title {
            let name = lang.t("settings.project_title");
            let input = div().w(px(Self::TEXT_W)).child(Self::field(t).aria_label(name.clone()));
            out.push(Entry {
                terms: terms_of(&["settings.project_title"]),
                element: Self::row(c, "ptitle", name, input),
            });
        }
        if let Some(a) = &self.author {
            let name = lang.t("settings.author");
            let input = div().w(px(Self::TEXT_W)).child(Self::field(a).aria_label(name.clone()));
            out.push(Entry {
                terms: terms_of(&["settings.author"]),
                element: Self::row(c, "author", name, input),
            });
        }
        out.push(Entry {
            terms: terms_of(&["settings.default_mode"]),
            element: Self::row(
                c,
                "pmode",
                lang.t("settings.default_mode"),
                Self::choice("pmode", modes(lang), m.default_mode, cx, |this, v, cx| {
                    this.update_project(cx, |m| m.default_mode = v)
                }),
            ),
        });
        groups.push(Group::titled("settings.details", std::mem::take(&mut out)));
        let name = lang.t("settings.keep_marks");
        out.push(Entry {
            terms: terms_of(&["settings.keep_marks"]),
            element: Self::row_with_reset(
                c,
                "keep",
                name.clone(),
                Self::toggle("keep", &name, m.keep_explicit_marks, cx, |this, v, cx| {
                    this.update_project(cx, |m| m.keep_explicit_marks = v)
                }),
                m.keep_explicit_marks,
                cx,
                |this, _, cx| this.update_project(cx, |m| m.keep_explicit_marks = false),
            ),
        });
        out.push(Entry {
            terms: terms_of(&["settings.narou_emphasis"]),
            element: Self::row_with_reset(
                c,
                "narou",
                lang.t("settings.narou_emphasis"),
                Self::mark_choice("narou", narou, m.narou_emphasis, cx, |this, v, cx| {
                    this.update_project(cx, |m| m.narou_emphasis = v)
                }),
                m.narou_emphasis != '・',
                cx,
                |this, _, cx| this.update_project(cx, |m| m.narou_emphasis = '・'),
            ),
        });
        let name = lang.t("settings.separator_blank");
        out.push(Entry {
            terms: terms_of(&["settings.separator_blank"]),
            element: Self::row_with_reset(
                c,
                "sep",
                name.clone(),
                Self::stepper("sep", &name, m.separator_blank_lines.to_string(), cx, |this, d, cx| {
                    this.update_project(cx, |m| {
                        m.separator_blank_lines = (m.separator_blank_lines as i32 + d).clamp(0, 5) as usize
                    })
                }),
                m.separator_blank_lines != 1,
                cx,
                |this, _, cx| this.update_project(cx, |m| m.separator_blank_lines = 1),
            ),
        });
        if let Some(s) = self.separator.clone() {
            let s_reset = s.clone();
            out.push(Entry {
                terms: terms_of(&["settings.separator_line"]),
                element: Self::row_with_reset(
                    c,
                    "sepline",
                    lang.t("settings.separator_line"),
                    div()
                        .w(px(Self::TEXT_W))
                        .child(Self::field(&s).aria_label(lang.t("settings.separator_line"))),
                    !m.separator_line.is_empty(),
                    cx,
                    move |this, window, cx| {
                        s_reset.update(cx, |i, cx| i.set_value("", window, cx));
                        this.update_project(cx, |m| m.separator_line.clear());
                    },
                ),
            });
        }
        groups.push(Group::titled("settings.export", std::mem::take(&mut out)));
        let use_app_name = lang.t("settings.use_app_assists");
        out.push(Entry {
            terms: terms_of(&["settings.use_app_assists", "settings.assists"]),
            element: Self::row_with_reset(
                c,
                "p-use-app-assists",
                use_app_name.clone(),
                Self::toggle_in("p-use-app-assists", &use_app_name, m.use_app_assists, cx, |this, v, window, cx| {
                    this.set_use_app_assists(v, window, cx);
                }),
                !m.use_app_assists,
                cx,
                |this, window, cx| this.set_use_app_assists(true, window, cx),
            ),
        });
        if !m.use_app_assists {
            let tabs = vec![
                (TabInserts::FullWidthSpace, lang.t("settings.tab_fullwidth")),
                (TabInserts::Tab, lang.t("settings.tab_tab")),
                (TabInserts::Nothing, lang.t("settings.tab_nothing")),
            ];
            out.push(Self::proj_assist_toggle(
                c,
                "settings.bracket_pairing",
                "p-pairing",
                pa.bracket_pairing,
                app_assists.bracket_pairing,
                cx,
                |a, v| a.bracket_pairing = v,
            ));
            if let Some(pp) = self.proj_pairs.clone() {
                let def_pairs = app_assists.pairs.clone();
                let pp_reset = pp.clone();
                out.push(Entry {
                    terms: terms_of(&["settings.pairs"]),
                    element: Self::row_with_reset(
                        c,
                        "p-pairs",
                        lang.t("settings.pairs"),
                        div().w(px(Self::TEXT_W)).child(Self::field(&pp).aria_label(lang.t("settings.pairs"))),
                        pa.pairs != app_assists.pairs,
                        cx,
                        move |this, window, cx| {
                            let v = def_pairs.clone();
                            pp_reset.update(cx, |i, cx| i.set_value(v.clone(), window, cx));
                            this.update_project_assists(cx, |a| a.pairs = v);
                        },
                    ),
                });
            }
            out.push(Self::proj_assist_toggle(
                c,
                "settings.wrap_selection",
                "p-wrap",
                pa.wrap_selection,
                app_assists.wrap_selection,
                cx,
                |a, v| a.wrap_selection = v,
            ));
            out.push(Self::proj_assist_toggle(
                c,
                "settings.convert_notation",
                "p-conv",
                pa.convert_notation,
                app_assists.convert_notation,
                cx,
                |a, v| a.convert_notation = v,
            ));
            out.push(Self::proj_assist_toggle(
                c,
                "settings.indent_manuscript",
                "p-indm",
                pa.indent_manuscript,
                app_assists.indent_manuscript,
                cx,
                |a, v| a.indent_manuscript = v,
            ));
            out.push(Self::proj_assist_toggle(
                c,
                "settings.indent_elsewhere",
                "p-inde",
                pa.indent_elsewhere,
                app_assists.indent_elsewhere,
                cx,
                |a, v| a.indent_elsewhere = v,
            ));
            out.push(Self::proj_assist_toggle(
                c,
                "settings.indent_pasted",
                "p-indp",
                pa.indent_pasted,
                app_assists.indent_pasted,
                cx,
                |a, v| a.indent_pasted = v,
            ));
            out.push(Self::proj_assist_toggle(
                c,
                "settings.warn_period",
                "p-warn",
                pa.warn_period,
                app_assists.warn_period,
                cx,
                |a, v| a.warn_period = v,
            ));
            if let Some(pc) = self.proj_closing.clone() {
                let def_closing = app_assists.warn_closing.clone();
                let pc_reset = pc.clone();
                out.push(Entry {
                    terms: terms_of(&["settings.warn_closing"]),
                    element: Self::row_with_reset(
                        c,
                        "p-closing",
                        lang.t("settings.warn_closing"),
                        div()
                            .w(px(Self::TEXT_W))
                            .child(Self::field(&pc).aria_label(lang.t("settings.warn_closing"))),
                        pa.warn_closing != app_assists.warn_closing,
                        cx,
                        move |this, window, cx| {
                            let v = def_closing.clone();
                            pc_reset.update(cx, |i, cx| i.set_value(v.clone(), window, cx));
                            this.update_project_assists(cx, |a| a.warn_closing = v);
                        },
                    ),
                });
            }
            let def_tab = app_assists.tab_inserts;
            let mut tab_terms = terms_of(&["settings.tab_inserts"]);
            tab_terms.extend(tabs.iter().map(|(_, l)| l.clone()));
            out.push(Entry {
                terms: tab_terms,
                element: Self::row_with_reset(
                    c,
                    "p-tab",
                    lang.t("settings.tab_inserts"),
                    Self::choice("p-tab", tabs, pa.tab_inserts, cx, |this, v, cx| {
                        this.update_project_assists(cx, |a| a.tab_inserts = v)
                    }),
                    pa.tab_inserts != def_tab,
                    cx,
                    move |this, _, cx| this.update_project_assists(cx, |a| a.tab_inserts = def_tab),
                ),
            });
        }
        groups.push(Group::titled("settings.assists", out));
        if let Some(v) = &self.values {
            let mut terms = terms_of(&["field.label", "field.status", "inspector.keywords"]);
            terms.push(m.label_title.clone());
            terms.push(m.status_title.clone());
            groups.push(Group::bare(Entry { terms, element: v.clone().into_any_element() }));
        }
        if let Some(cf) = &self.custom_fields {
            let mut keys: Vec<&str> = vec!["settings.custom_fields", "settings.add_custom_field"];
            keys.extend(CustomFieldType::ALL.iter().map(|t| t.key()));
            let mut terms = terms_of(&keys);
            for f in &m.custom_fields {
                terms.push(f.name.clone());
            }
            groups.push(Group::bare(Entry { terms, element: cf.clone().into_any_element() }));
        }
        groups
    }

    /// Settings ▸ Editor ▸ Imported fonts: adding a font file, and the
    /// fonts added so far.
    fn imported_fonts(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let registry = cx.global::<EditorConfig>().engine().fonts.clone();
        let imported: Vec<_> =
            registry.families().into_iter().filter(|f| matches!(f.id, FamilyId::Imported(_))).collect();
        let mut out = Vec::new();
        out.push(Entry {
            terms: terms_of(&["fonts.add", "fonts.imported_help"]),
            element: Self::line()
                .justify_between()
                .gap_6()
                .child(div().flex_1().min_w_0().ui_body().text_color(c.muted).child(lang.t("fonts.imported_help")))
                .child(
                    widgets::button("fonts-add")
                        .large()
                        .outline()
                        .icon(IconName::Plus)
                        .label(lang.t("fonts.add"))
                        .on_click(cx.listener(|this, _, window, cx| this.prompt_add_font(window, cx))),
                )
                .into_any_element(),
        });
        if let Some((msg, is_error)) = &self.font_notice {
            let color = if *is_error { c.danger } else { c.muted };
            out.push(Entry {
                terms: terms_of(&["fonts.add"]),
                element: Self::line().ui_body().text_color(color).child(msg.clone()).into_any_element(),
            });
        }
        if let Some(col) = &self.pending_collection {
            let any_checked = col.faces.iter().any(|(_, on)| *on);
            let mut faces = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(widgets::strong(
                    div().ui_page().child(lang.t_args("fonts.collection_title", &[("file", &col.file_name)])),
                ));
            for (i, (face, checked)) in col.faces.iter().enumerate() {
                let family = if face.family.is_empty() { col.file_name.clone() } else { face.family.clone() };
                let style = if face.style.is_empty() { face.weight.to_string() } else { face.style.clone() };
                let label = format!("{family} — {style} ({})", face.weight);
                faces = faces.child(
                    Checkbox::new(SharedString::from(format!("font-col-face-{i}")))
                        .large()
                        .checked(*checked)
                        .label(label)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| this.toggle_collection_face(i, *on, cx))),
                );
            }
            faces = faces.child(
                div()
                    .pt_1()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        widgets::button("font-col-cancel")
                            .large()
                            .ghost()
                            .label(lang.t("common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_collection_import(cx))),
                    )
                    .child(
                        widgets::button("font-col-confirm")
                            .large()
                            .primary()
                            .disabled(!any_checked)
                            .label(lang.t("fonts.collection_import"))
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_collection_import(cx))),
                    ),
            );
            out.push(Entry {
                terms: terms_of(&["fonts.add", "fonts.collection_import"]),
                element: div().px_4().py_3().child(faces).into_any_element(),
            });
        }
        if imported.is_empty() {
            out.push(Entry { terms: terms_of(&["fonts.none_imported"]), element: Self::note(c, lang.t("fonts.none_imported")) });
        } else {
            let remove_label = lang.t("fonts.remove");
            for (i, fam) in imported.into_iter().enumerate() {
                let id = fam.id.clone();
                let preview_family = fonts_ui::ensure_gpui_family(&fam.id, cx);
                let mut terms = terms_of(&["fonts.remove", "fonts.badge.imported"]);
                terms.push(fam.name.clone());
                out.push(Entry {
                    terms,
                    element: div()
                        .px_4()
                        .py_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_4()
                                .child(div().min_w_0().ui_page().truncate().child(fam.name.clone()))
                                .child(
                                    widgets::button(SharedString::from(format!("font-remove-{i}")))
                                        .large()
                                        .ghost()
                                        .icon(gpui_kit::assets::IconName::Trash)
                                        .label(remove_label.clone())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_imported_font(id.clone(), cx);
                                        })),
                                ),
                        )
                        .child(fonts_ui::render_dual_preview(c, preview_family, lang))
                        .into_any_element(),
                });
            }
        }
        out
    }

    fn groups_for(&mut self, category: Category, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        match category {
            Category::General => self.general(c, cx),
            Category::Editor => self.editor(c, cx),
            Category::Writing => self.writing(c, cx),
            Category::Views => self.views(c, cx),
            Category::Targets => self.targets(c, cx),
            Category::Focus => self.focus_presets(c, cx),
            Category::Keyboard => vec![Group::bare(Entry {
                terms: terms_of(&["settings.keyboard", "cmd.open_keyboard_shortcuts", "shortcuts.reset_all"]),
                element: self.shortcuts.clone().into_any_element(),
            })],
            Category::Project => self.project(c, cx),
        }
    }

    /// The groups of `category` that answer `q`: every one when the tab's
    /// own name does.
    fn matching_groups(&mut self, category: Category, q: &str, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let groups = self.groups_for(category, c, cx);
        if matches_terms(q, &terms_of(&[category.key()])) { groups } else { filter_groups(groups, q) }
    }

    fn render_group(c: &Chrome, g: Group, cx: &App) -> AnyElement {
        let elements = g.entries.into_iter().map(|e| e.element);
        let group = if g.card {
            Self::group(c, g.title.map(|t| cx.t(t)), elements)
        } else {
            div().flex().flex_col().gap_6().children(elements)
        };
        match g.marker {
            Some(marker) => div().flex().flex_col().child(marker).child(group).into_any_element(),
            None => group.into_any_element(),
        }
    }

    /// Whether every tab can show its name beside its icon in `room`.
    fn tab_names_fit(names: &[String], room: f32, window: &mut Window, cx: &App) -> bool {
        let mut font = crate::app::interface_font(cx);
        // The chosen tab's name is bold, so measure every name as it.
        font.weight = gpui_kit::FontWeight::BOLD;
        let text = window.text_system().clone();
        let gaps = 4.0 * (names.len().saturating_sub(1)) as f32;
        // The track's padding and edge, and each tab's padding, icon and gap.
        let mut width = 2.0 * 5.0 + gaps;
        for name in names {
            let run = gpui_kit::TextRun {
                len: name.len(),
                font: font.clone(),
                color: gpui_kit::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = text.shape_line(SharedString::from(name.clone()), scale::PAGE, &[run], None);
            width += line.width.as_f32() + 2.0 * 14.0 + 16.0 + 8.0;
        }
        width <= room
    }

    /// The bar of tabs: each a pill with its icon and name, or its icon
    /// alone with the name in a tooltip where the names don't all fit. A
    /// search lights none, as its results come from all of them.
    fn tab_bar(&self, searching: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let names: Vec<String> = Category::ALL.iter().map(|k| lang.t(k.key())).collect();
        let room = window.viewport_size().width.as_f32() - 2.0 * Self::MARGIN;
        let named = Self::tab_names_fit(&names, room, window, cx);
        let mut bar = div()
            .id("settings-tabs")
            .role(Role::TabList)
            .aria_label(lang.t("settings.title"))
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .p_1()
            .rounded_full()
            .border_1()
            .border_color(c.card_edge)
            .bg(c.card);
        for (i, (k, name)) in Category::ALL.into_iter().zip(names).enumerate() {
            let sel = !searching && self.category == k;
            let tip = name.clone();
            // The name in bold, unseen, holds the tab at the width it takes
            // when chosen, so choosing a tab doesn't shift the bar.
            let label = div()
                .relative()
                .child(widgets::strong(div().ui_page().invisible()).child(name.clone()))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .justify_center()
                        .map(|d| if sel { widgets::strong(d.ui_page()) } else { d.ui_page() })
                        .child(name.clone()),
                );
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("cat-{i}")))
                    .debug_selector(move || format!("cat-{i}"))
                    .role(Role::Tab)
                    .aria_label(name)
                    .aria_selected(sel)
                    .h(px(Self::TAB_H))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded_full()
                    .cursor_pointer()
                    .map(|d| if named { d.px(px(14.0)) } else { d.w(px(Self::TAB_H)) })
                    .text_color(if sel { widgets::chosen_ink(&c) } else { widgets::offered_ink(&c) })
                    .when(sel, |d| d.bg(c.selected))
                    .when(!sel, |d| d.hover(|d| d.bg(c.hover).text_color(c.fg)))
                    .child(k.icon())
                    .when(named, |d| d.child(label))
                    .when(!named, |d| d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)))
                    .on_click(cx.listener(move |this, _, window, cx| this.show(k, window, cx))),
            );
        }
        bar.into_any_element()
    }

    /// The fixed head of the page: Back and the search field over the tabs.
    fn header(&self, searching: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let c = chrome(cx);
        let back = widgets::button("settings-back")
            .debug_selector(|| "settings-back".into())
            .ghost()
            .large()
            .h(scale::PAGE_SEARCH)
            .icon(IconName::ArrowLeft)
            .label(lang.t("common.back"))
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .key_tip(lang.t("settings.close"), "ruqoku::CloseSettings", cx);
        // The keys that reach the field, at its end while it's empty.
        let platform = widgets::key_platform(cx);
        let keys = self
            .search
            .read(cx)
            .value()
            .is_empty()
            .then(|| widgets::shortcut(cx, "ruqoku::FocusSettingsSearch"))
            .flatten()
            .map(|k| widgets::key_caps_sized(&k, platform, &c, 22.0));
        let search = Input::new(&self.search)
            .large()
            .h(scale::PAGE_SEARCH)
            .py_0()
            .cleanable(true)
            .prefix(Icon::new(IconName::Search).text_color(c.muted))
            .when_some(keys, |i, keys| i.suffix(keys));
        div()
            .flex_none()
            .px(px(Self::MARGIN))
            .pt_4()
            .pb_3()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(c.border)
            .child(
                div()
                    .w_full()
                    .max_w(px(Self::COLUMN_W))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(back)
                    .child(div().flex_1().min_w_0().child(search)),
            )
            .child(self.tab_bar(searching, window, cx))
    }

    /// One tab's matches under a search: the tab's name over its groups.
    fn results(c: &Chrome, category: Category, groups: Vec<Group>, cx: &App) -> AnyElement {
        let title = div()
            .flex()
            .items_center()
            .gap_2()
            .text_color(c.muted)
            .child(category.icon())
            .child(widgets::strong(div().ui_heading()).child(cx.t(category.key())));
        div()
            .id(SharedString::from(format!("results-{}", category.key())))
            .role(Role::Group)
            .aria_label(cx.t(category.key()))
            .flex()
            .flex_col()
            .gap_4()
            .child(title)
            .children(groups.into_iter().map(|g| Self::render_group(c, g, cx)))
            .into_any_element()
    }

    /// The notice that settings.toml could not be read, over an
    /// application setting's cards.
    fn settings_unreadable(c: &Chrome, cx: &App) -> Option<AnyElement> {
        let SettingsFile::Unreadable { path, error } = &cx.global::<AppFiles>().settings else { return None };
        let lang = cx.lang();
        let heading = lang.t_args("settings.unreadable", &[("path", &path.display().to_string())]);
        Some(Self::unreadable_notice(c, heading, error.clone(), lang.t("settings.unsaved"), cx).into_any_element())
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_preset_editor(window, cx);
        let lang = cx.lang();
        let c = chrome(cx);
        let query = self.search.read(cx).value().to_string();
        let searching = !query.trim().is_empty();
        let remaining = crate::motion::change(
            "settings-section", (!searching).then_some(self.category), crate::motion::PANEL, window, cx,
        );

        let (sections, app_settings): (Vec<AnyElement>, bool) = if searching {
            let mut out = Vec::new();
            let mut any_app = false;
            for k in Category::ALL {
                let groups = self.matching_groups(k, &query, &c, cx);
                if !groups.is_empty() {
                    any_app |= k.is_app_setting();
                    out.push(Self::results(&c, k, groups, cx));
                }
            }
            if out.is_empty() {
                out.push(
                    div()
                        .py_10()
                        .flex()
                        .justify_center()
                        .ui_page()
                        .text_color(c.muted)
                        .child(lang.t("settings.search_none"))
                        .into_any_element(),
                );
            }
            (out, any_app)
        } else {
            let groups = self.groups_for(self.category, &c, cx);
            (groups.into_iter().map(|g| Self::render_group(&c, g, cx)).collect(), self.category.is_app_setting())
        };
        let unreadable = app_settings.then(|| Self::settings_unreadable(&c, cx)).flatten();
        let header = self.header(searching, window, cx);
        let body = div()
            .id("settings-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(Self::MARGIN))
            .pt_6()
            .pb_12()
            .flex()
            .flex_col()
            .items_center()
            .child(crate::motion::rise(
                div()
                    .w_full()
                    .max_w(px(Self::COLUMN_W))
                    .flex()
                    .flex_col()
                    .gap(px(if searching { 40.0 } else { 24.0 }))
                    .children(unreadable)
                    .children(sections),
                remaining,
            ));
        div()
            .key_context(SETTINGS)
            .track_focus(&self.focus)
            // Escape clears a search first, and closes settings once there
            // is none.
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| {
                if this.search.read(cx).value().is_empty() {
                    this.close(window, cx);
                } else {
                    this.clear_search(window, cx);
                }
            }))
            .on_action(cx.listener(Self::focus_search))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            // A single-line field passes Enter on once it has taken it; were
            // nothing to take it here, it would type over a selected value.
            .on_action(|_: &Enter, _, _| {})
            .size_full()
            .flex()
            .flex_col()
            // The ground the cards stand a step above.
            .bg(c.surround)
            .text_color(c.fg)
            .child(widgets::title_bar_with(
                crate::menus::title_bar_start(window, cx),
                widgets::title_bar_title(lang.t("settings.title")),
                div(),
            ))
            .child(header)
            .child(body)
    }
}
