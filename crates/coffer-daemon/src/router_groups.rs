//! Routers for MCP prompts/resources, secret admin and channel config endpoints.

use std::sync::Arc;

use axum::Router;
use axum::routing::{delete, get, post};

use crate::DaemonState;

pub(crate) fn mcp_extras_routes() -> Router<Arc<DaemonState>> {
    Router::new()
        .route(
            "/v1/mcp/{name}/prompts",
            get(crate::mcp_extras::handle_list_prompts),
        )
        .route(
            "/v1/mcp/{name}/prompts/get",
            post(crate::mcp_extras::handle_get_prompt),
        )
        .route(
            "/v1/mcp/{name}/resources",
            get(crate::mcp_extras::handle_list_resources),
        )
        .route(
            "/v1/mcp/{name}/resources/read",
            post(crate::mcp_extras::handle_read_resource),
        )
}

pub(crate) fn secret_extra_routes() -> Router<Arc<DaemonState>> {
    Router::new()
        .route(
            "/v1/secrets/{name}/usage",
            get(crate::secret_admin::handle_secret_usage),
        )
        .route(
            "/v1/secrets/{name}/bindings/{binding_id}",
            delete(crate::secret_admin::handle_revoke_secret_binding),
        )
        .route(
            "/v1/secrets/{name}/reveal",
            post(crate::secret_admin::handle_reveal_secret),
        )
}

pub(crate) fn agent_extra_routes() -> Router<Arc<DaemonState>> {
    Router::new()
        .route(
            "/v1/agents/{agent}/mcp/own",
            get(crate::agent_mcp_adopt::handle_own_mcp),
        )
        .route(
            "/v1/agents/{agent}/mcp/adopt",
            post(crate::agent_mcp_adopt::handle_adopt_mcp),
        )
}

pub(crate) fn channel_extra_routes() -> Router<Arc<DaemonState>> {
    Router::new().route(
        "/v1/channels/{uid}/config",
        get(crate::channel_config_handlers::handle_get_channel_config)
            .post(crate::channel_config_handlers::handle_update_channel_config),
    )
}
