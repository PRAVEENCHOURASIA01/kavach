//! A project-scoped MCP server over stdio. Editing stays in the client's editor.

use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

const VERSION: &str = "2025-11-25";
const GUIDE: &str = include_str!("../docs/LANGUAGE.md");

pub fn serve(check: impl Fn(bool) -> Value) -> io::Result<()> {
    let mut output = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(request) => dispatch(&request, &check),
            Err(_) => Some(error(Value::Null, -32700, "Invalid JSON")),
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut output, &response)?;
            writeln!(output)?;
            output.flush()?;
        }
    }
    Ok(())
}

fn dispatch(request: &Value, check: &impl Fn(bool) -> Value) -> Option<Value> {
    let method = request.get("method").and_then(Value::as_str);
    if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || method.is_none() {
        return Some(error(Value::Null, -32600, "Invalid request"));
    }
    let id = request.get("id")?.clone();
    let params = &request["params"];
    let result = match method? {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or(VERSION);
            let version = match requested {
                "2024-11-05" | "2025-03-26" | "2025-06-18" | VERSION => requested,
                _ => VERSION,
            };
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "kavach", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Use the guide to write Kavach in your editor. Check the bound project and change only the failing function body."
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": [
            {"name": "kavach_guide", "description": "Read the Kavach syntax and execution rules.",
                "inputSchema": {"type": "object", "additionalProperties": false}, "annotations": {"readOnlyHint": true}},
            {"name": "kavach_check", "description": "Check this Kavach project and get structured failures and repair instructions.",
                "inputSchema": {"type": "object", "additionalProperties": false, "properties": {
                    "fresh": {"type": "boolean", "description": "Recheck all functions without reusing saved results."}}}}
        ]}),
        "tools/call" => {
            let args = &params["arguments"];
            let valid = args.is_null() || args.as_object().is_some_and(|args| {
                args.iter().all(|(name, value)| name == "fresh" && value.is_boolean())
            });
            match params["name"].as_str() {
                Some("kavach_guide") if args.is_null() || args.as_object().is_some_and(|args| args.is_empty()) => {
                    json!({"content": [{"type": "text", "text": GUIDE}]})
                }
                Some("kavach_check") if valid => {
                    let checked = check(args["fresh"].as_bool().unwrap_or(false));
                    json!({"content": [{"type": "text", "text": checked.to_string()}], "structuredContent": checked})
                }
                _ => return Some(error(id, -32602, "Unknown tool or invalid arguments")),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
