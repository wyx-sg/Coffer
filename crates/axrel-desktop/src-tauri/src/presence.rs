//! Approval resolve bridge for the GUI. The daemon performs the human-presence
//! gate and remains the sole holder of signing keys.

use crate::uds_bridge::{self, DaemonProxyResponse};
use serde_json::Value;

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
    app: tauri::AppHandle,
    id: String,
    approved: bool,
) -> Result<DaemonProxyResponse, String> {
    if id.is_empty()
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || id.contains('?')
        || id.contains('#')
    {
        return Err("invalid approval id".to_owned());
    }
    let _guard = crate::window_mgr::PresenceFlightGuard::enter();
    let body = serde_json::json!({
        "approved": approved,
        "resolved_by": "axrel-app"
    })
    .to_string();
    let result = uds_bridge::request(
        "POST",
        &format!("/v1/approvals/{id}/resolve"),
        Some(body),
        None,
    )
    .await;
    drop(_guard);
    crate::window_mgr::refocus_menubar_if_visible(&app);
    result
}

#[tauri::command]
pub async fn export_key_with_presence(
    passphrase: String,
    out: Option<String>,
    force: bool,
) -> Result<Value, String> {
    let body = serde_json::json!({
        "passphrase": passphrase,
        "out": out,
        "force": force,
    })
    .to_string();
    let response = uds_bridge::request("POST", "/v1/secrets/key/export", Some(body), None).await?;
    let json_body = serde_json::from_str::<Value>(&response.body).unwrap_or(Value::Null);
    if !(200..300).contains(&response.status) {
        return Err(json_body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("key export failed")
            .to_owned());
    }
    Ok(json_body)
}

#[tauri::command]
pub async fn approve_pair_with_presence(id: String) -> Result<Value, String> {
    if id.is_empty()
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || id.contains('?')
        || id.contains('#')
    {
        return Err("invalid pairing request id".to_owned());
    }
    let response = uds_bridge::request(
        "POST",
        &format!("/v1/sync/pair/{id}/approve"),
        Some("{}".to_owned()),
        None,
    )
    .await?;
    let json_body = serde_json::from_str::<Value>(&response.body).unwrap_or(Value::Null);
    if !(200..300).contains(&response.status) {
        return Err(json_body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("pairing approval failed")
            .to_owned());
    }
    Ok(json_body)
}

#[tauri::command]
pub async fn import_key_with_presence(passphrase: String, backup: String) -> Result<Value, String> {
    let body = serde_json::json!({
        "passphrase": passphrase,
        "backup": backup,
    })
    .to_string();
    let response = uds_bridge::request("POST", "/v1/secrets/key/import", Some(body), None).await?;
    let json_body = serde_json::from_str::<Value>(&response.body).unwrap_or(Value::Null);
    if !(200..300).contains(&response.status) {
        return Err(json_body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("key import failed")
            .to_owned());
    }
    Ok(json_body)
}

#[tauri::command]
pub async fn recover_rotation_with_presence() -> Result<Value, String> {
    let response = uds_bridge::request(
        "POST",
        "/v1/secrets/recover-rotation",
        Some("{}".to_owned()),
        None,
    )
    .await?;
    let json_body = serde_json::from_str::<Value>(&response.body).unwrap_or(Value::Null);
    if !(200..300).contains(&response.status) {
        return Err(json_body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("rotation recovery failed")
            .to_owned());
    }
    Ok(json_body)
}

#[tauri::command]
pub async fn rotate_key_with_presence(allow_peer_re_pair: Option<bool>) -> Result<Value, String> {
    let body = serde_json::json!({
        "allow_peer_re_pair": allow_peer_re_pair.unwrap_or(false),
    })
    .to_string();
    let response = uds_bridge::request("POST", "/v1/sync/rotate-key", Some(body), None).await?;
    let json_body = serde_json::from_str::<Value>(&response.body).unwrap_or(Value::Null);
    if !(200..300).contains(&response.status) {
        return Err(json_body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("key rotation failed")
            .to_owned());
    }
    Ok(json_body)
}
