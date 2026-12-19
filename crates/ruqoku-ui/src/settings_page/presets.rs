//! Settings ▸ Focus mode: the presets focus mode can wear, and the one it
//! opens with.

use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{Hsla, KeyDownEvent, ObjectFit, Stateful, StyledImage, hsla, img};

use ruqoku_core::focus::{
    BUILT_IN, Backdrop, Dimming, Fit, FocusPreset, FrameStyle, IMAGE_EXTENSIONS, PAPER, keep_image,
};
use ruqoku_editor::Look;

use super::*;
use crate::focus::{self as presets, update_presets};
use crate::scale::TypeScale;
use crate::theme::rgb_of;

/// The fields of the user's preset being edited.
pub(super) struct PresetEditor {
    id: String,
    name: Entity<InputState>,
    text: Entity<ColorPickerState>,
    paper: Entity<ColorPickerState>,
    trim: Entity<ColorPickerState>,
    backdrop: Entity<ColorPickerState>,
    _subs: Vec<Subscription>,
}

#[derive(Clone, Copy)]
enum Colour {
    Text,
    Paper,
    Trim,
    Backdrop,
}

impl Colour {
    fn of(self, p: &FocusPreset) -> Option<u32> {
        match self {
            Colour::Text => Some(p.text),
            Colour::Paper => Some(p.paper),
            Colour::Trim => Some(p.trim),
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
            Colour::Trim => p.trim = v,
            Colour::Backdrop => p.backdrop = Backdrop::Color(v),
        }
    }
}

fn hsla_of(v: u32) -> Hsla {
    rgb(v).into()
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
    // A control's height in all, ring and gap included.
    let picker = picker.with_size(gpui_kit::component::Size::Size(scale::PAGE_CONTROL - px(6.0)));
    div().flex().p(px(2.0)).rounded(px(7.0)).border_1().border_color(c.field_edge).child(picker)
}

/// Paper's: what each control resets to.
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

/// Copies the JPEG or PNG image at `path` into `dir`, with its own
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
        let trim = picker(Colour::Trim, cx);
        PresetEditor { id: p.id.clone(), name, text, paper, trim, backdrop, _subs: subs }
    }

    fn picker(&self, colour: Colour) -> &Entity<ColorPickerState> {
        match colour {
            Colour::Text => &self.text,
            Colour::Paper => &self.paper,
            Colour::Trim => &self.trim,
            Colour::Backdrop => &self.backdrop,
        }
    }
}

/// A preset's thumbnail's height; it is as wide as its card.
const THUMB_H: f32 = 104.0;
/// Presets to a row. The column of cards is as wide as it grows in any
/// window Ruqoku allows, so four always fit.
const COLUMNS: usize = 4;
const CARD_GAP: f32 = 12.0;
/// The preview's height. A vertical line runs down it between the page's
/// margins and the preset's own, so it needs more room than a horizontal one.
const PREVIEW_VERTICAL: f32 = 400.0;
const PREVIEW_HORIZONTAL: f32 = 260.0;

/// `layer`, which is relative, with the preset's backdrop: its colour, or
/// its image over the paper's colour, fitted and darkened. A tiled image
/// covers it instead, and none is blurred; focus mode itself does both.
fn backdrop(layer: Div, p: &FocusPreset, dir: Option<&Path>) -> Div {
    match &p.backdrop {
        Backdrop::Color(col) => layer.bg(rgb(*col)),
        Backdrop::Image { file, fit, position, dim, .. } => layer
            .bg(rgb(p.paper))
            .children(presets::preview_file(dir, file).map(|path| presets::preview(path, *fit, *position)))
            .when(*dim > 0.0, |d| d.child(div().absolute().inset_0().bg(hsla(0.0, 0.0, 0.0, *dim)))),
    }
}

/// A small picture of the preset: its backdrop, its paper, and two lines
/// of text in its colours and font.
fn thumbnail(c: &Chrome, p: &FocusPreset, dir: Option<&Path>, family: Option<String>) -> AnyElement {
    let layer = div()
        .relative()
        .flex_none()
        .w_full()
        .h(px(THUMB_H))
        .rounded(px(6.0))
        .overflow_hidden()
        .border_1()
        .border_color(c.border);
    let mut sheet = hsla_of(p.paper);
    sheet.a = f32::from(p.paper_opacity) / 100.0;
    let sample = div()
        .flex()
        .flex_col()
        .text_size(px(14.0))
        .line_height(px(22.0))
        .text_color(rgb(p.text))
        .child(div().child("吾輩は猫である"))
        .child(div().child("名前はまだ無い"));
    let sample = match family {
        Some(f) => sample.font_family(SharedString::from(f)),
        None => sample,
    };
    backdrop(layer, p, dir)
        .child(
            div()
                .absolute()
                .top(px(14.0))
                .bottom(px(14.0))
                .left(px(22.0))
                .right(px(22.0))
                .when(p.frame == FrameStyle::Plain, |d| d.bg(sheet))
                .when(p.frame != FrameStyle::Plain, |d| d.child(presets::frame::surface(p)))
                .flex()
                .items_center()
                .justify_center()
                .child(sample),
        )
        .into_any_element()
}

/// A colour that can't be changed: its code, and a swatch where a picker
/// would stand.
fn colour_value(c: &Chrome, id: &str, v: u32) -> Stateful<Div> {
    let code = format!("#{v:06X}");
    div()
        .id(SharedString::from(format!("{id}-value")))
        .role(Role::Label)
        .aria_value(code.clone())
        .flex()
        .items_center()
        .gap_2()
        .child(div().ui_page().text_color(c.muted).child(code))
        .child(
            div()
                .flex()
                .p(px(2.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(c.field_edge)
                .child(div().size(scale::PAGE_CONTROL - px(6.0)).rounded(px(5.0)).bg(rgb(v))),
        )
}

/// Text that can't be changed, in the shape of a field.
fn read_only_field(c: &Chrome, id: &str, text: String) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("{id}-value")))
        .role(Role::Label)
        .aria_value(text.clone())
        .w(px(SettingsPage::TEXT_W))
        .h(scale::PAGE_FIELD)
        .px_3()
        .flex()
        .items_center()
        .rounded(px(6.0))
        .border_1()
        .border_color(c.field_edge)
        .ui_page()
        .text_color(c.muted)
        .child(div().truncate().child(text))
}

/// A small label in a ring, as a preset's card marks the default.
fn badge(c: &Chrome, text: String) -> Div {
    div()
        .flex_none()
        .px_2()
        .rounded_full()
        .border_1()
        .border_color(c.field_edge)
        .ui_body()
        .text_color(c.muted)
        .child(text)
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
    /// has none, as it cannot be changed.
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
        self.keep_typed_name(cx);
        if let Some(i) = presets::presets(cx).all().position(|p| p.id == id) {
            self.preset_scroll.scroll_to_item(i);
        }
        self.preset = Some(id.to_string());
        self.preset_error = None;
        cx.notify();
    }

    /// Renames the preset being edited to a name typed in its field but not
    /// yet committed, before the field goes with the preset shown: the
    /// field's blur comes after it has been replaced.
    fn keep_typed_name(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.preset_editor else { return };
        let (id, typed) = (e.id.clone(), e.name.read(cx).value().trim().to_string());
        if !typed.is_empty() && presets::presets(cx).user().iter().any(|p| p.id == id && p.name != typed) {
            self.edit_preset(&id, cx, |p| p.name = typed);
        }
    }

    /// Copies the preset `id` as one of the user's and shows the copy for
    /// editing.
    pub fn duplicate_preset(&mut self, id: &str, cx: &mut Context<Self>) -> Option<String> {
        self.keep_typed_name(cx);
        let lang = cx.lang();
        let copy = update_presets(cx, |p| p.duplicate(id, lang))?;
        self.select_preset(&copy, cx);
        Some(copy)
    }

    /// Adds a preset of the user's with Paper's look and shows it for
    /// editing.
    pub fn new_preset(&mut self, cx: &mut Context<Self>) -> String {
        let lang = cx.lang();
        let id = update_presets(cx, |p| p.create(lang));
        self.select_preset(&id, cx);
        id
    }

    /// The sample of writing in the shown preset's look.
    pub fn preset_preview(&self) -> &Entity<EditorView> {
        &self.preset_preview
    }

    /// The preset focus mode opens with.
    pub fn make_default_preset(&mut self, id: String, cx: &mut Context<Self>) {
        self.set(cx, |s| s.focus_preset = id);
    }

    /// Asks, then deletes the user's preset `id`. Were it the default,
    /// Paper becomes the default.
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
    /// thread, and makes it the backdrop of the user's preset `id`.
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
                            let (fit, dim, blur) = match p.backdrop {
                                Backdrop::Image { fit, dim, blur, .. } => (fit, dim, blur),
                                Backdrop::Color(_) => (Fit::Cover, 0.0, 0.0),
                            };
                            p.backdrop = Backdrop::Image { file, fit, position: [50, 50], dim, blur };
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
        // Typewriter scrolling would set the sample's first line in the
        // middle of the frame, as there is no caret to follow.
        let look = Look { typewriter: false, ..Look::from(&p) };
        let mode = self.writing_mode(cx);
        self.preset_preview.update(cx, |v, cx| {
            v.set_mode(mode, cx);
            v.set_look(Some(look), cx);
        });
        if !presets::presets(cx).is_editable(&p.id) {
            self.preset_editor = None;
            return;
        }
        if self.preset_editor.as_ref().is_none_or(|e| e.id != p.id) {
            self.preset_editor = Some(PresetEditor::new(&p, window, cx));
            return;
        }
        let Some(editor) = &self.preset_editor else { return };
        for colour in [Colour::Text, Colour::Paper, Colour::Trim, Colour::Backdrop] {
            let state = editor.picker(colour);
            if let Some(v) = colour.of(&p)
                && state.read(cx).value().map(rgb_of) != Some(v)
            {
                state.update(cx, |s, cx| s.set_value(hsla_of(v), window, cx));
            }
        }
    }

    /// A row that steps a number of the preset `preset`'s; `disabled`, it
    /// only shows the number.
    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn preset_stepper(
        c: &Chrome,
        key: &str,
        id: &str,
        preset: &str,
        value: String,
        changed: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        step: impl Fn(&mut FocusPreset, i32) + Clone + 'static,
        reset: impl Fn(&mut FocusPreset) + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let (a, b) = (preset.to_string(), preset.to_string());
        let control = Self::stepper_in(id, &name, value, disabled, cx, move |this, d, cx| {
            this.edit_preset(&a, cx, |p| step(p, d))
        });
        let element = Self::row_with_reset(c, id, name, control, changed && !disabled, cx, move |this, _, cx| {
            this.edit_preset(&b, cx, &reset)
        });
        Entry { terms: terms_of(&[key]), element }
    }

    /// A row of choices for the preset `preset`; `disabled`, it only shows
    /// the one made.
    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn preset_choice<T: Copy + PartialEq + 'static>(
        c: &Chrome,
        key: &str,
        id: &str,
        preset: &str,
        options: Vec<(T, String)>,
        current: T,
        default: T,
        disabled: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut FocusPreset, T) + Clone + 'static,
    ) -> Entry {
        let mut terms = terms_of(&[key]);
        terms.extend(options.iter().map(|(_, label)| label.clone()));
        let (a, b, w) = (preset.to_string(), preset.to_string(), write.clone());
        let options = options.into_iter().map(|(v, label)| (v, label, !disabled));
        let control = widgets::page_choices(id, options, current, cx, move |this, v, _, cx| {
            this.edit_preset(&a, cx, |p| w(p, v))
        })
        .justify_end();
        let changed = current != default && !disabled;
        let element = Self::row_with_reset(c, id, cx.t(key), control, changed, cx, move |this, _, cx| {
            this.edit_preset(&b, cx, |p| write(p, default))
        });
        Entry { terms, element }
    }

    /// A row that turns a setting of the preset `preset`'s on or off;
    /// `disabled`, it only shows which.
    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn preset_toggle(
        c: &Chrome,
        key: &str,
        id: &str,
        preset: &str,
        on: bool,
        default: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut FocusPreset, bool) + Clone + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let (a, b, w) = (preset.to_string(), preset.to_string(), write.clone());
        let entity = cx.entity().downgrade();
        let toggle = Switch::new(SharedString::from(id.to_string()))
            .large()
            .accessibility_label(name.clone())
            .checked(on)
            .disabled(disabled)
            .on_click(move |v: &bool, _, cx: &mut App| {
                let v = *v;
                if let Some(e) = entity.upgrade() {
                    e.update(cx, |this, cx| this.edit_preset(&a, cx, |p| w(p, v)));
                }
            });
        let changed = on != default && !disabled;
        let element = Self::row_with_reset(c, id, name, toggle, changed, cx, move |this, _, cx| {
            this.edit_preset(&b, cx, |p| write(p, default))
        });
        Entry { terms: terms_of(&[key]), element }
    }

    /// A row for one of the preset's colours: a picker, or with no picker
    /// to change it, its code and a swatch.
    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    fn preset_colour(
        c: &Chrome,
        key: &str,
        id: &str,
        p: &FocusPreset,
        colour: Colour,
        state: Option<&Entity<ColorPickerState>>,
        cx: &mut Context<Self>,
    ) -> Entry {
        let name = cx.t(key);
        let element = match state {
            Some(state) => {
                let picker = ColorPicker::new(state).featured_colors(featured()).accessibility_label(name.clone());
                let default = colour.of(paper()).unwrap_or_else(paper_backdrop);
                let changed = colour.of(p).is_some_and(|v| v != default);
                let preset = p.id.clone();
                Self::row_with_reset(c, id, name, framed(c, picker), changed, cx, move |this, _, cx| {
                    this.edit_preset(&preset, cx, |p| colour.set(p, default))
                })
            }
            None => Self::row(id, name, colour_value(c, id, colour.of(p).unwrap_or_else(paper_backdrop))),
        };
        Entry { terms: terms_of(&[key]), element }
    }

    fn frame_choice(c: &Chrome, p: &FocusPreset, disabled: bool, cx: &mut Context<Self>) -> Entry {
        let choices = [
            (FrameStyle::Plain, "focus.frame_plain"),
            (FrameStyle::Celestial, "focus.frame_celestial"),
            (FrameStyle::Washi, "focus.frame_washi"),
            (FrameStyle::Lattice, "focus.frame_lattice"),
            (FrameStyle::Signal, "focus.frame_signal"),
            (FrameStyle::Blossom, "focus.frame_blossom"),
            (FrameStyle::Hairline, "focus.frame_hairline"),
            (FrameStyle::Lantern, "focus.frame_lantern"),
            (FrameStyle::Veil, "focus.frame_veil"),
        ];
        let mut terms = terms_of(&["focus.frame"]);
        terms.extend(terms_of(&choices.map(|(_, key)| key)));
        let name = cx.t("focus.frame");
        let element = if disabled {
            let key = choices.iter().find(|(v, _)| *v == p.frame).expect("frame in menu").1;
            Self::row("pframe", name, read_only_field(c, "pframe", cx.t(key)))
        } else {
            let (id, reset) = (p.id.clone(), p.id.clone());
            let options = choices.into_iter().map(|(v, k)| (v, cx.t(k))).collect();
            let field = widgets::menu_choice("pframe", options, p.frame, cx, move |this, v, _, cx| {
                this.edit_preset(&id, cx, |p| p.frame = v)
            });
            Self::row_with_reset(c, "pframe", name, field, p.frame != FrameStyle::Plain, cx, move |this, _, cx| {
                this.edit_preset(&reset, cx, |p| p.frame = FrameStyle::Plain)
            })
        };
        Entry { terms, element }
    }

    /// The commands for presets over the presets, each a card with its
    /// picture, its name, and whether it is built in or the default.
    fn preset_grid(&mut self, c: &Chrome, selected: &FocusPreset, cx: &mut Context<Self>) -> Entry {
        let lang = cx.lang();
        let all: Vec<FocusPreset> = presets::presets(cx).all().cloned().collect();
        let default = presets::preset(cx).id.clone();
        let dir = presets::images_dir(cx);
        let editors = cx.global::<EditorConfig>().settings().appearance(self.writing_mode(cx)).font.clone();
        let mut terms = terms_of(&["focus.presets", "focus.new_preset", "focus.duplicate", "focus.make_default"]);
        terms.extend(terms_of(&["focus.delete", "focus.default", "focus.built_in", "focus.collection"]));
        let ids: Vec<String> = all.iter().map(|p| p.id.clone()).collect();
        let mut grid = div()
            .id("focus-presets")
            .role(Role::ListBox)
            .aria_label(lang.t("focus.presets"))
            .track_focus(&self.preset_list)
            .max_h(px(380.0))
            .overflow_y_scroll()
            .track_scroll(&self.preset_scroll)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                let at = ids.iter().position(|id| *id == this.selected_preset_id(cx)).unwrap_or(0);
                let (last, cols) = (ids.len() - 1, COLUMNS);
                let to = match ev.keystroke.key.as_str() {
                    _ if ev.keystroke.modifiers.modified() => return,
                    "left" => at.saturating_sub(1),
                    "right" => (at + 1).min(last),
                    "up" => at.checked_sub(cols).unwrap_or(at),
                    // To the next row's last card when it is short of this one's place.
                    "down" if at / cols < last / cols => (at + cols).min(last),
                    "down" => at,
                    "home" => 0,
                    "end" => last,
                    _ => return,
                };
                cx.stop_propagation();
                this.select_preset(&ids[to], cx);
            }))
            .p_1()
            .when(all.len() > COLUMNS * 2, |d| d.pr_3())
            .rounded(px(12.0))
            .border_1()
            .border_color(c.card)
            .focus_visible(|s| s.border_color(c.accent))
            .grid()
            .grid_cols(COLUMNS as u16)
            .gap(px(CARD_GAP));
        for (i, p) in all.iter().enumerate() {
            let name = p.display_name(lang);
            terms.push(name.clone());
            let sel = p.id == selected.id;
            let family = fonts_ui::ensure_gpui_family(p.font.as_ref().unwrap_or(&editors), cx);
            let id = p.id.clone();
            if sel && self.preset_scroll.bounds().size.height == px(0.0) {
                self.preset_scroll.scroll_to_item(i);
            }
            let origin = if p.is_built_in() {
                Some(lang.t("focus.built_in"))
            } else if !presets::presets(cx).is_editable(&p.id) {
                Some(lang.t("focus.collection"))
            } else {
                None
            };
            let ring = if sel { c.accent } else { hsla(0.0, 0.0, 0.0, 0.0) };
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("focus-preset-{i}")))
                    .debug_selector(|| format!("focus-preset-{i}"))
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(sel)
                    .when(sel, |d| d.aria_active_descendant())
                    .min_w_0()
                    .p(px(6.0))
                    .rounded(px(10.0))
                    .border_2()
                    .border_color(ring)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .when(sel, |d| d.bg(c.selected))
                    .when(!sel, |d| d.hover(|d| d.bg(c.hover)))
                    .child(thumbnail(c, p, dir.as_deref(), family))
                    .child(div().px_1().ui_title().truncate().child(name))
                    .child(
                        div()
                            .px_1()
                            .h(px(22.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().min_w_0().truncate().ui_body().text_color(c.muted).children(origin))
                            .when(p.id == default, |d| d.child(badge(c, lang.t("focus.default")))),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.preset_list.focus(window, cx);
                        this.select_preset(&id, cx);
                    })),
            );
        }
        let element = div()
            .id("row-focus-presets")
            .role(Role::Group)
            .aria_label(lang.t("focus.presets"))
            .px_3()
            .py_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.preset_toolbar(selected, &default, cx))
            .child(div().relative().child(grid).vertical_scrollbar(&self.preset_scroll))
            .into_any_element();
        Entry { terms, element }
    }

    /// New preset; then, for the preset shown, Duplicate, Make default and,
    /// for one of the user's, Delete, apart at the end.
    fn preset_toolbar(&self, selected: &FocusPreset, default: &str, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let (a, b, d) = (selected.id.clone(), selected.id.clone(), selected.id.clone());
        div()
            .px_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                widgets::button("focus-new")
                    .debug_selector(|| "focus-new".into())
                    .large()
                    .primary()
                    .icon(IconName::Plus)
                    .label(lang.t("focus.new_preset"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.new_preset(cx);
                    })),
            )
            .child(
                widgets::button("focus-duplicate")
                    .debug_selector(|| "focus-duplicate".into())
                    .large()
                    .outline()
                    .icon(IconName::Copy)
                    .label(lang.t("focus.duplicate"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.duplicate_preset(&a, cx);
                    })),
            )
            .child(
                widgets::button("focus-make-default")
                    .debug_selector(|| "focus-make-default".into())
                    .large()
                    .outline()
                    .icon(IconName::Star)
                    .label(lang.t("focus.make_default"))
                    .disabled(selected.id == default)
                    .on_click(cx.listener(move |this, _, _, cx| this.make_default_preset(b.clone(), cx))),
            )
            .when(default != PAPER, |r| {
                r.child(
                    widgets::button("focus-default-reset")
                        .debug_selector(|| "focus-default-reset".into())
                        .large()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.make_default_preset(PAPER.to_string(), cx)))
                        .icon_tip(IconName::Undo, lang.t("settings.reset")),
                )
            })
            .when(presets::presets(cx).is_editable(&selected.id), |r| {
                r.child(div().flex_1()).child(
                    widgets::button("focus-delete")
                        .debug_selector(|| "focus-delete".into())
                        .large()
                        .outline()
                        .icon(gpui_kit::assets::IconName::Trash)
                        .label(lang.t("focus.delete"))
                        .on_click(cx.listener(move |this, _, window, cx| this.delete_preset(d.clone(), window, cx))),
                )
            })
    }

    /// The sample of writing on the preset's backdrop, in its look and in
    /// the writing mode the writer is using.
    fn preset_preview_entry(&self, c: &Chrome, p: &FocusPreset, cx: &App) -> Entry {
        let vertical = self.writing_mode(cx) == WritingMode::Vertical;
        let height = if vertical { PREVIEW_VERTICAL } else { PREVIEW_HORIZONTAL };
        let layer = div().relative().w_full().h(px(height)).rounded(px(8.0)).border_1().border_color(c.card_edge);
        let page = if p.frame == FrameStyle::Plain {
            self.preset_preview.clone().into_any_element()
        } else {
            div()
                .absolute()
                .left(gpui_kit::relative(0.09))
                .right(gpui_kit::relative(0.09))
                .top(px(16.0))
                .bottom(px(16.0))
                .child(presets::frame::surface(p))
                .child(div().absolute().inset(px(12.0)).child(self.preset_preview.clone()))
                .into_any_element()
        };
        let frame = backdrop(layer.overflow_hidden(), p, presets::images_dir(cx).as_deref())
            .child(page)
            .child(div().id("focus-preview-cover").absolute().inset_0().block_mouse_except_scroll())
            .id("focus-preview")
            .debug_selector(|| "focus-preview".into());
        Entry {
            terms: terms_of(&["settings.preview"]),
            element: div().px_4().py_4().child(frame).into_any_element(),
        }
    }

    /// A protected preset can be edited only by making a copy.
    fn read_only_note(c: &Chrome, p: &FocusPreset, cx: &mut Context<Self>) -> Entry {
        let lang = cx.lang();
        let id = p.id.clone();
        let hint = if p.is_built_in() { "focus.built_in_hint" } else { "focus.collection_hint" };
        let element = Self::line()
            .py_3()
            .child(div().flex_1().min_w_0().ui_page().text_color(c.muted).child(lang.t(hint)))
            .child(
                widgets::button("focus-duplicate-edit")
                    .debug_selector(|| "focus-duplicate-edit".into())
                    .large()
                    .outline()
                    .icon(IconName::Copy)
                    .label(lang.t("focus.duplicate_to_edit"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.duplicate_preset(&id, cx);
                    })),
            )
            .into_any_element();
        Entry { terms: terms_of(&[hint, "focus.duplicate_to_edit"]), element }
    }

    /// A built-in preset's font, in its own face.
    fn preset_font_value(c: &Chrome, p: &FocusPreset, cx: &mut Context<Self>) -> Entry {
        let lang = cx.lang();
        let registry = cx.global::<EditorConfig>().engine().fonts.clone();
        let (label, face) = match &p.font {
            Some(id) => (fonts_ui::display_family_id(id, &registry), fonts_ui::ensure_gpui_family(id, cx)),
            None => (lang.t("focus.same_as_editor"), None),
        };
        let value = div().id("pfont-value").role(Role::Label).aria_value(label.clone()).ui_page().text_color(c.muted);
        let value = value.child(label);
        let value = match face {
            Some(f) => value.font_family(SharedString::from(f)),
            None => value,
        };
        Entry { terms: terms_of(&["settings.font"]), element: Self::row("pfont", lang.t("settings.font"), value) }
    }

    /// Settings ▸ Focus mode: the presets, a preview of the one shown, and
    /// its settings, which only a preset of the user's can change.
    pub(super) fn focus_presets(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let mut groups = Vec::new();
        if let Some(state) = cx.try_global::<presets::Presets>()
            && let Some(error) = state.unreadable()
        {
            let heading = lang.t_args("focus.unreadable", &[("path", &state.path().display().to_string())]);
            let element = Self::unreadable_notice(c, heading, error.to_string(), lang.t("focus.unsaved"), cx)
                .debug_selector(|| "focus-unreadable".into())
                .into_any_element();
            groups.push(Group::bare(Entry { terms: terms_of(&["focus.presets"]), element }));
        }
        let p = self.selected_preset(cx);
        groups.push(Group::titled("focus.presets", vec![self.preset_grid(c, &p, cx)]));
        groups.push(Group::titled("settings.preview", vec![self.preset_preview_entry(c, &p, cx)]));

        let fields = self.preset_editor.as_ref().filter(|e| e.id == p.id);
        let name = fields.map(|e| e.name.clone());
        let (text, sheet) = (fields.map(|e| e.text.clone()), fields.map(|e| e.paper.clone()));
        let disabled = name.is_none();
        let pid = p.id.clone();
        let def = paper();
        let mut out = Vec::new();
        if disabled {
            out.push(Self::read_only_note(c, &p, cx));
        }
        let name_control = match &name {
            Some(name) => {
                div().w(px(Self::TEXT_W)).child(Self::field(name).aria_label(lang.t("focus.name"))).into_any_element()
            }
            None => read_only_field(c, "pname", p.display_name(lang)).into_any_element(),
        };
        out.push(Entry {
            terms: terms_of(&["focus.name"]),
            element: Self::row("pname", lang.t("focus.name"), name_control),
        });
        out.push(Self::preset_colour(c, "focus.text_colour", "ptext", &p, Colour::Text, text.as_ref(), cx));
        out.push(Self::preset_colour(c, "focus.paper_colour", "ppaper", &p, Colour::Paper, sheet.as_ref(), cx));
        out.push(Self::frame_choice(c, &p, disabled, cx));
        if p.frame != FrameStyle::Plain {
            let trim = fields.map(|e| e.trim.clone());
            out.push(Self::preset_colour(c, "focus.trim", "ptrim", &p, Colour::Trim, trim.as_ref(), cx));
            out.push(Self::preset_toggle(c, "focus.ruled", "pruled", &pid, p.ruled, false, disabled, cx, |p, v| {
                p.ruled = v
            }));
        }
        out.extend(self.backdrop_entries(c, &p, disabled, cx));
        groups.push(Group::titled("focus.appearance", std::mem::take(&mut out)));

        out.push(Self::preset_stepper(
            c,
            "focus.paper_width",
            "pwidth",
            &pid,
            lang.t_args("settings.chars_n", &[("n", &p.paper_width.to_string())]),
            p.paper_width != def.paper_width,
            disabled,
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
            disabled,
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
            disabled,
            cx,
            |p, d| p.margin = ((p.margin + d as f32 * 0.5) * 2.0).round() / 2.0,
            |p| p.margin = paper().margin,
        ));
        groups.push(Group::titled("focus.sheet", std::mem::take(&mut out)));

        if disabled {
            out.push(Self::preset_font_value(c, &p, cx));
        } else {
            out.extend(self.font_entries(c, FontTarget::Preset(pid.clone()), p.font.clone(), def.font.clone(), cx));
        }
        let same = lang.t("focus.same_as_editor");
        let ed = cx.global::<EditorConfig>().settings().appearance(self.writing_mode(cx)).clone();
        out.push(Self::preset_stepper(
            c,
            "settings.size",
            "psize",
            &pid,
            p.size.map_or(same.clone(), |s| format!("{s}px")),
            p.size != def.size,
            disabled,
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
            disabled,
            cx,
            move |p, d| {
                let now = p.line_spacing.unwrap_or(ed.line_spacing);
                p.line_spacing = Some(((now + d as f32 * 0.1) * 10.0).round() / 10.0);
            },
            |p| p.line_spacing = paper().line_spacing,
        ));
        out.push(Self::preset_toggle(
            c,
            "settings.typewriter",
            "ptypewriter",
            &pid,
            p.typewriter,
            def.typewriter,
            disabled,
            cx,
            |p, v| p.typewriter = v,
        ));
        let dimming = vec![
            (Dimming::None, lang.t("focus.dim_none")),
            (Dimming::Paragraph, lang.t("focus.dim_paragraph")),
            (Dimming::Sentence, lang.t("focus.dim_sentence")),
            (Dimming::Line, lang.t("focus.dim_line")),
        ];
        out.push(Self::preset_choice(
            c,
            "focus.dimming",
            "pdim",
            &pid,
            dimming,
            p.dimming,
            def.dimming,
            disabled,
            cx,
            |p, v| p.dimming = v,
        ));
        groups.push(Group::titled("focus.text", out));
        groups
    }

    /// The backdrop's row, and an image's fit, darkening and blur.
    fn backdrop_entries(&mut self, c: &Chrome, p: &FocusPreset, disabled: bool, cx: &mut Context<Self>) -> Vec<Entry> {
        let lang = cx.lang();
        let colour_state = self.preset_editor.as_ref().filter(|_| !disabled).map(|e| e.backdrop.clone());
        let image = matches!(p.backdrop, Backdrop::Image { .. });
        let pid = p.id.clone();
        let (a, b, picker) = (pid.clone(), pid.clone(), colour_state.clone());
        let kinds = [
            (false, lang.t("focus.backdrop_colour"), !disabled),
            (true, lang.t("focus.backdrop_image"), !disabled),
        ];
        let kind = widgets::page_choices("pbackdrop", kinds, image, cx, move |this, to_image, window, cx| {
            if to_image {
                this.choose_backdrop_image(a.clone(), window, cx);
            } else {
                let v = colour_state.as_ref().and_then(|s| s.read(cx).value()).map_or_else(paper_backdrop, rgb_of);
                this.edit_preset(&a, cx, |p| {
                    if matches!(p.backdrop, Backdrop::Image { .. }) {
                        p.backdrop = Backdrop::Color(v);
                    }
                });
            }
        });
        let detail = match (&p.backdrop, picker) {
            (Backdrop::Color(_), Some(picker)) => {
                let picker = ColorPicker::new(&picker)
                    .featured_colors(featured())
                    .accessibility_label(lang.t("focus.backdrop_colour"));
                framed(c, picker).into_any_element()
            }
            (Backdrop::Color(v), None) => colour_value(c, "pbackdrop", *v).into_any_element(),
            (Backdrop::Image { file, .. }, _) => {
                let path = presets::preview_file(presets::images_dir(cx).as_deref(), file);
                let id = pid.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(path.map(|path| {
                        div()
                            .w(px(52.0))
                            .h(scale::PAGE_CONTROL)
                            .rounded(px(4.0))
                            .overflow_hidden()
                            .border_1()
                            .border_color(c.border)
                            .child(img(path).size_full().object_fit(ObjectFit::Cover))
                    }))
                    .when(!disabled, |d| {
                        d.child(
                            widgets::button("pbackdrop-choose")
                                .large()
                                .ghost()
                                .label(lang.t("focus.choose_image"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.choose_backdrop_image(id.clone(), window, cx)
                                })),
                        )
                    })
                    .into_any_element()
            }
        };
        let control = div().flex().items_center().gap_2().child(detail).child(kind);
        let changed = p.backdrop != paper().backdrop && !disabled;
        let name = lang.t("focus.backdrop");
        let row = Self::row_with_reset(c, "pbackdrop", name, control, changed, cx, move |this, _, cx| {
            this.edit_preset(&b, cx, |p| p.backdrop = paper().backdrop.clone())
        });
        let mut terms = terms_of(&["focus.backdrop", "focus.backdrop_colour", "focus.backdrop_image"]);
        terms.extend(terms_of(&["focus.choose_image", "focus.fit", "focus.image_dim", "focus.blur"]));
        let error = self.preset_error.clone().map(|e| div().px_4().pb_3().ui_body().text_color(c.warning).child(e));
        let mut out = vec![Entry {
            terms,
            element: div().flex().flex_col().child(row).children(error).into_any_element(),
        }];
        let Backdrop::Image { fit, position, dim, blur, .. } = p.backdrop else { return out };
        let fits = vec![
            (Fit::Cover, lang.t("focus.fit_cover")),
            (Fit::Contain, lang.t("focus.fit_contain")),
            (Fit::Tile, lang.t("focus.fit_tile")),
        ];
        out.push(Self::preset_choice(c, "focus.fit", "pfit", &pid, fits, fit, Fit::default(), disabled, cx, |p, v| {
            if let Backdrop::Image { fit, .. } = &mut p.backdrop {
                *fit = v;
            }
        }));
        if fit == Fit::Cover {
            for (axis, key, id) in [(0, "focus.position_x", "pimgx"), (1, "focus.position_y", "pimgy")] {
                out.push(Self::preset_stepper(
                    c,
                    key,
                    id,
                    &pid,
                    format!("{}%", position[axis]),
                    position[axis] != 50,
                    disabled,
                    cx,
                    move |p, d| {
                        if let Backdrop::Image { position, .. } = &mut p.backdrop {
                            position[axis] = (i32::from(position[axis]) + 5 * d).clamp(0, 100) as u8;
                        }
                    },
                    move |p| {
                        if let Backdrop::Image { position, .. } = &mut p.backdrop {
                            position[axis] = 50;
                        }
                    },
                ));
            }
        }
        out.push(Self::preset_stepper(
            c,
            "focus.image_dim",
            "pimgdim",
            &pid,
            format!("{}%", (dim * 100.0).round()),
            dim > 0.0,
            disabled,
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
            disabled,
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
