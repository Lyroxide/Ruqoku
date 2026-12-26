use std::time::Duration;

use gpui_kit::{Context, KeystrokeEvent, ModifiersChangedEvent, Pixels, Point, Task, Window};

use super::links::Meant;
use super::names::NameAt;
use super::{EditorEvent, EditorView};

const HELD: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct Trace {
    moved_to_since_key: Option<Point<Pixels>>,
    down: bool,
    waiting: Option<Task<()>>,
    name: Option<NameAt>,
}

impl EditorView {
    fn name_to_trace(&self) -> Option<NameAt> {
        match self.meant_under(self.trace.moved_to_since_key?)? {
            Meant::Name(name) => Some(name),
            Meant::Link(_) => None,
        }
    }

    pub(super) fn trace_to(&mut self, pointer: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.trace.moved_to_since_key = pointer;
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
            self.trace.moved_to_since_key = None;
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

    pub(super) fn on_any_key(&mut self, ev: &KeystrokeEvent, cx: &mut Context<Self>) {
        // A modifier counts as one when it is let go.
        if ev.keystroke.is_modifier_key() {
            return;
        }
        self.trace.moved_to_since_key = None;
        self.drop_trace(cx);
    }

    /// The keys went elsewhere, where letting go of the modifier isn't heard.
    pub(super) fn stop_tracing(&mut self, cx: &mut Context<Self>) {
        self.trace.down = false;
        self.drop_trace(cx);
    }
}
