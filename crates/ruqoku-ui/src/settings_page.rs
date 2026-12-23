use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Global, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, prelude::*, px, rgb,
};

use ruqoku_core::doc::ExplicitMark;
use ruqoku_core::font::FamilyId;
use ruqoku_core::fuzzy;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::names::RubyRule;
use ruqoku_core::project::{CustomFieldType, WritingMode};
use ruqoku_core::save_queue::{Folder, SaveQueue};
use ruqoku_core::settings::{
    AppSettings, AssistSettings, BoundaryStyle, CardLabel, DAY_START_HOUR, GridDirection, HeadNotes, ModeAppearance,
    READING_SPEED, SNAPSHOT_LIMIT, TabInserts, Tcy, TreeBadge, TreeLabel, paths,
};
use ruqoku_core::targets::{ProjectTargets, SessionTarget, Weekday, WeekdaySet};
use ruqoku_core::text::Strictness;
use ruqoku_core::timestamp;
use ruqoku_editor::{EditorConfig, EditorView, Translate};
use ruqoku_editor::keymap::context::SETTINGS;
use ruqoku_text::{
    FaceInfo, IssueSeverity, SystemFontEntry, faces_in_file, import_font_file, remove_imported_family,
};

use crate::actions::*;
use crate::page::{self, Go, StrokeGroup};
use crate::custom_field_settings::CustomFieldSettings;
use crate::fonts_ui::{self, SystemCatalogue};
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::{self, TypeScale};
use crate::shortcuts::ShortcutEditor;
use crate::stats_popover::deadline_note;
use crate::theme::{Chrome, chrome};
use crate::value_settings::ValueSettings;
use crate::widgets::{self, IconButton};
use crate::widgets::Named;

mod about;
mod backups;
mod discord;
mod fonts;
mod given;
pub(crate) mod look;
mod paper;
mod presets;
mod rows;

pub(crate) use rows::GUTTER;
use rows::{Entry, Group, Shown, f32_changed, mark_found, matches_terms, only_found, terms_of};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    General,
    /// Its colours, its font and how much of it stays on the screen.
    Look,
    Editor,
    Writing,
    Views,
    Targets,
    Focus,
    Keyboard,
    Project,
}

impl Category {
    const ALL: [Category; 9] = [
        Category::General,
        Category::Look,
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
            Category::Look => "settings.look",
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
        match self {
            Category::General => Lucide::SlidersHorizontal.into(),
            Category::Look => Lucide::Palette.into(),
            Category::Editor => Lucide::Type.into(),
            Category::Writing => Lucide::PenLine.into(),
            Category::Views => Lucide::LayoutGrid.into(),
            Category::Targets => Lucide::Target.into(),
            Category::Focus => Lucide::Maximize.into(),
            Category::Keyboard => Lucide::Keyboard.into(),
            Category::Project => IconName::BookOpen.into(),
        }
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
    ProjectRenamed,
    Notice(String, bool),
}

pub struct SettingsPage {
    focus: FocusHandle,
    category: Category,
    mode: WritingMode,
    project: Option<WeakEntity<ProjectModel>>,
    search: Entity<InputState>,
    tabs: Vec<FocusHandle>,
    body: page::Body,
    /// The title of a group the next frame scrolls to.
    reveal: Option<&'static str>,
    /// Which row each group of the open tab starts with.
    starts: Vec<usize>,
    /// In each tab, the first row the search found.
    first_found: Vec<Option<usize>>,
    /// Whether the rows being made are for the screen, or only for the band.
    drawing: bool,
    look: look::Look,
    font_search: Entity<InputState>,
    preset_font_search: Entity<InputState>,
    font_scroll: gpui_kit::UniformListScrollHandle,
    preset_font_scroll: gpui_kit::UniformListScrollHandle,
    /// The font each font list last brought into sight.
    fonts_revealed: std::collections::HashMap<&'static str, Option<FamilyId>>,
    /// A sample of writing as the editor settings set it out.
    preview: Entity<EditorView>,
    editor_backdrop: Option<paper::BackdropEditor>,
    /// The focus-mode preset shown; `None`: the default one.
    preset: Option<String>,
    preset_editor: Option<presets::PresetEditor>,
    preset_error: Option<String>,
    preset_list: FocusHandle,
    preset_scroll: ScrollHandle,
    /// A sample of writing in the shown preset's look.
    preset_preview: Entity<EditorView>,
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
    defaults: Option<Entity<crate::templates::Defaults>>,
    deadline: Option<Entity<InputState>>,
    deadline_invalid: bool,
    session_fixed: Option<Entity<InputState>>,
    values: Option<Entity<ValueSettings>>,
    custom_fields: Option<Entity<CustomFieldSettings>>,
    shortcuts: Entity<ShortcutEditor>,
    given: given::Given,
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
    pub recent: PathBuf,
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
                tracing::warn!(error = %e, "some settings could not be read; using their defaults");
                SettingsFile::Unreadable { path: settings, error: e.to_string().trim_end().to_string() }
            }
        };
        let recent = ruqoku_core::recent::RecentList::path();
        (AppFiles { queue: Arc::new(SaveQueue::new()), settings, keymap, recent }, values)
    }

    pub fn settings_unreadable(&self) -> bool {
        matches!(self.settings, SettingsFile::Unreadable { .. })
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

fn tab_inserts(lang: Lang) -> Vec<(TabInserts, String)> {
    vec![
        (TabInserts::FullWidthSpace, lang.t("settings.tab_fullwidth")),
        (TabInserts::Tab, lang.t("settings.tab_tab")),
        (TabInserts::Nothing, lang.t("settings.tab_nothing")),
    ]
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
                    this.body.top(false, cx);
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
            cx.observe_global::<SystemCatalogue>(|_, cx| cx.notify()),
            cx.observe_global::<crate::discord::Status>(|_, cx| cx.notify()),
            cx.observe_global::<crate::updates::UpdateCheck>(|_, cx| cx.notify()),
        ];
        subs.push(cx.subscribe(&pairs, |this: &mut Self, i, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) && !this.given.untouched(&i, cx) {
                let v = i.read(cx).value().to_string();
                if v.chars().count() % 2 == 0 {
                    this.given.keep(&i, cx);
                    update_settings(cx, |s| s.assists.pairs = v);
                    this.changed(cx);
                }
            }
        }));
        subs.push(cx.subscribe(&closing, |this: &mut Self, i, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) && !this.given.untouched(&i, cx) {
                let v = i.read(cx).value().to_string();
                this.given.keep(&i, cx);
                update_settings(cx, |s| s.assists.warn_closing = v);
                this.changed(cx);
            }
        }));
        let (mut title, mut author, mut separator, mut values, mut custom_fields) = (None, None, None, None, None);
        let (mut proj_pairs, mut proj_closing) = (None, None);
        let (mut ms_target, mut deadline, mut session_fixed) = (None, None, None);
        let mut defaults = None;
        let mut paper = None;
        let mut editor_backdrop = None;
        if let Some(p) = project.as_ref().and_then(|p| p.upgrade()) {
            let editor_paper = p.read(cx).paper.clone();
            editor_backdrop = Some(paper::BackdropEditor::new(window, cx));
            subs.push(cx.observe(&editor_paper, |_, _, cx| cx.notify()));
            paper = Some(editor_paper);
            // The Discord preview may open before the first manuscript count finishes.
            subs.push(cx.subscribe(&p, |_, _, event, cx| {
                if matches!(event, ProjectEvent::Counted | ProjectEvent::TextChanged(_)) {
                    cx.notify();
                }
            }));
            let m = p.read(cx).project().manifest().clone();
            defaults = Some(cx.new(|cx| crate::templates::Defaults::new(p.clone(), m.manuscript.clone(), window, cx)));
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
                if matches!(ev, InputEvent::Change) && !this.given.untouched(&i, cx) {
                    let Some(p) = this.project.as_ref().and_then(|p| p.upgrade()) else { return };
                    if p.read(cx).project().manifest().use_app_assists {
                        return;
                    }
                    let v = i.read(cx).value().to_string();
                    if v.chars().count() % 2 == 0 {
                        this.given.keep(&i, cx);
                        this.update_project_assists(cx, |a| a.pairs = v);
                    }
                }
            }));
            subs.push(cx.subscribe(&pc, |this: &mut Self, i, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) && !this.given.untouched(&i, cx) {
                    let Some(p) = this.project.as_ref().and_then(|p| p.upgrade()) else { return };
                    if p.read(cx).project().manifest().use_app_assists {
                        return;
                    }
                    let v = i.read(cx).value().to_string();
                    this.given.keep(&i, cx);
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
        let body = page::Body::default();
        let shortcuts = cx.new(|cx| ShortcutEditor::new(body.clone(), window, cx));
        SettingsPage {
            focus: cx.focus_handle(),
            tabs: Category::ALL.iter().map(|_| cx.focus_handle()).collect(),
            category: Category::General,
            mode: WritingMode::Vertical,
            project,
            search,
            body,
            reveal: None,
            starts: Vec::new(),
            first_found: Vec::new(),
            drawing: false,
            look: look::Look::default(),
            font_search,
            preset_font_search,
            font_scroll: gpui_kit::UniformListScrollHandle::new(),
            preset_font_scroll: gpui_kit::UniformListScrollHandle::new(),
            fonts_revealed: Default::default(),
            preview: fonts::sample_view(paper, window, cx),
            editor_backdrop,
            preset: None,
            preset_editor: None,
            preset_error: None,
            preset_list: cx.focus_handle().tab_stop(true),
            preset_scroll: ScrollHandle::new(),
            preset_preview: fonts::sample_view(None, window, cx),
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
            defaults,
            deadline,
            deadline_invalid: false,
            session_fixed,
            values,
            custom_fields,
            shortcuts,
            given: given::Given::default(),
            _subs: subs,
        }
    }

    /// Shows in each field what its setting has become elsewhere.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = &cx.global::<EditorConfig>().settings().assists;
        let mut fields = vec![
            (Some(self.pairs.clone()), app.pairs.clone()),
            (Some(self.closing.clone()), app.warn_closing.clone()),
        ];
        if let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) {
            let p = p.read(cx);
            let (m, assists) = (p.project().manifest(), p.effective_assists(cx));
            fields.extend([
                (self.title.clone(), m.title.clone()),
                (self.author.clone(), m.author.clone()),
                (self.separator.clone(), m.separator_line.clone()),
                (self.ms_target.clone(), m.targets.manuscript.map(|n| n.get().to_string()).unwrap_or_default()),
                (self.deadline.clone(), m.targets.deadline.map(timestamp::format_day).unwrap_or_default()),
                (self.proj_pairs.clone(), assists.pairs),
                (self.proj_closing.clone(), assists.warn_closing),
            ]);
            // Hidden for another kind of target, it keeps its number.
            if let Some(SessionTarget::Fixed(n)) = m.targets.session {
                fields.push((self.session_fixed.clone(), n.get().to_string()));
            }
        }
        for (field, now) in fields {
            if let Some(field) = field {
                self.given.follow(&field, &now, window, cx);
            }
        }
    }

    fn commit_field(&mut self, field: ProjectField, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        if self.given.untouched(input, cx) {
            return;
        }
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
        self.given.keep(input, cx);
        self.update_project(cx, |m| match field {
            ProjectField::Title => m.title = v,
            ProjectField::Author => m.author = v,
            ProjectField::Separator => m.separator_line = v,
        });
        if matches!(field, ProjectField::Title) {
            cx.emit(SettingsEvent::ProjectRenamed);
        }
    }

    fn update_project_targets(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ProjectTargets)) {
        if let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) {
            p.update(cx, |p, cx| p.update_targets(cx, f));
            cx.notify();
        }
    }

    fn commit_ms_target(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        if self.given.untouched(input, cx) {
            return;
        }
        let raw = input.read(cx).value().trim().to_string();
        let next = if raw.is_empty() {
            Some(None)
        } else {
            widgets::parse_count(&raw).map(NonZeroUsize::new)
        };
        if let Some(val) = next
            && p.read(cx).project().manifest().targets.manuscript != val
        {
            self.given.keep(input, cx);
            self.update_project_targets(cx, |t| t.manuscript = val);
        }
    }

    fn commit_deadline(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        if self.given.untouched(input, cx) {
            return;
        }
        let raw = input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.deadline_invalid = false;
            if p.read(cx).project().manifest().targets.deadline.is_some() {
                self.given.keep(input, cx);
                self.update_project_targets(cx, |t| t.deadline = None);
            }
            cx.notify();
            return;
        }
        match timestamp::parse_day(&raw) {
            Some(day) => {
                self.deadline_invalid = false;
                if p.read(cx).project().manifest().targets.deadline != Some(day) {
                    self.given.keep(input, cx);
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
        if !matches!(p.read(cx).project().manifest().targets.session, Some(SessionTarget::Fixed(_)))
            || self.given.untouched(input, cx)
        {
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
            self.given.keep(input, cx);
            self.update_project_targets(cx, |t| t.session = val);
        }
    }

    pub fn commit_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(defaults) = &self.defaults {
            defaults.update(cx, |d, cx| d.commit(cx));
        }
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

    pub fn font_search(&self) -> &Entity<InputState> {
        &self.font_search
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

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn shortcuts(&self) -> &Entity<ShortcutEditor> {
        &self.shortcuts
    }

    fn show(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        self.close_look_dialog(window, cx);
        self.shortcuts.update(cx, |s, cx| s.stop_recording(cx));
        if !self.search.read(cx).value().is_empty() {
            self.clear_search(window, cx);
        }
        // A field on the tab being left is not drawn once it goes, and keys
        // sent to a handle that isn't drawn reach none of the page's
        // actions, so the page takes the focus. The search field stays.
        let searching = self.search.read(cx).focus_handle(cx).is_focused(window);
        if !searching && self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        self.category = category;
        self.body.top(false, cx);
        self.fonts_revealed.clear();
        cx.notify();
    }

    /// Leads to what stroke `at` of the open tab stands for.
    fn show_row(&mut self, at: usize, smooth: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.category == Category::Keyboard {
            self.shortcuts.update(cx, |s, cx| s.uncover(at, window, cx));
        }
        self.body.show(at, smooth, cx);
    }

    /// Shows a tab, at the first row a search found on it.
    fn show_found(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        let searching = !self.search.read(cx).value().trim().is_empty();
        let mut tabs = Category::ALL.into_iter().zip(self.first_found.iter().copied());
        let found = tabs.find_map(|(k, at)| at.filter(|_| searching && k == category));
        self.show(category, window, cx);
        if let Some(at) = found {
            self.show_row(at, false, window, cx);
        }
    }

    /// Answers a press on the band.
    fn go(&mut self, to: Go, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            Go::Group(g) => {
                if let Some(&at) = self.starts.get(g) {
                    self.show_row(at, true, window, cx);
                }
            }
            Go::Tab(i) => {
                let category = Category::ALL[i];
                if category == self.category && self.search.read(cx).value().trim().is_empty() {
                    self.body.top(true, cx);
                } else {
                    self.show_found(category, window, cx);
                }
                self.tabs[i].focus(window, cx);
            }
        }
        cx.notify();
    }

    /// Puts the keys in the search field, its text selected, so typing
    /// replaces the last search.
    fn focus_search(&mut self, _: &FocusSettingsSearch, window: &mut Window, cx: &mut Context<Self>) {
        if self.look.is_open() {
            return;
        }
        self.search.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    /// Shows the tab before or after. A theme being made would be lost by it.
    fn step_tab(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.look.is_open() {
            self.show_found(self.category.step(by), window, cx);
        }
    }

    fn next_tab(&mut self, _: &NextSettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(1, window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousSettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(-1, window, cx);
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

    fn general(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let lang = cx.lang();
        let mut langs = vec![(None, lang.t("theme.system"))];
        langs.extend(Lang::ALL.map(|l| (Some(l), l.native_name().to_string())));
        let mut lang_terms = terms_of(&["settings.language"]);
        lang_terms.extend(langs.iter().map(|(_, n)| n.clone()));
        let (min, max) = SNAPSHOT_LIMIT;
        let interface = vec![
            Entry {
                terms: lang_terms,
                element: Self::row_with_reset(
                    c,
                    "lang",
                    lang.t("settings.language"),
                    Self::choice("lang", langs, s.language, cx, |this, l, cx| this.set(cx, |s| s.language = l)),
                    s.language != def.language,
                    cx,
                    |this, _, cx| this.set(cx, |s| s.language = None),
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
        .chain(self.backup_group(c, &s, cx))
        .chain([self.discord_group(c, &s, cx)])
        .chain(self.about_groups(c, cx))
        .collect()
    }

    fn render_validation_banner(c: &Chrome, name: &str, issues: &[(IssueSeverity, String)]) -> AnyElement {
        let mut box_el = div()
            .p_3()
            .rounded(px(widgets::CONTROL_RADIUS))
            .bg(c.well)
            .border_1()
            .border_color(c.border)
            .flex()
            .flex_col()
            .gap_1()
            .child(div().ui_body().child(name.to_string()));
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

    fn editor(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let def = AppSettings::default();
        let mode = self.mode;
        let ap = s.appearance(mode).clone();
        let def_ap = ModeAppearance::default_for(mode);
        let modes_entry = Entry {
            // The settings under it are this mode's, so a search for one
            // keeps the switch in sight.
            terms: terms_of(&[
                "settings.mode_for",
                "mode.vertical",
                "mode.horizontal",
                "settings.font",
                "settings.size",
                "settings.line_spacing",
                "settings.letter_spacing",
                "settings.line_length",
                "settings.fit",
            ]),
            element: Self::named_row(
                "emode",
                lang.t("settings.mode_for"),
                Self::choice("emode", modes(lang), mode, cx, |this, m, cx| this.set_mode(m, cx)),
            ),
        };
        let shown = vec![modes_entry, self.preview_entry(c)];
        let font = self.font_entries(c, FontTarget::Mode(mode), Some(ap.font.clone()), Some(def_ap.font.clone()), cx);
        let main = vec![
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
        let paper = self.paper_group(c, cx);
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
            Self::toggle_row(c, "type_menu.ruled_lines", "ruled", s.ruled_lines, def.ruled_lines, cx, |s, v| {
                s.ruled_lines = v
            }),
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
            Self::toggle_row(
                c,
                "settings.underline_names",
                "unames",
                s.underline_names,
                def.underline_names,
                cx,
                |s, v| s.underline_names = v,
            ),
            Self::toggle_row(
                c,
                "settings.underline_every_name",
                "unames-every",
                s.underline_every_name,
                def.underline_every_name,
                cx,
                |s, v| s.underline_every_name = v,
            ),
        ];
        let notes = Self::head_note_rows(c, &s.head_notes, cx);
        let mut groups = vec![Group::untitled(shown)];
        groups.extend(paper);
        groups.extend([
            Group::titled("settings.font", font),
            Group::titled("settings.size_and_spacing", main),
            Group::titled("settings.caret", caret),
            Group::titled("head_notes.title", notes),
            Group::titled("settings.imported_fonts", self.imported_fonts(c, cx)),
        ]);
        groups
    }

    /// The notes in the margin over the text: which kinds, and how much room
    /// they take.
    fn head_note_rows(c: &Chrome, h: &HeadNotes, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let def = HeadNotes::default();
        let kinds: [(&'static str, &'static str, bool, fn(&mut HeadNotes, bool)); 4] = [
            ("head_notes.synopsis", "head-synopsis", h.synopsis, |h, v| h.synopsis = v),
            ("head_notes.revisions", "head-revisions", h.revisions, |h, v| h.revisions = v),
            ("head_notes.foreshadowing", "head-foreshadowing", h.foreshadowing, |h, v| h.foreshadowing = v),
            ("head_notes.links", "head-links", h.links, |h, v| h.links = v),
        ];
        let mut rows = Vec::new();
        for (key, id, on, write) in kinds {
            rows.push(Self::toggle_row(c, key, id, on, true, cx, move |s, v| write(&mut s.head_notes, v)));
        }
        rows.push(Self::toggle_row(c, "head_notes.low", "head-low", h.low, def.low, cx, |s, v| {
            s.head_notes.low = v
        }));
        let options = vec![
            (None, lang.t("settings.automatic")),
            (Some(true), lang.t("settings.always")),
            (Some(false), lang.t("settings.never")),
        ];
        rows.push(Entry {
            terms: terms_of(&["head_notes.marks_only", "head_notes.marks_hint"]),
            element: Self::row_with_hint(
                c,
                "head-marks",
                lang.t("head_notes.marks_only"),
                Some((lang.t("head_notes.marks_hint"), false)),
                Self::choice("head-marks", options, h.marks_only, cx, |this, v, cx| {
                    this.set(cx, |s| s.head_notes.marks_only = v)
                }),
                h.marks_only != def.marks_only,
                cx,
                |this, _, cx| this.set(cx, |s| s.head_notes.marks_only = None),
            ),
        });
        rows
    }

    fn writing(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let a = cx.global::<EditorConfig>().settings().assists.clone();
        vec![
            Group::titled("settings.typesetting", self.typesetting(c, cx)),
            Group::titled("settings.assists", self.assists(c, &a, cx)),
            self.writing_checks(c, &a, &AssistSettings::default(), false, cx),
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

    fn assists(&mut self, c: &Chrome, a: &AssistSettings, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let def = AssistSettings::default();
        let tabs = tab_inserts(lang);
        let def_pairs = def.pairs.clone();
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
            Self::toggle_row(
                c,
                "settings.substitute_marks",
                "substitute-marks",
                a.substitute_marks,
                def.substitute_marks,
                cx,
                |s, v| s.assists.substitute_marks = v,
            ),
            Self::toggle_row(
                c,
                "settings.space_after_marks",
                "space-after-marks",
                a.space_after_marks,
                def.space_after_marks,
                cx,
                |s, v| s.assists.space_after_marks = v,
            ),
            Self::choice_row(c, "settings.tab_inserts", "tab", tabs, a.tab_inserts, def.tab_inserts, cx, |s, v| {
                s.assists.tab_inserts = v
            }),
        ]
    }

    fn writing_checks(
        &self,
        c: &Chrome,
        a: &AssistSettings,
        def: &AssistSettings,
        project: bool,
        cx: &mut Context<Self>,
    ) -> Group {
        let mut toggle = |key: &str, id: &str, on, default, set: fn(&mut AssistSettings, bool)| {
            if project {
                Self::proj_assist_toggle(c, key, &format!("p-{id}"), on, default, cx, set)
            } else {
                Self::toggle_row(c, key, id, on, default, cx, move |s, v| set(&mut s.assists, v))
            }
        };
        let mut rows = vec![
            toggle("settings.warn_paired_marks", "warn-marks", a.warn_paired_marks, def.warn_paired_marks, |a, v| {
                a.warn_paired_marks = v
            }),
            toggle("settings.warn_spacing", "warn-spacing", a.warn_spacing, def.warn_spacing, |a, v| a.warn_spacing = v),
            toggle("settings.warn_indent", "warn-indent", a.warn_indent, def.warn_indent, |a, v| a.warn_indent = v),
            toggle("settings.warn_trailing", "warn-trailing", a.warn_trailing, def.warn_trailing, |a, v| {
                a.warn_trailing = v
            }),
            toggle("settings.warn_period", "warn", a.warn_period, def.warn_period, |a, v| a.warn_period = v),
        ];
        let input = if project { self.proj_closing.clone() } else { Some(self.closing.clone()) };
        if let Some(input) = input {
            let default = def.warn_closing.clone();
            let name = cx.t("settings.warn_closing");
            rows.push(Entry {
                terms: terms_of(&["settings.warn_closing"]),
                element: Self::row_with_reset(
                    c,
                    if project { "p-closing" } else { "closing" },
                    name.clone(),
                    div().w(px(Self::TEXT_W)).child(Self::field(&input).aria_label(name)),
                    a.warn_closing != default,
                    cx,
                    move |this, window, cx| {
                        input.update(cx, |i, cx| i.set_value(default.clone(), window, cx));
                        if project {
                            this.update_project_assists(cx, |a| a.warn_closing = default.clone());
                        } else {
                            this.set(cx, |s| s.assists.warn_closing = default.clone());
                        }
                    },
                ),
            });
        }
        Group::titled("settings.writing_checks", rows)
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
            (GridDirection::Binding, lang.t("settings.cards_binding")),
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
                element: Self::note(c, lang.t("settings.no_project")).into(),
            };
            return vec![Group::untitled(app), Group::titled("settings.project_targets", vec![none])];
        };
        let mut out = Vec::new();

        let targets = p.read(cx).project().manifest().targets.clone();
        let ms_count = p.update(cx, |m, cx| m.manuscript_count(cx));
        let remaining_days = p.read(cx).remaining_writing_days(cx);
        let daily_needed = p.update(cx, |m, cx| m.daily_needed(cx));
        let session_count = p.read(cx).session_count();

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
                // With no manuscript goal there is no pace to give, only
                // that the deadline has passed.
                match targets.manuscript {
                    None if remaining_days.is_some() => None,
                    manuscript => {
                        let met = manuscript.zip(ms_count).is_some_and(|(goal, count)| count >= goal.get());
                        Some(deadline_note(lang, dl, remaining_days, met, daily_needed))
                    }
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
            let b = widgets::button(SharedString::from(format!("tg-day-{i}"))).px_3().min_w(px(40.0));
            days_row = days_row.child(
                widgets::segment(b, on, cx)
                    .h(scale::SEGMENT)
                    .named(lang.t(day.key()))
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
                    .outline()
                    .named(lang.t("cmd.reset_session"))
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

        let mut groups = vec![Group::untitled(app), Group::titled("settings.project_targets", out)];
        if let Some(defaults) = &self.defaults {
            groups.push(Group::titled(
                "sheet.manuscript",
                vec![Entry {
                    terms: terms_of(&["sheet.manuscript", "sheet.defaults", "inspector.target"]),
                    element: defaults.clone().into_any_element().into(),
                }],
            ));
        }
        groups
    }

    fn project(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else {
            let none = Entry {
                terms: terms_of(&["settings.no_project"]),
                element: Self::note(c, lang.t("settings.no_project")).into(),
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
            let element = Self::named_row("ptitle", name, input);
            out.push(Entry { terms: terms_of(&["settings.project_title"]), element });
        }
        if let Some(a) = &self.author {
            let name = lang.t("settings.author");
            let input = div().w(px(Self::TEXT_W)).child(Self::field(a).aria_label(name.clone()));
            out.push(Entry { terms: terms_of(&["settings.author"]), element: Self::named_row("author", name, input) });
        }
        out.push(Entry {
            terms: terms_of(&["settings.default_mode"]),
            element: Self::named_row(
                "pmode",
                lang.t("settings.default_mode"),
                Self::choice("pmode", modes(lang), m.default_mode, cx, |this, v, cx| {
                    this.update_project(cx, |m| m.default_mode = v)
                }),
            ),
        });
        use ruqoku_core::count::CountBasis;
        let name = lang.t("settings.count_spaces");
        let enabled = m.primary_count == CountBasis::All;
        out.push(Entry {
            terms: terms_of(&["settings.count_spaces"]),
            element: Self::row_with_reset(
                c,
                "count-spaces",
                name.clone(),
                Self::toggle("count-spaces", &name, enabled, cx, |this, v, cx| {
                    this.update_project(cx, |m| m.primary_count = if v { CountBasis::All } else { CountBasis::NoWhitespace })
                }),
                enabled,
                cx,
                |this, _, cx| this.update_project(cx, |m| m.primary_count = CountBasis::NoWhitespace),
            ),
        });
        groups.push(Group::titled("settings.details", std::mem::take(&mut out)));
        let rules = vec![
            (RubyRule::First, lang.t("settings.name_ruby.first")),
            (RubyRule::Every, lang.t("settings.name_ruby.every")),
        ];
        let mut terms = terms_of(&["settings.name_ruby", "settings.name_ruby_hint", "settings.names"]);
        terms.extend(rules.iter().map(|(_, l)| l.clone()));
        out.push(Entry {
            terms,
            element: Self::row_with_hint(
                c,
                "name-ruby",
                lang.t("settings.name_ruby"),
                Some((lang.t("settings.name_ruby_hint"), false)),
                Self::choice("name-ruby", rules, m.name_ruby, cx, |this, v, cx| {
                    this.update_project(cx, |m| m.name_ruby = v)
                }),
                m.name_ruby != RubyRule::First,
                cx,
                |this, _, cx| this.update_project(cx, |m| m.name_ruby = RubyRule::First),
            ),
        });
        groups.push(Group::titled("settings.names", std::mem::take(&mut out)));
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
            let tabs = tab_inserts(lang);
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
                "settings.substitute_marks",
                "p-substitute-marks",
                pa.substitute_marks,
                app_assists.substitute_marks,
                cx,
                |a, v| a.substitute_marks = v,
            ));
            out.push(Self::proj_assist_toggle(
                c,
                "settings.space_after_marks",
                "p-space-after-marks",
                pa.space_after_marks,
                app_assists.space_after_marks,
                cx,
                |a, v| a.space_after_marks = v,
            ));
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
        if !m.use_app_assists {
            groups.push(self.writing_checks(c, &pa, &app_assists, true, cx));
        }
        if let Some(v) = &self.values {
            let mut terms = terms_of(&["field.label", "field.status", "inspector.keywords"]);
            terms.push(m.label_title.clone());
            terms.push(m.status_title.clone());
            groups.push(Group::bare("field.label", Entry { terms, element: v.clone().into_any_element().into() }));
        }
        if let Some(cf) = &self.custom_fields {
            let mut keys: Vec<&str> = vec!["settings.custom_fields", "settings.add_custom_field"];
            keys.extend(CustomFieldType::ALL.iter().map(|t| t.key()));
            let mut terms = terms_of(&keys);
            for f in &m.custom_fields {
                terms.push(f.name.clone());
            }
            let element = cf.clone().into_any_element().into();
            groups.push(Group::bare("settings.custom_fields", Entry { terms, element }));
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
                        .outline()
                        .icon(IconName::Plus)
                        .named(lang.t("fonts.add"))
                        .on_click(cx.listener(|this, _, window, cx| this.prompt_add_font(window, cx))),
                )
                .into_any_element()
                .into(),
        });
        if let Some((msg, is_error)) = &self.font_notice {
            let color = if *is_error { c.danger } else { c.muted };
            out.push(Entry {
                terms: terms_of(&["fonts.add"]),
                element: Self::line().ui_body().text_color(color).child(msg.clone()).into_any_element().into(),
            });
        }
        if let Some(col) = &self.pending_collection {
            let any_checked = col.faces.iter().any(|(_, on)| *on);
            let mut faces = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().ui_list().child(lang.t_args("fonts.collection_title", &[("file", &col.file_name)])),);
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
                            .ghost()
                            .named(lang.t("common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_collection_import(cx))),
                    )
                    .child(
                        widgets::button("font-col-confirm")
                            .primary()
                            .disabled(!any_checked)
                            .named(lang.t("fonts.collection_import"))
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_collection_import(cx))),
                    ),
            );
            out.push(Entry {
                terms: terms_of(&["fonts.add", "fonts.collection_import"]),
                element: div().px(px(GUTTER)).py_3().child(faces).into_any_element().into(),
            });
        }
        if imported.is_empty() {
            out.push(Entry {
                terms: terms_of(&["fonts.none_imported"]),
                element: Self::note(c, lang.t("fonts.none_imported")).into(),
            });
        } else {
            let remove_label = lang.t("fonts.remove");
            for (i, fam) in imported.into_iter().enumerate() {
                let id = fam.id.clone();
                let face = fonts_ui::ensure_gpui_family(&fam.id, cx);
                let mut terms = terms_of(&["fonts.remove", "fonts.badge.imported"]);
                terms.push(fam.name.clone());
                out.push(Entry {
                    terms,
                    element: Self::line()
                        .justify_between()
                        .gap_4()
                        .child(
                            div()
                                .min_w_0()
                                .ui_title()
                                .truncate()
                                .when_some(face, |d, face| d.font_family(face))
                                .child(fam.name.clone()),
                        )
                        .child(
                            widgets::button(SharedString::from(format!("font-remove-{i}")))
                                .ghost()
                                .icon(gpui_kit::assets::IconName::Trash)
                                .named(remove_label.clone())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_imported_font(id.clone(), cx);
                                })),
                        )
                        .into_any_element()
                        .into(),
                });
            }
        }
        out
    }

    fn groups_for(&mut self, category: Category, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        match category {
            Category::General => self.general(c, cx),
            Category::Look => self.look_groups(c, cx),
            Category::Editor => self.editor(c, cx),
            Category::Writing => self.writing(c, cx),
            Category::Views => self.views(c, cx),
            Category::Targets => self.targets(c, cx),
            Category::Focus => self.focus_presets(c, cx),
            Category::Keyboard => {
                let terms = terms_of(&["settings.keyboard", "cmd.open_keyboard_shortcuts", "shortcuts.reset_all"]);
                let element = self.shortcuts.clone().into_any_element().into();
                vec![Group::bare("settings.keyboard", Entry { terms, element })]
            }
            Category::Project => self.project(c, cx),
        }
    }

    /// A tab's groups, and the strokes that stand for them. Under a search,
    /// each knows whether it was found.
    fn part(
        &mut self,
        category: Category,
        query: Option<&str>,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> (Vec<Group>, Vec<StrokeGroup>) {
        let mut groups = self.groups_for(category, c, cx);
        if category == Category::Keyboard {
            // One stroke for each shortcut would be longer than all the other
            // tabs together, so one stands for a menu of them.
            let mut entries = groups.iter().flat_map(|g| &g.entries);
            let whole = query.is_some_and(|q| entries.any(|e| matches_terms(q, &e.terms)));
            let strokes = self.shortcuts.update(cx, |s, cx| {
                s.search_within(query.map(|q| if whole { "" } else { q }));
                s.strokes(cx)
            });
            let found: usize = strokes.iter().flat_map(|g| &g.strokes).map(|s| s.found).sum();
            for e in groups.iter_mut().flat_map(|g| &mut g.entries) {
                e.element.stroke.found = found;
            }
            return (groups, strokes);
        }
        if let Some(q) = query {
            mark_found(category.key(), &mut groups, q);
        }
        let strokes = groups.iter().map(|g| g.strokes(cx)).collect();
        (groups, strokes)
    }

    /// The open tab, each row where its stroke on the band finds it.
    fn page_of(&self, groups: Vec<Group>, c: &Chrome, cx: &App) -> Vec<AnyElement> {
        // The shortcuts put their own menus on the body.
        let own = self.category == Category::Keyboard;
        let body = &self.body;
        let mut next = 0;
        let mut drawn = Vec::with_capacity(groups.len());
        for g in groups {
            let first = next;
            next += g.entries.len();
            let group = Self::draw_group(c, g, cx, |i, row| {
                if own {
                    return row;
                }
                let row = body.row(first + i, row, c, cx);
                if i == 0 { row.into_any_element() } else { body.stop(first + i, row).into_any_element() }
            });
            drawn.push(if own { group } else { body.stop(first, group).into_any_element() });
        }
        drawn
    }

    /// One tab's matches under a search: the tab's name over its groups.
    fn results(c: &Chrome, category: Category, groups: Vec<Group>, cx: &App) -> AnyElement {
        let title = div()
            .flex()
            .items_center()
            .gap(px(9.0))
            .pt(px(12.0))
            .child(category.icon().with_size(scale::ICON))
            .child(widgets::heading(cx.t(category.key()), cx));
        div()
            .id(SharedString::from(format!("results-{}", category.key())))
            .role(Role::Group)
            .aria_label(cx.t(category.key()))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(title)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(BETWEEN))
                    .children(groups.into_iter().map(|g| Self::draw_group(c, g, cx, |_, row| row))),
            )
            .into_any_element()
    }

    /// The notice that settings.toml could not be read, over every tab's
    /// cards: a change made on any of them may be lost.
    fn settings_unreadable(c: &Chrome, cx: &App) -> Option<AnyElement> {
        let SettingsFile::Unreadable { path, error } = &cx.global::<AppFiles>().settings else { return None };
        let lang = cx.lang();
        let heading = lang.t_args("settings.unreadable", &[("path", &path.display().to_string())]);
        let notice = Self::unreadable_notice(c, heading, error.clone(), lang.t("settings.unsaved"), cx);
        Some(notice.debug_selector(|| "settings-unreadable".into()).into_any_element())
    }
}

/// The space over a group's title.
const BETWEEN: f32 = 26.0;

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_fields(window, cx);
        self.sync_editor_colour(window, cx);
        self.sync_preset_editor(window, cx);
        let lang = cx.lang();
        let c = chrome(cx);
        let query = self.search.read(cx).value().trim().to_string();
        let searching = !query.is_empty();
        let remaining = crate::motion::change(
            "settings-section",
            (!searching).then_some(self.category),
            crate::motion::PANEL,
            window,
            cx,
        );

        self.look.fit(page::width(window));
        let mut sections = Vec::new();
        let mut strokes = Vec::with_capacity(Category::ALL.len());
        for category in Category::ALL {
            let open = !searching && category == self.category;
            self.drawing = open || searching;
            let (groups, band) = self.part(category, searching.then_some(query.as_str()), &c, cx);
            if searching {
                let found = only_found(groups);
                if !found.is_empty() {
                    sections.push(Self::results(&c, category, found, cx));
                }
            } else if open {
                self.starts.clear();
                let mut next = 0;
                for g in &band {
                    self.starts.push(next);
                    next += g.strokes.len();
                }
                self.body.begin(next, window, cx);
                if let Some(title) = self.reveal.take()
                    && let Some(g) = groups.iter().position(|g| g.title == Some(title))
                {
                    self.body.show(self.starts[g], false, cx);
                }
                sections = self.page_of(groups, &c, cx);
            }
            strokes.push(band);
        }
        self.first_found =
            strokes.iter().map(|t| t.iter().flat_map(|g| &g.strokes).position(|s| s.found > 0)).collect();
        if searching {
            self.body.begin(0, window, cx);
        }
        if sections.is_empty() {
            let none = div().py_10().flex().justify_center().ui_list().text_color(c.muted);
            sections.push(none.child(lang.t("settings.search_none")).into_any_element());
        }

        // Where a row is, a rising page would get wrong.
        let remaining = if self.body.is_waiting() { 0.0 } else { remaining };
        let column = div()
            .w_full()
            .max_w(px(page::COLUMN_W))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(BETWEEN))
            .children(Self::settings_unreadable(&c, cx))
            .children(sections);
        let body = self.body.draw("settings-body", c.surround, crate::motion::rise(column, remaining));
        let tabs = Category::ALL
            .into_iter()
            .zip(&self.tabs)
            .zip(strokes)
            .map(|((k, focus), groups)| page::Tab { name: lang.t(k.key()), icon: k.icon(), focus, groups })
            .collect();
        let open = Category::ALL.iter().position(|k| *k == self.category).unwrap_or(0);
        let band = page::Band { title: lang.t("settings.title"), tabs, open, searching };
        let band = page::band(band, &self.body, Self::go, window, cx);
        let back = widgets::tool("settings-back")
            .debug_selector(|| "settings-back".into())
            .icon(IconName::ArrowLeft)
            .named(lang.t("common.back"))
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .key_tip(lang.t("settings.close"), "ruqoku::CloseSettings", cx);
        let bar = crate::toolbar::bar(self.project.is_some(), back, window, cx);
        let search = page::search(&self.search, window, cx);
        let dialog = self.look_dialog(&c, cx);
        div()
            .key_context(SETTINGS)
            .track_focus(&self.focus)
            // Escape closes a dialog first, then clears a search, and closes
            // settings once there is neither.
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| {
                if this.close_look_dialog(window, cx) {
                    return;
                }
                if this.search.read(cx).value().is_empty() {
                    this.close(window, cx);
                } else {
                    // A focused result (for example a palette button) goes
                    // away with the results, just like a field on another tab.
                    this.show(this.category, window, cx);
                }
            }))
            .on_action(cx.listener(Self::focus_search))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            // A single-line field passes Enter on once it has taken it; were
            // nothing to take it here, it would type over a selected value.
            .on_action(|_: &Enter, _, _| {})
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c.bg)
            .text_color(c.fg)
            .child(bar)
            .child(search)
            .child(band)
            .child(body.children(page::shade(&c)))
            .children(dialog)
    }
}
