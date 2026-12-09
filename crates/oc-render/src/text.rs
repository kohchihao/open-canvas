//! Text layout with parley and the bundled Inter (SIL OFL 1.1), drawn as glyph outlines so the
//! GPU view and the CPU export share one path and text scales cleanly at any zoom.
//!
//! Colour emoji (bitmap glyphs) have no outlines and are not drawn yet.

use std::borrow::Cow;
use std::sync::{Arc, Mutex, OnceLock};

use oc_model::TextAlign;
use parley::fontique::Blob;
use parley::{Alignment, AlignmentOptions, FontContext, FontFamily, LayoutContext, LineHeight, OverflowWrap, PositionedLayoutItem, StyleProperty};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use vello::kurbo::BezPath;

/// The bundled font. The Swift text editor registers the same file so typing matches the canvas.
pub static INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter.ttf");
pub const FAMILY: &str = "Inter";
/// Line height as a multiple of the font size (the Swift editor uses the same).
pub const LINE_HEIGHT: f64 = 1.25;

struct Engine {
    fonts: FontContext,
    layouts: LayoutContext<()>,
}

fn engine() -> &'static Mutex<Engine> {
    static ENGINE: OnceLock<Mutex<Engine>> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut fonts = FontContext::new();
        fonts.collection.register_fonts(Blob::new(Arc::new(INTER)), None);
        Mutex::new(Engine { fonts, layouts: LayoutContext::new() })
    })
}

#[derive(Clone, Debug, Default)]
pub struct TextLayout {
    /// Glyph outlines, top-left of the text box at (0, 0), y down.
    pub path: BezPath,
    pub width: f64,
    pub height: f64,
}

struct Pen<'a> {
    path: &'a mut BezPath,
    x: f64,
    y: f64,
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to((self.x + x as f64, self.y - y as f64));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to((self.x + x as f64, self.y - y as f64));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.path.quad_to((self.x + cx as f64, self.y - cy as f64), (self.x + x as f64, self.y - y as f64));
    }
    fn curve_to(&mut self, c0x: f32, c0y: f32, c1x: f32, c1y: f32, x: f32, y: f32) {
        self.path.curve_to(
            (self.x + c0x as f64, self.y - c0y as f64),
            (self.x + c1x as f64, self.y - c1y as f64),
            (self.x + x as f64, self.y - y as f64),
        );
    }
    fn close(&mut self) {
        self.path.close_path();
    }
}

/// Lays out `text` (explicit line breaks only) and returns its outlines and size.
pub fn layout(text: &str, font_size: f64, align: TextAlign) -> TextLayout {
    layout_wrapped(text, font_size, align, None)
}

/// As `layout`, also breaking lines at `max_width` when given.
pub fn layout_wrapped(text: &str, font_size: f64, align: TextAlign, max_width: Option<f64>) -> TextLayout {
    let mut guard = engine().lock().unwrap_or_else(|e| e.into_inner());
    let Engine { fonts, layouts } = &mut *guard;
    let mut builder = layouts.ranged_builder(fonts, text, 1.0, false);
    builder.push_default(StyleProperty::FontFamily(FontFamily::Source(Cow::Borrowed("Inter, system-ui, sans-serif"))));
    builder.push_default(StyleProperty::FontSize(font_size as f32));
    builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(LINE_HEIGHT as f32)));
    // A word wider than the wrap width breaks inside it rather than sticking out (as in Excalidraw).
    if max_width.is_some() {
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
    }
    let mut layout = builder.build(text);
    // Alignment is applied while breaking lines, relative to the longest line.
    let alignment = match align {
        TextAlign::Left => Alignment::Left,
        TextAlign::Center => Alignment::Center,
        TextAlign::Right => Alignment::Right,
    };
    layout.set_alignment(alignment, AlignmentOptions::default());
    layout.break_all_lines(max_width.map(|w| w.max(1.0) as f32));

    let mut path = BezPath::new();
    for line in layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(run) = item else { continue };
            let font = run.run().font();
            let Ok(font_ref) = FontRef::from_index(font.data.as_ref(), font.index) else { continue };
            let outlines = font_ref.outline_glyphs();
            let size = Size::new(run.run().font_size());
            for g in run.positioned_glyphs() {
                let Some(glyph) = outlines.get(GlyphId::new(g.id)) else { continue };
                let mut pen = Pen { path: &mut path, x: g.x as f64, y: g.y as f64 };
                let _ = glyph.draw(DrawSettings::unhinted(size, LocationRef::default()), &mut pen);
            }
        }
    }
    let line_height = font_size * LINE_HEIGHT;
    // A wrapped line's trailing space hangs past the wrap width and isn't part of the box.
    let width = (if max_width.is_some() { layout.width() } else { layout.full_width() } as f64).max(1.0);
    // With a wrap width parley aligns lines within it; the box is the longest line's width.
    if let Some(w) = max_width {
        let spare = (w.max(1.0) - width).max(0.0);
        let shift = match align {
            TextAlign::Left => 0.0,
            TextAlign::Center => spare / 2.0,
            TextAlign::Right => spare,
        };
        if shift > 0.0 {
            path.apply_affine(vello::kurbo::Affine::translate((-shift, 0.0)));
        }
    }
    TextLayout {
        path,
        width,
        height: (layout.height() as f64).max(line_height),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use vello::kurbo::Shape;

    #[test]
    fn wrapped_centred_text_stays_in_its_box() {
        for w in [None, Some(120.0), Some(400.0)] {
            let l = layout_wrapped("oc-model: elements, undo history", 14.0, TextAlign::Center, w);
            let b = l.path.bounding_box();
            assert!(b.x0 > -0.5 && b.x1 < l.width + 0.5, "{w:?}: {b:?} in {}", l.width);
            if let Some(w) = w {
                assert!(l.width <= w + 0.5);
            }
        }
        assert!(layout_wrapped("oc-model: elements, undo history", 14.0, TextAlign::Center, Some(120.0)).height > 40.0);
    }

    #[test]
    fn a_word_wider_than_the_wrap_breaks_inside_it() {
        for w in [30.0, 60.0, 140.0] {
            let l = layout_wrapped("Supercalifragilisticexpialidocious enough", 14.0, TextAlign::Center, Some(w));
            assert!(l.width <= w + 0.5, "{w}: {}", l.width);
            assert!(l.path.bounding_box().x1 <= w + 0.5);
        }
    }
}
