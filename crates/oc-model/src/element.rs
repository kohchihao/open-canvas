//! Shapes on a canvas. One flat list of elements with a shared header; the kind holds what
//! differs. Positions are world units (1 unit = 1 pt at 100 %). Lines, arrows and drawings keep
//! their points relative to (x, y), normalised so the bounding box starts at (0, 0).

use kurbo::{Affine, Point, Rect, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillStyle {
    #[default]
    None,
    Hachure,
    CrossHatch,
    Solid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// Clean (smooth) is the default; Sketchy runs the shape through roughr with `seed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Clean,
    Sketchy,
}

/// Corners of rectangles and diamonds. Round is the default (12 pt on rectangles).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corners {
    Sharp,
    #[default]
    Round,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Where a box's label sits between the box's top and bottom (Excalidraw's `verticalAlign`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerticalAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

impl VerticalAlign {
    pub fn is_middle(&self) -> bool {
        *self == VerticalAlign::Middle
    }
}

/// How a line or arrow runs between its ends: straight, or orthogonal (elbow).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrowType {
    #[default]
    Straight,
    Elbow,
}

/// The mark at one end of an arrow, as Excalidraw names it. The crow's-foot and "dot" names are
/// what older Excalidraw files call the cardinality and circle heads; they are kept as read so an
/// export writes the same name back, and drawn as their new names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrowhead {
    Arrow,
    Bar,
    Circle,
    CircleOutline,
    Triangle,
    TriangleOutline,
    Diamond,
    DiamondOutline,
    CardinalityOne,
    CardinalityMany,
    CardinalityOneOrMany,
    CardinalityExactlyOne,
    CardinalityZeroOrOne,
    CardinalityZeroOrMany,
    CrowfootOne,
    CrowfootMany,
    CrowfootOneOrMany,
    Dot,
}

impl Arrowhead {
    /// The Excalidraw name (`startArrowhead` / `endArrowhead`).
    pub fn name(self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
    }

    pub fn from_name(name: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(name.into())).ok()
    }

    /// The head this one is drawn as (Excalidraw's `normalizeArrowhead`).
    pub fn drawn(self) -> Self {
        match self {
            Arrowhead::CrowfootOne => Arrowhead::CardinalityOne,
            Arrowhead::CrowfootMany => Arrowhead::CardinalityMany,
            Arrowhead::CrowfootOneOrMany => Arrowhead::CardinalityOneOrMany,
            Arrowhead::Dot => Arrowhead::Circle,
            h => h,
        }
    }
}

/// `start_head` was a flag before arrowheads had kinds: `true` was an "arrow" head.
fn start_head_or_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Arrowhead>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Field {
        Flag(bool),
        Head(Option<Arrowhead>),
    }
    Ok(match Field::deserialize(d)? {
        Field::Flag(on) => on.then_some(Arrowhead::Arrow),
        Field::Head(h) => h,
    })
}

fn arrow_head() -> Option<Arrowhead> {
    Some(Arrowhead::Arrow)
}

fn is_arrow_head(h: &Option<Arrowhead>) -> bool {
    *h == arrow_head()
}

/// One end of a line or arrow attached to a shape. `focus` is the point the end aims at, in the
/// shape's box as fractions (0..1, so it follows moves, resizes and rotations); `gap` is the space
/// between the end and the shape's outline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub element_id: String,
    pub focus: [f64; 2],
    pub gap: f64,
}

/// Colours are stored as picked in the light theme, as `#rrggbb` or `#rrggbbaa`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub stroke: String,
    /// Fill colour; drawn only when `fill_style` is not `None`.
    pub fill: String,
    pub fill_style: FillStyle,
    pub stroke_width: f64,
    pub stroke_style: StrokeStyle,
    /// 0..=1
    pub opacity: f64,
    pub look: Look,
    /// Missing in documents saved before corners existed: those were round.
    #[serde(default)]
    pub corners: Corners,
    /// Lines and arrows only.
    #[serde(default)]
    pub arrow_type: ArrowType,
    /// Arrows only: the head at the start, if any.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "start_head_or_flag")]
    pub start_head: Option<Arrowhead>,
    /// Arrows only: the head at the end, if any. Documents from before it existed had an arrow.
    #[serde(default = "arrow_head", skip_serializing_if = "is_arrow_head")]
    pub end_head: Option<Arrowhead>,
    pub seed: u64,
    /// How hand-drawn a Sketchy shape is, as Excalidraw's `roughness`: 1 (artist) when unset, 2
    /// (cartoonist) from Excalidraw files. Clean shapes ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
}

pub const INK: &str = "#1f1f21";
pub const TINT: &str = "#e9ebfb";

impl Default for Style {
    fn default() -> Self {
        Self {
            stroke: INK.into(),
            fill: TINT.into(),
            fill_style: FillStyle::None,
            stroke_width: 2.0,
            stroke_style: StrokeStyle::Solid,
            opacity: 1.0,
            look: Look::Clean,
            corners: Corners::Round,
            arrow_type: ArrowType::Straight,
            start_head: None,
            end_head: arrow_head(),
            seed: 1,
            roughness: None,
        }
    }
}

impl Style {
    /// Excalidraw's roughness for this style: 0 for Clean, else 1 unless set.
    pub fn roughness(&self) -> f64 {
        match self.look {
            Look::Clean => 0.0,
            Look::Sketchy => self.roughness.unwrap_or(1.0).clamp(0.0, 10.0),
        }
    }

    pub fn has_fill(&self) -> bool {
        self.fill_style != FillStyle::None
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    Rectangle,
    Ellipse,
    Diamond,
    Line { points: Vec<[f64; 2]> },
    Arrow { points: Vec<[f64; 2]> },
    /// Points with pressure (x, y, pressure 0..1).
    Freedraw { points: Vec<[f64; 3]>, simulate_pressure: bool },
    /// `wrap`: lines break at this width (a box's label); otherwise only at line breaks.
    Text {
        text: String,
        font_size: f64,
        align: TextAlign,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wrap: Option<f64>,
        /// A label's place in its box, top to bottom.
        #[serde(default, skip_serializing_if = "VerticalAlign::is_middle")]
        valign: VerticalAlign,
    },
    /// A picture; its bytes are stored once per library under `file_id` (SHA-256 hex).
    Image { file_id: String },
    /// A sticky note: a coloured card with text wrapped inside it.
    Sticky { text: String, font_size: f64 },
    /// A titled area that owns the shapes inside it (`frame_id` on them) and clips them.
    Frame { name: String },
}

impl Kind {
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Rectangle => "Rectangle",
            Kind::Ellipse => "Ellipse",
            Kind::Diamond => "Diamond",
            Kind::Line { .. } => "Line",
            Kind::Arrow { .. } => "Arrow",
            Kind::Freedraw { .. } => "Drawing",
            Kind::Text { .. } => "Text",
            Kind::Image { .. } => "Image",
            Kind::Sticky { .. } => "Sticky Note",
            Kind::Frame { .. } => "Frame",
        }
    }

    /// Rectangles and diamonds can have sharp or round corners.
    pub fn has_corners(&self) -> bool {
        matches!(self, Kind::Rectangle | Kind::Diamond)
    }

    pub fn is_box(&self) -> bool {
        matches!(self, Kind::Rectangle | Kind::Ellipse | Kind::Diamond)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    /// UUIDv7, so ids sort by creation time.
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Radians, clockwise on screen, around the centre.
    pub angle: f64,
    /// Fractional-index z order key (see `zindex`).
    pub z: String,
    #[serde(default)]
    pub group_ids: Vec<String>,
    #[serde(default)]
    pub locked: bool,
    pub version: u32,
    pub version_nonce: u32,
    /// Unix milliseconds.
    pub updated_at: i64,
    #[serde(default)]
    pub is_deleted: bool,
    pub style: Style,
    pub kind: Kind,
    /// Lines and arrows: the shapes their ends are attached to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_binding: Option<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_binding: Option<Binding>,
    /// Shapes: the lines and arrows attached to them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bound_elements: Vec<String>,
    /// Elbow arrows: where the user put the middle segment, as a fraction of the way between the
    /// two ends' stubs (kept when the shapes move).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elbow_mid: Option<f64>,
    /// The frame this shape belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
}

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A random-enough u32 without a dependency: hashes the time and a counter.
pub fn nonce() -> u32 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0x9E37_79B9);
    let mut z = COUNTER.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed) ^ (now_ms() as u64);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u32
}

impl Element {
    pub fn new(kind: Kind, rect: Rect, style: Style, z: String) -> Self {
        let r = rect.abs();
        let mut e = Self {
            id: new_id(),
            x: r.x0,
            y: r.y0,
            width: r.width(),
            height: r.height(),
            angle: 0.0,
            z,
            group_ids: Vec::new(),
            locked: false,
            version: 1,
            version_nonce: nonce(),
            updated_at: now_ms(),
            is_deleted: false,
            style,
            kind,
            start_binding: None,
            end_binding: None,
            bound_elements: Vec::new(),
            elbow_mid: None,
            frame_id: None,
        };
        e.normalize_points();
        e
    }

    /// Records a change: bumps the version, nonce and time.
    pub fn touch(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.version_nonce = nonce();
        self.updated_at = now_ms();
    }

    /// The element's box in its own (unrotated) frame, at the origin.
    pub fn local_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }

    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Local (0,0 at the box's top-left, unrotated) to world.
    pub fn transform(&self) -> Affine {
        let c = Vec2::new(self.width / 2.0, self.height / 2.0);
        Affine::translate((self.x, self.y)) * Affine::translate(c) * Affine::rotate(self.angle) * Affine::translate(-c)
    }

    /// Axis-aligned world bounds, including rotation and half the stroke.
    pub fn world_bounds(&self) -> Rect {
        let pad = self.style.stroke_width / 2.0 + if matches!(self.kind, Kind::Arrow { .. }) { 12.0 } else { 0.0 };
        let mut local = self.local_rect();
        if matches!(self.kind, Kind::Frame { .. }) {
            // The title sits above the frame.
            local.y0 -= crate::geom::FRAME_TITLE_BAND;
        }
        self.transform().transform_rect_bbox(local).inflate(pad, pad)
    }

    /// For point kinds: shifts points so their bounding box starts at (0, 0) and updates
    /// x, y, width and height to match. No effect on box kinds.
    pub fn normalize_points(&mut self) {
        let pts: Vec<(f64, f64)> = match &self.kind {
            Kind::Line { points } | Kind::Arrow { points } => points.iter().map(|p| (p[0], p[1])).collect(),
            Kind::Freedraw { points, .. } => points.iter().map(|p| (p[0], p[1])).collect(),
            _ => return,
        };
        if pts.is_empty() {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in &pts {
            x0 = x0.min(*x);
            y0 = y0.min(*y);
            x1 = x1.max(*x);
            y1 = y1.max(*y);
        }
        // Keep the world position of the points while rotated: the centre moves with the box.
        let old = self.transform();
        match &mut self.kind {
            Kind::Line { points } | Kind::Arrow { points } => points.iter_mut().for_each(|p| {
                p[0] -= x0;
                p[1] -= y0;
            }),
            Kind::Freedraw { points, .. } => points.iter_mut().for_each(|p| {
                p[0] -= x0;
                p[1] -= y0;
            }),
            _ => {}
        }
        self.width = x1 - x0;
        self.height = y1 - y0;
        if self.angle == 0.0 {
            self.x += x0;
            self.y += y0;
        } else {
            // Place the new box so its first point lands where it was.
            let anchor_world = old * Point::new(x0, y0);
            self.x = 0.0;
            self.y = 0.0;
            let now = self.transform() * Point::ZERO;
            self.x = anchor_world.x - now.x;
            self.y = anchor_world.y - now.y;
        }
    }

    /// Scales the element into a new unrotated-frame box (resize). Point kinds scale their points.
    pub fn set_box(&mut self, r: Rect) {
        let (sx, sy) = (
            if self.width.abs() > 1e-9 { r.width() / self.width } else { 1.0 },
            if self.height.abs() > 1e-9 { r.height() / self.height } else { 1.0 },
        );
        match &mut self.kind {
            Kind::Line { points } | Kind::Arrow { points } => points.iter_mut().for_each(|p| {
                p[0] *= sx;
                p[1] *= sy;
            }),
            Kind::Freedraw { points, .. } => points.iter_mut().for_each(|p| {
                p[0] *= sx;
                p[1] *= sy;
            }),
            Kind::Text { font_size, .. } => *font_size = (*font_size * sy.abs()).max(4.0),
            _ => {}
        }
        self.x = r.x0;
        self.y = r.y0;
        self.width = r.width().max(0.0);
        self.height = r.height().max(0.0);
    }

    /// Lines and arrows.
    pub fn is_connector(&self) -> bool {
        matches!(self.kind, Kind::Line { .. } | Kind::Arrow { .. })
    }

    /// Points of a line or arrow in world coordinates.
    pub fn world_points(&self) -> Vec<Point> {
        let t = self.transform();
        self.local_points().into_iter().map(|p| t * p).collect()
    }

    /// Replaces a line's or arrow's points with world points (unrotated afterwards).
    pub fn set_world_points(&mut self, pts: &[Point]) {
        if let Kind::Line { points } | Kind::Arrow { points } = &mut self.kind {
            *points = pts.iter().map(|p| [p.x, p.y]).collect();
            self.angle = 0.0;
            self.x = 0.0;
            self.y = 0.0;
            self.normalize_points();
        }
    }

    /// Points of a line, arrow or drawing in the local frame.
    pub fn local_points(&self) -> Vec<Point> {
        match &self.kind {
            Kind::Line { points } | Kind::Arrow { points } => points.iter().map(|p| Point::new(p[0], p[1])).collect(),
            Kind::Freedraw { points, .. } => points.iter().map(|p| Point::new(p[0], p[1])).collect(),
            _ => Vec::new(),
        }
    }
}

/// Parses `#rgb`, `#rrggbb` or `#rrggbbaa` into RGBA bytes.
pub fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let h = s.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        3 => {
            let c = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok().map(|v| v * 17);
            Some([c(0)?, c(1)?, c(2)?, 255])
        }
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}
