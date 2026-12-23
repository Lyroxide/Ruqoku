use std::f32::consts::SQRT_2;

use gpui_kit::{
    App, Background, Bounds, Element, ElementId, ElementInputHandler, Entity, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, InspectorElementId, LayoutId, PathBuilder, Pixels, Point, Style as GStyle, Window, fill, outline,
    pattern_slash, point, px, relative, size,
};

use super::EditorView;
use super::heads::{Margin, Passage};
use super::names::{NameLine, NameMark};
use crate::glyphs::{self, Draw};
use crate::note_ink::Texture;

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
    /// Whether paper laid on a backdrop casts a shadow on it.
    pub casts_shadow: bool,
    /// The part of the view that shows lines, and whole ones at rest.
    pub clip: Bounds<Pixels>,
    /// The ruled lines and the two that frame the page, under everything
    /// else on it.
    pub rules: Vec<(Bounds<Pixels>, Hsla)>,
    pub ink: Hsla,
    pub selection: Hsla,
    pub warning: Hsla,
    pub inserted: Hsla,
    pub deleted: Hsla,
    pub draws: Vec<Draw>,
    pub quads: Vec<(Bounds<Pixels>, Background)>,
    pub invisibles: Vec<InvisibleDraw>,
    pub names: Vec<NameMark>,
    pub name_ink: Hsla,
    pub links: Vec<super::links::LinkMark>,
    pub lines: Vec<Stroke>,
    /// The words the notes in the margin are about.
    pub passages: Vec<Passage>,
    pub margin: Option<Margin>,
    pub caret: Option<(Bounds<Pixels>, Hsla)>,
    pub vertical: bool,
    /// The screen's pixels to one of the view's.
    pub scale: f32,
    pub pending_layout: bool,
}

impl Frame {
    /// Lays a colour under the text.
    pub fn fill(&mut self, b: Bounds<Pixels>, color: impl Into<Background>) {
        self.quads.push((b, color.into()));
    }

    /// Lays a note's colour under the words it is about.
    pub fn wash(&mut self, b: Bounds<Pixels>, color: Hsla, texture: Texture) {
        match texture {
            Texture::Flat => self.fill(b, color),
            // Lines a pixel thick, four apart. The pattern is measured down
            // the page, and in pixels of the screen.
            Texture::Hatched => {
                let down = SQRT_2 * self.scale;
                self.fill(b, pattern_slash(color, down, down * 3.0));
            }
            Texture::Dotted => {
                const APART: f32 = 4.0;
                let seen = b.intersect(&self.clip);
                let (w, h) = (seen.size.width.as_f32(), seen.size.height.as_f32());
                for row in 0..(h / APART).ceil().max(0.0) as usize {
                    for col in 0..(w / APART).ceil().max(0.0) as usize {
                        let at = point(px(col as f32 * APART + 1.0), px(row as f32 * APART + 1.0));
                        let dot = Bounds::new(seen.origin + at, size(px(2.0), px(2.0)));
                        self.fill(dot.intersect(&seen), color);
                    }
                }
            }
        }
    }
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
            v.heads.passages = std::mem::take(&mut f.passages);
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
            if f.casts_shadow && b != bounds && c.a > 0.9 {
                let shadow = gpui_kit::BoxShadow::new(px(0.0), px(2.0), gpui_kit::hsla(30.0 / 360.0, 0.25, 0.1, 0.08))
                    .blur_radius(px(18.0));
                window.paint_drop_shadows(b, gpui_kit::Corners::default(), &[shadow]);
            }
            window.paint_quad(fill(b, c));
        }
        let shown = f.clip.intersect(&bounds);
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds: shown }), |window| {
            for (b, c) in &f.rules {
                window.paint_quad(fill(*b, *c));
            }
            for (b, c) in &f.quads {
                window.paint_quad(fill(*b, *c));
            }
            for inv in &f.invisibles {
                paint_invisible(window, inv);
            }
            glyphs::paint(&f.draws, window, cx);
            for m in &self.view.read(cx).painted_names {
                match m.line {
                    NameLine::Unseen => {}
                    NameLine::Dotted => paint_name(window, m.bounds, f.name_ink, f.vertical),
                    NameLine::Solid => window.paint_quad(fill(m.bounds, f.ink)),
                }
            }
            for s in &f.lines {
                paint_line(window, s, f.vertical);
            }
            if let Some(margin) = &f.margin {
                margin.paint(window, cx);
            }
            if let Some((r, c)) = f.caret {
                window.paint_quad(fill(r, c));
            }
        });
    }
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

/// Square dots three pixels apart, each on whole pixels of the screen.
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
        at += px((3.0 * scale).round() / scale);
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
