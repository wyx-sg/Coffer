//! Daemon HTTP routes for skill governance (import/adopt/check/history/rollback/drift).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::reconciler::user_home_dir;
use coffer_infra::skill_adopt::{AdoptError, adopt_skill, scan_unmanaged};
use coffer_infra::skill_check::check_skill_requirements;
use coffer_infra::skill_config::{list_vault_skills, set_skill_enabled};
use coffer_infra::skill_drift::{detect_drift, repair_drift};
use coffer_infra::skill_import::{ImportOptions, SkillImportError, import_skill_source};
use coffer_infra::sqlite::AuditRecord;
use coffer_infra::vault_git::{VaultGitError, skill_history, skill_rollback};
use coffer_ipc::{
    AdoptSkillRequest, SkillCheckResponse, SkillDriftResponse, SkillHistoryResponse,
    SkillImportRequest, SkillRollbackRequest, SkillRollbackResponse, SkillToggleRequest,
    SkillToggleResponse, SkillUnmanagedResponse, SkillsListResponse,
};
use serde::Deserialize;

use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct AgentQuery {
    pub agent: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    pub limit: Option<usize>,
}

fn import_error(err: SkillImportError) -> Response {
    let code = match &err {
        SkillImportError::SourceNotFound(_) => "skill_source_not_found",
        SkillImportError::SourceUnreachable(_) => "skill_source_unreachable",
        SkillImportError::InvalidSkill(_) => "invalid_skill",
        SkillImportError::AlreadyExists(_) => "skill_already_exists",
        SkillImportError::MultipleSkills(_) => "multiple_skills_found",
        SkillImportError::InvalidName(_) => "invalid_skill_name",
        SkillImportError::Io(_) => "import_failed",
    };
    let status = match code {
        "skill_already_exists" | "multiple_skills_found" => StatusCode::CONFLICT,
        "skill_source_not_found"
        | "invalid_skill"
        | "invalid_skill_name"
        | "skill_source_unreachable" => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(
        status,
        code,
        err.to_string(),
        "Fix the skill source or options and retry",
    )
}

pub async fn handle_list_skills(State(state): State<Arc<DaemonState>>) -> Response {
    match list_vault_skills(&state.paths.vault_dir()) {
        Ok(skills) => Json(SkillsListResponse { skills }).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "skills_list_failed",
            err.to_string(),
            "Check ~/.coffer/vault/skills permissions",
        ),
    }
}

pub async fn handle_import_skill(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SkillImportRequest>,
) -> Response {
    let options = ImportOptions {
        ref_name: req.ref_name.clone(),
        subpath: req.subpath.clone(),
        name: req.name.clone(),
        replace: req.replace,
        dry_run: req.dry_run,
        yes: req.yes,
    };
    match import_skill_source(&state.paths.vault_dir(), &req.source, &options) {
        Ok(response) => {
            if !response.dry_run {
                let _ = state.db.record_audit(AuditRecord {
                    actor: "uds".to_owned(),
                    action: "skill.import".to_owned(),
                    target: response
                        .skills
                        .iter()
                        .map(|s| s.name.clone())
                        .collect::<Vec<_>>()
                        .join(","),
                    outcome: "ok".to_owned(),
                    detail: req.source.clone(),
                });
            }
            Json(response).into_response()
        }
        Err(err) => import_error(err),
    }
}

pub async fn handle_stage_import(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SkillImportRequest>,
) -> Response {
    let options = ImportOptions {
        ref_name: req.ref_name.clone(),
        subpath: req.subpath.clone(),
        name: req.name.clone(),
        replace: req.replace,
        dry_run: true,
        yes: true,
    };
    match import_skill_source(&state.paths.vault_dir(), &req.source, &options) {
        Ok(mut response) => {
            response.staged = true;
            response.stage_id = Some(format!("stage-{}", response.candidates.len()));
            Json(response).into_response()
        }
        Err(err) => import_error(err),
    }
}

pub async fn handle_confirm_import(
    State(state): State<Arc<DaemonState>>,
    Json(mut req): Json<SkillImportRequest>,
) -> Response {
    req.dry_run = false;
    handle_import_skill(State(state), Json(req)).await
}

pub async fn handle_unmanaged_skills(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<AgentQuery>,
) -> Response {
    let user_home = user_home_dir();
    let skills = scan_unmanaged(&state.paths, &user_home, q.agent.as_deref());
    Json(SkillUnmanagedResponse { skills }).into_response()
}

pub async fn handle_adopt_skill(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<AdoptSkillRequest>,
) -> Response {
    let user_home = user_home_dir();
    match adopt_skill(&state.paths, &user_home, &req) {
        Ok(response) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "skill.adopt".to_owned(),
                target: response.name.clone(),
                outcome: "ok".to_owned(),
                detail: response.backup_path.clone(),
            });
            Json(response).into_response()
        }
        Err(err) => {
            let (code, status) = match &err {
                AdoptError::AgentNotFound(_) => ("agent_not_found", StatusCode::NOT_FOUND),
                AdoptError::SkillNotFound(_) => ("skill_not_found", StatusCode::NOT_FOUND),
                AdoptError::ForeignLink(_) => {
                    ("foreign_link_not_adoptable", StatusCode::BAD_REQUEST)
                }
                AdoptError::InvalidSkill(_) => ("invalid_skill", StatusCode::BAD_REQUEST),
                AdoptError::AlreadyExists(_) => ("skill_already_exists", StatusCode::CONFLICT),
                AdoptError::InvalidName(_) => ("invalid_skill_name", StatusCode::BAD_REQUEST),
                AdoptError::Io(_) => ("adopt_failed", StatusCode::INTERNAL_SERVER_ERROR),
            };
            api_error(
                status,
                code,
                err.to_string(),
                "Inspect `coffer skill unmanaged` and retry",
            )
        }
    }
}

pub async fn handle_toggle_skill(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
    Json(req): Json<SkillToggleRequest>,
) -> Response {
    match set_skill_enabled(&state.paths.vault_dir(), &name, req.enabled) {
        Ok(()) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "skill.toggle".to_owned(),
                target: name.clone(),
                outcome: req.enabled.to_string(),
                detail: String::new(),
            });
            Json(SkillToggleResponse {
                name,
                enabled: req.enabled,
            })
            .into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "skill_toggle_failed",
            err.to_string(),
            "Check vault/skills.toml permissions",
        ),
    }
}

pub async fn handle_check_all(State(state): State<Arc<DaemonState>>) -> Response {
    Json(check_skill_requirements(&state.paths, None)).into_response()
}

pub async fn handle_check_one(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let result: SkillCheckResponse = check_skill_requirements(&state.paths, Some(&name));
    if result.skills.is_empty() {
        return api_error(
            StatusCode::NOT_FOUND,
            "skill_not_found",
            format!("skill not found: {name}"),
            "Run `coffer skill list`",
        );
    }
    Json(result).into_response()
}

pub async fn handle_skill_history(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
    Query(q): Query<LimitQuery>,
) -> Response {
    match skill_history(&state.paths.vault_dir(), &name, q.limit.unwrap_or(20)) {
        Ok(history) => {
            let entries = history
                .entries
                .into_iter()
                .map(|e| coffer_ipc::SkillHistoryEntry {
                    commit: e.commit,
                    short_commit: e.short_commit,
                    date: e.date,
                    author: e.author,
                    subject: e.subject,
                })
                .collect();
            Json(SkillHistoryResponse {
                name,
                dirty: history.dirty,
                entries,
            })
            .into_response()
        }
        Err(err) => git_error(err),
    }
}

pub async fn handle_skill_rollback(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
    Json(req): Json<SkillRollbackRequest>,
) -> Response {
    match skill_rollback(&state.paths.vault_dir(), &name, &req.rev, req.force) {
        Ok(res) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "skill.rollback".to_owned(),
                target: name.clone(),
                outcome: if res.changed { "changed" } else { "unchanged" }.to_owned(),
                detail: format!("{} {}", res.short_rev, req.rev),
            });
            Json(SkillRollbackResponse {
                name: res.name,
                rev: res.rev,
                short_rev: res.short_rev,
                changed: res.changed,
                message: res.message,
            })
            .into_response()
        }
        Err(err) => match err {
            coffer_infra::skill_history::RollbackError::Git(git) => git_error(git),
            coffer_infra::skill_history::RollbackError::Failed(message) => api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "rollback_failed",
                message,
                "Check vault git status and retry",
            ),
        },
    }
}

fn git_error(err: VaultGitError) -> Response {
    let code = match &err {
        VaultGitError::Uninitialized => "vault_git_uninitialized",
        VaultGitError::InvalidRevision(_) => "invalid_revision",
        VaultGitError::CommitNotFound(_) => "commit_not_found",
        VaultGitError::SkillNotInRevision(_) => "skill_not_in_revision",
        VaultGitError::WorktreeDirty(_) => "skill_worktree_dirty",
        VaultGitError::IndexDirty(_) => "vault_index_dirty",
        _ => "vault_git_failed",
    };
    let status = match code {
        "vault_git_uninitialized" => StatusCode::PRECONDITION_FAILED,
        "skill_worktree_dirty" | "vault_index_dirty" => StatusCode::CONFLICT,
        "invalid_revision" | "commit_not_found" | "skill_not_in_revision" => {
            StatusCode::BAD_REQUEST
        }
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(
        status,
        code,
        err.to_string(),
        "Initialize or inspect the vault git repo",
    )
}

pub async fn handle_drift(State(state): State<Arc<DaemonState>>) -> Response {
    let items = detect_drift(&state.paths, &user_home_dir());
    Json(SkillDriftResponse { items, repaired: 0 }).into_response()
}

pub async fn handle_drift_repair(State(state): State<Arc<DaemonState>>) -> Response {
    let (items, repaired) = repair_drift(&state.paths, &user_home_dir());
    let _ = state.db.record_audit(AuditRecord {
        actor: "uds".to_owned(),
        action: "skill.drift_repair".to_owned(),
        target: "drift".to_owned(),
        outcome: repaired.to_string(),
        detail: String::new(),
    });
    Json(SkillDriftResponse { items, repaired }).into_response()
}
