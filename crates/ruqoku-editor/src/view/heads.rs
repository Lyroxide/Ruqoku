//! The notes in the margin: the synopsis at the head of each document, and
//! the comments and links over the lines they are about, each joined to its
//! words by a thread. Only the notes near the view are looked for, however
//! long the text is. The ones at the caret or under the pointer are lit.

mod buttons;
mod drawing;
mod leaders;
mod placing;
mod plan;
mod sheet;
mod writing;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{App, Bounds, Context, MouseMoveEvent, Pixels, SharedString, Window};

use ruqoku_core::doc::Pos;
use ruqoku_core::project::WritingMode;
use ruqoku_core::theme::{Colors, NoteColors};
use ruqoku_text::{Affinity, Engine};

use super::geom::Geom;
use super::page::{self, HeadMode, Page};
use super::rows::RowRef;
use super::{DocPos, EditorEvent, EditorView, LinkAt, Meant};
use crate::colors::hsla;
use crate::config::{EditorConfig, Translate};
use drawing::{Dash, Thread};
use placing::{GAP, LINE, MOST, REACH, TAG, Want};
use plan::{Note, NoteId, Plan, Topic, number};
use sheet::{Sheet, Stand, name_mark, shown, stand};
use writing::{Hand, Inks, Paper};

pub(super) use drawing::Margin;

/// A note in the margin, or the round mark that stands for several, as last
/// painted.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadNote {
    /// Whose it is, among the documents shown.
    pub src: usize,
    /// The comments, by their ids: none for a synopsis.
    pub comments: Vec<String>,
    /// What shows of it, in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Whether it is folded into a round mark.
    pub folded: bool,
    /// How many of its lines are written, and how many it has.
    pub lines: (usize, usize),
    pub lit: bool,
}

/// Where a comment's words are in the view.
pub(super) struct Passage {
    pub src: usize,
    pub id: String,
    pub bounds: Bounds<Pixels>,
}

/// A note or a round mark on the screen.
#[derive(Clone)]
struct Shown {
    notes: Vec<NoteId>,
    folded: bool,
    lines: (usize, usize),
    /// Whether there is more to it than it shows.
    more: bool,
    /// Its whole box, across the lines and along them.
    across: (f32, f32),
    along: (f32, f32),
    /// What of it shows, in window coordinates.
    bounds: Bounds<Pixels>,
}

/// What the pointer is over: a note, or the slip that shows all of it.
#[derive(Clone, Debug, PartialEq)]
struct Over {
    /// The first of the notes there.
    note: NoteId,
    on_slip: bool,
    /// One of the several notes on the slip.
    entry: Option<NoteId>,
}

#[derive(Default)]
pub(super) struct Heads {
    /// What links lead to and pictures are called, by their notes' ids.
    names: Arc<HashMap<String, SharedString>>,
    plan: Option<Plan>,
    paper: Option<Paper>,
    shown: Vec<Shown>,
    lit: Vec<NoteId>,
    over: Option<Over>,
    /// Where the slip was last painted.
    slip: Option<Bounds<Pixels>>,
    /// The notes whose words the pointer was last over, and how far the view
    /// was scrolled then.
    pointed: Vec<NoteId>,
    pointed_at: f32,
    pub passages: Vec<Passage>,
}

impl Heads {
    /// Forgets the margin, which is gone or about other documents.
    pub fn put_away(&mut self) {
        *self = Heads { names: std::mem::take(&mut self.names), ..Heads::default() };
    }

    /// Whether the note of comment `id` is in the margin or folded into a
    /// mark there.
    pub fn has(&self, src: usize, id: &str) -> bool {
        let is = |n: &Note| n.id.src == src && n.id.comment.as_deref() == Some(id);
        self.plan.as_ref().is_some_and(|p| p.notes.iter().any(is))
    }

    pub fn lights(&self, src: usize, id: &str) -> bool {
        self.lit.iter().any(|n| n.src == src && n.comment.as_deref() == Some(id))
    }
}

impl Topic {
    fn colors(self, c: &Colors) -> Option<&NoteColors> {
        match self {
            Topic::Synopsis => None,
            Topic::Revision => Some(&c.revision),
            Topic::Foreshadowing => Some(&c.foreshadowing),
            Topic::Link => Some(&c.link),
            Topic::Illustration => Some(&c.illustration),
        }
    }

    fn name(self, cx: &App) -> SharedString {
        let name = match self {
            Topic::Synopsis => cx.t("head_notes.synopsis"),
            Topic::Revision => cx.t("head_notes.tag_revision"),
            Topic::Foreshadowing => cx.t("head_notes.foreshadowing"),
            Topic::Link => cx.t("head_notes.tag_link"),
            Topic::Illustration => cx.t("head_notes.tag_illustration"),
        };
        name.into()
    }

    /// What a round mark says that stands for one note. A synopsis keeps its
    /// name.
    fn letter(self, cx: &App) -> SharedString {
        let letter = match self {
            Topic::Synopsis => return self.name(cx),
            Topic::Revision => cx.t("head_notes.mark_revision"),
            Topic::Foreshadowing => cx.t("head_notes.mark_foreshadowing"),
            Topic::Link => cx.t("head_notes.mark_link"),
            Topic::Illustration => cx.t("head_notes.mark_illustration"),
        };
        letter.into()
    }

    /// The colours of what is written about it.
    fn inks(self, c: &Colors) -> Inks {
        let label = self.colors(c).map_or(c.ink2, |k| k.text);
        let body = match self {
            Topic::Synopsis => c.ink.mixed(0.82, c.page),
            Topic::Revision => c.ink,
            Topic::Foreshadowing | Topic::Link | Topic::Illustration => label,
        };
        Inks { label: hsla(label), body: hsla(body) }
    }

    /// How its threads are told apart in print.
    fn dash(self, c: &Colors) -> Dash {
        match self {
            Topic::Foreshadowing if c.eink => Some((5.0, 3.0)),
            Topic::Link | Topic::Illustration if c.eink => Some((2.0, 3.0)),
            _ => None,
        }
    }
}

impl Note {
    /// How a foreshadowing or a revision note stands.
    fn state(&self, cx: &App) -> Option<SharedString> {
        let state = match (self.topic, self.done) {
            (Topic::Foreshadowing, Some(true)) => cx.t("inspector.comments_paid_off"),
            (Topic::Foreshadowing, _) => cx.t("inspector.foreshadowing_open"),
            (Topic::Revision, Some(true)) => cx.t("inspector.comments_resolved"),
            _ => return None,
        };
        Some(state.into())
    }

    /// The parts of its label. The margin has the number at the thread
    /// instead.
    fn label(&self, numbered: bool, cx: &App) -> Vec<SharedString> {
        let number = self.number.filter(|_| numbered).map(|n| n.to_string().into());
        [Some(self.topic.name(cx)), number, self.state(cx)].into_iter().flatten().collect()
    }

    /// What it is called where it can't be seen.
    fn spoken(&self, cx: &App) -> String {
        let label = self.label(true, cx);
        label.iter().chain([&self.text]).map(|s| s.to_string()).collect::<Vec<String>>().join(" ")
    }

    fn is_open_foreshadowing(&self) -> bool {
        self.topic == Topic::Foreshadowing && self.done != Some(true)
    }
}

/// A text of several paragraphs, as one.
fn flowed(text: &str) -> SharedString {
    if !text.trim().contains('\n') {
        return SharedString::from(text.trim().to_owned());
    }
    let mut out = String::with_capacity(text.len());
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(last) = out.chars().last() {
            out.push(if last.is_ascii() { ' ' } else { '\u{3000}' });
        }
        out.push_str(line);
    }
    out.into()
}

impl EditorView {
    /// Tells what the links lead to and what the pictures are called, by
    /// their notes' ids, for the notes that say nothing of their own.
    pub fn set_note_names(&mut self, names: Arc<HashMap<String, SharedString>>, cx: &mut Context<Self>) {
        if self.heads.names != names {
            self.heads.names = names;
            cx.notify();
        }
    }

    /// The notes in the margin that show, as last painted, in the order of
    /// the text.
    pub fn head_notes(&self) -> Vec<HeadNote> {
        let note = |s: &Shown| HeadNote {
            src: s.notes[0].src,
            comments: s.notes.iter().filter_map(|n| n.comment.clone()).collect(),
            bounds: s.bounds,
            folded: s.folded,
            lines: s.lines,
            lit: s.notes.iter().any(|n| self.heads.lit.contains(n)),
        };
        self.heads.shown.iter().map(note).collect()
    }

    /// Finds the notes near the view their places and draws the margin with
    /// them. Rows are laid out for it, so it comes before anything is drawn
    /// where the text is scrolled to.
    pub(super) fn write_margin(
        &mut self,
        g: &Geom,
        engine: &Engine,
        colors: &Colors,
        cx: &mut App,
    ) -> Option<Margin> {
        let Some(page) = g.page.filter(|p| p.head.mode != HeadMode::None) else {
            self.heads.put_away();
            return None;
        };
        let hand = Hand::new(self.mode, cx);
        let plan = self.plan_margin(&page, &hand, g, engine, cx);
        let paper = Paper {
            mode: self.mode,
            along: g.origin_inline - page.start,
            across: match self.mode {
                WritingMode::Vertical => g.origin_block + g.lead,
                WritingMode::Horizontal => g.origin_block - g.lead,
            },
        };
        let thread = Thread { paper, scale: g.scale, hair: g.hair() };
        let past_the_edge = plan.base - g.snap(self.scroll) + g.lead;
        let stands: Vec<Stand> =
            plan.spots.iter().map(|s| stand(&plan, s, past_the_edge, &page, &thread, &hand, g.viewport, cx)).collect();
        self.heads.shown = shown(&plan, &stands, &paper, g.viewport);
        self.heads.paper = Some(paper);
        self.heads.plan = Some(plan);
        self.light(cx);
        let plan = self.heads.plan.as_ref()?;
        let sheet =
            Sheet { plan, stands: &stands, page: &page, view: g.viewport, thread: &thread, hand: &hand, colors };
        let pointed = self.heads.over.as_ref().map(|o| &o.note);
        Some(sheet::draw(&sheet, &self.heads.lit, pointed, cx))
    }

    /// The part of the text in view and near enough that a note about it could
    /// stand in it. It moves on by whole lines.
    fn near_view(&self, g: &Geom) -> (f32, f32) {
        let longest = TAG + MOST as f32 * LINE + GAP;
        let pitch = g.style.pitch;
        let reach = (g.viewport / 2.0).max(REACH * pitch + longest);
        let edge = self.scroll - g.lead;
        let line = |at: f32| (at / pitch).floor() * pitch;
        (line(edge - reach), line(edge + g.viewport + reach) + pitch)
    }

    /// The rows that are near the view, laid out.
    fn rows_near(&mut self, g: &Geom, engine: &Engine, cx: &App) -> Range<usize> {
        let mut near = 0..0;
        for _ in 0..4 {
            let total = self.rows.total();
            let (base, end) = self.near_view(g);
            let first = self.rows.at(base - 1.0);
            // One without a title takes no room before its first paragraph.
            let first = match self.rows.locate(first) {
                RowRef::Para(src, 0) => self.rows.heading_row(src),
                _ => first,
            };
            near = first..(self.rows.at(end) + 1).min(self.rows.len());
            for row in near.clone() {
                self.layout_row(row, g, engine, cx);
            }
            if self.rows.total() == total {
                break;
            }
        }
        near
    }

    fn plan_margin(&mut self, page: &Page, hand: &Hand, g: &Geom, engine: &Engine, cx: &mut App) -> Plan {
        let rows = self.rows_near(g, engine, cx);
        let (base, end) = self.near_view(g);
        let marks = page.head.mode == HeadMode::Mini;
        let mut notes = self.notes_in(rows, (base, end), g, engine, cx);
        number(&mut notes);
        for n in &mut notes {
            if !marks {
                n.whole = hand.body(&n.text, page.head.length, None, cx).line_count();
            }
            n.want.lines = n.whole.min(MOST);
            if n.topic == Topic::Synopsis && self.mode == WritingMode::Vertical {
                n.want.folded = Some(name_mark(hand, cx));
            }
        }
        let first_line = 6.0 - g.lead;
        let text_end = page.lead + self.rows.total().max(page.least()) + page.trail - 10.0 - g.lead;
        let bounds = placing::Bounds {
            marks,
            pitch: g.style.pitch,
            from: if base <= 0.0 { first_line - base } else { f32::NEG_INFINITY },
            to: if end >= self.rows.total() - 0.5 { text_end - base } else { f32::INFINITY },
        };
        let edge = self.scroll - g.lead;
        let plan = Plan { mode: self.mode, length: page.head.length, bounds, base, end, notes, spots: Vec::new() };
        plan.settled(self.heads.plan.as_ref(), (edge, edge + g.viewport))
    }

    /// The notes that the margin shows of the lines from `base` to `end`, all
    /// of them in `rows`, in the order of the text. A line has all its notes or
    /// none, so that their numbers stay as they are while the view moves.
    fn notes_in(
        &mut self,
        rows: Range<usize>,
        (base, end): (f32, f32),
        g: &Geom,
        engine: &Engine,
        cx: &App,
    ) -> Vec<Note> {
        let near = -0.5..end - base - 0.5;
        let on = cx.global::<EditorConfig>().settings().head_notes;
        let vertical = self.mode == WritingMode::Vertical;
        let start = g.page.map_or(0.0, |p| p.start);
        let mut notes = Vec::new();
        for row in rows {
            let top = self.rows.start(row) - base;
            let (src, para) = match self.rows.locate(row) {
                RowRef::Para(src, para) => (src, para),
                RowRef::Heading(src) => {
                    let at = top + g.band_before(src) + g.box_start(0) + if vertical { 4.0 } else { 6.0 };
                    let written = |t: &&SharedString| on.synopsis && near.contains(&at) && !t.trim().is_empty();
                    if let Some(text) = self.synopses.get(src).and_then(Option::as_ref).filter(written) {
                        notes.push(Note {
                            id: NoteId { src, comment: None },
                            topic: Topic::Synopsis,
                            done: None,
                            text: flowed(text),
                            passage: 0.0,
                            number: None,
                            whole: 1,
                            row: at,
                            want: Want { at, stem: None, rank: 2, lines: 1, folded: None },
                        });
                    }
                    continue;
                }
            };
            let comments = self.source(src).read(cx).comments();
            let here = &comments[comments.partition_point(|c| c.start.para < para)..];
            let here = &here[..here.partition_point(|c| c.start.para == para)];
            if here.is_empty() || self.hidden(src, para) {
                continue;
            }
            let Some(l) = self.layout_row(row, g, engine, cx) else { continue };
            let last = l.line_count() - 1;
            let len = l.line_range(last).end;
            let offset = |p: Pos| self.layout_offset(src, p).min(len);
            // A passage may start with what takes no room at the end of the
            // line before the one its words are on.
            let line_at = |at: f32| (((at - top) / g.style.pitch).max(0.0) as usize).min(last);
            let from = l.line_range(line_at(0.0).saturating_sub(1)).start;
            let to = l.line_range(line_at(end - base)).end;
            let first = here.partition_point(|c| offset(c.start) < from);
            let past = here.partition_point(|c| offset(c.start) <= to);
            for c in here[first..past].iter().filter(|c| page::shown(&on, &c.kind)) {
                let from = offset(c.start);
                let to = if c.end.para == para { offset(c.end) } else { len };
                let words = l.range_rects(from..to).into_iter().find(|(_, i0, i1)| i1 - i0 > 2.0);
                let (line, i0, i1) = words.unwrap_or_else(|| {
                    let c = l.caret(from, Affinity::Downstream);
                    (c.line, c.inline, c.inline)
                });
                let line_start = top + line as f32 * g.style.pitch;
                if !near.contains(&line_start) {
                    continue;
                }
                let stem = line_start + g.half_gap();
                let topic = Topic::of(&c.kind);
                let done = c.done();
                let gives_way = done == Some(true) || matches!(topic, Topic::Link | Topic::Illustration);
                let text = if c.body.trim().is_empty() {
                    let name = self.heads.names.get(&c.id).cloned();
                    name.unwrap_or_else(|| flowed(&c.quote))
                } else {
                    flowed(&c.body)
                };
                notes.push(Note {
                    id: NoteId { src, comment: Some(c.id.clone()) },
                    topic,
                    done,
                    text,
                    passage: start + if vertical { i0 - 2.0 } else { i1 + 2.0 },
                    number: None,
                    whole: 1,
                    row: line_start,
                    want: Want {
                        at: stem - TAG / 2.0,
                        stem: Some(stem),
                        rank: if gives_way { 3 } else { 1 },
                        lines: 1,
                        folded: None,
                    },
                });
            }
        }
        // A synopsis starts further in than a note on the first line, where
        // no title keeps them apart.
        notes.sort_by(|a, b| a.want.at.total_cmp(&b.want.at));
        notes
    }

    /// Finds which notes are lit: what the pointer is over, or else the
    /// comment chosen in the panel, or else the nearest to the caret in its
    /// paragraph.
    fn light(&mut self, cx: &App) {
        let there = |o: &Over| self.heads.shown.iter().any(|s| s.notes[0] == o.note && s.notes.contains(o.lit()));
        if !self.heads.over.as_ref().is_some_and(there) {
            self.heads.over = None;
        }
        self.heads.lit = match &self.heads.over {
            Some(Over { entry: Some(one), .. }) => vec![one.clone()],
            Some(over) => {
                let shown = self.heads.shown.iter().find(|s| s.notes[0] == over.note);
                shown.map_or_else(Vec::new, |s| s.notes.clone())
            }
            None if !self.heads.pointed.is_empty() && self.heads.pointed_at == self.scroll => {
                self.heads.pointed.clone()
            }
            None => self.notes_at_caret(cx),
        };
    }

    fn notes_at_caret(&self, cx: &App) -> Vec<NoteId> {
        let on = cx.global::<EditorConfig>().settings().head_notes;
        let h = self.sel.head;
        let mut nearest = Vec::new();
        let mut least = usize::MAX;
        for c in self.source(h.src).read(cx).comments().iter().filter(|c| c.touches_para(h.pos.para)) {
            if !page::shown(&on, &c.kind) {
                continue;
            }
            let from = if c.start.para == h.pos.para { c.start.off } else { 0 };
            let to = if c.end.para == h.pos.para { c.end.off } else { usize::MAX };
            let away = from.saturating_sub(h.pos.off).max(h.pos.off.saturating_sub(to));
            if away < least {
                nearest.clear();
                least = away;
            }
            if away == least {
                nearest.push(c.id.as_str());
            }
        }
        let note = |id: &str| NoteId { src: h.src, comment: Some(id.to_owned()) };
        if let Some(chosen) = self.active_comment.as_deref().filter(|id| !nearest.contains(id)) {
            let plan = self.heads.plan.as_ref();
            let found = plan.and_then(|p| p.notes.iter().find(|n| n.id.comment.as_deref() == Some(chosen)));
            if let Some(n) = found {
                return vec![n.id.clone()];
            }
        }
        nearest.into_iter().map(note).collect()
    }

    /// Lights the notes whose words the pointer is over.
    pub(super) fn point_at_passage(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let free = ev.pressed_button.is_none() && self.selecting.is_none();
        let shows = free && self.geom.as_ref().is_some_and(|g| g.shows(ev.position));
        let mut under: Vec<NoteId> = Vec::new();
        for p in self.heads.passages.iter().filter(|p| shows && p.bounds.contains(&ev.position)) {
            let id = NoteId { src: p.src, comment: Some(p.id.clone()) };
            if !under.contains(&id) {
                under.push(id);
            }
        }
        self.light_passages(under, cx);
    }

    pub(super) fn leave_passages(&mut self, cx: &mut Context<Self>) {
        self.light_passages(Vec::new(), cx);
    }

    fn light_passages(&mut self, under: Vec<NoteId>, cx: &mut Context<Self>) {
        let scrolled = !under.is_empty() && self.heads.pointed_at != self.scroll;
        self.heads.pointed_at = self.scroll;
        if self.heads.pointed != under || scrolled {
            self.heads.pointed = under;
            cx.notify();
        }
    }

    /// The writer pressed a note: a link leads where it points, and anything
    /// else is shown in the panel by the host.
    fn open_notes(&mut self, ids: &[NoteId], anchor: Bounds<Pixels>, cx: &mut Context<Self>) {
        let Some(src) = ids.first().map(|n| n.src).filter(|&src| src < self.sources.len()) else { return };
        let model = self.source(src).read(cx);
        let one = match ids {
            [NoteId { comment: Some(id), .. }] => model.comments().iter().find(|c| c.id == *id),
            _ => None,
        };
        let link = one.and_then(|c| {
            Some(LinkAt {
                start: DocPos::new(src, c.start),
                end: DocPos::new(src, c.end),
                note: c.id.clone(),
                target: c.target()?.clone(),
                anchor,
                mode: self.mode,
            })
        });
        let ev = match link {
            Some(link) => EditorEvent::Open(Meant::Link(link)),
            None => EditorEvent::NoteOpened {
                item: model.item().clone(),
                comments: ids.iter().filter_map(|n| n.comment.clone()).collect(),
            },
        };
        cx.emit(ev);
    }
}

impl Over {
    /// One of the notes that are lit for it.
    fn lit(&self) -> &NoteId {
        self.entry.as_ref().unwrap_or(&self.note)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext, TestAppContext, px, size};

    use ruqoku_core::comments::Kind;
    use ruqoku_core::history::Sequence;
    use ruqoku_core::notation;
    use ruqoku_core::project::ItemId;
    use ruqoku_core::settings::AppSettings;

    use super::*;
    use crate::model::{DocConfig, DocModel};

    #[gpui::test]
    fn only_notes_near_the_view_are_looked_for_and_keep_their_numbers(cx: &mut TestAppContext) {
        const NOTES: usize = 100;
        let model = cx.update(|cx| {
            let fonts = ruqoku_text::FontRegistry::bundled().unwrap();
            cx.set_global(EditorConfig::new(AppSettings::default(), fonts.into()));
            crate::keymap::install_defaults(cx);
            // One paragraph, with two notes on every fifth line or so.
            let doc = notation::read_document(&"あ".repeat(60 * NOTES));
            let item = ItemId::parse("doc").unwrap();
            cx.new(|_| DocModel::new(item, "", doc, false, DocConfig::default(), Sequence::new()))
        });
        model.update(cx, |m, cx| {
            for k in 0..NOTES {
                let from = 3 * (120 * (k / 2) + 4 * (k % 2));
                m.add_comment(Pos::new(0, from)..Pos::new(0, from + 3), Kind::REVISION, "短く".into(), cx);
            }
        });
        for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
            let docs = vec![model.clone()];
            let window = cx.open_window(size(px(800.0), px(600.0)), move |window, cx| {
                EditorView::with_sources(docs, mode, window, cx)
            });
            let mut numbers: HashMap<NoteId, Option<usize>> = HashMap::new();
            for step in 0..60 {
                window.update(cx, |v, _, _| v.set_scroll(step as f32 * 211.0)).unwrap();
                cx.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .unwrap();
                window
                    .update(cx, |v, _, _| {
                        let notes = &v.heads.plan.as_ref().expect("a margin").notes;
                        assert!(notes.len() < NOTES / 2, "{mode:?}: {} at step {step}", notes.len());
                        for n in notes {
                            let first = *numbers.entry(n.id.clone()).or_insert(n.number);
                            assert_eq!(n.number, first, "{mode:?}: {:?} at step {step}", n.id);
                        }
                    })
                    .unwrap();
            }
            assert_eq!(numbers.len(), NOTES, "{mode:?}: each was near the view once");
            assert!(numbers.values().any(|n| *n == Some(2)), "{mode:?}: some share a line");
        }
    }

    #[test]
    fn a_note_of_several_paragraphs_is_written_as_one() {
        assert_eq!(flowed(" 朝の駅で会う。 ").to_string(), "朝の駅で会う。");
        assert_eq!(flowed("朝の駅。\n\n　夜の港。\n").to_string(), "朝の駅。\u{3000}夜の港。");
        assert_eq!(flowed("He leaves.\nShe stays.").to_string(), "He leaves. She stays.");
    }
}
