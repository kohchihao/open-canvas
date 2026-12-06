//! Headless export with `vello_cpu`, drawing the same prims as the live view.

use vello::kurbo::{Affine, Rect};
use vello::peniko::Color;
use vello_cpu::{Pixmap, RenderContext, RenderMode, RenderSettings, RasterizerSettings, Resources};

use crate::doc::Document;

pub struct Exported {
    pub width: u16,
    pub height: u16,
    pub png: Vec<u8>,
}

/// Renders the whole document (plus `padding` world units on each side) at `scale` pixels per
/// world unit, on `background`. The size is capped at 8192 px per side.
pub fn render_png(doc: &Document, scale: f64, padding: f64, background: Color) -> Result<Exported, String> {
    let bounds = doc.bounds().unwrap_or(Rect::new(0.0, 0.0, 100.0, 100.0)).inflate(padding, padding);
    let max_side = 8192.0;
    let scale = scale.min(max_side / bounds.width()).min(max_side / bounds.height());
    let width = (bounds.width() * scale).ceil().max(1.0) as u16;
    let height = (bounds.height() * scale).ceil().max(1.0) as u16;
    let transform = Affine::scale(scale) * Affine::translate((-bounds.x0, -bounds.y0));

    let mut ctx = RenderContext::new_with(width, height, RenderSettings::default());
    ctx.set_paint(background);
    ctx.fill_rect(&Rect::new(0.0, 0.0, width as f64, height as f64));
    doc.draw(&mut ctx, transform, None);
    ctx.flush();

    let mut pixmap = Pixmap::new(width, height);
    let mut resources = Resources::new();
    ctx.render_with(
        &mut pixmap,
        &mut resources,
        RasterizerSettings {
            render_mode: RenderMode::OptimizeSpeed,
            ..Default::default()
        },
    );
    let png = pixmap.into_png().map_err(|e| format!("png: {e}"))?;
    Ok(Exported { width, height, png })
}
