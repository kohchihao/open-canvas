# Backlog

Requirements agreed but not scheduled into a milestone yet. Each moves into a milestone's story
file when it is planned.

## Moved to M3 Features

B1 and B2 are now stories S1 and S2 in docs/stories/M3.md (7 Dec). Kept here for their history.

### B1 Snap to grid
Requested by Marcus, 6 Dec. As someone drawing a diagram I want shapes to line up on the grid
without effort, and to turn that off when I want free placement.
- [ ] On by default for new and existing canvases.
- [ ] Snaps to the 20 pt dot grid: drawing a shape (start and end corner), moving, resizing with a
      handle, and line/arrow end points. Pen drawings keep their stroke points; only moving them snaps.
- [ ] Moving a selection snaps its bounding box's top-left corner, so shapes keep their offsets.
- [ ] Toggle: View › Snap to Grid (checkmark), with a shortcut, and saved as a setting so it
      survives relaunch.
- [ ] Holding ⌘ while dragging ignores snapping for that drag (as in other drawing apps).
- [ ] Rotation keeps Shift for 15° steps; snapping does not change angles.
- [ ] Snapping lives in the Rust editor (`editor.rs`) with unit tests; Swift only forwards the toggle.
- [ ] Works the same with the grid hidden (snapping and showing the grid are separate settings).

Open questions for when it is built: the shortcut (⌘' is Show Grid; Excalidraw uses ⌘'
for snap), whether the toggle is per canvas or app-wide, and whether text snaps.

### B2 Export selection as PNG
Requested by Marcus, 7 Dec. As someone sharing part of a canvas I want to select a few shapes
and export only them as a PNG.
- [ ] File › Export Selection as PNG… (enabled when something is selected), also in the Export
      capsule's menu and the selection's context menu.
- [ ] Only the selected shapes are drawn; bounds are their tight bounds plus padding.
- [ ] Options in the save panel: scale 1x–4x, transparent or canvas background, light or dark ink.
- [ ] Goes through the same `Painter`/`vello_cpu` path as the whole-canvas export, so it matches
      the screen.
