//! Shared destructive-approval and MCP error response builders.

use std::sync::Arc;

use axrel_domain::{ApprovalKind, RequestState, RiskLevel};
use axrel_infra::mcp_client::McpTransportError;
use axrel_infra::sqlite::AuditRecord;
use axrel_infra::tool_catalog::UnifiedTool;
use axum::http::StatusCode;
use axum::response::Response;

use crate::DaemonState;
use crate::approvals::NewApproval;
use crate::tools::tool_error;

pub(crate) async fn approval_required_response(
    state: &Arc<DaemonState>,
    tool: &UnifiedTool,
    env_name: &str,
    method_url: &str,
    digest: &str,
) -> Response {
    approval_required_impl(state, tool, env_name, method_url, digest).await
}

pub(crate) async fn enqueue_policy_downgrade(
    state: &Arc<DaemonState>,
    uid: &str,
    baseline: RiskLevel,
    requested: RiskLevel,
) {
    let digest = axrel_domain::canonical_call_digest(
        uid,
        "risk_baseline",
        &serde_json::json!({ "baseline": baseline.as_str(), "requested": requested.as_str() }),
    );
    let summary = format!(
        "Tool risk downgraded for {uid} ({} -> {}); preserving {} until confirmed",
        baseline.as_str(),
        requested.as_str(),
        baseline.as_str()
    );
    let result = state
        .approvals
        .enqueue(NewApproval {
            kind: ApprovalKind::PolicyDowngrade,
            business_key: Some(format!("downgrade:{uid}:{}", baseline.as_str())),
            actor: "gateway".to_owned(),
            tool: uid.to_owned(),
            env: requested.as_str().to_owned(),
            summary,
            target_digest: digest,
            nonce: None,
            ttl_secs: 1800,
        })
        .await;
    if let Ok((row, created)) = result
        && created
    {
        let _ = state.db.record_audit(AuditRecord {
            actor: "gateway".to_owned(),
            action: "policy.downgrade_blocked".to_owned(),
            target: uid.to_owned(),
            outcome: format!("approval:{}", row.id),
            detail: baseline.as_str().to_owned(),
        });
    }
}

pub(crate) fn mcp_error_response(err: McpTransportError, risk: RiskLevel) -> Response {
    mcp_error_impl(err, risk)
}

async fn approval_required_impl(
    state: &Arc<DaemonState>,
    tool: &UnifiedTool,
    env_name: &str,
    method_url: &str,
    digest: &str,
) -> Response {
    let sign = match state
        .approvals
        .enqueue(NewApproval {
            kind: ApprovalKind::DestructiveToolCall,
            business_key: None,
            actor: "uds".to_owned(),
            tool: tool.uid.clone(),
            env: env_name.to_owned(),
            summary: method_url.to_owned(),
            target_digest: digest.to_owned(),
            nonce: None,
            ttl_secs: 300,
        })
        .await
    {
        Ok((row, _)) => row,
        Err(err) => {
            return tool_error(
                StatusCode::TOO_MANY_REQUESTS,
                "approval_queue_full",
                err.to_string(),
                RequestState::NotSent,
                "Resolve pending approvals first",
            );
        }
    };
    let _ = state.db.record_audit(AuditRecord {
        actor: "uds".to_owned(),
        action: "tool.blocked".to_owned(),
        target: tool.uid.clone(),
        outcome: "approval_required".to_owned(),
        detail: format!("{} {}", sign.id, digest),
    });
    tool_error(
        StatusCode::FORBIDDEN,
        "approval_required",
        format!(
            "destructive tool '{}' ({env_name}) requires human approval (id={}, digest={})",
            tool.uid,
            sign.id,
            &digest.chars().take(12).collect::<String>()
        ),
        RequestState::NotSent,
        &format!(
            "Approve the request, then retry with `--approval-id {}`",
            sign.id
        ),
    )
}

fn mcp_error_impl(err: McpTransportError, risk: RiskLevel) -> Response {
    match err {
        McpTransportError::Transport { state, message } => {
            let next = if risk.allows_auto_retry(state) {
                "Safe to retry (read-only and request was not sent)"
            } else {
                "Do NOT auto-retry; verify upstream state before retrying"
            };
            tool_error(
                StatusCode::BAD_GATEWAY,
                "tool_transport_error",
                message,
                state,
                next,
            )
        }
        McpTransportError::RpcError(message) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_tool_error",
            message,
            RequestState::Completed,
            "Inspect the MCP server error output",
        ),
        McpTransportError::AuthRejected(message) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_auth_rejected",
            message,
            RequestState::NotSent,
            "Check the MCP server credentials and headers",
        ),
        McpTransportError::SessionExpired(message) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_session_expired",
            message,
            RequestState::SentUnknown,
            "Do NOT auto-retry writes; refresh tools for read-only discovery",
        ),
        McpTransportError::BindingRequired { secret, target } => tool_error(
            StatusCode::FORBIDDEN,
            "approval_required",
            format!("secret://{secret} is not bound to {target}"),
            RequestState::NotSent,
            "Approve the SecretDestinationBinding request in Axrel, then retry",
        ),
    }
}
