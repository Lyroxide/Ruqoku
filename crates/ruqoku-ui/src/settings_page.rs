//! The settings page (§15). Changes apply immediately and are saved at once,
//! through the application's save queue (AR-21, AR-23).

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Global, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div,
    prelude::*, px, rgb,
};

use ruqoku_core::count::CountBasis;
use ruqoku_core::doc::ExplicitMark;
use ruqoku_core::export::Site;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::keymap::Overrides;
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

pub enum SettingsEvent {
    Close,
    /// Language, theme or assist settings changed.
    Changed,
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
    /// Labels, statuses and keywords (§7).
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

/// The application's own files: the queue they are written through, so that
/// the UI thread never waits for a write (AR-21, AR-23), and where they go.
/// The queue is flushed when the application quits.
pub struct AppFiles {
    pub queue: Arc<SaveQueue>,
    /// Where the settings are written (§15).
    pub settings: PathBuf,
    /// Where the user's keys are written (SH-23).
    pub keymap: PathBuf,
}

impl AppFiles {
    /// The files in the application folders (§19.9).
    pub fn new() -> Self {
        AppFiles { queue: Arc::new(SaveQueue::new()), settings: AppSettings::path(), keymap: Overrides::path() }
    }
}

impl Default for AppFiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Global for AppFiles {}

/// Changes the application settings, queues them for saving and tells views
/// (AS-1).
pub fn update_settings(cx: &mut App, f: impl FnOnce(&mut AppSettings)) {
    let cfg = cx.global_mut::<EditorConfig>();
    cfg.update_settings(f);
    match cfg.settings().to_toml() {
        Ok(s) => {
            let files = cx.global::<AppFiles>();
            files.queue.write_now(&files.settings, Folder::Create, s.into_bytes());
        }
        Err(e) => tracing::error!(error = %e, "could not save settings"),
    }
    cx.refresh_windows();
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
                // Only an even number of characters forms pairs.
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
            for (input, field) in [(&t, 0u8), (&a, 1u8), (&sep, 2u8)] {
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

    /// Takes a project field as typed: 0 the title, which may not be
    /// empty, 1 the author, 2 the separator line. The manifest is written
    /// only when it changes.
    fn commit_field(&mut self, field: u8, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        let raw = input.read(cx).value().to_string();
        let v = raw.trim().to_string();
        let m = p.read(cx).project().manifest();
        let now = match field {
            0 => &m.title,
            1 => &m.author,
            _ => &m.separator_line,
        };
        if *now == raw || *now == v || (field == 0 && v.is_empty()) {
            return;
        }
        self.update_project(cx, |m| match field {
            0 => m.title = v,
            1 => m.author = v,
            _ => m.separator_line = v,
        });
    }

    /// Takes what the project's fields hold, when the page or the project
    /// closes before they would lose the focus.
    pub fn commit_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = [self.title.clone(), self.author.clone(), self.separator.clone()];
        for (field, input) in fields.iter().enumerate() {
            if let Some(input) = input {
                self.commit_field(field as u8, input, cx);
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

    /// The labels, statuses and keywords section, when a project is open.
    pub fn values(&self) -> Option<&Entity<ValueSettings>> {
        self.values.as_ref()
    }

    /// Shows the Project category, which holds the labels, statuses and
    /// keywords (the Project menu's "Labels and statuses", §4.9).
    pub fn show_project(&mut self, cx: &mut Context<Self>) {
        self.show(Category::Project, cx);
    }

    /// Shows the shortcut editor (§16.3).
    pub fn show_keyboard(&mut self, cx: &mut Context<Self>) {
        self.show(Category::Keyboard, cx);
    }

    pub fn shortcuts(&self) -> &Entity<ShortcutEditor> {
        &self.shortcuts
    }

    fn show(&mut self, category: Category, cx: &mut Context<Self>) {
        // Keys pressed elsewhere are not for a list no longer shown.
        self.shortcuts.update(cx, |s, cx| s.stop(cx));
        self.category = category;
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Changed);
        cx.notify();
    }

    fn set(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut AppSettings)) {
        update_settings(cx, f);
        self.changed(cx);
    }

    fn update_project(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ruqoku_core::project::Manifest)) {
        let Some(p) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        // Written through the project's queue, so a failure is retried and guards quitting (AS-6, AS-7).
        p.update(cx, |p, cx| p.update_manifest(cx, f));
        cx.notify();
    }

    // ------------------------------------------------------------ building blocks

    pub(crate) fn row(c: &Chrome, label: String, control: impl IntoElement) -> AnyElement {
        div()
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
        &self,
        id: &str,
        options: Vec<(T, String)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let mut d = div().flex().flex_wrap().gap_1().justify_end();
        for (i, (v, label)) in options.into_iter().enumerate() {
            let on = on.clone();
            let sel = v == current;
            d = d.child(
                Button::new(SharedString::from(format!("{id}-{i}")))
                    .xsmall()
                    .label(label)
                    .selected(sel)
                    .when(!sel, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| on(this, v, cx))),
            );
        }
        d.into_any_element()
    }

    fn toggle(
        &self,
        id: &str,
        checked: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let entity = cx.entity().downgrade();
        Switch::new(SharedString::from(id.to_string()))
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
        &self,
        id: &str,
        value: String,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, i32, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let on2 = on.clone();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new(SharedString::from(format!("{id}-minus")))
                    .xsmall()
                    .ghost()
                    .icon(IconName::Minus)
                    .on_click(cx.listener(move |this, _, _, cx| on(this, -1, cx))),
            )
            .child(div().w(px(56.0)).text_center().text_sm().child(value))
            .child(
                Button::new(SharedString::from(format!("{id}-plus")))
                    .xsmall()
                    .ghost()
                    .icon(IconName::Plus)
                    .on_click(cx.listener(move |this, _, _, cx| on2(this, 1, cx))),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ categories

    fn general(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = cx.global::<EditorConfig>().settings().clone();
        let lang = cx.lang();
        let langs: Vec<(Lang, String)> = Lang::ALL.iter().map(|l| (*l, l.native_name().to_string())).collect();
        let themes = vec![
            (ThemeChoice::System, lang.t("theme.system")),
            (ThemeChoice::Light, lang.t("theme.light")),
            (ThemeChoice::Dark, lang.t("theme.dark")),
        ];
        let mut accents = div().flex().gap_1();
        for (i, a) in Accent::ALL.iter().enumerate() {
            let a = *a;
            let sel = s.accent == a;
            accents = accents.child(
                div()
                    .id(SharedString::from(format!("accent-{i}")))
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
            Self::row(
                c,
                lang.t("settings.language"),
                // IN-2: the configuration takes the language from the settings, and every window redraws.
                self.choice("lang", langs, lang, cx, |this, l, cx| this.set(cx, |s| s.language = Some(l))),
            ),
            Self::row(
                c,
                lang.t("settings.reopen_last"),
                self.toggle("reopen", s.reopen_last, cx, |this, v, cx| this.set(cx, |s| s.reopen_last = v)),
            ),
            Self::row(c, lang.t("settings.accent"), accents),
            Self::row(
                c,
                lang.t("settings.theme"),
                self.choice("theme", themes, s.theme, cx, |this, v, cx| this.set(cx, |s| s.theme = v)),
            ),
        ]
    }

    fn editor(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let mode = self.mode;
        let ap = s.appearance(mode).clone();
        let modes = vec![
            (WritingMode::Vertical, lang.t("mode.vertical")),
            (WritingMode::Horizontal, lang.t("mode.horizontal")),
        ];
        // Every family the registry has; a stored family it lacks selects none (FN-16).
        let families = cx.global::<EditorConfig>().engine().fonts.families();
        let fonts: Vec<(Option<usize>, String)> =
            families.iter().enumerate().map(|(i, f)| (Some(i), f.name.clone())).collect();
        let font_cur = families.iter().position(|f| f.id == ap.font);
        let font_ids: std::rc::Rc<[_]> = families.into_iter().map(|f| f.id).collect();
        let palettes = |cur: Palette| -> Vec<(Palette, String)> {
            let _ = cur;
            [Palette::White, Palette::Paper, Palette::Sepia, Palette::Dark, Palette::Black]
                .iter()
                .map(|p| (*p, lang.t(p.key())))
                .collect()
        };
        let mut out = vec![
            Self::row(
                c,
                lang.t("settings.mode_for"),
                self.choice("emode", modes, mode, cx, |this, m, cx| {
                    this.mode = m;
                    cx.notify();
                }),
            ),
            Self::row(
                c,
                lang.t("settings.font"),
                self.choice("font", fonts, font_cur, cx, move |this, i, cx| {
                    if let Some(id) = i.and_then(|i| font_ids.get(i)).cloned() {
                        this.set(cx, |s| s.appearance_mut(mode).font = id)
                    }
                }),
            ),
            Self::row(
                c,
                lang.t("settings.size"),
                self.stepper("size", format!("{}px", ap.size), cx, move |this, d, cx| {
                    this.set(cx, |s| s.appearance_mut(mode).size += d as f32)
                }),
            ),
            Self::row(
                c,
                lang.t("settings.line_spacing"),
                self.stepper("lsp", format!("{:.1}", ap.line_spacing), cx, move |this, d, cx| {
                    this.set(cx, |s| {
                        let a = s.appearance_mut(mode);
                        a.line_spacing = ((a.line_spacing + d as f32 * 0.1) * 10.0).round() / 10.0;
                    })
                }),
            ),
            Self::row(
                c,
                lang.t("settings.letter_spacing"),
                self.stepper("lts", format!("{:.2}", ap.letter_spacing), cx, move |this, d, cx| {
                    this.set(cx, |s| {
                        let a = s.appearance_mut(mode);
                        a.letter_spacing = ((a.letter_spacing + d as f32 * 0.05) * 100.0).round() / 100.0;
                    })
                }),
            ),
            Self::row(
                c,
                lang.t("settings.line_length"),
                self.stepper(
                    "llen",
                    lang.t_args("settings.chars_n", &[("n", &ap.line_length.to_string())]),
                    cx,
                    move |this, d, cx| {
                        this.set(cx, |s| {
                            let a = s.appearance_mut(mode);
                            a.line_length = (a.line_length as i32 + d).max(1) as u32;
                        })
                    },
                ),
            ),
            Self::row(
                c,
                lang.t("settings.fit"),
                self.toggle("fit", ap.fit, cx, move |this, v, cx| this.set(cx, |s| s.appearance_mut(mode).fit = v)),
            ),
            Self::heading(c, lang.t("settings.palette")),
        ];
        out.push(Self::row(
            c,
            lang.t("settings.palette_light"),
            self.choice("pal-l", palettes(s.palette_light), s.palette_light, cx, |this, p, cx| {
                this.set(cx, |s| s.palette_light = p)
            }),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.palette_dark"),
            self.choice("pal-d", palettes(s.palette_dark), s.palette_dark, cx, |this, p, cx| {
                this.set(cx, |s| s.palette_dark = p)
            }),
        ));
        out.push(Self::heading(c, lang.t("settings.caret")));
        out.push(Self::row(
            c,
            lang.t("settings.caret_blink"),
            self.toggle("blink", s.caret_blink, cx, |this, v, cx| this.set(cx, |s| s.caret_blink = v)),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.caret_width"),
            self.stepper("cw", format!("{}px", s.caret_width), cx, |this, d, cx| {
                this.set(cx, |s| s.caret_width = (s.caret_width + d as f32).clamp(1.0, 4.0))
            }),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.highlight_line"),
            self.toggle("hline", s.highlight_current_line, cx, |this, v, cx| {
                this.set(cx, |s| s.highlight_current_line = v)
            }),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.show_title"),
            self.toggle("stitle", s.show_title, cx, |this, v, cx| this.set(cx, |s| s.show_title = v)),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.typewriter"),
            self.toggle("typewriter", s.typewriter_scrolling, cx, |this, v, cx| {
                this.set(cx, |s| s.typewriter_scrolling = v)
            }),
        ));
        out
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
        let marks: Vec<(ExplicitMark, String)> = ExplicitMark::ALL.iter().map(|m| (*m, m.char().to_string())).collect();
        vec![
            Self::row(
                c,
                lang.t("settings.strictness"),
                self.choice("strict", strict, s.strictness, cx, |this, v, cx| this.set(cx, |s| s.strictness = v)),
            ),
            Self::row(
                c,
                lang.t("settings.hanging"),
                self.toggle("hang", s.hanging, cx, |this, v, cx| this.set(cx, |s| s.hanging = v)),
            ),
            Self::row(
                c,
                lang.t("settings.tcy"),
                self.choice("tcy", tcy, s.tcy, cx, |this, v, cx| this.set(cx, |s| s.tcy = v)),
            ),
            Self::row(
                c,
                lang.t("settings.mark_vertical"),
                self.choice("mv", marks.clone(), s.standard_mark_vertical, cx, |this, v, cx| {
                    this.set(cx, |s| s.standard_mark_vertical = v)
                }),
            ),
            Self::row(
                c,
                lang.t("settings.mark_horizontal"),
                self.choice("mh", marks, s.standard_mark_horizontal, cx, |this, v, cx| {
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
            Self::row(
                c,
                lang.t("settings.bracket_pairing"),
                self.toggle("pairing", a.bracket_pairing, cx, |this, v, cx| {
                    this.set(cx, |s| s.assists.bracket_pairing = v)
                }),
            ),
            Self::row(c, lang.t("settings.pairs"), div().w(px(200.0)).child(Input::new(&self.pairs).xsmall())),
            Self::row(
                c,
                lang.t("settings.wrap_selection"),
                self.toggle("wrap", a.wrap_selection, cx, |this, v, cx| this.set(cx, |s| s.assists.wrap_selection = v)),
            ),
            Self::row(
                c,
                lang.t("settings.convert_notation"),
                self.toggle("conv", a.convert_notation, cx, |this, v, cx| {
                    this.set(cx, |s| s.assists.convert_notation = v)
                }),
            ),
            Self::row(
                c,
                lang.t("settings.indent_manuscript"),
                self.toggle("indm", a.indent_manuscript, cx, |this, v, cx| {
                    this.set(cx, |s| s.assists.indent_manuscript = v)
                }),
            ),
            Self::row(
                c,
                lang.t("settings.indent_elsewhere"),
                self.toggle("inde", a.indent_elsewhere, cx, |this, v, cx| {
                    this.set(cx, |s| s.assists.indent_elsewhere = v)
                }),
            ),
            Self::row(
                c,
                lang.t("settings.indent_pasted"),
                self.toggle("indp", a.indent_pasted, cx, |this, v, cx| this.set(cx, |s| s.assists.indent_pasted = v)),
            ),
            Self::row(
                c,
                lang.t("settings.warn_period"),
                self.toggle("warn", a.warn_period, cx, |this, v, cx| this.set(cx, |s| s.assists.warn_period = v)),
            ),
            Self::row(
                c,
                lang.t("settings.warn_closing"),
                div().w(px(200.0)).child(Input::new(&self.closing).xsmall()),
            ),
            Self::row(
                c,
                lang.t("settings.tab_inserts"),
                self.choice("tab", tabs, a.tab_inserts, cx, |this, v, cx| this.set(cx, |s| s.assists.tab_inserts = v)),
            ),
        ]
    }

    /// Structure views (§15): the Continuous view's boundaries (CV-2) and
    /// tree clicks (CV-9), how the tree shows labels and what its rows end with.
    fn structure(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let labels =
            vec![(TreeLabel::Dot, lang.t("settings.tree_label_dot")), (TreeLabel::Tint, lang.t("settings.tree_label_tint"))];
        // MD-2: the open project's own title for the status field.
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
            Self::row(
                c,
                lang.t("settings.continuous_titles"),
                self.toggle("cv-titles", s.continuous_titles, cx, |this, v, cx| {
                    this.set(cx, |s| s.continuous_titles = v)
                }),
            ),
            Self::row(
                c,
                lang.t("settings.continuous_boundary"),
                self.choice("cv-boundary", boundaries, s.continuous_boundary, cx, |this, v, cx| {
                    this.set(cx, |s| s.continuous_boundary = v)
                }),
            ),
            Self::row(
                c,
                lang.t("settings.tree_click_scrolls"),
                self.toggle("cv-tree-scrolls", s.tree_click_scrolls, cx, |this, v, cx| {
                    this.set(cx, |s| s.tree_click_scrolls = v)
                }),
            ),
            Self::heading(c, lang.t("tree.title")),
            Self::row(
                c,
                lang.t("settings.tree_label"),
                self.choice("tree-label", labels, s.tree_label, cx, |this, v, cx| this.set(cx, |s| s.tree_label = v)),
            ),
            Self::row(
                c,
                lang.t("settings.tree_badge"),
                self.choice("tree-badge", badges, s.tree_badge, cx, |this, v, cx| this.set(cx, |s| s.tree_badge = v)),
            ),
        ]
    }

    /// Snapshots (§9): the one before the first edit of the day (SN-3), and
    /// how many automatic ones each document keeps (SN-4).
    fn snapshots(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let s = cx.global::<EditorConfig>().settings().clone();
        let (min, max) = SNAPSHOT_LIMIT;
        vec![
            Self::row(
                c,
                lang.t("settings.snapshot_daily"),
                self.toggle("snap-daily", s.snapshot_daily, cx, |this, v, cx| this.set(cx, |s| s.snapshot_daily = v)),
            ),
            Self::row(
                c,
                lang.t("settings.snapshot_limit"),
                self.stepper("snap-limit", i18n::format_int(s.snapshot_limit as usize), cx, move |this, d, cx| {
                    this.set(cx, |s| s.snapshot_limit = s.snapshot_limit.saturating_add_signed(d).clamp(min, max))
                }),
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
        let modes = vec![
            (WritingMode::Vertical, lang.t("mode.vertical")),
            (WritingMode::Horizontal, lang.t("mode.horizontal")),
        ];
        let bases =
            vec![(CountBasis::NoWhitespace, lang.t("count.no_whitespace")), (CountBasis::All, lang.t("count.all"))];
        let mut narou: Vec<(char, String)> = vec![('・', "・".to_string())];
        narou.extend(ExplicitMark::ALL.iter().map(|x| (x.char(), x.char().to_string())));
        let mut out = Vec::new();
        if let Some(t) = &self.title {
            out.push(Self::row(c, lang.t("settings.project_title"), div().w(px(260.0)).child(Input::new(t).xsmall())));
        }
        if let Some(a) = &self.author {
            out.push(Self::row(c, lang.t("settings.author"), div().w(px(260.0)).child(Input::new(a).xsmall())));
        }
        out.push(Self::row(
            c,
            lang.t("settings.default_mode"),
            self.choice("pmode", modes, m.default_mode, cx, |this, v, cx| {
                this.update_project(cx, |m| m.default_mode = v)
            }),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.primary_count"),
            self.choice("pcount", bases, m.primary_count, cx, |this, v, cx| {
                this.update_project(cx, |m| m.primary_count = v)
            }),
        ));
        for site in [Site::Kakuyomu, Site::Narou] {
            let on = m.sites.contains(&site);
            out.push(Self::row(
                c,
                lang.t_args("settings.posting_site", &[("site", &lang.t(site.key()))]),
                self.toggle(&format!("site-{}", util::name_of(&site)), on, cx, move |this, v, cx| {
                    this.update_project(cx, |m| {
                        m.sites.retain(|s| *s != site);
                        if v {
                            m.sites.push(site);
                        }
                    })
                }),
            ));
        }
        out.push(Self::row(
            c,
            lang.t("settings.keep_marks"),
            self.toggle("keep", m.keep_explicit_marks, cx, |this, v, cx| {
                this.update_project(cx, |m| m.keep_explicit_marks = v)
            }),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.narou_emphasis"),
            self.choice("narou", narou, m.narou_emphasis, cx, |this, v, cx| {
                this.update_project(cx, |m| m.narou_emphasis = v)
            }),
        ));
        out.push(Self::row(
            c,
            lang.t("settings.separator_blank"),
            self.stepper("sep", m.separator_blank_lines.to_string(), cx, |this, d, cx| {
                this.update_project(cx, |m| {
                    m.separator_blank_lines = (m.separator_blank_lines as i32 + d).clamp(0, 5) as usize
                })
            }),
        ));
        if let Some(s) = &self.separator {
            out.push(Self::row(
                c,
                lang.t("settings.separator_line"),
                div().w(px(200.0)).child(Input::new(s).xsmall()),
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
        let cats = [
            Category::General,
            Category::Editor,
            Category::Typesetting,
            Category::Assists,
            Category::Structure,
            Category::Snapshots,
            Category::Keyboard,
            Category::Project,
        ];
        let mut nav = div()
            .w(px(200.0))
            .flex_none()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(c.border)
            .bg(c.sidebar);
        for (i, k) in cats.iter().enumerate() {
            let k = *k;
            let sel = self.category == k;
            nav = nav.child(
                div()
                    .id(SharedString::from(format!("cat-{i}")))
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
        let body = div()
            .id("settings-body")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .px_6()
            .py_4()
            .child(div().max_w(px(640.0)).flex().flex_col().children(rows));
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
                                .icon(IconName::Close)
                                .tooltip(lang.t("settings.close"))
                                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                        ),
                    ),
            )
            .child(div().flex_1().min_h_0().flex().child(nav).child(body))
    }
}
