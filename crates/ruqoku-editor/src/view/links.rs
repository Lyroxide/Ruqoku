use gpui_kit::{Bounds, Context, Pixels, Point};

use ruqoku_core::comments::Target;
use ruqoku_core::project::WritingMode;

use super::names::{self, NameAt};
use super::{DocPos, EditorEvent, EditorView};

#[derive(Clone, Debug, PartialEq)]
pub struct LinkMark {
    pub start: DocPos,
    pub end: DocPos,
    pub note_id: String,
    pub target: Target,
    pub hit_area: Bounds<Pixels>,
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

pub(super) enum Pointed {
    Nothing,
    On { meant: Meant, at: Point<Pixels> },
    Forgotten { at: Point<Pixels> },
}

impl Pointed {
    pub(super) fn moved_to(&mut self, at: Option<Point<Pixels>>, meant: Option<Meant>) -> Option<EditorEvent> {
        let told = match &*self {
            Pointed::Forgotten { at: still } if Some(*still) == at => return None,
            Pointed::On { meant: told, .. } => Some(told),
            Pointed::Nothing | Pointed::Forgotten { .. } => None,
        };
        let change = (told != meant.as_ref()).then(|| EditorEvent::Pointed(meant.clone()));
        *self = match (meant, at) {
            (Some(meant), Some(at)) => Pointed::On { meant, at },
            _ => Pointed::Nothing,
        };
        change
    }

    pub(super) fn forget(&mut self) {
        if let Pointed::On { at, .. } = *self {
            *self = Pointed::Forgotten { at };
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
            anchor: names::hit_area(&g, &l, caret.line, caret.inline, caret.inline, pb, self.scroll),
            mode: self.mode,
        })
    }

    pub(super) fn point_at(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let free =
            self.composing.is_none() && self.selecting.is_none() && self.ruby.is_none() && self.comment.is_none();
        let meant = at.filter(|_| free).and_then(|p| self.meant_under(p));
        if let Some(told) = self.pointed.moved_to(at, meant) {
            cx.emit(told);
            // A name that isn't marked at rest is while it is pointed at.
            cx.notify();
        }
    }

    pub(super) fn meant_under(&self, p: Point<Pixels>) -> Option<Meant> {
        if !self.geom.as_ref()?.shows(p) {
            return None;
        }
        let Some(m) = self.painted_links.iter().find(|m| m.hit_area.contains(&p)) else {
            return self.name_under(p).map(Meant::Name);
        };
        Some(Meant::Link(LinkAt {
            start: m.start,
            end: m.end,
            note: m.note_id.clone(),
            target: m.target.clone(),
            anchor: m.hit_area,
            mode: self.mode,
        }))
    }
}
