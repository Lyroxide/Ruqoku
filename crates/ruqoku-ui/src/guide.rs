//! The offline guide follows the site's chapters, minus the install page.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::{TextView, TextViewState};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Enter, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    Context, Div, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render,
    Role, ScrollHandle, StatefulInteractiveElement, StyleRefinement, Styled, Subscription, Window, div, point,
    prelude::*, px, relative, rems,
};
use ruqoku_core::i18n::Lang;
use ruqoku_editor::{Translate, keymap::context::SETTINGS};

use crate::actions::{CloseSettings, FocusSettingsSearch, NextSettingsTab, PreviousSettingsTab, UserGuide};
use crate::scale::{self, TypeScale};
use crate::settings_page::SettingsPage;
use crate::theme::{Chrome, chrome};
use crate::{motion, page, widgets};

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
    body: &'static str,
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
            topics.push(Topic {
                chapter,
                slug,
                title: field("title:"),
                description: field("description:"),
                body: body.trim(),
            });
        }
    }
    topics
}

fn matching_topics(topics: &[Topic], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let mut hits = Vec::new();
    for (i, topic) in topics.iter().enumerate() {
        let title = topic.title.to_lowercase();
        let text = format!("{title} {} {}", topic.description, topic.body).to_lowercase();
        if query.split_whitespace().all(|word| text.contains(word)) {
            hits.push((!title.contains(query.trim()), i));
        }
    }
    hits.sort_unstable();
    hits.into_iter().map(|(_, i)| i).collect()
}

/// The topic a link between pages opens, written as the site writes it: `../snapshots/`.
fn linked(topics: &[Topic], url: &str) -> Option<usize> {
    let slug = url.strip_prefix("../")?.strip_suffix('/')?;
    topics.iter().position(|t| t.slug == slug)
}

pub(crate) struct Guide {
    topics: Vec<Topic>,
    active: usize,
    tabs: Vec<FocusHandle>,
    search: Entity<InputState>,
    results: Option<Vec<usize>>,
    scroll: ScrollHandle,
    text: Entity<TextViewState>,
    _subscriptions: Vec<Subscription>,
}

impl Guide {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let topics = topics(cx.lang());
        let tabs: Vec<_> = CHAPTERS.iter().map(|_| cx.focus_handle()).collect();
        tabs[0].focus(window, cx);
        let text = cx.new(|cx| TextViewState::markdown(topics[0].body, cx));
        let search = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![
            widgets::placeholder(&search, "guide.search", window, cx),
            cx.subscribe(&search, |this: &mut Self, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = field.read(cx).value();
                    this.results = (!query.trim().is_empty()).then(|| matching_topics(&this.topics, &query));
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }
            }),
        ];
        Self {
            topics,
            tabs,
            text,
            search,
            results: None,
            active: 0,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn chapter(&self) -> usize {
        self.topics[self.active].chapter
    }

    fn open_chapter(&mut self, chapter: usize, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.topics.iter().position(|t| t.chapter == chapter).unwrap();
        self.show(first, window, cx);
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
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        self.text = cx.new(|cx| TextViewState::markdown(self.topics[index].body, cx));
        self.clear_search(window, cx);
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() || self.search.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        let mut offset = self.scroll.offset();
        let page = self.scroll.bounds().size.height * 0.85;
        let max = self.scroll.max_offset().y;
        let tab = self.tabs[self.chapter()].is_focused(window);
        let count = self.topics.len();
        match ev.keystroke.key.as_str() {
            "left" if tab => self.step(-1, window, cx),
            "right" if tab => self.step(1, window, cx),
            "up" if tab => self.show((self.active + count - 1) % count, window, cx),
            "down" if tab => self.show((self.active + 1) % count, window, cx),
            "home" if tab => self.show(0, window, cx),
            "end" if tab => self.show(count - 1, window, cx),
            key => {
                offset.y = match key {
                    "up" => offset.y + px(36.),
                    "down" => offset.y - px(36.),
                    "pageup" => offset.y + page,
                    "pagedown" => offset.y - page,
                    "home" => px(0.),
                    "end" => -max,
                    _ => return,
                }
                .clamp(-max, px(0.));
                self.scroll.set_offset(offset);
                cx.notify();
            }
        }
        cx.stop_propagation();
    }

    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let back = widgets::button("guide-back")
            .ghost()
            .large()
            .h(scale::PAGE_SEARCH)
            .icon(IconName::ArrowLeft)
            .label(cx.t("common.back"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(UserGuide), cx));
        let tabs = CHAPTERS
            .iter()
            .enumerate()
            .map(|(i, chapter)| page::Tab {
                name: cx.t(chapter.key),
                icon: chapter.icon.clone().into(),
                selected: self.results.is_none() && i == self.chapter(),
                focus: Some(&self.tabs[i]),
            })
            .collect();
        let bar = page::tab_bar(cx.t("cmd.guide"), tabs, Self::open_chapter, window, cx);
        page::header(back, &self.search, bar, cx)
            .when(self.results.is_none() && CHAPTERS[self.chapter()].pages.len() > 1, |d| {
                d.child(self.topic_bar(&chrome(cx), cx))
            })
    }

    fn results(&self, hits: &[usize], c: &Chrome, cx: &mut Context<Self>) -> Div {
        if hits.is_empty() {
            return div().py_10().flex().justify_center().ui_page().text_color(c.muted).child(cx.t("guide.none"));
        }
        let rows = hits.iter().map(|&i| {
            let topic = &self.topics[i];
            SettingsPage::line()
                .id(("guide-result", i))
                .role(Role::Button)
                .aria_label(topic.title)
                .tab_index(0)
                .cursor_pointer()
                .hover(|d| d.bg(c.hover))
                .focus_visible(|s| s.bg(c.selected))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(widgets::strong(div().ui_page()).child(topic.title))
                        .child(div().ui_body().text_color(c.muted).child(topic.description)),
                )
                .child(Icon::new(IconName::ChevronRight).text_color(c.muted))
                .on_click(cx.listener(move |this, _, window, cx| this.show(i, window, cx)))
                .into_any_element()
        });
        SettingsPage::card(c, rows)
    }

    fn topic_bar(&self, c: &Chrome, cx: &mut Context<Self>) -> gpui_kit::Stateful<Div> {
        let chapter = self.chapter();
        let links = self.topics.iter().enumerate().filter(|(_, t)| t.chapter == chapter).map(|(i, topic)| {
            let selected = self.active == i;
            div()
                .id(("topic", i))
                .role(Role::Tab)
                .aria_label(topic.title)
                .aria_selected(selected)
                .tab_index(0)
                .cursor_pointer()
                .ui_body()
                .px_3()
                .py_1()
                .rounded(px(6.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(|s| s.border_color(c.accent))
                .when(selected, |d| d.bg(c.selected).text_color(widgets::chosen_ink(c)))
                .when(!selected, |d| d.text_color(widgets::offered_ink(c)).hover(|s| s.bg(c.hover).text_color(c.fg)))
                .child(topic.title)
                .on_click(cx.listener(move |this, _, window, cx| this.show(i, window, cx)))
        });
        div()
            .id("guide-topics")
            .role(Role::TabList)
            .aria_label(cx.t(CHAPTERS[chapter].key))
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_1()
            .children(links)
    }

    fn article_style(c: &Chrome) -> gpui_kit::base::TextViewStyle {
        let accent = c.accent_text;
        let wash = c.accent.opacity(if c.dark { 0.14 } else { 0.08 });
        c.reading_style()
            .with_paragraph_gap(rems(1.25))
            .with_heading(move |level| {
                let heading = widgets::strong(StyleRefinement::default()).line_height(relative(1.5));
                if level <= 2 {
                    heading.ui_heading().mt_4().mb_3().px_3().py_2().border_l_4().border_color(accent).bg(wash)
                } else {
                    heading.ui_page().mt_2().mb_2().pt_0().pb_1().border_b_1().border_color(accent.opacity(0.45))
                }
            })
            .with_list_style(widgets::strong(StyleRefinement::default()).text_color(accent))
            .with_table_head(widgets::strong(StyleRefinement::default()).bg(wash))
    }

    fn article(&self, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let heading = self.topics[self.active].title;
        let guide = cx.entity().downgrade();
        let style = Self::article_style(c);
        let title = div()
            .flex()
            .items_center()
            .gap_3()
            .pb_4()
            .child(widgets::strong(div().text_size(scale::ARTICLE_TITLE)).child(heading))
            .child(div().flex_1().h(px(1.)).bg(c.accent_text.opacity(0.45)))
            .child(div().ui_small().text_color(c.accent_text).child("\u{2756}"));
        div()
            .bg(c.card)
            .border_1()
            .border_color(c.card_edge)
            .rounded(px(10.))
            .p_8()
            .ui_page()
            .line_height(relative(1.75))
            .child(title)
            .child(TextView::new(&self.text).selectable(true).scrollable(false).style(style).on_link_click(
                move |url, _, window, cx| {
                    let shown =
                        guide.update(cx, |this, cx| linked(&this.topics, url).map(|i| this.show(i, window, cx)));
                    if shown.ok().flatten().is_none() {
                        crate::web_view::follow_link(url, cx);
                    }
                },
            ))
    }
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remaining =
            motion::change("guide-section", self.results.is_none().then_some(self.active), motion::PANEL, window, cx);
        let c = chrome(cx);
        let header = self.header(window, cx);
        let (heading, content) = match &self.results {
            Some(hits) => (cx.t("guide.search"), self.results(hits, &c, cx)),
            None => (self.topics[self.active].title.to_string(), self.article(&c, cx)),
        };
        let body = div()
            .id("guide-body")
            .role(Role::TabPanel)
            .aria_label(heading)
            .tab_index(0)
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(|s| s.border_color(c.accent))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .items_center()
            .px(px(page::MARGIN))
            .pt_6()
            .pb_12()
            .child(motion::rise(content.w_full().max_w(px(page::COLUMN_W)).flex_none(), remaining));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c.surround)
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
                if let Some(&i) = this.results.as_ref().and_then(|hits| hits.first()) {
                    this.show(i, window, cx);
                }
            }))
            .on_key_down(cx.listener(Self::key))
            .child(widgets::title_bar_with(cx.t("cmd.guide"), div(), window, cx))
            .child(header)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_across_chapters_puts_title_matches_first() {
        let en = topics(Lang::En);
        let hits = matching_topics(&en, "  FONTS ");
        assert_eq!(en[hits[0]].slug, "fonts");
        assert!(hits.iter().any(|&i| en[i].slug == "troubleshooting"));
        assert!(matching_topics(&en, "notarealtopic").is_empty());
        let ja = topics(Lang::Ja);
        assert!(matching_topics(&ja, "ルビ").iter().any(|&i| ja[i].slug == "writing"));
    }

    #[gpui_kit::test]
    fn opening_a_search_result_returns_to_the_article_and_its_chapter(cx: &mut gpui_kit::TestAppContext) {
        use ruqoku_core::settings::AppSettings;
        use ruqoku_editor::{EditorConfig, keymap};
        use ruqoku_text::FontRegistry;

        cx.update(|cx| {
            gpui_kit::init(cx);
            let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            keymap::install_defaults(cx);
        });
        let window = cx.open_window(gpui_kit::size(px(800.), px(640.)), Guide::new);
        cx.update_window(window.into(), |_, w, cx| {
            w.activate_window();
            w.draw(cx).clear(cx);
            w.dispatch_action(Box::new(FocusSettingsSearch), cx);
        })
        .unwrap();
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

    #[test]
    fn the_two_offline_guides_have_matching_nonempty_topics() {
        let en = topics(Lang::En);
        let ja = topics(Lang::Ja);
        for topic in en.iter().chain(&ja) {
            assert!(!topic.body.is_empty(), "{} has a body", topic.slug);
            assert!(!topic.body.contains("!["), "the guide must never load remote images");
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
                for link in topic.body.split("](").skip(1).filter_map(|s| s.split(')').next()) {
                    if !link.starts_with("https://") {
                        assert!(linked(&topics, link).is_some(), "{lang:?} {}: {link} opens no topic", topic.slug);
                    }
                }
            }
        }
    }
}
