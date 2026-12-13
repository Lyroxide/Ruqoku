//! Help shows the user guide's pages from the documentation site, offline,
//! one topic a page, titled from its front matter. A link to another page
//! switches topics; changing topics resets the scroll.

use gpui_kit::accesskit::Orientation;
use gpui_kit::base::{TextView, TextViewState};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{IconName, Sizable};
use gpui_kit::{
    Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, Role,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, prelude::*, px, relative, rems,
};
use ruqoku_core::i18n::Lang;
use ruqoku_editor::Translate;

use crate::actions::UserGuide;
use crate::scale::TypeScale;
use crate::theme::chrome;

macro_rules! pages {
    ($($slug:literal),* $(,)?) => {
        &[$((
            $slug,
            include_str!(concat!("../../../docs/src/content/docs/", $slug, ".md")),
            include_str!(concat!("../../../docs/src/content/docs/ja/", $slug, ".md")),
        )),*]
    };
}

/// The guide's pages as (slug, English, Japanese), in the order of the site's
/// sidebar in docs/astro.config.mjs, less install.
const PAGES: &[(&str, &str, &str)] = pages![
    "getting-started", "writing", "project-tree", "views", "panes", "focus-mode", "planning", "research", "targets",
    "snapshots", "search", "import", "export", "saving", "project-files", "privacy", "settings", "fonts", "shortcuts",
    "accessibility", "troubleshooting",
];

struct Topic {
    slug: &'static str,
    title: &'static str,
    body: &'static str,
}

fn topics(lang: Lang) -> Vec<Topic> {
    PAGES.iter().map(|&(slug, en, ja)| {
        let source = match lang {
            Lang::En => en,
            Lang::Ja => ja,
        };
        let (front, body) = source.strip_prefix("---\n").and_then(|s| s.split_once("\n---\n")).expect("front matter");
        let title = front.lines().find_map(|l| l.strip_prefix("title:")).expect("a title");
        Topic { slug, title: title.trim(), body: body.trim() }
    }).collect()
}

/// The topic a link between pages opens, written as the site writes it: `../snapshots/`.
fn linked(topics: &[Topic], url: &str) -> Option<usize> {
    let slug = url.strip_prefix("../")?.strip_suffix('/')?;
    topics.iter().position(|t| t.slug == slug)
}

pub(crate) struct Guide {
    sections: Vec<Topic>,
    active: usize,
    tabs: Vec<FocusHandle>,
    scroll: ScrollHandle,
    text: Entity<TextViewState>,
}

impl Guide {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sections = topics(cx.lang());
        let tabs: Vec<_> = sections.iter().map(|_| cx.focus_handle()).collect();
        tabs[0].focus(window, cx);
        let text = cx.new(|cx| TextViewState::markdown(sections[0].body, cx));
        Self { sections, tabs, text, active: 0, scroll: ScrollHandle::new() }
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs[index].focus(window, cx);
        self.active = index;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.text = cx.new(|cx| TextViewState::markdown(self.sections[index].body, cx));
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let mut offset = self.scroll.offset();
        let page = self.scroll.bounds().size.height * 0.85;
        let max = self.scroll.max_offset().y;
        let tab = self.tabs[self.active].is_focused(window);
        let count = self.sections.len();
        match ev.keystroke.key.as_str() {
            "escape" => window.dispatch_action(Box::new(UserGuide), cx),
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
                }.clamp(-max, px(0.));
                self.scroll.set_offset(offset);
                cx.notify();
            }
        }
        cx.stop_propagation();
    }
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remaining = crate::motion::change("guide-section", Some(self.active), crate::motion::PANEL, window, cx);
        let c = chrome(cx);
        let title = cx.t("cmd.guide");
        // The bar's end is the window's own buttons, so the way back to
        // where the guide was opened stands over its topics.
        let bar = crate::widgets::title_bar_with(
            crate::menus::title_bar_start(window, cx),
            crate::widgets::title_bar_title(title.clone()),
            div(),
        );
        let back = crate::widgets::button("guide-back")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .label(cx.t("common.back"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(UserGuide), cx));
        let nav = div().w(px(crate::widgets::SECTION_LIST_W)).flex_none().flex().flex_col()
            .bg(c.sidebar).border_r_1().border_color(c.border)
            .child(div().flex().p_1().pb_2().child(back));
        let topics = div().id("guide-topics").role(Role::TabList).aria_label(title)
            .aria_orientation(Orientation::Vertical).flex_1().min_h_0().px_1().pb_1().flex().flex_col()
            .overflow_y_scroll();
        let mut sections = crate::widgets::section_list(Some(self.active), &c);
        for (i, topic) in self.sections.iter().enumerate() {
            let heading = topic.title;
            let selected = i == self.active;
            sections = sections.child(div().id(("topic", i)).role(Role::Tab).aria_selected(selected).aria_label(heading)
                .track_focus(&self.tabs[i]).tab_index(0).tab_stop(selected)
                // The settings' list of sections, row for row: their padding,
                // less the edge that rings a focused topic.
                .ui_body().h(px(crate::widgets::LIST_ROW)).flex().items_center().px(px(7.)).rounded(px(6.))
                .cursor_pointer()
                .border_1().border_color(gpui_kit::transparent_black())
                .focus_visible(|s| s.border_color(c.accent))
                .when(!selected, |d| d.hover(|s| s.bg(c.hover)))
                .child(heading)
                .on_click(cx.listener(move |this, _, window, cx| this.show(i, window, cx))));
        }
        let heading = self.sections[self.active].title;
        let guide = cx.entity().downgrade();
        let style = c.reading_style().with_paragraph_gap(rems(0.85));
        let article = div().max_w(px(720.)).py_6().text_size(crate::scale::TITLE).line_height(relative(1.75))
            .child(crate::widgets::strong(div().ui_heading().pb_4()).child(heading))
            .child(TextView::new(&self.text).selectable(true).scrollable(false).style(style)
                .on_link_click(move |url, _, window, cx| {
                    let shown = guide.update(cx, |this, cx| linked(&this.sections, url).map(|i| this.show(i, window, cx)));
                    if shown.ok().flatten().is_none() {
                        crate::web_view::follow_link(url, cx);
                    }
                }));
        let body = div().id("guide-body").role(Role::TabPanel).aria_label(heading)
            .tab_index(0).border_1().border_color(gpui_kit::transparent_black())
            .focus_visible(|s| s.border_color(c.accent))
            .flex_1().min_w_0().px_6().overflow_y_scroll().track_scroll(&self.scroll)
            .child(crate::motion::rise(article, remaining));
        div().size_full().flex().flex_col().bg(c.bg).text_color(c.fg)
            .on_key_down(cx.listener(Self::key)).child(bar)
            .child(div().flex_1().min_h_0().flex().child(nav.child(topics.child(sections))).child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let mut pages: Vec<String> = std::fs::read_dir(&folder).unwrap().filter_map(|e| {
                let name = e.unwrap().file_name().into_string().unwrap();
                name.strip_suffix(".md").filter(|&slug| slug != "install").map(str::to_string)
            }).collect();
            pages.sort();
            let mut shown: Vec<String> = PAGES.iter().map(|p| p.0.to_string()).collect();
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
