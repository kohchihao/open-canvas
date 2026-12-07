# M2 status (7 Dec)

Run: `./build.sh --open`. Self-test (33 checks, own store, never the real library):
`OPENCANVAS_STORE=/tmp/t.sqlite ~/Applications/OpenCanvas.app/Contents/MacOS/OpenCanvas --selftest /tmp/out`,
then `--selftest-verify /tmp/out` on the same store. `--selftest-fullscreen` runs the checks in
full screen (needs the display awake).

## Done
| Story | Commit | What |
|---|---|---|
| Store + UniFFI | 30eafb0 | Migration 2; Spaces/canvases create, rename, reorder, colour + icon, pin, archive/restore; each Space reopens its last canvas. Unit-tested. |
| Sidebar | aaa58bf | Floating panel per the mockup (inset 8, 248, radius 18, Space tint); Space row menu (switch, New, Rename, Colour, Icon); Search Canvases; Pinned / Canvases; rename, pin, archive. File › New Canvas ⌘N, New Space ⇧⌘N; View › Hide Sidebar ⌃⌘S, Go to Space ⌃1–9. |
| Centring | 8cd9b8a | New canvases, Zoom to Fit, zoom buttons and 100 % use the area between the panels; an untouched canvas re-centres when a panel opens or closes. |
| Space pager | 35c2634 | Port of OpenBoard's SpacePager / SpaceBar / theme blend (MIT, credited): two-finger swipe over the sidebar slides between Space pages with the spring and the Space colour blends; canvas switches near the end of the slide. Clicks and ⌃1–9 are instant. Space bar: four visible, current one shows its icon, drag to reorder Spaces. |
| Space home | 296e048 | All Canvases (sidebar row, ⇧⌘H): cards with vello_cpu pictures (off the main thread, cached until the canvas changes), name, pin, last change; empty-Space state with New Canvas. |
| Focus Mode | f570b7a | ⇧⌘F hides both panels; Show Panels capsule bottom right restores them. ⌃⌘F stays full screen. |
| Icon picker | 45874b5 | Port of OpenBoard's IconPicker: Emoji (search, categories) and SF Symbols tabs, trash clears. |
| Reorder + keys | 0b4a238 | Drag canvas rows to reorder (drop line); ↑ ↓ open the previous / next canvas once the list has focus. |

## Not done / not checked
- **Dark mode and full screen with the sidebar: not visually checked.** The display was asleep
  for the whole session (no window captures possible; full screen cannot start). Layout code
  handles both (no traffic-light spacer in full screen, palette colours in dark), and the click
  checks pass windowed. To do when the screen is awake: `--selftest-fullscreen`, plus light /
  dark / full-screen snapshots of the sidebar, Space home, Focus Mode and the icon picker.
- No snapshots of the M2 screens beyond `m2-sidebar-light.png` (same reason).
- Restoring archived canvases from the UI (store and FFI support it).

## Known issues
- Arrow keys work once a canvas row was clicked; the canvas then needs a click before tool
  keys (V, R, …) work again, as with any focused sidebar.
- Space home pictures of the open canvas can lag a moment behind the last edit (the home view
  flushes saves before it reads, so normally they match).
- A swipe in the sidebar only starts over the sidebar; the canvas keeps two-finger panning.
