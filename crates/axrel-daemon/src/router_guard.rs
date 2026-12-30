//! Physical dual-socket router guard (`agent.sock` data plane vs `admin.sock` control plane).

use std::sync::Arc;

use axrel_infra::uds_auth::{PeerIdentity, signed_peer_verification_available};
use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};

use crate::DaemonState;
use crate::{api_error, channel_handlers, ops_routes, provider_ext, trace_layer};

/// Connection-level isolation marker attached to requests arriving on `group.sock`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GroupSocketContext {
    pub group_turn: bool,
}

async fn mark_group_socket(mut req: Request, next: Next) -> Response {
    req.extensions_mut()
        .insert(GroupSocketContext { group_turn: true });
    next.run(req).await
}

/// Group-turn restricted data-plane router mounted on `run/group.sock`.
/// Enforces group-turn context at the connection layer regardless of caller headers,
/// and physically excludes `/v1/secrets/resolve`, `/v1/proxy/token`, `/v1/sessions`,
/// `/v1/audit`, `/v1/logs/*`, `/v1/usage`, `/v1/events`, and approval creation.
pub(crate) fn build_group_router(state: Arc<DaemonState>) -> Router {
    Router::new()
        .route("/v1/status", get(crate::handle_status))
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
        .layer(middleware::from_fn(mark_group_socket))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            trace_layer::trace_middleware,
        ))
        .with_state(state)
}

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
    std::env::var("AXREL_REQUIRE_SIGNED_PEER").ok().as_deref() == Some("1")
}

/// Default-deny admin control-plane guard: in signed release builds, ANY non-GET/HEAD
/// request on `admin.sock` requires a signed `Axrel.app` peer.
/// Read-only `GET`/`HEAD` control-plane listings and diagnostics remain accessible to
/// the zero-Keychain `axrel` CLI.
pub(crate) fn is_high_risk_admin_route(method: &Method, _path: &str) -> bool {
    !matches!(*method, Method::GET | Method::HEAD)
}

fn pct_decode_query_part(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let Some(slice) = bytes.get(i + 1..i + 3)
            && let Ok(hex) = std::str::from_utf8(slice)
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(if b == b'+' { b' ' } else { b });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn is_active_refresh_probe(method: &Method, path: &str, query: Option<&str>) -> bool {
    *method == Method::GET
        && path.starts_with("/v1/providers/")
        && path.ends_with("/health")
        && query.is_some_and(|q| {
            q.split('&').any(|pair| {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                let key = pct_decode_query_part(k);
                let val = pct_decode_query_part(v);
                key.eq_ignore_ascii_case("refresh")
                    && (val.eq_ignore_ascii_case("true") || val == "1")
            })
        })
}

pub(crate) async fn admin_peer_guard(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let is_active_refresh = is_active_refresh_probe(&method, &path, req.uri().query());
    if (is_high_risk_admin_route(&method, &path) || is_active_refresh) && signed_peer_required() {
        if !signed_peer_verification_available() {
            return api_error(
                StatusCode::FORBIDDEN,
                "peer_not_authorized",
                "signed peer verification is not available in this build".to_owned(),
                "Use a signed Axrel.app build compiled with AXREL_TEAM_ID",
            );
        }
        let peer = req
            .extensions()
            .get::<ConnectInfo<PeerIdentity>>()
            .map(|info| info.0.clone());
        if !peer.is_some_and(|p| p.is_signed_axrel_app) {
            return api_error(
                StatusCode::FORBIDDEN,
                "peer_not_authorized",
                "admin control-plane endpoint requires a signed Axrel.app peer".to_owned(),
                "Use Axrel.app with Touch ID approval",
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
    fn default_deny_blocks_all_admin_mutations_and_allows_reads() {
        for (method, path) in [
            (Method::POST, "/v1/approvals/apr-1/resolve"),
            (Method::POST, "/v1/secrets"),
            (Method::DELETE, "/v1/secrets/api-token"),
            (Method::POST, "/v1/secrets/api-token/reveal"),
            (Method::POST, "/v1/secrets/key/export"),
            (Method::POST, "/v1/secrets/key/import"),
            (Method::POST, "/v1/secrets/recover-rotation"),
            (Method::POST, "/v1/tools/jira:del/policy"),
            (Method::POST, "/v1/mcp"),
            (Method::POST, "/v1/providers"),
            (Method::PUT, "/v1/sync/remote"),
            (Method::POST, "/v1/sync/pair/req-1/approve"),
            (Method::POST, "/v1/sync/pair/consume"),
            (Method::POST, "/v1/sync/pause"),
            (Method::POST, "/v1/sync/holds/h1/apply"),
            (Method::POST, "/v1/sync/conflicts/c1/resolve"),
            (Method::PATCH, "/v1/sync/machines/self"),
            (Method::POST, "/v1/sync/rotate-key"),
            (Method::POST, "/v1/skills/adopt"),
            (Method::POST, "/v1/agents/sync"),
            (Method::POST, "/v1/knowledge/new"),
            (Method::PUT, "/v1/preferences"),
            (Method::POST, "/v1/config/experiments/x"),
            (Method::POST, "/v1/db/backup"),
            (Method::POST, "/v1/os/open-file"),
            (Method::POST, "/v1/notifications/system"),
            (Method::POST, "/v1/admin/shutdown"),
            (Method::POST, "/v1/service/login"),
            (Method::POST, "/v1/channels"),
        ] {
            assert!(
                is_high_risk_admin_route(&method, path),
                "expected default-deny: {method} {path}"
            );
        }
        for (method, path) in [
            (Method::GET, "/v1/status"),
            (Method::GET, "/v1/doctor"),
            (Method::GET, "/v1/secrets"),
            (Method::GET, "/v1/tools"),
            (Method::GET, "/v1/mcp"),
            (Method::GET, "/v1/providers"),
            (Method::GET, "/v1/sync/status"),
            (Method::GET, "/v1/service/login"),
            (Method::GET, "/v1/channels"),
            (Method::HEAD, "/v1/status"),
        ] {
            assert!(
                !is_high_risk_admin_route(&method, path),
                "expected read-only allowed: {method} {path}"
            );
        }

        // Percent-encoded active refresh probes must be caught by admin_peer_guard.
        for q in [
            "refresh=true",
            "refresh=1",
            "refresh=%74rue",
            "%72efresh=true",
            "foo=1&refresh=TRUE",
        ] {
            assert!(
                super::is_active_refresh_probe(
                    &Method::GET,
                    "/v1/providers/openai/health",
                    Some(q)
                ),
                "expected active refresh detection for ?{q}"
            );
        }
        assert!(!super::is_active_refresh_probe(
            &Method::GET,
            "/v1/providers/openai/health",
            Some("refresh=false")
        ));
        assert!(!super::is_active_refresh_probe(
            &Method::GET,
            "/v1/providers/openai/health",
            None
        ));
    }
}
