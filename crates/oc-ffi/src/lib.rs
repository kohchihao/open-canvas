//! The UniFFI surface the SwiftUI shell talks to.
//!
//! Build pipeline (staticlib + cdylib, `uniffi-bindgen` bin, bindings generated from the dylib)
//! adapted from OpenBoard by Igor Syrbu (MIT): https://github.com/igorsyrbu/openboard

uniffi::setup_scaffolding!();

pub mod editor;
mod session;
mod stats;

pub use editor::{Handle, Hover, Tool};
pub use session::{Align, CanvasError, CanvasSession, CanvasTitle, CornerStyle, Dash, EditorState, Fill, FrameReport, ShapeLook, TextEditInfo};
pub use stats::FrameStats;

/// Text sizes the inspector offers (Small, Medium, Large, Extra Large).
#[uniffi::export]
pub fn font_sizes() -> Vec<f64> {
    editor::FONT_SIZES.to_vec()
}

/// The bundled text font (Inter, SIL OFL 1.1), so the Swift text editor matches the canvas.
#[uniffi::export]
pub fn bundled_font() -> Vec<u8> {
    oc_render::text::INTER.to_vec()
}

/// How a stored colour looks on the canvas in the light or dark theme, as `#rrggbb`.
#[uniffi::export]
pub fn display_color(hex: String, dark: bool) -> String {
    let theme = if dark { oc_render::Theme::Dark } else { oc_render::Theme::Light };
    let c = theme.map(oc_render::shapes::color(&hex, 1.0)).to_rgba8();
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}
