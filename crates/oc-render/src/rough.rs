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

/// What Excalidraw's `generateRoughOptions` reads from an element.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub seed: u64,
    pub stroke_width: f64,
    /// The element's own roughness (1 artist, 2 cartoonist).
    pub roughness: f64,
    /// The roughness drawn with, after `adjust_roughness`.
    pub drawn_roughness: f64,
    pub solid_stroke: bool,
    pub fill: FillStyle,
}

/// Excalidraw's `adjustRoughness`: small shapes wobble less, unless both sides are fairly big,
/// a rounded box is at least 15 on its short side, or a line is at least 50 long.
pub fn adjust_roughness(roughness: f64, w: f64, h: f64, rounded_box: bool, linear: bool) -> f64 {
    let (max, min) = (w.abs().max(h.abs()), w.abs().min(h.abs()));
    if (min >= 20.0 && max >= 50.0) || (min >= 15.0 && rounded_box) || (linear && max >= 50.0) {
        return roughness;
    }
    (roughness / if max < 10.0 { 3.0 } else { 2.0 }).min(2.5)
}

/// Rough.js options as Excalidraw sets them for one shape. `continuous` paths (rounded boxes and
/// diamonds, elbow arrows) keep their vertices in place.
pub fn options(spec: &Spec, continuous: bool) -> Options {
    let sw = spec.stroke_width;
    let mut b = OptionsBuilder::default();
    b.seed(spec.seed)
        // Dashed and dotted outlines are one stroke, half a point heavier, so dashes don't double.
        .stroke_width((if spec.solid_stroke { sw } else { sw + 0.5 }) as f32)
        .disable_multi_stroke(!spec.solid_stroke)
        .fill_weight((sw / 2.0) as f32)
        .hachure_gap((sw * 4.0) as f32)
        .hachure_angle(-41.0)
        .roughness(spec.drawn_roughness as f32)
        .bowing(1.0)
        .preserve_vertices(continuous || spec.roughness < 2.0);
    let style = match spec.fill {
        FillStyle::None => None,
        FillStyle::Hachure => Some(roughr::core::FillStyle::Hachure),
        FillStyle::CrossHatch => Some(roughr::core::FillStyle::CrossHatch),
        FillStyle::Solid => Some(roughr::core::FillStyle::Solid),
    };
    if let Some(style) = style {
        // roughr only checks that a fill colour is set; the real colour is applied when drawing.
        b.fill(Srgba::new(0.0, 0.0, 0.0, 1.0)).fill_style(style);
    }
    b.build().expect("rough options")
}

/// The same options with a different roughness (arrowheads: at most 1) or curve fitting.
pub fn with_roughness(mut o: Options, roughness: f64) -> Options {
    o.roughness = Some(roughness as f32);
    o
}

fn pts(points: &[Point]) -> Vec<Point2D<f64>> {
    points.iter().map(|p| Point2D::new(p.x, p.y)).collect()
}

pub fn rectangle(w: f64, h: f64, o: Options) -> Vec<Piece> {
    pieces(Generator::default().rectangle::<f64>(0.0, 0.0, w, h, &Some(o)))
}

pub fn ellipse(w: f64, h: f64, mut o: Options) -> Vec<Piece> {
    o.curve_fitting = Some(1.0);
    pieces(Generator::default().ellipse::<f64>(w / 2.0, h / 2.0, w, h, &Some(o)))
}

/// A circle around `c` (Rough.js `circle`), for round arrowheads.
pub fn circle(c: Point, diameter: f64, o: Options) -> Vec<Piece> {
    pieces(Generator::default().ellipse::<f64>(c.x, c.y, diameter, diameter, &Some(o)))
}

pub fn line(a: Point, b: Point, o: Options) -> Vec<Piece> {
    pieces(Generator::default().line::<f64>(a.x, a.y, b.x, b.y, &Some(o)))
}

/// A smooth curve through the points (Rough.js `curve`), Excalidraw's round lines and arrows.
pub fn curve(points: &[Point], o: Options) -> Vec<Piece> {
    pieces(Generator::default().curve::<f64>(&pts(points), &Some(o)))
}

pub fn polygon(points: &[Point], o: Options) -> Vec<Piece> {
    pieces(Generator::default().polygon::<f64>(&pts(points), &Some(o)))
}

pub fn polyline(points: &[Point], o: Options) -> Vec<Piece> {
    pieces(Generator::default().linear_path::<f64>(&pts(points), false, &Some(o)))
}

/// Any outline (round rectangles and diamonds, elbow arrows), through roughr's SVG path support.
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

#[cfg(test)]
mod tests {
    use super::adjust_roughness;

    #[test]
    fn small_shapes_wobble_less() {
        assert_eq!(adjust_roughness(1.0, 100.0, 80.0, false, false), 1.0);
        assert_eq!(adjust_roughness(2.0, 40.0, 30.0, false, false), 1.0);
        assert_eq!(adjust_roughness(2.0, 8.0, 6.0, false, false), 2.0 / 3.0);
        assert_eq!(adjust_roughness(2.0, 40.0, 16.0, true, false), 2.0);
        assert_eq!(adjust_roughness(2.0, 60.0, 0.0, false, true), 2.0);
        assert_eq!(adjust_roughness(8.0, 30.0, 30.0, false, false), 2.5);
    }
}
