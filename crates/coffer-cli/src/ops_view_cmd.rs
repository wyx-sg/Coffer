//! CLI handlers for `coffer log` and `coffer usage`.

use std::fs;

use coffer_domain::RequestState;
use coffer_infra::{CofferPaths, logging};
use coffer_ipc::{
    AgentErrorEnvelope, AuditLogResponse, DaemonLogResponse, McpInvocationListResponse,
    UsageByTaskResponse, UsageSummary,
};

use crate::uds_client;

pub fn json_string<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned())
}

pub(crate) fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn cmd_log_v2(
    daemon: bool,
    mcp: bool,
    stderr: bool,
    server: Option<String>,
    level: Option<String>,
    trace: Option<String>,
    limit: i64,
    since: Option<String>,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let limit = limit.clamp(1, 500);
    if mcp && stderr {
        let server = server.ok_or_else(|| {
            envelope(
                "server_required",
                "`coffer log --mcp --stderr` requires --server <NAME>".to_owned(),
                "Pass `--server <name>` matching a configured MCP server",
            )
        })?;
        let path = logging::upstream_log_path(paths, &server);
        let content = fs::read_to_string(&path).unwrap_or_default();
        let mut lines: Vec<String> = content.lines().map(str::to_owned).collect();
        let keep = usize::try_from(limit).unwrap_or(30);
        if lines.len() > keep {
            lines = lines.split_off(lines.len() - keep);
        }
        if json {
            println!(
                "{}",
                json_string(&serde_json::json!({
                    "server": server,
                    "path": path.display().to_string(),
                    "lines": lines,
                }))
            );
        } else {
            for line in lines {
                println!("{line}");
            }
        }
        return Ok(());
    }
    let mut params: Vec<(&str, String)> = vec![("limit", limit.to_string())];
    if let Some(trace) = trace.as_deref().filter(|t| !t.trim().is_empty()) {
        params.push(("trace", trace.to_owned()));
    }
    if let Some(since) = since.as_deref().filter(|s| !s.trim().is_empty()) {
        params.push(("since", since.to_owned()));
    }
    if let Some(level) = level.as_deref().filter(|l| !l.trim().is_empty()) {
        params.push(("level", level.to_owned()));
    }
    if let Some(server) = server.as_deref().filter(|s| !s.trim().is_empty()) {
        params.push(("server", server.to_owned()));
    }
    let base = if daemon {
        "/v1/logs/daemon"
    } else if mcp {
        "/v1/logs/mcp"
    } else {
        "/v1/audit"
    };
    let uri = format!("{base}?{}", encode_query(&params));
    let (code, body) = uds_client::send_json(&paths.daemon_sock(), "GET", &uri, None)
        .await
        .map_err(crate::daemon_offline_err)?;
    crate::ensure_ok(code, &body)?;
    if json {
        println!("{body}");
        return Ok(());
    }
    if daemon {
        if let Ok(resp) = serde_json::from_str::<DaemonLogResponse>(&body) {
            for line in resp.lines {
                println!(
                    "{} [{}] [{}] {} {}",
                    line.ts, line.level, line.trace_id, line.target, line.msg
                );
            }
        }
    } else if mcp {
        if let Ok(resp) = serde_json::from_str::<McpInvocationListResponse>(&body) {
            for entry in resp.entries {
                println!(
                    "#{} [{}] {}/{} outcome={} state={} latency={}ms error={}",
                    entry.id,
                    entry.trace_id,
                    entry.server,
                    entry.tool,
                    entry.outcome,
                    entry.request_state,
                    entry.latency_ms,
                    entry.error_code
                );
            }
        }
    } else if let Ok(resp) = serde_json::from_str::<AuditLogResponse>(&body) {
        for e in resp.entries {
            println!(
                "#{} [{}] [{}] {} {} -> {}",
                e.id, e.trace_id, e.actor, e.action, e.target, e.outcome
            );
        }
    }
    Ok(())
}

pub async fn cmd_usage_v2(
    by_task: bool,
    task: Option<String>,
    since: Option<String>,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let by_task = by_task || task.is_some();
    let mut params: Vec<(&str, String)> = Vec::new();
    if by_task {
        params.push(("by_task", "true".to_owned()));
    }
    if let Some(task) = task.filter(|t| !t.trim().is_empty()) {
        params.push(("task_id", task));
    }
    if let Some(since) = since.filter(|s| !s.trim().is_empty()) {
        params.push(("since", since));
    }
    let uri = if params.is_empty() {
        "/v1/usage".to_owned()
    } else {
        format!("/v1/usage?{}", encode_query(&params))
    };
    let (code, body) = uds_client::send_json(&paths.daemon_sock(), "GET", &uri, None)
        .await
        .map_err(crate::daemon_offline_err)?;
    crate::ensure_ok(code, &body)?;
    if json {
        println!("{body}");
        return Ok(());
    }
    if by_task {
        if let Ok(resp) = serde_json::from_str::<UsageByTaskResponse>(&body) {
            for t in resp.tasks {
                println!(
                    "{}  requests={}  in={}  out={}  cache_read={}  cache_write={}  cache_hit={:.1}%  avg_ms={:.0}",
                    t.task_id,
                    t.requests,
                    t.input_tokens,
                    t.output_tokens,
                    t.cache_read_tokens,
                    t.cache_write_tokens,
                    t.cache_hit_ratio_pct,
                    t.avg_latency_ms
                );
            }
        }
    } else if let Ok(u) = serde_json::from_str::<UsageSummary>(&body) {
        println!(
            "requests={}  in={}  out={}  cache_read={}  cache_hit={:.1}%  avg_ms={:.0}",
            u.requests,
            u.input_tokens,
            u.output_tokens,
            u.cache_read_tokens,
            u.cache_hit_ratio_pct,
            u.avg_latency_ms
        );
    }
    Ok(())
}

fn encode_query(params: &[(&str, String)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{}={}", encode_component(k), encode_component(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        let allowed = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if allowed {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}
