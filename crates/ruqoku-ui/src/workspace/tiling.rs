use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    App, Bounds, Context, Div, DragMoveEvent, EntityId, InteractiveElement, IntoElement, MouseDownEvent,
    ParentElement, Pixels, Point, Styled, Window, canvas, div, prelude::*, px, relative,
};
use ruqoku_core::layout::Dir;
use ruqoku_core::workspace::PaneState;
use ruqoku_editor::Translate;

use super::Workspace;
use crate::pane::{DraggedPane, PaneEvent};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::tree::DraggedItems;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tile {
    Duplicate(usize, Dir),
    Move(usize, usize, Option<Dir>),
    Open(usize, Option<Dir>),
    Full(usize),
}

// Compare distances as fractions so even a tall, thin pane has four usable
// edges. The middle half on both axes is the swap / open-in-place target.
fn edge_at(bounds: Bounds<Pixels>, pos: Point<Pixels>) -> Option<Dir> {
    let x = (pos.x - bounds.left()).as_f32() / bounds.size.width.as_f32().max(1.0);
    let y = (pos.y - bounds.top()).as_f32() / bounds.size.height.as_f32().max(1.0);
    [(x, Dir::Left), (1.0 - x, Dir::Right), (y, Dir::Up), (1.0 - y, Dir::Down)]
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(distance, _)| *distance < 0.25)
        .map(|(_, edge)| edge)
}

impl Workspace {
    fn tile_at(&self, source: Option<EntityId>, pos: Point<Pixels>, cx: &App) -> Option<Tile> {
        let panes = self.layout.panes();
        let target = panes.iter().position(|s| s.pane.read(cx).bounds().contains(&pos))?;
        let pane = panes[target].pane.read(cx);
        let bounds = pane.bounds();
        let edge = edge_at(bounds, pos);
        let tile = if let Some(id) = source {
            let from = panes.iter().position(|s| s.pane.entity_id() == id)?;
            if from != target {
                return Some(Tile::Move(from, target, edge));
            }
            Tile::Duplicate(target, edge?)
        } else if pane.is_cards() || pane.is_outline() || pane.compare().is_some() {
            // These views own their body drops, which start at the top of a
            // pane that is alone. A header opens in place, even at the pane
            // limit.
            return (pos.y < bounds.top() + pane.header_height()).then_some(Tile::Open(target, None));
        } else {
            Tile::Open(target, edge)
        };
        if edge.is_some() && !self.can_add_pane() {
            return Some(Tile::Full(target));
        }
        Some(tile)
    }

    /// Whether the items being dragged can be dropped on the toolbar, to open
    /// in the active pane: where its view would keep them for itself, unless
    /// they are its own.
    fn lands_on_toolbar(&self, cx: &App) -> bool {
        let pane = self.active_pane().read(cx);
        let keeps = pane.is_cards() || pane.is_outline() || pane.compare().is_some();
        keeps && !self.pressed_in_panes && !self.carries_folder()
    }

    /// Notes whether the pointer is pressed in the panes.
    fn press_probe(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let workspace = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
                    if phase.capture() {
                        let inside = bounds.contains(&ev.position);
                        let _ = workspace.update(cx, |ws, _| ws.pressed_in_panes = inside);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn swap_neighbour(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = self.layout.neighbour(self.active, dir) {
            self.move_tile(self.active, to, None, window, cx);
        }
    }

    fn move_tile(&mut self, from: usize, to: usize, edge: Option<Dir>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(j) = self.layout.relocate(from, to, edge) {
            self.focus_tile(j, window, cx);
        }
    }

    fn preview_tile(&mut self, tile: Option<Tile>, cx: &mut Context<Self>) {
        if self.tile_preview != tile {
            self.tile_preview = tile;
            cx.notify();
        }
    }

    pub(super) fn tile_area(&self, area: Div, c: &Chrome, cx: &mut Context<Self>) -> Div {
        area.relative()
            .debug_selector(|| "tile-area".into())
            .on_drag_move(cx.listener(move |ws, e: &DragMoveEvent<DraggedPane>, _, cx| {
                let pos = e.event.position;
                let tile = e.bounds.contains(&pos).then(|| ws.tile_at(Some(e.drag(cx).0), pos, cx)).flatten();
                ws.preview_tile(tile, cx);
            }))
            .on_drag_move(cx.listener(move |ws, e: &DragMoveEvent<DraggedItems>, _, cx| {
                let pos = e.event.position;
                let tile = e.bounds.contains(&pos).then(|| ws.tile_at(None, pos, cx)).flatten();
                ws.preview_tile(tile, cx);
                let landing = ws.lands_on_toolbar(cx);
                if ws.landing != landing {
                    ws.landing = landing;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|ws, drag: &DraggedPane, window, cx| {
                ws.tile_preview = None;
                match ws.tile_at(Some(drag.0), window.mouse_position(), cx) {
                    Some(Tile::Duplicate(i, edge)) => ws.split(i, edge, window, cx),
                    Some(Tile::Move(from, to, edge)) => ws.move_tile(from, to, edge, window, cx),
                    _ => {}
                }
            }))
            .on_drop(cx.listener(|ws, drag: &DraggedItems, window, cx| {
                ws.tile_preview = None;
                let Some(Tile::Open(i, edge)) = ws.tile_at(None, window.mouse_position(), cx) else { return };
                let project = ws.project.read(cx).project();
                if !drag.items.iter().any(|id| project.opens_in_pane(id)) {
                    return;
                }
                let j = match edge {
                    Some(dir) => ws.insert_pane(i, dir, &PaneState::default(), false, window, cx),
                    None => Some(i),
                };
                if let Some(pane) = j.and_then(|j| ws.pane_at(j)) {
                    pane.update(cx, |_, cx| cx.emit(PaneEvent::Dropped(drag.items.clone())));
                }
            }))
            .child(Self::press_probe(cx))
            .children(self.tile_preview.map(|tile| self.render_tile_preview(tile, c, cx)))
    }

    // Run the real operation on empty slots. In particular, pulling a pane
    // out of a split grows its sibling *before* the target is subdivided.
    fn render_tile_preview(&self, tile: Tile, c: &Chrome, cx: &App) -> Div {
        let mut layout = self.layout.map_ref(|_| ());
        let (highlight, icon, label) = match tile {
            Tile::Duplicate(i, edge) => (layout.split_at(i, edge, ()).ok(), IconName::Copy, "pane.duplicate"),
            Tile::Move(_, j, None) => (Some(j), IconName::ArrowLeftRight, "pane.swap"),
            Tile::Move(i, j, edge) => (layout.relocate(i, j, edge), IconName::Move, "pane.move"),
            Tile::Open(i, Some(edge)) => (layout.split_at(i, edge, ()).ok(), IconName::Plus, "pane.open_new"),
            Tile::Open(i, None) => (Some(i), IconName::FileText, "pane.open_here"),
            Tile::Full(i) => (Some(i), IconName::Ban, "pane.full"),
        };
        let mut overlay = div().absolute().inset_0().overflow_hidden();
        let ink = if matches!(tile, Tile::Full(_)) { c.warning } else { c.accent_text };
        for (i, r) in layout.rects().into_iter().enumerate() {
            let selected = Some(i) == highlight;
            let frame =
                div().absolute().top(relative(r.y)).left(relative(r.x)).w(relative(r.w)).h(relative(r.h)).child(
                    div()
                        .absolute()
                        .inset(px(4.0))
                        .rounded(px(crate::widgets::CONTROL_RADIUS))
                        .overflow_hidden()
                        .border_1()
                        .border_color(ink.opacity(0.4))
                        .bg(c.bg.opacity(0.22))
                        .when(selected, |d| {
                            d.debug_selector(|| "tile-preview".into())
                                .border_2()
                                .border_color(ink)
                                .bg(ink.opacity(0.14))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .px_2()
                                        .py_1()
                                        .rounded(px(crate::widgets::CONTROL_RADIUS))
                                        .bg(c.bg)
                                        .when(!c.eink, |d| d.shadow_md())
                                        .text_color(ink)
                                        .ui_body()
                                        .child(Icon::from(icon).small())
                                        .child(cx.t(label)),
                                )
                        }),
                );
            overlay = overlay.child(frame);
        }
        overlay
    }
}
