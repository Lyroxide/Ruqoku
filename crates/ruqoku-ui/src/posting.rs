use gpui_kit::{
    Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, prelude::*,
    px,
};

use ruqoku_core::collections::Subject;
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::export::{self, Problem, ProblemKind, Profile, Site};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, Manifest};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::notices::Jump;
use crate::scale::TypeScale;
use crate::theme::chrome;

pub enum ChooserEvent {
    Picked { profile: Profile, subject: Subject },
    Dismissed,
}

pub struct Chooser {
    subject: Subject,
    profiles: Vec<Profile>,
    sites: Vec<Site>,
    index: usize,
    focus: FocusHandle,
    anchor: Option<Point<Pixels>>,
}

impl EventEmitter<ChooserEvent> for Chooser {}

impl Focusable for Chooser {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Chooser {
    pub fn new(
        subject: Subject,
        manifest: &Manifest,
        last: Option<Profile>,
        anchor: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let profiles = ordered_profiles(manifest);
        let index = last.and_then(|l| profiles.iter().position(|p| *p == l)).unwrap_or(0);
        Chooser { subject, profiles, sites: manifest.sites.clone(), index, focus: cx.focus_handle(), anchor }
    }

    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = self.profiles.len() as isize;
        self.index = (self.index as isize + d).rem_euclid(n) as usize;
        cx.notify();
    }

    fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        let profile = self.profiles[index];
        cx.emit(ChooserEvent::Picked { profile, subject: self.subject.clone() });
    }
}

pub(crate) fn ordered_profiles(manifest: &Manifest) -> Vec<Profile> {
    let mut v: Vec<Profile> = manifest.sites.iter().map(|s| s.profile()).collect();
    for p in Profile::ALL {
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

impl Render for Chooser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let title = lang.t("copy.title");
        let mut list = div()
            .id("chooser-list")
            .role(Role::ListBox)
            .aria_label(title.clone())
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.pick(this.index, cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ChooserEvent::Dismissed)))
            .w(px(280.0))
            .p_1()
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .ui_body()
            .child(div().px_2().py_1().ui_small().text_color(c.muted).child(title));
        for (i, p) in self.profiles.iter().enumerate() {
            let is_site = p.site().is_some_and(|s| self.sites.contains(&s));
            list = list.child(
                div()
                    .id(SharedString::from(format!("chooser-{i}")))
                    .role(Role::ListBoxOption)
                    .aria_label(lang.t(p.key()))
                    .aria_selected(i == self.index)
                    .when(is_site, |d| d.aria_description(lang.t("copy.posting_site")))
                    .when(i == self.index, |d| d.aria_active_descendant())
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .when(i == self.index, |d| d.bg(c.selected))
                    .hover(|d| d.bg(c.hover))
                    .flex()
                    .justify_between()
                    .child(lang.t(p.key()))
                    .when(is_site, |d| d.child(div().ui_small().text_color(c.muted).child(lang.t("copy.posting_site"))))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(i, cx))),
            );
        }
        let anchor = self.anchor.unwrap_or_else(|| {
            let b = window.bounds();
            point(b.size.width / 2.0 - px(140.0), px(120.0))
        });
        let backdrop = div()
            .id("chooser-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ChooserEvent::Dismissed)));
        div().absolute().inset_0().child(backdrop).child(
            deferred(anchored().position(anchor).snap_to_window_with_margin(px(8.0)).child(list)).with_priority(2),
        )
    }
}

pub struct Converted {
    pub text: String,
    pub chars: usize,
    /// The first problems found, each with a link to where it is (EX-3).
    pub detail: Vec<(String, Option<Jump>)>,
}

pub fn convert(docs: &[(ItemId, Document)], profile: Profile, manifest: &Manifest, lang: Lang) -> Converted {
    let opts = manifest.export_options();
    let refs: Vec<&Document> = docs.iter().map(|(_, d)| d).collect();
    let (text, problems, chars) = export::convert_documents(&refs, profile, &opts, manifest.primary_count);
    let detail = problems
        .iter()
        .take(20)
        .map(|p| problem_line(p, docs.get(p.doc).map(|(id, _)| id), lang))
        .collect();
    Converted { text, chars, detail }
}

pub(crate) fn problem_line(p: &Problem, item: Option<&ItemId>, lang: Lang) -> (String, Option<Jump>) {
    (problem_text(&p.kind, lang), item.map(|id| Jump { item: id.clone(), pos: Pos::new(p.para, p.off) }))
}

pub(crate) fn problem_text(k: &ProblemKind, lang: Lang) -> String {
    match k {
        ProblemKind::RubyBaseTooLong { max, .. }
        | ProblemKind::RubyTextTooLong { max, .. }
        | ProblemKind::TooLong { max, .. } => lang.t_args(k.key(), &[("max", &i18n::format_int(*max))]),
        ProblemKind::TooShort { min, .. } => lang.t_args(k.key(), &[("min", &i18n::format_int(*min))]),
        _ => lang.t(k.key()),
    }
}
