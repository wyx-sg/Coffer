//! Session state loading, active conversation creation, idle rollover and
//! voice transcription preparation for channel batches.

use std::collections::VecDeque;

use coffer_domain::channel::{ChatKind, InboundMessage};

use super::engine::{EngineRuntime, SessionState};
use crate::sqlite_channels::{ConversationRow, ThreadBindingRow, ThreadHistoryRow};
use coffer_app::channel::pairing::{now_unix, random_id};

pub(super) const QUEUE_MAX: usize = 10;

impl SessionState {
    pub(super) fn new(chat_kind: ChatKind, platform_thread_id: String) -> Self {
        Self {
            chat_kind,
            platform_thread_id,
            closed: false,
            parallel_ordinal: None,
            parallel_title: None,
            active_conv: None,
            preferred_agent: None,
            preferred_model: None,
            preferred_cwd: None,
            running: None,
            queue: VecDeque::new(),
            held: VecDeque::new(),
            last_reply_ids: Vec::new(),
            last_active_at: 0,
        }
    }
}

pub(super) fn persist_binding(
    db: &crate::sqlite::RunsDb,
    uid: &str,
    chat_id: &str,
    thread_key: &str,
    s: &SessionState,
) {
    let binding = ThreadBindingRow {
        channel_uid: uid.to_owned(),
        chat_id: chat_id.to_owned(),
        thread_id: thread_key.to_owned(),
        active_conversation_id: s.active_conv.as_ref().map(|c| c.conversation_id.clone()),
        preferred_agent: s.preferred_agent.clone(),
        preferred_model: s.preferred_model.clone(),
        preferred_cwd: s.preferred_cwd.clone(),
        chat_kind: Some(s.chat_kind.as_str().to_owned()),
        parallel_ordinal: s.parallel_ordinal,
        parallel_title: s.parallel_title.clone(),
        parallel_closed_at: if s.closed { Some(now_unix()) } else { None },
    };
    let _ = db.save_thread_binding(binding);
}

impl EngineRuntime {
    /// Ensure `key` has a session, returning the previous `last_active_at`
    /// when the session already existed (so callers can evaluate idle rollover).
    pub(super) async fn ensure_session(
        &mut self,
        key: &(String, String),
        chat_kind: ChatKind,
        platform_thread_id: &str,
    ) -> Option<i64> {
        if let Some(existing) = self.state.sessions.get_mut(key) {
            if existing.platform_thread_id.is_empty() && !platform_thread_id.is_empty() {
                existing.platform_thread_id = platform_thread_id.to_owned();
            }
            let previous = existing.last_active_at;
            existing.last_active_at = now_unix();
            return Some(previous);
        }
        let uid = self.config.uid.clone();
        let binding = self
            .db
            .load_thread_binding(&uid, &key.0, &key.1)
            .await
            .ok()
            .flatten();
        let active_conv = match binding
            .as_ref()
            .and_then(|b| b.active_conversation_id.as_deref())
        {
            Some(id) => self.db.load_conversation(id).await.ok().flatten(),
            None => None,
        };
        let mut session = SessionState::new(chat_kind, platform_thread_id.to_owned());
        if let Some(binding) = binding {
            if let Some(kind) = binding.chat_kind.as_deref().and_then(ChatKind::parse) {
                session.chat_kind = kind;
            }
            session.closed = binding.parallel_closed_at.is_some();
            session.parallel_ordinal = binding.parallel_ordinal;
            session.parallel_title = binding.parallel_title;
            session.preferred_agent = binding.preferred_agent;
            session.preferred_model = binding.preferred_model;
            session.preferred_cwd = binding.preferred_cwd;
            if let Some(ordinal) = binding.parallel_ordinal {
                let entry = self
                    .state
                    .chat_next_ordinal
                    .entry(key.0.clone())
                    .or_insert(0);
                if *entry < ordinal {
                    *entry = ordinal;
                }
            }
        }
        session.active_conv = active_conv;
        session.last_active_at = now_unix();
        self.state.sessions.insert(key.clone(), session);
        None
    }

    pub(super) fn ensure_active_conv(
        &mut self,
        key: &(String, String),
    ) -> Result<ConversationRow, String> {
        let (chat_kind, preferred_agent, preferred_model, preferred_cwd) = {
            let session = self
                .state
                .sessions
                .get(key)
                .ok_or_else(|| "session not initialized".to_owned())?;
            if let Some(conv) = &session.active_conv {
                return Ok(conv.clone());
            }
            (
                session.chat_kind,
                session.preferred_agent.clone(),
                session.preferred_model.clone(),
                session.preferred_cwd.clone(),
            )
        };
        let uid = self.config.uid.clone();
        let agent = preferred_agent.unwrap_or_else(|| self.config.default_agent.clone());
        let model = preferred_model.unwrap_or_default();
        let cwd = super::cwd::pick_cwd(
            &self.paths,
            preferred_cwd,
            &self.config.directories,
            chat_kind == ChatKind::Group,
        );
        let row = ConversationRow {
            conversation_id: random_id("conv"),
            channel_uid: uid.clone(),
            agent,
            native_session_id: String::new(),
            model,
            cwd,
            title: String::new(),
            status: "active".to_owned(),
        };
        self.db
            .save_conversation(row.clone())
            .map_err(|e| e.to_string())?;
        let _ = self.db.insert_thread_history(ThreadHistoryRow {
            channel_uid: uid.clone(),
            chat_id: key.0.clone(),
            thread_id: key.1.clone(),
            conversation_id: row.conversation_id.clone(),
            chat_kind: chat_kind.as_str().to_owned(),
        });
        let db = self.db.clone();
        if let Some(session) = self.state.sessions.get_mut(key) {
            session.active_conv = Some(row.clone());
            persist_binding(&db, &uid, &key.0, &key.1, session);
        }
        Ok(row)
    }

    pub(super) async fn enqueue_batch(
        &mut self,
        key: &(String, String),
        mut messages: Vec<InboundMessage>,
        _read_only: bool,
    ) {
        self.maybe_transcribe(&mut messages).await;
        let Some(last) = messages.last().cloned() else {
            return;
        };
        let previous_last_active = self
            .ensure_session(key, last.chat_kind, &last.thread_id)
            .await;
        let closed = self
            .state
            .sessions
            .get(key)
            .map(|session| session.closed)
            .unwrap_or(false);
        if closed {
            self.send_command_reply(&last, "This thread is closed. Use /resume to reopen.", None)
                .await;
            return;
        }
        let idle_seconds = self.config.new_conversation_after_idle_hours * 3600.0;
        let now = now_unix();
        let rollover = self
            .state
            .sessions
            .get(key)
            .map(|session| {
                should_idle_rollover(
                    session.chat_kind,
                    session.parallel_ordinal.is_some(),
                    session.running.is_some(),
                    session.queue.is_empty(),
                    previous_last_active,
                    now,
                    idle_seconds,
                )
            })
            .unwrap_or(false);
        if rollover {
            let db = self.db.clone();
            let uid = self.config.uid.clone();
            if let Some(session) = self.state.sessions.get_mut(key) {
                session.active_conv = None;
                session.last_reply_ids.clear();
                persist_binding(&db, &uid, &key.0, &key.1, session);
            }
        }
        if let Some(session) = self.state.sessions.get_mut(key) {
            session.last_active_at = now;
        }
        let (busy, running) = {
            let Some(session) = self.state.sessions.get_mut(key) else {
                return;
            };
            if !session.held.is_empty() || !session.queue.is_empty() {
                let mut restored: Vec<Vec<InboundMessage>> = session.held.drain(..).collect();
                restored.extend(session.queue.drain(..));
                for item in restored {
                    session.queue.push_back(item);
                }
            }
            if session.running.is_some() {
                if session.queue.len() >= QUEUE_MAX {
                    (true, true)
                } else {
                    session.queue.push_back(messages);
                    (false, true)
                }
            } else {
                session.queue.push_back(messages);
                (false, false)
            }
        };
        if busy {
            self.send_command_reply(
                &last,
                "Too many pending messages; wait for the current turn or use /stop.",
                None,
            )
            .await;
            return;
        }
        if !running {
            self.start_next_turn(&key.0, &key.1);
        }
    }
}

fn should_idle_rollover(
    chat_kind: ChatKind,
    has_parallel_thread: bool,
    is_running: bool,
    queue_empty: bool,
    previous_last_active_at: Option<i64>,
    now: i64,
    idle_seconds: f64,
) -> bool {
    if idle_seconds <= 0.0 {
        return false;
    }
    let Some(previous) = previous_last_active_at else {
        return false;
    };
    chat_kind == ChatKind::Direct
        && !has_parallel_thread
        && !is_running
        && queue_empty
        && previous > 0
        && (now.saturating_sub(previous) as f64) >= idle_seconds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_rollover_requires_existing_direct_idle_session() {
        assert!(should_idle_rollover(
            ChatKind::Direct,
            false,
            false,
            true,
            Some(100),
            130,
            30.0
        ));
        // Brand-new sessions have no prior timestamp and never roll over.
        assert!(!should_idle_rollover(
            ChatKind::Direct,
            false,
            false,
            true,
            None,
            130,
            30.0
        ));
        assert!(!should_idle_rollover(
            ChatKind::Direct,
            false,
            false,
            true,
            Some(101),
            130,
            30.0
        ));
        assert!(!should_idle_rollover(
            ChatKind::Group,
            false,
            false,
            true,
            Some(100),
            130,
            30.0
        ));
        assert!(!should_idle_rollover(
            ChatKind::Direct,
            true,
            false,
            true,
            Some(100),
            130,
            30.0
        ));
        assert!(!should_idle_rollover(
            ChatKind::Direct,
            false,
            true,
            true,
            Some(100),
            130,
            30.0
        ));
        assert!(!should_idle_rollover(
            ChatKind::Direct,
            false,
            false,
            false,
            Some(100),
            130,
            30.0
        ));
        assert!(!should_idle_rollover(
            ChatKind::Direct,
            false,
            false,
            true,
            Some(100),
            130,
            0.0
        ));
    }
}
