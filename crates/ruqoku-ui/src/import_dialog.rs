use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::Disableable;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, Styled, Subscription, Task, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};

use ruqoku_core::count::{self, CountBasis};
use ruqoku_core::i18n;
use ruqoku_core::import::{self, Choice, Encoding, Imported, Source, Split, TextFile};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets;
use crate::widgets::Named;

const ROW: f32 = 30.0;
/// The tallest the rows grow before they scroll.
const TALL: f32 = 300.0;

type Outcome = Result<Vec<(Imported, usize)>, String>;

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
    files: Option<Arc<Vec<TextFile>>>,
    skipped: Vec<String>,
    choice: Choice,
    pattern: Entity<InputState>,
    basis: CountBasis,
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
    /// listed as left out.
    pub fn new(
        paths: Vec<PathBuf>,
        choice: Choice,
        basis: CountBasis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (txt, other): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| import::is_text_file(p));
        let skipped = other.iter().map(|p| import::file_name(p)).collect();
        let pattern = cx.new(|cx| InputState::new(window, cx).default_value(choice.pattern.clone()));
        let subs = vec![
            widgets::placeholder(&pattern, "import.pattern_hint", window, cx),
            cx.subscribe_in(&pattern, window, |this: &mut Self, input, ev: &InputEvent, _, cx| match ev {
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
            }),
        ];
        let load = cx.background_spawn(async move { txt.iter().map(|p| import::read_file(p)).collect::<Vec<_>>() });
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

    fn current(&self) -> Option<&Preview> {
        self.preview.as_ref().filter(|p| p.generation == self.generation)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        cx.notify();
        let Some(files) = self.files.clone() else { return };
        let numbered_title = cx.t("import.numbered_title");
        let Ok(options) = self.choice.options().map(|o| import::Options { numbered_title, ..o }) else { return };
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
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .ui_body()
                        .text_color(if p.files[i].is_err() { c.danger } else { c.muted })
                        .child(div().min_w_0().truncate().child(f.name.clone()))
                        .child(div().flex_shrink_0().max_w(gpui_kit::relative(0.7)).truncate().child(about))
                }
                Row::Doc(i, k) => {
                    let Ok(docs) = &p.files[i] else { break };
                    let (d, chars) = &docs[k];
                    div()
                        .h(px(ROW))
                        .pl(px(16.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .ui_body()
                        .child(div().min_w_0().truncate().child(d.title.clone()))
                        .child(div().flex_none().text_color(c.muted).child(lang.format_chars(*chars)))
                }
            };
            out.push(el.into_any_element());
        }
        out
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

fn read_all(files: &[TextFile], options: &import::Options, basis: CountBasis) -> Vec<Outcome> {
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
        let summary = match (&error, current.or(self.preview.as_ref())) {
            (Some(e), _) => lang.t(e.key()),
            (None, Some(p)) => lang.t_args(
                "import.summary",
                &[("n", &i18n::format_int(p.docs)), ("chars", &lang.format_chars(p.chars))],
            ),
            (None, None) => lang.t("import.reading"),
        };
        let sources = Source::ALL.map(|s| (s, lang.t(s.key()))).to_vec();
        let source = widgets::menu_choice("import-source", sources, self.choice.source, cx, |this, v, _, cx| {
            this.set_source(v, cx)
        });
        let splits = Split::ALL.map(|s| (s, lang.t(s.key()))).to_vec();
        let split = widgets::menu_choice("import-split", splits, self.choice.split, cx, |this, v, window, cx| {
            this.set_split(v, window, cx)
        });
        let pattern = (self.choice.split == Split::Pattern).then(|| {
            widgets::field_row("", widgets::input(&self.pattern).aria_label(lang.t("import.split.pattern")), &c)
        });
        let middle_dots = Checkbox::new("import-middle-dots")
            .debug_selector(|| "import-middle-dots".into())
            .checked(self.choice.middle_dot_emphasis)
            .label(lang.t("import.middle_dots"))
            .on_click(cx.listener(|this, on: &bool, _, cx| this.set_middle_dots(*on, cx)));
        let fields = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(widgets::named_row("import-source-row", lang.t("import.source"), source, &c))
            .child(widgets::named_row("import-split-row", lang.t("import.split"), split, &c))
            .children(pattern)
            // Enter imports from a tick that has the keyboard, too.
            .child(
                widgets::field_row("", middle_dots, &c)
                    .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(cx))),
            );
        let skipped = (!self.skipped.is_empty()).then(|| {
            let names = self.skipped.join(&lang.t("common.list_sep"));
            div()
                .debug_selector(|| "import-skipped".into())
                .flex_none()
                .pt(px(9.0))
                .line_height(px(20.0))
                .line_clamp(3)
                .text_color(c.muted)
                .child(lang.t_args("import.skipped", &[("files", &names)]))
        });
        let documents = self.preview.as_ref().map(|p| {
            let count = lang.t_args("import.documents", &[("n", &i18n::format_int(p.docs))]);
            let rows = uniform_list(
                "import-rows",
                p.rows.len(),
                cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
            )
            .track_scroll(&self.scroll)
            .size_full();
            div()
                .min_h_0()
                .flex()
                .flex_col()
                .child(widgets::section_label(count.clone(), &c).flex_none().pt(px(12.0)).pb(px(4.0)))
                .child(
                    div()
                        .id("import-documents")
                        .debug_selector(|| "import-documents".into())
                        .role(Role::Group)
                        .aria_label(count)
                        .relative()
                        .h(px((p.rows.len() as f32 * ROW).min(TALL)))
                        .min_h_0()
                        .child(rows)
                        .vertical_scrollbar(&self.scroll),
                )
        });
        let title = lang.t("cmd.import_text_files");
        let panel = widgets::dialog("import-dialog", title.clone(), widgets::DIALOG, &c)
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| {
                // A button that has the keyboard answers Enter itself.
                if this.focus.is_focused(window) { this.confirm(cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ImportEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(ImportEvent::Cancel)))
            // The field passes Enter on once it has taken it; nothing below may act on it.
            .on_action(|_: &Enter, _, _| {})
            .child(widgets::header(
                &c,
                title,
                widgets::close_button("import-close", cx, cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Cancel))),
                cx,
            ))
            .child(
                div()
                    .min_h_0()
                    .pt(px(14.0))
                    .pb(px(18.0))
                    .px(px(20.0))
                    .flex()
                    .flex_col()
                    .child(fields)
                    .children(skipped)
                    .children(documents),
            )
            .child(widgets::footer(
                &c,
                summary,
                error.is_some(),
                widgets::button("import-cancel")
                    .debug_selector(|| "import-cancel".into())
                    .named(lang.t("common.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Cancel))),
                widgets::button("import-confirm")
                    .debug_selector(|| "import-confirm".into())
                    .primary()
                    .disabled(!ready)
                    .named(lang.t("import.confirm"))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            ));
        widgets::centred_modal("import-backdrop", cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Cancel)), panel)
    }
}
