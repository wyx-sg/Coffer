//! Single-writer SQLite WAL store for `~/.coffer/runs.db`.
//! All writes flow through one dedicated OS thread so async tasks never hold locks across `.await`.

use std::path::Path;
use std::sync::mpsc;
use std::thread;

use coffer_ipc::{AuditLogEntry, RemoteSessionItem, UsageSummary};
use rusqlite::{Connection, params};
use thiserror::Error;

use crate::sqlite_queries::{query_audit, query_sessions, query_usage};

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("sqlite writer thread exited unexpectedly")]
    WriterClosed,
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
}

enum DbCommand {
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
    Shutdown,
}

#[derive(Clone)]
pub struct RunsDb {
    tx: mpsc::Sender<DbCommand>,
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

    pub fn record_audit(&self, record: AuditRecord) -> Result<(), DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(DbCommand::RecordAudit {
                record,
                reply: reply_tx,
            })
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn list_audit(&self, limit: i64) -> Result<Vec<AuditLogEntry>, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(DbCommand::ListAudit {
                limit,
                reply: reply_tx,
            })
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn record_usage(&self, record: ProxyUsageRecord) -> Result<(), DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(DbCommand::RecordUsage {
                record,
                reply: reply_tx,
            })
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn usage_summary(&self) -> Result<UsageSummary, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(DbCommand::UsageSummary { reply: reply_tx })
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn upsert_session(&self, session: RemoteSessionItem) -> Result<(), DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(DbCommand::UpsertSession {
                session,
                reply: reply_tx,
            })
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn list_sessions(&self, limit: i64) -> Result<Vec<RemoteSessionItem>, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(DbCommand::ListSessions {
                limit,
                reply: reply_tx,
            })
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(DbCommand::Shutdown);
    }
}

fn open_and_migrate(path: &Path) -> Result<Connection, DbError> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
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
         );",
    )?;
    Ok(conn)
}

fn run_writer_loop(conn: Connection, rx: mpsc::Receiver<DbCommand>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            DbCommand::RecordAudit { record, reply } => {
                let res = conn
                    .execute(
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
                    .map_err(DbError::from);
                let _ = reply.send(res);
            }
            DbCommand::ListAudit { limit, reply } => {
                let _ = reply.send(query_audit(&conn, limit));
            }
            DbCommand::RecordUsage { record, reply } => {
                let res = conn
                    .execute(
                        "INSERT INTO proxy_usage
                         (provider, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, ttft_ms, latency_ms, status_code)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            record.provider,
                            record.model,
                            record.input_tokens,
                            record.output_tokens,
                            record.cache_read_tokens,
                            record.cache_write_tokens,
                            record.ttft_ms,
                            record.latency_ms,
                            record.status_code
                        ],
                    )
                    .map(|_| ())
                    .map_err(DbError::from);
                let _ = reply.send(res);
            }
            DbCommand::UsageSummary { reply } => {
                let _ = reply.send(query_usage(&conn));
            }
            DbCommand::UpsertSession { session, reply } => {
                let res = conn
                    .execute(
                        "INSERT INTO remote_sessions (id, source, agent, native_session_id, cwd, title, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, unixepoch())
                         ON CONFLICT(id) DO UPDATE SET
                           native_session_id = excluded.native_session_id,
                           cwd = excluded.cwd,
                           title = excluded.title,
                           updated_at = unixepoch()",
                        params![
                            session.id,
                            session.source,
                            session.agent,
                            session.native_session_id,
                            session.cwd,
                            session.title
                        ],
                    )
                    .map(|_| ())
                    .map_err(DbError::from);
                let _ = reply.send(res);
            }
            DbCommand::ListSessions { limit, reply } => {
                let _ = reply.send(query_sessions(&conn, limit));
            }
            DbCommand::Shutdown => break,
        }
    }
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
