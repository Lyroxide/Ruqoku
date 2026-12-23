mod publication;

pub use publication::{Format, Output, Publication};

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::component::{Disableable, IconName};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, ScrollHandle, ScrollStrategy, StatefulInteractiveElement, Styled,
    Subscription, Task, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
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
use crate::popup::{DropdownMenu, PopupMenuItem};
use crate::posting::{problem_line, problem_text, read_notes};
use crate::project::{ExportComments, ExportText};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets::{self, IconButton, Named};

/// The separator lines offered beside the free-text field, none first.
const SEPARATOR_PRESETS: [&str; 5] = ["", "＊　＊　＊", "◇　◇　◇", "＊＊＊", "――――"];

const ROW: f32 = 30.0;
/// The most rows of files shown before they scroll.
const ROWS: f32 = 5.0;
/// How wide the column of what will be written is.
const PREVIEW: f32 = 296.0;
/// A window under this height has its rows closer together.
const SHORT: f32 = 720.0;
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
        let mut files = saved.files;
        if files.template.trim().is_empty() {
            files.template = export::DEFAULT_TEMPLATE.into();
        }
        Self { scope, profile, files, opts, project }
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
                    let comments = doc.as_ref().map_or(Ok(Vec::new()), |doc| read_notes(c, doc, lang));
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

    /// Shows the file after the one shown, or the one before it. In a field
    /// the arrows are the field's.
    fn step_file(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        let Some(p) = self.preview.as_ref().filter(|_| self.focus.is_focused(window)) else { return cx.propagate() };
        let last = p.files.as_ref().map_or(0, |files| files.len()).saturating_sub(1);
        let next = self.peek.min(last).saturating_add_signed(by).min(last);
        if let Some(row) = p.rows.iter().position(|row| matches!(row, Row::File(i) if *i == next)) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.peek(next, cx);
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

    pub fn choose(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Choice)) {
        let before = self.choice.clone();
        f(&mut self.choice);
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
                Row::File(i) => {
                    let chosen = many && i == peek;
                    let ink = if chosen { c.chosen() } else { c.clone() };
                    div()
                        .id(("export-file", i))
                        .debug_selector(move || format!("export-file-{i}"))
                        .role(Role::ListBoxOption)
                        .aria_label(files[i].name.clone())
                        .aria_selected(chosen)
                        .w_full()
                        .h(px(ROW))
                        .px(px(8.0))
                        .rounded(px(widgets::CONTROL_RADIUS))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .ui_body()
                        .text_color(ink.fg)
                        .when(chosen, |d| d.bg(c.selected))
                        .when(many && !chosen, |d| d.cursor_pointer().hover(|d| d.bg(c.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| this.peek(i, cx)))
                        .child(div().min_w_0().truncate().child(files[i].name.clone()))
                        .child(div().flex_none().text_color(ink.muted).child(lang.format_chars(files[i].chars)))
                        .into_any_element()
                }
                Row::Problem(i, k) => div()
                    .h(px(ROW))
                    .pl(px(24.0))
                    .pr(px(8.0))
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
            let picker = widgets::field_select("export-collection-picker", chosen_name, None, cx);
            picker.dropdown_menu(move |mut menu, _, _| {
                for (id, name) in &cols {
                    let id_click = id.clone();
                    let w = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone()).checked(*id == selected_id).on_click(move |_, _, cx| {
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
            .flex_col()
            .gap(px(6.0))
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
        let list = uniform_list(
            "export-rows",
            rows,
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let list = div()
            .id("export-files")
            .role(Role::ListBox)
            .aria_label(lang.t("export.preview"))
            // As tall as its files, up to five, so one file leaves no hole
            // between it and the opening under it.
            .h(px((rows as f32).clamp(1.0, ROWS) * ROW))
            .flex_none()
            // A row's ground reaches past the words above it and under it.
            .mx(px(-8.0))
            .child(list);
        // The chosen file's opening as it will be written, so the
        // title, separator and notation chosen above show in the text.
        // Captioned with the file's name, so it's plain which file's text
        // this is, and the caption parts it from the list above.
        let caption = self.peeked().map(|f| lang.t_args("export.opening_of", &[("name", &f.name)]));
        let opening = self.opening().filter(|l| !l.is_empty()).map(|lines| {
            let caption = caption.unwrap_or_default();
            let lines = lines.into_iter().map(|l| div().min_h(px(28.0)).child(l));
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .pt(px(4.0))
                .child(div().flex_none().ui_small().text_color(c.muted).truncate().child(caption.clone()))
                .child(
                    widgets::sample(&c, cx)
                        .id("export-opening")
                        .debug_selector(|| "export-opening".into())
                        .role(Role::Group)
                        .aria_label(caption)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(lines),
                )
        });
        let row = |key: &'static str, control: AnyElement| widgets::named_row(key, lang.t(key), control, &c);
        let scope = self.scope_picker(cx);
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
        let titles = self.choice.files.titles.for_profile(self.choice.profile);
        let title_menu = widgets::menu_choice(
            "export-titles",
            Titles::choices(self.choice.profile).iter().map(|&t| (t, lang.t(t.key()))).collect(),
            titles,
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
        let blank = widgets::menu_choice(
            "export-blank",
            self.blank_lines.iter().map(|n| (*n, n.to_string())).collect(),
            self.choice.opts.separator_blank_lines,
            cx,
            |this, v, _, cx| this.choose(cx, |choice| choice.opts.separator_blank_lines = v),
        );
        // Settled once, for the odd site or tool that needs them, so both are
        // in one menu.
        let endings = [(false, false), (true, false), (false, true), (true, true)].map(|(crlf, bom)| {
            let encoding = if bom { lang.t("export.bom") } else { "UTF-8".into() };
            ((crlf, bom), format!("{} · {encoding}", if crlf { "CRLF" } else { "LF" }))
        });
        let endings = widgets::menu_choice(
            "export-encoding",
            endings.to_vec(),
            (self.choice.opts.crlf, self.choice.opts.bom),
            cx,
            |this, (crlf, bom), _, cx| {
                this.choose(cx, |choice| {
                    choice.opts.crlf = crlf;
                    choice.opts.bom = bom;
                })
            },
        );
        let height = window.viewport_size().height;
        let short = height < px(SHORT);
        // What a name's marks stand for is said under the field, or where
        // there is no room for that, when it is pointed at.
        let template = widgets::input(&self.template).aria_label(lang.t("export.names"));
        let hint = lang.t("export.names_hint");
        let names = if short {
            widgets::tip("export-names-field", template, hint).flex_1().min_w_0().into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(template)
                .child(div().ui_small().line_height(px(20.0)).text_color(c.muted).child(hint))
                .into_any_element()
        };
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
            crate::widgets::input(&self.separator).aria_label(lang.t("export.line")).suffix(presets).into_any_element();
        // The way back to the project's own stands beside the name, where it
        // moves nothing as it comes and goes.
        let restore = |id: &'static str, changed: bool, reset: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            changed.then(|| {
                div().absolute().top(px(4.0)).left(px(widgets::FIELD_NAME - scale::MINI.as_f32())).child(
                    widgets::mini_icon(id)
                        .on_click(cx.listener(move |this, _, window, cx| reset(this, window, cx)))
                        .icon_tip(IconName::Undo, lang.t("export.restore_separator")),
                )
            })
        };
        let blank = row("export.separator", blank).relative().children(restore(
            "export-reset-blank",
            self.choice.opts.separator_blank_lines != self.choice.project.separator_blank_lines,
            |this, _, cx| this.choose(cx, |c| c.opts.separator_blank_lines = c.project.separator_blank_lines),
        ));
        let separator_line = row("export.line", separator_line).relative().children(restore(
            "export-reset-line",
            self.choice.opts.separator_line != self.choice.project.separator_line,
            |this, window, cx| this.set_separator(this.choice.project.separator_line.clone(), window, cx),
        ));
        // What to export, then how its text is written, then how it's put
        // into files. A short window has them all in view still.
        let gap = px(if short { 3.0 } else { 9.0 });
        let group = |heading: &str| {
            div().flex().flex_col().gap(gap).pt(px(if short { 0.0 } else { 5.0 })).child(
                widgets::section_label(lang.t(heading), &c).h(px(24.0)).flex().items_center(),
            )
        };
        let show_heading = titles != Titles::Omit || self.choice.files.template.contains("{heading}");
        let (above, below) = if short { (px(8.0), px(8.0)) } else { (px(14.0), px(18.0)) };
        let options = div()
            .pl(px(20.0))
            .pr(px(12.0))
            .pt(above)
            .pb(below)
            .flex()
            .flex_col()
            .gap(gap)
            .child(row("book.format", self.format_picker(cx)))
            .child(row("export.scope", scope.into_any_element()))
            .child(
                group("export.group.text")
                    .child(row("export.profile", profile))
                    .child(row("export.titles", title_menu))
                    .when(show_heading, |d| d.child(row("export.heading", self.heading_picker(cx))))
                    .child(row("export.comments", comments))
                    .when(!titles.pixiv_pages(), |d| d.child(blank).child(separator_line)),
            )
            .child(
                group("export.group.files")
                    .child(row("export.split", split))
                    .child(row("export.names", names))
                    .child(row("export.encoding", endings)),
            );
        let options = div()
            .id("export-options")
            .debug_selector(|| "export-options".into())
            .flex_1()
            .min_w_0()
            .track_scroll(&self.options_scroll)
            .overflow_y_scroll()
            .child(options);
        let title = lang.t("cmd.export");
        let panel = widgets::dialog("export-dialog", title.clone(), widgets::DIALOG_WIDE, &c)
            // Every pixel of a short window goes to the form.
            .max_h(height - px(24.0))
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::page_key))
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| {
                // A button that has the keyboard answers Enter itself.
                if this.focus.is_focused(window) { this.confirm(cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|this, _: &ChooserUp, window, cx| this.step_file(-1, window, cx)))
            .on_action(cx.listener(|this, _: &ChooserDown, window, cx| this.step_file(1, window, cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ExportEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(ExportEvent::Cancel)))
            // The fields pass Enter on once they have taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .child(widgets::header(
                &c,
                title,
                widgets::close_button("export-close", cx, cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel))),
                cx,
            ))
            // The settings, and beside them what they make: the files and
            // the chosen one's opening, as tall as the settings, so the text
            // can be read as it will be written rather than glimpsed.
            // The column is laid over the room the settings leave, so its
            // text never makes the dialog taller than they do.
            .child(
                div().flex().min_h_0().child(options).child(
                    div().w(px(PREVIEW + 32.0)).flex_none().relative().child(
                        div()
                            .debug_selector(|| "export-preview".into())
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .pl(px(12.0))
                            .pr(px(20.0))
                            .pt(above)
                            .pb(below)
                            .child(
                                widgets::section_label(lang.t("export.preview"), &c)
                                    .flex_none()
                                    .h(px(32.0))
                                    .flex()
                                    .items_center(),
                            )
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
                    .debug_selector(|| "export-cancel".into())
                    .named(lang.t("common.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel))),
                widgets::button("export-confirm")
                    .debug_selector(|| "export-confirm".into())
                    .primary()
                    .disabled(!ready)
                    .named(lang.t("export.confirm"))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            ));
        widgets::centred_modal("export-backdrop", cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel)), panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_export_rejects_invalid_fields() {
        let saved = Preferences {
            files: Files { template: " ".into(), ..Default::default() },
            separator_blank_lines: Some(usize::MAX),
            ..Default::default()
        };
        let project = ExportOptions { separator_blank_lines: 3, ..Default::default() };
        let choice = Choice::new(Scope::Manuscript, Profile::Kakuyomu, project, saved);
        assert_eq!(choice.files.template, export::DEFAULT_TEMPLATE);
        assert_eq!(choice.opts.separator_blank_lines, 3);
    }
}
