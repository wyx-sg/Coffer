//! Supervised system sleep/wake self-healing watcher.
//!
//! Detects lid-close / sleep-wake events via portable monotonic vs wall-clock drift.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use axrel_infra::providers::load_all_providers;
use axrel_infra::sync::{round, state as sync_state};
use axrel_ipc::SyncRunRequest;
use serde_json::json;

use crate::DaemonState;
use crate::sync_handlers::{key_fingerprint, record_sync_round_db};

const DEFAULT_TICK_SECS: u64 = 5;
const WAKE_DRIFT_THRESHOLD: Duration = Duration::from_secs(15);
const POST_WAKE_SYNC_DEBOUNCE: Duration = Duration::from_secs(5);

/// Returns `true` when elapsed wall-clock time jumped ahead of monotonic time by at least
/// `threshold` (macOS `CLOCK_UPTIME_RAW` pauses during sleep), OR when a single tick itself
/// stretched by at least `threshold` beyond `tick` (platforms whose monotonic clock ticks
/// during sleep). Backward wall-clock jumps (`wall_delta == None`) are ignored.
#[must_use]
pub fn detect_wake_drift(
    wall_delta: Option<Duration>,
    mono_delta: Duration,
    tick: Duration,
    threshold: Duration,
) -> bool {
    if let Some(wall) = wall_delta
        && wall.saturating_sub(mono_delta) >= threshold
    {
        return true;
    }
    mono_delta.saturating_sub(tick) >= threshold
}

pub fn spawn(state: &Arc<DaemonState>) {
    let tick_secs = std::env::var("AXREL_WAKE_CHECK_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_TICK_SECS);
    if tick_secs == 0 {
        return;
    }
    let supervisor = Arc::clone(&state.supervisor);
    let state = Arc::clone(state);
    supervisor.spawn_cooperative(move |shutdown_rx| async move {
        run_loop(state, Duration::from_secs(tick_secs), shutdown_rx).await;
    });
}

async fn sleep_or_shutdown(
    duration: Duration,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> bool {
    if *shutdown_rx.borrow() {
        return true;
    }
    tokio::select! {
        _ = shutdown_rx.changed() => *shutdown_rx.borrow(),
        () = tokio::time::sleep(duration) => *shutdown_rx.borrow(),
    }
}

async fn run_loop(
    state: Arc<DaemonState>,
    tick: Duration,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let mut prev_mono = Instant::now();
    let mut prev_wall = SystemTime::now();
    loop {
        if sleep_or_shutdown(tick, &mut shutdown_rx).await {
            break;
        }
        let now_mono = Instant::now();
        let now_wall = SystemTime::now();
        let mono_delta = now_mono.saturating_duration_since(prev_mono);
        let wall_delta = now_wall.duration_since(prev_wall).ok();
        prev_mono = now_mono;
        prev_wall = now_wall;

        if !detect_wake_drift(wall_delta, mono_delta, tick, WAKE_DRIFT_THRESHOLD) {
            continue;
        }
        let wall_secs = wall_delta.map(|d| d.as_secs()).unwrap_or(0);
        axrel_infra::logging::append_daemon_log(
            &state.paths,
            "INFO",
            "wake_watch",
            "system wake detected; refreshing connections, providers, and sync",
            json!({
                "wall_delta_secs": wall_secs,
                "mono_delta_secs": mono_delta.as_secs(),
            }),
            "wake-recovery",
        );
        recover_after_wake(&state, &mut shutdown_rx).await;
        if *shutdown_rx.borrow() {
            break;
        }
        // Re-anchor clocks after recovery so recovery duration is not mistaken for another sleep.
        prev_mono = Instant::now();
        prev_wall = SystemTime::now();
    }
}

async fn recover_after_wake(
    state: &Arc<DaemonState>,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) {
    // 1. Refresh potentially half-open upstream pools & managed proxy config.
    state.mcp_http_pool.invalidate_all().await;
    let _ = state.mcp_stdio_pool.reclaim_idle().await;
    crate::proxy_runtime::refresh_proxy_config(state);

    // 2. Allow network stack a brief moment to settle, then run lightweight provider probes.
    if sleep_or_shutdown(Duration::from_secs(2), shutdown_rx).await {
        return;
    }
    let enabled_providers: Vec<String> = load_all_providers(&state.paths.vault_dir())
        .map(|list| {
            list.into_iter()
                .filter(|p| p.enabled.unwrap_or(true))
                .map(|p| p.name)
                .collect()
        })
        .unwrap_or_default();
    for name in enabled_providers {
        if *shutdown_rx.borrow() {
            return;
        }
        let _ = crate::proxy_runtime::probe_provider_by_name(state, &name).await;
    }

    // 3. Debounced Sync check when auto-sync is configured and not paused.
    if sleep_or_shutdown(POST_WAKE_SYNC_DEBOUNCE, shutdown_rx).await {
        return;
    }
    let paths = state.paths.clone();
    let local = tokio::task::spawn_blocking(move || sync_state::load_state(&paths))
        .await
        .unwrap_or_default();
    let now = sync_state::now_epoch();
    let paused = local.paused || local.paused_until.is_some_and(|until| until > now);
    let configured = local
        .remote
        .as_deref()
        .is_some_and(|remote| !remote.trim().is_empty());
    if !configured
        || !local.auto_sync
        || paused
        || axrel_infra::sync::rotate::rotation_marker_path(&state.paths).exists()
    {
        return;
    }
    let lock = Arc::clone(&state.sync_lock);
    let Ok(_guard) = lock.try_lock() else {
        return;
    };
    let fp = key_fingerprint(state);
    let secrets = Arc::clone(&state.secrets);
    let run_paths = state.paths.clone();
    let request = SyncRunRequest {
        dry_run: false,
        actor: Some("wake_recovery".to_owned()),
        trigger: Some("system_wake".to_owned()),
    };
    let run_result =
        tokio::task::spawn_blocking(move || round::run_round(&run_paths, &secrets, &fp, &request))
            .await;
    if let Ok(Ok(response)) = run_result {
        record_sync_round_db(state, &response.round, &response.files).await;
        if response.round.files_in > 0 {
            crate::proxy_runtime::refresh_proxy_config(state);
            state.mcp_cache.invalidate_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_wall_clock_sleep_jump_and_ignores_normal_or_backward_ticks() {
        let tick = Duration::from_secs(5);
        let threshold = Duration::from_secs(15);
        // Normal 5s tick
        assert!(!detect_wake_drift(
            Some(Duration::from_secs(5)),
            Duration::from_secs(5),
            tick,
            threshold
        ));
        // Minor NTP step (+3s)
        assert!(!detect_wake_drift(
            Some(Duration::from_secs(8)),
            Duration::from_secs(5),
            tick,
            threshold
        ));
        // Backward NTP step
        assert!(!detect_wake_drift(
            None,
            Duration::from_secs(5),
            tick,
            threshold
        ));
        // macOS sleep: monotonic stayed at 5s while wall jumped 90s
        assert!(detect_wake_drift(
            Some(Duration::from_secs(95)),
            Duration::from_secs(5),
            tick,
            threshold
        ));
        // Monotonic clock that advanced across sleep (both 60s on a 5s tick)
        assert!(detect_wake_drift(
            Some(Duration::from_secs(60)),
            Duration::from_secs(60),
            tick,
            threshold
        ));
    }
}
