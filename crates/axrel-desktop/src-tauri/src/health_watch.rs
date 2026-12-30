//! Rust-side health watcher and deduplicated native notification state machine.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use axrel_infra::AxrelPaths;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tauri::Emitter;
use tauri_plugin_notification::NotificationExt;
use tokio::net::UnixStream;
use tokio::sync::Notify;

use crate::health_sse::{SseParser, SsePayload, parse_sse_payload};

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
                    title: format!("Axrel: {key}"),
                    body: reason.to_owned(),
                }
            }
            (Some(existing), Some(reason)) if existing != reason => {
                self.active.insert(key.to_owned(), reason.to_owned());
                Transition::Alert {
                    key: key.to_owned(),
                    title: format!("Axrel: {key}"),
                    body: reason.to_owned(),
                }
            }
            (Some(_), None) => {
                self.active.remove(key);
                Transition::Recover {
                    key: key.to_owned(),
                    title: format!("Axrel: {key} recovered"),
                    body: "The issue has recovered.".to_owned(),
                }
            }
            _ => Transition::None,
        }
    }

    pub fn prune_deleted_channels(&mut self, live_uids: &HashSet<String>) {
        self.active.retain(|key, _| {
            key.strip_prefix("channel:")
                .is_none_or(|uid| live_uids.contains(uid))
        });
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

async fn pump_sse_connection(app: &tauri::AppHandle, wake_notify: &Notify) {
    let paths = AxrelPaths::default_for_build();
    let sock = if paths.admin_sock().exists() {
        paths.admin_sock()
    } else {
        paths.daemon_sock()
    };
    let Ok(Ok(stream)) = (tokio::select! {
        () = wake_notify.notified() => return,
        res = tokio::time::timeout(Duration::from_secs(5), UnixStream::connect(&sock)) => res,
    }) else {
        return;
    };
    if axrel_infra::uds_auth::verify_daemon_peer(&stream).is_err() {
        return;
    }
    let Ok(Ok((mut sender, conn))) = (tokio::select! {
        () = wake_notify.notified() => return,
        res = tokio::time::timeout(Duration::from_secs(5), hyper::client::conn::http1::handshake(TokioIo::new(stream))) => res,
    }) else {
        return;
    };
    let conn_task = tauri::async_runtime::spawn(async move {
        let _ = conn.await;
    });
    let Ok(request) = Request::builder()
        .method("GET")
        .uri("/v1/events")
        .header("host", "localhost")
        .header("accept", "text/event-stream")
        .body(Full::new(Bytes::new()))
    else {
        conn_task.abort();
        return;
    };
    let response = tokio::select! {
        () = wake_notify.notified() => None,
        res = tokio::time::timeout(Duration::from_secs(10), sender.send_request(request)) => {
            res.ok().and_then(Result::ok)
        }
    };
    if let Some(response) = response {
        let mut body = response.into_body();
        let mut parser = SseParser::default();
        loop {
            tokio::select! {
                () = wake_notify.notified() => break,
                next = tokio::time::timeout(Duration::from_secs(90), body.frame()) => {
                    let Ok(Some(Ok(frame))) = next else { break; };
                    if let Some(data) = frame.data_ref() {
                        feed_event_chunk(app, &mut parser, data);
                    }
                }
            }
        }
    }
    conn_task.abort();
}

async fn consume_system_events(app: tauri::AppHandle, wake_notify: Arc<Notify>) {
    loop {
        pump_sse_connection(&app, &wake_notify).await;
        tokio::select! {
            () = wake_notify.notified() => {},
            () = tokio::time::sleep(Duration::from_secs(2)) => {},
        }
    }
}

pub fn spawn(app: tauri::AppHandle) {
    let wake_notify = Arc::new(Notify::new());
    let sse_app = app.clone();
    let sse_wake = Arc::clone(&wake_notify);
    tauri::async_runtime::spawn(async move {
        consume_system_events(sse_app, sse_wake).await;
    });
    tauri::async_runtime::spawn(async move {
        let mut deduper = HealthDeduper::default();
        let mut seen_approvals: HashSet<String> = HashSet::new();
        let tick = Duration::from_secs(5);
        let mut prev_mono = Instant::now();
        let mut prev_wall = SystemTime::now();
        loop {
            let paths = AxrelPaths::default_for_build();
            let sock = if paths.admin_sock().exists() {
                paths.admin_sock()
            } else {
                paths.daemon_sock()
            };
            let status =
                crate::uds_bridge::request_on_socket(&sock, "GET", "/v1/status", None, None).await;
            let healthy = status.as_ref().is_ok_and(|r| r.status == 200);
            let mut has_alert = !healthy;
            let transition = deduper.observe(
                "daemon_health",
                (!healthy).then_some("Axrel daemon is unreachable"),
            );
            emit_transition(&app, transition);
            if healthy {
                if let Ok(resp) =
                    crate::uds_bridge::request_on_socket(&sock, "GET", "/v1/channels", None, None)
                        .await
                    && let Ok(value) = serde_json::from_str::<Value>(&resp.body)
                    && let Some(channels) = value.get("channels").and_then(Value::as_array)
                {
                    let mut live_uids: HashSet<String> = HashSet::new();
                    for channel in channels {
                        let uid = channel
                            .get("uid")
                            .and_then(Value::as_str)
                            .unwrap_or("channel");
                        live_uids.insert(uid.to_owned());
                        let enabled = channel
                            .get("enabled")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        if !enabled {
                            // Intentionally disabled channels never trigger tray alerts or disconnect notifications.
                            emit_transition(&app, deduper.observe(&format!("channel:{uid}"), None));
                            continue;
                        }
                        let state = channel.get("health_state").cloned().and_then(|v| {
                            serde_json::from_value::<axrel_domain::channel::ChannelHealthState>(v)
                                .ok()
                        });
                        let detail = channel
                            .get("health_detail")
                            .and_then(Value::as_str)
                            .unwrap_or("channel disconnected");
                        let degraded = state
                            .is_some_and(axrel_domain::channel::ChannelHealthState::is_attention)
                            .then_some(detail);
                        if degraded.is_some() {
                            has_alert = true;
                        }
                        emit_transition(&app, deduper.observe(&format!("channel:{uid}"), degraded));
                    }
                    deduper.prune_deleted_channels(&live_uids);
                }
                if let Ok(resp) =
                    crate::uds_bridge::request_on_socket(&sock, "GET", "/v1/approvals", None, None)
                        .await
                    && let Ok(value) = serde_json::from_str::<Value>(&resp.body)
                    && let Some(pending) = value.get("pending").and_then(Value::as_array)
                {
                    if !pending.is_empty() {
                        has_alert = true;
                    }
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
                            .title("Axrel approval requested")
                            .body(body)
                            .show();
                    }
                    seen_approvals.retain(|id| pending_ids.contains(id));
                    if seen_approvals.len() > 1024 {
                        seen_approvals.clear();
                    }
                }
            }
            crate::tray::set_alert_state(&app, has_alert);
            tokio::time::sleep(tick).await;
            let now_mono = Instant::now();
            let now_wall = SystemTime::now();
            let mono_delta = now_mono.saturating_duration_since(prev_mono);
            let wall_delta = now_wall.duration_since(prev_wall).ok();
            prev_mono = now_mono;
            prev_wall = now_wall;
            if wake_drift_detected(wall_delta, mono_delta, tick) {
                wake_notify.notify_waiters();
            }
        }
    });
}

fn wake_drift_detected(wall_delta: Option<Duration>, mono_delta: Duration, tick: Duration) -> bool {
    let threshold = Duration::from_secs(15);
    wall_delta.is_some_and(|w| w.saturating_sub(mono_delta) >= threshold)
        || mono_delta.saturating_sub(tick) >= threshold
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn detects_wake_drift_on_wall_clock_jump() {
        let tick = Duration::from_secs(5);
        assert!(!wake_drift_detected(
            Some(Duration::from_secs(5)),
            tick,
            tick
        ));
        assert!(wake_drift_detected(
            Some(Duration::from_secs(45)),
            tick,
            tick
        ));
    }
}
