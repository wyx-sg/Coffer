//! Approval resolve bridge for the GUI. The daemon performs the human-presence
//! gate and remains the sole holder of signing keys.

use crate::uds_bridge::{self, DaemonProxyResponse};

#[tauri::command]
pub async fn reveal_secret_with_presence(name: String) -> Result<DaemonProxyResponse, String> {
    if name.is_empty()
        || name.contains('/')
        || name.contains("..")
        || name.contains('?')
        || name.contains('#')
    {
        return Err("invalid secret name".to_owned());
    }
    uds_bridge::request(
        "POST",
        &format!("/v1/secrets/{name}/reveal"),
        Some("{}".to_owned()),
        None,
    )
    .await
}

#[tauri::command]
pub async fn resolve_approval_with_presence(
    id: String,
    approved: bool,
) -> Result<DaemonProxyResponse, String> {
    if id.is_empty() || id.contains('/') || id.contains("..") {
        return Err("invalid approval id".to_owned());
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
