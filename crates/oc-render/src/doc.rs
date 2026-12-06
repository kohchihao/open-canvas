//! The document model: elements and the primitives they draw as.

use vello::kurbo::{Affine, BezPath, Rect, Shape as _};
use vello::peniko::Color;

use crate::painter::Painter;
use crate::{freehand, rough};

/// One sampled point of a pen stroke, in world coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokePoint {
    pub x: f64,
    pub y: f64,
    /// 0..=1. Mouse input has no pressure; then the outline simulates it from speed.
    pub pressure: f32,
}

#[derive(Clone, Debug)]
pub enum Shape {
    /// A hand-drawn rectangle. The seed fixes its wobble so it looks the same every time.
    Rect { rect: Rect, seed: u64, fill: Option<Color> },
    /// A freehand pen stroke, drawn as a filled outline of varying width.
    Freehand {
        points: Vec<StrokePoint>,
        size: f64,
        simulate_pressure: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Fill,
    Stroke(f64),
}

/// A drawable piece of an element: a world-space path and how to paint it.
#[derive(Clone, Debug)]
pub struct Prim {
    pub path: BezPath,
    pub paint: Paint,
    pub color: Color,
}

impl Prim {
    pub fn draw(&self, painter: &mut impl Painter, transform: Affine) {
        match self.paint {
            Paint::Fill => painter.fill(transform, &self.path, self.color),
            Paint::Stroke(width) => painter.stroke(transform, &self.path, width, self.color),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Element {
    pub id: u64,
    pub shape: Shape,
    pub stroke: Color,
    pub stroke_width: f64,
    prims: Vec<Prim>,
    bounds: Rect,
}

impl Element {
    pub fn new(id: u64, shape: Shape, stroke: Color, stroke_width: f64) -> Self {
        let mut element = Self {
            id,
            shape,
            stroke,
            stroke_width,
            prims: Vec::new(),
            bounds: Rect::ZERO,
        };
        element.rebuild();
        element
    }

    /// Regenerates the cached prims after the shape changed.
    pub fn rebuild(&mut self) {
        self.prims = match &self.shape {
            Shape::Rect { rect, seed, fill } => {
                rough::rough_rect(*rect, *seed, self.stroke_width, self.stroke, *fill)
            }
            Shape::Freehand {
                points,
                size,
                simulate_pressure,
            } => {
                let outline = freehand::outline(points, *size, *simulate_pressure);
                vec![Prim {
                    path: outline,
                    paint: Paint::Fill,
                    color: self.stroke,
                }]
            }
        };
        let mut bounds: Option<Rect> = None;
        for prim in &self.prims {
            let pad = match prim.paint {
                Paint::Fill => 0.0,
                Paint::Stroke(w) => w / 2.0,
            };
            let b = prim.path.bounding_box().inflate(pad, pad);
            bounds = Some(bounds.map_or(b, |a| a.union(b)));
        }
        self.bounds = bounds.unwrap_or(Rect::ZERO);
    }

    pub fn prims(&self) -> &[Prim] {
        &self.prims
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn draw(&self, painter: &mut impl Painter, transform: Affine) {
        for prim in &self.prims {
            prim.draw(painter, transform);
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct Document {
    pub elements: Vec<Element>,
}

impl Document {
    /// Draws every element whose bounds meet `visible` (world space), or all of them when `None`.
    pub fn draw(&self, painter: &mut impl Painter, transform: Affine, visible: Option<Rect>) {
        for element in &self.elements {
            if let Some(v) = visible {
                if !v.overlaps(element.bounds()) {
                    continue;
                }
            }
            element.draw(painter, transform);
        }
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.elements
            .iter()
            .map(Element::bounds)
            .reduce(|a, b| a.union(b))
    }

    pub fn prim_count(&self) -> usize {
        self.elements.iter().map(|e| e.prims().len()).sum()
    }
}
