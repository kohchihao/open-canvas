//! Smooth, pressure-sensitive pen outlines, in the spirit of `perfect-freehand`
//! (https://github.com/steveruizok/perfect-freehand, MIT): smooth the input, give each point a
//! radius from its pressure, walk both sides of the line, cap the ends, and join the outline
//! with quadratic curves through the midpoints.

use std::f64::consts::PI;

use vello::kurbo::{BezPath, Circle, Point, Shape, Vec2};

/// How much each new point is pulled towards the previous one (0 = raw input, 1 = frozen).
const STREAMLINE: f64 = 0.45;
/// How strongly pressure changes the width (0 = constant width).
const THINNING: f64 = 0.55;

/// `points` are (x, y, pressure 0..1); `size` is the nominal pen diameter.
pub fn outline(points: &[[f64; 3]], size: f64, simulate_pressure: bool) -> BezPath {
    let Some(first) = points.first() else {
        return BezPath::new();
    };

    // 1. Streamline and drop points too close together.
    let min_step = (size * 0.1).max(0.25);
    let mut pts: Vec<(Point, f64)> = vec![(Point::new(first[0], first[1]), first[2])];
    for p in &points[1..] {
        let raw = Point::new(p[0], p[1]);
        let (last, _) = *pts.last().unwrap();
        let smoothed = last.lerp(raw, 1.0 - STREAMLINE);
        if smoothed.distance(last) < min_step {
            continue;
        }
        pts.push((smoothed, p[2]));
    }
    if let Some(last) = points.last() {
        // Always end exactly where the pen lifted.
        let end = Point::new(last[0], last[1]);
        if pts.len() > 1 && pts.last().unwrap().0.distance(end) > 0.01 {
            pts.push((end, last[2]));
        }
    }

    // 2. Radius per point.
    let mut radii = Vec::with_capacity(pts.len());
    let mut sim = 0.5_f64;
    for i in 0..pts.len() {
        let pressure = if simulate_pressure {
            // Faster movement -> thinner line, eased so it doesn't flicker.
            let dist = if i == 0 { 0.0 } else { pts[i].0.distance(pts[i - 1].0) };
            let speed = (dist / size).min(1.0);
            sim += ((1.0 - speed) - sim) * (speed * 0.275 + 0.1);
            sim
        } else {
            pts[i].1.clamp(0.0, 1.0)
        };
        let r = size * (0.5 - THINNING * (0.5 - pressure)) / 2.0;
        radii.push(r.max(size * 0.08));
    }

    if pts.len() == 1 {
        return Circle::new(pts[0].0, radii[0]).to_path(0.1);
    }

    // 3. Offset both sides along the averaged normal.
    let n = pts.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pts[i.saturating_sub(1)].0;
        let next = pts[(i + 1).min(n - 1)].0;
        let dir = next - prev;
        let dir = if dir.hypot() < 1e-9 { Vec2::new(1.0, 0.0) } else { dir.normalize() };
        let normal = Vec2::new(-dir.y, dir.x) * radii[i];
        left.push(pts[i].0 + normal);
        right.push(pts[i].0 - normal);
    }

    // 4. Round caps: half circles around the first and last points.
    let cap = |center: Point, from: Point, steps: usize| -> Vec<Point> {
        let v = from - center;
        let r = v.hypot();
        let a0 = v.y.atan2(v.x);
        (1..steps).map(|k| center + Vec2::from_angle(a0 - PI * k as f64 / steps as f64) * r).collect()
    };
    let mut poly: Vec<Point> = Vec::with_capacity(2 * n + 16);
    poly.extend(&left);
    poly.extend(cap(pts[n - 1].0, left[n - 1], 8));
    poly.extend(right.iter().rev());
    poly.extend(cap(pts[0].0, right[0], 8));

    // 5. Smooth closed outline: quadratic curves through the midpoints.
    let mut path = BezPath::new();
    let m = poly.len();
    path.move_to(poly[0].midpoint(poly[1]));
    for i in 1..=m {
        let ctrl = poly[i % m];
        let to = ctrl.midpoint(poly[(i + 1) % m]);
        path.quad_to(ctrl, to);
    }
    path.close_path();
    path
}
