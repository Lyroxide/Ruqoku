//! Copy for posting and export (§13.2, §13.3): the profile chooser and the
//! conversion of a subject. Writing the result — to the clipboard or a file —
//! is the workspace's.

use gpui_kit::{
    Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, prelude::*, px,
};

use ruqoku_core::count;
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::export::{self, Problem, ProblemKind, Profile, Site};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, Manifest};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::notices::Jump;
use crate::theme::chrome;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Copy,
    Export,
}

pub enum ChooserEvent {
    Picked { profile: Profile, purpose: Purpose, subject: Vec<ItemId> },
    Dismissed,
}

/// The profile chooser (EX-1): the project's posting sites first, then the
/// other profiles; the one used last is preselected.
pub struct Chooser {
    purpose: Purpose,
    subject: Vec<ItemId>,
    profiles: Vec<Profile>,
    sites: Vec<Site>,
    index: usize,
    focus: FocusHandle,
    /// Where the popover opens: at the caret, or centred near the top.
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
        purpose: Purpose,
        subject: Vec<ItemId>,
        manifest: &Manifest,
        last: Option<Profile>,
        anchor: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let profiles = ordered_profiles(manifest);
        let index = last.and_then(|l| profiles.iter().position(|p| *p == l)).unwrap_or(0);
        Chooser { purpose, subject, profiles, sites: manifest.sites.clone(), index, focus: cx.focus_handle(), anchor }
    }

    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = self.profiles.len() as isize;
        self.index = (self.index as isize + d).rem_euclid(n) as usize;
        cx.notify();
    }

    fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        let profile = self.profiles[index.min(self.profiles.len() - 1)];
        cx.emit(ChooserEvent::Picked { profile, purpose: self.purpose, subject: self.subject.clone() });
    }
}

fn ordered_profiles(manifest: &Manifest) -> Vec<Profile> {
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
        let title = match self.purpose {
            Purpose::Copy => lang.t("copy.title"),
            Purpose::Export => lang.t("export.title"),
        };
        let mut list = div()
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
            .text_sm()
            .child(div().px_2().py_1().text_xs().text_color(c.muted).child(title));
        for (i, p) in self.profiles.iter().enumerate() {
            let is_site = p.site().is_some_and(|s| self.sites.contains(&s));
            list = list.child(
                div()
                    .id(SharedString::from(format!("chooser-{i}")))
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .when(i == self.index, |d| d.bg(c.selected))
                    .hover(|d| d.bg(c.hover))
                    .flex()
                    .justify_between()
                    .child(lang.t(p.key()))
                    .when(is_site, |d| d.child(div().text_xs().text_color(c.muted).child(lang.t("copy.posting_site"))))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(i, cx))),
            );
        }
        let anchor = self.anchor.unwrap_or_else(|| {
            let b = window.bounds();
            point(b.size.width / 2.0 - px(140.0), px(120.0))
        });
        // Clicking outside dismisses it.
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

/// A subject converted for one profile, with what to tell the writer.
pub struct Converted {
    pub text: String,
    /// The subject's count on the project's primary basis.
    pub chars: usize,
    /// The first problems found, each with a link to where it is (EX-3).
    pub detail: Vec<(String, Option<Jump>)>,
}

/// Converts documents for a profile (§13.1) and checks them against the
/// site's rules (EX-3, EX-4), telling of problems in `lang`.
pub fn convert(
    docs: &[(ItemId, Document)],
    profile: Profile,
    purpose: Purpose,
    manifest: &Manifest,
    lang: Lang,
) -> Converted {
    let mut opts = manifest.export_options();
    if purpose == Purpose::Export && cfg!(target_os = "windows") {
        opts.crlf = true;
    }
    let refs: Vec<&Document> = docs.iter().map(|(_, d)| d).collect();
    let (text, mut problems) = export::convert_documents(&refs, profile, &opts);
    let chars: usize = refs.iter().map(|d| count::count_document(d).primary(manifest.primary_count)).sum();
    if let Some(site) = profile.site()
        && let Some(k) = export::length_problems(site, chars)
    {
        problems.push(Problem { doc: 0, para: 0, off: 0, kind: k });
    }
    let detail = problems
        .iter()
        .take(20)
        .map(|p| {
            let jump = docs.get(p.doc).map(|(id, _)| Jump { item: id.clone(), pos: Pos::new(p.para, p.off) });
            (problem_text(&p.kind, lang), jump)
        })
        .collect();
    Converted { text, chars, detail }
}

fn problem_text(k: &ProblemKind, lang: Lang) -> String {
    match k {
        ProblemKind::RubyBaseTooLong { max, .. }
        | ProblemKind::RubyTextTooLong { max, .. }
        | ProblemKind::TooLong { max, .. } => lang.t_args(k.key(), &[("max", &i18n::format_int(*max))]),
        ProblemKind::TooShort { min, .. } => lang.t_args(k.key(), &[("min", &i18n::format_int(*min))]),
        _ => lang.t(k.key()),
    }
}
