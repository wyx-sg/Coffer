//! Thin optional `axrel mcp-shim` (stdio JSON-RPC 2.0 -> UDS daemon).
//! Exposes 2 meta-tools (`axrel__search_tools` & `axrel__call_tool`) for non-Bash MCP clients.

use std::path::Path;

use axrel_ipc::{ToolCallRequest, ToolSearchRequest};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::uds_client;

const MAX_SHIM_LINE_BYTES: usize = 4 * 1024 * 1024;

async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, std::io::Error> {
    let mut out = Vec::new();
    loop {
        let (consume, nl) = {
            let buf = reader.fill_buf().await?;
            if buf.is_empty() {
                return Ok((!out.is_empty()).then(|| String::from_utf8_lossy(&out).into_owned()));
            }
            let nl = buf.iter().position(|&b| b == b'\n');
            let len = nl.unwrap_or(buf.len());
            if out.len().saturating_add(len) > max_bytes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("mcp-shim line exceeded {max_bytes} bytes"),
                ));
            }
            out.extend_from_slice(buf.get(..len).unwrap_or_default());
            (len + usize::from(nl.is_some()), nl.is_some())
        };
        reader.consume(consume);
        if nl {
            if out.ends_with(b"\r") {
                out.pop();
            }
            return Ok(Some(String::from_utf8_lossy(&out).into_owned()));
        }
    }
}

fn resolve_agent(agent: Option<String>) -> Option<String> {
    agent
        .or_else(|| std::env::var("AXREL_AGENT_ID").ok())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
}

pub async fn run_mcp_shim(sock_path: &Path, agent: Option<String>) -> Result<(), std::io::Error> {
    let mut session_token = resolve_tool_session(sock_path).await;
    let agent = resolve_agent(agent);
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin);

    while let Some(line) = read_bounded_line(&mut reader, MAX_SHIM_LINE_BYTES).await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg = match serde_json::from_str::<Value>(trimmed) {
            Ok(msg) => msg,
            Err(err) => {
                let response = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {err}") }
                });
                write_rpc_response(&mut stdout, &response).await?;
                continue;
            }
        };
        let Some(id) = msg.get("id").cloned() else {
            // Notification (no id) -> no response.
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        if session_token.is_none() {
            session_token = resolve_tool_session(sock_path).await;
        }
        let response = handle_rpc(
            sock_path,
            session_token.as_deref(),
            agent.as_deref(),
            id,
            method,
            params,
        )
        .await;
        write_rpc_response(&mut stdout, &response).await?;
    }
    Ok(())
}

async fn write_rpc_response(
    stdout: &mut tokio::io::Stdout,
    response: &Value,
) -> Result<(), std::io::Error> {
    let out = format!(
        "{}\n",
        serde_json::to_string(response).unwrap_or_else(|_| "{}".to_owned())
    );
    stdout.write_all(out.as_bytes()).await?;
    stdout.flush().await
}

async fn resolve_tool_session(sock_path: &Path) -> Option<String> {
    if let Ok(existing) = std::env::var("AXREL_TOOL_SESSION") {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    let (code, body) = uds_client::send_json(sock_path, "POST", "/v1/sessions/tool", None)
        .await
        .ok()?;
    if !(200..300).contains(&code) {
        return None;
    }
    serde_json::from_str::<Value>(&body)
        .ok()?
        .get("session_token")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

async fn handle_rpc(
    sock_path: &Path,
    session_token: Option<&str>,
    agent: Option<&str>,
    id: Value,
    method: &str,
    params: Value,
) -> Value {
    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "axrel-mcp-shim", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tool_definitions() }
        }),
        "tools/call" => dispatch_tool_call(sock_path, session_token, agent, id, params).await,
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {method}") }
        }),
    }
}

fn jsonrpc_tool_reply(
    id: Value,
    result: Result<(u16, String), uds_client::UdsClientError>,
) -> Value {
    match result {
        Ok((code, text)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "isError": !(200..300).contains(&code),
                "content": [{ "type": "text", "text": text }]
            }
        }),
        Err(err) => {
            let env = crate::uds_error_envelope(err);
            let text = serde_json::to_string(&env).unwrap_or(env.message);
            json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": true, "content": [{ "type": "text", "text": text }] } })
        }
    }
}

async fn dispatch_tool_call(
    sock_path: &Path,
    session_token: Option<&str>,
    agent: Option<&str>,
    id: Value,
    params: Value,
) -> Value {
    let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    if matches!(
        tool_name,
        "axrel__channel_notify" | "axrel__channel_read_thread" | "axrel__kb_search"
    ) {
        let body = serde_json::to_string(&ToolCallRequest {
            name: tool_name.to_owned(),
            args: arguments,
            env: None,
            dry_run: false,
            approval_id: None,
        })
        .unwrap_or_default();
        let headers = call_headers(session_token, agent);
        let result = uds_client::send_json_with_headers(
            sock_path,
            "POST",
            "/v1/tools/call",
            Some(body),
            &headers,
        )
        .await;
        return jsonrpc_tool_reply(id, result);
    }
    let result = match tool_name {
        "axrel__search_tools" => {
            let query = arguments
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let brief = arguments
                .get("brief")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let limit = arguments
                .get("limit")
                .or_else(|| arguments.get("top_k"))
                .and_then(Value::as_u64)
                .unwrap_or(3)
                .clamp(1, 20) as usize;
            let body = serde_json::to_string(&ToolSearchRequest {
                query,
                brief,
                limit: Some(limit),
            })
            .unwrap_or_default();
            let headers = call_headers(session_token, agent);
            uds_client::send_json_with_headers(
                sock_path,
                "POST",
                "/v1/tools/search",
                Some(body),
                &headers,
            )
            .await
        }
        "axrel__call_tool" => {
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
            let approval_id = arguments
                .get("approval_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let body = serde_json::to_string(&ToolCallRequest {
                name,
                args,
                env,
                dry_run,
                approval_id,
            })
            .unwrap_or_default();
            let headers = call_headers(session_token, agent);
            uds_client::send_json_with_headers(
                sock_path,
                "POST",
                "/v1/tools/call",
                Some(body),
                &headers,
            )
            .await
        }
        other => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32602, "message": format!("unknown meta-tool: {other}") }
            });
        }
    };

    jsonrpc_tool_reply(id, result)
}

fn call_headers(session_token: Option<&str>, agent: Option<&str>) -> Vec<(&'static str, String)> {
    let mut headers = Vec::new();
    if let Some(agent) = agent {
        headers.push(("x-axrel-agent", agent.to_owned()));
    }
    if let Ok(token) = std::env::var("AXREL_CHANNEL_TURN_TOKEN")
        && !token.trim().is_empty()
    {
        headers.push(("x-axrel-channel-turn-token", token));
    }
    if let Some(token) = session_token {
        headers.push(("x-axrel-tool-session", token.to_owned()));
    }
    headers
}

fn tool_definitions() -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "axrel__search_tools",
            "description": "Search configured Axrel tools using CJK BM25 (returns top matches + schemas).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 20 },
                    "top_k": { "type": "integer", "minimum": 1, "maximum": 20 },
                    "brief": { "type": "boolean" }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "axrel__call_tool",
            "description": "Invoke an Axrel tool by name with JSON arguments (enforces risk gating and secret injection).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "args": { "type": "object" },
                    "env": { "type": "string" },
                    "dry_run": { "type": "boolean" },
                    "approval_id": { "type": "string" }
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "axrel__channel_notify",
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
            "name": "axrel__kb_search",
            "description": "Four-signal search over local knowledge documents; group turns exclude private collections.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "collections": { "type": "array", "items": { "type": "string" } },
                    "exclude_collections": { "type": "array", "items": { "type": "string" } },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 20 }
                },
                "required": ["query"]
            }
        }),
    ];
    if !call_headers(None, None).is_empty() {
        tools.push(json!({
            "name": "axrel__channel_read_thread",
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
