//! A new project is named on the cover itself: the form is on the obi, and its
//! title is set on the label and the spine as it is typed.

use std::path::PathBuf;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, Context, Div, Entity, IntoElement, ParentElement, PathPromptOptions, Role, SharedString,
    Stateful, Styled, Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{CreateError, DocumentTarget, Project, ProjectBlueprint, Template, WritingMode, sample};
use ruqoku_core::rqbn;
use ruqoku_core::settings::paths;
use ruqoku_core::timestamp::Timestamp;
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::cover::{self, Rank, tool};
use super::room::Room;
use super::{StartEvent, StartScreen};
use crate::theme::{self, Chrome, Jacket, chrome};
use crate::widgets;

/// The episode target that is typed in rather than chosen.
const CUSTOM: usize = 1;

/// How wide the names of the rows are, in each language.
const NAMES: (f32, f32) = (92.0, 104.0);
/// The width at which the template and the writing mode share a row.
const TOGETHER: (f32, f32) = (570.0, 700.0);
const ROW: f32 = 36.0;
/// How far the ring round the field reaches past it.
const RING: f32 = 4.0;

pub(super) struct NewForm {
    library: Vec<ProjectBlueprint>,
    library_incomplete: bool,
    personal: Option<usize>,
    preset: usize,
    custom: Entity<InputState>,
    pub(super) title: Entity<InputState>,
    parent: PathBuf,
    template: Template,
    pub(super) mode: WritingMode,
    error: Option<(&'static str, String)>,
    /// The number on the label is this moment's, and the project gets it.
    pub(super) begun: Timestamp,
    _subs: Vec<Subscription>,
}

impl StartScreen {
    pub fn show_new_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() {
            return self.restore_focus(window, cx);
        }
        self.show_form(Template::WebNovel, window, cx);
    }

    /// Starts a project with the sample in it, or puts the sample in the one
    /// being named.
    pub(super) fn show_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.form else { return self.show_form(Template::Sample, window, cx) };
        f.template = Template::Sample;
        f.personal = None;
        f.error = None;
        if f.title.read(cx).value().trim().is_empty() {
            f.title.update(cx, |s, cx| s.set_value(sample::title(), window, cx));
        }
        self.restore_focus(window, cx);
        cx.notify();
    }

    fn show_form(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
        let initial = if template == Template::Sample { sample::title() } else { "" };
        let title = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let custom = cx.new(|cx| InputState::new(window, cx));
        let mut subs = vec![widgets::placeholder(&title, "new.title_placeholder", window, cx)];
        subs.extend([&title, &custom].map(|field| {
            cx.subscribe_in(field, window, |s: &mut Self, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => s.create(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            })
        }));
        title.update(cx, |s, cx| s.focus(window, cx));
        let library = ProjectBlueprint::list(&ProjectBlueprint::library());
        self.form = Some(NewForm {
            library: library.entries.into_iter().map(|(_, b)| b).collect(),
            library_incomplete: library.incomplete,
            personal: None,
            preset: 0,
            custom,
            title,
            parent: paths::documents_dir(),
            template,
            mode: WritingMode::Vertical,
            error: None,
            begun: Timestamp::here(),
            _subs: subs,
        });
        cx.notify();
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    fn choose_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("new.choose").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut v))) = rx.await
                && let Some(p) = v.pop()
            {
                let _ = this.update(cx, |s: &mut StartScreen, cx| {
                    if let Some(f) = &mut s.form {
                        f.parent = p;
                        f.error = None;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The project is there already while the jacket folds away.
        if self.leaving.is_some() {
            return;
        }
        let lang = cx.lang();
        let Some(f) = &mut self.form else { return };
        cx.notify();
        let title = f.title.read(cx).value().trim().to_string();
        if title.is_empty() {
            f.error = Some(("new.error_title", String::new()));
            return;
        }
        let result = if let Some(i) = f.personal {
            f.library[i].create(&f.parent, &title, f.mode, lang)
        } else {
            let chars = if f.template != Template::WebNovel {
                0
            } else if f.preset == CUSTOM {
                let Some(n) = widgets::parse_count(&f.custom.read(cx).value()).filter(|&n| n > 0) else {
                    f.error = Some(("sheet.episode_invalid", String::new()));
                    return;
                };
                n
            } else {
                f.preset
            };
            Project::create_with_target(&f.parent, &title, f.template, f.mode, lang, DocumentTarget::new(chars, None))
        };
        match result {
            Ok(path) => {
                f.error = None;
                if let Err(error) = rqbn::begin(&path, f.begun, lang) {
                    tracing::warn!(%error, "the new project keeps the time it was made at");
                }
                self.leave(StartEvent::Created(path), window, cx);
            }
            Err(CreateError::NotEmpty) => f.error = Some(("new.error_exists", String::new())),
            Err(CreateError::Io(e)) => f.error = Some(("new.error_failed", e.to_string())),
        }
    }
}

pub(super) fn form(f: &NewForm, room: &Room, j: &Jacket, cx: &mut Context<StartScreen>) -> AnyElement {
    let c = chrome(cx);
    let lang = cx.lang();
    let of = |(ja, en): (f32, f32)| if lang == Lang::Ja { ja } else { en };
    let (names, together) = (Some(of(NAMES)), of(TOGETHER));
    let half = if room.form_across() { room.w } else { room.half() };
    let title = f.title.read(cx).value().trim().to_owned();
    let blank = title.is_empty();

    let mut rows = vec![name_row(f, names, room, &c, cx), place_row(f, &title, names, room, j, cx)];
    let templates = [
        (Template::WebNovel, lang.t("template.web_novel")),
        (Template::Blank, lang.t("template.blank")),
        (Template::Sample, lang.t("template.sample")),
    ];
    let chosen = f.personal.is_none().then_some(f.template);
    let templates = segments("new-template", lang.t("new.template"), templates, chosen, room, &c, cx, |f, v, _, _| {
        f.template = v;
        f.personal = None;
    });
    let modes =
        [(WritingMode::Vertical, lang.t("mode.vertical")), (WritingMode::Horizontal, lang.t("mode.horizontal"))];
    let modes = segments("new-mode", lang.t("new.mode"), modes, Some(f.mode), room, &c, cx, |f, v, _, _| f.mode = v);
    let template = row(lang.t("new.template"), names, room).child(templates);
    if half - 2.0 * room.margin() >= together {
        let mode = row(lang.t("new.mode"), None, room).child(modes);
        rows.push(div().flex_none().flex().items_center().gap(room.px(26.0)).child(template).child(mode));
    } else {
        rows.extend([template, row(lang.t("new.mode"), names, room).child(modes)]);
    }
    if !f.library.is_empty() {
        rows.push(library_row(f, names, room, cx));
    }
    let warning = || div().flex_none().text_size(room.em(14.0)).line_height(room.px(21.0)).text_color(c.obi_warning);
    if f.library_incomplete {
        rows.push(warning().child(lang.t("sheet.unreadable")));
    }

    let episodes = f.personal.is_none() && f.template == Template::WebNovel;
    let target = episodes.then(|| target_row(f, names, room, &c, cx));
    let cancel = lang.t("common.cancel");
    let cancel = tool("new-cancel", Rank::Other, room, j, cx)
        .debug_selector(|| "new-cancel".into())
        .accessibility_label(cancel.clone())
        .child(cover::word(cancel, 16.0, room))
        .on_click(cx.listener(|s, _, window, cx| {
            if s.leaving.is_none() {
                s.cancel(window, cx);
            }
        }));
    let create = lang.t("new.create");
    let create = tool("new-create", Rank::Main, room, j, cx)
        .debug_selector(|| "new-create".into())
        .accessibility_label(create.clone())
        .child(cover::word(create, 16.0, room))
        .disabled(blank)
        .when(blank, |b| b.opacity(0.5))
        .on_click(cx.listener(|s, _, window, cx| s.create(window, cx)));
    let last = div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(room.px(26.0))
        .gap_y(room.px(8.0))
        .children(target)
        .child(div().flex_none().ml_auto().flex().gap(room.px(12.0)).child(cancel).child(create));
    // Once a title is typed, the book doesn't lack one any more.
    let error = f.error.as_ref().filter(|(key, _)| blank || *key != "new.error_title").map(|(key, error)| {
        let text = lang.t_args(key, &[("error", error)]);
        warning().mb(room.px(4.0)).child(widgets::readout("new-error", text, true))
    });
    div()
        .id("new-project")
        .debug_selector(|| "new-project".into())
        .role(Role::Dialog)
        .aria_label(lang.t("start.new"))
        .size_full()
        .px(room.px(room.margin()))
        .pt(room.px(room.obi_top()))
        .pb(room.px(room.obi_foot()))
        .flex()
        .flex_col()
        .child(
            // Only what doesn't fit scrolls: the buttons stay where they are.
            div()
                .id("new-project-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .m(room.px(-RING))
                .mb_0()
                .p(room.px(RING))
                .pb_0()
                .flex()
                .flex_col()
                .justify_between()
                .gap(room.px(8.0))
                .children(rows)
                // The last row is as far from these as they are from each
                // other.
                .child(div().flex_none()),
        )
        .children(error)
        .child(last)
        .into_any_element()
}

/// A row of the form: what is asked, and beside it the answer.
fn row(name: String, wide: Option<f32>, room: &Room) -> Div {
    let name = div().flex_none().text_size(room.em(15.0)).line_height(room.px(24.0)).whitespace_nowrap().child(name);
    let name = match wide {
        Some(wide) => name.min_w(room.px(wide)),
        None => name,
    };
    div().flex_none().min_h(room.px(ROW)).flex().items_center().gap(room.px(12.0)).child(name)
}

/// A field on the obi. A line of its own takes Enter, which would be typed
/// over what is selected if nothing above the field took it.
fn field(input: Input, high: f32, room: &Room, c: &Chrome) -> Div {
    let input = input.bg(c.raised).text_color(c.fg);
    div().on_action(|_: &Enter, _, _| {}).child(Styled::h(input, room.px(high)))
}

fn name_row(f: &NewForm, names: Option<f32>, room: &Room, c: &Chrome, cx: &mut Context<StartScreen>) -> Div {
    let name = cx.t("new.title");
    let input = widgets::input(&f.title)
        .aria_label(name.clone())
        .px(room.px(14.0))
        .text_size(room.em(22.0))
        .line_height(room.px(30.0))
        .face(Typeface::Serif, cx);
    let input = field(input, 46.0, room, c).debug_selector(|| "new-title".into()).flex_1().min_w_0();
    row(name, names, room).child(input)
}

/// The folder the project will be in, by the name it will have.
fn place_row(
    f: &NewForm,
    title: &str,
    names: Option<f32>,
    room: &Room,
    j: &Jacket,
    cx: &mut Context<StartScreen>,
) -> Div {
    let folder = if title.is_empty() { f.parent.join("…") } else { Project::folder_in(&f.parent, title) };
    let folder = paths::shown(&folder);
    let (name, choose) = (cx.t("new.parent"), cx.t("new.choose"));
    let choose = tool("new-choose", Rank::Other, room, j, cx)
        .debug_selector(|| "new-choose".into())
        .h(room.px(34.0))
        .accessibility_label(choose.clone())
        .child(cover::word(choose, 15.0, room))
        .on_click(cx.listener(|s, _, window, cx| s.choose_parent(window, cx)));
    let answer = div()
        .id("new-parent")
        .role(Role::Group)
        .aria_label(name.clone())
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(room.px(12.0))
        .child(
            div()
                .id("new-parent-path")
                .role(Role::Label)
                .aria_value(folder.clone())
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                // The end is the part being named.
                .text_ellipsis_start()
                .text_size(room.em(16.0))
                .line_height(room.px(24.0))
                .child(folder),
        )
        .child(choose);
    row(name, names, room).child(answer)
}

/// The writer's own templates, and what the chosen one says of itself.
fn library_row(f: &NewForm, names: Option<f32>, room: &Room, cx: &mut Context<StartScreen>) -> Div {
    let lang = cx.lang();
    let mut options = vec![(None, lang.t("sheet.none"))];
    options.extend(f.library.iter().enumerate().map(|(i, b)| (Some(i), b.name.clone())));
    let choice = widgets::menu_choice("personal", options, f.personal, cx, |s: &mut StartScreen, i, _, cx| {
        if let Some(f) = &mut s.form {
            f.personal = i;
            f.error = None;
            if let Some(mode) = i.and_then(|i| f.library[i].mode(cx.lang())) {
                f.mode = mode;
            }
            cx.notify();
        }
    });
    let about = f.personal.map(|i| {
        let about = div().flex_1().min_w_0().truncate().text_size(room.em(14.0)).line_height(room.px(21.0));
        about.child(f.library[i].description.clone())
    });
    row(lang.t("sheet.library"), names, room)
        .child(div().flex_none().w(room.px(220.0)).child(choice))
        .children(about)
}

fn target_row(f: &NewForm, names: Option<f32>, room: &Room, c: &Chrome, cx: &mut Context<StartScreen>) -> Div {
    let lang = cx.lang();
    let name = lang.t("sheet.episode");
    let targets = [
        (0, lang.t("sheet.none")),
        (2500, "2,500".to_owned()),
        (3000, "3,000".to_owned()),
        (CUSTOM, lang.t("sheet.custom")),
    ];
    let choice =
        segments("episode-target", name.clone(), targets, Some(f.preset), room, c, cx, |f, v, window, cx| {
            f.preset = v;
            if v == CUSTOM {
                f.custom.update(cx, |s, cx| s.focus(window, cx));
            }
        });
    row(lang.t("cover.episode"), names, room).min_w_0().flex_shrink_1().flex_wrap().child(choice).when(
        f.preset == CUSTOM,
        |d| {
            let input = widgets::input(&f.custom).aria_label(name).text_size(room.em(15.0));
            let input = field(input.line_height(room.px(20.0)), 32.0, room, c);
            d.child(input.debug_selector(|| "episode-custom".into()).flex_none().w(room.px(76.0)))
        },
    )
}

/// Choices side by side on the obi, whose own ink the others take.
#[allow(clippy::too_many_arguments)]
fn segments<T: Copy + PartialEq + 'static>(
    id: &'static str,
    name: String,
    options: impl IntoIterator<Item = (T, String)>,
    current: Option<T>,
    room: &Room,
    c: &Chrome,
    cx: &mut Context<StartScreen>,
    choose: fn(&mut NewForm, T, &mut Window, &mut Context<StartScreen>),
) -> Stateful<Div> {
    let (thumb, chosen_ink) = if c.eink { (c.selected, c.selected_ink) } else { (c.thumb, c.fg) };
    let hover = theme::over(c.obi.opacity(0.55), c.obi_open);
    let options = options.into_iter().enumerate().map(|(i, (v, label))| {
        let chosen = current == Some(v);
        let ink = if chosen { chosen_ink } else { c.obi_ink };
        let style = ButtonCustomVariant::new(cx)
            .color(if chosen { thumb } else { c.obi_open.opacity(0.0) })
            .foreground(ink)
            .hover_foreground(ink)
            .hover(if chosen { thumb } else { hover })
            .active(if chosen { thumb } else { hover });
        let id = SharedString::from(format!("{id}-{i}"));
        let selector = id.to_string();
        widgets::button(id)
            .custom(style)
            .debug_selector(move || selector)
            .role(Role::RadioButton)
            .toggled(chosen)
            .accessibility_label(label.clone())
            .when(chosen, |b| b.bg(thumb))
            .rounded(room.px(widgets::CONTROL_RADIUS - 1.0))
            .h(room.px(28.0))
            .px(room.px(11.0))
            .child(cover::word(label, 15.0, room))
            .on_click(cx.listener(move |s: &mut StartScreen, _, window, cx| {
                if let Some(f) = &mut s.form {
                    f.error = None;
                    choose(f, v, window, cx);
                    cx.notify();
                }
            }))
    });
    let options: Vec<_> = options.collect();
    div()
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(name)
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(1.0))
        .p(room.px(2.0))
        .rounded(room.px(widgets::CONTROL_RADIUS))
        .bg(c.obi_open)
        .when(c.eink, |d| d.border_1().border_color(c.obi_ink))
        .children(options)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::{TestAppContext, VisualTestContext, WindowHandle, point, size};
    use ruqoku_core::project::{CaptureOptions, ItemKind, Place};
    use ruqoku_core::recent::{MAX_RECENT, RecentList};
    use ruqoku_core::settings::AppSettings;
    use ruqoku_editor::{EditorConfig, keymap};
    use ruqoku_text::FontRegistry;

    use super::*;
    use crate::menus;
    use crate::settings_page::AppFiles;

    fn install(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            keymap::install_defaults(cx);
            cx.set_reduce_motion(true);
        });
    }

    fn start(width: f32, height: f32, cx: &mut TestAppContext) -> WindowHandle<StartScreen> {
        cx.open_window(size(px(width), px(height)), StartScreen::new)
    }

    #[gpui_kit::test]
    fn language_on_the_start_screen_and_during_creation(cx: &mut TestAppContext) {
        install(cx);
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("settings.toml");
        let (files, _) = AppFiles::load(path.clone(), dir.path().join("keymap.toml"));
        let queue = files.queue.clone();
        cx.update(|cx| cx.set_global(files));
        let window = start(398., 565., cx);
        let choose = |cx: &mut TestAppContext, lang: Lang| {
            cx.update_window(window.into(), |_, w, cx| {
                w.activate_window();
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
            let mut view = VisualTestContext::from_window(window.into(), cx);
            let bounds = view.debug_bounds("start-language").unwrap();
            assert!(bounds.right() <= px(398.) && bounds.bottom() <= px(565.));
            let x = if lang == Lang::Ja { bounds.right() - px(20.) } else { bounds.left() + px(20.) };
            view.simulate_click(point(x, bounds.center().y), Default::default());
            cx.run_until_parked();
            assert_eq!(cx.update(|cx| cx.lang()), lang);
        };
        choose(cx, Lang::Ja);
        let title = window
            .update(cx, |s, w, cx| {
                s.show_sample(w, cx);
                s.form.as_ref().unwrap().title.clone()
            })
            .unwrap();
        assert_eq!(title.read_with(cx, |s, _| s.value().to_string()), sample::title());
        choose(cx, Lang::En);
        assert_eq!(title.read_with(cx, |s, _| s.value().to_string()), sample::title());
        window.update(cx, |_, w, cx| title.update(cx, |s, cx| s.set_value("Draft", w, cx))).unwrap();
        choose(cx, Lang::Ja);
        assert_eq!(title.read_with(cx, |s, _| s.value().to_string()), "Draft");
        // The languages must remain within reach of a writer of many books.
        window.update(cx, |s, w, cx| s.cancel(w, cx)).unwrap();
        cx.update(|cx| {
            let mut recent = RecentList::default();
            for i in 0..MAX_RECENT {
                recent.touch(&dir.path().join(i.to_string()), "Draft", Some(i));
            }
            menus::set_recent(&recent, cx);
        });
        assert_eq!(window.read_with(cx, |s, _| s.others().len()).unwrap(), MAX_RECENT);
        choose(cx, Lang::En);
        choose(cx, Lang::Ja);
        queue.flush(Duration::from_secs(5)).unwrap();
        assert_eq!(AppSettings::load_from(&path).0.language, Some(Lang::Ja));
    }

    #[gpui_kit::test]
    fn the_form_creates_episodes_and_independent_personal_projects(cx: &mut TestAppContext) {
        install(cx);
        let dir = tempfile::TempDir::new().unwrap();
        let window = start(900., 800., cx);
        let begun = Timestamp::parse("2026-12-20T21:21:08+09:00").unwrap();
        window
            .update(cx, |s, w, cx| {
                s.show_new_form(w, cx);
                let f = s.form.as_mut().unwrap();
                f.parent = dir.path().into();
                f.begun = begun;
                f.title.update(cx, |i, cx| i.set_value("First", w, cx));
                f.preset = CUSTOM;
                s.create(w, cx);
                let f = s.form.as_mut().unwrap();
                assert_eq!(f.error.as_ref().unwrap().0, "sheet.episode_invalid");
                f.custom.update(cx, |i, cx| i.set_value("２５００", w, cx));
                s.create(w, cx);
                assert!(s.form.is_none());
            })
            .unwrap();
        let first = Project::open_unlocked(&dir.path().join("First"), Lang::En).unwrap();
        let created = first.manifest().created.map(Timestamp::with_offset);
        assert_eq!(created, Some(begun.with_offset()), "it has the number its label showed");
        let chapter = &first.children(&first.manifest().manuscript)[0];
        let episode = &first.children(chapter)[0];
        let target = DocumentTarget::new(2500, None);
        assert_eq!(first.item(episode).unwrap().target, target);
        let blueprint = first.capture_project("Personal", "", &CaptureOptions::default(), &Default::default()).unwrap();
        window
            .update(cx, |s, w, cx| {
                s.show_new_form(w, cx);
                let f = s.form.as_mut().unwrap();
                f.parent = dir.path().into();
                f.title.update(cx, |i, cx| i.set_value("Next", w, cx));
                f.library = vec![blueprint];
                f.personal = Some(0);
                s.create(w, cx);
                assert!(s.form.is_none());
            })
            .unwrap();
        let mut next = Project::open_unlocked(&dir.path().join("Next"), Lang::En).unwrap();
        let ch = next.children(&next.manifest().manuscript)[0].clone();
        assert_ne!(&ch, chapter);
        assert!(next.children(&ch).is_empty());
        let id = next.create_item(ItemKind::Text, "Episode", Place::LastIn(ch)).unwrap();
        assert_eq!(next.item(&id).unwrap().target, target);
    }
}
