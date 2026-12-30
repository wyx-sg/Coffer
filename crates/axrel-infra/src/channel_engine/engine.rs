//! Channel engine runtime event loop, gating, burst coalescing and replies.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::bindings_store::BindingsStore;
use crate::channel_store;
use crate::secret_store::SecretStore;
use crate::sqlite::RunsDb;
use axrel_app::channel::engine_policy::{
    AccessDecision, PairingStartAction, RetainedDecision, burst_wait_seconds, decide_access,
    decide_pairing_start, decide_retained,
};
use axrel_app::channel::pairing::{ClaimOutcome, PairingHub, now_unix};
use axrel_app::channel::ports::{AdapterEvent, ChannelAdapter, HealthCell};
use axrel_app::channel::tools::TurnRegistry;
use axrel_domain::channel::{
    ChatKind, ChoiceButton, InboundMessage,
    commands::{ParsedCommand, RetainedCommand, parse_command},
    pairing::extract_start_arg,
};
use axrel_ipc::channel::{ChannelConfig, ChannelPeerView};
use tokio::sync::mpsc;

pub(super) use super::state::{
    BurstBuffer, EngineEvent, EngineRuntime, EngineState, RunningTurn, SessionState,
    TurnContextData,
};

impl EngineRuntime {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        config: ChannelConfig,
        adapter: Arc<dyn ChannelAdapter>,
        db: RunsDb,
        secrets: Arc<SecretStore>,
        bindings: Arc<BindingsStore>,
        paths: crate::AxrelPaths,
        local_dir: PathBuf,
        health: HealthCell,
        tx: mpsc::UnboundedSender<EngineEvent>,
        turn_registry: TurnRegistry,
        pairing: PairingHub,
    ) -> Self {
        let http_client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(crate::outbound_dns::SafeDnsResolver::new(
                None, None,
            )))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            config,
            adapter,
            db,
            secrets,
            bindings,
            http_client,
            paths,
            local_dir,
            health,
            tx,
            turn_registry,
            pairing,
            state: EngineState {
                sessions: HashMap::new(),
                bursts: HashMap::new(),
                chat_next_ordinal: HashMap::new(),
                seq: 0,
            },
            active_turns: tokio::task::JoinSet::new(),
        }
    }

    pub(super) fn next_seq(&mut self) -> u64 {
        self.state.seq = self.state.seq.saturating_add(1);
        self.state.seq
    }

    pub(super) async fn run(
        mut self,
        mut adapter_rx: mpsc::UnboundedReceiver<AdapterEvent>,
        mut internal_rx: mpsc::UnboundedReceiver<EngineEvent>,
    ) {
        loop {
            tokio::select! {
                event = adapter_rx.recv() => {
                    match event {
                        Some(event) => {
                            self.handle_adapter_event(event).await;
                            self.state.evict_sessions(now_unix());
                        }
                        None => break,
                    }
                }
                event = internal_rx.recv() => {
                    if let Some(event) = event {
                        self.handle_internal_event(event).await;
                        self.state.evict_sessions(now_unix());
                    }
                }
            }
        }
        self.shutdown_active_turns().await;
    }

    async fn handle_adapter_event(&mut self, event: AdapterEvent) {
        match event {
            AdapterEvent::Message(message) => self.handle_message(message).await,
            AdapterEvent::Callback(callback) => self.handle_callback(callback).await,
            AdapterEvent::Lifecycle(_) => {}
        }
    }

    async fn handle_internal_event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::TurnFinished {
                chat_id,
                thread_key,
                run_id,
                outcome,
            } => {
                self.on_turn_finished(chat_id, thread_key, run_id, outcome)
                    .await;
            }
            EngineEvent::BurstFlush {
                chat_id,
                thread_key,
                generation,
            } => {
                let key = (chat_id, thread_key);
                let ready = match self.state.bursts.get(&key) {
                    Some(buf) if buf.generation == generation => self.state.bursts.remove(&key),
                    _ => None,
                };
                if let Some(buf) = ready
                    && !buf.items.is_empty()
                {
                    self.enqueue_batch(&key, buf.items, buf.read_only).await;
                }
            }
        }
    }

    pub(super) fn session_key_for(&self, inbound: &InboundMessage) -> (String, String) {
        let thread_key = match inbound.chat_kind {
            ChatKind::Group => {
                if inbound.thread_id.is_empty() {
                    if inbound.platform_message_id.is_empty() {
                        "group-root".to_owned()
                    } else {
                        inbound.platform_message_id.clone()
                    }
                } else {
                    inbound.thread_id.clone()
                }
            }
            ChatKind::Direct => inbound.thread_id.clone(),
        };
        (inbound.chat_id.clone(), thread_key)
    }

    async fn handle_message(&mut self, mut inbound: InboundMessage) {
        if inbound.sender_id.trim().is_empty() {
            return;
        }
        let peers = channel_store::peers_for(&self.local_dir, &self.config.uid);
        let is_paired = channel_store::is_paired_sender(&peers, &inbound.sender_id);
        let chat_kind = inbound.chat_kind;

        match decide_pairing_start(chat_kind, is_paired, extract_start_arg(&inbound.text)) {
            PairingStartAction::NoStart => {}
            PairingStartAction::IgnoreGroup => return,
            PairingStartAction::AlreadyPaired => {
                self.send_command_reply(&inbound, "Already paired.", None)
                    .await;
                return;
            }
            PairingStartAction::Claim { code } => {
                match self.pairing.claim(&self.config.uid, &code) {
                    ClaimOutcome::Claimed => {
                        let peer = ChannelPeerView {
                            chat_id: inbound.chat_id.clone(),
                            sender_id: inbound.sender_id.clone(),
                            display_name: inbound.sender_display.clone(),
                            paired_at: now_unix(),
                        };
                        let _ = channel_store::add_or_update_peer(
                            &self.local_dir,
                            &self.config.uid,
                            peer,
                        );
                        let _ = self.db.record_audit(crate::sqlite::AuditRecord {
                            actor: "channel".to_owned(),
                            action: "channel.paired".to_owned(),
                            target: self.config.uid.clone(),
                            outcome: "ok".to_owned(),
                            detail: inbound.sender_id.clone(),
                        });
                        self.send_command_reply(
                            &inbound,
                            "Paired. Send /help to see commands.",
                            None,
                        )
                        .await;
                    }
                    _ => {
                        self.send_command_reply(
                            &inbound,
                            "Pairing failed. Ask for a fresh pairing code.",
                            None,
                        )
                        .await;
                    }
                }
                return;
            }
        }

        if chat_kind == ChatKind::Group && self.config.require_mention && !inbound.addressed {
            return;
        }

        match parse_command(&inbound.text, self.adapter.bot_username().as_deref()) {
            ParsedCommand::OtherBot => return,
            ParsedCommand::Retained(command) => {
                self.handle_retained_command(inbound, command, is_paired, &peers)
                    .await;
                return;
            }
            ParsedCommand::Passthrough => {}
        }

        let group_known = channel_store::group_is_known(&peers, &inbound.chat_id);
        match decide_access(
            chat_kind,
            is_paired,
            group_known,
            self.config.others_can_ask,
        ) {
            AccessDecision::Ignore => {}
            AccessDecision::ReplyDirectUnpaired => {
                self.send_command_reply(
                    &inbound,
                    "🚫 Not paired. Ask the owner for a pairing code and send /start <CODE>.",
                    None,
                )
                .await;
            }
            AccessDecision::ReplyGroupOwnerOnly => {
                self.send_command_reply(
                    &inbound,
                    "🚫 Only the bot's owners can use it here.",
                    None,
                )
                .await;
            }
            AccessDecision::Allow { read_only } => {
                if chat_kind == ChatKind::Group && is_paired {
                    self.register_group_peer(&inbound);
                }
                if inbound.chat_kind == ChatKind::Group && inbound.thread_id.is_empty() {
                    inbound.addressed = true;
                }
                self.schedule_burst(inbound, read_only).await;
            }
        }
    }

    pub(super) async fn handle_retained_command(
        &mut self,
        inbound: InboundMessage,
        command: RetainedCommand,
        is_paired: bool,
        peers: &[ChannelPeerView],
    ) {
        let group_known = channel_store::group_is_known(peers, &inbound.chat_id);
        match decide_retained(inbound.chat_kind, is_paired, group_known, &command) {
            RetainedDecision::Ignore => {}
            RetainedDecision::ReplyDirectUnpaired => {
                self.send_command_reply(
                    &inbound,
                    "🚫 Not paired. Ask the owner for a pairing code and send /start <CODE>.",
                    None,
                )
                .await;
            }
            RetainedDecision::ReplyOwnerOnly => {
                self.send_command_reply(&inbound, "🚫 Commands are for the bot's owners.", None)
                    .await;
            }
            RetainedDecision::ReplyDirectOnly => {
                if inbound.chat_kind == ChatKind::Group && is_paired {
                    self.register_group_peer(&inbound);
                }
                self.send_command_reply(
                    &inbound,
                    "🚫 This command is only available in direct chat.",
                    None,
                )
                .await;
            }
            RetainedDecision::Allow => {
                if inbound.chat_kind == ChatKind::Group && is_paired {
                    self.register_group_peer(&inbound);
                }
                self.execute_command(inbound, command).await;
            }
        }
    }

    pub(super) fn register_group_peer(&self, inbound: &InboundMessage) {
        if inbound.chat_kind != ChatKind::Group {
            return;
        }
        let peers = channel_store::peers_for(&self.local_dir, &self.config.uid);
        if channel_store::group_is_known(&peers, &inbound.chat_id) {
            return;
        }
        let peer = ChannelPeerView {
            chat_id: inbound.chat_id.clone(),
            sender_id: inbound.sender_id.clone(),
            display_name: inbound.sender_display.clone(),
            paired_at: now_unix(),
        };
        let _ = channel_store::add_or_update_peer(&self.local_dir, &self.config.uid, peer);
    }

    async fn schedule_burst(&mut self, inbound: InboundMessage, read_only: bool) {
        let key = self.session_key_for(&inbound);
        let wait = burst_wait_seconds(
            inbound.is_forward,
            &inbound.text,
            !inbound.attachments.is_empty(),
            self.config.wait_after_text_seconds,
            self.config.wait_after_forward_seconds,
        );
        if wait <= 0.0 {
            self.enqueue_batch(&key, vec![inbound], read_only).await;
            return;
        }
        let entry = self.state.bursts.entry(key.clone()).or_insert(BurstBuffer {
            items: Vec::new(),
            read_only,
            generation: 0,
        });
        entry.items.push(inbound);
        entry.read_only = entry.read_only || read_only;
        entry.generation = entry.generation.saturating_add(1);
        let generation = entry.generation;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs_f64(wait)).await;
            let _ = tx.send(EngineEvent::BurstFlush {
                chat_id: key.0,
                thread_key: key.1,
                generation,
            });
        });
    }

    pub(super) async fn send_command_reply(
        &self,
        inbound: &InboundMessage,
        text: &str,
        buttons: Option<Vec<ChoiceButton>>,
    ) {
        let markdown = self.with_mention(
            inbound.chat_kind,
            &inbound.sender_display,
            &inbound.sender_mention_id,
            text,
        );
        let reply_to =
            if inbound.chat_kind == ChatKind::Group && !inbound.platform_message_id.is_empty() {
                Some(inbound.platform_message_id.as_str())
            } else {
                None
            };
        let _ = self
            .adapter
            .send_text(
                inbound.chat_kind.as_str(),
                &inbound.chat_id,
                &inbound.thread_id,
                &markdown,
                buttons,
                reply_to,
            )
            .await;
    }
}
