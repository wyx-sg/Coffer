//! Daemon orchestration for managed proxy config snapshots, provider health
//! probing and background maintenance tasks (all supervised).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axrel_domain::{HealthSource, ProviderHealthRecord, ProviderHealthStatus, merge_health};
use axrel_infra::provider_health::{
    load_health_records, probe_provider_with_proxy_addr, store_health_record,
};
use axrel_infra::providers::{ProviderKind, load_all_providers};
use axrel_infra::proxy::{ProviderAuthMode, ProviderRoute};
use axrel_infra::proxy_supervisor::ProxyRuntimeConfig;
use axrel_infra::proxy_tokens::{ensure_agent_token, load_agent_tokens};

use crate::DaemonState;
use crate::approvals::now_unix;

pub const PROJECTABLE_AGENTS: &[&str] = &["claude", "codex", "opencode"];

pub fn refresh_proxy_config(state: &DaemonState) {
    let entries = match load_all_providers(&state.paths.vault_dir()) {
        Ok(e) => e,
        Err(_) => return,
    };
    let local = state.paths.local_dir();
    let mut tokens: HashMap<String, String> = load_agent_tokens(&local).into_iter().collect();
    for agent in PROJECTABLE_AGENTS {
        if let Ok(token) = ensure_agent_token(&local, agent) {
            tokens.insert((*agent).to_owned(), token);
        }
    }
    let mut routes = HashMap::new();
    for entry in &entries {
        if !entry.enabled.unwrap_or(true) {
            continue;
        }
        if axrel_app::secret_policy::validate_outbound_url(
            &entry.base_url,
            true,
            entry.allow_insecure_http,
            Some(&state.proxy_listen_addr),
        )
        .is_err()
        {
            continue;
        }
        let secret_name = entry
            .secret
            .strip_prefix("secret://")
            .unwrap_or(&entry.secret);
        let target = axrel_app::secret_policy::provider_target(&entry.name, &entry.base_url);
        if !state.bindings.is_bound(secret_name, &target) {
            continue;
        }
        let Ok(bytes) = state.secrets.get(secret_name) else {
            continue;
        };
        let api_key = zeroize::Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned());
        let auth_mode = match entry.kind {
            ProviderKind::Anthropic => ProviderAuthMode::AnthropicApiKey,
            ProviderKind::Openai => ProviderAuthMode::OpenAiBearer,
            ProviderKind::Gemini => ProviderAuthMode::GeminiApiKey,
        };
        routes.insert(
            entry.name.clone(),
            ProviderRoute {
                name: entry.name.clone(),
                upstream_base: entry.base_url.clone(),
                api_key,
                auth_mode,
            },
        );
    }
    state.proxy_manager.update_config(ProxyRuntimeConfig {
        listen_addr: state.proxy_listen_addr.clone(),
        local_tokens: tokens,
        routes,
    });
}

pub async fn cached_health(state: &DaemonState, provider: &str) -> Option<ProviderHealthRecord> {
    load_health_records(&state.db)
        .await
        .into_iter()
        .find(|r| r.provider == provider)
}

pub async fn probe_provider_by_name(
    state: &Arc<DaemonState>,
    name: &str,
) -> Result<ProviderHealthRecord, String> {
    let entries = load_all_providers(&state.paths.vault_dir()).map_err(|e| e.to_string())?;
    let Some(entry) = entries.into_iter().find(|p| p.name == name) else {
        return Err(format!("provider not found: {name}"));
    };
    let now = now_unix();
    let previous = cached_health(state, name).await;
    let secret_name = entry
        .secret
        .strip_prefix("secret://")
        .unwrap_or(&entry.secret);
    let target = axrel_app::secret_policy::provider_target(&entry.name, &entry.base_url);
    let record = if !state.bindings.is_bound(secret_name, &target) {
        let summary = axrel_app::secret_policy::provider_binding_summary(
            &entry.name,
            secret_name,
            &entry.base_url,
            entry.allow_insecure_http,
        );
        let _ = crate::secret_bindings::ensure_binding(state, secret_name, &target, &summary).await;
        merge_health(
            name,
            previous.as_ref(),
            ProviderHealthStatus::PendingApproval,
            now,
            HealthSource::Check,
            None,
            "secret destination binding not approved for provider",
        )
    } else {
        match state.secrets.get(secret_name) {
            Ok(bytes) => {
                let api_key = zeroize::Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned());
                let outcome = probe_provider_with_proxy_addr(
                    &entry,
                    &api_key,
                    Some(&state.proxy_listen_addr),
                )
                .await;
                merge_health(
                    name,
                    previous.as_ref(),
                    outcome.status,
                    now,
                    HealthSource::Check,
                    outcome.latency_ms,
                    &outcome.message,
                )
            }
            Err(err) => merge_health(
                name,
                previous.as_ref(),
                ProviderHealthStatus::Unreachable,
                now,
                HealthSource::Check,
                None,
                &format!("secret resolution failed: {err}"),
            ),
        }
    };
    store_health_record(&state.db, &record).await;
    Ok(record)
}

pub fn spawn_background_tasks(state: &Arc<DaemonState>) {
    let kb_index = Arc::clone(&state.kb_index);
    let kb_dir = state.paths.knowledge_dir();
    state.supervisor.spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            let _ = kb_index.sync(&kb_dir);
        })
        .await;
    });
    refresh_proxy_config(state);
    state.proxy_manager.start();

    let health_secs = std::env::var("AXREL_HEALTH_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1800);
    if health_secs > 0 {
        let state_clone = Arc::clone(state);
        state.supervisor.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(health_secs.max(1)));
            loop {
                interval.tick().await;
                let names: Vec<String> = load_all_providers(&state_clone.paths.vault_dir())
                    .map(|list| list.into_iter().map(|p| p.name).collect())
                    .unwrap_or_default();
                for name in names {
                    let _ = probe_provider_by_name(&state_clone, &name).await;
                }
            }
        });
    }

    let backup_initial_secs = std::env::var("AXREL_BACKUP_INITIAL_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60);
    let backup_state = Arc::clone(state);
    state
        .supervisor
        .spawn_cooperative(move |mut shutdown_rx| async move {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        return;
                    }
                }
                () = tokio::time::sleep(Duration::from_secs(backup_initial_secs)) => {}
            }
            loop {
                if *shutdown_rx.borrow() {
                    break;
                }
                let db_path = backup_state.paths.runs_db();
                let backup_dir = backup_state.paths.home().join("backups");
                let logs_dir = backup_state.paths.home().join("logs");
                let _ = tokio::task::spawn_blocking(move || {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
                        .unwrap_or(0);
                    let today = now / 86_400;
                    let already_backed_up = axrel_infra::sqlite_backup::list_backups(&backup_dir)
                        .first()
                        .is_some_and(|latest| latest.created_at / 86_400 == today);
                    if db_path.exists() && !already_backed_up {
                        let _ = axrel_infra::sqlite_backup::backup_runs_db(&db_path, &backup_dir);
                    }
                    axrel_infra::sqlite_backup::prune_log_dir(&logs_dir);
                })
                .await;
                let retention_cutoff = now_unix().saturating_sub(90 * 86_400);
                let _ = backup_state.db.prune_older_than(retention_cutoff).await;
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    () = tokio::time::sleep(Duration::from_secs(86_400)) => {}
                }
            }
        });

    let reclaim_secs = std::env::var("AXREL_MCP_RECLAIM_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60);
    if reclaim_secs > 0 {
        let state_clone = Arc::clone(state);
        state.supervisor.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(reclaim_secs.max(1)));
            loop {
                interval.tick().await;
                let _ = state_clone.mcp_stdio_pool.reclaim_idle().await;
                let _ = state_clone.mcp_http_pool.reclaim_idle().await;
                let outputs_dir = state_clone.paths.tool_outputs_dir();
                let ttl = axrel_infra::tool_output::configured_output_ttl();
                let _ = tokio::task::spawn_blocking(move || {
                    axrel_infra::tool_output::cleanup_expired_tool_outputs(&outputs_dir, ttl)
                })
                .await;
            }
        });
    }
    crate::wake_watch::spawn(state);
}
