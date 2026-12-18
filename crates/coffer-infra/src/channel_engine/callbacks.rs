//! Interaction callback routing: model cards and held-queue buttons.

use coffer_domain::channel::{ChatKind, InboundCallback, InboundMessage};

use super::engine::EngineRuntime;
use super::session_state::persist_binding;
use crate::channel_store;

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
            let id = model_id.trim().to_owned();
            if id.is_empty() {
                return;
            }
            let uid = self.config.uid.clone();
            let db = self.db.clone();
            if let Some(session) = self.state.sessions.get_mut(&key) {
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
            return;
        }
        let (action, target_conv) = if let Some(rest) = callback.data.strip_prefix("held:go:") {
            ("go", rest.to_owned())
        } else if let Some(rest) = callback.data.strip_prefix("held:drop:") {
            ("drop", rest.to_owned())
        } else {
            return;
        };
        let current_conv = self.state.sessions.get(&key).and_then(|session| {
            session
                .active_conv
                .as_ref()
                .map(|c| c.conversation_id.clone())
        });
        if current_conv.as_deref() != Some(target_conv.as_str()) {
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
        match action {
            "go" => {
                let moved = {
                    let Some(session) = self.state.sessions.get_mut(&key) else {
                        return;
                    };
                    let mut restored: Vec<Vec<InboundMessage>> = session.held.drain(..).collect();
                    restored.extend(session.queue.drain(..));
                    for batch in restored {
                        session.queue.push_back(batch);
                    }
                    !session.queue.is_empty()
                };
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
                if moved {
                    self.start_next_turn(&key.0, &key.1);
                }
            }
            _ => {
                if let Some(session) = self.state.sessions.get_mut(&key) {
                    session.held.clear();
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
    }
}
