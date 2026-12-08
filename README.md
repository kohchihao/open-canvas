# OpenCanvas

A hand-drawn style whiteboard for the Mac, in the spirit of Excalidraw, that works entirely
offline. Your drawings live in a library on your own disk: no account, no server, no network.

<p align="center">
  <img src="docs/snapshots/m3-sticky-image-light.png" width="49%" alt="A canvas with a sticky note and a picture, light">
  <img src="docs/snapshots/m3-sticky-image-dark.png" width="49%" alt="The same canvas, dark">
</p>

- **Native.** A SwiftUI and AppKit app for macOS 26 on Apple Silicon, with Liquid Glass panels, menus
  and shortcuts for everything, light and dark.
- **Fast.** Drawing is done by a Rust core that renders on the GPU with
  [vello](https://github.com/linebender/vello) (Metal). 10,000 shapes pan smoothly; see
  [docs/RESULTS.md](docs/RESULTS.md).
- **Excalidraw friendly.** Opens `.excalidraw` files, Excalidraw PNGs and SVGs with an embedded scene,
  and shapes copied in Excalidraw (⌘V). Exports `.excalidraw` files back.
- **Agents next.** A local MCP server, so assistants can read and draw on your canvases, is the next
  milestone (M4).

## Install (alpha)

OpenCanvas 0.1.0 is an early alpha. It needs **macOS 26 or later on Apple Silicon**.

1. Download `OpenCanvas-0.1.0-alpha-macos-arm64.zip` from
   [Releases](https://github.com/kohchihao/open-canvas/releases).
2. Unzip it and move `OpenCanvas.app` to your Applications folder.
3. Open it. The app isn't signed with an Apple Developer ID or notarized, so the first time macOS
   blocks it ("Apple could not verify…"). Click **Done**, then open **System Settings › Privacy &
   Security**, scroll down and click **Open Anyway** next to OpenCanvas. On recent macOS,
   right-click › Open no longer gets around this. Or, in Terminal:

   ```bash
   xattr -dr com.apple.quarantine /Applications/OpenCanvas.app
   ```

Things to know about the alpha:
- It may have bugs, and the library format may still change. Export canvases you care about
  (File › Export Canvas…) now and then.
- Your drawings stay in `~/Library/Application Support/OpenCanvas/library.sqlite`; the app never
  goes online.
- There are no automatic updates: download new versions from Releases.

## Features

**Drawing**
- Rectangle, ellipse, diamond, arrow, line, pen (pressure-aware), text, sticky note, frame, image,
  eraser.
- A Clean or Sketchy (hand-drawn) look per shape; stroke and fill colours, stroke width and style,
  sharp or round corners, opacity.
- Arrows bind to shapes and follow them when they move. Straight or elbow (right-angle) arrows; an
  end snaps to the middle of a shape's side, and an elbow leaves through the side it is attached to.
- Snap to a 20 pt grid (hold ⌘ to draw freely), Shift for 45° and 15° steps.
- Groups, frames that hold and clip their shapes, align, distribute, arrange, lock.
- Undo and redo for every change, with named steps ("Undo Move").

**Library**
- Spaces, each with its own colour, icon and canvases; a sidebar with search, pinning and
  reordering; All Canvases shows each canvas as a picture.
- Two-finger swipe between Spaces, ⌃1–⌃9 to jump to one.
- Focus Mode (⇧⌘F) hides the panels; full screen is supported.
- Everything saves as you go into one SQLite file:
  `~/Library/Application Support/OpenCanvas/library.sqlite`.

**In and out**

| | In | Out |
|---|---|---|
| PNG | Drop or paste a picture; an editable PNG (from OpenCanvas or Excalidraw) comes back as shapes | Whole canvas, selection or frame, 1x–4x, transparent or with background, light or dark; "Editable" keeps the drawing inside |
| SVG | Editable SVGs from OpenCanvas or Excalidraw ("Embed scene") | Same drawing as the screen; text as outlines; "Editable" option |
| `.ocanvas` | File › Import… (⌘O) or drop | File › Export Canvas… (⇧⌘S), lossless with pictures |
| Excalidraw | `.excalidraw` files, Excalidraw clipboard (⌘V), PNG and SVG | File › Export as Excalidraw File… |

Anything from Excalidraw that OpenCanvas has no equivalent for (embeds, for example) is listed in one
alert after the import.

## Agents and MCP

OpenCanvas comes with `ocanvas`, a small command line tool and MCP server inside the app, so
Claude Code and other agents can read and draw on your canvases. Everything stays on your Mac:
agents talk to the running app over a Unix socket only your user can open, and the app is the only
thing that writes your library. If the app isn't running, `ocanvas` starts it in the background.
Closing the window keeps OpenCanvas running in the menu bar; ⌘Q quits it.

Add it to Claude Code:

```bash
~/Applications/OpenCanvas.app/Contents/MacOS/ocanvas install-mcp
```

That runs this (use `--print` to just see it):

```bash
claude mcp add --scope user opencanvas -- ~/Applications/OpenCanvas.app/Contents/MacOS/ocanvas mcp
```

Other MCP clients: command `~/Applications/OpenCanvas.app/Contents/MacOS/ocanvas`, arguments `["mcp"]`.

Tools: `list_spaces`, `list_canvases`, `create_canvas`, `open_canvas`, `get_canvas`,
`get_selection`, `add_elements`, `update_elements`, `delete_elements`, `snapshot_png`,
`import_excalidraw`, `export_excalidraw`. Agents can add boxes with labels, arrows bound to them,
text, sticky notes and frames, change and delete shapes, and look at the result as a PNG.

Each agent call is one undo step labelled with the agent's name ("Added by Claude Code"), so ⌘Z
takes the whole edit back. The inspector shows the latest agent edit on the canvas with **Undo
Edit** and **History**. Agent edits go to the canvas the window shows; an edit naming another
canvas opens it first, so you see what changed.

From a shell or a script (link it onto your PATH first, e.g.
`ln -s ~/Applications/OpenCanvas.app/Contents/MacOS/ocanvas /usr/local/bin/ocanvas`):

```bash
ocanvas status
echo '[{"type":"rectangle","ref":"a","x":0,"y":0,"label":"API"},
       {"type":"ellipse","ref":"b","x":300,"y":0,"label":"DB"},
       {"type":"arrow","start":{"ref":"a"},"end":{"ref":"b"}}]' | ocanvas add -
ocanvas snapshot out.png
ocanvas tools        # every tool with its JSON schema
```

## Keyboard

| Tools | | Edit and view | |
|---|---|---|---|
| V | Select | ⌘Z / ⇧⌘Z | Undo / Redo |
| R | Rectangle | ⌘D | Duplicate |
| O | Ellipse | ⌘G / ⇧⌘G | Group / Ungroup |
| D | Diamond | ⌥⌘G | Frame Selection |
| A | Arrow | ⇧⌘] ⌘] ⌘[ ⇧⌘[ | Front, Forward, Backward, Back |
| L | Line | ⌘L | Lock / Unlock |
| P | Pen | ⇧⌘C / ⌥⇧⌘C | Copy as PNG / SVG |
| T | Text | ⇧⌘E / ⌥⇧⌘E | Export as PNG / Export Selection |
| N | Sticky Note | ⌘+ ⌘− ⌥⌘0 ⌘0 | Zoom in, out, 100%, to fit |
| F | Frame | ⌘' / ⇧⌘' | Show Grid / Snap to Grid |
| I | Image | ⇧⌘F | Focus Mode |
| E | Eraser | ⌃⌘S / ⌃⌘I | Sidebar / Inspector |

Every command is also in the menu bar; the menus show the rest.

## Build and run

You need a Mac with Apple Silicon running macOS 26 or later, Xcode 26 command line tools (Swift 6.2)
and [rustup](https://rustup.rs). The Rust version is pinned in `rust-toolchain.toml` and installs
itself on the first build. There is no Xcode project.

```bash
./build.sh --open
```

That builds the Rust core in release mode, generates the Swift bindings, builds the app with SwiftPM
and installs it as `~/Applications/OpenCanvas.app`. Other options:

```bash
./build.sh --debug    # debug Swift build
./build.sh --clean    # remove build products first
```

## Tests

```bash
cargo test --workspace
```

Rust unit tests cover the editor (tools, selection, groups, frames, arrows and their routing,
snapping), the document model, storage, rendering and Excalidraw import and export, including real
Excalidraw files in `crates/oc-ffi/tests/fixtures`. `crates/oc-ffi/tests/agent_socket.rs` drives
the agent socket end to end, and `crates/oc-agent/tests/mcp_stdio.rs` runs a real MCP session
against `ocanvas mcp`.

The app also has a self-test that drives every tool with synthetic mouse and key events, exports
files, re-imports them and checks the results. It uses its own library file, never yours:

```bash
OPENCANVAS_STORE=/tmp/oc-test.sqlite ~/Applications/OpenCanvas.app/Contents/MacOS/OpenCanvas --selftest /tmp/oc-test
OPENCANVAS_STORE=/tmp/oc-test.sqlite ~/Applications/OpenCanvas.app/Contents/MacOS/OpenCanvas --selftest-verify /tmp/oc-test
```

Run them from the repository folder: the self-test reads the Excalidraw fixtures from
`crates/oc-ffi/tests/fixtures` there (or from `$OC_FIXTURES`). Results are in
`/tmp/oc-test/selftest.txt`, with PNG snapshots beside it.

Benchmarks: `cargo run --release -p oc-render --example headless` (offscreen GPU), and
`--bench out.txt` on the app (needs the window visible). `OC_TRACE=1` prints per-frame timings.

## How it is built

The Rust core is the source of truth; the Swift app hosts the drawing surface, forwards input and
draws the panels and menus.

```
crates/oc-model   element model, hit-testing, undo/redo, arrow geometry, .ocanvas format
crates/oc-store   SQLite library (WAL), migrations, background saving
crates/oc-render  shapes (clean and sketchy), pen strokes, text (Inter), GPU and CPU drawing,
                  PNG and SVG export, dark-mode colours
crates/oc-ffi     the editor (tools, gestures, selection, arrows, groups, frames), Excalidraw
                  import/export, the agent socket server, and the UniFFI interface the app calls
crates/oc-agent   the agent protocol and tools, and `ocanvas` (CLI + stdio MCP server)
Sources/OpenCanvas  the SwiftUI app: canvas view, toolbar, inspector, sidebar, menus, self-test
```

Rendering goes through one `Painter` trait for the screen (vello on Metal), PNG export (vello_cpu)
and SVG, so what you export is what you see. More detail is in [CLAUDE.md](CLAUDE.md), and the
plans and status of each milestone are in [docs/stories](docs/stories).

## Status

- Done: M1 canvas editor, M2 library (Spaces, sidebar, All Canvases, Focus Mode), connectors, M3
  features (grid snap, export, groups, images, sticky notes, frames, SVG, Excalidraw), M4 agents
  and a local MCP server.
- Backlog: [docs/stories/backlog.md](docs/stories/backlog.md).

## Credits

- [vello](https://github.com/linebender/vello), [parley](https://github.com/linebender/parley),
  [kurbo](https://github.com/linebender/kurbo) and [roughr](https://github.com/orhanbalci/rough-rs)
  for drawing, [UniFFI](https://github.com/mozilla/uniffi-rs) for the Rust–Swift bridge,
  [rusqlite](https://github.com/rusqlite/rusqlite) for storage.
- The Space pager and icon picker are adapted from OpenBoard (MIT); see the headers of
  `SpacePager.swift` and `IconPicker.swift`.
- [Inter](https://rsms.me/inter/) by Rasmus Andersson, under the SIL Open Font License
  (`assets/fonts/Inter-OFL.txt`).
- Inspired by [Excalidraw](https://excalidraw.com). OpenCanvas is not affiliated with it.

## License

No license has been chosen yet.
