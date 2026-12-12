use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::*, px,
};

use ruqoku_core::project::{CreateError, Project, Template, WritingMode};
use ruqoku_core::recent::RecentList;
use ruqoku_core::settings::paths;
use ruqoku_editor::Translate;

use crate::actions::{OpenSettings, UserGuide};
use crate::menus;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

pub enum StartEvent {
    Created(PathBuf),
    Open(PathBuf),
    OpenDialog,
}

struct NewForm {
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
        self.form = Some(NewForm {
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
        match Project::create(&f.parent, &title, f.template, f.mode, lang) {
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

    fn render_form(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let f = self.form.as_ref().unwrap();
        let seg = |id: &'static str, label: String, on: bool, set: fn(&mut NewForm)| {
            Button::new(id)
                .small()
                .label(label)
                .role(Role::RadioButton)
                .selected(on)
                .toggled(on)
                .when(!on, |b| b.ghost())
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(f) = &mut s.form {
                        set(f);
                    }
                    cx.notify();
                }))
        };
        let field = |label: String, body: AnyElement| {
            div().flex().flex_col().gap_1().child(div().text_xs().text_color(c.muted).child(label)).child(body)
        };
        let parent = f.parent.display().to_string();
        div()
            .id("new-project")
            .role(Role::Dialog)
            .aria_label(lang.t("start.new"))
            .on_key_down(cx.listener(|s, ev: &gpui_kit::KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    s.cancel(window, cx);
                    cx.stop_propagation();
                }
            }))
            .w(px(460.0))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .child(div().text_lg().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(lang.t("start.new")))
            .child(field(lang.t("new.title"), Input::new(&f.title).aria_label(lang.t("new.title")).into_any_element()))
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
                            .text_sm()
                            .truncate()
                            .child(parent),
                    )
                    .child(
                        Button::new("new-choose")
                            .small()
                            .outline()
                            .label(lang.t("new.choose"))
                            .on_click(cx.listener(|s, _, window, cx| s.choose_parent(window, cx))),
                    )
                    .into_any_element(),
            ))
            .child(field(
                lang.t("new.template"),
                div()
                    .id("new-template")
                    .role(Role::RadioGroup)
                    .aria_label(lang.t("new.template"))
                    .flex()
                    .gap_1()
                    .child(seg("tpl-web", lang.t("template.web_novel"), f.template == Template::WebNovel, |f| {
                        f.template = Template::WebNovel
                    }))
                    .child(seg("tpl-blank", lang.t("template.blank"), f.template == Template::Blank, |f| {
                        f.template = Template::Blank
                    }))
                    .child(seg("tpl-sample", lang.t("template.sample"), f.template == Template::Sample, |f| {
                        f.template = Template::Sample
                    }))
                    .into_any_element(),
            ))
            .child(field(
                lang.t("new.mode"),
                div()
                    .id("new-mode")
                    .role(Role::RadioGroup)
                    .aria_label(lang.t("new.mode"))
                    .flex()
                    .gap_1()
                    .child(seg("mode-v", lang.t("mode.vertical"), f.mode == WritingMode::Vertical, |f| {
                        f.mode = WritingMode::Vertical
                    }))
                    .child(seg("mode-h", lang.t("mode.horizontal"), f.mode == WritingMode::Horizontal, |f| {
                        f.mode = WritingMode::Horizontal
                    }))
                    .into_any_element(),
            ))
            .when_some(f.error.as_ref(), |d, (key, error)| {
                let text = lang.t_args(key, &[("error", error)]);
                d.child(widgets::readout("new-error", text, true).text_sm().text_color(c.danger))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("new-cancel").ghost().label(lang.t("common.cancel")).on_click(cx.listener(
                        |s, _, window, cx| s.cancel(window, cx),
                    )))
                    .child(
                        Button::new("new-create")
                            .primary()
                            .label(lang.t("new.create"))
                            .on_click(cx.listener(|s, _, window, cx| s.create(window, cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Render for StartScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let first = self.recent.projects.is_empty();
        let mut list = div().id("recent").flex().flex_col().gap_1().min_h_0().max_h(px(360.0)).overflow_y_scroll();
        for p in self.recent.projects.clone() {
            let exists = RecentList::exists(&p);
            let path = p.path.clone();
            let path2 = p.path.clone();
            let opened = lang.format_timestamp(p.last_opened);
            let mut row = div()
                .id(SharedString::from(format!("recent-{}", p.path.display())))
                .px_3()
                .py_2()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap_3()
                .role(if exists { Role::Button } else { Role::Group })
                .aria_label(p.title.clone())
                .aria_description(if exists { p.path.display().to_string() } else { lang.t("start.missing") })
                .flex_none()
                .when(exists, |d| d.tab_index(0).focus_visible(|s| s.bg(c.selected).border_color(c.accent))
                    .border_1().border_color(gpui_kit::transparent_black()).cursor_pointer().hover(|d| d.bg(c.hover)))
                .when(!exists, |d| d.opacity(0.5))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div().text_sm().font_weight(gpui_kit::FontWeight::MEDIUM).truncate().child(p.title.clone()),
                        )
                        .child(div().text_xs().text_color(c.muted).truncate().child(p.path.display().to_string())),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .text_xs()
                        .text_color(c.muted)
                        .child(lang.format_chars(p.manuscript_chars))
                        .child(if exists { opened } else { lang.t("start.missing") }),
                );
            if exists {
                row = row.on_click(cx.listener(move |_, _, _, cx| cx.emit(StartEvent::Open(path.clone()))));
            } else {
                row = row.child(
                    Button::new(SharedString::from(format!("recent-rm-{}", p.path.display())))
                        .xsmall()
                        .ghost()
                        .label(lang.t("start.remove"))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.recent.remove(&path2);
                            let _ = s.recent.save();
                            menus::set_recent(&s.recent, cx);
                            cx.notify();
                        })),
                );
            }
            list = list.child(row);
        }
        let main = div()
            .w(px(560.0))
            .max_h_full()
            .py_6()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(widgets::seal(52.0))
                    .child(div().flex().flex_col().gap_1()
                        .child(div().text_2xl().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(lang.t("app.name_full")))
                        .child(div().text_sm().text_color(c.muted).child(lang.t("app.tagline")))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("start-new")
                            .primary()
                            .icon(IconName::Plus)
                            .label(lang.t("start.new"))
                            .on_click(cx.listener(|s, _, window, cx| s.show_new_form(window, cx))),
                    )
                    .child(
                        Button::new("start-open")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(lang.t("start.open"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(StartEvent::OpenDialog))),
                    )
                    .child(
                        Button::new("start-guide")
                            .ghost()
                            .label(lang.t("cmd.guide"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(UserGuide), cx)),
                    ),
            )
            .child(div().flex().min_h_0().flex_col().gap_2().border_t_1().border_color(c.border).pt_4()
                .child(div().flex().flex_none().items_center().justify_between()
                    .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(lang.t(if first { "start.first" } else { "start.recent" })))
                    .child(Button::new("start-sample").small().outline().label(lang.t("start.sample"))
                        .on_click(cx.listener(|s, _, window, cx| s.show_form(Template::Sample, window, cx)))))
                .when(first, |d| d.text_sm().text_color(c.muted)
                    .child(lang.t("start.intro")).child(lang.t("start.storage")))
                .when(!first, |d| d.child(list)));
        let form = if self.form.is_some() { Some(self.render_form(cx)) } else { None };
        let title_bar = gpui_kit::component::TitleBar::new()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .overflow_hidden()
                    .child(menus::title_bar_menu_button(cx))
                    .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(lang.t("app.name"))),
            )
            .child(
                div().flex().items_center().gap_1().pr_2().child(
                    Button::new("start-settings")
                        .ghost()
                        .small()
                        .icon_tip(IconName::Settings, widgets::tip_with_key(cx, "settings.title", "ruqoku::OpenSettings"))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
                ),
            );
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(c.surround)
            .text_color(c.fg)
            .child(title_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(form.unwrap_or_else(|| main.into_any_element())),
            )
    }
}
