//! "Import text files…" (§13.5, EX-10 to EX-12, EX-14): where the text
//! comes from, how it is read and where files are cut, with the documents
//! each file would become listed before anything is made.
//!
//! The files are read and decoded once, in the background; the documents
//! are read again in the background whenever a choice changes (AR-21).

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, Styled, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::count::{self, CountBasis};
use ruqoku_core::i18n;
use ruqoku_core::import::{self, Choice, Encoding, Imported, Source, Split};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::theme::chrome;

const ROW: f32 = 24.0;

/// A file chosen for import, as read from disk.
struct File {
    /// Its name, as messages give it.
    name: String,
    /// The title of its first document: the name without its extension (EX-10).
    title: String,
    read: Result<(Arc<str>, Encoding), String>,
}

/// What a file becomes with the current choice.
type Outcome = Result<Vec<(Imported, usize)>, String>;

/// The documents every file becomes, read with one choice.
struct Preview {
    generation: u64,
    files: Vec<Outcome>,
    rows: Vec<Row>,
    docs: usize,
    chars: usize,
}

#[derive(Clone, Copy)]
enum Row {
    File(usize),
    Doc(usize, usize),
}

pub enum ImportEvent {
    /// Make these documents: each file by name, with its documents or why
    /// it could not be read. The choice is the one they were read with.
    Import { files: Vec<(String, Result<Vec<Imported>, String>)>, choice: Choice },
    Cancel,
}

pub struct ImportDialog {
    focus: FocusHandle,
    /// None until the files have been read.
    files: Option<Arc<Vec<File>>>,
    /// Files left out because they are not `.txt`.
    skipped: Vec<String>,
    choice: Choice,
    pattern: Entity<InputState>,
    basis: CountBasis,
    /// Counts the choices made, so that a preview read with an older one is
    /// not taken for the current one.
    generation: u64,
    preview: Option<Preview>,
    reading: Task<()>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ImportEvent> for ImportDialog {}

impl Focusable for ImportDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ImportDialog {
    /// A dialog for `paths`, set to `choice`. Files that are not `.txt` are
    /// listed as left out (EX-10, TR-8).
    pub fn new(paths: Vec<PathBuf>, choice: Choice, basis: CountBasis, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (txt, other): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")));
        let skipped = other.iter().map(|p| file_name(p)).collect();
        let placeholder = cx.t("import.pattern_hint");
        let pattern =
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(choice.pattern.clone()));
        let subs = vec![cx.subscribe_in(&pattern, window, |this: &mut Self, input, ev: &InputEvent, _, cx| match ev {
            InputEvent::Change => {
                // The field reports a change also when Enter leaves its text as it was.
                let text = input.read(cx).value().to_string();
                if text != this.choice.pattern {
                    this.choice.pattern = text;
                    this.changed(cx);
                }
            }
            InputEvent::PressEnter { .. } => this.confirm(cx),
            _ => {}
        })];
        let load = cx.background_spawn(async move {
            txt.into_iter()
                .map(|path| {
                    let name = file_name(&path);
                    let title = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let read = std::fs::read(&path)
                        .map(|bytes| {
                            let (text, enc) = import::decode(&bytes);
                            (Arc::<str>::from(text), enc)
                        })
                        .map_err(|e| e.to_string());
                    File { name, title, read }
                })
                .collect::<Vec<_>>()
        });
        let reading = cx.spawn(async move |this, cx| {
            let files = load.await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.files = Some(Arc::new(files));
                d.changed(cx);
            });
        });
        ImportDialog {
            focus: cx.focus_handle(),
            files: None,
            skipped,
            choice,
            pattern,
            basis,
            generation: 0,
            preview: None,
            reading,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        }
    }

    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    /// The documents of the current choice, in order, once read.
    pub fn titles(&self) -> Option<Vec<String>> {
        let p = self.current()?;
        Some(p.files.iter().flat_map(|f| f.iter().flatten().map(|(d, _)| d.title.clone())).collect())
    }

    pub fn set_source(&mut self, source: Source, cx: &mut Context<Self>) {
        if self.choice.source != source {
            self.choice.source = source;
            self.changed(cx);
        }
    }

    pub fn set_middle_dots(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.choice.middle_dot_emphasis != on {
            self.choice.middle_dot_emphasis = on;
            self.changed(cx);
        }
    }

    pub fn set_split(&mut self, split: Split, window: &mut Window, cx: &mut Context<Self>) {
        if self.choice.split != split {
            self.choice.split = split;
            if split == Split::Pattern {
                self.pattern.update(cx, |s, cx| s.focus(window, cx));
            } else if self.pattern.read(cx).focus_handle(cx).contains_focused(window, cx) {
                self.focus.focus(window, cx);
            }
            self.changed(cx);
        }
    }

    /// The preview, when it was read with the current choice.
    fn current(&self) -> Option<&Preview> {
        self.preview.as_ref().filter(|p| p.generation == self.generation)
    }

    /// Reads the files again with the current choice.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.notify();
        let Some(files) = self.files.clone() else { return };
        let Ok(options) = self.choice.options() else { return };
        let (generation, basis) = (self.generation, self.basis);
        let read = cx.background_spawn(async move { read_all(&files, &options, basis) });
        self.reading = cx.spawn(async move |this, cx| {
            let outcomes = read.await;
            let _ = this.update(cx, |d: &mut Self, cx| {
                d.preview = Some(Preview::new(generation, outcomes));
                cx.notify();
            });
        });
    }

    /// Imports what the preview shows. Until the preview of the current
    /// choice has been read, as when the Import button is greyed out, it
    /// does nothing.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        let (Some(files), Some(p)) = (&self.files, self.current()) else { return };
        if p.docs == 0 || self.choice.options().is_err() {
            return;
        }
        let files: Vec<(String, Result<Vec<Imported>, String>)> = files
            .iter()
            .map(|f| f.name.clone())
            .zip(&p.files)
            .map(|(name, o)| (name, o.clone().map(|docs| docs.into_iter().map(|(d, _)| d).collect())))
            .collect();
        cx.emit(ImportEvent::Import { files, choice: self.choice.clone() });
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let (Some(files), Some(p)) = (self.files.as_ref(), self.preview.as_ref()) else { return Vec::new() };
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(&row) = p.rows.get(j) else { break };
            let el = match row {
                Row::File(i) => {
                    let f = &files[i];
                    let about = match (&f.read, &p.files[i]) {
                        (Ok((_, enc)), Ok(docs)) => {
                            let n = i18n::format_int(docs.len());
                            format!("{} · {}", encoding_name(*enc), lang.t_args("import.documents", &[("n", &n)]))
                        }
                        (_, Err(e)) | (Err(e), _) => lang.t_args("import.unreadable", &[("error", e.as_str())]),
                    };
                    div()
                        .h(px(ROW))
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .child(div().min_w_0().truncate().child(f.name.clone()))
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(if p.files[i].is_err() { c.danger } else { c.muted })
                                .child(about),
                        )
                }
                Row::Doc(i, k) => {
                    let Ok(docs) = &p.files[i] else { break };
                    let (d, chars) = &docs[k];
                    div()
                        .h(px(ROW))
                        .pl(px(24.0))
                        .pr_2()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .child(div().min_w_0().truncate().child(d.title.clone()))
                        .child(div().flex_none().text_xs().text_color(c.muted).child(lang.format_chars(*chars)))
                }
            };
            out.push(el.into_any_element());
        }
        out
    }

    fn choices<T: Copy + PartialEq + 'static>(
        &self,
        id: &str,
        options: impl IntoIterator<Item = (T, String)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let mut d = div().flex().flex_wrap().gap_1();
        for (i, (v, label)) in options.into_iter().enumerate() {
            let on = on.clone();
            let sel = v == current;
            d = d.child(
                Button::new(SharedString::from(format!("{id}-{i}")))
                    .xsmall()
                    .label(label)
                    .selected(sel)
                    .when(!sel, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, window, cx| on(this, v, window, cx))),
            );
        }
        d.into_any_element()
    }
}

impl Preview {
    fn new(generation: u64, files: Vec<Outcome>) -> Preview {
        let mut rows = Vec::new();
        let (mut docs, mut chars) = (0, 0);
        for (i, f) in files.iter().enumerate() {
            rows.push(Row::File(i));
            if let Ok(d) = f {
                rows.extend((0..d.len()).map(|k| Row::Doc(i, k)));
                docs += d.len();
                chars += d.iter().map(|(_, n)| n).sum::<usize>();
            }
        }
        Preview { generation, files, rows, docs, chars }
    }
}

/// Reads every file into documents, each with its count.
fn read_all(files: &[File], options: &import::Options, basis: CountBasis) -> Vec<Outcome> {
    files
        .iter()
        .map(|f| {
            let (text, _) = f.read.as_ref().map_err(Clone::clone)?;
            Ok(import::read(text, &f.title, options)
                .into_iter()
                .map(|d| {
                    let n = count::count_document(&d.doc).primary(basis);
                    (d, n)
                })
                .collect())
        })
        .collect()
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn encoding_name(e: Encoding) -> &'static str {
    match e {
        Encoding::Utf8 => "UTF-8",
        Encoding::Utf16Le => "UTF-16LE",
        Encoding::Utf16Be => "UTF-16BE",
        Encoding::ShiftJis => "Shift_JIS",
    }
}

impl Render for ImportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let error = self.choice.options().err();
        let current = self.current();
        let ready = current.is_some_and(|p| p.docs > 0) && error.is_none();
        let summary = match (&error, current, &self.files) {
            (Some(e), _, _) => lang.t(e.key()),
            (None, Some(p), _) => lang.t_args(
                "import.summary",
                &[("n", &i18n::format_int(p.docs)), ("chars", &lang.format_chars(p.chars))],
            ),
            (None, None, None) => lang.t("import.reading"),
            // A new choice is being read: the last counts stay until it is.
            (None, None, Some(_)) => self
                .preview
                .as_ref()
                .map(|p| {
                    lang.t_args(
                        "import.summary",
                        &[("n", &i18n::format_int(p.docs)), ("chars", &lang.format_chars(p.chars))],
                    )
                })
                .unwrap_or_else(|| lang.t("import.reading")),
        };
        let rows = self.preview.as_ref().map_or(0, |p| p.rows.len());
        let list = uniform_list("import-rows", rows, cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)))
            .track_scroll(&self.scroll)
            .h(px(280.0))
            .py_1();
        let label = |key: &str| div().w(px(150.0)).flex_none().text_sm().text_color(c.muted).child(lang.t(key));
        let source = self.choices(
            "import-source",
            Source::ALL.map(|s| (s, lang.t(s.key()))),
            self.choice.source,
            cx,
            |this, v, _, cx| this.set_source(v, cx),
        );
        let split = self.choices(
            "import-split",
            Split::ALL.map(|s| (s, lang.t(s.key()))),
            self.choice.split,
            cx,
            |this, v, window, cx| this.set_split(v, window, cx),
        );
        let options = div()
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().items_center().gap_2().child(label("import.source")).child(source))
            .child(
                div().flex().items_center().gap_2().child(div().w(px(150.0)).flex_none()).child(
                    Checkbox::new("import-middle-dots")
                        .checked(self.choice.middle_dot_emphasis)
                        .label(lang.t("import.middle_dots"))
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.set_middle_dots(*on, cx))),
                ),
            )
            .child(div().flex().items_start().gap_2().child(label("import.split")).child(split))
            .when(self.choice.split == Split::Pattern, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(150.0)).flex_none())
                        .child(div().flex_1().child(Input::new(&self.pattern).small())),
                )
            });
        let skipped = (!self.skipped.is_empty()).then(|| {
            let names = self.skipped.join("、");
            div()
                .px_3()
                .pb_1()
                .text_xs()
                .text_color(c.muted)
                .child(lang.t_args("import.skipped", &[("files", &names)]))
        });
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ImportEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(ImportEvent::Cancel)))
            // The field passes Enter on once it has taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .occlude()
            .w(px(640.0))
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
                    .child(lang.t("cmd.import_text_files")),
            )
            .child(options)
            .children(skipped)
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
                            .text_color(if error.is_some() { c.danger } else { c.muted })
                            .child(summary),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("import-cancel")
                                    .small()
                                    .label(lang.t("replace.cancel"))
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Cancel))),
                            )
                            .child(
                                Button::new("import-confirm")
                                    .primary()
                                    .small()
                                    .disabled(!ready)
                                    .label(lang.t("import.confirm"))
                                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                            ),
                    ),
            );
        // Clicking outside cancels.
        let backdrop = div()
            .id("import-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui_kit::black().opacity(0.2))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Cancel)));
        div()
            .absolute()
            .inset_0()
            .child(backdrop)
            .child(div().absolute().top(px(64.0)).left_0().right_0().flex().justify_center().child(panel))
    }
}
