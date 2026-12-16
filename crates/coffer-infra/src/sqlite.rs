//! Single-writer SQLite WAL store for `~/.coffer/runs.db`.
//! All writes flow through one dedicated OS thread so async tasks never hold locks across `.await`.

use std::path::Path;
use std::sync::mpsc;
use std::thread;

use rusqlite::{Connection, params};
use thiserror::Error;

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

enum DbCommand {
    RecordAudit {
        record: AuditRecord,
        reply: mpsc::Sender<Result<(), DbError>>,
    },
    CountAudit {
        reply: mpsc::Sender<Result<i64, DbError>>,
    },
    Shutdown,
}

/// Handle to the dedicated single-writer SQLite WAL thread.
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

    pub fn count_audit(&self) -> Result<i64, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(DbCommand::CountAudit { reply: reply_tx })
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
            DbCommand::CountAudit { reply } => {
                let res = conn
                    .query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))
                    .map_err(DbError::from);
                let _ = reply.send(res);
            }
            DbCommand::Shutdown => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_writer_records_and_counts_audit_entries() {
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
        assert_eq!(db.count_audit().unwrap(), 1);
        db.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
