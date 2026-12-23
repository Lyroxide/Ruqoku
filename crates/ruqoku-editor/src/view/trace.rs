//! Tracing a name: the writer holds the secondary modifier over one, and the
//! host shows where in the book it is used for as long as the key is down.

use std::time::Duration;

use gpui_kit::{Context, KeystrokeEvent, ModifiersChangedEvent, Pixels, Point, Task, Window};

use super::links::Meant;
use super::names::NameAt;
use super::{EditorEvent, EditorView};

/// Long enough that a shortcut pressed over a name doesn't flash it.
const HELD: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct Trace {
    /// Where the pointer went since the last key. A pointer that was only
    /// left lying on a name means nothing by it.
    pointer: Option<Point<Pixels>>,
    down: bool,
    waiting: Option<Task<()>>,
    name: Option<NameAt>,
}

impl EditorView {
    fn name_to_trace(&self) -> Option<NameAt> {
        match self.meant_under(self.trace.pointer?)? {
            Meant::Name(name) => Some(name),
            Meant::Link(_) => None,
        }
    }

    /// While a name is held, the pointer goes from one to the next.
    pub(super) fn trace_to(&mut self, pointer: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.trace.pointer = pointer;
        let Some(held) = &self.trace.name else { return };
        if let Some(next) = self.name_to_trace()
            && next.pages() != held.pages()
        {
            self.hold_name(next, cx);
        }
    }

    fn hold_name(&mut self, name: NameAt, cx: &mut Context<Self>) {
        self.trace.name = Some(name.clone());
        cx.emit(EditorEvent::Traced(Some(name)));
    }

    pub(super) fn drop_trace(&mut self, cx: &mut Context<Self>) {
        self.trace.waiting = None;
        if self.trace.name.take().is_some() {
            cx.emit(EditorEvent::Traced(None));
        }
    }

    pub(super) fn on_modifiers(&mut self, ev: &ModifiersChangedEvent, _: &mut Window, cx: &mut Context<Self>) {
        let down = ev.modifiers.secondary(cx);
        let pressed = down && !self.trace.down;
        self.trace.down = down;
        if !down {
            self.drop_trace(cx);
        } else if ev.modifiers.number_of_modifiers() > 1 {
            // The start of some other shortcut.
            self.trace.pointer = None;
            self.drop_trace(cx);
        } else if pressed && self.name_to_trace().is_some() {
            self.trace.waiting = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(HELD).await;
                let _ = this.update(cx, |v: &mut EditorView, cx| {
                    if let Some(name) = v.name_to_trace() {
                        v.hold_name(name, cx);
                    }
                });
            }));
        }
    }

    /// Any key means something else than the name, wherever it was handled.
    pub(super) fn on_any_key(&mut self, ev: &KeystrokeEvent, cx: &mut Context<Self>) {
        // A modifier counts as one when it is let go.
        if ev.keystroke.is_modifier_key() {
            return;
        }
        self.trace.pointer = None;
        self.drop_trace(cx);
    }

    /// The keys went elsewhere, where letting go of the modifier isn't heard.
    pub(super) fn stop_tracing(&mut self, cx: &mut Context<Self>) {
        self.trace.down = false;
        self.drop_trace(cx);
    }
}
