//! "Export…" (§13.3, EX-5 to EX-9): what to write, in which profile and how
//! it is cut into files, with the files listed, counted and checked before
//! anything is written.
//!
//! The documents are read once, in the background; the files are made
//! again in the background whenever a choice changes (AR-21). Writing them
//! is the workspace's.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, Styled, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::count::CountBasis;
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::export::{self, ExportOptions, Files, Member, OutFile, Profile, Scope, Split, Titles};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::ItemId;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::notices::Jump;
use crate::posting::problem_text;
use crate::project::ExportText;
use crate::theme::chrome;

const ROW: f32 = 24.0;

/// A member of a scope, as the workspace found it (§3.4).
#[derive(Clone, Debug)]
pub struct ScopeMember {
    pub id: ItemId,
    pub title: String,
    pub parent: String,
    pub depth: usize,
    /// It has text, and "Include in export" is on (EX-6).
    pub text: bool,
}

/// What the dialog is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub scope: Scope,
    pub profile: Profile,
    pub files: Files,
    /// The stitch separator, line endings and encoding (EX-5, EX-8), with
    /// the project's conversion options.
    pub opts: ExportOptions,
}

/// What Export writes, as the dialog shows it.
#[derive(Clone)]
pub struct Pending {
    pub files: Arc<Vec<OutFile>>,
    pub profile: Profile,
    /// Every problem found, each with a link to where it is (EX-3, EX-7).
    pub detail: Vec<(String, Option<Jump>)>,
}

pub enum ExportEvent {
    /// Ask where to write these files, which the dialog showed when Export
    /// was pressed.
    Choose(Pending),
    Cancel,
}

/// The documents' texts, by item, or why one could not be read.
type Texts = HashMap<ItemId, Result<Document, String>>;

/// The files of one choice.
struct Preview {
    generation: u64,
    /// The files, or why a document could not be read.
    files: Result<Arc<Vec<OutFile>>, String>,
    rows: Vec<Row>,
    chars: usize,
    problems: usize,
}

#[derive(Clone, Copy)]
enum Row {
    File(usize),
    Problem(usize, usize),
}

pub struct ExportDialog {
    focus: FocusHandle,
    /// The members of each scope that can be chosen. A scope missing here,
    /// such as the current document with none open, is greyed out.
    scopes: Vec<(Scope, Arc<Vec<ScopeMember>>)>,
    /// None until the documents have been read.
    texts: Option<Arc<Texts>>,
    choice: Choice,
    profiles: Vec<Profile>,
    /// The blank lines offered between documents.
    blank_lines: Vec<usize>,
    template: Entity<InputState>,
    separator: Entity<InputState>,
    basis: CountBasis,
    /// Counts the choices made, so that files made with an older one are
    /// not taken for the current one.
    generation: u64,
    preview: Option<Preview>,
    making: Task<()>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ExportEvent> for ExportDialog {}

impl Focusable for ExportDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ExportDialog {
    /// A dialog over `scopes`, set to `choice`; `texts` are the documents
    /// of all of them, read here in the background.
    pub fn new(
        scopes: Vec<(Scope, Vec<ScopeMember>)>,
        texts: Vec<(ItemId, ExportText)>,
        choice: Choice,
        profiles: Vec<Profile>,
        basis: CountBasis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let template = cx.new(|cx| InputState::new(window, cx).default_value(choice.files.template.clone()));
        let separator = cx.new(|cx| {
            InputState::new(window, cx).placeholder("＊＊＊").default_value(choice.opts.separator_line.clone())
        });
        let subs = vec![
            cx.subscribe_in(&template, window, |this: &mut Self, input, ev: &InputEvent, _, cx| match ev {
                // The field reports a change also when Enter leaves its text as it was.
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    if text != this.choice.files.template {
                        this.choice.files.template = text;
                        this.changed(cx);
                    }
                }
                InputEvent::PressEnter { .. } => this.confirm(cx),
                _ => {}
            }),
            cx.subscribe_in(&separator, window, |this: &mut Self, input, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    if text != this.choice.opts.separator_line {
                        this.choice.opts.separator_line = text;
                        this.changed(cx);
                    }
                }
                InputEvent::PressEnter { .. } => this.confirm(cx),
                _ => {}
            }),
        ];
        // As many as Project settings offer.
        let mut blank_lines: Vec<usize> = (0..=5).collect();
        if !blank_lines.contains(&choice.opts.separator_blank_lines) {
            blank_lines.push(choice.opts.separator_blank_lines);
        }
        let lang = cx.lang();
        let read = cx.background_spawn(async move {
            texts.into_iter().map(|(id, t)| (id, t.read().map_err(|e| e.message(lang)))).collect::<Texts>()
        });
        let making = cx.spawn(async move |this, cx| {
            let texts = read.await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.texts = Some(Arc::new(texts));
                d.changed(cx);
            });
        });
        ExportDialog {
            focus: cx.focus_handle(),
            scopes: scopes.into_iter().map(|(s, m)| (s, Arc::new(m))).collect(),
            texts: None,
            choice,
            profiles,
            blank_lines,
            template,
            separator,
            basis,
            generation: 0,
            preview: None,
            making,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        }
    }

    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    /// The names of the files the current choice writes, once made.
    pub fn names(&self) -> Option<Vec<String>> {
        let files = self.current()?.files.as_ref().ok()?;
        Some(files.iter().map(|f| f.name.clone()).collect())
    }

    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.choice.scope != scope && self.members(scope).is_some() {
            self.choice.scope = scope;
            self.changed(cx);
        }
    }

    pub fn set_profile(&mut self, profile: Profile, cx: &mut Context<Self>) {
        if self.choice.profile != profile {
            self.choice.profile = profile;
            self.changed(cx);
        }
    }

    pub fn set_split(&mut self, split: Split, cx: &mut Context<Self>) {
        if self.choice.files.split != split {
            self.choice.files.split = split;
            self.changed(cx);
        }
    }

    pub fn set_titles(&mut self, titles: Titles, cx: &mut Context<Self>) {
        if self.choice.files.titles != titles {
            self.choice.files.titles = titles;
            self.changed(cx);
        }
    }

    pub fn set_blank_lines(&mut self, n: usize, cx: &mut Context<Self>) {
        if self.choice.opts.separator_blank_lines != n {
            self.choice.opts.separator_blank_lines = n;
            self.changed(cx);
        }
    }

    pub fn set_crlf(&mut self, crlf: bool, cx: &mut Context<Self>) {
        if self.choice.opts.crlf != crlf {
            self.choice.opts.crlf = crlf;
            self.changed(cx);
        }
    }

    pub fn set_bom(&mut self, bom: bool, cx: &mut Context<Self>) {
        if self.choice.opts.bom != bom {
            self.choice.opts.bom = bom;
            self.changed(cx);
        }
    }

    fn members(&self, scope: Scope) -> Option<&Arc<Vec<ScopeMember>>> {
        self.scopes.iter().find(|(s, _)| *s == scope).map(|(_, m)| m)
    }

    /// Why the choice cannot be exported as it is set.
    fn invalid(&self) -> Option<&'static str> {
        self.choice.files.template.trim().is_empty().then_some("export.names_empty")
    }

    /// The preview, when it was made with the current choice.
    fn current(&self) -> Option<&Preview> {
        self.preview.as_ref().filter(|p| p.generation == self.generation)
    }

    /// Makes the files again with the current choice.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.notify();
        let (Some(texts), Some(members)) = (self.texts.clone(), self.members(self.choice.scope).cloned()) else {
            return;
        };
        if self.invalid().is_some() {
            return;
        }
        let (generation, basis, choice, lang) = (self.generation, self.basis, self.choice.clone(), cx.lang());
        let make = cx.background_spawn(async move { make_files(&members, &texts, &choice, basis, lang) });
        self.making = cx.spawn(async move |this, cx| {
            let files = make.await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.preview = Some(Preview::new(generation, files));
                cx.notify();
            });
        });
    }

    /// What Export writes: the files of the current choice, once made, if
    /// there are any.
    pub fn pending(&self, cx: &App) -> Option<Pending> {
        let p = self.current()?;
        let files = p.files.as_ref().ok().filter(|f| !f.is_empty())?.clone();
        if self.invalid().is_some() {
            return None;
        }
        let lang = cx.lang();
        let members = self.members(self.choice.scope)?;
        let detail = files
            .iter()
            .flat_map(|f| &f.problems)
            .map(|pr| {
                let jump = members.get(pr.doc).map(|m| Jump { item: m.id.clone(), pos: Pos::new(pr.para, pr.off) });
                (problem_text(&pr.kind, lang), jump)
            })
            .collect();
        Some(Pending { files, profile: self.choice.profile, detail })
    }

    /// Asks where to write the files, once they are made.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.pending(cx) {
            cx.emit(ExportEvent::Choose(p));
        }
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(Preview { files: Ok(files), rows, .. }) = self.preview.as_ref() else { return Vec::new() };
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(&row) = rows.get(j) else { break };
            let el = match row {
                Row::File(i) => div()
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_sm()
                    .child(div().min_w_0().truncate().child(files[i].name.clone()))
                    .child(div().flex_none().text_xs().text_color(c.muted).child(lang.format_chars(files[i].chars))),
                Row::Problem(i, k) => div()
                    .h(px(ROW))
                    .pl(px(24.0))
                    .pr_2()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(c.danger)
                    .child(div().min_w_0().truncate().child(problem_text(&files[i].problems[k].kind, lang))),
            };
            out.push(el.into_any_element());
        }
        out
    }

    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        id: &str,
        options: impl IntoIterator<Item = (T, String, bool)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let mut d = div().flex().flex_wrap().gap_1();
        for (i, (v, label, enabled)) in options.into_iter().enumerate() {
            let on = on.clone();
            let sel = v == current;
            d = d.child(
                Button::new(SharedString::from(format!("{id}-{i}")))
                    .xsmall()
                    .label(label)
                    .selected(sel)
                    .disabled(!enabled)
                    .when(!sel, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| on(this, v, cx))),
            );
        }
        d.into_any_element()
    }
}

impl Preview {
    fn new(generation: u64, files: Result<Vec<OutFile>, String>) -> Preview {
        let mut rows = Vec::new();
        let (mut chars, mut problems) = (0, 0);
        if let Ok(files) = &files {
            for (i, f) in files.iter().enumerate() {
                rows.push(Row::File(i));
                rows.extend((0..f.problems.len()).map(|k| Row::Problem(i, k)));
                chars += f.chars;
                problems += f.problems.len();
            }
        }
        Preview { generation, files: files.map(Arc::new), rows, chars, problems }
    }
}

/// The files of a scope with one choice. A document that could not be read
/// fails the whole: a partial manuscript must not pass for a complete one.
fn make_files(
    members: &[ScopeMember],
    texts: &Texts,
    choice: &Choice,
    basis: CountBasis,
    lang: Lang,
) -> Result<Vec<OutFile>, String> {
    let mut docs = Vec::with_capacity(members.len());
    for m in members {
        docs.push(match texts.get(&m.id).filter(|_| m.text) {
            Some(Ok(d)) => Some(d),
            Some(Err(e)) => {
                return Err(lang.t_args("export.read_failed", &[("title", &m.title), ("error", e)]));
            }
            None => None,
        });
    }
    let members: Vec<Member> = members
        .iter()
        .zip(docs)
        .map(|(m, doc)| Member { title: &m.title, parent: &m.parent, depth: m.depth, doc })
        .collect();
    Ok(export::export_files(&members, choice.profile, &choice.opts, &choice.files, basis))
}

impl Render for ExportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let invalid = self.invalid();
        let ready = self.pending(cx).is_some();
        // While a new choice is made, the last counts stay.
        let shown = self.current().or(self.preview.as_ref());
        let (summary, error) = match (invalid, shown) {
            (Some(k), _) => (lang.t(k), true),
            (None, None) => (lang.t("export.reading"), false),
            (None, Some(Preview { files: Err(e), .. })) => (e.clone(), true),
            (None, Some(Preview { files: Ok(f), .. })) if f.is_empty() => (lang.t("export.nothing"), false),
            (None, Some(p)) => {
                let n = p.files.as_ref().map_or(0, |f| f.len());
                let mut s = lang.t_args(
                    "export.summary",
                    &[("n", &i18n::format_int(n)), ("chars", &lang.format_chars(p.chars))],
                );
                if p.problems > 0 {
                    s.push_str(" · ");
                    s.push_str(&lang.t_args("export.problems", &[("n", &i18n::format_int(p.problems))]));
                }
                (s, false)
            }
        };
        let rows = self.preview.as_ref().map_or(0, |p| p.rows.len());
        let list = uniform_list("export-rows", rows, cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)))
            .track_scroll(&self.scroll)
            .h(px(220.0))
            .py_1();
        let label = |key: &str| div().w(px(130.0)).flex_none().text_sm().text_color(c.muted).child(lang.t(key));
        let row = |key: &str, content: AnyElement| div().flex().items_start().gap_2().child(label(key)).child(content);
        let scope = self.choices(
            "export-scope",
            Scope::ALL.map(|s| (s, lang.t(s.key()), self.members(s).is_some())),
            self.choice.scope,
            cx,
            |this, v, cx| this.set_scope(v, cx),
        );
        // The project's posting sites come first (EX-16).
        let profiles: Vec<(Profile, String, bool)> = self.profiles.iter().map(|p| (*p, lang.t(p.key()), true)).collect();
        let profile = self.choices("export-profile", profiles, self.choice.profile, cx, |this, v, cx| this.set_profile(v, cx));
        let split = self.choices(
            "export-split",
            Split::ALL.map(|s| (s, lang.t(s.key()), true)),
            self.choice.files.split,
            cx,
            |this, v, cx| this.set_split(v, cx),
        );
        let titles = self.choices(
            "export-titles",
            Titles::ALL.map(|t| (t, lang.t(t.key()), true)),
            self.choice.files.titles,
            cx,
            |this, v, cx| this.set_titles(v, cx),
        );
        let blank = self.choices(
            "export-blank",
            self.blank_lines.iter().map(|n| (*n, n.to_string(), true)).collect::<Vec<_>>(),
            self.choice.opts.separator_blank_lines,
            cx,
            |this, v, cx| this.set_blank_lines(v, cx),
        );
        let endings = self.choices(
            "export-endings",
            [(false, "LF".to_string(), true), (true, "CRLF".to_string(), true)],
            self.choice.opts.crlf,
            cx,
            |this, v, cx| this.set_crlf(v, cx),
        );
        let encoding = self.choices(
            "export-encoding",
            [(false, "UTF-8".to_string(), true), (true, lang.t("export.bom"), true)],
            self.choice.opts.bom,
            cx,
            |this, v, cx| this.set_bom(v, cx),
        );
        let names = div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_1()
            .child(Input::new(&self.template).small())
            .child(div().text_xs().text_color(c.muted).child(lang.t("export.names_hint")))
            .into_any_element();
        let separator = div()
            .flex_1()
            .flex()
            .items_center()
            .gap_2()
            .child(div().text_xs().text_color(c.muted).child(lang.t("export.blank_lines")))
            .child(blank)
            .child(div().text_xs().text_color(c.muted).child(lang.t("export.line")))
            .child(div().flex_1().child(Input::new(&self.separator).small()))
            .into_any_element();
        let options = div()
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(row("export.scope", scope))
            .child(row("export.profile", profile))
            .child(row("export.split", split))
            .child(row("export.names", names))
            .child(row("export.titles", titles))
            .child(row("export.separator", separator))
            .child(row("export.line_endings", endings))
            .child(row("export.encoding", encoding));
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ExportEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(ExportEvent::Cancel)))
            // The fields pass Enter on once they have taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .occlude()
            .w(px(680.0))
            .max_w(gpui_kit::relative(0.9))
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(c.border)
                    .text_sm()
                    .child(lang.t("cmd.export")),
            )
            .child(options)
            .child(div().border_t_1().border_color(c.border).child(list))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(c.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(if error { c.danger } else { c.muted })
                            .child(summary),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("export-cancel")
                                    .small()
                                    .label(lang.t("common.cancel"))
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel))),
                            )
                            .child(
                                Button::new("export-confirm")
                                    .primary()
                                    .small()
                                    .disabled(!ready)
                                    .label(lang.t("export.confirm"))
                                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                            ),
                    ),
            );
        // Clicking outside cancels.
        let backdrop = div()
            .id("export-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui_kit::black().opacity(0.2))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel)));
        div()
            .absolute()
            .inset_0()
            .child(backdrop)
            .child(div().absolute().top(px(40.0)).left_0().right_0().flex().justify_center().child(panel))
    }
}
