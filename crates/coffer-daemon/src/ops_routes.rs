//! Operational HTTP handlers: daemon/MCP logs, experiments, LaunchAgent login item,
//! OS file handoff, usage by task, DB backup and shutdown.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::trace::{sanitize_task_id, sanitize_trace_id};
use coffer_infra::experiments;
use coffer_infra::logging::{parse_since, read_daemon_log};
use coffer_infra::os_open;
use coffer_infra::reconciler;
use coffer_ipc::{
    ExperimentUpdateRequest, McpInvocationListResponse, OkResponse, OsOpenRequest,
    ServiceStatusResponse,
};
use serde::Deserialize;
use serde_json::json;

use crate::notifications::now_epoch;
use crate::{DaemonState, api_error};

#[derive(Deserialize)]
pub struct LogQuery {
    pub level: Option<String>,
    pub trace: Option<String>,
    pub trace_id: Option<String>,
    pub limit: Option<i64>,
    pub since: Option<String>,
    pub server: Option<String>,
}

fn resolve_since(raw: Option<&str>) -> Result<Option<i64>, String> {
    match raw {
        Some(value) if !value.trim().is_empty() => parse_since(value, now_epoch()).map(Some),
        _ => Ok(None),
    }
}

fn invalid_since(err: String) -> Response {
    let next = "Use a relative window like `24h` or RFC3339";
    api_error(StatusCode::BAD_REQUEST, "invalid_since", err, next)
}

fn internal(code: &'static str, err: impl Into<String>, next: &str) -> Response {
    api_error(StatusCode::INTERNAL_SERVER_ERROR, code, err.into(), next)
}

fn trace_filter(q: &LogQuery) -> Option<String> {
    q.trace
        .as_deref()
        .or(q.trace_id.as_deref())
        .map(|raw| sanitize_trace_id(Some(raw), 0))
        .filter(|v| v != "0000000000000000")
}

pub async fn handle_logs_daemon(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LogQuery>,
) -> Response {
    let since = match resolve_since(q.since.as_deref()) {
        Ok(v) => v,
        Err(err) => return invalid_since(err),
    };
    let limit = q.limit.unwrap_or(30).clamp(1, 500);
    let trace = trace_filter(&q);
    let paths = state.paths.clone();
    let level = q.level.clone();
    let result = tokio::task::spawn_blocking(move || {
        read_daemon_log(
            &paths,
            level.as_deref(),
            trace.as_deref(),
            usize::try_from(limit).unwrap_or(30),
            since,
        )
    })
    .await;
    match result {
        Ok(resp) => Json(resp).into_response(),
        Err(err) => internal(
            "daemon_log_read_failed",
            err.to_string(),
            "Retry reading the daemon log",
        ),
    }
}

pub async fn handle_logs_mcp(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LogQuery>,
) -> Response {
    let since = match resolve_since(q.since.as_deref()) {
        Ok(v) => v,
        Err(err) => return invalid_since(err),
    };
    let limit = q.limit.unwrap_or(30).clamp(1, 500);
    let trace = trace_filter(&q);
    let server = q.server.clone().filter(|s| !s.trim().is_empty());
    match state
        .db
        .list_mcp_invocations(limit, trace, since, server)
        .await
    {
        Ok(entries) => Json(McpInvocationListResponse { entries }).into_response(),
        Err(err) => internal(
            "mcp_log_query_failed",
            err.to_string(),
            "Run `coffer doctor --json` for diagnostics",
        ),
    }
}

pub async fn handle_list_experiments(State(state): State<Arc<DaemonState>>) -> Response {
    let list = experiments::list_experiments(&state.paths.local_dir());
    Json(list).into_response()
}

pub async fn handle_update_experiment(
    State(state): State<Arc<DaemonState>>,
    Path(key): Path<String>,
    Json(req): Json<ExperimentUpdateRequest>,
) -> Response {
    match experiments::set_experiment(&state.paths.local_dir(), &key, req.enabled) {
        Ok(item) => {
            let _ = state.db.record_audit(coffer_infra::sqlite::AuditRecord {
                actor: "uds".to_owned(),
                action: "experiment.update".to_owned(),
                target: key,
                outcome: "ok".to_owned(),
                detail: format!("{item:?}"),
            });
            Json(item).into_response()
        }
        Err(experiments::ExperimentError::Unknown(key)) => api_error(
            StatusCode::BAD_REQUEST,
            "unknown_experiment",
            format!("unknown experiment: {key}"),
            "Run `coffer config experiment list` to see registered flags",
        ),
        Err(err) => internal(
            "experiment_write_failed",
            err.to_string(),
            "Check permissions on ~/.coffer/local/experiments.toml",
        ),
    }
}

pub async fn handle_service_login_status(State(state): State<Arc<DaemonState>>) -> Response {
    let home = reconciler::user_home_dir();
    let paths = state.paths.clone();
    let result =
        tokio::task::spawn_blocking(move || coffer_infra::launch_agent::status(&paths, &home))
            .await;
    match result {
        Ok(status) => Json(status).into_response(),
        Err(err) => internal(
            "service_login_status_failed",
            err.to_string(),
            "Retry checking the LoginAgent status",
        ),
    }
}

#[derive(Deserialize)]
pub struct ServiceLoginRequest {
    pub enabled: bool,
}

pub async fn handle_service_login_update(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ServiceLoginRequest>,
) -> Response {
    let home = reconciler::user_home_dir();
    let paths = state.paths.clone();
    let outcome = tokio::task::spawn_blocking(move || -> Result<ServiceStatusResponse, String> {
        if req.enabled {
            coffer_infra::launch_agent::install(&paths, &home, None).map(|_| ())?;
        } else {
            coffer_infra::launch_agent::uninstall(&paths, &home).map(|_| ())?;
        }
        Ok(coffer_infra::launch_agent::status(&paths, &home))
    })
    .await;
    let next = "Check permissions on ~/Library/LaunchAgents";
    match outcome {
        Ok(Ok(status)) => Json(status).into_response(),
        Ok(Err(err)) => internal("service_login_failed", err, next),
        Err(err) => internal("service_login_failed", err.to_string(), next),
    }
}

pub async fn handle_os_open_file(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<OsOpenRequest>,
) -> Response {
    let candidate = if let Some(rel) = req.vault_rel.as_deref().filter(|v| !v.trim().is_empty()) {
        let Some(safe) = coffer_infra::kb_mutations::sanitize_vault_relative(rel) else {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_vault_rel",
                "vault_rel contains an unsafe path segment".to_owned(),
                "Use a relative path like `knowledge/team/doc.md`",
            );
        };
        state.paths.vault_dir().join(safe)
    } else {
        let raw = req.path.trim();
        if raw.is_empty() || raw.contains("..") {
            return api_error(
                StatusCode::BAD_REQUEST,
                "path_outside_vault",
                "path must be a file inside the vault".to_owned(),
                "Only files under ~/.coffer/vault/ can be opened",
            );
        }
        std::path::PathBuf::from(raw)
    };
    let Ok(canonical_vault) = state.paths.vault_dir().canonicalize() else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "path_outside_vault",
            "vault directory is unavailable".to_owned(),
            "Check ~/.coffer/vault permissions",
        );
    };
    let Ok(canonical_path) = candidate.canonicalize() else {
        return api_error(
            StatusCode::NOT_FOUND,
            "path_not_found",
            format!("path not found: {}", candidate.display()),
            "Refresh the list and retry",
        );
    };
    if !canonical_path.starts_with(&canonical_vault) {
        return api_error(
            StatusCode::FORBIDDEN,
            "path_outside_vault",
            "path is outside the vault".to_owned(),
            "Only files under ~/.coffer/vault/ can be opened",
        );
    }
    if let Err((code, message)) =
        os_open::check_vault_target(&canonical_vault, &canonical_path, req.reveal)
    {
        return api_error(
            StatusCode::FORBIDDEN,
            code,
            message,
            "Only non-secret vault documents can be opened",
        );
    }
    let requested_editor = req
        .editor
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("preferred"));
    let editor_value = if req.reveal {
        None
    } else if let Some(editor) = requested_editor {
        Some(editor.to_owned())
    } else {
        Some(coffer_infra::preferences::read_preferences(&state.paths.local_dir()).editor)
    };
    if let Err(err) = os_open::open_path_with_options(
        &canonical_path,
        req.reveal,
        editor_value.as_deref(),
        req.line,
    ) {
        return internal("os_open_failed", err, "Open the file manually from Finder");
    }
    Json(OkResponse { ok: true }).into_response()
}

pub async fn handle_admin_shutdown(State(state): State<Arc<DaemonState>>) -> Response {
    state.request_shutdown();
    Json(OkResponse { ok: true }).into_response()
}

#[derive(Deserialize)]
pub struct UsageQuery {
    pub by_task: Option<String>,
    pub task_id: Option<String>,
    pub task: Option<String>,
    pub since: Option<String>,
    pub window: Option<String>,
}

pub async fn handle_usage_query(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<UsageQuery>,
) -> Response {
    let by_task = q
        .by_task
        .as_deref()
        .is_some_and(|v| matches!(v, "true" | "1" | "yes"));
    if !by_task {
        let since = match q.window.as_deref() {
            Some("today") => {
                let now = now_epoch();
                Some(now - now.rem_euclid(86_400))
            }
            Some(other) if !other.trim().is_empty() => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "invalid_window",
                    format!("unknown usage window: {other}"),
                    "Use `window=today` or omit it",
                );
            }
            _ => match resolve_since(q.since.as_deref()) {
                Ok(v) => v,
                Err(err) => return invalid_since(err),
            },
        };
        return match state.db.usage_summary(since).await {
            Ok(summary) => Json(summary).into_response(),
            Err(err) => internal(
                "usage_query_failed",
                err.to_string(),
                "Run `coffer doctor --json` for diagnostics",
            ),
        };
    }
    let since = match resolve_since(q.since.as_deref()) {
        Ok(v) => v,
        Err(err) => return invalid_since(err),
    };
    let task_id = q
        .task_id
        .or(q.task)
        .map(|raw| sanitize_task_id(Some(&raw)).unwrap_or_default())
        .filter(|s| !s.is_empty());
    match state.db.usage_by_task(since, task_id).await {
        Ok(tasks) => Json(coffer_ipc::UsageByTaskResponse { tasks }).into_response(),
        Err(err) => internal(
            "usage_query_failed",
            err.to_string(),
            "Run `coffer doctor --json` for diagnostics",
        ),
    }
}

pub async fn handle_db_status(State(state): State<Arc<DaemonState>>) -> Response {
    let db_path = state.paths.runs_db();
    let backup_dir = state.paths.home().join("backups");
    let result = tokio::task::spawn_blocking(move || {
        coffer_infra::sqlite_backup::db_status(&db_path, &backup_dir)
    })
    .await;
    match result {
        Ok(status) => Json(status).into_response(),
        Err(err) => internal(
            "db_status_failed",
            err.to_string(),
            "Retry `coffer db status`",
        ),
    }
}

pub async fn handle_db_backup(State(state): State<Arc<DaemonState>>) -> Response {
    let db_path = state.paths.runs_db();
    let backup_dir = state.paths.home().join("backups");
    let result = tokio::task::spawn_blocking(move || {
        coffer_infra::sqlite_backup::backup_runs_db(&db_path, &backup_dir)
    })
    .await;
    match result {
        Ok(Ok(path)) => {
            Json(json!({"ok": true, "path": path.display().to_string()})).into_response()
        }
        Ok(Err(err)) => internal(
            "db_backup_failed",
            err,
            "Check permissions on ~/.coffer/backups",
        ),
        Err(err) => internal(
            "db_backup_failed",
            err.to_string(),
            "Retry `coffer db backup`",
        ),
    }
}
