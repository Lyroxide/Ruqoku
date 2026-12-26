use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    App, AppContext, Bounds, ContentMask, Context, Entity, Focusable, Hsla, IntoElement, Pixels, Rgba, Styled,
    Subscription, Task, Window, canvas, fill, point, px, size,
};

use ruqoku_core::band::Lines;
use ruqoku_core::comments::{self, Comment};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::history::Sequence;
use ruqoku_core::project::{ItemId, ReadError, WritingMode};
use ruqoku_editor::{DocConfig, DocModel, DocPos, EditorEvent, EditorPaper, EditorView, Translate};

use super::ends::{End, film, is_gone};
use super::view::{Look, ThreadView};
use crate::theme::{Chrome, over};

const STROKE: f32 = 2.0;

pub(super) enum Shown {
    Reading,
    Page(Page),
    Gone,
    Failed(String),
}

pub(super) struct Page {
    pub editor: Entity<EditorView>,
    _subs: [Subscription; 2],
}

enum Version {
    Open(u64),
    File(Option<Arc<Lines>>),
}

impl Version {
    fn holds(&self, now: &Version) -> bool {
        match (self, now) {
            (Version::Open(a), Version::Open(b)) => a == b,
            (Version::File(Some(a)), Version::File(Some(b))) => Arc::ptr_eq(a, b),
            (Version::File(None), Version::File(_)) => true,
            _ => false,
        }
    }
}

pub(super) struct Passage {
    pub end: End,
    pub shown: Shown,
    pub nth: u64,
    seen: Rc<Cell<Option<Bounds<Pixels>>>>,
    at: Range<Pos>,
    version: Version,
    reading: Task<()>,
}

impl Passage {
    pub fn page(&self) -> Option<&Page> {
        match &self.shown {
            Shown::Page(page) => Some(page),
            _ => None,
        }
    }

    pub fn seen(&self) -> Option<Bounds<Pixels>> {
        self.page().and(self.seen.get())
    }

    pub fn mark(&self, page: &Page, c: &Chrome, cx: &App) -> impl IntoElement + use<> {
        let (editor, at) = (page.editor.clone(), self.at.clone());
        let seen = self.seen.clone();
        let mode = editor.read(cx).mode();
        let about_words = !at.is_empty();
        let tint = if c.eink { c.foreshadowing.fill } else { c.foreshadowing.active };
        let ink = if about_words { film_over(tint, c.bg) } else { c.foreshadowing.line };
        canvas(
            move |bounds, _, cx| {
                editor.update(cx, |e, cx| {
                    let boxes = e.boxes_in_view(0, &at, cx);
                    let lines = e.page_box().map_or(bounds, |page| page.text.intersect(&bounds));
                    let shown = boxes.iter().map(|b| b.intersect(&lines)).filter(|b| !b.is_empty());
                    if let Some(all) = shown.reduce(|all, b| all.union(&b)) {
                        seen.set(Some(all));
                    }
                    (boxes, lines)
                })
            },
            move |_, (boxes, lines), window, _| {
                window.with_content_mask(Some(ContentMask { bounds: lines }), |window| {
                    for cell in boxes {
                        let area = if about_words { widened(cell, mode) } else { before(cell, mode) };
                        window.paint_quad(fill(area, ink));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

fn widened(cell: Bounds<Pixels>, mode: WritingMode) -> Bounds<Pixels> {
    let (x, y) = match mode {
        WritingMode::Vertical => (px(1.0), px(0.0)),
        WritingMode::Horizontal => (px(0.0), px(1.0)),
    };
    Bounds::from_corners(cell.origin - point(x, y), cell.bottom_right() + point(x, y))
}

fn before(cell: Bounds<Pixels>, mode: WritingMode) -> Bounds<Pixels> {
    let stroke = match mode {
        WritingMode::Vertical => size(cell.size.width, px(STROKE)),
        WritingMode::Horizontal => size(px(STROKE), cell.size.height),
    };
    Bounds::new(cell.origin, stroke)
}

fn film_over(tint: Hsla, page: Hsla) -> Hsla {
    let (tint, page) = (over(tint, page).to_rgb(), page.to_rgb());
    let ([r, g, b], a) = film([tint.r, tint.g, tint.b], [page.r, page.g, page.b]);
    Rgba { r, g, b, a }.into()
}

fn open_page(
    item: ItemId,
    doc: Document,
    at: Pos,
    look: Look,
    paper: Entity<EditorPaper>,
    window: &mut Window,
    cx: &mut Context<ThreadView>,
) -> Entity<EditorView> {
    let config = DocConfig { checks: Default::default(), ..DocConfig::default() };
    let model = cx.new(|_| DocModel::new(item, "", doc, true, config, Sequence::new()));
    cx.new(|cx| {
        let mut e =
            EditorView::with_sources(vec![model], look.mode, window, cx).with_zoom(look.zoom).with_paper(paper, cx);
        let at = DocPos::new(0, at);
        e.jump_to(at, cx);
        e.reveal_at_once(at, cx);
        e
    })
}

impl ThreadView {
    pub(super) fn show(&mut self, which: usize, end: Option<End>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(end) = end else {
            self.take_keys_from(which, window, cx);
            self.ends[which] = None;
            return;
        };
        let version = self.version_of(&end.doc, cx);
        let same_note = |p: &&mut Passage| p.end.doc == end.doc && p.end.note.id == end.note.id;
        if let Some(p) = self.ends[which].as_mut().filter(same_note) {
            let unchanged = p.end == end && p.version.holds(&version);
            (p.end, p.version) = (end, version);
            if unchanged {
                return;
            }
        } else {
            self.take_keys_from(which, window, cx);
            self.opened += 1;
            let (nth, seen) = (self.opened, Rc::default());
            let (at, reading) = (end.note.range(), Task::ready(()));
            self.ends[which] = Some(Passage { end, shown: Shown::Reading, nth, seen, at, version, reading });
        }
        self.read(which, window, cx);
    }

    fn version_of(&self, doc: &ItemId, cx: &mut Context<Self>) -> Version {
        self.project.update(cx, |m, cx| {
            let open = m.open_doc(doc).map(|d| d.read(cx).buffer().version());
            match open {
                Some(version) => Version::Open(version),
                None => Version::File(m.lines_of(std::slice::from_ref(doc), cx).pop().flatten()),
            }
        })
    }

    pub(super) fn read(&mut self, which: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.ends[which] else { return };
        let (id, note) = (p.end.doc.clone(), p.end.note.clone());
        let open = self.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone());
        if let Some(doc) = open {
            p.reading = Task::ready(());
            return self.take(which, doc, &note, window, cx);
        }
        let file = self.project.read(cx).project().body_file(&id);
        let read = cx.background_spawn(async move {
            let doc = file.read()?.doc;
            let mut own = [note];
            comments::reanchor_comments(&mut own, &doc);
            let [note] = own;
            Ok::<(Document, Comment), ReadError>((doc, note))
        });
        p.reading = cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |this: &mut Self, window, cx| match read {
                Ok((doc, note)) => this.take(which, doc, &note, window, cx),
                Err(e) => {
                    this.take_keys_from(which, window, cx);
                    if let Some(p) = &mut this.ends[which] {
                        p.shown = Shown::Failed(e.message(cx.lang()));
                    }
                    cx.notify();
                }
            });
        });
    }

    fn take(&mut self, which: usize, doc: Document, note: &Comment, window: &mut Window, cx: &mut Context<Self>) {
        let gone = is_gone(note);
        if gone {
            self.take_keys_from(which, window, cx);
        }
        let (look, paper) = (self.look, self.project.read(cx).paper.clone());
        let Some(p) = &mut self.ends[which] else { return };
        p.at = doc.clamp(note.start)..doc.clamp(note.end);
        cx.notify();
        if gone {
            p.shown = Shown::Gone;
            return;
        }
        if let Shown::Page(page) = &p.shown {
            let model = page.editor.read(cx).source(0).clone();
            if *model.read(cx).doc() != doc {
                model.update(cx, |m, cx| m.reset(doc, cx));
            }
            return;
        }
        let editor = open_page(p.end.doc.clone(), doc, p.at.start, look, paper, window, cx);
        let keys = editor.read(cx).focus_handle(cx);
        let subs = [
            cx.subscribe(&editor, move |this, _, ev: &EditorEvent, cx| this.page_event(which, ev, cx)),
            cx.on_focus(&keys, window, move |this: &mut Self, _, _| this.last_focused_end = which),
        ];
        p.shown = Shown::Page(Page { editor, _subs: subs });
        if self.last_focused_end == which && self.focus.is_focused(window) {
            keys.focus(window, cx);
        }
    }

    fn take_keys_from(&mut self, which: usize, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page(which).map(|p| p.editor.read(cx).focus_handle(cx));
        if page.is_some_and(|keys| keys.is_focused(window)) {
            self.last_focused_end = which;
            self.focus.focus(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell() -> Bounds<Pixels> {
        Bounds::new(point(px(100.0), px(40.0)), size(px(20.0), px(60.0)))
    }

    #[test]
    fn a_mark_is_a_little_wider_than_its_line_and_no_longer() {
        let down = widened(cell(), WritingMode::Vertical);
        assert_eq!(down, Bounds::new(point(px(99.0), px(40.0)), size(px(22.0), px(60.0))));
        let along = widened(cell(), WritingMode::Horizontal);
        assert_eq!(along, Bounds::new(point(px(100.0), px(39.0)), size(px(20.0), px(62.0))));
    }

    #[test]
    fn a_note_about_no_words_has_a_stroke_across_the_line() {
        assert_eq!(before(cell(), WritingMode::Vertical).size, size(px(20.0), px(STROKE)));
        assert_eq!(before(cell(), WritingMode::Horizontal).size, size(px(STROKE), px(60.0)));
    }

    #[test]
    fn a_text_is_read_again_only_once_it_changed() {
        let lines = Arc::new(Lines::default());
        let file = |lines: &Arc<Lines>| Version::File(Some(lines.clone()));
        assert!(Version::File(None).holds(&file(&lines)) && file(&lines).holds(&file(&lines)));
        assert!(!file(&lines).holds(&file(&Arc::new(Lines::default()))), "the file changed");
        assert!(Version::Open(3).holds(&Version::Open(3)) && !Version::Open(3).holds(&Version::Open(4)));
        assert!(!file(&lines).holds(&Version::Open(0)), "it was opened, and may have been written in");
    }
}
