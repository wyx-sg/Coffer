//! System notification dedup hub, SSE `/v1/events` stream and handler.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

#[derive(Debug, Clone, serde::Serialize)]
pub struct KnowledgeChangedEvent {
    pub event: String,
    pub reason: String,
    pub at: i64,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

#[derive(Debug, Clone)]
pub enum HubEvent {
    System(SystemNotificationEvent),
    Knowledge(KnowledgeChangedEvent),
}

impl HubEvent {
    #[must_use]
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::System(_) => "system_notification",
            Self::Knowledge(_) => "knowledge.changed",
        }
    }

    fn frame(&self) -> Option<String> {
        let payload = match self {
            Self::System(event) => serde_json::to_string(event).ok()?,
            Self::Knowledge(event) => serde_json::to_string(event).ok()?,
        };
        Some(format!("event: {}\ndata: {payload}\n\n", self.event_name()))
    }
}

const MAX_ACTIVE_DEDUP: usize = 1024;
const DEDUP_TTL_SECS: u64 = 300;
const SUBSCRIBER_STALE_SECS: u64 = 45;
const SSE_KEEPALIVE_SECS: u64 = 15;

pub struct NotificationHub {
    active: Mutex<HashMap<String, Instant>>,
    subscribers: Mutex<HashMap<u64, Instant>>,
    next_subscriber: AtomicU64,
    tx: broadcast::Sender<HubEvent>,
}

fn dedup_ttl() -> Duration {
    let secs = std::env::var("COFFER_NOTIFY_DEDUP_TTL_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEDUP_TTL_SECS);
    Duration::from_secs(secs.max(1))
}

impl NotificationHub {
    #[must_use]
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(64);
        Self {
            active: Mutex::new(HashMap::new()),
            subscribers: Mutex::new(HashMap::new()),
            next_subscriber: AtomicU64::new(1),
            tx,
        }
    }

    #[must_use]
    pub fn has_subscribers(&self) -> bool {
        let Ok(mut map) = self.subscribers.lock() else {
            return false;
        };
        let stale = Duration::from_secs(SUBSCRIBER_STALE_SECS);
        map.retain(|_, seen| seen.elapsed() < stale);
        !map.is_empty()
    }

    pub fn unsubscribe(&self, id: u64) {
        if let Ok(mut map) = self.subscribers.lock() {
            map.remove(&id);
        }
    }

    pub fn touch_subscriber(&self, id: u64) {
        if let Ok(mut map) = self.subscribers.lock()
            && let Some(seen) = map.get_mut(&id)
        {
            *seen = Instant::now();
        }
    }

    pub fn publish(&self, event: SystemNotificationEvent) -> bool {
        self.tx.send(HubEvent::System(event)).is_ok()
    }

    pub fn publish_knowledge_changed(&self, event: KnowledgeChangedEvent) -> bool {
        self.tx.send(HubEvent::Knowledge(event)).is_ok()
    }

    pub fn notify_system(&self, req: &SystemNotificationRequest) -> SystemNotificationResponse {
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
                let published = self.publish(SystemNotificationEvent {
                    event: "system_notification".to_owned(),
                    title: title.clone(),
                    text: text.clone(),
                    key: Some(key_value.clone()),
                    resolved: true,
                });
                return SystemNotificationResponse {
                    accepted: true,
                    deduped: false,
                    delivered_to_gui: published && self.has_subscribers(),
                };
            }
            let mut active = match self.active.lock() {
                Ok(guard) => guard,
                Err(_) => {
                    return SystemNotificationResponse {
                        accepted: false,
                        deduped: false,
                        delivered_to_gui: false,
                    };
                }
            };
            let ttl = dedup_ttl();
            active.retain(|_, created| created.elapsed() < ttl);
            if active.contains_key(key_value) {
                return SystemNotificationResponse {
                    accepted: true,
                    deduped: true,
                    delivered_to_gui: false,
                };
            }
            if active.len() >= MAX_ACTIVE_DEDUP
                && let Some(oldest) = active
                    .iter()
                    .min_by_key(|(_, created)| **created)
                    .map(|(k, _)| k.clone())
            {
                active.remove(&oldest);
            }
            active.insert(key_value.clone(), Instant::now());
        }
        let published = self.publish(SystemNotificationEvent {
            event: "system_notification".to_owned(),
            title: title.clone(),
            text: text.clone(),
            key: key.clone(),
            resolved: false,
        });
        SystemNotificationResponse {
            accepted: true,
            deduped: false,
            delivered_to_gui: published && self.has_subscribers(),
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

/// Wait for SIGINT or SIGTERM (Unix) so every entrypoint shares one signal policy.
pub async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

pub(crate) async fn wait_for_shutdown(rx: &mut tokio::sync::watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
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
    let id = hub.next_subscriber.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = hub.subscribers.lock() {
        map.insert(id, Instant::now());
    }
    let rx = hub.tx.subscribe();
    let shutdown_rx = state.subscribe_shutdown();
    let guard = SubscriptionGuard {
        hub: Arc::clone(&hub),
        id,
    };
    let stream = futures_util::stream::unfold(
        (
            rx,
            shutdown_rx,
            guard,
            tokio::time::interval(Duration::from_secs(SSE_KEEPALIVE_SECS)),
        ),
        |(mut rx, mut shutdown_rx, guard, mut ticker)| async move {
            loop {
                if *shutdown_rx.borrow() {
                    return None;
                }
                tokio::select! {
                    result = rx.recv() => match result {
                        Ok(event) => {
                            guard.hub.touch_subscriber(guard.id);
                            if let Some(frame) = event.frame() {
                                return Some((Ok::<Bytes, Infallible>(Bytes::from(frame)), (rx, shutdown_rx, guard, ticker)));
                            }
                            continue;
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => return None,
                    },
                    _ = wait_for_shutdown(&mut shutdown_rx) => return None,
                    _ = ticker.tick() => {
                        guard.hub.touch_subscriber(guard.id);
                        return Some((Ok::<Bytes, Infallible>(Bytes::from_static(b": keepalive\n\n")), (rx, shutdown_rx, guard, ticker)));
                    }
                }
            }
        },
    );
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
    id: u64,
}

impl Drop for SubscriptionGuard {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.id);
    }
}
