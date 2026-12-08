//! `ocanvas`: talk to the running OpenCanvas app from scripts, or serve MCP (`ocanvas mcp`).

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use base64::Engine as _;
use oc_agent::client::{CallError, Client, own_bundle};
use oc_agent::{proto, tools};
use serde_json::{Value, json};

const USAGE: &str = "ocanvas: use OpenCanvas from the command line and from AI agents (MCP).

Usage:
  ocanvas mcp                         stdio MCP server for Claude Code and other agents
  ocanvas install-mcp [--print]       add the MCP server to Claude Code (claude mcp add)
  ocanvas status                      is the app running; protocol and app version
  ocanvas spaces                      list Spaces
  ocanvas canvases [SPACE_ID]         list canvases
  ocanvas get [CANVAS_ID]             a canvas's shapes as JSON
  ocanvas selection                   the selected shapes
  ocanvas add FILE|- [--canvas ID]    add shapes: a JSON array of elements (see `ocanvas tools`)
  ocanvas snapshot OUT.png [--canvas ID] [--scale N] [--dark]
  ocanvas call METHOD [JSON|-]        any tool by name with JSON arguments
  ocanvas tools                       the tools and their JSON schemas

Options: --socket PATH (default: the app's socket), --client NAME (shown in undo labels).
The app starts in the background when it is not running.";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let socket = take_opt(&mut args, "--socket").map(PathBuf::from);
    let client_name = take_opt(&mut args, "--client").unwrap_or_else(|| "ocanvas".into());
    let Some(cmd) = args.first().cloned() else {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    };
    let rest = args[1..].to_vec();
    let mut client = match &socket {
        Some(p) => Client::with_path(p.clone(), Some(client_name.clone())),
        None => Client::new(Some(client_name.clone())),
    };
    let result: Result<(), String> = match cmd.as_str() {
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        "mcp" => {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
            rt.block_on(oc_agent::mcp::serve_stdio(socket))
        }
        "install-mcp" => install_mcp(rest.iter().any(|a| a == "--print")),
        "tools" => {
            let list: Vec<Value> = tools::all()
                .into_iter()
                .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
                .collect();
            println!("{}", serde_json::to_string_pretty(&list).unwrap());
            Ok(())
        }
        "status" => print(client.call("hello", json!({}))),
        "spaces" => print(client.call("list_spaces", json!({}))),
        "canvases" => print(client.call("list_canvases", rest.first().map_or(json!({}), |s| json!({"space_id": s})))),
        "get" => print(client.call("get_canvas", rest.first().map_or(json!({}), |c| json!({"canvas_id": c})))),
        "selection" => print(client.call("get_selection", json!({}))),
        "add" => add(&mut client, rest),
        "snapshot" => snapshot(&mut client, rest),
        "call" => call(&mut client, rest),
        other => Err(format!("unknown command {other}; see `ocanvas --help`")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ocanvas: {e}");
            ExitCode::FAILURE
        }
    }
}

fn take_opt(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.remove(i);
    (i < args.len()).then(|| args.remove(i))
}

fn print(r: Result<Value, CallError>) -> Result<(), String> {
    let v = r.map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
    Ok(())
}

fn read_json(arg: &str) -> Result<Value, String> {
    let text = if arg == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?;
        s
    } else if arg.trim_start().starts_with(['{', '[']) {
        arg.to_string()
    } else {
        std::fs::read_to_string(arg).map_err(|e| format!("{arg}: {e}"))?
    };
    serde_json::from_str(&text).map_err(|e| format!("not JSON: {e}"))
}

fn add(client: &mut Client, mut rest: Vec<String>) -> Result<(), String> {
    let canvas = take_opt(&mut rest, "--canvas");
    let src = rest.first().ok_or("ocanvas add FILE|- (a JSON array of elements)")?;
    let v = read_json(src)?;
    let elements = match v {
        Value::Array(_) => v,
        Value::Object(ref o) if o.contains_key("elements") => o["elements"].clone(),
        _ => return Err("expected a JSON array of elements, or {\"elements\": [...]}".into()),
    };
    let mut params = json!({"elements": elements});
    if let Some(c) = canvas {
        params["canvas_id"] = json!(c);
    }
    print(client.call("add_elements", params))
}

fn snapshot(client: &mut Client, mut rest: Vec<String>) -> Result<(), String> {
    let canvas = take_opt(&mut rest, "--canvas");
    let scale = take_opt(&mut rest, "--scale");
    let dark = rest.iter().position(|a| a == "--dark").map(|i| rest.remove(i)).is_some();
    let out = rest.first().ok_or("ocanvas snapshot OUT.png")?;
    let mut params = json!({"dark": dark});
    if let Some(c) = canvas {
        params["canvas_id"] = json!(c);
    }
    if let Some(s) = scale {
        params["scale"] = json!(s.parse::<f64>().map_err(|_| "--scale takes a number")?);
    }
    let v = client.call("snapshot_png", params).map_err(|e| e.to_string())?;
    let b64 = v["png_base64"].as_str().ok_or("no image in the answer")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| format!("{out}: {e}"))?;
    println!("{out} ({}×{} px)", v["width"], v["height"]);
    Ok(())
}

fn call(client: &mut Client, rest: Vec<String>) -> Result<(), String> {
    let method = rest.first().ok_or("ocanvas call METHOD [JSON|-]")?;
    let params = match rest.get(1) {
        Some(a) => read_json(a)?,
        None => json!({}),
    };
    print(client.call(method, params))
}

/// Adds this binary as the `opencanvas` MCP server for Claude Code (user scope).
fn install_mcp(print_only: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.canonicalize().unwrap_or(exe);
    if own_bundle().is_none() {
        eprintln!("note: {} is not inside OpenCanvas.app; the command below points at it as it is.", exe.display());
    }
    let args = ["mcp", "add", "--scope", "user", "opencanvas", "--"];
    let shown = format!("claude {} '{}' mcp", args.join(" "), exe.display());
    let has_claude = std::process::Command::new("/bin/sh")
        .args(["-c", "command -v claude"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if print_only || !has_claude {
        if !has_claude && !print_only {
            println!("Claude Code (`claude`) is not on your PATH. Run this once it is:");
        }
        println!("{shown}");
        println!("\nOther MCP clients: command \"{}\", arguments [\"mcp\"].", exe.display());
        return Ok(());
    }
    println!("{shown}");
    let status = std::process::Command::new("claude")
        .args(args)
        .arg(&exe)
        .arg("mcp")
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        println!("Added. Restart Claude Code (or run /mcp) to use the OpenCanvas tools.");
        Ok(())
    } else {
        Err("claude mcp add failed (already added? `claude mcp remove opencanvas` first)".into())
    }
}

#[allow(dead_code)]
fn _protocol() -> u32 {
    proto::PROTOCOL_VERSION
}
