//! Session-keyed pools for stdio and Streamable HTTP MCP connections with idle reclamation.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axrel_domain::RequestState;
use tokio::sync::Mutex;

use crate::bindings_store::BindingsStore;
use crate::mcp_client::{McpTransportError, StdioMcpProcess};
use crate::mcp_config::{McpServerConfig, McpTransportConfig};
use crate::mcp_http::HttpMcpSession;
use crate::secret_store::SecretStore;
use axrel_app::secret_policy::mcp_target;

fn transport(state: RequestState, message: impl Into<String>) -> McpTransportError {
    McpTransportError::Transport {
        state,
        message: message.into(),
    }
}

const MAX_POOL_SESSIONS: usize = 64;

type StdioLeaseMap = HashMap<(String, String), Arc<Mutex<StdioMcpProcess>>>;
type SpawnLockMap = HashMap<(String, String), Arc<Mutex<()>>>;

/// Session-keyed pool for stateful upstream MCP subprocesses (`AXREL_TOOL_SESSION`).
pub struct McpSessionPool {
    leases: Mutex<StdioLeaseMap>,
    spawn_locks: Mutex<SpawnLockMap>,
    idle_ttl: Duration,
    max_sessions: usize,
    logs_root: Option<std::path::PathBuf>,
}

impl McpSessionPool {
    #[must_use]
    pub fn new(idle_ttl: Duration) -> Self {
        Self {
            leases: Mutex::new(HashMap::new()),
            spawn_locks: Mutex::new(HashMap::new()),
            idle_ttl,
            max_sessions: MAX_POOL_SESSIONS,
            logs_root: None,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_max_sessions(mut self, max_sessions: usize) -> Self {
        self.max_sessions = max_sessions.max(1);
        self
    }

    #[must_use]
    pub fn with_logs_root(mut self, logs_root: std::path::PathBuf) -> Self {
        self.logs_root = Some(logs_root);
        self
    }

    pub async fn get_or_spawn(
        &self,
        session_id: &str,
        cfg: &McpServerConfig,
        secrets: &SecretStore,
        bindings: &BindingsStore,
    ) -> Result<Arc<Mutex<StdioMcpProcess>>, McpTransportError> {
        let key = (session_id.to_owned(), cfg.name.clone());
        let key_lock = {
            let mut locks = self.spawn_locks.lock().await;
            Arc::clone(
                locks
                    .entry(key.clone())
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            )
        };
        let _spawn_guard = key_lock.lock().await;
        {
            let mut guard = self.leases.lock().await;
            let existing = guard.get(&key).cloned();
            if let Some(existing) = existing {
                let alive = existing
                    .try_lock()
                    .map(|proc| !proc.is_dead())
                    .unwrap_or(true);
                if alive {
                    return Ok(existing);
                }
                guard.remove(&key);
            }
            if guard.len() >= self.max_sessions {
                drop(guard);
                drop(_spawn_guard);
                drop(key_lock);
                prune_spawn_locks(&self.spawn_locks).await;
                return Err(transport(
                    RequestState::NotSent,
                    format!(
                        "stdio MCP session pool limit ({}) reached",
                        self.max_sessions
                    ),
                ));
            }
        }
        let McpTransportConfig::Stdio { command, args, env } = &cfg.transport else {
            return Err(transport(
                RequestState::NotSent,
                "HTTP MCP servers do not use stdio session pool",
            ));
        };
        let log_path = self.logs_root.as_ref().map(|root| {
            crate::logging::upstream_log_path(
                &crate::paths::AxrelPaths::new(root.parent().unwrap_or(root).to_path_buf()),
                &cfg.name,
            )
        });
        let target = mcp_target(&cfg.name, &cfg.transport);
        let proc = Arc::new(Mutex::new(
            StdioMcpProcess::spawn(
                command,
                args,
                env,
                secrets,
                bindings,
                &target,
                log_path.as_deref(),
            )
            .await?,
        ));
        {
            let mut guard = self.leases.lock().await;
            if guard.len() >= self.max_sessions && !guard.contains_key(&key) {
                drop(guard);
                drop(_spawn_guard);
                drop(key_lock);
                terminate_stdio(vec![proc]).await;
                prune_spawn_locks(&self.spawn_locks).await;
                return Err(transport(
                    RequestState::NotSent,
                    format!(
                        "stdio MCP session pool limit ({}) reached",
                        self.max_sessions
                    ),
                ));
            }
            guard.insert(key, Arc::clone(&proc));
        }
        Ok(proc)
    }

    pub async fn evict(&self, session_id: &str, server: &str) {
        let removed = self
            .leases
            .lock()
            .await
            .remove(&(session_id.to_owned(), server.to_owned()));
        if let Some(proc) = removed {
            terminate_stdio(vec![proc]).await;
        }
        prune_spawn_locks(&self.spawn_locks).await;
    }

    pub async fn evict_server(&self, server: &str) {
        let drained: Vec<_> = {
            let mut guard = self.leases.lock().await;
            let keys: Vec<_> = guard
                .keys()
                .filter(|(_, name)| name == server)
                .cloned()
                .collect();
            keys.into_iter()
                .filter_map(|key| guard.remove(&key))
                .collect()
        };
        terminate_stdio(drained).await;
        prune_spawn_locks(&self.spawn_locks).await;
    }

    /// Terminate and remove every active stdio lease.
    pub async fn terminate_all(&self) {
        let drained: Vec<_> = {
            let mut guard = self.leases.lock().await;
            std::mem::take(&mut *guard).into_values().collect()
        };
        terminate_stdio(drained).await;
        prune_spawn_locks(&self.spawn_locks).await;
    }

    /// Reclaim dead or idle leases older than `idle_ttl`.
    pub async fn reclaim_idle(&self) -> usize {
        let stale: Vec<_> = {
            let mut guard = self.leases.lock().await;
            let keys: Vec<_> = guard.keys().cloned().collect();
            let mut stale = Vec::new();
            for key in keys {
                let expired = guard
                    .get(&key)
                    .and_then(|entry| entry.try_lock().ok())
                    .is_some_and(|proc| proc.should_reclaim(self.idle_ttl));
                if expired && let Some(removed) = guard.remove(&key) {
                    stale.push(removed);
                }
            }
            stale
        };
        let count = stale.len();
        terminate_stdio(stale).await;
        prune_spawn_locks(&self.spawn_locks).await;
        count
    }
}

async fn prune_spawn_locks(locks: &Mutex<SpawnLockMap>) {
    let mut guard = locks.lock().await;
    guard.retain(|_, lock| Arc::strong_count(lock) > 1);
}

async fn terminate_stdio(leases: Vec<Arc<Mutex<StdioMcpProcess>>>) {
    let tasks = leases.into_iter().map(|proc| async move {
        if let Ok(mut locked) = tokio::time::timeout(Duration::from_secs(2), proc.lock()).await {
            let _ = tokio::time::timeout(Duration::from_secs(2), locked.terminate()).await;
        }
    });
    futures_util::future::join_all(tasks).await;
}

type HttpLeaseMap = HashMap<(String, String), Arc<Mutex<HttpMcpSession>>>;

/// Session-keyed pool for Streamable HTTP MCP connections with idle reclamation.
pub struct HttpMcpSessionPool {
    leases: Mutex<HttpLeaseMap>,
    spawn_locks: Mutex<SpawnLockMap>,
    idle_ttl: Duration,
    max_sessions: usize,
    proxy_listen_addr: Option<String>,
}

impl HttpMcpSessionPool {
    #[must_use]
    pub fn new(idle_ttl: Duration) -> Self {
        Self {
            leases: Mutex::new(HashMap::new()),
            spawn_locks: Mutex::new(HashMap::new()),
            idle_ttl,
            max_sessions: MAX_POOL_SESSIONS,
            proxy_listen_addr: None,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_max_sessions(mut self, max_sessions: usize) -> Self {
        self.max_sessions = max_sessions.max(1);
        self
    }

    #[must_use]
    pub fn with_proxy_listen_addr(mut self, addr: String) -> Self {
        self.proxy_listen_addr = Some(addr);
        self
    }

    pub async fn get_or_connect(
        &self,
        session_id: &str,
        cfg: &McpServerConfig,
        secrets: &SecretStore,
        bindings: &BindingsStore,
    ) -> Result<Arc<Mutex<HttpMcpSession>>, McpTransportError> {
        let key = (session_id.to_owned(), cfg.name.clone());
        let key_lock = {
            let mut locks = self.spawn_locks.lock().await;
            Arc::clone(
                locks
                    .entry(key.clone())
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            )
        };
        let _spawn_guard = key_lock.lock().await;
        {
            let guard = self.leases.lock().await;
            if let Some(existing) = guard.get(&key) {
                return Ok(Arc::clone(existing));
            }
            if guard.len() >= self.max_sessions {
                drop(guard);
                drop(_spawn_guard);
                drop(key_lock);
                prune_spawn_locks(&self.spawn_locks).await;
                return Err(transport(
                    RequestState::NotSent,
                    format!(
                        "HTTP MCP session pool limit ({}) reached",
                        self.max_sessions
                    ),
                ));
            }
        }
        let McpTransportConfig::Http {
            url,
            headers,
            allow_insecure_http,
        } = &cfg.transport
        else {
            return Err(transport(
                RequestState::NotSent,
                "stdio MCP servers do not use HTTP session pool",
            ));
        };
        let target = mcp_target(&cfg.name, &cfg.transport);
        let session = Arc::new(Mutex::new(
            HttpMcpSession::connect_with_policy(
                url,
                headers,
                secrets,
                bindings,
                &target,
                *allow_insecure_http,
                self.proxy_listen_addr.as_deref(),
            )
            .await?,
        ));
        {
            let mut guard = self.leases.lock().await;
            if guard.len() >= self.max_sessions && !guard.contains_key(&key) {
                drop(guard);
                drop(_spawn_guard);
                drop(key_lock);
                prune_spawn_locks(&self.spawn_locks).await;
                return Err(transport(
                    RequestState::NotSent,
                    format!(
                        "HTTP MCP session pool limit ({}) reached",
                        self.max_sessions
                    ),
                ));
            }
            guard.insert(key, Arc::clone(&session));
        }
        Ok(session)
    }

    pub async fn invalidate(&self, session_id: &str, server: &str) {
        self.leases
            .lock()
            .await
            .remove(&(session_id.to_owned(), server.to_owned()));
        prune_spawn_locks(&self.spawn_locks).await;
    }

    pub async fn invalidate_server(&self, server: &str) {
        self.leases
            .lock()
            .await
            .retain(|(_, name), _| name != server);
        prune_spawn_locks(&self.spawn_locks).await;
    }

    pub async fn invalidate_all(&self) {
        self.leases.lock().await.clear();
        prune_spawn_locks(&self.spawn_locks).await;
    }

    pub async fn reclaim_idle(&self) -> usize {
        let removed = {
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
        };
        prune_spawn_locks(&self.spawn_locks).await;
        removed
    }
}
