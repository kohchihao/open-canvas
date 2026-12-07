//! SVG export: a `Painter` that writes SVG elements, so the file shows exactly what the canvas and
//! the PNG export draw (clean and sketchy shapes, text as glyph outlines, clipped frames). Pictures
//! are embedded as data URLs of their original files.

use std::collections::HashMap;
use std::fmt::Write;

use oc_model::Scene as Model;
use vello::kurbo::{Affine, BezPath, Cap, Join, Rect, Stroke};
use vello::peniko::Color;

use crate::image::Bitmap;
use crate::painter::Painter;
use crate::render::Renderer;
use crate::theme::Theme;

pub struct SvgPainter {
    body: String,
    defs: String,
    clips: usize,
    /// Data URLs by the address of the decoded picture they belong to.
    images: HashMap<usize, String>,
}

fn matrix(t: Affine) -> String {
    let c = t.as_coeffs();
    format!("matrix({} {} {} {} {} {})", n(c[0]), n(c[1]), n(c[2]), n(c[3]), n(c[4]), n(c[5]))
}

/// A short decimal (SVG files stay small).
fn n(v: f64) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn paint(c: Color) -> (String, Option<String>) {
    let r = c.to_rgba8();
    let hex = format!("#{:02x}{:02x}{:02x}", r.r, r.g, r.b);
    (hex, (r.a < 255).then(|| n(r.a as f64 / 255.0)))
}

fn path_d(path: &BezPath) -> String {
    let mut d = String::new();
    for el in path.elements() {
        use vello::kurbo::PathEl::*;
        match el {
            MoveTo(p) => write!(d, "M{} {}", n(p.x), n(p.y)),
            LineTo(p) => write!(d, "L{} {}", n(p.x), n(p.y)),
            QuadTo(a, p) => write!(d, "Q{} {} {} {}", n(a.x), n(a.y), n(p.x), n(p.y)),
            CurveTo(a, b, p) => write!(d, "C{} {} {} {} {} {}", n(a.x), n(a.y), n(b.x), n(b.y), n(p.x), n(p.y)),
            ClosePath => write!(d, "Z"),
        }
        .ok();
    }
    d
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

impl SvgPainter {
    pub fn new(images: HashMap<usize, String>) -> Self {
        Self { body: String::new(), defs: String::new(), clips: 0, images }
    }

    /// The key `images` uses for a picture.
    pub fn key(bitmap: &Bitmap) -> usize {
        bitmap as *const Bitmap as usize
    }
}

impl Painter for SvgPainter {
    fn fill(&mut self, transform: Affine, path: &BezPath, color: Color) {
        let (hex, alpha) = paint(color);
        let op = alpha.map(|a| format!(" fill-opacity=\"{a}\"")).unwrap_or_default();
        writeln!(self.body, "<path transform=\"{}\" d=\"{}\" fill=\"{hex}\"{op}/>", matrix(transform), path_d(path)).ok();
    }

    fn stroke(&mut self, transform: Affine, path: &BezPath, stroke: &Stroke, color: Color) {
        let (hex, alpha) = paint(color);
        let mut attrs = format!(" stroke=\"{hex}\" stroke-width=\"{}\"", n(stroke.width));
        if let Some(a) = alpha {
            write!(attrs, " stroke-opacity=\"{a}\"").ok();
        }
        let cap = match stroke.start_cap {
            Cap::Round => "round",
            Cap::Square => "square",
            Cap::Butt => "butt",
        };
        let join = match stroke.join {
            Join::Round => "round",
            Join::Bevel => "bevel",
            Join::Miter => "miter",
        };
        write!(attrs, " stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"").ok();
        if !stroke.dash_pattern.is_empty() {
            let dash: Vec<String> = stroke.dash_pattern.iter().map(|d| n(*d)).collect();
            write!(attrs, " stroke-dasharray=\"{}\"", dash.join(" ")).ok();
            if stroke.dash_offset != 0.0 {
                write!(attrs, " stroke-dashoffset=\"{}\"", n(stroke.dash_offset)).ok();
            }
        }
        writeln!(self.body, "<path transform=\"{}\" d=\"{}\" fill=\"none\"{attrs}/>", matrix(transform), path_d(path)).ok();
    }

    fn image(&mut self, transform: Affine, image: &Bitmap, alpha: f32) {
        let Some(href) = self.images.get(&Self::key(image)) else { return };
        let op = if alpha < 1.0 { format!(" opacity=\"{}\"", n(alpha as f64)) } else { String::new() };
        writeln!(
            self.body,
            "<image transform=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" href=\"{}\"{op}/>",
            matrix(transform),
            image.width,
            image.height,
            escape(href)
        )
        .ok();
    }

    fn push_clip(&mut self, transform: Affine, path: &BezPath) {
        self.clips += 1;
        let id = format!("clip{}", self.clips);
        writeln!(self.defs, "<clipPath id=\"{id}\"><path transform=\"{}\" d=\"{}\"/></clipPath>", matrix(transform), path_d(path)).ok();
        writeln!(self.body, "<g clip-path=\"url(#{id})\">").ok();
    }

    fn pop_clip(&mut self) {
        self.body.push_str("</g>\n");
    }
}

/// The world rectangle `bounds` of `model` as an SVG document, one unit per point. `images` maps
/// `SvgPainter::key` of each decoded picture to a data URL.
pub fn render_svg(model: &Model, renderer: &mut Renderer, bounds: Rect, theme: Theme, background: bool, images: HashMap<usize, String>) -> String {
    let mut p = SvgPainter::new(images);
    renderer.draw_all(&mut p, model, Affine::translate((-bounds.x0, -bounds.y0)), theme);
    let (w, h) = (n(bounds.width()), n(bounds.height()));
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n<!-- svg-source:opencanvas -->\n"
    );
    if !p.defs.is_empty() {
        write!(out, "<defs>\n{}</defs>\n", p.defs).ok();
    }
    if background {
        let (hex, _) = paint(theme.canvas());
        writeln!(out, "<rect width=\"{w}\" height=\"{h}\" fill=\"{hex}\"/>").ok();
    }
    out.push_str(&p.body);
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_model::{Element, Kind, Style};

    #[test]
    fn svg_has_the_shapes_and_clips_frames() {
        let frame = Element::new(Kind::Frame { name: "F".into() }, Rect::new(0.0, 0.0, 100.0, 100.0), Style::default(), "a0".into());
        let mut r = Element::new(Kind::Rectangle, Rect::new(10.0, 10.0, 150.0, 50.0), Style::default(), "a1".into());
        r.frame_id = Some(frame.id.clone());
        let model = Model::from_elements(vec![frame, r]);
        let svg = render_svg(&model, &mut Renderer::new(), Rect::new(0.0, 0.0, 100.0, 100.0), Theme::Light, true, HashMap::new());
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
        assert!(svg.contains("<clipPath id=\"clip1\">") && svg.contains("clip-path=\"url(#clip1)\""));
        assert!(svg.matches("<path").count() >= 3);
        assert_eq!(svg.matches("<g ").count(), svg.matches("</g>").count());
    }
}
