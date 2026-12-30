//! Linear forward-only `runs.db` schema migrations (V1 → V6) with pre-migration
//! `VACUUM INTO ?1` snapshots and newer-schema fail-fast guard.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, params};

use crate::sqlite::DbError;

pub const CURRENT_SCHEMA_VERSION: i64 = 6;
pub const KEEP_PRE_MIGRATION_COPIES: usize = 3;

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

const V4_SQL: &str = "
ALTER TABLE audit_log ADD COLUMN trace_id TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_audit_log_trace_id ON audit_log(trace_id);
CREATE INDEX IF NOT EXISTS idx_audit_log_ts ON audit_log(ts DESC);
ALTER TABLE proxy_usage ADD COLUMN task_id TEXT;
ALTER TABLE proxy_usage ADD COLUMN trace_id TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_proxy_usage_task_id ON proxy_usage(task_id);
CREATE INDEX IF NOT EXISTS idx_proxy_usage_ts ON proxy_usage(ts DESC);
CREATE TABLE IF NOT EXISTS mcp_invocations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL DEFAULT (unixepoch()),
    trace_id TEXT NOT NULL DEFAULT '',
    server TEXT NOT NULL,
    tool TEXT NOT NULL,
    env TEXT NOT NULL DEFAULT '',
    risk TEXT NOT NULL DEFAULT 'write',
    request_state TEXT NOT NULL DEFAULT 'completed',
    outcome TEXT NOT NULL,
    latency_ms INTEGER NOT NULL DEFAULT 0,
    error_code TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_mcp_invocations_trace ON mcp_invocations(trace_id);
CREATE INDEX IF NOT EXISTS idx_mcp_invocations_ts ON mcp_invocations(ts DESC);
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at INTEGER NOT NULL DEFAULT (unixepoch())
);
INSERT OR IGNORE INTO schema_migrations(version, name) VALUES
  (1, 'baseline'),
  (2, 'channels'),
  (3, 'approvals_provider_health'),
  (4, 'observability_task_usage');
";

const V5_SQL: &str = "
CREATE TABLE IF NOT EXISTS sync_rounds (
    id TEXT PRIMARY KEY,
    started_at INTEGER NOT NULL DEFAULT 0,
    ended_at INTEGER NOT NULL DEFAULT 0,
    trigger TEXT NOT NULL DEFAULT '',
    actor TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT '',
    local_before TEXT NOT NULL DEFAULT '',
    remote_before TEXT NOT NULL DEFAULT '',
    result_commit TEXT NOT NULL DEFAULT '',
    pushed INTEGER NOT NULL DEFAULT 0,
    files_in INTEGER NOT NULL DEFAULT 0,
    files_out INTEGER NOT NULL DEFAULT 0,
    conflicts_new INTEGER NOT NULL DEFAULT 0,
    holds INTEGER NOT NULL DEFAULT 0,
    error_code TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_sync_rounds_started_at ON sync_rounds(started_at DESC);
CREATE TABLE IF NOT EXISTS sync_round_files (
    round_id TEXT NOT NULL,
    path TEXT NOT NULL,
    direction TEXT NOT NULL,
    change TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (round_id, path, direction)
);
CREATE INDEX IF NOT EXISTS idx_sync_round_files_round ON sync_round_files(round_id);
INSERT OR IGNORE INTO schema_migrations(version, name) VALUES
  (5, 'sync_rounds');
";

const V6_SQL: &str = "
CREATE INDEX IF NOT EXISTS idx_approvals_status_expires_at
    ON approvals(status, expires_at);
CREATE INDEX IF NOT EXISTS idx_approvals_status_target_digest
    ON approvals(status, target_digest);
CREATE INDEX IF NOT EXISTS idx_remote_sessions_updated_at
    ON remote_sessions(updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_mcp_invocations_server_id
    ON mcp_invocations(server, id DESC);
INSERT OR IGNORE INTO schema_migrations(version, name) VALUES
  (6, 'query_indexes');
";

fn table_exists(conn: &Connection, table: &str) -> Result<bool, DbError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        params![table],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn snapshot_candidate(base_dir: &Path, version: i64) -> PathBuf {
    let base = base_dir.join(format!("runs.db.pre-v{version}"));
    if !base.exists() {
        return base;
    }
    for suffix in 1..1000 {
        let candidate = base_dir.join(format!("runs.db.pre-v{version}.{suffix}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

fn prune_pre_migration_copies(base_dir: &Path) {
    let mut copies: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let Ok(entries) = fs::read_dir(base_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("runs.db.pre-v") {
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            copies.push((modified, entry.path()));
        }
    }
    copies.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, path) in copies.into_iter().skip(KEEP_PRE_MIGRATION_COPIES) {
        let _ = fs::remove_file(path);
    }
}

fn pre_migration_snapshot(path: &Path, version: i64) -> Result<(), DbError> {
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let snapshot = snapshot_candidate(base_dir, version);
    let snapshot_str = snapshot.to_string_lossy().into_owned();
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let result = conn.execute("VACUUM INTO ?1", params![snapshot_str]);
    if let Err(err) = result {
        let _ = fs::remove_file(&snapshot);
        return Err(DbError::Migration(format!(
            "pre-migration snapshot failed: {err}"
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&snapshot, fs::Permissions::from_mode(0o600));
    }
    prune_pre_migration_copies(base_dir);
    Ok(())
}

fn apply_version(conn: &mut Connection, version: i64) -> Result<(), DbError> {
    let tx = conn.transaction()?;
    match version {
        1 => tx.execute_batch(V1_SQL)?,
        2 => crate::sqlite_channels::apply_v2(&tx)?,
        3 => crate::sqlite_approvals::apply_v3(&tx)?,
        4 => tx.execute_batch(V4_SQL)?,
        5 => tx.execute_batch(V5_SQL)?,
        6 => tx.execute_batch(V6_SQL)?,
        other => {
            return Err(DbError::Migration(format!(
                "unknown migration version {other}"
            )));
        }
    }
    tx.pragma_update(None, "user_version", version)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn open_and_migrate(path: &Path) -> Result<Connection, DbError> {
    let existed = path.exists();
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    if table_exists(&conn, "alembic_version")? {
        return Err(DbError::Migration(format!(
            "v1_layout_detected: runs.db {} contains an alembic_version table; run `axrel migrate from-v1 --source <v1> --target <v2>` first",
            path.display()
        )));
    }
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;",
    )?;
    let mut version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(DbError::SchemaTooNew {
            current: version,
            supported: CURRENT_SCHEMA_VERSION,
            path: path.display().to_string(),
        });
    }
    if version == 0 && table_exists(&conn, "audit_log")? {
        conn.execute_batch("PRAGMA user_version = 1;")?;
        version = 1;
    }
    if existed && (1..CURRENT_SCHEMA_VERSION).contains(&version) {
        pre_migration_snapshot(path, version)?;
    }
    for target in (version + 1)..=CURRENT_SCHEMA_VERSION {
        apply_version(&mut conn, target)?;
    }
    if !existed || version == 0 {
        // Fresh database still records baseline migrations via V4 SQL; ensure table exists.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY, name TEXT NOT NULL,
                applied_at INTEGER NOT NULL DEFAULT (unixepoch()));
             INSERT OR IGNORE INTO schema_migrations(version, name) VALUES
               (1, 'baseline'), (2, 'channels'), (3, 'approvals_provider_health'),
               (4, 'observability_task_usage'), (5, 'sync_rounds'), (6, 'query_indexes');",
        )?;
    }
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_v1_with_snapshot_and_rejects_too_new() {
        let dir = std::env::temp_dir().join(format!("axrel-mig-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("runs.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(V1_SQL).unwrap();
            conn.execute(
                "INSERT INTO audit_log(actor,action,target,outcome,detail) VALUES ('a','x','t','ok','')",
                [],
            )
            .unwrap();
            conn.execute_batch("PRAGMA user_version = 1;").unwrap();
        }
        let conn = open_and_migrate(&path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, CURRENT_SCHEMA_VERSION);
        assert_eq!(version, 6);
        assert!(dir.join("runs.db.pre-v1").exists());
        let audit_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(audit_count, 1);
        for index in [
            "idx_approvals_status_expires_at",
            "idx_approvals_status_target_digest",
            "idx_remote_sessions_updated_at",
            "idx_mcp_invocations_server_id",
        ] {
            let found: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                    params![index],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(found, 1, "missing index {index}");
        }
        drop(conn);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA user_version = 999;").unwrap();
        }
        assert!(matches!(
            open_and_migrate(&path),
            Err(DbError::SchemaTooNew { .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v5_migrates_to_v6_with_snapshot() {
        let dir = std::env::temp_dir().join(format!("axrel-mig-v5-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("runs.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(V1_SQL).unwrap();
            conn.execute_batch(crate::sqlite_approvals::V3_SQL).unwrap();
            conn.execute_batch(V4_SQL).unwrap();
            conn.execute_batch(V5_SQL).unwrap();
            conn.execute_batch("PRAGMA user_version = 5;").unwrap();
        }
        let conn = open_and_migrate(&path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 6);
        assert!(dir.join("runs.db.pre-v5").exists());
        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_v1_alembic_database_before_wal_or_migration() {
        let dir =
            std::env::temp_dir().join(format!("axrel-mig-alembic-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("runs.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE alembic_version (version_num TEXT);
                 INSERT INTO alembic_version VALUES ('abc');",
            )
            .unwrap();
        }
        let err = open_and_migrate(&path).unwrap_err();
        assert!(err.to_string().contains("alembic_version"));
        let conn = Connection::open(&path).unwrap();
        let journal: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_ne!(journal.to_lowercase(), "wal");
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='schema_migrations'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0);
        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }
}
