//! Names underlined in the prose. A paragraph is searched for the names of
//! the project's name pages the first time it is painted, and again only
//! once it or the names change.

use std::sync::Arc;

use gpui_kit::{App, Bounds, Context, Pixels, Window};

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
    let (g, scroll) = (c.geom, c.scroll);
    let thickness = (g.style.size / 20.0).round().clamp(1.0, 2.0);
    for m in found {
        let start = DocPos::new(src, Pos::new(para, m.range.start));
        let end = DocPos::new(src, Pos::new(para, m.range.end));
        for (line, i0, i1) in l.range_rects(m.range.clone()) {
            let (_, e1) = l.line_em(line);
            let b = pb + e1 + 2.0;
            let bounds = g.rect(i0, i1, b, b + thickness, scroll);
            if c.cull.intersects(&bounds) {
                f.names.push(NameMark { start, end, names: m.names.clone(), bounds });
            }
        }
    }
}
