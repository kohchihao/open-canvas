//! Connectors: where a bound line or arrow end sits on a shape, and orthogonal (elbow) routes.
//!
//! Pure geometry in world coordinates. The editor decides when to bind and re-route.

use kurbo::{PathEl, Point, Rect, Vec2};

use crate::element::{Element, Kind};
use crate::geom;
use crate::scene::Scene;

/// Space between a bound end and the shape's outline, before the shape's stroke
/// (Excalidraw's `BASE_BINDING_GAP`).
pub const GAP: f64 = 5.0;

/// Space between a bound end and `target`'s outline: 5 past the edge of its stroke
/// (Excalidraw's `getBindingGap`).
pub fn gap_for(target: &Element) -> f64 {
    GAP + target.style.stroke_width / 2.0
}
/// How far an elbow route runs straight out of a shape before it turns.
pub const STUB: f64 = 24.0;

/// Shapes a line or arrow can attach to.
pub fn can_bind(e: &Element) -> bool {
    !e.is_deleted && (e.kind.is_box() || matches!(e.kind, Kind::Text { .. } | Kind::Image { .. } | Kind::Sticky { .. }))
}

/// The shape's outline as a closed polygon in world coordinates.
pub fn outline_world(e: &Element) -> Vec<Point> {
    let t = e.transform();
    let path = geom::outline(e);
    let mut pts = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), 0.25, |el| {
        if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
            pts.push(t * p);
        }
    });
    if let (Some(&a), Some(&b)) = (pts.first(), pts.last()) {
        if a.distance(b) > 1e-9 {
            pts.push(a);
        }
    }
    pts
}

fn inside_polygon(poly: &[Point], p: Point) -> bool {
    let mut inside = false;
    for w in poly.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

fn distance_to_polygon(poly: &[Point], p: Point) -> f64 {
    poly.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let t = if ab.hypot2() < 1e-12 { 0.0 } else { ((p - a).dot(ab) / ab.hypot2()).clamp(0.0, 1.0) };
            p.distance(a + ab * t)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The topmost shape a line end at `p` would attach to: `p` inside it, or within `tolerance` of
/// its outline. `exclude` is the line itself.
pub fn bind_target<'a>(scene: &'a Scene, p: Point, tolerance: f64, exclude: &str) -> Option<&'a Element> {
    let r = Rect::from_center_size(p, (tolerance * 2.0, tolerance * 2.0));
    scene
        .query(r)
        .into_iter()
        .rev()
        .map(|i| scene.at(i))
        .filter(|e| e.id != exclude && can_bind(e))
        .find(|e| {
            let poly = outline_world(e);
            inside_polygon(&poly, p) || distance_to_polygon(&poly, p) <= tolerance
        })
}

/// The middle of each side of a shape (top, right, bottom, left), where line ends snap.
pub fn anchors(target: &Element) -> [Point; 4] {
    let (w, h) = (target.width, target.height);
    let t = target.transform();
    [Point::new(w / 2.0, 0.0), Point::new(w, h / 2.0), Point::new(w / 2.0, h), Point::new(0.0, h / 2.0)].map(|p| t * p)
}

/// The side middle nearest `p` within `radius`, on the topmost shape a line could attach to
/// (not `exclude`, the line, nor `other`, the shape its other end is on).
pub fn nearest_anchor<'a>(scene: &'a Scene, p: Point, radius: f64, exclude: &str, other: Option<&str>) -> Option<(&'a Element, Point)> {
    let r = Rect::from_center_size(p, (radius * 2.0, radius * 2.0));
    let mut best: Option<(&Element, Point, f64)> = None;
    for e in scene.query(r).into_iter().rev().map(|i| scene.at(i)) {
        if e.id == exclude || Some(e.id.as_str()) == other || !can_bind(e) {
            continue;
        }
        for a in anchors(e) {
            let d = a.distance(p);
            if d <= radius && best.is_none_or(|(_, _, bd)| d < bd - 1e-9) {
                best = Some((e, a, d));
            }
        }
    }
    best.map(|(e, a, _)| (e, a))
}

/// Where in the shape's box `world` lies, as fractions clamped to 0..1.
pub fn focus_of(target: &Element, world: Point) -> [f64; 2] {
    let local = target.transform().inverse() * world;
    let f = |v: f64, size: f64| if size.abs() < 1e-9 { 0.5 } else { (v / size).clamp(0.0, 1.0) };
    [f(local.x, target.width), f(local.y, target.height)]
}

/// The world point a focus stands for.
pub fn focus_point(target: &Element, focus: [f64; 2]) -> Point {
    target.transform() * Point::new(focus[0] * target.width, focus[1] * target.height)
}

/// Where a straight end aimed from `from` at `toward` (inside the shape) meets the outline,
/// `gap` before it. From inside the shape it is `toward` itself.
pub fn edge_point(target: &Element, from: Point, toward: Point, gap: f64) -> Point {
    let poly = outline_world(target);
    // Coming from inside the shape, or from a rounded corner of its box, there is no edge to stop at.
    let inside_box = target.transform().inverse() * from;
    if inside_polygon(&poly, from) || target.local_rect().contains(inside_box) {
        return toward;
    }
    let d = toward - from;
    let mut best: Option<f64> = None;
    for w in poly.windows(2) {
        let (a, b) = (w[0], w[1]);
        let e = b - a;
        let den = d.cross(e);
        if den.abs() < 1e-12 {
            continue;
        }
        let t = (a - from).cross(e) / den;
        let u = (a - from).cross(d) / den;
        if (-1e-9..=1.0 + 1e-9).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) && best.is_none_or(|bt| t < bt) {
            best = Some(t);
        }
    }
    match best {
        Some(t) => {
            let hit = from + d * t;
            let len = d.hypot();
            if len < 1e-9 { hit } else { hit - d / len * gap.min(t * len) }
        }
        None => toward,
    }
}

// MARK: Elbow routes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    /// Unit vector pointing out of the shape on this side.
    pub fn dir(self) -> Vec2 {
        match self {
            Side::Left => Vec2::new(-1.0, 0.0),
            Side::Right => Vec2::new(1.0, 0.0),
            Side::Top => Vec2::new(0.0, -1.0),
            Side::Bottom => Vec2::new(0.0, 1.0),
        }
    }
}

/// The side of `b` that faces `other`.
pub fn facing_side(b: Rect, other: Point) -> Side {
    let d = other - b.center();
    let (hw, hh) = ((b.width() / 2.0).max(1.0), (b.height() / 2.0).max(1.0));
    if (d.x / hw).abs() >= (d.y / hh).abs() {
        if d.x >= 0.0 { Side::Right } else { Side::Left }
    } else if d.y >= 0.0 {
        Side::Bottom
    } else {
        Side::Top
    }
}

/// The side an elbow end bound at `focus` leaves `target` through. An end attached on or near an
/// edge (as Excalidraw's elbow arrows are, and as an end dropped next to a shape is) leaves through
/// that edge, so an arrow can come out of the bottom of a box even when its target is to the side.
/// An end attached well inside the shape leaves through the side facing `other`.
pub fn bound_side(target: &Element, focus: [f64; 2], bbox: Rect, other: Point) -> Side {
    let (w, h) = (target.width.abs(), target.height.abs());
    if target.angle.abs() < 1e-6 && w > 1e-6 && h > 1e-6 {
        let (x, y) = (focus[0] * w, focus[1] * h);
        let near = (0.25 * w.min(h)).min(12.0);
        let edges = [(x, Side::Left), (w - x, Side::Right), (y, Side::Top), (h - y, Side::Bottom)];
        let (d, side) = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        if d <= near {
            return side;
        }
    }
    facing_side(bbox, other)
}

/// A point `gap` outside `side` of `b`, level with `along` (kept off the corners).
pub fn side_point(b: Rect, side: Side, along: Point, gap: f64) -> Point {
    let clamp = |v: f64, lo: f64, hi: f64| {
        let m = ((hi - lo) / 4.0).min(8.0);
        if hi - lo <= 2.0 * m { (lo + hi) / 2.0 } else { v.clamp(lo + m, hi - m) }
    };
    match side {
        Side::Left => Point::new(b.x0 - gap, clamp(along.y, b.y0, b.y1)),
        Side::Right => Point::new(b.x1 + gap, clamp(along.y, b.y0, b.y1)),
        Side::Top => Point::new(clamp(along.x, b.x0, b.x1), b.y0 - gap),
        Side::Bottom => Point::new(clamp(along.x, b.x0, b.x1), b.y1 + gap),
    }
}

/// Unit axis vector of the larger component of `v` (right when zero).
pub fn axis_dir(v: Vec2) -> Vec2 {
    if v.x.abs() >= v.y.abs() {
        Vec2::new(if v.x >= 0.0 { 1.0 } else { -1.0 }, 0.0)
    } else {
        Vec2::new(0.0, if v.y >= 0.0 { 1.0 } else { -1.0 })
    }
}

/// One end of an elbow route: the point, the direction the route leaves (start) or comes back
/// out of (end) it, and the shape it is bound to, if any.
#[derive(Clone, Copy, Debug)]
pub struct ElbowEnd {
    pub point: Point,
    pub dir: Vec2,
    pub bbox: Option<Rect>,
}

/// The segment the user can drag: it runs between `lo` and `hi` on the dragged axis (x when
/// `moves_x`), and the route keeps its position as a fraction of the way from `lo` to `hi`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidSegment {
    pub moves_x: bool,
    pub lo: f64,
    pub hi: f64,
    /// Indexes of the segment's two points in the route.
    pub index: usize,
}

#[derive(Clone, Debug)]
pub struct ElbowRoute {
    pub points: Vec<Point>,
    pub mid: Option<MidSegment>,
}

fn swap(p: Point) -> Point {
    Point::new(p.y, p.x)
}

fn swap_rect(r: Rect) -> Rect {
    Rect::new(r.y0, r.x0, r.y1, r.x1)
}

fn swap_end(e: ElbowEnd) -> ElbowEnd {
    ElbowEnd { point: swap(e.point), dir: Vec2::new(e.dir.y, e.dir.x), bbox: e.bbox.map(swap_rect) }
}

/// An orthogonal route from `start` to `end`. It leaves `start` along `start.dir` and arrives at
/// `end` moving against `end.dir`, runs `STUB` straight out of bound shapes first, and goes
/// around the shapes when they face away from each other. `mid` places the middle segment.
pub fn elbow(start: ElbowEnd, end: ElbowEnd, mid: Option<f64>) -> ElbowRoute {
    let sh = start.dir.x != 0.0;
    let eh = end.dir.x != 0.0;
    let route = match (sh, eh) {
        (true, true) => parallel(start, end, mid),
        (false, false) => {
            let r = parallel(swap_end(start), swap_end(end), mid);
            ElbowRoute {
                points: r.points.into_iter().map(swap).collect(),
                mid: r.mid.map(|m| MidSegment { moves_x: !m.moves_x, ..m }),
            }
        }
        (true, false) => crossed(start, end),
        (false, true) => {
            let r = crossed(swap_end(start), swap_end(end));
            ElbowRoute { points: r.points.into_iter().map(swap).collect(), mid: None }
        }
    };
    simplify(route)
}

fn stubs(start: ElbowEnd, end: ElbowEnd) -> (Point, Point) {
    let s = if start.bbox.is_some() { STUB } else { 0.0 };
    let e = if end.bbox.is_some() { STUB } else { 0.0 };
    (start.point + start.dir * s, end.point + end.dir * e)
}

/// Both ends horizontal.
fn parallel(start: ElbowEnd, end: ElbowEnd, mid: Option<f64>) -> ElbowRoute {
    let (s, e) = (start.point, end.point);
    let (p1, p2) = stubs(start, end);
    let (ds, de) = (start.dir.x, end.dir.x);
    let arrive = -de; // direction of travel into the end
    let ahead = p2.x - p1.x;
    if ds == arrive && ds * ahead >= 0.0 {
        // Facing each other: a Z with a draggable middle segment.
        let f = mid.unwrap_or(0.5);
        let mx = p1.x + (p2.x - p1.x) * f;
        return ElbowRoute {
            points: vec![s, p1, Point::new(mx, p1.y), Point::new(mx, p2.y), p2, e],
            mid: Some(MidSegment { moves_x: true, lo: p1.x, hi: p2.x, index: 2 }),
        };
    }
    if ds == de {
        // Both leave the same way: a U past the farther stub.
        let mx = if ds > 0.0 { p1.x.max(p2.x) } else { p1.x.min(p2.x) };
        return ElbowRoute { points: vec![s, p1, Point::new(mx, p1.y), Point::new(mx, p2.y), p2, e], mid: None };
    }
    // Facing away: go over or under both shapes.
    let mut top = p1.y.min(p2.y);
    let mut bottom = p1.y.max(p2.y);
    for b in [start.bbox, end.bbox].into_iter().flatten() {
        top = top.min(b.y0);
        bottom = bottom.max(b.y1);
    }
    let avg = (p1.y + p2.y) / 2.0;
    let my = if avg - (top - STUB) <= (bottom + STUB) - avg { top - STUB } else { bottom + STUB };
    ElbowRoute { points: vec![s, p1, Point::new(p1.x, my), Point::new(p2.x, my), p2, e], mid: None }
}

/// Start horizontal, end vertical.
fn crossed(start: ElbowEnd, end: ElbowEnd) -> ElbowRoute {
    let (s, e) = (start.point, end.point);
    let (p1, p2) = stubs(start, end);
    let corner = Point::new(p2.x, p1.y);
    let arrive = -end.dir.y;
    if start.dir.x * (corner.x - p1.x) >= 0.0 && arrive * (p2.y - corner.y) >= 0.0 {
        return ElbowRoute { points: vec![s, p1, corner, p2, e], mid: None };
    }
    // The single corner would turn back on itself: one more bend.
    ElbowRoute { points: vec![s, p1, Point::new(p1.x, p2.y), p2, e], mid: None }
}

/// Drops repeated points and points in the middle of a straight run.
fn simplify(route: ElbowRoute) -> ElbowRoute {
    let src = route.points;
    let mut keep: Vec<usize> = Vec::new();
    for i in 0..src.len() {
        if let Some(&last) = keep.last() {
            if src[last].distance(src[i]) < 1e-6 {
                continue;
            }
        }
        keep.push(i);
        while keep.len() >= 3 {
            let (a, b, c) = (src[keep[keep.len() - 3]], src[keep[keep.len() - 2]], src[keep[keep.len() - 1]]);
            if (b - a).cross(c - b).abs() < 1e-6 && (b - a).dot(c - b) >= 0.0 {
                keep.remove(keep.len() - 2);
            } else {
                break;
            }
        }
    }
    // The middle segment keeps its index in the simplified route (or loses its handle).
    let mid = route.mid.and_then(|m| {
        let a = keep.iter().position(|&i| i == m.index)?;
        let b = keep.iter().position(|&i| i == m.index + 1)?;
        (b == a + 1).then_some(MidSegment { index: a, ..m })
    });
    ElbowRoute { points: keep.into_iter().map(|i| src[i]).collect(), mid }
}

// MARK: Routing around shapes

/// Room an elbow route keeps from shapes it goes around.
pub const CLEARANCE: f64 = 16.0;
/// Extra cost of a bend, in canvas units: fewer bends beat a slightly shorter route.
const BEND_COST: f64 = 60.0;
/// The most shapes one route considers (the nearest ones).
pub const MAX_OBSTACLES: usize = 64;

/// Does the segment `a`–`b` (horizontal or vertical) pass through the inside of `r`?
fn segment_hits_rect(a: Point, b: Point, r: Rect) -> bool {
    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
    let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
    x1 > r.x0 + 1e-6 && x0 < r.x1 - 1e-6 && y1 > r.y0 + 1e-6 && y0 < r.y1 - 1e-6
}

/// Does the route pass through any of these rectangles?
pub fn route_hits(points: &[Point], obstacles: &[Rect]) -> bool {
    points.windows(2).any(|w| obstacles.iter().any(|&r| segment_hits_rect(w[0], w[1], r)))
}

/// As `elbow`, but going around `obstacles` (shapes other than the two ends, in world bounds):
/// the plain route when it is clear of them, else the shortest orthogonal route with the fewest
/// bends that keeps `CLEARANCE` from them, found on a sparse grid made of their edges. Falls back
/// to the plain route when there is none.
pub fn elbow_around(start: ElbowEnd, end: ElbowEnd, mid: Option<f64>, obstacles: &[Rect]) -> ElbowRoute {
    let plain = elbow(start, end, mid);
    let (p1, p2) = stubs(start, end);
    // Each shape padded by the clearance, less where an end or its stub sits close to it.
    let keys = [start.point, end.point, p1, p2];
    let padded: Vec<Rect> = obstacles
        .iter()
        .filter_map(|r| {
            let mut pad = CLEARANCE - 1.0;
            loop {
                let b = r.inflate(pad, pad);
                if !keys.iter().any(|&k| b.contains(k)) {
                    return Some(b);
                }
                if pad < 1.0 {
                    return None;
                }
                pad /= 2.0;
            }
        })
        .collect();
    // The plain route may also cut back through its own shapes (when they overlap side on).
    let own: Vec<Rect> = [start.bbox, end.bbox].into_iter().flatten().map(|b| b.inflate(-1.0, -1.0)).collect();
    if !route_hits(&plain.points, &padded) && !route_hits(&plain.points, &own) {
        return plain;
    }
    // The ends' own shapes are obstacles too (the route mustn't cut back through them).
    let mut blocks = padded.clone();
    for b in [start.bbox, end.bbox].into_iter().flatten() {
        blocks.push(b.inflate(STUB - 2.0, STUB - 2.0).intersect(b.inflate(CLEARANCE - 1.0, CLEARANCE - 1.0)));
    }
    if blocks.iter().any(|r| r.contains(p1) || r.contains(p2)) {
        return plain;
    }
    match grid_route(p1, start.dir, p2, -end.dir, &blocks) {
        Some(path) => {
            let mut pts = vec![start.point];
            pts.extend(path);
            pts.push(end.point);
            simplify(ElbowRoute { points: pts, mid: None })
        }
        None => plain,
    }
}

/// A* over the grid of lines through `from`, `to` and the edges of `blocks` (and the middles
/// between neighbouring lines). Leaves `from` along `out` and reaches `to` moving along `arrive`.
fn grid_route(from: Point, out: Vec2, to: Point, arrive: Vec2, blocks: &[Rect]) -> Option<Vec<Point>> {
    use std::cmp::Ordering;
    use std::collections::BinaryHeap;

    fn lines(mut v: Vec<f64>) -> Vec<f64> {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let mids: Vec<f64> = v.windows(2).map(|w| (w[0] + w[1]) / 2.0).collect();
        v.extend(mids);
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        v
    }
    let mut xs = vec![from.x, to.x];
    let mut ys = vec![from.y, to.y];
    for r in blocks {
        xs.extend([r.x0, r.x1]);
        ys.extend([r.y0, r.y1]);
    }
    // A margin around everything, so a route can always go round the outside.
    let all = blocks.iter().fold(Rect::from_points(from, to), |a, r| a.union(*r));
    xs.extend([all.x0 - CLEARANCE, all.x1 + CLEARANCE]);
    ys.extend([all.y0 - CLEARANCE, all.y1 + CLEARANCE]);
    let (xs, ys) = (lines(xs), lines(ys));
    let (nx, ny) = (xs.len(), ys.len());
    let index = |v: &[f64], t: f64| v.iter().position(|&x| (x - t).abs() < 0.5);
    let (si, sj) = (index(&xs, from.x)?, index(&ys, from.y)?);
    let (ti, tj) = (index(&xs, to.x)?, index(&ys, to.y)?);
    let inside = |p: Point| blocks.iter().any(|r| p.x > r.x0 + 1e-6 && p.x < r.x1 - 1e-6 && p.y > r.y0 + 1e-6 && p.y < r.y1 - 1e-6);
    let pt = |i: usize, j: usize| Point::new(xs[i], ys[j]);
    // Directions: 0 right, 1 left, 2 down, 3 up.
    const STEP: [(isize, isize); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let dir_of = |v: Vec2| if v.x > 0.5 { 0 } else if v.x < -0.5 { 1 } else if v.y > 0.5 { 2 } else { 3 };
    let (d_out, d_in) = (dir_of(out), dir_of(arrive));
    let state = |i: usize, j: usize, d: usize| (j * nx + i) * 4 + d;
    let mut best = vec![f64::INFINITY; nx * ny * 4];
    let mut prev = vec![usize::MAX; nx * ny * 4];

    #[derive(PartialEq)]
    struct Item(f64, usize);
    impl Eq for Item {}
    impl PartialOrd for Item {
        fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for Item {
        fn cmp(&self, o: &Self) -> Ordering {
            o.0.total_cmp(&self.0)
        }
    }
    let h = |i: usize, j: usize| (xs[i] - to.x).abs() + (ys[j] - to.y).abs();
    let s0 = state(si, sj, d_out);
    best[s0] = 0.0;
    let mut heap = BinaryHeap::new();
    heap.push(Item(h(si, sj), s0));
    let mut goal = None;
    let mut pops = 0usize;
    while let Some(Item(_, s)) = heap.pop() {
        pops += 1;
        if pops > 200_000 {
            return None;
        }
        let (d, cell) = (s % 4, s / 4);
        let (i, j) = (cell % nx, cell / nx);
        if (i, j) == (ti, tj) && d == d_in {
            goal = Some(s);
            break;
        }
        let g = best[s];
        for (nd, &(di, dj)) in STEP.iter().enumerate() {
            // No turning back on the spot.
            if (nd ^ 1) == d && nd / 2 == d / 2 {
                continue;
            }
            let (ni, nj) = (i as isize + di, j as isize + dj);
            if ni < 0 || nj < 0 || ni as usize >= nx || nj as usize >= ny {
                continue;
            }
            let (ni, nj) = (ni as usize, nj as usize);
            let (a, b) = (pt(i, j), pt(ni, nj));
            if inside(b) && (ni, nj) != (ti, tj) || blocks.iter().any(|&r| segment_hits_rect(a, b, r)) {
                continue;
            }
            let cost = g + a.distance(b) + if nd != d { BEND_COST } else { 0.0 };
            let ns = state(ni, nj, nd);
            if cost + 1e-9 < best[ns] {
                best[ns] = cost;
                prev[ns] = s;
                heap.push(Item(cost + h(ni, nj), ns));
            }
        }
    }
    let mut s = goal?;
    let mut path = vec![pt(ti, tj)];
    while prev[s] != usize::MAX {
        s = prev[s];
        let cell = s / 4;
        path.push(pt(cell % nx, cell / nx));
    }
    path.reverse();
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::Style;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Element {
        Element::new(Kind::Rectangle, Rect::new(x, y, x + w, y + h), Style::default(), "a0".into())
    }

    fn orthogonal(pts: &[Point]) -> bool {
        pts.windows(2).all(|w| (w[0].x - w[1].x).abs() < 1e-6 || (w[0].y - w[1].y).abs() < 1e-6)
    }

    fn crosses(pts: &[Point], b: Rect) -> bool {
        // Any segment passing through the inside of `b` (shrunk a little).
        let b = b.inset(-1.0);
        pts.windows(2).any(|w| {
            (0..=20).any(|i| b.contains(w[0].lerp(w[1], i as f64 / 20.0)))
        })
    }

    #[test]
    fn straight_end_sits_on_the_outline_with_the_gap() {
        let r = rect(100.0, 0.0, 100.0, 100.0);
        let p = edge_point(&r, Point::new(0.0, 50.0), Point::new(150.0, 50.0), GAP);
        assert!((p.x - (100.0 - GAP)).abs() < 1e-6 && (p.y - 50.0).abs() < 1e-6, "{p:?}");
        // From inside the shape the end goes to the focus.
        assert_eq!(edge_point(&r, Point::new(120.0, 50.0), Point::new(150.0, 50.0), GAP), Point::new(150.0, 50.0));
        // Ellipses: the end lands on the curve, not the box.
        let mut e = rect(100.0, 0.0, 100.0, 100.0);
        e.kind = Kind::Ellipse;
        let p = edge_point(&e, Point::new(0.0, 0.0), Point::new(150.0, 50.0), 0.0);
        assert!((p.distance(Point::new(150.0, 50.0)) - 50.0).abs() < 0.5, "{p:?}");
    }

    #[test]
    fn focus_follows_moves_and_resizes() {
        let mut r = rect(0.0, 0.0, 100.0, 50.0);
        let f = focus_of(&r, Point::new(75.0, 25.0));
        assert_eq!(f, [0.75, 0.5]);
        r.x = 200.0;
        r.width = 200.0;
        assert_eq!(focus_point(&r, f), Point::new(350.0, 25.0));
    }

    #[test]
    fn binds_inside_and_near_the_outline_but_not_far() {
        let mut scene = Scene::default();
        let r = rect(0.0, 0.0, 100.0, 100.0);
        let id = r.id.clone();
        scene.put(r);
        assert_eq!(bind_target(&scene, Point::new(50.0, 50.0), 8.0, "x").map(|e| e.id.clone()), Some(id.clone()));
        assert!(bind_target(&scene, Point::new(106.0, 50.0), 8.0, "x").is_some());
        assert!(bind_target(&scene, Point::new(120.0, 50.0), 8.0, "x").is_none());
        assert!(bind_target(&scene, Point::new(50.0, 50.0), 8.0, &id).is_none(), "never to itself");
    }

    #[test]
    fn elbow_between_facing_shapes_is_a_z_with_a_draggable_middle() {
        let a = Rect::new(0.0, 0.0, 100.0, 60.0);
        let b = Rect::new(300.0, 200.0, 400.0, 260.0);
        let s = ElbowEnd { point: side_point(a, Side::Right, a.center(), GAP), dir: Side::Right.dir(), bbox: Some(a) };
        let e = ElbowEnd { point: side_point(b, Side::Left, b.center(), GAP), dir: Side::Left.dir(), bbox: Some(b) };
        let r = elbow(s, e, None);
        assert!(orthogonal(&r.points), "{:?}", r.points);
        assert_eq!(r.points.first(), Some(&s.point));
        assert_eq!(r.points.last(), Some(&e.point));
        assert_eq!(r.points.len(), 4, "{:?}", r.points);
        let m = r.mid.expect("middle segment");
        assert!(m.moves_x);
        assert!((r.points[m.index].x - (m.lo + m.hi) / 2.0).abs() < 1e-6);
        // A dragged middle keeps its fraction.
        let r2 = elbow(s, e, Some(0.25));
        assert!((r2.points[1].x - (m.lo + (m.hi - m.lo) * 0.25)).abs() < 1e-6);
        assert!(!crosses(&r.points, a) && !crosses(&r.points, b));
    }

    #[test]
    fn elbow_goes_around_shapes_that_face_away() {
        let a = Rect::new(0.0, 0.0, 100.0, 60.0);
        let b = Rect::new(200.0, 20.0, 300.0, 80.0);
        // Start leaves a's left side, end is entered through b's right side.
        let s = ElbowEnd { point: side_point(a, Side::Left, a.center(), GAP), dir: Side::Left.dir(), bbox: Some(a) };
        let e = ElbowEnd { point: side_point(b, Side::Right, b.center(), GAP), dir: Side::Right.dir(), bbox: Some(b) };
        let r = elbow(s, e, None);
        assert!(orthogonal(&r.points), "{:?}", r.points);
        assert!(!crosses(&r.points, a) && !crosses(&r.points, b), "{:?}", r.points);
    }

    #[test]
    fn elbow_with_one_bend_between_a_side_and_a_top() {
        let a = Rect::new(0.0, 0.0, 100.0, 60.0);
        let b = Rect::new(300.0, 200.0, 400.0, 260.0);
        let s = ElbowEnd { point: side_point(a, Side::Right, a.center(), GAP), dir: Side::Right.dir(), bbox: Some(a) };
        let e = ElbowEnd { point: side_point(b, Side::Top, b.center(), GAP), dir: Side::Top.dir(), bbox: Some(b) };
        let r = elbow(s, e, None);
        assert!(orthogonal(&r.points));
        assert_eq!(r.points.len(), 3, "one corner: {:?}", r.points);
        assert!(!crosses(&r.points, a) && !crosses(&r.points, b));
    }

    #[test]
    fn an_end_bound_on_an_edge_leaves_through_that_edge() {
        let r = rect(0.0, 0.0, 200.0, 100.0);
        let bbox = r.transform().transform_rect_bbox(r.local_rect());
        let right_of_it = Point::new(600.0, 50.0);
        // Bottom edge (Excalidraw's fixedPoint can sit a little outside, y > 1).
        assert_eq!(bound_side(&r, [0.5, 1.0], bbox, right_of_it), Side::Bottom);
        assert_eq!(bound_side(&r, [0.5, 1.0357], bbox, right_of_it), Side::Bottom);
        assert_eq!(bound_side(&r, [0.3, 0.0], bbox, right_of_it), Side::Top);
        assert_eq!(bound_side(&r, [0.0, 0.5], bbox, right_of_it), Side::Left);
        // Well inside: the side facing the other end.
        assert_eq!(bound_side(&r, [0.5, 0.5], bbox, right_of_it), Side::Right);
        assert_eq!(bound_side(&r, [0.5, 0.5], bbox, Point::new(100.0, 400.0)), Side::Bottom);
        // Out of the bottom of one box, into the top of one below and to the side: down, across, down.
        let b = Rect::new(400.0, 300.0, 600.0, 400.0);
        let s = ElbowEnd { point: side_point(bbox, Side::Bottom, Point::new(100.0, 100.0), GAP), dir: Side::Bottom.dir(), bbox: Some(bbox) };
        let e = ElbowEnd { point: side_point(b, Side::Top, Point::new(500.0, 300.0), GAP), dir: Side::Top.dir(), bbox: Some(b) };
        let route = elbow(s, e, None);
        assert!(orthogonal(&route.points));
        assert_eq!(route.points.len(), 4, "{:?}", route.points);
        assert!(route.points[1].y > route.points[0].y && (route.points[1].x - route.points[0].x).abs() < 1e-6);
    }

    #[test]
    fn free_elbow_is_orthogonal() {
        let s = ElbowEnd { point: Point::new(0.0, 0.0), dir: Vec2::new(1.0, 0.0), bbox: None };
        let e = ElbowEnd { point: Point::new(200.0, 100.0), dir: Vec2::new(-1.0, 0.0), bbox: None };
        let r = elbow(s, e, None);
        assert!(orthogonal(&r.points));
        assert_eq!(r.points, vec![Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(100.0, 100.0), Point::new(200.0, 100.0)]);
    }

    #[test]
    fn old_documents_load_without_bindings() {
        let json = r##"{"id":"a","x":0,"y":0,"width":10,"height":10,"angle":0,"z":"a0","version":1,"version_nonce":1,"updated_at":0,
            "style":{"stroke":"#000","fill":"#fff","fill_style":"none","stroke_width":2,"stroke_style":"solid","opacity":1,"look":"clean","seed":1},
            "kind":{"type":"arrow","points":[[0,0],[10,10]]}}"##;
        let e: Element = serde_json::from_str(json).unwrap();
        assert!(e.start_binding.is_none() && e.bound_elements.is_empty());
        assert_eq!(e.style.arrow_type, crate::element::ArrowType::Straight);
    }

    fn bound(b: Rect, side: Side) -> ElbowEnd {
        ElbowEnd { point: side_point(b, side, b.center(), GAP), dir: side.dir(), bbox: Some(b) }
    }

    #[test]
    fn a_clear_route_is_the_plain_one() {
        let (a, b) = (Rect::new(0.0, 0.0, 100.0, 60.0), Rect::new(300.0, 100.0, 400.0, 160.0));
        let far = [Rect::new(0.0, 400.0, 100.0, 460.0)];
        let plain = elbow(bound(a, Side::Right), bound(b, Side::Left), None);
        let around = elbow_around(bound(a, Side::Right), bound(b, Side::Left), None, &far);
        assert_eq!(plain.points, around.points);
        assert!(around.mid.is_some(), "the middle segment stays draggable");
    }

    #[test]
    fn a_route_goes_around_a_shape_in_the_way() {
        // A, then B, then C in a row: A → C must not cut through B.
        let (a, b, c) = (Rect::new(0.0, 0.0, 100.0, 60.0), Rect::new(200.0, -20.0, 300.0, 80.0), Rect::new(400.0, 0.0, 500.0, 60.0));
        let r = elbow_around(bound(a, Side::Right), bound(c, Side::Left), None, &[b]);
        assert!(orthogonal(&r.points), "{:?}", r.points);
        assert!(!crosses(&r.points, b.inflate(CLEARANCE - 2.0, CLEARANCE - 2.0)), "{:?}", r.points);
        assert!(!crosses(&r.points, a) && !crosses(&r.points, c));
        // Leaves A to the right, arrives at C from the left.
        let n = r.points.len();
        assert!(r.points[1].x > r.points[0].x && r.points[n - 1].x > r.points[n - 2].x, "{:?}", r.points);
        // Over or under B: four bends, no more.
        assert!(n <= 8, "{:?}", r.points);
    }

    #[test]
    fn no_way_round_keeps_the_plain_route() {
        let (a, c) = (Rect::new(0.0, 0.0, 100.0, 60.0), Rect::new(400.0, 0.0, 500.0, 60.0));
        // C's arrival point is inside an obstacle: nothing to find.
        let wall = Rect::new(350.0, -100.0, 390.0, 200.0);
        let plain = elbow(bound(a, Side::Right), bound(c, Side::Left), None);
        let r = elbow_around(bound(a, Side::Right), bound(c, Side::Left), None, &[wall]);
        assert_eq!(r.points, plain.points);
    }

    /// An end that leaves a box's bottom toward a box up and to the side: the plain route went
    /// back through its own box; now it goes round.
    #[test]
    fn a_route_never_cuts_back_through_its_own_shapes() {
        let core = Rect::new(0.0, 660.0, 260.0, 730.0);
        let cpu = Rect::new(420.0, 720.0, 680.0, 780.0);
        let a = ElbowEnd { point: Point::new(183.94, 734.0), dir: Side::Bottom.dir(), bbox: Some(core) };
        let b = ElbowEnd { point: Point::new(483.4, 716.0), dir: Side::Top.dir(), bbox: Some(cpu) };
        let obs = [Rect::new(420.0, 620.0, 680.0, 680.0), Rect::new(420.0, 520.0, 680.0, 580.0), Rect::new(420.0, 860.0, 680.0, 930.0), Rect::new(-30.0, 940.0, 230.0, 1010.0)];
        let r = elbow_around(a, b, None, &obs);
        assert!(orthogonal(&r.points));
        for o in obs.iter().chain([&core, &cpu]) {
            assert!(!crosses(&r.points, *o), "{o:?}: {:?}", r.points);
        }
    }
}
