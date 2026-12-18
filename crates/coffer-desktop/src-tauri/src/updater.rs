//! Signed updater state, user-confirmed install and post-upgrade self-check.
//! The plugin is registered only when `COFFER_UPDATER_PUBKEY` is present at compile time.

use std::path::{Path, PathBuf};
use std::process::Command;

use coffer_app::install_source::{
    CASKROOM_ENTRIES, InstallSource, app_bundle_from_executable, classify_install_source,
};
use coffer_infra::CofferPaths;
use serde::Serialize;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_updater::UpdaterExt;

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub configured: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub available: bool,
    pub status: String,
    pub install_source: String,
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

#[must_use]
pub fn current_install_source() -> InstallSource {
    let bundle = std::env::current_exe()
        .ok()
        .and_then(|exe| app_bundle_from_executable(&exe));
    let existing: Vec<PathBuf> = CASKROOM_ENTRIES
        .iter()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .collect();
    let existing_refs: Vec<&Path> = existing.iter().map(PathBuf::as_path).collect();
    classify_install_source(bundle.as_deref(), &existing_refs)
}

fn result_with(
    configured: bool,
    latest_version: Option<String>,
    available: bool,
    status: String,
) -> UpdateCheckResult {
    UpdateCheckResult {
        configured,
        current_version: current_version(),
        latest_version,
        available,
        status,
        install_source: current_install_source().as_str().to_owned(),
    }
}

fn not_configured() -> UpdateCheckResult {
    result_with(false, None, false, "not_configured".to_owned())
}

#[tauri::command]
pub async fn update_check(app: tauri::AppHandle) -> UpdateCheckResult {
    if !updater_configured() {
        return not_configured();
    }
    let updater = match app.updater() {
        Ok(updater) => updater,
        Err(err) => return result_with(true, None, false, format!("error: {err}")),
    };
    match updater.check().await {
        Ok(Some(update)) => result_with(
            true,
            Some(update.version.clone()),
            true,
            "available".to_owned(),
        ),
        Ok(None) => result_with(true, None, false, "no_update".to_owned()),
        Err(err) => result_with(true, None, false, format!("error: {err}")),
    }
}

#[tauri::command]
pub async fn update_install(app: tauri::AppHandle, yes: bool) -> Result<String, String> {
    if !updater_configured() {
        return Err("updater_not_configured".to_owned());
    }
    if !yes {
        return Err("update_install_requires_confirmation".to_owned());
    }
    if current_install_source() == InstallSource::HomebrewCask {
        return Err(format!(
            "update_install_homebrew_cask: run `{}` in Terminal",
            coffer_app::install_source::BREW_UPGRADE_COMMAND
        ));
    }
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok("already_up_to_date".to_owned());
    };
    let marker = CofferPaths::default_for_build()
        .local_dir()
        .join("post-upgrade-selfcheck.pending");
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&marker, b"1");
    if let Err(err) = update.download_and_install(|_, _| {}, || {}).await {
        let _ = std::fs::remove_file(&marker);
        return Err(format!("update_install_failed: {err}"));
    }
    // macOS/Linux updater installs replace the bundle on disk; relaunch into the new app.
    app.restart();
}

fn run_json_doctor(program: &str, args: &[&str]) -> Option<bool> {
    let output = Command::new(program).args(args).output().ok()?;
    let ok = output.status.success();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");
    if ok && combined.trim_start().starts_with('{') {
        serde_json::from_str::<serde_json::Value>(&combined)
            .map(|_| true)
            .ok()
    } else {
        Some(false)
    }
}

/// After a signed in-app upgrade, run `coffer doctor --json` and `work doctor --json`
/// once and surface failures as a native notification.
pub fn spawn_post_upgrade_selfcheck(app: tauri::AppHandle) {
    let marker = CofferPaths::default_for_build()
        .local_dir()
        .join("post-upgrade-selfcheck.pending");
    if !marker.exists() {
        return;
    }
    let _ = std::fs::remove_file(&marker);
    tauri::async_runtime::spawn(async move {
        let mut failures: Vec<String> = Vec::new();
        let coffer_bin = CofferPaths::default_for_build()
            .home()
            .join("bin")
            .join("coffer");
        let coffer_program = if coffer_bin.is_file() {
            coffer_bin.display().to_string()
        } else {
            "coffer".to_owned()
        };
        if run_json_doctor(&coffer_program, &["doctor", "--json"]) != Some(true) {
            failures.push("coffer doctor".to_owned());
        }
        if run_json_doctor("work", &["doctor", "--json"]) == Some(false) {
            failures.push("work doctor".to_owned());
        }
        if !failures.is_empty() {
            let _ = app
                .notification()
                .builder()
                .title("Coffer post-upgrade self-check")
                .body(format!("Needs attention: {}", failures.join(", ")))
                .show();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_non_empty() {
        assert!(!current_version().is_empty());
    }

    #[test]
    fn configured_flag_matches_compile_env() {
        let expected = option_env!("COFFER_UPDATER_PUBKEY")
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        assert_eq!(updater_configured(), expected);
    }

    #[test]
    fn install_source_reports_known_kind() {
        let source = current_install_source();
        assert!(matches!(
            source,
            InstallSource::Direct | InstallSource::HomebrewCask
        ));
        assert!(!source.as_str().is_empty());
    }
}
