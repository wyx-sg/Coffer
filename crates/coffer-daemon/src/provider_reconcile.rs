//! Provider binding reconciliation across the C3 agents sync/unsync lifecycle.

use std::collections::BTreeMap;
use std::sync::Arc;

use coffer_app::provider_projector::{
    AgentProviderBinding, ProjectionFailure, ProviderProjectionSource, ProviderProjector,
};
use coffer_infra::agent_manifest::default_coffer_bin;
use coffer_infra::providers::load_all_providers;
use coffer_infra::proxy_tokens::{default_listen_addr, ensure_agent_token};

use crate::DaemonState;
use crate::provider_ext::{bindings_path, load_bindings_file, save_bindings_file};
use crate::proxy_runtime::{PROJECTABLE_AGENTS, refresh_proxy_config};

fn reconcile_one(
    state: &Arc<DaemonState>,
    agent_id: &str,
    binding: &AgentProviderBinding,
) -> Result<coffer_app::provider_projector::ProjectionOutcome, ProjectionFailure> {
    let entries = load_all_providers(&state.paths.vault_dir())
        .map_err(|e| ProjectionFailure::Io(e.to_string()))?;
    let provider = entries
        .iter()
        .find(|p| p.name == binding.provider)
        .ok_or_else(|| ProjectionFailure::InvalidConfig {
            path: "providers.toml".to_owned(),
            message: format!("provider not found: {}", binding.provider),
        })?;
    refresh_proxy_config(state);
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
        coffer_bin: default_coffer_bin(),
        opencode_token_file: None,
        opencode_token: token.filter(|_| agent_id == "opencode"),
        last_models: BTreeMap::new(),
    };
    state.projector.reconcile(agent_id, binding, &source)
}

/// Reconcile every agent provider binding stored in `local/agent-providers.json`.
pub fn reconcile_bound_agents(state: &Arc<DaemonState>) -> Result<(), String> {
    let store = load_bindings_file(&bindings_path(state));
    let mut errors = Vec::new();
    for (agent_id, binding) in &store.agents {
        if let Err(err) = reconcile_one(state, agent_id, binding) {
            errors.push(format!("{agent_id}: {err}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Reverse provider projection for one agent (or all supported hosts).
pub fn deproject_bound_agents(
    state: &Arc<DaemonState>,
    agent_id: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    match agent_id {
        Some(id) => {
            if PROJECTABLE_AGENTS.contains(&id) {
                let outcome = state.projector.remove(id).map_err(|e| e.to_string())?;
                files.extend(outcome.files);
            }
        }
        None => {
            for outcome in state.projector.deproject_all().map_err(|e| e.to_string())? {
                files.extend(outcome.files);
            }
        }
    }
    let path = bindings_path(state);
    let mut store = load_bindings_file(&path);
    match agent_id {
        Some(id) => {
            store.agents.remove(id);
        }
        None => store.agents.clear(),
    }
    let _ = save_bindings_file(&path, &store);
    Ok(files)
}
