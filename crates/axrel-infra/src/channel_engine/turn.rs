//! Turn scheduling, agent task spawning, completion handling and rewrite pass.

use std::sync::Arc;

use axrel_app::channel::tools::TurnContext;
use axrel_domain::channel::ChatKind;
use axrel_domain::channel::reply_rewrite::{rewrite_prompt, should_rewrite};
use axrel_domain::channel::rich_content::{OriginInfo, reply_style_for};
use axrel_ipc::RemoteSessionItem;
use tokio::sync::oneshot;

use super::engine::{EngineEvent, EngineRuntime, RunningTurn, TurnContextData};
use super::reply::merge_rewrite_reply;
use super::session_state::persist_binding;
use super::turn_task::{TurnJob, TurnOutcome, build_turn_prompt, run_turn_job};
use crate::channel_store;
use crate::sqlite::AuditRecord;
use axrel_app::channel::pairing::{now_unix, random_turn_token};

impl EngineRuntime {
    pub(super) fn start_next_turn(&mut self, chat_id: &str, thread_key: &str) {
        let key = (chat_id.to_owned(), thread_key.to_owned());
        let popped = {
            let Some(session) = self.state.sessions.get_mut(&key) else {
                return;
            };
            if session.running.is_some() {
                return;
            }
            session.queue.pop_front()
        };
        let Some(batch) = popped else {
            return;
        };
        let Some(last) = batch.last().cloned() else {
            return;
        };
        let Ok(conv) = self.ensure_active_conv(&key) else {
            return;
        };
        let (chat_kind, platform_thread_id, pref_agent, pref_model, pref_cwd) = {
            let Some(session) = self.state.sessions.get(&key) else {
                return;
            };
            (
                session.chat_kind,
                session.platform_thread_id.clone(),
                session.preferred_agent.clone(),
                session.preferred_model.clone(),
                session.preferred_cwd.clone(),
            )
        };
        let agent = pref_agent.unwrap_or_else(|| {
            if conv.agent.trim().is_empty() {
                self.config.default_agent.clone()
            } else {
                conv.agent.clone()
            }
        });
        let model = pref_model.unwrap_or_else(|| conv.model.clone());
        let preferred_cwd =
            pref_cwd.or_else(|| (!conv.cwd.trim().is_empty()).then(|| conv.cwd.clone()));
        let is_group_turn = chat_kind == ChatKind::Group;
        let cwd = super::cwd::pick_cwd(
            &self.paths,
            preferred_cwd,
            &self.config.directories,
            is_group_turn,
        );
        let mut updated_conv = conv.clone();
        let mut changed = false;
        if updated_conv.agent != agent {
            updated_conv.agent = agent.clone();
            changed = true;
        }
        if updated_conv.model != model {
            updated_conv.model = model.clone();
            changed = true;
        }
        if updated_conv.cwd != cwd {
            updated_conv.cwd = cwd.clone();
            changed = true;
        }
        if updated_conv.title.trim().is_empty() && !last.text.trim().is_empty() {
            updated_conv.title = last.text.trim().chars().take(60).collect();
            changed = true;
        }
        if changed {
            let _ = self.db.save_conversation(updated_conv.clone());
        }
        let uid = self.config.uid.clone();
        let db = self.db.clone();
        if let Some(session) = self.state.sessions.get_mut(&key) {
            session.active_conv = Some(updated_conv.clone());
            persist_binding(&db, &uid, &key.0, &key.1, session);
        }
        let peers = channel_store::peers_for(&self.local_dir, &uid);
        let read_only = axrel_app::channel::engine_policy::batch_is_read_only(
            batch
                .iter()
                .map(|message| (message.chat_kind, message.sender_id.as_str())),
            |sender_id| channel_store::is_paired_sender(&peers, sender_id),
        );
        let origin_thread = if last.thread_id.is_empty() {
            thread_key.to_owned()
        } else {
            last.thread_id.clone()
        };
        let origin = OriginInfo {
            channel_uid: uid.clone(),
            channel_name: self.config.name.clone(),
            chat_id: chat_id.to_owned(),
            chat_kind: chat_kind.as_str(),
            thread_id: origin_thread,
            sender: last.sender_display.clone(),
            read_only_asker: read_only,
        };
        let style = reply_style_for(
            &self.config.direct_reply_style,
            &self.config.group_reply_style,
            chat_kind == ChatKind::Group,
        );
        let prompt = build_turn_prompt(&origin, &style, &batch);
        let token = random_turn_token();
        self.turn_registry.register(
            &token,
            TurnContext {
                channel_uid: uid.clone(),
                channel_name: self.config.name.clone(),
                chat_id: chat_id.to_owned(),
                chat_kind: chat_kind.as_str().to_owned(),
                thread_id: thread_key.to_owned(),
                conversation_id: updated_conv.conversation_id.clone(),
                read_only,
            },
        );
        let context = TurnContextData {
            chat_id: chat_id.to_owned(),
            thread_key: thread_key.to_owned(),
            send_thread_id: platform_thread_id,
            chat_kind,
            reply_to: if chat_kind == ChatKind::Group && !last.platform_message_id.is_empty() {
                Some(last.platform_message_id.clone())
            } else {
                None
            },
            sender_display: last.sender_display.clone(),
            sender_mention_id: if last.sender_mention_id.is_empty() {
                last.sender_id.clone()
            } else {
                last.sender_mention_id.clone()
            },
            conversation_id: updated_conv.conversation_id.clone(),
            agent: agent.clone(),
            model: model.clone(),
            cwd: cwd.clone(),
            turn_token: token.clone(),
            read_only,
        };
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let run_id = self.next_seq();
        if let Some(session) = self.state.sessions.get_mut(&key) {
            session.running = Some(RunningTurn {
                run_id,
                cancel: Some(cancel_tx),
                context: context.clone(),
                is_rewrite: false,
                original_reply: None,
            });
        }
        self.spawn_turn(
            TurnJob {
                agent,
                model,
                cwd,
                resume_session_id: updated_conv.native_session_id,
                turn_token: token,
                prompt,
                is_group_turn,
                read_only,
                agent_sock_override: is_group_turn
                    .then(|| self.paths.group_sock().display().to_string()),
            },
            run_id,
            key,
            context,
            cancel_rx,
        );
    }

    fn spawn_turn(
        &mut self,
        job: TurnJob,
        run_id: u64,
        key: (String, String),
        context: TurnContextData,
        cancel_rx: oneshot::Receiver<()>,
    ) {
        while self.active_turns.try_join_next().is_some() {}
        let adapter = Arc::clone(&self.adapter);
        let tx = self.tx.clone();
        self.active_turns.spawn(async move {
            let _ = adapter
                .send_typing(
                    &context.chat_id,
                    &context.send_thread_id,
                    context.chat_kind.as_str(),
                )
                .await;
            let outcome = run_turn_job(job, cancel_rx).await;
            let _ = tx.send(EngineEvent::TurnFinished {
                chat_id: key.0,
                thread_key: key.1,
                run_id,
                outcome,
            });
        });
    }

    pub(super) async fn on_turn_finished(
        &mut self,
        chat_id: String,
        thread_key: String,
        run_id: u64,
        outcome: TurnOutcome,
    ) {
        while self.active_turns.try_join_next().is_some() {}
        let key = (chat_id.clone(), thread_key.clone());
        let running = {
            let Some(session) = self.state.sessions.get_mut(&key) else {
                return;
            };
            match session.running.take() {
                Some(running) if running.run_id == run_id => running,
                Some(other) => {
                    session.running = Some(other);
                    return;
                }
                None => return,
            }
        };
        self.turn_registry.remove(&running.context.turn_token);
        match outcome {
            TurnOutcome::Cancelled => {}
            TurnOutcome::Failed(message) => {
                let notice = format!("⚠️ Agent error: {message}");
                let _ = self.send_ctx_text(&running.context, &notice, None).await;
                self.start_next_turn(&chat_id, &thread_key);
            }
            TurnOutcome::Completed {
                reply_text,
                native_session_id,
                ..
            } => {
                self.persist_conversation_update(&key, &running.context, &native_session_id)
                    .await;
                if !running.is_rewrite {
                    let decision = should_rewrite(&reply_text);
                    let queue_empty = self
                        .state
                        .sessions
                        .get(&key)
                        .map(|s| s.queue.is_empty() && s.held.is_empty())
                        .unwrap_or(false);
                    if decision.too_long && queue_empty && !reply_text.trim().is_empty() {
                        self.spawn_rewrite_turn(
                            &key,
                            running.context,
                            reply_text,
                            native_session_id,
                        );
                        return;
                    }
                    self.send_final_reply(&running.context, &reply_text, &running)
                        .await;
                } else {
                    let original = running.original_reply.clone().unwrap_or_default();
                    let merged = merge_rewrite_reply(&original, &reply_text);
                    self.send_final_reply(&running.context, &merged, &running)
                        .await;
                }
                self.start_next_turn(&chat_id, &thread_key);
            }
        }
    }

    async fn persist_conversation_update(
        &mut self,
        key: &(String, String),
        context: &TurnContextData,
        native_session_id: &str,
    ) {
        let Some(mut conv) = self
            .db
            .load_conversation(&context.conversation_id)
            .await
            .ok()
            .flatten()
        else {
            return;
        };
        if !native_session_id.is_empty() {
            conv.native_session_id = native_session_id.to_owned();
        }
        conv.agent = context.agent.clone();
        conv.model = context.model.clone();
        conv.cwd = context.cwd.clone();
        let _ = self.db.save_conversation(conv.clone());
        if !conv.native_session_id.is_empty() {
            let _ = self.db.upsert_session(RemoteSessionItem {
                id: conv.conversation_id.clone(),
                source: self.config.channel_type.clone(),
                agent: conv.agent.clone(),
                native_session_id: conv.native_session_id.clone(),
                cwd: conv.cwd.clone(),
                title: if conv.title.trim().is_empty() {
                    "Channel conversation".to_owned()
                } else {
                    conv.title.clone()
                },
                updated_at: 0,
                place: None,
            });
        }
        let db = self.db.clone();
        let uid = self.config.uid.clone();
        if let Some(session) = self.state.sessions.get_mut(key) {
            session.active_conv = Some(conv);
            session.last_active_at = now_unix();
            persist_binding(&db, &uid, &key.0, &key.1, session);
        }
        let _ = self.db.record_audit(AuditRecord {
            actor: "channel".to_owned(),
            action: "channel.turn_completed".to_owned(),
            target: self.config.uid.clone(),
            outcome: "ok".to_owned(),
            detail: context.conversation_id.clone(),
        });
    }

    fn spawn_rewrite_turn(
        &mut self,
        key: &(String, String),
        mut context: TurnContextData,
        original_reply: String,
        native_session_id: String,
    ) {
        let token = random_turn_token();
        self.turn_registry.register(
            &token,
            TurnContext {
                channel_uid: self.config.uid.clone(),
                channel_name: self.config.name.clone(),
                chat_id: context.chat_id.clone(),
                chat_kind: context.chat_kind.as_str().to_owned(),
                thread_id: context.thread_key.clone(),
                conversation_id: context.conversation_id.clone(),
                read_only: context.read_only,
            },
        );
        context.turn_token = token.clone();
        let line_count = original_reply.lines().count();
        let prompt = rewrite_prompt(line_count, &original_reply);
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let run_id = self.next_seq();
        if let Some(session) = self.state.sessions.get_mut(key) {
            session.running = Some(RunningTurn {
                run_id,
                cancel: Some(cancel_tx),
                context: context.clone(),
                is_rewrite: true,
                original_reply: Some(original_reply),
            });
        }
        let is_group_turn = context.chat_kind == ChatKind::Group;
        let read_only = context.read_only;
        self.spawn_turn(
            TurnJob {
                agent: context.agent.clone(),
                model: context.model.clone(),
                cwd: context.cwd.clone(),
                resume_session_id: native_session_id,
                turn_token: token,
                prompt,
                is_group_turn,
                read_only,
                agent_sock_override: is_group_turn
                    .then(|| self.paths.group_sock().display().to_string()),
            },
            run_id,
            key.clone(),
            context,
            cancel_rx,
        );
    }
}
