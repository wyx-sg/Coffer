//! Desktop preferences HTTP handlers (`GET/PUT /v1/preferences`).

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::preferences;
use coffer_ipc::{PreferencesResponse, PreferencesUpdateRequest};

use crate::{DaemonState, api_error};

pub async fn handle_get_preferences(State(state): State<Arc<DaemonState>>) -> Response {
    let local = state.paths.local_dir();
    let result = tokio::task::spawn_blocking(move || preferences::read_preferences(&local)).await;
    match result {
        Ok(prefs) => Json(PreferencesResponse::from(prefs)).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "preferences_read_failed",
            err.to_string(),
            "Retry loading preferences",
        ),
    }
}

pub async fn handle_update_preferences(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<PreferencesUpdateRequest>,
) -> Response {
    let local = state.paths.local_dir();
    let result = tokio::task::spawn_blocking(move || {
        let current = preferences::read_preferences(&local);
        let applied = coffer_app::preferences::apply_update(
            coffer_app::preferences::PreferencesValues {
                editor: current.editor,
                terminal: current.terminal,
            },
            &req,
        )?;
        preferences::write_preferences(
            &local,
            preferences::Preferences {
                editor: applied.editor,
                terminal: applied.terminal,
            },
        )
    })
    .await;
    match result {
        Ok(Ok(prefs)) => Json(PreferencesResponse::from(prefs)).into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::BAD_REQUEST,
            "invalid_preferences",
            err,
            "Use single-line editor/terminal names under 80 characters",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "preferences_write_failed",
            err.to_string(),
            "Retry saving preferences",
        ),
    }
}
