//! Shared runtime state and event types for the per-channel engine.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use coffer_app::channel::ports::{ChannelAdapter, HealthCell};
use coffer_app::channel::tools::TurnRegistry;
use coffer_domain::channel::{ChatKind, InboundMessage};
use coffer_ipc::channel::ChannelConfig;
use tokio::sync::{mpsc, oneshot};

use super::turn_task::TurnOutcome;
use crate::secret_store::SecretStore;
use crate::sqlite::RunsDb;
use crate::sqlite_channels::ConversationRow;
use coffer_app::channel::pairing::PairingHub;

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

pub(super) struct EngineState {
    pub(super) sessions: HashMap<(String, String), SessionState>,
    pub(super) bursts: HashMap<(String, String), BurstBuffer>,
    pub(super) chat_next_ordinal: HashMap<String, i64>,
    pub(super) seq: u64,
}

pub(super) struct EngineRuntime {
    pub(super) config: ChannelConfig,
    pub(super) adapter: Arc<dyn ChannelAdapter>,
    pub(super) db: RunsDb,
    #[allow(dead_code)]
    pub(super) secrets: Arc<SecretStore>,
    pub(super) paths: crate::CofferPaths,
    pub(super) local_dir: PathBuf,
    pub(super) health: HealthCell,
    pub(super) tx: mpsc::UnboundedSender<EngineEvent>,
    pub(super) turn_registry: TurnRegistry,
    pub(super) pairing: PairingHub,
    pub(super) state: EngineState,
}
