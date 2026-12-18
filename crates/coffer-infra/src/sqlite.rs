//! Single-writer SQLite WAL store for `~/.coffer/runs.db`.
//! All writes flow through one dedicated OS thread so async tasks never hold locks across `.await`.

use std::path::Path;
use std::sync::mpsc;
use std::thread;

use tokio::sync::oneshot;

use coffer_ipc::{
    AuditLogEntry, McpInvocationEntry, RemoteSessionItem, TaskUsageSummary, UsageSummary,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::sqlite_channels::{
    ChannelReplyRow, ConversationRow, ThreadBindingRow, ThreadHistoryRow,
};
use crate::sqlite_migrate::open_and_migrate;
use crate::sqlite_queries::{
    query_audit, query_mcp_invocations, query_sessions, query_usage, query_usage_by_task,
};
use crate::sqlite_writer::run_writer_loop;

pub(crate) type PlaceRow = (String, String, String, String);
pub(crate) type PlaceQueryResult = Result<Option<PlaceRow>, DbError>;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("sqlite writer thread exited unexpectedly")]
    WriterClosed,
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

#[derive(Debug, Clone)]
pub struct AuditRecord {
    pub actor: String,
    pub action: String,
    pub target: String,
    pub outcome: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct McpInvocationRecord {
    pub trace_id: String,
    pub server: String,
    pub tool: String,
    pub env: String,
    pub risk: String,
    pub request_state: String,
    pub outcome: String,
    pub latency_ms: i64,
    pub error_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyUsageRecord {
    pub provider: String,
    pub model: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub ttft_ms: Option<i64>,
    pub latency_ms: i64,
    pub status_code: i64,
    #[serde(default)]
    pub connect_error: bool,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub trace_id: String,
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
    Shutdown,
}

#[derive(Clone)]
pub struct RunsDb {
    pub(crate) tx: mpsc::Sender<DbCommand>,
}

impl RunsDb {
    pub fn open(path: &Path) -> Result<Self, DbError> {
        let path_owned = path.to_path_buf();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), DbError>>();
        let (tx, rx) = mpsc::channel::<DbCommand>();

        thread::Builder::new()
            .name("coffer-sqlite-writer".to_owned())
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
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.await.map_err(|_| DbError::WriterClosed)?
    }

    /// Queue a write command without waiting for the writer thread reply.
    /// FIFO ordering on the command channel still guarantees subsequent reads
    /// observe the write once queued.
    pub(crate) fn send_nowait<T>(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<T, DbError>>) -> DbCommand,
    ) -> Result<(), DbError> {
        let (reply_tx, _reply_rx) = oneshot::channel();
        self.tx
            .send(build(reply_tx))
            .map_err(|_| DbError::WriterClosed)
    }

    pub fn record_audit(&self, record: AuditRecord) -> Result<(), DbError> {
        let trace_id = crate::trace_context::current_trace();
        self.send_nowait(|reply| DbCommand::RecordAudit {
            record,
            trace_id,
            reply,
        })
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
        self.send_nowait(|reply| DbCommand::RecordUsage { record, reply })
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
        self.send_nowait(|reply| DbCommand::RecordMcpInvocation { record, reply })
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
        self.send_nowait(|reply| DbCommand::UpsertSession { session, reply })
    }

    pub async fn list_sessions(&self, limit: i64) -> Result<Vec<RemoteSessionItem>, DbError> {
        self.send(|reply| DbCommand::ListSessions { limit, reply })
            .await
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(DbCommand::Shutdown);
    }
}

// Keep the small query helpers visible to the writer loop's non-channel arms.
pub(crate) fn writer_query_audit(
    conn: &Connection,
    limit: i64,
    trace_id: Option<&str>,
    since: Option<i64>,
) -> Result<Vec<AuditLogEntry>, DbError> {
    query_audit(conn, limit, trace_id, since)
}

pub(crate) fn writer_query_usage(
    conn: &Connection,
    since: Option<i64>,
) -> Result<UsageSummary, DbError> {
    query_usage(conn, since)
}

pub(crate) fn writer_query_usage_by_task(
    conn: &Connection,
    since: Option<i64>,
    task_id: Option<&str>,
) -> Result<Vec<TaskUsageSummary>, DbError> {
    query_usage_by_task(conn, since, task_id)
}

pub(crate) fn writer_query_mcp_invocations(
    conn: &Connection,
    limit: i64,
    trace_id: Option<&str>,
    since: Option<i64>,
    server: Option<&str>,
) -> Result<Vec<McpInvocationEntry>, DbError> {
    query_mcp_invocations(conn, limit, trace_id, since, server)
}

pub(crate) fn writer_query_sessions(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<RemoteSessionItem>, DbError> {
    query_sessions(conn, limit)
}

#[cfg(test)]
#[path = "sqlite_tests.rs"]
mod tests;
