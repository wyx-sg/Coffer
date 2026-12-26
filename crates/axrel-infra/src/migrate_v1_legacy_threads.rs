//! Real v1 Python `runs.db` thread/conversation schema mapping (`resource_uid`).

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{Connection, params};

use crate::logging::parse_rfc3339_to_epoch;
use crate::migrate_v1_threads::{pick, pick_i64, row_map};

#[derive(Debug, Clone, Default)]
struct LegacyConversation {
    agent: String,
    native_session_id: String,
    cwd: String,
    title: String,
    updated_at: i64,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn agent_name(raw: Option<String>) -> String {
    let lower = raw.unwrap_or_default().to_ascii_lowercase();
    if lower.contains("claude") {
        "claude".to_owned()
    } else if lower.contains("codex") {
        "codex".to_owned()
    } else if lower.is_empty() {
        "claude".to_owned()
    } else {
        lower
    }
}

fn timestamp(row: &HashMap<String, Value>, keys: &[&str], fallback: i64) -> i64 {
    if let Some(value) = pick_i64(row, keys) {
        return value;
    }
    let Some(raw) = pick(row, keys) else {
        return fallback;
    };
    if let Ok(value) = raw.parse::<i64>() {
        return value;
    }
    parse_rfc3339_to_epoch(&raw).unwrap_or(fallback)
}

fn optional_timestamp(row: &HashMap<String, Value>, key: &str) -> Option<i64> {
    match row.get(key) {
        Some(Value::Integer(value)) => Some(*value),
        Some(Value::Real(value)) => Some(*value as i64),
        Some(Value::Text(text)) if !text.trim().is_empty() => text
            .trim()
            .parse::<i64>()
            .ok()
            .or_else(|| parse_rfc3339_to_epoch(text)),
        _ => None,
    }
}

fn config_field(raw: Option<&str>, field: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(raw?).ok()?;
    parsed
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .filter(|value| !value.trim().is_empty())
}

fn import_conversations(
    source: &Connection,
    target: &Connection,
    out: &mut HashMap<String, LegacyConversation>,
) -> Result<usize, String> {
    let (_cols, rows) = row_map(source, "conversations")?;
    let mut count = 0usize;
    for row in rows {
        let Some(id) = pick(&row, &["id", "conversation_id"]) else {
            continue;
        };
        let channel_uid = pick(&row, &["channel_uid", "resource_uid"]).unwrap_or_default();
        let agent = agent_name(pick(&row, &["agent_key", "agent"]));
        let config = pick(&row, &["agent_config"]);
        let native_session_id = config_field(config.as_deref(), "session_id")
            .or_else(|| pick(&row, &["native_session_id"]))
            .unwrap_or_default();
        let cwd = config_field(config.as_deref(), "cwd")
            .or_else(|| pick(&row, &["cwd"]))
            .unwrap_or_default();
        let title = pick(&row, &["title"]).unwrap_or_default();
        let created = timestamp(&row, &["created_at"], now_secs());
        let updated = timestamp(&row, &["updated_at"], created);
        target
            .execute(
                "INSERT OR REPLACE INTO channel_conversations
                 (conversation_id, channel_uid, agent, native_session_id, model, cwd, title, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, 'active', ?7, ?8)",
                params![id, channel_uid, agent, native_session_id, cwd, title, created, updated],
            )
            .map_err(|e| format!("import legacy conversation: {e}"))?;
        out.insert(
            id,
            LegacyConversation {
                agent,
                native_session_id,
                cwd,
                title,
                updated_at: updated,
            },
        );
        count += 1;
    }
    Ok(count)
}

fn import_threads(
    source: &Connection,
    target: &Connection,
    conversations: &HashMap<String, LegacyConversation>,
) -> Result<usize, String> {
    let (_cols, rows) = row_map(source, "channel_thread_conversations")?;
    let mut count = 0usize;
    for row in rows {
        let channel_uid = pick(&row, &["resource_uid", "channel_uid"]).unwrap_or_default();
        let Some(chat_id) = pick(&row, &["chat_id"]) else {
            continue;
        };
        let thread_id = pick(&row, &["thread_id"]).unwrap_or_default();
        let active = pick(&row, &["active_conversation_id"]);
        let preferred_agent = pick(&row, &["preferred_agent"]).map(|a| agent_name(Some(a)));
        let preferred_model = pick(&row, &["preferred_model"]);
        let preferred_cwd = pick(&row, &["preferred_cwd"]);
        let chat_kind = pick(&row, &["chat_kind"]);
        let parallel_ordinal = pick_i64(&row, &["parallel_ordinal"]);
        let parallel_title = pick(&row, &["parallel_title"]);
        let parallel_closed_at = optional_timestamp(&row, "parallel_closed_at");
        let updated = timestamp(&row, &["updated_at"], now_secs());
        target
            .execute(
                "INSERT OR REPLACE INTO channel_thread_conversations
                 (channel_uid, chat_id, thread_id, active_conversation_id, preferred_agent,
                  preferred_model, preferred_cwd, chat_kind, parallel_ordinal, parallel_title,
                  parallel_closed_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    channel_uid,
                    chat_id,
                    thread_id,
                    active,
                    preferred_agent,
                    preferred_model,
                    preferred_cwd,
                    chat_kind,
                    parallel_ordinal,
                    parallel_title,
                    parallel_closed_at,
                    updated
                ],
            )
            .map_err(|e| format!("import legacy thread binding: {e}"))?;
        count += 1;
        if let Some(active_id) = active.as_deref()
            && let Some(conv) = conversations.get(active_id)
            && !conv.native_session_id.is_empty()
            && parallel_closed_at.is_none()
        {
            target
                .execute(
                    "INSERT OR REPLACE INTO remote_sessions
                     (id, source, agent, native_session_id, cwd, title, updated_at)
                     VALUES (?1, 'seatalk', ?2, ?3, ?4, ?5, ?6)",
                    params![
                        active_id,
                        conv.agent,
                        conv.native_session_id,
                        conv.cwd,
                        conv.title,
                        conv.updated_at
                    ],
                )
                .map_err(|e| format!("import legacy remote session: {e}"))?;
            count += 1;
        }
    }
    Ok(count)
}

fn import_history(source: &Connection, target: &Connection) -> Result<usize, String> {
    let (_cols, rows) = row_map(source, "channel_thread_history")?;
    let mut count = 0usize;
    for row in rows {
        let channel_uid = pick(&row, &["resource_uid", "channel_uid"]).unwrap_or_default();
        let Some(chat_id) = pick(&row, &["chat_id"]) else {
            continue;
        };
        let thread_id = pick(&row, &["thread_id"]).unwrap_or_default();
        let Some(conversation_id) = pick(&row, &["conversation_id"]) else {
            continue;
        };
        let chat_kind = pick(&row, &["chat_kind"]);
        let opened_at = timestamp(&row, &["opened_at"], now_secs());
        target
            .execute(
                "INSERT OR IGNORE INTO channel_thread_history
                 (channel_uid, chat_id, thread_id, conversation_id, chat_kind, opened_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    channel_uid,
                    chat_id,
                    thread_id,
                    conversation_id,
                    chat_kind,
                    opened_at
                ],
            )
            .map_err(|e| format!("import legacy thread history: {e}"))?;
        count += 1;
    }
    Ok(count)
}

fn import_cursors(source: &Connection, target: &Connection) -> Result<usize, String> {
    let (_cols, rows) = row_map(source, "channel_thread_cursors")?;
    let mut count = 0usize;
    for row in rows {
        let channel_uid = pick(&row, &["resource_uid", "channel_uid"]).unwrap_or_default();
        let Some(chat_id) = pick(&row, &["chat_id"]) else {
            continue;
        };
        let thread_id = pick(&row, &["thread_id"]).unwrap_or_default();
        let Some(conversation_id) = pick(&row, &["conversation_id"]) else {
            continue;
        };
        let Some(last_message_id) = pick(&row, &["last_message_id"]) else {
            continue;
        };
        let last_message_at = timestamp(&row, &["last_message_at"], now_secs());
        let updated = timestamp(&row, &["updated_at"], last_message_at);
        target
            .execute(
                "INSERT OR REPLACE INTO channel_thread_cursors
                 (channel_uid, chat_id, thread_id, conversation_id, last_message_id, last_message_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    channel_uid,
                    chat_id,
                    thread_id,
                    conversation_id,
                    last_message_id,
                    last_message_at,
                    updated
                ],
            )
            .map_err(|e| format!("import legacy thread cursor: {e}"))?;
        count += 1;
    }
    Ok(count)
}

fn import_replies(source: &Connection, target: &Connection) -> Result<usize, String> {
    let (_cols, rows) = row_map(source, "channel_replies")?;
    let mut count = 0usize;
    for row in rows {
        let Some(reply_id) = pick(&row, &["reply_id"]) else {
            continue;
        };
        let channel_uid = pick(&row, &["resource_uid", "channel_uid"]).unwrap_or_default();
        let Some(chat_id) = pick(&row, &["chat_id"]) else {
            continue;
        };
        let thread_id = pick(&row, &["thread_id"]).unwrap_or_default();
        let Some(chat_kind) = pick(&row, &["chat_kind"]) else {
            continue;
        };
        let message_ids =
            pick(&row, &["message_ids", "message_ids_json"]).unwrap_or_else(|| "[]".to_owned());
        let sent_at = timestamp(&row, &["sent_at"], now_secs());
        target
            .execute(
                "INSERT OR REPLACE INTO channel_replies
                 (reply_id, channel_uid, chat_id, thread_id, chat_kind, message_ids_json, sent_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    reply_id,
                    channel_uid,
                    chat_id,
                    thread_id,
                    chat_kind,
                    message_ids,
                    sent_at
                ],
            )
            .map_err(|e| format!("import legacy channel reply: {e}"))?;
        count += 1;
    }
    Ok(count)
}

pub fn import_legacy_schema(
    source: &Connection,
    target: &Connection,
    source_tables: &HashSet<String>,
) -> Result<usize, String> {
    let mut conversations = HashMap::new();
    let mut total = 0usize;
    if source_tables.contains("conversations") {
        total += import_conversations(source, target, &mut conversations)?;
    }
    if source_tables.contains("channel_thread_conversations") {
        total += import_threads(source, target, &conversations)?;
    }
    if source_tables.contains("channel_thread_history") {
        total += import_history(source, target)?;
    }
    if source_tables.contains("channel_thread_cursors") {
        total += import_cursors(source, target)?;
    }
    if source_tables.contains("channel_replies") {
        total += import_replies(source, target)?;
    }
    Ok(total)
}
