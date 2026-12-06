//! Hand-drawn ("rough") shapes via the `roughr` crate, converted to kurbo paths.

use roughr::core::{FillStyle, OpSet, OpSetType, OpType, OptionsBuilder};
use roughr::generator::Generator;
use roughr::Srgba;
use vello::kurbo::{BezPath, Rect};
use vello::peniko::Color;

use crate::doc::{Paint, Prim};

pub fn rough_rect(
    rect: Rect,
    seed: u64,
    stroke_width: f64,
    stroke: Color,
    fill: Option<Color>,
) -> Vec<Prim> {
    let r = rect.abs();
    let mut builder = OptionsBuilder::default();
    builder
        .seed(seed)
        .stroke_width(stroke_width as f32)
        .roughness(1.0)
        .bowing(1.0);
    if fill.is_some() {
        // roughr only uses the fill colour to decide whether to fill; we paint with our own.
        builder
            .fill(Srgba::new(0.0, 0.0, 0.0, 1.0))
            .fill_style(FillStyle::Hachure)
            .fill_weight((stroke_width / 2.0) as f32)
            .hachure_gap((stroke_width * 4.0) as f32);
    }
    let options = builder.build().expect("rough options");
    let drawable =
        Generator::default().rectangle::<f64>(r.x0, r.y0, r.width(), r.height(), &Some(options));

    let mut prims = Vec::with_capacity(drawable.sets.len());
    for set in &drawable.sets {
        let path = to_bez(set);
        let (paint, color) = match set.op_set_type {
            OpSetType::Path => (Paint::Stroke(stroke_width), stroke),
            OpSetType::FillSketch => (Paint::Stroke(stroke_width / 2.0), fill.unwrap_or(stroke)),
            OpSetType::FillPath => (Paint::Fill, fill.unwrap_or(stroke)),
        };
        prims.push(Prim { path, paint, color });
    }
    // Fill first, outline on top.
    prims.sort_by_key(|p| matches!(p.paint, Paint::Stroke(w) if w >= stroke_width));
    prims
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
