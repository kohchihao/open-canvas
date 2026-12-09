//! One drawing interface over both renderers, so shapes are drawn by the same code in the live
//! GPU view (`vello::Scene`) and in headless export (`vello_cpu::RenderContext`).

use vello::kurbo::{Affine, BezPath, Cap, Join, Rect, Stroke};
use vello::peniko::{Color, Fill, ImageBrush, ImageQuality, ImageSampler};

use crate::image::Bitmap;

pub trait Painter {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color);
    fn stroke(&mut self, transform: Affine, path: &BezPath, stroke: &Stroke, color: Color);
    /// Draws `image` with its pixel (0, 0)–(width, height) mapped through `transform`.
    fn image(&mut self, transform: Affine, image: &Bitmap, alpha: f32);
    /// Clips what follows to `path` until `pop_clip`.
    fn push_clip(&mut self, transform: Affine, path: &BezPath);
    fn pop_clip(&mut self);
}

fn sampler(alpha: f32) -> ImageSampler {
    ImageSampler { quality: ImageQuality::High, alpha, ..ImageSampler::default() }
}

/// A round-capped, round-joined pen of `width`.
pub fn pen(width: f64) -> Stroke {
    Stroke::new(width).with_caps(Cap::Round).with_join(Join::Round)
}

/// Curves longer than this (canvas units) are drawn in pieces on the GPU.
const LONG_CURVE: f64 = 64.0;

/// vello's GPU stroker can draw a long, nearly straight cubic as a sweep far past its ends (seen
/// on the 1370-wide bottom edge of a sketchy rectangle). Drawing such curves in shorter pieces
/// keeps it exact; the CPU renderer doesn't need this.
fn split_long_curves(path: &BezPath) -> std::borrow::Cow<'_, BezPath> {
    use vello::kurbo::{CubicBez, ParamCurve, PathEl, Point};
    let long = |a: Point, b: Point| a.distance(b) > LONG_CURVE;
    let mut last = Point::ZERO;
    let mut any = false;
    for el in path.elements() {
        match *el {
            PathEl::CurveTo(_, _, p) => {
                any |= long(last, p);
                last = p;
            }
            PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::QuadTo(_, p) => last = p,
            PathEl::ClosePath => {}
        }
    }
    if !any {
        return std::borrow::Cow::Borrowed(path);
    }
    let mut out = BezPath::new();
    let mut last = Point::ZERO;
    let mut start = Point::ZERO;
    for el in path.elements() {
        match *el {
            PathEl::CurveTo(c1, c2, p) if long(last, p) => {
                let c = CubicBez::new(last, c1, c2, p);
                let polygon = last.distance(c1) + c1.distance(c2) + c2.distance(p);
                let n = (polygon / LONG_CURVE).ceil() as usize;
                for i in 0..n {
                    let s = c.subsegment((i as f64 / n as f64)..((i + 1) as f64 / n as f64));
                    out.curve_to(s.p1, s.p2, s.p3);
                }
                last = p;
            }
            other => {
                out.push(other);
                match other {
                    PathEl::MoveTo(p) => {
                        start = p;
                        last = p;
                    }
                    PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => last = p,
                    PathEl::ClosePath => last = start,
                }
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

impl Painter for vello::Scene {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color) {
        vello::Scene::fill(self, Fill::NonZero, transform, color, None, path);
    }

    fn stroke(&mut self, transform: Affine, path: &BezPath, stroke: &Stroke, color: Color) {
        vello::Scene::stroke(self, stroke, transform, color, None, &*split_long_curves(path));
    }

    fn image(&mut self, transform: Affine, image: &Bitmap, alpha: f32) {
        self.draw_image(ImageBrush { image: &image.data, sampler: sampler(alpha) }, transform);
    }

    fn push_clip(&mut self, transform: Affine, path: &BezPath) {
        self.push_clip_layer(Fill::NonZero, transform, path);
    }

    fn pop_clip(&mut self) {
        self.pop_layer();
    }
}

impl Painter for vello_cpu::RenderContext {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_fill_rule(Fill::NonZero);
        self.fill_path(path);
    }

    fn stroke(&mut self, transform: Affine, path: &BezPath, stroke: &Stroke, color: Color) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(stroke.clone());
        self.stroke_path(path);
    }

    fn image(&mut self, transform: Affine, image: &Bitmap, alpha: f32) {
        self.set_transform(transform);
        self.set_paint_transform(Affine::IDENTITY);
        self.set_paint(vello_cpu::Image { image: image.cpu.image.clone(), sampler: sampler(alpha) });
        self.fill_rect(&Rect::new(0.0, 0.0, image.width as f64, image.height as f64));
    }

    fn push_clip(&mut self, transform: Affine, path: &BezPath) {
        self.set_transform(transform);
        self.push_clip_layer(path);
    }

    fn pop_clip(&mut self) {
        self.pop_layer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vello::kurbo::{PathEl, Point, Shape};

    #[test]
    fn long_curves_are_split_into_the_same_shape() {
        // The bottom edge that drew a sweep on the GPU (a 1370-wide sketchy rectangle).
        let mut p = BezPath::new();
        p.move_to((1358.86, 386.86));
        p.curve_to((1022.05, 383.49), (685.12, 382.06), (12.58, 387.09));
        p.move_to((0.0, 12.0));
        p.curve_to((1.73, 3.45), (4.94, -1.08), (13.22, -0.63));
        let out = split_long_curves(&p);
        let mut last = Point::ZERO;
        for el in out.elements() {
            if let PathEl::CurveTo(_, _, q) = el {
                assert!(last.distance(*q) <= 2.0 * LONG_CURVE, "{} long", last.distance(*q));
            }
            if let PathEl::MoveTo(q) | PathEl::CurveTo(_, _, q) = el {
                last = *q;
            }
        }
        let (a, b) = (out.bounding_box(), p.bounding_box());
        assert!((a.x0 - b.x0).abs() < 1e-6 && (a.x1 - b.x1).abs() < 1e-6 && (a.y0 - b.y0).abs() < 1e-6 && (a.y1 - b.y1).abs() < 1e-6, "{a:?} vs {b:?}");
        assert!(matches!(split_long_curves(&BezPath::from_vec(p.elements()[2..].to_vec())), std::borrow::Cow::Borrowed(_)));
    }
}

