# Connectors (before M2.5)

Requested by Marcus, 7 Dec: lines and arrows connect at both ends, arrows follow when a shape
moves (as in Excalidraw), and right-angle (elbow) arrows. No curved arrows or arrow labels yet.

**Status (7 Dec): done.** Commits 943084b (C1), e817923 (C2), bcb5023 (C3) and the C4 commit.
Geometry in `oc_model::connect` (8 tests), editor rules in `oc-ffi/src/editor/connect.rs`
(9 editor tests), self-test: bind, move, follow, undo, elbow, and bound ends after reopen
(39/39 pass). Picture: docs/snapshots/connectors-elbow-light.png.

### C1 Binding
- [x] Drawing a line or arrow, or dragging one of its ends, binds that end to a Rectangle, Ellipse,
      Diamond or Text when the end is dropped on the shape or within ~8 pt (screen) of its outline.
- [x] While dragging, the shape that would bind shows its outline in the accent colour.
- [x] The arrow stores `start_binding` / `end_binding` {element_id, focus, gap}; the shape stores
      `bound_elements`. Old canvases load unchanged (all fields optional).
- [x] A bound end sits on the shape's outline, `gap` (4) outside it, aimed at the focus point.

### C2 Following
- [x] Moving, resizing, rotating and nudging a shape re-routes its arrows live, in the same undo step.
- [x] Moving an arrow on its own, or dragging an end away, unbinds that end.
- [x] Duplicating / pasting shapes with their arrows binds the copies to the copied shapes; an end
      whose shape was not copied is unbound.
- [x] Deleting a shape unbinds its arrows; undo restores shape and binding together.
- [x] Bindings save and reload.

### C3 Elbow arrows
- [x] Inspector "Arrow type": Straight / Elbow, for arrows and lines (and for the next one drawn).
- [x] Elbow routes are orthogonal, leave and enter bound shapes perpendicular to the side facing
      the other end, and go around (not through) the two shapes when they face away.
- [x] An end attached on or near an edge (within 12 pt, or a quarter of the shape's smaller side)
      leaves and enters through that edge, as in Excalidraw: an arrow can come out of the bottom
      of a box toward a box below and to the side (down, across, down). Marcus, 7 Dec. Ends
      attached well inside a shape keep the facing side. Rotated shapes always use the facing side.
- [x] Snap points (Marcus, 7 Dec): the middle of each side of a shape is a snap point. With the
      Arrow or Line tool the shape under the pointer is outlined with its four snap points before
      pressing; a line end pressed, drawn or dragged within 14 pt of one lands exactly on it (the
      dot fills). Elsewhere on or near a shape the end binds where it is let go, as before.
      Shift (angle steps) wins over snapping.
- [x] Scenario test for Marcus's diagram (two boxes into one, elbows out of their bottoms):
      `scenario_two_boxes_into_one_with_elbows_from_their_bottoms` in editor/tests.rs (snaps,
      down–across–down, one meeting point, moves, undo, Excalidraw round trip; fails if either the
      edge-side or the snap fix is removed) and the self-test's "two boxes into one" check (real
      mouse drags). Picture: docs/snapshots/connectors-elbow-bottom-light.png.
- [x] Re-routes live while shapes move; the arrowhead follows the last segment.
- [x] The middle segment has a handle: dragging it moves the segment; the offset is kept (as a
      fraction between the ends) when the shapes move.

### C4 Hit-testing, look, export
- [x] Clicking anywhere on an elbow path selects it; the eraser and marquee work on it.
- [x] Sketchy look works on both types; PNG export includes them.

### C5 Arrowheads (Marcus, 8 Dec)
- [x] Inspector "Arrowheads": End or Both. An arrow always has at least one head, so there is no
      None (a line is the headless tool). Both draws a second head on the first segment, Clean
      and Sketchy, straight and elbow, live and in PNG/SVG export; one undo step ("Change
      Arrowheads"); with nothing selected it sets the next arrow. Stored as `style.start_head`
      (left out when off, so older documents load unchanged).
- [x] Excalidraw: arrows with heads at both ends keep both on import (no longer listed as
      skipped); export writes `startArrowhead: "arrow"` for them.

Tests: Rust unit tests for outline hits and routing; self-test binds, moves a shape, checks the
arrow followed, undoes, and checks the binding after reopen.
