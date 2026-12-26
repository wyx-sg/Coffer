//! List and adopt host-owned MCP servers into `vault/mcp.toml`.

use std::sync::Arc;

use axrel_infra::agent_manifest::manifest_by_id;
use axrel_infra::agent_mcp_scan::scan_host_mcp_servers;
use axrel_infra::mcp_config::{load_all_mcp_servers, update_mcp_servers};
use axrel_infra::reconciler::user_home_dir;
use axrel_infra::sqlite::AuditRecord;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct AdoptMcpRequest {
    #[serde(default)]
    pub names: Option<Vec<String>>,
}

fn host_servers(agent: &str) -> Result<Vec<axrel_infra::mcp_config::McpServerConfig>, Response> {
    let Some(host) = manifest_by_id(agent) else {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "agent_not_found",
            format!("unknown agent: {agent}"),
            "Use claude, codex, antigravity or opencode",
        ));
    };
    Ok(scan_host_mcp_servers(host, &user_home_dir()))
}

pub async fn handle_own_mcp(
    State(state): State<Arc<DaemonState>>,
    Path(agent): Path<String>,
) -> Response {
    let detected = match host_servers(&agent) {
        Ok(servers) => servers,
        Err(resp) => return resp,
    };
    let managed: Vec<String> = load_all_mcp_servers(&state.paths.vault_dir())
        .unwrap_or_default()
        .into_iter()
        .map(|server| server.name)
        .collect();
    let candidates: Vec<serde_json::Value> = detected
        .into_iter()
        .map(|server| {
            let (transport, summary) = match &server.transport {
                axrel_infra::mcp_config::McpTransportConfig::Stdio { command, args, env } => (
                    "stdio",
                    format!(
                        "{command} {}{}",
                        args.join(" "),
                        if env.is_empty() {
                            String::new()
                        } else {
                            format!(" · {} env", env.len())
                        }
                    ),
                ),
                axrel_infra::mcp_config::McpTransportConfig::Http { url, headers, .. } => (
                    "http",
                    format!(
                        "{url}{}",
                        if headers.is_empty() {
                            String::new()
                        } else {
                            format!(" · {} headers", headers.len())
                        }
                    ),
                ),
            };
            json!({
                "name": server.name,
                "transport": transport,
                "summary": summary,
                "already_managed": managed.iter().any(|name| name == &server.name),
            })
        })
        .collect();
    Json(json!({"agent": agent, "candidates": candidates})).into_response()
}

pub async fn handle_adopt_mcp(
    State(state): State<Arc<DaemonState>>,
    Path(agent): Path<String>,
    Json(req): Json<AdoptMcpRequest>,
) -> Response {
    let detected = match host_servers(&agent) {
        Ok(servers) => servers,
        Err(resp) => return resp,
    };
    let vault_dir = state.paths.vault_dir();
    let (adopted, skipped) = match update_mcp_servers(&vault_dir, |managed| {
        let mut adopted = Vec::new();
        let mut skipped = Vec::new();
        for server in detected {
            if let Some(wanted) = &req.names
                && !wanted.iter().any(|name| name == &server.name)
            {
                continue;
            }
            if managed.iter().any(|existing| existing.name == server.name) {
                skipped.push(server.name);
                continue;
            }
            adopted.push(server.name.clone());
            managed.push(server);
        }
        Ok((adopted, skipped))
    }) {
        Ok(res) => res,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "mcp_save_failed",
                err.to_string(),
                "Check permissions on ~/.axrel/vault/mcp.toml",
            );
        }
    };
    if adopted.is_empty() {
        return Json(json!({"adopted": adopted, "skipped": skipped})).into_response();
    }
    for name in &adopted {
        state.mcp_cache.invalidate(name);
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "mcp.adopt".to_owned(),
        target: agent.clone(),
        outcome: "ok".to_owned(),
        detail: adopted.join(","),
    });
    Json(json!({"adopted": adopted, "skipped": skipped})).into_response()
}
