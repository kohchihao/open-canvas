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

impl Painter for vello::Scene {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color) {
        vello::Scene::fill(self, Fill::NonZero, transform, color, None, path);
    }

    fn stroke(&mut self, transform: Affine, path: &BezPath, stroke: &Stroke, color: Color) {
        vello::Scene::stroke(self, stroke, transform, color, None, path);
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
