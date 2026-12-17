//! System notification dedup hub, SSE `/v1/events` stream and handler.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use coffer_ipc::{SystemNotificationRequest, SystemNotificationResponse};
use tokio::sync::broadcast;

use crate::DaemonState;

#[derive(Debug, Clone, serde::Serialize)]
pub struct SystemNotificationEvent {
    pub event: String,
    pub title: String,
    pub text: String,
    pub key: Option<String>,
    pub resolved: bool,
}

pub struct NotificationEntry;

pub struct NotificationHub {
    active: Mutex<HashMap<String, NotificationEntry>>,
    subscribers: AtomicUsize,
    tx: broadcast::Sender<SystemNotificationEvent>,
}

impl NotificationHub {
    #[must_use]
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(64);
        Self {
            active: Mutex::new(HashMap::new()),
            subscribers: AtomicUsize::new(0),
            tx,
        }
    }

    #[must_use]
    pub fn has_subscribers(&self) -> bool {
        self.subscribers.load(Ordering::Relaxed) > 0
    }

    pub fn unsubscribe(&self) {
        let _ = self
            .subscribers
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(v.saturating_sub(1))
            });
    }

    pub fn publish(&self, event: SystemNotificationEvent) -> bool {
        self.tx.send(event).is_ok()
    }

    pub fn notify_system(&self, req: &SystemNotificationRequest) -> SystemNotificationResponse {
        let delivered_to_gui = self.has_subscribers();
        let title = clean_text(&req.title, 160, "Coffer");
        let text = clean_text(&req.text, 1000, "");
        let key = req
            .key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(|k| k.chars().take(128).collect::<String>());
        if let Some(ref key_value) = key {
            if req.resolved {
                if let Ok(mut active) = self.active.lock() {
                    active.remove(key_value);
                }
                let _ = self.publish(SystemNotificationEvent {
                    event: "system_notification".to_owned(),
                    title: title.clone(),
                    text: text.clone(),
                    key: Some(key_value.clone()),
                    resolved: true,
                });
                return SystemNotificationResponse {
                    accepted: true,
                    deduped: false,
                    delivered_to_gui,
                };
            }
            let mut active = match self.active.lock() {
                Ok(guard) => guard,
                Err(_) => {
                    return SystemNotificationResponse {
                        accepted: false,
                        deduped: false,
                        delivered_to_gui,
                    };
                }
            };
            if active.contains_key(key_value) {
                return SystemNotificationResponse {
                    accepted: true,
                    deduped: true,
                    delivered_to_gui,
                };
            }
            active.insert(key_value.clone(), NotificationEntry);
        }
        let _ = self.publish(SystemNotificationEvent {
            event: "system_notification".to_owned(),
            title: title.clone(),
            text: text.clone(),
            key: key.clone(),
            resolved: false,
        });
        SystemNotificationResponse {
            accepted: true,
            deduped: false,
            delivered_to_gui,
        }
    }
}

impl Default for NotificationHub {
    fn default() -> Self {
        Self::new()
    }
}

pub fn clean_text(raw: &str, max: usize, fallback: &str) -> String {
    let filtered: String = raw.chars().filter(|c| !c.is_control()).take(max).collect();
    let trimmed = filtered.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub async fn handle_system_notification(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SystemNotificationRequest>,
) -> Response {
    let resp = state.notifications.notify_system(&req);
    let _ = state.db.record_audit(coffer_infra::sqlite::AuditRecord {
        actor: "system".to_owned(),
        action: "notification.system".to_owned(),
        target: req.key.clone().unwrap_or_default(),
        outcome: if resp.deduped { "deduped" } else { "accepted" }.to_owned(),
        detail: clean_text(&req.title, 80, ""),
    });
    Json(resp).into_response()
}

pub async fn handle_events(State(state): State<Arc<DaemonState>>) -> Response {
    let hub = Arc::clone(&state.notifications);
    let rx = hub.subscribe_rx();
    let guard = SubscriptionGuard {
        hub: Arc::clone(&hub),
    };
    let stream = futures_util::stream::unfold((rx, guard), |(mut rx, guard)| async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    let data = serde_json::to_string(&event).unwrap_or_else(|_| "{}".to_owned());
                    let frame = format!("event: system_notification\ndata: {data}\n\n");
                    return Some((Ok::<Bytes, Infallible>(Bytes::from(frame)), (rx, guard)));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::CONNECTION, "keep-alive")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub struct SubscriptionGuard {
    hub: Arc<NotificationHub>,
}

impl Drop for SubscriptionGuard {
    fn drop(&mut self) {
        self.hub.unsubscribe();
    }
}

impl NotificationHub {
    pub fn subscribe_rx(&self) -> broadcast::Receiver<SystemNotificationEvent> {
        self.subscribers.fetch_add(1, Ordering::Relaxed);
        self.tx.subscribe()
    }
}
