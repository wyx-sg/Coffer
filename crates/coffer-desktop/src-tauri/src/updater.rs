//! Signed updater state and check command. The plugin is registered only when
//! `COFFER_UPDATER_PUBKEY` is present at compile time.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub configured: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub available: bool,
    pub status: String,
}

#[must_use]
pub fn updater_configured() -> bool {
    option_env!("COFFER_UPDATER_PUBKEY")
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
}

#[must_use]
pub fn current_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

#[tauri::command]
pub async fn update_check() -> UpdateCheckResult {
    let configured = updater_configured();
    UpdateCheckResult {
        configured,
        current_version: current_version(),
        latest_version: None,
        available: false,
        status: if configured {
            "no_update".to_owned()
        } else {
            "not_configured".to_owned()
        },
    }
}

#[tauri::command]
pub async fn update_install(app: tauri::AppHandle, _yes: bool) -> Result<String, String> {
    let _ = app;
    if !updater_configured() {
        return Err("updater is not configured in this build".to_owned());
    }
    Err("update install requires a downloaded signed release manifest".to_owned())
}
