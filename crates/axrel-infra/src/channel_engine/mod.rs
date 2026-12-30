//! Channel manager: config lifecycle, adapter construction, per-channel engine
//! tasks, pairing hub, notify/read-thread operations and attention diagnostics.

mod adapter_factory;
mod callbacks;
mod commands;
mod commands_more;
mod cwd;
pub mod engine;
mod operations;
mod reply;
mod session_state;
mod state;
mod transcribe;
mod turn;
mod turn_task;

use std::collections::HashMap;
use std::sync::Arc;

use axrel_app::channel::operations::attention_item;
use axrel_app::channel::pairing::{PairingHub, random_id};
use axrel_app::channel::ports::{ChannelAdapter, HealthCell};
use axrel_app::channel::tools::TurnRegistry;
use axrel_domain::SecretRef;
use axrel_domain::channel::ChannelHealthState;
use axrel_ipc::channel::{
    ChannelActionResponse, ChannelConfig, ChannelListResponse, ChannelStatusResponse,
    ChannelSummary, PairingIssueResponse,
};
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinHandle;

use self::operations::summary_of;
use crate::AxrelPaths;
use crate::bindings_store::BindingsStore;
use crate::channel_engine::engine::EngineRuntime;
use crate::channel_store;
use crate::secret_store::SecretStore;
use crate::sqlite::RunsDb;

pub struct ChannelControl {
    pub config: ChannelConfig,
    pub health: HealthCell,
    pub adapter: Option<Arc<dyn ChannelAdapter>>,
}

pub struct ChannelManager {
    paths: AxrelPaths,
    secrets: Arc<SecretStore>,
    bindings: Arc<BindingsStore>,
    db: RunsDb,
    turn_registry: TurnRegistry,
    pairing: PairingHub,
    reload_lock: Mutex<()>,
    controls: RwLock<Vec<Arc<ChannelControl>>>,
    tasks: Mutex<HashMap<String, Vec<JoinHandle<()>>>>,
}

pub(super) type BuildFailure = (ChannelHealthState, String);

impl ChannelManager {
    #[must_use]
    pub fn new(
        paths: AxrelPaths,
        secrets: Arc<SecretStore>,
        bindings: Arc<BindingsStore>,
        db: RunsDb,
        turn_registry: TurnRegistry,
    ) -> Self {
        Self {
            paths,
            secrets,
            bindings,
            db,
            turn_registry,
            pairing: PairingHub::new(),
            reload_lock: Mutex::new(()),
            controls: RwLock::new(Vec::new()),
            tasks: Mutex::new(HashMap::new()),
        }
    }

    /// Reload `local/channels.toml`, validating config BEFORE stopping existing channel tasks.
    pub async fn reload(&self) -> Result<(), String> {
        let _reload_guard = self.reload_lock.lock().await;
        let _ = channel_store::import_legacy_if_needed(
            &self.paths.vault_dir(),
            &self.paths.local_dir(),
        );
        let configs =
            channel_store::load_channels(&self.paths.local_dir()).map_err(|e| e.to_string())?;
        let drained: Vec<JoinHandle<()>> = {
            let mut tasks = self.tasks.lock().await;
            tasks
                .drain()
                .flat_map(|(_, handles)| handles.into_iter())
                .collect()
        };
        for handle in &drained {
            handle.abort();
        }
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            futures_util::future::join_all(drained),
        )
        .await;
        let mut controls: Vec<Arc<ChannelControl>> = Vec::new();
        let mut new_tasks: HashMap<String, Vec<JoinHandle<()>>> = HashMap::new();
        for config in configs {
            let health = if config.enabled {
                HealthCell::new(ChannelHealthState::Starting, "starting channel")
            } else {
                HealthCell::new(ChannelHealthState::Stopped, "channel disabled")
            };
            let adapter = if config.enabled {
                match self.build_adapter(&config, &health).await {
                    Ok(adapter) => Some(adapter),
                    Err((state, detail)) => {
                        health.set(state, detail);
                        None
                    }
                }
            } else {
                None
            };
            let control = Arc::new(ChannelControl {
                config: config.clone(),
                health: health.clone(),
                adapter: adapter.clone(),
            });
            if let Some(adapter) = adapter {
                let uid = config.uid.clone();
                let (internal_tx, internal_rx) = tokio::sync::mpsc::unbounded_channel();
                let runtime = EngineRuntime::new(
                    config,
                    Arc::clone(&adapter),
                    self.db.clone(),
                    Arc::clone(&self.secrets),
                    Arc::clone(&self.bindings),
                    self.paths.clone(),
                    self.paths.local_dir(),
                    health,
                    internal_tx,
                    self.turn_registry.clone(),
                    self.pairing.clone(),
                );
                let (adapter_tx, adapter_rx) = tokio::sync::mpsc::unbounded_channel();
                let adapter_task = tokio::spawn(async move {
                    adapter.run(adapter_tx).await;
                });
                let engine_task = tokio::spawn(async move {
                    runtime.run(adapter_rx, internal_rx).await;
                });
                new_tasks.insert(uid, vec![adapter_task, engine_task]);
            }
            controls.push(control);
        }
        *self.controls.write().await = controls;
        *self.tasks.lock().await = new_tasks;
        Ok(())
    }

    pub async fn shutdown(&self) {
        let _reload_guard = self.reload_lock.lock().await;
        let drained: Vec<JoinHandle<()>> = {
            let mut tasks = self.tasks.lock().await;
            tasks
                .drain()
                .flat_map(|(_, handles)| handles.into_iter())
                .collect()
        };
        for handle in &drained {
            handle.abort();
        }
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            futures_util::future::join_all(drained),
        )
        .await;
    }

    async fn find_control(&self, reference: &str) -> Result<Arc<ChannelControl>, String> {
        let controls = self.controls.read().await;
        controls
            .iter()
            .find(|control| control.config.uid == reference || control.config.name == reference)
            .cloned()
            .ok_or_else(|| format!("channel not found: {reference}"))
    }

    pub async fn list_channels(&self) -> ChannelListResponse {
        let controls = self.controls.read().await;
        let mut channels: Vec<ChannelSummary> = controls
            .iter()
            .map(|control| summary_of(control, &self.paths))
            .collect();
        channels.sort_by(|a, b| a.name.cmp(&b.name));
        ChannelListResponse { channels }
    }

    pub async fn channel_status(&self, reference: &str) -> Result<ChannelStatusResponse, String> {
        let control = self.find_control(reference).await?;
        let (state, detail) = control.health.get();
        let diagnostics = control.health.diagnostics();
        let people = channel_store::peers_for(&self.paths.local_dir(), &control.config.uid);
        let mut attention = Vec::new();
        if state.is_attention() {
            attention.push(attention_item(
                &control.config.uid,
                &control.config.name,
                state,
                detail.clone(),
            ));
        }
        Ok(ChannelStatusResponse {
            uid: control.config.uid.clone(),
            name: control.config.name.clone(),
            channel_type: control.config.channel_type.clone(),
            enabled: control.config.enabled,
            health_state: state,
            health_detail: detail,
            diagnostics,
            people,
            attention,
        })
    }

    pub async fn issue_pairing(&self, reference: &str) -> Result<PairingIssueResponse, String> {
        let control = self.find_control(reference).await?;
        let (code, expires_at) = self.pairing.issue(&control.config.uid);
        Ok(PairingIssueResponse {
            channel_uid: control.config.uid.clone(),
            code,
            expires_at,
        })
    }

    pub async fn unpair_sender(
        &self,
        reference: &str,
        sender_id: &str,
    ) -> Result<ChannelActionResponse, String> {
        let control = self.find_control(reference).await?;
        let removed =
            channel_store::unpair_sender(&self.paths.local_dir(), &control.config.uid, sender_id)
                .map_err(|e| e.to_string())?;
        Ok(ChannelActionResponse {
            ok: true,
            detail: format!("unpaired {removed} peer(s)"),
        })
    }

    pub async fn upsert_channel(
        &self,
        mut config: ChannelConfig,
    ) -> Result<ChannelSummary, String> {
        config.validate()?;
        if let Some(url) = config
            .api_base_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            axrel_app::outbound_url::validate_outbound_url(url, true, false, None)
                .map_err(|e| e.to_string())?;
        }
        let channels =
            channel_store::load_channels(&self.paths.local_dir()).map_err(|e| e.to_string())?;
        if config.uid.trim().is_empty() {
            if let Some(existing) = channels
                .iter()
                .find(|c| c.name == config.name && c.channel_type == config.channel_type)
            {
                config.uid = existing.uid.clone();
            } else {
                config.uid = random_id("ch");
            }
        }
        #[cfg(not(feature = "seatalk"))]
        if config.channel_type == "seatalk" {
            return Err(
                "SeaTalk channel adapter is not enabled in this build (rebuild with `--features seatalk`)"
                    .to_owned(),
            );
        }
        let target = axrel_app::secret_policy::channel_target_for_bridge(
            &config.uid,
            &config.channel_type,
            config.api_base_url.as_deref(),
            config.bridge_command.as_deref(),
            &config.bridge_args,
            config.sdk_dir.as_deref(),
        );
        if config.channel_type == "external_bridge" {
            self.bindings
                .grant(
                    axrel_app::secret_policy::CHANNEL_BRIDGE_EXEC_BINDING,
                    &target,
                )
                .map_err(|e| e.to_string())?;
        }
        for reference in [
            config.bot_token_secret.as_deref(),
            config.app_secret_ref.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if let Ok(parsed) = SecretRef::parse(reference) {
                self.bindings
                    .grant(parsed.name(), &target)
                    .map_err(|e| e.to_string())?;
            }
        }
        let cfg_for_save = config.clone();
        channel_store::update_channels(&self.paths.local_dir(), |channels| {
            if let Some(existing) = channels.iter_mut().find(|c| c.uid == cfg_for_save.uid) {
                *existing = cfg_for_save;
            } else {
                channels.push(cfg_for_save);
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        self.reload().await?;
        let control = self.find_control(&config.uid).await?;
        Ok(summary_of(&control, &self.paths))
    }

    pub async fn remove_channel(&self, reference: &str) -> Result<ChannelActionResponse, String> {
        let control = self.find_control(reference).await?;
        let uid = control.config.uid.clone();
        channel_store::update_channels(&self.paths.local_dir(), |channels| {
            channels.retain(|c| c.uid != uid);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        let _ = self.db.delete_channel_data(&uid);
        let _ = channel_store::remove_channel_peers(&self.paths.local_dir(), &uid);
        self.reload().await?;
        Ok(ChannelActionResponse {
            ok: true,
            detail: format!("removed channel {uid}"),
        })
    }

    pub async fn restart_channel(&self, reference: &str) -> Result<ChannelActionResponse, String> {
        let control = self.find_control(reference).await?;
        let uid = control.config.uid.clone();
        self.reload().await?;
        Ok(ChannelActionResponse {
            ok: true,
            detail: format!("restarted channel {uid}"),
        })
    }
}
