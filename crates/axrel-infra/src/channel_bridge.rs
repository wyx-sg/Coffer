//! Generic external channel bridge adapter: bidirectional NDJSON over a local
//! plugin subprocess (zero Keychain entitlements, environment whitelist).

use std::process::Stdio;
use std::time::Duration;

use axrel_app::channel::ports::{
    AdapterCapabilities, AdapterEvent, BoxFuture, ChannelAdapter, HealthCell, ThreadMessageData,
};
use axrel_domain::channel::{
    ChannelHealthState, ChatKind, ChoiceButton, InboundMessage, SentMessage,
};
use axrel_ipc::channel::ChannelConfig;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{Mutex, mpsc};

const MAX_BRIDGE_LINE_BYTES: usize = 4 * 1024 * 1024;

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
                    format!("bridge frame exceeded {max_bytes} bytes"),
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

pub struct ExternalBridgeAdapter {
    config: ChannelConfig,
    health: HealthCell,
    stdin: Mutex<Option<ChildStdin>>,
}

impl ExternalBridgeAdapter {
    #[must_use]
    pub fn new(config: ChannelConfig, health: HealthCell) -> Self {
        Self {
            config,
            health,
            stdin: Mutex::new(None),
        }
    }
}

impl ChannelAdapter for ExternalBridgeAdapter {
    fn channel_uid(&self) -> &str {
        &self.config.uid
    }

    fn platform_label(&self) -> &'static str {
        "ExternalBridge"
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities::default()
    }

    fn health_cell(&self) -> HealthCell {
        self.health.clone()
    }

    fn run(&self, events: mpsc::UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut attempt = 0u32;
            loop {
                let Some(program) = self.config.bridge_command.clone() else {
                    self.health.set(
                        ChannelHealthState::Rejected,
                        "external bridge has no command configured",
                    );
                    return;
                };
                self.health
                    .set(ChannelHealthState::Connecting, "starting external bridge");
                let mut command = Command::new(&program);
                command
                    .args(&self.config.bridge_args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                    .env("LANG", "en_US.UTF-8");
                let mut child = match command.spawn() {
                    Ok(child) => child,
                    Err(err) => {
                        self.health.set(
                            ChannelHealthState::NetworkError,
                            format!("failed to start external bridge: {err}"),
                        );
                        let wait = axrel_domain::channel::backoff_seconds(
                            ChannelHealthState::NetworkError,
                            attempt,
                        );
                        attempt = attempt.saturating_add(1);
                        tokio::time::sleep(Duration::from_secs(wait)).await;
                        continue;
                    }
                };
                *self.stdin.lock().await = child.stdin.take();
                let Some(stdout) = child.stdout.take() else {
                    let _ = child.kill().await;
                    return;
                };
                let connected_at = std::time::Instant::now();
                self.health
                    .set(ChannelHealthState::Connected, "external bridge connected");
                let mut reader = BufReader::new(stdout);
                while let Ok(Some(line)) =
                    read_bounded_line(&mut reader, MAX_BRIDGE_LINE_BYTES).await
                {
                    let Ok(event) = serde_json::from_str::<Value>(line.trim()) else {
                        continue;
                    };
                    if let Some(message) = inbound_from_event(&self.config, &event) {
                        let _ = events.send(AdapterEvent::Message(message));
                    }
                }
                let _ = child.kill().await;
                let _ = child.wait().await;
                *self.stdin.lock().await = None;
                if axrel_domain::channel::stable_resets_backoff(connected_at.elapsed().as_secs()) {
                    attempt = 0;
                }
                self.health.set(
                    ChannelHealthState::NetworkError,
                    "external bridge exited; restarting",
                );
                let wait = axrel_domain::channel::backoff_seconds(
                    ChannelHealthState::NetworkError,
                    attempt,
                );
                attempt = attempt.saturating_add(1);
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
        })
    }

    fn send_text(
        &self,
        _chat_kind: &str,
        chat_id: &str,
        thread_id: &str,
        markdown: &str,
        _buttons: Option<Vec<ChoiceButton>>,
        _reply_to: Option<&str>,
    ) -> BoxFuture<'_, Result<SentMessage, String>> {
        let chat_id = chat_id.to_owned();
        let thread_id = thread_id.to_owned();
        let markdown = markdown.to_owned();
        Box::pin(async move {
            let target = if thread_id.is_empty() {
                chat_id
            } else {
                thread_id
            };
            let line = json!({
                "channel": self.config.name,
                "thread_id": target,
                "text": markdown,
            });
            let mut guard = self.stdin.lock().await;
            let Some(stdin) = guard.as_mut() else {
                return Err("external bridge is not running".to_owned());
            };
            tokio::time::timeout(
                Duration::from_secs(10),
                stdin.write_all(format!("{line}\n").as_bytes()),
            )
            .await
            .map_err(|_| "external bridge write timed out".to_owned())?
            .map_err(|e| format!("external bridge write failed: {e}"))?;
            stdin
                .flush()
                .await
                .map_err(|e| format!("external bridge flush failed: {e}"))?;
            Ok(SentMessage::single(String::new()))
        })
    }

    fn update_card(
        &self,
        _chat_kind: &str,
        _chat_id: &str,
        _message_id: &str,
        _markdown: &str,
        _buttons: Vec<ChoiceButton>,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("external bridge does not support card updates".to_owned()) })
    }

    fn send_typing(
        &self,
        _chat_id: &str,
        _thread_id: &str,
        _chat_kind: &str,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn set_reaction(
        &self,
        _chat_id: &str,
        _message_id: &str,
        _emoji: &str,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn delete_message(
        &self,
        _chat_id: &str,
        _message_id: &str,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("external bridge does not support deleting".to_owned()) })
    }

    fn create_topic(&self, _chat_id: &str, _title: &str) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async { Err("external bridge does not support threads".to_owned()) })
    }

    fn send_media(
        &self,
        _chat_kind: &str,
        _chat_id: &str,
        _thread_id: &str,
        _path: &str,
        _caption: Option<&str>,
        _as_photo: bool,
    ) -> BoxFuture<'_, Result<SentMessage, String>> {
        Box::pin(async { Err("external bridge does not support media".to_owned()) })
    }

    fn fetch_thread(
        &self,
        _chat_id: &str,
        _thread_id: &str,
        _chat_kind: &str,
    ) -> BoxFuture<'_, Result<Vec<ThreadMessageData>, String>> {
        Box::pin(async { Err("external bridge does not support history".to_owned()) })
    }
}

fn inbound_from_event(config: &ChannelConfig, event: &Value) -> Option<InboundMessage> {
    let text = event.get("text").and_then(Value::as_str)?.to_owned();
    let sender_id = event
        .get("sender_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if sender_id.trim().is_empty() {
        return None;
    }
    let thread_id = event
        .get("thread_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let group_id = event
        .get("group_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let raw_kind = event
        .get("chat_kind")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase());
    let chat_id = event
        .get("chat_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| group_id.map(str::to_owned))
        .unwrap_or_else(|| {
            if thread_id.is_empty() {
                sender_id.clone()
            } else {
                thread_id.clone()
            }
        });
    let chat_kind = match raw_kind.as_deref() {
        Some("group" | "supergroup" | "channel") => ChatKind::Group,
        Some("direct" | "dm" | "private") => ChatKind::Direct,
        _ if group_id.is_some() || chat_id != sender_id => ChatKind::Group,
        _ => ChatKind::Direct,
    };
    let addressed = event
        .get("addressed")
        .and_then(Value::as_bool)
        .unwrap_or(chat_kind == ChatKind::Direct);
    Some(InboundMessage {
        channel_uid: config.uid.clone(),
        chat_id,
        chat_kind,
        sender_id: sender_id.clone(),
        sender_display: event
            .get("sender_display")
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or(sender_id),
        sender_mention_id: String::new(),
        sender_mention_email: String::new(),
        text,
        platform_message_id: String::new(),
        thread_id,
        addressed,
        quoted_message_id: String::new(),
        quoted_text: String::new(),
        forwarded_texts: Vec::new(),
        attachments: Vec::new(),
        is_forward: false,
        is_voice: false,
        timestamp: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel_store::default_channel;

    #[test]
    fn inbound_from_event_parses_group_and_direct_chat_kinds() {
        let cfg = default_channel("ch-b", "bridge", "external_bridge");
        let group = inbound_from_event(
            &cfg,
            &json!({
                "chat_kind": "group",
                "group_id": "g-1",
                "sender_id": "u-1",
                "text": "hello group"
            }),
        )
        .unwrap();
        assert_eq!(group.chat_kind, ChatKind::Group);
        assert_eq!(group.chat_id, "g-1");
        assert!(!group.addressed);

        let direct = inbound_from_event(
            &cfg,
            &json!({
                "sender_id": "u-1",
                "text": "hello dm"
            }),
        )
        .unwrap();
        assert_eq!(direct.chat_kind, ChatKind::Direct);
        assert!(direct.addressed);
    }

    #[tokio::test]
    async fn bounded_line_reader_rejects_oversized_bridge_frame() {
        let mut reader = BufReader::new(std::io::Cursor::new(b"0123456789\n".to_vec()));
        let err = read_bounded_line(&mut reader, 8).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
