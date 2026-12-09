//! The canvas editor: tools, gestures, selection, clipboard and style, on top of the model's
//! undoable `Document`. Plain Rust with no GPU or Swift, so it is unit-tested directly; the
//! UniFFI session forwards input here and draws what it reports.
//!
//! Input positions are view points (origin top left of the canvas view); the camera maps them to
//! world units.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use oc_model::element::new_id;
use oc_model::kurbo::{Affine, Point, Rect, Vec2};
use oc_model::{Document, Element, FillStyle, Kind, Look, Scene, StrokeStyle, Style, TextAlign, geom, zindex};
use oc_render::text;

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Rectangle,
    Ellipse,
    Diamond,
    Arrow,
    Line,
    Pen,
    Text,
    Sticky,
    Frame,
    Eraser,
}

/// screen = world × zoom + pan (view points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pan: Vec2,
    pub zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self { pan: Vec2::ZERO, zoom: 1.0 }
    }
}

pub const MIN_ZOOM: f64 = 0.1;
pub const MAX_ZOOM: f64 = 8.0;

impl Camera {
    pub fn to_world(&self, p: Point) -> Point {
        Point::new((p.x - self.pan.x) / self.zoom, (p.y - self.pan.y) / self.zoom)
    }

    pub fn to_screen(&self, p: Point) -> Point {
        Point::new(p.x * self.zoom + self.pan.x, p.y * self.zoom + self.pan.y)
    }

    /// World → view points.
    pub fn affine(&self) -> Affine {
        Affine::translate(self.pan) * Affine::scale(self.zoom)
    }

    /// Zooms to `zoom` keeping the view point `anchor` fixed.
    pub fn zoom_at(&mut self, zoom: f64, anchor: Point) {
        let w = self.to_world(anchor);
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = Vec2::new(anchor.x - w.x * self.zoom, anchor.y - w.y * self.zoom);
    }
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    Rotate,
    Start,
    End,
    /// The middle segment of an elbow line.
    Mid,
}

/// What the pointer is over, for the cursor.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq)]
pub enum Hover {
    Canvas,
    Shape,
    Handle { handle: Handle, angle: f64 },
}

/// The selection's outline in world units: four corners clockwise from the top left of its
/// (possibly rotated) frame, or the two ends of a single straight line or arrow.
#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Box { corners: [Point; 4], angle: f64 },
    Line { start: Point, end: Point },
}

enum Gesture {
    None,
    Create { id: String, start: Point },
    Pen { id: String },
    Move { start: Point, originals: Vec<Element>, moved: bool, clicked: Option<String> },
    Marquee { start: Point, current: Point, base: Vec<String> },
    Resize { handle: Handle, originals: Vec<Element>, frame: Rect, angle: f64, center: Point, grab: Vec2 },
    Rotate { center: Point, start_angle: f64, originals: Vec<Element> },
    Endpoint { end: bool, original: Element },
    Mid { id: String, seg: oc_model::connect::MidSegment },
    Erase { last: Point },
}

/// A text being typed in the Swift text view.
#[derive(Clone, Debug)]
pub struct TextEdit {
    pub id: String,
    pub is_new: bool,
    /// World position of the text box's top left, or of its centre when `centered`.
    pub anchor: Point,
    pub centered: bool,
    pub font_size: f64,
    pub align: TextAlign,
    pub text: String,
    pub color: String,
    /// Lines wrap at this width (sticky notes, box labels).
    pub wrap: Option<f64>,
    /// A new text typed into this box becomes its label.
    pub host: Option<String>,
}

/// Text sizes offered in the inspector (Small, Medium, Large, Extra Large).
/// Small (14, labels in shapes, the default), Medium, Large, Extra Large.
pub const FONT_SIZES: [f64; 4] = [14.0, 20.0, 28.0, 36.0];

pub struct Editor {
    pub doc: Document,
    pub selection: Vec<String>,
    pub tool: Tool,
    /// The last-used style; new shapes take it.
    pub style: Style,
    pub font_size: f64,
    pub camera: Camera,
    gesture: Gesture,
    /// Shapes changing in the current gesture (drawn live, kept out of the cached world scene).
    pub live: HashSet<String>,
    /// Shapes the eraser has touched in this drag (drawn dimmed until the drag ends).
    pub erasing: HashSet<String>,
    pub text_edit: Option<TextEdit>,
    clipboard: Vec<Element>,
    pastes: u32,
    /// Committed elements not yet handed to the store.
    pub saved: Vec<Element>,
    /// Something outside `live` changed: the cached world scene must be rebuilt.
    pub scene_changed: bool,
    /// A slider is being dragged: style changes stay in one open transaction.
    continuous: bool,
    /// Bumped whenever selection, tool, style or the undo stack change (the Swift side polls it).
    pub ui_version: u64,
    seed: oc_render::SplitMix,
    /// The shape a line end being drawn or dragged would attach to.
    bind_hover: Option<String>,
    /// The side middle the dragged (or aimed) line end snapped to.
    bind_anchor: Option<Point>,
    /// Snap to the grid (a preference, on by default).
    pub snap: bool,
    /// ⌘ is held: this drag ignores the grid.
    pub snap_bypass: bool,
    /// The group the user double-clicked into: clicks select inside it.
    entered_group: Option<String>,
    /// A new sticky note to start typing into (the Swift side takes it after the click).
    pub text_request: Option<String>,
}

/// Pointer tolerance and handle sizes, in view points.
pub const HIT_TOLERANCE: f64 = 6.0;
pub const HANDLE_REACH: f64 = 8.0;
pub const FRAME_PAD: f64 = 4.0;
pub const ROTATE_OFFSET: f64 = 22.0;
/// Below this size in view points a drag counts as a click and draws nothing.
const MIN_DRAG: f64 = 3.0;

fn ids(elements: &[Element]) -> Vec<String> {
    elements.iter().map(|e| e.id.clone()).collect()
}

fn snap(angle: f64, step: f64) -> f64 {
    (angle / step).round() * step
}

/// A copy of `e` as a new shape: new id and z, version 1.
fn clone_as_new(e: &Element, z: String) -> Element {
    let mut n = e.clone();
    n.id = new_id();
    n.z = z;
    n.version = 1;
    n.version_nonce = oc_model::element::nonce();
    n.updated_at = oc_model::element::now_ms();
    n.is_deleted = false;
    n
}

impl Editor {
    pub fn new(scene: Scene) -> Self {
        Self {
            doc: Document::new(scene),
            selection: Vec::new(),
            tool: Tool::Select,
            style: Style::default(),
            font_size: FONT_SIZES[0],
            camera: Camera::default(),
            gesture: Gesture::None,
            live: HashSet::new(),
            erasing: HashSet::new(),
            text_edit: None,
            clipboard: Vec::new(),
            pastes: 0,
            saved: Vec::new(),
            scene_changed: true,
            continuous: false,
            ui_version: 1,
            seed: oc_render::SplitMix(oc_model::element::nonce() as u64 | 1),
            bind_hover: None,
            bind_anchor: None,
            snap: true,
            snap_bypass: false,
            entered_group: None,
            text_request: None,
        }
    }

    fn touch_ui(&mut self) {
        self.ui_version += 1;
    }

    fn snapping(&self) -> bool {
        self.snap && !self.snap_bypass
    }

    /// `p` on the nearest grid point when snapping.
    fn grid(&self, p: Point) -> Point {
        if self.snapping() {
            let g = oc_render::theme::GRID;
            Point::new((p.x / g).round() * g, (p.y / g).round() * g)
        } else {
            p
        }
    }

    fn tolerance(&self) -> f64 {
        HIT_TOLERANCE / self.camera.zoom
    }

    fn new_style(&mut self) -> Style {
        Style { seed: self.seed.next_u64() & 0x7fff_ffff, ..self.style.clone() }
    }

    fn commit(&mut self) {
        let saved = self.doc.commit();
        if !saved.is_empty() {
            self.scene_changed = true;
        }
        self.saved.extend(saved);
        self.live.clear();
        self.touch_ui();
    }

    pub fn set_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            self.cancel_gesture();
            self.tool = tool;
            if tool != Tool::Select {
                self.selection.clear();
            }
            self.touch_ui();
        }
    }

    pub fn selected(&self) -> Vec<&Element> {
        self.selection.iter().filter_map(|id| self.doc.scene.get(id)).filter(|e| !e.is_deleted).collect()
    }

    fn set_selection(&mut self, ids: Vec<String>) {
        if ids != self.selection {
            self.selection = ids;
            self.touch_ui();
        }
    }

    /// Drops ids of shapes that no longer exist (after undo, erase, …).
    fn prune_selection(&mut self) {
        let live: Vec<String> = self.selected().iter().map(|e| e.id.clone()).collect();
        self.set_selection(live);
    }

    // MARK: Selection frame and handles

    pub fn frame(&self) -> Option<Frame> {
        let sel = self.selected();
        match sel.as_slice() {
            [] => None,
            [e] => {
                if let Kind::Line { points } | Kind::Arrow { points } = &e.kind {
                    if points.len() == 2 || (points.len() > 2 && e.style.arrow_type == oc_model::ArrowType::Elbow) {
                        let p = e.world_points();
                        return Some(Frame::Line { start: p[0], end: p[p.len() - 1] });
                    }
                }
                let pad = FRAME_PAD / self.camera.zoom;
                let r = e.local_rect().inflate(pad, pad);
                let t = e.transform();
                let corners = [
                    t * Point::new(r.x0, r.y0),
                    t * Point::new(r.x1, r.y0),
                    t * Point::new(r.x1, r.y1),
                    t * Point::new(r.x0, r.y1),
                ];
                Some(Frame::Box { corners, angle: e.angle })
            }
            many => {
                let pad = FRAME_PAD / self.camera.zoom;
                let b = many
                    .iter()
                    .map(|e| e.transform().transform_rect_bbox(e.local_rect()))
                    .reduce(|a, b| a.union(b))?
                    .inflate(pad, pad);
                let corners = [Point::new(b.x0, b.y0), Point::new(b.x1, b.y0), Point::new(b.x1, b.y1), Point::new(b.x0, b.y1)];
                Some(Frame::Box { corners, angle: 0.0 })
            }
        }
    }

    /// Handles of the selection in view points.
    pub fn handles(&self) -> Vec<(Handle, Point)> {
        let cam = self.camera;
        match self.frame() {
            None => Vec::new(),
            Some(Frame::Line { start, end }) => {
                let mut v = vec![(Handle::Start, cam.to_screen(start)), (Handle::End, cam.to_screen(end))];
                if let Some((m, _)) = self.selected().first().and_then(|e| self.mid_handle(e)) {
                    v.push((Handle::Mid, cam.to_screen(m)));
                }
                v
            }
            Some(Frame::Box { corners, .. }) => {
                let c: Vec<Point> = corners.iter().map(|p| cam.to_screen(*p)).collect();
                let mid = |a: Point, b: Point| a.midpoint(b);
                let mut v = vec![
                    (Handle::NW, c[0]),
                    (Handle::NE, c[1]),
                    (Handle::SE, c[2]),
                    (Handle::SW, c[3]),
                ];
                let (w, h) = (c[0].distance(c[1]), c[1].distance(c[2]));
                if w > 3.0 * HANDLE_REACH {
                    v.push((Handle::N, mid(c[0], c[1])));
                    v.push((Handle::S, mid(c[2], c[3])));
                }
                if h > 3.0 * HANDLE_REACH {
                    v.push((Handle::E, mid(c[1], c[2])));
                    v.push((Handle::W, mid(c[3], c[0])));
                }
                let up = c[0] - c[3];
                let up = if up.hypot() > 1e-9 { up.normalize() } else { Vec2::new(0.0, -1.0) };
                v.push((Handle::Rotate, mid(c[0], c[1]) + up * ROTATE_OFFSET));
                v
            }
        }
    }

    fn handle_at(&self, screen: Point) -> Option<Handle> {
        let hs = self.handles();
        // Rotate first (it sits apart), then corners, then edges.
        hs.iter()
            .filter(|(_, p)| p.distance(screen) <= HANDLE_REACH)
            .min_by(|a, b| a.1.distance(screen).total_cmp(&b.1.distance(screen)))
            .map(|(h, _)| *h)
    }

    fn frame_contains(&self, world: Point) -> bool {
        match self.frame() {
            Some(Frame::Box { corners, .. }) if self.selection.len() > 1 => {
                let r = Rect::from_points(corners[0], corners[2]);
                r.contains(world)
            }
            _ => false,
        }
    }

    pub fn hover(&self, screen: Point) -> Hover {
        if self.tool == Tool::Select {
            if let Some(h) = self.handle_at(screen) {
                let angle = match self.frame() {
                    Some(Frame::Box { angle, .. }) => angle,
                    _ => 0.0,
                };
                return Hover::Handle { handle: h, angle };
            }
            let w = self.camera.to_world(screen);
            if self.doc.scene.hit(w, self.tolerance()).is_some() || self.frame_contains(w) {
                return Hover::Shape;
            }
        }
        Hover::Canvas
    }

    // MARK: Pointer input

    pub fn pointer_down(&mut self, screen: Point, shift: bool, pressure: f64, has_pressure: bool) {
        self.cancel_gesture();
        let p = self.camera.to_world(screen);
        match self.tool {
            Tool::Select => self.select_down(screen, p, shift),
            Tool::Rectangle | Tool::Ellipse | Tool::Diamond => {
                let p = self.grid(p);
                let kind = match self.tool {
                    Tool::Rectangle => Kind::Rectangle,
                    Tool::Ellipse => Kind::Ellipse,
                    _ => Kind::Diamond,
                };
                let style = self.new_style();
                let e = Element::new(kind.clone(), Rect::from_points(p, p), style, self.doc.scene.next_z());
                self.doc.begin(&format!("Draw {}", kind.name()));
                let id = e.id.clone();
                self.doc.put(e);
                self.live.insert(id.clone());
                self.gesture = Gesture::Create { id, start: p };
            }
            Tool::Frame => {
                let p = self.grid(p);
                let kind = Kind::Frame { name: self.next_frame_name() };
                let style = Style { fill_style: FillStyle::None, look: Look::Clean, ..self.new_style() };
                let e = Element::new(kind, Rect::from_points(p, p), style, self.bottom_z());
                self.doc.begin("Add Frame");
                let id = e.id.clone();
                self.doc.put(e);
                self.live.insert(id.clone());
                self.gesture = Gesture::Create { id, start: p };
            }
            Tool::Sticky => {
                let p = self.grid(p);
                let kind = Kind::Sticky { text: String::new(), font_size: geom::STICKY_FONT_SIZE };
                let style = Style {
                    fill: geom::STICKY_FILL.into(),
                    fill_style: FillStyle::Solid,
                    stroke: geom::STICKY_INK.into(),
                    look: Look::Clean,
                    ..self.new_style()
                };
                let e = Element::new(kind, Rect::from_points(p, p), style, self.doc.scene.next_z());
                self.doc.begin("Add Sticky Note");
                let id = e.id.clone();
                self.doc.put(e);
                self.live.insert(id.clone());
                self.gesture = Gesture::Create { id, start: p };
            }
            Tool::Arrow | Tool::Line => {
                let (p, target) = self.end_target(p, "", None);
                let pts = vec![[p.x, p.y], [p.x, p.y]];
                let kind = if self.tool == Tool::Arrow { Kind::Arrow { points: pts } } else { Kind::Line { points: pts } };
                let style = Style { fill_style: FillStyle::None, ..self.new_style() };
                let mut e = Element::new(kind.clone(), Rect::ZERO, style, self.doc.scene.next_z());
                self.doc.begin(&format!("Draw {}", kind.name()));
                let id = e.id.clone();
                self.bind_end_at(&mut e, false, p, target);
                self.doc.put(e);
                self.live.insert(id.clone());
                self.gesture = Gesture::Create { id, start: p };
            }
            Tool::Pen => {
                let kind = Kind::Freedraw { points: vec![[p.x, p.y, pressure.clamp(0.0, 1.0)]], simulate_pressure: !has_pressure };
                let style = Style { fill_style: FillStyle::None, look: Look::Clean, stroke_style: StrokeStyle::Solid, ..self.new_style() };
                let e = Element::new(kind, Rect::ZERO, style, self.doc.scene.next_z());
                self.doc.begin("Draw");
                let id = e.id.clone();
                self.doc.put(e);
                self.live.insert(id.clone());
                self.gesture = Gesture::Pen { id };
            }
            Tool::Eraser => {
                self.gesture = Gesture::Erase { last: p };
                self.erase_segment(p, p);
            }
            Tool::Text => {}
        }
    }

    fn select_down(&mut self, screen: Point, p: Point, shift: bool) {
        if let Some(handle) = self.handle_at(screen) {
            let originals: Vec<Element> = self.selected().into_iter().cloned().collect();
            self.live = originals.iter().map(|e| e.id.clone()).collect();
            match handle {
                Handle::Mid => {
                    let Some((_, seg)) = self.mid_handle(&originals[0]) else { return };
                    self.doc.begin("Edit Line");
                    self.gesture = Gesture::Mid { id: originals[0].id.clone(), seg };
                }
                Handle::Start | Handle::End => {
                    self.doc.begin("Edit Line");
                    self.gesture = Gesture::Endpoint { end: handle == Handle::End, original: originals[0].clone() };
                }
                Handle::Rotate => {
                    let Some(Frame::Box { corners, .. }) = self.frame() else { return };
                    let center = corners[0].midpoint(corners[2]);
                    let v = p - center;
                    self.doc.begin("Rotate");
                    self.gesture = Gesture::Rotate { center, start_angle: v.y.atan2(v.x), originals };
                }
                _ => {
                    let (frame, angle, center) = if let [e] = originals.as_slice() {
                        (e.local_rect(), e.angle, e.center())
                    } else {
                        let b = originals
                            .iter()
                            .map(|e| e.transform().transform_rect_bbox(e.local_rect()))
                            .reduce(|a, b| a.union(b))
                            .unwrap_or_default();
                        (b, 0.0, b.center())
                    };
                    // Where in the handle the pointer grabbed it, so the edge doesn't jump to it.
                    let f = Rect::from_center_size(center, frame.size());
                    let hx = match handle {
                        Handle::E | Handle::NE | Handle::SE => f.x1,
                        Handle::W | Handle::NW | Handle::SW => f.x0,
                        _ => f.center().x,
                    };
                    let hy = match handle {
                        Handle::S | Handle::SE | Handle::SW => f.y1,
                        Handle::N | Handle::NE | Handle::NW => f.y0,
                        _ => f.center().y,
                    };
                    let grab = Affine::rotate_about(-angle, center) * p - Point::new(hx, hy);
                    self.doc.begin("Resize");
                    self.gesture = Gesture::Resize { handle, originals, frame, angle, center, grab };
                }
            }
            return;
        }
        let hit = self.doc.scene.hit(p, self.tolerance()).map(|e| e.id.clone());
        if let Some(id) = &hit {
            self.leave_group_unless(std::slice::from_ref(id));
        } else if !self.frame_contains(p) {
            self.entered_group = None;
        }
        match hit {
            Some(id) => {
                // A grouped shape brings its whole group.
                let ids = self.expand(&id);
                let was_selected = self.selection.contains(&id);
                if shift {
                    let mut sel = self.selection.clone();
                    if was_selected {
                        sel.retain(|x| !ids.contains(x));
                        self.set_selection(sel);
                        return;
                    }
                    sel.extend(ids.into_iter().filter(|x| !self.selection.contains(x)));
                    self.set_selection(sel);
                } else if !was_selected {
                    self.set_selection(ids);
                }
                self.start_move(p, (was_selected && !shift).then_some(id));
            }
            None if !shift && self.frame_contains(p) => self.start_move(p, None),
            None => {
                let base = if shift { self.selection.clone() } else { Vec::new() };
                self.set_selection(base.clone());
                self.gesture = Gesture::Marquee { start: p, current: p, base };
            }
        }
    }

    fn start_move(&mut self, p: Point, clicked: Option<String>) {
        let mut originals: Vec<Element> = self.selected().into_iter().filter(|e| !e.locked).cloned().collect();
        // A frame carries its shapes.
        originals.extend(self.frame_children(&ids(&originals)));
        self.live = originals.iter().map(|e| e.id.clone()).collect();
        self.doc.begin("Move");
        self.gesture = Gesture::Move { start: p, originals, moved: false, clicked };
    }

    pub fn pointer_drag(&mut self, screen: Point, shift: bool, pressure: f64) {
        let p = self.camera.to_world(screen);
        let zoom = self.camera.zoom;
        let gesture = std::mem::replace(&mut self.gesture, Gesture::None);
        let gesture = match gesture {
            Gesture::Create { id, start } => {
                if let Some(mut e) = self.doc.scene.get(&id).cloned() {
                    match &mut e.kind {
                        Kind::Line { points } | Kind::Arrow { points } => {
                            let other = e.start_binding.as_ref().map(|b| b.element_id.clone());
                            let (mut end, mut target) = self.end_target(p, &id, other.as_deref());
                            if shift {
                                self.bind_anchor = None;
                                let v = p - start;
                                let a = snap(v.y.atan2(v.x), PI / 4.0);
                                end = start + Vec2::from_angle(a) * v.hypot();
                                target = self.bind_candidate(end, &id, other.as_deref());
                            }
                            *points = vec![[start.x, start.y], [end.x, end.y]];
                            e.x = 0.0;
                            e.y = 0.0;
                            e.normalize_points();
                            self.bind_hover = target.clone();
                            self.bind_end_at(&mut e, true, end, target);
                            self.route(&mut e);
                        }
                        _ => {
                            let mut end = self.grid(p);
                            if shift {
                                let v = end - start;
                                let s = v.x.abs().max(v.y.abs());
                                end = start + Vec2::new(s.copysign(v.x), s.copysign(v.y));
                            }
                            let r = Rect::from_points(start, end);
                            e.x = r.x0;
                            e.y = r.y0;
                            e.width = r.width();
                            e.height = r.height();
                        }
                    }
                    self.doc.put(e);
                }
                Gesture::Create { id, start }
            }
            Gesture::Pen { id } => {
                if let Some(mut e) = self.doc.scene.get(&id).cloned() {
                    let (x, y) = (e.x, e.y);
                    if let Kind::Freedraw { points, .. } = &mut e.kind {
                        let last = points.last().map(|q| Point::new(q[0] + x, q[1] + y));
                        // Skip points closer than half a view point: they add nothing.
                        if last.is_none_or(|l| l.distance(p) * zoom >= 0.5) {
                            points.push([p.x - x, p.y - y, pressure.clamp(0.0, 1.0)]);
                            e.normalize_points();
                            self.doc.put(e);
                        }
                    }
                }
                Gesture::Pen { id }
            }
            Gesture::Move { start, originals, moved, clicked } => {
                let mut d = p - start;
                let moved = moved || d.hypot() * zoom >= MIN_DRAG;
                if self.snapping() {
                    // Snap the selection's top-left corner; the shapes keep their offsets.
                    if let Some(b) = originals.iter().map(|e| e.transform().transform_rect_bbox(e.local_rect())).reduce(|a, b| a.union(b)) {
                        let o = b.origin();
                        d = self.grid(o + d) - o;
                    }
                }
                if moved {
                    for o in &originals {
                        let mut e = o.clone();
                        e.x += d.x;
                        e.y += d.y;
                        self.doc.put(e);
                    }
                    self.follow(&ids(&originals));
                }
                Gesture::Move { start, originals, moved, clicked }
            }
            Gesture::Marquee { start, base, .. } => {
                let r = Rect::from_points(start, p);
                let mut sel = base.clone();
                let inside = self.doc.scene.in_rect(r);
                for id in &inside {
                    // A group joins when all of it is inside.
                    let ids = self.expand(id);
                    if ids.iter().all(|x| inside.contains(x)) {
                        for x in ids {
                            if !sel.contains(&x) {
                                sel.push(x);
                            }
                        }
                    }
                }
                self.set_selection(sel);
                Gesture::Marquee { start, current: p, base }
            }
            Gesture::Resize { handle, originals, frame, angle, center, grab } => {
                let mut h = p - (Affine::rotate(angle) * grab.to_point()).to_vec2();
                if angle.abs() < 1e-9 {
                    h = self.grid(h);
                }
                self.resize(handle, &originals, frame, angle, center, h, shift);
                self.follow(&ids(&originals));
                Gesture::Resize { handle, originals, frame, angle, center, grab }
            }
            Gesture::Rotate { center, start_angle, originals } => {
                let v = p - center;
                let mut delta = v.y.atan2(v.x) - start_angle;
                if shift {
                    // Snap the resulting angle of the first shape to 15°.
                    let a0 = originals.first().map(|e| e.angle).unwrap_or(0.0);
                    delta = snap(a0 + delta, PI / 12.0) - a0;
                }
                let rot = Affine::rotate_about(delta, center);
                for o in &originals {
                    let mut e = o.clone();
                    let c = rot * o.center();
                    e.x = c.x - e.width / 2.0;
                    e.y = c.y - e.height / 2.0;
                    e.angle = (o.angle + delta).rem_euclid(2.0 * PI);
                    self.doc.put(e);
                }
                self.follow(&ids(&originals));
                Gesture::Rotate { center, start_angle, originals }
            }
            Gesture::Endpoint { end, original } => {
                let pts = original.world_points();
                let (mut a, mut b) = (pts[0], pts[pts.len() - 1]);
                let fixed = if end { a } else { b };
                let other_id = if end { &original.start_binding } else { &original.end_binding };
                let other_id = other_id.as_ref().map(|b| b.element_id.clone());
                let (mut q, _) = self.end_target(p, &original.id, other_id.as_deref());
                if shift {
                    self.bind_anchor = None;
                    let v = p - fixed;
                    q = fixed + Vec2::from_angle(snap(v.y.atan2(v.x), PI / 4.0)) * v.hypot();
                }
                if end {
                    b = q;
                } else {
                    a = q;
                }
                // Start from the line as it is now (its bindings may have changed in this drag).
                let mut e = self.doc.scene.get(&original.id).cloned().unwrap_or_else(|| original.clone());
                e.set_world_points(&[a, b]);
                let other = if end { &e.start_binding } else { &e.end_binding };
                let other = other.as_ref().map(|b| b.element_id.clone());
                let target = self.bind_candidate(q, &e.id, other.as_deref());
                self.bind_hover = target.clone();
                self.bind_end_at(&mut e, end, q, target);
                self.route(&mut e);
                self.doc.put(e);
                Gesture::Endpoint { end, original }
            }
            Gesture::Mid { id, seg } => {
                if let Some(mut e) = self.doc.scene.get(&id).cloned() {
                    let v = if seg.moves_x { p.x } else { p.y };
                    if (seg.hi - seg.lo).abs() > 1e-6 {
                        e.elbow_mid = Some((v - seg.lo) / (seg.hi - seg.lo));
                        self.route(&mut e);
                        self.doc.put(e);
                    }
                }
                Gesture::Mid { id, seg }
            }
            Gesture::Erase { last } => {
                self.erase_segment(last, p);
                Gesture::Erase { last: p }
            }
            Gesture::None => Gesture::None,
        };
        self.gesture = gesture;
    }

    #[allow(clippy::too_many_arguments)]
    fn resize(&mut self, handle: Handle, originals: &[Element], frame: Rect, angle: f64, center: Point, p: Point, shift: bool) {
        // Work in the frame's own (unrotated) coordinates around its centre.
        let to_local = Affine::rotate_about(-angle, center);
        let to_world = Affine::rotate_about(angle, center);
        let f = Rect::from_center_size(center, frame.size());
        let q = to_local * p;
        let (mut x0, mut y0, mut x1, mut y1) = (f.x0, f.y0, f.x1, f.y1);
        match handle {
            Handle::E | Handle::NE | Handle::SE => x1 = q.x,
            Handle::W | Handle::NW | Handle::SW => x0 = q.x,
            _ => {}
        }
        match handle {
            Handle::S | Handle::SE | Handle::SW => y1 = q.y,
            Handle::N | Handle::NE | Handle::NW => y0 = q.y,
            _ => {}
        }
        let corner = matches!(handle, Handle::NE | Handle::NW | Handle::SE | Handle::SW);
        // Box labels don't scale: they rewrap to the box's new size.
        let pairs = labels::label_pairs(originals);
        let is_label = |i: usize| pairs.iter().any(|&(_, t)| t == i);
        let has_text = originals.iter().enumerate().any(|(i, e)| matches!(e.kind, Kind::Text { .. }) && !is_label(i));
        // Pictures keep their proportions (Shift frees them).
        let has_image = originals.iter().any(|e| matches!(e.kind, Kind::Image { .. }));
        let min = 1.0 / self.camera.zoom;
        let (fw, fh) = (f.width().max(1e-6), f.height().max(1e-6));
        let mut sx = ((x1 - x0) / fw).abs().max(min / fw);
        let mut sy = ((y1 - y0) / fh).abs().max(min / fh);
        if (shift != has_image || has_text) && corner {
            let s = sx.max(sy);
            sx = s;
            sy = s;
        }
        if (has_text || (has_image && !shift)) && !corner {
            // Text scales uniformly: an edge handle scales both ways.
            let s = if matches!(handle, Handle::E | Handle::W) { sx } else { sy };
            sx = s;
            sy = s;
        }
        // The anchor is the opposite side of the dragged handle.
        let ax = match handle {
            Handle::E | Handle::NE | Handle::SE => f.x0,
            Handle::W | Handle::NW | Handle::SW => f.x1,
            _ => f.center().x,
        };
        let ay = match handle {
            Handle::S | Handle::SE | Handle::SW => f.y0,
            Handle::N | Handle::NE | Handle::NW => f.y1,
            _ => f.center().y,
        };
        let anchor = Point::new(ax, ay);
        for (i, o) in originals.iter().enumerate() {
            if is_label(i) {
                continue;
            }
            let c_local = to_local * o.center();
            let c_new = to_world * Point::new(anchor.x + (c_local.x - anchor.x) * sx, anchor.y + (c_local.y - anchor.y) * sy);
            let (w, h) = (o.width * sx, o.height * sy);
            let mut e = o.clone();
            if let Kind::Text { text, font_size, align, wrap, .. } = &mut e.kind {
                *font_size = (o.kind_font_size() * sy).max(4.0);
                *wrap = wrap.map(|w| w * sy);
                let t = text::layout_wrapped(text, *font_size, *align, *wrap);
                e.width = t.width;
                e.height = t.height;
                e.x = c_new.x - t.width / 2.0;
                e.y = c_new.y - t.height / 2.0;
            } else {
                e.set_box(Rect::from_center_size(c_new, (w, h)));
            }
            self.doc.put(e);
        }
        for &(b, t) in &pairs {
            if let Some(nb) = self.doc.scene.get(&originals[b].id).cloned() {
                let mut label = originals[t].clone();
                labels::fit_label(&nb, &mut label);
                self.doc.put(label);
            }
        }
    }

    fn erase_segment(&mut self, a: Point, b: Point) {
        let tol = self.tolerance().max(4.0 / self.camera.zoom);
        let r = Rect::from_points(a, b).inflate(tol, tol);
        let hits: Vec<String> = self
            .doc
            .scene
            .query(r)
            .into_iter()
            .map(|i| self.doc.scene.at(i))
            .filter(|e| !e.locked && geom::segment_hits(e, a, b, tol))
            .map(|e| e.id.clone())
            .collect();
        self.erasing.extend(hits);
    }

    pub fn pointer_up(&mut self, screen: Point, shift: bool, pressure: f64) {
        self.pointer_drag(screen, shift, pressure);
        self.bind_hover = None;
        self.bind_anchor = None;
        let zoom = self.camera.zoom;
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::Create { id, start } => {
                let mut big = self.doc.scene.get(&id).is_some_and(|e| e.width.max(e.height) * zoom >= MIN_DRAG);
                if let Some(mut e) = self.doc.scene.get(&id).cloned().filter(|e| matches!(e.kind, Kind::Sticky { .. })) {
                    // A click places a 200 pt note centred on it; a small drag gets at least 80 pt.
                    if !big {
                        e.set_box(Rect::from_center_size(start, (200.0, 200.0)));
                    } else {
                        e.width = e.width.max(80.0);
                        e.height = e.height.max(80.0);
                    }
                    self.doc.put(e);
                    self.text_request = Some(id.clone());
                    big = true;
                }
                if big {
                    if self.doc.scene.get(&id).is_some_and(Self::is_frame) {
                        self.adopt(&id);
                    } else {
                        self.update_frames(std::slice::from_ref(&id));
                    }
                    self.commit();
                    self.set_selection(vec![id]);
                    self.tool = Tool::Select;
                    self.touch_ui();
                } else {
                    self.doc.cancel();
                    self.live.clear();
                }
            }
            Gesture::Pen { .. } => self.commit(),
            Gesture::Move { moved, clicked, .. } => {
                if moved {
                    // Moved shapes join or leave frames (a frame's own shapes stay with it).
                    let sel = self.selection.clone();
                    self.update_frames(&sel);
                    self.commit();
                } else {
                    self.doc.cancel();
                    self.live.clear();
                    // A plain click on a shape inside a multi-selection selects just that shape.
                    if let Some(id) = clicked {
                        let ids = self.expand(&id);
                        self.set_selection(ids);
                    }
                }
            }
            Gesture::Resize { .. } | Gesture::Rotate { .. } | Gesture::Endpoint { .. } | Gesture::Mid { .. } => self.commit(),
            Gesture::Erase { .. } => {
                if !self.erasing.is_empty() {
                    self.doc.begin("Erase");
                    let ids: Vec<String> = self.erasing.drain().collect();
                    let mut ids = self.with_labels(ids);
                    ids.sort();
                    self.unbind_deleted(&ids);
                    for id in ids {
                        self.doc.delete(&id);
                    }
                    self.commit();
                    self.prune_selection();
                }
            }
            Gesture::Marquee { .. } | Gesture::None => {}
        }
    }

    /// The marquee rectangle in world units while one is being dragged.
    pub fn marquee(&self) -> Option<Rect> {
        match &self.gesture {
            Gesture::Marquee { start, current, .. } => Some(Rect::from_points(*start, *current)),
            _ => None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        !matches!(self.gesture, Gesture::None)
    }

    /// Abandons the current gesture and restores what it changed.
    pub fn cancel_gesture(&mut self) {
        self.bind_hover = None;
        self.bind_anchor = None;
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::None | Gesture::Marquee { .. } => {}
            Gesture::Erase { .. } => self.erasing.clear(),
            _ => {
                let restored = self.doc.cancel();
                if !restored.is_empty() {
                    self.scene_changed = true;
                }
            }
        }
        self.live.clear();
    }

    /// Esc: cancel a gesture, else leave the tool, else clear the selection.
    pub fn escape(&mut self) {
        if self.is_dragging() {
            self.cancel_gesture();
        } else if self.tool != Tool::Select {
            self.set_tool(Tool::Select);
        } else if let Some(g) = self.entered_group.take() {
            // Up one level: the entered group is selected again.
            let members = self.members(&g);
            self.entered_group = members.first().and_then(|id| {
                let e = self.doc.scene.get(id)?;
                let k = e.group_ids.iter().position(|x| *x == g)?;
                e.group_ids.get(k + 1).cloned()
            });
            self.set_selection(members);
        } else {
            self.set_selection(Vec::new());
        }
        self.touch_ui();
    }

    // MARK: Commands

    fn end_continuous(&mut self) {
        if self.continuous {
            self.continuous = false;
            self.commit();
        }
    }

    /// A right-click: the shape under the pointer becomes the selection unless it is already in it.
    pub fn select_for_menu(&mut self, screen: Point) {
        if self.tool != Tool::Select || self.is_dragging() {
            return;
        }
        let p = self.camera.to_world(screen);
        match self.doc.scene.hit(p, self.tolerance()).map(|e| e.id.clone()) {
            Some(id) if !self.selection.contains(&id) => self.set_selection(vec![id]),
            Some(_) => {}
            None if self.frame_contains(p) => {}
            None => self.set_selection(Vec::new()),
        }
    }

    pub fn select_all(&mut self) {
        self.cancel_gesture();
        self.tool = Tool::Select;
        let ids = self.doc.scene.live().map(|e| e.id.clone()).collect();
        self.set_selection(ids);
        self.touch_ui();
    }

    pub fn delete_selection(&mut self) {
        let ids: Vec<String> = self.selected().iter().map(|e| e.id.clone()).collect();
        if ids.is_empty() {
            return;
        }
        let ids = self.with_labels(ids);
        self.doc.begin("Delete");
        self.unbind_deleted(&ids);
        for id in &ids {
            self.doc.delete(id);
        }
        self.commit();
        self.set_selection(Vec::new());
    }

    /// Copies of `elements` (in z order) above everything, moved by `offset`.
    fn insert_copies(&mut self, mut elements: Vec<Element>, offset: Vec2, label: &str) {
        if elements.is_empty() {
            return;
        }
        elements.sort_by(|a, b| a.z.cmp(&b.z));
        let top = self.doc.scene.all().last().map(|e| e.z.clone());
        let keys = zindex::n_keys_between(top.as_deref(), None, elements.len());
        self.doc.begin(label);
        let mut ids = Vec::new();
        let mut copies = Vec::new();
        let mut map = HashMap::new();
        for (e, z) in elements.iter().zip(keys) {
            let mut n = clone_as_new(e, z);
            n.x += offset.x;
            n.y += offset.y;
            map.insert(e.id.clone(), n.id.clone());
            ids.push(n.id.clone());
            copies.push(n);
        }
        // Copied lines stay bound only to shapes copied with them; copied groups are new groups.
        Self::remap_bindings(&mut copies, &map);
        Self::remap_groups(&mut copies);
        let mut loose = Vec::new();
        for c in &mut copies {
            if let Some(f) = c.frame_id.take() {
                c.frame_id = map.get(&f).cloned();
                if c.frame_id.is_none() {
                    loose.push(c.id.clone());
                }
            }
        }
        for n in copies {
            self.doc.put(n);
        }
        self.update_frames(&loose);
        self.commit();
        self.tool = Tool::Select;
        self.set_selection(ids);
    }

    /// Adds copies of `elements` with their bounds centred on view point `at` (an import or a
    /// dropped file).
    pub fn insert_elements(&mut self, elements: Vec<Element>, at: Point, label: &str) {
        let elements: Vec<Element> = elements.into_iter().filter(|e| !e.is_deleted).collect();
        let Some(b) = Scene::from_elements(elements.clone()).bounds() else { return };
        let c = self.camera.to_world(at);
        self.insert_copies(elements, c - b.center(), label);
    }

    pub fn duplicate(&mut self) {
        let mut sel: Vec<Element> = self.selected().into_iter().cloned().collect();
        sel.extend(self.frame_children(&ids(&sel)));
        self.insert_copies(sel, Vec2::new(16.0, 16.0), "Duplicate");
    }

    pub fn copy(&mut self) -> usize {
        self.clipboard = self.selected().into_iter().cloned().collect();
        let kids = self.frame_children(&ids(&self.clipboard));
        self.clipboard.extend(kids);
        self.pastes = 0;
        self.clipboard.len()
    }

    pub fn cut(&mut self) {
        if self.copy() > 0 {
            self.doc.begin("Cut");
            let sel: Vec<String> = self.selected().iter().map(|e| e.id.clone()).collect();
            self.unbind_deleted(&sel);
            for id in sel {
                self.doc.delete(&id);
            }
            self.commit();
            self.set_selection(Vec::new());
        }
    }

    pub fn can_paste(&self) -> bool {
        !self.clipboard.is_empty()
    }

    pub fn paste(&mut self) {
        self.pastes += 1;
        let d = 16.0 * self.pastes as f64;
        self.insert_copies(self.clipboard.clone(), Vec2::new(d, d), "Paste");
    }

    /// Moves the selection by (dx, dy) world units; repeated nudges stay one undo step.
    pub fn nudge(&mut self, dx: f64, dy: f64) {
        let sel: Vec<Element> = self.selected().into_iter().filter(|e| !e.locked).cloned().collect();
        if sel.is_empty() {
            return;
        }
        self.doc.begin("Move");
        let sel_ids = ids(&sel);
        let mut sel = sel;
        sel.extend(self.frame_children(&sel_ids));
        let moved = ids(&sel);
        for mut e in sel {
            e.x += dx;
            e.y += dy;
            self.doc.put(e);
        }
        self.follow(&moved);
        self.update_frames(&sel_ids);
        self.commit();
    }

    pub fn undo(&mut self) -> Option<String> {
        self.cancel_gesture();
        self.continuous = false;
        let (label, saved) = self.doc.undo()?;
        self.saved.extend(saved);
        self.scene_changed = true;
        self.prune_selection();
        self.touch_ui();
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        self.cancel_gesture();
        let (label, saved) = self.doc.redo()?;
        self.saved.extend(saved);
        self.scene_changed = true;
        self.prune_selection();
        self.touch_ui();
        Some(label)
    }

    /// Deletes every shape (one undo step).
    pub fn clear(&mut self) {
        self.cancel_gesture();
        let ids: Vec<String> = self.doc.scene.live().map(|e| e.id.clone()).collect();
        self.doc.begin("Clear Canvas");
        for id in ids {
            self.doc.delete(&id);
        }
        self.commit();
        self.set_selection(Vec::new());
    }

    /// Adds a picture of `size` points centred at view point `screen` (fitted to 800 pt), selects it.
    pub fn add_image(&mut self, file_id: &str, size: (f64, f64), screen: Point) -> String {
        self.cancel_gesture();
        let (mut w, mut h) = (size.0.max(1.0), size.1.max(1.0));
        let fit = (800.0 / w.max(h)).min(1.0);
        w *= fit;
        h *= fit;
        let c = self.camera.to_world(screen);
        let style = Style { fill_style: FillStyle::None, ..self.new_style() };
        let e = Element::new(Kind::Image { file_id: file_id.to_string() }, Rect::from_center_size(c, (w, h)), style, self.doc.scene.next_z());
        let id = e.id.clone();
        self.doc.begin("Add Image");
        self.doc.put(e);
        self.commit();
        self.tool = Tool::Select;
        self.set_selection(vec![id.clone()]);
        id
    }

    /// File ids of pictures on the canvas.
    pub fn image_files(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .doc
            .scene
            .live()
            .filter_map(|e| if let Kind::Image { file_id } = &e.kind { Some(file_id.clone()) } else { None })
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// Adds many shapes as one undo step (benchmarks, tests).
    pub fn insert(&mut self, elements: Vec<Element>, label: &str) {
        self.doc.begin(label);
        for e in elements {
            self.doc.put(e);
        }
        self.commit();
    }

    // MARK: Style

    /// The style the inspector shows: the first selected shape's, else the last-used one.
    pub fn shown_style(&self) -> (Style, f64) {
        match self.selected().first() {
            Some(e) => (e.style.clone(), e.kind_font_size_or(self.font_size)),
            None => (self.style.clone(), self.font_size),
        }
    }

    /// Changes the last-used style and every selected shape. While a slider is dragged
    /// (`begin_continuous`), all changes stay one undo step.
    pub fn apply_style(&mut self, label: &str, f: impl Fn(&mut Style)) {
        f(&mut self.style);
        let sel: Vec<Element> = self.selected().into_iter().cloned().collect();
        if !sel.is_empty() {
            if !(self.continuous && self.doc.in_transaction()) {
                self.doc.begin(label);
            }
            for mut e in sel {
                f(&mut e.style);
                self.doc.put(e);
            }
            if self.continuous {
                self.live = self.selection.iter().cloned().collect();
            } else {
                self.commit();
            }
        }
        self.touch_ui();
    }

    pub fn begin_continuous(&mut self) {
        self.continuous = true;
    }

    pub fn end_continuous_edit(&mut self) {
        self.end_continuous();
    }

    pub fn set_font_size(&mut self, size: f64) {
        self.font_size = size;
        let sel: Vec<Element> = self.selected().into_iter().filter(|e| matches!(e.kind, Kind::Text { .. })).cloned().collect();
        if !sel.is_empty() {
            self.doc.begin("Change Text Size");
            let changed = ids(&sel);
            for mut e in sel {
                let c = e.center();
                if let Kind::Text { font_size, text, align, wrap, .. } = &mut e.kind {
                    *font_size = size;
                    let t = text::layout_wrapped(text, size, *align, *wrap);
                    e.width = t.width;
                    e.height = t.height;
                }
                e.x = c.x - e.width / 2.0;
                e.y = c.y - e.height / 2.0;
                self.doc.put(e);
            }
            // Arrows bound to the texts follow their new size.
            self.follow(&changed);
            self.commit();
        }
        self.touch_ui();
    }

    // MARK: Text

    /// The text shape under a view point, if any.
    pub fn text_at(&self, screen: Point) -> Option<String> {
        let p = self.camera.to_world(screen);
        self.doc
            .scene
            .hit(p, self.tolerance())
            .filter(|e| matches!(e.kind, Kind::Text { .. } | Kind::Sticky { .. }))
            .map(|e| e.id.clone())
    }

    /// Starts typing: into the text `id`, or a new text at `screen` (centred on a box shape when
    /// the point is on one and `in_shape` is set).
    pub fn begin_text(&mut self, id: Option<String>, screen: Point, in_shape: bool) -> Option<TextEdit> {
        self.cancel_gesture();
        self.end_continuous();
        let edit = match id.and_then(|id| self.doc.scene.get(&id).cloned()).filter(|e| !e.is_deleted) {
            Some(e) if matches!(e.kind, Kind::Sticky { .. }) => {
                let Kind::Sticky { text, font_size } = &e.kind else { return None };
                let pad = geom::STICKY_PADDING;
                TextEdit {
                    id: e.id.clone(),
                    is_new: false,
                    anchor: Point::new(e.x + pad, e.y + pad),
                    centered: false,
                    font_size: *font_size,
                    align: TextAlign::Left,
                    text: text.clone(),
                    color: e.style.stroke.clone(),
                    wrap: Some((e.width - 2.0 * pad).max(1.0)),
                    host: None,
                }
            }
            Some(e) => {
                let Kind::Text { text, font_size, align, wrap, .. } = &e.kind else { return None };
                self.style = Style { seed: self.style.seed, ..e.style.clone() };
                TextEdit {
                    id: e.id.clone(),
                    is_new: false,
                    // Wrapped text (a label) is edited centred, at its wrap width.
                    anchor: if wrap.is_some() { e.center() } else { Point::new(e.x, e.y) },
                    centered: wrap.is_some(),
                    font_size: *font_size,
                    align: *align,
                    text: text.clone(),
                    color: e.style.stroke.clone(),
                    wrap: *wrap,
                    host: None,
                }
            }
            None => {
                let p = self.camera.to_world(screen);
                // The topmost box shape whose outline contains the point, filled or not.
                let host = in_shape
                    .then(|| {
                        let probe = Rect::from_center_size(p, (1.0, 1.0));
                        self.doc.scene.query(probe).into_iter().rev().map(|i| self.doc.scene.at(i)).find(|e| {
                            e.kind.is_box() && {
                                use oc_model::kurbo::Shape as _;
                                geom::outline(e).contains(e.transform().inverse() * p)
                            }
                        })
                    })
                    .flatten()
                    .cloned();
                // A box that has a label: edit it.
                if let Some(label) = host.as_ref().and_then(|b| self.label_of(&b.id)).map(|t| t.id.clone()) {
                    return self.begin_text(Some(label), screen, false);
                }
                let (anchor, centered, align, wrap) = match &host {
                    Some(b) => (b.center(), true, TextAlign::Center, Some(labels::label_wrap(b))),
                    None => (Point::new(p.x, p.y - self.font_size * text::LINE_HEIGHT / 2.0), false, TextAlign::Left, None),
                };
                TextEdit {
                    id: new_id(),
                    is_new: true,
                    anchor,
                    centered,
                    font_size: self.font_size,
                    align,
                    text: String::new(),
                    color: self.style.stroke.clone(),
                    wrap,
                    host: host.map(|b| b.id),
                }
            }
        };
        self.set_selection(Vec::new());
        self.text_edit = Some(edit.clone());
        self.scene_changed = true;
        self.touch_ui();
        Some(edit)
    }

    /// Ends typing. Empty text deletes the shape. Returns the shape's id when one remains.
    pub fn commit_text(&mut self, text_value: &str) -> Option<String> {
        let edit = self.text_edit.take()?;
        self.scene_changed = true;
        let trimmed = text_value.trim_end_matches(['\n', ' ']);
        let existing = self.doc.scene.get(&edit.id).cloned();
        if let Some(mut e) = existing.clone().filter(|e| matches!(e.kind, Kind::Sticky { .. })) {
            // A note keeps its card when emptied; it grows to fit its text.
            let Kind::Sticky { text: old, font_size } = &e.kind else { unreachable!() };
            let size = *font_size;
            if old != trimmed {
                let pad = geom::STICKY_PADDING;
                let t = text::layout_wrapped(trimmed, size, TextAlign::Left, Some(e.width - 2.0 * pad));
                e.height = e.height.max(t.height + 2.0 * pad);
                e.kind = Kind::Sticky { text: trimmed.to_string(), font_size: size };
                self.doc.begin("Edit Text");
                self.doc.put(e);
                self.follow(std::slice::from_ref(&edit.id));
                self.commit();
            }
            self.tool = Tool::Select;
            self.set_selection(vec![edit.id.clone()]);
            return Some(edit.id);
        }
        if trimmed.trim().is_empty() {
            if existing.is_some() {
                self.doc.begin("Delete Text");
                self.unbind_deleted(std::slice::from_ref(&edit.id));
                self.doc.delete(&edit.id);
                self.commit();
            }
            self.tool = Tool::Select;
            self.touch_ui();
            return None;
        }
        let t = text::layout_wrapped(trimmed, edit.font_size, edit.align, edit.wrap);
        // A label keeps its place in its box (top, middle or bottom).
        let valign = match existing.as_ref().map(|e| &e.kind) {
            Some(Kind::Text { valign, .. }) => *valign,
            _ => Default::default(),
        };
        let kind = Kind::Text { text: trimmed.to_string(), font_size: edit.font_size, align: edit.align, wrap: edit.wrap, valign };
        let (x, y) = if edit.centered {
            (edit.anchor.x - t.width / 2.0, edit.anchor.y - t.height / 2.0)
        } else {
            (edit.anchor.x, edit.anchor.y)
        };
        let e = match existing {
            Some(mut e) => {
                if matches!(&e.kind, Kind::Text { text, .. } if text == trimmed) {
                    self.tool = Tool::Select;
                    self.set_selection(vec![e.id.clone()]);
                    return Some(e.id);
                }
                // Keep the box's centre for centred text, its left edge otherwise.
                let c = e.center();
                e.kind = kind;
                if edit.align == TextAlign::Center {
                    e.x = c.x - t.width / 2.0;
                } else if edit.align == TextAlign::Right {
                    e.x = e.x + e.width - t.width;
                }
                e.width = t.width;
                e.height = t.height;
                self.doc.begin("Edit Text");
                e
            }
            None => {
                let style = Style { fill_style: FillStyle::None, ..self.new_style() };
                let mut e = Element::new(kind, Rect::new(x, y, x + t.width, y + t.height), style, self.doc.scene.next_z());
                e.id = edit.id.clone();
                self.doc.begin("Add Text");
                // Typed into a box: it becomes the box's label (their own innermost group).
                if let Some(mut b) = edit.host.as_ref().and_then(|h| self.doc.scene.get(h)).filter(|b| !b.is_deleted).cloned() {
                    let g = new_id();
                    b.group_ids.insert(0, g.clone());
                    e.group_ids = b.group_ids.clone();
                    e.frame_id = b.frame_id.clone();
                    self.doc.put(b);
                }
                e
            }
        };
        let mut e = e;
        if let Some(b) = edit.host.clone().or_else(|| self.label_host(&e.id).map(|b| b.id.clone())) {
            if let Some(b) = self.doc.scene.get(&b).cloned() {
                labels::fit_label(&b, &mut e);
            }
        }
        let id = e.id.clone();
        self.doc.put(e);
        self.follow(std::slice::from_ref(&id));
        self.commit();
        self.tool = Tool::Select;
        self.set_selection(vec![id.clone()]);
        Some(id)
    }

    pub fn cancel_text(&mut self) {
        if self.text_edit.take().is_some() {
            self.scene_changed = true;
            self.touch_ui();
        }
    }

    // MARK: Camera

    /// `view`: the visible part of the view (beside the sidebar and inspector), in points.
    pub fn fit(&mut self, view: Rect) {
        let bounds = if self.selection.is_empty() {
            self.doc.scene.bounds()
        } else {
            self.selected().iter().map(|e| e.world_bounds()).reduce(|a, b| a.union(b))
        };
        let Some(b) = bounds else {
            self.camera = Camera { pan: view.center().to_vec2(), zoom: 1.0 };
            return;
        };
        let margin = 64.0;
        let zoom = ((view.width() - 2.0 * margin) / b.width().max(1.0))
            .min((view.height() - 2.0 * margin) / b.height().max(1.0))
            .clamp(MIN_ZOOM, 1.0_f64.max(MIN_ZOOM));
        let c = b.center();
        let vc = view.center();
        self.camera = Camera { pan: Vec2::new(vc.x - c.x * zoom, vc.y - c.y * zoom), zoom };
    }
}

trait FontSizeExt {
    fn kind_font_size(&self) -> f64;
    fn kind_font_size_or(&self, default: f64) -> f64;
}

impl FontSizeExt for Element {
    fn kind_font_size(&self) -> f64 {
        self.kind_font_size_or(20.0)
    }
    fn kind_font_size_or(&self, default: f64) -> f64 {
        match &self.kind {
            Kind::Text { font_size, .. } => *font_size,
            _ => default,
        }
    }
}

/// Element ids changing right now with how opaque to draw them (0 = not at all).
pub fn alpha_overrides(ed: &Editor) -> HashMap<String, f32> {
    let mut m: HashMap<String, f32> = ed.erasing.iter().map(|id| (id.clone(), 0.3)).collect();
    if let Some(t) = &ed.text_edit {
        // A sticky note's card stays (its text is left out); a text is hidden while typed.
        let sticky = ed.doc.scene.get(&t.id).is_some_and(|e| matches!(e.kind, Kind::Sticky { .. }));
        m.insert(t.id.clone(), if sticky { 1.0 } else { 0.0 });
    }
    m
}

pub mod agent;
pub mod labels;
mod connect;
mod arrange;
mod frames;
pub use arrange::{AlignTo, Order};
mod group;
#[cfg(test)]
mod tests;

pub use connect::BIND_DISTANCE;
