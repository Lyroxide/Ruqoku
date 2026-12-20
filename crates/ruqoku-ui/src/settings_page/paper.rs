//! The ordinary editor's project colours and backdrop. The image controls
//! also edit a Focus Mode preset, but never both at once.

use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::{ObjectFit, StyledImage, Task, img};
use ruqoku_core::focus::{Backdrop, Fit};
use ruqoku_core::images::ImageError;
use ruqoku_core::project::{EditorAppearance, NewImage};
use ruqoku_editor::EditorPaper;

use super::*;
use crate::theme::rgb_of;

pub(super) struct BackdropEditor {
    colour: Entity<ColorPickerState>,
    choosing: Option<Task<()>>,
    error: Option<ImageError>,
    _sub: Subscription,
}

impl BackdropEditor {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsPage>) -> Self {
        let initial = chrome(cx).border;
        let colour = cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial));
        let sub = cx.subscribe(&colour, |this, _, ev: &ColorPickerEvent, cx| {
            if let ColorPickerEvent::Change(Some(c)) = ev {
                this.set_editor_backdrop(Some(Backdrop::Color(rgb_of(*c))), cx);
            }
        });
        Self { colour, choosing: None, error: None, _sub: sub }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    None,
    Colour,
    Image,
}

#[derive(Clone, Copy)]
enum Adjustment {
    Position(usize),
    Dim,
    Blur,
}

impl Adjustment {
    /// A missing step resets just this control.
    fn change(self, bg: &mut Backdrop, step: Option<i32>) {
        let Backdrop::Image { position, dim, blur, .. } = bg else { return };
        let percent = |v: i32, default| step.map_or(default, |d| (v + d * 5).clamp(0, 100));
        match self {
            Self::Position(i) => position[i] = percent(i32::from(position[i]), 50) as u8,
            Self::Dim => *dim = percent((*dim * 100.0).round() as i32, 0) as f32 / 100.0,
            Self::Blur => *blur = step.map_or(0.0, |d| blur.round() + d as f32 * 4.0),
        }
        bg.sanitize();
    }
}

impl SettingsPage {
    fn edit_paper(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut EditorAppearance)) {
        if let Some(project) = self.project.as_ref().and_then(|p| p.upgrade()) {
            project.update(cx, |p, cx| p.update_paper(cx, edit));
        }
    }

    fn edit_image(&mut self, preset: Option<&str>, cx: &mut Context<Self>, edit: impl FnOnce(&mut Backdrop)) {
        match preset {
            Some(id) => self.edit_preset(id, cx, |p| edit(&mut p.backdrop)),
            None => self.edit_paper(cx, |paper| {
                if let Some(bg) = &mut paper.backdrop {
                    edit(bg);
                }
            }),
        }
    }

    pub(super) fn image_entries(
        c: &Chrome,
        bg: &Backdrop,
        preset: Option<String>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Vec<Entry> {
        let Backdrop::Image { fit, position, dim, blur, .. } = *bg else { return Vec::new() };
        let lang = cx.lang();
        // Both groups can be visible together in search results.
        let prefix = if preset.is_some() { "p" } else { "e" };
        let id = format!("{prefix}fit");
        let options = [
            (Fit::Cover, lang.t("focus.fit_cover"), !disabled),
            (Fit::Contain, lang.t("focus.fit_contain"), !disabled),
            (Fit::Tile, lang.t("focus.fit_tile"), !disabled),
        ];
        let mut terms = terms_of(&["focus.fit"]);
        terms.extend(options.iter().map(|(_, label, _)| label.clone()));
        let write = {
            let preset = preset.clone();
            move |this: &mut Self, v, cx: &mut Context<Self>| {
                this.edit_image(preset.as_deref(), cx, |bg| {
                    if let Backdrop::Image { fit, .. } = bg {
                        *fit = v;
                    }
                });
            }
        };
        let set = write.clone();
        let control =
            widgets::page_choices(&id, options, fit, cx, move |this, v, _, cx| set(this, v, cx)).justify_end();
        let element = Self::row_with_reset(
            c,
            &id,
            lang.t("focus.fit"),
            control,
            !disabled && fit != Fit::default(),
            cx,
            move |this, _, cx| write(this, Fit::default(), cx),
        );
        let mut rows = vec![Entry { terms, element }];
        let mut add = |field: Adjustment, id: &str, key: &str, value: String, changed| {
            let id = format!("{prefix}{id}");
            let name = lang.t(key);
            let (a, b) = (preset.clone(), preset.clone());
            let control = Self::stepper_in(&id, &name, value, disabled, cx, move |this, d, cx| {
                this.edit_image(a.as_deref(), cx, |bg| field.change(bg, Some(d)));
            });
            let element = Self::row_with_reset(c, &id, name, control, changed && !disabled, cx, move |this, _, cx| {
                this.edit_image(b.as_deref(), cx, |bg| field.change(bg, None));
            });
            rows.push(Entry { terms: terms_of(&[key]), element });
        };
        if fit == Fit::Cover {
            for (axis, key, id) in [(0, "focus.position_x", "imgx"), (1, "focus.position_y", "imgy")] {
                add(Adjustment::Position(axis), id, key, format!("{}%", position[axis]), position[axis] != 50);
            }
        }
        add(Adjustment::Dim, "imgdim", "focus.image_dim", format!("{}%", (dim * 100.0).round()), dim > 0.0);
        add(Adjustment::Blur, "blur", "focus.blur", format!("{}px", blur.round()), blur > 0.0);
        rows
    }

    pub(super) fn sync_editor_colour(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor_backdrop else { return };
        let Some(project) = self.project.as_ref().and_then(|p| p.upgrade()) else { return };
        if let Some(Backdrop::Color(v)) = project.read(cx).project().manifest().editor.backdrop
            && editor.colour.read(cx).value().map(rgb_of) != Some(v)
        {
            editor.colour.update(cx, |s, cx| s.set_value(rgb(v), window, cx));
        }
    }

    pub(super) fn paper_group(&self, c: &Chrome, s: &AppSettings, def: &AppSettings, cx: &mut Context<Self>) -> Group {
        let lang = cx.lang();
        let palettes: Vec<_> = Palette::ALL.iter().map(|p| (*p, lang.t(p.key()))).collect();
        let Some(project) = self.project.as_ref().and_then(|p| p.upgrade()) else {
            return Group::titled(
                "settings.palette",
                vec![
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
                ],
            );
        };
        let paper = project.read(cx).paper.clone();
        let appearance = paper.read(cx).appearance.clone();
        let mut rows = Vec::new();
        for (key, id, dark, current) in [
            ("settings.palette_light", "pal-l", false, appearance.palette_light),
            ("settings.palette_dark", "pal-d", true, appearance.palette_dark),
        ] {
            let mut terms = terms_of(&[key, "settings.palette"]);
            terms.extend(palettes.iter().map(|(_, label)| label.clone()));
            let write = move |this: &mut Self, v, cx: &mut Context<Self>| {
                this.edit_paper(cx, |paper| if dark { paper.palette_dark = v } else { paper.palette_light = v });
            };
            let control = Self::choice(id, palettes.clone(), appearance.palette(s, dark), cx, move |this, v, cx| {
                write(this, Some(v), cx)
            });
            let element =
                Self::row_with_reset(c, id, lang.t(key), control, current.is_some(), cx, move |this, _, cx| {
                    write(this, None, cx)
                });
            rows.push(Entry { terms, element });
        }
        rows.push(self.editor_backdrop_entry(c, &paper, cx));
        if let Some(bg) = &appearance.backdrop {
            let opacity = appearance.paper_opacity;
            let default = EditorAppearance::default().paper_opacity;
            let name = lang.t("settings.paper_opacity");
            let control = Self::stepper("eopacity", &name, format!("{opacity}%"), cx, |this, d, cx| {
                this.edit_paper(cx, |paper| {
                    paper.paper_opacity = (i32::from(paper.paper_opacity) + d * 5).clamp(0, 100) as u8;
                });
            });
            let element =
                Self::row_with_reset(c, "eopacity", name, control, opacity != default, cx, move |this, _, cx| {
                    this.edit_paper(cx, |paper| paper.paper_opacity = default);
                });
            rows.push(Entry { terms: terms_of(&["settings.paper_opacity"]), element });
            rows.extend(Self::image_entries(c, bg, None, false, cx));
        }
        Group::titled("settings.project_paper", rows)
    }

    fn set_editor_backdrop(&mut self, backdrop: Option<Backdrop>, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor_backdrop else { return };
        editor.choosing = None;
        editor.error = None;
        self.edit_paper(cx, |paper| {
            if backdrop.is_none() {
                paper.paper_opacity = EditorAppearance::default().paper_opacity;
            }
            paper.backdrop = backdrop;
        });
        cx.notify();
    }

    fn choose_editor_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor_backdrop else { return };
        let prompt = Some(cx.t("focus.choose_image").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        editor.choosing = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = rx.await else { return };
            let Some(path) = paths.pop() else { return };
            let copy = cx.background_executor().spawn(async move { NewImage::copy_for_display(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(p) = this.project.as_ref().and_then(|p| p.upgrade()) else { return };
                let Some(editor) = &mut this.editor_backdrop else { return };
                editor.choosing = None;
                editor.error =
                    copy.and_then(|(image, decoded)| p.update(cx, |p, cx| p.set_paper_photo(image, decoded, cx))).err();
                cx.notify();
            });
        }));
    }

    fn editor_backdrop_entry(&self, c: &Chrome, paper: &Entity<EditorPaper>, cx: &mut Context<Self>) -> Entry {
        let lang = cx.lang();
        let editor = self.editor_backdrop.as_ref().expect("the project's backdrop editor");
        let paper = paper.read(cx);
        let error = editor.error.or(paper.error).map(|e| e.message(lang));
        let mut control = div().flex().items_center().gap_2();
        let current = match &paper.appearance.backdrop {
            None => Kind::None,
            Some(Backdrop::Color(_)) => {
                let picker = ColorPicker::new(&editor.colour)
                    .featured_colors(presets::featured())
                    .accessibility_label(lang.t("focus.backdrop_colour"));
                control = control.child(presets::framed(c, picker));
                Kind::Colour
            }
            Some(Backdrop::Image { .. }) => {
                control = control
                    .children(paper.image.clone().map(|image| {
                        div()
                            .debug_selector(|| "editor-photo".into())
                            .w(px(52.0))
                            .h(scale::PAGE_CONTROL)
                            .rounded(px(4.0))
                            .overflow_hidden()
                            .child(img(image).size_full().object_fit(ObjectFit::Cover))
                    }))
                    .child(
                        widgets::button("ebackdrop-choose")
                            .debug_selector(|| "ebackdrop-choose".into())
                            .large()
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| this.choose_editor_image(window, cx)))
                            .icon_tip(IconName::FolderOpen, lang.t("focus.choose_image")),
                    );
                Kind::Image
            }
        };
        let kinds = [
            (Kind::None, lang.t("settings.no_backdrop"), true),
            (Kind::Colour, lang.t("focus.backdrop_colour"), true),
            (Kind::Image, lang.t("focus.backdrop_image"), true),
        ];
        let colour = editor.colour.clone();
        let kind = widgets::page_choices("ebackdrop", kinds, current, cx, move |this, kind, window, cx| match kind {
            Kind::None => this.set_editor_backdrop(None, cx),
            Kind::Colour => {
                let v = rgb_of(colour.read(cx).value().unwrap_or_else(|| chrome(cx).border));
                this.set_editor_backdrop(Some(Backdrop::Color(v)), cx);
            }
            Kind::Image => this.choose_editor_image(window, cx),
        });
        let row = Self::row_with_reset(
            c,
            "ebackdrop",
            lang.t("focus.backdrop"),
            control.child(kind),
            current != Kind::None,
            cx,
            |this, _, cx| this.set_editor_backdrop(None, cx),
        );
        let terms = terms_of(&[
            "focus.backdrop",
            "focus.backdrop_colour",
            "focus.backdrop_image",
            "focus.choose_image",
            "focus.fit",
            "focus.image_dim",
            "focus.blur",
            "settings.paper_opacity",
        ]);
        let error = error.map(|e| {
            div().debug_selector(|| "editor-photo-error".into()).px_4().pb_3().ui_body().text_color(c.warning).child(e)
        });
        Entry { terms, element: div().flex().flex_col().child(row).children(error).into_any_element() }
    }
}
