//! External knowledge-directory watcher: debounced mtime scan -> `knowledge.changed` SSE.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use coffer_infra::kb_watch::{KnowledgeSnapshot, diff_snapshots, snapshot_knowledge};

use crate::DaemonState;
use crate::notifications::KnowledgeChangedEvent;

const DEFAULT_WATCH_MS: u64 = 500;

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn watch_interval() -> Duration {
    let millis = std::env::var("COFFER_KNOWLEDGE_WATCH_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_WATCH_MS);
    Duration::from_millis(millis.max(100))
}

async fn scan(root: PathBuf) -> KnowledgeSnapshot {
    tokio::task::spawn_blocking(move || snapshot_knowledge(&root))
        .await
        .unwrap_or_default()
}

fn emit_change(
    state: &DaemonState,
    previous: &KnowledgeSnapshot,
    next: &KnowledgeSnapshot,
) -> bool {
    let diff = diff_snapshots(previous, next);
    if diff.is_empty() {
        return false;
    }
    state
        .notifications
        .publish_knowledge_changed(KnowledgeChangedEvent {
            event: "knowledge.changed".to_owned(),
            reason: "external_change".to_owned(),
            at: now_epoch(),
            added: diff.added,
            updated: diff.updated,
            removed: diff.removed,
        })
}

pub fn spawn(state: &Arc<DaemonState>) {
    let supervisor = Arc::clone(&state.supervisor);
    let state = Arc::clone(state);
    supervisor.spawn(async move {
        run_loop(state).await;
    });
}

async fn run_loop(state: Arc<DaemonState>) {
    let root = state.paths.knowledge_dir();
    let mut last = scan(root.clone()).await;
    let mut pending: Option<KnowledgeSnapshot> = None;
    let mut ticker = tokio::time::interval(watch_interval());
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let next = scan(root.clone()).await;
        if next == last {
            pending = None;
            continue;
        }
        match pending.take() {
            Some(previous) if previous == next => {
                let index = Arc::clone(&state.kb_index);
                let sync_root = root.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = index.sync(&sync_root);
                })
                .await;
                let _ = emit_change(&state, &last, &next);
                last = next;
            }
            _ => {
                pending = Some(next);
            }
        }
    }
}
