# M4 agent fixes, before and after

Each sheet runs the same agent calls on c9103ce (before the fixes) and e57061c (after), in a scratch library, and puts the two
`snapshot_png` results side by side.

1. Deleting a box deletes its label (96bbbdf)
2. Labels wrap to their box and rewrap when it changes (96bbbdf)
3. get_canvas returns a box's words as its `label` (96bbbdf)
4. update_elements can change a label (96bbbdf)
5. Elbow arrows route around shapes (09484ee, e57061c)
6. Excalidraw arrows drawn left or up keep their place (e57061c)

To remake them: copy `make/shots.rs` to `crates/oc-ffi/tests/` in each checkout, run
`SHOT_DIR=<dir>/before|after cargo test --release -p oc-ffi --test shots`, then `swift make/compose.swift spec.json`
(spec: a list of `{out, title, caption, rows: [{label?, before, after}]}`, where `before`/`after` is a PNG path or `text:…`).
