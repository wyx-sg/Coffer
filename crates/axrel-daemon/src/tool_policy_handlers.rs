//! Per-tool enable/disable and risk override endpoints (sealed policy store).

use std::sync::Arc;

use axrel_domain::{ApprovalKind, PolicyDocument, RiskLevel, canonical_call_digest};
use axrel_infra::sqlite::AuditRecord;
use axrel_infra::tool_catalog::resolve_tool;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::approvals::NewApproval;
use crate::tool_catalog_handlers::build_catalog;
use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct ToolPolicyResponse {
    pub overrides: std::collections::BTreeMap<String, RiskLevel>,
    pub observed_risk: std::collections::BTreeMap<String, RiskLevel>,
    pub disabled_tools: std::collections::BTreeSet<String>,
    pub tool_reach: std::collections::BTreeMap<String, Vec<String>>,
}

impl From<&PolicyDocument> for ToolPolicyResponse {
    fn from(doc: &PolicyDocument) -> Self {
        Self {
            overrides: doc.overrides.clone(),
            observed_risk: doc.observed_risk.clone(),
            disabled_tools: doc.disabled_tools.clone(),
            tool_reach: doc.tool_reach.clone(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ToolPolicyUpdate {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub risk: Option<RiskLevel>,
    #[serde(default)]
    pub reach: Option<Vec<String>>,
}

pub async fn handle_get_tool_policy(State(state): State<Arc<DaemonState>>) -> Response {
    match state.policy.load() {
        Ok(doc) => Json(ToolPolicyResponse::from(&doc)).into_response(),
        Err(err) => api_error(
            StatusCode::FORBIDDEN,
            "policy_tampered",
            format!("risk policy store is sealed or corrupted: {err}"),
            "Restore ~/.axrel/local/policy/tools.sealed.json from backup or re-approve risk",
        ),
    }
}

pub async fn handle_update_tool_policy(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
    Json(req): Json<ToolPolicyUpdate>,
) -> Response {
    // Resolve tool metadata BEFORE taking `rotation_lock.read()` because `build_catalog`
    // acquires `rotation_lock.read()` internally; re-entering a write-preferring RwLock
    // on the same task deadlocks whenever a writer queues in between.
    let (tool_uid, declared_risk) = if let Some(builtin) =
        crate::tools_builtins::builtin_summaries()
            .into_iter()
            .find(|b| b.name == name)
    {
        (builtin.name, builtin.risk)
    } else {
        let catalog = match build_catalog(&state).await {
            Ok(c) => c,
            Err(err) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "tool_catalog_failed",
                    err,
                    "Fix TOML syntax in ~/.axrel/vault/http-tools/",
                );
            }
        };
        let Some(tool) = resolve_tool(&catalog, &name).cloned() else {
            return api_error(
                StatusCode::NOT_FOUND,
                "tool_not_found",
                format!("tool not found: {name}"),
                "Refresh the tool list",
            );
        };
        (tool.uid, tool.declared_risk)
    };
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.read().await;
    let doc = match state.policy.load() {
        Ok(doc) => doc,
        Err(err) => {
            return api_error(
                StatusCode::FORBIDDEN,
                "policy_tampered",
                format!("risk policy store is sealed or corrupted: {err}"),
                "Restore the sealed policy file before changing tool policy",
            );
        }
    };
    if let Some(reach) = req.reach {
        let cleaned = match axrel_app::tool_policy::normalize_reach(reach) {
            Ok(cleaned) => cleaned,
            Err(unknown) => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "invalid_agent_id",
                    format!("unknown agent id in reach: {unknown}"),
                    "Use claude, codex, antigravity or opencode",
                );
            }
        };
        let doc = match state.policy.update(|doc| {
            axrel_app::tool_policy::apply_reach(doc, &tool_uid, &cleaned);
        }) {
            Ok(doc) => doc,
            Err(err) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "policy_save_failed",
                    err.to_string(),
                    "Check permissions on ~/.axrel/local/policy",
                );
            }
        };
        let _ = state.db.record_audit(AuditRecord {
            actor: "ui".to_owned(),
            action: "tool.reach".to_owned(),
            target: tool_uid.clone(),
            outcome: if cleaned.is_empty() {
                "all".to_owned()
            } else {
                cleaned.join(",")
            },
            detail: String::new(),
        });
        return Json(json!({"ok": true, "policy": ToolPolicyResponse::from(&doc)})).into_response();
    }
    if let Some(enabled) = req.enabled {
        let doc = match state.policy.update(|doc| {
            axrel_app::tool_policy::apply_enabled(doc, &tool_uid, enabled);
        }) {
            Ok(doc) => doc,
            Err(err) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "policy_save_failed",
                    err.to_string(),
                    "Check permissions on ~/.axrel/local/policy",
                );
            }
        };
        let _ = state.db.record_audit(AuditRecord {
            actor: "ui".to_owned(),
            action: "tool.enabled".to_owned(),
            target: tool_uid.clone(),
            outcome: enabled.to_string(),
            detail: String::new(),
        });
        return Json(json!({"ok": true, "policy": ToolPolicyResponse::from(&doc)})).into_response();
    }
    let Some(requested) = req.risk else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_tool_policy",
            "provide `enabled` or `risk`".to_owned(),
            "Pass `{ \"enabled\": true }` or `{ \"risk\": \"write\" }`",
        );
    };
    let current = axrel_app::tool_policy::current_risk(&doc, &tool_uid, declared_risk);
    if axrel_app::tool_policy::needs_downgrade_approval(current, requested) {
        let digest = canonical_call_digest(
            &tool_uid,
            "policy_risk",
            &json!({"risk": requested.as_str()}),
        );
        let result = state
            .approvals
            .enqueue(NewApproval {
                kind: ApprovalKind::PolicyDowngrade,
                business_key: Some(format!("risk_override:{}:{}", tool_uid, requested.as_str())),
                actor: "ui".to_owned(),
                tool: tool_uid.clone(),
                env: requested.as_str().to_owned(),
                summary: format!(
                    "Allow risk for {} to be lowered from {} to {}",
                    tool_uid,
                    current.as_str(),
                    requested.as_str()
                ),
                target_digest: digest,
                nonce: None,
                ttl_secs: 1800,
            })
            .await;
        return match result {
            Ok((row, _)) => {
                let _ = state.db.record_audit(AuditRecord {
                    actor: "ui".to_owned(),
                    action: "policy.downgrade_requested".to_owned(),
                    target: tool_uid.clone(),
                    outcome: format!("approval:{}", row.id),
                    detail: format!("{} -> {}", current.as_str(), requested.as_str()),
                });
                Json(json!({
                    "ok": true,
                    "pending_approval": true,
                    "approval_id": row.id,
                    "policy": ToolPolicyResponse::from(&doc),
                }))
                .into_response()
            }
            Err(err) => api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "approval_queue_full",
                err.to_string(),
                "Resolve pending approvals in the menu bar first",
            ),
        };
    }
    let doc = match state.policy.update(|doc| {
        axrel_app::tool_policy::apply_risk_override(doc, &tool_uid, declared_risk, requested);
    }) {
        Ok(doc) => doc,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "policy_save_failed",
                err.to_string(),
                "Check permissions on ~/.axrel/local/policy",
            );
        }
    };
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "tool.risk".to_owned(),
        target: tool_uid.clone(),
        outcome: requested.as_str().to_owned(),
        detail: current.as_str().to_owned(),
    });
    Json(json!({"ok": true, "policy": ToolPolicyResponse::from(&doc)})).into_response()
}
