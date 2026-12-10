use kurbo::{Point, Rect, Shape};

use crate::element::{Arrowhead, Corners, Element, FillStyle, Kind, Style};
use crate::geom;
use crate::history::Document;
use crate::scene::Scene;

fn rect_at(scene: &Scene, x: f64, y: f64, w: f64, h: f64) -> Element {
    Element::new(Kind::Rectangle, Rect::new(x, y, x + w, y + h), Style::default(), scene.next_z())
}

#[test]
fn json_round_trip_every_kind() {
    let kinds = vec![
        Kind::Rectangle,
        Kind::Ellipse,
        Kind::Diamond,
        Kind::Line { points: vec![[0.0, 0.0], [10.0, 5.0]] },
        Kind::Arrow { points: vec![[0.0, 0.0], [10.0, 5.0], [20.0, 0.0]] },
        Kind::Freedraw { points: vec![[0.0, 0.0, 0.5], [3.0, 4.0, 0.7]], simulate_pressure: true },
        Kind::Text { text: "Hello ✏️".into(), font_size: 20.0, align: Default::default(), wrap: None, valign: Default::default() },
    ];
    for k in kinds {
        let e = Element::new(k, Rect::new(1.0, 2.0, 30.0, 40.0), Style::default(), "a0".into());
        let json = serde_json::to_string(&e).unwrap();
        let back: Element = serde_json::from_str(&json).unwrap();
        assert_eq!(e, back, "{json}");
        assert_eq!(uuid::Uuid::parse_str(&e.id).unwrap().get_version_num(), 7);
    }
}

#[test]
fn points_are_normalised() {
    let e = Element::new(
        Kind::Line { points: vec![[100.0, 50.0], [60.0, 80.0]] },
        Rect::ZERO,
        Style::default(),
        "a0".into(),
    );
    assert_eq!((e.x, e.y, e.width, e.height), (60.0, 50.0, 40.0, 30.0));
    assert_eq!(e.local_points()[0], Point::new(40.0, 0.0));
}

#[test]
fn rtree_queries_and_hits_respect_z_rotation_and_fill() {
    let mut s = Scene::default();
    let a = rect_at(&s, 0.0, 0.0, 100.0, 100.0);
    s.put(a.clone());
    let mut b = rect_at(&s, 50.0, 50.0, 100.0, 100.0);
    b.style.fill_style = FillStyle::Solid;
    s.put(b.clone());
    s.put(rect_at(&s, 1000.0, 1000.0, 10.0, 10.0));

    assert_eq!(s.query(Rect::new(-10.0, -10.0, 200.0, 200.0)).len(), 2);
    // Inside the overlap: b is on top and filled.
    assert_eq!(s.hit(Point::new(75.0, 75.0), 4.0).unwrap().id, b.id);
    // Inside a only (unfilled): misses; on its edge: hits.
    assert!(s.hit(Point::new(25.0, 25.0), 4.0).is_none());
    assert_eq!(s.hit(Point::new(25.0, 1.0), 4.0).unwrap().id, a.id);
    // Marquee needs the whole shape inside.
    assert_eq!(s.in_rect(Rect::new(-5.0, -5.0, 105.0, 105.0)), vec![a.id.clone()]);

    // Rotate a 45 degrees: its old corner is no longer on the outline.
    let mut r = a.clone();
    r.angle = std::f64::consts::FRAC_PI_4;
    s.put(r.clone());
    assert!(!geom::hit_test(&r, Point::new(1.0, 1.0), 2.0));
    assert!(geom::hit_test(&r, Point::new(85.36, 14.64), 3.0));
}

#[test]
fn deleted_elements_leave_the_index() {
    let mut s = Scene::default();
    let mut a = rect_at(&s, 0.0, 0.0, 10.0, 10.0);
    s.put(a.clone());
    a.is_deleted = true;
    s.put(a);
    assert!(s.query(Rect::new(-1.0, -1.0, 20.0, 20.0)).is_empty());
    assert_eq!(s.len_live(), 0);
    assert_eq!(s.all().len(), 1);
}

#[test]
fn undo_redo_a_drag_as_one_step() {
    let mut d = Document::default();
    d.begin("Draw Rectangle");
    let e = rect_at(&d.scene, 0.0, 0.0, 10.0, 10.0);
    let id = e.id.clone();
    d.put(e);
    d.commit();

    d.begin("Move");
    for i in 1..=20 {
        let mut m = d.scene.get(&id).unwrap().clone();
        m.x = i as f64;
        d.put(m);
    }
    let saved = d.commit();
    assert_eq!(saved.len(), 1);
    assert_eq!(d.undo_label(), Some("Move"));

    let (label, _) = d.undo().unwrap();
    assert_eq!(label, "Move");
    assert_eq!(d.scene.get(&id).unwrap().x, 0.0);
    assert_eq!(d.redo_label(), Some("Move"));

    d.redo().unwrap();
    assert_eq!(d.scene.get(&id).unwrap().x, 20.0);

    // Undo twice: the rectangle disappears (deleted), redo brings it back.
    d.undo();
    d.undo();
    assert!(d.scene.get(&id).unwrap().is_deleted);
    d.redo();
    assert!(!d.scene.get(&id).unwrap().is_deleted);
}

#[test]
fn versions_only_go_up() {
    let mut d = Document::default();
    d.begin("Draw");
    let e = rect_at(&d.scene, 0.0, 0.0, 10.0, 10.0);
    let id = e.id.clone();
    d.put(e);
    d.commit();
    d.begin("Style");
    let mut m = d.scene.get(&id).unwrap().clone();
    m.style.stroke = "#ff0000".into();
    d.put(m);
    d.commit();
    let v2 = d.scene.get(&id).unwrap().version;
    d.undo();
    let v3 = d.scene.get(&id).unwrap().version;
    assert!(v3 > v2);
    assert_eq!(d.scene.get(&id).unwrap().style.stroke, crate::element::INK);
}

#[test]
fn new_edit_clears_redo_and_cancel_restores() {
    let mut d = Document::default();
    d.begin("Draw");
    let e = rect_at(&d.scene, 0.0, 0.0, 10.0, 10.0);
    let id = e.id.clone();
    d.put(e);
    d.commit();
    d.undo();
    assert!(d.redo_label().is_some());
    d.begin("Draw");
    d.put(rect_at(&d.scene, 5.0, 5.0, 10.0, 10.0));
    d.commit();
    assert!(d.redo_label().is_none());

    d.redo(); // nothing
    d.begin("Delete");
    let other = d.scene.live().next().unwrap().id.clone();
    d.delete(&other);
    d.cancel();
    assert!(!d.scene.get(&other).unwrap().is_deleted);
    let _ = id;
}

#[test]
fn corners_default_round_and_change_the_outline() {
    let mut e = Element::new(Kind::Rectangle, Rect::new(0.0, 0.0, 100.0, 60.0), Style::default(), "a0".into());
    assert_eq!(e.style.corners, Corners::Round);
    // Documents saved before corners existed load as round.
    let mut v: serde_json::Value = serde_json::to_value(&e).unwrap();
    v["style"].as_object_mut().unwrap().remove("corners");
    let old: Element = serde_json::from_value(v).unwrap();
    assert_eq!(old.style.corners, Corners::Round);
    // A sharp corner is part of the shape, a round one is not.
    assert!(!geom::outline(&e).contains(Point::new(0.5, 0.5)));
    e.style.corners = Corners::Sharp;
    assert!(geom::outline(&e).contains(Point::new(0.5, 0.5)));
    let mut d = Element::new(Kind::Diamond, Rect::new(0.0, 0.0, 100.0, 60.0), Style::default(), "a1".into());
    let round = geom::outline(&d).area().abs();
    d.style.corners = Corners::Sharp;
    assert!(geom::outline(&d).area().abs() > round);
}

#[test]
fn start_head_defaults_off_and_round_trips() {
    let k = Kind::Arrow { points: vec![[0.0, 0.0], [100.0, 0.0]] };
    let mut e = Element::new(k, Rect::new(0.0, 0.0, 100.0, 0.0), Style::default(), "a0".into());
    // Documents saved before double-headed arrows have no field: one head, at the end.
    let json = serde_json::to_string(&e).unwrap();
    assert!(!json.contains("start_head") && !json.contains("end_head"), "{json}");
    let old: Element = serde_json::from_str(&json).unwrap();
    assert_eq!((old.style.start_head, old.style.end_head), (None, Some(Arrowhead::Arrow)));
    e.style.start_head = Some(Arrowhead::Arrow);
    let back: Element = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
    assert_eq!(back.style.start_head, Some(Arrowhead::Arrow));
    // Documents from when the start head was a flag.
    let flag = json.replace("\"seed\"", "\"start_head\":true,\"seed\"");
    let flagged: Element = serde_json::from_str(&flag).unwrap();
    assert_eq!((flagged.style.start_head, flagged.style.end_head), (Some(Arrowhead::Arrow), Some(Arrowhead::Arrow)));
    let off: Element = serde_json::from_str(&json.replace("\"seed\"", "\"start_head\":false,\"seed\"")).unwrap();
    assert_eq!(off.style.start_head, None);
    // Any kind at either end, and no end head, round-trip.
    e.style.start_head = Some(Arrowhead::CardinalityZeroOrMany);
    e.style.end_head = None;
    let back: Element = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
    assert_eq!((back.style.start_head, back.style.end_head), (Some(Arrowhead::CardinalityZeroOrMany), None));
}
