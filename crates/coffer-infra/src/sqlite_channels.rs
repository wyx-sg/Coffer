//! `runs.db` linear V2 migration (channel tables) and channel persistence queries.

use rusqlite::Connection;

use crate::sqlite::{DbCommand, DbError, PlaceRow, RunsDb};

pub(crate) const V2_CHANNEL_SQL: &str = "
CREATE TABLE IF NOT EXISTS channel_conversations (
    conversation_id TEXT PRIMARY KEY,
    channel_uid TEXT NOT NULL,
    agent TEXT NOT NULL,
    native_session_id TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL DEFAULT '',
    cwd TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX IF NOT EXISTS idx_ch_conv_channel ON channel_conversations(channel_uid, updated_at DESC);
CREATE TABLE IF NOT EXISTS channel_thread_conversations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    channel_uid TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    thread_id TEXT NOT NULL DEFAULT '',
    active_conversation_id TEXT,
    preferred_agent TEXT,
    preferred_model TEXT,
    preferred_cwd TEXT,
    chat_kind TEXT,
    parallel_ordinal INTEGER,
    parallel_title TEXT,
    parallel_closed_at INTEGER,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE(channel_uid, chat_id, thread_id)
);
CREATE INDEX IF NOT EXISTS idx_ch_thr_channel ON channel_thread_conversations(channel_uid);
CREATE TABLE IF NOT EXISTS channel_thread_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    channel_uid TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    thread_id TEXT NOT NULL DEFAULT '',
    conversation_id TEXT NOT NULL UNIQUE,
    chat_kind TEXT,
    opened_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX IF NOT EXISTS idx_ch_hist_lookup ON channel_thread_history(channel_uid, chat_id, thread_id, id DESC);
CREATE TABLE IF NOT EXISTS channel_thread_cursors (
    channel_uid TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    conversation_id TEXT NOT NULL,
    last_message_id TEXT NOT NULL,
    last_message_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (channel_uid, chat_id, thread_id, conversation_id)
);
CREATE TABLE IF NOT EXISTS channel_replies (
    reply_id TEXT PRIMARY KEY,
    channel_uid TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    thread_id TEXT NOT NULL DEFAULT '',
    chat_kind TEXT NOT NULL,
    message_ids_json TEXT NOT NULL,
    sent_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX IF NOT EXISTS idx_ch_rep_lookup ON channel_replies(channel_uid, chat_id, sent_at DESC);
CREATE TABLE IF NOT EXISTS channel_poll_offsets (
    channel_uid TEXT PRIMARY KEY,
    last_update_id INTEGER NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch())
);
";

pub(crate) fn apply_v2(conn: &Connection) -> Result<(), DbError> {
    conn.execute_batch(V2_CHANNEL_SQL)?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct ThreadBindingRow {
    pub channel_uid: String,
    pub chat_id: String,
    pub thread_id: String,
    pub active_conversation_id: Option<String>,
    pub preferred_agent: Option<String>,
    pub preferred_model: Option<String>,
    pub preferred_cwd: Option<String>,
    pub chat_kind: Option<String>,
    pub parallel_ordinal: Option<i64>,
    pub parallel_title: Option<String>,
    pub parallel_closed_at: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct ConversationRow {
    pub conversation_id: String,
    pub channel_uid: String,
    pub agent: String,
    pub native_session_id: String,
    pub model: String,
    pub cwd: String,
    pub title: String,
    pub status: String,
}

#[derive(Debug, Clone, Default)]
pub struct ChannelReplyRow {
    pub reply_id: String,
    pub channel_uid: String,
    pub chat_id: String,
    pub thread_id: String,
    pub chat_kind: String,
    pub message_ids_json: String,
}

#[derive(Debug, Clone, Default)]
pub struct ThreadHistoryRow {
    pub channel_uid: String,
    pub chat_id: String,
    pub thread_id: String,
    pub conversation_id: String,
    pub chat_kind: String,
}

impl RunsDb {
    pub async fn load_thread_binding(
        &self,
        channel_uid: &str,
        chat_id: &str,
        thread_id: &str,
    ) -> Result<Option<ThreadBindingRow>, DbError> {
        let (channel_uid, chat_id, thread_id) = (
            channel_uid.to_owned(),
            chat_id.to_owned(),
            thread_id.to_owned(),
        );
        self.send(|reply| DbCommand::LoadThreadBinding {
            channel_uid,
            chat_id,
            thread_id,
            reply,
        })
        .await
    }

    pub fn save_thread_binding(&self, row: ThreadBindingRow) -> Result<(), DbError> {
        self.send_nowait(|reply| DbCommand::SaveThreadBinding { row, reply })
    }

    pub async fn load_conversation(&self, id: &str) -> Result<Option<ConversationRow>, DbError> {
        let conversation_id = id.to_owned();
        self.send(|reply| DbCommand::LoadConversation {
            conversation_id,
            reply,
        })
        .await
    }

    pub fn save_conversation(&self, row: ConversationRow) -> Result<(), DbError> {
        self.send_nowait(|reply| DbCommand::SaveConversation { row, reply })
    }

    pub async fn load_poll_offset(&self, channel_uid: &str) -> Result<Option<i64>, DbError> {
        let channel_uid = channel_uid.to_owned();
        self.send(|reply| DbCommand::LoadPollOffset { channel_uid, reply })
            .await
    }

    pub fn save_poll_offset(&self, channel_uid: &str, last_update_id: i64) -> Result<(), DbError> {
        let channel_uid = channel_uid.to_owned();
        self.send_nowait(|reply| DbCommand::SavePollOffset {
            channel_uid,
            last_update_id,
            reply,
        })
    }

    pub fn record_channel_reply(&self, row: ChannelReplyRow) -> Result<(), DbError> {
        self.send_nowait(|reply| DbCommand::RecordReply { row, reply })
    }

    pub async fn recent_channel_replies(
        &self,
        channel_uid: &str,
        chat_id: &str,
        limit: i64,
    ) -> Result<Vec<ChannelReplyRow>, DbError> {
        let (channel_uid, chat_id) = (channel_uid.to_owned(), chat_id.to_owned());
        self.send(|reply| DbCommand::RecentReplies {
            channel_uid,
            chat_id,
            limit,
            reply,
        })
        .await
    }

    pub fn insert_thread_history(&self, row: ThreadHistoryRow) -> Result<(), DbError> {
        self.send_nowait(|reply| DbCommand::InsertThreadHistory { row, reply })
    }

    pub async fn list_thread_history(
        &self,
        channel_uid: &str,
        chat_id: &str,
        thread_id: &str,
    ) -> Result<Vec<ThreadHistoryRow>, DbError> {
        let (channel_uid, chat_id, thread_id) = (
            channel_uid.to_owned(),
            chat_id.to_owned(),
            thread_id.to_owned(),
        );
        self.send(|reply| DbCommand::ListThreadHistory {
            channel_uid,
            chat_id,
            thread_id,
            reply,
        })
        .await
    }

    pub fn delete_channel_data(&self, channel_uid: &str) -> Result<(), DbError> {
        let channel_uid = channel_uid.to_owned();
        self.send_nowait(|reply| DbCommand::DeleteChannelData { channel_uid, reply })
    }

    pub async fn place_for_conversation(
        &self,
        conversation_id: &str,
    ) -> Result<Option<PlaceRow>, DbError> {
        let conversation_id = conversation_id.to_owned();
        self.send(|reply| DbCommand::PlaceForConversation {
            conversation_id,
            reply,
        })
        .await
    }

    pub async fn load_thread_cursor(
        &self,
        channel_uid: &str,
        chat_id: &str,
        thread_id: &str,
        conversation_id: &str,
    ) -> Result<Option<(String, i64)>, DbError> {
        let (channel_uid, chat_id, thread_id, conversation_id) = (
            channel_uid.to_owned(),
            chat_id.to_owned(),
            thread_id.to_owned(),
            conversation_id.to_owned(),
        );
        self.send(|reply| DbCommand::LoadThreadCursor {
            channel_uid,
            chat_id,
            thread_id,
            conversation_id,
            reply,
        })
        .await
    }

    pub fn save_thread_cursor(
        &self,
        channel_uid: &str,
        chat_id: &str,
        thread_id: &str,
        conversation_id: &str,
        last_message_id: &str,
        last_message_at: i64,
    ) -> Result<(), DbError> {
        let (channel_uid, chat_id, thread_id, conversation_id, last_message_id) = (
            channel_uid.to_owned(),
            chat_id.to_owned(),
            thread_id.to_owned(),
            conversation_id.to_owned(),
            last_message_id.to_owned(),
        );
        self.send_nowait(|reply| DbCommand::SaveThreadCursor {
            channel_uid,
            chat_id,
            thread_id,
            conversation_id,
            last_message_id,
            last_message_at,
            reply,
        })
    }
}

// -- writer helpers -----------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn v2_migration_creates_tables_and_cascade_delete_clears_channel() {
        let dir = std::env::temp_dir().join(format!("coffer-chdb-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = RunsDb::open(&dir.join("runs.db")).unwrap();
        db.save_thread_binding(ThreadBindingRow {
            channel_uid: "ch-1".to_owned(),
            chat_id: "42".to_owned(),
            thread_id: String::new(),
            active_conversation_id: Some("conv-1".to_owned()),
            preferred_agent: Some("claude".to_owned()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            db.load_thread_binding("ch-1", "42", "")
                .await
                .unwrap()
                .unwrap()
                .active_conversation_id
                .as_deref(),
            Some("conv-1")
        );
        db.save_poll_offset("ch-1", 99).unwrap();
        assert_eq!(db.load_poll_offset("ch-1").await.unwrap(), Some(99));
        db.save_conversation(ConversationRow {
            conversation_id: "conv-1".to_owned(),
            channel_uid: "ch-1".to_owned(),
            agent: "claude".to_owned(),
            cwd: "/tmp".to_owned(),
            status: "active".to_owned(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            db.load_conversation("conv-1")
                .await
                .unwrap()
                .unwrap()
                .native_session_id,
            ""
        );
        db.record_channel_reply(ChannelReplyRow {
            reply_id: "rep-1".to_owned(),
            channel_uid: "ch-1".to_owned(),
            chat_id: "42".to_owned(),
            chat_kind: "direct".to_owned(),
            message_ids_json: "[\"1\"]".to_owned(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            db.recent_channel_replies("ch-1", "42", 5)
                .await
                .unwrap()
                .len(),
            1
        );
        db.insert_thread_history(ThreadHistoryRow {
            channel_uid: "ch-1".to_owned(),
            chat_id: "42".to_owned(),
            conversation_id: "conv-1".to_owned(),
            chat_kind: "direct".to_owned(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            db.list_thread_history("ch-1", "42", "")
                .await
                .unwrap()
                .len(),
            1
        );
        db.delete_channel_data("ch-1").unwrap();
        assert!(
            db.load_thread_binding("ch-1", "42", "")
                .await
                .unwrap()
                .is_none()
        );
        assert!(db.load_poll_offset("ch-1").await.unwrap().is_none());
        assert!(db.load_conversation("conv-1").await.unwrap().is_none());
        db.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
