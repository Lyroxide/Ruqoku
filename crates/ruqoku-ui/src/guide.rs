//! Help reads the user guide's two pages from the documentation site, offline.
//! Each second-level heading starts a topic, and the front matter before the
//! first one is left out; changing topics resets the scroll.

use gpui_kit::accesskit::Orientation;
use gpui_kit::base::{TextView, TextViewState};
use gpui_kit::component::IconName;
use gpui_kit::{
    Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, Role,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, prelude::*, px, relative, rems,
};
use ruqoku_core::i18n::Lang;
use ruqoku_editor::Translate;

use crate::actions::UserGuide;
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::IconButton;

fn topics(lang: Lang) -> Vec<(&'static str, &'static str)> {
    let source = match lang {
        Lang::En => include_str!("../../../docs/src/content/docs/guide.md"),
        Lang::Ja => include_str!("../../../docs/src/content/docs/ja/guide.md"),
    };
    source.split("\n## ").skip(1).filter_map(|s| s.split_once('\n')).map(|(h, body)| (h.trim(), body.trim())).collect()
}

pub(crate) struct Guide {
    sections: Vec<(&'static str, &'static str)>,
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
        let text = cx.new(|cx| TextViewState::markdown(sections[0].1, cx));
        Self { sections, tabs, text, active: 0, scroll: ScrollHandle::new() }
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs[index].focus(window, cx);
        self.active = index;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.text = cx.new(|cx| TextViewState::markdown(self.sections[index].1, cx));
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
        let bar = crate::widgets::title_bar()
            .child(div().flex().items_center().gap_2().child(crate::menus::title_bar_menu_button(cx))
                .child(div().ui_body().font_weight(gpui_kit::FontWeight::MEDIUM).child(title.clone())))
            .child(div().pr_2().child(crate::widgets::bar_icon("guide-close")
                .icon_tip(IconName::Close, cx.t("common.close"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(UserGuide), cx))));
        let nav = div().id("guide-topics").role(Role::TabList).aria_label(title)
            .aria_orientation(Orientation::Vertical).w(px(crate::widgets::SECTION_LIST_W)).flex_none().p_1().flex()
            .flex_col()
            .bg(c.sidebar).border_r_1().border_color(c.border).overflow_y_scroll();
        let mut sections = crate::widgets::section_list(Some(self.active), &c);
        for (i, &(heading, _)) in self.sections.iter().enumerate() {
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
        let heading = self.sections[self.active].0;
        let style = c.reading_style().with_paragraph_gap(rems(0.85));
        let article = div().max_w(px(720.)).py_6().text_size(crate::scale::TITLE).line_height(relative(1.75))
            .child(crate::widgets::strong(div().ui_heading().pb_4()).child(heading))
            .child(TextView::new(&self.text).selectable(true).scrollable(false).style(style)
                .on_link_click(|url, _, _, cx| { crate::web_view::follow_link(url, cx); }));
        let body = div().id("guide-body").role(Role::TabPanel).aria_label(heading)
            .tab_index(0).border_1().border_color(gpui_kit::transparent_black())
            .focus_visible(|s| s.border_color(c.accent))
            .flex_1().min_w_0().px_6().overflow_y_scroll().track_scroll(&self.scroll)
            .child(crate::motion::rise(article, remaining));
        div().size_full().flex().flex_col().bg(c.bg).text_color(c.fg)
            .on_key_down(cx.listener(Self::key)).child(bar)
            .child(div().flex_1().min_h_0().flex().child(nav.child(sections)).child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_offline_guides_have_matching_nonempty_topics() {
        let en = topics(Lang::En);
        let ja = topics(Lang::Ja);
        assert_eq!(en.len(), ja.len());
        assert!(en.len() >= 8);
        for (heading, text) in en.into_iter().chain(ja) {
            assert!(!heading.is_empty() && !text.is_empty());
            assert!(!text.contains("!["), "the guide must never load remote images");
        }
    }
}
