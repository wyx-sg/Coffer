//! Reliable daemon restart helper for the tray context menu.
//!
//! Handles both LaunchAgent-managed daemons (`launchctl kickstart -k`) and
//! standalone daemons (graceful `/v1/admin/shutdown`, exit wait, respawn via
//! `Axrel --daemon`, and UDS `/v1/status` readiness verification).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axrel_infra::{AxrelPaths, launch_agent, reconciler};
use tauri_plugin_notification::NotificationExt;

static RESTART_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct RestartGuard;

impl RestartGuard {
    fn try_acquire() -> Option<Self> {
        RESTART_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for RestartGuard {
    fn drop(&mut self) {
        RESTART_IN_FLIGHT.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartStrategy {
    LaunchAgent,
    GracefulRespawn,
}

#[must_use]
pub fn choose_restart_strategy(
    launch_agent_installed: bool,
    is_release_macos: bool,
) -> RestartStrategy {
    if launch_agent_installed && is_release_macos {
        RestartStrategy::LaunchAgent
    } else {
        RestartStrategy::GracefulRespawn
    }
}

fn active_socket(paths: &AxrelPaths) -> PathBuf {
    if paths.admin_sock().exists() {
        paths.admin_sock()
    } else {
        paths.daemon_sock()
    }
}

async fn status_ready(paths: &AxrelPaths) -> bool {
    let sock = active_socket(paths);
    crate::uds_bridge::request_on_socket(&sock, "GET", "/v1/status", None, None)
        .await
        .is_ok_and(|resp| resp.status == 200)
}

async fn wait_for_exit(paths: &AxrelPaths, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !status_ready(paths).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    !status_ready(paths).await
}

async fn wait_for_ready(paths: &AxrelPaths, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if status_ready(paths).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

fn spawn_detached_daemon(program: &PathBuf) -> Result<(), String> {
    let mut child = Command::new(program)
        .arg("--daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("failed to spawn {} --daemon: {err}", program.display()))?;
    // Reap the spawned child when it eventually exits so Axrel.app leaves zero zombies.
    tokio::task::spawn_blocking(move || {
        let _ = child.wait();
    });
    Ok(())
}

async fn perform_restart() -> Result<(), String> {
    let paths = AxrelPaths::default_for_build();
    let user_home = reconciler::user_home_dir();
    let (p_status, h_status) = (paths.clone(), user_home.clone());
    let svc = tokio::task::spawn_blocking(move || launch_agent::status(&p_status, &h_status))
        .await
        .map_err(|e| e.to_string())?;
    let is_release_macos = cfg!(all(target_os = "macos", not(debug_assertions)));

    if choose_restart_strategy(svc.installed, is_release_macos) == RestartStrategy::LaunchAgent {
        let p = paths.clone();
        let h = user_home.clone();
        let kicked = tokio::task::spawn_blocking(move || launch_agent::restart(&p, &h))
            .await
            .map_err(|e| e.to_string())?;
        if kicked.is_ok() && wait_for_ready(&paths, Duration::from_secs(8)).await {
            return Ok(());
        }
    }

    // Graceful shutdown of any currently running daemon.
    let sock = active_socket(&paths);
    let _ = crate::uds_bridge::request_on_socket(
        &sock,
        "POST",
        "/v1/admin/shutdown",
        Some("{}".to_owned()),
        None,
    )
    .await;
    let _ = wait_for_exit(&paths, Duration::from_secs(5)).await;

    // If launchd did not automatically bring it back, spawn `Axrel --daemon` directly.
    if !wait_for_ready(&paths, Duration::from_millis(600)).await {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        spawn_detached_daemon(&exe)?;
    }

    if wait_for_ready(&paths, Duration::from_secs(8)).await {
        Ok(())
    } else {
        Err("Axrel daemon did not become ready on UDS after restart".to_owned())
    }
}

pub fn spawn_ensure_running(app: tauri::AppHandle) {
    let Some(guard) = RestartGuard::try_acquire() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let paths = AxrelPaths::default_for_build();
        if status_ready(&paths).await {
            return;
        }
        let user_home = reconciler::user_home_dir();
        let (p_status, h_status) = (paths.clone(), user_home.clone());
        let Ok(svc) =
            tokio::task::spawn_blocking(move || launch_agent::status(&p_status, &h_status)).await
        else {
            return;
        };
        let is_release_macos = cfg!(all(target_os = "macos", not(debug_assertions)));
        if choose_restart_strategy(svc.installed, is_release_macos) == RestartStrategy::LaunchAgent
        {
            let p = paths.clone();
            let h = user_home.clone();
            if tokio::task::spawn_blocking(move || launch_agent::restart(&p, &h))
                .await
                .is_ok_and(|res| res.is_ok())
                && wait_for_ready(&paths, Duration::from_secs(6)).await
            {
                crate::tray::set_alert_state(&app, false);
                return;
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            let _ = spawn_detached_daemon(&exe);
            if wait_for_ready(&paths, Duration::from_secs(8)).await {
                crate::tray::set_alert_state(&app, false);
            }
        }
    });
}

pub fn spawn_restart(app: tauri::AppHandle) {
    let Some(guard) = RestartGuard::try_acquire() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let result = perform_restart().await;
        match result {
            Ok(()) => {
                crate::tray::set_alert_state(&app, false);
                let _ = app
                    .notification()
                    .builder()
                    .title("Axrel daemon restarted")
                    .body("Daemon is online and ready.")
                    .show();
            }
            Err(err) => {
                crate::tray::set_alert_state(&app, true);
                let _ = app
                    .notification()
                    .builder()
                    .title("Axrel daemon restart failed")
                    .body(err)
                    .show();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_strategy_prefers_launch_agent_only_when_installed_in_release() {
        assert_eq!(
            choose_restart_strategy(true, true),
            RestartStrategy::LaunchAgent
        );
        assert_eq!(
            choose_restart_strategy(false, true),
            RestartStrategy::GracefulRespawn
        );
        assert_eq!(
            choose_restart_strategy(true, false),
            RestartStrategy::GracefulRespawn
        );
        assert_eq!(
            choose_restart_strategy(false, false),
            RestartStrategy::GracefulRespawn
        );
    }
}
