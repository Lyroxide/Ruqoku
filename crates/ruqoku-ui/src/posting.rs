//! "Copy for posting": the text in a site's notation and what the site's rules
//! find in it, to read before it goes to the clipboard.

use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Escape;
use gpui_kit::component::{Disableable, Icon};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Task, Window, div, px,
};

use ruqoku_core::collections::Subject;
use ruqoku_core::comments::{Comment, reanchor_comments};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::export::{self, CommentExport, ExportOptions, Files, Member, Problem, ProblemKind, Profile, Split};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, Manifest, display_title};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::notices::Jump;
use crate::project::{ExportComments, ExportText, ProjectModel};
use crate::scale;
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, Named};

/// How many lines of the text the dialog shows, plenty to check its notation
/// by without laying out a whole book.
const SHOWN_LINES: usize = 200;

/// What is copied.
#[derive(Clone, PartialEq, Eq)]
pub enum Taken {
    /// One document, without those inside it.
    Document(ItemId),
    /// Items with all that is in them, or a collection.
    All(Subject),
}

pub enum ChooserEvent {
    Picked { profile: Profile, taken: Taken, notes: CommentExport },
    /// Leave for a problem in the text.
    Show(Jump),
    Dismissed,
}

/// The text as it would be copied now.
struct Shown {
    lines: Vec<SharedString>,
    chars: usize,
    problems: Vec<(String, Option<Jump>)>,
}

pub struct Chooser {
    project: Entity<ProjectModel>,
    /// What can be copied, each with its name, first what was chosen when the
    /// dialog opened.
    scopes: Vec<(String, Taken)>,
    scope: usize,
    site: usize,
    notes: CommentExport,
    /// The documents of the scope, once read.
    parts: Option<Arc<Vec<Part>>>,
    shown: Option<Result<Shown, String>>,
    work: Task<()>,
    focus: FocusHandle,
}

impl EventEmitter<ChooserEvent> for Chooser {}

impl Focusable for Chooser {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Chooser {
    /// A dialog for one of `scopes`, of which there is at least one, set to the
    /// site copied for `last`.
    pub fn new(
        project: Entity<ProjectModel>,
        scopes: Vec<(String, Taken)>,
        last: Option<Profile>,
        cx: &mut Context<Self>,
    ) -> Self {
        let site = last.and_then(|l| Profile::ALL.iter().position(|p| *p == l)).unwrap_or(0);
        let mut this = Chooser {
            project,
            scopes,
            scope: 0,
            site,
            notes: CommentExport::Omit,
            parts: None,
            shown: None,
            work: Task::ready(()),
            focus: cx.focus_handle(),
        };
        this.read(cx);
        this
    }

    pub fn profile(&self) -> Profile {
        Profile::ALL[self.site]
    }

    /// The names of what can be copied.
    pub fn scopes(&self) -> Vec<&str> {
        self.scopes.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// The first lines of the text, once it is made.
    pub fn lines(&self) -> Option<Vec<String>> {
        let shown = self.shown.as_ref()?.as_ref().ok()?;
        Some(shown.lines.iter().map(|l| l.to_string()).collect())
    }

    pub fn choose_site(&mut self, profile: Profile, cx: &mut Context<Self>) {
        self.site = Profile::ALL.iter().position(|p| *p == profile).unwrap_or(0);
        self.make(cx);
    }

    pub fn choose_scope(&mut self, scope: usize, cx: &mut Context<Self>) {
        if scope != self.scope && scope < self.scopes.len() {
            self.scope = scope;
            self.read(cx);
        }
    }

    pub fn choose_notes(&mut self, notes: CommentExport, cx: &mut Context<Self>) {
        if notes != self.notes {
            self.notes = notes;
            self.read(cx);
        }
    }

    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = Profile::ALL.len() as isize;
        self.site = (self.site as isize + d).rem_euclid(n) as usize;
        self.make(cx);
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let taken = self.scopes[self.scope].1.clone();
        cx.emit(ChooserEvent::Picked { profile: self.profile(), taken, notes: self.notes });
    }

    /// Reads the documents of the scope, then writes them out.
    fn read(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.parts = None;
        let (taken, notes, lang) = (self.scopes[self.scope].1.clone(), self.notes, cx.lang());
        let sources = self.project.update(cx, |m, cx| sources(m, &taken, cx));
        let read = cx.background_spawn(async move { read(sources, notes, lang) });
        self.work = cx.spawn(async move |this, cx| {
            let parts = read.await;
            let _ = this.update(cx, |d: &mut Self, cx| match parts {
                Ok(parts) => {
                    d.parts = Some(Arc::new(parts));
                    d.make(cx);
                }
                Err((id, e)) => {
                    d.shown = Some(Err(read_failed(d.project.read(cx), &id, &e, lang)));
                    cx.notify();
                }
            });
        });
    }

    /// Writes the documents out for the site. The last text stays in view
    /// until the next is made.
    fn make(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(parts) = self.parts.clone() else { return };
        let manifest = self.project.read(cx).project().manifest().clone();
        let (profile, notes, lang) = (self.profile(), self.notes, cx.lang());
        let make = cx.background_spawn(async move {
            let written = convert(&parts, profile, notes, &manifest, lang);
            let lines = written.text.lines().take(SHOWN_LINES).map(|l| SharedString::from(l.to_string())).collect();
            Shown { lines, chars: written.chars, problems: written.detail }
        });
        self.work = cx.spawn(async move |this, cx| {
            let shown = make.await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.shown = Some(Ok(shown));
                cx.notify();
            });
        });
    }

    /// What the site's rules find, each with a way to it.
    fn render_check(&self, shown: &Shown, c: &Chrome, cx: &Context<Self>) -> Div {
        let lang = cx.lang();
        let line = |icon: AssetIcon, ink: Hsla, text: String| {
            div()
                .flex()
                .items_start()
                .gap_2()
                .line_height(px(24.0))
                .child(
                    div()
                        .flex_none()
                        .h(px(24.0))
                        .flex()
                        .items_center()
                        .text_color(ink)
                        .child(Icon::from(icon).size(scale::ICON)),
                )
                .child(div().flex_1().min_w_0().child(text))
        };
        if shown.problems.is_empty() {
            return line(AssetIcon::CircleCheck, c.success, lang.t("copy.no_problems"));
        }
        let problems = shown.problems.iter().enumerate().map(|(i, (text, jump))| {
            let show = jump.clone().map(|jump| {
                widgets::button(("copy-problem", i))
                    .debug_selector(move || format!("copy-problem-{i}"))
                    .ghost()
                    .h(scale::MINI)
                    .flex_none()
                    .named(lang.t("notice.show"))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChooserEvent::Show(jump.clone()))))
            });
            line(AssetIcon::TriangleAlert, c.danger, text.clone()).children(show)
        });
        div().flex().flex_col().gap_1().children(problems)
    }
}

impl Render for Chooser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let sites = Profile::ALL.map(|p| (p, lang.t(p.key()))).to_vec();
        let site = widgets::menu_choice("copy-site", sites, self.profile(), cx, |this, site, _, cx| {
            this.choose_site(site, cx)
        });
        let scopes = self.scopes.iter().enumerate().map(|(i, (name, _))| (i, name.clone())).collect();
        let scope = widgets::menu_choice("copy-scope", scopes, self.scope, cx, |this, scope, _, cx| {
            this.choose_scope(scope, cx)
        });
        let notes = CommentExport::ALL.map(|n| (n, lang.t(n.key()))).to_vec();
        let notes = widgets::menu_choice("copy-notes", notes, self.notes, cx, |this, notes, _, cx| {
            this.choose_notes(notes, cx)
        });
        let (summary, failed) = match &self.shown {
            None => (lang.t("export.reading"), false),
            Some(Err(e)) => (e.clone(), true),
            Some(Ok(shown)) => (lang.format_chars(shown.chars), false),
        };
        let shown = self.shown.as_ref().and_then(|s| s.as_ref().ok());
        let check = shown.map(|shown| {
            div()
                .debug_selector(|| "copy-check".into())
                .flex()
                .flex_col()
                .gap(px(6.0))
                .pt(px(5.0))
                .child(widgets::section_label(lang.t("copy.check"), &c))
                .child(self.render_check(shown, &c, cx))
        });
        let fields = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(widgets::named_row("copy-site-row", lang.t("copy.site"), site, &c))
            .child(widgets::named_row("copy-scope-row", lang.t("export.scope"), scope, &c))
            .child(widgets::named_row("copy-notes-row", lang.t("export.comments"), notes, &c))
            .children(check);
        let lines = shown.into_iter().flat_map(|s| &s.lines).map(|l| div().min_h(px(28.0)).child(l.clone()));
        let text = widgets::sample(&c, cx)
            .id("copy-text")
            .debug_selector(|| "copy-text".into())
            .role(Role::Group)
            .aria_label(lang.t("copy.preview"))
            .w(px(310.0))
            .flex_none()
            .h(px(320.0))
            .overflow_y_scroll()
            .children(lines);
        let title = lang.t("copy.title");
        let empty = shown.is_some_and(|s| s.lines.is_empty());
        let panel = widgets::dialog("chooser", title.clone(), widgets::DIALOG_WIDE, &c)
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| {
                // A button that has the keyboard answers Enter itself.
                if this.focus.is_focused(window) { this.copy(cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ChooserEvent::Dismissed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(ChooserEvent::Dismissed)))
            .child(widgets::header(
                &c,
                title,
                widgets::close_button("chooser-close", cx, cx.listener(|_, _, _, cx| cx.emit(ChooserEvent::Dismissed))),
                cx,
            ))
            .child(
                widgets::dialog_body("chooser-body")
                    .child(div().flex().items_start().gap(px(24.0)).child(fields).child(text)),
            )
            .child(widgets::footer(
                &c,
                summary,
                failed,
                widgets::button("chooser-cancel")
                    .debug_selector(|| "chooser-cancel".into())
                    .named(lang.t("common.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChooserEvent::Dismissed))),
                widgets::button("chooser-copy")
                    .debug_selector(|| "chooser-copy".into())
                    .primary()
                    .disabled(failed || empty)
                    .named(lang.t("copy.confirm"))
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
            ));
        widgets::centred_modal("chooser-backdrop", cx.listener(|_, _, _, cx| cx.emit(ChooserEvent::Dismissed)), panel)
    }
}

/// A document to copy, with its text and notes still to be read.
pub type Source = (ItemId, ExportText, ExportComments);

/// A document to copy, as it was read.
pub struct Part {
    pub id: ItemId,
    pub doc: Document,
    pub notes: Vec<Comment>,
}

/// The documents of what is `taken` that go out, in their order.
pub fn sources(m: &mut ProjectModel, taken: &Taken, cx: &mut Context<ProjectModel>) -> Vec<Source> {
    let texts = match taken {
        Taken::Document(id) => m.exportable([id.clone()], cx),
        Taken::All(subject) => m.export_texts_for_subject(subject, cx),
    };
    texts
        .into_iter()
        .map(|(id, text)| {
            let notes = m.export_comments(&id, cx);
            (id, text, notes)
        })
        .collect()
}

/// Reads documents, off the UI thread. The notes are read only where they are
/// asked for, so one that cannot be read holds up nothing else.
pub fn read(sources: Vec<Source>, notes: CommentExport, lang: Lang) -> Result<Vec<Part>, (ItemId, String)> {
    let mut parts = Vec::with_capacity(sources.len());
    for (id, text, comments) in sources {
        let doc = match text.read() {
            Ok(doc) => doc,
            Err(e) => return Err((id, e.message(lang))),
        };
        let notes = if notes.includes_any() { read_notes(comments, &doc, lang) } else { Ok(Vec::new()) };
        match notes {
            Ok(notes) => parts.push(Part { id, doc, notes }),
            Err(e) => return Err((id, e)),
        }
    }
    Ok(parts)
}

/// A document's notes, each at the words it is about in `doc`.
pub(crate) fn read_notes(notes: ExportComments, doc: &Document, lang: Lang) -> Result<Vec<Comment>, String> {
    match notes {
        ExportComments::Open(list) => list,
        ExportComments::File(file) => {
            let mut list = file.read_checked().map_err(|e| e.message(lang))?;
            reanchor_comments(&mut list, doc);
            Ok(list)
        }
    }
}

pub(crate) fn read_failed(m: &ProjectModel, id: &ItemId, error: &str, lang: Lang) -> String {
    let title = m.project().item(id).map(|it| display_title(it, lang)).unwrap_or_default();
    lang.t_args("export.read_failed", &[("title", &title), ("error", error)])
}

pub struct Converted {
    pub text: String,
    pub chars: usize,
    /// The first problems found, each with a link to where it is.
    pub detail: Vec<(String, Option<Jump>)>,
}

pub fn convert(
    parts: &[Part],
    profile: Profile,
    notes: CommentExport,
    manifest: &Manifest,
    lang: Lang,
) -> Converted {
    let opts = ExportOptions { comments: notes, ..manifest.export_options() };
    let (text, problems, chars) = if notes.includes_any() {
        let members: Vec<Member> = parts
            .iter()
            .map(|p| Member { title: "", parent: "", depth: 1, doc: Some(&p.doc), comments: &p.notes })
            .collect();
        let files = Files { split: Split::One, ..Files::default() };
        let file = export::export_files_in(&members, profile, &opts, &files, lang).pop();
        file.map(|f| (f.text, f.problems, f.chars)).unwrap_or_default()
    } else {
        let docs: Vec<&Document> = parts.iter().map(|p| &p.doc).collect();
        export::convert_documents(&docs, profile, &opts)
    };
    let detail =
        problems.iter().take(20).map(|p| problem_line(p, parts.get(p.doc).map(|part| &part.id), lang)).collect();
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
