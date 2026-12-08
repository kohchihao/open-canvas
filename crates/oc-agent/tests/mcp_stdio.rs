//! A real MCP session over stdio: the `ocanvas mcp` binary against a stand-in app socket.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};
use std::sync::mpsc;

use serde_json::{Value, json};

/// Answers like the app would and reports every request it got.
fn fake_app(path: &std::path::Path) -> mpsc::Receiver<Value> {
    let listener = UnixListener::bind(path).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut w = stream.try_clone().unwrap();
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let answer = match req["method"].as_str().unwrap() {
                        "add_elements" => json!({"v": 1, "id": req["id"], "result": {"ids": ["e1"], "refs": {}}}),
                        "snapshot_png" => json!({"v": 1, "id": req["id"], "result": {"png_base64": "iVBORw0KGgo=", "width": 10, "height": 10}}),
                        _ => json!({"v": 1, "id": req["id"], "error": {"code": "not_found", "message": "no canvas with id x"}}),
                    };
                    tx.send(req).unwrap();
                    writeln!(w, "{answer}").unwrap();
                }
            });
        }
    });
    rx
}

#[test]
fn handshake_list_and_call_over_stdio() {
    let dir = std::env::temp_dir().join(format!("oc-mcp-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("app.sock");
    let seen = fake_app(&sock);

    let mut child = Command::new(env!("CARGO_BIN_EXE_ocanvas"))
        .args(["--socket", sock.to_str().unwrap(), "mcp"])
        .env("OPENCANVAS_NO_LAUNCH", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |v: Value| writeln!(stdin, "{v}").unwrap();
    let mut recv = || {
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap_or_else(|e| panic!("{e}: {line}"))
    };

    send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "1.0"}}}));
    let init = recv();
    assert_eq!(init["result"]["serverInfo"]["name"], "opencanvas");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["instructions"].as_str().unwrap().contains("undo"));
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let list = recv();
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in ["list_spaces", "list_canvases", "create_canvas", "open_canvas", "get_canvas", "get_selection", "add_elements",
        "update_elements", "delete_elements", "snapshot_png", "import_excalidraw", "export_excalidraw"]
    {
        assert!(names.contains(&n), "missing {n}");
    }
    let get = tools.iter().find(|t| t["name"] == "get_canvas").unwrap();
    assert_eq!(get["annotations"]["readOnlyHint"], true);
    assert_eq!(get["inputSchema"]["type"], "object");

    send(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "add_elements",
        "arguments": {"elements": [{"type": "rectangle", "x": 0, "y": 0}]}}}));
    let add = recv();
    assert_eq!(add["result"]["isError"], false);
    assert!(add["result"]["content"][0]["text"].as_str().unwrap().contains("e1"));
    let req = seen.recv().unwrap();
    assert_eq!(req["method"], "add_elements");
    assert_eq!(req["client"], "Claude Code", "the client's name reaches the app for the undo label");
    assert_eq!(req["v"], 1);

    send(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "snapshot_png", "arguments": {}}}));
    let snap = recv();
    assert_eq!(snap["result"]["content"][0]["type"], "image");
    assert_eq!(snap["result"]["content"][0]["mimeType"], "image/png");

    send(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "get_canvas", "arguments": {"canvas_id": "x"}}}));
    let err = recv();
    assert_eq!(err["result"]["isError"], true);
    assert!(err["result"]["content"][0]["text"].as_str().unwrap().contains("not_found"));

    drop(stdin);
    assert!(child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}
