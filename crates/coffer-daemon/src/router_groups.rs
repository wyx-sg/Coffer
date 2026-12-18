//! Routers for MCP prompts/resources, secret admin and channel config endpoints.

use std::sync::Arc;

use axum::Router;
use axum::routing::{delete, get, patch, post, put};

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
        .route(
            "/v1/agents/global/init",
            post(crate::agents_routes::handle_global_init),
        )
}

pub(crate) fn preferences_routes() -> Router<Arc<DaemonState>> {
    Router::new().route(
        "/v1/preferences",
        get(crate::preferences_routes::handle_get_preferences)
            .put(crate::preferences_routes::handle_update_preferences),
    )
}

pub(crate) fn knowledge_routes() -> Router<Arc<DaemonState>> {
    Router::new()
        .route(
            "/v1/knowledge",
            post(crate::knowledge_admin::handle_save_knowledge_doc)
                .delete(crate::knowledge_admin::handle_delete_knowledge_doc),
        )
        .route(
            "/v1/knowledge/doc",
            get(crate::knowledge_admin::handle_get_knowledge_doc),
        )
        .route(
            "/v1/knowledge/asset",
            get(crate::knowledge_asset::handle_knowledge_asset),
        )
        .route(
            "/v1/knowledge/docs",
            get(crate::knowledge_admin::handle_list_docs),
        )
        .route(
            "/v1/knowledge/new",
            post(crate::knowledge_admin::handle_new_knowledge_doc),
        )
        .route(
            "/v1/knowledge/restore",
            post(crate::knowledge_admin::handle_restore_knowledge_doc),
        )
        .route(
            "/v1/knowledge/collections",
            get(crate::kb_routes::handle_collections)
                .post(crate::knowledge_admin::handle_new_collection),
        )
        .route(
            "/v1/knowledge/migrate-legacy",
            post(crate::knowledge_admin::handle_migrate_legacy),
        )
        .route("/v1/knowledge/lint", post(crate::kb_routes::handle_lint))
        .route(
            "/v1/knowledge/search",
            post(crate::kb_routes::handle_search),
        )
}

pub(crate) fn channel_extra_routes() -> Router<Arc<DaemonState>> {
    Router::new().route(
        "/v1/channels/{uid}/config",
        get(crate::channel_config_handlers::handle_get_channel_config)
            .post(crate::channel_config_handlers::handle_update_channel_config),
    )
}

pub(crate) fn sync_routes() -> Router<Arc<DaemonState>> {
    Router::new()
        .route("/v1/sync/status", get(crate::sync_handlers::handle_status))
        .route("/v1/sync/run", post(crate::sync_handlers::handle_run))
        .route("/v1/sync/pause", post(crate::sync_handlers::handle_pause))
        .route("/v1/sync/resume", post(crate::sync_handlers::handle_resume))
        .route(
            "/v1/sync/history",
            get(crate::sync_admin_handlers::handle_history),
        )
        .route(
            "/v1/sync/history/{sha}",
            get(crate::sync_admin_handlers::handle_history_detail),
        )
        .route(
            "/v1/sync/diff",
            get(crate::sync_admin_handlers::handle_diff),
        )
        .route(
            "/v1/sync/conflicts",
            get(crate::sync_conflict_handlers::handle_conflicts),
        )
        .route(
            "/v1/sync/conflicts/{id}",
            get(crate::sync_conflict_handlers::handle_conflict_detail),
        )
        .route(
            "/v1/sync/conflicts/{id}/resolve",
            post(crate::sync_conflict_handlers::handle_conflict_resolve),
        )
        .route(
            "/v1/sync/conflicts/{id}/export",
            post(crate::sync_conflict_handlers::handle_conflict_export),
        )
        .route(
            "/v1/sync/conflicts/{id}/undo",
            post(crate::sync_conflict_handlers::handle_conflict_undo),
        )
        .route("/v1/sync/holds", get(crate::sync_handlers::handle_holds))
        .route(
            "/v1/sync/holds/{id}/move-to-secret",
            post(crate::sync_handlers::handle_move_secret),
        )
        .route(
            "/v1/sync/holds/{id}/{action}",
            post(crate::sync_handlers::handle_hold_action),
        )
        .route(
            "/v1/sync/machines",
            get(crate::sync_admin_handlers::handle_machines),
        )
        .route(
            "/v1/sync/machines/self",
            patch(crate::sync_admin_handlers::handle_rename_self),
        )
        .route(
            "/v1/sync/machines/{id}/forget",
            post(crate::sync_admin_handlers::handle_forget_machine),
        )
        .route(
            "/v1/sync/remote/check",
            post(crate::sync_admin_handlers::handle_remote_check),
        )
        .route(
            "/v1/sync/remote",
            put(crate::sync_admin_handlers::handle_set_remote)
                .delete(crate::sync_admin_handlers::handle_stop_remote),
        )
        .route(
            "/v1/sync/join/preview",
            post(crate::sync_admin_handlers::handle_join_preview),
        )
        .route(
            "/v1/sync/join",
            post(crate::sync_admin_handlers::handle_join),
        )
        .route(
            "/v1/sync/restore",
            post(crate::sync_admin_handlers::handle_restore),
        )
        .route(
            "/v1/sync/excluded",
            get(crate::sync_handlers::handle_excluded),
        )
        .route(
            "/v1/sync/excluded/allow-large",
            post(crate::sync_config_handlers::handle_allow_large),
        )
        .route(
            "/v1/sync/excluded/keep-local",
            post(crate::sync_config_handlers::handle_keep_local),
        )
        .route("/v1/sync/scan", post(crate::sync_handlers::handle_scan))
        .route(
            "/v1/sync/pair",
            get(crate::sync_pair_handlers::handle_pair_list),
        )
        .route(
            "/v1/sync/pair/request",
            post(crate::sync_pair_handlers::handle_pair_request),
        )
        .route(
            "/v1/sync/pair/consume",
            post(crate::sync_pair_handlers::handle_pair_consume),
        )
        .route(
            "/v1/sync/pair/{id}/approve",
            post(crate::sync_pair_handlers::handle_pair_approve),
        )
        .route(
            "/v1/sync/rotate-key",
            post(crate::sync_pair_handlers::handle_rotate_key),
        )
}
