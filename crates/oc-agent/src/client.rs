//! A blocking client for the app's socket, starting the app when it is not running.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::proto::{self, PROTOCOL_VERSION, Request, Response};

/// What went wrong talking to the app.
#[derive(Debug)]
pub enum CallError {
    /// No app to talk to (not running and could not be started).
    Unreachable(String),
    /// The app answered with an error.
    App { code: String, message: String },
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(m) => write!(f, "{m}"),
            Self::App { code, message } => write!(f, "{message} ({code})"),
        }
    }
}

impl std::error::Error for CallError {}

pub struct Client {
    path: PathBuf,
    client: Option<String>,
    next_id: u64,
    conn: Option<(BufReader<UnixStream>, UnixStream)>,
    /// Start the app when the socket is not there.
    pub launch: bool,
}

impl Client {
    pub fn new(client: Option<String>) -> Self {
        Self {
            path: proto::socket_path(),
            client,
            next_id: 1,
            conn: None,
            launch: std::env::var_os("OPENCANVAS_NO_LAUNCH").is_none(),
        }
    }

    pub fn with_path(path: PathBuf, client: Option<String>) -> Self {
        Self { path, launch: false, ..Self::new(client) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn set_client(&mut self, client: Option<String>) {
        self.client = client;
    }

    fn connect(&mut self) -> Result<(), CallError> {
        if self.conn.is_some() {
            return Ok(());
        }
        let stream = match UnixStream::connect(&self.path) {
            Ok(s) => s,
            Err(first) => {
                if !self.launch {
                    return Err(unreachable(&self.path, &first));
                }
                launch_app()?;
                let deadline = Instant::now() + Duration::from_secs(20);
                loop {
                    std::thread::sleep(Duration::from_millis(200));
                    match UnixStream::connect(&self.path) {
                        Ok(s) => break s,
                        Err(e) if Instant::now() > deadline => return Err(unreachable(&self.path, &e)),
                        Err(_) => {}
                    }
                }
            }
        };
        let read = stream.try_clone().map_err(|e| CallError::Unreachable(e.to_string()))?;
        self.conn = Some((BufReader::new(read), stream));
        Ok(())
    }

    /// Calls `method`; on a broken connection reconnects once (the app may have restarted).
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        let had = self.conn.is_some();
        match self.call_once(method, &params) {
            Err(CallError::Unreachable(_)) if had && self.conn.is_none() => self.call_once(method, &params),
            r => r,
        }
    }

    fn call_once(&mut self, method: &str, params: &Value) -> Result<Value, CallError> {
        self.connect()?;
        let id = self.next_id;
        self.next_id += 1;
        let req = Request { v: PROTOCOL_VERSION, id, client: self.client.clone(), method: method.into(), params: params.clone() };
        let mut line = serde_json::to_string(&req).map_err(|e| CallError::Unreachable(e.to_string()))?;
        line.push('\n');
        let (reader, writer) = self.conn.as_mut().expect("connected");
        let io = |e: std::io::Error| CallError::Unreachable(format!("the connection to OpenCanvas broke: {e}"));
        let mut answer = String::new();
        let result = writer.write_all(line.as_bytes()).and_then(|_| writer.flush()).and_then(|_| reader.read_line(&mut answer));
        match result {
            Ok(0) => {
                self.conn = None;
                Err(CallError::Unreachable("OpenCanvas closed the connection".into()))
            }
            Err(e) => {
                self.conn = None;
                Err(io(e))
            }
            Ok(_) => {
                let resp: Response = serde_json::from_str(&answer).map_err(|e| CallError::Unreachable(format!("unreadable answer: {e}")))?;
                match (resp.result, resp.error) {
                    (_, Some(e)) => Err(CallError::App { code: e.code, message: e.message }),
                    (Some(r), None) => Ok(r),
                    (None, None) => Ok(Value::Null),
                }
            }
        }
    }
}

fn unreachable(path: &Path, e: &std::io::Error) -> CallError {
    CallError::Unreachable(format!(
        "OpenCanvas is not running or not reachable at {} ({e}). Open the app and try again.",
        path.display()
    ))
}

/// Starts OpenCanvas in the background: the app bundle this binary sits in, else the installed one.
fn launch_app() -> Result<(), CallError> {
    let mut cmd = std::process::Command::new("/usr/bin/open");
    cmd.arg("-g");
    let mut other_library = false;
    for var in ["OPENCANVAS_STORE", "OPENCANVAS_SOCKET"] {
        if let Ok(v) = std::env::var(var) {
            cmd.arg("--env").arg(format!("{var}={v}"));
            other_library = true;
        }
    }
    // Another library is another instance: the one already running serves its own library.
    if other_library {
        cmd.arg("-n");
    }
    match own_bundle() {
        Some(app) => cmd.arg(app),
        None => cmd.args(["-b", "app.opencanvas.OpenCanvas"]),
    };
    let status = cmd.status().map_err(|e| CallError::Unreachable(format!("could not start OpenCanvas: {e}")))?;
    if !status.success() {
        return Err(CallError::Unreachable("could not start OpenCanvas (is it installed?)".into()));
    }
    Ok(())
}

/// `…/OpenCanvas.app` when this executable is `…/OpenCanvas.app/Contents/MacOS/ocanvas`.
pub fn own_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension()? == "app").then(|| app.to_path_buf())
}
