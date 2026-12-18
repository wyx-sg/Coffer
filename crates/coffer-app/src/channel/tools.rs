//! Turn-scoped token registry shared between the channel engine and daemon tools.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnContext {
    pub channel_uid: String,
    pub channel_name: String,
    pub chat_id: String,
    /// `group` or `direct`.
    pub chat_kind: String,
    pub thread_id: String,
    pub conversation_id: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TurnRegistry {
    inner: Arc<Mutex<HashMap<String, TurnContext>>>,
}

impl TurnRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, token: &str, context: TurnContext) {
        if !token.is_empty() {
            if let Ok(mut guard) = self.inner.lock() {
                guard.insert(token.to_owned(), context);
            }
        }
    }

    pub fn remove(&self, token: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.remove(token);
        }
    }

    #[must_use]
    pub fn lookup(&self, token: &str) -> Option<TurnContext> {
        self.inner
            .lock()
            .ok()
            .and_then(|guard| guard.get(token).cloned())
    }

    #[must_use]
    pub fn is_group_turn(&self, token: &str) -> Option<bool> {
        self.lookup(token).map(|ctx| ctx.chat_kind == "group")
    }

    #[must_use]
    pub fn is_read_only(&self, token: &str) -> Option<bool> {
        self.lookup(token).map(|ctx| ctx.read_only)
    }
}
