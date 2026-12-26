//! Find in a read-only pane. The viewer supplies the text and reveals
//! matches; a result from project search keeps its original query and range.

use std::ops::Range;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, EventEmitter, Focusable, InteractiveElement, IntoElement, ParentElement,
    Styled, Subscription, Window, div, prelude::*, px,
};
use ruqoku_core::i18n;
use ruqoku_core::search::{Hit, Matcher, Query, QueryOptions};
use ruqoku_editor::Translate;

use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

pub(crate) enum FindBeyond {
    Step { forward: bool },
    Project(Query),
}

pub(crate) struct FindBar {
    input: Entity<InputState>,
    query: String,
    inherited_opts: QueryOptions,
    linked: Option<Query>,
    pending_hit: Option<(usize, Range<usize>)>,
    at_memo: bool,
    left_out: bool,
    beside: bool,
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
                        let typed = input.read(cx).value();
                        if let Some(bar) = this.find_mut().as_mut().filter(|b| b.query != typed.as_ref()) {
                            bar.inherited_opts = QueryOptions::default();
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
                inherited_opts: QueryOptions::default(),
                linked: None,
                pending_hit: None,
                at_memo: false,
                left_out: false,
                beside: false,
                matches: Vec::new(),
                current: None,
                _subs: subs,
            }
        })
    }

    fn bar_query(&mut self, cx: &App) -> Option<Query> {
        let bar = self.find_mut().as_ref().filter(|b| !b.hidden())?;
        Some(Query { text: bar.input.read(cx).value().to_string(), opts: bar.inherited_opts })
    }

    fn set_search_beside(&mut self, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.find_mut() else { return };
        bar.beside = beside;
        self.release_focus_if_hidden(window, cx);
    }

    fn release_focus_if_hidden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.find_mut().as_ref().filter(|b| b.hidden()) else { return };
        if bar.input.read(cx).focus_handle(cx).is_focused(window) {
            self.focus_handle(cx).focus(window, cx);
        }
    }

    fn choose_range(&mut self, project: bool, window: &mut Window, cx: &mut Context<Self>) {
        if project {
            let query = self.bar_query(cx).unwrap_or_default();
            self.close_find(window, cx);
            cx.emit(FindBeyond::Project(query));
        } else if let Some(bar) = self.find_mut() {
            bar.linked = None;
            bar.pending_hit = None;
            cx.notify();
        }
    }

    fn open_find_with(&mut self, query: Option<Query>, window: &mut Window, cx: &mut Context<Self>) {
        let bar = self.ensure_find(window, cx);
        bar.linked = None;
        bar.pending_hit = None;
        if let Some(q) = &query {
            bar.inherited_opts = q.opts;
        }
        bar.input.update(cx, |s, cx| {
            if let Some(q) = query {
                s.set_value(q.text, window, cx);
            }
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.search(cx);
        cx.notify();
    }

    fn show_match(&mut self, query: &Query, hit: &Hit, window: &mut Window, cx: &mut Context<Self>) {
        self.link(query, Some(hit), window, cx);
    }

    fn link(&mut self, query: &Query, hit: Option<&Hit>, window: &mut Window, cx: &mut Context<Self>) {
        let bar = self.ensure_find(window, cx);
        bar.input.update(cx, |s, cx| s.set_value(query.text.clone(), window, cx));
        bar.inherited_opts = query.opts;
        bar.linked = Some(query.clone());
        bar.pending_hit = hit.map(|hit| (hit.para, hit.range.clone()));
        bar.at_memo = false;
        bar.left_out = false;
        bar.current = None;
        bar.matches.clear();
        self.search(cx);
        cx.notify();
    }

    fn follow_search(&mut self, query: &Query, left_out: bool, window: &mut Window, cx: &mut Context<Self>) {
        let linked = self.find_mut().as_ref().and_then(|b| b.linked.as_ref());
        if linked.is_some_and(|q| q != query) {
            self.link(query, None, window, cx);
        }
        if let Some(bar) = self.find_mut() {
            bar.at_memo &= bar.left_out == left_out;
            bar.left_out = left_out;
        }
    }

    fn find_from_memo(&mut self, query: &Query, left_out: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.link(query, None, window, cx);
        if let Some(bar) = self.find_mut() {
            bar.at_memo = true;
            bar.left_out = left_out;
        }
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
        let at_end = |i: usize| if forward { i + 1 == n } else { i == 0 };
        let elsewhere = std::mem::take(&mut bar.at_memo) || bar.left_out;
        let past = elsewhere || n == 0 || bar.current.is_some_and(at_end);
        if bar.linked.is_some() && past {
            cx.emit(FindBeyond::Step { forward });
            return;
        }
        if n == 0 {
            return;
        }
        bar.current = Some(match bar.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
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
        self.linked.clone().unwrap_or_else(|| Query { text: self.query.clone(), opts: self.inherited_opts })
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
        } else if self.linked.is_some() {
            self.current.filter(|&i| i < matches.len())
        } else {
            (!matches.is_empty()).then(|| self.current.unwrap_or_default().min(matches.len() - 1))
        };
        if !text.is_empty() {
            self.pending_hit = None;
        }
        self.matches = matches;
    }

    fn hidden(&self) -> bool {
        self.linked.as_ref().is_some_and(|q| self.beside || q.text.is_empty())
    }

    pub fn render<V: FindTarget>(
        &self,
        project: &Entity<ProjectModel>,
        message: Option<String>,
        cx: &mut Context<V>,
    ) -> impl IntoElement + use<V> {
        if self.hidden() && message.is_none() {
            return div().into_any_element();
        }
        let lang = cx.lang();
        let c = chrome(cx);
        let empty = self.query.is_empty();
        let n = self.matches.len();
        let status = match self.current {
            _ if message.is_some() => message.map(|s| (s, c.muted)),
            _ if empty => None,
            _ if n == 0 => Some((lang.t("find.none"), c.muted)),
            Some(i) => Some((
                lang.t_args("find.count", &[("n", &i18n::format_int(i + 1)), ("total", &i18n::format_int(n))]),
                c.muted,
            )),
            None => Some((lang.t_args("find.total", &[("total", &i18n::format_int(n))]), c.muted)),
        };
        let nav = |id: &'static str, icon: AssetIcon, tip: &str, cmd: &str, forward: bool, cx: &mut Context<V>| {
            widgets::mini_icon(id)
                .debug_selector(move || id.into())
                .disabled(n == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.find_step(forward, cx)))
                .icon_key_tip(icon, cx.t(tip), cmd, cx)
        };
        let view = cx.entity().downgrade();
        let scope = widgets::search_scope("viewer-find-scope", self.linked.is_some(), cx, move |project, window, cx| {
            let _ = view.update(cx, |v, cx| v.choose_range(project, window, cx));
        });
        div()
            .id("viewer-find")
            .debug_selector(|| "viewer-find".into())
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(BAR_GAP))
            .px(px(10.0))
            .py(px(7.0))
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
            .on_action(widgets::keep_enter_in_field)
            .child(scope.flex_none())
            .child(bar_field_box(crate::search::history_input(
                project,
                &self.input,
                crate::search::HistoryField::Query { regex: false },
                bar_field(&self.input, AssetIcon::Search, &c),
                cx,
            )))
            .child(div().min_w(px(BAR_COUNT)).truncate().ui_small().when_some(status, |d, (s, color)| {
                d.text_color(color).child(
                    widgets::readout("viewer-find-status", s, n == 0).debug_selector(|| "viewer-find-status".into()),
                )
            }))
            .child(nav("viewer-find-prev", AssetIcon::ArrowUp, "find.previous", "ruqoku::FindPrevious", false, cx))
            .child(nav("viewer-find-next", AssetIcon::ArrowDown, "find.next", "ruqoku::FindNext", true, cx))
            .child(
                widgets::mini_icon("viewer-find-close")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx)))
                    .icon_key_tip(IconName::Close, cx.t("find.close"), "ruqoku::CloseFind", cx),
            )
            .into_any_element()
    }
}

pub(crate) const BAR_GAP: f32 = 7.0;
const BAR_FIELD_WIDTH: f32 = 340.0;
const BAR_FIELD_MIN_WIDTH: f32 = 170.0;
pub(crate) const BAR_COUNT: f32 = 60.0;

pub(crate) fn bar_field(input: &Entity<InputState>, icon: AssetIcon, c: &Chrome) -> Input {
    widgets::input(input).prefix(Icon::from(icon).small().text_color(c.faint))
}

pub(crate) fn bar_field_box(field: impl IntoElement) -> Div {
    let field_box = div().flex_grow(1.0).flex_shrink(1.0).flex_basis(px(BAR_FIELD_MIN_WIDTH));
    field_box.min_w_0().max_w(px(BAR_FIELD_WIDTH)).child(field)
}
