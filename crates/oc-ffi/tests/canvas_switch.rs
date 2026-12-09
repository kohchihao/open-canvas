//! Settings that belong to the app, not to a canvas, carry over when another canvas opens.

use opencanvas_core::CanvasSession;

#[test]
fn snap_to_grid_stays_as_set_when_another_canvas_opens() {
    let dir = std::env::temp_dir().join(format!("oc-switch-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: this test binary runs this one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("OPENCANVAS_STORE", dir.join("t.sqlite")) };
    let session = CanvasSession::open().unwrap();
    let first = session.current_canvas_id();
    for on in [false, true, false] {
        session.set_snap(on);
        let new = session.new_canvas().unwrap();
        assert_eq!(session.snaps(), on, "a new canvas keeps Snap to Grid {on}");
        session.open_canvas(first.clone()).unwrap();
        assert_eq!(session.snaps(), on, "going back keeps Snap to Grid {on}");
        session.open_canvas(new).unwrap();
        assert_eq!(session.snaps(), on);
    }
}
