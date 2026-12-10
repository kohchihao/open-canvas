use super::*;
use serde_json::json;

/// An editor without grid snapping (most tests place shapes off the grid).
fn ed() -> Editor {
    let mut e = Editor::new(Scene::default());
    e.snap = false;
    e
}

fn drag(e: &mut Editor, from: (f64, f64), to: (f64, f64), shift: bool) {
    e.pointer_down(Point::new(from.0, from.1), shift, 0.5, false);
    let steps = 4;
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        e.pointer_drag(Point::new(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t), shift, 0.5);
    }
    e.pointer_up(Point::new(to.0, to.1), shift, 0.5);
}

fn rect(e: &mut Editor, x: f64, y: f64, w: f64, h: f64) -> String {
    e.set_tool(Tool::Rectangle);
    drag(e, (x, y), (x + w, y + h), false);
    e.selection[0].clone()
}

fn live(e: &Editor) -> usize {
    e.doc.scene.len_live()
}

#[test]
fn draw_rectangle_selects_it_and_returns_to_select() {
    let mut e = ed();
    let id = rect(&mut e, 10.0, 20.0, 100.0, 50.0);
    let r = e.doc.scene.get(&id).unwrap();
    assert_eq!((r.x, r.y, r.width, r.height), (10.0, 20.0, 100.0, 50.0));
    assert_eq!(e.tool, Tool::Select);
    assert_eq!(e.selection, vec![id]);
    assert_eq!(e.doc.undo_label(), Some("Draw Rectangle"));
    assert_eq!(e.saved.len(), 1);
    e.undo();
    assert_eq!(live(&e), 0);
    assert!(e.selection.is_empty());
}

#[test]
fn a_click_with_a_shape_tool_draws_nothing() {
    let mut e = ed();
    e.set_tool(Tool::Ellipse);
    drag(&mut e, (10.0, 10.0), (11.0, 11.0), false);
    assert_eq!(live(&e), 0);
    assert_eq!(e.tool, Tool::Ellipse);
    assert!(e.doc.undo_label().is_none());
}

#[test]
fn shift_draws_squares_and_45_degree_lines() {
    let mut e = ed();
    e.set_tool(Tool::Rectangle);
    drag(&mut e, (0.0, 0.0), (100.0, 40.0), true);
    let r = e.selected()[0].clone();
    assert_eq!((r.width, r.height), (100.0, 100.0));
    e.set_tool(Tool::Line);
    drag(&mut e, (0.0, 0.0), (100.0, 90.0), true);
    let l = e.selected()[0].clone();
    assert!((l.width - l.height).abs() < 1e-6, "{} {}", l.width, l.height);
}

#[test]
fn drag_moves_selection_as_one_undo_step() {
    let mut e = ed();
    let id = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    e.pointer_down(Point::new(25.0, 0.0), false, 0.5, false);
    for i in 1..=10 {
        e.pointer_drag(Point::new(25.0 + i as f64 * 3.0, i as f64 * 2.0), false, 0.5);
    }
    e.pointer_up(Point::new(55.0, 20.0), false, 0.5);
    let r = e.doc.scene.get(&id).unwrap();
    assert_eq!((r.x, r.y), (30.0, 20.0));
    assert_eq!(e.doc.undo_label(), Some("Move"));
    e.undo();
    let r = e.doc.scene.get(&id).unwrap();
    assert_eq!((r.x, r.y), (0.0, 0.0));
    assert_eq!(e.doc.undo_label(), Some("Draw Rectangle"));
}

#[test]
fn click_selects_shift_click_toggles_marquee_selects() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 50.0, 50.0);
    let b = rect(&mut e, 100.0, 0.0, 50.0, 50.0);
    let c = rect(&mut e, 300.0, 300.0, 50.0, 50.0);
    // Click empty canvas clears.
    drag(&mut e, (200.0, 200.0), (200.0, 200.0), false);
    assert!(e.selection.is_empty());
    // Click an edge selects.
    drag(&mut e, (25.0, 0.0), (25.0, 0.0), false);
    assert_eq!(e.selection, vec![a.clone()]);
    drag(&mut e, (125.0, 0.0), (125.0, 0.0), true);
    assert_eq!(e.selection, vec![a.clone(), b.clone()]);
    drag(&mut e, (25.0, 0.0), (25.0, 0.0), true);
    assert_eq!(e.selection, vec![b.clone()]);
    // Marquee around a and b only.
    drag(&mut e, (-10.0, -10.0), (160.0, 60.0), false);
    let mut sel = e.selection.clone();
    sel.sort();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(sel, want);
    assert!(!e.selection.contains(&c));
}

#[test]
fn resize_from_corner_and_keep_proportions() {
    let mut e = ed();
    let id = rect(&mut e, 0.0, 0.0, 100.0, 50.0);
    let se = e.handles().into_iter().find(|(h, _)| *h == Handle::SE).unwrap().1;
    drag(&mut e, (se.x, se.y), (se.x + 100.0, se.y + 10.0), false);
    let r = e.doc.scene.get(&id).unwrap().clone();
    assert!((r.width - 200.0).abs() < 0.5 && (r.height - 60.0).abs() < 0.5, "{r:?}");
    assert!(r.x.abs() < 1e-6 && r.y.abs() < 1e-6);
    assert_eq!(e.doc.undo_label(), Some("Resize"));
    let se = e.handles().into_iter().find(|(h, _)| *h == Handle::SE).unwrap().1;
    drag(&mut e, (se.x, se.y), (se.x + 200.0, se.y), true);
    let r = e.doc.scene.get(&id).unwrap();
    assert!((r.width / r.height - 200.0 / 60.0).abs() < 0.01, "{} {}", r.width, r.height);
}

#[test]
fn rotate_handle_turns_shape_and_shift_snaps() {
    let mut e = ed();
    let id = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let rh = e.handles().into_iter().find(|(h, _)| *h == Handle::Rotate).unwrap().1;
    // Drag the handle from straight above the centre to straight right of it: 90°.
    drag(&mut e, (rh.x, rh.y), (50.0 + 200.0, 50.0 + 3.0), true);
    let r = e.doc.scene.get(&id).unwrap();
    assert!((r.angle - PI / 2.0).abs() < 1e-9, "{}", r.angle);
    assert_eq!((r.x, r.y), (0.0, 0.0));
}

#[test]
fn eraser_deletes_what_it_touches_in_one_step() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 50.0, 50.0);
    let b = rect(&mut e, 100.0, 0.0, 50.0, 50.0);
    let c = rect(&mut e, 0.0, 200.0, 50.0, 50.0);
    e.set_tool(Tool::Eraser);
    e.pointer_down(Point::new(-20.0, 25.0), false, 0.5, false);
    e.pointer_drag(Point::new(170.0, 25.0), false, 0.5);
    assert_eq!(e.erasing.len(), 2);
    assert_eq!(live(&e), 3, "nothing deleted until the drag ends");
    e.pointer_up(Point::new(170.0, 25.0), false, 0.5);
    assert!(e.doc.scene.get(&a).unwrap().is_deleted && e.doc.scene.get(&b).unwrap().is_deleted);
    assert!(!e.doc.scene.get(&c).unwrap().is_deleted);
    assert_eq!(e.doc.undo_label(), Some("Erase"));
    e.undo();
    assert_eq!(live(&e), 3);
}

#[test]
fn duplicate_copy_paste_make_new_shapes_on_top() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 50.0, 50.0);
    e.duplicate();
    assert_eq!(live(&e), 2);
    let d = e.selection[0].clone();
    assert_ne!(d, a);
    let (ea, ed_) = (e.doc.scene.get(&a).unwrap().clone(), e.doc.scene.get(&d).unwrap().clone());
    assert!(ed_.z > ea.z);
    assert_eq!((ed_.x, ed_.y), (16.0, 16.0));
    e.set_selection(vec![a.clone()]);
    assert_eq!(e.copy(), 1);
    e.paste();
    e.paste();
    assert_eq!(live(&e), 4);
    let p = e.selected()[0].clone();
    assert_eq!((p.x, p.y), (32.0, 32.0));
    e.cut();
    assert_eq!(live(&e), 3);
    assert_eq!(e.doc.undo_label(), Some("Cut"));
}

#[test]
fn nudge_and_delete() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 50.0, 50.0);
    e.nudge(1.0, 0.0);
    e.nudge(0.0, 10.0);
    let r = e.doc.scene.get(&a).unwrap();
    assert_eq!((r.x, r.y), (1.0, 10.0));
    e.select_all();
    e.delete_selection();
    assert_eq!(live(&e), 0);
    assert_eq!(e.doc.undo_label(), Some("Delete"));
}

#[test]
fn style_changes_apply_to_selection_and_new_shapes() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 50.0, 50.0);
    e.apply_style("Change Stroke", |s| s.stroke = "#5a63d8".into());
    assert_eq!(e.doc.scene.get(&a).unwrap().style.stroke, "#5a63d8");
    assert_eq!(e.doc.undo_label(), Some("Change Stroke"));
    // A slider drag is one undo step.
    e.begin_continuous();
    for i in 0..10 {
        let v = 1.0 - i as f64 * 0.05;
        e.apply_style("Change Opacity", move |s| s.opacity = v);
    }
    e.end_continuous_edit();
    assert_eq!(e.doc.undo_label(), Some("Change Opacity"));
    e.undo();
    assert_eq!(e.doc.scene.get(&a).unwrap().style.opacity, 1.0);
    assert_eq!(e.doc.undo_label(), Some("Change Stroke"));
    let b = rect(&mut e, 100.0, 0.0, 50.0, 50.0);
    assert_eq!(e.doc.scene.get(&b).unwrap().style.stroke, "#5a63d8", "new shapes use the last-used style");
}

#[test]
fn pen_stays_on_pen_and_collects_points() {
    let mut e = ed();
    e.set_tool(Tool::Pen);
    drag(&mut e, (0.0, 0.0), (40.0, 20.0), false);
    assert_eq!(e.tool, Tool::Pen);
    let d = e.doc.scene.live().next().unwrap().clone();
    let Kind::Freedraw { points, simulate_pressure } = &d.kind else { panic!() };
    assert!(points.len() >= 4 && *simulate_pressure);
    assert_eq!((d.x, d.y, d.width, d.height), (0.0, 0.0, 40.0, 20.0));
    assert_eq!(e.doc.undo_label(), Some("Draw"));
}

#[test]
fn text_commit_creates_edits_and_deletes() {
    let mut e = ed();
    e.set_tool(Tool::Text);
    let t = e.begin_text(None, Point::new(100.0, 100.0), false).unwrap();
    assert!(t.is_new);
    let id = e.commit_text("Hello").unwrap();
    let el = e.doc.scene.get(&id).unwrap().clone();
    assert!(el.width > 20.0 && el.height > 14.0);
    assert_eq!(e.doc.undo_label(), Some("Add Text"));
    assert_eq!(e.tool, Tool::Select);
    let t = e.begin_text(Some(id.clone()), Point::ZERO, false).unwrap();
    assert_eq!(t.text, "Hello");
    e.commit_text("Hello there\n");
    let Kind::Text { text, .. } = &e.doc.scene.get(&id).unwrap().kind else { panic!() };
    assert_eq!(text, "Hello there");
    assert_eq!(e.doc.undo_label(), Some("Edit Text"));
    e.begin_text(Some(id.clone()), Point::ZERO, false);
    assert!(e.commit_text("  ").is_none());
    assert!(e.doc.scene.get(&id).unwrap().is_deleted);
    // An abandoned new text leaves nothing behind.
    e.begin_text(None, Point::new(0.0, 0.0), false);
    e.commit_text("");
    assert_eq!(live(&e), 0);
}

#[test]
fn text_in_a_shape_is_centred_on_it() {
    let mut e = ed();
    rect(&mut e, 0.0, 0.0, 200.0, 100.0);
    let t = e.begin_text(None, Point::new(100.0, 50.0), true).unwrap();
    assert!(t.centered);
    let id = e.commit_text("Hi").unwrap();
    let c = e.doc.scene.get(&id).unwrap().center();
    assert!((c.x - 100.0).abs() < 0.01 && (c.y - 50.0).abs() < 0.01, "{c:?}");
}

#[test]
fn camera_maps_points_and_zooms_about_anchor() {
    let mut e = ed();
    e.camera.zoom_at(2.0, Point::new(100.0, 100.0));
    assert_eq!(e.camera.to_world(Point::new(100.0, 100.0)), Point::new(100.0, 100.0));
    assert_eq!(e.camera.to_screen(Point::new(110.0, 100.0)), Point::new(120.0, 100.0));
    // Drawing at 2x zoom lands in world units.
    let id = rect(&mut e, 100.0, 100.0, 40.0, 20.0);
    let r = e.doc.scene.get(&id).unwrap();
    assert_eq!((r.x, r.y, r.width, r.height), (100.0, 100.0, 20.0, 10.0));
}

#[test]
fn line_endpoints_drag() {
    let mut e = ed();
    e.set_tool(Tool::Arrow);
    drag(&mut e, (0.0, 0.0), (100.0, 0.0), false);
    let id = e.selection[0].clone();
    let end = e.handles().into_iter().find(|(h, _)| *h == Handle::End).unwrap().1;
    drag(&mut e, (end.x, end.y), (100.0, 100.0), false);
    let l = e.doc.scene.get(&id).unwrap();
    assert_eq!((l.x, l.y, l.width, l.height), (0.0, 0.0, 100.0, 100.0));
    assert_eq!(e.doc.undo_label(), Some("Edit Line"));
}

#[test]
fn fit_uses_the_visible_area_beside_the_panels() {
    let mut e = Editor::new(Scene::default());
    let view = oc_model::kurbo::Rect::new(256.0, 0.0, 1024.0, 800.0);
    e.fit(view);
    assert_eq!(e.camera.pan, oc_model::kurbo::Vec2::new(640.0, 400.0), "empty canvas: origin in the middle of the visible area");
}

fn arrow(e: &mut Editor, from: (f64, f64), to: (f64, f64)) -> String {
    e.set_tool(Tool::Arrow);
    drag(e, from, to, false);
    e.selection[0].clone()
}

fn ends(e: &Editor, id: &str) -> (Point, Point) {
    let p = e.doc.scene.get(id).unwrap().world_points();
    (p[0], p[p.len() - 1])
}

#[test]
fn drawing_an_arrow_between_shapes_binds_both_ends() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let b = rect(&mut e, 300.0, 0.0, 100.0, 100.0);
    // From inside the first shape to just short of the second (within 8 pt).
    let id = arrow(&mut e, (50.0, 50.0), (294.0, 50.0));
    let l = e.doc.scene.get(&id).unwrap().clone();
    assert_eq!(l.start_binding.as_ref().unwrap().element_id, a);
    assert_eq!(l.end_binding.as_ref().unwrap().element_id, b);
    assert_eq!(e.doc.scene.get(&a).unwrap().bound_elements, vec![id.clone()]);
    assert_eq!(e.doc.scene.get(&b).unwrap().bound_elements, vec![id.clone()]);
    // The ends sit 5 pt past the edge of the outlines' 2 pt strokes, as in Excalidraw.
    let (s, t) = ends(&e, &id);
    assert!((s.x - 106.0).abs() < 0.5 && (s.y - 50.0).abs() < 0.5, "{s:?}");
    assert!((t.x - 294.0).abs() < 0.5 && (t.y - 50.0).abs() < 0.5, "{t:?}");
    assert!(e.bind_hover().is_none());
    // One undo step removes the arrow and its listing on the shapes.
    e.undo();
    assert!(e.doc.scene.get(&a).unwrap().bound_elements.is_empty());
}

#[test]
fn far_from_shapes_an_arrow_stays_free() {
    let mut e = ed();
    rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let id = arrow(&mut e, (150.0, 50.0), (250.0, 50.0));
    let l = e.doc.scene.get(&id).unwrap();
    assert!(l.start_binding.is_none() && l.end_binding.is_none());
}

#[test]
fn dragging_an_end_onto_a_shape_binds_and_away_unbinds() {
    let mut e = ed();
    let b = rect(&mut e, 300.0, 0.0, 100.0, 100.0);
    let id = arrow(&mut e, (0.0, 50.0), (200.0, 50.0));
    // Drag the end handle onto the shape: it highlights while dragging, binds on release.
    e.pointer_down(Point::new(200.0, 50.0), false, 0.5, false);
    e.pointer_drag(Point::new(340.0, 60.0), false, 0.5);
    assert_eq!(e.bind_hover().map(|s| s.id.clone()), Some(b.clone()));
    e.pointer_up(Point::new(340.0, 60.0), false, 0.5);
    assert_eq!(e.doc.scene.get(&id).unwrap().end_binding.as_ref().unwrap().element_id, b);
    assert_eq!(e.doc.scene.get(&b).unwrap().bound_elements, vec![id.clone()]);
    let (_, t) = ends(&e, &id);
    assert!((t.x - 294.0).abs() < 1.0, "{t:?}");
    // And away again.
    e.pointer_down(t, false, 0.5, false);
    e.pointer_up(Point::new(200.0, 200.0), false, 0.5);
    assert!(e.doc.scene.get(&id).unwrap().end_binding.is_none());
    assert!(e.doc.scene.get(&b).unwrap().bound_elements.is_empty());
    assert_eq!(ends(&e, &id).1, Point::new(200.0, 200.0));
}

fn select(e: &mut Editor, ids: &[&String]) {
    e.selection = ids.iter().map(|s| s.to_string()).collect();
}

#[test]
fn bound_arrows_follow_moves_nudges_resizes_and_rotations_in_one_step() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let b = rect(&mut e, 300.0, 0.0, 100.0, 100.0);
    let id = arrow(&mut e, (50.0, 50.0), (350.0, 50.0));
    // Drag the second shape down 200: the arrow's end follows, in the same undo step.
    e.set_tool(Tool::Select);
    drag(&mut e, (350.0, 0.0), (350.0, 200.0), false);
    assert_eq!(e.doc.undo_label(), Some("Move"));
    let (s, t) = ends(&e, &id);
    assert!(t.y > 200.0 && t.x > 290.0 && t.x < 400.0, "end {t:?}");
    assert!(s.x > 100.0 && s.y > 50.0, "start aims at the moved shape {s:?}");
    e.undo();
    let (_, t) = ends(&e, &id);
    assert!((t.y - 50.0).abs() < 0.5 && (t.x - 294.0).abs() < 0.5, "undo puts it back {t:?}");
    // Nudge.
    select(&mut e, &[&b]);
    e.nudge(0.0, 10.0);
    assert!(ends(&e, &id).1.y > 55.0, "{:?}", ends(&e, &id));
    // Resize the first shape from its east edge: the start moves with the edge.
    select(&mut e, &[&a]);
    e.pointer_down(Point::new(104.0, 50.0), false, 0.5, false);
    e.pointer_up(Point::new(154.0, 50.0), false, 0.5);
    assert_eq!(e.doc.undo_label(), Some("Resize"));
    assert!(ends(&e, &id).0.x > 150.0, "{:?}", ends(&e, &id).0);
    // Rotation keeps it on the outline (the start is no longer where it was).
    let before = ends(&e, &id).0;
    let rh = e.handles().into_iter().find(|(h, _)| *h == Handle::Rotate).unwrap().1;
    e.pointer_down(rh, false, 0.5, false);
    e.pointer_up(Point::new(rh.x + 80.0, rh.y + 40.0), false, 0.5);
    assert_ne!(ends(&e, &id).0, before);
}

#[test]
fn moving_the_arrow_alone_lets_go_moving_it_with_its_shapes_keeps_it() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let b = rect(&mut e, 300.0, 0.0, 100.0, 100.0);
    let id = arrow(&mut e, (50.0, 50.0), (350.0, 50.0));
    select(&mut e, &[&a, &b, &id]);
    e.nudge(10.0, 0.0);
    let l = e.doc.scene.get(&id).unwrap();
    assert!(l.start_binding.is_some() && l.end_binding.is_some());
    select(&mut e, &[&id]);
    e.set_tool(Tool::Select);
    e.selection = vec![id.clone()];
    drag(&mut e, (200.0, 50.0), (200.0, 150.0), false);
    let l = e.doc.scene.get(&id).unwrap();
    assert!(l.start_binding.is_none() && l.end_binding.is_none());
    assert!(e.doc.scene.get(&a).unwrap().bound_elements.is_empty());
}

#[test]
fn deleting_a_shape_unbinds_and_undo_rebinds() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let b = rect(&mut e, 300.0, 0.0, 100.0, 100.0);
    let id = arrow(&mut e, (50.0, 50.0), (350.0, 50.0));
    select(&mut e, &[&b]);
    e.delete_selection();
    let l = e.doc.scene.get(&id).unwrap();
    assert!(l.end_binding.is_none() && l.start_binding.is_some());
    e.undo();
    assert_eq!(e.doc.scene.get(&id).unwrap().end_binding.as_ref().unwrap().element_id, b);
    // Deleting the arrow takes it off both shapes' lists.
    select(&mut e, &[&id]);
    e.delete_selection();
    assert!(e.doc.scene.get(&a).unwrap().bound_elements.is_empty());
    assert!(e.doc.scene.get(&b).unwrap().bound_elements.is_empty());
}

#[test]
fn duplicates_bind_to_the_copies_when_both_ends_are_copied() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let b = rect(&mut e, 300.0, 0.0, 100.0, 100.0);
    let id = arrow(&mut e, (50.0, 50.0), (350.0, 50.0));
    select(&mut e, &[&a, &b, &id]);
    e.duplicate();
    let copies: Vec<Element> = e.selected().into_iter().cloned().collect();
    let line = copies.iter().find(|c| c.is_connector()).unwrap();
    let shapes: Vec<&String> = copies.iter().filter(|c| !c.is_connector()).map(|c| &c.id).collect();
    assert!(shapes.contains(&&line.start_binding.as_ref().unwrap().element_id));
    assert!(shapes.contains(&&line.end_binding.as_ref().unwrap().element_id));
    for c in copies.iter().filter(|c| !c.is_connector()) {
        assert_eq!(c.bound_elements, vec![line.id.clone()]);
    }
    // The originals keep theirs; an arrow duplicated alone is free.
    assert_eq!(e.doc.scene.get(&a).unwrap().bound_elements, vec![id.clone()]);
    select(&mut e, &[&id]);
    e.duplicate();
    let c = e.selected()[0].clone();
    assert!(c.start_binding.is_none() && c.end_binding.is_none());
}

fn orthogonal(pts: &[Point]) -> bool {
    pts.windows(2).all(|w| (w[0].x - w[1].x).abs() < 1e-6 || (w[0].y - w[1].y).abs() < 1e-6)
}

#[test]
fn elbow_arrows_route_at_right_angles_follow_and_keep_a_dragged_middle() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let b = rect(&mut e, 300.0, 200.0, 100.0, 100.0);
    let id = arrow(&mut e, (50.0, 50.0), (350.0, 250.0));
    e.set_arrow_type(oc_model::ArrowType::Elbow);
    assert_eq!(e.doc.undo_label(), Some("Change Arrow Type"));
    let l = e.doc.scene.get(&id).unwrap().clone();
    let pts = l.world_points();
    assert!(pts.len() >= 3 && orthogonal(&pts), "{pts:?}");
    // Leaves the first shape's right side and enters the second's left side.
    assert!((pts[0].x - 106.0).abs() < 0.5, "{pts:?}");
    assert!((pts[pts.len() - 1].x - 294.0).abs() < 0.5, "{pts:?}");
    // The middle handle drags the vertical segment; the offset survives a move.
    let (_, mh) = e.handles().into_iter().find(|(h, _)| *h == Handle::Mid).expect("mid handle");
    e.pointer_down(mh, false, 0.5, false);
    e.pointer_up(Point::new(150.0, mh.y), false, 0.5);
    let pts = e.doc.scene.get(&id).unwrap().world_points();
    assert!(pts.iter().any(|p| (p.x - 150.0).abs() < 0.5), "{pts:?}");
    let mid = e.doc.scene.get(&id).unwrap().elbow_mid.unwrap();
    select(&mut e, &[&b]);
    e.nudge(0.0, 40.0);
    let l = e.doc.scene.get(&id).unwrap();
    assert_eq!(l.elbow_mid, Some(mid));
    assert!(orthogonal(&l.world_points()) && l.world_points().iter().any(|p| (p.x - 150.0).abs() < 0.5));
    // Back to straight: two points again.
    select(&mut e, &[&id]);
    e.set_arrow_type(oc_model::ArrowType::Straight);
    assert_eq!(e.doc.scene.get(&id).unwrap().world_points().len(), 2);
    let _ = a;
}

#[test]
fn elbow_arrows_leave_through_the_edge_they_start_on() {
    // Marcus's layout: two boxes side by side, one wide box below; arrows drawn from the bottom
    // edges of the top boxes to the top edge of the bottom one go down, across and down.
    let mut e = ed();
    rect(&mut e, 0.0, 0.0, 200.0, 100.0);
    rect(&mut e, 600.0, 0.0, 200.0, 100.0);
    rect(&mut e, 0.0, 300.0, 800.0, 100.0);
    for from in [(100.0, 100.0), (700.0, 100.0)] {
        let id = arrow(&mut e, from, (400.0, 300.0));
        e.set_arrow_type(oc_model::ArrowType::Elbow);
        let pts = e.doc.scene.get(&id).unwrap().world_points();
        assert!(orthogonal(&pts), "{pts:?}");
        let (first, last) = (pts[0], pts[pts.len() - 1]);
        assert!((first.y - 106.0).abs() < 0.5 && (first.x - from.0).abs() < 0.5, "leaves the bottom: {pts:?}");
        assert!((pts[1].x - first.x).abs() < 1e-6 && pts[1].y > first.y, "first leg goes down: {pts:?}");
        assert!((last.y - 294.0).abs() < 0.5 && (last.x - 400.0).abs() < 0.5, "enters the top: {pts:?}");
        let n = pts.len();
        assert!((pts[n - 2].x - last.x).abs() < 1e-6 && pts[n - 2].y < last.y, "last leg comes down: {pts:?}");
    }
    // Started in the middle of a shape it still leaves through the side facing the target.
    let id = arrow(&mut e, (100.0, 50.0), (700.0, 50.0));
    e.set_arrow_type(oc_model::ArrowType::Elbow);
    let pts = e.doc.scene.get(&id).unwrap().world_points();
    assert!((pts[0].x - 206.0).abs() < 0.5, "{pts:?}");
}

#[test]
fn arrow_ends_snap_to_the_middle_of_a_side() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 200.0, 100.0);
    // An end let go near the bottom middle lands exactly on it (bound at [0.5, 1]).
    let id = arrow(&mut e, (-300.0, 300.0), (93.0, 109.0));
    let l = e.doc.scene.get(&id).unwrap();
    let b = l.end_binding.as_ref().expect("bound");
    assert_eq!((b.element_id.as_str(), b.focus), (a.as_str(), [0.5, 1.0]));
    // Away from the middles the end stays where it was let go (still bound).
    let id = arrow(&mut e, (-300.0, 300.0), (30.0, 104.0));
    let b = e.doc.scene.get(&id).unwrap().end_binding.clone().expect("bound");
    assert!((b.focus[0] - 0.15).abs() < 1e-6 && b.focus[1] == 1.0, "{:?}", b.focus);
    // The start snaps too: pressing near the right middle starts there.
    let id = arrow(&mut e, (206.0, 45.0), (500.0, 45.0));
    let b = e.doc.scene.get(&id).unwrap().start_binding.clone().expect("bound");
    assert_eq!(b.focus, [1.0, 0.5]);
    // Dragging an existing end onto a middle snaps it as well.
    let c = rect(&mut e, 400.0, 200.0, 100.0, 100.0);
    let id2 = arrow(&mut e, (100.0, -200.0), (600.0, -200.0));
    select(&mut e, &[&id2]);
    let (_, h) = e.handles().into_iter().find(|(h, _)| *h == Handle::End).expect("end handle");
    e.pointer_down(h, false, 0.5, false);
    e.pointer_drag(Point::new(455.0, 195.0), false, 0.5);
    assert_eq!(e.bind_anchor(), Some(Point::new(450.0, 200.0)), "the snapped middle is shown while dragging");
    e.pointer_up(Point::new(455.0, 195.0), false, 0.5);
    let b = e.doc.scene.get(&id2).unwrap().end_binding.clone().expect("bound");
    assert_eq!((b.element_id.as_str(), b.focus), (c.as_str(), [0.5, 0.0]));
    assert!(e.bind_anchor().is_none());
}

#[test]
fn aiming_the_arrow_tool_shows_the_shape_and_its_snap_point() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 200.0, 100.0);
    e.set_tool(Tool::Arrow);
    assert!(e.aim(Point::new(100.0, 96.0)));
    assert_eq!(e.bind_hover().map(|s| s.id.clone()), Some(a.clone()));
    assert_eq!(e.bind_anchor(), Some(Point::new(100.0, 100.0)));
    assert!(!e.aim(Point::new(101.0, 97.0)), "no change, no redraw");
    // Inside but away from the middles: the shape, no snap point.
    assert!(e.aim(Point::new(50.0, 50.0)));
    assert!(e.bind_hover().is_some() && e.bind_anchor().is_none());
    assert!(e.aim(Point::new(600.0, 600.0)));
    assert!(e.bind_hover().is_none());
    // Not with other tools.
    e.set_tool(Tool::Select);
    e.aim(Point::new(100.0, 96.0));
    assert!(e.bind_hover().is_none());
}

/// Marcus's diagram (7 Dec): two boxes side by side, a wide "Common pages" box below, and an elbow
/// arrow from the bottom middle of each top box into the top middle of the wide box. Drawn a little
/// off the middles; both ends snap, each arrow goes down, across and down, the two meet at one
/// point, and it all holds when the boxes move, after undo, and through an Excalidraw file.
#[test]
fn scenario_two_boxes_into_one_with_elbows_from_their_bottoms() {
    let mut e = ed();
    // As in the picture: the wide box sits close under the tall top boxes, so the side of a top
    // box facing the meeting point is its inner side, not its bottom.
    let left = rect(&mut e, 0.0, 0.0, 450.0, 300.0);
    let right = rect(&mut e, 900.0, 0.0, 450.0, 300.0);
    let common = rect(&mut e, 0.0, 400.0, 1350.0, 200.0);
    // 5 past the edge of the boxes' 2 pt strokes.
    let g = oc_model::connect::GAP + 1.0;
    let a1 = arrow(&mut e, (231.0, 306.0), (668.0, 394.0));
    e.set_arrow_type(oc_model::ArrowType::Elbow);
    let a2 = arrow(&mut e, (1119.0, 307.0), (681.0, 393.0));
    e.set_arrow_type(oc_model::ArrowType::Elbow);

    let check = |e: &Editor, dx_left: f64, dy_common: f64| {
        let meet = Point::new(675.0, 400.0 + dy_common - g);
        for (id, from, x) in [(&a1, &left, 225.0 + dx_left), (&a2, &right, 1125.0)] {
            let l = e.doc.scene.get(id).unwrap();
            let sb = l.start_binding.as_ref().expect("start bound");
            let eb = l.end_binding.as_ref().expect("end bound");
            assert_eq!((sb.element_id.as_str(), sb.focus), (from.as_str(), [0.5, 1.0]), "{id}: bottom middle");
            assert_eq!((eb.element_id.as_str(), eb.focus), (common.as_str(), [0.5, 0.0]), "{id}: top middle");
            let p = l.world_points();
            assert!(orthogonal(&p) && p.len() == 4, "{id}: down, across, down: {p:?}");
            assert!((p[0] - Point::new(x, 300.0 + g)).hypot() < 1e-6, "{id}: out of the bottom middle: {p:?}");
            assert!((p[1].x - p[0].x).abs() < 1e-6 && p[1].y > p[0].y, "{id}: first leg down: {p:?}");
            assert!((p[2].y - p[1].y).abs() < 1e-6, "{id}: across: {p:?}");
            assert!((p[3] - meet).hypot() < 1e-6 && (p[2].x - p[3].x).abs() < 1e-6 && p[2].y < p[3].y,
                    "{id}: down into the top middle: {p:?}");
        }
        // The two cross at the same height, so they join into one line, as in the picture.
        let y = |id: &String| e.doc.scene.get(id).unwrap().world_points()[1].y;
        assert!((y(&a1) - y(&a2)).abs() < 1e-6);
    };
    check(&e, 0.0, 0.0);
    // Moving the wide box down and the left box right: the arrows follow and keep their shape.
    select(&mut e, &[&common]);
    e.nudge(0.0, 60.0);
    check(&e, 0.0, 60.0);
    select(&mut e, &[&left]);
    e.nudge(50.0, 0.0);
    check(&e, 50.0, 60.0);
    e.undo();
    e.undo();
    check(&e, 0.0, 0.0);
    // Out to Excalidraw and back: the ends stay on the same middles.
    let elements: Vec<Element> = e.doc.scene.live().cloned().collect();
    let back = crate::excalidraw::import(crate::excalidraw::export(&elements, |_| None).as_bytes()).unwrap();
    for id in [&a1, &a2] {
        let l = back.elements.iter().find(|x| &x.id == id).unwrap();
        assert_eq!(l.start_binding.as_ref().unwrap().focus, [0.5, 1.0]);
        assert_eq!(l.end_binding.as_ref().unwrap().focus, [0.5, 0.0]);
        assert_eq!(l.style.arrow_type, oc_model::ArrowType::Elbow);
    }
}

#[test]
fn clicking_an_elbow_segment_selects_the_arrow() {
    let mut e = ed();
    rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    rect(&mut e, 300.0, 200.0, 100.0, 100.0);
    let id = arrow(&mut e, (50.0, 50.0), (350.0, 250.0));
    e.set_arrow_type(oc_model::ArrowType::Elbow);
    let pts = e.doc.scene.get(&id).unwrap().world_points();
    // A point halfway along the longest segment, away from both shapes.
    let (a, b) = pts.windows(2).map(|w| (w[0], w[1])).max_by(|x, y| x.0.distance(x.1).total_cmp(&y.0.distance(y.1))).unwrap();
    e.escape();
    assert!(e.selection.is_empty());
    let m = a.midpoint(b);
    e.pointer_down(m, false, 0.5, false);
    e.pointer_up(m, false, 0.5);
    assert_eq!(e.selection, vec![id]);
}

#[test]
fn snapping_puts_drawn_moved_and_resized_shapes_on_the_grid() {
    let mut e = Editor::new(Scene::default());
    assert!(e.snap, "on by default");
    let id = rect(&mut e, 13.0, 27.0, 95.0, 49.0);
    let r = e.doc.scene.get(&id).unwrap().clone();
    assert_eq!((r.x, r.y, r.width, r.height), (20.0, 20.0, 80.0, 60.0));
    // Move by an odd amount: the top-left lands on the grid.
    drag(&mut e, (20.0, 35.0), (53.0, 46.0), false);
    let r = e.doc.scene.get(&id).unwrap().clone();
    assert_eq!((r.x, r.y), (60.0, 40.0));
    // Resize from the east edge.
    e.pointer_down(Point::new(144.0, 70.0), false, 0.5, false);
    e.pointer_up(Point::new(187.0, 70.0), false, 0.5);
    assert_eq!(e.doc.undo_label(), Some("Resize"));
    let r = e.doc.scene.get(&id).unwrap().clone();
    assert_eq!(r.x + r.width, 180.0);
    // Lines snap their ends; pen strokes keep their points.
    e.set_tool(Tool::Line);
    drag(&mut e, (301.0, 302.0), (389.0, 411.0), false);
    let (s, t) = ends(&e, &e.selection[0].clone());
    assert_eq!((s, t), (Point::new(300.0, 300.0), Point::new(380.0, 420.0)));
    e.set_tool(Tool::Pen);
    drag(&mut e, (501.0, 503.0), (557.0, 529.0), false);
    let p = e.doc.scene.get(&e.selection.first().cloned().unwrap_or_default()).map(|x| x.world_points());
    let _ = p;
    let pen = e.doc.scene.live().find(|x| matches!(x.kind, Kind::Freedraw { .. })).unwrap();
    assert!((pen.x - 501.0).abs() < 1e-6, "pen keeps its first point {}", pen.x);
}

#[test]
fn command_drag_ignores_the_grid() {
    let mut e = Editor::new(Scene::default());
    e.snap_bypass = true;
    let id = rect(&mut e, 13.0, 27.0, 95.0, 49.0);
    let r = e.doc.scene.get(&id).unwrap();
    assert_eq!((r.x, r.y), (13.0, 27.0));
}

#[test]
fn changing_a_texts_size_or_words_moves_arrows_bound_to_it() {
    let mut e = ed();
    e.set_tool(Tool::Text);
    e.begin_text(None, Point::new(300.0, 40.0), false).unwrap();
    let t = e.commit_text("Hi").unwrap();
    let id = arrow(&mut e, (0.0, 50.0), (305.0, 50.0));
    assert_eq!(e.doc.scene.get(&id).unwrap().end_binding.as_ref().unwrap().element_id, t);
    let before = ends(&e, &id).1;
    select(&mut e, &[&t]);
    e.set_font_size(FONT_SIZES[3]);
    assert_eq!(e.doc.undo_label(), Some("Change Text Size"));
    let after = ends(&e, &id).1;
    assert!(after.x < before.x - 2.0, "grows to the left too: {before:?} → {after:?}");
    e.undo();
    assert_eq!(ends(&e, &id).1, before);
    e.begin_text(Some(t.clone()), Point::ZERO, false);
    e.commit_text("A much longer label");
    assert_ne!(ends(&e, &id).1, before);
}

#[test]
fn groups_select_move_duplicate_and_ungroup_together() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 100.0, 100.0);
    let b = rect(&mut e, 200.0, 0.0, 100.0, 100.0);
    let c = rect(&mut e, 400.0, 0.0, 100.0, 100.0);
    let id = arrow(&mut e, (450.0, 50.0), (600.0, 50.0));
    select(&mut e, &[&a, &b, &c]);
    assert!(e.can_group());
    e.group();
    assert_eq!(e.doc.undo_label(), Some("Group"));
    // A click on one member selects the group.
    e.escape();
    e.pointer_down(Point::new(0.0, 30.0), false, 0.5, false);
    e.pointer_up(Point::new(0.0, 30.0), false, 0.5);
    assert_eq!(e.selection.len(), 3);
    // Dragging it moves all three, and the arrow bound to one member follows.
    let before = ends(&e, &id).0;
    drag(&mut e, (0.0, 30.0), (0.0, 60.0), false);
    assert_eq!(e.doc.scene.get(&c).unwrap().y, 30.0);
    assert!(ends(&e, &id).0.y > before.y + 10.0);
    // Double-click enters the group: a click then selects one member; Escape goes back out.
    assert!(e.enter_group(Point::new(200.0, 60.0)));
    assert_eq!(e.selection, vec![b.clone()]);
    e.pointer_down(Point::new(400.0, 60.0), false, 0.5, false);
    e.pointer_up(Point::new(400.0, 60.0), false, 0.5);
    assert_eq!(e.selection, vec![c.clone()]);
    e.escape();
    assert_eq!(e.selection.len(), 3);
    // Duplicates form a new group of their own.
    e.duplicate();
    let copies: Vec<Element> = e.selected().into_iter().cloned().collect();
    assert_eq!(copies.len(), 3);
    let g = copies[0].group_ids.clone();
    assert!(copies.iter().all(|x| x.group_ids == g));
    assert_ne!(g, e.doc.scene.get(&a).unwrap().group_ids);
    // Ungroup: members stay selected, then a click selects one shape.
    select(&mut e, &[&a, &b, &c]);
    assert!(e.can_ungroup());
    e.ungroup();
    assert!(e.doc.scene.get(&a).unwrap().group_ids.is_empty());
    e.escape();
    e.pointer_down(Point::new(0.0, 60.0), false, 0.5, false);
    e.pointer_up(Point::new(0.0, 60.0), false, 0.5);
    assert_eq!(e.selection, vec![a]);
}

#[test]
fn images_are_fitted_selected_and_keep_their_proportions() {
    let mut e = ed();
    let id = e.add_image("abc", (1600.0, 1200.0), Point::new(500.0, 400.0));
    let im = e.doc.scene.get(&id).unwrap().clone();
    assert_eq!((im.width, im.height), (800.0, 600.0));
    assert_eq!(im.center(), Point::new(500.0, 400.0));
    assert_eq!(e.selection, vec![id.clone()]);
    assert_eq!(e.doc.undo_label(), Some("Add Image"));
    assert_eq!(e.image_files(), vec!["abc".to_string()]);
    // Dragging the SE corner sideways scales both ways.
    let (_, se) = e.handles().into_iter().find(|(h, _)| *h == Handle::SE).unwrap();
    e.pointer_down(se, false, 0.5, false);
    e.pointer_up(Point::new(se.x - 400.0, se.y), false, 0.5);
    let im = e.doc.scene.get(&id).unwrap().clone();
    assert!((im.width / im.height - 4.0 / 3.0).abs() < 1e-6, "{} × {}", im.width, im.height);
}

#[test]
fn sticky_notes_are_placed_typed_into_and_grow_with_their_text() {
    let mut e = ed();
    e.set_tool(Tool::Sticky);
    drag(&mut e, (300.0, 300.0), (300.0, 300.0), false);
    let id = e.selection[0].clone();
    let n = e.doc.scene.get(&id).unwrap().clone();
    assert_eq!((n.width, n.height, n.center()), (200.0, 200.0, Point::new(300.0, 300.0)));
    assert_eq!(n.style.fill, oc_model::geom::STICKY_FILL);
    assert_eq!(e.text_request.take(), Some(id.clone()));
    assert_eq!(e.tool, Tool::Select);
    // Typing goes in at the padding, wrapping inside the card.
    let t = e.begin_text(Some(id.clone()), Point::ZERO, false).unwrap();
    assert_eq!(t.anchor, Point::new(n.x + 12.0, n.y + 12.0));
    assert_eq!(t.wrap, Some(176.0));
    assert_eq!(alpha_overrides(&e).get(&id), Some(&1.0));
    let long = "word ".repeat(120);
    e.commit_text(&long);
    let n = e.doc.scene.get(&id).unwrap().clone();
    assert!(matches!(&n.kind, Kind::Sticky { text, .. } if text.starts_with("word word")));
    assert!(n.height > 200.0 && n.width == 200.0, "{} × {}", n.width, n.height);
    // Emptied, the note stays; a double-click target finds it.
    e.begin_text(Some(id.clone()), Point::ZERO, false);
    e.commit_text("");
    assert!(!e.doc.scene.get(&id).unwrap().is_deleted);
    assert_eq!(e.text_at(Point::new(300.0, 300.0)), Some(id));
}

#[test]
fn frames_hold_move_and_release_their_shapes() {
    let mut e = ed();
    let a = rect(&mut e, 50.0, 50.0, 40.0, 40.0);
    // A frame drawn around a shape takes it and sits below it.
    e.set_tool(Tool::Frame);
    drag(&mut e, (0.0, 0.0), (300.0, 200.0), false);
    let f = e.selection[0].clone();
    assert_eq!(e.tool, Tool::Select);
    assert!(matches!(&e.doc.scene.get(&f).unwrap().kind, Kind::Frame { name } if name == "Frame 1"));
    assert!(e.doc.scene.get(&f).unwrap().z < e.doc.scene.get(&a).unwrap().z);
    assert_eq!(e.doc.scene.get(&a).unwrap().frame_id.as_deref(), Some(f.as_str()));
    // A shape drawn inside joins; one drawn outside does not.
    let b = rect(&mut e, 150.0, 100.0, 40.0, 40.0);
    let c = rect(&mut e, 400.0, 100.0, 40.0, 40.0);
    assert_eq!(e.doc.scene.get(&b).unwrap().frame_id.as_deref(), Some(f.as_str()));
    assert!(e.doc.scene.get(&c).unwrap().frame_id.is_none());
    // Clicking inside the frame (not on its border) does not pick the frame.
    e.pointer_down(Point::new(250.0, 30.0), false, 0.5, false);
    e.pointer_up(Point::new(250.0, 30.0), false, 0.5);
    assert!(e.selection.is_empty());
    // Moving the frame by its title moves its shapes in one step.
    drag(&mut e, (20.0, -10.0), (120.0, -10.0), false);
    assert_eq!(e.selection, vec![f.clone()]);
    assert_eq!(e.doc.scene.get(&a).unwrap().x, 150.0);
    assert_eq!(e.doc.scene.get(&b).unwrap().x, 250.0);
    assert_eq!(e.doc.scene.get(&c).unwrap().x, 400.0);
    assert_eq!(e.doc.undo_label(), Some("Move"));
    // Dragging a shape out leaves the frame; back in joins it again.
    drag(&mut e, (150.0, 70.0), (150.0, 470.0), false);
    assert!(e.doc.scene.get(&a).unwrap().frame_id.is_none());
    e.undo();
    assert_eq!(e.doc.scene.get(&a).unwrap().frame_id.as_deref(), Some(f.as_str()));
    // Duplicating the frame copies its shapes into the new frame.
    select(&mut e, &[&f]);
    let n = live(&e);
    e.duplicate();
    assert_eq!(live(&e), n + 3);
    let nf = e.selection[0].clone();
    let kids = e.doc.scene.live().filter(|x| x.frame_id.as_deref() == Some(nf.as_str())).count();
    assert_eq!(kids, 2);
    e.undo();
    // Deleting the frame keeps its shapes, outside any frame.
    select(&mut e, &[&f]);
    e.delete_selection();
    assert!(e.doc.scene.get(&a).is_some_and(|x| !x.is_deleted && x.frame_id.is_none()));
    e.undo();
    assert_eq!(e.doc.scene.get(&b).unwrap().frame_id.as_deref(), Some(f.as_str()));
}

#[test]
fn frame_selection_wraps_the_selection() {
    let mut e = ed();
    let a = rect(&mut e, 100.0, 100.0, 40.0, 40.0);
    let b = rect(&mut e, 200.0, 150.0, 40.0, 40.0);
    select(&mut e, &[&a, &b]);
    assert!(e.can_frame_selection());
    e.frame_selection();
    let f = e.selection[0].clone();
    let fr = e.doc.scene.get(&f).unwrap();
    assert_eq!((fr.x, fr.y, fr.width, fr.height), (80.0, 80.0, 180.0, 130.0));
    for id in [&a, &b] {
        assert_eq!(e.doc.scene.get(id).unwrap().frame_id.as_deref(), Some(f.as_str()));
    }
    assert_eq!(e.doc.undo_label(), Some("Frame Selection"));
    e.undo();
    assert!(e.doc.scene.get(&a).unwrap().frame_id.is_none());
}

#[test]
fn arrange_restacks_the_selection() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 40.0, 40.0);
    let b = rect(&mut e, 100.0, 0.0, 40.0, 40.0);
    let c = rect(&mut e, 200.0, 0.0, 40.0, 40.0);
    let order = |e: &Editor| e.doc.scene.live().map(|x| x.id.clone()).collect::<Vec<_>>();
    select(&mut e, &[&a]);
    e.arrange(Order::Forward);
    assert_eq!(order(&e), vec![b.clone(), a.clone(), c.clone()]);
    assert_eq!(e.doc.undo_label(), Some("Bring Forward"));
    e.arrange(Order::Front);
    assert_eq!(order(&e), vec![b.clone(), c.clone(), a.clone()]);
    e.arrange(Order::Backward);
    assert_eq!(order(&e), vec![b.clone(), a.clone(), c.clone()]);
    e.arrange(Order::Back);
    assert_eq!(order(&e), vec![a.clone(), b.clone(), c.clone()]);
    e.undo();
    assert_eq!(order(&e), vec![b.clone(), a.clone(), c.clone()]);
}

#[test]
fn align_distribute_and_lock() {
    let mut e = ed();
    let a = rect(&mut e, 0.0, 0.0, 40.0, 40.0);
    let b = rect(&mut e, 100.0, 30.0, 20.0, 20.0);
    let c = rect(&mut e, 300.0, 70.0, 60.0, 10.0);
    let x = |e: &Editor, id: &String| e.doc.scene.get(id).unwrap().x;
    let y = |e: &Editor, id: &String| e.doc.scene.get(id).unwrap().y;
    select(&mut e, &[&a, &b]);
    assert!(e.can_align() && !e.can_distribute());
    e.align(AlignTo::Top);
    assert_eq!((y(&e, &a), y(&e, &b)), (0.0, 0.0));
    e.align(AlignTo::Right);
    assert_eq!((x(&e, &a), x(&e, &b)), (80.0, 100.0));
    assert_eq!(e.doc.undo_label(), Some("Align"));
    e.undo();
    // Distribute: a 0..40, b 100..120, c 300..360: gaps become (360 - 120) / 2 = 120.
    select(&mut e, &[&a, &b, &c]);
    e.distribute(true);
    assert_eq!((x(&e, &a), x(&e, &b), x(&e, &c)), (0.0, 160.0, 300.0));
    // Locked shapes keep still.
    select(&mut e, &[&b]);
    e.toggle_lock();
    assert!(e.all_locked());
    e.nudge(10.0, 0.0);
    assert_eq!(x(&e, &b), 160.0);
    e.toggle_lock();
    assert!(!e.all_locked());
}

#[test]
fn remove_frame_keeps_its_shapes() {
    let mut e = ed();
    let a = rect(&mut e, 10.0, 10.0, 20.0, 20.0);
    select(&mut e, &[&a]);
    e.frame_selection();
    let f = e.selection[0].clone();
    assert!(e.can_remove_frame());
    e.remove_frame();
    assert!(e.doc.scene.get(&f).unwrap().is_deleted);
    assert_eq!(e.selection, vec![a.clone()]);
    assert!(e.doc.scene.get(&a).unwrap().frame_id.is_none());
}

#[test]
fn arrows_get_a_head_at_both_ends_and_undo_back_to_one() {
    let mut e = ed();
    let id = arrow(&mut e, (0.0, 0.0), (200.0, 0.0));
    e.set_tool(Tool::Line);
    drag(&mut e, (0.0, 100.0), (200.0, 100.0), false);
    let line = e.selection[0].clone();
    assert!(!e.doc.scene.get(&id).unwrap().style.start_head.is_some());
    select(&mut e, &[&id, &line]);
    e.set_start_head(true);
    assert_eq!(e.doc.undo_label(), Some("Change Arrowheads"));
    assert!(e.doc.scene.get(&id).unwrap().style.start_head.is_some());
    // Lines have no heads to change.
    assert!(!e.doc.scene.get(&line).unwrap().style.start_head.is_some());
    // The next arrow drawn keeps the choice.
    let next = arrow(&mut e, (0.0, 200.0), (200.0, 200.0));
    assert!(e.doc.scene.get(&next).unwrap().style.start_head.is_some());
    e.undo(); // the new arrow
    e.undo(); // the heads
    assert!(!e.doc.scene.get(&id).unwrap().style.start_head.is_some());
    e.redo();
    assert!(e.doc.scene.get(&id).unwrap().style.start_head.is_some());
    // Setting what is already there adds no undo step.
    select(&mut e, &[&id]);
    e.set_start_head(true);
    assert_eq!(e.doc.undo_label(), Some("Change Arrowheads"));
    e.undo();
    assert!(!e.doc.scene.get(&id).unwrap().style.start_head.is_some());
}

/// Does any segment of `pts` pass through the inside of `b`?
fn route_crosses(pts: &[Point], b: Rect) -> bool {
    let b = b.inset(-1.0);
    pts.windows(2).any(|w| (0..=40).any(|i| b.contains(w[0].lerp(w[1], i as f64 / 40.0))))
}

/// Elbow arrows from one box to several don't cut through the other targets (both layouts the
/// architecture diagram tried on 8 Dec), and still leave and arrive at right angles.
#[test]
fn elbow_fan_out_goes_around_the_other_targets() {
    let layouts = [
        // The core left, three targets stacked to its right.
        json!([
            {"type": "rectangle", "ref": "core", "x": 0, "y": 660, "width": 260, "height": 70},
            {"type": "rectangle", "ref": "t1", "x": 420, "y": 520, "width": 260, "height": 60},
            {"type": "rectangle", "ref": "t2", "x": 420, "y": 620, "width": 260, "height": 60},
            {"type": "rectangle", "ref": "t3", "x": 420, "y": 720, "width": 260, "height": 60},
        ]),
        // The core above, three targets in a row below it.
        json!([
            {"type": "rectangle", "ref": "core", "x": 0, "y": 540, "width": 260, "height": 80},
            {"type": "rectangle", "ref": "t1", "x": 0, "y": 700, "width": 200, "height": 70},
            {"type": "rectangle", "ref": "t2", "x": 240, "y": 700, "width": 200, "height": 70},
            {"type": "rectangle", "ref": "t3", "x": 480, "y": 700, "width": 200, "height": 70},
        ]),
    ];
    for (n, shapes) in layouts.into_iter().enumerate() {
        let mut e = ed();
        let mut specs = shapes.as_array().unwrap().clone();
        for t in ["t1", "t2", "t3"] {
            specs.push(json!({"type": "arrow", "ref": format!("a-{t}"), "arrow_type": "elbow", "start": {"ref": "core"}, "end": {"ref": t}}));
        }
        let added = e.agent_add(&specs, "Added").unwrap();
        let boxes: Vec<(String, Rect)> = ["core", "t1", "t2", "t3"]
            .iter()
            .map(|r| {
                let b = e.doc.scene.get(&added.refs[*r]).unwrap();
                (r.to_string(), b.world_bounds())
            })
            .collect();
        for t in ["t1", "t2", "t3"] {
            let pts = e.doc.scene.get(&added.refs[&format!("a-{t}")]).unwrap().world_points();
            assert!(pts.windows(2).all(|w| (w[0].x - w[1].x).abs() < 1e-6 || (w[0].y - w[1].y).abs() < 1e-6), "layout {n}, {t}: {pts:?}");
            for (name, b) in &boxes {
                if name != "core" && name != t {
                    assert!(!route_crosses(&pts, *b), "layout {n}: the arrow to {t} cuts through {name}: {pts:?}");
                }
            }
        }
    }
}

/// Moving a shape re-routes its elbow arrows around what is now in the way.
#[test]
fn elbow_arrows_reroute_around_a_shape_moved_into_their_way() {
    let mut e = ed();
    let added = e
        .agent_add(
            json!([
                {"type": "rectangle", "ref": "a", "x": 0, "y": 0, "width": 100, "height": 60},
                {"type": "rectangle", "ref": "c", "x": 500, "y": 0, "width": 100, "height": 60},
                {"type": "rectangle", "ref": "b", "x": 240, "y": 300, "width": 100, "height": 100},
                {"type": "arrow", "ref": "l", "arrow_type": "elbow", "start": {"ref": "a"}, "end": {"ref": "c"}}
            ])
            .as_array()
            .unwrap(),
            "Added",
        )
        .unwrap();
    let (b, l) = (added.refs["b"].clone(), added.refs["l"].clone());
    let straight = e.doc.scene.get(&l).unwrap().world_points();
    assert_eq!(straight.len(), 2, "nothing in the way: one straight run {straight:?}");
    e.agent_update(json!([{"id": b, "y": -20}]).as_array().unwrap(), "Moved").unwrap();
    let pts = e.doc.scene.get(&l).unwrap().world_points();
    assert!(!route_crosses(&pts, e.doc.scene.get(&b).unwrap().world_bounds()), "{pts:?}");
    e.undo();
    assert_eq!(e.doc.scene.get(&l).unwrap().world_points(), straight);
}

/// Routing stays cheap in a big scene: dragging a shape with ten elbow arrows through a crowd.
#[test]
fn elbow_routing_in_a_crowded_scene_is_fast() {
    let mut e = ed();
    let mut specs = Vec::new();
    for i in 0..100 {
        for j in 0..100 {
            specs.push(json!({"type": "rectangle", "x": i * 140, "y": j * 120, "width": 80, "height": 60}));
        }
    }
    for chunk in specs.chunks(2000) {
        e.agent_add(chunk, "Crowd").unwrap();
    }
    let mut specs = vec![json!({"type": "rectangle", "ref": "hub", "x": 7000, "y": 6000, "width": 80, "height": 60})];
    for k in 0..10 {
        specs.push(json!({"type": "ellipse", "ref": format!("t{k}"), "x": 6500 + k * 140, "y": 6600, "width": 60, "height": 40}));
        specs.push(json!({"type": "arrow", "arrow_type": "elbow", "start": {"ref": "hub"}, "end": {"ref": format!("t{k}")}}));
    }
    let added = e.agent_add(&specs, "Hub").unwrap();
    assert!(e.doc.scene.len_live() > 10_000);
    let hub = added.refs["hub"].clone();
    let t = std::time::Instant::now();
    for step in 0..20 {
        e.agent_update(json!([{"id": hub, "x": 7000 + step * 7, "y": 6000 - step * 5}]).as_array().unwrap(), "Moved").unwrap();
    }
    let per = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
    eprintln!("re-routing 10 elbow arrows among 10k shapes: {per:.2} ms per move");
    assert!(per < if cfg!(debug_assertions) { 250.0 } else { 16.0 }, "{per:.2} ms per move");
}

