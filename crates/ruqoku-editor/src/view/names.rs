//! Names underlined in the prose. A paragraph is searched for the names of
//! the project's name pages the first time it is painted, and again only
//! once it or the names change.

use std::sync::Arc;

use gpui_kit::{App, Bounds, Context, Pixels, Window, point};

use ruqoku_core::doc::Pos;
use ruqoku_core::names::{Name, NameIndex, NameMatch};
use ruqoku_core::project::ItemId;
use ruqoku_text::layout::ParagraphLayout;

use super::element::{Frame, GlyphCtx};
use super::{DocPos, EditorView};

/// A name a frame underlines, once for each line it runs over.
#[derive(Clone, Debug, PartialEq)]
pub struct NameMark {
    pub start: DocPos,
    pub end: DocPos,
    /// The names written so, one for each page that claims them, but for
    /// the page shown.
    pub names: Arc<[Name]>,
    /// The underline.
    pub bounds: Bounds<Pixels>,
}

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

    /// The names a frame painted at `bounds` underlines. Tests read them;
    /// painting never calls it.
    pub fn name_marks(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Vec<NameMark> {
        self.prepare_frame(bounds, window, cx).names
    }

    /// The names in `row`, a paragraph of `src`, less those of the
    /// document's own page: found once, and kept with the row until its
    /// paragraph or the index changes.
    pub(super) fn names_in(&mut self, row: usize, src: usize, cx: &App) -> Arc<[NameMatch]> {
        let stamp = self.names.stamp();
        if let Some(found) = self.rows.names(row, stamp) {
            return found;
        }
        let page = self.source(src).read(cx).item();
        let found: Arc<[NameMatch]> =
            self.names.find(&self.rows.row(row).para.text).into_iter().filter_map(|m| others(m, page)).collect();
        self.rows.set_names(row, stamp, found.clone());
        found
    }
}

/// `m` for the pages other than `page`, if any claim it.
fn others(m: NameMatch, page: &ItemId) -> Option<NameMatch> {
    if m.names.iter().all(|n| n.page != *page) {
        return Some(m);
    }
    let names: Arc<[Name]> = m.names.iter().filter(|n| n.page != *page).cloned().collect();
    (!names.is_empty()).then_some(NameMatch { range: m.range, names })
}

/// Underlines `found`, the names in paragraph `para` of `src`, on the side
/// of each line away from its ruby and emphasis dots.
pub(super) fn emit_names(
    f: &mut Frame,
    found: &[NameMatch],
    src: usize,
    para: usize,
    l: &ParagraphLayout,
    pb: f32,
    c: &GlyphCtx,
) {
    if found.is_empty() || l.lines.is_empty() || l.clusters.is_empty() {
        return;
    }
    let (g, scroll) = (c.geom, c.scroll);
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
    let thickness = (g.style.size / 20.0).round().clamp(1.0, 2.0);
    let mut cluster_cursor = l.lines[first_line].first_cluster;

    let mut push_run = |line: usize, i0: f32, i1: f32, start: DocPos, end: DocPos, names: &Arc<[Name]>| {
        let (_, e1) = l.line_em(line);
        let b = pb + e1 + 2.0;
        let bounds = g.rect(i0, i1, b, b + thickness, scroll);
        if c.cull.intersects(&bounds) {
            f.names.push(NameMark { start, end, names: names.clone(), bounds });
        }
    };

    for m in &found[start_idx..] {
        if m.range.start >= vis_end {
            break;
        }
        if cluster_cursor < l.clusters.len() && (l.clusters[cluster_cursor].end as usize) <= m.range.start {
            cluster_cursor += l.clusters[cluster_cursor..].partition_point(|cl| (cl.end as usize) <= m.range.start);
        }
        let start = DocPos::new(src, Pos::new(para, m.range.start));
        let end = DocPos::new(src, Pos::new(para, m.range.end));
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
                    push_run(*ln, *i0, *i1, start, end, &m.names);
                    cur = Some((line, cl.inline0, cl.inline1));
                }
                None => cur = Some((line, cl.inline0, cl.inline1)),
            }
            ci += 1;
        }
        if let Some((ln, i0, i1)) = cur {
            push_run(ln, i0, i1, start, end, &m.names);
        }
        cluster_cursor = ci.saturating_sub(1);
    }
}
