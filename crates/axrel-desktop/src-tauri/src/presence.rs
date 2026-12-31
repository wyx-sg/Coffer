//! Presence-gated daemon proxy commands for the GUI. The daemon performs
//! hardware-presence verification and remains the sole holder of signing keys;
//! returning `DaemonProxyResponse` preserves `error_code` and `next_action`.

use crate::uds_bridge::{self, DaemonProxyResponse};

fn validate_path_segment(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.contains('/')
        || value.contains('\\')
        || value.contains("..")
        || value.contains('?')
        || value.contains('#')
        || value.contains('%')
        || value.chars().any(char::is_control)
    {
        return Err(format!("invalid {label}"));
    }
    Ok(())
}

async fn post_with_presence(
    app: &tauri::AppHandle,
    path: &str,
    body: String,
) -> Result<DaemonProxyResponse, String> {
    let _guard = crate::window_mgr::PresenceFlightGuard::enter();
    let result = uds_bridge::request("POST", path, Some(body), None).await;
    drop(_guard);
    crate::window_mgr::refocus_menubar_if_visible(app);
    result
}

#[tauri::command]
pub async fn reveal_secret_with_presence(
    app: tauri::AppHandle,
    name: String,
) -> Result<DaemonProxyResponse, String> {
    validate_path_segment(&name, "secret name")?;
    post_with_presence(&app, &format!("/v1/secrets/{name}/reveal"), "{}".to_owned()).await
}

#[tauri::command]
pub async fn resolve_approval_with_presence(
    app: tauri::AppHandle,
    id: String,
    approved: bool,
) -> Result<DaemonProxyResponse, String> {
    validate_path_segment(&id, "approval id")?;
    let body = serde_json::json!({
        "approved": approved,
        "resolved_by": "axrel-app"
    })
    .to_string();
    post_with_presence(&app, &format!("/v1/approvals/{id}/resolve"), body).await
}

#[tauri::command]
pub async fn export_key_with_presence(
    app: tauri::AppHandle,
    passphrase: String,
    out: Option<String>,
    force: bool,
) -> Result<DaemonProxyResponse, String> {
    let body = serde_json::json!({
        "passphrase": passphrase,
        "out": out,
        "force": force,
    })
    .to_string();
    post_with_presence(&app, "/v1/secrets/key/export", body).await
}

#[tauri::command]
pub async fn approve_pair_with_presence(
    app: tauri::AppHandle,
    id: String,
) -> Result<DaemonProxyResponse, String> {
    validate_path_segment(&id, "pairing request id")?;
    post_with_presence(
        &app,
        &format!("/v1/sync/pair/{id}/approve"),
        "{}".to_owned(),
    )
    .await
}

#[tauri::command]
pub async fn consume_pair_with_presence(
    app: tauri::AppHandle,
    expected_code: Option<String>,
    from_machine: Option<String>,
) -> Result<DaemonProxyResponse, String> {
    let body = serde_json::json!({
        "expected_code": expected_code,
        "from_machine": from_machine,
    })
    .to_string();
    post_with_presence(&app, "/v1/sync/pair/consume", body).await
}

#[tauri::command]
pub async fn import_key_with_presence(
    app: tauri::AppHandle,
    passphrase: String,
    backup: String,
) -> Result<DaemonProxyResponse, String> {
    let body = serde_json::json!({
        "passphrase": passphrase,
        "backup": backup,
    })
    .to_string();
    post_with_presence(&app, "/v1/secrets/key/import", body).await
}

#[tauri::command]
pub async fn recover_rotation_with_presence(
    app: tauri::AppHandle,
) -> Result<DaemonProxyResponse, String> {
    post_with_presence(&app, "/v1/secrets/recover-rotation", "{}".to_owned()).await
}

#[tauri::command]
pub async fn rotate_key_with_presence(
    app: tauri::AppHandle,
    allow_peer_re_pair: Option<bool>,
) -> Result<DaemonProxyResponse, String> {
    let body = serde_json::json!({
        "allow_peer_re_pair": allow_peer_re_pair.unwrap_or(false),
    })
    .to_string();
    post_with_presence(&app, "/v1/sync/rotate-key", body).await
}

#[cfg(test)]
mod tests {
    use super::validate_path_segment;

    #[test]
    fn validate_path_segment_rejects_traversal_encoding_and_control_chars() {
        assert!(validate_path_segment("MY_SECRET-1", "secret").is_ok());
        for bad in ["", "a/b", "a\\b", "..", "a?b", "a#b", "a%2fb", "a\nb"] {
            assert!(
                validate_path_segment(bad, "secret").is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }
}
