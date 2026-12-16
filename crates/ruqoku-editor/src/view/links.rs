//! Links in the prose, and what the writer means: the link or the name the
//! pointer rests on or the caret is at. A link is a note that points at a
//! document or at a note in one. Where a link covers a name, the link is
//! what is meant.

use gpui_kit::{Bounds, Context, Pixels, Point};

use ruqoku_core::comments::Target;
use ruqoku_core::project::WritingMode;

use super::names::{self, NameAt};
use super::{DocPos, EditorEvent, EditorView};

/// A link a frame underlines, once for each line it runs over.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkMark {
    pub start: DocPos,
    pub end: DocPos,
    /// The note that makes the link, by its id.
    pub note: String,
    pub target: Target,
    /// The link on this line, from the side its ruby is on to the far edge
    /// of its underline: where the pointer points at it.
    pub area: Bounds<Pixels>,
}

/// A link the writer means: the one the pointer rests on, or the one at
/// the caret.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkAt {
    pub start: DocPos,
    pub end: DocPos,
    /// The note that makes the link, by its id.
    pub note: String,
    pub target: Target,
    /// In window coordinates, what anything shown about the link must
    /// leave clear.
    pub anchor: Bounds<Pixels>,
    /// How the text runs there: lines across, or columns down.
    pub mode: WritingMode,
}

/// What the writer means by pointing or by the caret.
#[derive(Clone, Debug, PartialEq)]
pub enum Meant {
    Name(NameAt),
    Link(LinkAt),
}

impl Meant {
    /// What anything shown about it must leave clear, in window coordinates.
    pub fn anchor(&self) -> Bounds<Pixels> {
        match self {
            Meant::Name(n) => n.anchor,
            Meant::Link(l) => l.anchor,
        }
    }

    pub fn mode(&self) -> WritingMode {
        match self {
            Meant::Name(n) => n.mode,
            Meant::Link(l) => l.mode,
        }
    }
}

impl EditorView {
    /// What the caret is at: the link it is in or at either end of, or else
    /// the name, as [`EditorView::name_at_caret`] finds it. None while text
    /// is composed or the ruby or note box is open.
    pub fn meant_at_caret(&mut self, cx: &mut Context<Self>) -> Option<Meant> {
        match self.link_at_caret(cx) {
            Some(link) => Some(Meant::Link(link)),
            None => self.name_at_caret(cx).map(Meant::Name),
        }
    }

    fn link_at_caret(&mut self, cx: &mut Context<Self>) -> Option<LinkAt> {
        let free = self.composing.is_none() && self.ruby.is_none() && self.comment.is_none();
        let g = self.geom.clone().filter(|_| free)?;
        self.sync(cx);
        let h = self.sel.head;
        let notes = self.source(h.src).read(cx).comments();
        let link = notes.iter().find(|c| c.target().is_some() && c.start < c.end && c.start <= h.pos && h.pos <= c.end);
        let (start, end, note, target) = link.map(|c| (c.start, c.end, c.id.clone(), c.target().cloned()))?;
        let l = self.layout_of(h.src, h.pos.para, cx)?;
        let caret = l.caret(h.pos.off, self.aff);
        let pb = self.rows.start(self.rows.para_row(h.src, h.pos.para));
        Some(LinkAt {
            start: DocPos::new(h.src, start),
            end: DocPos::new(h.src, end),
            note,
            target: target?,
            anchor: names::area(&g, &l, caret.line, caret.inline, caret.inline, pb, self.scroll),
            mode: self.mode,
        })
    }

    /// Tells the owner when the pointer at `at` comes to rest on a link or
    /// a name the last frame underlined, or leaves it. Nothing but those
    /// marks is tested, and nothing is pointed at while text is composed, a
    /// selection is dragged, or the ruby or note box is open.
    pub(super) fn point_at(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.pointer = at;
        // After a key press GPUI counts nothing as hovered, so the text
        // hears that the pointer left it though it never moved. Leaving
        // does not end the wait for a move.
        if at.is_some() {
            if at == self.forgotten_at {
                return;
            }
            self.forgotten_at = None;
        }
        let free =
            self.composing.is_none() && self.selecting.is_none() && self.ruby.is_none() && self.comment.is_none();
        let pointed = at.filter(|_| free).and_then(|p| self.meant_under(p));
        if pointed != self.pointed {
            self.pointed = pointed.clone();
            cx.emit(EditorEvent::Pointed(pointed));
        }
    }

    /// Forgets the link or name last told of, when the caret moves or the
    /// text scrolls, which closes anything the owner shows about it, or
    /// when the documents shown change. The next move of the pointer tells
    /// of what it rests on again, even the same name; a pointer left where
    /// it was tells nothing.
    pub(super) fn forget_pointed(&mut self) {
        if self.pointed.take().is_some() {
            self.forgotten_at = self.pointer;
        }
    }

    /// The link, or else the name, the last frame underlined at `p`.
    pub(super) fn meant_under(&self, p: Point<Pixels>) -> Option<Meant> {
        let Some(m) = self.painted_links.iter().find(|m| m.area.contains(&p)) else {
            return self.name_under(p).map(Meant::Name);
        };
        Some(Meant::Link(LinkAt {
            start: m.start,
            end: m.end,
            note: m.note.clone(),
            target: m.target.clone(),
            anchor: m.area,
            mode: self.mode,
        }))
    }
}
