//! Daemon HTTP handlers for Skills CRUD, Knowledge Markdown CRUD, and Agents inspection.

use std::fs;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::sqlite::AuditRecord;
use serde::{Deserialize, Serialize};

use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct SkillDetailResponse {
    pub name: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct SaveSkillRequest {
    pub name: String,
    pub content: String,
}

#[derive(Debug, Serialize)]
pub struct OkFlag {
    pub ok: bool,
}

pub async fn handle_get_skill(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let Some(clean) = sanitize_slug(&name) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_skill_name",
            "Invalid skill name".to_owned(),
            "Use ASCII letters, digits, '-' or '_'",
        );
    };
    let file = state.paths.skills_dir().join(&clean).join("SKILL.md");
    match fs::read_to_string(&file) {
        Ok(content) => Json(SkillDetailResponse {
            name: clean,
            content,
        })
        .into_response(),
        Err(_) => api_error(
            StatusCode::NOT_FOUND,
            "skill_not_found",
            format!("SKILL.md not found for skill `{clean}`"),
            "Run Sync Agents to generate coffer-guide or create the skill first",
        ),
    }
}

#[allow(dead_code)]
pub async fn handle_save_skill(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SaveSkillRequest>,
) -> Response {
    let Some(clean) = sanitize_slug(&req.name) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_skill_name",
            "Skill name must use ASCII letters, digits, '-' or '_'".to_owned(),
            "Use a simple name like `code-review`",
        );
    };
    let dir = state.paths.skills_dir().join(&clean);
    if let Err(err) = fs::create_dir_all(&dir) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            "Check vault/skills permissions",
        );
    }
    if let Err(err) = fs::write(dir.join("SKILL.md"), &req.content) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            "Check vault/skills permissions",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "skill.save".to_owned(),
        target: clean.clone(),
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    Json(SkillDetailResponse {
        name: clean,
        content: req.content,
    })
    .into_response()
}

pub async fn handle_delete_skill(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let Some(clean) = sanitize_slug(&name) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_skill_name",
            "Invalid skill name".to_owned(),
            "Provide a valid skill name",
        );
    };
    let dir = state.paths.skills_dir().join(&clean);
    if !dir.exists() {
        return api_error(
            StatusCode::NOT_FOUND,
            "skill_not_found",
            format!("Skill not found: {clean}"),
            "Refresh the skills list",
        );
    }
    if let Err(err) = fs::remove_dir_all(&dir) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            "Check vault/skills permissions",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "skill.delete".to_owned(),
        target: clean,
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    Json(OkFlag { ok: true }).into_response()
}

fn sanitize_slug(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if clean.is_empty() { None } else { Some(clean) }
}
