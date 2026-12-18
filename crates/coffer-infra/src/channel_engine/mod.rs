//! Channel manager: config lifecycle, adapter construction, per-channel engine
//! tasks, pairing hub, notify/read-thread operations and attention diagnostics.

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

use coffer_app::channel::operations::attention_item;
use coffer_app::channel::pairing::{PairingHub, random_id};
use coffer_app::channel::ports::{ChannelAdapter, HealthCell};
use coffer_app::channel::tools::TurnRegistry;
use coffer_domain::SecretRef;
use coffer_domain::channel::ChannelHealthState;
use coffer_ipc::channel::{
    ChannelActionResponse, ChannelConfig, ChannelListResponse, ChannelStatusResponse,
    ChannelSummary, PairingIssueResponse,
};
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinHandle;

use self::operations::summary_of;
use crate::CofferPaths;
use crate::bindings_store::BindingsStore;
use crate::channel_engine::engine::EngineRuntime;
use crate::channel_store;
use crate::channel_telegram::TelegramAdapter;
use crate::secret_store::SecretStore;
use crate::sqlite::RunsDb;

pub struct ChannelControl {
    pub config: ChannelConfig,
    pub health: HealthCell,
    pub adapter: Option<Arc<dyn ChannelAdapter>>,
}

pub struct ChannelManager {
    paths: CofferPaths,
    secrets: Arc<SecretStore>,
    bindings: Arc<BindingsStore>,
    db: RunsDb,
    turn_registry: TurnRegistry,
    pairing: PairingHub,
    reload_lock: Mutex<()>,
    controls: RwLock<Vec<Arc<ChannelControl>>>,
    tasks: Mutex<HashMap<String, Vec<JoinHandle<()>>>>,
}

type BuildFailure = (ChannelHealthState, String);

impl ChannelManager {
    #[must_use]
    pub fn new(
        paths: CofferPaths,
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

    pub fn resolve_secret(&self, reference: &str) -> Result<String, BuildFailure> {
        let parsed = SecretRef::parse(reference)
            .map_err(|e| (ChannelHealthState::SecretRefused, e.to_string()))?;
        let bytes = self.secrets.get(parsed.name()).map_err(|e| {
            (
                ChannelHealthState::SecretRefused,
                format!("secret not available: {e}"),
            )
        })?;
        Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
    }

    async fn build_adapter(
        &self,
        config: &ChannelConfig,
        health: &HealthCell,
    ) -> Result<Arc<dyn ChannelAdapter>, BuildFailure> {
        match config.channel_type.as_str() {
            "telegram" => {
                let reference = config.bot_token_secret.as_deref().ok_or_else(|| {
                    (
                        ChannelHealthState::SecretRefused,
                        "telegram channel has no bot_token_secret".to_owned(),
                    )
                })?;
                let token = self.resolve_secret(reference)?;
                let adapter = TelegramAdapter::new(
                    config.clone(),
                    token,
                    health.clone(),
                    self.paths.media_dir(&config.uid),
                    Some(self.db.clone()),
                )
                .await
                .map_err(|err| (ChannelHealthState::Rejected, err))?;
                Ok(Arc::new(adapter))
            }
            "seatalk" => {
                #[cfg(feature = "seatalk")]
                {
                    let app_id = config
                        .app_id
                        .clone()
                        .filter(|value| !value.trim().is_empty())
                        .ok_or_else(|| {
                            (
                                ChannelHealthState::SecretRefused,
                                "seatalk channel requires app_id".to_owned(),
                            )
                        })?;
                    let reference = config.app_secret_ref.as_deref().ok_or_else(|| {
                        (
                            ChannelHealthState::SecretRefused,
                            "seatalk channel has no app_secret_ref".to_owned(),
                        )
                    })?;
                    let secret = self.resolve_secret(reference)?;
                    let adapter = coffer_channel_seatalk::SeaTalkAdapter::new(
                        config.clone(),
                        app_id,
                        secret,
                        health.clone(),
                        self.paths.media_dir(&config.uid),
                    )
                    .map_err(|err| (ChannelHealthState::Rejected, err))?;
                    Ok(Arc::new(adapter) as Arc<dyn ChannelAdapter>)
                }
                #[cfg(not(feature = "seatalk"))]
                {
                    let _ = (config, health);
                    Err((
                        ChannelHealthState::SdkMissing,
                        "SeaTalk support is disabled in this build".to_owned(),
                    ))
                }
            }
            "external_bridge" => {
                let adapter = crate::channel_bridge::ExternalBridgeAdapter::new(
                    config.clone(),
                    health.clone(),
                );
                Ok(Arc::new(adapter) as Arc<dyn ChannelAdapter>)
            }
            other => Err((
                ChannelHealthState::Rejected,
                format!("unsupported channel_type: {other}"),
            )),
        }
    }

    /// Reload `local/channels.toml`, restarting every channel engine task.
    pub async fn reload(&self) -> Result<(), String> {
        let _reload_guard = self.reload_lock.lock().await;
        {
            let mut tasks = self.tasks.lock().await;
            for (_, handles) in tasks.drain() {
                for handle in handles {
                    handle.abort();
                }
            }
        }
        let _ = channel_store::import_legacy_if_needed(
            &self.paths.vault_dir(),
            &self.paths.local_dir(),
        );
        let configs =
            channel_store::load_channels(&self.paths.local_dir()).map_err(|e| e.to_string())?;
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
        let mut tasks = self.tasks.lock().await;
        for (_, handles) in tasks.drain() {
            for handle in handles {
                handle.abort();
            }
        }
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
        let mut channels =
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
        if let Some(existing) = channels.iter_mut().find(|c| c.uid == config.uid) {
            *existing = config.clone();
        } else {
            channels.push(config.clone());
        }
        channel_store::save_channels(&self.paths.local_dir(), &channels)
            .map_err(|e| e.to_string())?;
        self.reload().await?;
        let control = self.find_control(&config.uid).await?;
        Ok(summary_of(&control, &self.paths))
    }

    pub async fn remove_channel(&self, reference: &str) -> Result<ChannelActionResponse, String> {
        let control = self.find_control(reference).await?;
        let uid = control.config.uid.clone();
        let mut channels =
            channel_store::load_channels(&self.paths.local_dir()).map_err(|e| e.to_string())?;
        channels.retain(|c| c.uid != uid);
        channel_store::save_channels(&self.paths.local_dir(), &channels)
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
