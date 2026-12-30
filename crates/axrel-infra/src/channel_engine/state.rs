//! Shared runtime state and event types for the per-channel engine.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use axrel_app::channel::ports::{ChannelAdapter, HealthCell};
use axrel_app::channel::tools::TurnRegistry;
use axrel_domain::channel::{ChatKind, InboundMessage};
use axrel_ipc::channel::ChannelConfig;
use tokio::sync::{mpsc, oneshot};

use super::turn_task::TurnOutcome;
use crate::bindings_store::BindingsStore;
use crate::secret_store::SecretStore;
use crate::sqlite::RunsDb;
use crate::sqlite_channels::ConversationRow;
use axrel_app::channel::pairing::PairingHub;

pub(super) enum EngineEvent {
    TurnFinished {
        chat_id: String,
        thread_key: String,
        run_id: u64,
        outcome: TurnOutcome,
    },
    BurstFlush {
        chat_id: String,
        thread_key: String,
        generation: u64,
    },
}

pub(super) struct BurstBuffer {
    pub(super) items: Vec<InboundMessage>,
    pub(super) read_only: bool,
    pub(super) generation: u64,
}

pub(super) struct RunningTurn {
    pub(super) run_id: u64,
    pub(super) cancel: Option<oneshot::Sender<()>>,
    pub(super) context: TurnContextData,
    pub(super) is_rewrite: bool,
    pub(super) original_reply: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct TurnContextData {
    pub(super) chat_id: String,
    pub(super) thread_key: String,
    pub(super) send_thread_id: String,
    pub(super) chat_kind: ChatKind,
    pub(super) reply_to: Option<String>,
    pub(super) sender_display: String,
    pub(super) sender_mention_id: String,
    pub(super) conversation_id: String,
    pub(super) agent: String,
    pub(super) model: String,
    pub(super) cwd: String,
    pub(super) turn_token: String,
    pub(super) read_only: bool,
}

pub(super) struct SessionState {
    pub(super) chat_kind: ChatKind,
    pub(super) platform_thread_id: String,
    pub(super) closed: bool,
    pub(super) parallel_ordinal: Option<i64>,
    pub(super) parallel_title: Option<String>,
    pub(super) active_conv: Option<ConversationRow>,
    pub(super) preferred_agent: Option<String>,
    pub(super) preferred_model: Option<String>,
    pub(super) preferred_cwd: Option<String>,
    pub(super) running: Option<RunningTurn>,
    pub(super) queue: VecDeque<Vec<InboundMessage>>,
    pub(super) held: VecDeque<Vec<InboundMessage>>,
    pub(super) last_reply_ids: Vec<String>,
    pub(super) last_active_at: i64,
}

pub(super) const MAX_SESSIONS: usize = 512;
pub(super) const SESSION_IDLE_TTL_SECONDS: i64 = 24 * 3600;

pub(super) struct EngineState {
    pub(super) sessions: HashMap<(String, String), SessionState>,
    pub(super) bursts: HashMap<(String, String), BurstBuffer>,
    pub(super) chat_next_ordinal: HashMap<String, i64>,
    pub(super) seq: u64,
}

impl EngineState {
    /// Evict closed/inactive sessions and enforce the memory cap without
    /// dropping sessions that still own a running turn or queued messages.
    pub(super) fn evict_sessions(&mut self, now: i64) {
        self.sessions.retain(|_, session| {
            let inactive =
                session.running.is_none() && session.queue.is_empty() && session.held.is_empty();
            if !inactive {
                return true;
            }
            let expired = session.closed
                || (session.last_active_at > 0
                    && now.saturating_sub(session.last_active_at) >= SESSION_IDLE_TTL_SECONDS);
            !expired
        });
        if self.sessions.len() <= MAX_SESSIONS {
            return;
        }
        let mut idle: Vec<((String, String), i64)> = self
            .sessions
            .iter()
            .filter(|(_, session)| {
                session.running.is_none() && session.queue.is_empty() && session.held.is_empty()
            })
            .map(|(key, session)| (key.clone(), session.last_active_at))
            .collect();
        idle.sort_by_key(|(_, last_active)| *last_active);
        let excess = self.sessions.len().saturating_sub(MAX_SESSIONS);
        for (key, _) in idle.into_iter().take(excess) {
            self.sessions.remove(&key);
        }
    }
}

pub(super) struct EngineRuntime {
    pub(super) config: ChannelConfig,
    pub(super) adapter: Arc<dyn ChannelAdapter>,
    pub(super) db: RunsDb,
    #[allow(dead_code)]
    pub(super) secrets: Arc<SecretStore>,
    pub(super) bindings: Arc<BindingsStore>,
    pub(super) http_client: reqwest::Client,
    pub(super) paths: crate::AxrelPaths,
    pub(super) local_dir: PathBuf,
    pub(super) health: HealthCell,
    pub(super) tx: mpsc::UnboundedSender<EngineEvent>,
    pub(super) turn_registry: TurnRegistry,
    pub(super) pairing: PairingHub,
    pub(super) state: EngineState,
    pub(super) active_turns: tokio::task::JoinSet<()>,
}

impl EngineRuntime {
    pub(super) async fn shutdown_active_turns(&mut self) {
        for session in self.state.sessions.values_mut() {
            if let Some(running) = &mut session.running
                && let Some(cancel) = running.cancel.take()
            {
                let _ = cancel.send(());
            }
        }
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while self.active_turns.join_next().await.is_some() {}
        })
        .await;
        self.active_turns.abort_all();
    }
}

impl Drop for EngineRuntime {
    fn drop(&mut self) {
        for session in self.state.sessions.values_mut() {
            if let Some(running) = &mut session.running {
                if let Some(cancel) = running.cancel.take() {
                    let _ = cancel.send(());
                }
                self.turn_registry.remove(&running.context.turn_token);
            }
        }
        self.active_turns.abort_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session(closed: bool) -> SessionState {
        SessionState {
            chat_kind: ChatKind::Direct,
            platform_thread_id: String::new(),
            closed,
            parallel_ordinal: None,
            parallel_title: None,
            active_conv: None,
            preferred_agent: None,
            preferred_model: None,
            preferred_cwd: None,
            running: None,
            queue: VecDeque::new(),
            held: VecDeque::new(),
            last_reply_ids: Vec::new(),
            last_active_at: 1,
        }
    }

    #[test]
    fn evicts_closed_and_idle_sessions_but_keeps_active_queues() {
        let mut state = EngineState {
            sessions: HashMap::new(),
            bursts: HashMap::new(),
            chat_next_ordinal: HashMap::new(),
            seq: 0,
        };
        state.sessions.insert(
            ("chat".to_owned(), "closed".to_owned()),
            sample_session(true),
        );
        state.sessions.insert(
            ("chat".to_owned(), "stale".to_owned()),
            sample_session(false),
        );
        let mut busy = sample_session(false);
        busy.queue.push_back(Vec::new());
        state
            .sessions
            .insert(("chat".to_owned(), "busy".to_owned()), busy);
        state.evict_sessions(100_000);
        assert!(
            !state
                .sessions
                .contains_key(&("chat".to_owned(), "closed".to_owned()))
        );
        assert!(
            !state
                .sessions
                .contains_key(&("chat".to_owned(), "stale".to_owned()))
        );
        assert!(
            state
                .sessions
                .contains_key(&("chat".to_owned(), "busy".to_owned()))
        );
    }
}
