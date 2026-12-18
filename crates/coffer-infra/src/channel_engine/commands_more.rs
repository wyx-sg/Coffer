//! Additional retained slash commands: /resume, /del, /thread, /close.

use coffer_domain::channel::{ChatKind, InboundMessage};

use super::engine::{EngineRuntime, SessionState};
use super::session_state::persist_binding;

impl EngineRuntime {
    pub(super) async fn cmd_resume(&mut self, inbound: &InboundMessage, arg: Option<String>) {
        let key = self.session_key_for(inbound);
        self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
            .await;
        let uid = self.config.uid.clone();
        let db = self.db.clone();
        let was_closed = self
            .state
            .sessions
            .get(&key)
            .map(|session| session.closed)
            .unwrap_or(false);
        if was_closed {
            if let Some(session) = self.state.sessions.get_mut(&key) {
                session.closed = false;
                persist_binding(&db, &uid, &key.0, &key.1, session);
            }
            self.send_command_reply(inbound, "Thread resumed.", None)
                .await;
            return;
        }
        let history = self
            .db
            .list_thread_history(&uid, &key.0, &key.1)
            .await
            .unwrap_or_default();
        match arg {
            None => {
                if history.is_empty() {
                    self.send_command_reply(inbound, "No earlier conversations.", None)
                        .await;
                } else {
                    let mut lines = vec!["Conversations:".to_owned()];
                    for (idx, row) in history.iter().enumerate() {
                        lines.push(format!("{}. {}", idx + 1, row.conversation_id));
                    }
                    self.send_command_reply(inbound, &lines.join("\n"), None)
                        .await;
                }
            }
            Some(raw) => {
                let token = raw
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let chosen = if let Ok(index) = token.parse::<usize>() {
                    history.get(index.saturating_sub(1)).cloned()
                } else {
                    history
                        .iter()
                        .find(|row| row.conversation_id == token)
                        .cloned()
                };
                let Some(chosen) = chosen else {
                    self.send_command_reply(inbound, "Conversation not found.", None)
                        .await;
                    return;
                };
                match self
                    .db
                    .load_conversation(&chosen.conversation_id)
                    .await
                    .ok()
                    .flatten()
                {
                    Some(conv) => {
                        if let Some(session) = self.state.sessions.get_mut(&key) {
                            session.active_conv = Some(conv);
                            persist_binding(&db, &uid, &key.0, &key.1, session);
                        }
                        self.send_command_reply(
                            inbound,
                            &format!("Resumed {}.", chosen.conversation_id),
                            None,
                        )
                        .await;
                    }
                    None => {
                        self.send_command_reply(inbound, "Conversation not found.", None)
                            .await;
                    }
                }
            }
        }
    }

    pub(super) async fn cmd_del(&mut self, inbound: &InboundMessage) {
        let caps = self.adapter.capabilities();
        if !caps.delete {
            let label = self.adapter.platform_label();
            let text = if label == "SeaTalk" {
                "SeaTalk cannot delete messages.".to_owned()
            } else {
                format!("{label} does not support deleting messages.")
            };
            self.send_command_reply(inbound, &text, None).await;
            return;
        }
        let key = self.session_key_for(inbound);
        self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
            .await;
        let mut ids: Vec<String> = self
            .state
            .sessions
            .get(&key)
            .map(|session| session.last_reply_ids.clone())
            .unwrap_or_default();
        let recent = self
            .db
            .recent_channel_replies(&self.config.uid, &inbound.chat_id, 1)
            .await
            .unwrap_or_default();
        if ids.is_empty() {
            if let Some(row) = recent.first() {
                ids =
                    serde_json::from_str::<Vec<String>>(&row.message_ids_json).unwrap_or_default();
            }
        }
        if ids.is_empty() {
            self.send_command_reply(inbound, "Nothing to delete.", None)
                .await;
            return;
        }
        for id in &ids {
            let _ = self.adapter.delete_message(&inbound.chat_id, id).await;
        }
        if !inbound.platform_message_id.is_empty() {
            let _ = self
                .adapter
                .delete_message(&inbound.chat_id, &inbound.platform_message_id)
                .await;
        }
        if let Some(session) = self.state.sessions.get_mut(&key) {
            session.last_reply_ids.clear();
        }
        if let Some(row) = recent.first() {
            let _ = self
                .db
                .record_channel_reply(crate::sqlite_channels::ChannelReplyRow {
                    reply_id: row.reply_id.clone(),
                    channel_uid: row.channel_uid.clone(),
                    chat_id: row.chat_id.clone(),
                    thread_id: row.thread_id.clone(),
                    chat_kind: row.chat_kind.clone(),
                    message_ids_json: "[]".to_owned(),
                });
        }
    }

    pub(super) async fn cmd_thread(&mut self, inbound: &InboundMessage, title: Option<String>) {
        if inbound.chat_kind == ChatKind::Group {
            self.send_command_reply(inbound, "Threads are only available in direct chat.", None)
                .await;
            return;
        }
        let next = {
            let entry = self
                .state
                .chat_next_ordinal
                .entry(inbound.chat_id.clone())
                .or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };
        let title = title.unwrap_or_default().trim().to_owned();
        let topic_title = if title.is_empty() {
            format!("🧵#{next}")
        } else {
            format!("🧵#{next} {title}")
        };
        match self
            .adapter
            .create_topic(&inbound.chat_id, &topic_title)
            .await
        {
            Ok(topic_thread_id) => {
                let key = (inbound.chat_id.clone(), topic_thread_id.clone());
                let mut session = SessionState::new(ChatKind::Direct, topic_thread_id.clone());
                session.parallel_ordinal = Some(next);
                session.parallel_title = Some(topic_title.clone());
                self.state.sessions.insert(key.clone(), session);
                let uid = self.config.uid.clone();
                let db = self.db.clone();
                if let Some(session) = self.state.sessions.get(&key) {
                    persist_binding(&db, &uid, &key.0, &key.1, session);
                }
            }
            Err(err) => {
                self.send_command_reply(inbound, &format!("🚫 {err}"), None)
                    .await;
            }
        }
    }

    pub(super) async fn cmd_close(&mut self, inbound: &InboundMessage) {
        let key = self.session_key_for(inbound);
        self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
            .await;
        let is_parallel = self
            .state
            .sessions
            .get(&key)
            .and_then(|session| session.parallel_ordinal)
            .is_some();
        if !is_parallel {
            self.send_command_reply(inbound, "No thread to close here.", None)
                .await;
            return;
        }
        let uid = self.config.uid.clone();
        let db = self.db.clone();
        if let Some(session) = self.state.sessions.get_mut(&key) {
            session.closed = true;
            persist_binding(&db, &uid, &key.0, &key.1, session);
        }
        self.send_command_reply(inbound, "Thread closed.", None)
            .await;
    }
}
