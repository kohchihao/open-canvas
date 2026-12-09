//! End to end: a session serving its agent socket, driven by the `ocanvas` client like an agent.

use std::os::unix::fs::PermissionsExt;

use oc_agent::client::{CallError, Client};
use opencanvas_core::CanvasSession;
use serde_json::{Value, json};

#[test]
fn an_agent_draws_changes_and_undoes_through_the_socket() {
    let dir = std::env::temp_dir().join(format!("oc-agent-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = dir.join("t.sqlite");
    // SAFETY: this test binary runs this one test; nothing else reads the environment meanwhile.
    unsafe {
        std::env::set_var("OPENCANVAS_STORE", &store);
        std::env::remove_var("OPENCANVAS_SOCKET");
    }
    let session = CanvasSession::open().unwrap();
    let path = session.clone().start_agent_server().unwrap();
    assert_eq!(path, format!("{}.sock", store.display()));
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "only this user may connect");
    // A second server on the same library does not take the socket over.
    let other = CanvasSession::open().unwrap();
    assert!(other.clone().start_agent_server().is_err());

    let mut c = Client::with_path(path.clone().into(), Some("claude-code".into()));
    let hello = c.call("hello", json!({})).unwrap();
    assert_eq!(hello["protocol"], 1);

    // Add a small diagram.
    let added = c
        .call("add_elements", json!({"elements": [
            {"type": "rectangle", "ref": "a", "x": 0, "y": 0, "label": "Client"},
            {"type": "ellipse", "ref": "b", "x": 300, "y": 0},
            {"type": "arrow", "start": {"ref": "a"}, "end": {"ref": "b"}, "arrowheads": "both"}
        ]}))
        .unwrap();
    assert_eq!(added["ids"].as_array().unwrap().len(), 4);
    let a = added["refs"]["a"].as_str().unwrap().to_string();
    assert_eq!(session.element_count(), 4);
    assert_eq!(session.state().undo_label.as_deref(), Some("Added by Claude Code"));
    let act = session.agent_activity();
    assert_eq!((act[0].client.as_str(), act[0].summary.as_str(), act[0].can_undo), ("Claude Code", "Added 4 shapes", true));

    // Read it back.
    let canvas = c.call("get_canvas", json!({})).unwrap();
    let els = canvas["elements"].as_array().unwrap();
    // The label reads back on its box, not as a shape of its own.
    assert_eq!(els.len(), 3);
    let boxed = els.iter().find(|e| e["id"] == json!(a)).unwrap();
    assert_eq!(boxed["label"], "Client");
    assert!(boxed["label_id"].is_string() && boxed.get("group_ids").is_none(), "{boxed}");
    let arrow = els.iter().find(|e| e["type"] == "arrow").unwrap();
    assert_eq!(arrow["start"], json!(a));
    assert_eq!(arrow["arrowheads"], "both");

    // Change and delete, each one step.
    c.call("update_elements", json!({"updates": [{"id": a, "x": 0, "y": 200, "fill": "#a5d8ff"}]})).unwrap();
    assert_eq!(session.state().undo_label.as_deref(), Some("Changed by Claude Code"));
    // A new label through update, then delete: the box takes its label along.
    c.call("update_elements", json!({"updates": [{"id": a, "label": "Web client"}]})).unwrap();
    let canvas = c.call("get_canvas", json!({})).unwrap();
    assert!(canvas["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Web client"));
    c.call("delete_elements", json!({"ids": [a]})).unwrap();
    assert_eq!(session.element_count(), 2);

    // Errors come back with a code and say where.
    match c.call("add_elements", json!({"elements": [{"type": "rectangle", "fill": "blue"}]})) {
        Err(CallError::App { code, message }) => {
            assert_eq!(code, "invalid_params");
            assert!(message.contains("elements[0].fill"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    match c.call("get_canvas", json!({"canvas_id": "nope"})) {
        Err(CallError::App { code, .. }) => assert_eq!(code, "not_found"),
        other => panic!("{other:?}"),
    }
    match c.call("fly", json!({})) {
        Err(CallError::App { code, .. }) => assert_eq!(code, "unknown_method"),
        other => panic!("{other:?}"),
    }

    // Undo Edit takes back exactly the agent's last step; ⌘Z the ones before.
    assert!(session.undo_agent_edit());
    assert_eq!(session.element_count(), 4);
    assert!(!session.agent_activity()[0].can_undo);
    session.undo();
    session.undo();
    session.undo();
    assert_eq!(session.element_count(), 0);

    // A snapshot is a PNG.
    c.call("add_elements", json!({"elements": [{"type": "rectangle", "x": 0, "y": 0}]})).unwrap();
    let snap = c.call("snapshot_png", json!({"scale": 1})).unwrap();
    let png = oc_model::exchange::base64_decode(snap["png_base64"].as_str().unwrap()).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert!(snap["width"].as_u64().unwrap() >= 200);

    // A new canvas opens; the first one is still readable by id; Excalidraw round trip.
    let first = session.current_canvas_id();
    let v0 = session.agent_version();
    let made = c.call("create_canvas", json!({"name": "From an agent"})).unwrap();
    assert_eq!(session.current_canvas_id(), made["canvas_id"].as_str().unwrap());
    assert!(session.agent_version() > v0);
    let old = c.call("get_canvas", json!({"canvas_id": first})).unwrap();
    assert_eq!(old["elements"].as_array().unwrap().len(), 1);
    let scene = c.call("export_excalidraw", json!({"canvas_id": first})).unwrap();
    let imported = c.call("import_excalidraw", json!({"scene": scene["scene"]})).unwrap();
    assert_eq!(imported["ids"].as_array().unwrap().len(), 1);
    assert_eq!(session.state().undo_label.as_deref(), Some("Imported by Claude Code"));
    let list = c.call("list_canvases", json!({})).unwrap();
    assert!(list.as_array().unwrap().iter().any(|c| c["name"] == "From an agent" && c["open"] == true));

    // A raw bad line gets a bad_request answer and the connection lives on.
    let raw = session.agent_request("{\"v\":1,\"id\":9}".into());
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["error"]["code"], "bad_request");

    session.stop_agent_server();
    assert!(!std::path::Path::new(&path).exists());
    session.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
