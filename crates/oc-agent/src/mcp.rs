//! `ocanvas mcp`: a stdio MCP server whose tools forward to the running app's socket.

use std::sync::{Arc, Mutex};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, InitializeRequestParams, InitializeResult,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Map, Value};

use crate::client::{CallError, Client};
use crate::proto;
use crate::tools;

const INSTRUCTIONS: &str = "OpenCanvas is a whiteboard app on this Mac. These tools read and draw on its canvases \
through the running app (it starts when needed). Every change you make is one undo step the person can undo with ⌘Z, \
labelled with your name. Call get_canvas before changing a canvas, and snapshot_png to look at the result. \
Coordinates are canvas units (1 = 1 pt at 100 % zoom), x to the right, y down; the grid is 20.";

#[derive(Clone)]
pub struct Server {
    /// The client's name from `initialize`, for undo labels.
    client: Arc<Mutex<Option<String>>>,
    socket: Option<std::path::PathBuf>,
}

impl Server {
    pub fn new(socket: Option<std::path::PathBuf>) -> Self {
        Self { client: Arc::new(Mutex::new(None)), socket }
    }

    fn tool_list() -> Vec<Tool> {
        tools::all()
            .into_iter()
            .map(|t| {
                let schema: Map<String, Value> = t.schema.as_object().cloned().unwrap_or_default();
                let mut tool = Tool::new(t.name, t.description, Arc::new(schema));
                let mut a = ToolAnnotations::new();
                a.read_only_hint = Some(!t.writes);
                a.destructive_hint = Some(t.name == "delete_elements");
                tool.annotations = Some(a);
                tool
            })
            .collect()
    }

    async fn forward(&self, name: String, args: Value) -> CallToolResult {
        let client = self.client.lock().unwrap().clone();
        let socket = self.socket.clone();
        let method = name.clone();
        let answer = tokio::task::spawn_blocking(move || {
            let mut c = match socket {
                Some(p) => Client::with_path(p, client),
                None => Client::new(client),
            };
            c.call(&method, args)
        })
        .await;
        match answer {
            Ok(Ok(v)) => to_result(&name, v),
            Ok(Err(CallError::App { code, message })) => {
                CallToolResult::error(vec![ContentBlock::text(format!("{message} ({code})"))])
            }
            Ok(Err(e)) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("internal error: {e}"))]),
        }
    }
}

/// A PNG answer becomes an image; everything else compact JSON text.
fn to_result(name: &str, v: Value) -> CallToolResult {
    if name == "snapshot_png" {
        if let Some(b64) = v.get("png_base64").and_then(Value::as_str) {
            let mut info = v.clone();
            info.as_object_mut().map(|o| o.remove("png_base64"));
            return CallToolResult::success(vec![ContentBlock::image(b64, "image/png"), ContentBlock::text(info.to_string())]);
        }
    }
    if name == "export_excalidraw" {
        if let Some(s) = v.get("scene").and_then(Value::as_str) {
            return CallToolResult::success(vec![ContentBlock::text(s.to_string())]);
        }
    }
    CallToolResult::success(vec![ContentBlock::text(v.to_string())])
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut caps = ServerCapabilities::default();
        caps.tools = Some(Default::default());
        let mut info = Implementation::from_build_env();
        info.name = "opencanvas".into();
        info.title = Some("OpenCanvas".into());
        info.version = env!("CARGO_PKG_VERSION").into();
        InitializeResult::new(caps).with_server_info(info).with_instructions(INSTRUCTIONS)
    }

    async fn initialize(&self, request: InitializeRequestParams, context: RequestContext<RoleServer>) -> Result<InitializeResult, ErrorData> {
        let name = request.client_info.title.clone().unwrap_or_else(|| request.client_info.name.clone());
        *self.client.lock().unwrap() = Some(proto::client_display_name(&name));
        context.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }

    async fn list_tools(&self, _request: Option<PaginatedRequestParams>, _context: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(Self::tool_list()))
    }

    async fn call_tool(&self, request: CallToolRequestParams, _context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        if tools::find(&name).is_none() {
            return Err(ErrorData::invalid_params(format!("no tool named {name}"), None));
        }
        let args = Value::Object(request.arguments.unwrap_or_default());
        Ok(self.forward(name, args).await.into())
    }
}

/// Serves MCP on stdin/stdout until the client hangs up.
pub async fn serve_stdio(socket: Option<std::path::PathBuf>) -> Result<(), String> {
    let service = Server::new(socket).serve(rmcp::transport::stdio()).await.map_err(|e| e.to_string())?;
    service.waiting().await.map_err(|e| e.to_string())?;
    Ok(())
}
