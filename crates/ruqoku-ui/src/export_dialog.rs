mod publication;

pub use publication::{Format, Output, Publication};

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Task,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::comments::Comment;
use ruqoku_core::doc::Document;
use ruqoku_core::export::{
    self, CommentExport, ExportOptions, Files, Heading, Member, OutFile, Preferences, Profile, Scope, Split, Titles,
};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::ItemId;
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::notices::Jump;
use crate::posting::{problem_line, problem_text};
use crate::project::{ExportComments, ExportText};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton};

/// The separator lines offered beside the free-text field, none first.
const SEPARATOR_PRESETS: [&str; 5] = ["", "＊　＊　＊", "◇　◇　◇", "＊＊＊", "――――"];

/// The width of a row's label: room for 「ファイルの分け方」 and for
/// "Blank lines between", with a gap after either.
const LABEL_W: gpui_kit::Pixels = px(144.0);
const ROW: f32 = 24.0;
/// How many lines of the chosen file the preview shows of its opening.
const OPENING_LINES: usize = 40;

#[derive(Clone, Debug)]
pub struct ScopeMember {
    pub id: ItemId,
    pub title: String,
    pub parent: String,
    pub depth: usize,
    pub exportable_text: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub scope: Scope,
    pub profile: Profile,
    pub files: Files,
    pub opts: ExportOptions,
    project: ExportOptions,
}

impl Choice {
    pub(crate) fn new(scope: Scope, profile: Profile, project: ExportOptions, saved: Preferences) -> Self {
        let mut opts = project.clone();
        opts.crlf = saved.crlf;
        opts.bom = saved.bom;
        if let Some(n) = saved.separator_blank_lines.filter(|&n| n <= 5) {
            opts.separator_blank_lines = n;
        }
        if let Some(line) = saved.separator_line {
            opts.separator_line = line;
        }
        let mut choice = Self { scope, profile, files: saved.files, opts, project };
        if choice.files.template.trim().is_empty() {
            choice.files.template = export::DEFAULT_TEMPLATE.into();
        }
        choice.check_titles();
        choice
    }

    fn check_titles(&mut self) {
        if !Titles::choices(self.profile).contains(&self.files.titles) {
            self.files.titles = Titles::Omit;
        }
    }

    pub(crate) fn preferences(&self, previous: Option<&Preferences>) -> Preferences {
        let mut files = self.files.clone();
        if files.template.trim().is_empty() {
            files.template = previous
                .map(|p| p.files.template.as_str())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or(export::DEFAULT_TEMPLATE)
                .into();
        }
        let opts = &self.opts;
        Preferences {
            files,
            separator_blank_lines: (opts.separator_blank_lines != self.project.separator_blank_lines)
                .then_some(opts.separator_blank_lines),
            separator_line: (opts.separator_line != self.project.separator_line).then(|| opts.separator_line.clone()),
            crlf: opts.crlf,
            bom: opts.bom,
        }
    }
}

#[derive(Clone)]
pub struct Pending {
    pub output: Output,
    pub detail: Vec<(String, Option<Jump>)>,
}

pub enum ExportEvent {
    Choose(Pending),
    Cancel,
}

type Texts = HashMap<ItemId, (Result<Document, String>, Result<Vec<Comment>, String>)>;

struct Preview {
    generation: u64,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeTab {
    Manuscript,
    Selection,
    Document,
    Collection,
}

pub struct ExportDialog {
    focus: FocusHandle,
    scopes: Vec<(Scope, Arc<Vec<ScopeMember>>)>,
    collections: Vec<(String, String)>,
    last_collection: Option<String>,
    texts: Option<Arc<Texts>>,
    choice: Choice,
    blank_lines: Vec<usize>,
    template: Entity<InputState>,
    separator: Entity<InputState>,
    generation: u64,
    preview: Option<Preview>,
    publication: Publication,
    making: Task<()>,
    scroll: UniformListScrollHandle,
    options_scroll: ScrollHandle,
    /// Whether the line endings and encoding are shown rather than summed up.
    more: bool,
    /// The file whose opening the preview shows.
    peek: usize,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ExportEvent> for ExportDialog {}

impl Focusable for ExportDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ExportDialog {
    pub fn new(
        scopes: Vec<(Scope, Vec<ScopeMember>)>,
        collections: Vec<(String, String)>,
        texts: Vec<(ItemId, ExportText, ExportComments)>,
        choice: Choice,
        publication: Publication,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let template = cx.new(|cx| InputState::new(window, cx).default_value(choice.files.template.clone()));
        // Empty writes no line, so it reads "none" as the target's unset
        // limit does, not an example that looks like a value.
        let none = cx.lang().t("meta.none");
        let separator = cx.new(|cx| {
            InputState::new(window, cx).placeholder(none).default_value(choice.opts.separator_line.clone())
        });
        let subs = vec![
            cx.subscribe_in(&template, window, |this: &mut Self, input, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    this.choose(cx, |c| c.files.template = text);
                }
                InputEvent::PressEnter { .. } => this.confirm(cx),
                _ => {}
            }),
            cx.subscribe_in(&separator, window, |this: &mut Self, input, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    this.choose(cx, |c| c.opts.separator_line = text);
                }
                InputEvent::PressEnter { .. } => this.confirm(cx),
                _ => {}
            }),
        ];
        let mut blank_lines: Vec<usize> = (0..=5).collect();
        if !blank_lines.contains(&choice.project.separator_blank_lines) {
            blank_lines.push(choice.project.separator_blank_lines);
        }
        let lang = cx.lang();
        let read = cx.background_spawn(async move {
            texts
                .into_iter()
                .map(|(id, t, c)| {
                    let doc = t.read().map_err(|e| e.message(lang));
                    let comments = match c {
                        ExportComments::Open(list) => list,
                        ExportComments::File(file) => file.read_checked().map_err(|e| e.message(lang)).map(|mut list| {
                            if let Ok(doc) = &doc {
                                ruqoku_core::comments::reanchor_comments(&mut list, doc);
                            }
                            list
                        }),
                    };
                    (id, (doc, comments))
                })
                .collect::<Texts>()
        });
        let making = cx.spawn(async move |this, cx| {
            let texts = read.await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.texts = Some(Arc::new(texts));
                d.changed(cx);
            });
        });
        let last_collection = choice
            .scope
            .collection_id()
            .map(str::to_string)
            .or_else(|| collections.first().map(|(id, _)| id.clone()));
        ExportDialog {
            focus: cx.focus_handle(),
            scopes: scopes.into_iter().map(|(s, m)| (s, Arc::new(m))).collect(),
            collections,
            last_collection,
            texts: None,
            choice,
            blank_lines,
            template,
            separator,
            generation: 0,
            preview: None,
            publication,
            making,
            scroll: UniformListScrollHandle::new(),
            options_scroll: ScrollHandle::new(),
            more: false,
            peek: 0,
            _subs: subs,
        }
    }

    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    /// The names of the files the current choice writes, once made.
    pub fn names(&self) -> Option<Vec<String>> {
        if self.publication.format != Format::Text {
            return Some(self.publication.ready()?.names());
        }
        let files = self.current()?.files.as_ref().ok()?;
        Some(files.iter().map(|f| f.name.clone()).collect())
    }

    /// Shows the opening of file `i` in the preview.
    pub fn peek(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.peek != i {
            self.peek = i;
            cx.notify();
        }
    }

    /// The first lines of the file the preview shows, as they will be
    /// written, once the files are made.
    pub fn opening(&self) -> Option<Vec<String>> {
        Some(opening_lines(&self.peeked()?.text))
    }

    /// The file the preview shows the opening of, once the files are made.
    fn peeked(&self) -> Option<&OutFile> {
        let files = self.preview.as_ref()?.files.as_ref().ok()?;
        files.get(self.peek).or_else(|| files.first())
    }

    /// The opening's box: its lines as they will be written, as many as
    /// the preview's column has room for, fading out at the foot.
    fn render_opening(&self, lines: Vec<String>, c: &Chrome) -> Div {
        div()
            .flex_1()
            .min_h(px(21.0 * 4.0))
            .flex()
            .flex_col()
            .px_3()
            .py_2()
            .rounded(px(6.0))
            .border_1()
            .border_color(c.border)
            .bg(c.bg)
            .ui_body()
            .text_color(c.fg)
            // Lines wrap as they would on a page, so a paragraph's
            // breaks and ruby past the box's width can be checked.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .line_height(px(21.0))
                    .children(lines.into_iter().map(|l| div().min_h(px(21.0)).child(l)))
                    // The last lines fade into the box, so the text reads
                    // as going on past it rather than cut off; the fade is
                    // whole before the foot, so no line shows sliced by it.
                    .child(div().absolute().left_0().right_0().bottom_0().h(px(56.0)).bg(
                        gpui_kit::linear_gradient(
                            180.0,
                            gpui_kit::linear_color_stop(c.bg.opacity(0.0), 0.0),
                            gpui_kit::linear_color_stop(c.bg, 0.7),
                        ),
                    )),
            )
    }

    pub fn choose(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Choice)) {
        let before = self.choice.clone();
        f(&mut self.choice);
        self.choice.check_titles();
        if self.choice != before {
            self.changed(cx);
        }
    }

    fn set_separator(&mut self, line: String, window: &mut Window, cx: &mut Context<Self>) {
        self.separator.update(cx, |s, cx| s.set_value(line.clone(), window, cx));
        self.choose(cx, |c| c.opts.separator_line = line);
    }

    pub fn collections(&self) -> &[(String, String)] {
        &self.collections
    }

    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.members(&scope).is_some() {
            if let Some(id) = scope.collection_id() {
                self.last_collection = Some(id.to_string());
            }
            self.choose(cx, |c| c.scope = scope);
        }
    }

    fn members(&self, scope: &Scope) -> Option<&Arc<Vec<ScopeMember>>> {
        self.scopes.iter().find(|(s, _)| s == scope).map(|(_, m)| m)
    }

    fn invalid(&self) -> Option<&'static str> {
        self.choice.files.template.trim().is_empty().then_some("export.names_empty")
    }

    fn current(&self) -> Option<&Preview> {
        self.preview.as_ref().filter(|p| p.generation == self.generation)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.notify();
        let (Some(texts), Some(members)) = (self.texts.clone(), self.members(&self.choice.scope).cloned()) else {
            return;
        };
        if self.publication.format != Format::Text {
            self.compose(texts, members, cx);
            return;
        }
        if self.invalid().is_some() {
            return;
        }
        let (generation, choice, lang) = (self.generation, self.choice.clone(), cx.lang());
        let make = cx.background_spawn(async move { make_files(&members, &texts, &choice, lang) });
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
        if self.publication.format != Format::Text {
            return Some(Pending { output: self.publication.ready()?.clone(), detail: Vec::new() });
        }
        let p = self.current()?;
        let files = p.files.as_ref().ok().filter(|f| !f.is_empty())?.clone();
        let lang = cx.lang();
        let members = self.members(&self.choice.scope)?;
        let detail = files
            .iter()
            .flat_map(|f| &f.problems)
            .map(|pr| problem_line(pr, members.get(pr.doc).map(|m| &m.id), lang))
            .collect();
        Some(Pending { output: Output::Text(files, self.choice.profile), detail })
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.pending(cx) {
            cx.emit(ExportEvent::Choose(p));
        }
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(Preview { files: Ok(files), rows, .. }) = self.preview.as_ref() else { return Vec::new() };
        let peek = self.peek.min(files.len().saturating_sub(1));
        let many = files.len() > 1;
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(&row) = rows.get(j) else { break };
            let el = match row {
                // With several files, choosing one shows its opening below.
                Row::File(i) => div()
                    .id(("export-file", i))
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .ui_body()
                    .when(many && i == peek, |d| d.bg(c.selected))
                    .when(many && i != peek, |d| d.cursor_pointer().hover(|d| d.bg(c.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.peek(i, cx)))
                    .child(div().min_w_0().truncate().child(files[i].name.clone()))
                    .child(div().flex_none().ui_small().text_color(c.muted).child(lang.format_chars(files[i].chars)))
                    .into_any_element(),
                Row::Problem(i, k) => div()
                    .h(px(ROW))
                    .pl(px(24.0))
                    .pr_2()
                    .flex()
                    .items_center()
                    .ui_small()
                    .text_color(c.danger)
                    .child(div().min_w_0().truncate().child(problem_text(&files[i].problems[k].kind, lang)))
                    .into_any_element(),
            };
            out.push(el);
        }
        out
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

/// The first lines of `text`, blank ones kept, as the preview shows them.
fn opening_lines(text: &str) -> Vec<String> {
    text.lines().take(OPENING_LINES).map(|l| l.trim_end_matches('\r').to_string()).collect()
}

fn make_files(members: &[ScopeMember], texts: &Texts, choice: &Choice, lang: Lang) -> Result<Vec<OutFile>, String> {
    let mut docs = Vec::with_capacity(members.len());
    for m in members {
        docs.push(match texts.get(&m.id).filter(|_| m.exportable_text) {
            Some((Ok(d), comments)) => (Some(d), comments.as_deref().unwrap_or_default()),
            Some((Err(e), _)) => {
                return Err(lang.t_args("export.read_failed", &[("title", &m.title), ("error", e)]));
            }
            None => (None, &[][..]),
        });
    }
    let members: Vec<Member> = members
        .iter()
        .zip(docs)
        .map(|(m, (doc, comments))| Member { title: &m.title, parent: &m.parent, depth: m.depth, doc, comments })
        .collect();
    Ok(export::export_files_in(&members, choice.profile, &choice.opts, &choice.files, lang))
}

impl ExportDialog {
    fn heading_picker(&self, cx: &Context<Self>) -> AnyElement {
        widgets::menu_choice(
            "export-heading",
            Heading::ALL.map(|h| (h, cx.lang().t(h.key()))).to_vec(),
            self.choice.files.heading,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.files.heading = v),
        )
    }

    fn scope_picker(&self, cx: &Context<Self>) -> Div {
        let lang = cx.lang();
        let current_tab = match &self.choice.scope {
            Scope::Manuscript => ScopeTab::Manuscript,
            Scope::Selection => ScopeTab::Selection,
            Scope::Document => ScopeTab::Document,
            Scope::Collection(_) => ScopeTab::Collection,
        };
        let mut scope_options = vec![
            (
                ScopeTab::Manuscript,
                lang.t(Scope::Manuscript.key()),
                self.members(&Scope::Manuscript).is_some(),
            ),
            (
                ScopeTab::Selection,
                lang.t(Scope::Selection.key()),
                self.members(&Scope::Selection).is_some(),
            ),
            (
                ScopeTab::Document,
                lang.t(Scope::Document.key()),
                self.members(&Scope::Document).is_some(),
            ),
        ];
        if !self.collections.is_empty() {
            scope_options.push((ScopeTab::Collection, lang.t("export.scope.collection"), true));
        }
        let scope_buttons = widgets::wide_choices("export-scope", scope_options, current_tab, cx, |this, tab, _, cx| {
            let next = match tab {
                ScopeTab::Manuscript => Scope::Manuscript,
                ScopeTab::Selection => Scope::Selection,
                ScopeTab::Document => Scope::Document,
                ScopeTab::Collection => {
                    let Some(id) = this
                        .last_collection
                        .clone()
                        .or_else(|| this.collections.first().map(|(id, _)| id.clone()))
                    else {
                        return;
                    };
                    Scope::Collection(id)
                }
            };
            this.set_scope(next, cx);
        });
        let collection_picker = self.choice.scope.collection_id().map(|selected_id| {
            let selected_id = selected_id.to_string();
            let chosen_name = self
                .collections
                .iter()
                .find(|(id, _)| *id == selected_id)
                .map(|(_, name)| name.clone())
                .unwrap_or_default();
            let cols = self.collections.clone();
            let weak = cx.entity().downgrade();
            widgets::button("export-collection-picker")
                .small()
                .label(chosen_name)
                .icon(IconName::ChevronDown)
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, name) in &cols {
                        let id_click = id.clone();
                        let w = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(name.clone())
                                .checked(*id == selected_id)
                                .on_click(move |_, _, cx| {
                                    let _ = w.update(cx, |d, cx| d.set_scope(Scope::Collection(id_click.clone()), cx));
                                }),
                        );
                    }
                    menu
                })
        });
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(scope_buttons)
            .children(collection_picker)
    }
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.publication.format != Format::Text {
            return self.render_publication(window, cx);
        }
        let lang = cx.lang();
        let c = chrome(cx);
        let invalid = self.invalid();
        let ready = self.pending(cx).is_some();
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
            // As tall as its files, up to five, so one file leaves no hole
            // between it and the opening under it.
            .h(px((rows as f32 * ROW).clamp(ROW, ROW * 5.0)));
        // The chosen file's opening as it will be written, so the
        // title, separator and notation chosen above show in the text.
        // Captioned with the file's name, so it's plain which file's text
        // this is, and the caption parts it from the list above.
        let caption = self.peeked().map(|f| lang.t_args("export.opening_of", &[("name", &f.name)]));
        let opening = self.opening().filter(|l| !l.is_empty()).map(|lines| {
            let caption = caption.unwrap_or_default();
            div()
                .id("export-opening")
                .role(Role::Group)
                .aria_label(caption.clone())
                .mx_2()
                .mt_1()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_1()
                // The heading's, the file names' and the box's left edge,
                // one line down the column; a row's highlight reaches past it.
                .child(div().ui_small().text_color(widgets::label_ink(&c)).truncate().child(caption))
                .child(self.render_opening(lines, &c))
        });
        // A label is as tall as its row's control, so the two share a
        // centre line, and stays level with the control's first row where
        // the control is taller.
        let label = |key: &str| {
            div()
                .w(LABEL_W)
                .h(scale::CONTROL)
                .flex_none()
                .flex()
                .items_center()
                .ui_body()
                .text_color(widgets::label_ink(&c))
                .child(lang.t(key))
        };
        let row = |key: &'static str, content: AnyElement| {
            div()
                .id(key)
                .debug_selector(move || key.into())
                .role(Role::Group)
                .aria_label(lang.t(key))
                .flex()
                .items_start()
                .gap_2()
                .child(label(key))
                .child(content)
        };
        let scope = self.scope_picker(cx);
        // Long names, and profiles a project may add to, go in menus rather
        // than in segments that would wrap.
        let menu = |b: AnyElement| div().flex_1().min_w_0().child(b).into_any_element();
        // The line endings and the encoding, in the disclosure, are set in
        // controls sized to their short values.
        let short = |b: AnyElement| div().w(px(176.0)).flex_none().child(b).into_any_element();
        let profiles = Profile::ALL.map(|p| (p, lang.t(p.key()))).to_vec();
        let profile = widgets::menu_choice("export-profile", profiles, self.choice.profile, cx, |this, v, _, cx| {
            this.choose(cx, |choice| choice.profile = v)
        });
        let split = widgets::menu_choice(
            "export-split",
            Split::ALL.map(|s| (s, lang.t(s.key()))).to_vec(),
            self.choice.files.split,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.files.split = v),
        );
        let titles = widgets::menu_choice(
            "export-titles",
            Titles::choices(self.choice.profile).iter().map(|&t| (t, lang.t(t.key()))).collect(),
            self.choice.files.titles,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.files.titles = v),
        );
        let comments = widgets::menu_choice(
            "export-comments",
            CommentExport::ALL.map(|c| (c, lang.t(c.key()))).to_vec(),
            self.choice.opts.comments,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.opts.comments = v),
        );
        // A count and two encodings are settled once and seldom revisited:
        // menus like the fields around them, so the scope above is the one
        // choice laid out in full.
        let blank = widgets::menu_choice(
            "export-blank",
            self.blank_lines.iter().map(|n| (*n, n.to_string())).collect(),
            self.choice.opts.separator_blank_lines,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.opts.separator_blank_lines = v),
        );
        let endings_options = vec![(false, "LF".to_string()), (true, "CRLF".to_string())];
        let encoding_options = vec![(false, "UTF-8".to_string()), (true, lang.t("export.bom"))];
        let pick = |options: &[(bool, String)], v: bool| {
            options.iter().find(|(k, _)| *k == v).map(|(_, l)| l.clone()).unwrap_or_default()
        };
        let written_as = format!(
            "{} · {}",
            pick(&endings_options, self.choice.opts.crlf),
            pick(&encoding_options, self.choice.opts.bom)
        );
        let endings = widgets::menu_choice(
            "export-endings",
            endings_options,
            self.choice.opts.crlf,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.opts.crlf = v),
        );
        let encoding = widgets::menu_choice(
            "export-encoding",
            encoding_options,
            self.choice.opts.bom,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.opts.bom = v),
        );
        let names = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(Input::new(&self.template).small().aria_label(lang.t("export.names")))
            .child(div().ui_small().text_color(c.muted).child(lang.t("export.names_hint")));
        // The blank lines and the line between documents are two decisions,
        // each on its own row, their controls flush with the fields above.
        // Free text, with the common lines a chevron away, so the
        // row offers choices as the dropdowns around it do.
        let current_line = self.choice.opts.separator_line.clone();
        let none_label = lang.t("meta.none");
        let weak = cx.entity().downgrade();
        let presets_tip = lang.t("export.line_presets");
        let presets = widgets::tip(
            "export-line-presets",
            widgets::button("export-line-presets")
                .ghost()
                .small()
                // As wide as its chevron, so the chevron stands where the
                // dropdowns' carets above it do.
                .px_0()
                .w(px(14.0))
                .icon(IconName::ChevronDown)
                .accessibility_label(presets_tip.clone())
                .dropdown_menu(move |mut menu, _, _| {
                    for line in SEPARATOR_PRESETS {
                        let label = if line.is_empty() { none_label.clone() } else { line.to_string() };
                        let w = weak.clone();
                        menu = menu.item(PopupMenuItem::new(label).checked(current_line == line).on_click(
                            move |_, window, cx| {
                                let _ = w.update(cx, |this, cx| this.set_separator(line.to_owned(), window, cx));
                            },
                        ));
                    }
                    menu
                }),
            presets_tip,
        );
        let separator_line =
            Input::new(&self.separator).small().aria_label(lang.t("export.line")).suffix(presets).into_any_element();
        let separator_field = |id, control, changed, reset: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .when(changed, |d| {
                    d.child(
                        widgets::bar_icon(id)
                            .on_click(cx.listener(move |this, _, window, cx| reset(this, window, cx)))
                            .icon_tip(IconName::Undo, lang.t("export.restore_separator")),
                    )
                })
                .child(menu(control))
                .into_any_element()
        };
        let blank = separator_field(
            "export-reset-blank",
            blank,
            self.choice.opts.separator_blank_lines != self.choice.project.separator_blank_lines,
            |this, _, cx| this.choose(cx, |c| c.opts.separator_blank_lines = c.project.separator_blank_lines),
        );
        let separator_line = separator_field(
            "export-reset-line",
            separator_line,
            self.choice.opts.separator_line != self.choice.project.separator_line,
            |this, window, cx| this.set_separator(this.choice.project.separator_line.clone(), window, cx),
        );
        // Line endings and encoding are for the odd site or tool that needs
        // them: folded under the file fields with what they are set to.
        let more = self.more;
        // In the labels' column, as a heading over the rows it opens: its
        // chevron on the labels' edge, the button's own inset drawn back.
        let disclosure = div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(28.0))
            .ml(px(-11.0))
            .child(
                widgets::button("export-more")
                    .debug_selector(|| "export-more".into())
                    .ghost()
                    .small()
                    .icon(if more { IconName::ChevronDown } else { IconName::ChevronRight })
                    .label(lang.t("export.more"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.more = !this.more;
                        if this.more {
                            this.options_scroll.scroll_to_bottom();
                        }
                        cx.notify();
                    })),
            )
            .when(!more, |d| d.child(div().ui_body().text_color(c.muted).child(written_as)));
        // What to export, then how its text is written, then how it's put
        // into files: three groups under hairlines rather than one long stack.
        // Leave room for the heading menu and both encoding rows on short screens.
        let height = window.viewport_size().height;
        let gap = if height < px(680.) { px(4.) } else if height < px(800.) { px(8.) } else { px(12.) };
        let group = |heading: &str| {
            div()
                .flex()
                .flex_col()
                .gap(gap)
                .pt(gap)
                .border_t_1()
                .border_color(c.border)
                .child(widgets::section_label(lang.t(heading), &c))
        };
        let show_heading = self.choice.files.titles != Titles::Omit || self.choice.files.template.contains("{heading}");
        let options = div()
            .px_4()
            .py(gap)
            .flex()
            .flex_col()
            .gap(gap)
            .child(row("book.format", self.format_picker(cx)))
            .child(row("export.scope", scope.into_any_element()))
            .child(
                group("export.group.text")
                    .child(row("export.profile", menu(profile)))
                    .child(row("export.titles", menu(titles)))
                    .when(show_heading, |d| d.child(row("export.heading", menu(self.heading_picker(cx)))))
                    .child(row("export.comments", menu(comments)))
                    .when(!self.choice.files.titles.pixiv_pages(), |d| {
                        d.child(row("export.separator", blank)).child(row("export.line", separator_line))
                    }),
            )
            .child(
                group("export.group.files")
                    .child(row("export.split", menu(split)))
                    .child(row("export.names", names.into_any_element()))
                    .child(disclosure)
                    .when(more, |d| {
                        d.child(row("export.line_endings", short(endings)))
                            .child(row("export.encoding", short(encoding)))
                    }),
            );
        let options = div()
            .id("export-options")
            .debug_selector(|| "export-options".into())
            .w(px(600.0))
            .flex_none()
            .track_scroll(&self.options_scroll)
            .overflow_y_scroll()
            .child(options);
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::page_key))
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ExportEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(ExportEvent::Cancel)))
            // The fields pass Enter on once they have taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .occlude()
            .w(px(1000.0))
            .max_w(gpui_kit::relative(0.9))
            .max_h(height - px(24.0))
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .child(widgets::header(
                &c,
                lang.t("cmd.export"),
                widgets::close_button("export-close", cx, cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel))),
            ))
            // The settings, and beside them what they make: the files and
            // the chosen one's opening, as tall as the settings, so the text
            // can be read as it will be written rather than glimpsed.
            // The column is laid over the room the settings leave, so its
            // text never makes the dialog taller than they do.
            .child(
                div().flex().min_h_0().child(options).child(
                    div().flex_1().min_w_0().relative().border_l_1().border_color(c.border).bg(c.sidebar).child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .px_2()
                            .pt_3()
                            .pb_3()
                            .child(widgets::section_label(lang.t("export.preview"), &c).px_2().pb_1())
                            .child(list)
                            .children(opening),
                    ),
                ),
            )
            .child(widgets::footer(
                &c,
                summary,
                error,
                widgets::button("export-cancel")
                    .label(lang.t("common.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel))),
                widgets::button("export-confirm")
                    .primary()
                    .disabled(!ready)
                    .label(lang.t("export.confirm"))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            ));
        widgets::centred_modal("export-backdrop", cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel)), panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_choices_follow_the_shared_profile_and_reject_invalid_fields() {
        let saved = Preferences {
            files: Files { titles: Titles::PixivDocuments, template: " ".into(), ..Default::default() },
            separator_blank_lines: Some(usize::MAX),
            ..Default::default()
        };
        let project = ExportOptions { separator_blank_lines: 3, ..Default::default() };
        let restore = |profile| Choice::new(Scope::Manuscript, profile, project.clone(), saved.clone());
        assert_eq!(restore(Profile::Pixiv).files.titles, Titles::PixivDocuments);
        let choice = restore(Profile::Kakuyomu);
        assert_eq!(choice.files.titles, Titles::Omit);
        assert_eq!(choice.files.template, export::DEFAULT_TEMPLATE);
        assert_eq!(choice.opts.separator_blank_lines, 3);
    }
}
