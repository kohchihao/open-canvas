# Connectors (before M2.5)

Requested by Marcus, 7 Dec: lines and arrows connect at both ends, arrows follow when a shape
moves (as in Excalidraw), and right-angle (elbow) arrows. No curved arrows or arrow labels yet.

### C1 Binding
- [ ] Drawing a line or arrow, or dragging one of its ends, binds that end to a Rectangle, Ellipse,
      Diamond or Text when the end is dropped on the shape or within ~8 pt (screen) of its outline.
- [ ] While dragging, the shape that would bind shows its outline in the accent colour.
- [ ] The arrow stores `start_binding` / `end_binding` {element_id, focus, gap}; the shape stores
      `bound_elements`. Old canvases load unchanged (all fields optional).
- [ ] A bound end sits on the shape's outline, `gap` (4) outside it, aimed at the focus point.

### C2 Following
- [ ] Moving, resizing, rotating and nudging a shape re-routes its arrows live, in the same undo step.
- [ ] Moving an arrow on its own, or dragging an end away, unbinds that end.
- [ ] Duplicating / pasting shapes with their arrows binds the copies to the copied shapes; an end
      whose shape was not copied is unbound.
- [ ] Deleting a shape unbinds its arrows; undo restores shape and binding together.
- [ ] Bindings save and reload.

### C3 Elbow arrows
- [ ] Inspector "Arrow type": Straight / Elbow, for arrows and lines (and for the next one drawn).
- [ ] Elbow routes are orthogonal, leave and enter bound shapes perpendicular to the side facing
      the other end, and go around (not through) the two shapes when they face away.
- [ ] Re-routes live while shapes move; the arrowhead follows the last segment.
- [ ] The middle segment has a handle: dragging it moves the segment; the offset is kept (as a
      fraction between the ends) when the shapes move.

### C4 Hit-testing, look, export
- [ ] Clicking anywhere on an elbow path selects it; the eraser and marquee work on it.
- [ ] Sketchy look works on both types; PNG export includes them.

Tests: Rust unit tests for outline hits and routing; self-test binds, moves a shape, checks the
arrow followed, undoes, and checks the binding after reopen.
