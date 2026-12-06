# M2 status (paused 6 Dec, usage limit)

## Done
- **Store + UniFFI** (30eafb0): migration 2 (Space icon, last canvas, archived; canvas sort,
  pinned, archived). Create, rename, reorder, colour + icon, pin, archive/restore canvases,
  archive Spaces (not the last), each Space reopens its last canvas. Unit-tested in oc-store.
- **Floating sidebar** (`Library.swift`): inset 8, 248 wide, radius 18, panel glass tinted with
  the Space colour; 44 pt top row with the traffic lights and Hide Sidebar (⌃⌘S); Space row
  (24 pt colour square + name 15/20 bold, a menu to switch, add, rename, recolour); Search
  Canvases field; Pinned and Canvases sections, 28 pt rows, current row highlighted; double-click
  or context menu to rename, Pin/Unpin, Archive. Toolbar row and zoom capsule start after it;
  Show Sidebar capsule in the row when hidden.
- **File › New Canvas ⌘N, New Space ⇧⌘N; View › Hide/Show Sidebar ⌃⌘S, Go to Space ⌃1–9.**
- **Space bar (basic)**: dots at the bottom of the sidebar, current one in its colour; click switches.
- **Self-test**: Hide Sidebar takes clicks; New Canvas, rename, switch back, New Space, ⌃1 back
  to the first Space's last canvas. Snapshot: `docs/snapshots/m2-sidebar-light.png`.

## Not done
- Space switching as specced: port of openboard's SpacePager / SpaceBar / SpaceTheme (four visible
  dots with the current Space's icon, two-finger swipe with animation).
- Space home card grid with vello_cpu thumbnails, empty-Space state.
- Focus Mode ⇧⌘F with a Show Panels capsule.
- IconPicker (emoji + SF Symbols); the store already keeps an icon per Space.
- Drag to reorder canvases and Spaces in the UI (store and FFI support it).
- Restoring archived canvases from the UI.

## Known issues
- The canvas still spans the whole window, so a new canvas's origin sits behind the sidebar;
  centring should use the canvas column.
- Sidebar canvas rows are SwiftUI tap gestures, not buttons: keyboard focus/arrow-key
  navigation in the list is missing.
- Sidebar and selection accents follow the Space colour, but the swatch "Accent" in the
  inspector only updates after the next state refresh.
- Not checked in dark mode or full screen with the sidebar.
