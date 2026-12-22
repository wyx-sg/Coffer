//! Daemon HTTP handlers for LLM Providers (`vault/providers.toml`: Anthropic, OpenAI, Gemini).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::SecretRef;
use coffer_infra::providers::{ProviderEntry, ProviderKind, load_all_providers, save_providers};
use coffer_infra::sqlite::AuditRecord;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct ProviderListResponse {
    pub providers: Vec<ProviderEntry>,
}

#[derive(Debug, Deserialize)]
pub struct UpsertProviderRequest {
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub secret: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub secret_value: Option<String>,
    #[serde(default)]
    pub models: Option<Vec<String>>,
    #[serde(default)]
    pub model_windows: Option<BTreeMap<String, u64>>,
    #[serde(default)]
    pub allow_insecure_http: bool,
}

#[derive(Debug, Serialize)]
pub struct OkResponse {
    pub ok: bool,
}

pub async fn handle_list_providers(State(state): State<Arc<DaemonState>>) -> Response {
    match load_all_providers(&state.paths.vault_dir()) {
        Ok(providers) => Json(ProviderListResponse { providers }).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "providers_list_failed",
            err.to_string(),
            "Check syntax of ~/.coffer/vault/providers.toml",
        ),
    }
}

pub async fn handle_upsert_provider(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<UpsertProviderRequest>,
) -> Response {
    let name = req.name.trim().to_owned();
    let base_url = req.base_url.trim().to_owned();
    if name.is_empty() || base_url.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_provider",
            "Provider name and base_url are required".to_owned(),
            "Fill in a provider name and valid HTTPS base URL",
        );
    }
    if let Err(err) = coffer_app::secret_policy::validate_outbound_url(
        &base_url,
        true,
        req.allow_insecure_http,
        Some(&state.proxy_listen_addr),
    ) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "outbound_url_blocked",
            err.to_string(),
            "Use an https:// base URL (or explicitly set allow_insecure_http = true for trusted intranet HTTP)",
        );
    }
    let secret_uri = coffer_app::secret_policy::normalize_secret_uri(&req.secret);
    let parsed_ref = match SecretRef::parse(&secret_uri) {
        Ok(r) => r,
        Err(err) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_secret_ref",
                err.to_string(),
                "Use a secret name like `anthropic-key` or `secret://anthropic-key`",
            );
        }
    };
    if let Some(val) = req.secret_value.as_deref()
        && !val.trim().is_empty()
        && let Err(err) = state.secrets.set(parsed_ref.name(), val.trim().as_bytes())
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "secret_set_failed",
            err.to_string(),
            "Verify secret name and vault permissions",
        );
    }

    let vault_dir = state.paths.vault_dir();
    let mut providers = match load_all_providers(&vault_dir) {
        Ok(p) => p,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "providers_load_failed",
                err.to_string(),
                "Check ~/.coffer/vault/providers.toml",
            );
        }
    };
    let entry = ProviderEntry {
        name: name.clone(),
        kind: req.kind,
        base_url,
        secret: parsed_ref.uri(),
        enabled: Some(req.enabled.unwrap_or(true)),
        models: req.models.unwrap_or_default(),
        model_windows: req.model_windows.unwrap_or_default(),
        allow_insecure_http: req.allow_insecure_http,
    };
    if let Some(existing) = providers.iter_mut().find(|p| p.name == name) {
        *existing = entry.clone();
    } else {
        providers.push(entry.clone());
    }
    if let Err(err) = save_providers(&vault_dir, &providers) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "providers_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    let binding_target = coffer_app::secret_policy::provider_target(&name, &entry.base_url);
    let binding_summary = coffer_app::secret_policy::provider_binding_summary(
        &name,
        parsed_ref.name(),
        &entry.base_url,
        entry.allow_insecure_http,
    );
    let _ = crate::secret_bindings::ensure_binding(
        &state,
        parsed_ref.name(),
        &binding_target,
        &binding_summary,
    )
    .await;
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "provider.upsert".to_owned(),
        target: name.clone(),
        outcome: "ok".to_owned(),
        detail: entry.secret.clone(),
    });
    crate::proxy_runtime::refresh_proxy_config(&state);
    let state_clone = std::sync::Arc::clone(&state);
    let probe_name = name.clone();
    state.supervisor.spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let _ = crate::proxy_runtime::probe_provider_by_name(&state_clone, &probe_name).await;
    });
    Json(entry).into_response()
}

pub async fn handle_toggle_provider(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let vault_dir = state.paths.vault_dir();
    let mut providers = match load_all_providers(&vault_dir) {
        Ok(p) => p,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "providers_load_failed",
                err.to_string(),
                "Check ~/.coffer/vault/providers.toml",
            );
        }
    };
    let Some(target) = providers.iter_mut().find(|p| p.name == name) else {
        return api_error(
            StatusCode::NOT_FOUND,
            "provider_not_found",
            format!("Provider not found: {name}"),
            "Refresh the provider list",
        );
    };
    target.enabled = Some(!target.enabled.unwrap_or(true));
    let updated = target.clone();
    if let Err(err) = save_providers(&vault_dir, &providers) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "providers_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    crate::proxy_runtime::refresh_proxy_config(&state);
    Json(updated).into_response()
}

pub async fn handle_delete_provider(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let vault_dir = state.paths.vault_dir();
    let mut providers = match load_all_providers(&vault_dir) {
        Ok(p) => p,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "providers_load_failed",
                err.to_string(),
                "Check ~/.coffer/vault/providers.toml",
            );
        }
    };
    let before = providers.len();
    providers.retain(|p| p.name != name);
    if providers.len() == before {
        return api_error(
            StatusCode::NOT_FOUND,
            "provider_not_found",
            format!("Provider not found: {name}"),
            "Refresh the provider list",
        );
    }
    if let Err(err) = save_providers(&vault_dir, &providers) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "providers_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "provider.delete".to_owned(),
        target: name,
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    crate::proxy_runtime::refresh_proxy_config(&state);
    Json(OkResponse { ok: true }).into_response()
}
