use gpui_kit::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, Window, px,
};

use ruqoku_core::doc::Pos;
use ruqoku_core::edit;
use ruqoku_core::project::WritingMode;
use ruqoku_text::Affinity;

use super::{EditorEvent, EditorView, Granularity, ViewSelection};

impl EditorView {
    pub(super) fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A secondary click opens the link or name under it. With Shift it
        // is a click that extends the selection, as it always was.
        let opens = ev.button == MouseButton::Left && ev.modifiers.secondary(cx) && !ev.modifiers.shift;
        let meant = if opens { self.meant_under(ev.position) } else { None };
        // The first click of a double click opened it; the second belongs
        // to that one, and neither takes the keyboard back nor selects a
        // word in the text the writer is leaving.
        if ev.click_count > 1 && meant.is_some() {
            return;
        }
        self.commit_composition(cx);
        self.focus.focus(window, cx);
        if ev.button == MouseButton::Middle {
            #[cfg(target_os = "linux")]
            if let Some((p, _)) = self.hit(ev.position, cx)
                && let Some(item) = cx.read_from_primary()
            {
                self.sel = ViewSelection::caret(p);
                self.paste_item(item, cx);
            }
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        if let Some(at) = meant {
            cx.emit(EditorEvent::Open(at));
            return;
        }
        let titles = self.sources.len() > 1 && self.geom.as_ref().is_some_and(|g| g.show_title);
        let heading = if titles { self.heading_at(ev.position, cx) } else { None };
        let heading_item = heading.map(|src| self.source(src).read(cx).item().clone());
        if ev.click_count == 2
            && let Some(item) = heading_item
        {
            cx.emit(EditorEvent::OpenAlone(item));
            return;
        }
        if ev.click_count == 2
            && let Some(hit) = self.ruby_at_point(ev.position, cx)
        {
            let doc = self.doc(hit.src, cx);
            let sp = &doc.para(hit.para).spans[hit.span];
            let range = Pos::new(hit.para, sp.start)..Pos::new(hit.para, sp.end);
            if let Ok(t) = edit::ruby_target(doc, range) {
                self.open_ruby_popover(hit.src, t, window, cx);
            }
            return;
        }
        let Some((p, aff)) = self.hit(ev.position, cx) else { return };
        self.goal = None;
        match ev.click_count {
            1 => {
                let sel =
                    if ev.modifiers.shift { ViewSelection::new(self.sel.anchor, p) } else { ViewSelection::caret(p) };
                self.selecting = Some((Granularity::Char, p..p));
                self.change_selection(sel, aff, cx);
                if let Some(item) = heading_item.filter(|_| !ev.modifiers.shift) {
                    cx.emit(EditorEvent::HeadingClicked(item));
                }
            }
            2 => {
                let w = self.word_at(p, cx);
                self.selecting = Some((Granularity::Word, w.clone()));
                self.change_selection(ViewSelection::new(w.start, w.end), Affinity::Downstream, cx);
            }
            _ => {
                let r = self.para_range(p, cx);
                self.selecting = Some((Granularity::Para, r.clone()));
                self.change_selection(ViewSelection::new(r.start, r.end), Affinity::Downstream, cx);
            }
        }
    }

    pub(super) fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((gr, origin)) = self.selecting.clone() else {
            self.point_at(ev.pressed_button.is_none().then_some(ev.position), cx);
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = None;
            return;
        }
        let Some((p, aff)) = self.hit(ev.position, cx) else { return };
        let sel = match gr {
            Granularity::Char => ViewSelection::new(origin.start, p),
            Granularity::Word => {
                let w = self.word_at(p, cx);
                if p < origin.start {
                    ViewSelection::new(origin.end, w.start)
                } else {
                    ViewSelection::new(origin.start, w.end)
                }
            }
            Granularity::Para => {
                let r = self.para_range(p, cx);
                if p < origin.start {
                    ViewSelection::new(origin.end, r.start)
                } else {
                    ViewSelection::new(origin.start, r.end)
                }
            }
        };
        if sel != self.sel {
            self.change_selection(sel, aff, cx);
        }
    }

    pub(super) fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = None;
    }

    pub(super) fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let pitch = self.geom.as_ref().map(|g| g.style.pitch).unwrap_or(32.0);
        let d = ev.delta.pixel_delta(px(pitch));
        let delta = match self.mode {
            WritingMode::Horizontal => -d.y.as_f32(),
            WritingMode::Vertical => {
                if d.x.as_f32().abs() > d.y.as_f32().abs() {
                    d.x.as_f32()
                } else {
                    -d.y.as_f32()
                }
            }
        };
        if matches!(ev.delta, ScrollDelta::Lines(_)) || delta != 0.0 {
            self.scroll_by(delta, cx);
            self.autoscroll = None;
            cx.notify();
        }
    }
}
