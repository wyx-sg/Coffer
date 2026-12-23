//! Reserved slash command execution and callback handling.

use coffer_domain::channel::commands::{RetainedCommand, help_text};
use coffer_domain::channel::{ChatKind, ChoiceButton, InboundMessage};

use super::engine::EngineRuntime;
use super::session_state::persist_binding;
use crate::sqlite_channels::{ConversationRow, ThreadHistoryRow};
use coffer_app::channel::pairing::random_id;

impl EngineRuntime {
    pub(super) async fn execute_command(
        &mut self,
        inbound: InboundMessage,
        command: RetainedCommand,
    ) {
        match command {
            RetainedCommand::New(agent_arg) => self.cmd_new(&inbound, agent_arg).await,
            RetainedCommand::Stop => self.cmd_stop(&inbound).await,
            RetainedCommand::Status => self.cmd_status(&inbound).await,
            RetainedCommand::Help => {
                let text = help_text(inbound.chat_kind);
                self.send_command_reply(&inbound, &text, None).await;
            }
            RetainedCommand::Model(model_arg) => self.cmd_model(&inbound, model_arg).await,
            RetainedCommand::Dir(dir_arg) => self.cmd_dir(&inbound, dir_arg).await,
            RetainedCommand::Resume(arg) => self.cmd_resume(&inbound, arg).await,
            RetainedCommand::Del => self.cmd_del(&inbound).await,
            RetainedCommand::Thread(title) => self.cmd_thread(&inbound, title).await,
            RetainedCommand::Close => self.cmd_close(&inbound).await,
        }
    }

    fn default_cwd(&self, preferred: &Option<String>) -> String {
        super::cwd::pick_cwd(
            &self.paths,
            preferred.clone(),
            &self.config.directories,
            false,
        )
    }

    async fn cmd_new(&mut self, inbound: &InboundMessage, agent_arg: Option<String>) {
        let key = self.session_key_for(inbound);
        self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
            .await;
        let agent_override = agent_arg.and_then(|raw| {
            let first = raw.split_whitespace().next().unwrap_or("").to_lowercase();
            if matches!(first.as_str(), "claude" | "codex" | "gemini") {
                Some(first)
            } else {
                None
            }
        });
        let uid = self.config.uid.clone();
        let default_agent = self.config.default_agent.clone();
        let default_cwd = super::cwd::pick_cwd(
            &self.paths,
            None,
            &self.config.directories,
            inbound.chat_kind == coffer_domain::channel::ChatKind::Group,
        );
        let row = {
            let Some(session) = self.state.sessions.get_mut(&key) else {
                return;
            };
            let agent = agent_override
                .clone()
                .or_else(|| session.preferred_agent.clone())
                .unwrap_or(default_agent);
            let model = session.preferred_model.clone().unwrap_or_default();
            let cwd = session
                .preferred_cwd
                .clone()
                .unwrap_or_else(|| default_cwd.clone());
            if let Some(chosen) = &agent_override {
                session.preferred_agent = Some(chosen.clone());
            }
            let row = ConversationRow {
                conversation_id: random_id("conv"),
                channel_uid: uid.clone(),
                agent: agent.clone(),
                native_session_id: String::new(),
                model,
                cwd,
                title: String::new(),
                status: "active".to_owned(),
            };
            session.active_conv = Some(row.clone());
            row
        };
        let _ = self.db.save_conversation(row.clone());
        let _ = self.db.insert_thread_history(ThreadHistoryRow {
            channel_uid: uid.clone(),
            chat_id: key.0.clone(),
            thread_id: key.1.clone(),
            conversation_id: row.conversation_id.clone(),
            chat_kind: inbound.chat_kind.as_str().to_owned(),
        });
        let db = self.db.clone();
        if let Some(session) = self.state.sessions.get_mut(&key) {
            persist_binding(&db, &uid, &key.0, &key.1, session);
        }
        self.send_command_reply(inbound, "Started a new conversation.", None)
            .await;
    }

    fn stop_one(&mut self, key: &(String, String)) -> Option<(String, usize)> {
        let session = self.state.sessions.get_mut(key)?;
        let running = session.running.take()?;
        self.turn_registry.remove(&running.context.turn_token);
        if let Some(cancel) = running.cancel {
            let _ = cancel.send(());
        }
        let conv_id = session
            .active_conv
            .as_ref()
            .map(|conv| conv.conversation_id.clone())
            .unwrap_or_default();
        let mut moved = 0usize;
        while let Some(batch) = session.queue.pop_front() {
            session.held.push_back(batch);
            moved += 1;
        }
        Some((conv_id, moved))
    }

    async fn cmd_stop(&mut self, inbound: &InboundMessage) {
        let key = self.session_key_for(inbound);
        let mut stopped: Vec<(String, usize)> = Vec::new();
        if inbound.chat_kind == ChatKind::Group && inbound.thread_id.is_empty() {
            let keys: Vec<(String, String)> = self
                .state
                .sessions
                .keys()
                .filter(|(chat_id, _)| chat_id == &inbound.chat_id)
                .cloned()
                .collect();
            for candidate in keys {
                if let Some(result) = self.stop_one(&candidate) {
                    stopped.push(result);
                }
            }
        } else {
            self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
                .await;
            if let Some(result) = self.stop_one(&key) {
                stopped.push(result);
            }
        }
        let total_moved: usize = stopped.iter().map(|(_, moved)| *moved).sum();
        let conv_id = stopped
            .iter()
            .find(|(_, moved)| *moved > 0)
            .or_else(|| stopped.first())
            .map(|(conv_id, _)| conv_id.clone());
        let Some(conv_id) = conv_id else {
            self.send_command_reply(inbound, "Nothing is running.", None)
                .await;
            return;
        };
        if total_moved > 0 && !conv_id.is_empty() {
            let buttons = vec![
                ChoiceButton::new("▶ Continue", format!("held:go:{conv_id}")),
                ChoiceButton::new("Discard", format!("held:drop:{conv_id}")),
            ];
            self.send_command_reply(
                inbound,
                &format!("Stopped. {total_moved} queued message(s) held."),
                Some(buttons),
            )
            .await;
        } else {
            self.send_command_reply(inbound, "Stopped.", None).await;
        }
    }

    async fn cmd_status(&mut self, inbound: &InboundMessage) {
        let key = self.session_key_for(inbound);
        self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
            .await;
        let (agent, model, cwd, session_id, queue, running, closed) = {
            let Some(session) = self.state.sessions.get(&key) else {
                return;
            };
            let agent = session
                .preferred_agent
                .clone()
                .or_else(|| session.active_conv.as_ref().map(|c| c.agent.clone()))
                .unwrap_or_else(|| self.config.default_agent.clone());
            let model = session
                .preferred_model
                .clone()
                .or_else(|| session.active_conv.as_ref().map(|c| c.model.clone()))
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "-".to_owned());
            let cwd = session
                .preferred_cwd
                .clone()
                .or_else(|| session.active_conv.as_ref().map(|c| c.cwd.clone()))
                .unwrap_or_else(|| self.default_cwd(&None));
            let sid = session
                .active_conv
                .as_ref()
                .map(|c| c.native_session_id.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "-".to_owned());
            (
                agent,
                model,
                cwd,
                sid,
                session.queue.len(),
                session.running.is_some(),
                session.closed,
            )
        };
        let (health_state, _) = self.health.get();
        let text = format!(
            "Status\nagent: {agent}\nmodel: {model}\ncwd: {cwd}\nsession: {session_id}\nqueue: {queue}\nrunning: {running}\nclosed: {closed}\nhealth: {}",
            health_state.as_str()
        );
        self.send_command_reply(inbound, &text, None).await;
    }

    async fn cmd_model(&mut self, inbound: &InboundMessage, model_arg: Option<String>) {
        let key = self.session_key_for(inbound);
        self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
            .await;
        if let Some(raw) = model_arg {
            let id = raw
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim()
                .to_owned();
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
            self.send_command_reply(inbound, &format!("Model set to {id}."), None)
                .await;
            return;
        }
        let current = self
            .state
            .sessions
            .get(&key)
            .and_then(|session| session.preferred_model.clone())
            .unwrap_or_else(|| "-".to_owned());
        let mut buttons = Vec::new();
        for id in ["claude-sonnet", "claude-opus", "gpt-4o"] {
            buttons.push(ChoiceButton::new(id, format!("model:{id}")));
        }
        self.send_command_reply(
            inbound,
            &format!("Choose a model\nCurrent: {current}"),
            Some(buttons),
        )
        .await;
    }

    async fn cmd_dir(&mut self, inbound: &InboundMessage, dir_arg: Option<String>) {
        let key = self.session_key_for(inbound);
        self.ensure_session(&key, inbound.chat_kind, &inbound.thread_id)
            .await;
        match dir_arg {
            None => {
                let text = if self.config.directories.is_empty() {
                    "Allowed directories: (none)".to_owned()
                } else {
                    format!(
                        "Allowed directories:\n{}",
                        self.config.directories.join("\n")
                    )
                };
                self.send_command_reply(inbound, &text, None).await;
            }
            Some(raw) => {
                let path = raw
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let normalized = path.trim_end_matches('/').to_owned();
                let allowed = self
                    .config
                    .directories
                    .iter()
                    .any(|dir| dir.trim_end_matches('/') == normalized);
                if !allowed {
                    self.send_command_reply(
                        inbound,
                        &format!("🚫 Directory not allowed: {path}"),
                        None,
                    )
                    .await;
                    return;
                }
                let uid = self.config.uid.clone();
                let db = self.db.clone();
                if let Some(session) = self.state.sessions.get_mut(&key) {
                    session.preferred_cwd = Some(path.clone());
                    if let Some(conv) = session.active_conv.as_mut() {
                        conv.cwd = path.clone();
                        let _ = db.save_conversation(conv.clone());
                    }
                    persist_binding(&db, &uid, &key.0, &key.1, session);
                }
                self.send_command_reply(inbound, &format!("Directory set to {path}."), None)
                    .await;
            }
        }
    }
}
