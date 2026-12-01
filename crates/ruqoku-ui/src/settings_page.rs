use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IconName, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Global, InteractiveElement, IntoElement,
    Orientation, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Toggled,
    WeakEntity, Window, div, prelude::*, px, rgb,
};

use ruqoku_core::count::CountBasis;
use ruqoku_core::doc::ExplicitMark;
use ruqoku_core::export::Site;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::WritingMode;
use ruqoku_core::save_queue::{Folder, SaveQueue};
use ruqoku_core::settings::{
    Accent, AppSettings, BoundaryStyle, Palette, SNAPSHOT_LIMIT, TabInserts, Tcy, ThemeChoice, TreeBadge, TreeLabel,
};
use ruqoku_core::text::Strictness;
use ruqoku_core::util;
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_editor::keymap::context::SETTINGS;

use crate::actions::*;
use crate::project::ProjectModel;
use crate::shortcuts::ShortcutEditor;
use crate::theme::{Chrome, chrome};
use crate::value_settings::ValueSettings;
use crate::widgets::{self, IconButton};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    General,
    Editor,
    Typesetting,
    Assists,
    Structure,
    Snapshots,
    Keyboard,
    Project,
}

impl Category {
    const ALL: [Category; 8] = [
        Category::General,
        Category::Editor,
        Category::Typesetting,
        Category::Assists,
        Category::Structure,
        Category::Snapshots,
        Category::Keyboard,
        Category::Project,
    ];

    fn key(self) -> &'static str {
        match self {
            Category::General => "settings.general",
            Category::Editor => "settings.editor",
            Category::Typesetting => "settings.typesetting",
            Category::Assists => "settings.assists",
            Category::Structure => "settings.structure",
            Category::Snapshots => "inspector.snapshots",
            Category::Keyboard => "settings.keyboard",
            Category::Project => "settings.project",
        }
    }
}

#[derive(Clone, Copy)]
enum ProjectField {
    Title,
    Author,
    Separator,
}

pub enum SettingsEvent {
    Close,
    AppSettingsChanged,
}

pub struct SettingsPage {
    focus: FocusHandle,
    category: Category,
    mode: WritingMode,
    project: Option<WeakEntity<ProjectModel>>,
    pairs: Entity<InputState>,
    closing: Entity<InputState>,
    title: Option<Entity<InputState>>,
    author: Option<Entity<InputState>>,
    separator: Option<Entity<InputState>>,
    values: Option<Entity<ValueSettings>>,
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
        let pairs = cx.new(|cx| InputState::new(window, cx).default_value(s.assists.pairs.clone()));
        let closing = cx.new(|cx| InputState::new(window, cx).default_value(s.assists.warn_closing.clone()));
        let mut subs = Vec::new();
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
        let (mut title, mut author, mut separator, mut values) = (None, None, None, None);
        if let Some(p) = project.as_ref().and_then(|p| p.upgrade()) {
            let m = p.read(cx).project().manifest().clone();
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
            title = Some(t);
            author = Some(a);
            separator = Some(sep);
            values = Some(cx.new(|cx| ValueSettings::new(&p, window, cx)));
        }
        SettingsPage {
            focus: cx.focus_handle(),
            category: Category::General,
            mode: WritingMode::Vertical,
            project,
            pairs,
            closing,
            title,
            author,
            separator,
            values,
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
        if let Some(v) = &self.values {
            v.update(cx, |v, cx| v.commit_all(window, cx));
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pending(window, cx);
        cx.emit(SettingsEvent::Close);
    }

    pub fn values(&self) -> Option<&Entity<ValueSettings>> {
        self.values.as_ref()
    }

    pub fn show_project(&mut self, cx: &mut Context<Self>) {
        self.show(Category::Project, cx);
    }

    pub fn show_keyboard(&mut self, cx: &mut Context<Self>) {
        self.show(Category::Keyboard, cx);
    }

    pub fn shortcuts(&self) -> &Entity<ShortcutEditor> {
        &self.shortcuts
    }

    fn show(&mut self, category: Category, cx: &mut Context<Self>) {
        self.shortcuts.update(cx, |s, cx| s.stop_recording(cx));
        self.category = category;
        cx.notify();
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

    pub(crate) fn row(c: &Chrome, id: &str, label: String, control: impl IntoElement) -> AnyElement {
        div()
            .id(SharedString::from(format!("row-{id}")))
            .role(Role::Group)
            .aria_label(label.clone())
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .border_b_1()
            .border_color(c.border)
            .child(div().text_sm().flex_1().child(label))
            .child(control)
            .into_any_element()
    }

    pub(crate) fn heading(c: &Chrome, text: String) -> AnyElement {
        div().pt_4().pb_1().text_xs().text_color(c.muted).child(text).into_any_element()
    }

    fn choice<T: Copy + PartialEq + 'static>(
        id: &str,
        options: Vec<(T, String)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let options = options.into_iter().map(|(v, label)| (v, label, true));
        widgets::choices(id, options, current, cx, move |this, v, _, cx| on(this, v, cx))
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
        widgets::named_choices(id, options, current, cx, move |this, v, _, cx| on(this, v, cx))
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
        let entity = cx.entity().downgrade();
        Switch::new(SharedString::from(id.to_string()))
            .accessibility_label(name.to_string())
            .checked(checked)
            .on_click(move |v: &bool, _, cx: &mut App| {
                let v = *v;
                if let Some(e) = entity.upgrade() {
                    e.update(cx, |this, cx| on(this, v, cx));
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
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new(SharedString::from(format!("{id}-minus")))
                    .xsmall()
                    .ghost()
                    .icon_tip(IconName::Minus, lang.t_args("settings.decrease", &[("name", name)]))
                    .on_click(cx.listener(move |this, _, _, cx| on(this, -1, cx))),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id}-value")))
                    .role(Role::Label)
                    .aria_value(value.clone())
                    .w(px(56.0))
                    .text_center()
                    .text_sm()
                    .child(value),
            )
            .child(
                Button::new(SharedString::from(format!("{id}-plus")))
                    .xsmall()
                    .ghost()
                    .icon_tip(IconName::Plus, lang.t_args("settings.increase", &[("name", name)]))
                    .on_click(cx.listener(move |this, _, _, cx| on2(this, 1, cx))),
            )
            .into_any_element()
    }

    fn choice_row<T: Copy + PartialEq + 'static>(
        c: &Chrome,
        key: &str,
        id: &str,
        options: Vec<(T, String)>,
        current: T,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, T) + Clone + 'static,
    ) -> AnyElement {
        let control = Self::choice(id, options, current, cx, move |this, v, cx| this.set(cx, |s| write(s, v)));
        Self::row(c, id, cx.t(key), control)
    }

    fn toggle_row(
        c: &Chrome,
        key: &str,
        id: &str,
        on: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, bool) + 'static,
    ) -> AnyElement {
        let name = cx.t(key);
        let control = Self::toggle(id, &name, on, cx, move |this, v, cx| this.set(cx, |s| write(s, v)));
        Self::row(c, id, name, control)
    }

    fn stepper_row(
        c: &Chrome,
        key: &str,
        id: &str,
        value: String,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, i32) + Clone + 'static,
    ) -> AnyElement {
        let name = cx.t(key);
        let control = Self::stepper(id, &name, value, cx, move |this, d, cx| this.set(cx, |s| write(s, d)));
        Self::row(c, id, name, control)
    }

    fn general(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = cx.global::<EditorConfig>().settings().clone();
        let lang = cx.lang();
        let langs: Vec<(Lang, String)> = Lang::ALL.iter().map(|l| (*l, l.native_name().to_string())).collect();
        let themes = vec![
            (ThemeChoice::System, lang.t("theme.system")),
            (ThemeChoice::Light, lang.t("theme.light")),
            (ThemeChoice::Dark, lang.t("theme.dark")),
        ];
        let mut accents = div().id("accents").role(Role::RadioGroup).flex().gap_1();
        for (i, a) in Accent::ALL.iter().enumerate() {
            let a = *a;
            let sel = s.accent == a;
            accents = accents.child(
                div()
                    .id(SharedString::from(format!("accent-{i}")))
                    .role(Role::RadioButton)
                    .aria_label(lang.t(a.key()))
                    .aria_toggled(if sel { Toggled::True } else { Toggled::False })
                    .size(px(20.0))
                    .rounded_full()
                    .bg(rgb(a.rgb()))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if sel { c.fg } else { gpui_kit::transparent_black() })
                    .on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.accent = a))),
            );
        }
        vec![
            Self::choice_row(c, "settings.language", "lang", langs, lang, cx, |s, l| s.language = Some(l)),
            Self::toggle_row(c, "settings.reopen_last", "reopen", s.reopen_last, cx, |s, v| s.reopen_last = v),
            Self::row(c, "accent", lang.t("settings.accent"), accents),
            Self::choice_row(c, "settings.theme", "theme", themes, s.theme, cx, |s, v| s.theme = v),
        ]
    }

    fn editor(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let mode = self.mode;
        let ap = s.appearance(mode).clone();
        let families = cx.global::<EditorConfig>().engine().fonts.families();
        let fonts: Vec<(Option<usize>, String)> =
            families.iter().enumerate().map(|(i, f)| (Some(i), f.name.clone())).collect();
        let font_cur = families.iter().position(|f| f.id == ap.font);
        let font_ids: std::rc::Rc<[_]> = families.into_iter().map(|f| f.id).collect();
        let palettes: Vec<(Palette, String)> = Palette::ALL.iter().map(|p| (*p, lang.t(p.key()))).collect();
        vec![
            Self::row(
                c,
                "emode",
                lang.t("settings.mode_for"),
                Self::choice("emode", modes(lang), mode, cx, |this, m, cx| {
                    this.mode = m;
                    cx.notify();
                }),
            ),
            Self::row(
                c,
                "font",
                lang.t("settings.font"),
                Self::choice("font", fonts, font_cur, cx, move |this, i, cx| {
                    if let Some(id) = i.and_then(|i| font_ids.get(i)).cloned() {
                        this.set(cx, |s| s.appearance_mut(mode).font = id)
                    }
                }),
            ),
            Self::stepper_row(c, "settings.size", "size", format!("{}px", ap.size), cx, move |s, d| {
                s.appearance_mut(mode).size += d as f32
            }),
            Self::stepper_row(c, "settings.line_spacing", "lsp", format!("{:.1}", ap.line_spacing), cx, move |s, d| {
                let a = s.appearance_mut(mode);
                a.line_spacing = ((a.line_spacing + d as f32 * 0.1) * 10.0).round() / 10.0;
            }),
            Self::stepper_row(
                c,
                "settings.letter_spacing",
                "lts",
                format!("{:.2}", ap.letter_spacing),
                cx,
                move |s, d| {
                    let a = s.appearance_mut(mode);
                    a.letter_spacing = ((a.letter_spacing + d as f32 * 0.05) * 100.0).round() / 100.0;
                },
            ),
            Self::stepper_row(
                c,
                "settings.line_length",
                "llen",
                lang.t_args("settings.chars_n", &[("n", &ap.line_length.to_string())]),
                cx,
                move |s, d| {
                    let a = s.appearance_mut(mode);
                    a.line_length = (a.line_length as i32 + d).max(1) as u32;
                },
            ),
            Self::toggle_row(c, "settings.fit", "fit", ap.fit, cx, move |s, v| s.appearance_mut(mode).fit = v),
            Self::heading(c, lang.t("settings.palette")),
            Self::choice_row(c, "settings.palette_light", "pal-l", palettes.clone(), s.palette_light, cx, |s, p| {
                s.palette_light = p
            }),
            Self::choice_row(c, "settings.palette_dark", "pal-d", palettes, s.palette_dark, cx, |s, p| {
                s.palette_dark = p
            }),
            Self::heading(c, lang.t("settings.caret")),
            Self::toggle_row(c, "settings.caret_blink", "blink", s.caret_blink, cx, |s, v| s.caret_blink = v),
            Self::stepper_row(c, "settings.caret_width", "cw", format!("{}px", s.caret_width), cx, |s, d| {
                s.caret_width = (s.caret_width + d as f32).clamp(1.0, 4.0)
            }),
            Self::toggle_row(c, "settings.highlight_line", "hline", s.highlight_current_line, cx, |s, v| {
                s.highlight_current_line = v
            }),
            Self::toggle_row(c, "settings.show_title", "stitle", s.show_title, cx, |s, v| s.show_title = v),
            Self::toggle_row(c, "settings.typewriter", "typewriter", s.typewriter_scrolling, cx, |s, v| {
                s.typewriter_scrolling = v
            }),
        ]
    }

    fn typesetting(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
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
            Self::choice_row(c, "settings.strictness", "strict", strict, s.strictness, cx, |s, v| s.strictness = v),
            Self::toggle_row(c, "settings.hanging", "hang", s.hanging, cx, |s, v| s.hanging = v),
            Self::choice_row(c, "settings.tcy", "tcy", tcy, s.tcy, cx, |s, v| s.tcy = v),
            Self::row(
                c,
                "mv",
                lang.t("settings.mark_vertical"),
                Self::mark_choice("mv", marks.clone(), s.standard_mark_vertical, cx, |this, v, cx| {
                    this.set(cx, |s| s.standard_mark_vertical = v)
                }),
            ),
            Self::row(
                c,
                "mh",
                lang.t("settings.mark_horizontal"),
                Self::mark_choice("mh", marks, s.standard_mark_horizontal, cx, |this, v, cx| {
                    this.set(cx, |s| s.standard_mark_horizontal = v)
                }),
            ),
        ]
    }

    fn assists(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let a = cx.global::<EditorConfig>().settings().assists.clone();
        let tabs = vec![
            (TabInserts::FullWidthSpace, lang.t("settings.tab_fullwidth")),
            (TabInserts::Tab, lang.t("settings.tab_tab")),
            (TabInserts::Nothing, lang.t("settings.tab_nothing")),
        ];
        vec![
            Self::toggle_row(c, "settings.bracket_pairing", "pairing", a.bracket_pairing, cx, |s, v| {
                s.assists.bracket_pairing = v
            }),
            Self::row(
                c,
                "pairs",
                lang.t("settings.pairs"),
                div().w(px(200.0)).child(Input::new(&self.pairs).xsmall().aria_label(lang.t("settings.pairs"))),
            ),
            Self::toggle_row(c, "settings.wrap_selection", "wrap", a.wrap_selection, cx, |s, v| {
                s.assists.wrap_selection = v
            }),
            Self::toggle_row(c, "settings.convert_notation", "conv", a.convert_notation, cx, |s, v| {
                s.assists.convert_notation = v
            }),
            Self::toggle_row(c, "settings.indent_manuscript", "indm", a.indent_manuscript, cx, |s, v| {
                s.assists.indent_manuscript = v
            }),
            Self::toggle_row(c, "settings.indent_elsewhere", "inde", a.indent_elsewhere, cx, |s, v| {
                s.assists.indent_elsewhere = v
            }),
            Self::toggle_row(c, "settings.indent_pasted", "indp", a.indent_pasted, cx, |s, v| {
                s.assists.indent_pasted = v
            }),
            Self::toggle_row(c, "settings.warn_period", "warn", a.warn_period, cx, |s, v| s.assists.warn_period = v),
            Self::row(
                c,
                "closing",
                lang.t("settings.warn_closing"),
                div()
                    .w(px(200.0))
                    .child(Input::new(&self.closing).xsmall().aria_label(lang.t("settings.warn_closing"))),
            ),
            Self::choice_row(c, "settings.tab_inserts", "tab", tabs, a.tab_inserts, cx, |s, v| {
                s.assists.tab_inserts = v
            }),
        ]
    }

    fn structure(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let labels =
            vec![(TreeLabel::Dot, lang.t("settings.tree_label_dot")), (TreeLabel::Tint, lang.t("settings.tree_label_tint"))];
        let status = match self.project.as_ref().and_then(|p| p.upgrade()) {
            Some(p) => p.read(cx).project().manifest().status_title.clone(),
            None => lang.t("field.status"),
        };
        let badges = vec![
            (TreeBadge::None, lang.t("meta.none")),
            (TreeBadge::Chars, lang.t("settings.tree_badge_chars")),
            (TreeBadge::Status, status),
        ];
        let boundaries = vec![
            (BoundaryStyle::Line, lang.t("settings.boundary_line")),
            (BoundaryStyle::Space, lang.t("settings.boundary_space")),
        ];
        vec![
            Self::heading(c, lang.t("pane.view_continuous")),
            Self::toggle_row(c, "settings.continuous_titles", "cv-titles", s.continuous_titles, cx, |s, v| {
                s.continuous_titles = v
            }),
            Self::choice_row(
                c,
                "settings.continuous_boundary",
                "cv-boundary",
                boundaries,
                s.continuous_boundary,
                cx,
                |s, v| s.continuous_boundary = v,
            ),
            Self::toggle_row(c, "settings.tree_click_scrolls", "cv-tree-scrolls", s.tree_click_scrolls, cx, |s, v| {
                s.tree_click_scrolls = v
            }),
            Self::heading(c, lang.t("tree.title")),
            Self::choice_row(c, "settings.tree_label", "tree-label", labels, s.tree_label, cx, |s, v| s.tree_label = v),
            Self::choice_row(c, "settings.tree_badge", "tree-badge", badges, s.tree_badge, cx, |s, v| s.tree_badge = v),
        ]
    }

    fn snapshots(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = cx.global::<EditorConfig>().settings().clone();
        let (min, max) = SNAPSHOT_LIMIT;
        vec![
            Self::toggle_row(c, "settings.snapshot_daily", "snap-daily", s.snapshot_daily, cx, |s, v| {
                s.snapshot_daily = v
            }),
            Self::stepper_row(
                c,
                "settings.snapshot_limit",
                "snap-limit",
                i18n::format_int(s.snapshot_limit as usize),
                cx,
                move |s, d| s.snapshot_limit = s.snapshot_limit.saturating_add_signed(d).clamp(min, max),
            ),
        ]
    }

    fn project(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else {
            return vec![
                div().py_4().text_sm().text_color(c.muted).child(lang.t("settings.no_project")).into_any_element(),
            ];
        };
        let m = p.read(cx).project().manifest().clone();
        let bases =
            vec![(CountBasis::NoWhitespace, lang.t("count.no_whitespace")), (CountBasis::All, lang.t("count.all"))];
        let mut narou: Vec<(char, char, String)> = vec![('・', '・', lang.t("mark.middle_dot"))];
        narou.extend(ExplicitMark::ALL.iter().map(|x| (x.char(), x.char(), lang.t(x.key()))));
        let mut out = Vec::new();
        if let Some(t) = &self.title {
            let name = lang.t("settings.project_title");
            let input = div().w(px(260.0)).child(Input::new(t).xsmall().aria_label(name.clone()));
            out.push(Self::row(c, "ptitle", name, input));
        }
        if let Some(a) = &self.author {
            let name = lang.t("settings.author");
            let input = div().w(px(260.0)).child(Input::new(a).xsmall().aria_label(name.clone()));
            out.push(Self::row(c, "author", name, input));
        }
        out.push(Self::row(
            c,
            "pmode",
            lang.t("settings.default_mode"),
            Self::choice("pmode", modes(lang), m.default_mode, cx, |this, v, cx| {
                this.update_project(cx, |m| m.default_mode = v)
            }),
        ));
        out.push(Self::row(
            c,
            "pcount",
            lang.t("settings.primary_count"),
            Self::choice("pcount", bases, m.primary_count, cx, |this, v, cx| {
                this.update_project(cx, |m| m.primary_count = v)
            }),
        ));
        for site in [Site::Kakuyomu, Site::Narou] {
            let on = m.sites.contains(&site);
            let name = lang.t_args("settings.posting_site", &[("site", &lang.t(site.key()))]);
            let id = format!("site-{}", util::name_of(&site));
            out.push(Self::row(
                c,
                &id,
                name.clone(),
                Self::toggle(&id, &name, on, cx, move |this, v, cx| {
                    this.update_project(cx, |m| {
                        m.sites.retain(|s| *s != site);
                        if v {
                            m.sites.push(site);
                        }
                    })
                }),
            ));
        }
        let name = lang.t("settings.keep_marks");
        out.push(Self::row(
            c,
            "keep",
            name.clone(),
            Self::toggle("keep", &name, m.keep_explicit_marks, cx, |this, v, cx| {
                this.update_project(cx, |m| m.keep_explicit_marks = v)
            }),
        ));
        out.push(Self::row(
            c,
            "narou",
            lang.t("settings.narou_emphasis"),
            Self::mark_choice("narou", narou, m.narou_emphasis, cx, |this, v, cx| {
                this.update_project(cx, |m| m.narou_emphasis = v)
            }),
        ));
        let name = lang.t("settings.separator_blank");
        out.push(Self::row(
            c,
            "sep",
            name.clone(),
            Self::stepper("sep", &name, m.separator_blank_lines.to_string(), cx, |this, d, cx| {
                this.update_project(cx, |m| {
                    m.separator_blank_lines = (m.separator_blank_lines as i32 + d).clamp(0, 5) as usize
                })
            }),
        ));
        if let Some(s) = &self.separator {
            out.push(Self::row(
                c,
                "sepline",
                lang.t("settings.separator_line"),
                div().w(px(200.0)).child(Input::new(s).xsmall().aria_label(lang.t("settings.separator_line"))),
            ));
        }
        if let Some(v) = &self.values {
            out.push(v.clone().into_any_element());
        }
        out
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let mut nav = div()
            .id("settings-nav")
            .role(Role::TabList)
            .aria_orientation(Orientation::Vertical)
            .aria_label(lang.t("settings.title"))
            .w(px(200.0))
            .flex_none()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(c.border)
            .bg(c.sidebar);
        for (i, k) in Category::ALL.iter().enumerate() {
            let k = *k;
            let sel = self.category == k;
            nav = nav.child(
                div()
                    .id(SharedString::from(format!("cat-{i}")))
                    .role(Role::Tab)
                    .aria_label(lang.t(k.key()))
                    .aria_selected(sel)
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .text_sm()
                    .cursor_pointer()
                    .when(sel, |d| d.bg(c.selected))
                    .when(!sel, |d| d.hover(|d| d.bg(c.hover)))
                    .child(lang.t(k.key()))
                    .on_click(cx.listener(move |this, _, _, cx| this.show(k, cx))),
            );
        }
        let rows = match self.category {
            Category::General => self.general(&c, cx),
            Category::Editor => self.editor(&c, cx),
            Category::Typesetting => self.typesetting(&c, cx),
            Category::Assists => self.assists(&c, cx),
            Category::Structure => self.structure(&c, cx),
            Category::Snapshots => self.snapshots(&c, cx),
            Category::Keyboard => vec![self.shortcuts.clone().into_any_element()],
            Category::Project => self.project(&c, cx),
        };
        let unsaved = match self.category {
            Category::Keyboard | Category::Project => None,
            Category::General
            | Category::Editor
            | Category::Typesetting
            | Category::Assists
            | Category::Structure
            | Category::Snapshots => match &cx.global::<AppFiles>().settings {
                SettingsFile::Writable(_) => None,
                SettingsFile::Unreadable { path, error } => {
                    let heading = lang.t_args("settings.unreadable", &[("path", &path.display().to_string())]);
                    let mono = gpui_kit::component::ActiveTheme::theme(&**cx).mono_font_family.clone();
                    Some(
                        div()
                            .pb_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_xs()
                            .child(div().text_color(c.warning).child(heading))
                            .child(div().text_color(c.warning).font_family(mono).child(error.clone()))
                            .child(div().text_color(c.muted).child(lang.t("settings.unsaved"))),
                    )
                }
            },
        };
        let body = div()
            .id("settings-body")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .px_6()
            .py_4()
            .child(div().max_w(px(640.0)).flex().flex_col().children(unsaved).children(rows));
        div()
            .key_context(SETTINGS)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| this.close(window, cx)))
            // A single-line field passes Enter on once it has taken it; were
            // nothing to take it here, it would type over a selected value.
            .on_action(|_: &Enter, _, _| {})
            .size_full()
            .flex()
            .flex_col()
            .bg(c.bg)
            .text_color(c.fg)
            .child(
                gpui_kit::component::TitleBar::new()
                    .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(lang.t("settings.title")))
                    .child(
                        div().pr_2().child(
                            Button::new("settings-close")
                                .ghost()
                                .small()
                                .icon_tip(IconName::Close, lang.t("settings.close"))
                                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                        ),
                    ),
            )
            .child(div().flex_1().min_h_0().flex().child(nav).child(body))
    }
}
