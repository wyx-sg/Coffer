//! Touch ID approval decision bridge. The GUI only evaluates LAContext through
//! `coffer-infra`; the daemon remains the sole holder of signing keys.

use coffer_infra::platform_security::{PresenceOutcome, evaluate_hardware_presence};

use crate::uds_bridge::{self, DaemonProxyResponse};

#[tauri::command]
pub async fn resolve_approval_with_presence(
    id: String,
    approved: bool,
    summary: String,
) -> Result<DaemonProxyResponse, String> {
    if id.is_empty() || id.contains('/') || id.contains("..") {
        return Err("invalid approval id".to_owned());
    }
    if approved && !summary.trim().is_empty() {
        let outcome = evaluate_hardware_presence(&format!("Approve Coffer call: {summary}"));
        match outcome {
            PresenceOutcome::Approved => {}
            PresenceOutcome::Denied => return Err("Touch ID approval denied".to_owned()),
            PresenceOutcome::Unavailable(reason) => {
                return Err(format!("Touch ID unavailable: {reason}"));
            }
        }
    }
    let body = serde_json::json!({
        "approved": approved,
        "resolved_by": "coffer-app"
    })
    .to_string();
    uds_bridge::request(
        "POST",
        &format!("/v1/approvals/{id}/resolve"),
        Some(body),
        None,
    )
    .await
}
