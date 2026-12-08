//! Clean geometry of each kind (local frame) and precise hit-testing.

use kurbo::{BezPath, Ellipse, Line, ParamCurveNearest, PathSeg, Point, Rect, RoundedRect, Shape, Vec2};

use crate::element::{Corners, Element, Kind};

/// Corner radius of rectangles: 12 pt, at most a quarter of the short side.
pub fn corner_radius(w: f64, h: f64) -> f64 {
    12.0_f64.min(w.abs().min(h.abs()) * 0.25)
}

pub fn diamond(r: Rect) -> BezPath {
    let c = r.center();
    let mut p = BezPath::new();
    p.move_to((c.x, r.y0));
    p.line_to((r.x1, c.y));
    p.line_to((c.x, r.y1));
    p.line_to((r.x0, c.y));
    p.close_path();
    p
}

pub fn polyline(points: &[Point]) -> BezPath {
    let mut p = BezPath::new();
    if let Some(first) = points.first() {
        p.move_to(*first);
        for q in &points[1..] {
            p.line_to(*q);
        }
    }
    p
}

/// A diamond with its corners rounded (radius about a quarter of the short half-diagonal, ≤ 12).
pub fn round_diamond(r: Rect) -> BezPath {
    let c = r.center();
    let pts = [Point::new(c.x, r.y0), Point::new(r.x1, c.y), Point::new(c.x, r.y1), Point::new(r.x0, c.y)];
    let side = pts[0].distance(pts[1]);
    let cut = (corner_radius(r.width(), r.height()) * 1.2).min(side * 0.3);
    if cut < 0.5 {
        return diamond(r);
    }
    let toward = |a: Point, b: Point| a + (b - a) * (cut / a.distance(b));
    let mut p = BezPath::new();
    for i in 0..4 {
        let (prev, cur, next) = (pts[(i + 3) % 4], pts[i], pts[(i + 1) % 4]);
        let (a, b) = (toward(cur, prev), toward(cur, next));
        if i == 0 {
            p.move_to(a);
        } else {
            p.line_to(a);
        }
        p.quad_to(cur, b);
    }
    p.close_path();
    p
}

/// The clean outline of an element in its local frame. Lines, arrows and drawings are open paths.
/// Sticky notes: corner radius, inner padding and text size (the mockup's).
pub const STICKY_RADIUS: f64 = 4.0;
pub const STICKY_PADDING: f64 = 12.0;
pub const STICKY_FONT_SIZE: f64 = 13.0;
pub const STICKY_FILL: &str = "#f8e6a6";
pub const STICKY_INK: &str = "#3d3420";
/// The band above a frame that holds its title (picks the frame).
pub const FRAME_TITLE_BAND: f64 = 20.0;

pub fn outline(e: &Element) -> BezPath {
    let r = e.local_rect();
    match &e.kind {
        Kind::Rectangle if e.style.corners == Corners::Sharp => r.to_path(0.1),
        Kind::Rectangle => RoundedRect::from_rect(r, corner_radius(r.width(), r.height())).to_path(0.1),
        Kind::Ellipse => Ellipse::from_rect(r).to_path(0.1),
        Kind::Diamond if e.style.corners == Corners::Sharp => diamond(r),
        Kind::Diamond => round_diamond(r),
        Kind::Line { .. } | Kind::Arrow { .. } | Kind::Freedraw { .. } => polyline(&e.local_points()),
        Kind::Text { .. } | Kind::Image { .. } | Kind::Frame { .. } => r.to_path(0.1),
        Kind::Sticky { .. } => RoundedRect::from_rect(r, STICKY_RADIUS).to_path(0.1),
    }
}

/// The two barbs of an arrowhead at the end of `points` (local frame).
pub fn arrowhead(points: &[Point], stroke_width: f64) -> Option<BezPath> {
    let n = points.len();
    if n < 2 {
        return None;
    }
    let tip = points[n - 1];
    // Use the last point far enough from the tip for a stable direction.
    let from = points[..n - 1].iter().rev().find(|p| p.distance(tip) > 1.0).copied().unwrap_or(points[0]);
    let dir = tip - from;
    if dir.hypot() < 1e-6 {
        return None;
    }
    let dir = dir.normalize();
    // An open chevron as in the mockup: 10 pt barbs at ~37 degrees for a 2 pt line.
    let len = (8.0 + stroke_width).min(tip.distance(points[0]) * 0.5).max(4.0);
    let a = 0.64_f64;
    let rot = |v: Vec2, t: f64| Vec2::new(v.x * t.cos() - v.y * t.sin(), v.x * t.sin() + v.y * t.cos());
    let l = tip - rot(dir, a) * len;
    let r = tip - rot(dir, -a) * len;
    let mut p = BezPath::new();
    p.move_to(l);
    p.line_to(tip);
    p.line_to(r);
    Some(p)
}

/// An arrow's heads: always one at the end, and one at the start when `start_head` is set.
pub fn arrowheads(points: &[Point], stroke_width: f64, start_head: bool) -> Vec<BezPath> {
    let mut heads: Vec<BezPath> = arrowhead(points, stroke_width).into_iter().collect();
    if start_head {
        let rev: Vec<Point> = points.iter().rev().copied().collect();
        heads.extend(arrowhead(&rev, stroke_width));
    }
    heads
}

fn distance_to_path(path: &BezPath, p: Point) -> f64 {
    path.segments()
        .map(|s: PathSeg| s.nearest(p, 0.1).distance_sq)
        .fold(f64::INFINITY, f64::min)
        .sqrt()
}

fn distance_to_polyline(points: &[Point], p: Point) -> f64 {
    match points.len() {
        0 => f64::INFINITY,
        1 => points[0].distance(p),
        _ => points
            .windows(2)
            .map(|w| Line::new(w[0], w[1]).nearest(p, 0.1).distance_sq)
            .fold(f64::INFINITY, f64::min)
            .sqrt(),
    }
}

/// Does `world` (a point) hit the element, within `tolerance` world units of its stroke?
/// Filled shapes and text also hit inside.
pub fn hit_test(e: &Element, world: Point, tolerance: f64) -> bool {
    if e.is_deleted {
        return false;
    }
    if !e.world_bounds().inflate(tolerance, tolerance).contains(world) {
        return false;
    }
    let local = e.transform().inverse() * world;
    let reach = tolerance + e.style.stroke_width / 2.0;
    match &e.kind {
        Kind::Text { .. } | Kind::Image { .. } | Kind::Sticky { .. } => e.local_rect().inflate(tolerance, tolerance).contains(local),
        // A frame is picked by its border or its title, so the shapes inside it stay clickable.
        Kind::Frame { .. } => {
            let title = Rect::new(0.0, -FRAME_TITLE_BAND, e.width.min(200.0), 0.0);
            title.contains(local) || distance_to_path(&outline(e), local) <= reach
        }
        Kind::Line { .. } | Kind::Arrow { .. } => distance_to_polyline(&e.local_points(), local) <= reach,
        Kind::Freedraw { .. } => distance_to_polyline(&e.local_points(), local) <= reach + e.style.stroke_width,
        _ => {
            let path = outline(e);
            (e.style.has_fill() && path.contains(local)) || distance_to_path(&path, local) <= reach
        }
    }
}

/// Is the element entirely inside a world rectangle (marquee selection)?
pub fn inside(e: &Element, r: Rect) -> bool {
    let b = e.transform().transform_rect_bbox(e.local_rect());
    !e.is_deleted && r.contains(b.origin()) && r.contains(Point::new(b.x1, b.y1))
}

/// Does the segment a→b (world) touch the element? Used by the eraser.
pub fn segment_hits(e: &Element, a: Point, b: Point, tolerance: f64) -> bool {
    let steps = ((a.distance(b) / (tolerance.max(1.0))).ceil() as usize).clamp(1, 64);
    (0..=steps).any(|i| hit_test(e, a.lerp(b, i as f64 / steps as f64), tolerance))
}
