//! Single-writer SQLite WAL store for `~/.coffer/runs.db`.
//! All writes flow through one dedicated OS thread so async tasks never hold locks across `.await`.

use std::path::Path;
use std::sync::mpsc;
use std::thread;

use coffer_ipc::{AuditLogEntry, RemoteSessionItem, UsageSummary};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::sqlite_channels::{
    ChannelReplyRow, ConversationRow, ThreadBindingRow, ThreadHistoryRow,
};
use crate::sqlite_queries::{query_audit, query_sessions, query_usage};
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
}

#[derive(Debug, Clone)]
pub struct AuditRecord {
    pub actor: String,
    pub action: String,
    pub target: String,
    pub outcome: String,
    pub detail: String,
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
}

pub(crate) enum DbCommand {
    RecordAudit {
        record: AuditRecord,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    ListAudit {
        limit: i64,
        reply: mpsc::Sender<Result<Vec<AuditLogEntry>, DbError>>,
    },
    RecordUsage {
        record: ProxyUsageRecord,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    UsageSummary {
        reply: mpsc::Sender<Result<UsageSummary, DbError>>,
    },
    UpsertSession {
        session: RemoteSessionItem,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    ListSessions {
        limit: i64,
        reply: mpsc::Sender<Result<Vec<RemoteSessionItem>, DbError>>,
    },
    LoadThreadBinding {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        reply: mpsc::Sender<Result<Option<ThreadBindingRow>, DbError>>,
    },
    SaveThreadBinding {
        row: ThreadBindingRow,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    LoadConversation {
        conversation_id: String,
        reply: mpsc::Sender<Result<Option<ConversationRow>, DbError>>,
    },
    SaveConversation {
        row: ConversationRow,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    LoadPollOffset {
        channel_uid: String,
        reply: mpsc::Sender<Result<Option<i64>, DbError>>,
    },
    SavePollOffset {
        channel_uid: String,
        last_update_id: i64,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    RecordReply {
        row: ChannelReplyRow,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    RecentReplies {
        channel_uid: String,
        chat_id: String,
        limit: i64,
        reply: mpsc::Sender<Result<Vec<ChannelReplyRow>, DbError>>,
    },
    InsertThreadHistory {
        row: ThreadHistoryRow,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    ListThreadHistory {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        reply: mpsc::Sender<Result<Vec<ThreadHistoryRow>, DbError>>,
    },
    DeleteChannelData {
        channel_uid: String,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    Approval(crate::sqlite_approvals::ApprovalCommand),
    PlaceForConversation {
        conversation_id: String,
        reply: mpsc::Sender<PlaceQueryResult>,
    },
    LoadThreadCursor {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        conversation_id: String,
        reply: mpsc::Sender<Result<Option<(String, i64)>, DbError>>,
    },
    SaveThreadCursor {
        channel_uid: String,
        chat_id: String,
        thread_id: String,
        conversation_id: String,
        last_message_id: String,
        last_message_at: i64,
        reply: mpsc::Sender<Result<(), DbError>>,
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

    pub(crate) fn send<T>(
        &self,
        build: impl FnOnce(mpsc::Sender<Result<T, DbError>>) -> DbCommand,
    ) -> Result<T, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(build(reply_tx))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn record_audit(&self, record: AuditRecord) -> Result<(), DbError> {
        self.send(|reply| DbCommand::RecordAudit { record, reply })
    }

    pub fn list_audit(&self, limit: i64) -> Result<Vec<AuditLogEntry>, DbError> {
        self.send(|reply| DbCommand::ListAudit { limit, reply })
    }

    pub fn record_usage(&self, record: ProxyUsageRecord) -> Result<(), DbError> {
        self.send(|reply| DbCommand::RecordUsage { record, reply })
    }

    pub fn usage_summary(&self) -> Result<UsageSummary, DbError> {
        self.send(|reply| DbCommand::UsageSummary { reply })
    }

    pub fn upsert_session(&self, session: RemoteSessionItem) -> Result<(), DbError> {
        self.send(|reply| DbCommand::UpsertSession { session, reply })
    }

    pub fn list_sessions(&self, limit: i64) -> Result<Vec<RemoteSessionItem>, DbError> {
        self.send(|reply| DbCommand::ListSessions { limit, reply })
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(DbCommand::Shutdown);
    }
}

pub(crate) const V1_SQL: &str = "
CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL DEFAULT (unixepoch()),
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    outcome TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS proxy_usage (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL DEFAULT (unixepoch()),
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens INTEGER NOT NULL DEFAULT 0,
    cache_write_tokens INTEGER NOT NULL DEFAULT 0,
    ttft_ms INTEGER,
    latency_ms INTEGER NOT NULL DEFAULT 0,
    status_code INTEGER NOT NULL DEFAULT 200
);
CREATE TABLE IF NOT EXISTS remote_sessions (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    agent TEXT NOT NULL,
    native_session_id TEXT NOT NULL,
    cwd TEXT NOT NULL,
    title TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch())
);
";

pub(crate) fn open_and_migrate(path: &Path) -> Result<Connection, DbError> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;",
    )?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version < 1 {
        conn.execute_batch(V1_SQL)?;
        conn.execute_batch("PRAGMA user_version = 1;")?;
    }
    if version < 2 {
        crate::sqlite_channels::apply_v2(&conn)?;
        conn.execute_batch("PRAGMA user_version = 2;")?;
    }
    if version < 3 {
        crate::sqlite_approvals::apply_v3(&conn)?;
        conn.execute_batch("PRAGMA user_version = 3;")?;
    }
    Ok(conn)
}

// Keep the small query helpers visible to the writer loop's non-channel arms.
pub(crate) fn writer_query_audit(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<AuditLogEntry>, DbError> {
    query_audit(conn, limit)
}

pub(crate) fn writer_query_usage(conn: &Connection) -> Result<UsageSummary, DbError> {
    query_usage(conn)
}

pub(crate) fn writer_query_sessions(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<RemoteSessionItem>, DbError> {
    query_sessions(conn, limit)
}

pub(crate) fn insert_audit(conn: &Connection, record: &AuditRecord) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO audit_log (actor, action, target, outcome, detail)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            record.actor,
            record.action,
            record.target,
            record.outcome,
            record.detail
        ],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_writer_records_audit_usage_and_sessions() {
        let dir = std::env::temp_dir().join(format!("coffer-db-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = RunsDb::open(&dir.join("runs.db")).unwrap();

        db.record_audit(AuditRecord {
            actor: "cli".to_owned(),
            action: "secret.set".to_owned(),
            target: "secret://demo".to_owned(),
            outcome: "ok".to_owned(),
            detail: String::new(),
        })
        .unwrap();
        assert_eq!(db.list_audit(10).unwrap().len(), 1);

        db.record_usage(ProxyUsageRecord {
            provider: "anthropic".to_owned(),
            model: "claude-sonnet".to_owned(),
            input_tokens: 200,
            output_tokens: 100,
            cache_read_tokens: 800,
            cache_write_tokens: 0,
            ttft_ms: Some(120),
            latency_ms: 450,
            status_code: 200,
            connect_error: false,
        })
        .unwrap();
        let summary = db.usage_summary().unwrap();
        assert_eq!(summary.requests, 1);
        assert!((summary.cache_hit_ratio_pct - 80.0).abs() < 0.01);

        db.upsert_session(RemoteSessionItem {
            id: "tg-1".to_owned(),
            source: "telegram".to_owned(),
            agent: "claude".to_owned(),
            native_session_id: "sess-abc".to_owned(),
            cwd: "/tmp".to_owned(),
            title: "Fix bug".to_owned(),
            updated_at: 0,
            place: None,
        })
        .unwrap();
        assert_eq!(
            db.list_sessions(5).unwrap()[0].native_session_id,
            "sess-abc"
        );

        db.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
