use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Bounds, Context, Hsla, Pixels, Point, Window, point};

use ruqoku_core::doc::Pos;
use ruqoku_core::names::{Name, NameIndex, NameMatch};
use ruqoku_core::project::{ItemId, WritingMode};
use ruqoku_text::layout::ParagraphLayout;

use super::element::Frame;
use super::geom::{Geom, HAIR, Scrolled};
use super::links::{Meant, Pointed};
use super::{DocPos, EditorView};
use crate::glyphs::GlyphCtx;

/// How a name in the text is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameLine {
    /// Not at all: its page is named earlier in the document. Under the
    /// pointer it is dotted like the first.
    Unseen,
    Dotted,
    /// A solid line in ink, and a film over the word: its page is one of
    /// those whose every use is marked.
    Solid,
}

/// A name in a frame, once for each line it runs over.
#[derive(Clone, Debug, PartialEq)]
pub struct NameMark {
    pub start: DocPos,
    pub end: DocPos,
    /// The names written so, one for each page that claims them, but for
    /// the page shown.
    pub names: Arc<[Name]>,
    pub line: NameLine,
    /// The underline.
    pub bounds: Bounds<Pixels>,
    /// The name on this line, from the side its ruby is on to the far
    /// edge of its underline: where the pointer points at it.
    pub hit_area: Bounds<Pixels>,
}

/// A name the writer means: the one the pointer rests on, or the one at
/// the caret.
#[derive(Clone, Debug, PartialEq)]
pub struct NameAt {
    pub start: DocPos,
    pub end: DocPos,
    /// The names written so, one for each page that claims them, but for
    /// the page shown.
    pub names: Arc<[Name]>,
    /// In window coordinates, what anything shown about the name must
    /// leave clear: the name on the line the pointer is on, or the line at
    /// the caret, from its ruby to its underline.
    pub anchor: Bounds<Pixels>,
    pub mode: WritingMode,
}

impl NameAt {
    /// The pages the name stands for, each once: those it is the title of
    /// first, then the others in tree order.
    pub fn pages(&self) -> Vec<ItemId> {
        let (titles, aliases): (Vec<&Name>, Vec<&Name>) = self.names.iter().partition(|n| n.is_title);
        let mut pages: Vec<ItemId> = Vec::new();
        for n in titles.into_iter().chain(aliases) {
            if !pages.contains(&n.page) {
                pages.push(n.page.clone());
            }
        }
        pages
    }
}

/// Where a document first names each page, as far as it has been read.
#[derive(Default)]
pub(super) struct FirstUses {
    stamp: u64,
    /// How many of its paragraphs have been read.
    read: usize,
    at: HashMap<ItemId, Pos>,
}

impl FirstUses {
    /// Forgets the document from paragraph `para` on, where it changed.
    pub(super) fn forget_from(&mut self, para: usize) {
        if para < self.read {
            self.read = para;
            self.at.retain(|_, at| at.para < para);
        }
    }

    fn read_on(&mut self, para: usize, found: &[NameMatch]) {
        for m in found {
            for n in m.names.iter() {
                self.at.entry(n.page.clone()).or_insert(Pos::new(para, m.range.start));
            }
        }
        self.read = para + 1;
    }

    fn holds(&self, m: &NameMatch, at: Pos) -> bool {
        m.names.iter().any(|n| self.at.get(&n.page) == Some(&at))
    }
}

/// How many paragraphs a frame reads for first uses. A jump far ahead takes
/// a few frames to catch up, rather than one long one.
const READ_AT_ONCE: usize = 400;

impl EditorView {
    /// Underlines the names of `index` in every document shown, but for a
    /// page's own names on itself. An index with the stamp of the one in
    /// use changes nothing.
    pub fn set_names(&mut self, index: Arc<NameIndex>, cx: &mut Context<Self>) {
        if index.stamp() != self.names.stamp() {
            self.names = index;
            cx.notify();
        }
    }

    /// The names a frame painted at `bounds` underlines.
    pub fn name_marks(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Vec<NameMark> {
        let names = self.prepare_frame(bounds, window, cx).names;
        names.into_iter().filter(|m| m.line != NameLine::Unseen).collect()
    }

    /// Reads document `src` for the first uses of names, down to paragraph
    /// `last`. False while there is more to read.
    pub(super) fn read_first_uses(&mut self, src: usize, last: usize, cx: &App) -> bool {
        let stamp = self.names.stamp();
        self.first_uses.resize_with(self.sources.len(), FirstUses::default);
        if self.first_uses[src].stamp != stamp {
            self.first_uses[src] = FirstUses { stamp, ..FirstUses::default() };
        }
        let (from, to) = (self.first_uses[src].read, (last + 1).min(self.rows.paras(src)));
        for para in from..to.min(from + READ_AT_ONCE) {
            let found = self.names_in(self.rows.para_row(src, para), src, cx);
            self.first_uses[src].read_on(para, &found);
        }
        self.first_uses[src].read >= to
    }

    /// How the name at `at` is marked, if at all: `None` where names are not
    /// underlined.
    pub(super) fn name_line(&self, m: &NameMatch, at: DocPos, shown: bool, every: bool) -> Option<NameLine> {
        if self.traced.as_ref().is_some_and(|pages| m.names.iter().any(|n| pages.contains(&n.page))) {
            return Some(NameLine::Solid);
        }
        let pointed_at = matches!(&self.pointed, Pointed::On { meant: Meant::Name(n), .. } if n.start == at);
        let first = || self.first_uses.get(at.src).is_some_and(|f| f.holds(m, at.pos));
        shown.then(|| if every || pointed_at || first() { NameLine::Dotted } else { NameLine::Unseen })
    }

    pub(super) fn names_in(&mut self, row: usize, src: usize, cx: &App) -> Arc<[NameMatch]> {
        let stamp = self.names.stamp();
        if let Some(found) = self.rows.names(row, stamp) {
            return found;
        }
        let page = self.source(src).read(cx).item();
        let text = &self.rows.row(row).para.text;
        let found: Arc<[NameMatch]> =
            self.names.find(text).into_iter().filter_map(|m| without_own_page(m, page)).collect();
        self.rows.set_names(row, stamp, found.clone());
        found
    }

    /// The name at the caret, underlined or not: the one the caret is in or
    /// at either end of, the earlier where two meet. None while text is
    /// composed or the ruby or note box is open, and before the view is
    /// first painted.
    pub fn name_at_caret(&mut self, cx: &mut Context<Self>) -> Option<NameAt> {
        let free = self.composing.is_none() && self.ruby.is_none() && self.comment.is_none();
        let g = self.geom.clone().filter(|_| free)?;
        self.sync(cx);
        let h = self.sel.head;
        let row = self.rows.para_row(h.src, h.pos.para);
        let found = self.names_in(row, h.src, cx);
        let m = found.iter().find(|m| m.range.start <= h.pos.off && h.pos.off <= m.range.end)?;
        let l = self.layout_of(h.src, h.pos.para, cx)?;
        let c = l.caret(h.pos.off, self.aff);
        let at = |off| DocPos::new(h.src, Pos::new(h.pos.para, off));
        Some(NameAt {
            start: at(m.range.start),
            end: at(m.range.end),
            names: m.names.clone(),
            anchor: hit_area(&g, &l, c.line, c.inline, c.inline, self.rows.start(row), self.scroll),
            mode: self.mode,
        })
    }

    pub(super) fn name_under(&self, p: Point<Pixels>) -> Option<NameAt> {
        let m = self.painted_names.iter().find(|m| m.hit_area.contains(&p))?;
        Some(NameAt { start: m.start, end: m.end, names: m.names.clone(), anchor: m.hit_area, mode: self.mode })
    }
}

/// How thick the line under a name is, in whole pixels of the screen. Dots
/// of a single one would hardly be seen.
fn thickness(g: &Geom, line: NameLine) -> f32 {
    let wanted = if line == NameLine::Solid { 2.0 } else { 1.5 };
    g.thick_after((wanted * g.scale).ceil().max(2.0))
}

pub(super) fn hit_area(
    g: &Geom,
    l: &ParagraphLayout,
    line: usize,
    i0: f32,
    i1: f32,
    pb: f32,
    scroll: f32,
) -> Bounds<Pixels> {
    let (_, e1) = l.line_em(line);
    let under = HAIR + thickness(g, NameLine::Dotted) / g.scale + 1.0;
    g.rect(i0, i1, pb + line as f32 * l.pitch, pb + e1 + under, scroll)
}

fn without_own_page(m: NameMatch, page: &ItemId) -> Option<NameMatch> {
    if m.names.iter().all(|n| n.page != *page) {
        return Some(m);
    }
    let names: Arc<[Name]> = m.names.iter().filter(|n| n.page != *page).cloned().collect();
    (!names.is_empty()).then_some(NameMatch { range: m.range, names })
}

#[allow(clippy::too_many_arguments, reason = "internal helper taking frame and layout geometry")]
pub(super) fn emit_names(
    f: &mut Frame,
    found: &[NameMatch],
    covered: &[std::ops::Range<usize>],
    src: usize,
    para: usize,
    l: &ParagraphLayout,
    pb: f32,
    c: &GlyphCtx<Scrolled>,
    marked: impl Fn(&NameMatch) -> Option<NameLine>,
) {
    if found.is_empty() || l.lines.is_empty() || l.clusters.is_empty() {
        return;
    }
    let (g, scroll) = (c.place.geom, c.place.scroll);
    let (_, cb0) = g.unmap(c.cull.origin, scroll);
    let (_, cb1) = g.unmap(point(c.cull.right(), c.cull.bottom()), scroll);
    let (cull_min, cull_max) = (cb0.min(cb1), cb0.max(cb1));
    let pitch = l.pitch.max(1.0);
    let first_line = (((cull_min - pb - 4.0) / pitch).floor().max(0.0) as usize).saturating_sub(1).min(l.lines.len());
    let last_line = ((((cull_max - pb) / pitch).ceil().max(0.0) as usize) + 2).min(l.lines.len());
    if first_line >= last_line {
        return;
    }
    let vis_start = l.lines[first_line].start;
    let vis_end = l.lines[last_line - 1].end;
    let start_idx = found.partition_point(|m| m.range.end <= vis_start);
    let mut cluster_cursor = l.lines[first_line].first_cluster;
    let film = Hsla { a: f.ink.a * 0.09, ..f.ink };

    type Ends = (DocPos, DocPos);
    let mut push_run = |ln: usize, i0: f32, i1: f32, (start, end): Ends, names: &Arc<[Name]>, line: NameLine| {
        let em = l.line_em(ln);
        let thick = thickness(g, line);
        let bounds = g.line(i0, i1, pb + g.after(em.1, thick), thick, scroll);
        if c.cull.intersects(&bounds) {
            if line == NameLine::Solid {
                let (b0, b1) = g.marked(em);
                f.fill(g.band(i0, i1, (pb + b0, pb + b1), scroll), film);
            }
            let (names, hit_area) = (names.clone(), hit_area(g, l, ln, i0, i1, pb, scroll));
            f.names.push(NameMark { start, end, names, line, bounds, hit_area });
        }
    };

    for m in &found[start_idx..] {
        if m.range.start >= vis_end {
            break;
        }
        let Some(mark) = marked(m) else { continue };
        let in_a_link = covered.iter().any(|r| r.start < m.range.end && m.range.start < r.end);
        if in_a_link && mark != NameLine::Solid {
            continue;
        }
        if cluster_cursor < l.clusters.len() && (l.clusters[cluster_cursor].end as usize) <= m.range.start {
            cluster_cursor += l.clusters[cluster_cursor..].partition_point(|cl| (cl.end as usize) <= m.range.start);
        }
        let at = |off| DocPos::new(src, Pos::new(para, off));
        let ends = (at(m.range.start), at(m.range.end));
        let mut cur: Option<(usize, f32, f32)> = None;
        let mut ci = cluster_cursor;
        while let Some(cl) = l.clusters.get(ci) {
            if (cl.start as usize) >= m.range.end {
                break;
            }
            let line = cl.line as usize;
            match &mut cur {
                Some((ln, i0, i1)) if *ln == line => {
                    *i0 = i0.min(cl.inline0);
                    *i1 = i1.max(cl.inline1);
                }
                Some((ln, i0, i1)) => {
                    push_run(*ln, *i0, *i1, ends, &m.names, mark);
                    cur = Some((line, cl.inline0, cl.inline1));
                }
                None => cur = Some((line, cl.inline0, cl.inline1)),
            }
            ci += 1;
        }
        if let Some((ln, i0, i1)) = cur {
            push_run(ln, i0, i1, ends, &m.names, mark);
        }
        cluster_cursor = ci.saturating_sub(1);
    }
}
