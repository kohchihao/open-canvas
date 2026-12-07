//! OpenCanvas drawing.
//!
//! Each model element turns into a few [`shapes::Prim`]s (a path in the element's own frame plus
//! a fill or stroke), built once per shape change and cached by the [`render::Renderer`]. Every
//! backend draws those prims through the [`Painter`] trait: the live window uses a `vello::Scene`
//! on the GPU ([`gpu`]) and export uses `vello_cpu` ([`export`]), so what you see is what you
//! export.

pub mod export;
pub mod freehand;
pub mod gpu;
pub mod image;
pub mod painter;
pub mod render;
pub mod rough;
pub mod shapes;
pub mod svg;
pub mod text;
pub mod theme;

pub use painter::Painter;
pub use render::{DrawStats, Renderer};
pub use theme::{Theme, palette};
pub use vello::kurbo;
pub use vello::peniko;
pub use vello::peniko::Color;

use oc_model::{Element, FillStyle, Kind, Look, Style};

/// Small, fast, deterministic random numbers (SplitMix64) for seeds and benchmark scenes.
pub struct SplitMix(pub u64);

impl SplitMix {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }
}

/// `count` random rectangles spread over a square world region (benchmarks), z keys after `after`.
pub fn random_rects(count: usize, seed: u64, look: Look, after: Option<&str>) -> Vec<Element> {
    let mut rng = SplitMix(seed);
    // Keep density roughly constant: about 1 rectangle per 150x150 world units.
    let side = (count as f64).sqrt() * 150.0;
    let strokes = ["#1f1f21", "#5a63d8", "#c2600f", "#2f8a5f", "#b0417a"];
    let fills = [None, None, Some("#e9ebfb"), Some("#f6e2a4"), Some("#d4ecdd"), Some("#f4d8e6")];
    let keys = oc_model::zindex::n_keys_between(after, None, count);
    keys.into_iter()
        .map(|z| {
            let w = rng.range(30.0, 160.0);
            let h = rng.range(30.0, 160.0);
            let x = rng.range(-side / 2.0, side / 2.0);
            let y = rng.range(-side / 2.0, side / 2.0);
            let fill = fills[(rng.next_u64() % fills.len() as u64) as usize];
            let style = Style {
                stroke: strokes[(rng.next_u64() % strokes.len() as u64) as usize].into(),
                fill: fill.unwrap_or("#e9ebfb").into(),
                fill_style: if fill.is_some() { FillStyle::Solid } else { FillStyle::None },
                look,
                seed: rng.next_u64(),
                ..Style::default()
            };
            Element::new(Kind::Rectangle, kurbo::Rect::new(x, y, x + w, y + h), style, z)
        })
        .collect()
}
