# Canvas editor vs the "Canvas editor" mockup

Mockup: "OpenCanvas UI mockups" → `Canvas.dc.html` (light and dark), plus the spec of 6 Dec.
Before: `docs/snapshots/before-light.png`, `before-dark.png` (M1 build, 1280×800 at 1x).
After: `docs/snapshots/after-light.png`, `after-dark.png`.

| Area | Element | Mockup / spec | App before | Fix |
|---|---|---|---|---|
| Chrome | Title bar | Traffic lights over the canvas, no title strip; toolbar row is 52 pt over the canvas column | System toolbar with title at the window's left and an inspector toggle at the window's far right | Hide the system title and toolbar background; draw the row ourselves over the canvas column |
| Toolbar | Title | Canvas name 15/20 bold, max 156 wide, truncates; Space name 11/14 secondary under it | System navigation title + subtitle (system sizes) | Custom title block in the row (window title kept for the Window menu) |
| Toolbar | Tool capsule position | Centred between the title and the Export capsule, same row as the title (y = 26) | Separate row under the title bar (y ≈ 80) | Same 52 pt row, flex spacers either side |
| Toolbar | Tool capsule style | Padding 4, radius 20, rgba(255,255,255,.8) / rgba(58,58,64,.82), blur 20, hairline ring + 0 2 8 shadow | System Liquid Glass capsule, no ring | Custom material + tint + hairline + shadow |
| Toolbar | Tool buttons | 32×28, radius 14, 16 pt stroke icons (1.8 line); active filled with accent, white icon | 32×32 circles, SF Symbols 15 pt | 32×28 capsules, icons drawn from the mockup's paths |
| Toolbar | Tool set | V R O D A L P T N I E, no dividers; N and I visible but disabled ("Coming soon") | 9 tools with three dividers | Add disabled Sticky Note and Image, drop dividers |
| Toolbar | Tooltips | "Select and move shapes (V)", "Draw with the rectangle tool (R)" | "Rectangle — R" | New tooltip text |
| Toolbar | Export | Separate glass capsule at the right of the row, one Export button (PNG now; SVG and .excalidraw disabled), ⇧⌘E | Only Debug › Export PNG to /tmp | Export capsule with a menu; File › Export as PNG… ⇧⌘E with a save panel |
| Zoom | Capsule | 20 pt from the canvas column's left and bottom; padding 4; buttons 32×28; percent 48 wide, tabular | 16 pt insets, 28×28 buttons, horizontal padding only, system glass | Match sizes, insets and capsule style |
| Zoom | Shortcuts | ⌘+ ⌘−, ⌘0 = Zoom to Fit, ⌥⌘0 = 100 %, click percent = 100 % | Already so | — |
| Inspector | Panel | Inset 8 on top/right/bottom (runs under the title area), 248 wide, radius 18, rgba(250,250,252,.8) / rgba(44,45,54,.78), blur 24, hairline + 0 4 16 shadow, padding 0 16 8 | Starts below the toolbar (y = 60), radius 20, system glass, padding 16 | Full height, custom material, exact paddings |
| Inspector | Header | 44 pt row with Hide Inspector icon button at the right (⌃⌘I) | Toggle lives in the window toolbar | Button in the panel header; when hidden, a Show Inspector button in the toolbar row |
| Inspector | Title | Selection kind ("Rectangle", "3 Shapes", "Canvas") 15/20 bold | "New Shapes" / "Selection" 13 bold | Title from the core (`EditorState.title`) |
| Inspector | Section labels | Bold 13 pt, primary, 20 pt between sections, 8 pt to controls | 11 pt medium secondary, 16 pt gaps | Restyle |
| Inspector | Stroke swatches | 20 pt, gap 8: Ink, Accent, Orange, Green, Pink, Other Colour (rainbow → colour panel); selected = 2 pt panel-colour ring + 2 pt accent ring | 22 pt + 3 pt padding, Gray instead of Other Colour, system-blue ring | Match; Other Colour opens NSColorPanel |
| Inspector | Fill | Label "Fill": None (1.5 pt outline), Tint, Sand, Mint, Rose | Label "Background", None with a slash, extra "Mist" | Match |
| Inspector | Fill style | Not in the mockup; spec: show only when Look is Sketchy, under Fill | Always shown as glyph tiles | Segmented control, Sketchy only |
| Inspector | Segmented controls | 24 tall, radius 6 inside a 2 pt padded radius-8 track (field colour); selected white / #5a5a62 + 0 1 2 shadow; text labels | Glyph tiles 36×28 with blue tint | Custom segmented control with text labels |
| Inspector | Rows | Stroke width Thin/Regular/Bold; Stroke style Solid/Dashed/Dotted; Look Clean/Sketchy; Corners Sharp/Round | No Corners | Add Corners (model + renderer) |
| Inspector | Opacity | Label row with value at the right (secondary, tabular), then slider tinted with the accent | Value at the right of the slider, system-blue slider | Match |
| Inspector | Bottom | Room for the agent activity card (M3) | — | Leave the space empty |
| Inspector | Accent | Space colour (#5a63d8) for rings and selection | System accent (blue) | Space colour everywhere |
| Canvas | Background and grid | #fbfbfc / #1b1b1d, dots #d9d9df / #34343a every 20 pt | Already so | — |
| Canvas | Selection | Accent outline, 8×8 white square handles with 1.5 pt accent stroke | 1.25 pt outline, rounded handles, dark handles in dark mode, accent lifted in dark | Match |
| Canvas | Rectangle corners | 12 pt round by default, Sharp option | Always round, no option | `Style.corners` (Round default, old documents load as Round), round diamonds too |
| Canvas | Arrowhead | Open chevron, 10 pt barbs at ~37° for 2 pt | 16 pt barbs at 26° | Smaller, wider chevron |
| Canvas | Text in shapes | 14 pt centred | 20 pt default | Sizes 14 / 20 / 28 / 36, 14 default |
| Canvas | Dark fills | Tint #2e3150; fills distinguishable | Computed, near-identical deep greys | Hand-picked dark values (below) |
| Canvas | Sketchy weight | Slightly heavier at Regular | Same pen as Clean | Sketchy outlines at 1.35× width |

Dark fill values picked: Tint #2e3150 (mockup), Sand #5a4c1c (mockup sticky note), Mint #1f4a35,
Rose #562a43. Ink maps to #e4e4ea (mockup).

## Result (after the fixes)

Every row above is fixed; see `after-light.png` / `after-dark.png` (rectangle selected, as in the
mockup). The self-test also checks that clicks on the tool capsule, Export and Hide Inspector reach
them even though they sit in the window's title area, that the View menu item and ⌃⌘I hide and
show the inspector, and that the drawing survives quit + reopen.

Not matched exactly, and why:

- **Blur**: SwiftUI's `.ultraThinMaterial` under the spec's rgba tint, not a CSS blur radius of 20 / 24.
- **Traffic lights**: the system places them (x 20–72, centred at y 26 in the 52 pt row), so the
  title starts at x 88 rather than the mockup's focus-mode 84.
- **Icons**: tool icons are the mockup's paths; Export uses the mockup's path with its rounded
  corners as curves; Hide/Show Inspector is the SF Symbol `sidebar.right`.
- **Selection frame**: 4 pt outside the shape (mockup about 6), so handles stay close to small shapes.
- **Top 52 pt of the canvas column** drags the window (as a title bar does) instead of drawing.
- **Full screen**: the top row stays in place; moving the pointer to the top edge slides in the menu bar
  and the system title bar with the traffic lights (`fullscreen-light.png`, `fullscreen-hover-light.png`).
- **Canvas text** is the bundled Inter (agreed for M1), not SF Pro as in the mockup.
- **Sketchy round corners** come from roughr's path mode; they look a little looser than Excalidraw's.
- The Claude Code activity card and the sidebar are M3 / M2; their space is left free.
