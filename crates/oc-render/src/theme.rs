//! Light and dark canvas palettes (UI mockups v0.2) and the dot grid.
//!
//! Documents store colours as picked in the light theme. In dark mode every colour is remapped
//! at draw time (light ink on a dark canvas), so a drawing looks right in both and exports in
//! whichever theme is asked for.

use vello::kurbo::{Affine, BezPath, Circle, Point, Rect, Shape};
use vello::peniko::Color;
use vello::peniko::color::{AlphaColor, Oklch, Srgb};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

pub mod palette {
    use vello::peniko::Color;
    /// Default ink for strokes and pen (light theme).
    pub const INK: Color = Color::from_rgb8(0x1f, 0x1f, 0x21);
    /// Space accent from the mockups (indigo); also the selection colour.
    pub const ACCENT: Color = Color::from_rgb8(0x5a, 0x63, 0xd8);
    pub const ORANGE: Color = Color::from_rgb8(0xc2, 0x60, 0x0f);
    pub const GREEN: Color = Color::from_rgb8(0x2f, 0x8a, 0x5f);
    pub const PINK: Color = Color::from_rgb8(0xb0, 0x41, 0x7a);
    pub const STROKES: [Color; 5] = [INK, ACCENT, ORANGE, GREEN, PINK];
    pub const TINT: Color = Color::from_rgb8(0xe9, 0xeb, 0xfb);
    pub const SAND: Color = Color::from_rgb8(0xf6, 0xe2, 0xa4);
    pub const MINT: Color = Color::from_rgb8(0xd4, 0xec, 0xdd);
    pub const ROSE: Color = Color::from_rgb8(0xf4, 0xd8, 0xe6);
    pub const FILLS: [Color; 4] = [TINT, SAND, MINT, ROSE];
}

impl Theme {
    pub fn canvas(self) -> Color {
        match self {
            Theme::Light => Color::from_rgb8(0xfb, 0xfb, 0xfc),
            Theme::Dark => Color::from_rgb8(0x1b, 0x1b, 0x1d),
        }
    }

    pub fn dot(self) -> Color {
        match self {
            Theme::Light => Color::from_rgb8(0xd9, 0xd9, 0xdf),
            Theme::Dark => Color::from_rgb8(0x34, 0x34, 0x3a),
        }
    }

    /// Maps a stored (light-theme) colour to this theme. Dark flips perceptual lightness and
    /// keeps hue and chroma: ink #1f1f21 → ~#e4e4ea, pastel fills → deep tints, mid-tone
    /// accents stay about where they were.
    pub fn map(self, c: Color) -> Color {
        match self {
            Theme::Light => c,
            Theme::Dark => {
                let [l, ch, h, a] = c.convert::<Oklch>().components;
                let l2 = (1.15 - l).clamp(0.28, 0.92);
                AlphaColor::<Oklch>::new([l2, ch * 0.85, h, a]).convert::<Srgb>()
            }
        }
    }
}

impl Theme {
    /// Like [`Theme::map`], for lines: very light colours (pastel hatching) are deepened in the
    /// light theme and very dark ones lifted in the dark theme, so thin lines stay visible.
    pub fn map_line(self, c: Color) -> Color {
        let c = self.map(c);
        let [l, ch, h, a] = c.convert::<Oklch>().components;
        let l2 = match self {
            Theme::Light => l.min(0.82),
            Theme::Dark => l.max(0.45),
        };
        if (l2 - l).abs() < 1e-4 {
            return c;
        }
        AlphaColor::<Oklch>::new([l2, ch, h, a]).convert::<Srgb>()
    }
}

/// World units between grid dots (20 pt at 100 %).
pub const GRID: f64 = 20.0;

/// Dots for the visible part of the canvas, in device pixels. `view` maps world → device,
/// `viewport` is the device-pixel rect, `zoom` the world → point scale, `scale` the backing scale.
/// Spacing doubles whenever dots would be closer than 10 pt, so the count stays bounded.
pub fn dot_grid(view: Affine, viewport: Rect, zoom: f64, scale: f64) -> BezPath {
    let mut step = GRID;
    while step * zoom < 10.0 {
        step *= 2.0;
    }
    let inv = view.inverse();
    let world = inv.transform_rect_bbox(viewport);
    let radius = 1.0 * scale;
    let mut path = BezPath::new();
    let mut y = (world.y0 / step).floor() * step;
    while y <= world.y1 {
        let mut x = (world.x0 / step).floor() * step;
        while x <= world.x1 {
            let p = view * Point::new(x, y);
            // Snap to the pixel grid so dots stay crisp while panning.
            let p = Point::new(p.x.round(), p.y.round());
            path.extend(Circle::new(p, radius).path_elements(0.25));
            x += step;
        }
        y += step;
    }
    path
}
