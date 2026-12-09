//! roughr against Rough.js 4.6.4. The fixture holds op lists dumped from `@excalidraw/sloppy`
//! (Rough.js 4.6.4) in a browser, rounded to 5 decimals.
use roughr::core::{FillStyle, OpSetType, OpType, Options, OptionsBuilder};
use roughr::generator::Generator;
use roughr::{Point2D, Srgba};
use serde_json::Value;

fn opts(o: &Value) -> Options {
    let f = |k: &str| o.get(k).and_then(Value::as_f64);
    let mut b = OptionsBuilder::default();
    b.seed(f("seed").unwrap() as u64)
        .roughness(f("roughness").unwrap() as f32)
        .bowing(1.0)
        .stroke_width(f("strokeWidth").unwrap() as f32)
        .fill_weight(f("fillWeight").unwrap() as f32)
        .hachure_gap(f("hachureGap").unwrap() as f32)
        .disable_multi_stroke(o["disableMultiStroke"].as_bool().unwrap())
        .preserve_vertices(o["preserveVertices"].as_bool().unwrap());
    if let Some(c) = f("curveFitting") {
        b.curve_fitting(c as f32);
    }
    if let Some(s) = o.get("fillStyle").and_then(Value::as_str) {
        b.fill(Srgba::new(0.0, 0.0, 0.0, 1.0)).fill_style(match s {
            "hachure" => FillStyle::Hachure,
            "cross-hatch" => FillStyle::CrossHatch,
            "zigzag" => FillStyle::ZigZag,
            _ => FillStyle::Solid,
        });
    }
    b.build().unwrap()
}

fn pts(v: &Value) -> Vec<Point2D<f64>> {
    v.as_array().unwrap().iter().map(|p| Point2D::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect()
}

/// Every shape and fill Excalidraw draws, at roughness 1 and 2, for four seeds: the same ops as
/// Rough.js 4.6.4 (`@excalidraw/sloppy`), to float precision.
#[test]
fn draws_what_roughjs_draws() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/rough-ops.json")).unwrap();
    let g = Generator::default();
    let (mut ok, mut bad) = (0, 0);
    for c in &cases {
        let o = Some(opts(&c["options"]));
        let a = &c["args"];
        let n = |i: usize| a[i].as_f64().unwrap();
        let d = match c["shape"].as_str().unwrap() {
            "rectangle" => g.rectangle(n(0), n(1), n(2), n(3), &o),
            "ellipse" => g.ellipse(n(0), n(1), n(2), n(3), &o),
            "polygon" => g.polygon(&pts(&a[0]), &o),
            "linearPath" => g.linear_path(&pts(&a[0]), false, &o),
            "curve" => g.curve(&pts(&a[0]), &o),
            "path" => g.path::<f64>(a[0].as_str().unwrap().to_string(), &o),
            s => panic!("{s}"),
        };
        let theirs = c["sets"].as_array().unwrap();
        let mut worst = 0.0f64;
        let mut why = String::new();
        if theirs.len() != d.sets.len() {
            why = format!("{} sets vs {}", d.sets.len(), theirs.len());
        }
        for (mine, t) in d.sets.iter().zip(theirs) {
            let tops = t["ops"].as_array().unwrap();
            let ty = match mine.op_set_type { OpSetType::Path => "path", OpSetType::FillPath => "fillPath", OpSetType::FillSketch => "fillSketch" };
            if ty != t["type"].as_str().unwrap() { why = format!("set type {ty} vs {}", t["type"]); }
            if tops.len() != mine.ops.len() { why = format!("{ty}: {} ops vs {}", mine.ops.len(), tops.len()); break; }
            for (m, t) in mine.ops.iter().zip(tops) {
                let tn = match m.op { OpType::Move => "move", OpType::BCurveTo => "bcurveTo", OpType::LineTo => "lineTo" };
                if tn != t["op"].as_str().unwrap() { why = format!("op {tn} vs {}", t["op"]); }
                for (x, y) in m.data.iter().zip(t["data"].as_array().unwrap()) {
                    worst = worst.max((x - y.as_f64().unwrap()).abs());
                }
            }
        }
        if why.is_empty() && worst < 1e-3 { ok += 1 } else { bad += 1; println!("{}: {} worst {:.6}", c["name"], why, worst) }
    }
    assert_eq!(bad, 0, "{ok} identical, {bad} differ");
}
