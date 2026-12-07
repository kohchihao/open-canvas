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


// MARK: Text inside PNGs (the scene rides along so the picture reopens editable)

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// The chunks of a PNG as (type, data).
fn chunks(png: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    if png.len() < 8 || &png[..8] != SIGNATURE {
        return None;
    }
    let mut out = Vec::new();
    let mut i = 8;
    while i + 12 <= png.len() {
        let len = u32::from_be_bytes(png[i..i + 4].try_into().ok()?) as usize;
        let ty: [u8; 4] = png[i + 4..i + 8].try_into().ok()?;
        let data = png.get(i + 8..i + 8 + len)?;
        out.push((ty, data));
        i += 12 + len;
        if &ty == b"IEND" {
            break;
        }
    }
    Some(out)
}

/// `png` with an uncompressed iTXt chunk `keyword` = `text` after its header.
pub fn embed_text(png: &[u8], keyword: &str, text: &str) -> Vec<u8> {
    let Some(list) = chunks(png) else { return png.to_vec() };
    let mut data = Vec::with_capacity(keyword.len() + text.len() + 5);
    data.extend_from_slice(keyword.as_bytes());
    // NUL, not compressed, method 0, empty language tag, empty translated keyword.
    data.extend_from_slice(&[0, 0, 0, 0, 0]);
    data.extend_from_slice(text.as_bytes());
    let mut out = Vec::with_capacity(png.len() + data.len() + 12);
    out.extend_from_slice(SIGNATURE);
    let mut put = |ty: &[u8], d: &[u8]| {
        out.extend_from_slice(&(d.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(ty);
        out.extend_from_slice(d);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    };
    for (ty, d) in list {
        put(&ty, d);
        if &ty == b"IHDR" {
            put(b"iTXt", &data);
        }
    }
    out
}

/// `png` with a tEXt chunk `keyword` = `text` (Latin-1 bytes) before its end, where Excalidraw
/// puts and looks for its scene.
pub fn embed_latin1_text(png: &[u8], keyword: &str, text: &[u8]) -> Vec<u8> {
    let Some(list) = chunks(png) else { return png.to_vec() };
    let mut data = keyword.as_bytes().to_vec();
    data.push(0);
    data.extend_from_slice(text);
    let mut out = Vec::with_capacity(png.len() + data.len() + 12);
    out.extend_from_slice(SIGNATURE);
    let mut put = |ty: &[u8], d: &[u8]| {
        out.extend_from_slice(&(d.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(ty);
        out.extend_from_slice(d);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    };
    for (ty, d) in list {
        if &ty == b"IEND" {
            put(b"tEXt", &data);
        }
        put(&ty, d);
    }
    out
}

/// The text of the first uncompressed iTXt (or tEXt) chunk named `keyword`.
pub fn read_text(png: &[u8], keyword: &str) -> Option<String> {
    for (ty, d) in chunks(png)? {
        let nul = d.iter().position(|&b| b == 0)?;
        if &d[..nul] != keyword.as_bytes() {
            continue;
        }
        let rest = &d[nul + 1..];
        match &ty {
            // tEXt is Latin-1.
            b"tEXt" => return Some(rest.iter().map(|&b| b as char).collect()),
            b"iTXt" if rest.len() >= 2 && rest[0] == 0 => {
                // Skip the method byte, the language tag and the translated keyword.
                let r = &rest[2..];
                let a = r.iter().position(|&b| b == 0)?;
                let r = &r[a + 1..];
                let b = r.iter().position(|&b| b == 0)?;
                return String::from_utf8(r[b + 1..].to_vec()).ok();
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod png_text_tests {
    use super::*;

    #[test]
    fn text_rides_inside_a_png() {
        let model = Model::default();
        let mut r = Renderer::new();
        let png = render_png(&model, &mut r, 1.0, 0.0, Theme::Light).unwrap().png;
        let with = embed_text(&png, "application/vnd.opencanvas+json", "{\"a\":\"é\"}");
        assert_eq!(read_text(&with, "application/vnd.opencanvas+json").as_deref(), Some("{\"a\":\"é\"}"));
        assert!(read_text(&png, "application/vnd.opencanvas+json").is_none());
        assert!(read_text(&with, "other").is_none());
        // Still a PNG that decodes the same.
        assert_eq!(chunks(&with).unwrap().len(), chunks(&png).unwrap().len() + 1);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }
}
