//! Find in a read-only pane. The viewer supplies the text and reveals
//! matches; a result from project search keeps its original query and range.

use std::ops::Range;

use gpui_kit::component::Disableable;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, Focusable, InteractiveElement, IntoElement, ParentElement, Styled,
    Subscription, Window, div, prelude::*, px,
};
use ruqoku_core::i18n;
use ruqoku_core::search::{Hit, Matcher, Query};
use ruqoku_editor::Translate;

use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

pub(crate) struct FindBeyond {
    pub forward: bool,
}

pub(crate) struct FindBar {
    input: Entity<InputState>,
    query: String,
    linked: Option<Query>,
    pending_hit: Option<(usize, Range<usize>)>,
    pub matches: Vec<Range<usize>>,
    pub current: Option<usize>,
    _subs: Vec<Subscription>,
}

pub(crate) trait FindTarget: Sized + Focusable + EventEmitter<FindBeyond> + 'static {
    fn project(&self) -> &Entity<ProjectModel>;
    fn find_mut(&mut self) -> &mut Option<FindBar>;
    fn search(&mut self, cx: &mut Context<Self>);
    fn paint_matches(&mut self, cx: &mut Context<Self>);

    fn ensure_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &mut FindBar {
        let project = self.project().clone();
        self.find_mut().get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx));
            let subs = vec![
                widgets::placeholder(&input, "find.placeholder", window, cx),
                crate::search::track_history(&project, &input, false, cx),
                cx.subscribe(&input, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
                    InputEvent::Change => {
                        if this.find_mut().as_ref().is_some_and(|b| b.query != input.read(cx).value().as_ref()) {
                            this.search(cx);
                        }
                    }
                    InputEvent::PressEnter { shift, .. } => this.find_step(!*shift, cx),
                    _ => {}
                }),
            ];
            FindBar {
                input,
                query: String::new(),
                linked: None,
                pending_hit: None,
                matches: Vec::new(),
                current: None,
                _subs: subs,
            }
        })
    }

    fn open_find_with(&mut self, phrase: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let bar = self.ensure_find(window, cx);
        bar.input.update(cx, |s, cx| {
            if let Some(p) = phrase {
                s.set_value(p, window, cx);
            }
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.search(cx);
        cx.notify();
    }

    fn show_match(&mut self, query: &Query, hit: &Hit, window: &mut Window, cx: &mut Context<Self>) {
        let bar = self.ensure_find(window, cx);
        bar.input.update(cx, |s, cx| s.set_value(query.text.clone(), window, cx));
        bar.linked = Some(query.clone());
        bar.pending_hit = Some((hit.para, hit.range.clone()));
        bar.current = None;
        self.search(cx);
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = self.find_mut().take() {
            crate::search::remember(self.project(), &bar.input, false, cx);
            self.paint_matches(cx);
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let project = self.project().clone();
        let Some(bar) = self.find_mut() else { return };
        if bar.pending_hit.is_some() {
            return;
        }
        crate::search::remember(&project, &bar.input, false, cx);
        let n = bar.matches.len();
        if bar.linked.is_some() && bar.current.is_none_or(|i| if forward { i + 1 == n } else { i == 0 }) {
            cx.emit(FindBeyond { forward });
            return;
        }
        if n == 0 {
            return;
        }
        bar.current = Some(match bar.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        });
        self.paint_matches(cx);
        cx.notify();
    }
}

impl FindBar {
    pub fn request(&mut self, cx: &App) -> Query {
        let query = self.input.read(cx).value().to_string();
        if self.linked.as_ref().is_some_and(|q| q.text != query) {
            self.linked = None;
            self.pending_hit = None;
        }
        if query != self.query {
            self.current = None;
            self.matches.clear();
            self.query = query;
        }
        self.linked.clone().unwrap_or_else(|| Query::new(&self.query))
    }

    pub fn find(query: &Query, text: &str) -> Vec<Range<usize>> {
        Matcher::new(query).map(|m| m.find_in_lines(text)).unwrap_or_default()
    }

    pub fn set_matches(&mut self, text: &str, matches: Vec<Range<usize>>) {
        // Wait for the text, then reveal only the requested location, not
        // another occurrence if the copy changed in the meantime.
        self.current = if let Some((line, range)) = &self.pending_hit {
            let offset: usize = text.split('\n').take(*line).map(|s| s.len() + 1).sum();
            let target = offset + range.start..offset + range.end;
            matches.iter().position(|r| *r == target)
        } else {
            (!matches.is_empty()).then(|| self.current.unwrap_or_default().min(matches.len() - 1))
        };
        if !text.is_empty() {
            self.pending_hit = None;
        }
        self.matches = matches;
    }

    pub fn render<V: FindTarget>(
        &self,
        project: &Entity<ProjectModel>,
        message: Option<String>,
        cx: &mut Context<V>,
    ) -> impl IntoElement + use<V> {
        let lang = cx.lang();
        let c = chrome(cx);
        let empty = self.query.is_empty();
        let n = self.matches.len();
        let status = match self.current {
            _ if message.is_some() => message.map(|s| (s, c.muted)),
            _ if empty => None,
            _ if n == 0 => Some((lang.t("find.none"), c.danger)),
            Some(i) => Some((
                lang.t_args("find.count", &[("n", &i18n::format_int(i + 1)), ("total", &i18n::format_int(n))]),
                c.muted,
            )),
            None => Some((lang.t_args("find.total", &[("total", &i18n::format_int(n))]), c.muted)),
        };
        let nav = |id: &'static str,
                   icon: gpui_kit::assets::IconName,
                   tip: &str,
                   cmd: &str,
                   forward: bool,
                   cx: &mut Context<V>| {
            widgets::bar_icon(id)
                .debug_selector(move || id.into())
                .disabled(n == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.find_step(forward, cx)))
                .icon_key_tip(icon, cx.t(tip), cmd, cx)
        };
        div()
            .id("viewer-find")
            .debug_selector(|| "viewer-find".into())
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
            // The field reports Enter and passes it on; taken here, so
            // that it is not typed over a selected query.
            .on_action(|_: &Enter, _, _| {})
            .child(div().flex_1().min_w(px(96.0)).max_w(px(360.0)).child(crate::search::history_input(
                project,
                &self.input,
                crate::search::HistoryField::Query { regex: false },
                Input::new(&self.input),
                cx,
            )))
            .child(div().min_w(px(64.0)).ui_small().when_some(status, |d, (s, color)| {
                d.text_color(color).child(
                    widgets::readout("viewer-find-status", s, n == 0).debug_selector(|| "viewer-find-status".into()),
                )
            }))
            .child(nav(
                "viewer-find-prev",
                gpui_kit::assets::IconName::ArrowUp,
                "find.previous",
                "ruqoku::FindPrevious",
                false,
                cx,
            ))
            .child(nav(
                "viewer-find-next",
                gpui_kit::assets::IconName::ArrowDown,
                "find.next",
                "ruqoku::FindNext",
                true,
                cx,
            ))
            .child(div().flex_1())
            .child(
                crate::widgets::bar_icon("viewer-find-close")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx)))
                    .icon_key_tip(gpui_kit::component::IconName::Close, cx.t("find.close"), "ruqoku::CloseFind", cx),
            )
    }
}
