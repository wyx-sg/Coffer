//! Provider health, host projection, bindings inspection and proxy token handlers.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axrel_app::provider_projector::{
    AgentProviderBinding, AgentProviderStore, ProjectionFailure, ProviderProjectionSource,
    ProviderProjector,
};
use axrel_infra::agent_manifest::{default_axrel_bin, manifest_by_id};
use axrel_infra::provider_health::load_health_records;
use axrel_infra::provider_projector::host_is_projection_capable;
use axrel_infra::providers::load_all_providers;
use axrel_infra::proxy_tokens::{default_listen_addr, ensure_agent_token, rotate_agent_tokens};
use axrel_infra::sqlite::AuditRecord;
use axum::Json;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::proxy_runtime::{
    PROJECTABLE_AGENTS, cached_health, probe_provider_by_name, refresh_proxy_config,
};
use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct ProviderHealthListResponse {
    pub health: Vec<axrel_domain::ProviderHealthRecord>,
}

#[derive(Debug, Deserialize)]
pub struct HealthQuery {
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Debug, Deserialize)]
pub struct ProjectRequest {
    #[serde(alias = "agent")]
    pub agent_id: String,
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub tiers: BTreeMap<String, String>,
    #[serde(default)]
    pub replace_builtin_picker: bool,
}

#[derive(Debug, Deserialize)]
pub struct DeprojectRequest {
    #[serde(default, alias = "agent")]
    pub agent_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TokenQuery {
    pub agent: String,
}

pub(crate) fn bindings_path(state: &DaemonState) -> std::path::PathBuf {
    state.paths.local_dir().join("agent-providers.json")
}

pub(crate) fn load_bindings_file(path: &Path) -> AgentProviderStore {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AgentProviderStore>(&raw).ok())
        .unwrap_or_default()
}

pub(crate) fn save_bindings_file(path: &Path, store: &AgentProviderStore) -> std::io::Result<()> {
    let encoded = serde_json::to_vec_pretty(store)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    axrel_infra::fs_atomic::write_0600_atomic(path, &encoded)
}

pub async fn handle_list_health(State(state): State<Arc<DaemonState>>) -> Response {
    Json(ProviderHealthListResponse {
        health: load_health_records(&state.db).await,
    })
    .into_response()
}

pub async fn handle_get_health(
    State(state): State<Arc<DaemonState>>,
    AxumPath(name): AxumPath<String>,
    Query(query): Query<HealthQuery>,
) -> Response {
    if query.refresh {
        return match probe_provider_by_name(&state, &name).await {
            Ok(record) => Json(record).into_response(),
            Err(err) => api_error(
                StatusCode::NOT_FOUND,
                "provider_not_found",
                err,
                "Add the provider first",
            ),
        };
    }
    match cached_health(&state, &name).await {
        Some(record) => Json(record).into_response(),
        None => api_error(
            StatusCode::NOT_FOUND,
            "provider_health_unknown",
            format!("no cached health for provider: {name}"),
            "Probe it with `axrel provider health --all`",
        ),
    }
}

pub async fn handle_probe_health(
    State(state): State<Arc<DaemonState>>,
    AxumPath(name): AxumPath<String>,
) -> Response {
    match probe_provider_by_name(&state, &name).await {
        Ok(record) => Json(record).into_response(),
        Err(err) => api_error(
            StatusCode::NOT_FOUND,
            "provider_not_found",
            err,
            "Add the provider first",
        ),
    }
}

fn projection_error_response(failure: ProjectionFailure) -> Response {
    match failure {
        ProjectionFailure::Unsupported(agent) => api_error(
            StatusCode::BAD_REQUEST,
            "provider_projection_unsupported",
            format!("provider projection unsupported for agent '{agent}'"),
            "Only claude, codex and opencode support local provider config projection",
        ),
        ProjectionFailure::Stale { path } => api_error(
            StatusCode::CONFLICT,
            "config_file_stale",
            format!("config file changed concurrently: {path}"),
            "Re-run the projection after reviewing the updated config file",
        ),
        ProjectionFailure::InvalidConfig { path, message } => api_error(
            StatusCode::BAD_REQUEST,
            "invalid_host_config",
            format!("{path}: {message}"),
            "Fix the host config file and retry",
        ),
        ProjectionFailure::Io(message) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "config_io_failed",
            message,
            "Check file permissions",
        ),
    }
}

pub async fn handle_project_provider(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ProjectRequest>,
) -> Response {
    let agent_id = req.agent_id.trim().to_owned();
    if !PROJECTABLE_AGENTS.contains(&agent_id.as_str()) {
        let known = manifest_by_id(&agent_id).is_some();
        let message = if known {
            format!("provider projection unsupported for agent '{agent_id}'")
        } else {
            format!("unknown agent id: {agent_id}")
        };
        return api_error(
            StatusCode::BAD_REQUEST,
            "provider_projection_unsupported",
            message,
            "Use claude, codex or opencode",
        );
    }
    if !host_is_projection_capable(&agent_id) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "provider_projection_unsupported",
            format!("provider projection unsupported for agent '{agent_id}'"),
            "Use claude, codex or opencode",
        );
    }
    let entries = match load_all_providers(&state.paths.vault_dir()) {
        Ok(e) => e,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "providers_load_failed",
                err.to_string(),
                "Check ~/.axrel/vault/providers.toml",
            );
        }
    };
    let Some(provider) = entries.iter().find(|p| p.name == req.provider) else {
        return api_error(
            StatusCode::NOT_FOUND,
            "provider_not_found",
            format!("provider not found: {}", req.provider),
            "Add the provider first with `axrel provider add`",
        );
    };
    if !provider.enabled.unwrap_or(true) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "provider_disabled",
            format!("provider '{}' is disabled", req.provider),
            "Enable the provider before projecting",
        );
    }
    let model = req
        .model
        .clone()
        .or_else(|| provider.models.first().cloned())
        .unwrap_or_else(|| format!("{}-default", provider.name));
    let secret_name = provider
        .secret
        .strip_prefix("secret://")
        .unwrap_or(&provider.secret);
    let target = axrel_app::secret_policy::provider_target(&provider.name, &provider.base_url);
    if !state.bindings.is_bound(secret_name, &target) {
        let summary = format!(
            "Allow secret://{secret_name} to be sent to provider '{}' at {}",
            provider.name,
            axrel_app::secret_policy::canonical_origin(&provider.base_url)
        );
        let approval_id =
            crate::secret_bindings::ensure_binding(&state, secret_name, &target, &summary)
                .await
                .err();
        let suffix = approval_id
            .as_deref()
            .map(|id| format!(" (approval id: {id})"))
            .unwrap_or_default();
        let next = approval_id.as_deref().map_or_else(
            || "Approve the secret destination binding in Axrel, then retry".to_owned(),
            |id| {
                format!(
                    "Approve `{id}` in Axrel (or inspect `axrel approval status {id}`), then retry"
                )
            },
        );
        return api_error(
            StatusCode::FORBIDDEN,
            "secret_binding_required",
            format!(
                "secret '{secret_name}' is not bound to provider '{}' ({target}){suffix}",
                provider.name
            ),
            &next,
        );
    }
    refresh_proxy_tokens_and_routes(&state);
    let token = ensure_agent_token(&state.paths.local_dir(), "opencode").ok();
    let proxy_addr = state
        .proxy_manager
        .bound_addr()
        .filter(|addr| !addr.is_empty())
        .unwrap_or_else(default_listen_addr);
    let source = ProviderProjectionSource {
        provider_name: provider.name.clone(),
        models: provider.models.clone(),
        model_windows: provider.model_windows.clone(),
        proxy_addr,
        axrel_bin: default_axrel_bin(),
        opencode_token_file: None,
        opencode_token: token.filter(|_| agent_id == "opencode"),
        last_models: BTreeMap::new(),
    };
    let binding = AgentProviderBinding {
        provider: provider.name.clone(),
        model: model.clone(),
        tiers: req.tiers.clone(),
        replace_builtin_picker: req.replace_builtin_picker,
    };
    let outcome = match state.projector.reconcile(&agent_id, &binding, &source) {
        Ok(outcome) => outcome,
        Err(err) => return projection_error_response(err),
    };
    let mut store = load_bindings_file(&bindings_path(&state));
    store.agents.insert(agent_id.clone(), binding);
    if let Err(err) = save_bindings_file(&bindings_path(&state), &store) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "binding_save_failed",
            err.to_string(),
            "Check permissions on ~/.axrel/local",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "uds".to_owned(),
        action: "provider.project".to_owned(),
        target: agent_id,
        outcome: "ok".to_owned(),
        detail: provider.name.clone(),
    });
    Json(outcome).into_response()
}

pub async fn handle_deproject_provider(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<DeprojectRequest>,
) -> Response {
    let outcomes = match req.agent_id.as_deref() {
        Some(agent_id) => match state.projector.remove(agent_id.trim()) {
            Ok(outcome) => vec![outcome],
            Err(err) => return projection_error_response(err),
        },
        None => match state.projector.deproject_all() {
            Ok(outcomes) => outcomes,
            Err(err) => return projection_error_response(err),
        },
    };
    let path = bindings_path(&state);
    let mut store = load_bindings_file(&path);
    if let Some(agent_id) = req.agent_id.as_deref() {
        store.agents.remove(agent_id.trim());
    } else {
        store.agents.clear();
    }
    let _ = save_bindings_file(&path, &store);
    Json(outcomes).into_response()
}

pub async fn handle_list_bindings(State(state): State<Arc<DaemonState>>) -> Response {
    let store = load_bindings_file(&bindings_path(&state));
    Json(store).into_response()
}

pub async fn handle_proxy_token(
    State(state): State<Arc<DaemonState>>,
    Query(query): Query<TokenQuery>,
) -> Response {
    let agent = query.agent.trim();
    if agent.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_agent",
            "agent must not be empty".to_owned(),
            "Pass `--agent claude|codex|opencode`",
        );
    }
    match ensure_agent_token(&state.paths.local_dir(), agent) {
        Ok(token) => {
            refresh_proxy_tokens_and_routes(&state);
            Json(serde_json::json!({ "agent": agent, "token": token })).into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "proxy_token_failed",
            err.to_string(),
            "Check permissions on ~/.axrel/local",
        ),
    }
}

pub async fn handle_rotate_proxy_token(State(state): State<Arc<DaemonState>>) -> Response {
    let tokens = match rotate_agent_tokens(&state.paths.local_dir()) {
        Ok(tokens) => tokens,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "proxy_token_rotate_failed",
                err.to_string(),
                "Check permissions on ~/.axrel/local",
            );
        }
    };
    refresh_proxy_tokens_and_routes(&state);
    let reconcile_error = crate::provider_reconcile::reconcile_bound_agents(&state).err();
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "proxy.token_rotate".to_owned(),
        target: "proxy".to_owned(),
        outcome: "ok".to_owned(),
        detail: format!(
            "agents={}",
            tokens.keys().cloned().collect::<Vec<_>>().join(",")
        ),
    });
    Json(serde_json::json!({
        "ok": true,
        "rotated_agents": tokens.keys().cloned().collect::<Vec<_>>(),
        "warning": reconcile_error,
    }))
    .into_response()
}

pub(crate) fn refresh_proxy_tokens_and_routes(state: &DaemonState) {
    refresh_proxy_config(state);
}

pub use crate::provider_reconcile::{deproject_bound_agents, reconcile_bound_agents};
