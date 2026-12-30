//! Supervisor for the thin Python `axrel-seatalk-bridge` WebSocket subprocess.

use std::process::Stdio;
use std::time::{Duration, Instant};

use axrel_app::channel::ports::AdapterEvent;
use axrel_domain::channel::{ChannelHealthState, stable_resets_backoff};
use axrel_ipc::channel::ChannelConfig;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::SeaTalkAdapter;
use crate::parse::parse_envelope;

const MAX_WS_LINE_BYTES: usize = 4 * 1024 * 1024;

async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<String>> {
    let mut out = Vec::new();
    loop {
        let (consume_len, saw_newline) = {
            let buf = reader.fill_buf().await?;
            if buf.is_empty() {
                if out.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(String::from_utf8_lossy(&out).into_owned()));
            }
            let newline = buf.iter().position(|&b| b == b'\n');
            let len = newline.unwrap_or(buf.len());
            if out.len().saturating_add(len) > max_bytes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("seatalk bridge frame exceeded {max_bytes} bytes"),
                ));
            }
            if let Some(chunk) = buf.get(..len) {
                out.extend_from_slice(chunk);
            }
            (if newline.is_some() { len + 1 } else { len }, newline)
        };
        reader.consume(consume_len);
        if saw_newline.is_some() {
            if out.ends_with(b"\r") {
                out.pop();
            }
            return Ok(Some(String::from_utf8_lossy(&out).into_owned()));
        }
    }
}

/// Resolve the bridge program and arguments from channel config.
#[must_use]
pub fn bridge_command(config: &ChannelConfig) -> (String, Vec<String>) {
    let program = config
        .bridge_command
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "axrel-seatalk-bridge".to_owned());
    (program, config.bridge_args.clone())
}

enum FrameFlow {
    Continue,
    Break,
}

struct RunOutcome {
    connected: bool,
    alive_seconds: u64,
}

pub(crate) async fn run(adapter: &SeaTalkAdapter, events: mpsc::UnboundedSender<AdapterEvent>) {
    let mut attempt = 0u32;
    loop {
        let outcome = run_once(adapter, &events).await;
        if outcome.connected && stable_resets_backoff(outcome.alive_seconds) {
            attempt = 0;
        }
        let current = adapter.health.get().0;
        if !matches!(
            current,
            ChannelHealthState::Kicked
                | ChannelHealthState::Rejected
                | ChannelHealthState::SdkMissing
        ) {
            let detail = if outcome.connected {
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
                let seconds = axrel_domain::channel::backoff_seconds(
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
) -> RunOutcome {
    let (program, args) = bridge_command(&adapter.config);
    let mut command = Command::new(&program);
    command
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env_clear()
        .env(
            "PATH",
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
        )
        .env("LANG", "en_US.UTF-8")
        .env("PYTHONUNBUFFERED", "1");
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            adapter.health.set(
                ChannelHealthState::NetworkError,
                format!("failed to start SeaTalk bridge: {err}"),
            );
            return RunOutcome {
                connected: false,
                alive_seconds: 0,
            };
        }
    };
    struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            if let Some(handle) = self.0.take() {
                handle.abort();
            }
        }
    }
    let _stderr_guard = AbortOnDrop(child.stderr.take().map(|stderr| {
        let health = adapter.health.clone();
        let secret = adapter.app_secret.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            while let Ok(Some(line)) = read_bounded_line(&mut reader, MAX_WS_LINE_BYTES).await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let sanitized = if secret.is_empty() {
                    trimmed.to_owned()
                } else {
                    trimmed.replace(&secret, "***")
                };
                eprintln!("seatalk-bridge: {sanitized}");
                health.push_diagnostic(format!("bridge stderr: {sanitized}"));
            }
        })
    }));
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill().await;
        return RunOutcome {
            connected: false,
            alive_seconds: 0,
        };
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
        return RunOutcome {
            connected: false,
            alive_seconds: 0,
        };
    }
    let _ = stdin.flush().await;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return RunOutcome {
            connected: false,
            alive_seconds: 0,
        };
    };
    let mut reader = BufReader::new(stdout);
    let mut connected = false;
    let mut connected_at: Option<Instant> = None;
    while let Ok(Some(line)) = read_bounded_line(&mut reader, MAX_WS_LINE_BYTES).await {
        let Ok(frame) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        match handle_frame(adapter, &frame, events).await {
            FrameFlow::Continue => {
                if frame.get("type").and_then(Value::as_str) == Some("connected") {
                    connected = true;
                    connected_at = Some(Instant::now());
                }
            }
            FrameFlow::Break => break,
        }
    }
    drop(stdin);
    let _ = child.kill().await;
    let _ = child.wait().await;
    RunOutcome {
        connected,
        alive_seconds: connected_at
            .map(|started| started.elapsed().as_secs())
            .unwrap_or(0),
    }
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
            if let Some(data) = frame.get("data")
                && let Some(event) = parse_envelope(adapter, data).await
            {
                let _ = events.send(event);
            }
            FrameFlow::Continue
        }
        _ => FrameFlow::Continue,
    }
}
