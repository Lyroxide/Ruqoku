use std::f32::consts::{FRAC_PI_4, TAU};
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, Context, Entity, EventEmitter, FocusHandle, Hsla, InteractiveElement,
    IntoElement, ParentElement, PathBuilder, PathPromptOptions, Render, Role, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Transformation, Window, canvas, div, img, point, prelude::*, px, relative, size, svg,
};

use ruqoku_core::font::FamilyId;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{CreateError, DocumentTarget, Project, ProjectBlueprint, Template, WritingMode};
use ruqoku_core::recent::RecentList;
use ruqoku_core::settings::paths;
use ruqoku_core::timestamp::Timestamp;
use ruqoku_editor::Translate;

use crate::actions::{OpenSettings, UserGuide};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};
use crate::{app, fonts_ui, menus};

pub enum StartEvent {
    Created(PathBuf),
    Open(PathBuf),
    OpenDialog,
}

struct NewForm {
    library: Vec<ProjectBlueprint>,
    library_incomplete: bool,
    personal: Option<usize>,
    preset: usize,
    custom: Entity<InputState>,
    title: Entity<InputState>,
    parent: PathBuf,
    template: Template,
    mode: WritingMode,
    error: Option<(&'static str, String)>,
    _subs: Vec<Subscription>,
}

pub struct StartScreen {
    recent: RecentList,
    form: Option<NewForm>,
    focus: FocusHandle,
}

impl EventEmitter<StartEvent> for StartScreen {}

impl StartScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        StartScreen { recent: RecentList::load(), form: None, focus: cx.focus_handle() }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.recent = RecentList::load();
        cx.notify();
    }

    pub fn show_new_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_form(Template::WebNovel, window, cx);
    }

    pub fn restore_focus(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        if let Some(f) = &self.form {
            f.title.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
    }

    fn show_form(&mut self, template: Template, window: &mut Window, cx: &mut Context<Self>) {
        let initial = if template == Template::Sample { cx.t("sample.title") } else { String::new() };
        let title = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let subs = vec![
            widgets::placeholder(&title, "new.title_placeholder", window, cx),
            cx.subscribe_in(&title, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.create(window, cx);
                }
            }),
        ];
        title.update(cx, |s, cx| s.focus(window, cx));
        let library = ProjectBlueprint::list(&ProjectBlueprint::library());
        self.form = Some(NewForm {
            library: library.entries.into_iter().map(|(_, b)| b).collect(),
            library_incomplete: library.incomplete,
            personal: None,
            preset: 0,
            custom: cx.new(|cx| InputState::new(window, cx)),
            title,
            parent: paths::documents_dir(),
            template,
            mode: WritingMode::Vertical,
            error: None,
            _subs: subs,
        });
        cx.notify();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    fn language(&mut self, lang: Lang, window: &mut Window, cx: &mut Context<Self>) {
        if lang == cx.lang() {
            return;
        }
        // Only translate the supplied sample name, never a writer's draft.
        if let Some(f) = &self.form
            && f.template == Template::Sample
            && f.personal.is_none()
            && f.title.read(cx).value().as_ref() == cx.t("sample.title")
        {
            f.title.update(cx, |s, cx| s.set_value(lang.t("sample.title"), window, cx));
        }
        app::set_language(lang, cx);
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
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn create(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let Some(f) = &mut self.form else { return };
        let title = f.title.read(cx).value().trim().to_string();
        if title.is_empty() {
            f.error = Some(("new.error_title", String::new()));
            cx.notify();
            return;
        }
        let result = if let Some(i) = f.personal {
            f.library[i].create(&f.parent, &title, f.mode, lang)
        } else {
            let chars = if f.template != Template::WebNovel {
                0
            } else if f.preset == 1 {
                let Some(n) = widgets::parse_count(&f.custom.read(cx).value()).filter(|&n| n > 0) else {
                    f.error = Some(("sheet.episode_invalid", String::new()));
                    cx.notify();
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
                self.form = None;
                cx.emit(StartEvent::Created(path));
            }
            Err(CreateError::NotEmpty) => {
                f.error = Some(("new.error_exists", String::new()));
            }
            Err(CreateError::Io(e)) => {
                f.error = Some(("new.error_failed", e.to_string()));
            }
        }
        cx.notify();
    }

    fn render_form(&self, f: &NewForm, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let templates = [
            (Some(Template::WebNovel), lang.t("template.web_novel"), true),
            (Some(Template::Blank), lang.t("template.blank"), true),
            (Some(Template::Sample), lang.t("template.sample"), true),
        ];
        let modes = [
            (WritingMode::Vertical, lang.t("mode.vertical"), true),
            (WritingMode::Horizontal, lang.t("mode.horizontal"), true),
        ];
        let field = |label: String, body: AnyElement| {
            div().flex().flex_col().gap_1().child(div().ui_body().text_color(c.muted).child(label)).child(body)
        };
        let parent = f.parent.display().to_string();
        project_panel(&c)
            .id("new-project")
            .role(Role::Dialog)
            .aria_label(lang.t("start.new"))
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_5()
            .child(widgets::strong(div().ui_heading()).child(lang.t("start.new")))
            .child(field(
                lang.t("new.title"),
                Input::new(&f.title).small().aria_label(lang.t("new.title")).into_any_element(),
            ))
            .child(field(
                lang.t("new.parent"),
                div()
                    .id("new-parent")
                    .role(Role::Group)
                    .aria_label(lang.t("new.parent"))
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .id("new-parent-path")
                            .role(Role::Label)
                            .aria_value(parent.clone())
                            .flex_1()
                            .ui_body()
                            .truncate()
                            .child(parent),
                    )
                    .child(
                        widgets::button("new-choose")
                            .small()
                            .outline()
                            .label(lang.t("new.choose"))
                            .on_click(cx.listener(|s, _, window, cx| s.choose_parent(window, cx))),
                    )
                    .into_any_element(),
            ))
            .child(field(
                lang.t("new.template"),
                widgets::wide_choices(
                    "new-template",
                    templates,
                    f.personal.is_none().then_some(f.template),
                    cx,
                    |s, template, _, cx| {
                        if let Some(f) = &mut s.form {
                            f.template = template.unwrap_or(Template::Blank);
                            f.personal = None;
                            f.error = None;
                            cx.notify();
                        }
                    },
                )
                .aria_label(lang.t("new.template"))
                .into_any_element(),
            ))
            .when(f.library_incomplete, |d| {
                d.child(div().ui_small().text_color(c.danger).child(lang.t("sheet.unreadable")))
            })
            .when(!f.library.is_empty(), |d| {
                let mut options = vec![(None, lang.t("sheet.none"))];
                options.extend(f.library.iter().enumerate().map(|(i, b)| (Some(i), b.name.clone())));
                d.child(field(
                    lang.t("sheet.library"),
                    widgets::menu_choice("personal", options, f.personal, cx, |this, i, _, cx| {
                        if let Some(f) = &mut this.form {
                            f.personal = i;
                            f.error = None;
                            if let Some(mode) = i.and_then(|i| f.library[i].mode(cx.lang())) {
                                f.mode = mode;
                            }
                            cx.notify();
                        }
                    }),
                ))
                .when_some(f.personal, |d, i| d.child(div().ui_small().child(f.library[i].description.clone())))
            })
            .when(f.personal.is_none() && f.template == Template::WebNovel, |d| {
                let choices = [
                    (0, lang.t("sheet.none"), true),
                    (2500, "2,500".into(), true),
                    (3000, "3,000".into(), true),
                    (1, lang.t("sheet.custom"), true),
                ];
                d.child(field(
                    lang.t("sheet.episode"),
                    widgets::wide_choices("episode-target", choices, f.preset, cx, |this, v, w, cx| {
                        if let Some(f) = &mut this.form {
                            f.preset = v;
                            f.error = None;
                            if v == 1 {
                                f.custom.update(cx, |s, cx| s.focus(w, cx));
                            }
                            cx.notify();
                        }
                    })
                    .into_any_element(),
                ))
                .when(f.preset == 1, |d| d.child(Input::new(&f.custom).small().aria_label(lang.t("sheet.episode"))))
            })
            .child(field(
                lang.t("new.mode"),
                widgets::wide_choices("new-mode", modes, f.mode, cx, |s, mode, _, cx| {
                    if let Some(f) = &mut s.form {
                        f.mode = mode;
                        cx.notify();
                    }
                })
                .aria_label(lang.t("new.mode"))
                .into_any_element(),
            ))
            .child(div().ui_small().text_color(c.muted).child(lang.t("start.storage")))
            .when_some(f.error.as_ref(), |d, (key, error)| {
                let text = lang.t_args(key, &[("error", error)]);
                d.child(widgets::readout("new-error", text, true).ui_body().text_color(c.danger))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        widgets::button("new-cancel")
                            .ghost()
                            .label(lang.t("common.cancel"))
                            .on_click(cx.listener(|s, _, window, cx| s.cancel(window, cx))),
                    )
                    .child(
                        widgets::button("new-create")
                            .primary()
                            .label(lang.t("new.create"))
                            .on_click(cx.listener(|s, _, window, cx| s.create(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn recent_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let today = Timestamp::now().local_date();
        let mut list = div().id("recent").flex().flex_col().min_h_0().max_h(px(9. * 56.));
        for p in &self.recent.projects {
            let exists = RecentList::exists(p);
            let path = p.path.clone();
            let folder = match path.ancestors().nth(2) {
                Some(base) if base.parent().is_some() => PathBuf::from("…").join(path.strip_prefix(base).unwrap()),
                _ => path.clone(),
            };
            let day = p.last_opened.local_date();
            let opened = if !exists {
                lang.t("start.missing")
            } else if day == today {
                lang.t("date.today")
            } else if Some(day) == today.previous_day() {
                lang.t("start.yesterday")
            } else {
                lang.format_date(day.year(), day.month() as u8, day.day())
            };
            let tip = format!("{}\n{}", path.display(), lang.format_timestamp(p.last_opened));
            let row = div()
                .id(SharedString::from(format!("recent-{}", path.display())))
                .flex_1()
                .min_w_0()
                .px_2()
                .h(px(56.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap_3()
                .role(if exists { Role::Button } else { Role::Group })
                .aria_label(p.title.clone())
                .aria_description(if exists { tip.clone() } else { opened.clone() })
                .tooltip(move |w, cx| widgets::tooltip(tip.clone(), cx).build(w, cx))
                .when(exists, |d| {
                    d.tab_index(0)
                        .focus_visible(|s| s.bg(c.selected).border_color(c.accent))
                        .border_1()
                        .border_color(gpui_kit::transparent_black())
                        .cursor_pointer()
                        .hover(|d| d.bg(c.hover))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(StartEvent::Open(path.clone()))))
                })
                .child(Icon::from(IconName::BookOpen).text_color(if exists { c.accent_text } else { c.muted }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(widgets::strong(div().ui_body()).truncate().child(p.title.clone()))
                        .child(div().ui_small().text_color(c.muted).truncate().child(folder.display().to_string())),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .items_end()
                        .ui_small()
                        .text_color(c.muted)
                        .child(div().when(!exists, |d| d.text_color(c.danger)).child(opened))
                        .child(lang.format_chars(p.manuscript_chars)),
                );
            let path = p.path.clone();
            let weak = cx.entity().downgrade();
            let actions_tip = lang.t_args("start.actions", &[("title", &p.title)]);
            let menu_id = SharedString::from(format!("recent-menu-{}", path.display()));
            let options = widgets::tip(
                menu_id.clone(),
                widgets::bar_icon(menu_id)
                    .icon(IconName::Ellipsis)
                    .accessibility_label(actions_tip.clone())
                    .dropdown_menu(move |menu, _, _| {
                        let folder = path.clone();
                        let path = path.clone();
                        let weak = weak.clone();
                        menu.when(exists, |menu| {
                            menu.item(PopupMenuItem::new(lang.t("tree.reveal")).on_click(move |_, _, cx| {
                                cx.reveal_path(&folder);
                            }))
                        })
                        .item(PopupMenuItem::new(lang.t("start.remove")).on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                s.recent.remove(&path);
                                let _ = s.recent.save();
                                menus::set_recent(&s.recent, cx);
                                cx.notify();
                            });
                        }))
                    }),
                actions_tip,
            );
            list = list.child(div().flex_none().flex().items_center().gap_2().child(row).child(options));
        }
        // Keep the scrollbar outside the project menus' hit targets.
        list.mr(px(-12.)).pr_3().overflow_y_scrollbar()
    }

    fn menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let first = self.recent.projects.is_empty();
        let sample = widgets::button("start-sample")
            .outline()
            .small()
            .icon(IconName::FileText)
            .label(lang.t("start.sample"))
            .on_click(cx.listener(|s, _, window, cx| s.show_form(Template::Sample, window, cx)));
        let projects = if first {
            div()
                .flex()
                .items_center()
                .gap_5()
                .child(img(app::SHIOMACHI).flex_none().w(px(94.)).h(px(141.)).rounded(px(3.)).shadow_md())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(widgets::strong(div().ui_heading()).child(lang.t("sample.title")))
                        .child(
                            div()
                                .w_full()
                                .ui_title()
                                .line_height(relative(1.45))
                                .text_color(c.muted)
                                .child(lang.t("sample.ticket_synopsis")),
                        )
                        .child(div().flex().child(sample)),
                )
        } else {
            div()
                .flex()
                .min_h_0()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .h(scale::CONTROL)
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .child(widgets::strong(div().ui_heading()).child(lang.t("start.recent")))
                        .child(sample),
                )
                .child(self.recent_list(cx))
        };
        let mincho = fonts_ui::ensure_gpui_family(&FamilyId::default(), cx);
        project_panel(&c)
            .min_h_0()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(56.))
                            .line_height(relative(1.25))
                            .when_some(mincho, |d, face| d.font_family(face))
                            .child(lang.t("app.name_full")),
                    )
                    .child(div().ui_heading().text_color(c.muted).child(lang.t("app.tagline"))),
            )
            // Two equal columns: shared out by flex, the outlined button's
            // edge made it two pixels wider than the filled one.
            .child(
                div()
                    .flex_none()
                    .grid()
                    .grid_cols(2)
                    .gap_3()
                    .child(
                        widgets::button("start-new")
                            .primary()
                            .large()
                            .w_full()
                            .h(px(48.))
                            .accessibility_label(lang.t("start.new"))
                            .child(cta(gpui_kit::assets::IconName::FolderPlus.into(), lang.t("start.new")))
                            .on_click(cx.listener(|s, _, window, cx| s.show_new_form(window, cx))),
                    )
                    .child(
                        widgets::button("start-open")
                            .outline()
                            .large()
                            .w_full()
                            .h(px(48.))
                            .accessibility_label(lang.t("start.open"))
                            .child(cta(IconName::FolderOpen.into(), lang.t("start.open")))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(StartEvent::OpenDialog))),
                    ),
            )
            .child(projects.border_t_1().border_color(c.border).pt_6())
            .into_any_element()
    }
}

impl Render for StartScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let languages = Lang::ALL.map(|l| (l, l.native_name().to_string(), true));
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, ev: &gpui_kit::KeyDownEvent, window, cx| {
                if s.form.is_some() && ev.keystroke.key == "escape" {
                    s.cancel(window, cx);
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .py_6()
            .gap_5()
            .child(match &self.form {
                Some(form) => self.render_form(form, cx),
                None => self.menu(cx),
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(c.border)
                    .pt_5()
                    .child(
                        widgets::button("start-guide")
                            .ghost()
                            // The controls' height, as the language choice
                            // beside it, its inset drawn back so its icon
                            // starts on the column's edge.
                            .small()
                            .ml(px(-8.0))
                            .icon(IconName::BookOpen)
                            .label(lang.t("cmd.guide"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(UserGuide), cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::from(gpui_kit::assets::IconName::Globe).small().text_color(c.muted))
                            .child(
                                widgets::form_choices("start-language", languages, lang, cx, Self::language)
                                    .debug_selector(|| "start-language".into())
                                    .aria_label(lang.t("settings.language")),
                            ),
                    ),
            )
    }
}

fn paper_color(c: &Chrome) -> Hsla {
    if c.dark { gpui_kit::rgb(0x1d1d1e).into() } else { c.bg }
}

/// Fade the ruling back to paper wherever the form or recent projects reach.
fn project_panel(c: &Chrome) -> gpui_kit::Div {
    let paper = paper_color(c);
    let wash = gpui_kit::BoxShadow::new(px(0.), px(0.), paper).blur_radius(px(30.)).spread_radius(px(40.));
    div().bg(paper).shadow(vec![wash])
}

pub(crate) fn screen(start: &Entity<StartScreen>, window: &mut Window, cx: &mut gpui_kit::App) -> impl IntoElement {
    let c = chrome(cx);
    let view = window.viewport_size();
    let width = view.width.as_f32();
    let height = view.height.as_f32();
    let side = (width * 0.35).min(height * 0.60).min(840.).round();
    let gap = (width * 0.05).min(136.);
    let column = (width * 0.39).clamp(430., 640.);
    let cell = (width / 36.).min(height / 21.).clamp(18., 64.).floor();
    // The main window's, so the bar holds still as a project opens.
    let title_bar = widgets::title_bar_with(
        cx.t("app.name"),
        crate::widgets::bar_icon("start-settings")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx))
            .icon_key_tip(IconName::Settings, cx.t("settings.title"), "ruqoku::OpenSettings", cx),
        window,
        cx,
    );
    div().size_full().flex().flex_col().bg(paper_color(&c)).text_color(c.fg).child(title_bar).child(
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(gap))
            .px_6()
            .child(manuscript(cell, c.accent))
            .child(imprint(side, &c))
            // Don't recheck the recent projects on disk with every brush frame.
            .child(div().w(px(column)).h_full().min_w_0().child(widgets::panel(start, window))),
    )
}

fn manuscript(cell: f32, accent: Hsla) -> impl IntoElement {
    use gpui_kit::{Bounds, fill, linear_color_stop, linear_gradient};

    let inset = (cell * 0.5).round();
    let border = (cell * 0.16).round();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // Work inwards from each corner. The double border starts just outside cell zero.
            for (right, cols, rows, opacity) in [(true, 15, 12, 0.68), (false, 8, 6, 0.56)] {
                let x = if right { bounds.right() - px(inset) } else { bounds.left() + px(inset) };
                let y = if right { bounds.top() + px(inset) } else { bounds.bottom() - px(inset) };
                let mut line = |dx, dy, w, h, angle, fade: f32| {
                    let origin = if right { point(x - px(dx + w), y + px(dy)) } else { point(x + px(dx), y - px(dy + h)) };
                    // Hold full colour for the first fifth of the grid, not of each individual line.
                    let ramp = fade / 0.8;
                    let wash = linear_gradient(
                        if right { angle + 180. } else { angle },
                        linear_color_stop(accent.opacity(opacity * ramp.min(1.)), (1. - 1. / ramp).max(0.)),
                        linear_color_stop(accent.opacity(0.), 1.),
                    );
                    window.paint_quad(fill(Bounds::new(origin, size(px(w), px(h))), wash));
                };
                // End every line on the same diagonal, with matching opacity at crossings.
                for i in -1..cols.max(rows) {
                    let start = if i < 0 { -border } else { 0. };
                    let offset = start + cell * i.max(0) as f32;
                    if i < cols {
                        let fade = 1. - i.max(0) as f32 / cols as f32;
                        line(offset, start, 1., (cell * rows as f32 * fade).round() - start, 0., fade);
                    }
                    if i < rows {
                        let fade = 1. - i.max(0) as f32 / rows as f32;
                        line(start, offset, (cell * cols as f32 * fade).round() - start, 1., 90., fade);
                    }
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// A call to action's content: its icon, and its words in the titles' size.
fn cta(icon: Icon, label: String) -> gpui_kit::Div {
    div().flex().items_center().gap_1p5().child(icon.size(px(18.0))).child(div().ui_title().child(label))
}

fn imprint(side: f32, c: &Chrome) -> impl IntoElement {
    let paper = paper_color(c);
    let ink = c.fg;
    let dry = if c.dark { 0.52 } else { 0.88 };
    let animation = Animation::new(Duration::from_millis(1200)).with_max_fps(60.);
    div().size(px(side)).relative().flex_none().overflow_hidden().with_animation("ink", animation, move |d, t| {
        let stroke = (t / 0.75).min(1.);
        let press = ((t - 0.68) / 0.13).clamp(0., 1.).powi(2);
        let lift = 1. - ((1. - t) / 0.19).min(1.).powi(3);
        // Keep one fixed-size brush mask in the atlas, even through resizes.
        const MASK: f32 = 500.;
        let scale = side / MASK;
        let brush = svg()
            .path(app::ENSO)
            .absolute()
            .size(px(MASK))
            .left(px((side - MASK) / 2.))
            .top(px((side - MASK) / 2.))
            .with_transformation(Transformation::scale(size(scale, scale)))
            .text_color(ink.opacity(1. - (1. - dry) * t));
        // Decode the full-colour SVGs in the background while the brush moves.
        let stamp = |path, width: f32, aspect, opacity| {
            let w = width * side;
            let h = w * aspect;
            img(path)
                .absolute()
                .w(px(w))
                .h(px(h))
                .left(px(side * 0.52 - w / 2.))
                .top(px(side * 0.475 - h / 2.))
                .opacity(opacity)
        };
        d.child(brush)
            .when(stroke < 1., |d| d.child(unpainted(stroke, paper)))
            .child(stamp(app::SEAL_SPRAY, 0.22 + 0.1 * lift, 1.5, lift))
            .child(stamp(app::SEAL, 0.225 - 0.04 * press + 0.005 * lift, 2., press))
    })
}

/// Cover only the part of the brush circle the tip hasn't reached yet.
fn unpainted(stroke: f32, paper: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let centre = bounds.center();
            let side = bounds.size.width;
            let radius = side * 0.7;
            let sweep = (stroke * (0.6 + 0.4 * stroke)).max(0.001);
            let angle = -FRAC_PI_4 - TAU * sweep;
            let at = |r: f32, angle: f32| centre + point(side * (r * angle.cos()), side * (r * angle.sin()));
            let mut mask = PathBuilder::fill();
            mask.move_to(centre);
            // A rounded, split tip instead of a straight radial wipe.
            for i in 0..=96 {
                let u = i as f32 / 96.;
                let hair = (i * i % 97) as f32 / 97.;
                let reach = u * (1. - u) * (0.46 + 0.3 * hair.powi(5));
                mask.line_to(at(0.18 + 0.36 * u, angle - reach.min((1. - sweep) * TAU)));
            }
            mask.line_to(at(0.7, angle));
            mask.arc_to(point(radius, radius), px(0.), sweep < 0.5, false, at(0.7, -FRAC_PI_4));
            mask.close();
            if let Ok(path) = mask.build() {
                window.paint_path(path, paper);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[cfg(test)]
#[gpui_kit::test]
fn language_on_the_start_screen_and_during_creation(cx: &mut gpui_kit::TestAppContext) {
    use crate::settings_page::AppFiles;
    use ruqoku_core::settings::AppSettings;
    use ruqoku_editor::{EditorConfig, keymap};
    use ruqoku_text::FontRegistry;

    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("settings.toml");
    let (files, _) = AppFiles::load(path.clone(), dir.path().join("keymap.toml"));
    let queue = files.queue.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
        cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
        cx.set_global(files);
        keymap::install_defaults(cx);
    });
    // Space left for the menu at the minimum window size.
    let window = cx.open_window(size(px(398.), px(565.)), |_, cx| StartScreen {
        recent: RecentList::default(),
        form: None,
        focus: cx.focus_handle(),
    });
    let choose = |cx: &mut gpui_kit::TestAppContext, lang: Lang| {
        cx.update_window(window.into(), |_, w, cx| {
            w.activate_window();
            w.refresh();
            w.draw(cx).clear(cx);
        })
        .unwrap();
        let mut view = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let bounds = view.debug_bounds("start-language").unwrap();
        assert!(bounds.bottom() <= px(565.));
        let x = if lang == Lang::Ja { bounds.right() - px(20.) } else { bounds.left() + px(20.) };
        view.simulate_click(point(x, bounds.center().y), Default::default());
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.lang()), lang);
    };
    choose(cx, Lang::Ja);
    let title = window
        .update(cx, |s, w, cx| {
            s.show_form(Template::Sample, w, cx);
            s.form.as_ref().unwrap().title.clone()
        })
        .unwrap();
    assert_eq!(title.read_with(cx, |s, _| s.value().to_string()), Lang::Ja.t("sample.title"));
    choose(cx, Lang::En);
    assert_eq!(title.read_with(cx, |s, _| s.value().to_string()), Lang::En.t("sample.title"));
    window.update(cx, |_, w, cx| title.update(cx, |s, cx| s.set_value("Draft", w, cx))).unwrap();
    choose(cx, Lang::Ja);
    assert_eq!(title.read_with(cx, |s, _| s.value().to_string()), "Draft");
    // The language switch must remain reachable with a scrolling list, too.
    window
        .update(cx, |s, w, cx| {
            s.cancel(w, cx);
            for i in 0..ruqoku_core::recent::MAX_RECENT {
                s.recent.touch(&dir.path().join(i.to_string()), "Draft", Some(i));
            }
        })
        .unwrap();
    choose(cx, Lang::En);
    choose(cx, Lang::Ja);
    queue.flush(Duration::from_secs(5)).unwrap();
    assert_eq!(AppSettings::load_from(&path).0.language, Some(Lang::Ja));
}

#[cfg(test)]
#[gpui_kit::test]
fn template_start_form_creates_episodes_and_independent_personal_projects(cx: &mut gpui_kit::TestAppContext) {
    use ruqoku_core::project::{CaptureOptions, ItemKind, Place};
    use ruqoku_core::settings::AppSettings;
    use ruqoku_editor::{EditorConfig, keymap};
    use ruqoku_text::FontRegistry;

    cx.update(|cx| {
        gpui_kit::init(cx);
        let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
        cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
        keymap::install_defaults(cx);
    });
    let dir = tempfile::TempDir::new().unwrap();
    let window = cx.open_window(size(px(900.), px(800.)), |_, cx| StartScreen {
        recent: RecentList::default(),
        form: None,
        focus: cx.focus_handle(),
    });
    window
        .update(cx, |s, w, cx| {
            s.show_new_form(w, cx);
            let f = s.form.as_mut().unwrap();
            f.parent = dir.path().into();
            f.title.update(cx, |i, cx| i.set_value("First", w, cx));
            f.preset = 1;
            s.create(w, cx);
            let f = s.form.as_mut().unwrap();
            assert_eq!(f.error.as_ref().unwrap().0, "sheet.episode_invalid");
            f.custom.update(cx, |i, cx| i.set_value("２５００", w, cx));
            s.create(w, cx);
            assert!(s.form.is_none());
        })
        .unwrap();
    let first = Project::open_unlocked(&dir.path().join("First"), Lang::En).unwrap();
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

#[cfg(test)]
#[gpui_kit::test]
fn start_screen_title_is_centred_at_every_resolution(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::size;
    use ruqoku_core::settings::AppSettings;
    use ruqoku_editor::{EditorConfig, keymap};
    use ruqoku_text::fonts::FontRegistry;

    struct Host(Entity<StartScreen>);
    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            screen(&self.0, window, cx)
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        let settings = AppSettings { language: Some(Lang::Ja), ..AppSettings::default() };
        cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
        keymap::install_defaults(cx);
    });
    for &width in &[1920.0_f32, 1280.0, 960.0] {
        let win = cx.open_window(size(px(width), px(720.0)), |_, cx| {
            let start = cx.new(|cx| StartScreen {
                recent: RecentList::default(),
                form: None,
                focus: cx.focus_handle(),
            });
            Host(start)
        });
        cx.update_window(win.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })
        .unwrap();
        let mut view = gpui_kit::VisualTestContext::from_window(win.into(), cx);
        let title = view.debug_bounds("title-bar-title").expect("start screen title drawn");
        let mid = title.center().x.as_f32();
        assert!(
            (mid - width / 2.0).abs() <= 1.0,
            "start screen title centred at {width}px: centre={mid}, expected={}",
            width / 2.0
        );
        let left_edge = view
            .debug_bounds("menu-bar-compact")
            .or_else(|| view.debug_bounds("menu-bar-name-6"))
            .expect("menu bar drawn")
            .right();
        assert!(
            left_edge <= title.left(),
            "start screen title clears menus at {width}px: left_edge={left_edge:?}, title.left={:?}",
            title.left()
        );
        cx.update_window(win.into(), |_, w, _| w.remove_window()).unwrap();
    }
}
