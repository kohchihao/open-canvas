//! One drawing interface over both renderers, so shapes are drawn by the same code in the live
//! GPU view (`vello::Scene`) and in headless export (`vello_cpu::RenderContext`).

use vello::kurbo::{Affine, BezPath, Cap, Join, Stroke};
use vello::peniko::{Color, Fill};

pub trait Painter {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color);
    fn stroke(&mut self, transform: Affine, path: &BezPath, stroke: &Stroke, color: Color);
}

/// A round-capped, round-joined pen of `width`.
pub fn pen(width: f64) -> Stroke {
    Stroke::new(width).with_caps(Cap::Round).with_join(Join::Round)
}

impl Painter for vello::Scene {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color) {
        vello::Scene::fill(self, Fill::NonZero, transform, color, None, path);
    }

    fn stroke(&mut self, transform: Affine, path: &BezPath, stroke: &Stroke, color: Color) {
        vello::Scene::stroke(self, stroke, transform, color, None, path);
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
}
