//! The offline guide follows the site's chapters, minus the install page. A
//! page of it is set a section at a time, so that its band can tell which are
//! on the screen.

mod text;

use std::ops::Range;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::input::{Enter, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, Entity, FocusHandle, Focusable, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, Role, StatefulInteractiveElement, StyleRefinement, Styled,
    StyledText, Subscription, Window, div, prelude::*, px, relative, rems, transparent_black,
};
use ruqoku_core::i18n::Lang;
use ruqoku_editor::{Translate, Typeface, Typeset, keymap::context::SETTINGS};

use self::text::Section;
use crate::actions::{CloseSettings, FocusSettingsSearch, NextSettingsTab, PreviousSettingsTab, UserGuide};
use crate::page::{self, Go, Stroke, StrokeGroup};
use crate::scale::{self, TypeScale};
use crate::settings_page::{GUTTER, SettingsPage};
use crate::theme::{Chrome, chrome};
use crate::widgets::{IconButton, Named};
use crate::{motion, widgets};

macro_rules! pages {
    ($($slug:literal),* $(,)?) => {
        &[$((
            $slug,
            include_str!(concat!("../../../docs/src/content/docs/", $slug, ".md")),
            include_str!(concat!("../../../docs/src/content/docs/ja/", $slug, ".md")),
        )),*]
    };
}

struct Chapter {
    key: &'static str,
    icon: Lucide,
    pages: &'static [(&'static str, &'static str, &'static str)],
}

const CHAPTERS: &[Chapter] = &[
    Chapter { key: "guide.start", icon: Lucide::BookOpen, pages: pages!["getting-started"] },
    Chapter {
        key: "guide.write",
        icon: Lucide::PenLine,
        pages: pages!["writing", "project-tree", "views", "panes", "focus-mode"],
    },
    Chapter { key: "guide.plan", icon: Lucide::LayoutGrid, pages: pages!["planning", "research", "names", "targets"] },
    Chapter { key: "guide.revise", icon: Lucide::ListChecks, pages: pages!["snapshots", "search"] },
    Chapter { key: "guide.share", icon: Lucide::ArrowRightLeft, pages: pages!["import", "export"] },
    Chapter { key: "guide.work", icon: Lucide::Folder, pages: pages!["saving", "project-files", "privacy"] },
    Chapter {
        key: "guide.customize",
        icon: Lucide::Settings2,
        pages: pages!["settings", "fonts", "shortcuts", "accessibility"],
    },
    Chapter { key: "guide.help", icon: Lucide::LifeBuoy, pages: pages!["troubleshooting"] },
];

struct Topic {
    chapter: usize,
    slug: &'static str,
    title: &'static str,
    description: &'static str,
    /// What comes before the first section, and that as it reads.
    lead: &'static str,
    intro: String,
    sections: Vec<Section>,
}

fn topics(lang: Lang) -> Vec<Topic> {
    let mut topics = Vec::new();
    for (chapter, group) in CHAPTERS.iter().enumerate() {
        for &(slug, en, ja) in group.pages {
            let source = match lang {
                Lang::En => en,
                Lang::Ja => ja,
            };
            let (front, body) =
                source.strip_prefix("---\n").and_then(|s| s.split_once("\n---\n")).expect("front matter");
            let field = |key: &str| front.lines().find_map(|l| l.strip_prefix(key)).expect("guide metadata").trim();
            let (lead, sections) = text::split(body);
            topics.push(Topic {
                chapter,
                slug,
                title: field("title:"),
                description: field("description:"),
                lead,
                intro: text::plain(lead),
                sections,
            });
        }
    }
    topics
}

/// Something the search found: a section of a page, or what stands over the
/// page's first one.
struct Hit {
    topic: usize,
    section: usize,
    lead: bool,
    /// The text round what was found, and where in it that is.
    quote: String,
    marked: Option<Range<usize>>,
}

impl Hit {
    /// The page it is on, and the section to open that at.
    fn place(&self) -> (usize, Option<usize>) {
        (self.topic, (!self.lead).then_some(self.section))
    }
}

fn search(topics: &[Topic], query: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    for (t, topic) in topics.iter().enumerate() {
        for (s, section) in topic.sections.iter().enumerate() {
            let own = text::holds(query, &[topic.title, section.heading, section.plain.as_str()]);
            let lead = !own && s == 0;
            if !own && !(lead && text::holds(query, &[topic.title, topic.description, topic.intro.as_str()])) {
                continue;
            }
            let mut quote = text::quote(query, if lead { &topic.intro } else { &section.plain });
            if lead && quote.1.is_none() {
                quote = text::quote(query, topic.description);
            }
            hits.push(Hit { topic: t, section: s, lead, quote: quote.0, marked: quote.1 });
        }
    }
    hits
}

/// What Enter opens: the page whose title has the words, or else the first
/// section that was found.
fn best(topics: &[Topic], hits: &[Hit], query: &str) -> Option<(usize, Option<usize>)> {
    let titled = hits.iter().find(|hit| text::holds(query, &[topics[hit.topic].title]));
    titled.map(|hit| (hit.topic, None)).or_else(|| hits.first().map(Hit::place))
}

/// The topic a link between pages opens, written as the site writes it: `../snapshots/`.
fn linked(topics: &[Topic], url: &str) -> Option<usize> {
    let slug = url.strip_prefix("../")?.strip_suffix('/')?;
    topics.iter().position(|t| t.slug == slug)
}

/// How wide a page's text is set.
const MEASURE: f32 = 720.0;
/// The space over a section's heading.
const BETWEEN: f32 = 30.0;

pub(crate) struct Guide {
    /// The language the topics are in.
    lang: Lang,
    topics: Vec<Topic>,
    active: usize,
    tabs: Vec<FocusHandle>,
    search: Entity<InputState>,
    results: Option<Vec<Hit>>,
    body: page::Body,
    /// Whether a project is open, whose menus the bar then has.
    project: bool,
    /// The open page: its lead, if it has one, and its sections.
    lead: Option<Entity<TextViewState>>,
    sections: Vec<Entity<TextViewState>>,
    /// The length of a section whose stroke is as long as they get.
    whole: f32,
    _subscriptions: Vec<Subscription>,
}

impl Guide {
    pub fn new(project: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lang = cx.lang();
        let topics = topics(lang);
        let tabs: Vec<_> = CHAPTERS.iter().map(|_| cx.focus_handle()).collect();
        tabs[0].focus(window, cx);
        let search = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![
            widgets::placeholder(&search, "guide.search", window, cx),
            cx.subscribe(&search, |this: &mut Self, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = field.read(cx).value();
                    this.results = (!query.trim().is_empty()).then(|| self::search(&this.topics, &query));
                    this.body.top(false, cx);
                    cx.notify();
                }
            }),
        ];
        // Beside the few longest sections every other would be a dot, so half
        // of that is long enough for a whole stroke.
        let longest = topics.iter().flat_map(|t| &t.sections).map(|s| s.plain.len()).max().unwrap_or(1);
        let mut guide = Self {
            lang,
            topics,
            tabs,
            search,
            results: None,
            active: 0,
            body: page::Body::default(),
            project,
            lead: None,
            sections: Vec::new(),
            whole: longest as f32 / 2.0,
            _subscriptions: subscriptions,
        };
        guide.set_type(cx);
        guide
    }

    /// Lays the open page's text out anew.
    fn set_type(&mut self, cx: &mut Context<Self>) {
        let topic = &self.topics[self.active];
        self.lead = (!topic.lead.is_empty()).then(|| cx.new(|cx| TextViewState::markdown(topic.lead, cx)));
        self.sections = topic.sections.iter().map(|s| cx.new(|cx| TextViewState::markdown(s.body, cx))).collect();
    }

    /// Turns the page into the app's language, which another window may have
    /// changed.
    fn set_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        if self.lang == lang {
            return;
        }
        self.lang = lang;
        self.topics = topics(lang);
        self.set_type(cx);
        if self.results.is_some() {
            self.results = Some(search(&self.topics, &self.search.read(cx).value()));
        }
    }

    fn chapter(&self) -> usize {
        self.topics[self.active].chapter
    }

    /// The pages of a chapter, and where they are among all of them.
    fn pages(&self, chapter: usize) -> impl Iterator<Item = (usize, &Topic)> {
        self.topics.iter().enumerate().filter(move |(_, t)| t.chapter == chapter)
    }

    /// The number of a page's first stroke in its chapter.
    fn start(&self, topic: usize) -> usize {
        self.pages(self.topics[topic].chapter).take_while(|(i, _)| *i < topic).map(|(_, t)| t.sections.len()).sum()
    }

    /// Opens a chapter at the first thing the search found in it, or at its
    /// start.
    fn open_chapter(&mut self, chapter: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut hits = self.results.iter().flatten();
        let found = hits.find(|hit| self.topics[hit.topic].chapter == chapter).map(Hit::place);
        let first = self.pages(chapter).next().map(|(i, _)| (i, None));
        if let Some((topic, section)) = found.or(first) {
            self.show(topic, section, window, cx);
        }
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.chapter() as isize + by).rem_euclid(CHAPTERS.len() as isize);
        self.open_chapter(next as usize, window, cx);
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Programmatic edits don't emit InputEvent::Change.
        if !self.search.read(cx).value().is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.results = None;
        self.tabs[self.chapter()].focus(window, cx);
        self.body.top(false, cx);
        cx.notify();
    }

    /// Opens a page, at one of its sections or at its top.
    fn show(&mut self, topic: usize, section: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.active != topic {
            self.active = topic;
            self.set_type(cx);
        }
        self.clear_search(window, cx);
        if let Some(section) = section {
            self.body.show(self.start(topic) + section, false, cx);
        }
    }

    /// Answers a press on the band.
    fn go(&mut self, to: Go, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            Go::Tab(chapter) if self.results.is_none() && chapter == self.chapter() => {
                self.body.top(true, cx);
                self.tabs[chapter].focus(window, cx);
            }
            Go::Tab(chapter) => self.open_chapter(chapter, window, cx),
            Go::Group(g) => {
                let topic = self.pages(self.chapter()).nth(g).map(|(i, _)| i);
                let Some(topic) = topic else { return };
                if topic == self.active {
                    self.body.show(self.start(topic), true, cx);
                } else {
                    self.show(topic, None, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() || self.search.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        let at = self.body.scroll.offset().y;
        let page = self.body.scroll.bounds().size.height * 0.85;
        let tab = self.results.is_none() && self.tabs[self.chapter()].is_focused(window);
        let count = self.topics.len();
        // The other keys on a tab are the band's.
        match ev.keystroke.key.as_str() {
            "up" if tab => self.show((self.active + count - 1) % count, None, window, cx),
            "down" if tab => self.show((self.active + 1) % count, None, window, cx),
            key => {
                let to = match key {
                    "up" => at + px(36.),
                    "down" => at - px(36.),
                    "pageup" => at + page,
                    "pagedown" => at - page,
                    "home" => px(0.),
                    "end" => -self.body.scroll.max_offset().y,
                    _ => return,
                };
                self.body.to(to, false, cx);
                cx.notify();
            }
        }
        cx.stop_propagation();
    }

    /// A chapter's strokes: a group for each page, a stroke for each section.
    fn strokes(&self, chapter: usize) -> Vec<StrokeGroup> {
        let group = |(t, topic): (usize, &Topic)| {
            let strokes = topic.sections.iter().enumerate().map(|(s, section)| Stroke {
                length: (section.plain.len() as f32 / self.whole).sqrt().min(1.0),
                changed: false,
                found: self.results.iter().flatten().filter(|h| (h.topic, h.section) == (t, s)).count(),
            });
            StrokeGroup { name: topic.title.to_string(), strokes: strokes.collect() }
        };
        self.pages(chapter).map(group).collect()
    }

    /// What the search found, by chapter.
    fn found(&self, hits: &[Hit], c: &Chrome, cx: &mut Context<Self>) -> Div {
        let list = div().flex().flex_col().gap(px(28.0));
        if hits.is_empty() {
            let none = div().py_10().flex().justify_center().ui_list().text_color(c.muted);
            return list.child(none.child(cx.t("guide.none")));
        }
        let mut chapters = Vec::new();
        for (i, chapter) in CHAPTERS.iter().enumerate() {
            let own = hits.iter().enumerate().filter(|(_, hit)| self.topics[hit.topic].chapter == i);
            let rows: Vec<_> = own.map(|(n, hit)| self.found_row(n, hit, c, cx)).collect();
            if rows.is_empty() {
                continue;
            }
            let title = div()
                .flex()
                .items_center()
                .gap(px(9.0))
                .child(Icon::new(chapter.icon.clone()).with_size(scale::ICON))
                .child(widgets::heading(cx.t(chapter.key), cx));
            let last = rows.len() - 1;
            // The line between two rows is outside them, as the edge of a row
            // is its focus ring.
            let rows = rows.into_iter().enumerate().map(|(i, row)| {
                let row = row.when(i == 0, |d| d.rounded_t(px(2.0))).when(i == last, |d| d.rounded_b(px(2.0)));
                div().when(i > 0, |d| d.border_t_1().border_color(c.border_faint)).child(row)
            });
            let card = SettingsPage::panel(c).when(c.eink, |d| d.border_color(c.edge)).children(rows);
            let chapter = div()
                .id(("guide-found", i))
                .role(Role::Group)
                .aria_label(cx.t(chapter.key))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(title)
                .child(card);
            chapters.push(chapter);
        }
        list.children(chapters)
    }

    /// Hit number `n`: the section, the page it is on, and the text round what
    /// was found.
    fn found_row(&self, n: usize, hit: &Hit, c: &Chrome, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        let topic = &self.topics[hit.topic];
        let heading = if hit.lead { topic.title } else { topic.sections[hit.section].heading };
        let (at, section) = hit.place();
        let mark = HighlightStyle {
            color: Some(c.found.ink),
            background_color: Some(c.found.fill),
            ..HighlightStyle::default()
        };
        let marks = hit.marked.clone().map(|range| (range, mark));
        let (hover, ring) = (c.hover, c.accent_text);
        div()
            .id(("guide-result", n))
            .debug_selector(move || format!("guide-result-{n}"))
            .role(Role::Button)
            .aria_label(if hit.lead { heading.to_string() } else { format!("{heading}, {}", topic.title) })
            .tab_index(0)
            .cursor_pointer()
            .px(px(GUTTER - 1.0))
            .py(px(10.0))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .flex_col()
            .gap(px(2.0))
            .hover(move |d| d.bg(hover))
            .focus_visible(move |s| s.border_color(ring))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(16.0))
                    .child(div().flex_1().min_w_0().ui_body().child(heading))
                    .when(!hit.lead, |d| {
                        d.child(div().flex_none().ui_small().text_color(c.muted).child(topic.title))
                    }),
            )
            .child(
                div()
                    .ui_small()
                    .line_height(px(21.0))
                    .text_color(c.muted)
                    .child(StyledText::new(hit.quote.clone()).with_highlights(marks)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.show(at, section, window, cx)))
    }

    /// The pages of the open chapter, under the band.
    fn topic_row(&self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let chapter = self.chapter();
        let mut row = div()
            .id("guide-topics")
            .debug_selector(|| "guide-topics".into())
            .role(Role::TabList)
            .aria_label(cx.t(CHAPTERS[chapter].key))
            .relative()
            .flex_none()
            .w_full()
            .px(px(20.0))
            .py(px(9.0))
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(4.0))
            .bg(c.bg)
            .border_b_1()
            .border_color(if c.eink { c.edge } else { c.border_faint });
        for (i, topic) in self.pages(chapter) {
            let selected = self.active == i;
            let (hover, fg, accent, slug) = (c.hover, c.fg, c.accent, topic.slug);
            row = row.child(
                div()
                    .id(("topic", i))
                    .debug_selector(move || format!("topic-{slug}"))
                    .role(Role::Tab)
                    .aria_label(topic.title)
                    .aria_selected(selected)
                    .tab_index(0)
                    .cursor_pointer()
                    .h(scale::CONTROL)
                    .px(px(11.0))
                    .flex()
                    .items_center()
                    .ui_body()
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(move |s| s.border_color(accent))
                    .when(selected, |d| d.bg(c.selected).text_color(widgets::chosen_ink(c)))
                    .when(!selected, |d| {
                        d.text_color(widgets::off_ink(c)).hover(move |s| s.bg(hover).text_color(fg))
                    })
                    .child(topic.title)
                    .on_click(cx.listener(move |this, _, window, cx| this.show(i, None, window, cx))),
            );
        }
        row.children(page::shade(c)).into_any_element()
    }

    fn article_style(c: &Chrome) -> TextViewStyle {
        let plain = HighlightStyle { font_weight: Some(FontWeight::NORMAL), ..HighlightStyle::default() };
        let none = transparent_black();
        c.reading_style()
            .with_paragraph_gap(rems(0.75))
            .with_strong(plain)
            .with_heading(|_| {
                StyleRefinement::default().ui_list().font_weight(FontWeight::NORMAL).line_height(relative(1.6))
            })
            .with_list_style(StyleRefinement::default().text_color(c.fg))
            // A table is its rows and the lines between them.
            .with_table(StyleRefinement::default().bg(none).border_0().border_b_1())
            .with_table_head(StyleRefinement::default().bg(none).ui_count().text_color(c.muted))
            .with_table_cell(StyleRefinement::default().px(px(10.0)).py(px(8.0)).border_color(none))
    }

    /// A piece of the page's text, whose links open other pages here.
    fn prose(state: &Entity<TextViewState>, style: &TextViewStyle, cx: &Context<Self>) -> TextView {
        let guide = cx.entity().downgrade();
        TextView::new(state).selectable(true).scrollable(false).style(style.clone()).on_link_click(
            move |url, _, window, cx| {
                let shown =
                    guide.update(cx, |this, cx| linked(&this.topics, url).map(|i| this.show(i, None, window, cx)));
                if shown.ok().flatten().is_none() {
                    crate::web_view::follow_link(url, cx);
                }
            },
        )
    }

    fn article(&self, c: &Chrome, cx: &Context<Self>) -> Div {
        let topic = &self.topics[self.active];
        let start = self.start(self.active);
        let style = Self::article_style(c);
        let title = div()
            .id("guide-title")
            .role(Role::Heading)
            .aria_label(topic.title)
            .text_size(scale::ARTICLE_TITLE)
            .line_height(px(38.0))
            .face(Typeface::Serif, cx)
            .child(topic.title);
        let top = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(title)
            .children(self.lead.as_ref().map(|lead| Self::prose(lead, &style, cx)));
        let sections = topic.sections.iter().zip(&self.sections).enumerate().map(|(i, (section, text))| {
            let heading = div()
                .id(("guide-section", i))
                .role(Role::Heading)
                .aria_label(section.heading)
                .ui_title()
                .pb(px(8.0))
                .child(section.heading);
            let section = div().child(heading).child(Self::prose(text, &style, cx));
            self.body.stop(start + i, self.body.row(start + i, section, c, cx))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(BETWEEN))
            .ui_body()
            .line_height(px(28.0))
            .child(top)
            .children(sections)
    }
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.set_lang(cx.lang(), cx);
        let remaining =
            motion::change("guide-section", self.results.is_none().then_some(self.active), motion::PANEL, window, cx);
        // Where a section is, a rising page would get wrong.
        let remaining = if self.body.is_waiting() { 0.0 } else { remaining };
        let c = chrome(cx);
        let chapter = self.chapter();
        let strokes: Vec<_> = (0..CHAPTERS.len()).map(|i| self.strokes(i)).collect();
        let (label, ground, column) = match &self.results {
            Some(hits) => {
                self.body.begin(0, window, cx);
                (cx.t("guide.search"), c.surround, self.found(hits, &c, cx).max_w(px(page::COLUMN_W)))
            }
            None => {
                self.body.begin(strokes[chapter].iter().map(|g| g.strokes.len()).sum(), window, cx);
                (self.topics[self.active].title.to_string(), c.bg, self.article(&c, cx).max_w(px(MEASURE)))
            }
        };
        let accent = c.accent;
        let body = self
            .body
            .draw("guide-body", ground, motion::rise(column.w_full().flex_none(), remaining))
            .role(Role::TabPanel)
            .aria_label(label)
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |s| s.border_color(accent));
        let topics =
            (self.results.is_none() && CHAPTERS[chapter].pages.len() > 1).then(|| self.topic_row(&c, cx));
        // The band's shadow falls on what is next under it.
        let shade = topics.is_none().then(|| page::shade(&c)).flatten();
        let tabs = CHAPTERS
            .iter()
            .zip(&self.tabs)
            .zip(strokes)
            .map(|((chapter, focus), groups)| page::Tab {
                name: cx.t(chapter.key),
                icon: Icon::new(chapter.icon.clone()),
                focus,
                groups,
            })
            .collect();
        let band =
            page::Band { title: cx.t("guide.title"), tabs, open: chapter, searching: self.results.is_some() };
        let band = page::band(band, &self.body, Self::go, window, cx);
        let back = widgets::tool("guide-back")
            .debug_selector(|| "guide-back".into())
            .icon(IconName::ArrowLeft)
            .named(cx.t("common.back"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(UserGuide), cx))
            .key_tip(cx.t("guide.close"), "ruqoku::CloseSettings", cx);
        let bar = crate::toolbar::bar(self.project, back, window, cx);
        let search = page::search(&self.search, window, cx);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c.bg)
            .text_color(c.fg)
            .key_context(SETTINGS)
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| {
                if this.search.read(cx).value().is_empty() {
                    window.dispatch_action(Box::new(UserGuide), cx);
                } else {
                    this.clear_search(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSettingsSearch, window, cx| {
                this.search.update(cx, |s, cx| {
                    s.focus(window, cx);
                    s.select_all(window, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &NextSettingsTab, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousSettingsTab, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Enter, window, cx| {
                let query = this.search.read(cx).value();
                let best = this.results.as_ref().and_then(|hits| best(&this.topics, hits, &query));
                if let Some((topic, section)) = best {
                    this.show(topic, section, window, cx);
                }
            }))
            .on_key_down(cx.listener(Self::key))
            .child(bar)
            .child(search)
            .child(band)
            .children(topics)
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(body).children(shade))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Topic {
        fn texts(&self) -> impl Iterator<Item = &'static str> {
            std::iter::once(self.lead).chain(self.sections.iter().map(|s| s.body))
        }
    }

    #[test]
    fn a_search_finds_sections_and_enter_opens_the_page_of_that_name() {
        let en = topics(Lang::En);
        let hits = search(&en, "  FONTS ");
        let (topic, section) = best(&en, &hits, "  FONTS ").unwrap();
        assert_eq!((en[topic].slug, section), ("fonts", None));
        assert!(hits.iter().any(|h| en[h.topic].slug == "troubleshooting"));
        assert!(search(&en, "notarealtopic").is_empty());
        let ja = topics(Lang::Ja);
        let hits = search(&ja, "ルビ");
        assert!(hits.iter().any(|h| ja[h.topic].slug == "writing"));
        // No page is named after it, so Enter opens the first section found.
        assert_eq!(best(&ja, &hits, "ルビ"), Some(hits[0].place()));
    }

    #[test]
    fn a_pages_title_finds_all_its_sections() {
        for lang in [Lang::En, Lang::Ja] {
            let topics = topics(lang);
            for (i, topic) in topics.iter().enumerate() {
                let hits = search(&topics, topic.title);
                let own = hits.iter().filter(|h| h.topic == i);
                assert_eq!(own.count(), topic.sections.len(), "{lang:?} {}", topic.slug);
            }
        }
    }

    #[test]
    fn what_a_page_says_before_its_first_section_is_found_too() {
        let mut topics = topics(Lang::Ja);
        topics[0].intro = "銀木犀の香り".to_string();
        let hits = search(&topics, "銀木犀");
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].place(), hits[0].marked.clone()), ((0, None), Some(0..9)));
    }

    fn open(cx: &mut gpui_kit::TestAppContext) -> gpui_kit::WindowHandle<Guide> {
        use ruqoku_core::settings::AppSettings;
        use ruqoku_editor::{EditorConfig, keymap};
        use ruqoku_text::FontRegistry;

        cx.update(|cx| {
            gpui_kit::init(cx);
            let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            keymap::install_defaults(cx);
        });
        let size = gpui_kit::size(px(1000.), px(640.));
        let window = cx.open_window(size, |window, cx| Guide::new(false, window, cx));
        cx.update_window(window.into(), |_, w, cx| {
            w.activate_window();
            w.draw(cx).clear(cx);
        })
        .unwrap();
        window
    }

    #[gpui_kit::test]
    fn opening_a_search_result_returns_to_the_article_and_its_chapter(cx: &mut gpui_kit::TestAppContext) {
        let window = open(cx);
        cx.update_window(window.into(), |_, w, cx| w.dispatch_action(Box::new(FocusSettingsSearch), cx)).unwrap();
        cx.run_until_parked();
        cx.simulate_input(window.into(), "fonts");
        cx.simulate_keystrokes(window.into(), "enter");
        window
            .update(cx, |guide, w, cx| {
                assert_eq!(guide.topics[guide.active].slug, "fonts");
                assert!(guide.results.is_none());
                assert!(guide.search.read(cx).value().is_empty());
                assert!(guide.tabs[guide.chapter()].is_focused(w));
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn the_band_opens_pages_and_scrolls_to_their_sections(cx: &mut gpui_kit::TestAppContext) {
        let window = open(cx);
        let write = CHAPTERS.iter().position(|c| c.key == "guide.write").unwrap();
        window
            .update(cx, |guide, w, cx| {
                guide.go(Go::Tab(write), w, cx);
                assert_eq!(guide.topics[guide.active].slug, "writing");
                guide.go(Go::Group(2), w, cx);
                assert_eq!(guide.topics[guide.active].slug, "views");
                // Its strokes come after those of the pages before it.
                let before: usize =
                    guide.topics[1..guide.active].iter().map(|topic| topic.sections.len()).sum();
                assert_eq!(guide.start(guide.active), before);
                assert_eq!(guide.sections.len(), guide.topics[guide.active].sections.len());
                assert!(!guide.body.is_waiting(), "a page opens at its top");
                guide.show(guide.active, Some(1), w, cx);
                assert!(guide.body.is_waiting());
            })
            .unwrap();
        cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx)).unwrap();
        window
            .update(cx, |guide, _, _| {
                assert!(!guide.body.is_waiting());
                assert!(guide.body.scroll.offset().y < px(0.), "the page scrolled to the section");
            })
            .unwrap();
    }

    fn focus_search(cx: &mut gpui_kit::TestAppContext, window: gpui_kit::WindowHandle<Guide>) {
        cx.update_window(window.into(), |_, w, cx| w.dispatch_action(Box::new(FocusSettingsSearch), cx)).unwrap();
        cx.run_until_parked();
    }

    fn next_stop(cx: &mut gpui_kit::TestAppContext, window: gpui_kit::WindowHandle<Guide>) {
        cx.update_window(window.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            w.focus_next(cx);
            w.refresh();
            w.draw(cx).clear(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn tab_goes_from_the_search_to_the_open_chapter(cx: &mut gpui_kit::TestAppContext) {
        let window = open(cx);
        window.update(cx, |guide, w, cx| guide.go(Go::Tab(2), w, cx)).unwrap();
        focus_search(cx, window);
        next_stop(cx, window);
        window.update(cx, |guide, w, _| assert!(guide.tabs[2].is_focused(w))).unwrap();
    }

    #[gpui_kit::test]
    fn the_keys_that_change_chapters_end_a_search_at_what_it_found(cx: &mut gpui_kit::TestAppContext) {
        let window = open(cx);
        focus_search(cx, window);
        cx.simulate_input(window.into(), "typewriter");
        window
            .update(cx, |guide, w, cx| {
                let next = guide.chapter() + 1;
                let hits = guide.results.as_ref().unwrap();
                let hit = hits.iter().find(|hit| guide.topics[hit.topic].chapter == next).unwrap();
                let (topic, section) = hit.place();
                assert!(section.is_some_and(|section| section > 0), "further down than the chapter's start");
                guide.step(1, w, cx);
                assert_eq!((guide.active, guide.results.is_none()), (topic, true));
                assert!(guide.body.is_waiting(), "the page is about to scroll there");
            })
            .unwrap();
    }

    /// On e-paper what is chosen lies on black, with white writing. A row that
    /// only has the keys keeps its writing, so it must keep its ground.
    #[gpui_kit::test]
    fn a_result_reached_with_tab_has_a_ring_and_can_be_read(cx: &mut gpui_kit::TestAppContext) {
        use ruqoku_core::settings::ThemeChoice;
        use ruqoku_core::theme::BuiltIn;

        let window = open(cx);
        cx.update(|cx| {
            cx.global_mut::<ruqoku_editor::EditorConfig>().update_settings(|s| {
                s.theme = ThemeChoice::Light;
                s.wear(BuiltIn::Eink.id(), false);
            });
            crate::theme::apply(None, cx);
        });
        focus_search(cx, window);
        cx.simulate_input(window.into(), "typewriter");
        let mut ringed = false;
        for _ in 0..8 {
            next_stop(cx, window);
            let mut drawn = gpui_kit::VisualTestContext::from_window(window.into(), cx);
            let row = drawn.debug_bounds("guide-result-0").expect("a result");
            cx.update_window(window.into(), |_, w, cx| {
                let (c, k) = (chrome(cx), w.scale_factor());
                let near = |a: f32, b: f32| (a / k - b).abs() < 0.6;
                for quad in w.painted_quads() {
                    let (top, height) = (quad.bounds.origin.y.0, quad.bounds.size.height.0);
                    if near(top, row.top().as_f32()) && near(height, row.size.height.as_f32()) {
                        assert_ne!(quad.background.as_solid(), Some(c.selected), "black under black writing");
                        ringed |= quad.border_color == c.accent_text;
                    }
                }
            })
            .unwrap();
        }
        assert!(ringed, "Tab reaches the first result");
    }

    #[gpui_kit::test]
    fn the_open_page_turns_into_the_language_chosen_in_another_window(cx: &mut gpui_kit::TestAppContext) {
        let window = open(cx);
        window.update(cx, |guide, w, cx| guide.show(3, None, w, cx)).unwrap();
        cx.update(|cx| {
            cx.global_mut::<ruqoku_editor::EditorConfig>().update_settings(|s| s.language = Some(Lang::Ja))
        });
        cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx)).unwrap();
        window
            .update(cx, |guide, _, _| {
                let ja = &topics(Lang::Ja)[3];
                assert_eq!((guide.active, guide.topics[3].title), (3, ja.title));
                assert_eq!(guide.sections.len(), ja.sections.len());
            })
            .unwrap();
    }

    #[test]
    fn the_two_offline_guides_have_matching_nonempty_topics() {
        let en = topics(Lang::En);
        let ja = topics(Lang::Ja);
        for topic in en.iter().chain(&ja) {
            assert!(!topic.sections.is_empty(), "{} has a section, and so a stroke", topic.slug);
            assert!(!topic.texts().any(|t| t.contains("![")), "the guide must never load remote images");
        }
    }

    #[test]
    fn help_shows_every_page_of_the_guide_but_install() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/content/docs");
        for folder in [dir.clone(), dir.join("ja")] {
            let mut pages: Vec<String> = std::fs::read_dir(&folder)
                .unwrap()
                .filter_map(|e| {
                    let name = e.unwrap().file_name().into_string().unwrap();
                    name.strip_suffix(".md").filter(|&slug| slug != "install").map(str::to_string)
                })
                .collect();
            pages.sort();
            let mut shown: Vec<String> = topics(Lang::En).iter().map(|t| t.slug.to_string()).collect();
            shown.sort();
            assert_eq!(pages, shown, "the pages in {}", folder.display());
        }
    }

    #[test]
    fn every_link_between_pages_opens_a_topic() {
        for lang in [Lang::En, Lang::Ja] {
            let topics = topics(lang);
            for topic in &topics {
                let links = topic.texts().flat_map(|t| t.split("](").skip(1).filter_map(|s| s.split(')').next()));
                for link in links {
                    if !link.starts_with("https://") {
                        assert!(linked(&topics, link).is_some(), "{lang:?} {}: {link} opens no topic", topic.slug);
                    }
                }
            }
        }
    }
}
