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
    async fn maybe_transcribe(&self, messages: &mut [InboundMessage]) {
        if !messages.iter().any(|message| message.is_voice) {
            return;
        }
        let Some(model) = self
            .config
            .transcribe_model
            .clone()
            .filter(|value| !value.trim().is_empty())
        else {
            return;
        };
        let entries = match crate::providers::load_all_providers(&self.paths.vault_dir()) {
            Ok(entries) => entries,
            Err(_) => return,
        };
        let provider_name = self.config.transcribe_provider.clone().or_else(|| {
            entries
                .first()
                .filter(|_| entries.len() == 1)
                .map(|entry| entry.name.clone())
        });
        let Some(provider_name) = provider_name else {
            return;
        };
        let Some(entry) = entries
            .into_iter()
            .find(|entry| entry.name == provider_name && entry.enabled.unwrap_or(true))
        else {
            return;
        };
        let Ok(secret_ref) = coffer_domain::SecretRef::parse(&entry.secret) else {
            return;
        };
        let Ok(key_bytes) = self.secrets.get(secret_ref.name()) else {
            return;
        };
        let api_key = String::from_utf8_lossy(&key_bytes).trim().to_owned();
        let Ok(client) = reqwest::Client::builder().no_proxy().build() else {
            return;
        };
        for message in messages.iter_mut() {
            if !message.is_voice {
                continue;
            }
            let Some(attachment) = message
                .attachments
                .iter()
                .find(|att| att.kind == "voice" || att.kind == "audio")
                .cloned()
            else {
                continue;
            };
            let Ok(bytes) = std::fs::read(&attachment.path) else {
                continue;
            };
            let Ok(transcript) = transcribe_audio(
                &client,
                &entry.base_url,
                &api_key,
                &model,
                &attachment.filename,
                &attachment.mime,
                &bytes,
            )
            .await
            else {
                continue;
            };
            if transcript.trim().is_empty() {
                continue;
            }
            if message.text.trim().is_empty() {
                message.text = transcript;
            } else {
                message.text = format!("{}\n[Voice transcript]\n{transcript}", message.text);
            }
        }
    }

    pub(super) async fn ensure_session(
        &mut self,
        key: &(String, String),
        chat_kind: ChatKind,
        platform_thread_id: &str,
    ) {
        if let Some(existing) = self.state.sessions.get_mut(key) {
            if existing.platform_thread_id.is_empty() && !platform_thread_id.is_empty() {
                existing.platform_thread_id = platform_thread_id.to_owned();
            }
            return;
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
        self.state.sessions.insert(key.clone(), session);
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
        let cwd = preferred_cwd
            .or_else(|| self.config.directories.first().cloned())
            .unwrap_or_else(|| self.paths.home().display().to_string());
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
        self.ensure_session(key, last.chat_kind, &last.thread_id)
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
        if idle_seconds > 0.0 {
            let rollover = self
                .state
                .sessions
                .get(key)
                .map(|session| {
                    session.chat_kind == ChatKind::Direct
                        && session.parallel_ordinal.is_none()
                        && session.running.is_none()
                        && session.queue.is_empty()
                        && session.last_active_at > 0
                        && (now_unix().saturating_sub(session.last_active_at) as f64)
                            >= idle_seconds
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

async fn transcribe_audio(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    filename: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<String, String> {
    let boundary = format!(
        "----cofferaudio{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let url = format!("{}/v1/audio/transcriptions", base_url.trim_end_matches('/'));
    let response = client
        .post(url)
        .bearer_auth(api_key)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("transcription HTTP {}", response.status().as_u16()));
    }
    let payload: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    Ok(payload
        .get("text")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned())
}
