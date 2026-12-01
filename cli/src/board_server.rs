use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::board_tools::BoardTools;

const SERVER_NAME: &str = "reeve-board";
const PROTOCOL_VERSION_WHEN_THE_CLIENT_NAMES_NONE: &str = "2025-06-18";
const JSON_RPC_VERSION: &str = "2.0";
const METHOD_NOT_FOUND: i64 = -32601;

pub fn serve_board_tools(board_tools: &BoardTools) -> Result<(), String> {
    let standard_input = std::io::stdin().lock();
    let mut standard_output = std::io::stdout().lock();
    for line in standard_input.lines() {
        let line = line.map_err(|error| format!("standard input cannot be read: {error}"))?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(request_id) = message.get("id").cloned() else {
            continue;
        };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let parameters = message.get("params").cloned().unwrap_or(Value::Null);
        let reply = match answer_to(board_tools, method, &parameters) {
            Some(result) => {
                json!({"jsonrpc": JSON_RPC_VERSION, "id": request_id, "result": result})
            }
            None => json!({
                "jsonrpc": JSON_RPC_VERSION,
                "id": request_id,
                "error": {"code": METHOD_NOT_FOUND, "message": format!("{method} is not a method here")}
            }),
        };
        writeln!(standard_output, "{reply}")
            .and_then(|()| standard_output.flush())
            .map_err(|error| format!("standard output cannot be written: {error}"))?;
    }
    Ok(())
}

fn answer_to(board_tools: &BoardTools, method: &str, parameters: &Value) -> Option<Value> {
    match method {
        "initialize" => Some(json!({
            "protocolVersion": parameters
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION_WHEN_THE_CLIENT_NAMES_NONE),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")},
            "instructions": board_tools.instructions(),
        })),
        "ping" => Some(json!({})),
        "tools/list" => Some(json!({"tools": board_tools.definitions()})),
        "tools/call" => {
            let tool_name = parameters.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = parameters.get("arguments").cloned().unwrap_or(Value::Null);
            Some(match board_tools.call(tool_name, &arguments) {
                Ok(reply_text) => json!({
                    "content": [{"type": "text", "text": reply_text}],
                    "isError": false
                }),
                Err(why_not) => json!({
                    "content": [{"type": "text", "text": why_not}],
                    "isError": true
                }),
            })
        }
        _ => None,
    }
}
