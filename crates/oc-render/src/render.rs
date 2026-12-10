//! Draws a canvas: per-element prim cache, R-tree culling, and a cached world scene for views
//! that show most of a large canvas.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use oc_model::{Element, Kind, Scene as Model};
use vello::Scene;
use vello::kurbo::{Affine, Rect, Shape};

use crate::image::Bitmap;
use crate::painter::Painter;
use crate::shapes::{self, Built};
use crate::theme::Theme;

struct Entry {
    version: u32,
    nonce: u32,
    shape: u64,
    built: Arc<Built>,
}

/// A hash of everything that changes an element's prims. Position and angle don't: prims are
/// in the element's own frame, so moving or rotating a shape reuses them.
fn shape_key(e: &Element) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let f = |v: f64, h: &mut std::collections::hash_map::DefaultHasher| v.to_bits().hash(h);
    f(e.width, &mut h);
    f(e.height, &mut h);
    let s = &e.style;
    s.stroke.hash(&mut h);
    s.fill.hash(&mut h);
    (s.fill_style as u8, s.stroke_style as u8, s.look as u8).hash(&mut h);
    f(s.stroke_width, &mut h);
    f(s.opacity, &mut h);
    s.seed.hash(&mut h);
    (s.corners as u8, s.start_head, s.end_head).hash(&mut h);
    match &e.kind {
        Kind::Rectangle => 1u8.hash(&mut h),
        Kind::Ellipse => 2u8.hash(&mut h),
        Kind::Diamond => 3u8.hash(&mut h),
        Kind::Line { points } | Kind::Arrow { points } => {
            (4u8 + matches!(e.kind, Kind::Arrow { .. }) as u8).hash(&mut h);
            points.iter().for_each(|p| p.iter().for_each(|v| f(*v, &mut h)));
        }
        Kind::Freedraw { points, simulate_pressure } => {
            6u8.hash(&mut h);
            simulate_pressure.hash(&mut h);
            points.iter().for_each(|p| p.iter().for_each(|v| f(*v, &mut h)));
        }
        Kind::Text { text, font_size, align, wrap, .. } => {
            7u8.hash(&mut h);
            text.hash(&mut h);
            f(*font_size, &mut h);
            f(wrap.unwrap_or(-1.0), &mut h);
            (*align as u8).hash(&mut h);
        }
        Kind::Image { file_id } => {
            8u8.hash(&mut h);
            file_id.hash(&mut h);
        }
        Kind::Frame { name } => {
            10u8.hash(&mut h);
            name.hash(&mut h);
        }
        Kind::Sticky { text, font_size } => {
            9u8.hash(&mut h);
            text.hash(&mut h);
            f(*font_size, &mut h);
        }
    }
    h.finish()
}

/// What the last `draw_scene` did, for the HUD and benchmarks.
#[derive(Clone, Copy, Debug, Default)]
pub struct DrawStats {
    pub visible: usize,
    pub drew_world: bool,
    pub rebuilt_world: bool,
    pub built: usize,
}

#[derive(Default)]
pub struct Renderer {
    cache: HashMap<String, Entry>,
    /// Decoded pictures by file id.
    images: HashMap<String, Arc<Bitmap>>,
    /// A sticky note being typed into: its text is drawn by the text view, not here.
    pub text_hidden: Option<String>,
    world: Scene,
    world_valid: bool,
    world_theme: Theme,
    world_hidden: Vec<String>,
}

/// Up to this many visible shapes are encoded straight into the frame; more than that (and more
/// than half the canvas) appends the cached world scene instead.
pub const DIRECT_MAX: usize = 1500;

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The element's prims, rebuilt only when its shape changed.
    pub fn built(&mut self, e: &Element) -> Arc<Built> {
        if let Some(en) = self.cache.get(&e.id) {
            if en.version == e.version && en.nonce == e.version_nonce {
                return en.built.clone();
            }
        }
        let key = shape_key(e);
        if let Some(en) = self.cache.get_mut(&e.id) {
            en.version = e.version;
            en.nonce = e.version_nonce;
            if en.shape == key {
                return en.built.clone();
            }
            en.shape = key;
            en.built = Arc::new(shapes::build(e));
            return en.built.clone();
        }
        let built = Arc::new(shapes::build(e));
        self.cache.insert(e.id.clone(), Entry { version: e.version, nonce: e.version_nonce, shape: key, built: built.clone() });
        built
    }

    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    /// Call after any change to elements that are not hidden (commit, undo, load, theme).
    pub fn invalidate_world(&mut self) {
        self.world_valid = false;
    }

    /// Drops cache entries of elements that are gone or deleted.
    pub fn prune(&mut self, model: &Model) {
        self.cache.retain(|id, _| model.get(id).is_some_and(|e| !e.is_deleted));
    }

    /// Adds a decoded picture; the world scene is redrawn with it.
    pub fn set_image(&mut self, file_id: &str, bitmap: Arc<Bitmap>) {
        self.images.insert(file_id.to_string(), bitmap);
        self.world_valid = false;
    }

    pub fn has_image(&self, file_id: &str) -> bool {
        self.images.contains_key(file_id)
    }

    pub fn image(&self, file_id: &str) -> Option<Arc<Bitmap>> {
        self.images.get(file_id).cloned()
    }

    pub fn draw_element(&mut self, painter: &mut impl Painter, view: Affine, e: &Element, theme: Theme, alpha: f32) {
        if let Kind::Image { file_id } = &e.kind {
            if let Some(bmp) = self.images.get(file_id) {
                let fit = Affine::scale_non_uniform(e.width / bmp.width as f64, e.height / bmp.height as f64);
                painter.image(view * e.transform() * fit, bmp, alpha * e.style.opacity.clamp(0.0, 1.0) as f32);
                return;
            }
        }
        let b = self.built(e);
        let without_text = self.text_hidden.as_deref() == Some(e.id.as_str());
        b.draw_some(painter, view * e.transform(), theme, alpha, without_text);
    }

    /// Draws `e`, clipped to its frame when it is in one.
    pub fn draw_framed(&mut self, painter: &mut impl Painter, view: Affine, e: &Element, model: &Model, theme: Theme, alpha: f32) {
        let frame = e
            .frame_id
            .as_deref()
            .and_then(|f| model.get(f))
            .filter(|f| !f.is_deleted && matches!(f.kind, Kind::Frame { .. }));
        match frame {
            Some(f) => {
                painter.push_clip(view * f.transform(), &f.local_rect().to_path(0.1));
                self.draw_element(painter, view, e, theme, alpha);
                painter.pop_clip();
            }
            None => self.draw_element(painter, view, e, theme, alpha),
        }
    }

    /// Draws every live element in z order (export).
    pub fn draw_all(&mut self, painter: &mut impl Painter, model: &Model, view: Affine, theme: Theme) {
        for e in model.live() {
            self.draw_framed(painter, view, e, model, theme, 1.0);
        }
    }

    /// Draws the part of `model` inside `visible` (world units) into `frame` with `view`
    /// (world → device). Elements in `hidden` are changing right now (being drawn, moved or
    /// erased): they stay out of the cached world scene and are drawn on top each frame.
    /// `alpha` overrides how opaque some elements are drawn (0 skips them).
    pub fn draw_scene(
        &mut self,
        frame: &mut Scene,
        model: &Model,
        view: Affine,
        visible: Rect,
        theme: Theme,
        hidden: &HashSet<String>,
        alpha: &HashMap<String, f32>,
    ) -> DrawStats {
        let idx = model.query(visible);
        let mut stats = DrawStats { visible: idx.len(), ..Default::default() };
        let before = self.cache.len();
        let overrides = alpha;
        let alpha = |id: &str| overrides.get(id).copied().unwrap_or(1.0);
        if idx.len() <= DIRECT_MAX || idx.len() * 2 < model.len_live() {
            for i in idx {
                let e = model.at(i);
                let a = alpha(&e.id);
                if a > 0.0 {
                    self.draw_framed(frame, view, e, model, theme, a);
                }
            }
        } else {
            let mut hidden_sorted: Vec<String> = hidden.iter().cloned().collect();
            hidden_sorted.sort();
            // Shapes drawn with an alpha override are drawn per frame too.
            for id in overrides.keys() {
                if !hidden.contains(id) {
                    hidden_sorted.push(id.clone());
                }
            }
            hidden_sorted.sort();
            if !self.world_valid || self.world_theme != theme || self.world_hidden != hidden_sorted {
                let mut world = std::mem::take(&mut self.world);
                world.reset();
                for e in model.live() {
                    if hidden_sorted.binary_search(&e.id).is_err() {
                        self.draw_framed(&mut world, Affine::IDENTITY, e, model, theme, 1.0);
                    }
                }
                self.world = world;
                self.world_valid = true;
                self.world_theme = theme;
                self.world_hidden = hidden_sorted;
                stats.rebuilt_world = true;
            }
            frame.append(&self.world, Some(view));
            stats.drew_world = true;
            for id in &self.world_hidden.clone() {
                if let Some(e) = model.get(id).filter(|e| !e.is_deleted) {
                    let a = alpha(id);
                    if a > 0.0 {
                        self.draw_framed(frame, view, e, model, theme, a);
                    }
                }
            }
        }
        stats.built = self.cache.len().saturating_sub(before);
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kurbo::Rect;
    use oc_model::{Arrowhead, Corners, Style};

    /// Every style change that changes the drawing rebuilds the cached prims (Marcus, 8 Dec:
    /// switching an existing arrow between one head and two did nothing on screen).
    #[test]
    fn style_changes_rebuild_cached_prims() {
        let mut r = Renderer::new();
        let k = Kind::Arrow { points: vec![[0.0, 0.0], [120.0, 0.0]] };
        let mut a = Element::new(k, Rect::new(0.0, 0.0, 120.0, 0.0), Style::default(), "a0".into());
        let one = r.built(&a).prims.len();
        a.style.start_head = Some(Arrowhead::Arrow);
        a.touch();
        let two = r.built(&a).prims.len();
        assert!(two > one, "{one} -> {two}");
        a.style.start_head = None;
        a.touch();
        assert_eq!(r.built(&a).prims.len(), one);
        // Changing a head's kind redraws it too.
        let arrow = r.built(&a);
        a.style.end_head = Some(Arrowhead::Triangle);
        a.touch();
        assert!(!Arc::ptr_eq(&arrow, &r.built(&a)));

        let mut b = Element::new(Kind::Rectangle, Rect::new(0.0, 0.0, 100.0, 60.0), Style::default(), "a1".into());
        let round = r.built(&b);
        b.style.corners = Corners::Sharp;
        b.touch();
        assert!(!Arc::ptr_eq(&round, &r.built(&b)));
    }
}
