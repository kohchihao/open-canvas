# M0 rendering spike — results

Date: 2026-12-06. Machine: Apple M4 Pro, macOS 26.6.2, single external display DELL S2721DS
(2560×1440, **75 Hz, 1x backing scale**). Rust 1.100.1, vello 0.12.0 / wgpu 30.0.2, vello_cpu 0.4.0,
roughr 0.14, UniFFI 0.33, Swift 6.3.1 (tools 6.2).

**Path that worked: vello on wgpu/Metal rendering straight into the SwiftUI view's `CAMetalLayer`.**
The Core Graphics fallback was not needed.

Benchmark scene: random rough rectangles (`roughr`, double-stroked outlines; 2 in 5 have a hachure
fill). 1k elements = 1,604 paths, 10k = 15,997 paths. Pan = scripted ellipse, 240 measured frames
after 20 warm-up frames.

## In the app (window 1280×800 pt at 1x, display-link paced at 75 Hz)

`open -W -n ~/Applications/OpenCanvas.app --args --bench out.txt`

| scene | view | render() CPU avg / p95 | CPU+GPU per frame avg / p95 (GPU wait on) | display interval avg / p95 | late frames |
|---|---|---|---|---|---|
| 1k | fit | 2.9 / 3.4 ms | 5.8 / 6.4 ms | 13.34 / 13.34 ms | 0 / 240 |
| 1k | 100% | 2.9 / 3.4 ms | 5.2 / 5.6 ms | 13.34 / 13.34 ms | 0 / 240 |
| 10k | fit | 3.9 / 4.7 ms | 11.7 / 16.4 ms | 13.34 / 13.34 ms | 0 / 240 |
| 10k | 100% | 3.9 / 4.7 ms | 10.5 / 11.4 ms | 13.34 / 13.34 ms | 0 / 240 |

- Scene build per frame (append the cached world scene under the view transform): 0.18 ms (1k), 0.6 ms (10k).
- "CPU+GPU" serialises CPU and GPU (waits for each frame to finish), so it is a pessimistic upper bound;
  in normal mode the two overlap, and no frame missed the 75 Hz deadline.
- Paced at one frame per 13 ms, CPU and GPU stay at low clocks. The same work back-to-back is 5–9x
  faster (next table). `OC_TRACE=1` showed vello's `render_to_texture` is ~2.3 ms of the 2.9 ms CPU
  at 1k; blit + submit ≈ 0.25 ms, present ≈ 0.04 ms.

## Offscreen GPU (2880×1800 px, i.e. a 1440×900 pt Retina window)

`cargo run --release -p oc-render --example headless`

| scene | view | back-to-back frame avg / p95 | paced 13 ms apart avg / p95 |
|---|---|---|---|
| 1k | fit | 1.4 / 2.2 ms | 7.0 / 8.1 ms |
| 1k | 100% | 1.0 / 1.0 ms | 6.0 / 7.0 ms |
| 10k | fit | 5.4 / 5.8 ms | 18.5 / 25.1 ms |
| 10k | 100% | 3.7 / 4.0 ms | 14.9 / 17.3 ms |

(frame = encode + submit + wait for GPU, serialised.) Rough geometry generation: 7 ms per 1k elements
(done once per element, cached). vello renderer init: 0.3 s.

Read: at Retina size, 10k elements is fine at 60 Hz and close to the edge at 120 Hz when the GPU is
at low clocks; the GPU ramps up under sustained panning, so real panning should sit between the two
columns. Not measured on a ProMotion/Retina panel (none attached).

## Pen latency (input → pixels)

Synthetic mouse-down/drag/up events posted through `NSApp.postEvent` every 8 ms (12 strokes × 60 points),
so they take the normal AppKit → `mouseDragged` → Rust → vello → present path. Event timestamps and
`CACurrentMediaTime` share a clock (skew measured at −0.001 ms).

| background | input → frame submitted avg / p95 | input → display-link target time avg / p95 |
|---|---|---|
| empty | 10.5 / 13.6 ms | 20.6 / 23.4 ms |
| 10k rects | 12.5 / 14.0 ms | 20.6 / 22.3 ms |

About 1.5 frames at 75 Hz. Not included: mouse/USB sampling, window-server event delivery, panel
response, and a possible extra frame if the drawable queue (max 3 drawables) is backed up. Rendering on
the display link means input waits on average half a frame before drawing; that is the first knob for M1
(render the live stroke as soon as input arrives, or `presentsWithTransaction`/frame-latency 1).

## Headless export with vello_cpu

The same `Painter` code draws to a `vello::Scene` (window) and to a `vello_cpu::RenderContext` (PNG).

- `/tmp/opencanvas-sample.png` — 12 rough rects + 4 pen strokes (2 with pressure, 2 simulated), 2x.
- `/tmp/opencanvas-1k.png` — 2454×2468 px in 205 ms.
- `/tmp/opencanvas-10k.png` — 7599×7595 px in 2.0 s.
- In the app: Debug › Export PNG (⇧⌘E) writes `/tmp/opencanvas-export.png` at 2x.

vello_cpu 0.4 worked first time; tiny-skia not needed. Note it has its own imperative API (it does not
take a `vello::Scene`), hence the `Painter` trait.

## UniFFI 0.33 + Swift 6 strict concurrency

No problems. The generated `OpenCanvasCore.swift` compiles in Swift 6 language mode (OpenBoard puts
its bindings target in Swift 5 mode; that wasn't needed here): objects come out as
`open class CanvasSession: …, @unchecked Sendable`, records and enums get `Sendable` conformances.
The app target uses `.defaultIsolation(MainActor.self)`, the bindings target stays nonisolated, and
the session is only called from the main thread (display link + AppKit events). On the Rust side
`CanvasSession` is `Send + Sync` because all state sits behind one `Mutex` (wgpu's `Surface<'static>`
from a raw layer pointer is `Send + Sync`). The layer pointer crosses as a `u64`.

## Problems hit

- vello 0.12 needs Rust ≥ 1.89 (machine had 1.88) → pinned 1.100.1 in `rust-toolchain.toml`.
- wgpu 30 API changes: `get_current_texture()` returns a `CurrentSurfaceTexture` enum, and
  presenting is `queue.present(texture)`.
- wgpu skips acquisition while the window is occluded (workaround for gfx-rs/wgpu#8309). Launching the
  binary directly left the window behind others and every frame was skipped; the benchmark now
  activates the app, and `Occluded` is treated as a quiet skip.
- Paced (display-link) frame costs are 5–9x the back-to-back numbers because of DVFS; benchmark numbers
  without pacing look much better than what the app sees.

## Recommendation

Keep **vello on wgpu/Metal into a `CAMetalLayer`, driven by Swift's CADisplayLink**. It works, is
smooth at 10k elements on this machine with headroom, and export shares the drawing code via
vello_cpu. For M1: render on input (not only on the display link) to cut pen latency, cull offscreen
elements and cache per-element encodings as the document grows, avoid the per-frame intermediate
texture + blit if vello allows rendering to the drawable, and re-measure on a 120 Hz Retina panel.

# M1 canvas editor — numbers that changed

Same machine (M4 Pro, 75 Hz external display). **120 Hz ProMotion / Retina is still untested.**

## Offscreen GPU, 2880×1800 px (`cargo run --release -p oc-render --example headless`)

Back-to-back frame (encode + submit + GPU wait). M1 draws the real element model: Clean is the
default look; the renderer culls with the R-tree and draws only what is visible when that is
≤ 1500 shapes or under half the scene, otherwise it appends a cached world scene.

| scene | fit (M0 → M1) | 100 % (M0 → M1) | PNG export |
|---|---|---|---|
| 1k clean | 1.4 → 1.5 ms (p95 2.7) | 1.0 → 0.9 ms | 57 ms |
| 10k clean | 5.4 → 2.5 ms (p95 2.7) | 3.7 → 0.9 ms (62 visible) | 566 ms |
| 10k sketchy | 5.4 → 2.9 ms (p95 3.1) | 3.7 → 0.9 ms | 722 ms (M0: 2.0 s) |

Geometry + encode for 10k shapes from cold: 5 ms clean, 24 ms sketchy (M0: 74 ms). Re-encoding from
the per-shape cache (keyed by element version; moves and rotations reuse it): 1.5–1.9 ms.

## In the app (window 1280×800 pt at 1x, 75 Hz), full run with the window in front (6 Dec)

| scene | view | render() CPU avg / p95 | CPU+GPU avg / p95 (M0) | late frames |
|---|---|---|---|---|
| 1k | fit | 3.4 / 4.6 ms | 8.8 / 9.8 ms (5.8) | 1 / 239 |
| 1k | 100% | 2.9 / 3.2 ms | 4.2 / 4.6 ms (5.2) | 0 / 240 |
| 10k | fit | 3.6 / 4.9 ms | 10.5 / 12.3 ms (11.7) | 3 / 237 |
| 10k | 100% | 3.0 / 3.4 ms | 4.3 / 4.7 ms (10.5) | 0 / 240 |

- 1k at fit is drawn directly (culled) each frame instead of from the cached world scene: more GPU
  work when everything is visible, still inside the 13.3 ms budget. 100 % is much cheaper at 10k
  (only visible shapes are encoded).
- The few late frames at fit came while the app was starting the run; not seen at 100 %.

## Pen latency, M1 (same synthetic-event method as M0)

| background | mode | input → submit avg / p95 | input → display-link target avg / p95 |
|---|---|---|---|
| empty | display link | 10.8 / 13.5 ms | 20.4 / 23.1 ms |
| empty | draw on input | 14.3 / 17.7 ms | 24.6 / 28.0 ms |
| 10k rects | display link | 11.3 / 15.6 ms | 20.7 / 23.7 ms |
| 10k rects | draw on input | 14.7 / 22.0 ms | 24.5 / 28.6 ms |

Drawing as soon as input arrives was **slower** by ~3.5–4 ms: the extra frame competes with the
display-link frame for a drawable and pushes the next present out. It is now off by default (the
benchmark still compares both). Next knobs to try: `presentsWithTransaction`, a frame latency of 1,
or rendering only the live stroke layer on input.
