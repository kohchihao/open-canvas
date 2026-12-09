//! Before/after pictures of the M4 agent fixes: the same agent calls on any build, snapshots into $SHOT_DIR.

use oc_agent::client::Client;
use opencanvas_core::CanvasSession;
use serde_json::{Value, json};

struct Run {
    c: Client,
    out: std::path::PathBuf,
    canvas: String,
}

impl Run {
    fn call(&mut self, method: &str, mut p: Value) -> Value {
        p["canvas_id"] = json!(self.canvas);
        match self.c.call(method, p) {
            Ok(v) => v,
            Err(e) => json!({"error": format!("{e:?}")}),
        }
    }
    fn canvas(&mut self, name: &str) {
        let c = self.c.call("create_canvas", json!({"name": name})).unwrap();
        self.canvas = c["canvas_id"].as_str().unwrap().to_string();
        self.c.call("open_canvas", json!({"canvas_id": self.canvas})).unwrap();
    }
    fn shot(&mut self, name: &str) {
        let s = self.call("snapshot_png", json!({"scale": 2}));
        let png = oc_model::exchange::base64_decode(s["png_base64"].as_str().unwrap()).unwrap();
        std::fs::write(self.out.join(format!("{name}.png")), png).unwrap();
    }
    fn note(&self, name: &str, text: &str) {
        std::fs::write(self.out.join(format!("{name}.txt")), text).unwrap();
    }
}

fn id(added: &Value, r: &str) -> String {
    added["refs"][r].as_str().unwrap().to_string()
}

#[test]
fn shots() {
    let out = std::path::PathBuf::from(std::env::var("SHOT_DIR").expect("SHOT_DIR"));
    std::fs::create_dir_all(&out).unwrap();
    let dir = out.join("lib");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: this test binary runs this one test.
    unsafe {
        std::env::set_var("OPENCANVAS_STORE", dir.join("t.sqlite"));
        std::env::remove_var("OPENCANVAS_SOCKET");
    }
    let session = CanvasSession::open().unwrap();
    let path = session.clone().start_agent_server().unwrap();
    let c = Client::with_path(path.into(), Some("claude-code".into()));
    let mut r = Run { c, out, canvas: String::new() };

    // 1. Delete a labelled box.
    r.canvas("1 delete");
    let a = r.call("add_elements", json!({"elements": [
        {"type": "rectangle", "ref": "core", "x": 0, "y": 0, "width": 220, "height": 80, "label": "Rust core", "fill": "#ffd8a8"},
        {"type": "rectangle", "ref": "ui", "x": 300, "y": 0, "width": 220, "height": 80, "label": "SwiftUI shell"}
    ]}));
    r.call("delete_elements", json!({"ids": [id(&a, "core")]}));
    r.shot("1-delete");

    // 2. A long label, then the box made narrower.
    r.canvas("2 rewrap");
    let a = r.call("add_elements", json!({"elements": [
        {"type": "rectangle", "ref": "b", "x": 0, "y": 0, "width": 200, "height": 80,
         "label": "Rust core: document, geometry and rendering", "fill": "#ffd8a8"}
    ]}));
    r.shot("2a-added");
    r.call("update_elements", json!({"updates": [{"id": id(&a, "b"), "width": 120, "height": 140}]}));
    r.shot("2b-narrowed");

    // 3. get_canvas on a labelled box.
    r.canvas("3 read");
    r.call("add_elements", json!({"elements": [
        {"type": "rectangle", "ref": "b", "x": 0, "y": 0, "width": 200, "height": 80, "label": "Rust core"}
    ]}));
    let got = r.call("get_canvas", json!({}));
    let keep = ["type", "x", "y", "width", "height", "text", "label", "label_id", "group_ids"];
    let els: Vec<Value> = got["elements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let mut o = serde_json::Map::new();
            for k in keep {
                if let Some(v) = e.get(k) {
                    let v = match v {
                        Value::Number(n) => json!(n.as_f64().unwrap().round() as i64),
                        Value::String(s) if s.len() > 12 && k.ends_with("id") => json!(format!("{}…", &s[..8])),
                        Value::Array(a) => json!(a.iter().map(|s| json!(format!("{}…", &s.as_str().unwrap_or("")[..8.min(s.as_str().unwrap_or("").len())]))).collect::<Vec<_>>()),
                        v => v.clone(),
                    };
                    o.insert(k.into(), v);
                }
            }
            Value::Object(o)
        })
        .collect();
    let mut text = format!("get_canvas → {} elements\n\n", els.len());
    for e in &els {
        text += &serde_json::to_string(e).unwrap().replace(",\"", ", \"").replace(":", ": ");
        text += "\n\n";
    }
    r.note("3-get-canvas", text.trim_end());

    // 4. Rename a box's label.
    r.canvas("4 relabel");
    let a = r.call("add_elements", json!({"elements": [
        {"type": "rectangle", "ref": "b", "x": 0, "y": 0, "width": 200, "height": 80, "label": "Client"}
    ]}));
    let res = r.call("update_elements", json!({"updates": [{"id": id(&a, "b"), "label": "Web client"}]}));
    r.note("4-update", &format!("update_elements {{\"label\": \"Web client\"}}\n→ {res}"));
    r.shot("4-relabel");

    // 5. Elbow fan-outs (the layouts from the routing tests), then a box moved into a straight run.
    let lay = |r: &mut Run, name: &str, shapes: Value| {
        r.canvas(name);
        let mut specs = shapes.as_array().unwrap().clone();
        for t in ["t1", "t2", "t3"] {
            specs.push(json!({"type": "arrow", "arrow_type": "elbow", "start": {"ref": "core"}, "end": {"ref": t}}));
        }
        r.call("add_elements", json!({"elements": specs}));
        r.shot(name);
    };
    let o = "#fff4e6";
    lay(&mut r, "5a-stacked", json!([
        {"type": "rectangle", "ref": "core", "x": 0, "y": 660, "width": 260, "height": 70, "label": "Rust core", "fill": "#ffd8a8"},
        {"type": "rectangle", "ref": "t1", "x": 420, "y": 520, "width": 260, "height": 60, "label": "oc-model", "fill": o},
        {"type": "rectangle", "ref": "t2", "x": 420, "y": 620, "width": 260, "height": 60, "label": "vello on Metal", "fill": o},
        {"type": "rectangle", "ref": "t3", "x": 420, "y": 720, "width": 260, "height": 60, "label": "vello_cpu", "fill": o}
    ]));
    lay(&mut r, "5b-row", json!([
        {"type": "rectangle", "ref": "core", "x": 0, "y": 540, "width": 260, "height": 80, "label": "Rust core", "fill": "#ffd8a8"},
        {"type": "rectangle", "ref": "t1", "x": 0, "y": 700, "width": 200, "height": 70, "label": "oc-model", "fill": o},
        {"type": "rectangle", "ref": "t2", "x": 240, "y": 700, "width": 200, "height": 70, "label": "vello on Metal", "fill": o},
        {"type": "rectangle", "ref": "t3", "x": 480, "y": 700, "width": 200, "height": 70, "label": "vello_cpu", "fill": o}
    ]));
    r.canvas("5c-moved");
    let a = r.call("add_elements", json!({"elements": [
        {"type": "rectangle", "ref": "a", "x": 0, "y": 0, "width": 100, "height": 60, "label": "A"},
        {"type": "rectangle", "ref": "c", "x": 500, "y": 0, "width": 100, "height": 60, "label": "C"},
        {"type": "rectangle", "ref": "b", "x": 240, "y": 300, "width": 100, "height": 100, "label": "B", "fill": "#a5d8ff"},
        {"type": "arrow", "arrow_type": "elbow", "start": {"ref": "a"}, "end": {"ref": "c"}}
    ]}));
    r.call("update_elements", json!({"updates": [{"id": id(&a, "b"), "y": -20}]}));
    r.shot("5c-moved");

    // 6. An Excalidraw arrow drawn right to left, into a box.
    r.canvas("6 import");
    let scene = r##"{"type":"excalidraw","version":2,"elements":[
      {"id":"r1","type":"rectangle","x":282,"y":592,"width":160,"height":60,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"#a5d8ff","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":1,"isDeleted":false},
      {"id":"r2","type":"rectangle","x":0,"y":690,"width":151,"height":60,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"#b2f2bb","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":2,"isDeleted":false},
      {"id":"a","type":"arrow","x":282,"y":622,"width":131,"height":95,"angle":0,"strokeColor":"#e03131","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":3,"points":[[0,0],[-131,95]],"isDeleted":false,"endArrowhead":"arrow","startArrowhead":null}]}"##;
    let res = r.call("import_excalidraw", json!({"scene": scene}));
    if res.get("canvas_id").and_then(Value::as_str).is_some() {
        r.canvas = res["canvas_id"].as_str().unwrap().to_string();
    }
    r.shot("6-import");
    drop(session);
}
