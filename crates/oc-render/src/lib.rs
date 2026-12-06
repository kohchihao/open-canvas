//! OpenCanvas rendering core.
//!
//! The document is a flat list of [`Element`]s. Each element turns its shape into a small list of
//! [`Prim`]s (a path plus fill or stroke) once, when it is created or changed. Every backend draws
//! those same prims through the [`Painter`] trait: the live window uses a `vello::Scene` on the
//! GPU ([`gpu`]), and export uses `vello_cpu` ([`export`]), so what you see is what you export.

pub mod doc;
pub mod export;
pub mod freehand;
pub mod gpu;
pub mod painter;
pub mod rough;

pub use doc::{Document, Element, Paint, Prim, Shape, StrokePoint};
pub use painter::Painter;
pub use vello::kurbo;
pub use vello::peniko;
pub use vello::peniko::Color;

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

/// Builds `count` random rough rectangles spread over a square world region, for benchmarks.
pub fn random_rects(count: usize, seed: u64, first_id: u64) -> Vec<Element> {
    let mut rng = SplitMix(seed);
    // Keep density roughly constant: about 1 rectangle per 150x150 world units.
    let side = (count as f64).sqrt() * 150.0;
    let palette = [
        Color::from_rgb8(0x1e, 0x1e, 0x1e),
        Color::from_rgb8(0xe0, 0x31, 0x31),
        Color::from_rgb8(0x2f, 0x9e, 0x44),
        Color::from_rgb8(0x19, 0x71, 0xc2),
        Color::from_rgb8(0xf0, 0x8c, 0x00),
    ];
    let fills = [
        None,
        None,
        Some(Color::from_rgb8(0xff, 0xc9, 0xc9)),
        Some(Color::from_rgb8(0xb2, 0xf2, 0xbb)),
        Some(Color::from_rgb8(0xa5, 0xd8, 0xff)),
    ];
    (0..count)
        .map(|i| {
            let w = rng.range(30.0, 160.0);
            let h = rng.range(30.0, 160.0);
            let x = rng.range(-side / 2.0, side / 2.0);
            let y = rng.range(-side / 2.0, side / 2.0);
            let stroke = palette[(rng.next_u64() % palette.len() as u64) as usize];
            let fill = fills[(rng.next_u64() % fills.len() as u64) as usize];
            Element::new(
                first_id + i as u64,
                Shape::Rect {
                    rect: kurbo::Rect::new(x, y, x + w, y + h),
                    seed: rng.next_u64(),
                    fill,
                },
                stroke,
                2.0,
            )
        })
        .collect()
}
