//! Supervisor for the thin Python `coffer-seatalk-bridge` WebSocket subprocess.

use std::process::Stdio;
use std::time::Duration;

use coffer_app::channel::ports::AdapterEvent;
use coffer_domain::channel::ChannelHealthState;
use coffer_ipc::channel::ChannelConfig;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::SeaTalkAdapter;
use crate::parse::parse_envelope;

/// Resolve the bridge program and arguments from channel config.
#[must_use]
pub fn bridge_command(config: &ChannelConfig) -> (String, Vec<String>) {
    let program = config
        .bridge_command
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "coffer-seatalk-bridge".to_owned());
    (program, config.bridge_args.clone())
}

enum FrameFlow {
    Continue,
    Break,
}

pub(crate) async fn run(adapter: &SeaTalkAdapter, events: mpsc::UnboundedSender<AdapterEvent>) {
    let mut attempt = 0u32;
    loop {
        let connected = run_once(adapter, &events, &mut attempt).await;
        let current = adapter.health.get().0;
        if !matches!(
            current,
            ChannelHealthState::Kicked
                | ChannelHealthState::Rejected
                | ChannelHealthState::SdkMissing
        ) {
            let detail = if connected {
                "SeaTalk bridge disconnected; reconnecting"
            } else {
                "SeaTalk bridge exited before connecting"
            };
            adapter.health.set(ChannelHealthState::NetworkError, detail);
        }
        let state = adapter.health.get().0;
        let wait = match state {
            ChannelHealthState::Kicked => 60,
            ChannelHealthState::Rejected | ChannelHealthState::SdkMissing => 30,
            _ => {
                let seconds = coffer_domain::channel::backoff_seconds(
                    ChannelHealthState::NetworkError,
                    attempt,
                );
                attempt = attempt.saturating_add(1);
                seconds
            }
        };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

async fn run_once(
    adapter: &SeaTalkAdapter,
    events: &mpsc::UnboundedSender<AdapterEvent>,
    attempt: &mut u32,
) -> bool {
    let (program, args) = bridge_command(&adapter.config);
    let mut command = Command::new(&program);
    command
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("LANG", "en_US.UTF-8")
        .env("PYTHONUNBUFFERED", "1");
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            adapter.health.set(
                ChannelHealthState::NetworkError,
                format!("failed to start SeaTalk bridge: {err}"),
            );
            return false;
        }
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill().await;
        return false;
    };
    let credentials = json!({
        "app_id": adapter.app_id,
        "app_secret": adapter.app_secret,
        "sdk_dir": adapter.config.sdk_dir.clone().unwrap_or_default(),
    });
    if stdin
        .write_all(format!("{}\n", credentials).as_bytes())
        .await
        .is_err()
    {
        let _ = child.kill().await;
        return false;
    }
    let _ = stdin.flush().await;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return false;
    };
    let mut lines = BufReader::new(stdout).lines();
    let mut connected = false;
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(frame) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        match handle_frame(adapter, &frame, events).await {
            FrameFlow::Continue => {
                if frame.get("type").and_then(Value::as_str) == Some("connected") {
                    connected = true;
                    *attempt = 0;
                }
            }
            FrameFlow::Break => break,
        }
    }
    drop(stdin);
    let _ = child.kill().await;
    let _ = child.wait().await;
    connected
}

async fn handle_frame(
    adapter: &SeaTalkAdapter,
    frame: &Value,
    events: &mpsc::UnboundedSender<AdapterEvent>,
) -> FrameFlow {
    let kind = frame.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "loaded" => {
            adapter
                .health
                .set(ChannelHealthState::Connecting, "SeaTalk SDK loaded");
            FrameFlow::Continue
        }
        "connected" => {
            adapter
                .health
                .set(ChannelHealthState::Connected, "SeaTalk connected");
            FrameFlow::Continue
        }
        "sdk_missing" => {
            let dir = frame.get("dir").and_then(Value::as_str).unwrap_or("");
            let detail = frame
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("SeaTalk SDK not found");
            adapter.health.set(
                ChannelHealthState::SdkMissing,
                format!("SeaTalk SDK missing in {dir}: {detail}"),
            );
            FrameFlow::Break
        }
        "rejected" => {
            let detail = frame
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("credentials rejected");
            adapter
                .health
                .set(ChannelHealthState::Rejected, adapter.sanitize(detail));
            FrameFlow::Break
        }
        "kick" | "kicked" => {
            let detail = frame
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("another connection registered");
            adapter
                .health
                .set(ChannelHealthState::Kicked, adapter.sanitize(detail));
            FrameFlow::Break
        }
        "ended" => {
            let reason = frame.get("reason").and_then(Value::as_str).unwrap_or("");
            let detail = frame
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("SeaTalk bridge ended");
            let state = if reason == "kicked" {
                ChannelHealthState::Kicked
            } else {
                ChannelHealthState::NetworkError
            };
            adapter.health.set(state, adapter.sanitize(detail));
            FrameFlow::Break
        }
        "event" => {
            if let Some(data) = frame.get("data") {
                if let Some(event) = parse_envelope(adapter, data).await {
                    let _ = events.send(event);
                }
            }
            FrameFlow::Continue
        }
        _ => FrameFlow::Continue,
    }
}
