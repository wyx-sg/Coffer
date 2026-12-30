//! Daemon-side managed `axrel-proxy` subprocess supervisor using anonymous
//! `socketpair()` control/telemetry frames, exponential backoff restarts and
//! degraded-state reporting.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axrel_app::supervisor::TaskSupervisor;
use tokio::net::UnixStream;
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

use crate::env_hardening::STRIPPED_PROXY_ENV_VARS;
use crate::parent_death::{clear_cloexec, create_socketpair, unix_stream_from_raw_fd};
use crate::paths::AxrelPaths;
use crate::proxy::ProviderRoute;
use crate::proxy_protocol::{ProxyControlMessage, ProxyEvent, RouteSpec, read_frame, write_frame};
use crate::proxy_tokens::{ProxyRuntimeState, clear_proxy_state, write_proxy_state};
use crate::sqlite::{ProxyUsageRecord, RunsDb};

#[derive(Debug, Clone)]
pub struct ProxyRuntimeConfig {
    pub listen_addr: String,
    pub local_tokens: HashMap<String, String>,
    pub routes: HashMap<String, ProviderRoute>,
}

impl ProxyRuntimeConfig {
    fn to_control(&self) -> ProxyControlMessage {
        let routes = self
            .routes
            .iter()
            .map(|(k, r)| {
                (
                    k.clone(),
                    RouteSpec {
                        name: r.name.clone(),
                        upstream_base: r.upstream_base.clone(),
                        api_key: r.api_key.clone(),
                        auth_mode: r.auth_mode,
                    },
                )
            })
            .collect();
        ProxyControlMessage::ConfigSnapshot {
            listen_addr: self.listen_addr.clone(),
            local_tokens: self.local_tokens.clone(),
            routes,
        }
    }
}

pub struct ProxyManager {
    paths: AxrelPaths,
    supervisor: Arc<TaskSupervisor>,
    db: RunsDb,
    config_tx: watch::Sender<Option<ProxyRuntimeConfig>>,
    bound_addr: Arc<Mutex<Option<String>>>,
}

impl ProxyManager {
    #[must_use]
    pub fn new(paths: AxrelPaths, supervisor: Arc<TaskSupervisor>, db: RunsDb) -> Self {
        let (config_tx, _) = watch::channel(None);
        Self {
            paths,
            supervisor,
            db,
            config_tx,
            bound_addr: Arc::new(Mutex::new(None)),
        }
    }

    pub fn start(self: &Arc<Self>) {
        let paths = self.paths.clone();
        let db = self.db.clone();
        let config_rx = self.config_tx.subscribe();
        let bound = Arc::clone(&self.bound_addr);
        let shutdown_rx = self.supervisor.shutdown_signal();
        self.supervisor.spawn(async move {
            supervisor_loop(paths, db, config_rx, bound, shutdown_rx).await;
        });
    }

    pub fn update_config(&self, config: ProxyRuntimeConfig) {
        let _ = self.config_tx.send_replace(Some(config));
    }

    /// Actual bound address reported by the child (`None` until Ready).
    #[must_use]
    pub fn bound_addr(&self) -> Option<String> {
        self.bound_addr.lock().ok().and_then(|guard| guard.clone())
    }

    /// Read persisted runtime state for `axrel status`/`doctor`.
    #[must_use]
    pub fn status(&self) -> Option<ProxyRuntimeState> {
        let raw = std::fs::read_to_string(self.paths.local_dir().join("proxy.json")).ok()?;
        serde_json::from_str(&raw).ok()
    }
}

async fn supervisor_loop(
    paths: AxrelPaths,
    db: RunsDb,
    mut config_rx: watch::Receiver<Option<ProxyRuntimeConfig>>,
    bound: Arc<Mutex<Option<String>>>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut failures: Vec<Instant> = Vec::new();
    loop {
        let maybe_config = {
            let guard = config_rx.borrow();
            guard.clone()
        };
        let Some(initial_config) = maybe_config else {
            if config_rx.changed().await.is_err() {
                return;
            }
            continue;
        };
        let local_dir = paths.local_dir();
        let Some(bin) = locate_proxy_binary() else {
            set_state(
                &local_dir,
                &bound,
                ProxyRuntimeState {
                    pid: 0,
                    bound_addr: String::new(),
                    status: "degraded".to_owned(),
                    degraded_reason: Some("axrel-proxy binary not found next to axrel".to_owned()),
                },
            );
            if config_rx.changed().await.is_err() {
                return;
            }
            continue;
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        let session_result = run_child_session(
            &bin,
            initial_config,
            &mut config_rx,
            &mut shutdown_rx,
            &db,
            &local_dir,
            &bound,
            deadline,
        )
        .await;
        clear_bound(&bound);
        clear_proxy_state(&local_dir);
        if session_result.is_ok() {
            return;
        }
        if let Some(err) = session_result.err() {
            let _ = err;
        }
        let now = Instant::now();
        failures.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        failures.push(now);
        let degraded = failures.len() >= 5;
        let reason = if degraded {
            "proxy restarted 5 times within 60s; running degraded".to_owned()
        } else {
            format!("proxy exited; restarting ({} failures/60s)", failures.len())
        };
        set_state(
            &local_dir,
            &bound,
            ProxyRuntimeState {
                pid: 0,
                bound_addr: String::new(),
                status: if degraded { "degraded" } else { "restarting" }.to_owned(),
                degraded_reason: Some(reason),
            },
        );
        if config_rx.has_changed().unwrap_or(false) {
            continue;
        }
        let backoff = if degraded {
            Duration::from_secs(10)
        } else {
            match failures.len() {
                0 | 1 => Duration::from_millis(500),
                2 => Duration::from_secs(1),
                3 => Duration::from_secs(2),
                _ => Duration::from_secs(5),
            }
        };
        tokio::select! {
            _ = tokio::time::sleep(backoff) => {}
            res = config_rx.changed() => { if res.is_err() { return; } }
            _ = shutdown_rx.changed() => { if *shutdown_rx.borrow() { return; } }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::cognitive_complexity)]
async fn run_child_session(
    bin: &PathBuf,
    initial_config: ProxyRuntimeConfig,
    config_rx: &mut watch::Receiver<Option<ProxyRuntimeConfig>>,
    shutdown_rx: &mut watch::Receiver<bool>,
    db: &RunsDb,
    local_dir: &std::path::Path,
    bound: &Arc<Mutex<Option<String>>>,
    ready_deadline: Instant,
) -> Result<(), String> {
    let (parent_fd, child_fd) = create_socketpair().map_err(|e| e.to_string())?;
    // Own the child fd for the duration of the parent-side setup/spawn so any
    // early `?` return closes it instead of leaking a descriptor.
    #[cfg(unix)]
    let child_guard = {
        use std::os::fd::FromRawFd;
        // SAFETY: `child_fd` was just created by `create_socketpair` and is exclusively owned here until drop.
        #[allow(unsafe_code)]
        unsafe {
            std::os::fd::OwnedFd::from_raw_fd(child_fd)
        }
    };
    let std_stream = unix_stream_from_raw_fd(parent_fd).map_err(|e| e.to_string())?;
    std_stream
        .set_nonblocking(true)
        .map_err(|e| e.to_string())?;
    let mut cmd = Command::new(bin);
    cmd.arg("--control-fd")
        .arg(child_fd.to_string())
        .arg("--parent-pid")
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for var in STRIPPED_PROXY_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.env_remove("AXREL_TEST_KEY_HEX");
    #[cfg(unix)]
    {
        // Safety: pre_exec only clears FD_CLOEXEC in the forked child before exec.
        #[allow(unsafe_code)]
        unsafe {
            cmd.pre_exec(move || {
                clear_cloexec(child_fd);
                Ok(())
            });
        }
    }
    let mut child = cmd.spawn().map_err(|e| format!("spawn axrel-proxy: {e}"))?;
    #[cfg(unix)]
    drop(child_guard);
    let tokio_stream = UnixStream::from_std(std_stream).map_err(|e| e.to_string())?;
    let (mut reader, mut writer) = tokio::io::split(tokio_stream);
    let mut config = initial_config;
    tokio::time::timeout(
        Duration::from_secs(3),
        write_frame(&mut writer, &config.to_control()),
    )
    .await
    .map_err(|_| "initial config frame write timed out".to_owned())?
    .map_err(|e| e.to_string())?;
    let reader_supervisor = Arc::new(TaskSupervisor::new());
    let (event_tx, mut event_rx) = mpsc::channel::<Result<ProxyEvent, String>>(64);
    reader_supervisor.spawn(async move {
        loop {
            match read_frame::<_, ProxyEvent>(&mut reader).await {
                Ok(event) => {
                    if event_tx.send(Ok(event)).await.is_err() {
                        return;
                    }
                }
                Err(err) => {
                    let _ = event_tx.send(Err(err.to_string())).await;
                    return;
                }
            }
        }
    });

    let mut ready = false;
    let ready_sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(ready_deadline));
    tokio::pin!(ready_sleep);
    loop {
        tokio::select! {
            evt = event_rx.recv() => {
                match evt {
                    Some(Ok(ProxyEvent::Ready { bound_addr })) => {
                        ready = true;
                        if let Ok(mut guard) = bound.lock() {
                            *guard = Some(bound_addr.clone());
                        }
                        set_state(local_dir, bound, ProxyRuntimeState {
                            pid: child.id().unwrap_or(0),
                            bound_addr,
                            status: "running".to_owned(),
                            degraded_reason: None,
                        });
                    }
                    Some(Ok(ProxyEvent::Usage(record))) => {
                        crate::provider_health::record_usage_and_observe_health(db, record).await;
                    }
                    Some(Err(message)) => {
                        reader_supervisor.shutdown_all().await;
                        let _ = child.kill().await;
                        return Err(message);
                    }
                    None => {
                        reader_supervisor.shutdown_all().await;
                        let _ = child.kill().await;
                        return Err("proxy control channel closed".to_owned());
                    }
                }
            }
            status = child.wait() => {
                reader_supervisor.shutdown_all().await;
                let code = status.map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
                return Err(format!("proxy exited with status {code}"));
            }
            res = config_rx.changed() => {
                if res.is_err() {
                    reader_supervisor.shutdown_all().await;
                    let _ = child.kill().await;
                    return Ok(());
                }
                let maybe_updated = {
                    let guard = config_rx.borrow();
                    guard.clone()
                };
                if let Some(updated) = maybe_updated {
                    config = updated;
                    let push = tokio::time::timeout(Duration::from_secs(3), write_frame(&mut writer, &config.to_control())).await;
                    if !matches!(push, Ok(Ok(()))) {
                        reader_supervisor.shutdown_all().await;
                        let _ = child.kill().await;
                        return Err("failed to push config snapshot".to_owned());
                    }
                }
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    let _ = tokio::time::timeout(Duration::from_millis(500), write_frame(&mut writer, &ProxyControlMessage::Shutdown)).await;
                    let _ = tokio::time::timeout(Duration::from_millis(800), child.wait()).await;
                    reader_supervisor.shutdown_all().await;
                    let _ = child.kill().await;
                    return Ok(());
                }
            }
            _ = &mut ready_sleep, if !ready => {
                reader_supervisor.shutdown_all().await;
                let _ = child.kill().await;
                return Err("proxy did not report Ready in time".to_owned());
            }
        }
    }
}

fn set_state(
    local_dir: &std::path::Path,
    bound: &Arc<Mutex<Option<String>>>,
    state: ProxyRuntimeState,
) {
    if !state.bound_addr.is_empty()
        && let Ok(mut guard) = bound.lock()
    {
        *guard = Some(state.bound_addr.clone());
    }
    let _ = write_proxy_state(local_dir, &state);
}

fn clear_bound(bound: &Arc<Mutex<Option<String>>>) {
    if let Ok(mut guard) = bound.lock() {
        *guard = None;
    }
}

fn locate_proxy_binary() -> Option<PathBuf> {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    if let Ok(explicit) = std::env::var("AXREL_PROXY_BIN")
        && !explicit.trim().is_empty()
    {
        let path = PathBuf::from(explicit);
        return path.is_file().then_some(path);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidate = dir.join("axrel-proxy");
    candidate.is_file().then_some(candidate)
}

/// Convenience helper for in-process tests/telemetry: convert a usage record's
/// connection failure into an optional provider health observation timestamp.
#[must_use]
pub fn usage_failed_connect(record: &ProxyUsageRecord) -> bool {
    record.connect_error
}
