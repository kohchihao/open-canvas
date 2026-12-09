# roughr (patched)

A copy of [roughr 0.14.0](https://crates.io/crates/roughr) (MIT, Orhan Balci), a Rust port of
[Rough.js](https://github.com/rough-stuff/rough) (MIT, Preet Shihn), changed so that a seed draws the
same strokes as Rough.js 4.6.4, which Excalidraw uses (as `@excalidraw/sloppy`):

- `Options::random` is Rough.js's generator (`seed = imul(48271, seed)`), not `StdRng`.
- The second stroke of a double line or curve starts a fresh generator from `seed + 1`.
- Hachure, cross-hatch and zigzag fills use hachure-fill 0.5.2's scan (one random draw for the
  line offset, rounded ends), as Rough.js 4.6.x does.
- An SVG path's move only sets the pen.

`tests/roughjs.rs` checks 88 shapes against op lists dumped from `@excalidraw/sloppy`
(Rough.js 4.6.4), rounded to 5 decimals.
