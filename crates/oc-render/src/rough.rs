//! Sketchy (hand-drawn) geometry via the `roughr` crate, converted to kurbo paths.

use oc_model::FillStyle;
use roughr::core::{Drawable, OpSet, OpSetType, OpType, Options, OptionsBuilder};
use roughr::generator::Generator;
use roughr::{Point2D, Srgba};
use vello::kurbo::{BezPath, Point};

/// One piece of a rough drawing.
pub enum Piece {
    /// The shape's outline.
    Outline(BezPath),
    /// Hachure / cross-hatch lines, stroked at half the stroke width.
    Sketch(BezPath),
    /// A solid fill area.
    Area(BezPath),
}

/// Options for one shape. Hachure lines lean at -41° like Excalidraw's.
pub fn options(seed: u64, stroke_width: f64, fill: FillStyle) -> Options {
    let mut b = OptionsBuilder::default();
    b.seed(seed).stroke_width(stroke_width as f32).roughness(1.0).bowing(1.0);
    let style = match fill {
        FillStyle::None => None,
        FillStyle::Hachure => Some(roughr::core::FillStyle::Hachure),
        FillStyle::CrossHatch => Some(roughr::core::FillStyle::CrossHatch),
        FillStyle::Solid => Some(roughr::core::FillStyle::Solid),
    };
    if let Some(style) = style {
        // roughr only checks that a fill colour is set; the real colour is applied when drawing.
        b.fill(Srgba::new(0.0, 0.0, 0.0, 1.0))
            .fill_style(style)
            .fill_weight((stroke_width / 2.0) as f32)
            .hachure_gap((stroke_width * 4.0).max(6.0) as f32)
            .hachure_angle(-41.0);
    }
    b.build().expect("rough options")
}

fn pts(points: &[Point]) -> Vec<Point2D<f64>> {
    points.iter().map(|p| Point2D::new(p.x, p.y)).collect()
}

pub fn rectangle(w: f64, h: f64, o: Options) -> Vec<Piece> {
    pieces(Generator::default().rectangle::<f64>(0.0, 0.0, w, h, &Some(o)))
}

pub fn ellipse(w: f64, h: f64, o: Options) -> Vec<Piece> {
    pieces(Generator::default().ellipse::<f64>(w / 2.0, h / 2.0, w, h, &Some(o)))
}

pub fn polygon(points: &[Point], o: Options) -> Vec<Piece> {
    pieces(Generator::default().polygon::<f64>(&pts(points), &Some(o)))
}

pub fn polyline(points: &[Point], o: Options) -> Vec<Piece> {
    pieces(Generator::default().linear_path::<f64>(&pts(points), false, &Some(o)))
}

/// Any closed outline (round rectangles and diamonds), through roughr's SVG path support.
pub fn path(outline: &BezPath, o: Options) -> Vec<Piece> {
    pieces(Generator::default().path::<f64>(outline.to_svg(), &Some(o)))
}

fn pieces(d: Drawable<f64>) -> Vec<Piece> {
    d.sets
        .iter()
        .map(|set| {
            let path = to_bez(set);
            match set.op_set_type {
                OpSetType::Path => Piece::Outline(path),
                OpSetType::FillSketch => Piece::Sketch(path),
                OpSetType::FillPath => Piece::Area(path),
            }
        })
        .collect()
}

fn to_bez(set: &OpSet<f64>) -> BezPath {
    let mut path = BezPath::new();
    for op in &set.ops {
        let d = &op.data;
        match op.op {
            OpType::Move => path.move_to((d[0], d[1])),
            OpType::LineTo => path.line_to((d[0], d[1])),
            OpType::BCurveTo => path.curve_to((d[0], d[1]), (d[2], d[3]), (d[4], d[5])),
        }
    }
    path
}
