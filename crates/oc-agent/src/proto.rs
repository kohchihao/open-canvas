//! The agent protocol between `ocanvas` (or any client) and the running app: one JSON object per
//! line over a Unix socket that only the same user can open.
//!
//! Request:  `{"v":1,"id":7,"client":"Claude Code","method":"add_elements","params":{…}}`
//! Response: `{"v":1,"id":7,"result":…}` or `{"v":1,"id":7,"error":{"code":"…","message":"…"}}`

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bumped when a request or result changes in a way old clients would misread.
pub const PROTOCOL_VERSION: u32 = 1;

/// The longest line either side reads (a large scene or a PNG in base64).
pub const MAX_LINE: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Request {
    pub v: u32,
    pub id: u64,
    /// Who is asking, for undo labels ("Added by Claude Code").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Response {
    pub v: u32,
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

/// Error codes a response can carry.
pub mod code {
    /// The line was not a request (bad JSON, missing fields).
    pub const BAD_REQUEST: &str = "bad_request";
    /// The request speaks another protocol version.
    pub const UNSUPPORTED_VERSION: &str = "unsupported_version";
    pub const UNKNOWN_METHOD: &str = "unknown_method";
    /// The parameters are wrong; the message says which element and field.
    pub const INVALID_PARAMS: &str = "invalid_params";
    /// A canvas, Space or shape id that does not exist.
    pub const NOT_FOUND: &str = "not_found";
    /// The person is in the middle of a drag; try again in a moment.
    pub const BUSY: &str = "busy";
    pub const INTERNAL: &str = "internal";
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Self {
        Self { v: PROTOCOL_VERSION, id, result: Some(result), error: None }
    }

    pub fn err(id: u64, code: &str, message: impl Into<String>) -> Self {
        Self { v: PROTOCOL_VERSION, id, result: None, error: Some(ErrorBody { code: code.into(), message: message.into() }) }
    }
}

/// Reads one request line. Errors are already responses (id 0 when the line had none).
pub fn parse_request(line: &str) -> Result<Request, Response> {
    let value: Value = serde_json::from_str(line).map_err(|e| Response::err(0, code::BAD_REQUEST, format!("not JSON: {e}")))?;
    let id = value.get("id").and_then(Value::as_u64).unwrap_or(0);
    let req: Request = serde_json::from_value(value).map_err(|e| Response::err(id, code::BAD_REQUEST, format!("not a request: {e}")))?;
    if req.v != PROTOCOL_VERSION {
        return Err(Response::err(
            req.id,
            code::UNSUPPORTED_VERSION,
            format!("this OpenCanvas speaks agent protocol {PROTOCOL_VERSION}, the request {}; update ocanvas or the app", req.v),
        ));
    }
    Ok(req)
}

/// Where the app listens: `$OPENCANVAS_SOCKET`; else `$OPENCANVAS_STORE` + `.sock` (a test
/// library gets its own socket); else `agent.sock` next to the library in Application Support.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("OPENCANVAS_SOCKET").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os("OPENCANVAS_STORE").filter(|p| !p.is_empty()) {
        let mut s = p;
        s.push(".sock");
        return PathBuf::from(s);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library/Application Support/OpenCanvas/agent.sock")
}

/// A client's own name made readable for labels: "claude-code" → "Claude Code".
pub fn client_display_name(raw: &str) -> String {
    let raw = raw.trim();
    match raw.to_ascii_lowercase().as_str() {
        "" => return "an agent".into(),
        "claude-code" | "claude code" => return "Claude Code".into(),
        "claude-ai" | "claude" => return "Claude".into(),
        "ocanvas" => return "ocanvas".into(),
        _ => {}
    }
    if raw.contains(' ') || raw.chars().any(|c| c.is_uppercase()) {
        return raw.chars().take(40).collect();
    }
    raw.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(40)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requests_round_trip_and_bad_lines_become_errors() {
        let r = Request { v: 1, id: 7, client: Some("Claude Code".into()), method: "get_canvas".into(), params: json!({}) };
        let line = serde_json::to_string(&r).unwrap();
        assert_eq!(parse_request(&line).unwrap(), r);
        // Missing params is fine.
        assert_eq!(parse_request(r#"{"v":1,"id":2,"method":"hello"}"#).unwrap().params, Value::Null);
        let e = parse_request("nope").unwrap_err();
        assert_eq!((e.id, e.error.unwrap().code.as_str()), (0, code::BAD_REQUEST));
        let e = parse_request(r#"{"v":1,"id":3}"#).unwrap_err();
        assert_eq!((e.id, e.error.unwrap().code.as_str()), (3, code::BAD_REQUEST));
        let e = parse_request(r#"{"v":2,"id":4,"method":"hello"}"#).unwrap_err();
        assert_eq!((e.id, e.error.unwrap().code.as_str()), (4, code::UNSUPPORTED_VERSION));
    }

    #[test]
    fn responses_carry_a_result_or_an_error() {
        let ok = serde_json::to_string(&Response::ok(1, json!({"a":1}))).unwrap();
        assert_eq!(ok, r#"{"v":1,"id":1,"result":{"a":1}}"#);
        let err = serde_json::to_string(&Response::err(2, code::NOT_FOUND, "no canvas x")).unwrap();
        assert_eq!(err, r#"{"v":1,"id":2,"error":{"code":"not_found","message":"no canvas x"}}"#);
    }

    #[test]
    fn client_names_read_well() {
        assert_eq!(client_display_name("claude-code"), "Claude Code");
        assert_eq!(client_display_name("my-cool_agent"), "My Cool Agent");
        assert_eq!(client_display_name("Cursor"), "Cursor");
        assert_eq!(client_display_name(""), "an agent");
    }
}
