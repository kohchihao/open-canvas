//! Turns a model element into prims: paths in the element's own frame (top-left of its box at
//! the origin, unrotated), each with a paint and a light-theme colour.

use oc_model::element::parse_hex;
use oc_model::{ArrowType, Corners, Element, FillStyle, Kind, Look, StrokeStyle, geom};
use vello::kurbo::{BezPath, Line, ParamCurve, PathEl, Point, Rect, Shape, Stroke};
use vello::peniko::Color;

use crate::painter::{Painter, pen};
use crate::rough::{self, Piece};
use crate::theme::Theme;
use crate::{freehand, text};

#[derive(Clone, Debug)]
pub enum Paint {
    Fill,
    Stroke(Stroke),
}

#[derive(Clone, Debug)]
pub struct Prim {
    pub path: BezPath,
    pub paint: Paint,
    /// As stored (light theme), opacity applied.
    pub color: Color,
}

/// Everything an element draws, in its local frame.
#[derive(Clone, Debug, Default)]
pub struct Built {
    pub prims: Vec<Prim>,
    /// Prims from this index on are a sticky note's text (left out while it is being typed).
    pub text_start: Option<usize>,
}

impl Built {
    /// Draws with `transform` (local → device) in `theme`, multiplying alpha by `alpha`.
    pub fn draw(&self, painter: &mut impl Painter, transform: vello::kurbo::Affine, theme: Theme, alpha: f32) {
        self.draw_some(painter, transform, theme, alpha, false);
    }

    /// Draws, leaving out a sticky note's text when `without_text`.
    pub fn draw_some(&self, painter: &mut impl Painter, transform: vello::kurbo::Affine, theme: Theme, alpha: f32, without_text: bool) {
        let end = if without_text { self.text_start.unwrap_or(self.prims.len()) } else { self.prims.len() };
        for p in &self.prims[..end] {
            let mut c = match p.paint {
                Paint::Fill => theme.map(p.color),
                Paint::Stroke(_) => theme.map_line(p.color),
            };
            if alpha < 1.0 {
                c = c.multiply_alpha(alpha);
            }
            match &p.paint {
                Paint::Fill => painter.fill(transform, &p.path, c),
                Paint::Stroke(s) => painter.stroke(transform, &p.path, s, c),
            }
        }
    }
}

pub fn color(hex: &str, opacity: f64) -> Color {
    let [r, g, b, a] = parse_hex(hex).unwrap_or([0x1f, 0x1f, 0x21, 255]);
    Color::from_rgba8(r, g, b, a).multiply_alpha(opacity.clamp(0.0, 1.0) as f32)
}

/// The outline pen for a stroke width and style, as Excalidraw strokes it: dashes `[8, 8 + w]`,
/// dots `[1.5, 6 + w]`, and dashed or dotted lines half a point heavier.
pub fn outline_stroke(width: f64, style: StrokeStyle) -> Stroke {
    match style {
        StrokeStyle::Solid => pen(width),
        StrokeStyle::Dashed => pen(width + 0.5).with_dashes(0.0, [8.0, 8.0 + width]),
        StrokeStyle::Dotted => pen(width + 0.5).with_dashes(0.0, [1.5, 6.0 + width]),
    }
}

/// Points along a drawn line's first or last stretch that give its direction at that end, as
/// Excalidraw aims its arrowheads: (where the line ends, 0.3 of the way back along its curve).
fn end_of(path: &BezPath, at_end: bool) -> Option<(Point, Point)> {
    let segs: Vec<vello::kurbo::PathSeg> = path.segments().collect();
    let seg = if at_end { segs.last()? } else { segs.first()? };
    let (tip, toward) = if at_end { (seg.end(), seg.eval(0.7)) } else { (seg.start(), seg.eval(0.7)) };
    Some((tip, toward))
}

/// Fill of hollow arrowheads: the light canvas, which dark mode maps to the dark canvas.
pub const HEAD_HOLLOW: &str = "#fbfbfc";

/// A rough drawing's outline, closed into one path that can be filled (Excalidraw's
/// `fillArrowheadOutline`: later moves become lines).
fn rough_outline(pieces: Vec<Piece>) -> BezPath {
    let mut out = BezPath::new();
    for p in pieces {
        if let Piece::Outline(path) = p {
            for el in path.elements() {
                match *el {
                    PathEl::MoveTo(q) if !out.elements().is_empty() => out.line_to(q),
                    el => out.push(el),
                }
            }
        }
    }
    out
}

/// Pen diameter of a drawing for a stroke width.
pub fn pen_size(stroke_width: f64) -> f64 {
    stroke_width * 2.0 + 0.5
}

/// Frame titles, in points.
pub const FRAME_TITLE_SIZE: f64 = 12.0;

pub fn build(e: &Element) -> Built {
    let st = &e.style;
    let stroke_color = color(&st.stroke, st.opacity);
    let fill_color = color(&st.fill, st.opacity);
    let sw = st.stroke_width.max(0.5);
    let outline_pen = outline_stroke(sw, st.stroke_style);
    let (w, h) = (e.width, e.height);
    let mut prims = Vec::new();
    let mut text_start = None;
    // Excalidraw's rough options for this element.
    let spec = |fill: FillStyle, rounded_box: bool, linear: bool| rough::Spec {
        seed: st.seed,
        stroke_width: sw,
        roughness: st.roughness(),
        drawn_roughness: rough::adjust_roughness(st.roughness(), w, h, rounded_box, linear),
        solid_stroke: st.stroke_style == StrokeStyle::Solid,
        fill,
    };

    match &e.kind {
        Kind::Freedraw { points, simulate_pressure } => {
            let path = freehand::outline(points, pen_size(sw), *simulate_pressure);
            prims.push(Prim { path, paint: Paint::Fill, color: stroke_color });
        }
        Kind::Text { text, font_size, align, wrap, .. } => {
            let t = text::layout_wrapped(text, *font_size, *align, *wrap);
            prims.push(Prim { path: t.path, paint: Paint::Fill, color: stroke_color });
        }
        Kind::Line { .. } | Kind::Arrow { .. } => {
            let pts = e.local_points();
            let elbow = st.arrow_type == ArrowType::Elbow;
            // Excalidraw's round lines and arrows are a smooth curve through their points.
            let curved = !elbow && st.corners == Corners::Round && pts.len() >= 2;
            let sketchy = st.look == Look::Sketchy && pts.len() >= 2;
            // Dashes restart on every segment, as Excalidraw's canvas restarts them on each of
            // Rough.js's sub-paths: clean dashed lines go through Rough.js at roughness 0 too.
            let dashed = st.stroke_style != StrokeStyle::Solid && pts.len() >= 2;
            let mut line_spec = spec(FillStyle::None, false, true);
            if !sketchy {
                line_spec.drawn_roughness = 0.0;
            }
            let o = rough::options(&line_spec, elbow);
            // The drawn line: one path holding every stroke of it.
            let line: BezPath = if sketchy || dashed {
                let pieces = if elbow {
                    rough::path(&geom::elbow_path(&pts, geom::ELBOW_CORNER_RADIUS), o.clone())
                } else if curved {
                    rough::curve(&pts, o.clone())
                } else {
                    rough::polyline(&pts, o.clone())
                };
                pieces.into_iter().find_map(|p| if let Piece::Outline(p) = p { Some(p) } else { None }).unwrap_or_default()
            } else if elbow {
                geom::elbow_path(&pts, geom::ELBOW_CORNER_RADIUS)
            } else if curved {
                let clean = rough::with_roughness(rough::options(&spec(FillStyle::None, false, true), true), 0.0);
                let mut clean = clean;
                clean.disable_multi_stroke = Some(true);
                rough::curve(&pts, clean).into_iter().find_map(|p| if let Piece::Outline(p) = p { Some(p) } else { None }).unwrap_or_default()
            } else {
                geom::polyline(&pts)
            };
            let mut heads = Vec::new();
            if matches!(e.kind, Kind::Arrow { .. }) && pts.len() >= 2 {
                let cx = geom::HeadContext { stroke_width: sw, elbow, curved };
                if let (Some(h), Some((tip, toward))) = (st.end_head, end_of(&line, true)) {
                    heads.extend(geom::head_parts(&pts, tip, toward, cx, h));
                }
                if let (Some(h), Some((tip, toward))) = (st.start_head, end_of(&line, false)) {
                    let rev: Vec<Point> = pts.iter().rev().copied().collect();
                    heads.extend(geom::head_parts(&rev, tip, toward, cx, h));
                }
            }
            prims.push(Prim { path: line, paint: Paint::Stroke(outline_pen), color: stroke_color });
            // Heads are solid (dotted arrows get finer dots on their head lines).
            let solid_pen = pen(if st.stroke_style == StrokeStyle::Solid { sw } else { sw + 0.5 });
            let line_pen = match st.stroke_style {
                StrokeStyle::Dotted => pen(sw + 0.5).with_dashes(0.0, [1.5, 6.0 + (sw - 1.0) - 1.0]),
                _ => solid_pen.clone(),
            };
            // Hollow heads are filled with the canvas, as Excalidraw fills them with its background.
            let canvas = color(HEAD_HOLLOW, st.opacity);
            let head_options = |max_roughness: f64| {
                let mut ho = rough::with_roughness(o.clone(), st.roughness().min(max_roughness).min(o.roughness.unwrap_or(1.0) as f64));
                ho.disable_multi_stroke = Some(true);
                ho.preserve_vertices = Some(true);
                ho
            };
            for part in heads {
                // The outline of a filled head, as one path.
                let outline = match &part {
                    geom::HeadPart::Lines(lines) => {
                        for &[a, b] in lines {
                            if sketchy {
                                let ho = rough::with_roughness(o.clone(), st.roughness().min(1.0).min(o.roughness.unwrap_or(1.0) as f64));
                                for p in rough::line(a, b, ho) {
                                    if let Piece::Outline(path) = p {
                                        prims.push(Prim { path, paint: Paint::Stroke(line_pen.clone()), color: stroke_color });
                                    }
                                }
                            } else {
                                let mut path = BezPath::new();
                                path.move_to(a);
                                path.line_to(b);
                                prims.push(Prim { path, paint: Paint::Stroke(line_pen.clone()), color: stroke_color });
                            }
                        }
                        continue;
                    }
                    geom::HeadPart::Polygon { points, .. } if sketchy => rough_outline(rough::polygon(points, head_options(1.0))),
                    geom::HeadPart::Polygon { points, .. } => {
                        let mut p = geom::polyline(points);
                        p.close_path();
                        p
                    }
                    geom::HeadPart::Circle { center, diameter, .. } if sketchy => {
                        rough_outline(rough::circle(*center, *diameter, head_options(0.5)))
                    }
                    geom::HeadPart::Circle { center, diameter, .. } => vello::kurbo::Circle::new(*center, diameter / 2.0).to_path(0.1),
                };
                let hollow = matches!(part, geom::HeadPart::Polygon { hollow: true, .. } | geom::HeadPart::Circle { hollow: true, .. });
                prims.push(Prim { path: outline.clone(), paint: Paint::Fill, color: if hollow { canvas } else { stroke_color } });
                prims.push(Prim { path: outline, paint: Paint::Stroke(solid_pen.clone()), color: stroke_color });
            }
        }
        Kind::Sticky { text, font_size } => {
            let card = vello::kurbo::RoundedRect::from_rect(Rect::new(0.0, 0.0, w, h), geom::STICKY_RADIUS);
            // A soft shadow: two offset, faint layers under the card.
            for (dy, a) in [(1.0, 0x14u8), (3.0, 0x0c)] {
                let sh = vello::kurbo::RoundedRect::from_rect(Rect::new(0.0, dy, w, h + dy), geom::STICKY_RADIUS);
                prims.push(Prim { path: sh.to_path(0.1), paint: Paint::Fill, color: Color::from_rgba8(0, 0, 0, a) });
            }
            prims.push(Prim { path: card.to_path(0.1), paint: Paint::Fill, color: fill_color });
            text_start = Some(prims.len());
            let pad = geom::STICKY_PADDING;
            let t = text::layout_wrapped(text, *font_size, oc_model::TextAlign::Left, Some(w - 2.0 * pad));
            let mut path = t.path;
            path.apply_affine(vello::kurbo::Affine::translate((pad, pad)));
            prims.push(Prim { path, paint: Paint::Fill, color: stroke_color });
        }
        Kind::Frame { name } => {
            let r = Rect::new(0.0, 0.0, w, h).to_path(0.1);
            let grey = Color::from_rgba8(0x8a, 0x8a, 0x90, 0xff);
            prims.push(Prim { path: r, paint: Paint::Stroke(pen(1.0)), color: grey.with_alpha(0.7) });
            // The title above the top-left corner.
            let t = text::layout(name, FRAME_TITLE_SIZE, oc_model::TextAlign::Left);
            let mut path = t.path;
            path.apply_affine(vello::kurbo::Affine::translate((0.0, -t.height - 4.0)));
            prims.push(Prim { path, paint: Paint::Fill, color: grey });
        }
        Kind::Image { .. } => {
            // Shown until the picture is decoded (or when its file is missing).
            let r = Rect::new(0.0, 0.0, w, h).to_path(0.1);
            prims.push(Prim { path: r.clone(), paint: Paint::Fill, color: Color::from_rgba8(0x8a, 0x8a, 0x90, 0x30) });
            prims.push(Prim { path: r, paint: Paint::Stroke(pen(1.0)), color: Color::from_rgba8(0x8a, 0x8a, 0x90, 0x80) });
        }
        Kind::Rectangle | Kind::Ellipse | Kind::Diamond => {
            let tiny = w < 2.0 || h < 2.0;
            let round = st.corners == Corners::Round && !matches!(e.kind, Kind::Ellipse);
            let sk = spec(st.fill_style, round, false);
            let rough_pieces = |sk: &rough::Spec| match e.kind {
                Kind::Rectangle if round => rough::path(&geom::round_rect(w, h), rough::options(sk, true)),
                Kind::Rectangle => rough::rectangle(w, h, rough::options(sk, false)),
                Kind::Ellipse => rough::ellipse(w, h, rough::options(sk, false)),
                _ if round => rough::path(&geom::round_diamond(e.local_rect()), rough::options(sk, true)),
                _ => rough::polygon(&geom::diamond_points(w, h), rough::options(sk, false)),
            };
            if st.look == Look::Sketchy && !tiny {
                push_rough(&mut prims, rough_pieces(&sk), &outline_pen, sw, stroke_color, fill_color);
            } else {
                let outline = geom::outline(e);
                // Dashes restart on every side, as on Excalidraw's Rough.js sub-paths.
                let stroked = if st.stroke_style != StrokeStyle::Solid && !tiny {
                    let clean = rough::Spec { drawn_roughness: 0.0, fill: FillStyle::None, ..sk };
                    rough_pieces(&clean)
                        .into_iter()
                        .find_map(|p| if let Piece::Outline(p) = p { Some(p) } else { None })
                        .unwrap_or_else(|| outline.clone())
                } else {
                    outline.clone()
                };
                match st.fill_style {
                    FillStyle::None => {}
                    FillStyle::Solid => prims.push(Prim { path: outline.clone(), paint: Paint::Fill, color: fill_color }),
                    FillStyle::Hachure | FillStyle::CrossHatch if !tiny => {
                        // Excalidraw's hatching at roughness 0: straight lines 4 × the stroke apart.
                        let clean = rough::Spec { drawn_roughness: 0.0, ..sk };
                        for p in rough_pieces(&clean) {
                            if let Piece::Sketch(path) = p {
                                prims.push(Prim { path, paint: Paint::Stroke(pen(sw / 2.0)), color: fill_color });
                            }
                        }
                    }
                    FillStyle::Hachure | FillStyle::CrossHatch => {}
                }
                prims.push(Prim { path: stroked, paint: Paint::Stroke(outline_pen), color: stroke_color });
            }
        }
    }
    Built { prims, text_start }
}

fn push_rough(prims: &mut Vec<Prim>, pieces: Vec<Piece>, outline: &Stroke, sw: f64, stroke: Color, fill: Color) {
    // Fill first, outline on top.
    let mut outlines = Vec::new();
    for p in pieces {
        match p {
            Piece::Area(path) => prims.push(Prim { path, paint: Paint::Fill, color: fill }),
            Piece::Sketch(path) => prims.push(Prim { path, paint: Paint::Stroke(pen(sw / 2.0)), color: fill }),
            Piece::Outline(path) => outlines.push(Prim { path, paint: Paint::Stroke(outline.clone()), color: stroke }),
        }
    }
    prims.extend(outlines);
}

/// Parallel lines `gap` apart at `angle_deg`, clipped to the inside of a closed `outline`.
pub fn hatch(outline: &BezPath, angle_deg: f64, gap: f64) -> BezPath {
    // Rotate the outline so the hatch lines are horizontal, scan, rotate back.
    let rot = vello::kurbo::Affine::rotate(angle_deg.to_radians());
    let inv = rot.inverse();
    let mut edges: Vec<(Point, Point)> = Vec::new();
    let mut start = Point::ZERO;
    let mut last = Point::ZERO;
    let push_edge = |a: Point, b: Point, edges: &mut Vec<(Point, Point)>| edges.push((inv * a, inv * b));
    vello::kurbo::flatten(outline, 0.25, |el| match el {
        PathEl::MoveTo(p) => {
            start = p;
            last = p;
        }
        PathEl::LineTo(p) => {
            push_edge(last, p, &mut edges);
            last = p;
        }
        PathEl::ClosePath => {
            push_edge(last, start, &mut edges);
            last = start;
        }
        _ => {}
    });
    // Edges parallel to the scan lines never cross one.
    edges.retain(|(a, b)| (a.y - b.y).abs() > 1e-9);
    let bounds = inv.transform_rect_bbox(outline.bounding_box());
    let mut out = BezPath::new();
    let mut y = bounds.y0 + gap / 2.0;
    let mut xs = Vec::new();
    while y < bounds.y1 {
        xs.clear();
        for (a, b) in &edges {
            let (lo, hi) = if a.y < b.y { (a, b) } else { (b, a) };
            if y >= lo.y && y < hi.y {
                let t = (y - lo.y) / (hi.y - lo.y);
                xs.push(Line::new(*lo, *hi).eval(t).x);
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.chunks_exact(2) {
            out.move_to(rot * Point::new(pair[0], y));
            out.line_to(rot * Point::new(pair[1], y));
        }
        y += gap;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_model::{Arrowhead, Style, TextAlign};

    fn el(kind: Kind, style: Style) -> Element {
        Element::new(kind, Rect::new(0.0, 0.0, 120.0, 80.0), style, "a0".into())
    }

    #[test]
    fn every_kind_and_style_builds() {
        let kinds = [
            Kind::Rectangle,
            Kind::Ellipse,
            Kind::Diamond,
            Kind::Line { points: vec![[0.0, 0.0], [120.0, 80.0]] },
            Kind::Arrow { points: vec![[0.0, 0.0], [120.0, 80.0]] },
            // An elbow route.
            Kind::Arrow { points: vec![[0.0, 0.0], [60.0, 0.0], [60.0, 80.0], [120.0, 80.0]] },
            Kind::Freedraw { points: vec![[0.0, 0.0, 0.5], [40.0, 30.0, 0.5], [120.0, 80.0, 0.5]], simulate_pressure: true },
            Kind::Text { text: "Hello\nworld".into(), font_size: 20.0, align: TextAlign::Center, wrap: None, valign: Default::default() },
        ];
        for look in [Look::Clean, Look::Sketchy] {
            for fill_style in [FillStyle::None, FillStyle::Hachure, FillStyle::CrossHatch, FillStyle::Solid] {
                for (stroke_style, corners) in [
                    (StrokeStyle::Solid, Corners::Round),
                    (StrokeStyle::Dashed, Corners::Sharp),
                    (StrokeStyle::Dotted, Corners::Round),
                ] {
                    for k in &kinds {
                        let style = Style { look, fill_style, stroke_style, corners, ..Style::default() };
                        let b = build(&el(k.clone(), style));
                        assert!(!b.prims.is_empty(), "{k:?} {look:?} {fill_style:?}");
                    }
                }
            }
        }
    }

    fn head_points(parts: &[geom::HeadPart]) -> Vec<Point> {
        parts
            .iter()
            .flat_map(|p| match p {
                geom::HeadPart::Lines(l) => l.iter().flatten().copied().collect(),
                geom::HeadPart::Polygon { points, .. } => points.clone(),
                geom::HeadPart::Circle { center, .. } => vec![*center],
            })
            .collect()
    }

    #[test]
    fn elbow_arrowhead_follows_the_last_segment() {
        let pts = [Point::new(0.0, 0.0), Point::new(60.0, 0.0), Point::new(60.0, 80.0), Point::new(120.0, 80.0)];
        let heads = geom::arrowheads(&pts, 2.0, None, Some(Arrowhead::Arrow));
        // Both barbs sit behind the tip on the last (horizontal) segment's side.
        for p in head_points(&heads[0]) {
            assert!(p.x <= 120.01 && p.x > 90.0, "{p:?}");
        }
    }

    #[test]
    fn both_heads_draw_a_head_at_each_end() {
        let elbow = Kind::Arrow { points: vec![[0.0, 0.0], [60.0, 0.0], [60.0, 80.0], [120.0, 80.0]] };
        let start = Some(Arrowhead::Arrow);
        for look in [Look::Clean, Look::Sketchy] {
            let one = build(&el(elbow.clone(), Style { look, ..Style::default() })).prims.len();
            let two = build(&el(elbow.clone(), Style { look, start_head: start, ..Style::default() })).prims.len();
            assert!(two > one, "{look:?}: {one} -> {two}");
            // A start head alone draws as many prims as an end head alone.
            let only_start = Style { look, start_head: start, end_head: None, ..Style::default() };
            assert_eq!(build(&el(elbow.clone(), only_start)).prims.len(), one, "{look:?}");
            // A line never gets heads, even with them set.
            let line = Kind::Line { points: vec![[0.0, 0.0], [120.0, 80.0]] };
            let a = build(&el(line.clone(), Style { look, ..Style::default() })).prims.len();
            let b = build(&el(line, Style { look, start_head: start, ..Style::default() })).prims.len();
            assert_eq!(a, b);
        }
        let pts = [Point::new(0.0, 0.0), Point::new(60.0, 0.0), Point::new(60.0, 80.0), Point::new(120.0, 80.0)];
        let heads = geom::arrowheads(&pts, 2.0, start, Some(Arrowhead::Arrow));
        assert_eq!(heads.len(), 2);
        // The start head sits on the first (horizontal) segment, its tip at the first point.
        for p in head_points(&heads[1]) {
            assert!(p.x >= -0.01 && p.x < 30.0 && p.y.abs() < 10.0, "{p:?}");
        }
        assert_eq!(geom::arrowheads(&pts, 2.0, None, Some(Arrowhead::Arrow)).len(), 1);
        // Only a start head: one head, at the start.
        let only = geom::arrowheads(&pts, 2.0, start, None);
        assert_eq!(only.len(), 1);
        assert!(head_points(&only[0]).iter().all(|p| p.x < 30.0 && p.y.abs() < 10.0));
    }

    /// Every head kind draws what Excalidraw draws for it, at start and end, clean and sketchy:
    /// open heads as strokes, filled heads as a fill (stroke colour, or the canvas when hollow)
    /// under a stroke.
    #[test]
    fn every_arrowhead_kind_draws_its_parts() {
        use Arrowhead as A;
        // (kind, line strokes, filled shapes, hollow shapes)
        let kinds = [
            (A::Arrow, 2, 0, 0),
            (A::Bar, 2, 0, 0),
            (A::Circle, 0, 1, 0),
            (A::Dot, 0, 1, 0),
            (A::CircleOutline, 0, 0, 1),
            (A::Triangle, 0, 1, 0),
            (A::TriangleOutline, 0, 0, 1),
            (A::Diamond, 0, 1, 0),
            (A::DiamondOutline, 0, 0, 1),
            (A::CardinalityOne, 1, 0, 0),
            (A::CrowfootOne, 1, 0, 0),
            (A::CardinalityMany, 2, 0, 0),
            (A::CrowfootMany, 2, 0, 0),
            (A::CardinalityOneOrMany, 3, 0, 0),
            (A::CrowfootOneOrMany, 3, 0, 0),
            (A::CardinalityExactlyOne, 2, 0, 0),
            (A::CardinalityZeroOrOne, 1, 0, 1),
            (A::CardinalityZeroOrMany, 2, 0, 1),
        ];
        let arrow = Kind::Arrow { points: vec![[0.0, 0.0], [120.0, 80.0]] };
        let ink = color(oc_model::element::INK, 1.0);
        let canvas = color(HEAD_HOLLOW, 1.0);
        // Hollow heads show the canvas in either theme.
        assert_eq!(canvas, Theme::Light.canvas());
        assert_eq!(Theme::Dark.map(canvas).to_rgba8(), Theme::Dark.canvas().to_rgba8());
        for (h, lines, filled, hollow) in kinds {
            for look in [Look::Clean, Look::Sketchy] {
                for (start_head, end_head) in [(None, Some(h)), (Some(h), None), (Some(h), Some(h))] {
                    let b = build(&el(arrow.clone(), Style { look, start_head, end_head, ..Style::default() }));
                    let ends = start_head.is_some() as usize + end_head.is_some() as usize;
                    let heads = &b.prims[1..];
                    let fills = |c| heads.iter().filter(|p| matches!(p.paint, Paint::Fill) && p.color == c).count();
                    assert_eq!(fills(ink), filled * ends, "{h:?} {look:?}");
                    assert_eq!(fills(canvas), hollow * ends, "{h:?} {look:?}");
                    let strokes = heads.iter().filter(|p| matches!(p.paint, Paint::Stroke(_))).count();
                    if look == Look::Clean {
                        assert_eq!(strokes, (lines + filled + hollow) * ends, "{h:?}");
                    } else {
                        assert!(strokes >= (lines + filled + hollow) * ends, "{h:?}");
                    }
                }
            }
        }
    }

    /// Head sizes as Excalidraw's `getArrowheadSize` / `getArrowheadPoints` give them on a long arrow.
    #[test]
    fn arrowhead_kinds_have_excalidraws_sizes() {
        use Arrowhead as A;
        let pts = [Point::new(0.0, 0.0), Point::new(300.0, 0.0)];
        let parts = |h| geom::arrowheads(&pts, 2.0, None, Some(h)).remove(0);
        let tip = pts[1];
        // Triangle: 15 long, 25° sides.
        let geom::HeadPart::Polygon { points, hollow: false } = &parts(A::Triangle)[0] else { panic!() };
        assert_eq!(points[0], tip);
        assert!((points[1].distance(tip) - 15.0).abs() < 1e-9);
        assert!(((points[1].y.abs()).atan2(tip.x - points[1].x).to_degrees() - 25.0).abs() < 1e-9);
        // Diamond: 12 sides at 25°, its back corner 24 behind the tip.
        let geom::HeadPart::Polygon { points, hollow: true } = &parts(A::DiamondOutline)[0] else { panic!() };
        assert!((points[2].x - 276.0).abs() < 1e-9 && points[2].y.abs() < 1e-9);
        // Circle: centred on the tip, 15 + stroke width - 2 across.
        let geom::HeadPart::Circle { center, diameter, .. } = parts(A::Circle)[0] else { panic!() };
        assert_eq!((center, diameter), (tip, 15.0));
        // Bar: 15 to each side of the tip, square to the line.
        let geom::HeadPart::Lines(l) = &parts(A::Bar)[0] else { panic!() };
        assert!((l[0][0] - Point::new(300.0, -15.0)).hypot() < 1e-9 || (l[0][0] - Point::new(300.0, 15.0)).hypot() < 1e-9);
        // One: a bar 20 · cos 25° behind the tip.
        let geom::HeadPart::Lines(l) = &parts(A::CardinalityOne)[0] else { panic!() };
        assert!((l[0][0].x - (300.0 - 20.0 * 25f64.to_radians().cos())).abs() < 1e-9);
        // Many: a crow's foot from 15 behind the tip, opening onto the tip's sides.
        let geom::HeadPart::Lines(l) = &parts(A::CardinalityMany)[0] else { panic!() };
        assert!((l[0][1] - Point::new(285.0, 0.0)).hypot() < 1e-9 && (l[0][0].x - 300.0).abs() > 0.1);
        // Zero or many: a hollow 12 wide circle 1.5 heads back.
        let ps = parts(A::CardinalityZeroOrMany);
        let geom::HeadPart::Circle { center, diameter, hollow: true } = ps[1] else { panic!() };
        assert!((center.x - 277.5).abs() < 1e-9 && (diameter - 12.0).abs() < 1e-9);
    }

    #[test]
    fn hatch_stays_inside() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0).to_path(0.1);
        let lines = hatch(&r, -41.0, 8.0);
        let b = lines.bounding_box();
        assert!(b.x0 >= -0.01 && b.y0 >= -0.01 && b.x1 <= 100.01 && b.y1 <= 50.01, "{b:?}");
        assert!(lines.elements().len() > 10);
    }

    #[test]
    fn text_has_size_and_glyphs() {
        let t = text::layout("Hello", 20.0, TextAlign::Left);
        assert!(t.width > 30.0 && t.width < 80.0, "{}", t.width);
        assert!((t.height - 25.0).abs() < 1.0, "{}", t.height);
        assert!(t.path.elements().len() > 20);
        let two = text::layout("Hello\nthere", 20.0, TextAlign::Left);
        assert!((two.height - 50.0).abs() < 1.0, "{}", two.height);
    }
}
