//! Static JSON-RPC tool schemas exposed by `axrel mcp-shim`.

use serde_json::{Value, json};

pub(crate) fn tool_definitions(has_turn_token: bool) -> Vec<Value> {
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
            "name": "axrel__kb_search",
            "description": "Four-signal search over local knowledge documents; group turns exclude private collections.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "collections": { "type": "array", "items": { "type": "string" } },
                    "exclude_collections": { "type": "array", "items": { "type": "string" } },
                    "include_sources": { "type": "boolean" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 20 }
                },
                "required": ["query"]
            }
        }),
    ];
    if has_turn_token {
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
