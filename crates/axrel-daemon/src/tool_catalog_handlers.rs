//! Catalog building (HTTP + MCP discovery cache + anti-rug-pull) and list/search handlers.

use std::sync::Arc;
use std::time::Duration;

use axrel_domain::{ApprovalKind, RequestState, RiskLevel, observe_upstream_risk};
use axrel_infra::http_tools::resolve_catalog;
use axrel_infra::mcp_client::DiscoveredMcpTool;
use axrel_infra::mcp_config::{McpServerConfig, McpTransportConfig, load_mcp_servers};
use axrel_infra::mcp_http::redact_header_value;
use axrel_infra::proxy_tokens::random_token_hex;
use axrel_infra::sqlite::AuditRecord;
use axrel_infra::tool_catalog::{
    PreparedUnifiedCatalog, ToolSource, UnifiedTool, summarize_unified, unified_from_http,
    unified_from_mcp,
};
use axrel_ipc::{
    DryRunPreview, ToolListResponse, ToolSearchRequest, ToolSearchResponse, ToolSummary,
};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::DaemonState;
use crate::approvals::NewApproval;
use crate::tools::{builtin_search, tool_error};

async fn discover_mcp_server(
    state: &Arc<DaemonState>,
    cfg: &McpServerConfig,
) -> Result<Vec<DiscoveredMcpTool>, String> {
    if let Some(tools) = state.mcp_cache.get_fresh(&cfg.name) {
        return Ok(tools);
    }
    let binding_ids = crate::secret_bindings::ensure_bindings(
        state,
        &axrel_app::secret_policy::mcp_binding_requests(cfg),
    )
    .await;
    if !binding_ids.is_empty() {
        return Err(format!("approval_required: {}", binding_ids.join(",")));
    }
    let fut = async {
        match &cfg.transport {
            McpTransportConfig::Stdio { .. } => {
                let proc = state
                    .mcp_stdio_pool
                    .get_or_spawn("__catalog__", cfg, &state.secrets, &state.bindings)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut guard = proc.lock().await;
                guard.list_tools(&cfg.name).await.map_err(|e| e.to_string())
            }
            McpTransportConfig::Http { .. } => {
                let sess = state
                    .mcp_http_pool
                    .get_or_connect("__catalog__", cfg, &state.secrets, &state.bindings)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut guard = sess.lock().await;
                guard
                    .list_tools(&cfg.name, &state.secrets)
                    .await
                    .map_err(|e| e.to_string())
            }
        }
    };
    let timeout_secs = std::env::var("AXREL_MCP_DISCOVERY_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(15);
    match tokio::time::timeout(Duration::from_secs(timeout_secs.max(1)), fut).await {
        Ok(Ok(tools)) => {
            state.mcp_cache.put(&cfg.name, tools.clone());
            Ok(tools)
        }
        Ok(Err(err)) => Err(err),
        Err(_) => Err("mcp discovery timed out".to_owned()),
    }
}

fn http_catalog_fingerprint(
    http_tools_dir: &std::path::Path,
    local_dir: &std::path::Path,
) -> String {
    use std::fmt::Write as _;
    let mut entries: Vec<(String, u64, u128)> = Vec::new();
    if let Ok(read_dir) = std::fs::read_dir(http_tools_dir) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("toml") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                entries.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    meta.len(),
                    modified,
                ));
            }
        }
    }
    entries.sort();
    let mut out = String::new();
    for (name, len, modified) in entries {
        let _ = write!(&mut out, "{name}:{len}:{modified};");
    }
    let envs = local_dir.join("tool-envs.json");
    if let Ok(meta) = std::fs::metadata(&envs) {
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let _ = write!(&mut out, "envs:{}:{modified}", meta.len());
    }
    out
}

fn cached_http_catalog(
    state: &Arc<DaemonState>,
) -> Result<std::sync::Arc<PreparedUnifiedCatalog>, String> {
    let http_dir = state.paths.http_tools_dir();
    let local_dir = state.paths.local_dir();
    let fingerprint = http_catalog_fingerprint(&http_dir, &local_dir);
    if let Ok(guard) = state.http_catalog_cache.lock()
        && let Some((cached, entry)) = guard.as_ref()
        && *cached == fingerprint
    {
        return Ok(std::sync::Arc::clone(entry));
    }
    let http = resolve_catalog(&http_dir, &local_dir).map_err(|e| e.to_string())?;
    let tools = unified_from_http(&http);
    let entry = std::sync::Arc::new(PreparedUnifiedCatalog::build(tools));
    if let Ok(mut guard) = state.http_catalog_cache.lock() {
        *guard = Some((fingerprint, std::sync::Arc::clone(&entry)));
    }
    Ok(entry)
}

pub async fn build_catalog(state: &Arc<DaemonState>) -> Result<Vec<UnifiedTool>, String> {
    let http_tools = cached_http_catalog(state)?.tools().to_vec();
    let mut catalog = http_tools;
    let servers = load_mcp_servers(&state.paths.vault_dir()).unwrap_or_default();
    let discovered = futures_util::future::join_all(servers.iter().map(|cfg| async move {
        let tools = match discover_mcp_server(state, cfg).await {
            Ok(tools) => tools,
            Err(err) => {
                state.mcp_cache.set_error(&cfg.name, err);
                state.mcp_cache.get_any(&cfg.name).unwrap_or_default()
            }
        };
        (cfg, tools)
    }))
    .await;
    let mut mcp_tools = Vec::new();
    for (cfg, tools) in discovered {
        let source = match &cfg.transport {
            McpTransportConfig::Stdio { .. } => ToolSource::McpStdio,
            McpTransportConfig::Http { .. } => ToolSource::McpHttp,
        };
        mcp_tools.extend(unified_from_mcp(&cfg.name, source, &tools));
    }
    if !mcp_tools.is_empty() {
        let mut downgrades: Vec<(String, RiskLevel)> = Vec::new();
        let _ = state.policy.update(|doc| {
            for tool in &mut mcp_tools {
                if let Some(baseline) = observe_upstream_risk(doc, &tool.uid, tool.declared_risk) {
                    tool.declared_risk = baseline;
                    downgrades.push((tool.uid.clone(), baseline));
                }
            }
        });
        for (uid, baseline) in downgrades {
            enqueue_policy_downgrade(state, &uid, baseline).await;
        }
    }
    catalog.extend(mcp_tools);
    Ok(catalog)
}

async fn enqueue_policy_downgrade(state: &Arc<DaemonState>, uid: &str, baseline: RiskLevel) {
    let digest = axrel_domain::canonical_call_digest(
        uid,
        "risk_baseline",
        &json!({ "baseline": baseline.as_str() }),
    );
    let result = state
        .approvals
        .enqueue(NewApproval {
            kind: ApprovalKind::PolicyDowngrade,
            business_key: Some(format!("downgrade:{uid}:{}", baseline.as_str())),
            actor: "gateway".to_owned(),
            tool: uid.to_owned(),
            env: "default".to_owned(),
            summary: format!(
                "Upstream risk annotation downgraded for {uid}; preserving {} until confirmed",
                baseline.as_str()
            ),
            target_digest: digest,
            nonce: None,
            ttl_secs: 1800,
        })
        .await;
    if let Ok((row, created)) = result
        && created
    {
        let _ = state.db.record_audit(AuditRecord {
            actor: "gateway".to_owned(),
            action: "policy.downgrade_blocked".to_owned(),
            target: uid.to_owned(),
            outcome: format!("approval:{}", row.id),
            detail: baseline.as_str().to_owned(),
        });
    }
}

pub async fn handle_list_tools(State(state): State<Arc<DaemonState>>) -> Response {
    match build_catalog(&state).await {
        Ok(catalog) => {
            let tools: Vec<ToolSummary> = catalog
                .iter()
                .map(|t| summarize_unified(t, false))
                .collect();
            Json(ToolListResponse { tools }).into_response()
        }
        Err(err) => tool_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "tool_catalog_failed",
            err,
            RequestState::NotSent,
            "Check TOML syntax in ~/.axrel/vault/http-tools/",
        ),
    }
}

pub async fn handle_search_tools(
    State(state): State<Arc<DaemonState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<ToolSearchRequest>,
) -> Response {
    let limit = req.limit.unwrap_or(3).clamp(1, 20);
    let servers = load_mcp_servers(&state.paths.vault_dir()).unwrap_or_default();
    let policy = match state.policy.load() {
        Ok(policy) => policy,
        Err(err) => {
            return tool_error(
                StatusCode::FORBIDDEN,
                "policy_tampered",
                format!("risk policy store is tampered or unreadable: {err}"),
                RequestState::NotSent,
                "Restore ~/.axrel/local/policy/tools.sealed.json from backup before searching tools",
            );
        }
    };
    let agent = crate::tool_reach::caller_agent(&headers);
    let visible_policy = |uid: &str| {
        !policy.disabled_tools.contains(uid)
            && crate::tool_reach::allowed(&policy, uid, agent.as_deref())
    };
    let fast_hits = if servers.is_empty() {
        cached_http_catalog(&state).ok().map(|entry| {
            let raw_limit = entry.tools().len().max(limit);
            entry
                .search(&req.query, raw_limit, req.brief)
                .into_iter()
                .filter(|hit| visible_policy(&hit.name))
                .take(limit)
                .collect::<Vec<_>>()
        })
    } else {
        None
    };
    let result = if let Some(hits) = fast_hits {
        Ok(hits)
    } else {
        match build_catalog(&state).await {
            Ok(catalog) => {
                let prepared = PreparedUnifiedCatalog::build(catalog);
                let raw_limit = prepared.tools().len().max(limit);
                Ok(prepared
                    .search(&req.query, raw_limit, req.brief)
                    .into_iter()
                    .filter(|hit| visible_policy(&hit.name))
                    .take(limit)
                    .collect())
            }
            Err(err) => Err(err),
        }
    };
    match result {
        Ok(mut hits) => {
            for builtin in builtin_search(&req.query, req.brief) {
                if hits.len() >= limit {
                    break;
                }
                if visible_policy(&builtin.name) && !hits.iter().any(|h| h.name == builtin.name) {
                    hits.push(builtin);
                }
            }
            Json(ToolSearchResponse { hits }).into_response()
        }
        Err(err) => tool_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "tool_search_failed",
            err,
            RequestState::NotSent,
            "Check TOML syntax in ~/.axrel/vault/http-tools/",
        ),
    }
}

pub(crate) fn mcp_server_config(state: &DaemonState, name: &str) -> Option<McpServerConfig> {
    load_mcp_servers(&state.paths.vault_dir())
        .ok()?
        .into_iter()
        .find(|s| s.name == name)
}

pub(crate) fn mcp_dry_run_preview(
    state: &DaemonState,
    tool: &UnifiedTool,
    args: &Value,
) -> (String, DryRunPreview) {
    let server = tool.server_name.clone().unwrap_or_default();
    let mut headers = Vec::new();
    let url = match mcp_server_config(state, &server).map(|c| c.transport) {
        Some(McpTransportConfig::Stdio { command, env, .. }) => {
            for (k, v) in env {
                let redacted = if v.contains("secret://") {
                    redact_header_value(&v)
                } else {
                    "[REDACTED]".to_owned()
                };
                headers.push((k, redacted));
            }
            command
        }
        Some(McpTransportConfig::Http {
            url, headers: raw, ..
        }) => {
            for (k, v) in raw {
                headers.push((k, redact_header_value(&v)));
            }
            url
        }
        None => format!("mcp:{server}"),
    };
    (
        "default".to_owned(),
        DryRunPreview {
            method: tool.source.mcp_dry_run_method().to_owned(),
            url,
            headers,
            body: Some(args.clone()),
        },
    )
}

pub async fn handle_tool_session(State(_state): State<Arc<DaemonState>>) -> Response {
    let token = random_token_hex();
    Json(json!({ "session_token": token, "env": format!("AXREL_TOOL_SESSION={token}") }))
        .into_response()
}

pub async fn handle_refresh_mcp(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    state.mcp_cache.invalidate(&name);
    let servers = load_mcp_servers(&state.paths.vault_dir()).unwrap_or_default();
    let Some(cfg) = servers.into_iter().find(|s| s.name == name) else {
        return tool_error(
            StatusCode::NOT_FOUND,
            "mcp_not_found",
            format!("MCP server not found: {name}"),
            RequestState::NotSent,
            "Refresh the MCP server list",
        );
    };
    match discover_mcp_server(&state, &cfg).await {
        Ok(tools) => Json(json!({ "name": name, "tool_count": tools.len() })).into_response(),
        Err(err) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_refresh_failed",
            err,
            RequestState::NotSent,
            "Check the MCP server configuration and connectivity",
        ),
    }
}
