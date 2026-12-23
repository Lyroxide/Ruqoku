//! What the band is drawn from: the Manuscript's chapters and scenes with
//! their lines on the ruler, and the notes in them. Each is made again only
//! once something in it changed.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Context, Entity, Hsla};

use ruqoku_core::band::{self, Bar, LINE, Lines, Plan};
use ruqoku_core::comments::{Comment, Kind};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{ItemId, ItemKind, Project, display_title};

use crate::project::ProjectModel;
use crate::widgets;

/// A folder right under the Manuscript, or the documents in none.
#[derive(Clone)]
pub(super) struct Chapter {
    pub id: Option<ItemId>,
    pub title: String,
    /// Its place among the Manuscript's children, from one.
    pub number: usize,
    items: Vec<ItemId>,
}

pub(super) struct Scene {
    pub id: ItemId,
    pub title: String,
    pub label: Option<Hsla>,
    pub status: Option<String>,
    pub lines: Arc<Lines>,
}

/// The tree under the Manuscript, by the project's revision.
struct Outline {
    revision: u64,
    lang: Lang,
    chapters: Rc<[Chapter]>,
    items: Rc<[ItemId]>,
}

impl Outline {
    fn of(p: &Project, lang: Lang) -> Outline {
        let mut chapters: Vec<Chapter> = Vec::new();
        for (i, id) in p.children(&p.manifest().manuscript).iter().enumerate() {
            let Some(item) = p.item(id) else { continue };
            if item.kind == ItemKind::Folder || !p.children(id).is_empty() {
                let items = p.subtree(id).into_iter().filter(|d| p.is_document(d)).collect();
                chapters.push(Chapter { id: Some(id.clone()), title: display_title(item, lang), number: i + 1, items });
            } else if p.is_document(id) {
                match chapters.last_mut() {
                    Some(loose) if loose.id.is_none() => loose.items.push(id.clone()),
                    _ => {
                        let items = vec![id.clone()];
                        chapters.push(Chapter { id: None, title: String::new(), number: i + 1, items });
                    }
                }
            }
        }
        let items = chapters.iter().flat_map(|c| c.items.iter().cloned()).collect();
        Outline { revision: p.revision(), lang, chapters: chapters.into(), items }
    }
}

/// What of a document the ruler goes by.
#[derive(Clone)]
struct Known {
    lines: Option<Arc<Lines>>,
    chars: Option<usize>,
}

impl PartialEq for Known {
    fn eq(&self, other: &Known) -> bool {
        let same = match (&self.lines, &other.lines) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same && self.chars == other.chars
    }
}

pub(super) struct Book {
    pub plan: Plan,
    pub chapters: Rc<[Chapter]>,
    pub scenes: Vec<Scene>,
    /// The bars of each scene.
    pub bars: Vec<Vec<Bar>>,
    /// About how many characters a bar stands for where scenes are told apart.
    pub bar_chars: usize,
    at: HashMap<ItemId, usize>,
    revision: u64,
    lang: Lang,
    open: usize,
    known: Vec<Known>,
}

impl Book {
    fn new(outline: &Outline, known: Vec<Known>, open: usize, width: f32, p: &Project) -> Book {
        let mut scenes = Vec::new();
        let mut layout = Vec::new();
        let mut of = outline.items.iter().zip(&known);
        for c in outline.chapters.iter() {
            let mut chapter = band::Chapter { titled: c.id.is_some(), scenes: Vec::new() };
            for (id, known) in of.by_ref().take(c.items.len()) {
                let Some(item) = p.item(id) else { continue };
                let lines = known.lines.clone().unwrap_or_default();
                let target = item.target.map_or(0, |t| t.chars());
                // A folder is a scene only for a text of its own.
                if item.kind == ItemKind::Folder && lines.is_empty() && target == 0 {
                    continue;
                }
                let chars = known.chars.unwrap_or_else(|| lines.chars());
                chapter.scenes.push(band::Scene { chars, target, lines: lines.len() });
                scenes.push(Scene {
                    id: id.clone(),
                    title: display_title(item, outline.lang),
                    label: widgets::item_label_color(p, item),
                    status: item.status.as_deref().and_then(|s| p.manifest().status(s)).map(|s| s.name.clone()),
                    lines,
                });
            }
            layout.push(chapter);
        }
        let plan = Plan::new(&layout, open, width);
        let placed = |i: usize| i < plan.scenes.len();
        let bars = scenes.iter().enumerate().filter(|(i, _)| placed(*i)).map(|(i, s)| plan.bars(i, &s.lines)).collect();
        let told_apart = (0..plan.scenes.len()).filter(|&i| plan.chapters[plan.scenes[i].chapter].open);
        let bar_chars = told_apart.map(|i| plan.lines_a_bar(i)).max().unwrap_or(1) * LINE;
        let at = scenes.iter().enumerate().map(|(i, s)| (s.id.clone(), i)).collect();
        Book {
            plan,
            chapters: outline.chapters.clone(),
            scenes,
            bars,
            bar_chars,
            at,
            revision: outline.revision,
            lang: outline.lang,
            open,
            known,
        }
    }

    pub fn scene_of(&self, id: &ItemId) -> Option<usize> {
        self.at.get(id).copied()
    }

    /// Where a place in a document is on the ruler.
    pub fn x_of(&self, id: &ItemId, pos: Pos) -> Option<f32> {
        let i = self.scene_of(id)?;
        self.plan.at(i, self.scenes[i].lines.at(pos))
    }

    pub fn written(&self) -> bool {
        self.scenes.iter().any(|s| !s.lines.is_empty())
    }
}

/// Keeps the [`Book`] as long as nothing it is made from changes.
#[derive(Default)]
pub(super) struct Shelf {
    outline: Option<Outline>,
    book: Option<Rc<Book>>,
    /// The chapter that lay open last, which stays open while the writer is in
    /// a text outside the Manuscript.
    last_open: Option<ItemId>,
}

impl Shelf {
    pub fn book(&self) -> Option<&Rc<Book>> {
        self.book.as_ref()
    }

    /// The book over `width`, with the chapter that holds `here` laid open if
    /// they don't all fit.
    pub fn bring(
        &mut self,
        project: &Entity<ProjectModel>,
        here: Option<&ItemId>,
        width: f32,
        lang: Lang,
        cx: &mut App,
    ) -> Rc<Book> {
        let p = project.read(cx).project();
        let revision = p.revision();
        let outline = match self.outline.take() {
            Some(o) if o.revision == revision && o.lang == lang => o,
            _ => Outline::of(p, lang),
        };
        let holding = |id: &ItemId| {
            outline.chapters.iter().position(|c| c.id.as_ref() == Some(id) || c.items.contains(id))
        };
        let open = here.and_then(holding).or_else(|| self.last_open.as_ref().and_then(holding)).unwrap_or(0);
        if let Some(id) = here.filter(|id| holding(id).is_some()) {
            self.last_open = Some(id.clone());
        }
        let items = outline.items.clone();
        let known: Vec<Known> = project.update(cx, |m, cx| {
            let basis = m.project().manifest().primary_count;
            let lines = m.lines_of(&items, cx);
            let known = items.iter().zip(lines).map(|(id, lines)| {
                Known { lines, chars: m.counts(id, cx).map(|c| c.primary(basis)) }
            });
            known.collect()
        });
        let same = |b: &&Rc<Book>| {
            b.revision == revision && b.lang == lang && b.open == open && b.plan.width == width && b.known == known
        };
        let book = match self.book.as_ref().filter(same) {
            Some(book) => book.clone(),
            None => Rc::new(Book::new(&outline, known, open, width, project.read(cx).project())),
        };
        self.outline = Some(outline);
        self.book = Some(book.clone());
        book
    }
}

/// Where foreshadowing pays off.
pub(super) struct Payoff {
    pub scene: usize,
    pub x: f32,
    pub quote: String,
}

/// A foreshadowing note, on the ruler.
pub(super) struct Planted {
    pub id: String,
    pub quote: String,
    pub scene: usize,
    pub x: f32,
    pub payoffs: Vec<Payoff>,
    pub done: bool,
}

/// A revision note, on the ruler.
pub(super) struct Tick {
    pub id: String,
    pub doc: ItemId,
    pub quote: String,
    pub scene: usize,
    pub x: f32,
    pub done: bool,
}

#[derive(Default)]
pub(super) struct Notes {
    pub planted: Vec<Planted>,
    pub ticks: Vec<Tick>,
}

/// Keeps the [`Notes`] while neither they nor the ruler change.
#[derive(Default)]
pub(super) struct Margin {
    of: Option<(Rc<Book>, u64)>,
    notes: Rc<Notes>,
}

impl Margin {
    pub fn notes(&self) -> &Rc<Notes> {
        &self.notes
    }

    pub fn bring(&mut self, project: &Entity<ProjectModel>, book: &Rc<Book>, cx: &mut App) -> Rc<Notes> {
        // Asking for what isn't read yet may move the version on, so it is
        // asked for first.
        let threads = project.update(cx, |m, cx| m.foreshadowing(cx));
        let version = project.read(cx).notes_version();
        if self.of.as_ref().is_some_and(|(b, v)| Rc::ptr_eq(b, book) && *v == version) {
            return self.notes.clone();
        }
        let notes = project.update(cx, |m, cx| {
            let planted = threads.iter().filter_map(|t| {
                let scene = book.scene_of(&t.doc)?;
                let note = now(m, &t.doc, &t.note, cx);
                let Kind::Foreshadowing { paid_off } = note.kind else { return None };
                let payoffs = m.payoffs_of(&t.doc, &note.id, cx);
                let payoffs = payoffs.iter().filter_map(|l| {
                    let scene = book.scene_of(&l.doc)?;
                    let link = now(m, &l.doc, &l.link, cx);
                    Some(Payoff { scene, x: book.x_of(&l.doc, link.start)?, quote: link.quote })
                });
                Some(Planted {
                    payoffs: payoffs.collect(),
                    x: book.x_of(&t.doc, note.start)?,
                    done: paid_off,
                    id: note.id,
                    quote: note.quote,
                    scene,
                })
            });
            let planted: Vec<Planted> = planted.collect();
            let mut ticks = Vec::new();
            for (scene, s) in book.scenes.iter().enumerate() {
                let of_doc = notes_now(m, &s.id, cx);
                ticks.extend(of_doc.into_iter().filter_map(|n| {
                    let Kind::Revision { resolved } = n.kind else { return None };
                    let x = book.x_of(&s.id, n.start)?;
                    Some(Tick { id: n.id, doc: s.id.clone(), quote: n.quote, scene, x, done: resolved })
                }));
            }
            Notes { planted, ticks }
        });
        self.of = Some((book.clone(), version));
        self.notes = Rc::new(notes);
        self.notes.clone()
    }
}

/// `note` as it stands in the document when that is open, where its place
/// moves with the text.
fn now(m: &ProjectModel, doc: &ItemId, note: &Comment, cx: &App) -> Comment {
    let open = m.open_doc(doc).and_then(|d| d.read(cx).comments().iter().find(|c| c.id == note.id).cloned());
    open.unwrap_or_else(|| note.clone())
}

fn notes_now(m: &mut ProjectModel, doc: &ItemId, cx: &mut Context<ProjectModel>) -> Vec<Comment> {
    match m.open_doc(doc) {
        Some(open) => open.read(cx).comments().to_vec(),
        None => m.notes_of(doc, cx).map(|n| n.to_vec()).unwrap_or_default(),
    }
}
