//! Daemon HTTP handlers for MCP servers (`vault/mcp.toml`), HTTP tool TOML read/delete,
//! and Secret binding inspection.

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::channels::load_channels_config;
use coffer_infra::mcp_config::{McpServerConfig, load_all_mcp_servers, save_mcp_servers};
use coffer_infra::providers::load_all_providers;
use coffer_infra::sqlite::AuditRecord;
use serde::Serialize;

use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct McpListResponse {
    pub servers: Vec<McpServerConfig>,
}

#[derive(Debug, Serialize)]
pub struct ToolGroupTomlResponse {
    pub group: String,
    pub filename: String,
    pub toml_content: String,
}

#[derive(Debug, Serialize)]
pub struct SecretDetailItem {
    pub name: String,
    pub uri: String,
    pub cipher: String,
    pub bound_targets: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SecretDetailsResponse {
    pub items: Vec<SecretDetailItem>,
}

#[derive(Debug, Serialize)]
pub struct OkResponse {
    pub ok: bool,
}

pub async fn handle_list_mcp(State(state): State<Arc<DaemonState>>) -> Response {
    match load_all_mcp_servers(&state.paths.vault_dir()) {
        Ok(servers) => Json(McpListResponse { servers }).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "mcp_list_failed",
            err.to_string(),
            "Check syntax of ~/.coffer/vault/mcp.toml",
        ),
    }
}

pub async fn handle_upsert_mcp(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<McpServerConfig>,
) -> Response {
    let name = req.name.trim().to_owned();
    if name.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_mcp_name",
            "MCP server name cannot be empty".to_owned(),
            "Provide a short identifier like `playwright` or `linear`",
        );
    }
    let vault_dir = state.paths.vault_dir();
    let mut servers = match load_all_mcp_servers(&vault_dir) {
        Ok(s) => s,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "mcp_load_failed",
                err.to_string(),
                "Check ~/.coffer/vault/mcp.toml",
            );
        }
    };
    let entry = McpServerConfig {
        name: name.clone(),
        ..req
    };
    if let Some(existing) = servers.iter_mut().find(|s| s.name == name) {
        *existing = entry.clone();
    } else {
        servers.push(entry.clone());
    }
    if let Err(err) = save_mcp_servers(&vault_dir, &servers) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "mcp_save_failed",
            err.to_string(),
            "Check vault directory write permissions",
        );
    }
    state.mcp_cache.invalidate(&name);
    state.mcp_stdio_pool.evict_server(&name).await;
    state.mcp_http_pool.invalidate_server(&name).await;
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "mcp.upsert".to_owned(),
        target: name,
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    Json(entry).into_response()
}

pub async fn handle_toggle_mcp(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let vault_dir = state.paths.vault_dir();
    let mut servers = match load_all_mcp_servers(&vault_dir) {
        Ok(s) => s,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "mcp_load_failed",
                err.to_string(),
                "Check ~/.coffer/vault/mcp.toml",
            );
        }
    };
    let Some(target) = servers.iter_mut().find(|s| s.name == name) else {
        return api_error(
            StatusCode::NOT_FOUND,
            "mcp_not_found",
            format!("MCP server not found: {name}"),
            "Refresh the MCP server list",
        );
    };
    target.enabled = Some(!target.is_enabled());
    let updated = target.clone();
    if let Err(err) = save_mcp_servers(&vault_dir, &servers) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "mcp_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    state.mcp_cache.invalidate(&name);
    state.mcp_stdio_pool.evict_server(&name).await;
    state.mcp_http_pool.invalidate_server(&name).await;
    Json(updated).into_response()
}

pub async fn handle_delete_mcp(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let vault_dir = state.paths.vault_dir();
    let mut servers = match load_all_mcp_servers(&vault_dir) {
        Ok(s) => s,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "mcp_load_failed",
                err.to_string(),
                "Check ~/.coffer/vault/mcp.toml",
            );
        }
    };
    let before = servers.len();
    servers.retain(|s| s.name != name);
    if servers.len() == before {
        return api_error(
            StatusCode::NOT_FOUND,
            "mcp_not_found",
            format!("MCP server not found: {name}"),
            "Refresh the MCP server list",
        );
    }
    if let Err(err) = save_mcp_servers(&vault_dir, &servers) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "mcp_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    state.mcp_cache.invalidate(&name);
    state.mcp_stdio_pool.evict_server(&name).await;
    state.mcp_http_pool.invalidate_server(&name).await;
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "mcp.delete".to_owned(),
        target: name,
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    Json(OkResponse { ok: true }).into_response()
}

pub async fn handle_get_tool_group(
    State(state): State<Arc<DaemonState>>,
    Path(group): Path<String>,
) -> Response {
    let dir = state.paths.http_tools_dir();
    let Some((filename, content)) = find_tool_group_file(&dir, &group) else {
        return api_error(
            StatusCode::NOT_FOUND,
            "tool_group_not_found",
            format!("HTTP tool group not found: {group}"),
            "Create a new HTTP tool group first",
        );
    };
    Json(ToolGroupTomlResponse {
        group,
        filename,
        toml_content: content,
    })
    .into_response()
}

pub async fn handle_delete_tool_group(
    State(state): State<Arc<DaemonState>>,
    Path(group): Path<String>,
) -> Response {
    let dir = state.paths.http_tools_dir();
    let Some((filename, _)) = find_tool_group_file(&dir, &group) else {
        return api_error(
            StatusCode::NOT_FOUND,
            "tool_group_not_found",
            format!("HTTP tool group not found: {group}"),
            "Refresh the tools list",
        );
    };
    if let Err(err) = fs::remove_file(dir.join(&filename)) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            "Check vault permissions",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "tools.delete_group".to_owned(),
        target: group,
        outcome: "ok".to_owned(),
        detail: filename,
    });
    Json(OkResponse { ok: true }).into_response()
}

pub async fn handle_secret_details(State(state): State<Arc<DaemonState>>) -> Response {
    let names = match state.secrets.list() {
        Ok(list) => list,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "secret_list_failed",
                err.to_string(),
                "Check vault/secrets permissions",
            );
        }
    };
    let bindings = collect_secret_bindings(&state.paths.vault_dir(), &state.paths.http_tools_dir());
    let sealed_doc = state.bindings.load().ok();
    let now = crate::approvals::now_unix();
    let items = names
        .into_iter()
        .map(|raw| {
            let name = raw.strip_prefix("secret://").unwrap_or(&raw).to_owned();
            let uri = format!("secret://{name}");
            let mut bound_targets = bindings.get(&uri).cloned().unwrap_or_default();
            if let Some(doc) = &sealed_doc {
                for target in doc.active_targets(&name, now) {
                    if !bound_targets.contains(&target) {
                        bound_targets.push(target);
                    }
                }
            }
            SecretDetailItem {
                name,
                uri,
                cipher: "XChaCha20-Poly1305".to_owned(),
                bound_targets,
            }
        })
        .collect();
    Json(SecretDetailsResponse { items }).into_response()
}

fn find_tool_group_file(dir: &std::path::Path, group: &str) -> Option<(String, String)> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let filename = path.file_name()?.to_string_lossy().into_owned();
        if filename == format!("{group}.toml") {
            return Some((filename, raw));
        }
        if let Ok(parsed) = coffer_domain::HttpToolGroup::parse_toml(&raw)
            && parsed.group.name == group
        {
            return Some((filename, raw));
        }
    }
    None
}

fn collect_secret_bindings(
    vault_dir: &std::path::Path,
    http_tools_dir: &std::path::Path,
) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Ok(providers) = load_all_providers(vault_dir) {
        for p in providers {
            map.entry(p.secret)
                .or_default()
                .push(coffer_app::secret_policy::provider_target(
                    &p.name,
                    &p.base_url,
                ));
        }
    }
    if let Ok(channels) = load_channels_config(vault_dir)
        && !channels.telegram.bot_token_secret.is_empty()
    {
        map.entry(channels.telegram.bot_token_secret)
            .or_default()
            .push("channel:telegram".to_owned());
    }
    if let Ok(entries) = fs::read_dir(http_tools_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&path)
                && let Ok(parsed) = coffer_domain::HttpToolGroup::parse_toml(&raw)
            {
                scan_secret_refs(&raw, &parsed.group.name, &mut map);
            }
        }
    }
    map
}

fn scan_secret_refs(raw: &str, group_name: &str, map: &mut BTreeMap<String, Vec<String>>) {
    let tag = format!("tool:{group_name}");
    for word in
        raw.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, ':' | '/' | '-' | '_' | '.'))
    {
        if word.starts_with("secret://") {
            let list = map.entry(word.to_owned()).or_default();
            if !list.contains(&tag) {
                list.push(tag.clone());
            }
        }
    }
}
