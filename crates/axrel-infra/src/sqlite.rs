//! Single-writer SQLite WAL store for `~/.axrel/runs.db`.
//! All writes flow through one dedicated OS thread so async tasks never hold locks across `.await`.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc as std_mpsc;
use std::thread;

use tokio::sync::{mpsc, oneshot};

use axrel_ipc::{
    AuditLogEntry, McpInvocationEntry, RemoteSessionItem, TaskUsageSummary, UsageSummary,
};
use thiserror::Error;

use crate::sqlite_channels::{
    ChannelReplyRow, ConversationRow, ThreadBindingRow, ThreadHistoryRow,
};
use crate::sqlite_migrate::open_and_migrate;
use crate::sqlite_writer::run_writer_loop;

pub use crate::sqlite_queries::{AuditRecord, McpInvocationRecord, ProxyUsageRecord};

const DB_COMMAND_QUEUE_CAPACITY: usize = 4096;
static DROPPED_AUDIT_EVENTS: AtomicU64 = AtomicU64::new(0);
static DROPPED_USAGE_EVENTS: AtomicU64 = AtomicU64::new(0);
static DROPPED_MCP_EVENTS: AtomicU64 = AtomicU64::new(0);
static DROPPED_SESSION_EVENTS: AtomicU64 = AtomicU64::new(0);

/// Total audit events dropped because the SQLite writer queue was full.
#[must_use]
pub fn dropped_audit_events() -> u64 {
    DROPPED_AUDIT_EVENTS.load(Ordering::Relaxed)
}

/// Total non-audit telemetry writes (usage + MCP + sessions) dropped due to a full writer queue.
#[must_use]
pub fn dropped_telemetry_events() -> u64 {
    DROPPED_USAGE_EVENTS.load(Ordering::Relaxed)
        + DROPPED_MCP_EVENTS.load(Ordering::Relaxed)
        + DROPPED_SESSION_EVENTS.load(Ordering::Relaxed)
}

pub(crate) type PlaceRow = (String, String, String, String);
pub(crate) type PlaceQueryResult = Result<Option<PlaceRow>, DbError>;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("sqlite writer thread exited unexpectedly")]
    WriterClosed,
    #[error("sqlite command queue is full")]
    QueueFull,
    #[error("approval queue is full")]
    ApprovalQueueFull,
    #[error(
        "database_schema_too_new: database version {current} exceeds supported {supported} ({path})"
    )]
    SchemaTooNew {
        current: i64,
        supported: i64,
        path: String,
    },
    #[error("database migration failed: {0}")]
    Migration(String),
}

pub(crate) enum DbCommand {
    RecordAudit {
        record: AuditRecord,
        trace_id: String,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    ListAudit {
        limit: i64,
        trace_id: Option<String>,
        since: Option<i64>,
        reply: oneshot::Sender<Result<Vec<AuditLogEntry>, DbError>>,
    },
    RecordUsage {
        record: ProxyUsageRecord,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    UsageSummary {
        since: Option<i64>,
        reply: oneshot::Sender<Result<UsageSummary, DbError>>,
    },
    UsageByTask {
        since: Option<i64>,
        task_id: Option<String>,
        reply: oneshot::Sender<Result<Vec<TaskUsageSummary>, DbError>>,
    },
    RecordMcpInvocation {
        record: McpInvocationRecord,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    RecordSyncRound {
        record: crate::sqlite_sync_rounds::SyncRoundRecord,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    ListMcpInvocations {
        limit: i64,
        trace_id: Option<String>,
        since: Option<i64>,
        server: Option<String>,
        reply: oneshot::Sender<Result<Vec<McpInvocationEntry>, DbError>>,
    },
    UpsertSession {
        session: RemoteSessionItem,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    ListSessions {
        limit: i64,
        reply: oneshot::Sender<Result<Vec<RemoteSessionItem>, DbError>>,
    },
    LoadThreadBinding {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        reply: oneshot::Sender<Result<Option<ThreadBindingRow>, DbError>>,
    },
    SaveThreadBinding {
        row: ThreadBindingRow,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    LoadConversation {
        conversation_id: String,
        reply: oneshot::Sender<Result<Option<ConversationRow>, DbError>>,
    },
    SaveConversation {
        row: ConversationRow,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    LoadPollOffset {
        channel_uid: String,
        reply: oneshot::Sender<Result<Option<i64>, DbError>>,
    },
    SavePollOffset {
        channel_uid: String,
        last_update_id: i64,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    RecordReply {
        row: ChannelReplyRow,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    RecentReplies {
        channel_uid: String,
        chat_id: String,
        limit: i64,
        reply: oneshot::Sender<Result<Vec<ChannelReplyRow>, DbError>>,
    },
    InsertThreadHistory {
        row: ThreadHistoryRow,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    ListThreadHistory {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        reply: oneshot::Sender<Result<Vec<ThreadHistoryRow>, DbError>>,
    },
    DeleteChannelData {
        channel_uid: String,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    Approval(crate::sqlite_approvals::ApprovalCommand),
    PlaceForConversation {
        conversation_id: String,
        reply: oneshot::Sender<PlaceQueryResult>,
    },
    LoadThreadCursor {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        conversation_id: String,
        reply: oneshot::Sender<Result<Option<(String, i64)>, DbError>>,
    },
    SaveThreadCursor {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        conversation_id: String,
        last_message_id: String,
        last_message_at: i64,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    PruneOlderThan {
        cutoff: i64,
        reply: oneshot::Sender<Result<usize, DbError>>,
    },
    Shutdown(oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct RunsDb {
    pub(crate) tx: mpsc::Sender<DbCommand>,
}

pub use crate::sqlite_writer::DbShutdown;

impl RunsDb {
    pub fn open(path: &Path) -> Result<Self, DbError> {
        let path_owned = path.to_path_buf();
        let (init_tx, init_rx) = std_mpsc::channel::<Result<(), DbError>>();
        let (tx, rx) = mpsc::channel::<DbCommand>(DB_COMMAND_QUEUE_CAPACITY);

        thread::Builder::new()
            .name("axrel-sqlite-writer".to_owned())
            .spawn(move || {
                let conn = match open_and_migrate(&path_owned) {
                    Ok(c) => {
                        let _ = init_tx.send(Ok(()));
                        c
                    }
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };
                run_writer_loop(conn, rx);
            })
            .map_err(|_| DbError::WriterClosed)?;

        init_rx.recv().map_err(|_| DbError::WriterClosed)??;
        Ok(Self { tx })
    }

    pub(crate) async fn send<T>(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<T, DbError>>) -> DbCommand,
    ) -> Result<T, DbError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(build(reply_tx))
            .await
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.await.map_err(|_| DbError::WriterClosed)?
    }

    /// Queue a write command without waiting for the writer thread reply or blocking async workers.
    /// FIFO ordering on the command channel still guarantees subsequent reads
    /// observe the write once queued.
    pub(crate) fn send_nowait<T>(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<T, DbError>>) -> DbCommand,
    ) -> Result<(), DbError> {
        let (reply_tx, _reply_rx) = oneshot::channel();
        match self.tx.try_send(build(reply_tx)) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(_)) => Err(DbError::QueueFull),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(DbError::WriterClosed),
        }
    }

    pub fn record_audit(&self, record: AuditRecord) -> Result<(), DbError> {
        let trace_id = crate::trace_context::current_trace();
        let action = record.action.clone();
        let result = self.send_nowait(|reply| DbCommand::RecordAudit {
            record,
            trace_id,
            reply,
        });
        if matches!(result, Err(DbError::QueueFull | DbError::WriterClosed)) {
            let dropped = DROPPED_AUDIT_EVENTS.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped == 1 || dropped.is_multiple_of(100) {
                eprintln!(
                    "axrel-sqlite: audit write dropped; dropped {dropped} event(s) (latest action={action})"
                );
            }
        }
        result
    }

    pub async fn list_audit(&self, limit: i64) -> Result<Vec<AuditLogEntry>, DbError> {
        self.list_audit_filtered(limit, None, None).await
    }

    pub async fn list_audit_filtered(
        &self,
        limit: i64,
        trace_id: Option<String>,
        since: Option<i64>,
    ) -> Result<Vec<AuditLogEntry>, DbError> {
        self.send(|reply| DbCommand::ListAudit {
            limit,
            trace_id,
            since,
            reply,
        })
        .await
    }

    pub fn record_usage(&self, record: ProxyUsageRecord) -> Result<(), DbError> {
        let result = self.send_nowait(|reply| DbCommand::RecordUsage { record, reply });
        if matches!(result, Err(DbError::QueueFull)) {
            let dropped = DROPPED_USAGE_EVENTS.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped == 1 || dropped.is_multiple_of(100) {
                eprintln!("axrel-sqlite: writer queue full; dropped {dropped} usage event(s)");
            }
        }
        result
    }

    pub async fn usage_summary(&self, since: Option<i64>) -> Result<UsageSummary, DbError> {
        self.send(|reply| DbCommand::UsageSummary { since, reply })
            .await
    }

    pub async fn usage_by_task(
        &self,
        since: Option<i64>,
        task_id: Option<String>,
    ) -> Result<Vec<TaskUsageSummary>, DbError> {
        self.send(|reply| DbCommand::UsageByTask {
            since,
            task_id,
            reply,
        })
        .await
    }

    pub fn record_mcp_invocation(&self, record: McpInvocationRecord) -> Result<(), DbError> {
        let result = self.send_nowait(|reply| DbCommand::RecordMcpInvocation { record, reply });
        if matches!(result, Err(DbError::QueueFull)) {
            let dropped = DROPPED_MCP_EVENTS.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped == 1 || dropped.is_multiple_of(100) {
                eprintln!(
                    "axrel-sqlite: writer queue full; dropped {dropped} mcp invocation event(s)"
                );
            }
        }
        result
    }

    pub async fn list_mcp_invocations(
        &self,
        limit: i64,
        trace_id: Option<String>,
        since: Option<i64>,
        server: Option<String>,
    ) -> Result<Vec<McpInvocationEntry>, DbError> {
        self.send(|reply| DbCommand::ListMcpInvocations {
            limit,
            trace_id,
            since,
            server,
            reply,
        })
        .await
    }

    pub fn upsert_session(&self, session: RemoteSessionItem) -> Result<(), DbError> {
        let result = self.send_nowait(|reply| DbCommand::UpsertSession { session, reply });
        if matches!(result, Err(DbError::QueueFull)) {
            let dropped = DROPPED_SESSION_EVENTS.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped == 1 || dropped.is_multiple_of(100) {
                eprintln!("axrel-sqlite: writer queue full; dropped {dropped} session upsert(s)");
            }
        }
        result
    }

    pub async fn list_sessions(&self, limit: i64) -> Result<Vec<RemoteSessionItem>, DbError> {
        self.send(|reply| DbCommand::ListSessions { limit, reply })
            .await
    }

    pub async fn prune_older_than(&self, cutoff: i64) -> Result<usize, DbError> {
        self.send(|reply| DbCommand::PruneOlderThan { cutoff, reply })
            .await
    }

    pub fn shutdown(&self) -> DbShutdown {
        DbShutdown::new(self.tx.clone())
    }
}

#[cfg(test)]
#[path = "sqlite_tests.rs"]
mod tests;
