//! Clean geometry of each kind (local frame) and precise hit-testing.

use kurbo::{BezPath, Ellipse, Line, ParamCurveNearest, PathSeg, Point, Rect, RoundedRect, Shape, Vec2};

use crate::element::{Corners, Element, Kind};

/// Excalidraw's rounded rectangles (`roundness` type 3, "adaptive"): a 32 pt radius, or a
/// quarter of the short side when that is 128 or less (`getCornerRadius`).
pub const ADAPTIVE_RADIUS: f64 = 32.0;

/// Corner radius of a rounded rectangle `w` × `h`, as Excalidraw's adaptive radius.
pub fn corner_radius(w: f64, h: f64) -> f64 {
    let x = w.abs().min(h.abs());
    if x <= ADAPTIVE_RADIUS / 0.25 { x * 0.25 } else { ADAPTIVE_RADIUS }
}

/// A rounded rectangle as Excalidraw draws it: straight sides joined by quadratic corners.
pub fn round_rect(w: f64, h: f64) -> BezPath {
    let r = corner_radius(w, h);
    let mut p = BezPath::new();
    p.move_to((r, 0.0));
    p.line_to((w - r, 0.0));
    p.quad_to((w, 0.0), (w, r));
    p.line_to((w, h - r));
    p.quad_to((w, h), (w - r, h));
    p.line_to((r, h));
    p.quad_to((0.0, h), (0.0, h - r));
    p.line_to((0.0, r));
    p.quad_to((0.0, 0.0), (r, 0.0));
    p
}

/// A diamond's corners as Excalidraw places them (`getDiamondPoints`): top, right, bottom, left.
/// The top and bottom sit at `floor(w / 2) + 1`, the sides at `floor(h / 2) + 1`.
pub fn diamond_points(w: f64, h: f64) -> [Point; 4] {
    let (cx, cy) = ((w / 2.0).floor() + 1.0, (h / 2.0).floor() + 1.0);
    [Point::new(cx, 0.0), Point::new(w, cy), Point::new(cx, h), Point::new(0.0, cy)]
}

pub fn diamond(r: Rect) -> BezPath {
    let [t, ri, b, l] = diamond_points(r.width(), r.height()).map(|p| p + r.origin().to_vec2());
    let mut p = BezPath::new();
    p.move_to(t);
    p.line_to(ri);
    p.line_to(b);
    p.line_to(l);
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

/// A diamond with rounded corners as Excalidraw draws it (`roundness` type 2): each corner cut a
/// quarter of the half-width across and a quarter of the half-height down, bent through the corner.
pub fn round_diamond(r: Rect) -> BezPath {
    let [t, ri, b, l] = diamond_points(r.width(), r.height());
    let vr = (t.x - l.x).abs() * 0.25;
    let hr = (ri.y - t.y).abs() * 0.25;
    let mut p = BezPath::new();
    p.move_to((t.x + vr, t.y + hr));
    p.line_to((ri.x - vr, ri.y - hr));
    p.curve_to(ri, ri, Point::new(ri.x - vr, ri.y + hr));
    p.line_to((b.x + vr, b.y - hr));
    p.curve_to(b, b, Point::new(b.x - vr, b.y - hr));
    p.line_to((l.x + vr, l.y + hr));
    p.curve_to(l, l, Point::new(l.x + vr, l.y - hr));
    p.line_to((t.x - vr, t.y + hr));
    p.curve_to(t, t, Point::new(t.x + vr, t.y + hr));
    p.apply_affine(kurbo::Affine::translate(r.origin().to_vec2()));
    p
}

/// Excalidraw rounds every bend of an elbow arrow (`ELBOW_ARROW_CORNER_RADIUS`).
pub const ELBOW_CORNER_RADIUS: f64 = 16.0;

/// Is the step from `o` to `p` more horizontal than vertical (Excalidraw's `vectorToHeading`)?
fn heads_horizontally(p: Point, o: Point) -> bool {
    let (x, y) = (p.x - o.x, p.y - o.y);
    x > y.abs() || x <= -y.abs()
}

/// An elbow route as Excalidraw draws it (`generateElbowArrowShape`): straight runs, each bend a
/// quadratic of radius `radius` (at most half of either neighbouring run). Jogs shorter than a
/// point between two runs heading the same way are drawn straight.
pub fn elbow_path(route: &[Point], radius: f64) -> BezPath {
    let is_jog = |i: usize| {
        if i < 2 || i + 2 > route.len() {
            return false;
        }
        let (a, b, c, d) = (route[i - 2], route[i - 1], route[i], route[i + 1]);
        b.distance(c) < 1.0 && a.distance(b) >= 1.0 && c.distance(d) >= 1.0 && (b - a).dot(d - c) > 0.0
    };
    let pts: Vec<Point> = route.iter().enumerate().filter(|&(i, _)| !is_jog(i) && !is_jog(i + 1)).map(|(_, p)| *p).collect();
    let mut p = BezPath::new();
    let Some(&first) = pts.first() else { return p };
    p.move_to(first);
    for i in 1..pts.len().saturating_sub(1) {
        let (prev, point, next) = (pts[i - 1], pts[i], pts[i + 1]);
        let corner = radius.min(point.distance(next) / 2.0).min(point.distance(prev) / 2.0);
        let toward = |q: Point, horizontal: bool| {
            if horizontal {
                Point::new(if q.x < point.x { point.x - corner } else { point.x + corner }, point.y)
            } else {
                Point::new(point.x, if q.y < point.y { point.y - corner } else { point.y + corner })
            }
        };
        p.line_to(toward(prev, heads_horizontally(point, prev)));
        p.quad_to(point, toward(next, heads_horizontally(next, point)));
    }
    if pts.len() > 1 {
        p.line_to(pts[pts.len() - 1]);
    }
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
        Kind::Rectangle => {
            let mut p = round_rect(r.width(), r.height());
            p.apply_affine(kurbo::Affine::translate(r.origin().to_vec2()));
            p
        }
        Kind::Ellipse => Ellipse::from_rect(r).to_path(0.1),
        Kind::Diamond if e.style.corners == Corners::Sharp => diamond(r),
        Kind::Diamond => round_diamond(r),
        Kind::Line { .. } | Kind::Arrow { .. } | Kind::Freedraw { .. } => polyline(&e.local_points()),
        Kind::Text { .. } | Kind::Image { .. } | Kind::Frame { .. } => r.to_path(0.1),
        Kind::Sticky { .. } => RoundedRect::from_rect(r, STICKY_RADIUS).to_path(0.1),
    }
}

/// Excalidraw's "arrow" arrowhead: 25 long, 20° to each side (`getArrowheadSize`, `getArrowheadAngle`).
pub const ARROWHEAD_SIZE: f64 = 25.0;
const ARROWHEAD_ANGLE: f64 = 20.0;
/// Shrunk heads open up to 30° by the time they are 10 long.
const ARROWHEAD_WIDEST_ANGLE: f64 = 30.0;
const ARROWHEAD_WIDEST_SIZE: f64 = 10.0;

fn arrowhead_angle(size: f64) -> f64 {
    let shrink = ((ARROWHEAD_SIZE - size) / (ARROWHEAD_SIZE - ARROWHEAD_WIDEST_SIZE)).clamp(0.0, 1.0);
    ARROWHEAD_ANGLE + (ARROWHEAD_WIDEST_ANGLE - ARROWHEAD_ANGLE) * shrink
}

/// How an arrow is drawn, for its heads.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeadContext {
    pub stroke_width: f64,
    pub elbow: bool,
    /// A round (curved) arrow: its head never grows past the last segment.
    pub curved: bool,
}

/// Excalidraw's `getArrowheadSizeBeyondLastSegment` for an "arrow" head: how big the head may
/// grow when the last segment is too short for it.
fn size_beyond_last_segment(tip: Point, corner: Point, prev: Point, cx: HeadContext) -> f64 {
    let (mut length, mut prev_length) = (tip.distance(corner), corner.distance(prev));
    if length == 0.0 || prev_length == 0.0 || cx.curved {
        return 0.0;
    }
    if cx.elbow {
        let rounding = ELBOW_CORNER_RADIUS.min(length / 2.0).min(prev_length / 2.0) / 2.0;
        length -= rounding;
        prev_length -= rounding;
    }
    let turn = ((tip - corner).dot(corner - prev) / (length * prev_length)).clamp(-1.0, 1.0).acos();
    let max = (length + prev_length) / 2.0;
    let clear = |side: f64| {
        let a = side.to_radians();
        if turn <= a { f64::INFINITY } else { (length * turn.sin() - cx.stroke_width) / (turn - a).sin() }
    };
    let legible = ARROWHEAD_SIZE / 2.0;
    legible.min(max).min(clear(arrowhead_angle(legible))).min(clear(arrowhead_angle(0.0)))
}

/// An "arrow" head at one end of an arrow, as Excalidraw places it (`getArrowheadPoints`):
/// `[tip, side, side]`. `points` run towards this end (reverse them for the start), `tip` is
/// where the drawn line ends and `toward` a point on its last stretch that gives the direction
/// (Excalidraw: 0.3 of the way back along the last drawn curve).
pub fn arrowhead_points(points: &[Point], tip: Point, toward: Point, cx: HeadContext) -> Option<[Point; 3]> {
    let n = points.len();
    if n < 2 {
        return None;
    }
    let d = tip - toward;
    let dist = d.hypot();
    if dist < 1e-9 {
        return None;
    }
    let dir = d / dist;
    let length = points[n - 1].distance(points[n - 2]);
    let mut size = ARROWHEAD_SIZE.min(length * 0.5);
    if size < ARROWHEAD_SIZE && n >= 3 {
        size = ARROWHEAD_SIZE.min(size.max(size_beyond_last_segment(points[n - 1], points[n - 2], points[n - 3], cx)));
    }
    let base = tip - dir * size;
    let a = arrowhead_angle(size).to_radians();
    let rot = |p: Point, t: f64| {
        let v = p - tip;
        tip + Vec2::new(v.x * t.cos() - v.y * t.sin(), v.x * t.sin() + v.y * t.cos())
    };
    Some([tip, rot(base, -a), rot(base, a)])
}

/// The two sides of an arrowhead at the end of a straight-segment arrow (local frame).
pub fn arrowhead(points: &[Point], stroke_width: f64) -> Option<BezPath> {
    let n = points.len();
    if n < 2 {
        return None;
    }
    let tip = points[n - 1];
    let toward = points[n - 2].lerp(tip, 0.7);
    let [tip, l, r] = arrowhead_points(points, tip, toward, HeadContext { stroke_width, ..Default::default() })?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::PathEl;

    #[test]
    fn corner_radius_is_excalidraws_adaptive_radius() {
        assert_eq!(corner_radius(400.0, 300.0), 32.0);
        assert_eq!(corner_radius(200.0, 129.0), 32.0);
        assert_eq!(corner_radius(200.0, 128.0), 32.0);
        assert_eq!(corner_radius(200.0, 100.0), 25.0);
        assert_eq!(corner_radius(40.0, 60.0), 10.0);
    }

    #[test]
    fn diamond_corners_sit_one_past_the_floored_middle() {
        let [t, r, b, l] = diamond_points(201.0, 141.0);
        assert_eq!((t, r, b, l), (Point::new(101.0, 0.0), Point::new(201.0, 71.0), Point::new(101.0, 141.0), Point::new(0.0, 71.0)));
    }

    #[test]
    fn elbow_bends_are_quadratics_of_radius_16() {
        let route = [Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(100.0, 100.0)];
        let els = elbow_path(&route, ELBOW_CORNER_RADIUS).elements().to_vec();
        assert_eq!(
            els,
            vec![
                PathEl::MoveTo(Point::new(0.0, 0.0)),
                PathEl::LineTo(Point::new(84.0, 0.0)),
                PathEl::QuadTo(Point::new(100.0, 0.0), Point::new(100.0, 16.0)),
                PathEl::LineTo(Point::new(100.0, 100.0)),
            ]
        );
        // A short run halves the radius.
        let short = [Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(100.0, 20.0)];
        let els = elbow_path(&short, ELBOW_CORNER_RADIUS).elements().to_vec();
        assert_eq!(els[1], PathEl::LineTo(Point::new(90.0, 0.0)));
    }

    #[test]
    fn arrowheads_are_25_long_at_20_degrees_and_open_when_shrunk() {
        let pts = [Point::new(0.0, 0.0), Point::new(200.0, 0.0)];
        let [tip, a, b] = arrowhead_points(&pts, pts[1], Point::new(140.0, 0.0), HeadContext::default()).unwrap();
        assert_eq!(tip, pts[1]);
        for s in [a, b] {
            assert!((tip.distance(s) - 25.0).abs() < 1e-9);
            assert!(((tip.y - s.y).abs().atan2(tip.x - s.x).to_degrees() - 20.0).abs() < 1e-9);
        }
        // A 20 long arrow gets a 10 long head, opened to 30°.
        let pts = [Point::new(0.0, 0.0), Point::new(20.0, 0.0)];
        let [tip, a, _] = arrowhead_points(&pts, pts[1], Point::new(14.0, 0.0), HeadContext::default()).unwrap();
        assert!((tip.distance(a) - 10.0).abs() < 1e-9);
        assert!(((tip.y - a.y).abs().atan2(tip.x - a.x).to_degrees() - 30.0).abs() < 1e-9);
    }
}
