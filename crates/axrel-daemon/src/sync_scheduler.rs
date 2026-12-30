//! Supervised auto-sync scheduler: debounce file changes (30s) + periodic fetch (10m).

use std::sync::Arc;
use std::time::Duration;

use axrel_infra::AxrelPaths;
use axrel_infra::sync::{round, scan, state};
use axrel_ipc::SyncRunRequest;

use crate::DaemonState;
use crate::sync_handlers::{key_fingerprint, record_sync_round_db};

const TICK_SECONDS: u64 = 10;
const DEBOUNCE_SECONDS: i64 = 30;
const INTERVAL_SECONDS: i64 = 600;

fn paused_now(local: &state::SyncLocalState, now: i64) -> bool {
    local.paused || local.paused_until.is_some_and(|until| until > now)
}

fn backoff_seconds(failures: u32) -> i64 {
    match failures {
        0 => 0,
        1 => 60,
        2 => 300,
        3 => 900,
        _ => 3600,
    }
}

pub fn spawn(state: &Arc<DaemonState>) {
    let supervisor = Arc::clone(&state.supervisor);
    let state = Arc::clone(state);
    supervisor.spawn_cooperative(move |shutdown_rx| async move {
        run_loop(state, shutdown_rx).await;
    });
}

async fn load_state_blocking(paths: AxrelPaths) -> state::SyncLocalState {
    tokio::task::spawn_blocking(move || state::load_state(&paths))
        .await
        .unwrap_or_default()
}

async fn vault_mtime_blocking(paths: AxrelPaths) -> u128 {
    tokio::task::spawn_blocking(move || scan::vault_mtime_ns(&paths.vault_dir()))
        .await
        .unwrap_or(0)
}

async fn run_loop(state: Arc<DaemonState>, mut shutdown_rx: tokio::sync::watch::Receiver<bool>) {
    let mut ticker = tokio::time::interval(Duration::from_secs(TICK_SECONDS));
    let paths = state.paths.clone();
    let mut last_mtime = 0u128;
    let mut last_change_at = 0i64;
    let mut last_auto_run = state::now_epoch();
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
                continue;
            }
            _ = ticker.tick() => {}
        }
        if *shutdown_rx.borrow() {
            break;
        }
        let local = load_state_blocking(paths.clone()).await;
        let now = state::now_epoch();
        let active = local
            .remote
            .as_deref()
            .is_some_and(|remote| !remote.trim().is_empty())
            && local.auto_sync
            && !paused_now(&local, now)
            && !axrel_infra::sync::rotate::rotation_marker_path(&paths).exists();
        if !active {
            last_change_at = 0;
            last_auto_run = now;
            continue;
        }
        let current_mtime = vault_mtime_blocking(paths.clone()).await;
        if current_mtime != last_mtime {
            last_mtime = current_mtime;
            last_change_at = now;
        }
        let backoff = backoff_seconds(local.consecutive_failures);
        let debounce_due = last_change_at > 0
            && now.saturating_sub(last_change_at) >= DEBOUNCE_SECONDS.max(backoff);
        let interval_due = now.saturating_sub(last_auto_run) >= INTERVAL_SECONDS.max(backoff);
        if !(debounce_due || interval_due) {
            continue;
        }
        let lock = Arc::clone(&state.sync_lock);
        let Ok(_guard) = lock.try_lock() else {
            continue;
        };
        let fp = key_fingerprint(&state);
        let secrets = Arc::clone(&state.secrets);
        let run_paths = paths.clone();
        let trigger = if debounce_due {
            "file_changes"
        } else {
            "interval"
        };
        let request = SyncRunRequest {
            dry_run: false,
            actor: Some("scheduler".to_owned()),
            trigger: Some(trigger.to_owned()),
        };
        let run_result = tokio::task::spawn_blocking(move || {
            round::run_round(&run_paths, &secrets, &fp, &request)
        })
        .await;
        if let Ok(Ok(response)) = run_result {
            record_sync_round_db(&state, &response.round, &response.files).await;
            if response.round.files_in > 0 {
                crate::proxy_runtime::refresh_proxy_config(&state);
                state.mcp_cache.invalidate_all();
            }
        }
        last_change_at = 0;
        last_auto_run = state::now_epoch();
        last_mtime = vault_mtime_blocking(paths.clone()).await;
    }
}
