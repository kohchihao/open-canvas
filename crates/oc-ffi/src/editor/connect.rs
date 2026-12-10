//! Connectors in the editor: binding line and arrow ends to shapes, keeping the shapes'
//! `bound_elements` in step, and re-routing bound lines when their shapes change.
//!
//! The geometry lives in `oc_model::connect`; this decides when to use it. Every change goes
//! through the open document transaction, so it undoes with the gesture that caused it.

use std::collections::HashSet;

use oc_model::connect::{self, ElbowEnd, ElbowRoute, MidSegment};
use oc_model::kurbo::{Point, Rect};
use oc_model::{ArrowType, Arrowhead, Binding, Element, Kind, Style};

use super::Editor;

/// How close (in view points) an end must come to a shape to attach to it.
pub const BIND_DISTANCE: f64 = 8.0;

/// How close (in view points) a line end must come to the middle of a shape's side to snap onto it.
pub const ANCHOR_SNAP: f64 = 14.0;

impl Editor {
    /// Where a line end dragged to `world` goes, and the shape it attaches to: exactly onto the
    /// middle of a side when near one, else the point itself on a shape, else the grid.
    pub(super) fn end_target(&mut self, world: Point, line: &str, other: Option<&str>) -> (Point, Option<String>) {
        let radius = ANCHOR_SNAP / self.camera.zoom;
        if let Some((t, a)) = connect::nearest_anchor(&self.doc.scene, world, radius, line, other) {
            let id = t.id.clone();
            self.bind_anchor = Some(a);
            return (a, Some(id));
        }
        self.bind_anchor = None;
        match self.bind_candidate(world, line, other) {
            Some(t) => (world, Some(t)),
            None => (self.grid(world), None),
        }
    }

    /// With the Arrow or Line tool and no button down: the shape (and side middle) a line started
    /// at `screen` would attach to, shown before pressing. True when that changed.
    pub fn aim(&mut self, screen: Point) -> bool {
        let before = (self.bind_hover.clone(), self.bind_anchor);
        if matches!(self.tool, super::Tool::Arrow | super::Tool::Line) && matches!(self.gesture, super::Gesture::None) {
            let (_, target) = self.end_target(self.camera.to_world(screen), "", None);
            self.bind_hover = target;
        } else if matches!(self.gesture, super::Gesture::None) {
            self.bind_hover = None;
            self.bind_anchor = None;
        }
        before != (self.bind_hover.clone(), self.bind_anchor)
    }

    /// The side middle a dragged line end has snapped to, if any.
    pub fn bind_anchor(&self) -> Option<Point> {
        self.bind_hover.as_ref().and(self.bind_anchor)
    }

    /// The shape a line end dragged to `world` would attach to (not the line itself, nor `other`,
    /// the shape its other end is on).
    pub(super) fn bind_candidate(&self, world: Point, line: &str, other: Option<&str>) -> Option<String> {
        let tol = BIND_DISTANCE / self.camera.zoom;
        connect::bind_target(&self.doc.scene, world, tol, line)
            .filter(|t| Some(t.id.as_str()) != other)
            .map(|t| t.id.clone())
    }

    /// Sets (or clears) one end's binding on `line` (not yet put) and updates the
    /// `bound_elements` of the shapes it leaves and joins.
    pub(super) fn set_end(&mut self, line: &mut Element, end: bool, binding: Option<Binding>) {
        let slot = if end { &mut line.end_binding } else { &mut line.start_binding };
        let old = slot.as_ref().map(|b| b.element_id.clone());
        let new = binding.as_ref().map(|b| b.element_id.clone());
        *slot = binding;
        if old == new {
            return;
        }
        let other = if end { &line.start_binding } else { &line.end_binding };
        let other = other.as_ref().map(|b| b.element_id.clone());
        if let Some(old) = old {
            // Still bound there by the other end: keep it listed.
            if other.as_deref() != Some(old.as_str()) {
                self.unlist(&old, &line.id);
            }
        }
        if let Some(new) = new {
            if let Some(mut s) = self.doc.scene.get(&new).cloned() {
                if !s.bound_elements.contains(&line.id) {
                    s.bound_elements.push(line.id.clone());
                    self.doc.put(s);
                }
            }
        }
    }

    fn unlist(&mut self, shape: &str, line: &str) {
        if let Some(mut s) = self.doc.scene.get(shape).cloned() {
            if s.bound_elements.iter().any(|x| x == line) {
                s.bound_elements.retain(|x| x != line);
                self.doc.put(s);
            }
        }
    }

    /// Binds the end of `line` at `world` to `target` (or unbinds it when `None`).
    pub(super) fn bind_end_at(&mut self, line: &mut Element, end: bool, world: Point, target: Option<String>) {
        let binding = target.and_then(|id| {
            let t = self.doc.scene.get(&id)?;
            Some(Binding { element_id: id, focus: connect::focus_of(t, world), gap: connect::gap_for(t) })
        });
        self.set_end(line, end, binding);
    }

    fn target(&self, b: &Option<Binding>) -> Option<&Element> {
        let b = b.as_ref()?;
        self.doc.scene.get(&b.element_id).filter(|e| connect::can_bind(e))
    }

    /// Puts the line's bound ends on their shapes (and lays out an elbow route). Free ends stay.
    pub(super) fn route(&self, line: &mut Element) {
        if !line.is_connector() {
            return;
        }
        let pts = line.world_points();
        if pts.len() < 2 {
            return;
        }
        let (s_free, e_free) = (pts[0], pts[pts.len() - 1]);
        let st = self.target(&line.start_binding);
        let et = self.target(&line.end_binding);
        if st.is_none() && et.is_none() && line.style.arrow_type == ArrowType::Straight {
            return;
        }
        // Where each end aims: the bound point inside its shape, else the free end itself.
        let s_ref = match (st, &line.start_binding) {
            (Some(t), Some(b)) => connect::focus_point(t, b.focus),
            _ => s_free,
        };
        let e_ref = match (et, &line.end_binding) {
            (Some(t), Some(b)) => connect::focus_point(t, b.focus),
            _ => e_free,
        };
        let new = match line.style.arrow_type {
            ArrowType::Straight => {
                let mut p = pts.clone();
                let n = p.len();
                let s_toward = if n > 2 { pts[1] } else { e_ref };
                let e_toward = if n > 2 { pts[n - 2] } else { s_ref };
                if let (Some(t), Some(b)) = (st, &line.start_binding) {
                    p[0] = connect::edge_point(t, s_toward, s_ref, b.gap);
                }
                if let (Some(t), Some(b)) = (et, &line.end_binding) {
                    p[n - 1] = connect::edge_point(t, e_toward, e_ref, b.gap);
                }
                p
            }
            ArrowType::Elbow => match self.elbow_route(line) {
                Some(r) => r.points,
                None => return,
            },
        };
        line.set_world_points(&new);
    }

    /// The elbow route `line` takes between its ends (bound or free) as they are now.
    pub(super) fn elbow_route(&self, line: &Element) -> Option<ElbowRoute> {
        let pts = line.world_points();
        if pts.len() < 2 {
            return None;
        }
        let (s_free, e_free) = (pts[0], pts[pts.len() - 1]);
        let st = self.target(&line.start_binding).zip(line.start_binding.as_ref());
        let et = self.target(&line.end_binding).zip(line.end_binding.as_ref());
        let s_ref = st.map_or(s_free, |(t, b)| connect::focus_point(t, b.focus));
        let e_ref = et.map_or(e_free, |(t, b)| connect::focus_point(t, b.focus));
        let end = |bound: Option<(&Element, &Binding)>, free: Point, other: Point| match bound {
            Some((t, b)) => {
                let bbox = t.transform().transform_rect_bbox(t.local_rect());
                let side = connect::bound_side(t, b.focus, bbox, other);
                let at = connect::focus_point(t, b.focus);
                ElbowEnd { point: connect::side_point(bbox, side, at, b.gap), dir: side.dir(), bbox: Some(bbox) }
            }
            None => ElbowEnd { point: free, dir: connect::axis_dir(other - free), bbox: None },
        };
        let (a, b) = (end(st, s_free, e_ref), end(et, e_free, s_ref));
        // A middle segment the person placed stays where they put it.
        if line.elbow_mid.is_some() {
            return Some(connect::elbow(a, b, line.elbow_mid));
        }
        let skip: Vec<&str> = [line.id.as_str()].into_iter().chain(st.map(|(t, _)| t.id.as_str())).chain(et.map(|(t, _)| t.id.as_str())).collect();
        let obstacles = self.route_obstacles(a, b, &skip);
        Some(connect::elbow_around(a, b, None, &obstacles))
    }

    /// The shapes near an elbow route's ends that it should go around: boxes, notes, pictures
    /// (not texts, lines, drawings or frames), nearest first, at most `connect::MAX_OBSTACLES`.
    fn route_obstacles(&self, a: ElbowEnd, b: ElbowEnd, skip: &[&str]) -> Vec<Rect> {
        let mut area = Rect::from_points(a.point, b.point);
        for r in [a.bbox, b.bbox].into_iter().flatten() {
            area = area.union(r);
        }
        let reach = 200.0;
        let centre = area.center();
        let mut found: Vec<(f64, Rect)> = self
            .doc
            .scene
            .query(area.inflate(reach, reach))
            .into_iter()
            .map(|i| self.doc.scene.at(i))
            .filter(|e| {
                !e.is_deleted
                    && !skip.contains(&e.id.as_str())
                    && matches!(e.kind, Kind::Rectangle | Kind::Ellipse | Kind::Diamond | Kind::Sticky { .. } | Kind::Image { .. })
            })
            .map(|e| {
                let r = e.transform().transform_rect_bbox(e.local_rect());
                (r.center().distance(centre), r)
            })
            // A shape around an end (say, a big box holding both) is not in the way.
            .filter(|(_, r)| !r.contains(a.point) && !r.contains(b.point))
            .collect();
        found.sort_by(|x, y| x.0.total_cmp(&y.0));
        found.into_iter().take(connect::MAX_OBSTACLES).map(|(_, r)| r).collect()
    }

    /// The draggable middle segment of a selected elbow line: its handle in world units.
    pub(super) fn mid_handle(&self, line: &Element) -> Option<(Point, MidSegment)> {
        if !line.is_connector() || line.style.arrow_type != ArrowType::Elbow {
            return None;
        }
        let r = self.elbow_route(line)?;
        let m = r.mid?;
        let (a, b) = (*r.points.get(m.index)?, *r.points.get(m.index + 1)?);
        Some((a.midpoint(b), m))
    }

    /// Changes the selected lines to straight or elbow, re-routing them (one undo step).
    pub fn set_arrow_type(&mut self, t: ArrowType) {
        self.style.arrow_type = t;
        let sel: Vec<Element> = self.selected().into_iter().filter(|e| e.is_connector()).cloned().collect();
        if !sel.is_empty() {
            self.doc.begin("Change Arrow Type");
            for mut e in sel {
                e.style.arrow_type = t;
                e.elbow_mid = None;
                let p = e.world_points();
                e.set_world_points(&[p[0], p[p.len() - 1]]);
                self.route(&mut e);
                self.doc.put(e);
            }
            self.commit();
        }
        self.touch_ui();
    }

    /// Gives the selected arrows a head at the start too, or only at the end (one undo step).
    /// Both keep an end head (an arrow if they had none); a new start head is the end's kind.
    /// Lines are left alone.
    pub fn set_start_head(&mut self, on: bool) {
        let heads = |s: &Style| {
            let end = s.end_head.or(Some(Arrowhead::Arrow));
            (if on { s.start_head.or(end) } else { None }, end)
        };
        (self.style.start_head, self.style.end_head) = heads(&self.style);
        let sel: Vec<Element> = self
            .selected()
            .into_iter()
            .filter(|e| matches!(e.kind, Kind::Arrow { .. }) && heads(&e.style) != (e.style.start_head, e.style.end_head))
            .cloned()
            .collect();
        if !sel.is_empty() {
            self.doc.begin("Change Arrowheads");
            for mut e in sel {
                (e.style.start_head, e.style.end_head) = heads(&e.style);
                self.doc.put(e);
            }
            self.commit();
        }
        self.touch_ui();
    }

    /// Re-routes `line` and puts it, drawing it live while a gesture runs.
    fn put_routed(&mut self, mut line: Element) {
        self.route(&mut line);
        if self.is_dragging() && self.live.insert(line.id.clone()) {
            self.scene_changed = true;
        }
        self.doc.put(line);
    }

    /// After the shapes in `moved` changed in the open transaction: lines bound to them follow,
    /// and a moved line lets go of shapes that stayed where they were.
    pub(super) fn follow(&mut self, moved: &[String]) {
        let set: HashSet<&str> = moved.iter().map(|s| s.as_str()).collect();
        let mut lines: Vec<String> = Vec::new();
        for id in moved {
            let Some(e) = self.doc.scene.get(id) else { continue };
            if e.is_connector() {
                lines.push(id.clone());
            }
            lines.extend(e.bound_elements.iter().cloned());
        }
        // Elbow arrows a moved shape now stands in the way of go around it.
        let mut near = Vec::new();
        for id in moved {
            let Some(e) = self.doc.scene.get(id).filter(|e| !e.is_connector() && !e.is_deleted) else { continue };
            if !matches!(e.kind, Kind::Rectangle | Kind::Ellipse | Kind::Diamond | Kind::Sticky { .. } | Kind::Image { .. }) {
                continue;
            }
            let r = e.world_bounds().inflate(connect::CLEARANCE, connect::CLEARANCE);
            for i in self.doc.scene.query(r) {
                let l = self.doc.scene.at(i);
                if l.is_connector() && l.style.arrow_type == ArrowType::Elbow && (l.start_binding.is_some() || l.end_binding.is_some()) {
                    near.push(l.id.clone());
                }
            }
        }
        lines.extend(near);
        let mut seen = HashSet::new();
        lines.retain(|id| seen.insert(id.clone()));
        for id in lines {
            let Some(mut line) = self.doc.scene.get(&id).cloned() else { continue };
            if line.is_deleted || !line.is_connector() {
                continue;
            }
            if set.contains(id.as_str()) {
                for end in [false, true] {
                    let b = if end { &line.end_binding } else { &line.start_binding };
                    if b.as_ref().is_some_and(|b| !set.contains(b.element_id.as_str())) {
                        self.set_end(&mut line, end, None);
                    }
                }
            }
            self.put_routed(line);
        }
    }

    /// Before shapes in `ids` are deleted: lines bound to them let go (keeping where they are),
    /// and deleted lines leave their shapes' lists.
    pub(super) fn unbind_deleted(&mut self, ids: &[String]) {
        let set: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
        for id in ids {
            let Some(e) = self.doc.scene.get(id).cloned() else { continue };
            for line_id in &e.bound_elements {
                if set.contains(line_id.as_str()) {
                    continue;
                }
                let Some(mut line) = self.doc.scene.get(line_id).cloned() else { continue };
                for end in [false, true] {
                    let b = if end { &line.end_binding } else { &line.start_binding };
                    if b.as_ref().is_some_and(|b| b.element_id == *id) {
                        if end { line.end_binding = None } else { line.start_binding = None }
                    }
                }
                self.doc.put(line);
            }
            if e.is_connector() {
                for b in [&e.start_binding, &e.end_binding].into_iter().flatten() {
                    if !set.contains(b.element_id.as_str()) {
                        self.unlist(&b.element_id, id);
                    }
                }
            }
        }
        // Shapes in a deleted frame stay, outside any frame.
        self.release_children(ids);
    }

    /// Copies keep their bindings only to shapes copied with them.
    pub(super) fn remap_bindings(copies: &mut [Element], map: &std::collections::HashMap<String, String>) {
        for c in copies {
            for b in [&mut c.start_binding, &mut c.end_binding] {
                *b = b.take().and_then(|x| Some(Binding { element_id: map.get(&x.element_id)?.clone(), ..x }));
            }
            c.bound_elements = c.bound_elements.iter().filter_map(|id| map.get(id).cloned()).collect();
        }
    }

    /// The shape a line end being dragged would attach to (drawn highlighted).
    pub fn bind_hover(&self) -> Option<&Element> {
        self.bind_hover.as_ref().and_then(|id| self.doc.scene.get(id))
    }
}
