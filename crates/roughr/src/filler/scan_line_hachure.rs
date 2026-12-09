use std::borrow::BorrowMut;
use std::cmp::Ordering;
use std::marker::PhantomData;

use euclid::default::Point2D;
use euclid::Trig;
use num_traits::{Float, FromPrimitive};

use super::traits::PatternFiller;
use crate::core::{OpSet, Options};
use crate::geometry::Line;

/// Rough.js 4.6.4's `polygonHachureLines` over hachure-fill 0.5.2's scan: one random draw picks
/// whether the lines start on a gap offset, exactly as Rough.js (and Excalidraw) do.
pub fn polygon_hachure_lines<F: Float + FromPrimitive + Trig>(
    polygon_list: &mut Vec<Vec<Point2D<F>>>,
    options: &mut Options,
) -> Vec<Line<F>> {
    let angle = options.hachure_angle.unwrap_or(0.0) as f64 + 90.0;
    let mut gap = options.hachure_gap.unwrap_or(-1.0) as f64;
    if gap < 0.0 {
        gap = options.stroke_width.unwrap_or(1.0) as f64 * 4.0;
    }
    gap = gap.max(0.1);
    let mut skip_offset = 1.0;
    if options.roughness.unwrap_or(1.0) >= 1.0 {
        let r = options.random();
        if r > 0.7 {
            skip_offset = gap;
        }
    }
    hachure_lines(polygon_list, gap, angle, skip_offset)
}

fn rotate_xy(points: &mut [[f64; 2]], degrees: f64) {
    let a = std::f64::consts::PI / 180.0 * degrees;
    let (cos, sin) = (a.cos(), a.sin());
    for p in points {
        let [x, y] = *p;
        *p = [x * cos - y * sin, x * sin + y * cos];
    }
}

fn hachure_lines<F: Float + FromPrimitive + Trig>(
    polygon_list: &[Vec<Point2D<F>>],
    gap: f64,
    angle: f64,
    step: f64,
) -> Vec<Line<F>> {
    let mut polys: Vec<Vec<[f64; 2]>> = polygon_list
        .iter()
        .map(|p| p.iter().map(|q| [q.x.to_f64().unwrap(), q.y.to_f64().unwrap()]).collect())
        .collect();
    if angle != 0.0 {
        for p in &mut polys {
            rotate_xy(p, angle);
        }
    }
    let mut lines = straight_hachure_lines(&polys, gap.max(0.1), step);
    if angle != 0.0 {
        for l in &mut lines {
            rotate_xy(l, -angle);
        }
    }
    lines
        .into_iter()
        .map(|[a, b]| Line::from(&[Point2D::new(F::from_f64(a[0]).unwrap(), F::from_f64(a[1]).unwrap()), Point2D::new(F::from_f64(b[0]).unwrap(), F::from_f64(b[1]).unwrap())]))
        .collect()
}

struct Edge {
    ymin: f64,
    ymax: f64,
    x: f64,
    islope: f64,
}

fn ratio_order(a: f64, b: f64) -> Ordering {
    // JS comparators return (a - b) / |a - b|: NaN (equal) counts as 0.
    if a == b {
        Ordering::Equal
    } else if a > b {
        Ordering::Greater
    } else {
        Ordering::Less
    }
}

fn straight_hachure_lines(polygons: &[Vec<[f64; 2]>], gap: f64, step: f64) -> Vec<[[f64; 2]; 2]> {
    let mut edges: Vec<Edge> = Vec::new();
    for polygon in polygons {
        let mut v = polygon.clone();
        if v.is_empty() {
            continue;
        }
        if v[0] != v[v.len() - 1] {
            v.push(v[0]);
        }
        if v.len() <= 2 {
            continue;
        }
        for w in v.windows(2) {
            let (p1, p2) = (w[0], w[1]);
            if p1[1] != p2[1] {
                let ymin = p1[1].min(p2[1]);
                edges.push(Edge {
                    ymin,
                    ymax: p1[1].max(p2[1]),
                    x: if ymin == p1[1] { p1[0] } else { p2[0] },
                    islope: (p2[0] - p1[0]) / (p2[1] - p1[1]),
                });
            }
        }
    }
    // A stable sort, as Array.prototype.sort is.
    edges.sort_by(|e1, e2| {
        ratio_order(e1.ymin, e2.ymin).then(ratio_order(e1.x, e2.x)).then(ratio_order(e1.ymax, e2.ymax))
    });
    let mut lines = Vec::new();
    if edges.is_empty() {
        return lines;
    }
    let mut edges: std::collections::VecDeque<Edge> = edges.into();
    let mut active: Vec<Edge> = Vec::new();
    let mut y = edges[0].ymin;
    let mut iteration = 0.0f64;
    while !active.is_empty() || !edges.is_empty() {
        while edges.front().is_some_and(|e| e.ymin <= y) {
            active.push(edges.pop_front().unwrap());
        }
        active.retain(|ae| ae.ymax > y);
        active.sort_by(|a, b| ratio_order(a.x, b.x));
        if (step != 1.0 || iteration % gap == 0.0) && active.len() > 1 {
            for pair in active.chunks_exact(2) {
                lines.push([[js_round(pair[0].x), y], [js_round(pair[1].x), y]]);
            }
        }
        y += step;
        for ae in &mut active {
            ae.x += step * ae.islope;
        }
        iteration += 1.0;
    }
    lines
}

/// `Math.round`: halves go up.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

pub struct ScanlineHachureFiller<F> {
    _phantom: PhantomData<F>,
}

impl<F, P> PatternFiller<F, P> for ScanlineHachureFiller<F>
where
    F: Float + Trig + FromPrimitive,
    P: BorrowMut<Vec<Vec<Point2D<F>>>>,
{
    fn fill_polygons(&self, mut polygon_list: P, o: &mut Options) -> crate::core::OpSet<F> {
        let lines = polygon_hachure_lines(polygon_list.borrow_mut(), o);
        let ops = ScanlineHachureFiller::render_lines(lines, o);
        OpSet {
            op_set_type: crate::core::OpSetType::FillSketch,
            ops: ops,
            size: None,
            path: None,
        }
    }
}

impl<F: Float + Trig + FromPrimitive> ScanlineHachureFiller<F> {
    pub fn new() -> Self {
        ScanlineHachureFiller { _phantom: PhantomData }
    }

    fn render_lines(lines: Vec<Line<F>>, o: &mut Options) -> Vec<crate::core::Op<F>> {
        let mut ops: Vec<crate::core::Op<F>> = vec![];
        lines.iter().for_each(|l| {
            ops.extend(crate::renderer::_double_line(
                l.start_point.x,
                l.start_point.y,
                l.end_point.x,
                l.end_point.y,
                o,
                true,
            ))
        });

        ops
    }
}

