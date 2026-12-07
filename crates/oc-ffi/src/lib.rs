//! The UniFFI surface the SwiftUI shell talks to.
//!
//! Build pipeline (staticlib + cdylib, `uniffi-bindgen` bin, bindings generated from the dylib)
//! adapted from OpenBoard by Igor Syrbu (MIT): https://github.com/igorsyrbu/openboard

uniffi::setup_scaffolding!();

pub mod editor;
pub mod excalidraw;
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

/// A PNG card picture of a stored canvas (`width`×`height` px), read from the library on the
/// calling thread: call it off the main thread. Shapes saved a moment ago may be missing until the
/// background saver writes them (well under a second).
#[uniffi::export]
pub fn canvas_thumbnail(canvas_id: String, width: u16, height: u16, dark: bool) -> Result<Vec<u8>, CanvasError> {
    let store = oc_store::Store::open(&oc_store::Store::default_path()).map_err(CanvasError::Store)?;
    let elements = store.load_elements(&canvas_id).map_err(CanvasError::Store)?;
    let scene = oc_model::Scene::from_elements(elements);
    let theme = if dark { oc_render::Theme::Dark } else { oc_render::Theme::Light };
    let mut renderer = oc_render::Renderer::new();
    oc_render::export::render_thumbnail(&scene, &mut renderer, width, height, theme)
        .map(|e| e.png)
        .map_err(CanvasError::Export)
}
