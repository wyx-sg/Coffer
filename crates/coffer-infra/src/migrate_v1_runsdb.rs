//! Read-only v1 `runs.db` thread/session extraction into fresh v2 V6 schema.

use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, params_from_iter};

use crate::migrate_v1_threads::{import_fallback_threads, pick, pick_i64, row_map};
use crate::sqlite::RunsDb;

pub(crate) const EXACT_TABLES: &[&str] = &[
    "remote_sessions",
    "channel_conversations",
    "channel_thread_conversations",
    "channel_thread_history",
    "channel_thread_cursors",
    "channel_replies",
    "channel_poll_offsets",
];

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn quote_ident(raw: &str) -> String {
    format!("\"{}\"", raw.replace('"', "\"\""))
}

fn table_names(conn: &Connection) -> Result<HashSet<String>, String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut names = HashSet::new();
    for row in rows {
        names.insert(row.map_err(|e| e.to_string())?);
    }
    Ok(names)
}

pub(crate) fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>, String> {
    let sql = format!("PRAGMA table_info({})", quote_ident(table));
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| e.to_string())?;
    let mut cols = Vec::new();
    for row in rows {
        cols.push(row.map_err(|e| e.to_string())?);
    }
    Ok(cols)
}

fn copy_exact_table(
    source: &Connection,
    target: &Connection,
    table: &str,
    source_tables: &HashSet<String>,
) -> Result<usize, String> {
    if !source_tables.contains(table) {
        return Ok(0);
    }
    let src_cols = table_columns(source, table)?;
    let tgt_cols = table_columns(target, table)?;
    let tgt_set: HashSet<&str> = tgt_cols.iter().map(String::as_str).collect();
    let cols: Vec<String> = src_cols
        .iter()
        .filter(|c| tgt_set.contains(c.as_str()))
        .cloned()
        .collect();
    if cols.is_empty() {
        return Ok(0);
    }
    let col_list = cols
        .iter()
        .map(|c| quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let select_sql = format!("SELECT {col_list} FROM {}", quote_ident(table));
    let placeholders = (0..cols.len()).map(|_| "?").collect::<Vec<_>>().join(", ");
    let insert_sql = format!(
        "INSERT OR REPLACE INTO {} ({col_list}) VALUES ({placeholders})",
        quote_ident(table)
    );
    let mut select = source
        .prepare(&select_sql)
        .map_err(|e| format!("prepare select {table}: {e}"))?;
    let mut insert = target
        .prepare(&insert_sql)
        .map_err(|e| format!("prepare insert {table}: {e}"))?;
    let mut rows = select.query([]).map_err(|e| e.to_string())?;
    let mut count = 0usize;
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let values: Vec<Value> = (0..cols.len())
            .map(|i| row.get::<_, Value>(i))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        insert
            .execute(params_from_iter(values.iter()))
            .map_err(|e| format!("insert {table}: {e}"))?;
        count += 1;
    }
    Ok(count)
}

/// Initialize a fresh v2 V6 `runs.db` at `target_db`. When `import_active` is
/// true and `source_db` exists, copy active thread/session rows read-only.
pub fn init_and_import(
    source_db: &Path,
    target_db: &Path,
    import_active: bool,
) -> Result<usize, String> {
    RunsDb::open(target_db)
        .map_err(|e| format!("create target runs.db: {e}"))?
        .shutdown();
    if !import_active || !source_db.exists() {
        return Ok(0);
    }
    let source = Connection::open_with_flags(
        source_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("open source runs.db read-only: {e}"))?;
    let source_tables = table_names(&source)?;
    let target = Connection::open(target_db).map_err(|e| format!("open target runs.db: {e}"))?;
    let mut total = 0usize;
    let legacy_v1_threads = if source_tables.contains("channel_thread_conversations") {
        table_columns(&source, "channel_thread_conversations")?
            .iter()
            .any(|c| c == "resource_uid")
    } else {
        false
    };
    if legacy_v1_threads {
        total += crate::migrate_v1_legacy_threads::import_legacy_schema(
            &source,
            &target,
            &source_tables,
        )?;
    } else {
        for table in EXACT_TABLES {
            total += copy_exact_table(&source, &target, table, &source_tables)?;
        }
    }
    if source_tables.contains("channel_conversations") {
        let (_cols, rows) = row_map(&source, "channel_conversations")?;
        for row in rows {
            let Some(native) = pick(&row, &["native_session_id", "native_session"]) else {
                continue;
            };
            if native.trim().is_empty() {
                continue;
            }
            let Some(conv_id) = pick(&row, &["conversation_id", "id"]) else {
                continue;
            };
            let channel =
                pick(&row, &["channel_uid", "channel"]).unwrap_or_else(|| "channel".to_owned());
            let agent = pick(&row, &["agent"]).unwrap_or_else(|| "claude".to_owned());
            let cwd = pick(&row, &["cwd"]).unwrap_or_default();
            let title = pick(&row, &["title"]).unwrap_or_default();
            let updated = pick_i64(&row, &["updated_at"]).unwrap_or_else(now_secs);
            target
                .execute(
                    "INSERT OR REPLACE INTO remote_sessions
                     (id, source, agent, native_session_id, cwd, title, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    rusqlite::params![conv_id, channel, agent, native, cwd, title, updated],
                )
                .map_err(|e| e.to_string())?;
        }
    }
    let has_exact_threads = source_tables.contains("channel_thread_conversations");
    total += import_fallback_threads(&source, &target, &source_tables, has_exact_threads)?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_exact_and_fallback_thread_rows() {
        let dir = std::env::temp_dir().join(format!("coffer-migdb-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source_path = dir.join("v1.db");
        {
            let conn = Connection::open(&source_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE channel_threads (
                    channel TEXT, chat_id TEXT, thread_id TEXT,
                    conversation_id TEXT, agent TEXT, native_session_id TEXT,
                    cwd TEXT, title TEXT, updated_at INTEGER
                );
                INSERT INTO channel_threads VALUES
                  ('seatalk-a','chat-1','thread-1','conv-1','claude','sess-1','/tmp','hello',1700000000);",
            )
            .unwrap();
        }
        let target = dir.join("runs.db");
        let count = init_and_import(&source_path, &target, true).unwrap();
        assert!(count >= 1);
        let conn = Connection::open(&target).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, crate::sqlite_migrate::CURRENT_SCHEMA_VERSION);
        let remote: i64 = conn
            .query_row("SELECT COUNT(*) FROM remote_sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remote, 1);
        let threads: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM channel_thread_conversations",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(threads, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
