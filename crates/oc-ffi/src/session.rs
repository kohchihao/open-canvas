//! One open canvas: document, view transform, tool state and the GPU surface.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use oc_render::gpu::GpuCanvas;
use oc_render::kurbo::{Affine, Point, Rect, Vec2};
use oc_render::{Color, Document, Element, Shape, SplitMix, StrokePoint};
use vello::Scene;

use crate::stats::{FrameStats, Recorder};

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Rectangle,
    Pen,
    Hand,
}

#[derive(uniffi::Error, thiserror::Error, Debug)]
pub enum CanvasError {
    #[error("surface: {0}")]
    Surface(String),
    #[error("export: {0}")]
    Export(String),
}

/// What one `render` call did.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct FrameReport {
    pub rendered: bool,
    /// render() time excluding drawable acquire and GPU wait, ms.
    pub cpu_ms: f64,
    pub acquire_ms: f64,
    pub build_ms: f64,
    pub gpu_wait_ms: f64,
    pub error: Option<String>,
}

enum Gesture {
    None,
    Rect { start: Point, current: Point, seed: u64 },
    Pen { points: Vec<StrokePoint>, simulate: bool },
    Pan { last: Point },
}

struct State {
    doc: Document,
    /// All committed elements, encoded once in world coordinates.
    world: Scene,
    world_dirty: bool,
    /// Reused per-frame scene: `world` appended under the view transform, plus the live gesture.
    frame: Scene,
    gpu: Option<GpuCanvas>,
    /// View size in points and backing scale.
    size: (f64, f64),
    scale: f64,
    /// screen point = world * zoom + pan
    pan: Vec2,
    zoom: f64,
    tool: Tool,
    gesture: Gesture,
    live: Option<Element>,
    dirty: bool,
    next_id: u64,
    rng: SplitMix,
    wait_for_gpu: bool,
    /// Timestamp (seconds, CACurrentMediaTime clock) of the oldest input not yet on screen.
    pending_input: Option<f64>,
    recorder: Recorder,
}

#[derive(uniffi::Object)]
pub struct CanvasSession {
    state: Mutex<State>,
}

const STROKE: Color = Color::from_rgb8(0x1e, 0x1e, 0x1e);
const BACKGROUND: Color = Color::WHITE;
const PEN_SIZE: f64 = 4.0;

impl CanvasSession {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while drawing must not wedge the UI: keep using the state.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    fn to_world(&self, x: f64, y: f64) -> Point {
        Point::new((x - self.pan.x) / self.zoom, (y - self.pan.y) / self.zoom)
    }

    fn view_transform(&self) -> Affine {
        Affine::scale(self.scale) * Affine::translate(self.pan) * Affine::scale(self.zoom)
    }

    fn mark_input(&mut self, timestamp: f64) {
        if self.pending_input.is_none() {
            self.pending_input = Some(timestamp);
        }
        self.dirty = true;
    }

    fn commit(&mut self, element: Element) {
        element.draw(&mut self.world, Affine::IDENTITY);
        self.doc.elements.push(element);
        self.dirty = true;
    }

    fn update_live(&mut self) {
        self.live = match &self.gesture {
            Gesture::Rect { start, current, seed } => Some(Element::new(
                0,
                Shape::Rect { rect: Rect::from_points(*start, *current), seed: *seed, fill: None },
                STROKE,
                2.0,
            )),
            Gesture::Pen { points, simulate } => Some(Element::new(
                0,
                Shape::Freehand { points: points.clone(), size: PEN_SIZE, simulate_pressure: *simulate },
                STROKE,
                PEN_SIZE,
            )),
            _ => None,
        };
    }
}

#[uniffi::export]
impl CanvasSession {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                doc: Document::default(),
                world: Scene::new(),
                world_dirty: false,
                frame: Scene::new(),
                gpu: None,
                size: (1.0, 1.0),
                scale: 2.0,
                pan: Vec2::ZERO,
                zoom: 1.0,
                tool: Tool::Pen,
                gesture: Gesture::None,
                live: None,
                dirty: true,
                next_id: 1,
                rng: SplitMix(0x0C0FFEE),
                wait_for_gpu: false,
                pending_input: None,
                recorder: Recorder::default(),
            }),
        })
    }

    /// Hands the view's `CAMetalLayer` to Rust. `layer_ptr` is the layer's address; the Swift
    /// view keeps the layer alive for the session's lifetime. Width and height are in points.
    pub fn attach_surface(&self, layer_ptr: u64, width: f64, height: f64, scale: f64) -> Result<String, CanvasError> {
        let mut s = self.lock();
        s.size = (width, height);
        s.scale = scale;
        let (pw, ph) = ((width * scale).round() as u32, (height * scale).round() as u32);
        // SAFETY: the Swift view owns the layer and outlives this session's use of it.
        let gpu = unsafe { GpuCanvas::new(layer_ptr as usize as *mut std::ffi::c_void, pw, ph) }
            .map_err(CanvasError::Surface)?;
        let name = gpu.adapter_name.clone();
        s.gpu = Some(gpu);
        s.dirty = true;
        Ok(name)
    }

    pub fn resize(&self, width: f64, height: f64, scale: f64) {
        let mut s = self.lock();
        s.size = (width, height);
        s.scale = scale;
        let (pw, ph) = ((width * scale).round() as u32, (height * scale).round() as u32);
        if let Some(gpu) = s.gpu.as_mut() {
            gpu.resize(pw, ph);
        }
        s.dirty = true;
    }

    pub fn set_tool(&self, tool: Tool) {
        self.lock().tool = tool;
    }

    pub fn tool(&self) -> Tool {
        self.lock().tool
    }

    /// Pointer input in view points (origin top left). `timestamp` is the event's time on the
    /// `CACurrentMediaTime` clock; `has_pressure` is true for tablet pens.
    pub fn pointer_down(&self, x: f64, y: f64, pressure: f32, has_pressure: bool, timestamp: f64) {
        let mut s = self.lock();
        let p = s.to_world(x, y);
        s.gesture = match s.tool {
            Tool::Rectangle => {
                let seed = s.rng.next_u64();
                Gesture::Rect { start: p, current: p, seed }
            }
            Tool::Pen => Gesture::Pen {
                points: vec![StrokePoint { x: p.x, y: p.y, pressure }],
                simulate: !has_pressure,
            },
            Tool::Hand => Gesture::Pan { last: Point::new(x, y) },
        };
        s.update_live();
        s.mark_input(timestamp);
    }

    pub fn pointer_drag(&self, x: f64, y: f64, pressure: f32, timestamp: f64) {
        let mut s = self.lock();
        let p = s.to_world(x, y);
        let mut pan_by = None;
        match &mut s.gesture {
            Gesture::Rect { current, .. } => *current = p,
            Gesture::Pen { points, .. } => points.push(StrokePoint { x: p.x, y: p.y, pressure }),
            Gesture::Pan { last } => {
                pan_by = Some(Vec2::new(x - last.x, y - last.y));
                *last = Point::new(x, y);
            }
            Gesture::None => return,
        }
        if let Some(d) = pan_by {
            s.pan += d;
            s.dirty = true;
            return;
        }
        s.update_live();
        s.mark_input(timestamp);
    }

    pub fn pointer_up(&self, x: f64, y: f64, pressure: f32, timestamp: f64) {
        self.pointer_drag(x, y, pressure, timestamp);
        let mut s = self.lock();
        let gesture = std::mem::replace(&mut s.gesture, Gesture::None);
        s.live = None;
        let id = s.next_id;
        let element = match gesture {
            Gesture::Rect { start, current, seed } => {
                let r = Rect::from_points(start, current);
                (r.width() > 2.0 && r.height() > 2.0).then(|| {
                    Element::new(id, Shape::Rect { rect: r, seed, fill: None }, STROKE, 2.0)
                })
            }
            Gesture::Pen { points, simulate } => Some(Element::new(
                id,
                Shape::Freehand { points, size: PEN_SIZE, simulate_pressure: simulate },
                STROKE,
                PEN_SIZE,
            )),
            _ => None,
        };
        if let Some(e) = element {
            s.next_id += 1;
            s.commit(e);
        }
        s.dirty = true;
    }

    /// Scroll-wheel / two-finger pan, in points.
    pub fn scroll(&self, dx: f64, dy: f64) {
        let mut s = self.lock();
        s.pan += Vec2::new(dx, dy);
        s.dirty = true;
    }

    /// Zoom by `factor` keeping the view point (x, y) fixed.
    pub fn magnify(&self, factor: f64, x: f64, y: f64) {
        let mut s = self.lock();
        let anchor = s.to_world(x, y);
        s.zoom = (s.zoom * factor).clamp(0.05, 30.0);
        s.pan = Vec2::new(x - anchor.x * s.zoom, y - anchor.y * s.zoom);
        s.dirty = true;
    }

    pub fn set_view(&self, pan_x: f64, pan_y: f64, zoom: f64) {
        let mut s = self.lock();
        s.pan = Vec2::new(pan_x, pan_y);
        s.zoom = zoom;
        s.dirty = true;
    }

    /// Fits the whole document in the view.
    pub fn zoom_to_fit(&self) {
        let mut s = self.lock();
        let Some(b) = s.doc.bounds() else { return };
        let b = b.inflate(40.0, 40.0);
        let (w, h) = s.size;
        s.zoom = (w / b.width()).min(h / b.height()).clamp(0.05, 30.0);
        s.pan = Vec2::new(
            (w - b.width() * s.zoom) / 2.0 - b.x0 * s.zoom,
            (h - b.height() * s.zoom) / 2.0 - b.y0 * s.zoom,
        );
        s.dirty = true;
    }

    /// Benchmark helper: adds `count` random rough rectangles.
    pub fn insert_random_rects(&self, count: u32) -> f64 {
        let t = Instant::now();
        let mut s = self.lock();
        let seed = s.rng.next_u64();
        let first = s.next_id;
        let elements = oc_render::random_rects(count as usize, seed, first);
        s.next_id += count as u64;
        for e in elements {
            e.draw(&mut s.world, Affine::IDENTITY);
            s.doc.elements.push(e);
        }
        s.dirty = true;
        t.elapsed().as_secs_f64() * 1e3
    }

    pub fn clear(&self) {
        let mut s = self.lock();
        s.doc.elements.clear();
        s.world_dirty = true;
        s.dirty = true;
    }

    pub fn element_count(&self) -> u64 {
        self.lock().doc.elements.len() as u64
    }

    pub fn prim_count(&self) -> u64 {
        self.lock().doc.prim_count() as u64
    }

    pub fn zoom(&self) -> f64 {
        self.lock().zoom
    }

    pub fn needs_render(&self) -> bool {
        self.lock().dirty
    }

    /// Force a redraw next frame (benchmarks).
    pub fn invalidate(&self) {
        self.lock().dirty = true;
    }

    /// When on, `render` waits for the GPU so frame times include GPU work (benchmarks only).
    pub fn set_wait_for_gpu(&self, on: bool) {
        self.lock().wait_for_gpu = on;
    }

    /// Draws a frame if anything changed. `now` and `target_timestamp` come from the display
    /// link (`CACurrentMediaTime` clock, seconds): when the callback ran and when this frame
    /// is expected on screen.
    pub fn render(&self, now: f64, target_timestamp: f64) -> FrameReport {
        let t0 = Instant::now();
        let mut s = self.lock();
        if !s.dirty || s.gpu.is_none() {
            return FrameReport::default();
        }
        let s = &mut *s;
        if s.world_dirty {
            s.world.reset();
            for e in &s.doc.elements {
                e.draw(&mut s.world, Affine::IDENTITY);
            }
            s.world_dirty = false;
        }
        let view = s.view_transform();
        s.frame.reset();
        s.frame.append(&s.world, Some(view));
        if let Some(live) = &s.live {
            live.draw(&mut s.frame, view);
        }
        let build_ms = t0.elapsed().as_secs_f64() * 1e3;
        let wait = s.wait_for_gpu;
        let result = s.gpu.as_mut().unwrap().render(&s.frame, BACKGROUND, wait);
        s.dirty = false;
        match result {
            Ok(f) => {
                let cpu_ms = t0.elapsed().as_secs_f64() * 1e3 - f.gpu_wait_ms - f.acquire_ms;
                s.recorder.frame(cpu_ms, f.acquire_ms, wait.then_some(cpu_ms + f.gpu_wait_ms), build_ms);
                if let Some(ts) = s.pending_input.take() {
                    let submitted = now + (cpu_ms + f.acquire_ms) / 1e3;
                    s.recorder.latency((submitted - ts) * 1e3, (target_timestamp.max(submitted) - ts) * 1e3);
                }
                FrameReport { rendered: true, cpu_ms, acquire_ms: f.acquire_ms, build_ms, gpu_wait_ms: f.gpu_wait_ms, error: None }
            }
            Err(e) => {
                s.dirty = true;
                FrameReport { rendered: false, build_ms, error: Some(e), ..Default::default() }
            }
        }
    }

    pub fn stats(&self) -> FrameStats {
        self.lock().recorder.summary()
    }

    pub fn reset_stats(&self) {
        self.lock().recorder = Recorder::default();
    }

    /// Exports the current document to a PNG with the CPU renderer.
    pub fn export_png(&self, path: String, scale: f64) -> Result<String, CanvasError> {
        let doc = self.lock().doc.clone();
        let t = Instant::now();
        let out = oc_render::export::render_png(&doc, scale, 20.0, BACKGROUND).map_err(CanvasError::Export)?;
        std::fs::write(&path, &out.png).map_err(|e| CanvasError::Export(e.to_string()))?;
        Ok(format!("{}x{} px in {:.0} ms", out.width, out.height, t.elapsed().as_secs_f64() * 1e3))
    }
}
