//! Interaction callback routing: model cards and held-queue buttons.

use coffer_domain::channel::{ChatKind, InboundCallback, InboundMessage};

use super::engine::EngineRuntime;
use super::session_state::persist_binding;
use crate::channel_store;

fn parse_held_action(data: &str) -> Option<(&'static str, String)> {
    if let Some(rest) = data.strip_prefix("held:go:") {
        Some(("go", rest.to_owned()))
    } else {
        data.strip_prefix("held:drop:")
            .map(|rest| ("drop", rest.to_owned()))
    }
}

impl EngineRuntime {
    pub(super) async fn handle_callback(&mut self, callback: InboundCallback) {
        let peers = channel_store::peers_for(&self.local_dir, &self.config.uid);
        if !channel_store::is_paired_sender(&peers, &callback.sender_id) {
            return;
        }
        let thread_key = if callback.chat_kind == ChatKind::Group && callback.thread_id.is_empty() {
            callback.platform_message_id.clone()
        } else {
            callback.thread_id.clone()
        };
        let key = (callback.chat_id.clone(), thread_key);
        self.ensure_session(&key, callback.chat_kind, &callback.thread_id)
            .await;
        if let Some(model_id) = callback.data.strip_prefix("model:") {
            self.handle_model_callback(&callback, &key, model_id).await;
            return;
        }
        if let Some((action, target_conv)) = parse_held_action(&callback.data) {
            self.handle_held_callback(callback, key, action, target_conv)
                .await;
        }
    }

    async fn handle_model_callback(
        &mut self,
        callback: &InboundCallback,
        key: &(String, String),
        model_id: &str,
    ) {
        let id = model_id.trim().to_owned();
        if id.is_empty() {
            return;
        }
        let uid = self.config.uid.clone();
        let db = self.db.clone();
        if let Some(session) = self.state.sessions.get_mut(key) {
            session.preferred_model = Some(id.clone());
            if let Some(conv) = session.active_conv.as_mut() {
                conv.model = id.clone();
                let _ = db.save_conversation(conv.clone());
            }
            persist_binding(&db, &uid, &key.0, &key.1, session);
        }
        let _ = self
            .adapter
            .update_card(
                callback.chat_kind.as_str(),
                &callback.chat_id,
                &callback.platform_message_id,
                &format!("Model set to {id}"),
                Vec::new(),
            )
            .await;
    }

    async fn handle_held_callback(
        &mut self,
        callback: InboundCallback,
        key: (String, String),
        action: &str,
        target_conv: String,
    ) {
        let group_stop = callback.chat_kind == ChatKind::Group && callback.thread_id.is_empty();
        let keys: Vec<(String, String)> = if group_stop {
            self.state
                .sessions
                .keys()
                .filter(|(chat_id, _)| chat_id == &callback.chat_id)
                .cloned()
                .collect()
        } else {
            vec![key]
        };
        let owns_target = keys.iter().any(|candidate| {
            self.state
                .sessions
                .get(candidate)
                .and_then(|session| session.active_conv.as_ref())
                .is_some_and(|conv| conv.conversation_id == target_conv)
        });
        if !owns_target {
            let _ = self
                .adapter
                .send_text(
                    callback.chat_kind.as_str(),
                    &callback.chat_id,
                    &callback.thread_id,
                    "This button does not belong to this conversation.",
                    None,
                    None,
                )
                .await;
            return;
        }
        if action == "go" {
            self.continue_held(callback, keys).await;
        } else {
            self.discard_held(callback, keys).await;
        }
    }

    async fn continue_held(&mut self, callback: InboundCallback, keys: Vec<(String, String)>) {
        let mut started = Vec::new();
        for candidate in keys {
            let moved = if let Some(session) = self.state.sessions.get_mut(&candidate) {
                let mut restored: Vec<Vec<InboundMessage>> = session.held.drain(..).collect();
                restored.extend(session.queue.drain(..));
                for batch in restored {
                    session.queue.push_back(batch);
                }
                !session.queue.is_empty()
            } else {
                false
            };
            if moved {
                started.push(candidate);
            }
        }
        let _ = self
            .adapter
            .update_card(
                callback.chat_kind.as_str(),
                &callback.chat_id,
                &callback.platform_message_id,
                "Continuing.",
                Vec::new(),
            )
            .await;
        for candidate in started {
            self.start_next_turn(&candidate.0, &candidate.1);
        }
    }

    async fn discard_held(&mut self, callback: InboundCallback, keys: Vec<(String, String)>) {
        for candidate in keys {
            if let Some(session) = self.state.sessions.get_mut(&candidate) {
                session.held.clear();
            }
        }
        let _ = self
            .adapter
            .update_card(
                callback.chat_kind.as_str(),
                &callback.chat_id,
                &callback.platform_message_id,
                "Discarded.",
                Vec::new(),
            )
            .await;
    }
}
