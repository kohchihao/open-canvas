//! One open canvas for the Swift shell: the editor, the store, the GPU surface and frame stats.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use oc_model::kurbo::{Affine, BezPath, Circle, Point, Rect, Shape as _, Vec2};
use oc_model::{FillStyle, Look, Scene, StrokeStyle};
use oc_render::gpu::GpuCanvas;
use oc_render::painter::pen;
use oc_render::{Color, Painter, Renderer, SplitMix, Theme, palette, theme};
use oc_store::{Camera as StoredCamera, Saver, Store};
use vello::Scene as VelloScene;

use crate::editor::{self, AlignTo, Editor, Frame, Handle, Hover, Order, Tool};

mod agent;
use crate::stats::{FrameStats, Recorder};

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeLook {
    Clean,
    Sketchy,
}

impl From<ShapeLook> for Look {
    fn from(l: ShapeLook) -> Self {
        match l {
            ShapeLook::Clean => Look::Clean,
            ShapeLook::Sketchy => Look::Sketchy,
        }
    }
}

impl From<Look> for ShapeLook {
    fn from(l: Look) -> Self {
        match l {
            Look::Clean => ShapeLook::Clean,
            Look::Sketchy => ShapeLook::Sketchy,
        }
    }
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerStyle {
    Sharp,
    Round,
}

impl From<CornerStyle> for oc_model::Corners {
    fn from(c: CornerStyle) -> Self {
        match c {
            CornerStyle::Sharp => oc_model::Corners::Sharp,
            CornerStyle::Round => oc_model::Corners::Round,
        }
    }
}

impl From<oc_model::Corners> for CornerStyle {
    fn from(c: oc_model::Corners) -> Self {
        match c {
            oc_model::Corners::Sharp => CornerStyle::Sharp,
            oc_model::Corners::Round => CornerStyle::Round,
        }
    }
}

/// Straight or right-angled (elbow) lines and arrows.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowKind {
    Straight,
    Elbow,
}

impl From<ArrowKind> for oc_model::ArrowType {
    fn from(a: ArrowKind) -> Self {
        match a {
            ArrowKind::Straight => oc_model::ArrowType::Straight,
            ArrowKind::Elbow => oc_model::ArrowType::Elbow,
        }
    }
}

impl From<oc_model::ArrowType> for ArrowKind {
    fn from(a: oc_model::ArrowType) -> Self {
        match a {
            oc_model::ArrowType::Straight => ArrowKind::Straight,
            oc_model::ArrowType::Elbow => ArrowKind::Elbow,
        }
    }
}

/// Where an arrow has heads: always at the end, and optionally at the start too.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrowheads {
    End,
    Both,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    None,
    Hachure,
    CrossHatch,
    Solid,
}

impl From<Fill> for FillStyle {
    fn from(f: Fill) -> Self {
        match f {
            Fill::None => FillStyle::None,
            Fill::Hachure => FillStyle::Hachure,
            Fill::CrossHatch => FillStyle::CrossHatch,
            Fill::Solid => FillStyle::Solid,
        }
    }
}

impl From<FillStyle> for Fill {
    fn from(f: FillStyle) -> Self {
        match f {
            FillStyle::None => Fill::None,
            FillStyle::Hachure => Fill::Hachure,
            FillStyle::CrossHatch => Fill::CrossHatch,
            FillStyle::Solid => Fill::Solid,
        }
    }
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dashed,
    Dotted,
}

impl From<Dash> for StrokeStyle {
    fn from(d: Dash) -> Self {
        match d {
            Dash::Solid => StrokeStyle::Solid,
            Dash::Dashed => StrokeStyle::Dashed,
            Dash::Dotted => StrokeStyle::Dotted,
        }
    }
}

impl From<StrokeStyle> for Dash {
    fn from(d: StrokeStyle) -> Self {
        match d {
            StrokeStyle::Solid => Dash::Solid,
            StrokeStyle::Dashed => Dash::Dashed,
            StrokeStyle::Dotted => Dash::Dotted,
        }
    }
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl From<oc_model::TextAlign> for Align {
    fn from(a: oc_model::TextAlign) -> Self {
        match a {
            oc_model::TextAlign::Left => Align::Left,
            oc_model::TextAlign::Center => Align::Center,
            oc_model::TextAlign::Right => Align::Right,
        }
    }
}

#[derive(uniffi::Error, thiserror::Error, Debug)]
pub enum CanvasError {
    #[error("surface: {0}")]
    Surface(String),
    #[error("export: {0}")]
    Export(String),
    #[error("store: {0}")]
    Store(String),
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
    pub visible: u64,
    pub error: Option<String>,
}

/// What a PNG export draws and how.
#[derive(uniffi::Record, Clone, Debug)]
pub struct PngOptions {
    /// Only the selected shapes (the whole canvas when nothing is selected).
    pub selection_only: bool,
    /// Pixels per point, 1–4.
    pub scale: f64,
    /// Fill with the canvas colour; transparent otherwise.
    pub background: bool,
    /// Dark-mode colours (light ink on a dark canvas).
    pub dark: bool,
    /// Put the shapes inside the PNG so it reopens editable.
    pub embed_scene: bool,
}

/// An imported Excalidraw scene, ready for `import_scene` or `insert_scene`.
#[derive(uniffi::Record, Clone, Debug)]
pub struct ConvertedScene {
    /// The `.ocanvas` document.
    pub json: String,
    pub shapes: u64,
    /// What did not come across, one line each ("2 embeddable elements").
    pub skipped: Vec<String>,
}

/// Where an SVG keeps its OpenCanvas scene (Excalidraw's markers stay free for its own copy).
const OURS_TYPE: &str = "<!-- payload-type:application/vnd.opencanvas+json -->";
const OURS_START: &str = "<!-- opencanvas-payload-start -->";
const OURS_END: &str = "<!-- opencanvas-payload-end -->";

/// What an SVG export draws and how.
#[derive(uniffi::Record, Clone, Debug)]
pub struct SvgOptions {
    pub selection_only: bool,
    pub background: bool,
    pub dark: bool,
    /// Put the shapes inside (for OpenCanvas and for Excalidraw) so it reopens editable.
    pub embed_scene: bool,
}

/// What the inspector and menus show.
#[derive(uniffi::Record, Clone, Debug)]
pub struct EditorState {
    /// Changes whenever anything below may have changed.
    pub version: u64,
    pub tool: Tool,
    pub selection_count: u64,
    /// Inspector title: the selected shape's kind ("Rectangle"), "3 Shapes", or "Canvas".
    pub title: String,
    /// The selection (or the tool) has corners to choose (rectangles, diamonds).
    pub has_corners: bool,
    pub corners: CornerStyle,
    /// The selection (or the tool) is a line or arrow (shows Arrow type).
    pub has_arrow_type: bool,
    pub arrow_type: ArrowKind,
    /// The selection (or the tool) holds an arrow (shows Arrowheads).
    pub has_arrowheads: bool,
    pub arrowheads: Arrowheads,
    /// The selection holds text (shows the text size row).
    pub has_text: bool,
    /// The selection holds a shape with an inside (shows the fill rows).
    pub has_fill: bool,
    pub stroke: String,
    pub fill: String,
    pub fill_style: Fill,
    pub stroke_width: f64,
    pub dash: Dash,
    pub opacity: f64,
    pub look: ShapeLook,
    pub font_size: f64,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    pub can_paste: bool,
    pub can_group: bool,
    pub can_ungroup: bool,
    /// Frame Selection applies (something besides frames is selected).
    pub can_frame: bool,
    /// Exactly one frame is selected (Export Frame as PNG).
    pub is_frame: bool,
    /// Object menu: Remove Frame, Align (2+ shapes or groups), Distribute (3+), Lock / Unlock.
    pub can_remove_frame: bool,
    pub can_align: bool,
    pub can_distribute: bool,
    pub all_locked: bool,
    pub shape_count: u64,
}

/// A text the Swift side should put a text view on.
#[derive(uniffi::Record, Clone, Debug)]
pub struct TextEditInfo {
    pub id: String,
    pub text: String,
    /// View points: the top left of the text box, or its centre when `centered`.
    pub x: f64,
    pub y: f64,
    pub centered: bool,
    /// Font size in view points (world size × zoom).
    pub font_size: f64,
    pub line_height: f64,
    pub align: Align,
    pub color: String,
    /// Lines wrap at this width in view points (0: they don't).
    pub wrap_width: f64,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct CanvasTitle {
    pub canvas: String,
    pub space: String,
    pub space_color: String,
    pub store_path: String,
}

struct State {
    ed: Editor,
    renderer: Renderer,
    frame: VelloScene,
    gpu: Option<GpuCanvas>,
    /// View size in points and backing scale.
    size: (f64, f64),
    scale: f64,
    theme: Theme,
    show_grid: bool,
    dirty: bool,
    rng: SplitMix,
    wait_for_gpu: bool,
    /// Timestamp (seconds, CACurrentMediaTime clock) of the oldest input not yet on screen.
    pending_input: Option<f64>,
    recorder: Recorder,
    // Persistence.
    saver: Option<Saver>,
    canvas_id: String,
    title: CanvasTitle,
    camera_saved: editor::Camera,
    camera_saved_at: Instant,
    camera_placed: bool,
    /// The camera this session placed by itself (centred, nothing moved yet): re-centred when
    /// the panels beside the canvas change.
    auto_camera: Option<editor::Camera>,
    /// Points covered by the sidebar (left) and inspector (right).
    insets: (f64, f64),
    last_visible: usize,
    /// Agents: the socket and what they changed (see session/agent.rs).
    agent: agent::AgentLog,
}

#[derive(uniffi::Object)]
pub struct CanvasSession {
    state: Mutex<State>,
}

impl CanvasSession {
    /// Whether drags snap to the grid now (for tests; the app sets it with `set_snap`).
    pub fn snaps(&self) -> bool {
        self.lock().ed.snap
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while drawing must not wedge the UI: keep using the state.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs an editor operation, then saves what it committed and schedules a redraw.
    fn edit<R>(&self, f: impl FnOnce(&mut Editor) -> R) -> R {
        let mut s = self.lock();
        let r = f(&mut s.ed);
        s.after_edit();
        r
    }

    /// What an export of the selection (or, without one, the whole canvas) draws: the shapes, a
    /// selected frame's shapes too, and the area (a lone frame's own box, else the shapes' bounds
    /// plus 20 pt).
    fn export_part(&self, selection_only: bool) -> (Vec<oc_model::Element>, Rect) {
        let s = self.lock();
        let mut sel: Vec<oc_model::Element> = s.ed.selected().into_iter().cloned().collect();
        if !selection_only || sel.is_empty() {
            let all: Vec<oc_model::Element> = s.ed.doc.scene.live().cloned().collect();
            let b = s.ed.doc.scene.bounds().unwrap_or(Rect::new(0.0, 0.0, 100.0, 100.0)).inflate(20.0, 20.0);
            return (all, b);
        }
        let lone_frame = match sel.as_slice() {
            [f] if Editor::is_frame(f) => Some(f.transform().transform_rect_bbox(f.local_rect())),
            _ => None,
        };
        let ids: Vec<String> = sel.iter().map(|e| e.id.clone()).collect();
        sel.extend(s.ed.frame_children(&ids));
        let bounds = lone_frame.unwrap_or_else(|| {
            Scene::from_elements(sel.clone()).bounds().unwrap_or(Rect::new(0.0, 0.0, 100.0, 100.0)).inflate(20.0, 20.0)
        });
        (sel, bounds)
    }

    /// `.excalidraw` JSON of `elements` with the pictures they use.
    fn excalidraw_of(&self, elements: &[oc_model::Element]) -> String {
        let store = self.store().ok();
        crate::excalidraw::export(elements, |id| store.as_ref()?.asset(id).ok().flatten())
    }

    /// `.ocanvas` JSON of `elements` with the pictures they use.
    fn scene_file(&self, elements: Vec<oc_model::Element>) -> oc_model::exchange::SceneFile {
        let store = self.store().ok();
        oc_model::exchange::SceneFile::new(elements, |id| store.as_ref()?.asset(id).ok().flatten())
    }
}

impl State {
    /// The part of the view not covered by the side panels, in points.
    fn visible(&self) -> Rect {
        let (w, h) = self.size;
        let (l, r) = self.insets;
        if w - l - r < 120.0 { Rect::new(0.0, 0.0, w, h) } else { Rect::new(l, 0.0, w - r, h) }
    }

    /// Puts the world origin in the middle of the visible area at 100 %.
    fn centre_camera(&mut self) {
        let cam = editor::Camera { pan: self.visible().center().to_vec2(), zoom: 1.0 };
        self.ed.camera = cam;
        self.auto_camera = Some(cam);
        self.dirty = true;
    }

    fn after_edit(&mut self) {
        if !self.ed.saved.is_empty() {
            let saved = std::mem::take(&mut self.ed.saved);
            if let Some(saver) = &self.saver {
                saver.save(&self.canvas_id, saved);
            }
        }
        if self.ed.scene_changed {
            self.ed.scene_changed = false;
            self.renderer.invalidate_world();
        }
        self.dirty = true;
    }

    fn mark_input(&mut self, timestamp: f64) {
        if self.pending_input.is_none() {
            self.pending_input = Some(timestamp);
        }
        self.dirty = true;
    }

    fn save_camera(&mut self, force: bool) {
        let cam = self.ed.camera;
        if cam == self.camera_saved || (!force && self.camera_saved_at.elapsed().as_secs_f64() < 0.5) {
            return;
        }
        if let Some(saver) = &self.saver {
            saver.save_camera(&self.canvas_id, StoredCamera { pan_x: cam.pan.x, pan_y: cam.pan.y, zoom: cam.zoom });
        }
        self.camera_saved = cam;
        self.camera_saved_at = Instant::now();
    }

    /// Selection frame, handles and marquee, in device pixels.
    fn draw_overlay(&mut self) {
        let scale = self.scale;
        let to_dev = Affine::scale(scale);
        // The Space accent, as in the mockup in both themes; handles are white squares.
        let accent = oc_model::element::parse_hex(&self.title.space_color)
            .map(|[r, g, b, _]| Color::from_rgb8(r, g, b))
            .unwrap_or(palette::ACCENT);
        let handle_fill = Color::WHITE;
        let cam = self.ed.camera;
        let f = &mut self.frame;
        if let Some(m) = self.ed.marquee() {
            let r = Rect::from_points(cam.to_screen(m.origin()), cam.to_screen(Point::new(m.x1, m.y1)));
            let path = r.to_path(0.1);
            Painter::fill(f, to_dev, &path, accent.with_alpha(0.08));
            Painter::stroke(f, to_dev, &path, &pen(1.0), accent.with_alpha(0.8));
        }
        if let Some(t) = self.ed.bind_hover() {
            // The shape a dragged line end will attach to.
            let mut p = BezPath::new();
            for (i, q) in oc_model::connect::outline_world(t).into_iter().enumerate() {
                let q = cam.to_screen(q);
                if i == 0 { p.move_to(q) } else { p.line_to(q) }
            }
            p.close_path();
            Painter::stroke(f, to_dev, &p, &pen(2.0), accent);
            // The middle of each side, where a line end snaps; the one it snapped to is filled.
            let snapped = self.ed.bind_anchor();
            for a in oc_model::connect::anchors(t) {
                let on = snapped.is_some_and(|s| s.distance(a) < 1e-6);
                let dot = Circle::new(cam.to_screen(a), if on { 5.0 } else { 4.0 }).to_path(0.1);
                Painter::fill(f, to_dev, &dot, if on { accent } else { handle_fill });
                Painter::stroke(f, to_dev, &dot, &pen(1.5), accent);
            }
        }
        let selected = self.ed.selected();
        if selected.len() > 1 {
            // A thin outline around each selected shape, inside the group frame.
            for e in &selected {
                let t = cam.affine() * e.transform();
                let corners = [e.local_rect().origin(), Point::new(e.width, 0.0), Point::new(e.width, e.height), Point::new(0.0, e.height)];
                let mut p = BezPath::new();
                for (i, c) in corners.iter().enumerate() {
                    let q = t * *c;
                    if i == 0 { p.move_to(q) } else { p.line_to(q) }
                }
                p.close_path();
                Painter::stroke(f, to_dev, &p, &pen(1.0), accent.with_alpha(0.45));
            }
        }
        let Some(frame) = self.ed.frame() else { return };
        if let Frame::Box { corners, .. } = &frame {
            let mut p = BezPath::new();
            for (i, c) in corners.iter().enumerate() {
                let q = cam.to_screen(*c);
                if i == 0 { p.move_to(q) } else { p.line_to(q) }
            }
            p.close_path();
            Painter::stroke(f, to_dev, &p, &pen(1.5), accent);
        }
        if self.ed.is_dragging() {
            return; // handles get in the way while moving
        }
        for (h, at) in self.ed.handles() {
            let path = if h == Handle::Rotate || h == Handle::Start || h == Handle::End {
                Circle::new(at, 4.5).to_path(0.1)
            } else {
                Rect::from_center_size(at, (8.0, 8.0)).to_path(0.1)
            };
            Painter::fill(f, to_dev, &path, handle_fill);
            Painter::stroke(f, to_dev, &path, &pen(1.5), accent);
        }
    }
}

fn open_store() -> Result<(Saver, String, CanvasTitle, Vec<oc_model::Element>, Option<StoredCamera>), String> {
    let path: PathBuf = Store::default_path();
    let mut store = Store::open(&path)?;
    let info = store.open_default_canvas()?;
    let elements = store.load_elements(&info.id)?;
    drop(store);
    let saver = Saver::start(path.clone())?;
    let title = CanvasTitle {
        canvas: info.name.clone(),
        space: info.space_name.clone(),
        space_color: info.space_color.clone(),
        store_path: path.display().to_string(),
    };
    Ok((saver, info.id, title, elements, info.camera))
}

#[uniffi::export]
impl CanvasSession {
    /// Opens the default canvas from the store at `$OPENCANVAS_STORE` or
    /// `~/Library/Application Support/OpenCanvas/library.sqlite`.
    #[uniffi::constructor]
    pub fn open() -> Result<Arc<Self>, CanvasError> {
        let (saver, canvas_id, title, elements, camera) = open_store().map_err(CanvasError::Store)?;
        let mut ed = Editor::new(Scene::from_elements(elements));
        let placed = camera.is_some();
        if let Some(c) = camera {
            ed.camera = editor::Camera { pan: Vec2::new(c.pan_x, c.pan_y), zoom: c.zoom.clamp(editor::MIN_ZOOM, editor::MAX_ZOOM) };
        }
        let cam = ed.camera;
        Ok(Arc::new(Self {
            state: Mutex::new(State {
                ed,
                renderer: Renderer::new(),
                frame: VelloScene::new(),
                gpu: None,
                size: (1.0, 1.0),
                scale: 2.0,
                theme: Theme::Light,
                show_grid: true,
                dirty: true,
                rng: SplitMix(0x0C0FFEE),
                wait_for_gpu: false,
                pending_input: None,
                recorder: Recorder::default(),
                saver: Some(saver),
                canvas_id,
                title,
                camera_saved: cam,
                camera_saved_at: Instant::now(),
                camera_placed: placed,
                auto_camera: None,
                insets: (0.0, 0.0),
                last_visible: 0,
                agent: agent::AgentLog::default(),
            }),
        }))
    }

    pub fn title(&self) -> CanvasTitle {
        self.lock().title.clone()
    }

    /// Hands the view's `CAMetalLayer` to Rust. `layer_ptr` is the layer's address; the Swift
    /// view keeps the layer alive for the session's lifetime. Width and height are in points.
    pub fn attach_surface(&self, layer_ptr: u64, width: f64, height: f64, scale: f64) -> Result<String, CanvasError> {
        let mut s = self.lock();
        s.size = (width, height);
        s.scale = scale;
        if !s.camera_placed {
            // First open: put the world origin in the middle of the visible area.
            s.size = (width, height);
            s.centre_camera();
            s.camera_placed = true;
        }
        let (pw, ph) = ((width * scale).round() as u32, (height * scale).round() as u32);
        // SAFETY: the Swift view owns the layer and outlives this session's use of it.
        let gpu = unsafe { GpuCanvas::new(layer_ptr as usize as *mut std::ffi::c_void, pw, ph) }.map_err(CanvasError::Surface)?;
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

    // MARK: State for the UI

    pub fn state_version(&self) -> u64 {
        self.lock().ed.ui_version
    }

    pub fn state(&self) -> EditorState {
        let s = self.lock();
        let ed = &s.ed;
        let (style, font_size) = ed.shown_style();
        let sel = ed.selected();
        let has_text = sel.iter().any(|e| matches!(e.kind, oc_model::Kind::Text { .. }))
            || (sel.is_empty() && ed.tool == Tool::Text);
        let has_fill = if sel.is_empty() {
            matches!(ed.tool, Tool::Select | Tool::Rectangle | Tool::Ellipse | Tool::Diamond | Tool::Sticky)
        } else {
            sel.iter().any(|e| e.kind.is_box() || matches!(e.kind, oc_model::Kind::Sticky { .. }))
        };
        let has_corners = if sel.is_empty() {
            matches!(ed.tool, Tool::Select | Tool::Rectangle | Tool::Diamond)
        } else {
            sel.iter().any(|e| e.kind.has_corners())
        };
        let has_arrow_type = if sel.is_empty() {
            matches!(ed.tool, Tool::Arrow | Tool::Line)
        } else {
            sel.iter().any(|e| e.is_connector())
        };
        let arrows: Vec<_> = sel.iter().filter(|e| matches!(e.kind, oc_model::Kind::Arrow { .. })).collect();
        let has_arrowheads = if sel.is_empty() { ed.tool == Tool::Arrow } else { !arrows.is_empty() };
        let start_head = arrows.first().map_or(style.start_head, |e| e.style.start_head);
        let title = match sel.as_slice() {
            [] => "Canvas".to_string(),
            [e] => e.kind.name().to_string(),
            many => format!("{} Shapes", many.len()),
        };
        EditorState {
            version: ed.ui_version,
            tool: ed.tool,
            selection_count: sel.len() as u64,
            title,
            has_corners,
            corners: style.corners.into(),
            has_arrow_type,
            arrow_type: style.arrow_type.into(),
            has_arrowheads,
            arrowheads: if start_head.is_some() { Arrowheads::Both } else { Arrowheads::End },
            has_text,
            has_fill,
            stroke: style.stroke.clone(),
            fill: style.fill.clone(),
            fill_style: style.fill_style.into(),
            stroke_width: style.stroke_width,
            dash: style.stroke_style.into(),
            opacity: style.opacity,
            look: style.look.into(),
            font_size,
            undo_label: ed.doc.undo_label().map(str::to_string),
            redo_label: ed.doc.redo_label().map(str::to_string),
            can_paste: ed.can_paste(),
            can_group: ed.can_group(),
            can_ungroup: ed.can_ungroup(),
            can_frame: ed.can_frame_selection(),
            is_frame: matches!(ed.selected().as_slice(), [f] if Editor::is_frame(f)),
            can_remove_frame: ed.can_remove_frame(),
            can_align: ed.can_align(),
            can_distribute: ed.can_distribute(),
            all_locked: ed.all_locked(),
            shape_count: ed.doc.scene.len_live() as u64,
        }
    }

    // MARK: Tools and pointer input

    pub fn set_tool(&self, tool: Tool) {
        self.edit(|ed| ed.set_tool(tool));
    }

    pub fn tool(&self) -> Tool {
        self.lock().ed.tool
    }

    /// Pointer input in view points (origin top left). `timestamp` is the event's time on the
    /// `CACurrentMediaTime` clock; `has_pressure` is true for tablet pens.
    pub fn pointer_down(&self, x: f64, y: f64, shift: bool, pressure: f32, has_pressure: bool, timestamp: f64) {
        let mut s = self.lock();
        s.ed.pointer_down(Point::new(x, y), shift, pressure as f64, has_pressure);
        s.after_edit();
        s.mark_input(timestamp);
    }

    pub fn pointer_drag(&self, x: f64, y: f64, shift: bool, pressure: f32, timestamp: f64) {
        let mut s = self.lock();
        s.ed.pointer_drag(Point::new(x, y), shift, pressure as f64);
        s.after_edit();
        s.mark_input(timestamp);
    }

    pub fn pointer_up(&self, x: f64, y: f64, shift: bool, pressure: f32, timestamp: f64) {
        let mut s = self.lock();
        s.ed.pointer_up(Point::new(x, y), shift, pressure as f64);
        s.after_edit();
        s.mark_input(timestamp);
    }

    pub fn hover(&self, x: f64, y: f64) -> Hover {
        self.lock().ed.hover(Point::new(x, y))
    }

    /// The pointer moved with no button down: with the Arrow or Line tool, outline the shape a
    /// line started here would attach to and show its snap points.
    pub fn aim(&self, x: f64, y: f64) {
        let mut s = self.lock();
        if s.ed.aim(Point::new(x, y)) {
            s.dirty = true;
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.lock().ed.is_dragging()
    }

    // MARK: Commands

    pub fn escape(&self) {
        self.edit(|ed| ed.escape());
    }

    pub fn select_all(&self) {
        self.edit(|ed| ed.select_all());
    }

    pub fn delete_selection(&self) {
        self.edit(|ed| ed.delete_selection());
    }

    pub fn duplicate(&self) {
        self.edit(|ed| ed.duplicate());
    }

    pub fn copy(&self) -> u64 {
        self.edit(|ed| ed.copy() as u64)
    }

    pub fn cut(&self) {
        self.edit(|ed| ed.cut());
    }

    pub fn paste(&self) {
        self.edit(|ed| ed.paste());
    }

    /// Moves the selection by (dx, dy) view points.
    pub fn nudge(&self, dx: f64, dy: f64) {
        self.edit(|ed| {
            let z = ed.camera.zoom;
            ed.nudge(dx / z, dy / z)
        });
    }

    pub fn undo(&self) -> Option<String> {
        self.edit(|ed| ed.undo())
    }

    pub fn redo(&self) -> Option<String> {
        self.edit(|ed| ed.redo())
    }

    // MARK: Style

    pub fn set_stroke_color(&self, hex: String) {
        self.edit(|ed| ed.apply_style("Change Stroke", |s| s.stroke = hex.clone()));
    }

    pub fn set_fill_color(&self, hex: String) {
        self.edit(|ed| {
            ed.apply_style("Change Fill", |s| {
                s.fill = hex.clone();
                if s.fill_style == FillStyle::None {
                    s.fill_style = FillStyle::Solid;
                }
            })
        });
    }

    pub fn set_fill_style(&self, fill: Fill) {
        self.edit(|ed| ed.apply_style("Change Fill", |s| s.fill_style = fill.into()));
    }

    pub fn set_stroke_width(&self, width: f64) {
        self.edit(|ed| ed.apply_style("Change Stroke Width", |s| s.stroke_width = width.clamp(0.5, 32.0)));
    }

    pub fn set_dash(&self, dash: Dash) {
        self.edit(|ed| ed.apply_style("Change Stroke Style", |s| s.stroke_style = dash.into()));
    }

    pub fn set_opacity(&self, opacity: f64) {
        self.edit(|ed| ed.apply_style("Change Opacity", |s| s.opacity = opacity.clamp(0.0, 1.0)));
    }

    pub fn set_look(&self, look: ShapeLook) {
        self.edit(|ed| ed.apply_style("Change Look", |s| s.look = look.into()));
    }

    pub fn set_arrow_type(&self, arrow_type: ArrowKind) {
        self.edit(|ed| ed.set_arrow_type(arrow_type.into()));
    }

    pub fn set_arrowheads(&self, heads: Arrowheads) {
        self.edit(|ed| ed.set_start_head(heads == Arrowheads::Both));
    }

    pub fn set_corners(&self, corners: CornerStyle) {
        self.edit(|ed| ed.apply_style("Change Corners", |s| s.corners = corners.into()));
    }

    pub fn set_font_size(&self, size: f64) {
        self.edit(|ed| ed.set_font_size(size));
    }

    /// A slider drag starts: the changes until `end_continuous` are one undo step.
    pub fn begin_continuous(&self) {
        self.lock().ed.begin_continuous();
    }

    pub fn end_continuous(&self) {
        self.edit(|ed| ed.end_continuous_edit());
    }

    // MARK: Text

    /// A new sticky note to type into right away (taken once).
    pub fn take_text_request(&self) -> Option<String> {
        self.lock().ed.text_request.take()
    }

    /// The text shape under a view point.
    pub fn text_at(&self, x: f64, y: f64) -> Option<String> {
        self.lock().ed.text_at(Point::new(x, y))
    }

    /// Starts typing into the text `id`, or a new text at (x, y) (centred on the box shape under
    /// the point when `in_shape`).
    pub fn begin_text(&self, id: Option<String>, x: f64, y: f64, in_shape: bool) -> Option<TextEditInfo> {
        let mut s = self.lock();
        let edit = s.ed.begin_text(id, Point::new(x, y), in_shape)?;
        s.after_edit();
        let cam = s.ed.camera;
        let at = cam.to_screen(edit.anchor);
        Some(TextEditInfo {
            id: edit.id,
            text: edit.text,
            x: at.x,
            y: at.y,
            centered: edit.centered,
            font_size: edit.font_size * cam.zoom,
            line_height: oc_render::text::LINE_HEIGHT,
            align: edit.align.into(),
            color: edit.color,
            wrap_width: edit.wrap.map_or(0.0, |w| w * cam.zoom),
        })
    }

    pub fn commit_text(&self, text: String) -> Option<String> {
        self.edit(|ed| ed.commit_text(&text))
    }

    pub fn cancel_text(&self) {
        self.edit(|ed| ed.cancel_text());
    }

    // MARK: View

    /// Light or dark canvas. Colours are mapped at draw time; stored colours don't change.
    pub fn set_dark(&self, dark: bool) {
        let mut s = self.lock();
        let theme = if dark { Theme::Dark } else { Theme::Light };
        if s.theme != theme {
            s.theme = theme;
            s.renderer.invalidate_world();
            s.dirty = true;
        }
    }

    /// Snap to the grid (the app's preference).
    pub fn set_snap(&self, on: bool) {
        self.lock().ed.snap = on;
    }

    /// ⌘ is held: drags ignore the grid until it is released.
    pub fn set_snap_bypass(&self, on: bool) {
        self.lock().ed.snap_bypass = on;
    }

    pub fn set_show_grid(&self, on: bool) {
        let mut s = self.lock();
        s.show_grid = on;
        s.dirty = true;
    }

    /// Zoom by `factor` around the centre of the view.
    pub fn zoom_by(&self, factor: f64) {
        let c = self.lock().visible().center();
        self.magnify(factor, c.x, c.y);
    }

    /// Back to 100 % around the centre of the view.
    pub fn zoom_reset(&self) {
        let mut s = self.lock();
        let c = s.visible().center();
        s.ed.camera.zoom_at(1.0, c);
        s.dirty = true;
    }

    /// Scroll-wheel / two-finger / Space-drag pan, in points.
    pub fn scroll(&self, dx: f64, dy: f64) {
        let mut s = self.lock();
        s.ed.camera.pan += Vec2::new(dx, dy);
        s.dirty = true;
    }

    /// Zoom by `factor` keeping the view point (x, y) fixed.
    pub fn magnify(&self, factor: f64, x: f64, y: f64) {
        let mut s = self.lock();
        let z = s.ed.camera.zoom * factor;
        s.ed.camera.zoom_at(z, Point::new(x, y));
        s.dirty = true;
    }

    pub fn set_view(&self, pan_x: f64, pan_y: f64, zoom: f64) {
        let mut s = self.lock();
        s.ed.camera = editor::Camera { pan: Vec2::new(pan_x, pan_y), zoom };
        s.dirty = true;
    }

    /// Fits the selection, or every shape, in the view.
    pub fn zoom_to_fit(&self) {
        let mut s = self.lock();
        let view = s.visible();
        s.ed.fit(view);
        s.dirty = true;
    }

    pub fn zoom(&self) -> f64 {
        self.lock().ed.camera.zoom
    }

    /// `[pan_x, pan_y, zoom]` (self-test).
    pub fn camera(&self) -> Vec<f64> {
        let c = self.lock().ed.camera;
        vec![c.pan.x, c.pan.y, c.zoom]
    }

    // MARK: Benchmarks and debug

    /// Adds `count` random rectangles as one undo step; returns the time taken in ms.
    pub fn insert_random_rects(&self, count: u32, look: ShapeLook) -> f64 {
        let t = Instant::now();
        let mut s = self.lock();
        let seed = s.rng.next_u64();
        let top = s.ed.doc.scene.all().last().map(|e| e.z.clone());
        let elements = oc_render::random_rects(count as usize, seed, look.into(), top.as_deref());
        s.ed.insert(elements, "Insert Test Shapes");
        s.after_edit();
        t.elapsed().as_secs_f64() * 1e3
    }

    /// Deletes every shape (undoable).
    pub fn clear(&self) {
        let mut s = self.lock();
        s.ed.clear();
        s.after_edit();
        let s = &mut *s;
        s.renderer.prune(&s.ed.doc.scene);
    }

    pub fn element_count(&self) -> u64 {
        self.lock().ed.doc.scene.len_live() as u64
    }

    /// Line and arrow ends bound to shapes, over the whole canvas (self-test).
    pub fn bound_ends(&self) -> u64 {
        let s = self.lock();
        s.ed.doc.scene.live().filter(|e| e.is_connector()).map(|e| e.start_binding.is_some() as u64 + e.end_binding.is_some() as u64).sum()
    }

    /// World bounds (x0, y0, x1, y1) of the selection, empty without one (self-test).
    pub fn selection_bounds(&self) -> Vec<f64> {
        let s = self.lock();
        s.ed.selected()
            .iter()
            .map(|e| e.transform().transform_rect_bbox(e.local_rect()))
            .reduce(|a, b| a.union(b))
            .map(|r| vec![r.x0, r.y0, r.x1, r.y1])
            .unwrap_or_default()
    }

    /// World points (x, y, x, y, …) of the topmost line or arrow (self-test).
    pub fn connector_points(&self) -> Vec<f64> {
        let s = self.lock();
        let last = s.ed.doc.scene.live().filter(|e| e.is_connector()).max_by(|a, b| a.z.cmp(&b.z)).cloned();
        last.map(|e| e.world_points().iter().flat_map(|p| [p.x, p.y]).collect()).unwrap_or_default()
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
        s.save_camera(false);
        if !s.dirty || s.gpu.is_none() {
            return FrameReport::default();
        }
        let s = &mut *s;
        let view = Affine::scale(s.scale) * s.ed.camera.affine();
        let viewport = Rect::new(0.0, 0.0, s.size.0 * s.scale, s.size.1 * s.scale);
        s.frame.reset();
        if s.show_grid {
            let dots = theme::dot_grid(view, viewport, s.ed.camera.zoom, s.scale);
            Painter::fill(&mut s.frame, Affine::IDENTITY, &dots, s.theme.dot());
        }
        // A little margin so sketchy wobble and arrowheads at the edge are not culled.
        let margin = 24.0 / s.ed.camera.zoom;
        let visible = view.inverse().transform_rect_bbox(viewport).inflate(margin, margin);
        let alpha: HashMap<String, f32> = editor::alpha_overrides(&s.ed);
        s.renderer.text_hidden = s.ed.text_edit.as_ref().map(|t| t.id.clone());
        let stats = s.renderer.draw_scene(&mut s.frame, &s.ed.doc.scene, view, visible, s.theme, &s.ed.live, &alpha);
        s.last_visible = stats.visible;
        s.draw_overlay();
        let build_ms = t0.elapsed().as_secs_f64() * 1e3;
        let wait = s.wait_for_gpu;
        let result = s.gpu.as_mut().unwrap().render(&s.frame, s.theme.canvas(), wait);
        s.dirty = false;
        match result {
            Ok(f) => {
                let cpu_ms = t0.elapsed().as_secs_f64() * 1e3 - f.gpu_wait_ms - f.acquire_ms;
                s.recorder.frame(cpu_ms, f.acquire_ms, wait.then_some(cpu_ms + f.gpu_wait_ms), build_ms);
                if let Some(ts) = s.pending_input.take() {
                    let submitted = now + (cpu_ms + f.acquire_ms) / 1e3;
                    s.recorder.latency((submitted - ts) * 1e3, (target_timestamp.max(submitted) - ts) * 1e3);
                }
                FrameReport {
                    rendered: true,
                    cpu_ms,
                    acquire_ms: f.acquire_ms,
                    build_ms,
                    gpu_wait_ms: f.gpu_wait_ms,
                    visible: stats.visible as u64,
                    error: None,
                }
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

    pub fn group(&self) {
        self.edit(|ed| ed.group());
    }

    pub fn ungroup(&self) {
        self.edit(|ed| ed.ungroup());
    }

    /// How many shapes are inside frames (self-test).
    pub fn framed_shapes(&self) -> u64 {
        self.lock().ed.doc.scene.live().filter(|e| e.frame_id.is_some()).count() as u64
    }

    /// Object › Arrange: restacks the selection.
    pub fn arrange(&self, order: Order) {
        self.edit(|ed| ed.arrange(order));
    }

    /// Object › Align: lines up the selected shapes (groups as one) on an edge or centre.
    pub fn align(&self, to: AlignTo) {
        self.edit(|ed| ed.align(to));
    }

    /// Object › Distribute: equal gaps between the selected shapes.
    pub fn distribute(&self, horizontal: bool) {
        self.edit(|ed| ed.distribute(horizontal));
    }

    /// ⌘L: Lock or Unlock the selection.
    pub fn toggle_lock(&self) {
        self.edit(|ed| ed.toggle_lock());
    }

    /// Object › Remove Frame: the frame goes, its shapes stay.
    pub fn remove_frame(&self) {
        self.edit(|ed| ed.remove_frame());
    }

    /// ⌥⌘G: a frame around the selection that holds it.
    pub fn frame_selection(&self) {
        self.edit(|ed| ed.frame_selection());
    }

    /// Double-click at a view point: enters the group there. False when there is none.
    pub fn enter_group(&self, x: f64, y: f64) -> bool {
        self.edit(|ed| ed.enter_group(Point::new(x, y)))
    }

    /// Adds a picture: its file bytes are stored once by `file_id` (SHA-256 hex), its decoded
    /// premultiplied RGBA8 pixels are drawn, and it is placed at view point (x, y) at `width` ×
    /// `height` points (fitted to 800). Returns the new element's id.
    #[allow(clippy::too_many_arguments)]
    pub fn add_image(
        &self,
        file_id: String,
        mime: String,
        bytes: Vec<u8>,
        rgba: Vec<u8>,
        pixel_width: u32,
        pixel_height: u32,
        width: f64,
        height: f64,
        x: f64,
        y: f64,
    ) -> Result<String, CanvasError> {
        self.store()?.put_asset(&file_id, &mime, &bytes).map_err(CanvasError::Store)?;
        let bmp = oc_render::image::Bitmap::new(rgba, pixel_width, pixel_height)
            .ok_or_else(|| CanvasError::Export("the picture could not be decoded".into()))?;
        let mut s = self.lock();
        s.renderer.set_image(&file_id, bmp);
        let id = s.ed.add_image(&file_id, (width, height), Point::new(x, y));
        s.after_edit();
        Ok(id)
    }

    /// Pictures on this canvas that are not decoded yet (after opening it or an undo).
    pub fn missing_images(&self) -> Vec<String> {
        let s = self.lock();
        s.ed.image_files().into_iter().filter(|f| !s.renderer.has_image(f)).collect()
    }

    /// A stored picture's file bytes, for decoding on the Swift side.
    pub fn image_file(&self, file_id: String) -> Option<Vec<u8>> {
        self.store().ok()?.asset(&file_id).ok().flatten().map(|(_, data)| data)
    }

    /// Hands over a decoded picture (premultiplied RGBA8).
    pub fn set_image_pixels(&self, file_id: String, rgba: Vec<u8>, pixel_width: u32, pixel_height: u32) {
        if let Some(bmp) = oc_render::image::Bitmap::new(rgba, pixel_width, pixel_height) {
            let mut s = self.lock();
            s.renderer.set_image(&file_id, bmp);
            s.dirty = true;
        }
    }

    /// Right-click at a view point: selects the shape there for the context menu.
    pub fn select_for_menu(&self, x: f64, y: f64) {
        self.edit(|ed| ed.select_for_menu(Point::new(x, y)));
    }

    /// A PNG of the selection (or the whole canvas) with the CPU renderer; with `embed_scene` the
    /// shapes ride inside it (iTXt) so it reopens editable.
    pub fn png_data(&self, options: PngOptions) -> Result<Vec<u8>, CanvasError> {
        let theme = if options.dark { Theme::Dark } else { Theme::Light };
        let (part, bounds) = self.export_part(options.selection_only);
        let scene = options.embed_scene.then(|| (self.scene_file(part.clone()).to_json(), self.excalidraw_of(&part)));
        let model = Scene::from_elements(part);
        let mut s = self.lock();
        let out = oc_render::export::render_png_rect(&model, &mut s.renderer, options.scale, bounds, theme, options.background)
            .map_err(CanvasError::Export)?;
        Ok(match scene {
            // Ours (lossless) after the header; Excalidraw's where it looks for it.
            Some((ours, theirs)) => {
                let png = oc_render::export::embed_text(&out.png, oc_model::exchange::PNG_KEYWORD, &ours);
                let payload = crate::excalidraw::latin1(&crate::excalidraw::encode_payload(&theirs));
                oc_render::export::embed_latin1_text(&png, crate::excalidraw::PNG_KEYWORD, &payload)
            }
            None => out.png,
        })
    }

    /// An SVG of the selection (or the whole canvas): the same drawing as the PNG, text as
    /// outlines, pictures embedded.
    pub fn svg_data(&self, options: SvgOptions) -> String {
        let theme = if options.dark { Theme::Dark } else { Theme::Light };
        let (part, bounds) = self.export_part(options.selection_only);
        let file = self.scene_file(part.clone());
        let s = self.lock();
        let mut images = HashMap::new();
        for (id, f) in &file.files {
            if let Some(b) = s.renderer.image(id) {
                images.insert(oc_render::svg::SvgPainter::key(&b), format!("data:{};base64,{}", f.mime, f.data));
            }
        }
        drop(s);
        let metadata = options.embed_scene.then(|| {
            let ours = oc_model::exchange::base64_encode(file.to_json().as_bytes());
            format!(
                "<metadata>{OURS_TYPE}{OURS_START}{ours}{OURS_END}{}</metadata>\n",
                crate::excalidraw::svg_payload(&self.excalidraw_of(&part))
            )
        });
        let model = Scene::from_elements(part);
        let mut s = self.lock();
        let svg = oc_render::svg::render_svg(&model, &mut s.renderer, bounds, theme, options.background, images);
        match metadata {
            Some(m) => svg.replacen("<!-- svg-source:opencanvas -->\n", &format!("<!-- svg-source:opencanvas -->\n{m}"), 1),
            None => svg,
        }
    }

    /// The selection (or the whole canvas) as an `.ocanvas` document.
    pub fn scene_json(&self, selection_only: bool) -> String {
        let (part, _) = self.export_part(selection_only);
        self.scene_file(part).to_json()
    }

    /// The selection (or the whole canvas) as a `.excalidraw` document.
    pub fn excalidraw_data(&self, selection_only: bool) -> String {
        let (part, _) = self.export_part(selection_only);
        let store = self.store().ok();
        crate::excalidraw::export(&part, |id| store.as_ref()?.asset(id).ok().flatten())
    }

    /// An Excalidraw file, clipboard text or PNG turned into an `.ocanvas` document, with what
    /// did not come across ("2 embeddable elements"). `None` when the bytes are not Excalidraw's.
    pub fn convert_excalidraw(&self, bytes: Vec<u8>) -> Option<ConvertedScene> {
        let i = crate::excalidraw::import(&bytes)?;
        let mut file = oc_model::exchange::SceneFile::new(i.elements, |_| None);
        for (id, mime, data) in i.files {
            file.files.insert(id, oc_model::exchange::FileEntry { mime, data: oc_model::exchange::base64_encode(&data) });
        }
        let skipped = i.skipped.into_iter().map(|(what, n)| format!("{n} {what}")).collect();
        Some(ConvertedScene { json: file.to_json(), shapes: file.elements.len() as u64, skipped })
    }

    /// The `.ocanvas` document inside a PNG or SVG exported from OpenCanvas with the scene, if
    /// there is one.
    pub fn scene_in_png(&self, png: Vec<u8>) -> Option<String> {
        let text = match oc_render::export::read_text(&png, oc_model::exchange::PNG_KEYWORD) {
            Some(t) => t,
            None => {
                let svg = std::str::from_utf8(&png).ok()?;
                let start = svg.find(OURS_START)? + OURS_START.len();
                let end = start + svg[start..].find(OURS_END)?;
                String::from_utf8(oc_model::exchange::base64_decode(&svg[start..end])?).ok()?
            }
        };
        oc_model::exchange::SceneFile::from_json(&text).map(|_| text)
    }

    /// Opens an `.ocanvas` document as a new canvas named `name` in the current Space. Returns
    /// the canvas id.
    pub fn import_scene(&self, name: String, text: String) -> Result<String, CanvasError> {
        let file = oc_model::exchange::SceneFile::from_json(&text)
            .ok_or_else(|| CanvasError::Export("this isn’t an OpenCanvas file".into()))?;
        let space = self.space_id()?;
        let mut store = self.store()?;
        for (id, mime, bytes) in file.decoded_files() {
            store.put_asset(&id, &mime, &bytes).map_err(CanvasError::Store)?;
        }
        let c = store.create_canvas(&space, &name).map_err(CanvasError::Store)?;
        store.save_elements(&c.id, &file.elements).map_err(CanvasError::Store)?;
        drop(store);
        self.switch_to(&c.id)?;
        Ok(c.id)
    }

    /// Adds the shapes of an `.ocanvas` document to this canvas, centred on view point (x, y),
    /// selected, as one undo step. Returns how many were added.
    pub fn insert_scene(&self, text: String, x: f64, y: f64) -> Result<u64, CanvasError> {
        let file = oc_model::exchange::SceneFile::from_json(&text)
            .ok_or_else(|| CanvasError::Export("this isn’t an OpenCanvas file".into()))?;
        let store = self.store()?;
        for (id, mime, bytes) in file.decoded_files() {
            store.put_asset(&id, &mime, &bytes).map_err(CanvasError::Store)?;
        }
        let n = file.elements.len() as u64;
        self.edit(|ed| ed.insert_elements(file.elements, Point::new(x, y), "Paste"));
        Ok(n)
    }

    /// Exports the canvas to a PNG with the CPU renderer, in the current theme.
    pub fn export_png(&self, path: String, scale: f64) -> Result<String, CanvasError> {
        let t = Instant::now();
        let mut s = self.lock();
        let s = &mut *s;
        let out = oc_render::export::render_png(&s.ed.doc.scene, &mut s.renderer, scale, 20.0, s.theme).map_err(CanvasError::Export)?;
        std::fs::write(&path, &out.png).map_err(|e| CanvasError::Export(e.to_string()))?;
        Ok(format!("{}x{} px in {:.0} ms", out.width, out.height, t.elapsed().as_secs_f64() * 1e3))
    }

    /// Before quitting: ends any open edit and waits until everything is on disk.
    pub fn shutdown(&self) {
        let mut s = self.lock();
        s.ed.end_continuous_edit();
        if s.ed.is_dragging() {
            s.ed.cancel_gesture();
        }
        s.after_edit();
        s.save_camera(true);
        if let Some(saver) = &s.saver {
            saver.flush();
        }
    }
}

/// A Space as the sidebar and Space bar show it.
#[derive(uniffi::Record, Clone, Debug)]
pub struct SpaceRecord {
    pub id: String,
    pub name: String,
    pub color: String,
    pub icon: String,
}

/// A canvas row in the sidebar.
#[derive(uniffi::Record, Clone, Debug)]
pub struct CanvasRecord {
    pub id: String,
    pub name: String,
    pub pinned: bool,
    pub updated_at: i64,
}

impl CanvasSession {
    fn store(&self) -> Result<Store, CanvasError> {
        Store::open(&Store::default_path()).map_err(CanvasError::Store)
    }

    /// Saves what is pending, then shows another canvas: its shapes, camera, Space and title.
    fn switch_to(&self, canvas_id: &str) -> Result<(), CanvasError> {
        let mut s = self.lock();
        if s.canvas_id == canvas_id {
            return Ok(());
        }
        s.ed.end_continuous_edit();
        if s.ed.is_dragging() {
            s.ed.cancel_gesture();
        }
        s.after_edit();
        s.save_camera(true);
        if let Some(saver) = &s.saver {
            saver.flush();
        }
        let mut store = self.store()?;
        let info = store.canvas_info(canvas_id).map_err(CanvasError::Store)?;
        let elements = store.load_elements(canvas_id).map_err(CanvasError::Store)?;
        store.mark_opened(canvas_id).map_err(CanvasError::Store)?;
        let (tool, snap) = (s.ed.tool, s.ed.snap);
        let mut ed = Editor::new(Scene::from_elements(elements));
        // The tool and the Snap to Grid setting carry over to the canvas opened.
        ed.tool = tool;
        ed.snap = snap;
        let stored = info.camera.map(|c| editor::Camera {
            pan: Vec2::new(c.pan_x, c.pan_y),
            zoom: c.zoom.clamp(editor::MIN_ZOOM, editor::MAX_ZOOM),
        });
        s.ed = ed;
        s.auto_camera = None;
        match stored {
            Some(c) => s.ed.camera = c,
            None => s.centre_camera(),
        }
        s.camera_saved = s.ed.camera;
        s.canvas_id = info.id;
        s.title.canvas = info.name;
        s.title.space = info.space_name;
        s.title.space_color = info.space_color;
        s.renderer.invalidate_world();
        s.ed.scene_changed = false;
        s.dirty = true;
        Ok(())
    }

    fn space_id(&self) -> Result<String, CanvasError> {
        let id = self.lock().canvas_id.clone();
        Ok(self.store()?.canvas_info(&id).map_err(CanvasError::Store)?.space_id)
    }

    fn refresh_title(&self) -> Result<(), CanvasError> {
        let id = self.lock().canvas_id.clone();
        let info = self.store()?.canvas_info(&id).map_err(CanvasError::Store)?;
        let mut s = self.lock();
        s.title.canvas = info.name;
        s.title.space = info.space_name;
        s.title.space_color = info.space_color;
        s.dirty = true;
        Ok(())
    }
}

#[uniffi::export]
impl CanvasSession {
    /// Points covered by the sidebar and the inspector. A canvas the user has not moved yet is
    /// re-centred in what is left.
    pub fn set_view_insets(&self, left: f64, right: f64) {
        let mut s = self.lock();
        s.insets = (left.max(0.0), right.max(0.0));
        if s.auto_camera.is_some() && s.auto_camera == Some(s.ed.camera) {
            s.centre_camera();
        }
    }

    /// Waits until every edit so far is in the library (before reading it back, e.g. thumbnails).
    pub fn flush_saves(&self) {
        let mut s = self.lock();
        s.after_edit();
        s.save_camera(true);
        if let Some(saver) = &s.saver {
            saver.flush();
        }
    }

    pub fn current_canvas_id(&self) -> String {
        self.lock().canvas_id.clone()
    }

    pub fn current_space_id(&self) -> Result<String, CanvasError> {
        self.space_id()
    }

    pub fn spaces(&self) -> Result<Vec<SpaceRecord>, CanvasError> {
        Ok(self
            .store()?
            .spaces()
            .map_err(CanvasError::Store)?
            .into_iter()
            .map(|s| SpaceRecord { id: s.id, name: s.name, color: s.color, icon: s.icon })
            .collect())
    }

    pub fn canvases(&self, space_id: String) -> Result<Vec<CanvasRecord>, CanvasError> {
        Ok(self
            .store()?
            .canvases(&space_id)
            .map_err(CanvasError::Store)?
            .into_iter()
            .map(|c| CanvasRecord { id: c.id, name: c.name, pinned: c.pinned, updated_at: c.updated_at })
            .collect())
    }

    pub fn open_canvas(&self, id: String) -> Result<(), CanvasError> {
        self.switch_to(&id)
    }

    /// Opens a Space on the canvas it was last on (a new one if it has none).
    pub fn open_space(&self, id: String) -> Result<(), CanvasError> {
        let canvas = self.store()?.canvas_for_space(&id).map_err(CanvasError::Store)?;
        self.switch_to(&canvas)
    }

    /// A new canvas in the current Space, opened. Returns its id.
    pub fn new_canvas(&self) -> Result<String, CanvasError> {
        let space = self.space_id()?;
        let c = self.store()?.create_canvas(&space, "Untitled Canvas").map_err(CanvasError::Store)?;
        self.switch_to(&c.id)?;
        Ok(c.id)
    }

    /// A new Space with one empty canvas, opened. Returns its id.
    pub fn new_space(&self, name: String) -> Result<String, CanvasError> {
        let sp = self.store()?.create_space(&name).map_err(CanvasError::Store)?;
        self.open_space(sp.id.clone())?;
        Ok(sp.id)
    }

    pub fn rename_canvas(&self, id: String, name: String) -> Result<(), CanvasError> {
        self.store()?.rename_canvas(&id, &name).map_err(CanvasError::Store)?;
        self.refresh_title()
    }

    pub fn rename_space(&self, id: String, name: String) -> Result<(), CanvasError> {
        self.store()?.rename_space(&id, &name).map_err(CanvasError::Store)?;
        self.refresh_title()
    }

    pub fn set_space_style(&self, id: String, color: String, icon: String) -> Result<(), CanvasError> {
        self.store()?.set_space_style(&id, &color, &icon).map_err(CanvasError::Store)?;
        self.refresh_title()
    }

    pub fn set_pinned(&self, id: String, pinned: bool) -> Result<(), CanvasError> {
        self.store()?.set_pinned(&id, pinned).map_err(CanvasError::Store)
    }

    /// Archives a canvas; if it is open, the Space moves to another canvas.
    pub fn archive_canvas(&self, id: String) -> Result<(), CanvasError> {
        let space = self.space_id()?;
        self.store()?.archive_canvas(&id, true).map_err(CanvasError::Store)?;
        if self.lock().canvas_id == id {
            self.open_space(space)?;
        }
        Ok(())
    }

    pub fn restore_canvas(&self, id: String) -> Result<(), CanvasError> {
        self.store()?.archive_canvas(&id, false).map_err(CanvasError::Store)
    }

    pub fn reorder_spaces(&self, ids: Vec<String>) -> Result<(), CanvasError> {
        self.store()?.reorder_spaces(&ids).map_err(CanvasError::Store)
    }

    pub fn reorder_canvases(&self, ids: Vec<String>) -> Result<(), CanvasError> {
        self.store()?.reorder_canvases(&ids).map_err(CanvasError::Store)
    }
}
