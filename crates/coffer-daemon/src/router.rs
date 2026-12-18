//! Control-plane Axum router (UDS + dev TCP) with signed-peer guard for sensitive endpoints.

use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, post};
use coffer_infra::uds_auth::{PeerIdentity, signed_peer_verification_available};

use crate::DaemonState;
use crate::{api_error, channel_handlers, mcp_providers, ops_routes, provider_ext, trace_layer};

pub(crate) fn build_router(state: Arc<DaemonState>) -> Router {
    Router::new()
        .route("/v1/status", get(crate::handle_status))
        .route("/v1/doctor", get(crate::doctor::handle_doctor))
        .route(
            "/v1/secrets",
            get(crate::handle_list_secrets).post(crate::handle_set_secret),
        )
        .route(
            "/v1/secrets/details",
            get(mcp_providers::handle_secret_details),
        )
        .route(
            "/v1/secrets/{name}",
            get(crate::secret_admin::handle_get_secret).delete(crate::handle_delete_secret),
        )
        .merge(crate::router_groups::secret_extra_routes())
        .route(
            "/v1/secrets/resolve",
            post(crate::secret_ext::handle_resolve_secrets),
        )
        .route(
            "/v1/secrets/key/fingerprint",
            get(crate::secret_ext::handle_key_fingerprint),
        )
        .route(
            "/v1/secrets/key/export",
            post(crate::secret_ext::handle_key_export),
        )
        .route(
            "/v1/secrets/key/preview",
            post(crate::secret_ext::handle_key_preview),
        )
        .route(
            "/v1/secrets/key/import",
            post(crate::secret_ext::handle_key_import),
        )
        .route(
            "/v1/mcp",
            get(mcp_providers::handle_list_mcp).post(mcp_providers::handle_upsert_mcp),
        )
        .route("/v1/mcp/{name}", delete(mcp_providers::handle_delete_mcp))
        .route(
            "/v1/mcp/{name}/toggle",
            post(mcp_providers::handle_toggle_mcp),
        )
        .route(
            "/v1/mcp/{name}/refresh",
            post(crate::tool_catalog_handlers::handle_refresh_mcp),
        )
        .merge(crate::router_groups::mcp_extras_routes())
        .route(
            "/v1/providers",
            get(crate::providers::handle_list_providers)
                .post(crate::providers::handle_upsert_provider),
        )
        .route(
            "/v1/providers/health",
            get(provider_ext::handle_list_health),
        )
        .route(
            "/v1/providers/project",
            post(provider_ext::handle_project_provider),
        )
        .route(
            "/v1/providers/deproject",
            post(provider_ext::handle_deproject_provider),
        )
        .route(
            "/v1/providers/bindings",
            get(provider_ext::handle_list_bindings),
        )
        .route(
            "/v1/providers/{name}",
            delete(crate::providers::handle_delete_provider),
        )
        .route(
            "/v1/providers/{name}/toggle",
            post(crate::providers::handle_toggle_provider),
        )
        .route(
            "/v1/providers/{name}/health",
            get(provider_ext::handle_get_health).post(provider_ext::handle_probe_health),
        )
        .route("/v1/proxy/token", get(provider_ext::handle_proxy_token))
        .route(
            "/v1/proxy/token/rotate",
            post(provider_ext::handle_rotate_proxy_token),
        )
        .route(
            "/v1/tools",
            get(crate::tool_catalog_handlers::handle_list_tools),
        )
        .route(
            "/v1/tools/group",
            post(crate::tools::handle_create_tool_group),
        )
        .route(
            "/v1/tools/group/{group}",
            get(mcp_providers::handle_get_tool_group)
                .delete(mcp_providers::handle_delete_tool_group),
        )
        .route(
            "/v1/tools/search",
            post(crate::tool_catalog_handlers::handle_search_tools),
        )
        .route("/v1/tools/call", post(crate::tool_exec::handle_call_tool))
        .route(
            "/v1/tools/policy",
            get(crate::tool_policy_handlers::handle_get_tool_policy),
        )
        .route(
            "/v1/tools/{name}/policy",
            post(crate::tool_policy_handlers::handle_update_tool_policy),
        )
        .route(
            "/v1/tools/{name}/risk",
            post(crate::tool_policy_handlers::handle_update_tool_policy),
        )
        .route(
            "/v1/tools/{group}/env",
            post(crate::tools::handle_switch_env),
        )
        .route(
            "/v1/sessions/tool",
            post(crate::tool_catalog_handlers::handle_tool_session),
        )
        .route("/v1/usage", get(ops_routes::handle_usage_query))
        .route("/v1/audit", get(crate::routes::handle_audit))
        .route("/v1/logs/daemon", get(ops_routes::handle_logs_daemon))
        .route("/v1/logs/mcp", get(ops_routes::handle_logs_mcp))
        .route("/v1/events", get(crate::notifications::handle_events))
        .route(
            "/v1/notifications/system",
            post(crate::notifications::handle_system_notification),
        )
        .route(
            "/v1/config/experiments",
            get(ops_routes::handle_list_experiments),
        )
        .route(
            "/v1/config/experiments/{key}",
            post(ops_routes::handle_update_experiment),
        )
        .route(
            "/v1/service/login",
            get(ops_routes::handle_service_login_status)
                .post(ops_routes::handle_service_login_update),
        )
        .route("/v1/os/open-file", post(ops_routes::handle_os_open_file))
        .route("/v1/db/status", get(ops_routes::handle_db_status))
        .route("/v1/db/backup", post(ops_routes::handle_db_backup))
        .route(
            "/v1/admin/shutdown",
            post(ops_routes::handle_admin_shutdown),
        )
        .route("/v1/sessions", get(crate::routes::handle_sessions))
        .route("/v1/agents", get(crate::agents_routes::handle_status))
        .route("/v1/agents/sync", post(crate::agents_routes::handle_sync))
        .route(
            "/v1/agents/unsync",
            post(crate::agents_routes::handle_unsync),
        )
        .route(
            "/v1/agents/global",
            get(crate::agents_routes::handle_global_status),
        )
        .route(
            "/v1/agents/{id}/toggle",
            post(crate::agents_routes::handle_toggle),
        )
        .route("/v1/skills", get(crate::skills_routes::handle_list_skills))
        .route(
            "/v1/skills/import",
            post(crate::skills_routes::handle_import_skill),
        )
        .route(
            "/v1/skills/import/stage",
            post(crate::skills_routes::handle_stage_import),
        )
        .route(
            "/v1/skills/import/confirm",
            post(crate::skills_routes::handle_confirm_import),
        )
        .route(
            "/v1/skills/unmanaged",
            get(crate::skills_routes::handle_unmanaged_skills),
        )
        .route(
            "/v1/skills/adopt",
            post(crate::skills_routes::handle_adopt_skill),
        )
        .route(
            "/v1/skills/check",
            get(crate::skills_routes::handle_check_all),
        )
        .route("/v1/skills/drift", get(crate::skills_routes::handle_drift))
        .route(
            "/v1/skills/drift/repair",
            post(crate::skills_routes::handle_drift_repair),
        )
        .route(
            "/v1/skills/{name}/toggle",
            post(crate::skills_routes::handle_toggle_skill),
        )
        .route(
            "/v1/skills/{name}/check",
            get(crate::skills_routes::handle_check_one),
        )
        .route(
            "/v1/skills/{name}/history",
            get(crate::skills_routes::handle_skill_history),
        )
        .route(
            "/v1/skills/{name}/rollback",
            post(crate::skills_routes::handle_skill_rollback),
        )
        .route(
            "/v1/skills/{name}",
            get(crate::vault_content::handle_get_skill)
                .delete(crate::vault_content::handle_delete_skill),
        )
        .route(
            "/v1/channels",
            get(channel_handlers::handle_list_channels)
                .post(channel_handlers::handle_upsert_channel),
        )
        .route(
            "/v1/channels/notify",
            post(channel_handlers::handle_channel_notify),
        )
        .route(
            "/v1/channels/read-thread",
            post(channel_handlers::handle_channel_read_thread),
        )
        .route(
            "/v1/channels/{uid}",
            delete(channel_handlers::handle_remove_channel),
        )
        .merge(crate::router_groups::channel_extra_routes())
        .merge(crate::router_groups::agent_extra_routes())
        .merge(crate::router_groups::knowledge_routes())
        .merge(crate::router_groups::preferences_routes())
        .merge(crate::router_groups::sync_routes())
        .route(
            "/v1/channels/{uid}/status",
            get(channel_handlers::handle_channel_status),
        )
        .route(
            "/v1/channels/{uid}/toggle",
            post(channel_handlers::handle_toggle_channel),
        )
        .route(
            "/v1/channels/{uid}/pair",
            post(channel_handlers::handle_issue_pairing),
        )
        .route(
            "/v1/channels/{uid}/unpair",
            post(channel_handlers::handle_unpair),
        )
        .route(
            "/v1/channels/{uid}/restart",
            post(channel_handlers::handle_restart_channel),
        )
        .route(
            "/v1/approvals",
            get(crate::approval_handlers::handle_list_approvals)
                .post(crate::approval_handlers::handle_create_approval),
        )
        .route(
            "/v1/approvals/{id}",
            get(crate::approval_handlers::handle_get_approval),
        )
        .route(
            "/v1/approvals/{id}/wait",
            get(crate::approval_handlers::handle_wait_approval),
        )
        .route(
            "/v1/approvals/{id}/resolve",
            post(crate::approval_handlers::handle_resolve_approval),
        )
        .route(
            "/v1/approvals/{id}/verify",
            post(crate::approval_handlers::handle_verify_approval),
        )
        .layer(middleware::from_fn(sensitive_peer_guard))
        .layer(middleware::from_fn_with_state(
            std::sync::Arc::clone(&state),
            trace_layer::trace_middleware,
        ))
        .with_state(state)
}

fn signed_peer_required() -> bool {
    let debug_or_e2e = cfg!(any(debug_assertions, feature = "e2e"));
    if !debug_or_e2e {
        return true;
    }
    std::env::var("COFFER_REQUIRE_SIGNED_PEER").ok().as_deref() == Some("1")
}

pub(crate) fn is_sensitive_path(path: &str) -> bool {
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    match segments.as_slice() {
        ["v1", "approvals", id, "resolve"] => !id.is_empty(),
        ["v1", "secrets", name, "reveal"] => !name.is_empty(),
        ["v1", "secrets", "key", "export"] | ["v1", "secrets", "key", "import"] => true,
        ["v1", "sync", "pair", id, "approve"] => !id.is_empty(),
        ["v1", "sync", "rotate-key"] => true,
        _ => false,
    }
}

async fn sensitive_peer_guard(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    if is_sensitive_path(&path) && signed_peer_required() {
        if !signed_peer_verification_available() {
            return api_error(
                StatusCode::FORBIDDEN,
                "peer_not_authorized",
                "signed peer verification is not available in this build".to_owned(),
                "Use a signed Coffer.app build compiled with COFFER_TEAM_ID",
            );
        }
        let peer = req
            .extensions()
            .get::<ConnectInfo<PeerIdentity>>()
            .map(|info| info.0.clone());
        if !peer.is_some_and(|p| p.is_signed_coffer_app) {
            return api_error(
                StatusCode::FORBIDDEN,
                "peer_not_authorized",
                "sensitive endpoint requires a signed Coffer.app peer".to_owned(),
                "Use Coffer.app with Touch ID approval",
            );
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::is_sensitive_path;

    #[test]
    fn sensitive_paths_cover_approval_secret_and_sync_key_routes() {
        for path in [
            "/v1/approvals/apr-1/resolve",
            "/v1/secrets/key/export",
            "/v1/secrets/key/import",
            "/v1/secrets/api-token/reveal",
            "/v1/sync/pair/req-1/approve",
            "/v1/sync/rotate-key",
        ] {
            assert!(is_sensitive_path(path), "expected sensitive: {path}");
        }
        for path in [
            "/v1/approvals",
            "/v1/approvals/apr-1/wait",
            "/v1/approvals/apr-1/verify",
            "/v1/secrets",
            "/v1/secrets/resolve",
            "/v1/sync/status",
            "/v1/sync/pair/request",
            "/v1/sync/pair/consume",
            "/v1/approvals//resolve",
        ] {
            assert!(!is_sensitive_path(path), "expected non-sensitive: {path}");
        }
    }
}
