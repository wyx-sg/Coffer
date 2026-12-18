//! Secret metadata details, usage lookup, binding revocation and presence-gated reveal.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::mcp_config::load_mcp_servers;
use coffer_infra::secret_meta::{SecretMetaEntry, load_secret_meta};
use coffer_infra::sqlite::AuditRecord;
use serde::Serialize;

use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct SecretBindingView {
    pub id: String,
    pub target: String,
    pub kind: String,
}

#[derive(Debug, Serialize)]
pub struct SecretDetailResponse {
    pub name: String,
    pub uri: String,
    pub cipher: String,
    pub label: String,
    pub description: String,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub bindings: Vec<SecretBindingView>,
}

#[derive(Debug, Serialize)]
pub struct SecretUsageItem {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub route: String,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct SecretUsageResponse {
    pub name: String,
    pub used_by: Vec<SecretUsageItem>,
}

#[derive(Debug, Serialize)]
pub struct SecretRevealResponse {
    pub name: String,
    pub value: String,
    pub expires_in_seconds: u64,
}

pub(crate) fn encode_binding_id(target: &str) -> String {
    target
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn decode_binding_id(raw: &str) -> Option<String> {
    if raw.len() % 2 != 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let chars: Vec<char> = raw.chars().collect();
    for pair in chars.chunks(2) {
        let hex: String = pair.iter().collect();
        bytes.push(u8::from_str_radix(&hex, 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}

fn binding_kind(target: &str) -> &'static str {
    if target.starts_with("provider:") {
        "provider"
    } else if target.starts_with("mcp:") {
        "mcp"
    } else if target.starts_with("http:") {
        "http_tool"
    } else if target == "local_process" {
        "local_process"
    } else {
        "other"
    }
}

fn file_times(state: &DaemonState, name: &str) -> (Option<i64>, Option<i64>) {
    let path = state.paths.secrets_dir().join(format!("{name}.enc"));
    let Ok(meta) = std::fs::metadata(path) else {
        return (None, None);
    };
    let to_epoch = |time: std::time::SystemTime| {
        time.duration_since(UNIX_EPOCH)
            .ok()
            .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
    };
    (
        meta.created().ok().and_then(to_epoch),
        meta.modified().ok().and_then(to_epoch),
    )
}

fn validate_name(raw: &str) -> Result<String, Response> {
    coffer_domain::SecretRef::from_name(raw)
        .map(|secret| secret.name().to_owned())
        .map_err(|err| {
            api_error(
                StatusCode::BAD_REQUEST,
                "invalid_secret_ref",
                err.to_string(),
                "Use a secret name with letters, digits, '-', '_' or '.'",
            )
        })
}

pub async fn handle_get_secret(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let name = match validate_name(&name) {
        Ok(name) => name,
        Err(resp) => return resp,
    };
    if !state
        .secrets
        .list()
        .unwrap_or_default()
        .iter()
        .any(|uri| uri == &format!("secret://{name}"))
    {
        return api_error(
            StatusCode::NOT_FOUND,
            "secret_not_found",
            format!("secret not found: secret://{name}"),
            "Refresh the secret list",
        );
    }
    let meta = load_secret_meta(&state.paths.local_dir())
        .get(&name)
        .cloned()
        .unwrap_or_else(SecretMetaEntry::default);
    let bindings = state
        .bindings
        .load()
        .ok()
        .and_then(|doc| doc.bindings.get(&name).cloned())
        .unwrap_or_default()
        .into_iter()
        .map(|target| SecretBindingView {
            id: encode_binding_id(&target),
            kind: binding_kind(&target).to_owned(),
            target,
        })
        .collect();
    let (created_at, updated_at) = file_times(&state, &name);
    Json(SecretDetailResponse {
        uri: format!("secret://{name}"),
        cipher: "XChaCha20-Poly1305".to_owned(),
        label: meta.label,
        description: meta.description,
        created_at,
        updated_at,
        bindings,
        name,
    })
    .into_response()
}

pub async fn handle_secret_usage(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let name = match validate_name(&name) {
        Ok(name) => name,
        Err(resp) => return resp,
    };
    let uri = format!("secret://{name}");
    let mut used_by = Vec::new();
    if let Ok(providers) = coffer_infra::providers::load_all_providers(&state.paths.vault_dir()) {
        for provider in providers {
            if provider.secret == uri {
                used_by.push(SecretUsageItem {
                    kind: "provider".to_owned(),
                    id: provider.name.clone(),
                    name: provider.name.clone(),
                    route: format!("/providers/{}", provider.name),
                    detail: format!("{:?}", provider.kind).to_ascii_lowercase(),
                });
            }
        }
    }
    if let Ok(channels) = coffer_infra::channel_store::load_channels(&state.paths.local_dir()) {
        for channel in channels {
            let uses = channel.bot_token_secret.as_deref() == Some(uri.as_str())
                || channel.app_secret_ref.as_deref() == Some(uri.as_str());
            if uses {
                used_by.push(SecretUsageItem {
                    kind: "channel".to_owned(),
                    id: channel.uid.clone(),
                    name: channel.name.clone(),
                    route: format!("/channels/{}", channel.uid),
                    detail: channel.channel_type.clone(),
                });
            }
        }
    }
    if let Ok(servers) = load_mcp_servers(&state.paths.vault_dir()) {
        for server in servers {
            let uses = match &server.transport {
                coffer_infra::mcp_config::McpTransportConfig::Stdio { env, .. } => {
                    env.values().any(|value| value.contains(&uri))
                }
                coffer_infra::mcp_config::McpTransportConfig::Http { headers, .. } => {
                    headers.values().any(|value| value.contains(&uri))
                }
            };
            if uses {
                used_by.push(SecretUsageItem {
                    kind: "mcp".to_owned(),
                    id: server.name.clone(),
                    name: server.name.clone(),
                    route: format!("/tools/mcp/{}", server.name),
                    detail: "MCP server".to_owned(),
                });
            }
        }
    }
    if let Ok(groups) = coffer_infra::http_tools::load_http_groups(&state.paths.http_tools_dir()) {
        for group in groups {
            let raw = format!("{:?}", group);
            if raw.contains(&uri) {
                used_by.push(SecretUsageItem {
                    kind: "http_tool".to_owned(),
                    id: group.group.name.clone(),
                    name: group.group.name.clone(),
                    route: format!("/tools/http/{}", group.group.name),
                    detail: "HTTP tool group".to_owned(),
                });
            }
        }
    }
    if let Ok(skills) = coffer_infra::skill_config::list_vault_skills(&state.paths.vault_dir()) {
        for skill in skills {
            if skill
                .requires
                .secrets
                .iter()
                .any(|item| item == &name || item == &uri)
            {
                used_by.push(SecretUsageItem {
                    kind: "skill".to_owned(),
                    id: skill.name.clone(),
                    name: skill.name.clone(),
                    route: format!("/skills/{}", skill.name),
                    detail: "requires.secrets".to_owned(),
                });
            }
        }
    }
    Json(SecretUsageResponse { name, used_by }).into_response()
}

pub async fn handle_revoke_secret_binding(
    State(state): State<Arc<DaemonState>>,
    Path((name, binding_id)): Path<(String, String)>,
) -> Response {
    let name = match validate_name(&name) {
        Ok(name) => name,
        Err(resp) => return resp,
    };
    let Some(target) = decode_binding_id(&binding_id) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_binding_id",
            "binding id must be hex encoded".to_owned(),
            "Reload the secret detail view",
        );
    };
    match state.bindings.revoke(&name, &target) {
        Ok(()) => {
            crate::proxy_runtime::refresh_proxy_config(&state);
            let _ = state.db.record_audit(AuditRecord {
                actor: "ui".to_owned(),
                action: "secret.binding_revoke".to_owned(),
                target: format!("secret://{name}"),
                outcome: "ok".to_owned(),
                detail: target.clone(),
            });
            Json(serde_json::json!({
                "ok": true,
                "secret": format!("secret://{name}"),
                "target": target,
            }))
            .into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "binding_revoke_failed",
            err.to_string(),
            "Check permissions on ~/.coffer/local/policy",
        ),
    }
}

pub async fn handle_reveal_secret(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let name = match validate_name(&name) {
        Ok(name) => name,
        Err(resp) => return resp,
    };
    if let Err(resp) = crate::presence::presence_gate(&format!("Reveal secret://{name}")).await {
        return resp;
    }
    match state.secrets.get(&name) {
        Ok(bytes) => {
            let value = String::from_utf8_lossy(&bytes).into_owned();
            let _ = state.db.record_audit(AuditRecord {
                actor: "coffer-app".to_owned(),
                action: "secret.reveal".to_owned(),
                target: format!("secret://{name}"),
                outcome: "ok".to_owned(),
                detail: String::new(),
            });
            Json(SecretRevealResponse {
                name,
                value,
                expires_in_seconds: 30,
            })
            .into_response()
        }
        Err(err) => api_error(
            StatusCode::NOT_FOUND,
            "secret_not_found",
            format!("secret://{name}: {err}"),
            "Refresh the secret list",
        ),
    }
}
