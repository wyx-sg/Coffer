//! Writer-thread SQL helpers for the V2 channel tables.

use rusqlite::{Connection, params};

use crate::sqlite::{DbError, PlaceRow};
use crate::sqlite_channels::{
    ChannelReplyRow, ConversationRow, ThreadBindingRow, ThreadHistoryRow,
};

pub(crate) fn load_thread_binding(
    conn: &Connection,
    channel_uid: &str,
    chat_id: &str,
    thread_id: &str,
) -> Result<Option<ThreadBindingRow>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT active_conversation_id, preferred_agent, preferred_model, preferred_cwd,
                chat_kind, parallel_ordinal, parallel_title, parallel_closed_at
         FROM channel_thread_conversations
         WHERE channel_uid = ?1 AND chat_id = ?2 AND thread_id = ?3",
    )?;
    let mut rows = stmt.query(params![channel_uid, chat_id, thread_id])?;
    if let Some(row) = rows.next()? {
        return Ok(Some(ThreadBindingRow {
            channel_uid: channel_uid.to_owned(),
            chat_id: chat_id.to_owned(),
            thread_id: thread_id.to_owned(),
            active_conversation_id: row.get(0)?,
            preferred_agent: row.get(1)?,
            preferred_model: row.get(2)?,
            preferred_cwd: row.get(3)?,
            chat_kind: row.get(4)?,
            parallel_ordinal: row.get(5)?,
            parallel_title: row.get(6)?,
            parallel_closed_at: row.get(7)?,
        }));
    }
    Ok(None)
}

pub(crate) fn save_thread_binding(
    conn: &Connection,
    row: &ThreadBindingRow,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO channel_thread_conversations
            (channel_uid, chat_id, thread_id, active_conversation_id, preferred_agent,
             preferred_model, preferred_cwd, chat_kind, parallel_ordinal, parallel_title,
             parallel_closed_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, unixepoch())
         ON CONFLICT(channel_uid, chat_id, thread_id) DO UPDATE SET
            active_conversation_id = excluded.active_conversation_id,
            preferred_agent = excluded.preferred_agent,
            preferred_model = excluded.preferred_model,
            preferred_cwd = excluded.preferred_cwd,
            chat_kind = excluded.chat_kind,
            parallel_ordinal = excluded.parallel_ordinal,
            parallel_title = excluded.parallel_title,
            parallel_closed_at = excluded.parallel_closed_at,
            updated_at = unixepoch()",
        params![
            row.channel_uid,
            row.chat_id,
            row.thread_id,
            row.active_conversation_id,
            row.preferred_agent,
            row.preferred_model,
            row.preferred_cwd,
            row.chat_kind,
            row.parallel_ordinal,
            row.parallel_title,
            row.parallel_closed_at
        ],
    )?;
    Ok(())
}

pub(crate) fn load_conversation(
    conn: &Connection,
    conversation_id: &str,
) -> Result<Option<ConversationRow>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT conversation_id, channel_uid, agent, native_session_id, model, cwd, title, status
         FROM channel_conversations WHERE conversation_id = ?1",
    )?;
    let mut rows = stmt.query(params![conversation_id])?;
    if let Some(row) = rows.next()? {
        return Ok(Some(ConversationRow {
            conversation_id: row.get(0)?,
            channel_uid: row.get(1)?,
            agent: row.get(2)?,
            native_session_id: row.get(3)?,
            model: row.get(4)?,
            cwd: row.get(5)?,
            title: row.get(6)?,
            status: row.get(7)?,
        }));
    }
    Ok(None)
}

pub(crate) fn save_conversation(conn: &Connection, row: &ConversationRow) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO channel_conversations
            (conversation_id, channel_uid, agent, native_session_id, model, cwd, title, status, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, unixepoch())
         ON CONFLICT(conversation_id) DO UPDATE SET
            agent = excluded.agent,
            native_session_id = excluded.native_session_id,
            model = excluded.model,
            cwd = excluded.cwd,
            title = excluded.title,
            status = excluded.status,
            updated_at = unixepoch()",
        params![
            row.conversation_id,
            row.channel_uid,
            row.agent,
            row.native_session_id,
            row.model,
            row.cwd,
            row.title,
            row.status
        ],
    )?;
    Ok(())
}

pub(crate) fn load_poll_offset(
    conn: &Connection,
    channel_uid: &str,
) -> Result<Option<i64>, DbError> {
    let mut stmt =
        conn.prepare("SELECT last_update_id FROM channel_poll_offsets WHERE channel_uid = ?1")?;
    let mut rows = stmt.query(params![channel_uid])?;
    if let Some(row) = rows.next()? {
        return Ok(Some(row.get(0)?));
    }
    Ok(None)
}

pub(crate) fn save_poll_offset(
    conn: &Connection,
    channel_uid: &str,
    last_update_id: i64,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO channel_poll_offsets (channel_uid, last_update_id, updated_at)
         VALUES (?1, ?2, unixepoch())
         ON CONFLICT(channel_uid) DO UPDATE SET
            last_update_id = excluded.last_update_id,
            updated_at = unixepoch()",
        params![channel_uid, last_update_id],
    )?;
    Ok(())
}

pub(crate) fn record_reply(conn: &Connection, row: &ChannelReplyRow) -> Result<(), DbError> {
    conn.execute(
        "INSERT OR REPLACE INTO channel_replies
            (reply_id, channel_uid, chat_id, thread_id, chat_kind, message_ids_json, sent_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, unixepoch())",
        params![
            row.reply_id,
            row.channel_uid,
            row.chat_id,
            row.thread_id,
            row.chat_kind,
            row.message_ids_json
        ],
    )?;
    Ok(())
}

pub(crate) fn recent_replies(
    conn: &Connection,
    channel_uid: &str,
    chat_id: &str,
    limit: i64,
) -> Result<Vec<ChannelReplyRow>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT reply_id, channel_uid, chat_id, thread_id, chat_kind, message_ids_json
         FROM channel_replies WHERE channel_uid = ?1 AND chat_id = ?2
         ORDER BY sent_at DESC, rowid DESC LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![channel_uid, chat_id, limit], |row| {
        Ok(ChannelReplyRow {
            reply_id: row.get(0)?,
            channel_uid: row.get(1)?,
            chat_id: row.get(2)?,
            thread_id: row.get(3)?,
            chat_kind: row.get(4)?,
            message_ids_json: row.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub(crate) fn insert_thread_history(
    conn: &Connection,
    row: &ThreadHistoryRow,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT OR IGNORE INTO channel_thread_history
            (channel_uid, chat_id, thread_id, conversation_id, chat_kind)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            row.channel_uid,
            row.chat_id,
            row.thread_id,
            row.conversation_id,
            row.chat_kind
        ],
    )?;
    Ok(())
}

pub(crate) fn list_thread_history(
    conn: &Connection,
    channel_uid: &str,
    chat_id: &str,
    thread_id: &str,
) -> Result<Vec<ThreadHistoryRow>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT channel_uid, chat_id, thread_id, conversation_id, chat_kind
         FROM channel_thread_history
         WHERE channel_uid = ?1 AND chat_id = ?2 AND thread_id = ?3
         ORDER BY id DESC",
    )?;
    let rows = stmt.query_map(params![channel_uid, chat_id, thread_id], |row| {
        Ok(ThreadHistoryRow {
            channel_uid: row.get(0)?,
            chat_id: row.get(1)?,
            thread_id: row.get(2)?,
            conversation_id: row.get(3)?,
            chat_kind: row.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub(crate) fn delete_channel_data(conn: &Connection, channel_uid: &str) -> Result<(), DbError> {
    let tx = conn.unchecked_transaction()?;
    for table in [
        "channel_conversations",
        "channel_thread_conversations",
        "channel_thread_history",
        "channel_thread_cursors",
        "channel_replies",
        "channel_poll_offsets",
    ] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE channel_uid = ?1"),
            params![channel_uid],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn place_for_conversation(
    conn: &Connection,
    conversation_id: &str,
) -> Result<Option<PlaceRow>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT channel_uid, chat_id, thread_id, chat_kind
         FROM channel_thread_history WHERE conversation_id = ?1 ORDER BY id DESC LIMIT 1",
    )?;
    let mut rows = stmt.query(params![conversation_id])?;
    if let Some(row) = rows.next()? {
        return Ok(Some((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?
                .unwrap_or_else(|| "direct".to_owned()),
        )));
    }
    Ok(None)
}

pub(crate) fn load_thread_cursor(
    conn: &Connection,
    channel_uid: &str,
    chat_id: &str,
    thread_id: &str,
    conversation_id: &str,
) -> Result<Option<(String, i64)>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT last_message_id, last_message_at FROM channel_thread_cursors
         WHERE channel_uid = ?1 AND chat_id = ?2 AND thread_id = ?3 AND conversation_id = ?4",
    )?;
    let mut rows = stmt.query(params![channel_uid, chat_id, thread_id, conversation_id])?;
    if let Some(row) = rows.next()? {
        return Ok(Some((row.get(0)?, row.get(1)?)));
    }
    Ok(None)
}

pub(crate) fn save_thread_cursor(
    conn: &Connection,
    channel_uid: &str,
    chat_id: &str,
    thread_id: &str,
    conversation_id: &str,
    last_message_id: &str,
    last_message_at: i64,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO channel_thread_cursors
            (channel_uid, chat_id, thread_id, conversation_id, last_message_id, last_message_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, unixepoch())
         ON CONFLICT(channel_uid, chat_id, thread_id, conversation_id) DO UPDATE SET
            last_message_id = excluded.last_message_id,
            last_message_at = excluded.last_message_at,
            updated_at = unixepoch()",
        params![
            channel_uid,
            chat_id,
            thread_id,
            conversation_id,
            last_message_id,
            last_message_at
        ],
    )?;
    Ok(())
}
