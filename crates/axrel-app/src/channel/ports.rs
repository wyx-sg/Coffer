//! Transport trait shared by Telegram, SeaTalk and generic external bridges.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use axrel_domain::channel::{
    ChannelHealthState, ChoiceButton, InboundCallback, InboundLifecycle, InboundMessage,
    SentMessage,
};
use tokio::sync::mpsc;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub enum AdapterEvent {
    Message(InboundMessage),
    Callback(InboundCallback),
    Lifecycle(InboundLifecycle),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdapterCapabilities {
    pub typing: bool,
    pub buttons: bool,
    pub card_update: bool,
    pub media: bool,
    pub history_fetch: bool,
    pub delete: bool,
    pub topics: bool,
    pub reactions: bool,
}

/// Shared health cell mutated by an adapter's run loop and read by status/CLI.
#[derive(Debug, Clone)]
pub struct HealthCell {
    inner: Arc<Mutex<(ChannelHealthState, String)>>,
    diagnostics: Arc<Mutex<Vec<String>>>,
}

impl HealthCell {
    #[must_use]
    pub fn new(state: ChannelHealthState, detail: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(Mutex::new((state, detail.into()))),
            diagnostics: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn set(&self, state: ChannelHealthState, detail: impl Into<String>) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = (state, detail.into());
        }
    }

    #[must_use]
    pub fn get(&self) -> (ChannelHealthState, String) {
        self.inner
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or((ChannelHealthState::Stopped, String::new()))
    }

    pub fn set_diagnostics(&self, items: Vec<String>) {
        if let Ok(mut guard) = self.diagnostics.lock() {
            *guard = items;
        }
    }

    pub fn push_diagnostic(&self, item: impl Into<String>) {
        if let Ok(mut guard) = self.diagnostics.lock() {
            guard.push(item.into());
        }
    }

    #[must_use]
    pub fn diagnostics(&self) -> Vec<String> {
        self.diagnostics
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadMessageData {
    pub message_id: String,
    pub sender: String,
    pub sent_at: Option<i64>,
    pub from_bot: bool,
    pub text: String,
    pub files: Vec<String>,
}

pub trait ChannelAdapter: Send + Sync {
    fn channel_uid(&self) -> &str;
    fn platform_label(&self) -> &'static str;
    fn capabilities(&self) -> AdapterCapabilities;
    fn bot_username(&self) -> Option<String> {
        None
    }
    /// Format a platform-specific group reply mention (default: `@display`).
    fn format_mention(&self, sender_display: &str, _sender_mention_id: &str) -> String {
        format!("@{sender_display}")
    }
    fn health_cell(&self) -> HealthCell;

    /// Run the platform receive loop, forwarding inbound events until cancelled.
    fn run(&self, events: mpsc::UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()>;

    #[allow(clippy::too_many_arguments)]
    fn send_text(
        &self,
        chat_kind: &str,
        chat_id: &str,
        thread_id: &str,
        markdown: &str,
        buttons: Option<Vec<ChoiceButton>>,
        reply_to: Option<&str>,
    ) -> BoxFuture<'_, Result<SentMessage, String>>;

    fn update_card(
        &self,
        chat_kind: &str,
        chat_id: &str,
        message_id: &str,
        markdown: &str,
        buttons: Vec<ChoiceButton>,
    ) -> BoxFuture<'_, Result<(), String>>;

    fn send_typing(
        &self,
        chat_id: &str,
        thread_id: &str,
        chat_kind: &str,
    ) -> BoxFuture<'_, Result<(), String>>;

    fn set_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        emoji: &str,
    ) -> BoxFuture<'_, Result<(), String>>;

    fn delete_message(&self, chat_id: &str, message_id: &str) -> BoxFuture<'_, Result<(), String>>;

    fn create_topic(&self, chat_id: &str, title: &str) -> BoxFuture<'_, Result<String, String>>;

    fn send_media(
        &self,
        chat_kind: &str,
        chat_id: &str,
        thread_id: &str,
        path: &str,
        caption: Option<&str>,
        as_photo: bool,
    ) -> BoxFuture<'_, Result<SentMessage, String>>;

    fn fetch_thread(
        &self,
        chat_id: &str,
        thread_id: &str,
        chat_kind: &str,
    ) -> BoxFuture<'_, Result<Vec<ThreadMessageData>, String>>;
}
