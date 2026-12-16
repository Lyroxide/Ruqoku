use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{
    App, Bounds, Element, ElementId, ElementInputHandler, Entity, FontId, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, InspectorElementId, LayoutId, PathBuilder, Pixels, Point, SharedString, Style as GStyle,
    TextAlign, TextRun, Window, fill, font, outline, point, px, relative,
};

use ruqoku_text::GlyphKind;
use ruqoku_text::layout::{PGlyph, ParagraphLayout};

use super::EditorView;
use super::geom::Geom;
use super::names::NameMark;
use crate::config::{self, EditorConfig};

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

pub(super) enum Draw {
    /// `font: None`: the face is not loaded for painting yet, so it is placed but not painted.
    Glyph { origin: Point<Pixels>, font: Option<FontId>, glyph: u32, size: f32, color: Hsla },
    Svg { bounds: Bounds<Pixels>, key: SharedString, data: Arc<[u8]>, color: Hsla },
    EmojiText { bounds: Bounds<Pixels>, size: f32, text: SharedString },
    Tofu { bounds: Bounds<Pixels>, ch: char },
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
    pub secondary: Hsla,
    pub selection: Hsla,
    pub warning: Hsla,
    pub found: Hsla,
    pub found_current: Hsla,
    pub inserted: Hsla,
    pub deleted: Hsla,
    pub draws: Vec<Draw>,
    pub quads: Vec<(Bounds<Pixels>, Hsla)>,
    pub invisibles: Vec<InvisibleDraw>,
    /// Drawn under the other lines, so that a revision note's or a
    /// warning's stays whole where it crosses a name.
    pub names: Vec<NameMark>,
    pub name_ink: Hsla,
    /// The links drawn, where the pointer finds them.
    pub links: Vec<super::links::LinkMark>,
    pub lines: Vec<Stroke>,
    pub caret: Option<(Bounds<Pixels>, Hsla)>,
    pub vertical: bool,
    /// How deep text scrolled past an edge fades into the background, at
    /// the two edges the text scrolls through; 0 for none.
    pub edge_fade: f32,
    pub pending_layout: bool,
}

pub(super) struct GlyphCtx<'a> {
    pub geom: &'a Geom,
    pub cull: Bounds<Pixels>,
    pub fonts: &'a HashMap<ruqoku_text::FaceId, FontId>,
    pub scroll: f32,
}

pub(super) fn emit_glyphs(
    f: &mut Frame,
    l: &ParagraphLayout,
    pb: f32,
    color: impl Fn(&PGlyph) -> Hsla,
    c: &GlyphCtx,
    cx: &mut App,
) {
    let (geom, scroll) = (c.geom, c.scroll);
    for g in &l.glyphs {
        match &g.kind {
            GlyphKind::Upright => {
                let o = geom.point(g.inline, pb + g.block, scroll);
                if !c.cull.contains(&o) {
                    continue;
                }
                let font = c.fonts.get(&g.face).copied();
                f.draws.push(Draw::Glyph { origin: o, font, glyph: g.glyph, size: g.size, color: color(g) });
            }
            GlyphKind::Sideways => {
                let o = geom.point(g.inline, pb + g.block, scroll);
                if !c.cull.contains(&o) {
                    continue;
                }
                let color = color(g);
                if let Some(rg) = config::rotated_glyph(cx, g.face, g.glyph) {
                    let face = cx.global::<EditorConfig>().engine().fonts.face(g.face);
                    let s = g.size / face.upem;
                    let b = geom.rect(
                        g.inline + rg.x_min * s,
                        g.inline + rg.x_max * s,
                        pb + g.block - rg.y_max * s,
                        pb + g.block - rg.y_min * s,
                        scroll,
                    );
                    f.draws.push(Draw::Svg { bounds: b, key: rg.key.clone(), data: rg.svg.clone(), color });
                }
            }
            GlyphKind::Emoji(cluster) => {
                let b = geom.rect(g.inline, g.inline + g.size, pb + g.block, pb + g.block + g.size, scroll);
                if !c.cull.intersects(&b) {
                    continue;
                }
                f.draws.push(Draw::EmojiText {
                    bounds: b,
                    size: g.size,
                    text: SharedString::from(cluster.to_string()),
                });
            }
            GlyphKind::Tofu(ch) => {
                let b = geom.rect(
                    g.inline + g.size * 0.08,
                    g.inline + g.size * 0.92,
                    pb + g.block + g.size * 0.08,
                    pb + g.block + g.size * 0.92,
                    scroll,
                );
                f.draws.push(Draw::Tofu { bounds: b, ch: *ch });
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
        let focused = focus.is_focused(window);
        if self.view.update(cx, |v, cx| v.ime_anchor_moved(bounds.origin, focused, cx)) {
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
            for d in &f.draws {
                match d {
                    Draw::Glyph { origin, font: Some(font), glyph, size, color } => {
                        let _ = window.paint_glyph(*origin, *font, gpui_kit::GlyphId(*glyph), px(*size), *color);
                    }
                    Draw::Glyph { font: None, .. } => {}
                    Draw::Svg { bounds, key, data, color } => {
                        let _ = window.paint_svg(
                            *bounds,
                            key.clone(),
                            Some(data),
                            gpui_kit::TransformationMatrix::unit(),
                            *color,
                            cx,
                        );
                    }
                    Draw::EmojiText { bounds, size, text } => {
                        let run = TextRun {
                            len: text.len(),
                            font: font(config::emoji_family()),
                            color: f.ink,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(text.clone(), px(*size * 0.85), &[run], None);
                        let w = line.width;
                        let origin = point(bounds.left() + (bounds.size.width - w) / 2.0, bounds.top());
                        let _ = line.paint(origin, bounds.size.height, TextAlign::Left, None, window, cx);
                    }
                    Draw::Tofu { bounds, ch } => {
                        window.paint_quad(outline(*bounds, f.secondary, gpui_kit::BorderStyle::Solid));
                        let hex = SharedString::from(format!("{:04X}", *ch as u32));
                        let fs = (bounds.size.width.as_f32() / 3.2).max(5.0);
                        let run = TextRun {
                            len: hex.len(),
                            font: font(".SystemUIFont"),
                            color: f.secondary,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(hex, px(fs), &[run], None);
                        let origin = point(
                            bounds.left() + (bounds.size.width - line.width) / 2.0,
                            bounds.top() + (bounds.size.height - px(fs * 1.2)) / 2.0,
                        );
                        let _ = line.paint(origin, px(fs * 1.2), TextAlign::Left, None, window, cx);
                    }
                }
            }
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

/// A name's underline: dots as long as the line is thick, two lengths
/// apart, set on whole device pixels so that each stays crisp. Its form
/// tells it from the solid lines of a revision note and of text being
/// composed, as its colour does.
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
