//! One drawing interface over both renderers, so the scene builder is shared by the live
//! GPU view (`vello::Scene`) and headless export (`vello_cpu::RenderContext`).

use vello::kurbo::{Affine, BezPath, Cap, Join, Stroke};
use vello::peniko::{Color, Fill};

pub trait Painter {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color);
    fn stroke(&mut self, transform: Affine, path: &BezPath, width: f64, color: Color);
}

fn pen(width: f64) -> Stroke {
    Stroke::new(width).with_caps(Cap::Round).with_join(Join::Round)
}

impl Painter for vello::Scene {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color) {
        vello::Scene::fill(self, Fill::NonZero, transform, color, None, path);
    }

    fn stroke(&mut self, transform: Affine, path: &BezPath, width: f64, color: Color) {
        vello::Scene::stroke(self, &pen(width), transform, color, None, path);
    }
}

impl Painter for vello_cpu::RenderContext {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_fill_rule(Fill::NonZero);
        self.fill_path(path);
    }

    fn stroke(&mut self, transform: Affine, path: &BezPath, width: f64, color: Color) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(pen(width));
        self.stroke_path(path);
    }
}
