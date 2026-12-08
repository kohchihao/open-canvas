//! The agent socket: a Unix socket in the library's folder that only this user can open, one
//! JSON request per line (`oc_agent::proto`). Each request runs against the session like the
//! person's own edits: writes go through the editor as one labelled undo step and are saved by
//! the `Saver`; the app stays the only writer of the library.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use oc_agent::proto::{self, Request, Response, code};
use oc_model::Scene;
use oc_model::kurbo::Rect;
use oc_render::{Renderer, Theme};
use oc_store::Store;
use serde_json::{Value, json};

use super::{CanvasError, CanvasSession};
use crate::editor::Editor;
use crate::editor::agent::{ApiError, api_element};

/// One change an agent made, for the inspector's card and History.
#[derive(Clone, Debug)]
struct AgentEdit {
    client: String,
    summary: String,
    label: String,
    canvas_id: String,
    at_ms: i64,
    /// The undo depth right after it: still the latest step while this matches.
    undo_depth: usize,
}

#[derive(Default)]
pub(super) struct AgentLog {
    edits: Vec<AgentEdit>,
    /// Bumped on every agent change, and when an agent opens or creates a canvas.
    version: u64,
    socket: Option<PathBuf>,
}

/// An agent's change as the inspector shows it.
#[derive(uniffi::Record, Clone, Debug)]
pub struct AgentActivity {
    /// "Claude Code"
    pub client: String,
    /// "Added 3 shapes"
    pub summary: String,
    /// The undo label: "Added by Claude Code"
    pub label: String,
    /// Milliseconds since 1970.
    pub at_ms: i64,
    /// It is the latest step on this canvas, so Undo Edit undoes exactly it.
    pub can_undo: bool,
}

fn plural(n: usize) -> String {
    if n == 1 { "1 shape".into() } else { format!("{n} shapes") }
}

impl From<ApiError> for Response {
    fn from(e: ApiError) -> Self {
        Response::err(0, e.code, e.message)
    }
}

fn store_err(e: String) -> ApiError {
    ApiError { code: code::INTERNAL, message: format!("library: {e}") }
}

fn str_param<'a>(p: &'a Value, k: &str) -> Result<Option<&'a str>, ApiError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(ApiError::invalid(format!("{k}: expected a string"))),
    }
}

fn ids_param(p: &Value, k: &str) -> Result<Option<Vec<String>>, ApiError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| ApiError::invalid(format!("{k}: expected an array of ids"))))
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(ApiError::invalid(format!("{k}: expected an array of ids"))),
    }
}

fn array_param<'a>(p: &'a Value, k: &str) -> Result<&'a [Value], ApiError> {
    p.get(k).and_then(Value::as_array).map(Vec::as_slice).ok_or_else(|| ApiError::invalid(format!("{k}: expected an array")))
}

impl CanvasSession {
    fn agent_store(&self) -> Result<Store, ApiError> {
        self.store().map_err(|e| ApiError { code: code::INTERNAL, message: e.to_string() })
    }

    /// The canvas a request names, checked: `None` for the open one.
    fn other_canvas(&self, params: &Value) -> Result<Option<String>, ApiError> {
        let Some(id) = str_param(params, "canvas_id")? else { return Ok(None) };
        if id == self.lock().canvas_id {
            return Ok(None);
        }
        self.agent_store()?.canvas_info(id).map_err(|_| ApiError::not_found(format!("canvas_id: no canvas \"{id}\"")))?;
        Ok(Some(id.to_string()))
    }

    fn bump(&self) {
        self.lock().agent.version += 1;
    }

    /// Shapes of a canvas: the live ones of the open canvas, else from the library.
    fn canvas_elements(&self, other: &Option<String>) -> Result<Vec<oc_model::Element>, ApiError> {
        match other {
            None => Ok(self.lock().ed.doc.scene.live().cloned().collect()),
            Some(id) => {
                if let Some(s) = &self.lock().saver {
                    s.flush();
                }
                let els = self.agent_store()?.load_elements(id).map_err(store_err)?;
                Ok(els.into_iter().filter(|e| !e.is_deleted).collect())
            }
        }
    }

    /// Runs `f` on the open canvas's editor once the person is not mid-gesture (one labelled
    /// step), saves, and records it for the inspector. A write naming another canvas opens it.
    fn agent_write<T>(
        &self,
        params: &Value,
        client: &str,
        summary: impl Fn(&T) -> Option<String>,
        f: impl FnOnce(&mut Editor) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        if let Some(id) = self.other_canvas(params)? {
            self.switch_to(&id).map_err(|e| ApiError::not_found(e.to_string()))?;
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut s = loop {
            let s = self.lock();
            if !s.ed.is_dragging() && !s.ed.doc.in_transaction() {
                break s;
            }
            drop(s);
            if Instant::now() > deadline {
                return Err(ApiError { code: code::BUSY, message: "the person is drawing; try again in a moment".into() });
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        let r = f(&mut s.ed)?;
        s.after_edit();
        s.dirty = true;
        if let Some(summary) = summary(&r) {
            let edit = AgentEdit {
                client: client.to_string(),
                summary,
                label: s.ed.doc.undo_label().unwrap_or_default().to_string(),
                canvas_id: s.canvas_id.clone(),
                at_ms: oc_model::element::now_ms(),
                undo_depth: s.ed.doc.undo_depth(),
            };
            s.agent.edits.push(edit);
            if s.agent.edits.len() > 200 {
                s.agent.edits.remove(0);
            }
        }
        s.agent.version += 1;
        Ok(r)
    }

    /// Answers one request.
    fn agent_handle(&self, req: &Request) -> Result<Value, ApiError> {
        let p = &req.params;
        let client = proto::client_display_name(req.client.as_deref().unwrap_or(""));
        match req.method.as_str() {
            "hello" => {
                let s = self.lock();
                Ok(json!({
                    "app": "OpenCanvas",
                    "app_version": env!("CARGO_PKG_VERSION"),
                    "protocol": proto::PROTOCOL_VERSION,
                    "canvas_id": s.canvas_id,
                    "canvas_name": s.title.canvas,
                }))
            }
            "list_spaces" => {
                let current = self.space_id().map_err(|e| ApiError { code: code::INTERNAL, message: e.to_string() })?;
                let spaces = self.agent_store()?.spaces().map_err(store_err)?;
                Ok(json!(spaces
                    .into_iter()
                    .map(|s| json!({"id": s.id, "name": s.name, "color": s.color, "open": s.id == current}))
                    .collect::<Vec<_>>()))
            }
            "list_canvases" => {
                let store = self.agent_store()?;
                let spaces = store.spaces().map_err(store_err)?;
                let only = str_param(p, "space_id")?;
                if let Some(id) = only {
                    if !spaces.iter().any(|s| s.id == id) {
                        return Err(ApiError::not_found(format!("space_id: no Space \"{id}\"")));
                    }
                }
                let open = self.lock().canvas_id.clone();
                let mut out = Vec::new();
                for sp in spaces.iter().filter(|s| only.is_none_or(|o| o == s.id)) {
                    for c in store.canvases(&sp.id).map_err(store_err)? {
                        out.push(json!({
                            "id": c.id, "name": c.name, "space_id": sp.id, "space_name": sp.name,
                            "pinned": c.pinned, "updated_at": c.updated_at, "open": c.id == open,
                        }));
                    }
                }
                Ok(json!(out))
            }
            "create_canvas" => {
                let name = str_param(p, "name")?.map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| ApiError::invalid("name: missing"))?;
                let space = match str_param(p, "space_id")? {
                    Some(id) => {
                        let spaces = self.agent_store()?.spaces().map_err(store_err)?;
                        if !spaces.iter().any(|s| s.id == id) {
                            return Err(ApiError::not_found(format!("space_id: no Space \"{id}\"")));
                        }
                        id.to_string()
                    }
                    None => self.space_id().map_err(|e| ApiError { code: code::INTERNAL, message: e.to_string() })?,
                };
                let c = self.agent_store()?.create_canvas(&space, name).map_err(store_err)?;
                self.switch_to(&c.id).map_err(|e| ApiError { code: code::INTERNAL, message: e.to_string() })?;
                self.bump();
                Ok(json!({"canvas_id": c.id, "name": c.name, "space_id": space}))
            }
            "open_canvas" => {
                let id = str_param(p, "canvas_id")?.ok_or_else(|| ApiError::invalid("canvas_id: missing"))?;
                self.agent_store()?.canvas_info(id).map_err(|_| ApiError::not_found(format!("canvas_id: no canvas \"{id}\"")))?;
                self.switch_to(id).map_err(|e| ApiError { code: code::INTERNAL, message: e.to_string() })?;
                self.bump();
                Ok(json!({"canvas_id": id}))
            }
            "get_canvas" => {
                let other = self.other_canvas(p)?;
                let (id, name) = match &other {
                    None => {
                        let s = self.lock();
                        (s.canvas_id.clone(), s.title.canvas.clone())
                    }
                    Some(id) => (id.clone(), self.agent_store()?.canvas_info(id).map_err(store_err)?.name),
                };
                let mut els = self.canvas_elements(&other)?;
                els.sort_by(|a, b| a.z.cmp(&b.z));
                Ok(json!({
                    "canvas_id": id, "name": name, "open": other.is_none(),
                    "elements": els.iter().map(api_element).collect::<Vec<_>>(),
                }))
            }
            "get_selection" => {
                let s = self.lock();
                Ok(json!({"canvas_id": s.canvas_id, "elements": s.ed.selected().into_iter().map(api_element).collect::<Vec<_>>()}))
            }
            "add_elements" => {
                let specs = array_param(p, "elements")?.to_vec();
                let label = format!("Added by {client}");
                let added = self.agent_write(p, &client, |a: &crate::editor::agent::Added| Some(format!("Added {}", plural(a.ids.len()))), |ed| {
                    ed.agent_add(&specs, &label)
                })?;
                let canvas = self.lock().canvas_id.clone();
                Ok(json!({"canvas_id": canvas, "ids": added.ids, "refs": added.refs}))
            }
            "update_elements" => {
                let updates = array_param(p, "updates")?.to_vec();
                let label = format!("Changed by {client}");
                let n = self.agent_write(p, &client, |n: &usize| Some(format!("Changed {}", plural(*n))), |ed| ed.agent_update(&updates, &label))?;
                Ok(json!({"changed": n}))
            }
            "delete_elements" => {
                let ids = ids_param(p, "ids")?.ok_or_else(|| ApiError::invalid("ids: missing"))?;
                let label = format!("Deleted by {client}");
                let n = self.agent_write(p, &client, |n: &usize| Some(format!("Deleted {}", plural(*n))), |ed| ed.agent_delete(&ids, &label))?;
                Ok(json!({"deleted": n}))
            }
            "import_excalidraw" => {
                let bytes = match p.get("scene") {
                    Some(Value::String(s)) => s.clone().into_bytes(),
                    Some(v @ Value::Object(_)) => v.to_string().into_bytes(),
                    _ => return Err(ApiError::invalid("scene: expected the Excalidraw JSON (object or string)")),
                };
                let imported = crate::excalidraw::import(&bytes).ok_or_else(|| ApiError::invalid("scene: not an Excalidraw scene"))?;
                let store = self.agent_store()?;
                for (id, mime, data) in &imported.files {
                    store.put_asset(id, mime, data).map_err(store_err)?;
                }
                let label = format!("Imported by {client}");
                let elements = imported.elements;
                let ids = self.agent_write(
                    p,
                    &client,
                    |ids: &Vec<String>| (!ids.is_empty()).then(|| format!("Imported {}", plural(ids.len()))),
                    |ed| Ok(ed.agent_insert(elements, &label)),
                )?;
                Ok(json!({"ids": ids, "skipped": imported.skipped}))
            }
            "export_excalidraw" => {
                let other = self.other_canvas(p)?;
                let mut els = self.canvas_elements(&other)?;
                if let Some(ids) = ids_param(p, "ids")? {
                    els.retain(|e| ids.contains(&e.id));
                }
                Ok(json!({"scene": self.excalidraw_of(&els)}))
            }
            "snapshot_png" => self.agent_snapshot(p),
            other => Err(ApiError { code: code::UNKNOWN_METHOD, message: format!("no method \"{other}\"") }),
        }
    }

    fn agent_snapshot(&self, p: &Value) -> Result<Value, ApiError> {
        let other = self.other_canvas(p)?;
        let scale = match p.get("scale") {
            None | Some(Value::Null) => 1.0,
            Some(v) => v.as_f64().filter(|s| (0.25..=4.0).contains(s)).ok_or_else(|| ApiError::invalid("scale: a number from 0.25 to 4"))?,
        };
        let dark = p.get("dark").and_then(Value::as_bool).unwrap_or(false);
        let theme = if dark { Theme::Dark } else { Theme::Light };
        let mut els = if p.get("selection").and_then(Value::as_bool).unwrap_or(false) {
            if other.is_some() {
                return Err(ApiError::invalid("selection: only for the open canvas"));
            }
            self.export_part(true).0
        } else {
            self.canvas_elements(&other)?
        };
        if let Some(ids) = ids_param(p, "ids")? {
            els.retain(|e| ids.contains(&e.id));
            if els.is_empty() {
                return Err(ApiError::not_found("ids: none of these shapes are on the canvas"));
            }
        }
        let model = Scene::from_elements(els);
        let bounds = model.bounds().unwrap_or(Rect::new(0.0, 0.0, 400.0, 300.0)).inflate(20.0, 20.0);
        let out = match other {
            // The open canvas: the app's renderer has its pictures.
            None => oc_render::export::render_png_rect(&model, &mut self.lock().renderer, scale, bounds, theme, true),
            Some(_) => oc_render::export::render_png_rect(&model, &mut Renderer::new(), scale, bounds, theme, true),
        }
        .map_err(|e| ApiError { code: code::INTERNAL, message: e })?;
        let png = out.png;
        let (w, h) = png_size(&png);
        Ok(json!({"png_base64": oc_model::exchange::base64_encode(&png), "width": w, "height": h}))
    }
}

fn png_size(png: &[u8]) -> (u32, u32) {
    if png.len() < 24 {
        return (0, 0);
    }
    let be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    (be(&png[16..20]), be(&png[20..24]))
}

// MARK: The socket

fn same_user(stream: &UnixStream) -> bool {
    let mut uid: libc::uid_t = 0;
    let mut gid: libc::gid_t = 0;
    // SAFETY: getpeereid only writes the two ids for a valid socket descriptor.
    let ok = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } == 0;
    // SAFETY: geteuid has no preconditions.
    ok && uid == unsafe { libc::geteuid() }
}

fn serve_connection(session: Weak<CanvasSession>, stream: UnixStream) {
    if !same_user(&stream) {
        return;
    }
    let Ok(read) = stream.try_clone() else { return };
    let mut reader = BufReader::new(read);
    let mut writer = stream;
    loop {
        let mut line = String::new();
        match (&mut reader).take(proto::MAX_LINE as u64).read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let Some(session) = session.upgrade() else { return };
        let resp = match proto::parse_request(line.trim_end()) {
            Err(r) => r,
            Ok(req) => {
                let id = req.id;
                // A panic in one request must not take the app or the connection down.
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| session.agent_handle(&req))) {
                    Ok(Ok(v)) => Response::ok(id, v),
                    Ok(Err(e)) => Response { id, ..Response::from(e) },
                    Err(_) => Response::err(id, code::INTERNAL, "the app hit an error handling this request"),
                }
            }
        };
        drop(session);
        let mut out = serde_json::to_string(&resp).unwrap_or_default();
        out.push('\n');
        if writer.write_all(out.as_bytes()).and_then(|_| writer.flush()).is_err() {
            return;
        }
    }
}

/// Binds the socket at `path`: a stale file is replaced, a live one (another app instance) is not.
fn bind(path: &Path) -> Result<UnixListener, String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(format!("another OpenCanvas is already serving agents at {}", path.display()));
        }
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    // Created owner-only: no window where another user could connect.
    // SAFETY: umask only changes this process's file-creation mask; it is restored right after.
    let old = unsafe { libc::umask(0o177) };
    let listener = UnixListener::bind(path);
    // SAFETY: as above.
    unsafe { libc::umask(old) };
    let listener = listener.map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    Ok(listener)
}

#[uniffi::export]
impl CanvasSession {
    /// Starts serving agents on the socket (`oc_agent::proto::socket_path`). Returns its path.
    pub fn start_agent_server(self: Arc<Self>) -> Result<String, CanvasError> {
        if let Some(p) = &self.lock().agent.socket {
            return Ok(p.display().to_string());
        }
        let path = proto::socket_path();
        let listener = bind(&path).map_err(CanvasError::Store)?;
        self.lock().agent.socket = Some(path.clone());
        let weak = Arc::downgrade(&self);
        std::thread::Builder::new()
            .name("agent-socket".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    if weak.upgrade().is_none() {
                        return;
                    }
                    let w = weak.clone();
                    let _ = std::thread::Builder::new().name("agent-conn".into()).spawn(move || serve_connection(w, stream));
                }
            })
            .map_err(|e| CanvasError::Store(e.to_string()))?;
        Ok(path.display().to_string())
    }

    /// Changes whenever an agent changed something (the app re-reads the library and the card).
    pub fn agent_version(&self) -> u64 {
        self.lock().agent.version
    }

    /// Agents' changes to the open canvas, newest first.
    pub fn agent_activity(&self) -> Vec<AgentActivity> {
        let s = self.lock();
        let depth = s.ed.doc.undo_depth();
        let top = s.ed.doc.undo_label().map(str::to_string);
        let n = s.agent.edits.iter().filter(|e| e.canvas_id == s.canvas_id).count();
        s.agent
            .edits
            .iter()
            .rev()
            .filter(|e| e.canvas_id == s.canvas_id)
            .enumerate()
            .map(|(i, e)| AgentActivity {
                client: e.client.clone(),
                summary: e.summary.clone(),
                label: e.label.clone(),
                at_ms: e.at_ms,
                can_undo: i == 0 && n > 0 && e.undo_depth == depth && top.as_deref() == Some(e.label.as_str()),
            })
            .collect()
    }

    /// Undoes the latest agent change on this canvas when it is still the latest step.
    pub fn undo_agent_edit(&self) -> bool {
        if !self.agent_activity().first().is_some_and(|a| a.can_undo) {
            return false;
        }
        let mut s = self.lock();
        s.ed.undo();
        s.after_edit();
        s.agent.version += 1;
        true
    }

    /// Stops serving agents and removes the socket (on quit).
    pub fn stop_agent_server(&self) {
        if let Some(p) = self.lock().agent.socket.take() {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Runs one protocol line as if it came over the socket (tests, the self-test).
    pub fn agent_request(&self, line: String) -> String {
        let resp = match proto::parse_request(line.trim_end()) {
            Err(r) => r,
            Ok(req) => match self.agent_handle(&req) {
                Ok(v) => Response::ok(req.id, v),
                Err(e) => Response { id: req.id, ..Response::from(e) },
            },
        };
        serde_json::to_string(&resp).unwrap_or_default()
    }
}

