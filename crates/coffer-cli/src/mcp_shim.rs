//! Thin optional `coffer mcp-shim` (stdio JSON-RPC 2.0 -> UDS daemon).
//! Exposes 2 meta-tools (`coffer__search_tools` & `coffer__call_tool`) for non-Bash MCP clients.

use std::path::Path;

use coffer_ipc::{ToolCallRequest, ToolSearchRequest};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::uds_client;

pub async fn run_mcp_shim(sock_path: &Path) -> Result<(), std::io::Error> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            // Notification (no id) -> no response.
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        let response = handle_rpc(sock_path, id, method, params).await;
        let out = format!(
            "{}\n",
            serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_owned())
        );
        stdout.write_all(out.as_bytes()).await?;
        stdout.flush().await?;
    }
    Ok(())
}

async fn handle_rpc(sock_path: &Path, id: Value, method: &str, params: Value) -> Value {
    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "coffer-mcp-shim", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tool_definitions() }
        }),
        "tools/call" => dispatch_tool_call(sock_path, id, params).await,
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {method}") }
        }),
    }
}

async fn dispatch_tool_call(sock_path: &Path, id: Value, params: Value) -> Value {
    let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    if matches!(
        tool_name,
        "coffer__channel_notify" | "coffer__channel_read_thread" | "coffer__kb_search"
    ) {
        let body = serde_json::to_string(&ToolCallRequest {
            name: tool_name.to_owned(),
            args: arguments,
            env: None,
            dry_run: false,
        })
        .unwrap_or_default();
        let headers = turn_headers();
        let result = uds_client::send_json_with_headers(
            sock_path,
            "POST",
            "/v1/tools/call",
            Some(body),
            &headers,
        )
        .await;
        return match result {
            Ok((code, text)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "isError": !(200..300).contains(&code),
                    "content": [{ "type": "text", "text": text }]
                }
            }),
            Err(err) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "isError": true,
                    "content": [{ "type": "text", "text": err.to_string() }]
                }
            }),
        };
    }
    let result = match tool_name {
        "coffer__search_tools" => {
            let query = arguments
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let body = serde_json::to_string(&ToolSearchRequest {
                query,
                brief: false,
                limit: Some(3),
            })
            .unwrap_or_default();
            uds_client::send_json(sock_path, "POST", "/v1/tools/search", Some(body)).await
        }
        "coffer__call_tool" => {
            let name = arguments
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let args = arguments.get("args").cloned().unwrap_or_else(|| json!({}));
            let env = arguments
                .get("env")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let dry_run = arguments
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let body = serde_json::to_string(&ToolCallRequest {
                name,
                args,
                env,
                dry_run,
            })
            .unwrap_or_default();
            uds_client::send_json(sock_path, "POST", "/v1/tools/call", Some(body)).await
        }
        other => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32602, "message": format!("unknown meta-tool: {other}") }
            });
        }
    };

    match result {
        Ok((code, text)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "isError": !(200..300).contains(&code),
                "content": [{ "type": "text", "text": text }]
            }
        }),
        Err(err) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "isError": true,
                "content": [{ "type": "text", "text": err.to_string() }]
            }
        }),
    }
}

fn turn_headers() -> Vec<(&'static str, String)> {
    let mut headers = Vec::new();
    if let Ok(token) = std::env::var("COFFER_CHANNEL_TURN_TOKEN") {
        if !token.trim().is_empty() {
            headers.push(("x-coffer-channel-turn-token", token));
        }
    }
    headers
}

fn tool_definitions() -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "coffer__search_tools",
            "description": "Search configured Coffer tools using CJK BM25 (returns top matches + schemas).",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"]
            }
        }),
        json!({
            "name": "coffer__call_tool",
            "description": "Invoke a Coffer tool by name with JSON arguments (enforces risk gating and secret injection).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "args": { "type": "object" },
                    "env": { "type": "string" },
                    "dry_run": { "type": "boolean" }
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "coffer__channel_notify",
            "description": "Send the paired owner a direct message, optionally with local files. Never posts to a group.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "channel": { "type": "string" },
                    "files": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": "coffer__kb_search",
            "description": "Search local knowledge documents; group turns exclude private collections.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"]
            }
        }),
    ];
    if !turn_headers().is_empty() {
        tools.push(json!({
            "name": "coffer__channel_read_thread",
            "description": "Read earlier messages of the current channel thread (turn-scoped).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "channel": { "type": "string" },
                    "chat_id": { "type": "string" },
                    "chat_kind": { "type": "string" },
                    "thread_id": { "type": "string" },
                    "before": { "type": "string" },
                    "limit": { "type": "integer" }
                }
            }
        }));
    }
    tools
}
