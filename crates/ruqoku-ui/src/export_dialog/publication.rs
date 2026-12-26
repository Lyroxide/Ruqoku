//! Book formats share one snapshot with the export dialog's text scopes.
//! The PDF pending export owns the exact pages currently on screen.
use super::*;
use std::path::Path;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{
    Bounds, BoxShadow, GlyphId, Image, ImageFormat, KeyDownEvent, TransformationMatrix, black, canvas, fill, img,
    point, rgb, size,
};
use ruqoku_core::book::{Artwork, Block, Book, ChapterSet, Layout};
use ruqoku_core::doc::Pos;
use ruqoku_core::project::{Project, WritingMode};
use ruqoku_core::{docx, epub, fsx, rqbn};
use ruqoku_editor::{EditorConfig, config};
use ruqoku_text::pdf;
use ruqoku_text::proof::{Proof, ProofError, Typesetter};

/// The room the bar needs to hold the settings of the pages beside the rest.
const ONE_BAR: f32 = 1210.0;
/// How tall the bar at the foot is, and how much taller while a collection is
/// chosen in it.
const FOOT: f32 = 49.0;
const COLLECTION: f32 = 38.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Pdf,
    Epub,
    Docx,
}

impl Format {
    const ALL: [Format; 4] = [Self::Text, Self::Pdf, Self::Epub, Self::Docx];

    fn label(self, lang: Lang) -> String {
        match self {
            Self::Text => lang.t("book.text"),
            Self::Pdf => "PDF".into(),
            Self::Epub => "EPUB".into(),
            Self::Docx => "DOCX".into(),
        }
    }
}

#[derive(Clone)]
pub enum Output {
    Text(Arc<Vec<OutFile>>, Profile),
    Pdf(String, Arc<Proof>),
    Epub(String, Arc<Book>),
    Docx { name: String, book: Arc<Book>, layout: Layout, numbered: bool },
}

impl Output {
    pub fn names(&self) -> Vec<String> {
        match self {
            Self::Text(files, _) => files.iter().map(|f| f.name.clone()).collect(),
            Self::Pdf(name, _) | Self::Epub(name, _) | Self::Docx { name, .. } => vec![name.clone()],
        }
    }

    pub fn label(&self, lang: Lang) -> String {
        match self {
            Self::Text(_, profile) => lang.t(profile.key()),
            Self::Pdf(..) => Format::Pdf.label(lang),
            Self::Epub(..) => Format::Epub.label(lang),
            Self::Docx { .. } => Format::Docx.label(lang),
        }
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let write =
            |name: &str, bytes: &[u8]| fsx::write_atomic(&dir.join(name), bytes).map_err(|e| format!("{name}: {e}"));
        let (name, result) = match self {
            Self::Text(files, _) => return files.iter().try_for_each(|f| write(&f.name, f.text.as_bytes())),
            Self::Pdf(name, proof) => (name, pdf::encode(proof)),
            Self::Epub(name, book) => (name, epub::encode(book)),
            Self::Docx { name, book, layout, numbered } => (name, docx::encode(book, layout.paper(), *numbered)),
        };
        write(name, &result.map_err(|e| format!("{name}: {e}"))?)
    }
}

pub struct Publication {
    pub(super) format: Format,
    layout: Layout,
    cover: bool,
    identifier: String,
    number: Option<String>,
    title: String,
    author: String,
    art: Arc<Artwork>,
    output: Option<Result<Output, String>>,
    caret: Option<Pos>,
    bookmark: Option<(Scope, usize, Pos)>,
    page: usize,
    zoom: usize,
    image: Option<Arc<Image>>,
}

impl Publication {
    pub fn new(project: &Project, proof: bool, layout: Layout, caret: Option<Pos>) -> Self {
        Self {
            format: if proof { Format::Pdf } else { Format::Text },
            layout,
            cover: false,
            identifier: rqbn::identifier(project.manifest()),
            number: rqbn::published_number(project.manifest()),
            title: project.manifest().title.clone(),
            author: project.manifest().author.clone(),
            art: Arc::new(Artwork::new(project)),
            output: None,
            caret,
            bookmark: None,
            page: 0,
            zoom: 0,
            image: None,
        }
    }

    pub(super) fn ready(&self) -> Option<&Output> {
        self.output.as_ref()?.as_ref().ok()
    }
}

impl ExportDialog {
    pub fn layout(&self) -> Layout {
        self.publication.layout
    }

    fn step_layout(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.publication.format != Format::Epub {
            let layouts = Layout::ALL;
            let index = layouts.iter().position(|&v| v == self.layout()).unwrap();
            let next = (index as isize + step).rem_euclid(layouts.len() as isize);
            self.set_layout(layouts[next as usize], cx);
        }
    }

    pub fn set_format(&mut self, format: Format, cx: &mut Context<Self>) {
        if self.publication.format != format {
            self.publication.format = format;
            self.changed(cx);
        }
    }

    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.publication.layout != layout {
            self.publication.layout = layout;
            self.changed(cx);
        }
    }

    pub fn page_count(&self) -> usize {
        match self.publication.ready() {
            Some(Output::Pdf(_, proof)) => proof.pages.len(),
            _ => 0,
        }
    }

    pub fn page(&self) -> usize {
        self.publication.page
    }

    pub(super) fn compose(&mut self, texts: Arc<Texts>, members: Arc<Vec<ScopeMember>>, cx: &mut Context<Self>) {
        let p = &mut self.publication;
        p.output = None;
        p.image = None;
        let (format, layout, cover, art) = (p.format, p.layout, p.cover, p.art.clone());
        let cfg = EditorConfig::global(cx);
        let settings = cfg.settings();
        let mode = WritingMode::Vertical;
        let mut book = Book {
            identifier: p.identifier.clone(),
            number: p.number.clone(),
            title: p.title.clone(),
            author: if format == Format::Epub || layout.paper().running_title {
                p.author.clone()
            } else {
                String::new()
            },
            chapters: Vec::new(),
            tcy: settings.tcy,
            standard_mark: settings.standard_mark(mode),
            cover: None,
        };
        let setter = (format == Format::Pdf).then(|| Typesetter {
            engine: cfg.engine().clone(),
            chain: cfg.font_chain(&settings.appearance(mode).font, 400),
            strictness: settings.strictness,
            hanging: settings.hanging,
        });
        let (lang, generation) = (cx.lang(), self.generation);
        let heading = self.choice.files.heading;
        let caret = p.caret.filter(|_| self.choice.scope == Scope::Document);
        let bookmark = p
            .bookmark
            .as_ref()
            .filter(|(scope, ..)| *scope == self.choice.scope)
            .map(|(_, chapter, pos)| (*chapter, *pos));
        let make = cx.background_spawn(async move {
            let mut docs = Vec::new();
            for m in members.iter().filter(|m| m.exportable_text) {
                if let Some((doc, notes)) = texts.get(&m.id) {
                    let failed = |e: &String| lang.t_args("export.read_failed", &[("title", &m.title), ("error", e)]);
                    docs.push((m.title.as_str(), doc.as_ref().map_err(failed)?, notes.as_deref().map_err(failed)?));
                }
            }
            let ChapterSet { chapters, source_titles } =
                art.chapters(docs.iter().copied(), heading).map_err(|(title, e)| {
                    lang.t_args("book.art_error", &[("title", title), ("error", &e.message(lang))])
                })?;
            if chapters.is_empty() {
                return Err(lang.t("export.nothing"));
            }
            book.chapters = chapters;
            let name = |ext| export::file_name(&format!("{{title}}.{ext}"), "", &book.title, "", "");
            let mut page = 0;
            let output = match format {
                Format::Pdf => {
                    let proof = setter.unwrap().paginate(&book, layout.paper()).map_err(|e| match e {
                        ProofError::Image(e) => e.message(lang),
                        ProofError::Missing(s) => lang.t_args("book.missing", &[("glyph", &s)]),
                        ProofError::Reading { chapter, base } => {
                            lang.t_args("book.reading", &[("title", source_titles[chapter]), ("base", &base)])
                        }
                    })?;
                    if let Some(font) = pdf::restricted_font(&proof) {
                        return Err(lang.t_args("book.font_embedding", &[("font", &font)]));
                    }
                    let start = bookmark.or_else(|| {
                        let (_, doc, notes) = docs.first()?;
                        Some((0, ruqoku_core::book::block_position(doc, notes, caret?)))
                    });
                    if let Some(start) = start {
                        page = proof.pages.partition_point(|p| (p.chapter, p.start) <= start).saturating_sub(1);
                    }
                    Output::Pdf(name("pdf"), Arc::new(proof))
                }
                Format::Epub => {
                    if cover && let Some(source) = &art.cover {
                        book.cover = Some(Artwork::png(source).map_err(|e| e.message(lang))?);
                    }
                    Output::Epub(name("epub"), Arc::new(book))
                }
                Format::Docx => Output::Docx {
                    name: name("docx"),
                    book: Arc::new(book),
                    layout,
                    numbered: heading != Heading::Original,
                },
                Format::Text => unreachable!(),
            };
            Ok((output, page))
        });
        self.making = cx.spawn(async move |this, cx| {
            let result = make.await;
            let _ = this.update(cx, |d, cx| {
                if generation == d.generation {
                    let page = result.as_ref().map_or(0, |(_, page)| *page);
                    d.publication.output = Some(result.map(|(output, _)| output));
                    d.show_page(page, cx);
                }
            });
        });
    }

    fn turn_to(&mut self, page: usize, cx: &mut Context<Self>) {
        self.show_page(page, cx);
        if let Some(Output::Pdf(_, proof)) = self.publication.ready() {
            let page = &proof.pages[self.page()];
            self.publication.bookmark = Some((self.choice.scope.clone(), page.chapter, page.start));
        }
    }

    fn show_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let page = page.min(self.page_count().saturating_sub(1));
        let p = &mut self.publication;
        p.page = page;
        p.image = match p.ready() {
            Some(Output::Pdf(_, proof)) => proof.pages[page]
                .picture
                .as_ref()
                .map(|pic| Arc::new(Image::from_bytes(ImageFormat::Png, (*pic.png).clone()))),
            _ => None,
        };
        cx.notify();
    }

    pub(super) fn page_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if event.keystroke.key == "tab" && modifiers.control && !modifiers.alt && !modifiers.platform {
            let formats = Format::ALL;
            let i = formats.iter().position(|&f| f == self.publication.format).unwrap();
            let next = if modifiers.shift { i + formats.len() - 1 } else { i + 1 };
            self.set_format(formats[next % formats.len()], cx);
            cx.stop_propagation();
            return;
        }
        if self.page_count() == 0 || event.keystroke.modifiers.modified() {
            return;
        }
        let page = match event.keystroke.key.as_str() {
            "left" | "pagedown" => self.page() + 1,
            "right" | "pageup" => self.page().saturating_sub(1),
            "home" => 0,
            "end" => self.page_count() - 1,
            _ => return,
        };
        self.turn_to(page, cx);
        cx.stop_propagation();
    }

    pub(super) fn format_picker(&self, cx: &Context<Self>) -> AnyElement {
        let options = Format::ALL.map(|v| (v, v.label(cx.lang()), true));
        widgets::form_choices("export-format", options, self.publication.format, cx, |this, v, _, cx| {
            this.set_format(v, cx)
        })
        .into_any_element()
    }

    /// The bar that says what is made and how. The settings of the pages
    /// have a strip of their own under it where the window has no room for
    /// them beside the rest.
    fn publication_bars(&self, window: &mut Window, cx: &mut Context<Self>) -> (Div, f32) {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = &self.publication;
        let mut settings = div().flex().items_center().gap(px(12.0));
        if p.format != Format::Epub {
            let options = Layout::ALL.map(|v| (v, lang.t(v.key()))).to_vec();
            let layout = widgets::menu_choice("book-layout", options, p.layout, cx, |this, layout, _, cx| {
                this.set_layout(layout, cx)
            });
            settings = settings.child(div().w(px(240.)).flex_none().child(layout));
        } else if p.art.cover.is_some() {
            settings = settings.child(Checkbox::new("book-cover").checked(p.cover).label(lang.t("book.cover")).on_click(
                cx.listener(|this, on: &bool, _, cx| {
                    this.publication.cover = *on;
                    this.changed(cx);
                }),
            ));
        }
        if p.format != Format::Pdf || p.layout.paper().running_title {
            settings = settings
                .child(div().flex_none().text_color(c.muted).child(lang.t("export.heading")))
                .child(div().w(px(176.)).flex_none().child(self.heading_picker(cx)));
        }
        let beside = crate::toolbar::room(window) >= ONE_BAR;
        let (inline, under) = if beside { (Some(settings), None) } else { (None, Some(settings)) };
        let name = p.ready().and_then(|output| output.names().pop()).unwrap_or_default();
        let parts = div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(12.0))
            .ui_body()
            .child(
                widgets::tool("book-back")
                    .debug_selector(|| "book-back".into())
                    .icon(IconName::ArrowLeft)
                    .named(lang.t("book.edit"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ExportEvent::Cancel))),
            )
            .child(div().flex_none().child(self.format_picker(cx)))
            .children(inline)
            .child(div().flex_1().min_w_0().truncate().text_right().text_color(c.muted).child(name))
            .child(
                widgets::button("book-export")
                    .debug_selector(|| "book-export".into())
                    .primary()
                    .flex_none()
                    .mr(px(5.0))
                    .disabled(p.ready().is_none())
                    .named(lang.t("export.confirm"))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            );
        let bars = div()
            .flex_none()
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_b_1()
            .border_color(c.border)
            .child(crate::toolbar::bar(false, parts, window, cx))
            .children(under.map(|settings| {
                div().debug_selector(|| "book-settings".into()).px(px(12.0)).pb(px(8.0)).child(settings)
            }));
        (bars, widgets::TOOLBAR + 1.0 + if beside { 0.0 } else { 40.0 })
    }

    pub(super) fn render_publication(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = &self.publication;
        let (header, above) = self.publication_bars(window, cx);
        let mut footer = div()
            .flex_none()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(c.border)
            .bg(c.bg)
            .child(div().w(px(428.)).flex().child(self.scope_picker(cx)));
        let count = self.page_count();
        let content = match &p.output {
            None => div().text_color(c.muted).child(lang.t("export.reading")),
            Some(Err(e)) => {
                div().max_w(px(640.0)).px(px(20.0)).line_height(px(26.0)).text_color(c.danger).child(e.clone())
            }
            Some(Ok(Output::Pdf(_, proof))) => {
                let page = self.page();
                let zoom = p.zoom;
                footer = footer
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                widgets::bar_icon("book-next")
                                    .disabled(page + 1 >= count)
                                    .on_click(cx.listener(move |this, _, _, cx| this.turn_to(page + 1, cx)))
                                    .icon_tip(IconName::ChevronLeft, lang.t("book.next")),
                            )
                            .child(div().min_w(px(74.)).text_center().child(format!("{} / {count}", page + 1)))
                            .child(
                                widgets::bar_icon("book-previous")
                                    .disabled(page == 0)
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.turn_to(page.saturating_sub(1), cx)),
                                    )
                                    .icon_tip(IconName::ChevronRight, lang.t("book.previous")),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                widgets::bar_icon("book-minus")
                                    .disabled(zoom == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.publication.zoom = this.publication.zoom.saturating_sub(1);
                                        cx.notify();
                                    }))
                                    .icon_tip(IconName::Minus, lang.t("book.zoom_out")),
                            )
                            .child(div().w(px(50.)).text_center().child(format!("{}%", (zoom + 2) * 50)))
                            .child(
                                widgets::bar_icon("book-plus")
                                    .disabled(zoom >= 4)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.publication.zoom = (this.publication.zoom + 1).min(4);
                                        cx.notify();
                                    }))
                                    .icon_tip(IconName::Plus, lang.t("book.zoom_in")),
                            ),
                    );
                let foot = if self.choice.scope.collection_id().is_some() { FOOT + COLLECTION } else { FOOT };
                paper_view(proof.clone(), p, above + foot, &c, window)
            }
            Some(Ok(Output::Epub(_, book) | Output::Docx { book, .. })) => {
                let subtitle = if p.format == Format::Epub { "book.epub" } else { "book.docx" };
                let items = book.chapters.iter().enumerate().map(|(i, chapter)| {
                    let n = chapter.blocks.iter().filter(|b| matches!(b, Block::Illustration { .. })).count();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .py(px(7.0))
                        .border_t_1()
                        .border_color(c.border_faint)
                        .when(self.choice.files.heading == Heading::Original, |d| {
                            d.child(div().flex_none().text_color(c.muted).w(px(32.)).child((i + 1).to_string()))
                        })
                        .child(div().flex_1().min_w_0().truncate().child(chapter.title.clone()))
                        .when(n > 0, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_color(c.muted)
                                    .child(lang.t_args("book.pictures", &[("n", &n.to_string())])),
                            )
                        })
                });
                let said = |text: String| div().text_color(c.muted).child(text);
                div()
                    .w(px(620.))
                    .max_w(gpui_kit::relative(0.9))
                    .h_full()
                    .px(px(28.0))
                    .pt(px(22.0))
                    .bg(c.card)
                    .border_l_1()
                    .border_r_1()
                    .border_color(c.card_edge)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(widgets::heading(book.title.clone(), cx))
                    .when(!book.author.is_empty(), |d| d.child(book.author.clone()))
                    .child(said(lang.t(subtitle)))
                    .child(widgets::section_label(lang.t("book.contents"), &c).pt(px(16.0)).pb(px(4.0)))
                    .child(
                        div()
                            .id("book-chapters")
                            .flex_1()
                            .min_h_0()
                            .pb(px(18.0))
                            .overflow_y_scroll()
                            .children(items),
                    )
            }
            Some(Ok(Output::Text(..))) => unreachable!(),
        };
        div().absolute().inset_0().child(
            div()
                .id("book-preview")
                .debug_selector(|| "book-preview".into())
                .role(Role::Dialog)
                .aria_label(lang.t("cmd.print_preview"))
                .key_context(CHOOSER)
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| {
                    // A button that has the keyboard answers Enter itself.
                    if this.focus.is_focused(window) { this.confirm(cx) } else { cx.propagate() }
                }))
                .on_action(cx.listener(|this, _: &ChooserUp, _, cx| this.step_layout(-1, cx)))
                .on_action(cx.listener(|this, _: &ChooserDown, _, cx| this.step_layout(1, cx)))
                .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(ExportEvent::Cancel)))
                .on_key_down(cx.listener(Self::page_key))
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .bg(c.surround)
                .text_color(c.fg)
                .ui_body()
                .child(header)
                .child(div().flex_1().min_h_0().flex().items_center().justify_center().child(content))
                .child(footer),
        )
    }
}

/// The page being looked at, as large as the window has room for beside
/// `bars`, the height of what stands above and below it.
fn paper_view(proof: Arc<Proof>, p: &Publication, bars: f32, c: &Chrome, window: &Window) -> Div {
    let viewport = window.viewport_size();
    let (across, down) = (viewport.width.as_f32() - 48., viewport.height.as_f32() - bars - 48.);
    let fit = (across / proof.width).min(down / proof.height).max(0.1);
    let scale = fit * (1. + p.zoom as f32 * 0.5);
    let (w, h) = (px(proof.width * scale), px(proof.height * scale));
    let page = p.page;
    // An e-reader casts no shadows, so there the sheet has an edge.
    let shadow = if c.eink {
        BoxShadow::new(px(0.0), px(0.0), c.border).spread_radius(px(1.0))
    } else {
        BoxShadow::new(px(0.0), px(3.0), black().opacity(0.2)).blur_radius(px(16.0))
    };
    let mut sheet = div().relative().flex_none().w(w).h(h).bg(rgb(0xffffff)).shadow(vec![shadow]);
    if let (Some(pic), Some(image)) = (&proof.pages[page].picture, &p.image) {
        sheet = sheet.child(
            img(image.clone())
                .absolute()
                .left(px(pic.x * scale))
                .top(px(pic.y * scale))
                .w(px(pic.width * scale))
                .h(px(pic.height * scale)),
        );
    } else {
        sheet = sheet.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    config::register_pending_fonts(cx);
                    let origin = |x, y| bounds.origin + point(px(x * scale), px(y * scale));
                    let ink = rgb(0x171717).into();
                    let page = &proof.pages[page];
                    for r in &page.rules {
                        let weight = px(r.weight * scale).max(px(1.0 / window.scale_factor()));
                        let extent = size(px((r.x2 - r.x1) * scale).max(weight), px((r.y2 - r.y1) * scale).max(weight));
                        window.paint_quad(fill(Bounds::new(origin(r.x1, r.y1), extent), rgb(0xc7c7c7)));
                    }
                    for g in &page.glyphs {
                        let at = origin(g.x, g.y);
                        if g.sideways {
                            if let Some(r) = config::rotated_glyph(cx, g.face, g.id) {
                                let k = scale * g.size / proof.fonts.face(g.face).upem;
                                let rect = Bounds::new(
                                    at + point(px(r.y_min * k), px(r.x_min * k)),
                                    size(px((r.y_max - r.y_min) * k), px((r.x_max - r.x_min) * k)),
                                );
                                let _ = window.paint_svg(
                                    rect,
                                    r.key.clone(),
                                    Some(&r.svg),
                                    TransformationMatrix::unit(),
                                    ink,
                                    cx,
                                );
                            }
                        } else if let Some(font) = config::font_id(cx, g.face) {
                            let _ = window.paint_glyph(at, font, GlyphId(g.id), px(g.size * scale), ink);
                        }
                    }
                },
            )
            .size_full(),
        );
    }
    div().size_full().child(
        div().id(("proof-scroll", page)).size_full().overflow_scroll().child(
            div()
                .min_w_full()
                .min_h_full()
                .w(w + px(32.))
                .h(h + px(32.))
                .flex()
                .items_center()
                .justify_center()
                .child(sheet),
        ),
    )
}
