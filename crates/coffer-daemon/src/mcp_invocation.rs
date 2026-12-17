//! MCP invocation telemetry recording helper.

use std::sync::Arc;

use coffer_domain::RiskLevel;
use coffer_infra::sqlite::McpInvocationRecord;
use coffer_infra::tool_catalog::UnifiedTool;

use crate::DaemonState;

pub(crate) fn record_mcp(
    state: &Arc<DaemonState>,
    tool: &UnifiedTool,
    effective_risk: RiskLevel,
    request_state: &str,
    outcome: &str,
    error_code: &str,
    started: std::time::Instant,
) {
    let _ = state.db.record_mcp_invocation(McpInvocationRecord {
        trace_id: coffer_infra::trace_context::current_trace(),
        server: tool.server_name.clone().unwrap_or_default(),
        tool: tool.bare_name.clone(),
        env: tool.active_env.clone(),
        risk: format!("{effective_risk:?}").to_lowercase(),
        request_state: request_state.to_owned(),
        outcome: outcome.to_owned(),
        latency_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
        error_code: error_code.to_owned(),
    });
}
