//! Screen-space Freeform arrows. Painting and picking share the clipped line.

type Point = (f32, f32);
type Rect = (f32, f32, f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardArrow {
    pub start: Point,
    pub end: Point,
}

fn center((x, y, w, h): Rect) -> Point {
    (x + w * 0.5, y + h * 0.5)
}

fn direction((x, y): Point, (u, v): Point) -> Option<Point> {
    let (dx, dy) = (u - x, v - y);
    let length = dx.hypot(dy);
    (length.is_finite() && length > 0.0).then(|| (dx / length, dy / length))
}

// Follow a ray from inside the card until it meets its first edge.
fn edge((x, y, w, h): Rect, (dx, dy): Point, (ox, oy): Point) -> Point {
    let (u, v) = (x + w * 0.5 + ox, y + h * 0.5 + oy);
    let distance = |half: f32, offset: f32, d: f32| {
        if d == 0.0 { f32::INFINITY } else { (half - offset * d.signum()) / d.abs() }
    };
    let t = distance(w * 0.5, ox, dx).min(distance(h * 0.5, oy, dy));
    (u + t * dx, v + t * dy)
}

impl CardArrow {
    /// Two opposite arrows take opposite sides of the centre line. Keep
    /// enough room for the labels, but don't leave a card at low zoom.
    pub fn between(from: Rect, to: Rect, reciprocal: bool) -> Option<Self> {
        let (dx, dy) = direction(center(from), center(to))?;
        let small_side = from.2.min(from.3).min(to.2).min(to.3);
        if small_side <= 0.0
            || (from.0 <= to.0 + to.2 && to.0 <= from.0 + from.2 && from.1 <= to.1 + to.3 && to.1 <= from.1 + from.3)
        {
            return None;
        }
        let side = if reciprocal { (small_side * 0.32).min(15.0) } else { 0.0 };
        let offset = (-dy * side, dx * side);
        let start = edge(from, (dx, dy), offset);
        let end = edge(to, (-dx, -dy), offset);
        Some(Self { start, end })
    }

    pub fn toward(from: Rect, pointer: Point) -> Option<Self> {
        let (x, y, w, h) = from;
        if w <= 0.0 || h <= 0.0 || (pointer.0 >= x && pointer.0 <= x + w && pointer.1 >= y && pointer.1 <= y + h) {
            return None;
        }
        let start = edge(from, direction(center(from), pointer)?, (0.0, 0.0));
        Some(Self { start, end: pointer })
    }

    pub fn midpoint(self) -> Point {
        ((self.start.0 + self.end.0) * 0.5, (self.start.1 + self.end.1) * 0.5)
    }

    /// Distance to the segment, not to the infinite line behind either card.
    pub fn distance(self, (x, y): Point) -> f32 {
        let (u, v) = self.start;
        let (dx, dy) = (self.end.0 - u, self.end.1 - v);
        let t = (((x - u) * dx + (y - v) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - u - t * dx).hypot(y - v - t * dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rect = (10.0, 20.0, 100.0, 50.0);
    const B: Rect = (210.0, 20.0, 100.0, 50.0);

    #[test]
    fn card_arrows_stop_on_the_edges_and_pick_only_the_visible_span() {
        let arrow = CardArrow::between(A, B, false).unwrap();
        assert_eq!((arrow.start, arrow.end), ((110.0, 45.0), (210.0, 45.0)));
        assert_eq!(arrow.midpoint(), (160.0, 45.0));
        assert_eq!(arrow.distance((160.0, 50.0)), 5.0);
        assert_eq!(arrow.distance((100.0, 45.0)), 10.0);
        assert_eq!(arrow.distance((216.0, 53.0)), 10.0);
        let vertical = CardArrow::between(A, (10.0, -100.0, 100.0, 50.0), false).unwrap();
        assert_eq!((vertical.start, vertical.end), ((60.0, 20.0), (60.0, -50.0)));
        let diagonal = CardArrow::between(A, (110.0, 120.0, 100.0, 50.0), false).unwrap();
        assert_eq!((diagonal.start, diagonal.end), ((85.0, 70.0), (135.0, 120.0)));
        assert_eq!(CardArrow::toward(A, diagonal.end), Some(diagonal));
    }

    #[test]
    fn card_arrows_separate_opposite_directions_and_skip_overlaps() {
        let ab = CardArrow::between(A, B, true).unwrap();
        let ba = CardArrow::between(B, A, true).unwrap();
        assert!(ab.start.1 > 45.0 && ba.end.1 < 45.0);
        assert!(ba.distance(ab.midpoint()) > 20.0);
        let tiny = CardArrow::between((0.0, 0.0, 30.0, 15.0), B, true).unwrap();
        assert!((0.0..=15.0).contains(&tiny.start.1));
        assert_eq!(CardArrow::between(A, A, false), None);
        assert_eq!(CardArrow::between(A, (109.0, 69.0, 100.0, 50.0), true), None);
        assert_eq!(CardArrow::between(A, (f32::INFINITY, 1.0, 10.0, 10.0), false), None);
        assert_eq!(CardArrow::toward(A, (25.0, 40.0)), None);
    }
}
