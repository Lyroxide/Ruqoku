//! Settings ▸ Focus mode: the presets focus mode can wear, and the one it
//! opens with (§11 FM-4, FM-5, FM-7; §15).

use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::{Hsla, KeyDownEvent, ObjectFit, StyledImage, hsla, img};

use ruqoku_core::focus::{BUILT_IN, Backdrop, Dimming, Fit, FocusPreset, IMAGE_EXTENSIONS, PAPER, keep_image};

use super::*;
use crate::focus::{self as presets, update_presets};
use crate::scale::TypeScale;

/// The fields of the user's preset being edited.
pub(super) struct PresetEditor {
    id: String,
    name: Entity<InputState>,
    text: Entity<ColorPickerState>,
    paper: Entity<ColorPickerState>,
    backdrop: Entity<ColorPickerState>,
    _subs: Vec<Subscription>,
}

#[derive(Clone, Copy)]
enum Colour {
    Text,
    Paper,
    Backdrop,
}

impl Colour {
    fn of(self, p: &FocusPreset) -> Option<u32> {
        match self {
            Colour::Text => Some(p.text),
            Colour::Paper => Some(p.paper),
            Colour::Backdrop => match p.backdrop {
                Backdrop::Color(c) => Some(c),
                Backdrop::Image { .. } => None,
            },
        }
    }

    fn set(self, p: &mut FocusPreset, v: u32) {
        match self {
            Colour::Text => p.text = v,
            Colour::Paper => p.paper = v,
            Colour::Backdrop => p.backdrop = Backdrop::Color(v),
        }
    }
}

fn hsla_of(v: u32) -> Hsla {
    rgb(v).into()
}

fn rgb_of(c: Hsla) -> u32 {
    let c = gpui_kit::Rgba::from(c);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(c.r) << 16) | (byte(c.g) << 8) | byte(c.b)
}

/// The built-in presets' colours, offered first by every picker.
fn featured() -> Vec<Hsla> {
    let mut out: Vec<Hsla> = Vec::new();
    for b in BUILT_IN.iter() {
        for v in [Some(b.text), Some(b.paper), Colour::Backdrop.of(b)].into_iter().flatten() {
            let v = hsla_of(v);
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

/// A colour picker in a ring of the chrome's border, so that a colour near
/// the page's own still shows.
fn framed(c: &Chrome, picker: ColorPicker) -> impl IntoElement {
    div().flex().p(px(2.0)).rounded(px(6.0)).border_1().border_color(c.border).child(picker)
}

/// Paper's: what each control resets to (§15).
fn paper() -> &'static FocusPreset {
    &BUILT_IN[0]
}

fn paper_backdrop() -> u32 {
    match paper().backdrop {
        Backdrop::Color(c) => c,
        Backdrop::Image { .. } => paper().paper,
    }
}

/// An image a backdrop can show could not be copied.
enum CopyError {
    NotAnImage,
    Io(std::io::Error),
}

/// Copies the JPEG or PNG image at `path` into `dir` (FM-7), with its own
/// extension when it has one of theirs. Returns the name it is kept under.
fn copy_backdrop(dir: &Path, path: &Path) -> Result<String, CopyError> {
    let bytes = std::fs::read(path).map_err(CopyError::Io)?;
    let format = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::Png) => "png",
        _ => return Err(CopyError::NotAnImage),
    };
    let own = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let ext = own.filter(|e| IMAGE_EXTENSIONS.contains(&e.as_str())).unwrap_or_else(|| format.to_string());
    keep_image(dir, &bytes, &ext).map_err(CopyError::Io)
}

impl PresetEditor {
    fn new(p: &FocusPreset, window: &mut Window, cx: &mut Context<SettingsPage>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(p.name.clone()));
        let owned = p.id.clone();
        let mut subs = vec![cx.subscribe_in(&name, window, move |this, input, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.rename_preset(&owned, input, window, cx);
            }
        })];
        let mut picker = |colour: Colour, cx: &mut Context<SettingsPage>| {
            let v = colour.of(p).unwrap_or_else(paper_backdrop);
            let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(hsla_of(v)));
            let id = p.id.clone();
            subs.push(cx.subscribe(&state, move |this: &mut SettingsPage, _, ev: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(c)) = ev else { return };
                let v = rgb_of(*c);
                this.edit_preset(&id, cx, |p| colour.set(p, v));
            }));
            state
        };
        let (text, paper, backdrop) =
            (picker(Colour::Text, cx), picker(Colour::Paper, cx), picker(Colour::Backdrop, cx));
        PresetEditor { id: p.id.clone(), name, text, paper, backdrop, _subs: subs }
    }

    fn picker(&self, colour: Colour) -> &Entity<ColorPickerState> {
        match colour {
            Colour::Text => &self.text,
            Colour::Paper => &self.paper,
            Colour::Backdrop => &self.backdrop,
        }
    }
}

/// A small picture of the preset: its backdrop, its paper, and a line of
/// text in its colours and font.
fn swatch(c: &Chrome, p: &FocusPreset, dir: Option<&Path>, family: Option<String>) -> AnyElement {
    let layer = div()
        .relative()
        .flex_none()
        .w(px(72.0))
        .h(px(44.0))
        .rounded(px(4.0))
        .overflow_hidden()
        .border_1()
        .border_color(c.border);
    let layer = match &p.backdrop {
        Backdrop::Color(col) => layer.bg(rgb(*col)),
        Backdrop::Image { file, dim, .. } => layer
            .bg(rgb(p.paper))
            .children(
                presets::backdrop_file(dir, file)
                    .map(|path| img(path).absolute().inset_0().size_full().object_fit(ObjectFit::Cover)),
            )
            .when(*dim > 0.0, |d| d.child(div().absolute().inset_0().bg(hsla(0.0, 0.0, 0.0, *dim)))),
    };
    let mut sheet = hsla_of(p.paper);
    sheet.a = f32::from(p.paper_opacity) / 100.0;
    let sample = div().text_size(px(11.0)).text_color(rgb(p.text)).child("吾輩は猫");
    let sample = match family {
        Some(f) => sample.font_family(SharedString::from(f)),
        None => sample,
    };
    layer
        .child(
            div()
                .absolute()
                .top(px(6.0))
                .bottom(px(6.0))
                .left(px(10.0))
                .right(px(10.0))
                .bg(sheet)
                .flex()
                .items_center()
                .justify_center()
                .child(sample),
        )
        .into_any_element()
}

impl SettingsPage {
    /// The preset shown for editing: the one chosen here, or the default.
    fn selected_preset(&self, cx: &App) -> FocusPreset {
        let all = presets::presets(cx);
        self.preset.as_deref().and_then(|id| all.get(id)).unwrap_or_else(|| presets::preset(cx)).clone()
    }

    pub fn selected_preset_id(&self, cx: &App) -> String {
        self.selected_preset(cx).id
    }

    /// The name field of the user's preset being edited; a built-in one
    /// has none, as it cannot be changed (FM-5).
    pub fn preset_name_field(&self) -> Option<&Entity<InputState>> {
        self.preset_editor.as_ref().map(|e| &e.name)
    }

    pub fn preset_error(&self) -> Option<&str> {
        self.preset_error.as_deref()
    }

    /// The writing mode the writer is using, which a preset's "Same as
    /// editor" follows: the active pane's, else the project's default.
    fn writing_mode(&self, cx: &App) -> WritingMode {
        let project = || Some(self.project.as_ref()?.upgrade()?.read(cx).project().manifest().default_mode);
        self.pane_mode.or_else(project).unwrap_or(WritingMode::Vertical)
    }

    pub fn set_pane_mode(&mut self, mode: Option<WritingMode>) {
        self.pane_mode = mode;
    }

    pub fn select_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        self.preset = Some(id.to_string());
        self.preset_error = None;
        cx.notify();
    }

    /// Copies the preset `id` as one of the user's and shows the copy for
    /// editing (FM-5).
    pub fn duplicate_preset(&mut self, id: &str, cx: &mut Context<Self>) -> Option<String> {
        let lang = cx.lang();
        let copy = update_presets(cx, |p| p.duplicate(id, lang))?;
        self.select_preset(&copy, cx);
        Some(copy)
    }

    /// The preset focus mode opens with (§15).
    pub fn make_default_preset(&mut self, id: String, cx: &mut Context<Self>) {
        self.set(cx, |s| s.focus_preset = id);
    }

    /// Asks, then deletes the user's preset `id`. Were it the default,
    /// Paper is then (FM-5).
    pub fn delete_preset(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let Some(name) = presets::presets(cx).user().iter().find(|p| p.id == id).map(|p| p.display_name(lang)) else {
            return;
        };
        let msg = lang.t_args("focus.delete_confirm", &[("name", &name)]);
        let confirmed = widgets::confirm(&msg, None, "focus.delete", window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this, cx| this.remove_preset(&id, cx));
            }
        })
        .detach();
    }

    fn remove_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        update_presets(cx, |p| p.remove(id));
        if cx.global::<EditorConfig>().settings().focus_preset == id {
            self.set(cx, |s| s.focus_preset = PAPER.to_string());
        }
        if self.preset.as_deref() == Some(id) {
            self.preset = None;
        }
        cx.notify();
    }

    /// Changes the user's preset `id`; a built-in one stays as it is.
    pub(super) fn edit_preset(&mut self, id: &str, cx: &mut Context<Self>, f: impl FnOnce(&mut FocusPreset)) {
        update_presets(cx, |p| p.update(id, f));
        cx.notify();
    }

    fn rename_preset(&mut self, id: &str, input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = presets::presets(cx).user().iter().find(|p| p.id == id).map(|p| p.name.clone()) else {
            return;
        };
        let typed = input.read(cx).value().trim().to_string();
        if typed.is_empty() {
            input.update(cx, |s, cx| s.set_value(now, window, cx));
        } else if typed != now {
            self.edit_preset(id, cx, |p| p.name = typed);
        }
    }

    /// Renames the preset being edited to what its name field holds.
    pub(super) fn commit_preset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = &self.preset_editor {
            let (id, name) = (e.id.clone(), e.name.clone());
            self.rename_preset(&id, &name, window, cx);
        }
    }

    /// Asks for an image for the backdrop of the user's preset `id`.
    fn choose_backdrop_image(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("focus.choose_image").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut v))) = rx.await
                && let Some(path) = v.pop()
            {
                let _ = this.update(cx, |this, cx| this.set_backdrop_image(id, path, cx));
            }
        })
        .detach();
    }

    /// Copies the image at `path` into the focus folder, away from the UI
    /// thread, and makes it the backdrop of the user's preset `id` (FM-7).
    pub fn set_backdrop_image(&mut self, id: String, path: PathBuf, cx: &mut Context<Self>) {
        let Some(dir) = presets::images_dir(cx) else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let copy = cx.background_spawn(async move { copy_backdrop(&dir, &path) });
        cx.spawn(async move |this, cx| {
            let kept = copy.await;
            let _ = this.update(cx, |this, cx| {
                let lang = cx.lang();
                match kept {
                    Ok(file) => {
                        this.preset_error = None;
                        this.edit_preset(&id, cx, |p| {
                            p.backdrop = match p.backdrop {
                                Backdrop::Image { fit, dim, blur, .. } => Backdrop::Image { file, fit, dim, blur },
                                Backdrop::Color(_) => Backdrop::Image { file, fit: Fit::Cover, dim: 0.0, blur: 0.0 },
                            }
                        });
                    }
                    Err(CopyError::NotAnImage) => {
                        this.preset_error = Some(lang.t_args("focus.not_an_image", &[("name", &name)]));
                    }
                    Err(CopyError::Io(e)) => {
                        let error = e.to_string();
                        this.preset_error =
                            Some(lang.t_args("focus.image_unreadable", &[("name", &name), ("error", &error)]));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes the fields match the preset shown: new ones for another
    /// preset, and colours put back by Reset.
    pub(super) fn sync_preset_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.selected_preset(cx);
        if p.is_built_in() {
            self.preset_editor = None;
            return;
        }
        if self.preset_editor.as_ref().is_none_or(|e| e.id != p.id) {
            self.preset_editor = Some(PresetEditor::new(&p, window, cx));
            return;
        }
        let Some(editor) = &self.preset_editor else { return };
        for colour in [Colour::Text, Colour::Paper, Colour::Backdrop] {
            let state = editor.picker(colour);
            if let Some(v) = colour.of(&p)
                && state.read(cx).value().map(rgb_of) != Some(v)
            {
                state.update(cx, |s, cx| s.set_value(hsla_of(v), window, cx));
            }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn preset_stepper(
        c: &Chrome,
        key: &str,
        id: &str,
        preset: &str,
        value: String,
        changed: bool,
        cx: &mut Context<Self>,
        step: impl Fn(&mut FocusPreset, i32) + Clone + 'static,
        reset: impl Fn(&mut FocusPreset) + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let (a, b) = (preset.to_string(), preset.to_string());
        let control =
            Self::stepper(id, &name, value, cx, move |this, d, cx| this.edit_preset(&a, cx, |p| step(p, d)));
        let element =
            Self::row_with_reset(c, id, name, control, changed, cx, move |this, _, cx| this.edit_preset(&b, cx, &reset));
        Entry { terms: terms_of(&[key]), heading: false, element }
    }

    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn preset_choice<T: Copy + PartialEq + 'static>(
        c: &Chrome,
        key: &str,
        id: &str,
        preset: &str,
        options: Vec<(T, String)>,
        current: T,
        default: T,
        cx: &mut Context<Self>,
        write: impl Fn(&mut FocusPreset, T) + Clone + 'static,
    ) -> Entry {
        let mut terms = terms_of(&[key]);
        terms.extend(options.iter().map(|(_, label)| label.clone()));
        let (a, b, w) = (preset.to_string(), preset.to_string(), write.clone());
        let control = Self::choice(id, options, current, cx, move |this, v, cx| this.edit_preset(&a, cx, |p| w(p, v)));
        let element = Self::row_with_reset(c, id, cx.t(key), control, current != default, cx, move |this, _, cx| {
            this.edit_preset(&b, cx, |p| write(p, default))
        });
        Entry { terms, heading: false, element }
    }

    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn preset_colour(
        c: &Chrome,
        key: &str,
        id: &str,
        p: &FocusPreset,
        colour: Colour,
        state: &Entity<ColorPickerState>,
        cx: &mut Context<Self>,
    ) -> Entry {
        let name = cx.t(key);
        let picker = ColorPicker::new(state).small().featured_colors(featured()).accessibility_label(name.clone());
        let default = colour.of(paper()).unwrap_or_else(paper_backdrop);
        let changed = colour.of(p).is_some_and(|v| v != default);
        let preset = p.id.clone();
        let element = Self::row_with_reset(c, id, name, framed(c, picker), changed, cx, move |this, _, cx| {
            this.edit_preset(&preset, cx, |p| colour.set(p, default))
        });
        Entry { terms: terms_of(&[key]), heading: false, element }
    }

    fn preset_list(&mut self, c: &Chrome, selected: &FocusPreset, cx: &mut Context<Self>) -> Entry {
        let lang = cx.lang();
        let all: Vec<FocusPreset> = presets::presets(cx).all().cloned().collect();
        let default = presets::preset(cx).id.clone();
        let dir = presets::images_dir(cx);
        let editors = cx.global::<EditorConfig>().settings().appearance(self.writing_mode(cx)).font.clone();
        let mut terms = terms_of(&["focus.presets", "focus.default", "focus.make_default", "focus.duplicate"]);
        let ids: Vec<String> = all.iter().map(|p| p.id.clone()).collect();
        let mut list = div()
            .id("focus-presets")
            .role(Role::ListBox)
            .aria_label(lang.t("focus.presets"))
            .track_focus(&self.preset_list)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                let (at, last) = (ids.iter().position(|id| *id == this.selected_preset_id(cx)), ids.len() - 1);
                let to = match (ev.keystroke.key.as_str(), at) {
                    _ if ev.keystroke.modifiers.modified() => return,
                    ("up", Some(i)) => i.saturating_sub(1),
                    ("down", Some(i)) => (i + 1).min(last),
                    ("home", _) => 0,
                    ("end", _) => last,
                    _ => return,
                };
                cx.stop_propagation();
                this.select_preset(&ids[to], cx);
            }))
            .p_1()
            .rounded(px(8.0))
            .border_1()
            .border_color(c.bg)
            .focus_visible(|s| s.border_color(c.accent))
            .flex()
            .flex_col()
            .gap_1();
        for (i, p) in all.iter().enumerate() {
            let name = p.display_name(lang);
            terms.push(name.clone());
            let sel = p.id == selected.id;
            let family = fonts_ui::ensure_gpui_family(p.font.as_ref().unwrap_or(&editors), cx);
            let id = p.id.clone();
            let built_in = p.is_built_in().then(|| lang.t("focus.built_in"));
            list = list.child(
                div()
                    .id(SharedString::from(format!("focus-preset-{i}")))
                    .debug_selector(|| format!("focus-preset-{i}"))
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(sel)
                    .when(sel, |d| d.aria_active_descendant())
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .when(sel, |d| d.bg(c.selected))
                    .when(!sel, |d| d.hover(|d| d.bg(c.hover)))
                    .child(swatch(c, p, dir.as_deref(), family))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().ui_body().truncate().child(name))
                            .children(built_in.map(|b| div().ui_small().text_color(c.muted).child(b))),
                    )
                    .when(p.id == default, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .px_2()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(c.border)
                                .ui_small()
                                .text_color(c.muted)
                                .child(lang.t("focus.default")),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.preset_list.focus(window, cx);
                        this.select_preset(&id, cx);
                    })),
            );
        }
        let (a, b, d) = (selected.id.clone(), selected.id.clone(), selected.id.clone());
        let actions = div()
            .pt_1()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(
                widgets::button("focus-make-default")
                    .small()
                    .outline()
                    .disabled(selected.id == default)
                    .label(lang.t("focus.make_default"))
                    .on_click(cx.listener(move |this, _, _, cx| this.make_default_preset(a.clone(), cx))),
            )
            .when(default != PAPER, |r| {
                r.child(
                    widgets::button("focus-default-reset")
                        .debug_selector(|| "focus-default-reset".into())
                        .small()
                        .ghost()
                        .icon_tip(IconName::Undo, lang.t("settings.reset"))
                        .on_click(cx.listener(|this, _, _, cx| this.make_default_preset(PAPER.to_string(), cx))),
                )
            })
            .child(
                widgets::button("focus-duplicate")
                    .small()
                    .outline()
                    .label(lang.t("focus.duplicate"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.duplicate_preset(&b, cx);
                    })),
            )
            .when(!selected.is_built_in(), |r| {
                r.child(
                    widgets::button("focus-delete")
                        .small()
                        .outline()
                        .label(lang.t("focus.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| this.delete_preset(d.clone(), window, cx))),
                )
            });
        let element = div()
            .id("row-focus-presets")
            .role(Role::Group)
            .aria_label(lang.t("focus.presets"))
            .py_2()
            .border_b_1()
            .border_color(c.border)
            .flex()
            .flex_col()
            .gap_1()
            .child(list)
            .child(actions)
            .into_any_element();
        Entry { terms, heading: false, element }
    }

    /// Settings ▸ Focus mode (§15).
    pub(super) fn focus_presets(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let mut out = Vec::new();
        if let Some(state) = cx.try_global::<presets::Presets>()
            && let Some(error) = state.unreadable()
        {
            let heading = lang.t_args("focus.unreadable", &[("path", &state.path().display().to_string())]);
            let mono = gpui_kit::component::ActiveTheme::theme(&**cx).mono_font_family.clone();
            let element = div()
                .debug_selector(|| "focus-unreadable".into())
                .pb_2()
                .flex()
                .flex_col()
                .gap_1()
                .ui_small()
                .child(div().text_color(c.warning).child(heading))
                .child(div().text_color(c.warning).font_family(mono).child(error.to_string()))
                .child(div().text_color(c.muted).child(lang.t("focus.unsaved")))
                .into_any_element();
            out.push(Entry { terms: terms_of(&["focus.presets"]), heading: false, element });
        }
        let p = self.selected_preset(cx);
        out.push(Self::heading_entry(c, "focus.presets", cx));
        out.push(self.preset_list(c, &p, cx));
        let properties = [
            "focus.name",
            "focus.text_colour",
            "focus.paper_colour",
            "focus.backdrop",
            "focus.paper_width",
            "focus.paper_opacity",
            "focus.margin",
            "settings.font",
            "settings.size",
            "settings.line_spacing",
            "settings.typewriter",
            "focus.dimming",
        ];
        if p.is_built_in() || self.preset_editor.as_ref().is_none_or(|e| e.id != p.id) {
            let mut terms = terms_of(&properties);
            terms.extend(terms_of(&["focus.built_in_hint"]));
            let element = div()
                .py_2()
                .ui_body()
                .text_color(c.muted)
                .child(lang.t("focus.built_in_hint"))
                .into_any_element();
            out.push(Entry { terms, heading: false, element });
            return out;
        }
        let Some((name, text, sheet)) =
            self.preset_editor.as_ref().map(|e| (e.name.clone(), e.text.clone(), e.paper.clone()))
        else {
            return out;
        };
        let pid = p.id.clone();
        let def = paper();
        let name_input = div()
            .w(px(SettingsPage::FIELD_W))
            .child(Input::new(&name).small().aria_label(lang.t("focus.name")));
        out.push(Entry {
            terms: terms_of(&["focus.name"]),
            heading: false,
            element: Self::row(c, "pname", lang.t("focus.name"), name_input),
        });
        out.push(Self::preset_colour(c, "focus.text_colour", "ptext", &p, Colour::Text, &text, cx));
        out.push(Self::preset_colour(c, "focus.paper_colour", "ppaper", &p, Colour::Paper, &sheet, cx));

        out.extend(self.backdrop_entries(c, &p, cx));

        out.push(Self::heading_entry(c, "focus.sheet", cx));
        out.push(Self::preset_stepper(
            c,
            "focus.paper_width",
            "pwidth",
            &pid,
            lang.t_args("settings.chars_n", &[("n", &p.paper_width.to_string())]),
            p.paper_width != def.paper_width,
            cx,
            |p, d| p.paper_width = (i32::from(p.paper_width) + d).clamp(0, i32::from(u16::MAX)) as u16,
            |p| p.paper_width = paper().paper_width,
        ));
        out.push(Self::preset_stepper(
            c,
            "focus.paper_opacity",
            "popacity",
            &pid,
            format!("{}%", p.paper_opacity),
            p.paper_opacity != def.paper_opacity,
            cx,
            |p, d| p.paper_opacity = (i32::from(p.paper_opacity) + d * 5).clamp(0, 100) as u8,
            |p| p.paper_opacity = paper().paper_opacity,
        ));
        out.push(Self::preset_stepper(
            c,
            "focus.margin",
            "pmargin",
            &pid,
            lang.t_args("settings.chars_n", &[("n", &format!("{:.1}", p.margin))]),
            f32_changed(p.margin, def.margin),
            cx,
            |p, d| p.margin = ((p.margin + d as f32 * 0.5) * 2.0).round() / 2.0,
            |p| p.margin = paper().margin,
        ));

        out.push(Self::heading_entry(c, "focus.text", cx));
        out.push(self.font_picker_entry(c, FontTarget::Preset(pid.clone()), p.font.clone(), def.font.clone(), cx));
        let same = lang.t("focus.same_as_editor");
        let ed = cx.global::<EditorConfig>().settings().appearance(self.writing_mode(cx)).clone();
        out.push(Self::preset_stepper(
            c,
            "settings.size",
            "psize",
            &pid,
            p.size.map_or(same.clone(), |s| format!("{s}px")),
            p.size != def.size,
            cx,
            move |p, d| p.size = Some(p.size.unwrap_or(ed.size) + d as f32),
            |p| p.size = paper().size,
        ));
        out.push(Self::preset_stepper(
            c,
            "settings.line_spacing",
            "plsp",
            &pid,
            p.line_spacing.map_or(same, |s| format!("{s:.1}")),
            p.line_spacing != def.line_spacing,
            cx,
            move |p, d| {
                let now = p.line_spacing.unwrap_or(ed.line_spacing);
                p.line_spacing = Some(((now + d as f32 * 0.1) * 10.0).round() / 10.0);
            },
            |p| p.line_spacing = paper().line_spacing,
        ));
        let name = lang.t("settings.typewriter");
        let (a, b) = (pid.clone(), pid.clone());
        let toggle = Self::toggle("ptypewriter", &name, p.typewriter, cx, move |this, v, cx| {
            this.edit_preset(&a, cx, |p| p.typewriter = v)
        });
        out.push(Entry {
            terms: terms_of(&["settings.typewriter"]),
            heading: false,
            element: Self::row_with_reset(c, "ptypewriter", name, toggle, p.typewriter != def.typewriter, cx, move |this, _, cx| {
                this.edit_preset(&b, cx, |p| p.typewriter = paper().typewriter)
            }),
        });
        let dimming = vec![
            (Dimming::None, lang.t("focus.dim_none")),
            (Dimming::Paragraph, lang.t("focus.dim_paragraph")),
            (Dimming::Sentence, lang.t("focus.dim_sentence")),
            (Dimming::Line, lang.t("focus.dim_line")),
        ];
        out.push(Self::preset_choice(c, "focus.dimming", "pdim", &pid, dimming, p.dimming, def.dimming, cx, |p, v| {
            p.dimming = v
        }));
        out
    }

    fn backdrop_entries(&mut self, c: &Chrome, p: &FocusPreset, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let Some(colour_state) = self.preset_editor.as_ref().map(|e| e.backdrop.clone()) else { return Vec::new() };
        let image = matches!(p.backdrop, Backdrop::Image { .. });
        let pid = p.id.clone();
        let (a, b, picker) = (pid.clone(), pid.clone(), colour_state.clone());
        let kinds = [(false, lang.t("focus.backdrop_colour"), true), (true, lang.t("focus.backdrop_image"), true)];
        let kind = widgets::form_choices("pbackdrop", kinds, image, cx, move |this, to_image, window, cx| {
            if to_image {
                this.choose_backdrop_image(a.clone(), window, cx);
            } else {
                let v = colour_state.read(cx).value().map_or_else(paper_backdrop, rgb_of);
                this.edit_preset(&a, cx, |p| {
                    if matches!(p.backdrop, Backdrop::Image { .. }) {
                        p.backdrop = Backdrop::Color(v);
                    }
                });
            }
        });
        let detail = match &p.backdrop {
            Backdrop::Color(_) => {
                let picker = ColorPicker::new(&picker)
                    .small()
                    .featured_colors(featured())
                    .accessibility_label(lang.t("focus.backdrop_colour"));
                framed(c, picker).into_any_element()
            }
            Backdrop::Image { file, .. } => {
                let path = presets::backdrop_file(presets::images_dir(cx).as_deref(), file);
                let id = pid.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(path.map(|path| {
                        div()
                            .w(px(48.0))
                            .h(px(30.0))
                            .rounded(px(3.0))
                            .overflow_hidden()
                            .border_1()
                            .border_color(c.border)
                            .child(img(path).size_full().object_fit(ObjectFit::Cover))
                    }))
                    .child(
                        widgets::button("pbackdrop-choose")
                            .small()
                            .ghost()
                            .label(lang.t("focus.choose_image"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_backdrop_image(id.clone(), window, cx)
                            })),
                    )
                    .into_any_element()
            }
        };
        let control = div().flex().items_center().gap_2().child(detail).child(kind);
        let changed = p.backdrop != paper().backdrop;
        let row = Self::row_with_reset(c, "pbackdrop", lang.t("focus.backdrop"), control, changed, cx, move |this, _, cx| {
            this.edit_preset(&b, cx, |p| p.backdrop = paper().backdrop.clone())
        });
        let mut terms = terms_of(&["focus.backdrop", "focus.backdrop_colour", "focus.backdrop_image", "focus.choose_image"]);
        terms.extend(terms_of(&["focus.fit", "focus.image_dim", "focus.blur"]));
        let error = self.preset_error.clone().map(|e| div().pb_2().ui_small().text_color(c.warning).child(e));
        let mut out = vec![Entry {
            terms,
            heading: false,
            element: div().flex().flex_col().child(row).children(error).into_any_element(),
        }];
        let Backdrop::Image { fit, dim, blur, .. } = p.backdrop else { return out };
        let fits = vec![
            (Fit::Cover, lang.t("focus.fit_cover")),
            (Fit::Contain, lang.t("focus.fit_contain")),
            (Fit::Tile, lang.t("focus.fit_tile")),
        ];
        out.push(Self::preset_choice(c, "focus.fit", "pfit", &pid, fits, fit, Fit::default(), cx, |p, v| {
            if let Backdrop::Image { fit, .. } = &mut p.backdrop {
                *fit = v;
            }
        }));
        out.push(Self::preset_stepper(
            c,
            "focus.image_dim",
            "pimgdim",
            &pid,
            format!("{}%", (dim * 100.0).round()),
            dim > 0.0,
            cx,
            |p, d| {
                if let Backdrop::Image { dim, .. } = &mut p.backdrop {
                    *dim = ((*dim * 100.0).round() + d as f32 * 5.0).clamp(0.0, 100.0) / 100.0;
                }
            },
            |p| {
                if let Backdrop::Image { dim, .. } = &mut p.backdrop {
                    *dim = 0.0;
                }
            },
        ));
        out.push(Self::preset_stepper(
            c,
            "focus.blur",
            "pblur",
            &pid,
            format!("{}px", blur.round()),
            blur > 0.0,
            cx,
            |p, d| {
                if let Backdrop::Image { blur, .. } = &mut p.backdrop {
                    *blur = (blur.round() + d as f32 * 4.0).max(0.0);
                }
            },
            |p| {
                if let Backdrop::Image { blur, .. } = &mut p.backdrop {
                    *blur = 0.0;
                }
            },
        ));
        out
    }
}
