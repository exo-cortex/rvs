//! rvs-mcp — MCP server (stdio, JSON-RPC 2.0) for agents.
//!
//! Now: the viewer's playlist (add presets with a note on what to look at,
//! list, play, remove, clear, status) through `rvs-remote`. Planned (PLAN.md,
//! phase 4): tools mapping onto `rvs_protocol::Command`/`Query` to author
//! presets, and `render_still` returning a PNG.
//!
//! ```text
//! claude mcp add rvs -- /path/to/rvs-mcp
//! ```

use std::io::{BufRead, Write};

use rvs_remote::{Request, describe, send};
use serde_json::{Value, json};

fn tools() -> Value {
    let index = json!({ "type": "object", "properties": { "index": { "type": "integer", "description": "0-based playlist position" } }, "required": ["index"] });
    let none = json!({ "type": "object", "properties": {} });
    json!([
        { "name": "playlist_add", "description": "Add a preset (.avs or .json) to the rvs viewer's playlist, with a note on what to look at. play=true switches to it immediately.",
          "inputSchema": { "type": "object", "properties": {
              "path": { "type": "string", "description": "absolute path of the preset" },
              "note": { "type": "string", "description": "what to look at" },
              "play": { "type": "boolean" } }, "required": ["path"] } },
        { "name": "playlist_list", "description": "List the playlist (▶ marks the playing entry).", "inputSchema": none },
        { "name": "playlist_play", "description": "Play a playlist entry.", "inputSchema": index },
        { "name": "playlist_remove", "description": "Remove a playlist entry.", "inputSchema": index },
        { "name": "playlist_clear", "description": "Empty the playlist.", "inputSchema": none },
        { "name": "viewer_status", "description": "What the viewer is playing, frame rate, effects not ported yet.", "inputSchema": none }
    ])
}

fn call(name: &str, args: &Value) -> Result<String, String> {
    let index = || {
        args.get("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .ok_or("missing index")
    };
    let request = match name {
        "playlist_add" => Request::Add {
            path: args
                .get("path")
                .and_then(Value::as_str)
                .ok_or("missing path")?
                .to_owned(),
            note: args.get("note").and_then(Value::as_str).map(str::to_owned),
            play: args.get("play").and_then(Value::as_bool).unwrap_or(false),
        },
        "playlist_list" => Request::List,
        "playlist_play" => Request::Play { index: index()? },
        "playlist_remove" => Request::Remove { index: index()? },
        "playlist_clear" => Request::Clear,
        "viewer_status" => Request::Status,
        _ => return Err(format!("unknown tool {name}")),
    };
    let reply = send(&request)?;
    let text = describe(&reply);
    if reply.ok { Ok(text) } else { Err(text) }
}

fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => json!({
            "protocolVersion": msg.pointer("/params/protocolVersion").cloned().unwrap_or(json!("2025-06-18")),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "rvs", "version": env!("CARGO_PKG_VERSION") }
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = msg
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let args = msg
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or(json!({}));
            match call(name, &args) {
                Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                Err(text) => {
                    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
                }
            }
        }
        _ => {
            return Some(
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("unknown method {method}") } }),
            );
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(
                json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } }),
            ),
        };
        if let Some(a) = answer {
            let _ = writeln!(stdout, "{a}");
            let _ = stdout.flush();
        }
    }
}
