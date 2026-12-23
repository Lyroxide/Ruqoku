//! The tools the toolbar has for a text: which notes stand in its margin, how
//! its lines are set, and which way they run. The first two open menus that
//! stay while the writer ticks and drags, with the page changing behind them.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{Disableable, Selectable};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, prelude::*, px,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::{AppSettings, HeadNotes, ModeAppearance};
use ruqoku_editor::{EditorConfig, EditorView, HeadMode, Translate};

use super::{Pane, PaneEvent};
use crate::fonts_ui;
use crate::popup::{PopupMenu, PopupMenuItem};
use crate::scale::{self, TypeScale};
use crate::settings_page::update_settings;
use crate::theme::{Chrome, chrome};
use crate::toolbar::dropdown;
use crate::toolbar::fit::{Part, Ruler, Turn};
use crate::widgets::{self, IconButton, Named, act};

/// How wide the menu for the type is.
const PANEL: f32 = 348.0;
/// The room round what it holds, past the menu's own.
const INSET: (f32, f32) = (12.0, 10.0);

/// What the margin shows, in the order the menu lists it.
const NOTES: [(&str, &str, fn(&mut HeadNotes) -> &mut bool); 4] = [
    ("head-notes-synopsis", "head_notes.synopsis", |n| &mut n.synopsis),
    ("head-notes-revisions", "head_notes.revisions", |n| &mut n.revisions),
    ("head-notes-foreshadowing", "head_notes.foreshadowing", |n| &mut n.foreshadowing),
    ("head-notes-links", "head_notes.links", |n| &mut n.links),
];

/// What `marks_only` is after its row is pressed. While nothing is chosen the
/// margin shows marks only where it is `tight`, and a choice that says what
/// the page would do anyway is none.
fn next_marks(now: Option<bool>, tight: bool) -> Option<bool> {
    let wanted = !now.unwrap_or(tight);
    (wanted != tight).then_some(wanted)
}

/// The row for marks was pressed where the margin of `pane` was `tight`.
/// While marks were chosen it can't be told whether the page has room for the
/// notes, and with nothing chosen it may go on showing marks. Then the notes
/// are asked for outright, so that no press goes without an effect.
fn press_marks(pane: &WeakEntity<Pane>, tight: bool, window: &mut Window, cx: &mut App) {
    let shown = cx.global::<EditorConfig>().settings().head_notes.marks_only.unwrap_or(tight);
    toggle(cx, |s| s.head_notes.marks_only = next_marks(s.head_notes.marks_only, tight));
    let pane = pane.clone();
    // The first of these frames lays the page out, the second knows how.
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, cx| {
            if shown && margin_is_tight(&pane, cx) {
                toggle(cx, |s| s.head_notes.marks_only = Some(false));
            }
            window.refresh();
        });
    });
}

/// How the lines are set, by the sliders that set it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Measure {
    Size,
    LineSpacing,
    LetterSpacing,
    LineLength,
}

impl Measure {
    const ALL: [Measure; 4] = [Measure::Size, Measure::LineSpacing, Measure::LetterSpacing, Measure::LineLength];

    fn key(self) -> &'static str {
        match self {
            Measure::Size => "settings.size",
            Measure::LineSpacing => "settings.line_spacing",
            Measure::LetterSpacing => "settings.letter_spacing",
            Measure::LineLength => "type_menu.line_length",
        }
    }

    /// The least, the most and the step between.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Measure::Size => (10.0, 48.0, 1.0),
            Measure::LineSpacing => (1.5, 3.0, 0.05),
            Measure::LetterSpacing => (0.0, 0.2, 0.01),
            Measure::LineLength => (10.0, 80.0, 1.0),
        }
    }

    fn of(self, a: &ModeAppearance) -> f32 {
        match self {
            Measure::Size => a.size,
            Measure::LineSpacing => a.line_spacing,
            Measure::LetterSpacing => a.letter_spacing,
            Measure::LineLength => a.line_length as f32,
        }
    }

    fn put(self, a: &mut ModeAppearance, value: f32) {
        // A slider's steps add up with an error in the last places.
        let hundredths = (value * 100.0).round() / 100.0;
        match self {
            Measure::Size => a.size = value.round(),
            Measure::LineSpacing => a.line_spacing = hundredths,
            Measure::LetterSpacing => a.letter_spacing = hundredths,
            Measure::LineLength => a.line_length = value.round() as u32,
        }
    }

    fn text(self, a: &ModeAppearance, lang: Lang) -> String {
        match self {
            Measure::Size => format!("{} px", a.size),
            Measure::LineSpacing => format!("{:.2}", a.line_spacing),
            Measure::LetterSpacing => format!("{:.2}", a.letter_spacing),
            Measure::LineLength => lang.t_args("settings.chars_n", &[("n", &a.line_length.to_string())]),
        }
    }
}

/// How many characters a line has room for, where that is fewer than the
/// longest line that is set.
fn cut_short(room: f32, a: &ModeAppearance, zoom: f32) -> Option<u32> {
    let pitch = a.size * zoom * (1.0 + a.letter_spacing);
    let fits = (room / pitch).round();
    (fits >= 1.0 && fits < a.line_length as f32).then_some(fits as u32)
}

fn toggle(cx: &mut App, f: impl FnOnce(&mut AppSettings)) {
    update_settings(cx, f);
    // The application's menu shows some of these ticked too.
    crate::menus::install(cx);
}

impl Pane {
    /// The tools of the text in `editor`, in their order on the toolbar.
    pub(super) fn text_parts(&self, editor: &Entity<EditorView>, ruler: &Ruler, cx: &mut Context<Self>) -> Vec<Part> {
        let lang = cx.lang();
        let (mode, zoom, locked) = {
            let e = editor.read(cx);
            (e.mode(), e.zoom(), e.mode_locked())
        };
        let mut parts = vec![self.head_notes_part(ruler, lang, cx), self.type_part(mode, zoom, ruler, lang, cx)];
        parts.push(self.mode_part(mode, ruler, cx));
        if !self.is_continuous() {
            let icon = if locked { AssetIcon::Lock } else { AssetIcon::LockOpen };
            let pane = cx.entity().downgrade();
            let button = widgets::bar_icon("mode-lock")
                .selected(locked)
                .toggled(locked)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus(window, cx);
                    this.toggle_mode_lock(cx);
                }))
                .icon_key_tip(icon, lang.t("cmd.toggle_mode_lock"), "ruqoku::ToggleModeLock", cx);
            parts.push(Part::new(scale::CONTROL.as_f32(), button).or_rows(Turn::Rare, move |menu, _, cx| {
                menu.item(
                    widgets::menu_item(cx.t("cmd.toggle_mode_lock"), "ruqoku::ToggleModeLock", cx)
                        .checked(locked)
                        .on_click(act(&pane, |p, window, cx| {
                            p.focus(window, cx);
                            p.toggle_mode_lock(cx);
                        })),
                )
            }));
        }
        parts
    }

    fn head_notes_part(&self, ruler: &Ruler, lang: Lang, cx: &mut Context<Self>) -> Part {
        let name = lang.t("head_notes.title");
        let pane = cx.entity().downgrade();
        let folded = pane.clone();
        let panel = dropdown::panel("head-notes-menu", dropdown::word("head-notes", name.clone()), move |_, cx| {
            let (tight, marked) = (margin_is_tight(&pane, cx), pane.clone());
            let mut notes = cx.global::<EditorConfig>().settings().head_notes;
            let lang = cx.lang();
            let mut rows = dropdown::rows();
            for (id, key, field) in NOTES {
                let on = *field(&mut notes);
                rows = rows.child(dropdown::tick(id, lang.t(key), on, cx, move |_, cx| {
                    toggle(cx, |s| {
                        let on = field(&mut s.head_notes);
                        *on = !*on;
                    })
                }));
            }
            rows.child(dropdown::rule(cx))
                .child(dropdown::tick("head-notes-low", lang.t("head_notes.low"), notes.low, cx, |_, cx| {
                    toggle(cx, |s| s.head_notes.low = !s.head_notes.low)
                }))
                .child(dropdown::tick(
                    "head-notes-marks",
                    lang.t("head_notes.marks_only"),
                    notes.marks_only.unwrap_or(tight),
                    cx,
                    move |window, cx| press_marks(&marked, tight, window, cx),
                ))
        });
        Part::new(ruler.drop(&name, false), panel).or_rows(Turn::Tool, move |menu, window, cx| {
            let pane = folded.clone();
            menu.submenu(name.clone(), window, cx, move |menu, _, cx| head_notes_rows(&pane, menu, cx))
        })
    }

    /// The size and spacing of the text as it is drawn, zoom and all, over
    /// what sets them.
    fn type_part(&self, mode: WritingMode, zoom: f32, ruler: &Ruler, lang: Lang, cx: &mut Context<Self>) -> Part {
        let (size, spacing) = {
            let a = cx.global::<EditorConfig>().settings().appearance(mode);
            (format!("{}", (a.size * zoom).round()), format!("{:.1}", a.line_spacing))
        };
        let whole = lang.t_args("type_menu.label", &[("size", &size), ("spacing", &spacing)]);
        let short = lang.t_args("type_menu.size", &[("size", &size)]);
        let pane = cx.entity().downgrade();
        let menu = |name: &str| {
            let pane = pane.clone();
            let button = dropdown::word("type-menu", name.to_owned())
                .accessibility_label(format!("{}: {name}", lang.t("type_menu.title")));
            dropdown::panel("type-panel", button, move |window, cx| {
                let pane = pane.clone();
                let panel = window.use_keyed_state(("type-panel", mode as usize), cx, |_, cx| {
                    TypePanel::new(pane, mode, cx)
                });
                div().child(panel)
            })
        };
        let rows = pane.clone();
        Part::new(ruler.drop(&whole, false), menu(&whole))
            .or(Turn::Word, ruler.drop(&short, false), menu(&short))
            .or_rows(Turn::Tool, move |popup, window, cx| {
                let pane = rows.clone();
                popup.submenu(cx.t("type_menu.title"), window, cx, move |menu, _, cx| type_rows(&pane, menu, cx))
            })
    }

    /// The writing-mode toggle, as a pair whose current half is raised.
    pub(super) fn mode_part(&self, mode: WritingMode, ruler: &Ruler, cx: &mut Context<Self>) -> Part {
        let lang = cx.lang();
        let locked = self.editor().is_some_and(|e| e.read(cx).mode_locked());
        let width = ruler.word(&lang.t("mode.toggle_v")) + ruler.word(&lang.t("mode.toggle_h")) + 4.0 * 12.0 + 5.0;
        let pane = cx.entity().downgrade();
        Part::new(width, self.mode_button(mode, cx)).or_rows(Turn::View, move |menu, _, cx| {
            let mut menu = menu.separator();
            for (m, name) in [(WritingMode::Vertical, "mode.vertical"), (WritingMode::Horizontal, "mode.horizontal")] {
                menu = menu.item(PopupMenuItem::new(cx.t(name)).checked(m == mode).disabled(locked).on_click(act(
                    &pane,
                    move |p, window, cx| {
                        p.focus(window, cx);
                        if m != mode {
                            p.toggle_mode(cx);
                        }
                    },
                )));
            }
            menu.separator()
        })
    }

    fn mode_button(&self, mode: WritingMode, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let tip = lang.t("mode.toggle");
        let locked = self.editor().is_some_and(|e| e.read(cx).mode_locked());
        let mut group = widgets::segment_track(&chrome(cx)).id("pane-mode").role(Role::RadioGroup);
        for (m, id, label, name) in [
            (WritingMode::Vertical, "pane-mode-v", "mode.toggle_v", "mode.vertical"),
            (WritingMode::Horizontal, "pane-mode-h", "mode.toggle_h", "mode.horizontal"),
        ] {
            let chosen = m == mode;
            group = group.child(
                widgets::segment(widgets::button(id).px(px(12.0)), chosen, cx)
                    .disabled(locked && !chosen)
                    .named(lang.t(label))
                    .accessibility_label(lang.t(name))
                    .role(Role::RadioButton)
                    .toggled(chosen)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // Buttons don't take focus, so the pane takes it.
                        this.focus(window, cx);
                        if !chosen {
                            this.toggle_mode(cx);
                        }
                    }))
                    .key_tip(tip.clone(), "rq_editor::ToggleWritingMode", cx),
            );
        }
        group
    }
}

/// Whether the page left to itself shows marks in its margin, having no room
/// to write the notes out.
fn margin_is_tight(pane: &WeakEntity<Pane>, cx: &App) -> bool {
    let left_to_itself = cx.global::<EditorConfig>().settings().head_notes.marks_only.is_none();
    let head = pane.upgrade().and_then(|pane| pane.read(cx).editor()?.read(cx).head());
    left_to_itself && head.is_some_and(|head| head.mode == HeadMode::Mini)
}

/// The margin's notes in the … menu, where the toolbar has no room for theirs.
fn head_notes_rows(pane: &WeakEntity<Pane>, menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let (tight, pane) = (margin_is_tight(pane, cx), pane.clone());
    let mut notes = cx.global::<EditorConfig>().settings().head_notes;
    let menu = NOTES.into_iter().fold(menu, |menu, (_, key, field)| {
        let on = *field(&mut notes);
        menu.item(PopupMenuItem::new(cx.t(key)).checked(on).on_click(move |_, _, cx| {
            toggle(cx, |s| *field(&mut s.head_notes) = !on)
        }))
    });
    menu.separator()
        .item(
            PopupMenuItem::new(cx.t("head_notes.low"))
                .checked(notes.low)
                .on_click(|_, _, cx| toggle(cx, |s| s.head_notes.low = !s.head_notes.low)),
        )
        .item(
            PopupMenuItem::new(cx.t("head_notes.marks_only"))
                .checked(notes.marks_only.unwrap_or(tight))
                .on_click(move |_, window, cx| press_marks(&pane, tight, window, cx)),
        )
}

/// What a menu can do for the type: the zoom, and the way to the settings.
fn type_rows(pane: &WeakEntity<Pane>, menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let zoom = |label: &str, command: &str, by: Option<f32>, cx: &App| {
        widgets::menu_item(cx.t(label), command, cx).on_click(act(pane, move |p, window, cx| {
            p.focus(window, cx);
            if let Some(editor) = p.editor().cloned() {
                let zoom = by.map_or(1.0, |by| editor.read(cx).zoom() + by);
                editor.update(cx, |e, cx| e.set_zoom(zoom, cx));
            }
        }))
    };
    menu.item(zoom("cmd.zoom_in", "rq_editor::ZoomIn", Some(0.1), cx))
        .item(zoom("cmd.zoom_out", "rq_editor::ZoomOut", Some(-0.1), cx))
        .item(zoom("cmd.zoom_reset", "rq_editor::ZoomReset", None, cx))
        .separator()
        .item(
            PopupMenuItem::new(cx.t("type_menu.settings"))
                .on_click(act(pane, |_, _, cx| cx.emit(PaneEvent::OpenEditorSettings))),
        )
}

/// The font, the sizes and the marks of a pane's writing mode.
struct TypePanel {
    pane: WeakEntity<Pane>,
    mode: WritingMode,
    sliders: Vec<(Measure, Entity<SliderState>)>,
    _subs: Vec<Subscription>,
}

impl TypePanel {
    fn new(pane: WeakEntity<Pane>, mode: WritingMode, cx: &mut Context<Self>) -> Self {
        let appearance = cx.global::<EditorConfig>().settings().appearance(mode).clone();
        let mut subs = Vec::new();
        let sliders = Measure::ALL.map(|measure| {
            let (min, max, step) = measure.range();
            let value = measure.of(&appearance);
            let slider = cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value));
            subs.push(cx.subscribe(&slider, move |_, _, ev: &SliderEvent, cx| match ev {
                SliderEvent::Change(value) => {
                    let value = value.end();
                    cx.global_mut::<EditorConfig>().update_settings(|s| measure.put(s.appearance_mut(mode), value));
                    cx.refresh_windows();
                }
                // The file is written once, when the knob is let go.
                SliderEvent::Release(_) => update_settings(cx, |_| {}),
            }));
            (measure, slider)
        });
        TypePanel { pane, mode, sliders: sliders.into(), _subs: subs }
    }

    fn fonts(&self, chosen: &ModeAppearance, c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let mode = self.mode;
        let registry = cx.global::<EditorConfig>().engine().fonts.clone();
        let mut grid = div()
            .id("type-fonts")
            .role(Role::RadioGroup)
            .aria_label(cx.t("settings.font"))
            .max_h(px(148.0))
            .overflow_y_scroll()
            .grid()
            .grid_cols(2)
            .gap(px(4.0));
        for (i, family) in registry.families().into_iter().enumerate() {
            let on = family.id == chosen.font;
            let name = fonts_ui::display_family_id(&family.id, &registry);
            let face = fonts_ui::ensure_gpui_family(&family.id, cx).map(SharedString::from);
            let id = family.id.clone();
            grid = grid.child(
                widgets::tool(SharedString::from(format!("type-font-{i}")))
                    .debug_selector(move || format!("type-font-{i}"))
                    .role(Role::RadioButton)
                    .toggled(on)
                    .accessibility_label(name.clone())
                    .h(px(34.0))
                    .min_w_0()
                    .border_1()
                    .border_color(if on { c.primary } else { c.border })
                    .when(on, |b| b.bg(c.selected).text_color(c.selected_ink))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .ui_small()
                            .when_some(face, |d, face| d.font_family(face))
                            .child(name),
                    )
                    .on_click(move |_, _, cx| {
                        let id = id.clone();
                        update_settings(cx, |s| s.appearance_mut(mode).font = id);
                    }),
            );
        }
        grid
    }

    /// How many characters the lines of the pane have room for.
    fn cut_short(&self, a: &ModeAppearance, cx: &App) -> Option<u32> {
        let pane = self.pane.upgrade()?;
        let editor = pane.read(cx).editor()?.read(cx);
        let text = editor.page_box()?.text.size;
        let room = if self.mode == WritingMode::Vertical { text.height } else { text.width };
        cut_short(room.as_f32(), a, editor.zoom())
    }
}

impl Render for TypePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (lang, c) = (cx.lang(), chrome(cx));
        let s = cx.global::<EditorConfig>().settings().clone();
        let appearance = s.appearance(self.mode).clone();
        let title = if self.mode == WritingMode::Vertical { "type_menu.vertical" } else { "type_menu.horizontal" };
        let small = |ink: Hsla| div().flex_none().ui_small().text_color(ink);
        let sliders = self.sliders.iter().map(|(measure, state)| {
            let label = lang.t(measure.key());
            div()
                .h(scale::CONTROL)
                .flex()
                .items_center()
                .gap_2()
                // Room for the longest name and value of either language.
                .child(div().flex_none().w(px(120.0)).whitespace_nowrap().ui_body().child(label.clone()))
                .child(div().flex_1().min_w_0().child(Slider::new(state).accessibility_label(label)))
                .child(small(c.fg).w(px(60.0)).whitespace_nowrap().text_right().child(measure.text(&appearance, lang)))
        });
        let short = self.cut_short(&appearance, cx).map(|n| {
            let text = lang.t_args("type_menu.fits", &[("n", &n.to_string())]);
            div().flex().justify_end().child(small(c.muted).child(widgets::readout("type-fits", text, false)))
        });
        let zoom = self.pane.upgrade().and_then(|p| Some(p.read(cx).editor()?.read(cx).zoom()));
        let zoomed = zoom.map(|z| (z * 100.0).round()).filter(|z| *z != 100.0).map(|percent| {
            div()
                .h(scale::CONTROL)
                .flex()
                .items_center()
                .justify_between()
                .child(div().ui_body().child(lang.t_args("type_menu.zoom", &[("n", &percent.to_string())])))
                .child(
                    widgets::tool("type-zoom-reset")
                        .debug_selector(|| "type-zoom-reset".into())
                        .named(lang.t("type_menu.zoom_reset"))
                        .on_click(act(&self.pane, |p, _, cx| {
                            if let Some(editor) = p.editor().cloned() {
                                editor.update(cx, |e, cx| e.set_zoom(1.0, cx));
                            }
                        })),
                )
        });
        let fonts = self.fonts(&appearance, &c, cx);
        let tick = |id, key, on, change: fn(&mut AppSettings)| {
            dropdown::tick(id, lang.t(key), on, cx, move |_, cx| toggle(cx, change))
        };
        let every_name = s.underline_names.then(|| {
            let row = tick("type-every-name", "settings.underline_every_name", s.underline_every_name, |s| {
                s.underline_every_name = !s.underline_every_name
            });
            div().pl(px(15.0)).child(row.text_color(c.muted))
        });
        let ticks = div()
            // The words of the rows start under the sliders' names.
            .mx(px(-8.0))
            .child(tick("type-typewriter", "type_menu.typewriter", s.typewriter_scrolling, |s| {
                s.typewriter_scrolling = !s.typewriter_scrolling
            }))
            .child(tick("type-invisibles", "settings.show_invisibles", s.show_invisibles, |s| {
                s.show_invisibles = !s.show_invisibles
            }))
            .child(tick("type-names", "settings.underline_names", s.underline_names, |s| {
                s.underline_names = !s.underline_names
            }))
            .children(every_name)
            .child(tick("type-ruled", "type_menu.ruled_lines", s.ruled_lines, |s| s.ruled_lines = !s.ruled_lines));
        div()
            .id("type-panel")
            .debug_selector(|| "type-panel".into())
            .role(Role::Group)
            .aria_label(lang.t(title))
            .w(px(PANEL - 8.0))
            .max_h(window.viewport_size().height - px(widgets::TOOLBAR + 24.0))
            .overflow_y_scroll()
            .px(px(INSET.0))
            .py(px(INSET.1))
            .flex()
            .flex_col()
            .gap_2()
            .child(small(c.muted).child(lang.t(title)))
            .child(fonts)
            .child(div().flex().flex_col().children(sliders).children(short).children(zoomed))
            .child(dropdown::rule(cx).mx_0())
            .child(ticks)
            .child(dropdown::rule(cx).mx_0())
            .child(
                div().flex().mx(px(-10.0)).child(
                    widgets::tool("type-settings")
                        .debug_selector(|| "type-settings".into())
                        .named(lang.t("type_menu.settings"))
                        .on_click(act(&self.pane, |_, _, cx| cx.emit(PaneEvent::OpenEditorSettings))),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressing_marks_only_always_changes_what_the_margin_shows() {
        for tight in [false, true] {
            for now in [None, Some(true), Some(false)] {
                let next = next_marks(now, tight);
                assert_ne!(now.unwrap_or(tight), next.unwrap_or(tight), "{now:?} {tight}");
            }
        }
        assert_eq!(next_marks(Some(true), false), None, "the page decides again");
        assert_eq!(next_marks(None, true), Some(false), "written out where there is hardly room");
    }

    #[test]
    fn a_slider_reads_and_sets_its_own_measure() {
        let mut a = ModeAppearance::default_for(WritingMode::Vertical);
        for measure in Measure::ALL {
            let (min, max, step) = measure.range();
            assert!((min..=max).contains(&measure.of(&a)), "{measure:?} starts in its range");
            measure.put(&mut a, max);
            assert_eq!(measure.of(&a), max);
            measure.put(&mut a, min + 3.0 * step);
            assert!((measure.of(&a) - (min + 3.0 * step)).abs() < 0.001, "{measure:?}");
        }
    }

    #[test]
    fn the_note_on_short_lines_shows_only_when_they_are_short() {
        let default = ModeAppearance::default_for(WritingMode::Vertical);
        let a = ModeAppearance { size: 20.0, letter_spacing: 0.0, line_length: 40, ..default };
        assert_eq!(cut_short(800.0, &a, 1.0), None, "all forty fit");
        assert_eq!(cut_short(600.0, &a, 1.0), Some(30));
        assert_eq!(cut_short(600.0, &a, 1.5), Some(20), "fewer when zoomed");
        assert_eq!(cut_short(0.0, &a, 1.0), None, "before the page is laid out");
    }
}
