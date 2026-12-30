//! Isolated optional SeaTalk channel integration: Rust Open API adapter plus a
//! thin zero-Keychain Python WebSocket bridge supervised as a subprocess.

mod history;
mod parse;
mod send;
mod transport;
mod ws_supervisor;

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axrel_app::channel::ports::{
    AdapterCapabilities, AdapterEvent, BoxFuture, ChannelAdapter, HealthCell, ThreadMessageData,
};
use axrel_domain::channel::{ChoiceButton, SentMessage};
use axrel_ipc::channel::ChannelConfig;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::Value;
use tokio::sync::mpsc;

pub use ws_supervisor::bridge_command;

struct SeaTalkSafeDns;

impl Resolve for SeaTalkSafeDns {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();
            for addr in &addrs {
                axrel_app::outbound_url::validate_resolved_ip(addr.ip(), None, None).map_err(
                    |e| {
                        Box::new(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            e.to_string(),
                        )) as Box<dyn std::error::Error + Send + Sync>
                    },
                )?;
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

pub struct SeaTalkAdapter {
    pub(crate) config: ChannelConfig,
    pub(crate) app_id: String,
    pub(crate) app_secret: String,
    pub(crate) base_url: String,
    pub(crate) health: HealthCell,
    pub(crate) media_dir: PathBuf,
    pub(crate) client: reqwest::Client,
    pub(crate) token: std::sync::Mutex<Option<(String, Instant)>>,
}

impl SeaTalkAdapter {
    pub fn new(
        config: ChannelConfig,
        app_id: String,
        app_secret: String,
        health: HealthCell,
        media_dir: PathBuf,
    ) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(SeaTalkSafeDns))
            .build()
            .map_err(|e| format!("seatalk client init failed: {e}"))?;
        let base_url = config
            .api_base_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://openapi.seatalk.io".to_owned())
            .trim_end_matches('/')
            .to_owned();
        Ok(Self {
            config,
            app_id,
            app_secret,
            base_url,
            health,
            media_dir,
            client,
            token: std::sync::Mutex::new(None),
        })
    }

    pub(crate) fn sanitize(&self, text: &str) -> String {
        if self.app_secret.is_empty() {
            return text.to_owned();
        }
        text.replace(&self.app_secret, "***")
    }

    pub(crate) fn clear_token(&self) {
        if let Ok(mut guard) = self.token.lock() {
            *guard = None;
        }
    }

    pub(crate) fn cached_token(&self) -> Option<String> {
        self.token.lock().ok().and_then(|guard| {
            guard.as_ref().and_then(|(token, expires)| {
                if *expires > Instant::now() {
                    Some(token.clone())
                } else {
                    None
                }
            })
        })
    }

    pub(crate) fn store_token(&self, token: String, ttl_seconds: u64) {
        let ttl = ttl_seconds.max(120).saturating_sub(60);
        if let Ok(mut guard) = self.token.lock() {
            *guard = Some((token, Instant::now() + Duration::from_secs(ttl)));
        }
    }

    pub(crate) fn channel_uid_static(&self) -> &str {
        &self.config.uid
    }
}

impl ChannelAdapter for SeaTalkAdapter {
    fn channel_uid(&self) -> &str {
        &self.config.uid
    }

    fn platform_label(&self) -> &'static str {
        "SeaTalk"
    }

    fn format_mention(&self, _sender_display: &str, sender_mention_id: &str) -> String {
        format!("<mention-tag target=\"seatalk://user?id={sender_mention_id}\"/>")
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            typing: true,
            buttons: true,
            card_update: true,
            media: true,
            history_fetch: true,
            delete: false,
            topics: true,
            reactions: false,
        }
    }

    fn health_cell(&self) -> HealthCell {
        self.health.clone()
    }

    fn run(&self, events: mpsc::UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(ws_supervisor::run(self, events))
    }

    fn send_text(
        &self,
        chat_kind: &str,
        chat_id: &str,
        thread_id: &str,
        markdown: &str,
        buttons: Option<Vec<ChoiceButton>>,
        _reply_to: Option<&str>,
    ) -> BoxFuture<'_, Result<SentMessage, String>> {
        let (chat_kind, chat_id, thread_id, markdown) = (
            chat_kind.to_owned(),
            chat_id.to_owned(),
            thread_id.to_owned(),
            markdown.to_owned(),
        );
        Box::pin(async move {
            send::send_text(self, &chat_kind, &chat_id, &thread_id, &markdown, buttons).await
        })
    }

    fn update_card(
        &self,
        chat_kind: &str,
        chat_id: &str,
        message_id: &str,
        markdown: &str,
        buttons: Vec<ChoiceButton>,
    ) -> BoxFuture<'_, Result<(), String>> {
        let (chat_kind, chat_id, message_id, markdown) = (
            chat_kind.to_owned(),
            chat_id.to_owned(),
            message_id.to_owned(),
            markdown.to_owned(),
        );
        Box::pin(async move {
            send::update_card(self, &chat_kind, &chat_id, &message_id, &markdown, buttons).await
        })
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
        _chat_id: &str,
        _message_id: &str,
        _emoji: &str,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("SeaTalk has no outbound reaction API".to_owned()) })
    }

    fn delete_message(
        &self,
        _chat_id: &str,
        _message_id: &str,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("SeaTalk cannot delete messages".to_owned()) })
    }

    fn create_topic(&self, chat_id: &str, title: &str) -> BoxFuture<'_, Result<String, String>> {
        let (chat_id, title) = (chat_id.to_owned(), title.to_owned());
        Box::pin(async move { send::create_topic(self, &chat_id, &title).await })
    }

    fn send_media(
        &self,
        chat_kind: &str,
        chat_id: &str,
        thread_id: &str,
        path: &str,
        caption: Option<&str>,
        as_photo: bool,
    ) -> BoxFuture<'_, Result<SentMessage, String>> {
        let (chat_kind, chat_id, thread_id, path, caption) = (
            chat_kind.to_owned(),
            chat_id.to_owned(),
            thread_id.to_owned(),
            path.to_owned(),
            caption.map(str::to_owned),
        );
        Box::pin(async move {
            send::send_media(
                self,
                &chat_kind,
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
        chat_id: &str,
        thread_id: &str,
        chat_kind: &str,
    ) -> BoxFuture<'_, Result<Vec<ThreadMessageData>, String>> {
        let (chat_id, thread_id, chat_kind) = (
            chat_id.to_owned(),
            thread_id.to_owned(),
            chat_kind.to_owned(),
        );
        Box::pin(async move { history::fetch_thread(self, &chat_id, &thread_id, &chat_kind).await })
    }
}

pub(crate) fn json_str(value: &Value, pointer: &[&str]) -> String {
    let mut current = value;
    for key in pointer {
        match current.get(*key) {
            Some(next) => current = next,
            None => return String::new(),
        }
    }
    current
        .as_str()
        .map(str::to_owned)
        .or_else(|| current.as_i64().map(|v| v.to_string()))
        .unwrap_or_default()
}
