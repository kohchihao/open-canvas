//! Clean geometry of each kind (local frame) and precise hit-testing.

use kurbo::{BezPath, Ellipse, Line, ParamCurveNearest, PathSeg, Point, Rect, RoundedRect, Shape, Vec2};

use crate::element::{Arrowhead, Corners, Element, Kind};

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
/// Cardinality marks (Excalidraw's `CARDINALITY_*` constants).
const ONE_OR_MANY_BAR_OFFSET: f64 = -0.25;
const INNER_BAR_OFFSET: f64 = -0.5;
const ZERO_CIRCLE_OFFSET: f64 = 1.5;
const ZERO_CIRCLE_SCALE: f64 = 0.8;

/// Full length of a head (`getArrowheadSize`).
fn head_size(h: Arrowhead) -> f64 {
    match h {
        Arrowhead::Arrow => ARROWHEAD_SIZE,
        Arrowhead::Diamond | Arrowhead::DiamondOutline => 12.0,
        Arrowhead::CardinalityOne | Arrowhead::CardinalityExactlyOne | Arrowhead::CardinalityZeroOrOne => 20.0,
        _ => 15.0,
    }
}

/// Angle of a head's sides, in degrees, at a size (`getArrowheadAngle`).
fn head_angle(h: Arrowhead, size: f64) -> f64 {
    match h {
        Arrowhead::Bar => 90.0,
        Arrowhead::Arrow => {
            let shrink = ((ARROWHEAD_SIZE - size) / (ARROWHEAD_SIZE - ARROWHEAD_WIDEST_SIZE)).clamp(0.0, 1.0);
            ARROWHEAD_ANGLE + (ARROWHEAD_WIDEST_ANGLE - ARROWHEAD_ANGLE) * shrink
        }
        _ => 25.0,
    }
}

fn is_cardinality(h: Arrowhead) -> bool {
    matches!(
        h,
        Arrowhead::CardinalityOne
            | Arrowhead::CardinalityMany
            | Arrowhead::CardinalityOneOrMany
            | Arrowhead::CardinalityExactlyOne
            | Arrowhead::CardinalityZeroOrOne
            | Arrowhead::CardinalityZeroOrMany
    )
}

/// How an arrow is drawn, for its heads.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeadContext {
    pub stroke_width: f64,
    pub elbow: bool,
    /// A round (curved) arrow: most heads never grow past the last segment.
    pub curved: bool,
}

/// The last segment's length, the one before it, and the turn between them (`getArrowheadCorner`).
fn head_corner(points: &[Point], cx: HeadContext) -> Option<(f64, f64, f64)> {
    let n = points.len();
    if n < 3 {
        return None;
    }
    let (tip, corner, prev) = (points[n - 1], points[n - 2], points[n - 3]);
    let (mut length, mut prev_length) = (tip.distance(corner), corner.distance(prev));
    if length == 0.0 || prev_length == 0.0 {
        return None;
    }
    if cx.elbow {
        let rounding = ELBOW_CORNER_RADIUS.min(length / 2.0).min(prev_length / 2.0) / 2.0;
        length -= rounding;
        prev_length -= rounding;
    }
    let turn = ((tip - corner).dot(corner - prev) / (length * prev_length)).clamp(-1.0, 1.0).acos();
    Some((length, prev_length, turn))
}

/// How big a cardinality mark may be next to a short last segment, as a fraction of full size.
fn cardinality_scale(mark: Arrowhead, (length, _, turn): (f64, f64, f64), stroke_width: f64) -> f64 {
    let bar = |offset: f64| {
        let a = head_angle(Arrowhead::CardinalityOne, 0.0).to_radians();
        length / (head_size(Arrowhead::CardinalityOne) * (offset + a.cos() + a.sin() * (turn / 2.0).tan()))
    };
    let crows_foot = || length / head_size(Arrowhead::CardinalityMany);
    let circle = || {
        (length - (stroke_width - 2.0) * ZERO_CIRCLE_SCALE / 2.0 - stroke_width)
            / (head_size(Arrowhead::CircleOutline) * (ZERO_CIRCLE_OFFSET + ZERO_CIRCLE_SCALE / 2.0))
    };
    let s = match mark {
        Arrowhead::CardinalityOne => bar(0.0),
        Arrowhead::CardinalityMany => crows_foot(),
        Arrowhead::CardinalityOneOrMany => crows_foot().min(bar(ONE_OR_MANY_BAR_OFFSET)),
        Arrowhead::CardinalityExactlyOne => bar(INNER_BAR_OFFSET).min(bar(0.0)),
        Arrowhead::CardinalityZeroOrOne => circle().min(bar(INNER_BAR_OFFSET)),
        Arrowhead::CardinalityZeroOrMany => crows_foot().min(circle()),
        _ => 1.0,
    };
    s.min(1.0)
}

/// Excalidraw's `getArrowheadSizeBeyondLastSegment`: how big part `h` of mark `mark` may grow
/// when the last segment is too short for it.
fn size_beyond_last_segment(points: &[Point], h: Arrowhead, mark: Arrowhead, cx: HeadContext) -> f64 {
    let Some(corner) = head_corner(points, cx) else { return 0.0 };
    let (length, prev_length, turn) = corner;
    let max = (length + prev_length) / 2.0;
    if is_cardinality(mark) {
        return if cx.curved { 0.0 } else { head_size(h) * cardinality_scale(mark, corner, cx.stroke_width) };
    }
    if matches!(h, Arrowhead::Circle | Arrowhead::CircleOutline) {
        return max;
    }
    if cx.curved {
        return 0.0;
    }
    let clear = |side: f64, clearance: f64| {
        let a = side.to_radians();
        if turn <= a { f64::INFINITY } else { (length * turn.sin() - clearance) / (turn - a).sin() }
    };
    match h {
        Arrowhead::Bar => max.min(length / (turn / 2.0).tan()),
        Arrowhead::Diamond | Arrowhead::DiamondOutline => length / 2.0,
        Arrowhead::Triangle | Arrowhead::TriangleOutline => max.min(clear(head_angle(h, 0.0), 0.0)),
        Arrowhead::Arrow => {
            let legible = ARROWHEAD_SIZE / 2.0;
            let sw = cx.stroke_width;
            legible.min(max).min(clear(head_angle(h, legible), sw)).min(clear(head_angle(h, 0.0), sw))
        }
        _ => 0.0,
    }
}

/// Excalidraw's `getArrowheadPoints` for part `h` of mark `mark` at one end of an arrow, moved
/// back from the tip by `offset` head lengths. `points` run towards this end (reverse them for
/// the start), `tip` is where the drawn line ends and `toward` a point on its last stretch that
/// gives the direction (Excalidraw: 0.3 of the way back along the last drawn curve).
/// Returns the points and the head's length: `[tip, side, side]` for most heads, `[tip, side,
/// back, side]` for diamonds, `[base, side, side]` for a crow's foot, `[centre]` for circles.
fn head_points(points: &[Point], tip: Point, toward: Point, cx: HeadContext, h: Arrowhead, mark: Arrowhead, offset: f64) -> Option<(Vec<Point>, f64)> {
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
    let full = head_size(h);
    let length = points[n - 1].distance(points[n - 2]);
    let share = if matches!(h, Arrowhead::Diamond | Arrowhead::DiamondOutline) { 0.25 } else { 0.5 };
    let mut size = full.min(length * share);
    if size < full {
        size = full.min(size.max(size_beyond_last_segment(points, h, mark, cx)));
    }
    let t = tip - dir * size * offset;
    let base = t - dir * size;
    if matches!(h, Arrowhead::Circle | Arrowhead::CircleOutline) {
        return Some((vec![t], size));
    }
    let a = head_angle(h, size).to_radians();
    let rot = |p: Point, c: Point, t: f64| {
        let v = p - c;
        c + Vec2::new(v.x * t.cos() - v.y * t.sin(), v.x * t.sin() + v.y * t.cos())
    };
    if matches!(h, Arrowhead::CardinalityMany | Arrowhead::CardinalityOneOrMany) {
        return Some((vec![base, rot(t, base, -a), rot(t, base, a)], size));
    }
    let (l, r) = (rot(base, t, -a), rot(base, t, a));
    if matches!(h, Arrowhead::Diamond | Arrowhead::DiamondOutline) {
        let back = points[n - 2] - t;
        let back = t + back / back.hypot().max(1e-9) * size * 2.0;
        return Some((vec![t, l, back, r], size));
    }
    Some((vec![t, l, r], size))
}

/// One drawn piece of an arrowhead.
#[derive(Clone, Debug, PartialEq)]
pub enum HeadPart {
    /// Straight strokes.
    Lines(Vec<[Point; 2]>),
    /// A closed polygon, stroked and filled: with the stroke colour, or the canvas when `hollow`.
    Polygon { points: Vec<Point>, hollow: bool },
    /// A circle, stroked and filled like a polygon.
    Circle { center: Point, diameter: f64, hollow: bool },
}

/// The pieces of head `head` at one end of an arrow, as Excalidraw draws them
/// (`getArrowheadShapes`). Arguments as for [`head_points`].
pub fn head_parts(points: &[Point], tip: Point, toward: Point, cx: HeadContext, head: Arrowhead) -> Vec<HeadPart> {
    use Arrowhead as A;
    let mark = head.drawn();
    let at = |h: A, offset: f64| head_points(points, tip, toward, cx, h, mark, offset);
    let to_tip = |h: A| at(h, 0.0).map(|(p, _)| HeadPart::Lines(vec![[p[1], p[0]], [p[2], p[0]]]));
    let bar = |offset: f64| at(A::CardinalityOne, offset).map(|(p, _)| HeadPart::Lines(vec![[p[1], p[2]]]));
    let circle = |h: A, offset: f64, scale: f64, hollow: bool| {
        at(h, offset).map(|(p, size)| HeadPart::Circle { center: p[0], diameter: (size + cx.stroke_width - 2.0) * scale, hollow })
    };
    let polygon = |h: A, hollow: bool| at(h, 0.0).map(|(points, _)| HeadPart::Polygon { points, hollow });
    let parts = match mark {
        A::Circle | A::CircleOutline => vec![circle(mark, 0.0, 1.0, mark == A::CircleOutline)],
        A::Triangle | A::TriangleOutline => vec![polygon(mark, mark == A::TriangleOutline)],
        A::Diamond | A::DiamondOutline => vec![polygon(mark, mark == A::DiamondOutline)],
        A::CardinalityOne => vec![bar(0.0)],
        A::CardinalityMany => vec![to_tip(A::CardinalityMany)],
        A::CardinalityOneOrMany => vec![to_tip(A::CardinalityMany), bar(ONE_OR_MANY_BAR_OFFSET)],
        A::CardinalityExactlyOne => vec![bar(INNER_BAR_OFFSET), bar(0.0)],
        A::CardinalityZeroOrOne => {
            vec![circle(A::CircleOutline, ZERO_CIRCLE_OFFSET, ZERO_CIRCLE_SCALE, true), bar(INNER_BAR_OFFSET)]
        }
        A::CardinalityZeroOrMany => {
            vec![to_tip(A::CardinalityMany), circle(A::CircleOutline, ZERO_CIRCLE_OFFSET, ZERO_CIRCLE_SCALE, true)]
        }
        _ => vec![to_tip(mark)],
    };
    parts.into_iter().flatten().collect()
}

/// An arrow's heads on a straight-segment path (local frame), each as its pieces: the end head
/// first, then the start head.
pub fn arrowheads(points: &[Point], stroke_width: f64, start: Option<Arrowhead>, end: Option<Arrowhead>) -> Vec<Vec<HeadPart>> {
    let cx = HeadContext { stroke_width, ..Default::default() };
    let one = |pts: &[Point], h: Arrowhead| {
        let n = pts.len();
        if n < 2 {
            return Vec::new();
        }
        head_parts(pts, pts[n - 1], pts[n - 2].lerp(pts[n - 1], 0.7), cx, h)
    };
    let rev: Vec<Point> = points.iter().rev().copied().collect();
    end.map(|h| one(points, h)).into_iter().chain(start.map(|h| one(&rev, h))).collect()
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
        let lines = |pts: &[Point], toward: Point| match &head_parts(pts, pts[1], toward, HeadContext::default(), Arrowhead::Arrow)[..] {
            [HeadPart::Lines(l)] => (l[0][1], l[0][0], l[1][0]),
            p => panic!("{p:?}"),
        };
        let pts = [Point::new(0.0, 0.0), Point::new(200.0, 0.0)];
        let (tip, a, b) = lines(&pts, Point::new(140.0, 0.0));
        assert_eq!(tip, pts[1]);
        for s in [a, b] {
            assert!((tip.distance(s) - 25.0).abs() < 1e-9);
            assert!(((tip.y - s.y).abs().atan2(tip.x - s.x).to_degrees() - 20.0).abs() < 1e-9);
        }
        // A 20 long arrow gets a 10 long head, opened to 30°.
        let pts = [Point::new(0.0, 0.0), Point::new(20.0, 0.0)];
        let (tip, a, _) = lines(&pts, Point::new(14.0, 0.0));
        assert!((tip.distance(a) - 10.0).abs() < 1e-9);
        assert!(((tip.y - a.y).abs().atan2(tip.x - a.x).to_degrees() - 30.0).abs() < 1e-9);
    }
}
