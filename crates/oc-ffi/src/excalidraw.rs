//! Excalidraw files in and out. Import reads `.excalidraw` JSON, Excalidraw's clipboard JSON and
//! PNGs exported from Excalidraw with the scene embedded; it maps every kind OpenCanvas has and
//! counts what it could not keep. Export writes a `.excalidraw` document Excalidraw opens.

use std::collections::{BTreeMap, HashMap, HashSet};

use oc_model::connect;
use oc_model::element::{new_id, now_ms};
use oc_model::exchange::{base64_decode, base64_encode};
use oc_model::kurbo::{Point, Rect};
use oc_model::{ArrowType, Arrowhead, Binding, Corners, Element, FillStyle, Kind, Look, StrokeStyle, Style, TextAlign, VerticalAlign, geom, zindex};
use oc_render::text;
use serde_json::{Value, json};

/// Excalidraw's MIME type: the PNG text chunk keyword and the SVG payload type.
pub const PNG_KEYWORD: &str = "application/vnd.excalidraw+json";
const SVG_START: &str = "<!-- payload-start -->";
const SVG_END: &str = "<!-- payload-end -->";

/// Excalidraw's `encode`: `{"version":"1","encoding":"bstring","compressed":true,"encoded":…}`
/// with the zlib bytes of `text` as a byte string (one char per byte).
pub fn encode_payload(text: &str) -> String {
    let z = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);
    let encoded: String = z.iter().map(|&b| b as char).collect();
    json!({ "version": "1", "encoding": "bstring", "compressed": true, "encoded": encoded }).to_string()
}

/// A string whose chars are all ≤ U+00FF as bytes (Excalidraw's byte strings, PNG tEXt).
pub fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u32 as u8).collect()
}

/// What Excalidraw's SVG export puts inside `<metadata>` when "Embed scene" is on.
pub fn svg_payload(scene: &str) -> String {
    let b64 = base64_encode(&latin1(&encode_payload(scene)));
    format!("<!-- payload-type:{PNG_KEYWORD} --><!-- payload-version:2 -->{SVG_START}{b64}{SVG_END}")
}

/// The scene text inside an Excalidraw SVG.
fn svg_scene(svg: &str) -> Option<String> {
    if !svg.contains(&format!("payload-type:{PNG_KEYWORD}")) {
        return None;
    }
    let start = svg.find(SVG_START)? + SVG_START.len();
    let end = start + svg[start..].find(SVG_END)?;
    let bytes = base64_decode(svg[start..end].trim())?;
    // Version 1 wrote UTF-8, version 2 a byte string.
    let v1 = !svg.contains("<!-- payload-version:") || svg.contains("<!-- payload-version:1 -->");
    let text = if v1 { String::from_utf8(bytes).ok()? } else { bytes.iter().map(|&b| b as char).collect() };
    unwrap_png_payload(&text)
}

/// An imported Excalidraw scene.
pub struct Imported {
    pub elements: Vec<Element>,
    /// (id, mime, bytes) of the pictures.
    pub files: Vec<(String, String, Vec<u8>)>,
    /// What did not come across, by description, with counts.
    pub skipped: BTreeMap<String, usize>,
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}

fn f(v: &Value, k: &str, d: f64) -> f64 {
    v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(d)
}

/// A colour OpenCanvas can store: `#rgb`, `#rrggbb` and `#rrggbbaa` stay; anything else is ink.
fn color(c: Option<&str>, fallback: &str) -> String {
    match c {
        Some(c) if oc_model::element::parse_hex(c).is_some() => c.to_string(),
        _ => fallback.to_string(),
    }
}

fn is_transparent(c: Option<&str>) -> bool {
    match c {
        None => true,
        Some(c) => c == "transparent" || (c.len() == 9 && c.ends_with("00")),
    }
}

fn points(v: &Value) -> Vec<[f64; 2]> {
    v.get("points")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
                .collect()
        })
        .unwrap_or_default()
}

/// Puts the points' box at (0, 0) without turning: Excalidraw and OpenCanvas both rotate a line
/// about the centre of its points' box, so only the origin moves.
fn settle(e: &mut Element) {
    let angle = std::mem::replace(&mut e.angle, 0.0);
    e.normalize_points();
    e.angle = angle;
}

/// Reads an Excalidraw document (file or clipboard JSON, or an Excalidraw PNG). `None` when the
/// bytes are none of those.
pub fn import(bytes: &[u8]) -> Option<Imported> {
    let text = match oc_render::export::read_text(bytes, PNG_KEYWORD) {
        Some(t) => unwrap_png_payload(&t)?,
        None => {
            let t = String::from_utf8(bytes.to_vec()).ok()?;
            if t.trim_start().starts_with('<') { svg_scene(&t)? } else { t }
        }
    };
    let root: Value = serde_json::from_str(&text).ok()?;
    let ty = s(&root, "type")?;
    if ty != "excalidraw" && ty != "excalidraw/clipboard" {
        return None;
    }
    Some(convert(&root))
}

/// Excalidraw PNGs hold `{"encoding":"bstring","compressed":true,"encoded":"…"}` (zlib bytes as a
/// byte string), or older ones the scene JSON itself.
fn unwrap_png_payload(t: &str) -> Option<String> {
    let v: Value = serde_json::from_str(t).ok()?;
    if s(&v, "type").is_some() {
        return Some(t.to_string());
    }
    let encoded = s(&v, "encoded")?;
    let raw: Vec<u8> = encoded.chars().map(|c| c as u32 as u8).collect();
    let data = if v.get("compressed").and_then(Value::as_bool).unwrap_or(false) {
        miniz_oxide::inflate::decompress_to_vec_zlib(&raw).ok()?
    } else {
        raw
    };
    String::from_utf8(data).ok()
}

/// Re-measures a text in Inter, keeping the side it is aligned to. Free text has no top or
/// bottom to keep to.
fn remeasure(e: &mut Element) {
    if let Kind::Text { valign, .. } = &mut e.kind {
        *valign = VerticalAlign::Middle;
    }
    if let Kind::Text { text, font_size, align, wrap, .. } = &e.kind {
        let t = text::layout_wrapped(text, *font_size, *align, *wrap);
        match align {
            TextAlign::Center => e.x += (e.width - t.width) / 2.0,
            TextAlign::Right => e.x += e.width - t.width,
            TextAlign::Left => {}
        }
        e.width = t.width;
        e.height = t.height;
    }
}

fn convert(root: &Value) -> Imported {
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut skip = |what: &str| *skipped.entry(what.to_string()).or_default() += 1;
    let list: Vec<&Value> = root
        .get("elements")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|e| !e.get("isDeleted").and_then(Value::as_bool).unwrap_or(false)).collect())
        .unwrap_or_default();

    // Pictures: data URLs by file id.
    let mut files = Vec::new();
    let mut have_file = HashSet::new();
    if let Some(map) = root.get("files").and_then(Value::as_object) {
        for (id, file) in map {
            let Some(url) = s(file, "dataURL") else { continue };
            let Some((head, data)) = url.split_once(',') else { continue };
            let mime = head.trim_start_matches("data:").trim_end_matches(";base64").to_string();
            let mime = s(file, "mimeType").map(str::to_string).unwrap_or(mime);
            if let Some(bytes) = base64_decode(data) {
                have_file.insert(id.clone());
                files.push((id.clone(), mime, bytes));
            }
        }
    }

    let keys = zindex::n_keys_between(None, None, list.len().max(1));
    let mut out: Vec<Element> = Vec::new();
    let mut contained: Vec<(Element, String)> = Vec::new();
    let mut frames = HashSet::new();
    for (v, z) in list.iter().zip(keys) {
        let ty = s(v, "type").unwrap_or("");
        let roughness = f(v, "roughness", 1.0);
        let bg = s(v, "backgroundColor");
        let fill_style = if is_transparent(bg) {
            FillStyle::None
        } else {
            match s(v, "fillStyle") {
                Some("solid") => FillStyle::Solid,
                Some("cross-hatch") => FillStyle::CrossHatch,
                _ => FillStyle::Hachure,
            }
        };
        // An arrow's head at one end, by Excalidraw's name; names we don't know draw as arrows.
        let mut head = |k: &str| -> Option<Arrowhead> {
            let name = s(v, k).filter(|_| ty == "arrow")?;
            Some(Arrowhead::from_name(name).unwrap_or_else(|| {
                skip("unknown arrowhead shapes (drawn as arrows)");
                Arrowhead::Arrow
            }))
        };
        let style = Style {
            stroke: color(s(v, "strokeColor"), oc_model::element::INK),
            fill: if fill_style == FillStyle::None { oc_model::element::TINT.into() } else { color(bg, oc_model::element::TINT) },
            fill_style,
            stroke_width: f(v, "strokeWidth", 2.0).clamp(0.5, 16.0),
            stroke_style: match s(v, "strokeStyle") {
                Some("dashed") => StrokeStyle::Dashed,
                Some("dotted") => StrokeStyle::Dotted,
                _ => StrokeStyle::Solid,
            },
            opacity: (f(v, "opacity", 100.0) / 100.0).clamp(0.0, 1.0),
            look: if roughness > 0.0 { Look::Sketchy } else { Look::Clean },
            corners: if v.get("roundness").is_some_and(|r| !r.is_null()) { Corners::Round } else { Corners::Sharp },
            arrow_type: ArrowType::Straight,
            start_head: head("startArrowhead"),
            end_head: head("endArrowhead"),
            seed: v.get("seed").and_then(Value::as_u64).unwrap_or(1).max(1),
            // Artist (1) is our Sketchy default; keep any other strength, such as cartoonist (2).
            roughness: (roughness > 0.0 && roughness != 1.0).then_some(roughness.min(10.0)),
        };
        let rect = Rect::new(0.0, 0.0, f(v, "width", 0.0).abs(), f(v, "height", 0.0).abs());
        let kind = match ty {
            "rectangle" => Kind::Rectangle,
            "ellipse" => Kind::Ellipse,
            "diamond" => Kind::Diamond,
            "frame" | "magicframe" => Kind::Frame { name: s(v, "name").unwrap_or("Frame").to_string() },
            // Excalidraw+ sticky notes: their words come in a text bound to them (below).
            "stickynote" => Kind::Sticky { text: String::new(), font_size: geom::STICKY_FONT_SIZE },
            "line" => {
                if v.get("polygon").and_then(Value::as_bool).unwrap_or(false) && !is_transparent(bg) {
                    skip("filled shapes drawn with the line tool (kept as outlines)");
                }
                Kind::Line { points: points(v) }
            }
            "arrow" => {
                if style.start_head.is_none() && style.end_head.is_none() {
                    Kind::Line { points: points(v) }
                } else {
                    Kind::Arrow { points: points(v) }
                }
            }
            "freedraw" => {
                let pressures: Vec<f64> = v
                    .get("pressures")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_default();
                let simulate = v.get("simulatePressure").and_then(Value::as_bool).unwrap_or(pressures.is_empty());
                let pts = points(v)
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| [p[0], p[1], pressures.get(i).copied().unwrap_or(0.5)])
                    .collect();
                Kind::Freedraw { points: pts, simulate_pressure: simulate }
            }
            "text" => {
                let size = f(v, "fontSize", 20.0).clamp(4.0, 400.0);
                let body = s(v, "originalText").or(s(v, "text")).unwrap_or("").to_string();
                let align = match s(v, "textAlign") {
                    Some("center") => TextAlign::Center,
                    Some("right") => TextAlign::Right,
                    _ => TextAlign::Left,
                };
                let valign = match s(v, "verticalAlign") {
                    Some("top") => VerticalAlign::Top,
                    Some("bottom") => VerticalAlign::Bottom,
                    _ => VerticalAlign::Middle,
                };
                Kind::Text { text: body, font_size: size, align, wrap: None, valign }
            }
            "image" => match s(v, "fileId") {
                Some(id) if have_file.contains(id) => Kind::Image { file_id: id.to_string() },
                _ => {
                    skip("pictures without their file");
                    continue;
                }
            },
            "" => continue,
            other => {
                skip(&format!("{other} elements"));
                continue;
            }
        };
        let mut e = Element::new(kind, rect, style, z);
        e.id = s(v, "id").map(str::to_string).unwrap_or_else(new_id);
        // `new` already put a line's points' box at (0, 0), moving its origin by as much.
        let r = rect.abs();
        e.x = f(v, "x", 0.0) + (e.x - r.x0);
        e.y = f(v, "y", 0.0) + (e.y - r.y0);
        e.angle = f(v, "angle", 0.0);
        e.locked = v.get("locked").and_then(Value::as_bool).unwrap_or(false);
        e.group_ids = v
            .get("groupIds")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        e.frame_id = s(v, "frameId").map(str::to_string);
        if ty == "arrow" && v.get("elbowed").and_then(Value::as_bool).unwrap_or(false) {
            e.style.arrow_type = ArrowType::Elbow;
        }
        if matches!(e.kind, Kind::Sticky { .. }) {
            e.style.fill_style = FillStyle::Solid;
            e.style.look = Look::Clean;
            if e.style.fill_style == FillStyle::Solid && is_transparent(bg) {
                e.style.fill = geom::STICKY_FILL.into();
            }
        }
        if matches!(e.kind, Kind::Frame { .. }) {
            frames.insert(e.id.clone());
            e.style.fill_style = FillStyle::None;
            e.style.look = Look::Clean;
        }
        match &mut e.kind {
            Kind::Line { .. } | Kind::Arrow { .. } | Kind::Freedraw { .. } => settle(&mut e),
            _ => {}
        }
        // Bindings: kept as raw ends for now, aimed once every shape exists.
        let binding = |k: &str| -> Option<Binding> {
            let b = v.get(k).filter(|b| !b.is_null())?;
            let fp = b.get("fixedPoint").and_then(Value::as_array).and_then(|a| Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?]));
            Some(Binding {
                element_id: s(b, "elementId")?.to_string(),
                focus: fp.unwrap_or([f64::NAN, f64::NAN]),
                gap: f(b, "gap", connect::GAP).clamp(0.0, 20.0),
            })
        };
        if e.is_connector() {
            (e.start_binding, e.end_binding) = (binding("startBinding"), binding("endBinding"));
        }
        if let (Kind::Text { .. }, Some(c)) = (&e.kind, s(v, "containerId")) {
            contained.push((e, c.to_string()));
            continue;
        }
        remeasure(&mut e);
        out.push(e);
    }

    // Text inside a shape: placed in it as Excalidraw aligns it, and grouped with it, so they move together.
    let index: HashMap<String, usize> = out.iter().enumerate().map(|(i, e)| (e.id.clone(), i)).collect();
    for (mut t, container) in contained {
        let Some(&ci) = index.get(&container) else {
            remeasure(&mut t);
            out.push(t);
            continue;
        };
        // A sticky note's words go into the note itself.
        if let (Kind::Sticky { text: words, font_size }, Kind::Text { text, font_size: size, .. }) = (&mut out[ci].kind, &t.kind) {
            *words = text.clone();
            *font_size = *size;
            out[ci].style.stroke = t.style.stroke.clone();
            continue;
        }
        // Wrapped to fit inside, as Excalidraw does.
        crate::editor::labels::fit_label(&out[ci], &mut t);
        let g = new_id();
        t.group_ids = out[ci].group_ids.clone();
        t.group_ids.insert(0, g.clone());
        out[ci].group_ids.insert(0, g);
        t.frame_id = out[ci].frame_id.clone();
        // Just above its container, below whatever came next (labels already placed included).
        let next = out.iter().map(|e| &e.z).filter(|z| **z > out[ci].z).min().cloned();
        let z = zindex::key_between(Some(&out[ci].z), next.as_deref());
        t.z = z;
        out.push(t);
    }

    // Frames that came across; bindings aimed at shapes that did.
    for e in &mut out {
        if e.frame_id.as_ref().is_some_and(|f| !frames.contains(f)) {
            e.frame_id = None;
        }
    }
    let shapes: HashMap<String, Element> = out.iter().map(|e| (e.id.clone(), e.clone())).collect();
    let mut bound: HashMap<String, Vec<String>> = HashMap::new();
    for e in &mut out {
        if !e.is_connector() {
            continue;
        }
        let pts = e.world_points();
        for end in [false, true] {
            let slot = if end { &mut e.end_binding } else { &mut e.start_binding };
            let Some(b) = slot.as_mut() else { continue };
            match shapes.get(&b.element_id).filter(|t| connect::can_bind(t)) {
                Some(t) => {
                    if b.focus[0].is_nan() {
                        let p = if end { pts[pts.len() - 1] } else { pts[0] };
                        // Excalidraw keeps the end off the outline; aim at where it points in.
                        b.focus = connect::focus_of(t, p);
                    }
                    bound.entry(t.id.clone()).or_default().push(e.id.clone());
                }
                None => *slot = None,
            }
        }
    }
    for e in &mut out {
        if let Some(lines) = bound.remove(&e.id) {
            let mut seen = HashSet::new();
            e.bound_elements = lines.into_iter().filter(|l| seen.insert(l.clone())).collect();
        }
    }
    out.sort_by(|a, b| a.z.cmp(&b.z));
    Imported { elements: out, files, skipped }
}

// MARK: Export

fn n(v: f64) -> Value {
    json!((v * 1000.0).round() / 1000.0)
}

fn fill_style(s: FillStyle) -> &'static str {
    match s {
        FillStyle::Hachure => "hachure",
        FillStyle::CrossHatch => "cross-hatch",
        FillStyle::None | FillStyle::Solid => "solid",
    }
}

fn stroke_style(s: StrokeStyle) -> &'static str {
    match s {
        StrokeStyle::Solid => "solid",
        StrokeStyle::Dashed => "dashed",
        StrokeStyle::Dotted => "dotted",
    }
}

/// The fields every Excalidraw element has.
fn base(e: &Element, ty: &str, bound: &[Value]) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(e.id));
    m.insert("type".into(), json!(ty));
    m.insert("x".into(), n(e.x));
    m.insert("y".into(), n(e.y));
    m.insert("width".into(), n(e.width));
    m.insert("height".into(), n(e.height));
    m.insert("angle".into(), json!(e.angle));
    m.insert("strokeColor".into(), json!(e.style.stroke));
    m.insert(
        "backgroundColor".into(),
        json!(if e.style.fill_style == FillStyle::None { "transparent" } else { e.style.fill.as_str() }),
    );
    m.insert("fillStyle".into(), json!(fill_style(e.style.fill_style)));
    m.insert("strokeWidth".into(), json!(e.style.stroke_width));
    m.insert("strokeStyle".into(), json!(stroke_style(e.style.stroke_style)));
    m.insert("roughness".into(), json!(e.style.roughness()));
    m.insert("opacity".into(), json!((e.style.opacity * 100.0).round()));
    m.insert("groupIds".into(), json!(e.group_ids));
    m.insert("frameId".into(), json!(e.frame_id));
    let round = match e.kind {
        Kind::Rectangle | Kind::Image { .. } if e.style.corners == Corners::Round => json!({ "type": 3 }),
        Kind::Diamond if e.style.corners == Corners::Round => json!({ "type": 2 }),
        _ => Value::Null,
    };
    m.insert("roundness".into(), round);
    m.insert("seed".into(), json!(e.style.seed as u32));
    m.insert("version".into(), json!(e.version));
    m.insert("versionNonce".into(), json!(e.version_nonce));
    m.insert("isDeleted".into(), json!(false));
    m.insert("boundElements".into(), if bound.is_empty() { Value::Null } else { json!(bound) });
    m.insert("updated".into(), json!(e.updated_at));
    m.insert("link".into(), Value::Null);
    m.insert("locked".into(), json!(e.locked));
    m
}

fn text_fields(m: &mut serde_json::Map<String, Value>, body: &str, size: f64, align: TextAlign, container: Option<&str>) {
    m.insert("text".into(), json!(body));
    m.insert("originalText".into(), json!(body));
    m.insert("fontSize".into(), json!(size));
    // Helvetica: the closest of Excalidraw's fonts to Inter.
    m.insert("fontFamily".into(), json!(2));
    m.insert(
        "textAlign".into(),
        json!(match align {
            TextAlign::Left => "left",
            TextAlign::Center => "center",
            TextAlign::Right => "right",
        }),
    );
    m.insert("verticalAlign".into(), json!("top"));
    m.insert("containerId".into(), json!(container));
    m.insert("autoResize".into(), json!(container.is_none()));
    m.insert("lineHeight".into(), json!(text::LINE_HEIGHT));
}

/// Points relative to the first one, as Excalidraw keeps them; returns the first point's offset.
fn rel(points: &[Point]) -> (Point, Vec<Value>) {
    let o = points.first().copied().unwrap_or(Point::ZERO);
    (o, points.iter().map(|p| json!([(p.x - o.x), (p.y - o.y)])).collect())
}

/// A `.excalidraw` document of `elements` with the pictures `file` finds.
pub fn export(elements: &[Element], mut file: impl FnMut(&str) -> Option<(String, Vec<u8>)>) -> String {
    let live: Vec<&Element> = elements.iter().filter(|e| !e.is_deleted).collect();
    let ids: HashSet<&str> = live.iter().map(|e| e.id.as_str()).collect();
    let mut out: Vec<Value> = Vec::new();
    let mut files = serde_json::Map::new();
    for e in &live {
        let mut bound: Vec<Value> = e
            .bound_elements
            .iter()
            .filter(|id| ids.contains(id.as_str()))
            .map(|id| json!({ "id": id, "type": "arrow" }))
            .collect();
        match &e.kind {
            Kind::Rectangle => out.push(Value::Object(base(e, "rectangle", &bound))),
            Kind::Ellipse => out.push(Value::Object(base(e, "ellipse", &bound))),
            Kind::Diamond => out.push(Value::Object(base(e, "diamond", &bound))),
            Kind::Frame { name } => {
                let mut m = base(e, "frame", &bound);
                m.insert("name".into(), json!(name));
                m.insert("strokeColor".into(), json!("#bbb"));
                m.insert("backgroundColor".into(), json!("transparent"));
                m.insert("roughness".into(), json!(0));
                out.push(Value::Object(m));
            }
            Kind::Line { points } | Kind::Arrow { points } => {
                let arrow = matches!(e.kind, Kind::Arrow { .. });
                let pts: Vec<Point> = points.iter().map(|p| Point::new(p[0], p[1])).collect();
                let (o, rel_pts) = rel(&pts);
                let mut m = base(e, if arrow { "arrow" } else { "line" }, &bound);
                m.insert("x".into(), n(e.x + o.x));
                m.insert("y".into(), n(e.y + o.y));
                m.insert("points".into(), json!(rel_pts));
                m.insert("lastCommittedPoint".into(), Value::Null);
                let elbow = e.style.arrow_type == ArrowType::Elbow;
                let b = |b: &Option<Binding>| match b {
                    Some(b) if ids.contains(b.element_id.as_str()) => {
                        let mut v = json!({ "elementId": b.element_id, "focus": 0, "gap": b.gap });
                        if elbow {
                            v["fixedPoint"] = json!(b.focus);
                        }
                        v
                    }
                    _ => Value::Null,
                };
                m.insert("startBinding".into(), b(&e.start_binding));
                m.insert("endBinding".into(), b(&e.end_binding));
                let head = |h: Option<Arrowhead>| h.filter(|_| arrow).map_or(Value::Null, |h| json!(h.name()));
                m.insert("startArrowhead".into(), head(e.style.start_head));
                m.insert("endArrowhead".into(), head(e.style.end_head));
                m.insert("elbowed".into(), json!(elbow));
                if elbow {
                    // As Excalidraw's own elbow arrows: no fixed segments, ends not special.
                    m.insert("roundness".into(), Value::Null);
                    m.insert("fixedSegments".into(), Value::Null);
                    m.insert("startIsSpecial".into(), Value::Null);
                    m.insert("endIsSpecial".into(), Value::Null);
                }
                out.push(Value::Object(m));
            }
            Kind::Freedraw { points, simulate_pressure } => {
                let pts: Vec<Point> = points.iter().map(|p| Point::new(p[0], p[1])).collect();
                let (o, rel_pts) = rel(&pts);
                let mut m = base(e, "freedraw", &bound);
                m.insert("x".into(), n(e.x + o.x));
                m.insert("y".into(), n(e.y + o.y));
                m.insert("points".into(), json!(rel_pts));
                m.insert("pressures".into(), json!(points.iter().map(|p| p[2]).collect::<Vec<_>>()));
                m.insert("simulatePressure".into(), json!(simulate_pressure));
                m.insert("lastCommittedPoint".into(), Value::Null);
                out.push(Value::Object(m));
            }
            Kind::Text { text: body, font_size, align, .. } => {
                let mut m = base(e, "text", &bound);
                text_fields(&mut m, body, *font_size, *align, None);
                out.push(Value::Object(m));
            }
            Kind::Image { file_id } => {
                let mut m = base(e, "image", &bound);
                m.insert("fileId".into(), json!(file_id));
                m.insert("status".into(), json!("saved"));
                m.insert("scale".into(), json!([1, 1]));
                m.insert("crop".into(), Value::Null);
                out.push(Value::Object(m));
                if !files.contains_key(file_id) {
                    if let Some((mime, data)) = file(file_id) {
                        files.insert(
                            file_id.clone(),
                            json!({
                                "mimeType": mime,
                                "id": file_id,
                                "dataURL": format!("data:{mime};base64,{}", base64_encode(&data)),
                                "created": now_ms(),
                            }),
                        );
                    }
                }
            }
            Kind::Sticky { text: body, font_size } => {
                // A filled, borderless rounded rectangle with its text inside.
                let tid = format!("{}-text", e.id);
                if !body.is_empty() {
                    bound.push(json!({ "id": tid, "type": "text" }));
                }
                let mut m = base(e, "rectangle", &bound);
                m.insert("strokeColor".into(), json!("transparent"));
                m.insert("backgroundColor".into(), json!(e.style.fill));
                m.insert("fillStyle".into(), json!("solid"));
                m.insert("roundness".into(), json!({ "type": 3 }));
                m.insert("roughness".into(), json!(0));
                out.push(Value::Object(m));
                if !body.is_empty() {
                    let pad = geom::STICKY_PADDING;
                    let l = text::layout_wrapped(body, *font_size, TextAlign::Left, Some(e.width - 2.0 * pad));
                    let mut t = (*e).clone();
                    t.id = tid;
                    t.x += pad;
                    t.y += pad;
                    t.width = e.width - 2.0 * pad;
                    t.height = l.height;
                    t.style.stroke = e.style.stroke.clone();
                    let mut m = base(&t, "text", &[]);
                    text_fields(&mut m, body, *font_size, TextAlign::Left, Some(&e.id));
                    m.insert("roundness".into(), Value::Null);
                    out.push(Value::Object(m));
                }
            }
        }
    }
    let doc = json!({
        "type": "excalidraw",
        "version": 2,
        "source": "OpenCanvas",
        "elements": out,
        "appState": { "viewBackgroundColor": "#ffffff", "gridSize": 20 },
        "files": files,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{
      "type": "excalidraw", "version": 2, "source": "https://excalidraw.com",
      "elements": [
        {"id":"r1","type":"rectangle","x":100,"y":100,"width":200,"height":100,"angle":0,
         "strokeColor":"#1e1e1e","backgroundColor":"#a5d8ff","fillStyle":"hachure","strokeWidth":2,
         "strokeStyle":"solid","roughness":1,"opacity":100,"groupIds":["g1"],"frameId":"f1",
         "roundness":{"type":3},"seed":42,"isDeleted":false,"boundElements":[{"id":"t1","type":"text"},{"id":"a1","type":"arrow"}]},
        {"id":"t1","type":"text","x":150,"y":135,"width":100,"height":25,"angle":0,"strokeColor":"#1e1e1e",
         "backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":1,
         "opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":1,"text":"Hello","originalText":"Hello",
         "fontSize":20,"fontFamily":1,"textAlign":"center","verticalAlign":"middle","containerId":"r1"},
        {"id":"e1","type":"ellipse","x":500,"y":100,"width":100,"height":100,"angle":0.5,"strokeColor":"#e03131",
         "backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"dashed","roughness":0,
         "opacity":50,"groupIds":["g1"],"frameId":null,"roundness":null,"seed":7},
        {"id":"a1","type":"arrow","x":305,"y":150,"width":190,"height":0,"angle":0,"strokeColor":"#1e1e1e",
         "backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":1,
         "opacity":100,"groupIds":[],"frameId":null,"roundness":{"type":2},"seed":3,"points":[[0,0],[190,0]],
         "startBinding":{"elementId":"r1","focus":0,"gap":5},"endBinding":{"elementId":"e1","focus":0,"gap":5},
         "startArrowhead":null,"endArrowhead":"triangle"},
        {"id":"f1","type":"frame","x":50,"y":50,"width":400,"height":300,"angle":0,"strokeColor":"#bbb",
         "backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,
         "opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":9,"name":"Plan"},
        {"id":"x1","type":"embeddable","x":0,"y":0,"width":10,"height":10},
        {"id":"d1","type":"diamond","x":0,"y":0,"width":10,"height":10,"isDeleted":true},
        {"id":"i1","type":"image","x":0,"y":400,"width":64,"height":32,"fileId":"file1","strokeColor":"transparent",
         "backgroundColor":"transparent","roughness":1,"opacity":100,"groupIds":[],"frameId":null,"roundness":null},
        {"id":"i2","type":"image","x":0,"y":500,"width":64,"height":32,"fileId":"missing"}
      ],
      "appState": {"viewBackgroundColor": "#ffffff"},
      "files": {"file1": {"mimeType":"image/png","id":"file1","dataURL":"data:image/png;base64,iVBORw0KGgo="}}
    }"##;

    /// Labels keep their place in their boxes, and each sits just above its own box, even when
    /// every label comes after every box in the file.
    #[test]
    fn labels_keep_their_alignment_and_stack_on_their_boxes() {
        let boxes = |id: &str, x: f64, label: &str| format!(
            r#"{{"id":"{id}","type":"rectangle","x":{x},"y":0,"width":200,"height":100,"boundElements":[{{"id":"{label}","type":"text"}}]}}"#);
        let label = |id: &str, box_id: &str, ta: &str, va: &str| format!(
            r#"{{"id":"{id}","type":"text","x":0,"y":0,"width":50,"height":25,"text":"Hi","fontSize":20,"textAlign":"{ta}","verticalAlign":"{va}","containerId":"{box_id}"}}"#);
        let doc = format!(
            r#"{{"type":"excalidraw","elements":[{},{},{},{}]}}"#,
            boxes("b1", 0.0, "t1"), boxes("b2", 300.0, "t2"), label("t1", "b1", "left", "top"), label("t2", "b2", "right", "bottom"));
        let i = import(doc.as_bytes()).unwrap();
        let (b1, b2, t1, t2) = (get(&i, "b1"), get(&i, "b2"), get(&i, "t1"), get(&i, "t2"));
        assert_eq!((t1.x, t1.y), (5.0, 5.0));
        assert!((t2.x + t2.width - 495.0).abs() < 1e-9 && (t2.y + t2.height - 95.0).abs() < 1e-9);
        assert!(b1.z < t1.z && t1.z < b2.z && b2.z < t2.z, "{} {} {} {}", b1.z, t1.z, b2.z, t2.z);
    }

    fn get<'a>(i: &'a Imported, id: &str) -> &'a Element {
        i.elements.iter().find(|e| e.id == id).unwrap()
    }

    #[test]
    fn excalidraw_files_map_to_open_canvas() {
        let i = import(SAMPLE.as_bytes()).unwrap();
        assert_eq!(i.elements.len(), 6);
        let r = get(&i, "r1");
        assert_eq!((r.x, r.y, r.width, r.height), (100.0, 100.0, 200.0, 100.0));
        assert_eq!(r.style.fill, "#a5d8ff");
        assert_eq!(r.style.fill_style, FillStyle::Hachure);
        assert_eq!(r.style.look, Look::Sketchy);
        assert_eq!(r.style.corners, Corners::Round);
        assert_eq!(r.frame_id.as_deref(), Some("f1"));
        assert_eq!(r.bound_elements, vec!["a1".to_string()]);
        // The container's text is centred on it and grouped with it.
        let t = get(&i, "t1");
        assert!(matches!(&t.kind, Kind::Text { text, align: TextAlign::Center, .. } if text == "Hello"));
        assert!((t.center().x - 200.0).abs() < 0.01 && (t.center().y - 150.0).abs() < 0.01);
        assert_eq!(t.group_ids[0], r.group_ids[0]);
        assert_eq!(r.group_ids[1], "g1");
        assert!(t.z > r.z);
        let e = get(&i, "e1");
        assert_eq!((e.style.opacity, e.style.look, e.style.stroke_style, e.style.fill_style), (0.5, Look::Clean, StrokeStyle::Dashed, FillStyle::None));
        assert_eq!(e.angle, 0.5);
        let a = get(&i, "a1");
        assert!(matches!(a.kind, Kind::Arrow { .. }));
        assert_eq!(a.start_binding.as_ref().unwrap().element_id, "r1");
        assert_eq!(a.end_binding.as_ref().unwrap().element_id, "e1");
        assert_eq!(a.world_points(), vec![Point::new(305.0, 150.0), Point::new(495.0, 150.0)]);
        assert!(matches!(&get(&i, "f1").kind, Kind::Frame { name } if name == "Plan"));
        assert!(matches!(&get(&i, "i1").kind, Kind::Image { file_id } if file_id == "file1"));
        assert_eq!(i.files.len(), 1);
        assert_eq!(i.skipped.get("embeddable elements"), Some(&1));
        assert_eq!(i.skipped.get("pictures without their file"), Some(&1));
        assert_eq!((a.style.start_head, a.style.end_head), (None, Some(Arrowhead::Triangle)));
        assert!(import(b"{\"type\":\"opencanvas\"}").is_none());
    }

    #[test]
    fn export_round_trips_through_import() {
        let i = import(SAMPLE.as_bytes()).unwrap();
        let mut els = i.elements.clone();
        let mut sticky = Element::new(
            Kind::Sticky { text: "Note".into(), font_size: 13.0 },
            Rect::new(700.0, 0.0, 900.0, 200.0),
            Style { fill: geom::STICKY_FILL.into(), fill_style: FillStyle::Solid, ..Style::default() },
            "zz".into(),
        );
        sticky.id = "s1".into();
        els.push(sticky);
        let text = export(&els, |id| (id == "file1").then(|| ("image/png".into(), vec![1, 2, 3])));
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["type"], "excalidraw");
        assert_eq!(v["files"]["file1"]["dataURL"], "data:image/png;base64,AQID");
        let back = import(text.as_bytes()).unwrap();
        assert!(back.skipped.is_empty(), "{:?}", back.skipped);
        // The sticky becomes a rectangle with its text inside (grouped on the way back).
        assert_eq!(back.elements.len(), els.len() + 1);
        let r = back.elements.iter().find(|e| e.id == "r1").unwrap();
        assert_eq!((r.x, r.y, r.width, r.height, r.style.fill_style), (100.0, 100.0, 200.0, 100.0, FillStyle::Hachure));
        let a = back.elements.iter().find(|e| e.id == "a1").unwrap();
        assert_eq!(a.world_points(), vec![Point::new(305.0, 150.0), Point::new(495.0, 150.0)]);
        assert_eq!(a.end_binding.as_ref().unwrap().element_id, "e1");
    }

    #[test]
    fn arrowheads_at_both_ends_round_trip() {
        let arrow = |id: &str, start: &str, end: &str| {
            format!(
                r##"{{"id":"{id}","type":"arrow","x":0,"y":0,"width":100,"height":0,"angle":0,"strokeColor":"#1e1e1e",
                "backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,
                "opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":3,"points":[[0,0],[100,0]],
                "startArrowhead":{start},"endArrowhead":{end}}}"##
            )
        };
        let doc = format!(
            r#"{{"type":"excalidraw","version":2,"elements":[{},{},{}]}}"#,
            arrow("both", "\"arrow\"", "\"arrow\""),
            arrow("end", "null", "\"arrow\""),
            arrow("start", "\"arrow\"", "null"),
        );
        let i = import(doc.as_bytes()).unwrap();
        assert!(i.skipped.is_empty(), "{:?}", i.skipped);
        assert!(get(&i, "both").style.start_head.is_some());
        assert!(!get(&i, "end").style.start_head.is_some());
        // Only a start head: kept at the start, the arrow not turned around.
        let s = get(&i, "start");
        assert_eq!((s.style.start_head, s.style.end_head), (Some(Arrowhead::Arrow), None));
        assert_eq!(s.world_points(), vec![Point::new(0.0, 0.0), Point::new(100.0, 0.0)]);
        // Export writes the heads back, and the round trip keeps them.
        let out: Value = serde_json::from_str(&export(&i.elements, |_| None)).unwrap();
        let heads = |id: &str| {
            let e = out["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap();
            (e["startArrowhead"].clone(), e["endArrowhead"].clone())
        };
        assert_eq!(heads("both"), (json!("arrow"), json!("arrow")));
        assert_eq!(heads("end"), (Value::Null, json!("arrow")));
        assert_eq!(heads("start"), (json!("arrow"), Value::Null));
        let back = import(out.to_string().as_bytes()).unwrap();
        assert!(get(&back, "both").style.start_head.is_some());
        assert!(!get(&back, "end").style.start_head.is_some());
    }

    /// Every Excalidraw arrowhead name, including the older crow's-foot and dot names: imported as
    /// that kind at the end it was on, exported under the same name, with nothing noted as lost.
    #[test]
    fn every_arrowhead_kind_imports_and_exports_by_name() {
        const KINDS: [&str; 18] = [
            "arrow", "bar", "circle", "circle_outline", "triangle", "triangle_outline", "diamond", "diamond_outline",
            "cardinality_one", "cardinality_many", "cardinality_one_or_many", "cardinality_exactly_one",
            "cardinality_zero_or_one", "cardinality_zero_or_many", "crowfoot_one", "crowfoot_many", "crowfoot_one_or_many", "dot",
        ];
        let arrow = |id: &str, start: &str, end: &str| {
            format!(
                r##"{{"id":"{id}","type":"arrow","x":0,"y":0,"width":100,"height":50,"points":[[0,0],[100,50]],
                "startArrowhead":{start},"endArrowhead":{end}}}"##
            )
        };
        let q = |k: &str| format!("\"{k}\"");
        let mut els = Vec::new();
        for k in KINDS {
            els.push(arrow(&format!("end-{k}"), "null", &q(k)));
            els.push(arrow(&format!("start-{k}"), &q(k), "null"));
            els.push(arrow(&format!("both-{k}"), &q(k), &q(k)));
        }
        let doc = format!(r#"{{"type":"excalidraw","version":2,"elements":[{}]}}"#, els.join(","));
        let i = import(doc.as_bytes()).unwrap();
        assert!(i.skipped.is_empty(), "{:?}", i.skipped);
        let out: Value = serde_json::from_str(&export(&i.elements, |_| None)).unwrap();
        let heads = |id: &str| {
            let e = out["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap();
            (e["startArrowhead"].clone(), e["endArrowhead"].clone())
        };
        for k in KINDS {
            let h = Arrowhead::from_name(k).unwrap_or_else(|| panic!("{k}"));
            assert_eq!(h.name(), k);
            let (end, start, both) = (format!("end-{k}"), format!("start-{k}"), format!("both-{k}"));
            // (a) import maps the kind, at the end it is on.
            assert_eq!((get(&i, &end).style.start_head, get(&i, &end).style.end_head), (None, Some(h)), "{k}");
            assert_eq!((get(&i, &start).style.start_head, get(&i, &start).style.end_head), (Some(h), None), "{k}");
            assert_eq!((get(&i, &both).style.start_head, get(&i, &both).style.end_head), (Some(h), Some(h)), "{k}");
            // (b) export writes the exact name back.
            assert_eq!(heads(&end), (Value::Null, json!(k)), "{k}");
            assert_eq!(heads(&start), (json!(k), Value::Null), "{k}");
            assert_eq!(heads(&both), (json!(k), json!(k)), "{k}");
        }
        // An unknown name is drawn as an arrow, and said so.
        let i = import(format!(r#"{{"type":"excalidraw","elements":[{}]}}"#, arrow("u", "null", "\"spiral\"")).as_bytes()).unwrap();
        assert_eq!(get(&i, "u").style.end_head, Some(Arrowhead::Arrow));
        assert_eq!(i.skipped.get("unknown arrowhead shapes (drawn as arrows)"), Some(&1));
    }

    /// (c) An arrow with only a start head keeps it at the start: its points run the same way and
    /// its start and end stay bound to the same shapes, through import and export.
    #[test]
    fn start_only_arrow_keeps_its_head_points_and_bindings() {
        let doc = r##"{"type":"excalidraw","elements":[
            {"id":"a","type":"rectangle","x":0,"y":0,"width":100,"height":100},
            {"id":"b","type":"rectangle","x":300,"y":200,"width":100,"height":100},
            {"id":"s","type":"arrow","x":105,"y":50,"width":190,"height":200,"points":[[0,0],[100,0],[190,200]],
             "startBinding":{"elementId":"a","focus":0,"gap":5},"endBinding":{"elementId":"b","focus":0,"gap":5},
             "startArrowhead":"diamond","endArrowhead":null}]}"##;
        let i = import(doc.as_bytes()).unwrap();
        let s = get(&i, "s");
        assert_eq!((s.style.start_head, s.style.end_head), (Some(Arrowhead::Diamond), None));
        let pts = s.world_points();
        assert_eq!(pts.first(), Some(&Point::new(105.0, 50.0)));
        assert_eq!(pts.len(), 3);
        assert_eq!((s.start_binding.as_ref().unwrap().element_id.as_str(), s.end_binding.as_ref().unwrap().element_id.as_str()), ("a", "b"));
        let out: Value = serde_json::from_str(&export(&i.elements, |_| None)).unwrap();
        let e = out["elements"].as_array().unwrap().iter().find(|e| e["id"] == "s").unwrap();
        assert_eq!((e["startArrowhead"].clone(), e["endArrowhead"].clone()), (json!("diamond"), Value::Null));
        assert_eq!((e["startBinding"]["elementId"].clone(), e["endBinding"]["elementId"].clone()), (json!("a"), json!("b")));
        assert_eq!(e["points"][0], json!([0.0, 0.0]));
        assert_eq!((e["x"].clone(), e["y"].clone()), (json!(105.0), json!(50.0)));
    }

    #[test]
    fn excalidraw_pngs_carry_compressed_scenes() {
        let raw = miniz_oxide::deflate::compress_to_vec_zlib(SAMPLE.as_bytes(), 6);
        let encoded: String = raw.iter().map(|&b| b as char).collect();
        let payload = json!({ "version": "1", "encoding": "bstring", "compressed": true, "encoded": encoded }).to_string();
        let png = oc_render::export::render_png(&oc_model::Scene::default(), &mut oc_render::render::Renderer::new(), 1.0, 0.0, oc_render::theme::Theme::Light)
            .unwrap()
            .png;
        let png = oc_render::export::embed_text(&png, PNG_KEYWORD, &payload);
        assert_eq!(import(&png).unwrap().elements.len(), 6);
    }

    /// Built as Excalidraw's exportToSvg with "Embed scene" writes it (encode.ts, export.ts).
    fn excalidraw_svg(scene: &str, version2: bool) -> String {
        let payload = if version2 {
            base64_encode(&latin1(&encode_payload(scene)))
        } else {
            let p = json!({ "version": "1", "encoding": "bstring", "compressed": false, "encoded": scene }).to_string();
            base64_encode(p.as_bytes())
        };
        let version = if version2 { "<!-- payload-version:2 -->" } else { "" };
        format!(
            "<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\" width=\"100\" height=\"100\">\
             <!-- svg-source:excalidraw --><metadata><!-- payload-type:application/vnd.excalidraw+json -->{version}\
             <!-- payload-start -->{payload}<!-- payload-end --></metadata><defs></defs><rect/></svg>"
        )
    }

    #[test]
    fn excalidraw_svgs_carry_their_scene() {
        for v2 in [true, false] {
            let i = import(excalidraw_svg(SAMPLE, v2).as_bytes()).unwrap();
            assert_eq!(i.elements.len(), 6, "version 2: {v2}");
        }
        assert!(import(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>").is_none());
        // Ours: export -> payload -> import gives the same shapes.
        let shapes = import(SAMPLE.as_bytes()).unwrap().elements;
        let doc = export(&shapes, |id| (id == "file1").then(|| ("image/png".into(), vec![1, 2, 3])));
        let svg = format!("<svg><metadata>{}</metadata></svg>", svg_payload(&doc));
        let back = import(svg.as_bytes()).unwrap();
        assert_eq!(back.elements.len(), shapes.len());
    }

    /// `OC_EXCALIDRAW_FILES=a.excalidraw:b.png cargo test -p oc-ffi real_excalidraw -- --nocapture`
    /// runs real files through the importer (read only).
    #[test]
    fn real_excalidraw_files() {
        let Ok(paths) = std::env::var("OC_EXCALIDRAW_FILES") else { return };
        for p in paths.split(':') {
            let bytes = std::fs::read(p).unwrap();
            let i = import(&bytes).unwrap_or_else(|| panic!("{p}: not read"));
            let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
            for e in &i.elements {
                *kinds.entry(e.kind.name()).or_default() += 1;
            }
            println!("{p}: {} shapes {:?}, {} pictures, skipped {:?}", i.elements.len(), kinds, i.files.len(), i.skipped);
            if let Ok(dir) = std::env::var("OC_EXCALIDRAW_OUT") {
                let scene = oc_model::Scene::from_elements(i.elements.clone());
                let mut r = oc_render::render::Renderer::new();
                let png = oc_render::export::render_png(&scene, &mut r, 1.0, 20.0, oc_render::theme::Theme::Light).unwrap();
                let name = std::path::Path::new(p).file_stem().unwrap().to_string_lossy().into_owned();
                std::fs::write(format!("{dir}/{name}.png"), png.png).unwrap();
            }
            let back = import(export(&i.elements, |_| None).as_bytes()).unwrap();
            assert!(back.elements.len() >= i.elements.len() - i.files.len());
        }
    }

    /// A current-format file written field by field as Excalidraw saves it (fractional `index`,
    /// `customData`, `fixedPoint`, `fixedSegments`, `polygon`, Excalidraw+ sticky notes, …).
    #[test]
    fn current_excalidraw_fixture() {
        let i = import(include_bytes!("../tests/fixtures/current.excalidraw")).unwrap();
        let get = |id: &str| i.elements.iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{id} missing"));
        // 15 elements: one deleted, one embeddable left out, two texts folded into their containers' place.
        assert_eq!(i.elements.len(), 12, "{:?}", i.elements.iter().map(|e| &e.id).collect::<Vec<_>>());
        assert!(matches!(&get("frame-1").kind, Kind::Frame { name } if name == "Flow"));
        let a = get("box-a");
        assert_eq!((a.frame_id.as_deref(), a.style.corners, a.style.look), (Some("frame-1"), Corners::Round, Look::Sketchy));
        assert!(a.group_ids.ends_with(&["grp-1".to_string()]));
        assert_eq!(get("label-a").group_ids[0], a.group_ids[0]);
        assert_eq!(get("oval-b").style.opacity, 0.8);
        assert!(get("diamond-c").locked);
        let arrow = get("arrow-1");
        assert_eq!(arrow.start_binding.as_ref().unwrap().element_id, "box-a");
        assert_eq!(arrow.end_binding.as_ref().unwrap().element_id, "oval-b");
        let elbow = get("elbow-1");
        assert_eq!(elbow.style.arrow_type, ArrowType::Elbow);
        assert_eq!(elbow.start_binding.as_ref().unwrap().focus, [0.5, 1.0357]);
        assert_eq!(elbow.world_points().len(), 4);
        assert!(get("oval-b").bound_elements.contains(&"elbow-1".to_string()));
        assert!(matches!(&get("pen-1").kind, Kind::Freedraw { points, simulate_pressure: false } if points[2][2] == 0.7));
        assert!(matches!(&get("note-1").kind, Kind::Sticky { text, font_size } if text == "Ask about the deadline" && *font_size == 16.0));
        assert_eq!(get("note-1").style.fill, "#ffdf6b");
        assert!(matches!(&get("free-text").kind, Kind::Text { font_size, .. } if *font_size == 28.0));
        assert!(matches!(&get("pic-1").kind, Kind::Image { file_id } if file_id == "3f2a9c"));
        assert_eq!(i.files.len(), 1);
        assert_eq!(i.skipped.get("embeddable elements"), Some(&1));
        assert_eq!(i.skipped.get("filled shapes drawn with the line tool (kept as outlines)"), Some(&1));
        assert_eq!(elbow.style.end_head, Some(Arrowhead::Triangle));
        assert_eq!(i.skipped.len(), 2, "{:?}", i.skipped);
        // And back out: Excalidraw's fields, then in again with nothing lost.
        let out = export(&i.elements, |id| (id == "3f2a9c").then(|| ("image/png".into(), vec![1, 2, 3])));
        let v: Value = serde_json::from_str(&out).unwrap();
        let el = |id: &str| v["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap().clone();
        assert_eq!(el("elbow-1")["elbowed"], true);
        assert_eq!(el("elbow-1")["startBinding"]["fixedPoint"], json!([0.5, 1.0357]));
        assert_eq!(el("box-a")["roundness"], json!({ "type": 3 }));
        assert_eq!(el("box-a")["frameId"], "frame-1");
        assert_eq!(el("note-1-text")["containerId"], "note-1");
        let back = import(out.as_bytes()).unwrap();
        assert!(back.skipped.is_empty(), "{:?}", back.skipped);
    }

    /// Marcus's own drawing, saved by excalidraw.com (Dec 2026): 79 live shapes, 2 deleted, 14 labels
    /// inside boxes, Excalifont (fontFamily 8).
    #[test]
    fn real_file_mezastar() {
        let i = import(include_bytes!("../tests/fixtures/mezastar.excalidraw")).unwrap();
        assert_eq!(i.elements.len(), 79);
        assert!(i.skipped.is_empty(), "{:?}", i.skipped);
        let texts = i.elements.iter().filter(|e| matches!(e.kind, Kind::Text { .. })).count();
        assert_eq!(texts, 50);
        // Each label is grouped with its box (OpenCanvas has no containers).
        let grouped = i.elements.iter().filter(|e| matches!(e.kind, Kind::Text { .. }) && !e.group_ids.is_empty()).count();
        assert!(grouped >= 14, "{grouped}");
        let back = import(export(&i.elements, |_| None).as_bytes()).unwrap();
        assert_eq!(back.elements.len(), 79);
    }

    /// What excalidraw.com put on the clipboard for ⌘C (Marcus, Dec 2026): `excalidraw/clipboard`,
    /// 49 elements, 7 of them labels inside boxes.
    #[test]
    fn real_clipboard_from_excalidraw() {
        let i = import(include_bytes!("../tests/fixtures/clipboard.json")).unwrap();
        assert_eq!(i.elements.len(), 49);
        assert!(i.skipped.is_empty(), "{:?}", i.skipped);
        let get = |id: &str| i.elements.iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{id} missing"));
        let label = get("3DmMScWuN2wMQzqCSvdkz");
        assert!(matches!(&label.kind, Kind::Text { text, .. } if text == "Galaxy V2"));
        let boxed = get("kA-7n85SjPo-_nsLfY6Kv");
        assert!(!label.group_ids.is_empty() && label.group_ids == boxed.group_ids);
        // The label sits inside its box.
        let (b, l) = (boxed.world_bounds(), label.world_bounds());
        assert!(l.x0 >= b.x0 - 1.0 && l.x1 <= b.x1 + 1.0 && l.y0 >= b.y0 - 1.0 && l.y1 <= b.y1 + 1.0,
                "{l:?} in {b:?}");
        assert!(matches!(&get("NfuJS2P-8065ocokxT5Xq").kind, Kind::Text { text, .. } if text == "MyMezaDex"));
        assert!(matches!(get("7vUIdvQnK8uL-HtMZSpO2").kind, Kind::Line { .. }));
    }

    /// A second ⌘C from excalidraw.com (Marcus, 9 Dec): two tall boxes whose elbow arrows (bindings
    /// with `mode: "orbit"`) merge into a wide box with a divider line. Its wide sketchy box drew a
    /// sweep on the GPU (see `painter::split_long_curves`).
    #[test]
    fn real_clipboard_with_merging_elbows() {
        let i = import(include_bytes!("../tests/fixtures/clipboard-elbows.json")).unwrap();
        assert_eq!(i.elements.len(), 6);
        assert!(i.skipped.is_empty(), "{:?}", i.skipped);
        let get = |id: &str| i.elements.iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{id} missing"));
        let bottom = get("-ZKf3Ks54pTZEOjjCB8cL").world_bounds();
        let mut ends = Vec::new();
        for (arrow, from) in [("wZFmwHuK7SDQItildCSC2", "pab7gZCvh3hTfVwkPnBrx"), ("v5LW73qV1u06TlRnBcqI_", "Fb35OdFCPnpq-kYoz2QO0")] {
            let a = get(arrow);
            assert_eq!(a.style.arrow_type, oc_model::ArrowType::Elbow);
            assert_eq!(a.start_binding.as_ref().map(|b| b.element_id.as_str()), Some(from));
            assert_eq!(a.end_binding.as_ref().map(|b| b.element_id.as_str()), Some("-ZKf3Ks54pTZEOjjCB8cL"));
            let pts = a.world_points();
            let (s, e) = (pts[0], *pts.last().unwrap());
            // Down from the middle of its box's bottom, into the middle of the wide box's top.
            let top = get(from).world_bounds();
            assert!((s.x - top.center().x).abs() < 1.0 && (s.y - top.y1).abs() < 8.0, "{s:?} from {top:?}");
            assert!((e.x - bottom.center().x).abs() < 1.0 && (e.y - bottom.y0).abs() < 8.0, "{e:?} into {bottom:?}");
            ends.push(e);
        }
        assert!(ends[0].distance(ends[1]) < 1.0, "the arrows merge: {ends:?}");
        let line = get("4rqL4aQn-cxYsxQ2r1LSF").world_bounds();
        assert!(line.x0 >= bottom.x0 && line.x1 <= bottom.x1 && line.y0 > bottom.y0 && line.y1 < bottom.y1, "{line:?} in {bottom:?}");
    }
}

#[cfg(test)]
mod lines_drawn_left_or_up {
    /// Excalidraw keeps a line's first point at (0, 0) and the others relative to it, so a line
    /// drawn left or up has negative points; it must come in where it was.
    #[test]
    fn keep_their_place() {
        let scene = r##"{"type":"excalidraw","version":2,"elements":[
          {"id":"a","type":"arrow","x":282,"y":622,"width":131,"height":95,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":3,"points":[[0,0],[-131,95]],"isDeleted":false,"endArrowhead":"arrow","startArrowhead":null},
          {"id":"b","type":"line","x":100,"y":100,"width":50,"height":60,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":3,"points":[[0,0],[-50,-60]],"isDeleted":false}]}"##;
        let im = super::import(scene.as_bytes()).unwrap();
        let pts = |i: usize| im.elements[i].world_points().iter().map(|p| (p.x.round(), p.y.round())).collect::<Vec<_>>();
        assert_eq!(pts(0), vec![(282.0, 622.0), (151.0, 717.0)]);
        assert_eq!(pts(1), vec![(100.0, 100.0), (50.0, 40.0)]);
    }
}
