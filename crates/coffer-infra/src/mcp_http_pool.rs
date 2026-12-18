//! Session-keyed pool for Streamable HTTP MCP connections with idle reclamation.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use coffer_domain::RequestState;
use tokio::sync::Mutex;

use crate::bindings_store::BindingsStore;
use crate::mcp_client::McpTransportError;
use crate::mcp_config::{McpServerConfig, McpTransportConfig};
use crate::mcp_http::HttpMcpSession;
use crate::secret_store::SecretStore;
use coffer_app::secret_policy::mcp_target;

type HttpLeaseMap = HashMap<(String, String), Arc<Mutex<HttpMcpSession>>>;

/// Session-keyed pool for Streamable HTTP MCP connections with idle reclamation.
pub struct HttpMcpSessionPool {
    leases: Mutex<HttpLeaseMap>,
    idle_ttl: Duration,
}

impl HttpMcpSessionPool {
    #[must_use]
    pub fn new(idle_ttl: Duration) -> Self {
        Self {
            leases: Mutex::new(HashMap::new()),
            idle_ttl,
        }
    }

    pub async fn get_or_connect(
        &self,
        session_id: &str,
        cfg: &McpServerConfig,
        secrets: &SecretStore,
        bindings: &BindingsStore,
    ) -> Result<Arc<Mutex<HttpMcpSession>>, McpTransportError> {
        let key = (session_id.to_owned(), cfg.name.clone());
        {
            let guard = self.leases.lock().await;
            if let Some(existing) = guard.get(&key) {
                return Ok(Arc::clone(existing));
            }
        }
        let McpTransportConfig::Http { url, headers } = &cfg.transport else {
            return Err(McpTransportError::Transport {
                state: RequestState::NotSent,
                message: "stdio MCP servers do not use HTTP session pool".to_owned(),
            });
        };
        let target = mcp_target(&cfg.name, &cfg.transport);
        let session = Arc::new(Mutex::new(
            HttpMcpSession::connect(url, headers, secrets, bindings, &target).await?,
        ));
        let mut guard = self.leases.lock().await;
        guard.insert(key, Arc::clone(&session));
        Ok(session)
    }

    pub async fn invalidate(&self, session_id: &str, server: &str) {
        let mut guard = self.leases.lock().await;
        guard.remove(&(session_id.to_owned(), server.to_owned()));
    }

    pub async fn reclaim_idle(&self) -> usize {
        let mut guard = self.leases.lock().await;
        let ttl = self.idle_ttl;
        let keys: Vec<_> = guard.keys().cloned().collect();
        let mut removed = 0usize;
        for key in keys {
            let expired = guard
                .get(&key)
                .and_then(|entry| entry.try_lock().ok())
                .is_some_and(|session| session.last_used.elapsed() > ttl);
            if expired && guard.remove(&key).is_some() {
                removed += 1;
            }
        }
        removed
    }
}
