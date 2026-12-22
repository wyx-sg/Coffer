//! Rust-side health watcher and deduplicated native notification state machine.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use coffer_infra::CofferPaths;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tauri::Emitter;
use tauri_plugin_notification::NotificationExt;
use tokio::net::UnixStream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transition {
    Alert {
        key: String,
        title: String,
        body: String,
    },
    Recover {
        key: String,
        title: String,
        body: String,
    },
    None,
}

#[derive(Default)]
pub struct HealthDeduper {
    active: HashMap<String, String>,
}

impl HealthDeduper {
    pub fn observe(&mut self, key: &str, degraded: Option<&str>) -> Transition {
        match (self.active.get(key).cloned(), degraded) {
            (None, Some(reason)) => {
                self.active.insert(key.to_owned(), reason.to_owned());
                Transition::Alert {
                    key: key.to_owned(),
                    title: format!("Coffer: {key}"),
                    body: reason.to_owned(),
                }
            }
            (Some(existing), Some(reason)) if existing != reason => {
                self.active.insert(key.to_owned(), reason.to_owned());
                Transition::Alert {
                    key: key.to_owned(),
                    title: format!("Coffer: {key}"),
                    body: reason.to_owned(),
                }
            }
            (Some(_), None) => {
                self.active.remove(key);
                Transition::Recover {
                    key: key.to_owned(),
                    title: format!("Coffer: {key} recovered"),
                    body: "The issue has recovered.".to_owned(),
                }
            }
            _ => Transition::None,
        }
    }
}

fn emit_transition(app: &tauri::AppHandle, transition: Transition) {
    match transition {
        Transition::Alert { title, body, .. } | Transition::Recover { title, body, .. } => {
            let _ = app.notification().builder().title(title).body(body).show();
        }
        Transition::None => {}
    }
}

#[derive(Debug, Default)]
struct SseParser {
    pending: Vec<u8>,
    event: String,
}

impl SseParser {
    fn feed(&mut self, chunk: &[u8]) -> Vec<(String, String)> {
        self.pending.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(idx) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line_bytes: Vec<u8> = self.pending.drain(..=idx).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                self.event.clear();
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("event:") {
                self.event = rest.trim().to_owned();
                continue;
            }
            if let Some(rest) = line.strip_prefix("data:") {
                events.push((self.event.clone(), rest.trim_start().to_owned()));
            }
        }
        if self.pending.len() > 64 * 1024 {
            self.pending.clear();
            self.event.clear();
        }
        events
    }
}

#[derive(Debug, PartialEq)]
enum SsePayload {
    Notification {
        title: String,
        text: String,
        resolved: bool,
    },
    KnowledgeChanged(Value),
    Ignore,
}

fn parse_sse_payload(event: &str, data: &str) -> SsePayload {
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return SsePayload::Ignore;
    };
    if event == "knowledge.changed" {
        return SsePayload::KnowledgeChanged(value);
    }
    if !event.is_empty() && event != "system_notification" {
        return SsePayload::Ignore;
    }
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Coffer notification")
        .to_owned();
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let resolved = value
        .get("resolved")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    SsePayload::Notification {
        title,
        text,
        resolved,
    }
}

fn handle_sse_event(app: &tauri::AppHandle, event: &str, data: &str) {
    match parse_sse_payload(event, data) {
        SsePayload::KnowledgeChanged(payload) => {
            let _ = app.emit("knowledge.changed", payload);
        }
        SsePayload::Notification {
            title,
            text,
            resolved,
        } => {
            let body = if resolved {
                format!("Recovered: {text}")
            } else {
                text
            };
            let _ = app.notification().builder().title(title).body(body).show();
        }
        SsePayload::Ignore => {}
    }
}

fn feed_event_chunk(app: &tauri::AppHandle, parser: &mut SseParser, chunk: &[u8]) {
    for (event, data) in parser.feed(chunk) {
        handle_sse_event(app, &event, &data);
    }
}

async fn consume_system_events(app: tauri::AppHandle) {
    loop {
        let paths = CofferPaths::default_for_build();
        let sock = if paths.admin_sock().exists() {
            paths.admin_sock()
        } else {
            paths.daemon_sock()
        };
        if let Ok(stream) = UnixStream::connect(&sock).await {
            let io = TokioIo::new(stream);
            if let Ok((mut sender, conn)) = hyper::client::conn::http1::handshake(io).await {
                let conn_task = tauri::async_runtime::spawn(async move {
                    let _ = conn.await;
                });
                let request = Request::builder()
                    .method("GET")
                    .uri("/v1/events")
                    .header("host", "localhost")
                    .header("accept", "text/event-stream")
                    .body(Full::new(Bytes::new()));
                if let Ok(request) = request
                    && let Ok(response) = sender.send_request(request).await
                {
                    let mut body = response.into_body();
                    let mut parser = SseParser::default();
                    while let Some(frame) = body.frame().await {
                        let Ok(frame) = frame else {
                            break;
                        };
                        if let Some(data) = frame.data_ref() {
                            feed_event_chunk(&app, &mut parser, data);
                        }
                    }
                }
                conn_task.abort();
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

pub fn spawn(app: tauri::AppHandle) {
    let sse_app = app.clone();
    tauri::async_runtime::spawn(async move {
        consume_system_events(sse_app).await;
    });
    tauri::async_runtime::spawn(async move {
        let mut deduper = HealthDeduper::default();
        let mut seen_approvals: HashSet<String> = HashSet::new();
        loop {
            let paths = CofferPaths::default_for_build();
            let sock = if paths.admin_sock().exists() {
                paths.admin_sock()
            } else {
                paths.daemon_sock()
            };
            let status =
                crate::uds_bridge::request_on_socket(&sock, "GET", "/v1/status", None, None).await;
            let healthy = status.as_ref().is_ok_and(|r| r.status == 200);
            let transition = deduper.observe(
                "daemon_health",
                (!healthy).then_some("Coffer daemon is unreachable"),
            );
            emit_transition(&app, transition);
            if healthy {
                if let Ok(resp) =
                    crate::uds_bridge::request_on_socket(&sock, "GET", "/v1/channels", None, None)
                        .await
                    && let Ok(value) = serde_json::from_str::<Value>(&resp.body)
                    && let Some(channels) = value.get("channels").and_then(Value::as_array)
                {
                    for channel in channels {
                        let uid = channel
                            .get("uid")
                            .and_then(Value::as_str)
                            .unwrap_or("channel");
                        let state = channel
                            .get("health_state")
                            .and_then(Value::as_str)
                            .unwrap_or("healthy");
                        let detail = channel
                            .get("health_detail")
                            .and_then(Value::as_str)
                            .unwrap_or("channel disconnected");
                        let key = format!("channel:{uid}");
                        let degraded = (state != "healthy").then_some(detail);
                        let transition = deduper.observe(&key, degraded);
                        emit_transition(&app, transition);
                    }
                }
                if let Ok(resp) =
                    crate::uds_bridge::request_on_socket(&sock, "GET", "/v1/approvals", None, None)
                        .await
                    && let Ok(value) = serde_json::from_str::<Value>(&resp.body)
                    && let Some(pending) = value.get("pending").and_then(Value::as_array)
                {
                    let mut pending_ids: HashSet<String> = HashSet::new();
                    for item in pending {
                        let id = item
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        if id.is_empty() {
                            continue;
                        }
                        pending_ids.insert(id.clone());
                        if !seen_approvals.insert(id) {
                            continue;
                        }
                        let tool = item.get("tool").and_then(Value::as_str).unwrap_or("tool");
                        let env = item.get("env").and_then(Value::as_str).unwrap_or("default");
                        let body = format!("{tool} ({env}) awaiting Touch ID approval");
                        let _ = app
                            .notification()
                            .builder()
                            .title("Coffer approval requested")
                            .body(body)
                            .show();
                    }
                    seen_approvals.retain(|id| pending_ids.contains(id));
                    if seen_approvals.len() > 1024 {
                        seen_approvals.clear();
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_knowledge_and_system_events_separately() {
        assert_eq!(
            parse_sse_payload(
                "knowledge.changed",
                r#"{"event":"knowledge.changed","reason":"external_change","added":1,"updated":0,"removed":0}"#
            ),
            SsePayload::KnowledgeChanged(serde_json::json!({
                "event": "knowledge.changed",
                "reason": "external_change",
                "added": 1,
                "updated": 0,
                "removed": 0
            }))
        );
        assert_eq!(
            parse_sse_payload(
                "system_notification",
                r#"{"title":"Alert","text":"Down","resolved":false}"#
            ),
            SsePayload::Notification {
                title: "Alert".to_owned(),
                text: "Down".to_owned(),
                resolved: false
            }
        );
        assert_eq!(
            parse_sse_payload("other.event", r#"{"title":"Ignored"}"#),
            SsePayload::Ignore
        );
    }

    #[test]
    fn preserves_split_multibyte_utf8_across_chunks() {
        let payload = r#"{"title":"警报","text":"中文消息","resolved":false}"#;
        let wire = format!("event: system_notification\ndata: {payload}\n\n");
        let cutoff = wire.find('警').unwrap() + 1;
        let (first, second) = wire.as_bytes().split_at(cutoff);
        let mut parser = SseParser::default();
        assert!(parser.feed(first).is_empty());
        let events = parser.feed(second);
        assert_eq!(events.len(), 1);
        let (event, data) = events.first().cloned().unwrap();
        assert_eq!(event, "system_notification");
        assert_eq!(data, payload);
        assert_eq!(
            parse_sse_payload(&event, &data),
            SsePayload::Notification {
                title: "警报".to_owned(),
                text: "中文消息".to_owned(),
                resolved: false,
            }
        );
    }

    #[test]
    fn alerts_once_and_recovers_once() {
        let mut deduper = HealthDeduper::default();
        assert!(matches!(
            deduper.observe("channel:a", Some("down")),
            Transition::Alert { .. }
        ));
        assert_eq!(deduper.observe("channel:a", Some("down")), Transition::None);
        assert!(matches!(
            deduper.observe("channel:a", None),
            Transition::Recover { .. }
        ));
        assert_eq!(deduper.observe("channel:a", None), Transition::None);
    }
}
