//! The UniFFI surface the SwiftUI shell talks to.
//!
//! Build pipeline (staticlib + cdylib, `uniffi-bindgen` bin, bindings generated from the dylib)
//! adapted from OpenBoard by Igor Syrbu (MIT): https://github.com/igorsyrbu/openboard

uniffi::setup_scaffolding!();

mod session;
mod stats;

pub use session::{CanvasError, CanvasSession, FrameReport, Tool};
pub use stats::FrameStats;

/// Writes a benchmark scene to a PNG with the CPU renderer. Used by the headless export check.
#[uniffi::export]
pub fn export_random_scene_png(count: u32, path: String) -> Result<String, CanvasError> {
    let doc = oc_render::Document {
        elements: oc_render::random_rects(count as usize, 42, 1),
    };
    let out = oc_render::export::render_png(&doc, 1.0, 20.0, oc_render::Color::WHITE)
        .map_err(CanvasError::Export)?;
    std::fs::write(&path, &out.png).map_err(|e| CanvasError::Export(e.to_string()))?;
    Ok(format!("{}x{} px", out.width, out.height))
}
