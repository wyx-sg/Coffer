//! Fail-closed MCP tool annotation parsing.

use coffer_domain::RiskLevel;
use serde_json::Value;

use crate::mcp_client::DiscoveredMcpTool;

/// Fail-closed risk classification for upstream MCP tools:
/// - `destructiveHint == true` -> `Destructive`
/// - `readOnlyHint == true` (and not destructive) -> `Read`
/// - Missing/unmarked annotations -> `Write` (never auto-retried, no Touch ID fatigue).
#[must_use]
pub fn parse_mcp_tool(server_name: &str, raw: &Value) -> Option<DiscoveredMcpTool> {
    let name = raw.get("name")?.as_str()?.to_owned();
    let description = raw
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let input_schema = raw.get("inputSchema").cloned();
    let annotations = raw.get("annotations");
    let destructive = annotations
        .and_then(|a| a.get("destructiveHint"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let read_only = annotations
        .and_then(|a| a.get("readOnlyHint"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let risk = if destructive {
        RiskLevel::Destructive
    } else if read_only {
        RiskLevel::Read
    } else {
        RiskLevel::Write
    };
    Some(DiscoveredMcpTool {
        server: server_name.to_owned(),
        name,
        description,
        input_schema,
        risk,
    })
}
