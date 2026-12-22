//! Physical dual-socket router guard (`agent.sock` data plane vs `admin.sock` control plane).

use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use coffer_infra::uds_auth::{PeerIdentity, signed_peer_verification_available};

use crate::DaemonState;
use crate::{api_error, channel_handlers, ops_routes, provider_ext, trace_layer};

/// Agent data-plane router mounted on `run/agent.sock`.
/// Excludes all high-risk admin mutations (secret writes/reveal/export/import, policy changes,
/// approval resolution, MCP/provider/channel/sync admin mutations, daemon shutdown).
pub(crate) fn build_agent_router(state: Arc<DaemonState>) -> Router {
    Router::new()
        .route("/v1/status", get(crate::handle_status))
        .route("/v1/doctor", get(crate::doctor::handle_doctor))
        .route(
            "/v1/secrets/resolve",
            post(crate::secret_ext::handle_resolve_secrets),
        )
        .route("/v1/proxy/token", get(provider_ext::handle_proxy_token))
        .route(
            "/v1/tools",
            get(crate::tool_catalog_handlers::handle_list_tools),
        )
        .route(
            "/v1/tools/search",
            post(crate::tool_catalog_handlers::handle_search_tools),
        )
        .route("/v1/tools/call", post(crate::tool_exec::handle_call_tool))
        .route(
            "/v1/sessions/tool",
            post(crate::tool_catalog_handlers::handle_tool_session),
        )
        .merge(crate::router_groups::mcp_extras_routes())
        .route("/v1/usage", get(ops_routes::handle_usage_query))
        .route("/v1/audit", get(crate::routes::handle_audit))
        .route("/v1/logs/daemon", get(ops_routes::handle_logs_daemon))
        .route("/v1/logs/mcp", get(ops_routes::handle_logs_mcp))
        .route("/v1/events", get(crate::notifications::handle_events))
        .route("/v1/sessions", get(crate::routes::handle_sessions))
        .route(
            "/v1/knowledge/doc",
            get(crate::knowledge_admin::handle_get_knowledge_doc),
        )
        .route(
            "/v1/knowledge/docs",
            get(crate::knowledge_admin::handle_list_docs),
        )
        .route(
            "/v1/knowledge/collections",
            get(crate::kb_routes::handle_collections),
        )
        .route("/v1/knowledge/lint", post(crate::kb_routes::handle_lint))
        .route(
            "/v1/knowledge/search",
            post(crate::kb_routes::handle_search),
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
            "/v1/approvals/{id}/verify",
            post(crate::approval_handlers::handle_verify_approval),
        )
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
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

/// High-risk admin routes requiring signed `Coffer.app` peer attestation in release builds.
pub(crate) fn is_high_risk_admin_route(method: &Method, path: &str) -> bool {
    let is_mutation = !matches!(*method, Method::GET | Method::HEAD);
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    match segments.as_slice() {
        ["v1", "approvals", id, "resolve"] => !id.is_empty(),
        ["v1", "secrets"] => is_mutation,
        ["v1", "secrets", "recover-rotation"] => true,
        ["v1", "secrets", name] => *method == Method::DELETE && !name.is_empty(),
        ["v1", "secrets", name, "reveal"] => !name.is_empty(),
        ["v1", "secrets", name, "bindings", id] => {
            *method == Method::DELETE && !name.is_empty() && !id.is_empty()
        }
        ["v1", "secrets", "key", "export"] | ["v1", "secrets", "key", "import"] => true,
        ["v1", "tools", name, "policy"] | ["v1", "tools", name, "risk"] => !name.is_empty(),
        ["v1", "tools", "group"] => is_mutation,
        ["v1", "tools", "group", group] => *method == Method::DELETE && !group.is_empty(),
        ["v1", "tools", group, "env"] => !group.is_empty(),
        ["v1", "mcp"] => is_mutation,
        ["v1", "mcp", name] => *method == Method::DELETE && !name.is_empty(),
        ["v1", "mcp", name, "toggle"] => !name.is_empty(),
        ["v1", "providers"] => is_mutation,
        ["v1", "providers", "project"] | ["v1", "providers", "deproject"] => true,
        ["v1", "providers", name] => *method == Method::DELETE && !name.is_empty(),
        ["v1", "providers", name, "toggle"] => !name.is_empty(),
        ["v1", "proxy", "token", "rotate"] => true,
        ["v1", "sync", "remote"] => is_mutation,
        ["v1", "sync", "pair", id, "approve"] => !id.is_empty(),
        ["v1", "sync", "rotate-key"] | ["v1", "sync", "join"] | ["v1", "sync", "restore"] => true,
        ["v1", "admin", "shutdown"] => true,
        ["v1", "service", "login"] => is_mutation,
        ["v1", "channels"] => is_mutation,
        ["v1", "channels", uid] => *method == Method::DELETE && !uid.is_empty(),
        [
            "v1",
            "channels",
            uid,
            "toggle" | "pair" | "unpair" | "restart",
        ] => !uid.is_empty(),
        ["v1", "channels", uid, "config"] => is_mutation && !uid.is_empty(),
        _ => false,
    }
}

pub(crate) async fn admin_peer_guard(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    if is_high_risk_admin_route(&method, &path) && signed_peer_required() {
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
                "admin control-plane endpoint requires a signed Coffer.app peer".to_owned(),
                "Use Coffer.app with Touch ID approval",
            );
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::is_high_risk_admin_route;
    use axum::http::Method;

    #[test]
    fn high_risk_admin_routes_cover_mutations_and_allow_data_plane_reads() {
        for (method, path) in [
            (Method::POST, "/v1/approvals/apr-1/resolve"),
            (Method::POST, "/v1/secrets"),
            (Method::DELETE, "/v1/secrets/api-token"),
            (Method::POST, "/v1/secrets/api-token/reveal"),
            (Method::POST, "/v1/secrets/key/export"),
            (Method::POST, "/v1/secrets/key/import"),
            (Method::POST, "/v1/tools/jira:del/policy"),
            (Method::POST, "/v1/mcp"),
            (Method::POST, "/v1/providers"),
            (Method::PUT, "/v1/sync/remote"),
            (Method::POST, "/v1/sync/pair/req-1/approve"),
            (Method::POST, "/v1/sync/rotate-key"),
            (Method::POST, "/v1/admin/shutdown"),
            (Method::POST, "/v1/service/login"),
            (Method::POST, "/v1/channels"),
        ] {
            assert!(
                is_high_risk_admin_route(&method, path),
                "expected high-risk: {method} {path}"
            );
        }
        for (method, path) in [
            (Method::GET, "/v1/status"),
            (Method::GET, "/v1/secrets"),
            (Method::POST, "/v1/tools/search"),
            (Method::POST, "/v1/tools/call"),
            (Method::POST, "/v1/approvals"),
            (Method::GET, "/v1/approvals/apr-1/wait"),
            (Method::POST, "/v1/approvals/apr-1/verify"),
            (Method::POST, "/v1/secrets/resolve"),
            (Method::GET, "/v1/sync/status"),
            (Method::GET, "/v1/service/login"),
            (Method::GET, "/v1/channels"),
        ] {
            assert!(
                !is_high_risk_admin_route(&method, path),
                "expected non-high-risk: {method} {path}"
            );
        }
    }
}
