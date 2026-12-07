//! Headless export with `vello_cpu`, drawing the same prims as the live view.

use oc_model::Scene as Model;
use vello::kurbo::{Affine, Rect};
use vello_cpu::{Pixmap, RasterizerSettings, RenderContext, RenderMode, RenderSettings, Resources};

use crate::render::Renderer;
use crate::theme::Theme;

pub struct Exported {
    pub width: u16,
    pub height: u16,
    pub png: Vec<u8>,
}

/// Renders the whole canvas (plus `padding` world units on each side) at `scale` pixels per
/// world unit, on the theme's canvas colour (no dot grid). The size is capped at 8192 px per side.
pub fn render_png(model: &Model, renderer: &mut Renderer, scale: f64, padding: f64, theme: Theme) -> Result<Exported, String> {
    render_png_with(model, renderer, scale, padding, theme, true)
}

/// As `render_png`, on a transparent background when `background` is false.
pub fn render_png_with(model: &Model, renderer: &mut Renderer, scale: f64, padding: f64, theme: Theme, background: bool) -> Result<Exported, String> {
    let bounds = model.bounds().unwrap_or(Rect::new(0.0, 0.0, 100.0, 100.0)).inflate(padding, padding);
    render_png_rect(model, renderer, scale, bounds, theme, background)
}

/// Renders the world rectangle `bounds` of `model` (a frame's export).
pub fn render_png_rect(model: &Model, renderer: &mut Renderer, scale: f64, bounds: Rect, theme: Theme, background: bool) -> Result<Exported, String> {
    let max_side = 8192.0;
    let scale = scale.min(max_side / bounds.width()).min(max_side / bounds.height());
    let width = (bounds.width() * scale).ceil().max(1.0) as u16;
    let height = (bounds.height() * scale).ceil().max(1.0) as u16;
    let transform = Affine::scale(scale) * Affine::translate((-bounds.x0, -bounds.y0));

    let mut ctx = RenderContext::new_with(width, height, RenderSettings::default());
    if background {
        ctx.set_paint(theme.canvas());
        ctx.fill_rect(&Rect::new(0.0, 0.0, width as f64, height as f64));
    }
    renderer.draw_all(&mut ctx, model, transform, theme);
    ctx.flush();

    let mut pixmap = Pixmap::new(width, height);
    let mut resources = Resources::new();
    ctx.render_with(
        &mut pixmap,
        &mut resources,
        RasterizerSettings { render_mode: RenderMode::OptimizeSpeed, ..Default::default() },
    );
    let png = pixmap.into_png().map_err(|e| format!("png: {e}"))?;
    Ok(Exported { width, height, png })
}

/// A `width`×`height` px picture of the whole canvas for a card: the shapes fitted inside with a
/// small margin, never enlarged past 1:1, centred on the theme's canvas colour.
pub fn render_thumbnail(model: &Model, renderer: &mut Renderer, width: u16, height: u16, theme: Theme) -> Result<Exported, String> {
    let (w, h) = (width.max(1) as f64, height.max(1) as f64);
    let mut ctx = RenderContext::new_with(width.max(1), height.max(1), RenderSettings::default());
    ctx.set_paint(theme.canvas());
    ctx.fill_rect(&Rect::new(0.0, 0.0, w, h));
    if let Some(b) = model.bounds() {
        let margin = 0.08 * w.min(h);
        let scale = ((w - 2.0 * margin) / b.width().max(1.0)).min((h - 2.0 * margin) / b.height().max(1.0)).min(1.0);
        let c = b.center();
        let transform = Affine::translate((w / 2.0, h / 2.0)) * Affine::scale(scale) * Affine::translate((-c.x, -c.y));
        renderer.draw_all(&mut ctx, model, transform, theme);
    }
    ctx.flush();
    let mut pixmap = Pixmap::new(width.max(1), height.max(1));
    let mut resources = Resources::new();
    ctx.render_with(&mut pixmap, &mut resources, RasterizerSettings { render_mode: RenderMode::OptimizeSpeed, ..Default::default() });
    let png = pixmap.into_png().map_err(|e| format!("png: {e}"))?;
    Ok(Exported { width: width.max(1), height: height.max(1), png })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Bitmap;
    use oc_model::{Element, Kind, Style};

    #[test]
    fn images_export_with_their_pixels() {
        let mut e = Element::new(Kind::Image { file_id: "red".into() }, Rect::new(0.0, 0.0, 40.0, 20.0), Style::default(), "a0".into());
        e.style.opacity = 1.0;
        let model = Model::from_elements(vec![e]);
        let mut r = Renderer::new();
        // Without its picture an image draws a placeholder.
        let out = render_png_with(&model, &mut r, 1.0, 0.0, Theme::Light, false).unwrap();
        let p = Pixmap::from_png(std::io::Cursor::new(out.png)).unwrap();
        assert!(p.sample(20, 10).r < 200);
        r.set_image("red", Bitmap::new([255, 0, 0, 255].repeat(4), 2, 2).unwrap());
        let out = render_png_with(&model, &mut r, 1.0, 0.0, Theme::Light, false).unwrap();
        let p = Pixmap::from_png(std::io::Cursor::new(out.png)).unwrap();
        let c = p.sample(20, 10);
        assert!(c.r > 240 && c.g < 10 && c.a > 240, "{c:?}");
    }
}

