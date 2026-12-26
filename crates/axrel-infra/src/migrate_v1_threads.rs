//! Fallback v1 thread/session table mapping.

use std::collections::HashMap;

use rusqlite::Connection;
use rusqlite::types::Value;

use crate::migrate_v1_runsdb::table_columns;

pub(crate) type TableRows = Vec<HashMap<String, Value>>;

pub(crate) fn row_map(conn: &Connection, table: &str) -> Result<(Vec<String>, TableRows), String> {
    let cols = table_columns(conn, table)?;
    let col_sql = cols
        .iter()
        .map(|c| quote_column(c))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!("SELECT {col_sql} FROM \"{}\"", table.replace('"', "\"\""));
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let mut map = HashMap::new();
        for (i, col) in cols.iter().enumerate() {
            let value: Value = row.get(i).map_err(|e| e.to_string())?;
            map.insert(col.clone(), value);
        }
        out.push(map);
    }
    Ok((cols, out))
}

fn quote_column(raw: &str) -> String {
    format!("\"{}\"", raw.replace('"', "\"\""))
}

pub(crate) fn pick(map: &HashMap<String, Value>, aliases: &[&str]) -> Option<String> {
    for alias in aliases {
        if let Some(value) = map.get(*alias) {
            match value {
                Value::Text(s) if !s.trim().is_empty() => return Some(s.trim().to_owned()),
                Value::Integer(i) => return Some(i.to_string()),
                _ => {}
            }
        }
    }
    None
}

pub(crate) fn pick_i64(map: &HashMap<String, Value>, aliases: &[&str]) -> Option<i64> {
    for alias in aliases {
        match map.get(*alias) {
            Some(Value::Integer(i)) => return Some(*i),
            Some(Value::Real(f)) => return Some(*f as i64),
            _ => {}
        }
    }
    None
}

pub(crate) fn import_fallback_threads(
    source: &Connection,
    target: &Connection,
    source_tables: &std::collections::HashSet<String>,
    already_exact_threads: bool,
) -> Result<usize, String> {
    let mut count = 0usize;
    let mut tables: Vec<&String> = source_tables
        .iter()
        .filter(|t| {
            let lower = t.to_ascii_lowercase();
            (lower.contains("thread") || lower == "conversations" || lower == "sessions")
                && !crate::migrate_v1_runsdb::EXACT_TABLES.contains(&t.as_str())
        })
        .collect();
    tables.sort();
    for table in tables {
        let (cols, rows) = row_map(source, table)?;
        let lower = table.to_ascii_lowercase();
        let has_thread_cols =
            cols.iter().any(|c| c.contains("thread")) && cols.iter().any(|c| c.contains("channel"));
        for row in rows {
            if lower.contains("session") && !has_thread_cols {
                let Some(id) = pick(&row, &["id", "session_id", "native_session_id"]) else {
                    continue;
                };
                let native = pick(&row, &["native_session_id", "native_session"])
                    .unwrap_or_else(|| id.clone());
                let source_kind = pick(&row, &["source", "channel", "channel_uid", "channel_name"])
                    .unwrap_or_else(|| "channel".to_owned());
                let agent = pick(&row, &["agent", "agent_name", "agent_type"])
                    .unwrap_or_else(|| "claude".to_owned());
                let cwd = pick(&row, &["cwd", "working_dir", "directory", "workspace"])
                    .unwrap_or_default();
                let title = pick(&row, &["title", "name"]).unwrap_or_default();
                let updated = pick_i64(
                    &row,
                    &["updated_at", "updated", "last_active_at", "last_active"],
                )
                .unwrap_or_else(now_secs);
                target
                    .execute(
                        "INSERT OR REPLACE INTO remote_sessions
                         (id, source, agent, native_session_id, cwd, title, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        rusqlite::params![id, source_kind, agent, native, cwd, title, updated],
                    )
                    .map_err(|e| e.to_string())?;
                count += 1;
                continue;
            }
            if !has_thread_cols && lower != "conversations" {
                continue;
            }
            let Some(channel_uid) = pick(
                &row,
                &[
                    "channel_uid",
                    "channel",
                    "channel_id",
                    "channel_name",
                    "channel_type",
                    "provider",
                    "source",
                ],
            ) else {
                continue;
            };
            let Some(chat_id) = pick(&row, &["chat_id", "chat", "chat_key"]) else {
                continue;
            };
            let thread_id = pick(&row, &["thread_id", "thread", "thread_key"]).unwrap_or_default();
            let conversation_id = pick(
                &row,
                &[
                    "conversation_id",
                    "conversation",
                    "active_conversation_id",
                    "session_id",
                    "session",
                    "id",
                ],
            )
            .unwrap_or_else(|| format!("{channel_uid}-{chat_id}-{thread_id}"));
            let agent = pick(
                &row,
                &[
                    "agent",
                    "agent_name",
                    "agent_type",
                    "default_agent",
                    "preferred_agent",
                ],
            )
            .unwrap_or_else(|| "claude".to_owned());
            let native = pick(
                &row,
                &["native_session_id", "native_session", "resume_session_id"],
            )
            .or_else(|| pick(&row, &["session_id"]))
            .unwrap_or_default();
            let cwd =
                pick(&row, &["cwd", "working_dir", "directory", "workspace"]).unwrap_or_default();
            let title =
                pick(&row, &["title", "name", "parallel_title", "topic"]).unwrap_or_default();
            let updated = pick_i64(
                &row,
                &["updated_at", "updated", "last_active_at", "last_active"],
            )
            .unwrap_or_else(now_secs);
            let model = pick(&row, &["model", "preferred_model"]).unwrap_or_default();
            target
                .execute(
                    "INSERT OR REPLACE INTO channel_conversations
                     (conversation_id, channel_uid, agent, native_session_id, model, cwd, title, status, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', ?8, ?8)",
                    rusqlite::params![conversation_id, channel_uid, agent, native, model, cwd, title, updated],
                )
                .map_err(|e| e.to_string())?;
            if !already_exact_threads || has_thread_cols {
                target
                    .execute(
                        "INSERT OR REPLACE INTO channel_thread_conversations
                         (channel_uid, chat_id, thread_id, active_conversation_id, preferred_agent, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        rusqlite::params![channel_uid, chat_id, thread_id, conversation_id, agent, updated],
                    )
                    .map_err(|e| e.to_string())?;
                target
                    .execute(
                        "INSERT OR IGNORE INTO channel_thread_history
                         (channel_uid, chat_id, thread_id, conversation_id, chat_kind)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        rusqlite::params![
                            channel_uid,
                            chat_id,
                            thread_id,
                            conversation_id,
                            pick(&row, &["chat_kind", "kind"])
                        ],
                    )
                    .map_err(|e| e.to_string())?;
            }
            if !native.is_empty() {
                target
                    .execute(
                        "INSERT OR REPLACE INTO remote_sessions
                         (id, source, agent, native_session_id, cwd, title, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        rusqlite::params![
                            conversation_id,
                            channel_uid,
                            agent,
                            native,
                            cwd,
                            title,
                            updated
                        ],
                    )
                    .map_err(|e| e.to_string())?;
            }
            count += 1;
        }
    }
    Ok(count)
}

fn now_secs() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
