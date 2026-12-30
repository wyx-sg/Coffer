//! Zero-Keychain-entitlement `axrel-proxy` child process.
//! Receives configuration snapshots over an anonymous `socketpair()` control fd,
//! never reads API keys from disk or SQLite, and exits when the parent dies.

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axrel_infra::parent_death::{spawn_parent_death_watch, unix_stream_from_raw_fd};
use axrel_infra::proxy::{ProviderRoute, ProxyConfig, ProxyState, serve_proxy_on_listener};
use axrel_infra::proxy_protocol::{
    ProxyControlMessage, ProxyEvent, RouteSpec, read_frame, write_frame,
};
use tokio::net::{TcpListener, UnixStream};
use tokio::sync::{mpsc, watch};

struct Args {
    control_fd: i32,
    parent_pid: i32,
}

fn parse_args() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let mut control_fd: Option<i32> = None;
    let mut parent_pid: Option<i32> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--control-fd" => {
                let value = args.next().ok_or("missing --control-fd value")?;
                control_fd = Some(value.parse::<i32>().map_err(|_| "invalid --control-fd")?);
            }
            "--parent-pid" => {
                let value = args.next().ok_or("missing --parent-pid value")?;
                parent_pid = Some(value.parse::<i32>().map_err(|_| "invalid --parent-pid")?);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Args {
        control_fd: control_fd.ok_or("--control-fd is required")?,
        parent_pid: parent_pid.ok_or("--parent-pid is required")?,
    })
}

fn route_map(routes: HashMap<String, RouteSpec>) -> HashMap<String, ProviderRoute> {
    routes
        .into_iter()
        .map(|(key, spec)| {
            (
                key,
                ProviderRoute {
                    name: spec.name,
                    upstream_base: spec.upstream_base,
                    api_key: spec.api_key,
                    auth_mode: spec.auth_mode,
                },
            )
        })
        .collect()
}

fn main() -> ExitCode {
    axrel_infra::env_hardening::strip_untrusted_proxy_env();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("axrel-proxy: runtime init failed: {err}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("axrel-proxy: {err}");
            ExitCode::from(1)
        }
    }
}

async fn run() -> Result<(), String> {
    let args = parse_args()?;
    let std_stream = unix_stream_from_raw_fd(args.control_fd).map_err(|e| e.to_string())?;
    std_stream
        .set_nonblocking(true)
        .map_err(|e| e.to_string())?;
    let stream = UnixStream::from_std(std_stream).map_err(|e| e.to_string())?;
    let (mut reader, mut writer) = tokio::io::split(stream);

    let first: ProxyControlMessage = read_frame(&mut reader).await.map_err(|e| e.to_string())?;
    let ProxyControlMessage::ConfigSnapshot {
        listen_addr,
        local_tokens,
        routes,
    } = first
    else {
        return Err("expected initial ConfigSnapshot".to_owned());
    };
    let initial_config = ProxyConfig {
        local_tokens,
        routes: route_map(routes),
    };
    let listener = TcpListener::bind(&listen_addr)
        .await
        .map_err(|e| format!("bind {listen_addr}: {e}"))?;
    let bound_addr = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .to_string();

    let (event_tx, mut event_rx) = mpsc::channel::<ProxyEvent>(1024);
    let sink_tx = event_tx.clone();
    let state = Arc::new(ProxyState::new_with_listen_addr(
        initial_config.clone(),
        Some(Arc::new(move |record| {
            let _ = sink_tx.try_send(ProxyEvent::Usage(record));
        })),
        Some(&bound_addr),
    ));
    write_frame(&mut writer, &ProxyEvent::Ready { bound_addr })
        .await
        .map_err(|e| e.to_string())?;

    // Outgoing event pump (Usage frames).
    let writer_task = tokio::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            if write_frame(&mut writer, &event).await.is_err() {
                break;
            }
        }
    });

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let parent_shutdown = shutdown_tx.clone();
    let parent_rx = spawn_parent_death_watch(args.parent_pid);

    let state_for_control = Arc::clone(&state);
    let mut current_config = initial_config;
    let mut current_listen = listen_addr;
    let control = async move {
        loop {
            match read_frame::<_, ProxyControlMessage>(&mut reader).await {
                Ok(ProxyControlMessage::ConfigSnapshot {
                    listen_addr,
                    local_tokens,
                    routes,
                }) => {
                    update_config(
                        &state_for_control,
                        &mut current_config,
                        &mut current_listen,
                        listen_addr,
                        local_tokens,
                        routes,
                    );
                }
                Ok(ProxyControlMessage::Shutdown) | Err(_) => {
                    let _ = shutdown_tx.send(true);
                    return;
                }
            }
        }
    };
    let parent_watch = async move {
        let mut rx = parent_rx;
        loop {
            if *rx.borrow() {
                let _ = parent_shutdown.send(true);
                return;
            }
            if rx.changed().await.is_err() {
                let _ = parent_shutdown.send(true);
                return;
            }
        }
    };

    let serve = serve_proxy_on_listener(listener, state, async move {
        let mut rx = shutdown_rx;
        loop {
            if *rx.borrow() {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    });
    tokio::pin!(serve);
    tokio::pin!(control);
    tokio::pin!(parent_watch);
    let serve_result = tokio::select! {
        res = &mut serve => res.map_err(|e| e.to_string()),
        _ = &mut control => match tokio::time::timeout(Duration::from_secs(5), &mut serve).await {
            Ok(res) => res.map_err(|e| e.to_string()),
            Err(_) => Ok(()),
        },
        _ = &mut parent_watch => match tokio::time::timeout(Duration::from_secs(2), &mut serve).await {
            Ok(res) => res.map_err(|e| e.to_string()),
            Err(_) => Ok(()),
        },
    };
    serve_result?;
    drop(event_tx);
    let _ = tokio::time::timeout(Duration::from_millis(200), writer_task).await;
    Ok(())
}

fn update_config(
    state: &Arc<ProxyState>,
    current_config: &mut ProxyConfig,
    current_listen: &mut String,
    listen_addr: String,
    local_tokens: HashMap<String, String>,
    routes: HashMap<String, RouteSpec>,
) {
    // Listen address rebinding is intentionally ignored; routes/tokens hot swap.
    *current_listen = listen_addr;
    current_config.local_tokens = local_tokens;
    current_config.routes = route_map(routes);
    state.update_config(current_config.clone());
}
