//! What agents do to the open canvas: add, change and delete shapes described as compact JSON.
//!
//! Every call is checked whole before anything changes, then applied as one labelled undo step
//! ("Added by Claude Code"). The person's selection and tool are left as they are.

use std::collections::HashMap;

use oc_model::connect;
use oc_model::kurbo::{Point, Rect};
use oc_model::{ArrowType, Arrowhead, Binding, Corners, Element, FillStyle, Kind, Look, StrokeStyle, Style, TextAlign, geom};
use oc_render::text;
use serde_json::{Map, Value, json};

use super::{Editor, clone_as_new};

/// At most this many shapes per call.
pub const MAX_ELEMENTS: usize = 2000;

/// An error an agent sees: a protocol code (see `oc_agent::proto::code`) and a message that says
/// which element and field.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self { code: "invalid_params", message: message.into() }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self { code: "not_found", message: message.into() }
    }
}

type R<T> = Result<T, ApiError>;

// MARK: Reading fields

struct Fields<'a> {
    o: &'a Map<String, Value>,
    /// "elements[3]" for messages.
    at: String,
}

impl<'a> Fields<'a> {
    fn new(v: &'a Value, at: String) -> R<Self> {
        let o = v.as_object().ok_or_else(|| ApiError::invalid(format!("{at}: expected an object")))?;
        Ok(Self { o, at })
    }

    fn err(&self, field: &str, what: &str) -> ApiError {
        ApiError::invalid(format!("{}.{field}: {what}", self.at))
    }

    fn has(&self, k: &str) -> bool {
        self.o.get(k).is_some_and(|v| !v.is_null())
    }

    fn num(&self, k: &str) -> R<Option<f64>> {
        match self.o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => match v.as_f64() {
                Some(n) if n.is_finite() && n.abs() < 1e7 => Ok(Some(n)),
                _ => Err(self.err(k, "expected a number")),
            },
        }
    }

    fn size(&self, k: &str) -> R<Option<f64>> {
        match self.num(k)? {
            Some(n) if n < 1.0 => Err(self.err(k, "must be at least 1")),
            n => Ok(n),
        }
    }

    fn str(&self, k: &str) -> R<Option<&'a str>> {
        match self.o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str())),
            Some(_) => Err(self.err(k, "expected a string")),
        }
    }

    fn bool(&self, k: &str) -> R<Option<bool>> {
        match self.o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(self.err(k, "expected true or false")),
        }
    }

    fn one_of<T: Copy>(&self, k: &str, options: &[(&str, T)]) -> R<Option<T>> {
        let Some(s) = self.str(k)? else { return Ok(None) };
        let s = s.to_ascii_lowercase().replace('-', "_");
        options.iter().find(|(n, _)| *n == s).map(|(_, t)| Some(*t)).ok_or_else(|| {
            let names: Vec<&str> = options.iter().map(|(n, _)| *n).collect();
            self.err(k, &format!("expected one of {}", names.join(", ")))
        })
    }

    fn color(&self, k: &str) -> R<Option<String>> {
        let Some(s) = self.str(k)? else { return Ok(None) };
        let hex = s.trim().trim_start_matches('#');
        let ok = matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit());
        if !ok {
            return Err(self.err(k, "expected a colour like #1f1f21"));
        }
        let hex = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.to_string() };
        Ok(Some(format!("#{}", hex.to_ascii_lowercase())))
    }

    fn points(&self, k: &str) -> R<Option<Vec<Point>>> {
        let Some(v) = self.o.get(k).filter(|v| !v.is_null()) else { return Ok(None) };
        let arr = v.as_array().ok_or_else(|| self.err(k, "expected [[x, y], …]"))?;
        let mut out = Vec::with_capacity(arr.len());
        for p in arr {
            let xy = p.as_array().filter(|a| a.len() == 2).ok_or_else(|| self.err(k, "expected [[x, y], …]"))?;
            let (Some(x), Some(y)) = (xy[0].as_f64(), xy[1].as_f64()) else { return Err(self.err(k, "expected numbers")) };
            if !x.is_finite() || !y.is_finite() {
                return Err(self.err(k, "expected numbers"));
            }
            out.push(Point::new(x, y));
        }
        if out.len() < 2 {
            return Err(self.err(k, "needs at least 2 points"));
        }
        Ok(Some(out))
    }

    /// An arrow end: "id", {"id": …} or {"ref": …}. Returns (is_ref, name).
    fn end(&self, k: &str) -> R<Option<(bool, String)>> {
        match self.o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some((false, s.clone()))),
            Some(Value::Object(o)) => {
                if let Some(r) = o.get("ref").and_then(Value::as_str) {
                    Ok(Some((true, r.to_string())))
                } else if let Some(id) = o.get("id").and_then(Value::as_str) {
                    Ok(Some((false, id.to_string())))
                } else {
                    Err(self.err(k, "expected a shape id, {\"id\": …} or {\"ref\": …}"))
                }
            }
            Some(_) => Err(self.err(k, "expected a shape id, {\"id\": …} or {\"ref\": …}")),
        }
    }
}

const FILLS: &[(&str, FillStyle)] =
    &[("none", FillStyle::None), ("solid", FillStyle::Solid), ("hachure", FillStyle::Hachure), ("cross_hatch", FillStyle::CrossHatch)];
const DASHES: &[(&str, StrokeStyle)] = &[("solid", StrokeStyle::Solid), ("dashed", StrokeStyle::Dashed), ("dotted", StrokeStyle::Dotted)];
const LOOKS: &[(&str, Look)] = &[("clean", Look::Clean), ("sketchy", Look::Sketchy)];
const CORNERS: &[(&str, Corners)] = &[("round", Corners::Round), ("sharp", Corners::Sharp)];
const ALIGNS: &[(&str, TextAlign)] = &[("left", TextAlign::Left), ("center", TextAlign::Center), ("centre", TextAlign::Center), ("right", TextAlign::Right)];
const ARROW_TYPES: &[(&str, ArrowType)] = &[("straight", ArrowType::Straight), ("elbow", ArrowType::Elbow)];
/// Which ends have a head: (start, end).
const HEADS: &[(&str, (bool, bool))] = &[("end", (false, true)), ("both", (true, true)), ("start", (true, false)), ("none", (false, false))];

/// Applies the style fields present in `f` to `s`.
fn apply_style(f: &Fields, s: &mut Style) -> R<()> {
    if let Some(c) = f.color("stroke")? {
        s.stroke = c;
    }
    if let Some(c) = f.color("fill")? {
        s.fill = c;
        if s.fill_style == FillStyle::None && !f.has("fill_style") {
            s.fill_style = FillStyle::Solid;
        }
    }
    if let Some(v) = f.one_of("fill_style", FILLS)? {
        s.fill_style = v;
    }
    if let Some(w) = f.num("stroke_width")? {
        if !(0.5..=16.0).contains(&w) {
            return Err(f.err("stroke_width", "must be between 0.5 and 16"));
        }
        s.stroke_width = w;
    }
    if let Some(v) = f.one_of("stroke_style", DASHES)? {
        s.stroke_style = v;
    }
    if let Some(v) = f.one_of("look", LOOKS)? {
        s.look = v;
    }
    if let Some(o) = f.num("opacity")? {
        if !(0.0..=1.0).contains(&o) {
            return Err(f.err("opacity", "must be between 0 and 1"));
        }
        s.opacity = o;
    }
    if let Some(v) = f.one_of("corners", CORNERS)? {
        s.corners = v;
    }
    if let Some(v) = f.one_of("arrow_type", ARROW_TYPES)? {
        s.arrow_type = v;
    }
    if let Some((start, end)) = f.one_of("arrowheads", HEADS)? {
        // An end keeps the kind it has; a new head is an arrow.
        s.start_head = start.then(|| s.start_head.unwrap_or(Arrowhead::Arrow));
        s.end_head = end.then(|| s.end_head.unwrap_or(Arrowhead::Arrow));
    }
    Ok(())
}

fn text_kind_size(t: &str, size: f64, align: TextAlign) -> (f64, f64) {
    let l = text::layout(t, size, align);
    (l.width.max(1.0), l.height.max(1.0))
}

/// What add_elements returns: the new ids in order, and by ref.
#[derive(Debug, Default)]
pub struct Added {
    pub ids: Vec<String>,
    pub refs: HashMap<String, String>,
}

/// A connector waiting for its shapes: index in the call, its element, and its ends.
struct PendingLine {
    e: Element,
    start: Option<(bool, String)>,
    end: Option<(bool, String)>,
    points: Option<Vec<Point>>,
    at: String,
}

impl Editor {
    fn agent_seed(&mut self) -> u64 {
        self.seed.next_u64() & 0x7fff_ffff
    }

    /// Adds shapes described by `specs` as one undo step labelled `label`.
    pub fn agent_add(&mut self, specs: &[Value], label: &str) -> R<Added> {
        if specs.is_empty() {
            return Err(ApiError::invalid("elements: give at least one shape"));
        }
        if specs.len() > MAX_ELEMENTS {
            return Err(ApiError::invalid(format!("elements: at most {MAX_ELEMENTS} per call")));
        }
        // 1. Check everything and build the shapes (connectors wait for their ends).
        let mut shapes: Vec<(Option<String>, Element)> = Vec::new();
        let mut labels: Vec<(usize, Element)> = Vec::new();
        let mut lines: Vec<(Option<String>, PendingLine)> = Vec::new();
        let mut refs: HashMap<String, usize> = HashMap::new();
        for (i, spec) in specs.iter().enumerate() {
            let f = Fields::new(spec, format!("elements[{i}]"))?;
            let ty = f.str("type")?.ok_or_else(|| f.err("type", "missing"))?.to_ascii_lowercase();
            let r = f.str("ref")?.map(str::to_string);
            if let Some(r) = &r {
                if refs.insert(r.clone(), i).is_some() {
                    return Err(f.err("ref", &format!("\"{r}\" is used twice")));
                }
            }
            let mut style = Style { seed: self.agent_seed(), ..Style::default() };
            let (x, y) = (f.num("x")?.unwrap_or(0.0), f.num("y")?.unwrap_or(0.0));
            let angle = f.num("angle")?.unwrap_or(0.0);
            match ty.as_str() {
                "rectangle" | "ellipse" | "diamond" => {
                    apply_style(&f, &mut style)?;
                    let (w, h) = (f.size("width")?.unwrap_or(160.0), f.size("height")?.unwrap_or(80.0));
                    let kind = match ty.as_str() {
                        "rectangle" => Kind::Rectangle,
                        "ellipse" => Kind::Ellipse,
                        _ => Kind::Diamond,
                    };
                    let mut e = Element::new(kind, Rect::new(x, y, x + w, y + h), style.clone(), String::new());
                    e.angle = angle;
                    e.locked = f.bool("locked")?.unwrap_or(false);
                    if let Some(t) = f.str("label")?.filter(|t| !t.trim().is_empty()) {
                        let size = f.size("font_size")?.unwrap_or(super::FONT_SIZES[0]);
                        let ts = Style { fill_style: FillStyle::None, seed: self.agent_seed(), ..style };
                        let mut te = Element::new(
                            Kind::Text { text: t.to_string(), font_size: size, align: TextAlign::Center, wrap: None, valign: Default::default() },
                            Rect::from_center_size(e.center(), (1.0, 1.0)),
                            ts,
                            String::new(),
                        );
                        super::labels::fit_label(&e, &mut te);
                        let g = oc_model::element::new_id();
                        e.group_ids.push(g.clone());
                        te.group_ids.push(g);
                        labels.push((shapes.len(), te));
                    }
                    shapes.push((r, e));
                }
                "text" => {
                    let t = f.str("text")?.filter(|t| !t.trim().is_empty()).ok_or_else(|| f.err("text", "a text needs words"))?;
                    apply_style(&f, &mut style)?;
                    style.fill_style = FillStyle::None;
                    let size = f.size("font_size")?.unwrap_or(super::FONT_SIZES[1]);
                    let align = f.one_of("align", ALIGNS)?.unwrap_or(TextAlign::Left);
                    let (tw, th) = text_kind_size(t, size, align);
                    let mut e = Element::new(Kind::Text { text: t.to_string(), font_size: size, align, wrap: None, valign: Default::default() }, Rect::new(x, y, x + tw, y + th), style, String::new());
                    e.angle = angle;
                    e.locked = f.bool("locked")?.unwrap_or(false);
                    shapes.push((r, e));
                }
                "sticky" | "sticky_note" | "note" => {
                    let t = f.str("text")?.unwrap_or("");
                    style.fill = geom::STICKY_FILL.into();
                    style.fill_style = FillStyle::Solid;
                    apply_style(&f, &mut style)?;
                    let size = f.size("font_size")?.unwrap_or(geom::STICKY_FONT_SIZE);
                    let w = f.size("width")?.unwrap_or(200.0);
                    let pad = geom::STICKY_PADDING;
                    let th = text::layout_wrapped(t, size, TextAlign::Left, Some((w - 2.0 * pad).max(1.0))).height;
                    let h = f.size("height")?.unwrap_or(200.0).max(th + 2.0 * pad);
                    let mut e = Element::new(Kind::Sticky { text: t.to_string(), font_size: size }, Rect::new(x, y, x + w, y + h), style, String::new());
                    e.angle = angle;
                    e.locked = f.bool("locked")?.unwrap_or(false);
                    shapes.push((r, e));
                }
                "frame" => {
                    apply_style(&f, &mut style)?;
                    style.fill_style = FillStyle::None;
                    style.look = Look::Clean;
                    let (w, h) = (f.size("width")?.unwrap_or(400.0), f.size("height")?.unwrap_or(300.0));
                    let name = f.str("name")?.map(str::to_string).unwrap_or_else(|| self.next_frame_name());
                    let mut e = Element::new(Kind::Frame { name }, Rect::new(x, y, x + w, y + h), style, String::new());
                    e.locked = f.bool("locked")?.unwrap_or(false);
                    shapes.push((r, e));
                }
                "line" | "arrow" => {
                    apply_style(&f, &mut style)?;
                    let start = f.end("start")?;
                    let end = f.end("end")?;
                    let points = f.points("points")?;
                    if points.is_none() && (start.is_none() || end.is_none()) {
                        return Err(f.err("points", "a line or arrow needs points, or both start and end"));
                    }
                    let kind = if ty == "arrow" { Kind::Arrow { points: vec![[0.0, 0.0], [1.0, 0.0]] } } else { Kind::Line { points: vec![[0.0, 0.0], [1.0, 0.0]] } };
                    let mut e = Element::new(kind, Rect::new(0.0, 0.0, 1.0, 0.0), style, String::new());
                    e.locked = f.bool("locked")?.unwrap_or(false);
                    lines.push((r, PendingLine { e, start, end, points, at: f.at.clone() }));
                }
                "freedraw" | "image" => return Err(f.err("type", &format!("{ty} shapes can't be added by agents"))),
                other => {
                    return Err(f.err("type", &format!("unknown type \"{other}\"; expected rectangle, ellipse, diamond, text, sticky, frame, line or arrow")));
                }
            }
        }
        // Ends must name a box-like shape: from this call (ref) or on the canvas (id).
        let mut ref_ids: HashMap<String, String> = HashMap::new();
        let mut by_ref: HashMap<String, &Element> = HashMap::new();
        for (r, e) in &shapes {
            if let Some(r) = r {
                ref_ids.insert(r.clone(), e.id.clone());
                by_ref.insert(r.clone(), e);
            }
        }
        for (r, l) in &lines {
            if let Some(r) = r {
                ref_ids.insert(r.clone(), l.e.id.clone());
            }
        }
        let resolve = |l: &PendingLine, which: &str, end: &Option<(bool, String)>| -> R<Option<String>> {
            let Some((is_ref, name)) = end else { return Ok(None) };
            let target = if *is_ref {
                let e = by_ref.get(name).ok_or_else(|| ApiError::invalid(format!("{}.{which}: no shape with ref \"{name}\" in this call", l.at)))?;
                (*e).clone()
            } else if let Some(e) = by_ref.get(name) {
                // A ref given where an id was expected: accept it.
                (*e).clone()
            } else {
                self.doc
                    .scene
                    .get(name)
                    .filter(|e| !e.is_deleted)
                    .cloned()
                    .ok_or_else(|| ApiError::not_found(format!("{}.{which}: no shape with id \"{name}\" on this canvas", l.at)))?
            };
            if !connect::can_bind(&target) {
                return Err(ApiError::invalid(format!("{}.{which}: arrows attach to boxes, ellipses, diamonds, text, notes, frames and pictures", l.at)));
            }
            Ok(Some(target.id.clone()))
        };
        let mut resolved = Vec::new();
        for (_, l) in &lines {
            resolved.push((resolve(l, "start", &l.start)?, resolve(l, "end", &l.end)?));
        }

        // 2. Apply as one step.
        self.doc.begin(label);
        let mut added = Added::default();
        let mut boxes: Vec<String> = Vec::new();
        let mut frames: Vec<String> = Vec::new();
        let mut label_at: HashMap<usize, Vec<Element>> = HashMap::new();
        for (i, t) in labels {
            label_at.entry(i).or_default().push(t);
        }
        for (i, (r, mut e)) in shapes.into_iter().enumerate() {
            e.z = if Self::is_frame(&e) { self.bottom_z() } else { self.doc.scene.next_z() };
            if Self::is_frame(&e) { frames.push(e.id.clone()) } else { boxes.push(e.id.clone()) }
            added.ids.push(e.id.clone());
            if let Some(r) = r {
                added.refs.insert(r, e.id.clone());
            }
            self.doc.put(e);
            for mut t in label_at.remove(&i).unwrap_or_default() {
                t.z = self.doc.scene.next_z();
                boxes.push(t.id.clone());
                added.ids.push(t.id.clone());
                self.doc.put(t);
            }
        }
        for ((r, l), (start, end)) in lines.into_iter().zip(resolved) {
            let mut e = l.e;
            let centre = |id: &Option<String>, s: &Self| id.as_ref().and_then(|id| s.doc.scene.get(id)).map(|t| t.center());
            let mut pts = l.points.unwrap_or_default();
            let (a, b) = (centre(&start, self), centre(&end, self));
            if pts.len() < 2 {
                pts = vec![a.unwrap_or_default(), b.unwrap_or_default()];
            }
            if let Some(a) = a {
                pts[0] = a;
            }
            if let Some(b) = b {
                let n = pts.len();
                pts[n - 1] = b;
            }
            e.set_world_points(&pts);
            e.z = self.doc.scene.next_z();
            for (is_end, id) in [(false, &start), (true, &end)] {
                if let Some(id) = id {
                    let t = self.doc.scene.get(id).cloned().expect("resolved");
                    let p = if is_end { pts[pts.len() - 1] } else { pts[0] };
                    let binding = Binding { element_id: id.clone(), focus: connect::focus_of(&t, p), gap: connect::gap_for(&t) };
                    self.set_end(&mut e, is_end, Some(binding));
                }
            }
            self.route(&mut e);
            boxes.push(e.id.clone());
            added.ids.push(e.id.clone());
            if let Some(r) = r {
                added.refs.insert(r, e.id.clone());
            }
            self.doc.put(e);
        }
        for f in &frames {
            self.adopt(f);
        }
        self.update_frames(&boxes);
        self.commit();
        let _ = ref_ids;
        Ok(added)
    }

    /// Changes shapes by id (one undo step). Returns how many changed.
    pub fn agent_update(&mut self, updates: &[Value], label: &str) -> R<usize> {
        if updates.is_empty() {
            return Err(ApiError::invalid("updates: give at least one change"));
        }
        if updates.len() > MAX_ELEMENTS {
            return Err(ApiError::invalid(format!("updates: at most {MAX_ELEMENTS} per call")));
        }
        let mut changed: Vec<Element> = Vec::new();
        let mut rebind: Vec<(String, Option<Option<String>>, Option<Option<String>>)> = Vec::new();
        let mut moved_frames: Vec<(String, f64, f64)> = Vec::new();
        // Boxes whose label changes: new words (None: remove it) and an optional size.
        let mut relabel: Vec<(String, Option<String>, Option<f64>)> = Vec::new();
        for (i, u) in updates.iter().enumerate() {
            let f = Fields::new(u, format!("updates[{i}]"))?;
            let id = f.str("id")?.ok_or_else(|| f.err("id", "missing"))?;
            let mut e = changed
                .iter()
                .find(|e| e.id == id)
                .cloned()
                .or_else(|| self.doc.scene.get(id).filter(|e| !e.is_deleted).cloned())
                .ok_or_else(|| ApiError::not_found(format!("updates[{i}].id: no shape with id \"{id}\" on this canvas")))?;
            for k in ["type", "ref"] {
                if f.has(k) {
                    return Err(f.err(k, "can't be changed; delete the shape and add a new one"));
                }
            }
            let (ox, oy) = (e.x, e.y);
            apply_style(&f, &mut e.style)?;
            if let Some(a) = f.num("angle")? {
                e.angle = a;
            }
            if let Some(l) = f.bool("locked")? {
                e.locked = l;
            }
            let is_line = e.is_connector();
            if is_line {
                for k in ["width", "height", "x", "y"] {
                    if f.has(k) {
                        return Err(f.err(k, "lines and arrows move by their points"));
                    }
                }
                let new_points = f.points("points")?;
                if let Some(p) = &new_points {
                    e.set_world_points(p);
                }
                let s = f.end("start")?.map(|(_, n)| n);
                let en = f.end("end")?.map(|(_, n)| n);
                // An explicit null detaches; new points without ends detach both.
                let detach = |k: &str| f.o.get(k).is_some_and(Value::is_null) || (new_points.is_some() && !f.o.contains_key(k));
                let s = if detach("start") { Some(None) } else { s.map(Some) };
                let en = if detach("end") { Some(None) } else { en.map(Some) };
                for (which, t) in [("start", &s), ("end", &en)] {
                    if let Some(Some(tid)) = t {
                        let ok = self.doc.scene.get(tid).filter(|t| !t.is_deleted).is_some_and(connect::can_bind);
                        if !ok {
                            return Err(ApiError::not_found(format!("updates[{i}].{which}: no shape with id \"{tid}\" to attach to")));
                        }
                    }
                }
                if s.is_some() || en.is_some() {
                    rebind.push((e.id.clone(), s, en));
                }
            } else {
                if let Some(x) = f.num("x")? {
                    e.x = x;
                }
                if let Some(y) = f.num("y")? {
                    e.y = y;
                }
                for k in ["points", "start", "end"] {
                    if f.has(k) {
                        return Err(f.err(k, "only lines and arrows have points and ends"));
                    }
                }
            }
            match &mut e.kind {
                Kind::Text { text: t, font_size, align, wrap, .. } => {
                    if f.has("label") {
                        return Err(f.err("label", "a text has `text`; `label` is for boxes"));
                    }
                    for k in ["width", "height"] {
                        if f.has(k) {
                            return Err(f.err(k, "a text's size follows its words and font_size"));
                        }
                    }
                    let c = Point::new(e.x + e.width / 2.0, e.y + e.height / 2.0);
                    if let Some(s) = f.str("text")? {
                        if s.trim().is_empty() {
                            return Err(f.err("text", "can't be empty; delete the shape instead"));
                        }
                        *t = s.to_string();
                    }
                    if let Some(s) = f.size("font_size")? {
                        *font_size = s;
                    }
                    if let Some(a) = f.one_of("align", ALIGNS)? {
                        *align = a;
                    }
                    let l = text::layout_wrapped(t, *font_size, *align, *wrap);
                    let (w, h) = (l.width.max(1.0), l.height.max(1.0));
                    if *align == TextAlign::Center && !f.has("x") && !f.has("y") {
                        e.x = c.x - w / 2.0;
                        e.y = c.y - h / 2.0;
                    }
                    e.width = w;
                    e.height = h;
                }
                Kind::Sticky { text: t, font_size } => {
                    if let Some(s) = f.str("text")? {
                        *t = s.to_string();
                    }
                    if let Some(s) = f.size("font_size")? {
                        *font_size = s;
                    }
                    if let Some(w) = f.size("width")? {
                        e.width = w;
                    }
                    if let Some(h) = f.size("height")? {
                        e.height = h;
                    }
                    let pad = geom::STICKY_PADDING;
                    let th = text::layout_wrapped(t, *font_size, TextAlign::Left, Some((e.width - 2.0 * pad).max(1.0))).height;
                    e.height = e.height.max(th + 2.0 * pad);
                }
                Kind::Frame { name } => {
                    if let Some(n) = f.str("name")? {
                        *name = n.to_string();
                    }
                    if let Some(w) = f.size("width")? {
                        e.width = w;
                    }
                    if let Some(h) = f.size("height")? {
                        e.height = h;
                    }
                    if (e.x, e.y) != (ox, oy) {
                        moved_frames.push((e.id.clone(), e.x - ox, e.y - oy));
                    }
                }
                Kind::Line { .. } | Kind::Arrow { .. } => {}
                _ => {
                    if let Some(w) = f.size("width")? {
                        e.width = w;
                    }
                    if let Some(h) = f.size("height")? {
                        e.height = h;
                    }
                    for k in ["text", "align"] {
                        if f.has(k) {
                            return Err(f.err(k, "a box's words are its `label`"));
                        }
                    }
                    if f.o.contains_key("label") || f.has("font_size") {
                        if !e.kind.is_box() {
                            return Err(f.err(if f.has("label") { "label" } else { "font_size" }, "only rectangles, ellipses and diamonds have a label"));
                        }
                        let words = match f.o.get("label") {
                            Some(_) => f.str("label")?.filter(|t| !t.trim().is_empty()).map(str::to_string),
                            None => match self.label_of(&e.id) {
                                Some(Element { kind: Kind::Text { text, .. }, .. }) => Some(text.clone()),
                                _ => return Err(f.err("font_size", "this box has no label; give `label` too")),
                            },
                        };
                        relabel.retain(|r| r.0 != e.id);
                        relabel.push((e.id.clone(), words, f.size("font_size")?));
                    }
                }
            }
            if !matches!(e.kind, Kind::Frame { .. }) && f.has("name") {
                return Err(f.err("name", "only frames have a name"));
            }
            changed.retain(|c| c.id != e.id);
            changed.push(e);
        }
        // Boxes (and the boxes of changed labels) whose labels re-fit afterwards.
        let ids: Vec<String> = changed.iter().map(|e| e.id.clone()).collect();
        let mut refit: Vec<String> = Vec::new();
        for e in &changed {
            if e.kind.is_box() {
                refit.push(e.id.clone());
            } else if let Some(b) = self.label_host(&e.id) {
                refit.push(b.id.clone());
            }
        }
        refit.extend(relabel.iter().map(|r| r.0.clone()));
        // Apply.
        self.doc.begin(label);
        for e in changed {
            self.doc.put(e);
        }
        for (bid, words, size) in relabel {
            let existing = self.label_of(&bid).cloned();
            match (existing, words) {
                (Some(t), None) => self.doc.delete(&t.id),
                (Some(mut t), Some(w)) => {
                    if let Kind::Text { text, font_size, .. } = &mut t.kind {
                        *text = w;
                        *font_size = size.unwrap_or(*font_size);
                    }
                    self.doc.put(t);
                }
                (None, Some(w)) => {
                    let Some(mut b) = self.doc.scene.get(&bid).cloned() else { continue };
                    let ts = Style { fill_style: FillStyle::None, seed: self.agent_seed(), ..b.style.clone() };
                    let kind = Kind::Text { text: w, font_size: size.unwrap_or(super::FONT_SIZES[0]), align: TextAlign::Center, wrap: None, valign: Default::default() };
                    let mut t = Element::new(kind, Rect::from_center_size(b.center(), (1.0, 1.0)), ts, self.doc.scene.next_z());
                    let g = oc_model::element::new_id();
                    b.group_ids.insert(0, g);
                    t.group_ids = b.group_ids.clone();
                    t.frame_id = b.frame_id.clone();
                    self.doc.put(b);
                    self.doc.put(t);
                }
                (None, None) => {}
            }
        }
        for (fid, dx, dy) in &moved_frames {
            for mut c in self.frame_children(std::slice::from_ref(fid)) {
                if ids.contains(&c.id) {
                    continue;
                }
                c.x += dx;
                c.y += dy;
                self.doc.put(c);
            }
        }
        // Lines changed here without new ends (say, made elbow) take their new route.
        for id in &ids {
            if rebind.iter().any(|r| &r.0 == id) {
                continue;
            }
            let Some(mut line) = self.doc.scene.get(id).filter(|e| e.is_connector()).cloned() else { continue };
            self.route(&mut line);
            self.doc.put(line);
        }
        for (id, s, en) in rebind {
            let Some(mut line) = self.doc.scene.get(&id).cloned() else { continue };
            let pts = line.world_points();
            for (is_end, t) in [(false, s), (true, en)] {
                let Some(t) = t else { continue };
                let binding = t.and_then(|tid| {
                    let target = self.doc.scene.get(&tid)?;
                    let p = if is_end { pts[pts.len() - 1] } else { pts[0] };
                    let p = if target.transform().transform_rect_bbox(target.local_rect()).contains(p) { p } else { target.center() };
                    Some(Binding { element_id: tid.clone(), focus: connect::focus_of(target, p), gap: connect::gap_for(target) })
                });
                self.set_end(&mut line, is_end, binding);
            }
            self.route(&mut line);
            self.doc.put(line);
        }
        // Shapes that moved drag their arrows along (lines changed here keep what was set).
        let mut moved: Vec<String> = ids.iter().filter(|id| self.doc.scene.get(id).is_some_and(|e| !e.is_connector())).cloned().collect();
        for (fid, _, _) in &moved_frames {
            moved.extend(self.frame_children(std::slice::from_ref(fid)).into_iter().map(|c| c.id));
        }
        self.follow(&moved);
        let loose: Vec<String> = ids.iter().filter(|id| self.doc.scene.get(id).is_some_and(|e| !Self::is_frame(e))).cloned().collect();
        self.update_frames(&loose);
        for (fid, _, _) in &moved_frames {
            self.adopt(fid);
        }
        // Labels last: they take their box's place and frame.
        self.refit_labels(&refit);
        self.commit();
        self.prune_selection();
        Ok(ids.len())
    }

    /// Deletes shapes by id (one undo step).
    pub fn agent_delete(&mut self, ids: &[String], label: &str) -> R<usize> {
        if ids.is_empty() {
            return Err(ApiError::invalid("ids: give at least one id"));
        }
        for id in ids {
            if self.doc.scene.get(id).filter(|e| !e.is_deleted).is_none() {
                return Err(ApiError::not_found(format!("ids: no shape with id \"{id}\" on this canvas")));
            }
        }
        // A box goes with its label.
        let mut ids = self.with_labels(ids.to_vec());
        ids.sort();
        ids.dedup();
        self.doc.begin(label);
        self.unbind_deleted(&ids);
        for id in &ids {
            self.doc.delete(id);
        }
        self.commit();
        self.prune_selection();
        Ok(ids.len())
    }

    /// Adds copies of `elements` where they are (an imported scene), as one undo step. Returns the
    /// new ids.
    pub fn agent_insert(&mut self, mut elements: Vec<Element>, label: &str) -> Vec<String> {
        elements.retain(|e| !e.is_deleted);
        if elements.is_empty() {
            return Vec::new();
        }
        elements.sort_by(|a, b| a.z.cmp(&b.z));
        let top = self.doc.scene.all().last().map(|e| e.z.clone());
        let keys = oc_model::zindex::n_keys_between(top.as_deref(), None, elements.len());
        let mut map = HashMap::new();
        let mut copies = Vec::new();
        for (e, z) in elements.iter().zip(keys) {
            let n = clone_as_new(e, z);
            map.insert(e.id.clone(), n.id.clone());
            copies.push(n);
        }
        Self::remap_bindings(&mut copies, &map);
        Self::remap_groups(&mut copies);
        for c in &mut copies {
            c.frame_id = c.frame_id.take().and_then(|f| map.get(&f).cloned());
        }
        let ids: Vec<String> = copies.iter().map(|c| c.id.clone()).collect();
        self.doc.begin(label);
        for c in copies {
            self.doc.put(c);
        }
        self.commit();
        ids
    }
}

// MARK: Shapes as agents see them

fn r2(v: f64) -> Value {
    json!((v * 100.0).round() / 100.0)
}

/// Shapes as agents see them: a box carries its label (`label`, `label_id`, and `font_size` when
/// not the default), and label texts are not listed on their own.
pub fn api_elements<'a>(els: impl IntoIterator<Item = &'a Element>) -> Vec<Value> {
    let els: Vec<Element> = els.into_iter().cloned().collect();
    let pairs = super::labels::label_pairs(&els);
    let mut out = Vec::new();
    for (i, e) in els.iter().enumerate() {
        if pairs.iter().any(|&(_, t)| t == i) {
            continue;
        }
        let mut v = api_element(e);
        if let Some(&(_, ti)) = pairs.iter().find(|&&(b, _)| b == i) {
            let t = &els[ti];
            let o = v.as_object_mut().expect("an object");
            if let Kind::Text { text, font_size, .. } = &t.kind {
                o.insert("label".into(), json!(text));
                if *font_size != super::FONT_SIZES[0] {
                    o.insert("font_size".into(), r2(*font_size));
                }
            }
            o.insert("label_id".into(), json!(t.id));
            // The label's own group is an implementation detail.
            let outer: Vec<&String> = e.group_ids.iter().skip(1).collect();
            if outer.is_empty() {
                o.remove("group_ids");
            } else {
                o.insert("group_ids".into(), json!(outer));
            }
        }
        out.push(v);
    }
    out
}

/// A shape as compact JSON: what get_canvas returns and add_elements accepts (defaults left out).
pub fn api_element(e: &Element) -> Value {
    let d = Style::default();
    let s = &e.style;
    let ty = match &e.kind {
        Kind::Rectangle => "rectangle",
        Kind::Ellipse => "ellipse",
        Kind::Diamond => "diamond",
        Kind::Line { .. } => "line",
        Kind::Arrow { .. } => "arrow",
        Kind::Freedraw { .. } => "freedraw",
        Kind::Text { .. } => "text",
        Kind::Image { .. } => "image",
        Kind::Sticky { .. } => "sticky",
        Kind::Frame { .. } => "frame",
    };
    let mut o = Map::new();
    o.insert("id".into(), json!(e.id));
    o.insert("type".into(), json!(ty));
    let connector = e.is_connector();
    if connector {
        let pts: Vec<Value> = e.world_points().iter().map(|p| json!([r2(p.x), r2(p.y)])).collect();
        o.insert("points".into(), json!(pts));
        if let Some(b) = &e.start_binding {
            o.insert("start".into(), json!(b.element_id));
        }
        if let Some(b) = &e.end_binding {
            o.insert("end".into(), json!(b.element_id));
        }
        if s.arrow_type == ArrowType::Elbow {
            o.insert("arrow_type".into(), json!("elbow"));
        }
        if matches!(e.kind, Kind::Arrow { .. }) {
            let heads = HEADS.iter().find(|(_, h)| *h == (s.start_head.is_some(), s.end_head.is_some()));
            if let Some((name, _)) = heads.filter(|(n, _)| *n != "end") {
                o.insert("arrowheads".into(), json!(name));
            }
        }
    } else {
        for (k, v) in [("x", e.x), ("y", e.y), ("width", e.width), ("height", e.height)] {
            o.insert(k.into(), r2(v));
        }
    }
    if e.angle != 0.0 {
        o.insert("angle".into(), r2(e.angle));
    }
    match &e.kind {
        Kind::Text { text, font_size, align, .. } => {
            o.insert("text".into(), json!(text));
            o.insert("font_size".into(), r2(*font_size));
            if *align != TextAlign::Left {
                o.insert("align".into(), json!(if *align == TextAlign::Center { "center" } else { "right" }));
            }
        }
        Kind::Sticky { text, .. } => {
            o.insert("text".into(), json!(text));
        }
        Kind::Frame { name } => {
            o.insert("name".into(), json!(name));
        }
        Kind::Image { file_id } => {
            o.insert("file_id".into(), json!(file_id));
        }
        _ => {}
    }
    if s.stroke != d.stroke {
        o.insert("stroke".into(), json!(s.stroke));
    }
    let sticky = matches!(e.kind, Kind::Sticky { .. });
    if s.fill_style != FillStyle::None && !(sticky && s.fill == geom::STICKY_FILL) {
        o.insert("fill".into(), json!(s.fill));
        if s.fill_style != FillStyle::Solid {
            let n = FILLS.iter().find(|(_, f)| *f == s.fill_style).map(|(n, _)| *n).unwrap_or("solid");
            o.insert("fill_style".into(), json!(n));
        }
    }
    if s.stroke_width != d.stroke_width {
        o.insert("stroke_width".into(), r2(s.stroke_width));
    }
    if s.stroke_style != StrokeStyle::Solid {
        o.insert("stroke_style".into(), json!(if s.stroke_style == StrokeStyle::Dashed { "dashed" } else { "dotted" }));
    }
    if s.look == Look::Sketchy {
        o.insert("look".into(), json!("sketchy"));
    }
    if s.opacity != 1.0 {
        o.insert("opacity".into(), r2(s.opacity));
    }
    if e.kind.has_corners() && s.corners == Corners::Sharp {
        o.insert("corners".into(), json!("sharp"));
    }
    if !e.group_ids.is_empty() {
        o.insert("group_ids".into(), json!(e.group_ids));
    }
    if let Some(f) = &e.frame_id {
        o.insert("frame_id".into(), json!(f));
    }
    if e.locked {
        o.insert("locked".into(), json!(true));
    }
    Value::Object(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_model::Scene;

    fn ed() -> Editor {
        Editor::new(Scene::default())
    }

    fn get<'a>(e: &'a Editor, id: &str) -> &'a Element {
        e.doc.scene.get(id).unwrap()
    }

    #[test]
    fn adds_every_kind_as_one_labelled_step() {
        let mut e = ed();
        let specs = json!([
            {"type": "rectangle", "ref": "a", "x": 0, "y": 0, "label": "Client", "fill": "#e9ebfb"},
            {"type": "ellipse", "ref": "b", "x": 300, "y": 0, "width": 120, "height": 120, "look": "sketchy"},
            {"type": "diamond", "x": 0, "y": 200, "corners": "sharp"},
            {"type": "text", "x": 0, "y": 400, "text": "Notes", "font_size": 28},
            {"type": "sticky", "x": 300, "y": 300, "text": "Remember"},
            {"type": "frame", "x": -40, "y": -40, "width": 600, "height": 240, "name": "Flow"},
            {"type": "arrow", "start": {"ref": "a"}, "end": "b", "arrowheads": "both"},
            {"type": "line", "points": [[0, 600], [100, 600], [100, 700]], "stroke_style": "dashed"}
        ]);
        let before = e.selection.clone();
        let added = e.agent_add(specs.as_array().unwrap(), "Added by Claude Code").unwrap();
        // 8 shapes + the label.
        assert_eq!(added.ids.len(), 9);
        assert_eq!(e.doc.undo_label(), Some("Added by Claude Code"));
        assert_eq!(e.selection, before);
        let a = get(&e, &added.refs["a"]).clone();
        assert_eq!(a.style.fill_style, FillStyle::Solid);
        assert_eq!(a.group_ids.len(), 1);
        let label = e.doc.scene.live().find(|x| matches!(&x.kind, Kind::Text { text, .. } if text == "Client")).unwrap();
        assert_eq!(label.group_ids, a.group_ids);
        assert!((label.center().x - a.center().x).abs() < 0.01);
        // The arrow is bound at both ends, ends on the outlines, both heads.
        let arrow = e.doc.scene.live().find(|x| matches!(x.kind, Kind::Arrow { .. })).unwrap().clone();
        assert_eq!(arrow.start_binding.as_ref().unwrap().element_id, a.id);
        assert_eq!(arrow.end_binding.as_ref().unwrap().element_id, added.refs["b"]);
        assert!(arrow.style.start_head.is_some());
        let p = arrow.world_points();
        assert!(p[0].x > 159.0 && p[0].x < 170.0, "{p:?}");
        assert!(get(&e, &a.id).bound_elements.contains(&arrow.id));
        // The frame took the shapes it holds.
        let frame = e.doc.scene.live().find(|x| matches!(x.kind, Kind::Frame { .. })).unwrap().id.clone();
        assert_eq!(a.frame_id.as_deref(), Some(frame.as_str()));
        // One ⌘Z removes it all.
        e.undo();
        assert_eq!(e.doc.scene.live().count(), 0);
    }

    #[test]
    fn elbow_arrows_route_at_right_angles() {
        let mut e = ed();
        let specs = json!([
            {"type": "rectangle", "ref": "a", "x": 0, "y": 0},
            {"type": "rectangle", "ref": "b", "x": 400, "y": 300},
            {"type": "arrow", "start": {"ref": "a"}, "end": {"ref": "b"}, "arrow_type": "elbow"}
        ]);
        let added = e.agent_add(specs.as_array().unwrap(), "Added by Claude Code").unwrap();
        let arrow = get(&e, &added.ids[2]);
        let pts = arrow.world_points();
        assert!(pts.len() >= 3, "{pts:?}");
        assert!(pts.windows(2).all(|w| (w[0].x - w[1].x).abs() < 1e-6 || (w[0].y - w[1].y).abs() < 1e-6), "{pts:?}");
    }

    #[test]
    fn bad_input_changes_nothing_and_says_where() {
        let mut e = ed();
        let cases = [
            (json!([{"type": "blob"}]), "elements[0].type"),
            (json!([{"type": "rectangle", "width": -3}]), "elements[0].width"),
            (json!([{"type": "rectangle", "fill": "red"}]), "elements[0].fill"),
            (json!([{"type": "rectangle"}, {"type": "text", "text": ""}]), "elements[1].text"),
            (json!([{"type": "arrow", "start": {"ref": "x"}, "end": {"ref": "y"}}]), "elements[0].start"),
            (json!([{"type": "arrow", "start": "nope", "end": "nope2"}]), "elements[0].start"),
            (json!([{"type": "arrow"}]), "elements[0].points"),
            (json!([{"type": "rectangle", "ref": "a"}, {"type": "ellipse", "ref": "a"}]), "elements[1].ref"),
            (json!([{"type": "rectangle", "x": "left"}]), "elements[0].x"),
            (json!([{"type": "rectangle", "opacity": 3}]), "elements[0].opacity"),
        ];
        for (spec, at) in cases {
            let err = e.agent_add(spec.as_array().unwrap(), "Added by Test").unwrap_err();
            assert!(err.message.starts_with(at), "{at}: {}", err.message);
        }
        assert_eq!(e.doc.scene.live().count(), 0);
        assert_eq!(e.doc.undo_label(), None);
    }

    #[test]
    fn making_an_arrow_elbow_reroutes_it() {
        let mut e = ed();
        let added = e
            .agent_add(json!([{"type": "rectangle", "ref": "a", "x": 0, "y": 0}, {"type": "rectangle", "ref": "b", "x": 300, "y": 200}, {"type": "arrow", "ref": "l", "start": {"ref": "a"}, "end": {"ref": "b"}}]).as_array().unwrap(), "Added")
            .unwrap();
        let l = added.refs["l"].clone();
        assert_eq!(get(&e, &l).world_points().len(), 2);
        e.agent_update(json!([{"id": l, "arrow_type": "elbow"}]).as_array().unwrap(), "Changed").unwrap();
        let pts = get(&e, &l).world_points();
        assert!(pts.len() >= 3 && pts.windows(2).all(|w| (w[0].x - w[1].x).abs() < 1e-6 || (w[0].y - w[1].y).abs() < 1e-6), "{pts:?}");
    }

    #[test]
    fn a_box_moved_out_of_its_frame_takes_its_label_out_too() {
        let mut e = ed();
        let added = e
            .agent_add(json!([{"type": "frame", "ref": "f", "x": 0, "y": 0, "width": 400, "height": 300}, {"type": "rectangle", "ref": "a", "x": 40, "y": 40, "label": "Inside"}]).as_array().unwrap(), "Added")
            .unwrap();
        let (f, a) = (added.refs["f"].clone(), added.refs["a"].clone());
        assert_eq!(label_text(&e, &a).unwrap().1.frame_id.as_deref(), Some(f.as_str()));
        e.agent_update(json!([{"id": a, "x": 600}]).as_array().unwrap(), "Moved").unwrap();
        assert!(get(&e, &a).frame_id.is_none());
        assert!(label_text(&e, &a).unwrap().1.frame_id.is_none(), "the label isn't left clipped by the frame");
    }

    #[test]
    fn a_moved_box_takes_its_label_along() {
        let mut e = ed();
        let added = e.agent_add(json!([{"type": "rectangle", "ref": "a", "x": 0, "y": 0, "label": "Client"}]).as_array().unwrap(), "Added by Claude Code").unwrap();
        let a = added.refs["a"].clone();
        e.agent_update(json!([{"id": a, "x": 200, "y": 100}]).as_array().unwrap(), "Changed by Claude Code").unwrap();
        let t = e.doc.scene.live().find(|x| matches!(&x.kind, Kind::Text { text, .. } if text == "Client")).unwrap().clone();
        let b = get(&e, &a);
        assert!((t.center().x - b.center().x).abs() < 0.01 && (t.center().y - b.center().y).abs() < 0.01);
        e.undo();
        let t = e.doc.scene.live().find(|x| matches!(&x.kind, Kind::Text { text, .. } if text == "Client")).unwrap().clone();
        assert!((t.center().x - get(&e, &a).center().x).abs() < 0.01, "one step: undo puts both back");
    }

    #[test]
    fn updates_move_restyle_and_rebind_in_one_step() {
        let mut e = ed();
        let specs = json!([
            {"type": "rectangle", "ref": "a", "x": 0, "y": 0},
            {"type": "rectangle", "ref": "b", "x": 400, "y": 0},
            {"type": "rectangle", "ref": "c", "x": 400, "y": 300},
            {"type": "arrow", "ref": "l", "start": {"ref": "a"}, "end": {"ref": "b"}},
            {"type": "text", "ref": "t", "x": 0, "y": 200, "text": "Hi"}
        ]);
        let added = e.agent_add(specs.as_array().unwrap(), "Added by Claude Code").unwrap();
        let (a, b, c, l, t) = (&added.refs["a"], &added.refs["b"], &added.refs["c"], &added.refs["l"], &added.refs["t"]);
        let before = get(&e, l).world_points();
        let up = json!([
            {"id": b, "y": 100, "fill": "#a5d8ff"},
            {"id": t, "text": "Hello there", "stroke": "#5a63d8"},
            {"id": l, "arrowheads": "both"}
        ]);
        assert_eq!(e.agent_update(up.as_array().unwrap(), "Changed by Claude Code").unwrap(), 3);
        assert_eq!(e.doc.undo_label(), Some("Changed by Claude Code"));
        let after = get(&e, l).world_points();
        assert!(after[1].y > before[1].y + 50.0, "the arrow follows the moved shape: {before:?} → {after:?}");
        assert!(get(&e, l).style.start_head.is_some());
        assert!(get(&e, t).width > 40.0);
        // Re-attach the end to c.
        e.agent_update(json!([{"id": l, "end": c}]).as_array().unwrap(), "Changed by Claude Code").unwrap();
        assert_eq!(get(&e, l).end_binding.as_ref().unwrap().element_id, *c);
        assert!(!get(&e, b).bound_elements.contains(l));
        assert!(get(&e, c).bound_elements.contains(l));
        e.undo();
        assert_eq!(get(&e, l).end_binding.as_ref().unwrap().element_id, *b);
        e.undo();
        assert_eq!(get(&e, b).y, 0.0);
        // Errors leave things alone.
        for (u, at) in [
            (json!([{"id": "missing"}]), "updates[0].id"),
            (json!([{"id": a, "type": "ellipse"}]), "updates[0].type"),
            (json!([{"id": l, "x": 3}]), "updates[0].x"),
            (json!([{"id": t, "width": 300}]), "updates[0].width"),
            (json!([{"id": a, "text": "x"}]), "updates[0].text"),
        ] {
            let err = e.agent_update(u.as_array().unwrap(), "Changed by Test").unwrap_err();
            assert!(err.message.starts_with(at), "{at}: {}", err.message);
        }
        assert_eq!(e.doc.undo_label(), Some("Added by Claude Code"));
    }

    #[test]
    fn deletes_unbind_arrows_and_undo_in_one_step() {
        let mut e = ed();
        let specs = json!([
            {"type": "rectangle", "ref": "a", "x": 0, "y": 0},
            {"type": "rectangle", "ref": "b", "x": 400, "y": 0},
            {"type": "arrow", "ref": "l", "start": {"ref": "a"}, "end": {"ref": "b"}}
        ]);
        let added = e.agent_add(specs.as_array().unwrap(), "Added by Claude Code").unwrap();
        let (a, l) = (added.refs["a"].clone(), added.refs["l"].clone());
        assert!(e.agent_delete(&["nope".into()], "Deleted by Test").is_err());
        assert_eq!(e.agent_delete(std::slice::from_ref(&a), "Deleted by Claude Code").unwrap(), 1);
        assert!(get(&e, &l).start_binding.is_none());
        assert_eq!(e.doc.undo_label(), Some("Deleted by Claude Code"));
        e.undo();
        assert!(!get(&e, &a).is_deleted);
        assert_eq!(get(&e, &l).start_binding.as_ref().unwrap().element_id, a);
    }

    fn label_text(e: &Editor, box_id: &str) -> Option<(String, Element)> {
        let t = e.label_of(box_id)?.clone();
        let Kind::Text { text, .. } = &t.kind else { return None };
        Some((text.clone(), t))
    }

    #[test]
    fn deleting_a_box_deletes_its_label() {
        let mut e = ed();
        let added = e.agent_add(json!([{"type": "rectangle", "ref": "a", "label": "Gone"}, {"type": "text", "text": "Stays"}]).as_array().unwrap(), "Added").unwrap();
        let a = added.refs["a"].clone();
        assert_eq!(e.doc.scene.live().count(), 3);
        assert_eq!(e.agent_delete(std::slice::from_ref(&a), "Deleted").unwrap(), 2);
        let left: Vec<&Element> = e.doc.scene.live().collect();
        assert_eq!(left.len(), 1);
        assert!(matches!(&left[0].kind, Kind::Text { text, .. } if text == "Stays"));
        e.undo();
        assert_eq!(label_text(&e, &a).unwrap().0, "Gone");
    }

    #[test]
    fn labels_wrap_to_their_box_and_rewrap_when_it_changes() {
        let mut e = ed();
        let added = e
            .agent_add(json!([{"type": "rectangle", "ref": "a", "width": 300, "label": "oc-model: elements, undo history"}]).as_array().unwrap(), "Added")
            .unwrap();
        let a = added.refs["a"].clone();
        let (_, t) = label_text(&e, &a).unwrap();
        assert_eq!(t.height, 14.0 * text::LINE_HEIGHT, "one line in a wide box");
        e.agent_update(json!([{"id": a, "width": 140, "height": 100}]).as_array().unwrap(), "Changed").unwrap();
        let (_, t) = label_text(&e, &a).unwrap();
        let b = get(&e, &a);
        assert!(t.height > 2.5 * 14.0, "it wraps onto more lines: {}", t.height);
        assert!(t.width <= b.width - 2.0 * super::super::labels::LABEL_PADDING + 0.5, "{} in {}", t.width, b.width);
        assert!((t.center().x - b.center().x).abs() < 0.01 && (t.center().y - b.center().y).abs() < 0.01);
    }

    #[test]
    fn resizing_a_labelled_box_by_hand_rewraps_the_label() {
        let mut e = ed();
        let added = e
            .agent_add(json!([{"type": "rectangle", "ref": "a", "x": 0, "y": 0, "width": 300, "height": 80, "label": "oc-model: elements, undo history"}]).as_array().unwrap(), "Added")
            .unwrap();
        let a = added.refs["a"].clone();
        let size = |e: &Editor| match &label_text(e, &a).unwrap().1.kind {
            Kind::Text { font_size, .. } => *font_size,
            _ => 0.0,
        };
        // Click the label (selecting box and label), then drag the right edge in to 140.
        e.snap = false;
        let s = |e: &Editor, x: f64, y: f64| e.camera.to_screen(Point::new(x, y));
        let p = s(&e, 150.0, 40.0);
        e.pointer_down(p, false, 0.5, false);
        e.pointer_up(p, false, 0.5);
        assert_eq!(e.selection.len(), 2);
        let (from, to) = (s(&e, 300.0, 40.0), s(&e, 140.0, 40.0));
        e.pointer_down(from, false, 0.5, false);
        e.pointer_drag(Point::new((from.x + to.x) / 2.0, to.y), false, 0.5);
        e.pointer_drag(to, false, 0.5);
        e.pointer_up(to, false, 0.5);
        let b = get(&e, &a);
        assert!((b.width - 140.0).abs() < 1.0 && (b.height - 80.0).abs() < 0.01, "the box resizes freely: {}×{}", b.width, b.height);
        let (_, t) = label_text(&e, &a).unwrap();
        assert_eq!(size(&e), 14.0, "the label keeps its size");
        assert!(t.width <= 140.0 - 2.0 * super::super::labels::LABEL_PADDING + 0.5 && t.height > 2.5 * 14.0);
        assert!((t.center().x - b.center().x).abs() < 0.01);
    }

    #[test]
    fn typing_into_a_box_makes_its_label_and_double_click_edits_it() {
        let mut e = ed();
        let added = e.agent_add(json!([{"type": "rectangle", "ref": "a", "x": 0, "y": 0, "width": 160, "height": 80}]).as_array().unwrap(), "Added").unwrap();
        let a = added.refs["a"].clone();
        let at = e.camera.to_screen(Point::new(80.0, 40.0));
        let edit = e.begin_text(None, at, true).unwrap();
        assert!(edit.centered && edit.wrap.is_some());
        e.commit_text("A label long enough to need a second line");
        let (_, t) = label_text(&e, &a).expect("the text is the box's label");
        assert!(t.height > 14.0 * text::LINE_HEIGHT * 1.5 && t.width <= 160.0 - 2.0 * super::super::labels::LABEL_PADDING + 0.5);
        // Moving the box takes it along (it is one group).
        e.agent_update(json!([{"id": a, "x": 200}]).as_array().unwrap(), "Changed").unwrap();
        assert!((label_text(&e, &a).unwrap().1.center().x - 280.0).abs() < 0.01);
        // Double-clicking the box again edits the label rather than adding a second text.
        let at = e.camera.to_screen(Point::new(280.0, 40.0));
        let edit = e.begin_text(None, at, true).unwrap();
        assert_eq!(edit.id, t.id);
        e.commit_text("Short");
        assert_eq!(label_text(&e, &a).unwrap().0, "Short");
        assert_eq!(e.doc.scene.live().count(), 2);
    }

    #[test]
    fn update_sets_changes_and_removes_a_box_label() {
        let mut e = ed();
        let added = e.agent_add(json!([{"type": "ellipse", "ref": "a", "x": 0, "y": 0}]).as_array().unwrap(), "Added").unwrap();
        let a = added.refs["a"].clone();
        assert!(e.label_of(&a).is_none());
        e.agent_update(json!([{"id": a, "label": "New"}]).as_array().unwrap(), "Changed").unwrap();
        assert_eq!(label_text(&e, &a).unwrap().0, "New");
        e.agent_update(json!([{"id": a, "label": "Bigger", "font_size": 20}]).as_array().unwrap(), "Changed").unwrap();
        let (w, t) = label_text(&e, &a).unwrap();
        assert!(w == "Bigger" && matches!(t.kind, Kind::Text { font_size, .. } if font_size == 20.0));
        let out = api_elements(e.doc.scene.live());
        assert_eq!(out.len(), 1);
        assert_eq!((out[0]["label"].as_str(), out[0]["font_size"].as_f64()), (Some("Bigger"), Some(20.0)));
        e.agent_update(json!([{"id": a, "label": null}]).as_array().unwrap(), "Changed").unwrap();
        assert!(e.label_of(&a).is_none() && e.doc.scene.live().count() == 1);
        e.undo();
        assert_eq!(label_text(&e, &a).unwrap().0, "Bigger");
        // Errors say what to do.
        let err = e.agent_update(json!([{"id": a, "text": "x"}]).as_array().unwrap(), "Changed").unwrap_err();
        assert!(err.message.contains("label"), "{}", err.message);
        let t = e.label_of(&a).unwrap().id.clone();
        let err = e.agent_update(json!([{"id": t, "label": "x"}]).as_array().unwrap(), "Changed").unwrap_err();
        assert!(err.message.contains("`text`"), "{}", err.message);
    }

    #[test]
    fn shapes_read_back_as_compact_json_that_adds_again() {
        let mut e = ed();
        let specs = json!([
            {"type": "rectangle", "ref": "a", "x": 20, "y": 40, "width": 100, "height": 60, "fill": "#a5d8ff", "fill_style": "hachure", "look": "sketchy"},
            {"type": "rectangle", "ref": "b", "x": 300, "y": 40},
            {"type": "arrow", "start": {"ref": "a"}, "end": {"ref": "b"}, "arrowheads": "both", "arrow_type": "elbow"}
        ]);
        e.agent_add(specs.as_array().unwrap(), "Added by Claude Code").unwrap();
        let out: Vec<Value> = e.doc.scene.live().map(api_element).collect();
        let r = out.iter().find(|v| v["x"] == json!(20.0)).unwrap();
        assert_eq!(r["fill_style"], "hachure");
        assert_eq!(r["look"], "sketchy");
        assert!(r.get("stroke").is_none() && r.get("opacity").is_none(), "{r}");
        let a = out.iter().find(|v| v["type"] == "arrow").unwrap();
        assert_eq!(a["arrowheads"], "both");
        assert_eq!(a["arrow_type"], "elbow");
        assert!(a["start"].is_string() && a["points"].as_array().unwrap().len() >= 3);
        // What get_canvas returns goes back into add_elements (ids become new shapes).
        let mut again = ed();
        let reread: Vec<Value> = out
            .iter()
            .map(|v| {
                let mut v = v.clone();
                let o = v.as_object_mut().unwrap();
                o.remove("group_ids");
                let id = o.remove("id").unwrap();
                o.insert("ref".into(), id);
                v
            })
            .collect();
        again.agent_add(&reread, "Added by Test").unwrap();
        assert_eq!(again.doc.scene.live().count(), 3);
    }

    #[test]
    fn a_narrowed_box_keeps_even_long_words_inside() {
        for kind in ["rectangle", "ellipse", "diamond"] {
            let mut e = ed();
            let added = e
                .agent_add(json!([{"type": kind, "ref": "a", "x": 0, "y": 0, "width": 200, "height": 100, "label": "Supercalifragilistic architecture"}]).as_array().unwrap(), "Added")
                .unwrap();
            let a = added.refs["a"].clone();
            for w in [200.0, 120.0, 80.0] {
                e.agent_update(json!([{"id": a, "width": w}]).as_array().unwrap(), "Changed").unwrap();
                let el = e.doc.scene.get(&a).unwrap().clone();
                let b = el.world_bounds();
                let (_, t) = label_text(&e, &a).unwrap();
                let inner = super::super::labels::label_wrap(&el);
                assert!(t.width <= inner + 0.5, "{kind} at {w}: label {} wide, room for {inner}", t.width);
                assert!((t.world_bounds().center().x - b.center().x).abs() < 0.5, "{kind} at {w}: off centre");
            }
        }
    }
}
