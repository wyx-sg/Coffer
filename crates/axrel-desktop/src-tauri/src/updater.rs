//! Signed updater state, user-confirmed install and post-upgrade self-check.
//! The plugin is registered only when `AXREL_UPDATER_PUBKEY` is present at compile time.

use std::path::{Path, PathBuf};
use std::process::Command;

use axrel_app::install_source::{
    InstallSource, app_bundle_from_executable, caskroom_entries, classify_install_source,
};
use axrel_infra::AxrelPaths;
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
    option_env!("AXREL_UPDATER_PUBKEY")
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
    let existing: Vec<PathBuf> = caskroom_entries();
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

fn confirmed_version_matches(expected: &str, actual: &str) -> bool {
    expected.trim().trim_start_matches('v') == actual.trim().trim_start_matches('v')
}

static UPDATE_IN_FLIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct UpdateFlightGuard;

impl Drop for UpdateFlightGuard {
    fn drop(&mut self) {
        UPDATE_IN_FLIGHT.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[tauri::command]
pub async fn update_install(
    app: tauri::AppHandle,
    yes: bool,
    target_version: Option<String>,
) -> Result<String, String> {
    if !updater_configured() {
        return Err("updater_not_configured".to_owned());
    }
    if UPDATE_IN_FLIGHT
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return Err("update_already_in_progress".to_owned());
    }
    let _flight = UpdateFlightGuard;
    if !yes {
        return Err("update_install_requires_confirmation".to_owned());
    }
    let confirmed = target_version
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "update_install_requires_target_version".to_owned())?;
    if current_install_source() == InstallSource::HomebrewCask {
        return Err(format!(
            "update_install_homebrew_cask: run `{}` in Terminal",
            axrel_app::install_source::BREW_UPGRADE_COMMAND
        ));
    }
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok("already_up_to_date".to_owned());
    };
    if !confirmed_version_matches(confirmed, &update.version) {
        return Err(format!(
            "update_install_version_mismatch: confirmed {confirmed}, latest {}",
            update.version
        ));
    }
    let marker = AxrelPaths::default_for_build()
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
    if ok && stdout.trim_start().starts_with('{') {
        serde_json::from_str::<serde_json::Value>(&stdout)
            .map(|_| true)
            .ok()
    } else {
        Some(false)
    }
}

fn axrel_program_path(bundle: Option<&Path>, home: &Path) -> String {
    if let Some(bundle) = bundle {
        let bundled = bundle.join("Contents/MacOS/axrel");
        if bundled.is_file() {
            return bundled.display().to_string();
        }
    }
    let fallback = home.join("bin").join("axrel");
    if fallback.is_file() {
        fallback.display().to_string()
    } else {
        "axrel".to_owned()
    }
}

/// After a signed in-app upgrade, run `axrel doctor --json` once and surface
/// failures as a native notification.
pub fn spawn_post_upgrade_selfcheck(app: tauri::AppHandle) {
    let marker = AxrelPaths::default_for_build()
        .local_dir()
        .join("post-upgrade-selfcheck.pending");
    if !marker.exists() {
        return;
    }
    let _ = std::fs::remove_file(&marker);
    tauri::async_runtime::spawn(async move {
        let mut failures: Vec<String> = Vec::new();
        let bundle = std::env::current_exe()
            .ok()
            .and_then(|exe| app_bundle_from_executable(&exe));
        let axrel_program =
            axrel_program_path(bundle.as_deref(), AxrelPaths::default_for_build().home());
        let doctor_ok = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            tokio::task::spawn_blocking(move || {
                run_json_doctor(&axrel_program, &["doctor", "--json"])
            }),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .flatten();
        if doctor_ok != Some(true) {
            failures.push("axrel doctor".to_owned());
        }
        if !failures.is_empty() {
            let _ = app
                .notification()
                .builder()
                .title("Axrel post-upgrade self-check")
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
        let expected = option_env!("AXREL_UPDATER_PUBKEY")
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

    #[test]
    fn confirmed_version_check_rejects_changed_target() {
        assert!(confirmed_version_matches("1.0.0-alpha.2", "v1.0.0-alpha.2"));
        assert!(!confirmed_version_matches("1.0.0-alpha.1", "1.0.0-alpha.2"));
        assert!(!confirmed_version_matches("1.0.0", "1.0.0-alpha.1"));
    }

    #[test]
    fn axrel_program_prefers_bundle_then_home_bin_then_path() {
        let tmp = std::env::temp_dir().join(format!("axrel-updater-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let home = tmp.join("home");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        assert_eq!(axrel_program_path(None, &home), "axrel");
        std::fs::write(home.join("bin/axrel"), b"bin").unwrap();
        assert_eq!(
            axrel_program_path(None, &home),
            home.join("bin/axrel").display().to_string()
        );
        let bundle = tmp.join("Axrel.app");
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::write(bundle.join("Contents/MacOS/axrel"), b"bundle").unwrap();
        assert_eq!(
            axrel_program_path(Some(&bundle), &home),
            bundle.join("Contents/MacOS/axrel").display().to_string()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn run_json_doctor_ignores_stderr_noise() {
        let ok = run_json_doctor("sh", &["-c", "echo '{\"ok\":true}'; echo noise >&2"]);
        assert_eq!(ok, Some(true));
        let noisy_start = run_json_doctor("sh", &["-c", "echo noise >&2; echo '{\"ok\":true}'"]);
        assert_eq!(noisy_start, Some(true));
        let bad = run_json_doctor("sh", &["-c", "echo nope; echo '{\"ok\":true}' >&2"]);
        assert_eq!(bad, Some(false));
    }
}
