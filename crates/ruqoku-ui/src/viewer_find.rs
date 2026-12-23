//! Find in a read-only pane. The viewer supplies the text and reveals
//! matches; a result from project search keeps its original query and range.

use std::ops::Range;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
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

/// The search goes on outside the text shown.
pub(crate) enum FindBeyond {
    /// Past the last match, or before the first, of a project search.
    Step { forward: bool },
    /// Its range was switched to the project.
    Project(Query),
}

pub(crate) struct FindBar {
    input: Entity<InputState>,
    query: String,
    /// How the words are looked for. The bar has no switches for it, so it is
    /// as it was for words that came from the project's search, and plain for
    /// words typed here.
    opts: QueryOptions,
    linked: Option<Query>,
    pending_hit: Option<(usize, Range<usize>)>,
    /// The project search stands at a memo, which isn't in this text.
    at_memo: bool,
    /// The project search doesn't look in this text.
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
                            bar.opts = QueryOptions::default();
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
                opts: QueryOptions::default(),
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

    /// The words in the bar and how they are looked for, while it is drawn.
    fn bar_query(&mut self, cx: &App) -> Option<Query> {
        let bar = self.find_mut().as_ref().filter(|b| !b.hidden())?;
        Some(Query { text: bar.input.read(cx).value().to_string(), opts: bar.opts })
    }

    /// Whether the project search stands beside the page. A bar that isn't
    /// drawn for it can't keep the keyboard: the page takes it.
    fn set_search_beside(&mut self, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.find_mut() else { return };
        bar.beside = beside;
        if bar.hidden() && bar.input.read(cx).focus_handle(cx).is_focused(window) {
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
            bar.opts = q.opts;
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

    /// Marks what a project search found here, and goes to `hit` if it is in
    /// this text.
    fn link(&mut self, query: &Query, hit: Option<&Hit>, window: &mut Window, cx: &mut Context<Self>) {
        let bar = self.ensure_find(window, cx);
        bar.input.update(cx, |s, cx| s.set_value(query.text.clone(), window, cx));
        bar.opts = query.opts;
        bar.linked = Some(query.clone());
        bar.pending_hit = hit.map(|hit| (hit.para, hit.range.clone()));
        bar.at_memo = false;
        bar.left_out = false;
        bar.current = None;
        bar.matches.clear();
        self.search(cx);
        cx.notify();
    }

    /// The project search this bar goes on with looks for something else now,
    /// or somewhere else: `left_out` says whether it passes this text over.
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

    /// The project search went to a memo and this text stays: the next step
    /// goes on from the memo.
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
        self.linked.clone().unwrap_or_else(|| Query { text: self.query.clone(), opts: self.opts })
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
            // The project's search says which match is the current one.
            self.current.filter(|&i| i < matches.len())
        } else {
            (!matches.is_empty()).then(|| self.current.unwrap_or_default().min(matches.len() - 1))
        };
        if !text.is_empty() {
            self.pending_hit = None;
        }
        self.matches = matches;
    }

    /// A bar that goes through a project search's results isn't drawn while
    /// that search stands beside the page: it would only say the same again.
    /// Nor is it once that search looks for nothing.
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
            // The field reports Enter and passes it on; taken here, so
            // that it is not typed over a selected query.
            .on_action(|_: &Enter, _, _| {})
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

/// The room between the parts of a bar that looks in the text shown.
pub(crate) const BAR_GAP: f32 = 7.0;
/// How wide its fields are where the window has the room, and how narrow they
/// get before the bar goes on to another line.
const BAR_FIELD: (f32, f32) = (340.0, 170.0);
/// The room for "3 / 17", so the buttons after it hold still.
pub(crate) const BAR_COUNT: f32 = 60.0;

/// A field of such a bar, with what it is for at its start.
pub(crate) fn bar_field(input: &Entity<InputState>, icon: AssetIcon, c: &Chrome) -> Input {
    widgets::input(input).prefix(Icon::from(icon).small().text_color(c.faint))
}

pub(crate) fn bar_field_box(field: impl IntoElement) -> Div {
    let (wide, narrow) = BAR_FIELD;
    div().flex_grow(1.0).flex_shrink(1.0).flex_basis(px(narrow)).min_w_0().max_w(px(wide)).child(field)
}
