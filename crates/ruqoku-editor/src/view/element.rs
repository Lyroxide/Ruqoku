use gpui_kit::{
    App, Bounds, Element, ElementId, ElementInputHandler, Entity, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, PathBuilder, Pixels, Point, Style as GStyle, Window, fill, outline, point, px,
    relative,
};

use super::EditorView;
use super::names::NameMark;
use crate::glyphs::{self, Draw};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvisibleKind {
    FullWidthSpace,
    HalfWidthSpace,
    Tab,
    ParagraphEnd,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InvisibleMark {
    pub kind: InvisibleKind,
    pub bounds: Bounds<Pixels>,
}

pub(super) struct InvisibleDraw {
    pub mark: InvisibleMark,
    pub color: Hsla,
    pub polylines: Vec<Vec<Point<Pixels>>>,
}

pub(super) struct Stroke {
    pub from: Point<Pixels>,
    pub to: Point<Pixels>,
    pub thickness: f32,
    pub color: Hsla,
    pub wavy: bool,
}

pub(super) struct Frame {
    /// The editor's background, or with a look the paper.
    pub bg: Option<(Bounds<Pixels>, Hsla)>,
    pub ink: Hsla,
    pub selection: Hsla,
    pub warning: Hsla,
    pub inserted: Hsla,
    pub deleted: Hsla,
    pub draws: Vec<Draw>,
    pub quads: Vec<(Bounds<Pixels>, Hsla)>,
    pub invisibles: Vec<InvisibleDraw>,
    pub names: Vec<NameMark>,
    pub name_ink: Hsla,
    pub links: Vec<super::links::LinkMark>,
    pub lines: Vec<Stroke>,
    pub caret: Option<(Bounds<Pixels>, Hsla)>,
    pub vertical: bool,
    /// How deep text scrolled past an edge fades into the background, at
    /// the two edges the text scrolls through; 0 for none.
    pub edge_fade: f32,
    pub pending_layout: bool,
}

pub(super) struct EditorElement {
    pub view: Entity<EditorView>,
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = (Frame, Hitbox);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = GStyle::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Frame, Hitbox) {
        let visible = bounds.intersect(&window.content_mask().bounds);
        let frame = self.view.update(cx, |v, cx| {
            let mut f = v.prepare_frame(visible, window, cx);
            v.painted_names = std::mem::take(&mut f.names);
            v.painted_links = std::mem::take(&mut f.links);
            f
        });
        if frame.pending_layout {
            window.request_animation_frame();
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        (frame, hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut (Frame, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (f, hitbox) = state;
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
        // Each window keeps its own focused editor. A candidate panel can
        // take activation while the editor still owns the preedit.
        let focused = focus.is_focused(window)
            && (window.is_window_active()
                || (self.view.read(cx).is_composing()
                    && cx.active_window().is_none_or(|active| active == window.window_handle())));
        if self.view.update(cx, |v, cx| v.ime_anchor_moved(bounds.origin, window.scale_factor(), focused, cx)) {
            window.invalidate_character_coordinates();
        }
        window.set_cursor_style(
            if f.vertical { gpui_kit::CursorStyle::IBeamCursorForVerticalLayout } else { gpui_kit::CursorStyle::IBeam },
            hitbox,
        );
        if let Some((b, c)) = f.bg
            && c.a > 0.0
        {
            // A look's paper is a sheet on its backdrop: it casts a soft
            // shadow along the edges it has inside the editor.
            if b != bounds && c.a > 0.9 {
                let shadow = gpui_kit::BoxShadow::new(px(0.0), px(2.0), gpui_kit::hsla(30.0 / 360.0, 0.25, 0.1, 0.08))
                    .blur_radius(px(18.0));
                window.paint_drop_shadows(b, gpui_kit::Corners::default(), &[shadow]);
            }
            window.paint_quad(fill(b, c));
        }
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            for (b, c) in &f.quads {
                window.paint_quad(fill(*b, *c));
            }
            for inv in &f.invisibles {
                paint_invisible(window, inv);
            }
            glyphs::paint(&f.draws, window, cx);
            for m in &self.view.read(cx).painted_names {
                paint_name(window, m.bounds, f.name_ink, f.vertical);
            }
            for s in &f.lines {
                paint_line(window, s, f.vertical);
            }
            if let Some((b, c)) = f.bg
                && f.edge_fade > 0.0
                && b == bounds
            {
                paint_edge_fades(window, bounds, c, f.edge_fade, f.vertical);
            }
            if let Some((r, c)) = f.caret {
                window.paint_quad(fill(r, c));
            }
        });
    }
}

/// Text scrolled to an edge of the editor fades into the background there,
/// rather than ending in a line sliced by the pane's header or the status
/// bar: at the top and bottom of horizontal lines, at the two sides of
/// vertical columns. The outer part of the fade is solid, a strip of paper
/// that keeps scrolled text off the pane's edge as the margins keep text at
/// rest. The caret is painted over it.
fn paint_edge_fades(window: &mut Window, bounds: Bounds<Pixels>, c: Hsla, depth: f32, vertical: bool) {
    /// The share of the fade, from the edge, that is solid paper.
    const SOLID: f32 = 0.4;
    let d = px(depth);
    let (start, end, angle) = if vertical {
        (
            Bounds::new(bounds.origin, gpui_kit::size(d, bounds.size.height)),
            Bounds::new(point(bounds.right() - d, bounds.top()), gpui_kit::size(d, bounds.size.height)),
            90.0,
        )
    } else {
        (
            Bounds::new(bounds.origin, gpui_kit::size(bounds.size.width, d)),
            Bounds::new(point(bounds.left(), bounds.bottom() - d), gpui_kit::size(bounds.size.width, d)),
            180.0,
        )
    };
    let fade = |(from, at): (Hsla, f32), (to, until): (Hsla, f32)| {
        gpui_kit::linear_gradient(angle, gpui_kit::linear_color_stop(from, at), gpui_kit::linear_color_stop(to, until))
    };
    let clear = c.opacity(0.0);
    window.paint_quad(fill(start, fade((c, SOLID), (clear, 1.0))));
    window.paint_quad(fill(end, fade((clear, 0.0), (c, 1.0 - SOLID))));
}

fn paint_invisible(window: &mut Window, inv: &InvisibleDraw) {
    match inv.mark.kind {
        InvisibleKind::FullWidthSpace => {
            window.paint_quad(outline(inv.mark.bounds, inv.color, gpui_kit::BorderStyle::Solid));
        }
        InvisibleKind::HalfWidthSpace => {
            window.paint_quad(fill(inv.mark.bounds, inv.color));
        }
        InvisibleKind::Tab | InvisibleKind::ParagraphEnd => {
            for pts in &inv.polylines {
                paint_polyline(window, pts, 1.0, inv.color);
            }
        }
    }
}

fn paint_polyline(window: &mut Window, pts: &[Point<Pixels>], thickness: f32, color: Hsla) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::stroke(px(thickness));
    pb.move_to(pts[0]);
    for &p in &pts[1..] {
        pb.line_to(p);
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn paint_name(window: &mut Window, b: Bounds<Pixels>, color: Hsla, vertical: bool) {
    let scale = window.scale_factor();
    let snap = |v: Pixels| px((v.as_f32() * scale).round() / scale);
    let b = Bounds::from_corners(point(snap(b.left()), snap(b.top())), point(snap(b.right()), snap(b.bottom())));
    let (along, dot) = if vertical { (b.size.height, b.size.width) } else { (b.size.width, b.size.height) };
    if dot <= px(0.0) {
        return;
    }
    let mut at = px(0.0);
    while at < along {
        let r = if vertical {
            Bounds::new(point(b.left(), b.top() + at), gpui_kit::size(dot, dot.min(along - at)))
        } else {
            Bounds::new(point(b.left() + at, b.top()), gpui_kit::size(dot.min(along - at), dot))
        };
        window.paint_quad(fill(r, color));
        at += dot * 3.0;
    }
}

fn paint_line(window: &mut Window, s: &Stroke, vertical: bool) {
    let (a, b, t, color) = (s.from, s.to, s.thickness, s.color);
    if !s.wavy {
        let r = if vertical {
            Bounds::from_corners(point(a.x - px(t / 2.0), a.y.min(b.y)), point(a.x + px(t / 2.0), a.y.max(b.y)))
        } else {
            Bounds::from_corners(point(a.x.min(b.x), a.y - px(t / 2.0)), point(a.x.max(b.x), a.y + px(t / 2.0)))
        };
        window.paint_quad(fill(r, color));
        return;
    }
    let mut pb = PathBuilder::stroke(px(t));
    let len = if vertical { (b.y - a.y).as_f32().abs() } else { (b.x - a.x).as_f32().abs() };
    let step = 2.5f32;
    let n = (len / step).max(1.0) as usize;
    for k in 0..=n {
        let d = k as f32 * step;
        let off = if k % 2 == 0 { -1.2 } else { 1.2 };
        let p = if vertical {
            point(a.x + px(off), a.y.min(b.y) + px(d))
        } else {
            point(a.x.min(b.x) + px(d), a.y + px(off))
        };
        if k == 0 {
            pb.move_to(p);
        } else {
            pb.line_to(p);
        }
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}
