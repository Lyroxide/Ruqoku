//! Pointer and wheel (§5.5, §5.6).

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
        if self.composing.is_some() {
            // IM-5: clicking elsewhere commits the composition in place.
            self.commit_composition(window, cx);
        }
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
        // CV-8: a boundary title selects its document in the tree, and a
        // double click opens the document alone. Without titles, the band
        // between documents is only space.
        let titles = self.sources.len() > 1 && self.geom.as_ref().is_some_and(|g| g.show_title);
        let heading = if titles { self.heading_at(ev.position, cx) } else { None };
        let heading_item = heading.map(|src| self.model(src).read(cx).item().clone());
        if ev.click_count == 2
            && let Some(item) = heading_item
        {
            cx.emit(EditorEvent::OpenAlone(item));
            return;
        }
        if ev.click_count == 2
            && let Some((src, para, span)) = self.ruby_at_point(ev.position, cx)
        {
            // ED-15: double-click on ruby text opens the popover for that span.
            let doc = self.doc(src, cx);
            let sp = &doc.para(para).spans[span];
            let range = Pos::new(para, sp.start)..Pos::new(para, sp.end);
            if let Ok(t) = edit::ruby_target(doc, range) {
                self.open_ruby_popover(src, t, window, cx);
            }
            return;
        }
        let Some((p, aff)) = self.hit(ev.position, cx) else { return };
        self.goal = None;
        match ev.click_count {
            1 => {
                let sel =
                    if ev.modifiers.shift { ViewSelection::new(self.sel.anchor, p) } else { ViewSelection::caret(p) };
                self.selecting = Some(Granularity::Char);
                self.drag_origin = Some(p..p);
                self.change_selection(sel, aff, cx);
                if let Some(item) = heading_item.filter(|_| !ev.modifiers.shift) {
                    cx.emit(EditorEvent::HeadingClicked(item));
                }
            }
            2 => {
                let w = self.word_at(p, cx);
                self.selecting = Some(Granularity::Word);
                self.drag_origin = Some(w.clone());
                self.change_selection(ViewSelection::new(w.start, w.end), Affinity::Downstream, cx);
            }
            _ => {
                let r = self.para_range(p, cx);
                self.selecting = Some(Granularity::Para);
                self.drag_origin = Some(r.clone());
                self.change_selection(ViewSelection::new(r.start, r.end), Affinity::Downstream, cx);
            }
        }
    }

    pub(super) fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(gr) = self.selecting else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = None;
            return;
        }
        let Some((p, aff)) = self.hit(ev.position, cx) else { return };
        let origin = self.drag_origin.clone().unwrap_or(p..p);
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
            // ED-19: in vertical writing the wheel's vertical axis scrolls horizontally;
            // wheel down moves forward (leftward). A horizontal gesture scrolls naturally.
            WritingMode::Vertical => {
                if d.x.as_f32().abs() > d.y.as_f32().abs() {
                    d.x.as_f32()
                } else {
                    -d.y.as_f32()
                }
            }
        };
        if matches!(ev.delta, ScrollDelta::Lines(_)) || delta != 0.0 {
            self.scroll = (self.scroll + delta).max(self.min_scroll(cx));
            self.autoscroll = false;
            cx.notify();
        }
    }
}
