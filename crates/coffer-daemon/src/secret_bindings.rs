//! Daemon-generated secret destination binding approvals.

use std::sync::Arc;

use coffer_domain::{ApprovalKind, canonical_call_digest};

use crate::DaemonState;
use crate::approvals::NewApproval;

/// Ensure `secret_name` is bound to canonical `target`.
///
/// Returns `Ok(())` when already bound, or `Err(approval_id)` after queueing a
/// daemon-generated `SecretDestinationBinding` approval.
pub async fn ensure_binding(
    state: &Arc<DaemonState>,
    secret_name: &str,
    target: &str,
    summary: &str,
) -> Result<(), String> {
    if state.bindings.is_bound(secret_name, target) {
        return Ok(());
    }
    let digest = canonical_call_digest(
        "secret_destination_binding",
        target,
        &serde_json::json!({ "secret": secret_name }),
    );
    let business_key = format!("binding:{secret_name}:{target}");
    match state
        .approvals
        .enqueue(NewApproval {
            kind: ApprovalKind::SecretDestinationBinding,
            business_key: Some(business_key),
            actor: "daemon".to_owned(),
            tool: target.to_owned(),
            env: secret_name.to_owned(),
            summary: summary.to_owned(),
            target_digest: digest,
            nonce: None,
            ttl_secs: 1800,
        })
        .await
    {
        Ok((row, _)) => Err(row.id),
        Err(err) => Err(format!("binding_approval_failed: {err}")),
    }
}

/// Ensure every `(secret, target, summary)` entry is bound.
/// Returns the ids of pending approvals that block the operation.
pub async fn ensure_bindings(
    state: &Arc<DaemonState>,
    requests: &[(String, String, String)],
) -> Vec<String> {
    let mut ids = Vec::new();
    for (secret, target, summary) in requests {
        if let Err(id) = ensure_binding(state, secret, target, summary).await {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}
