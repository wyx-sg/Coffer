//! Native Telegram Bot API adapter: long polling, commands, cards, media.

pub mod parse;
pub mod poll;
pub mod send;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axrel_domain::channel::{ChoiceButton, SentMessage};
use axrel_ipc::channel::ChannelConfig;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::sqlite::RunsDb;
use axrel_app::channel::ports::{
    AdapterCapabilities, AdapterEvent, BoxFuture, ChannelAdapter, HealthCell, ThreadMessageData,
};

pub const DEFAULT_TELEGRAM_BASE: &str = "https://api.telegram.org";

#[derive(Debug, Clone, Default)]
pub(super) struct BotInfo {
    pub id: i64,
    pub username: String,
    pub ready: bool,
}

pub struct TelegramAdapter {
    pub(super) config: ChannelConfig,
    pub(super) token: String,
    pub(super) base_url: String,
    pub(super) health: HealthCell,
    pub(super) media_dir: PathBuf,
    pub(super) db: Option<RunsDb>,
    pub(super) client: reqwest::Client,
    pub(super) bot: Mutex<BotInfo>,
    pub(super) next_update: Mutex<i64>,
    pub(super) pending_albums:
        Arc<Mutex<HashMap<String, Vec<axrel_domain::channel::InboundMessage>>>>,
}

impl TelegramAdapter {
    pub async fn new(
        config: ChannelConfig,
        token: String,
        health: HealthCell,
        media_dir: PathBuf,
        db: Option<RunsDb>,
    ) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(crate::outbound_dns::SafeDnsResolver::new(
                None, None,
            )))
            .build()
            .map_err(|e| format!("telegram client init failed: {e}"))?;
        let base_url = config
            .api_base_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_TELEGRAM_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let next_update = match db.as_ref() {
            Some(db) => db.load_poll_offset(&config.uid).await.ok().flatten(),
            None => None,
        }
        .map_or(0, |last| last.saturating_add(1));
        Ok(Self {
            config,
            token,
            base_url,
            health,
            media_dir,
            db,
            client,
            bot: Mutex::new(BotInfo::default()),
            next_update: Mutex::new(next_update),
            pending_albums: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub(super) fn sanitize(&self, text: &str) -> String {
        if self.token.is_empty() {
            return text.to_owned();
        }
        text.replace(&self.token, "***")
    }

    pub(super) fn bot_info(&self) -> BotInfo {
        self.bot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub(super) fn api_url(&self, method: &str) -> String {
        format!("{}/bot{}/{}", self.base_url, self.token, method)
    }

    pub(super) async fn post_json(
        &self,
        method: &str,
        body: &Value,
        timeout_secs: u64,
    ) -> Result<(u16, Value), String> {
        let response = self
            .client
            .post(self.api_url(method))
            .json(body)
            .timeout(Duration::from_secs(timeout_secs))
            .send()
            .await
            .map_err(|e| self.sanitize(&format!("telegram {method} transport error: {e}")))?;
        let status = response.status().as_u16();
        let bytes = response
            .bytes()
            .await
            .map_err(|e| self.sanitize(&format!("telegram {method} body error: {e}")))?;
        let parsed = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
        Ok((status, parsed))
    }

    pub(super) fn set_next_update(&self, value: i64) {
        if let Ok(mut guard) = self.next_update.lock() {
            *guard = value;
        }
    }

    pub(super) fn current_offset(&self) -> i64 {
        self.next_update.lock().map(|guard| *guard).unwrap_or(0)
    }
}

impl ChannelAdapter for TelegramAdapter {
    fn channel_uid(&self) -> &str {
        &self.config.uid
    }

    fn platform_label(&self) -> &'static str {
        "Telegram"
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            typing: true,
            buttons: true,
            card_update: true,
            media: true,
            history_fetch: false,
            delete: true,
            topics: true,
            reactions: true,
        }
    }

    fn bot_username(&self) -> Option<String> {
        let info = self.bot_info();
        if info.ready && !info.username.is_empty() {
            Some(info.username)
        } else {
            None
        }
    }

    fn format_mention(&self, sender_display: &str, sender_mention_id: &str) -> String {
        format!(
            "[{}](tg://user?id={})",
            sender_display.trim_start_matches('@'),
            sender_mention_id
        )
    }

    fn health_cell(&self) -> HealthCell {
        self.health.clone()
    }

    fn run(&self, events: mpsc::UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(poll::run(self, events))
    }

    fn send_text(
        &self,
        _chat_kind: &str,
        chat_id: &str,
        thread_id: &str,
        markdown: &str,
        buttons: Option<Vec<ChoiceButton>>,
        reply_to: Option<&str>,
    ) -> BoxFuture<'_, Result<SentMessage, String>> {
        let chat_id = chat_id.to_owned();
        let thread_id = thread_id.to_owned();
        let markdown = markdown.to_owned();
        let reply_to = reply_to.map(str::to_owned);
        Box::pin(async move {
            send::send_text(
                self,
                &chat_id,
                &thread_id,
                &markdown,
                buttons,
                reply_to.as_deref(),
            )
            .await
        })
    }

    fn update_card(
        &self,
        _chat_kind: &str,
        chat_id: &str,
        message_id: &str,
        markdown: &str,
        buttons: Vec<ChoiceButton>,
    ) -> BoxFuture<'_, Result<(), String>> {
        let (chat_id, message_id, markdown) = (
            chat_id.to_owned(),
            message_id.to_owned(),
            markdown.to_owned(),
        );
        Box::pin(
            async move { send::update_card(self, &chat_id, &message_id, &markdown, buttons).await },
        )
    }

    fn send_typing(
        &self,
        chat_id: &str,
        thread_id: &str,
        chat_kind: &str,
    ) -> BoxFuture<'_, Result<(), String>> {
        let (chat_id, thread_id, chat_kind) = (
            chat_id.to_owned(),
            thread_id.to_owned(),
            chat_kind.to_owned(),
        );
        Box::pin(async move { send::send_typing(self, &chat_id, &thread_id, &chat_kind).await })
    }

    fn set_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        emoji: &str,
    ) -> BoxFuture<'_, Result<(), String>> {
        let (chat_id, message_id, emoji) =
            (chat_id.to_owned(), message_id.to_owned(), emoji.to_owned());
        Box::pin(async move { send::set_reaction(self, &chat_id, &message_id, &emoji).await })
    }

    fn delete_message(&self, chat_id: &str, message_id: &str) -> BoxFuture<'_, Result<(), String>> {
        let (chat_id, message_id) = (chat_id.to_owned(), message_id.to_owned());
        Box::pin(async move { send::delete_message(self, &chat_id, &message_id).await })
    }

    fn create_topic(&self, chat_id: &str, title: &str) -> BoxFuture<'_, Result<String, String>> {
        let (chat_id, title) = (chat_id.to_owned(), title.to_owned());
        Box::pin(async move { send::create_topic(self, &chat_id, &title).await })
    }

    fn send_media(
        &self,
        _chat_kind: &str,
        chat_id: &str,
        thread_id: &str,
        path: &str,
        caption: Option<&str>,
        as_photo: bool,
    ) -> BoxFuture<'_, Result<SentMessage, String>> {
        let (chat_id, thread_id, path, caption) = (
            chat_id.to_owned(),
            thread_id.to_owned(),
            path.to_owned(),
            caption.map(str::to_owned),
        );
        Box::pin(async move {
            send::send_media(
                self,
                &chat_id,
                &thread_id,
                &path,
                caption.as_deref(),
                as_photo,
            )
            .await
        })
    }

    fn fetch_thread(
        &self,
        _chat_id: &str,
        _thread_id: &str,
        _chat_kind: &str,
    ) -> BoxFuture<'_, Result<Vec<ThreadMessageData>, String>> {
        Box::pin(async {
            Err("Telegram has no history API: Axrel cannot read a thread's earlier messages there. Ask the person to paste or forward what you need.".to_owned())
        })
    }
}
