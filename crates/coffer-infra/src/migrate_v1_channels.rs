//! v1 → v2 converters for channels, peers and declarative HTTP tools.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use coffer_domain::SecretRef;
use coffer_ipc::channel::{ChannelConfig, ChannelPeerView};
use serde_json::Value;

use crate::channel_store::{PeersDocument, default_channel, save_channels, save_peers};
use crate::migrate_v1_provider_mcp::{
    RefMap, json_bool, json_f64, json_str, json_string_list, rewrite_required,
};

fn infer_channel_type(uid: &str, name: &str, explicit: Option<String>) -> String {
    if let Some(raw) = explicit {
        let lower = raw.to_ascii_lowercase();
        if lower.contains("telegram") {
            return "telegram".to_owned();
        }
        if lower.contains("seatalk") {
            return "seatalk".to_owned();
        }
        if lower.contains("bridge") || lower.contains("external") {
            return "external_bridge".to_owned();
        }
        if !raw.trim().is_empty() {
            return raw.trim().to_owned();
        }
    }
    let hay = format!("{uid} {name}").to_ascii_lowercase();
    if hay.contains("telegram") {
        "telegram".to_owned()
    } else if hay.contains("bridge") {
        "external_bridge".to_owned()
    } else {
        "seatalk".to_owned()
    }
}

fn apply_channel_fields(
    uid: &str,
    value: &Value,
    cfg: &mut ChannelConfig,
    map: &RefMap,
) -> Result<(), String> {
    cfg.enabled = json_bool(value, &["enabled"]).unwrap_or(true);
    if let Some(agent) = json_str(value, &["default_agent"]) {
        cfg.default_agent = agent;
    }
    if let Some(v) = json_bool(value, &["require_mention"]) {
        cfg.require_mention = v;
    }
    if let Some(v) = json_bool(value, &["others_can_ask"]) {
        cfg.others_can_ask = v;
    }
    if let Some(v) = json_f64(value, &["wait_after_text_seconds", "wait_after_text"]) {
        cfg.wait_after_text_seconds = v;
    }
    if let Some(v) = json_f64(value, &["wait_after_forward_seconds", "wait_after_forward"]) {
        cfg.wait_after_forward_seconds = v;
    }
    if let Some(v) = json_f64(value, &["new_conversation_after_idle_hours", "idle_hours"]) {
        cfg.new_conversation_after_idle_hours = v;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    cfg.directories = json_string_list(value, &["directories", "dirs"])
        .into_iter()
        .map(|raw| raw.replace("${HOME}", &home).replace("$HOME", &home))
        .collect();
    cfg.direct_reply_style = json_str(value, &["direct_reply_style"]).unwrap_or_default();
    cfg.group_reply_style = json_str(value, &["group_reply_style"]).unwrap_or_default();
    cfg.api_base_url = json_str(value, &["api_base_url"]);
    cfg.app_id = json_str(value, &["app_id"]);
    cfg.sdk_dir = json_str(value, &["sdk_dir"]);
    cfg.bridge_command = json_str(value, &["bridge_command", "command"]);
    cfg.bridge_args = json_string_list(value, &["bridge_args", "args"]);
    cfg.transcribe_provider = json_str(value, &["transcribe_provider"]);
    cfg.transcribe_model = json_str(value, &["transcribe_model"]);
    if let Some(raw) = json_str(value, &["app_secret_ref", "app_secret"]) {
        cfg.app_secret_ref = Some(rewrite_required(
            &raw,
            map,
            &format!("channel {uid} app_secret_ref"),
        )?);
    }
    if let Some(raw) = json_str(value, &["bot_token_secret", "bot_token_ref"]) {
        cfg.bot_token_secret = Some(rewrite_required(
            &raw,
            map,
            &format!("channel {uid} bot_token_secret"),
        )?);
    }
    Ok(())
}

pub fn convert_channels(
    source: &Path,
    target_local: &Path,
    map: &RefMap,
) -> Result<(usize, usize), String> {
    let dir = source.join("local/resources/channel");
    let mut channels: Vec<ChannelConfig> = Vec::new();
    if dir.exists() {
        let mut files: Vec<_> = fs::read_dir(&dir)
            .map_err(|e| format!("read channel dir: {e}"))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        files.sort();
        for path in files {
            let raw =
                fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let value: Value =
                serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("channel");
            let uid = json_str(&value, &["uid", "id"]).unwrap_or_else(|| stem.to_owned());
            let name = json_str(&value, &["name"]).unwrap_or_else(|| uid.clone());
            let config = value.get("config").unwrap_or(&value);
            let channel_type = infer_channel_type(
                &uid,
                &name,
                json_str(config, &["channel_type", "type", "provider"]),
            );
            let mut cfg = default_channel(&uid, &name, &channel_type);
            apply_channel_fields(&uid, config, &mut cfg, map)?;
            cfg.validate()
                .map_err(|e| format!("channel {uid} invalid after migration: {e}"))?;
            channels.push(cfg);
        }
    }
    save_channels(target_local, &channels).map_err(|e| e.to_string())?;
    let peers = convert_peers(source, target_local)?;
    Ok((channels.len(), peers))
}

fn parse_peer_list(value: &Value) -> Vec<ChannelPeerView> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let chat_id = json_str(item, &["chat_id", "chat"])?;
                    let sender_id = json_str(item, &["sender_id", "sender", "user_id"])?;
                    let display_name =
                        json_str(item, &["display_name", "name"]).unwrap_or_default();
                    let paired_at = item
                        .get("paired_at")
                        .and_then(|v| {
                            v.as_i64()
                                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                        })
                        .unwrap_or(0);
                    Some(ChannelPeerView {
                        chat_id,
                        sender_id,
                        display_name,
                        paired_at,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn convert_peers(source: &Path, target_local: &Path) -> Result<usize, String> {
    let path = source.join("local/channel-peers.json");
    if !path.exists() {
        return Ok(0);
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("read channel peers: {e}"))?;
    let value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse channel peers: {e}"))?;
    let mut doc = PeersDocument::default();
    let mut total = 0usize;
    if let Some(peers) = value.get("peers").and_then(Value::as_object) {
        for (uid, list) in peers {
            let parsed = parse_peer_list(list);
            total += parsed.len();
            doc.peers.insert(uid.clone(), parsed);
        }
    } else if let Some(map) = value.as_object() {
        for (uid, entry) in map {
            let list = entry.get("peers").unwrap_or(entry);
            let parsed = parse_peer_list(list);
            total += parsed.len();
            doc.peers.insert(uid.clone(), parsed);
        }
    } else if value.is_array() {
        let mut by_uid: HashMap<String, Vec<ChannelPeerView>> = HashMap::new();
        for item in value.as_array().into_iter().flatten() {
            let Some(uid) = json_str(item, &["channel_uid", "channel", "uid"]) else {
                continue;
            };
            let parsed = parse_peer_list(&Value::Array(vec![item.clone()]));
            total += parsed.len();
            by_uid.entry(uid).or_default().extend(parsed);
        }
        for (uid, list) in by_uid {
            doc.peers.insert(uid, list);
        }
    }
    save_peers(target_local, &doc).map_err(|e| e.to_string())?;
    Ok(total)
}

pub fn copy_http_tools(
    source_vault: &Path,
    target_vault: &Path,
    map: &RefMap,
) -> Result<usize, String> {
    let dir = source_vault.join("http-tools");
    if !dir.exists() {
        return Ok(0);
    }
    let out_dir = target_vault.join("http-tools");
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let mut pairs: Vec<(&String, &String)> = map.iter().collect();
    pairs.sort_by_key(|b| std::cmp::Reverse(b.0.len()));
    let mut count = 0usize;
    for entry in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name();
        let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let mut rewritten = raw;
        for (old_ref, new_name) in &pairs {
            let from = format!("{}{old_ref}", SecretRef::SCHEME);
            let to = format!("{}{new_name}", SecretRef::SCHEME);
            rewritten = rewritten.replace(&from, &to);
        }
        if path.extension().and_then(|s| s.to_str()) == Some("toml") {
            toml::from_str::<toml::Value>(&rewritten)
                .map_err(|e| format!("invalid http tool TOML {}: {e}", path.display()))?;
        }
        fs::write(out_dir.join(&name), rewritten).map_err(|e| e.to_string())?;
        count += 1;
    }
    Ok(count)
}
