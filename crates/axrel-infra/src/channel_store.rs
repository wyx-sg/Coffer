//! Machine-local channel configuration (`local/channels.toml`) and pairing
//! peers (`local/channel-peers.json`), plus one-time legacy import from
//! `vault/channels.toml`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use axrel_ipc::channel::{ChannelConfig, ChannelPeerView, ChannelsConfigFile};
use serde::{Deserialize, Serialize};
use thiserror::Error;

static CHANNEL_STORE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Error)]
pub enum ChannelStoreError {
    #[error("channel config error: {0}")]
    Invalid(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PeersDocument {
    #[serde(default)]
    pub peers: BTreeMap<String, Vec<ChannelPeerView>>,
}

fn atomic_write(path: &Path, content: &[u8]) -> Result<(), ChannelStoreError> {
    crate::fs_atomic::write_0600_atomic(path, content)?;
    Ok(())
}

pub fn load_channels(local_dir: &Path) -> Result<Vec<ChannelConfig>, ChannelStoreError> {
    let path = local_dir.join("channels.toml");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)?;
    let doc: ChannelsConfigFile =
        toml::from_str(&raw).map_err(|e| ChannelStoreError::Parse(e.to_string()))?;
    for cfg in &doc.channel {
        cfg.validate().map_err(ChannelStoreError::Invalid)?;
    }
    Ok(doc.channel)
}

pub fn save_channels(
    local_dir: &Path,
    channels: &[ChannelConfig],
) -> Result<(), ChannelStoreError> {
    let _guard = CHANNEL_STORE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for cfg in channels {
        cfg.validate().map_err(ChannelStoreError::Invalid)?;
    }
    let doc = ChannelsConfigFile {
        channel: channels.to_vec(),
    };
    let rendered =
        toml::to_string_pretty(&doc).map_err(|e| ChannelStoreError::Parse(e.to_string()))?;
    atomic_write(&local_dir.join("channels.toml"), rendered.as_bytes())
}

/// Atomically read-modify-write `local/channels.toml` under `CHANNEL_STORE_LOCK`.
pub fn update_channels<T, F>(local_dir: &Path, mutate: F) -> Result<T, ChannelStoreError>
where
    F: FnOnce(&mut Vec<ChannelConfig>) -> Result<T, ChannelStoreError>,
{
    let _guard = CHANNEL_STORE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut channels = load_channels(local_dir)?;
    let out = mutate(&mut channels)?;
    for cfg in &channels {
        cfg.validate().map_err(ChannelStoreError::Invalid)?;
    }
    let doc = ChannelsConfigFile { channel: channels };
    let rendered =
        toml::to_string_pretty(&doc).map_err(|e| ChannelStoreError::Parse(e.to_string()))?;
    atomic_write(&local_dir.join("channels.toml"), rendered.as_bytes())?;
    Ok(out)
}

/// Revision token for optimistic concurrency on `local/channels.toml`.
#[must_use]
pub fn channels_revision(local_dir: &Path) -> String {
    use sha2::{Digest, Sha256};
    let raw = fs::read(local_dir.join("channels.toml")).unwrap_or_default();
    let digest = Sha256::digest(&raw);
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Import the legacy `vault/channels.toml` shape once when local config is
/// absent: old telegram settings become a single `telegram` channel entry.
pub fn import_legacy_if_needed(
    vault_dir: &Path,
    local_dir: &Path,
) -> Result<bool, ChannelStoreError> {
    if local_dir.join("channels.toml").exists() {
        return Ok(false);
    }
    let legacy_path = vault_dir.join("channels.toml");
    if !legacy_path.exists() {
        return Ok(false);
    }
    let raw = fs::read_to_string(&legacy_path)?;
    let value: toml::Value = match toml::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Ok(false),
    };
    let mut imported: Vec<ChannelConfig> = Vec::new();
    if let Some(tg) = value.get("telegram").and_then(|v| v.as_table()) {
        let enabled = tg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
        let token = tg
            .get("bot_token_secret")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        let token_ref = if token.starts_with("secret://") {
            token
        } else {
            "secret://telegram-token".to_owned()
        };
        let mut cfg = default_channel("telegram", "telegram", "telegram");
        cfg.enabled = enabled;
        cfg.bot_token_secret = Some(token_ref);
        if cfg.validate().is_ok() {
            imported.push(cfg);
        }
    }
    if let Some(bridges) = value.get("bridge").and_then(|v| v.as_array()) {
        for (idx, item) in bridges.iter().enumerate() {
            let Some(table) = item.as_table() else {
                continue;
            };
            let name = table
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("bridge");
            let mut cfg = default_channel(&format!("bridge-{idx}"), name, "external_bridge");
            cfg.enabled = table
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            cfg.bridge_command = table
                .get("command")
                .and_then(|v| v.as_str())
                .map(str::to_owned);
            cfg.bridge_args = table
                .get("args")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            if cfg.validate().is_ok() {
                imported.push(cfg);
            }
        }
    }
    if imported.is_empty() {
        return Ok(false);
    }
    save_channels(local_dir, &imported)?;
    Ok(true)
}

#[must_use]
pub fn default_channel(uid: &str, name: &str, channel_type: &str) -> ChannelConfig {
    ChannelConfig {
        uid: uid.to_owned(),
        name: name.to_owned(),
        channel_type: channel_type.to_owned(),
        enabled: true,
        default_agent: "claude".to_owned(),
        require_mention: true,
        others_can_ask: false,
        wait_after_text_seconds: 1.5,
        wait_after_forward_seconds: 5.0,
        new_conversation_after_idle_hours: 24.0,
        directories: Vec::new(),
        direct_reply_style: String::new(),
        group_reply_style: String::new(),
        bot_token_secret: None,
        api_base_url: None,
        app_id: None,
        app_secret_ref: None,
        sdk_dir: None,
        bridge_command: None,
        bridge_args: Vec::new(),
        transcribe_provider: None,
        transcribe_model: None,
    }
}

// -- peers --------------------------------------------------------------------

pub fn load_peers(local_dir: &Path) -> Result<PeersDocument, ChannelStoreError> {
    let path = local_dir.join("channel-peers.json");
    if !path.exists() {
        return Ok(PeersDocument::default());
    }
    let raw = fs::read_to_string(&path)?;
    serde_json::from_str(&raw).map_err(|e| ChannelStoreError::Parse(e.to_string()))
}

pub fn save_peers(local_dir: &Path, doc: &PeersDocument) -> Result<(), ChannelStoreError> {
    let _guard = CHANNEL_STORE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    save_peers_unlocked(local_dir, doc)
}

fn save_peers_unlocked(local_dir: &Path, doc: &PeersDocument) -> Result<(), ChannelStoreError> {
    let encoded =
        serde_json::to_vec_pretty(doc).map_err(|e| ChannelStoreError::Parse(e.to_string()))?;
    atomic_write(&local_dir.join("channel-peers.json"), &encoded)
}

pub fn peers_for(local_dir: &Path, channel_uid: &str) -> Vec<ChannelPeerView> {
    load_peers(local_dir)
        .ok()
        .and_then(|doc| doc.peers.get(channel_uid).cloned())
        .unwrap_or_default()
}

pub fn add_or_update_peer(
    local_dir: &Path,
    channel_uid: &str,
    peer: ChannelPeerView,
) -> Result<(), ChannelStoreError> {
    let _guard = CHANNEL_STORE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut doc = load_peers(local_dir)?;
    let list = doc.peers.entry(channel_uid.to_owned()).or_default();
    if let Some(existing) = list
        .iter_mut()
        .find(|p| p.chat_id == peer.chat_id && p.sender_id == peer.sender_id)
    {
        existing.display_name = peer.display_name;
    } else {
        list.push(peer);
    }
    save_peers_unlocked(local_dir, &doc)
}

pub fn unpair_sender(
    local_dir: &Path,
    channel_uid: &str,
    sender_id: &str,
) -> Result<usize, ChannelStoreError> {
    let _guard = CHANNEL_STORE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut doc = load_peers(local_dir)?;
    let before = doc.peers.get(channel_uid).map_or(0, Vec::len);
    if let Some(list) = doc.peers.get_mut(channel_uid) {
        list.retain(|p| p.sender_id != sender_id);
    }
    let after = doc.peers.get(channel_uid).map_or(0, Vec::len);
    save_peers_unlocked(local_dir, &doc)?;
    Ok(before.saturating_sub(after))
}

pub fn remove_channel_peers(local_dir: &Path, channel_uid: &str) -> Result<(), ChannelStoreError> {
    let _guard = CHANNEL_STORE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut doc = load_peers(local_dir)?;
    doc.peers.remove(channel_uid);
    save_peers_unlocked(local_dir, &doc)
}

/// Earliest direct-chat owner peer (`chat_id == sender_id`) for a channel.
#[must_use]
pub fn owner_peer(peers: &[ChannelPeerView]) -> Option<&ChannelPeerView> {
    peers
        .iter()
        .filter(|p| p.chat_id == p.sender_id)
        .min_by_key(|p| p.paired_at)
}

#[must_use]
pub fn is_paired_sender(peers: &[ChannelPeerView], sender_id: &str) -> bool {
    peers
        .iter()
        .any(|p| p.chat_id == p.sender_id && p.sender_id == sender_id)
}

#[must_use]
pub fn group_is_known(peers: &[ChannelPeerView], chat_id: &str) -> bool {
    peers
        .iter()
        .any(|p| p.chat_id == chat_id && p.chat_id != p.sender_id)
}
