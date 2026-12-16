//! Daemon HTTP handlers for Skills CRUD, Knowledge Markdown CRUD, and Agents inspection.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path as StdPath, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::reconciler;
use coffer_infra::sqlite::AuditRecord;
use coffer_ipc::AgentStatusItem;
use serde::{Deserialize, Serialize};

use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct AgentsInspectResponse {
    pub agents: Vec<AgentStatusItem>,
    pub skill_agents: BTreeMap<String, Vec<String>>,
}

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

#[derive(Debug, Deserialize)]
pub struct DocPathQuery {
    pub path: String,
}

#[derive(Debug, Serialize)]
pub struct KnowledgeDocContentResponse {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct SaveKnowledgeRequest {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Serialize)]
pub struct OkFlag {
    pub ok: bool,
}

pub async fn handle_list_agents(State(state): State<Arc<DaemonState>>) -> Response {
    let user_home = reconciler::user_home_dir();
    match reconciler::inspect_agents(&user_home, &state.paths.skills_dir()) {
        Ok(inspected) => Json(AgentsInspectResponse {
            agents: inspected.agents,
            skill_agents: inspected.skill_agents,
        })
        .into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "agents_inspect_failed",
            err.to_string(),
            "Check home directory and vault/skills permissions",
        ),
    }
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

pub async fn handle_get_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DocPathQuery>,
) -> Response {
    let Some((rel, full)) = safe_knowledge_path(&state.paths.knowledge_dir(), &q.path) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_knowledge_path",
            "Invalid markdown path".to_owned(),
            "Use a relative `.md` path like `runbooks/deploy.md`",
        );
    };
    match fs::read_to_string(&full) {
        Ok(content) => Json(KnowledgeDocContentResponse { path: rel, content }).into_response(),
        Err(_) => api_error(
            StatusCode::NOT_FOUND,
            "knowledge_not_found",
            format!("Markdown file not found: {rel}"),
            "Refresh the knowledge list",
        ),
    }
}

pub async fn handle_save_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SaveKnowledgeRequest>,
) -> Response {
    let Some((rel, full)) = safe_knowledge_path(&state.paths.knowledge_dir(), &req.path) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_knowledge_path",
            "Path must be a safe relative Markdown filename".to_owned(),
            "Use a filename like `architecture.md`",
        );
    };
    if let Some(parent) = full.parent()
        && let Err(err) = fs::create_dir_all(parent)
    {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            "Check vault/knowledge permissions",
        );
    }
    if let Err(err) = fs::write(&full, &req.content) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            "Check vault/knowledge permissions",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "knowledge.save".to_owned(),
        target: rel.clone(),
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    Json(KnowledgeDocContentResponse {
        path: rel,
        content: req.content,
    })
    .into_response()
}

pub async fn handle_delete_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DocPathQuery>,
) -> Response {
    let Some((rel, full)) = safe_knowledge_path(&state.paths.knowledge_dir(), &q.path) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_knowledge_path",
            "Invalid markdown path".to_owned(),
            "Provide a relative `.md` path",
        );
    };
    if let Err(err) = fs::remove_file(&full) {
        return api_error(
            StatusCode::NOT_FOUND,
            "knowledge_delete_failed",
            err.to_string(),
            "Refresh the knowledge list",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "knowledge.delete".to_owned(),
        target: rel,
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

fn safe_knowledge_path(root: &StdPath, raw: &str) -> Option<(String, PathBuf)> {
    let mut trimmed = raw.trim().trim_start_matches('/').to_owned();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.ends_with(".md") {
        trimmed.push_str(".md");
    }
    let rel_path = StdPath::new(&trimmed);
    let mut normalized = PathBuf::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(part) => normalized.push(part),
            _ => return None,
        }
    }
    if normalized.as_os_str().is_empty() {
        return None;
    }
    let rel_str = normalized.to_string_lossy().into_owned();
    Some((rel_str, root.join(normalized)))
}
