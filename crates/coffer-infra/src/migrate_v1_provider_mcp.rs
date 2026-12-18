//! v1 → v2 converters for providers and MCP servers with secret reference rewriting.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use coffer_domain::SecretRef;
use serde_json::Value;

use crate::mcp_config::{McpServerConfig, McpTransportConfig, save_mcp_servers};
use crate::migrate_v1_reach::reach_enabled;
use crate::providers::{ProviderEntry, ProviderKind, save_providers};

pub type RefMap = BTreeMap<String, String>;

pub fn rewrite_ref(raw: &str, map: &RefMap) -> Option<String> {
    let trimmed = raw.trim();
    let without_scheme = trimmed.strip_prefix(SecretRef::SCHEME).unwrap_or(trimmed);
    let normalized = without_scheme.trim_start_matches('/');
    if let Some(new_name) = map.get(normalized) {
        return Some(format!("{}{new_name}", SecretRef::SCHEME));
    }
    if SecretRef::from_name(normalized).is_ok() {
        return Some(format!("{}{normalized}", SecretRef::SCHEME));
    }
    None
}

pub fn rewrite_required(raw: &str, map: &RefMap, context: &str) -> Result<String, String> {
    rewrite_ref(raw, map).ok_or_else(|| format!("unresolved secret reference in {context}: {raw}"))
}

pub fn json_str(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(found) = value.get(*key).and_then(Value::as_str)
            && !found.trim().is_empty()
        {
            return Some(found.trim().to_owned());
        }
    }
    None
}

pub fn json_bool(value: &Value, keys: &[&str]) -> Option<bool> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_bool))
}

pub fn json_f64(value: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|i| i as f64)))
    })
}

pub fn json_string_list(value: &Value, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for key in keys {
        if let Some(arr) = value.get(*key).and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    out.push(s.to_owned());
                } else if let Some(s) = item
                    .get("id")
                    .or_else(|| item.get("name"))
                    .and_then(Value::as_str)
                {
                    out.push(s.to_owned());
                }
            }
            if !out.is_empty() {
                break;
            }
        }
    }
    out
}

fn parse_protocol(raw: &str) -> Result<ProviderKind, String> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("anthropic") || lower.contains("claude") {
        Ok(ProviderKind::Anthropic)
    } else if lower.contains("gemini") || lower.contains("google") {
        Ok(ProviderKind::Gemini)
    } else if lower.contains("openai") || lower.contains("open_ai") {
        Ok(ProviderKind::Openai)
    } else {
        Err(format!("unsupported v1 provider protocol: {raw}"))
    }
}

fn parse_windows(config: &Value) -> BTreeMap<String, u64> {
    let mut windows = BTreeMap::new();
    for key in ["tier_models", "model_windows"] {
        let Some(map) = config.get(key).and_then(Value::as_object) else {
            continue;
        };
        for (model, raw) in map {
            let window = raw.as_u64().or_else(|| {
                raw.get("window")
                    .or_else(|| raw.get("context_window"))
                    .or_else(|| raw.get("window_tokens"))
                    .and_then(Value::as_u64)
            });
            if let Some(value) = window {
                windows.insert(model.clone(), value);
            }
        }
    }
    windows
}

fn parse_models_and_windows(config: &Value) -> (Vec<String>, BTreeMap<String, u64>) {
    let mut windows = parse_windows(config);
    let mut models = Vec::new();
    if let Some(arr) = config.get("models").and_then(Value::as_array) {
        for item in arr {
            if let Some(text) = item.as_str() {
                models.push(text.to_owned());
                continue;
            }
            let Some(id) = json_str(item, &["id", "name", "model", "slug"]) else {
                continue;
            };
            if let Some(window) = item
                .get("context_window")
                .or_else(|| item.get("context_length"))
                .or_else(|| item.get("window"))
                .and_then(Value::as_u64)
            {
                windows.insert(id.clone(), window);
            }
            models.push(id);
        }
    }
    (models, windows)
}

pub fn convert_providers(
    source: &Path,
    target_vault: &Path,
    map: &RefMap,
    reach: Option<&Value>,
) -> Result<(usize, Vec<String>), String> {
    let dir = source.join("vault/resources/provider");
    if !dir.exists() {
        return Ok((0, Vec::new()));
    }
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| format!("read provider dir: {e}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    for path in files {
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let value: Value =
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("provider");
        let name = json_str(&value, &["name"]).unwrap_or_else(|| stem.to_owned());
        let config = value.get("config").unwrap_or(&value);
        let protocol = json_str(config, &["protocol", "kind", "type"])
            .or_else(|| json_str(&value, &["protocol", "kind", "type"]))
            .unwrap_or_else(|| "openai".to_owned());
        let kind = parse_protocol(&protocol)?;
        let base_url = json_str(config, &["base_url", "baseUrl", "url"]).unwrap_or_default();
        if base_url.is_empty() {
            skipped.push(format!("provider/{stem}: missing base_url"));
            continue;
        }
        let raw_secret = json_str(config, &["secret_ref", "secret", "api_key_ref"])
            .ok_or_else(|| format!("provider {name}: missing secret_ref"))?;
        let secret = rewrite_required(&raw_secret, map, &format!("provider {name}"))?;
        let enabled = reach
            .and_then(|r| reach_enabled(r, &name))
            .or_else(|| json_bool(&value, &["enabled"]))
            .unwrap_or(true);
        let (models, model_windows) = parse_models_and_windows(config);
        entries.push(ProviderEntry {
            name,
            kind,
            base_url,
            secret,
            enabled: Some(enabled),
            models,
            model_windows,
        });
    }
    save_providers(target_vault, &entries).map_err(|e| e.to_string())?;
    Ok((entries.len(), skipped))
}

fn expand_home(raw: &str) -> String {
    let Ok(home) = std::env::var("HOME") else {
        return raw.to_owned();
    };
    raw.replace("${HOME}", &home).replace("$HOME", &home)
}

fn parse_transport_node(
    name: &str,
    transport: &Value,
    kind: &str,
    map: &RefMap,
) -> Result<Option<McpTransportConfig>, String> {
    if kind == "stdio" || kind == "local" {
        let command = expand_home(&json_str(transport, &["command"]).unwrap_or_default());
        if command.is_empty() {
            return Err(format!("mcp server {name}: missing command"));
        }
        let args = transport
            .get("args")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(expand_home)
                    .collect()
            })
            .unwrap_or_default();
        let mut env: BTreeMap<String, String> = transport
            .get("env")
            .and_then(Value::as_object)
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), expand_home(s))))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(refs) = transport.get("secret_refs").and_then(Value::as_object) {
            for (env_key, raw) in refs {
                let rewritten = rewrite_required(
                    raw.as_str().unwrap_or_default(),
                    map,
                    &format!("mcp server {name}"),
                )?;
                env.insert(env_key.clone(), rewritten);
            }
        }
        Ok(Some(McpTransportConfig::Stdio { command, args, env }))
    } else if matches!(kind, "http" | "sse" | "streamable_http" | "streamable-http") {
        let url = expand_home(&json_str(transport, &["url", "endpoint"]).unwrap_or_default());
        if url.is_empty() {
            return Err(format!("mcp server {name}: missing url"));
        }
        let mut headers: BTreeMap<String, String> = transport
            .get("headers")
            .and_then(Value::as_object)
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), expand_home(s))))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(refs) = transport.get("secret_refs").and_then(Value::as_object) {
            for (header_key, raw) in refs {
                let rewritten = rewrite_required(
                    raw.as_str().unwrap_or_default(),
                    map,
                    &format!("mcp server {name}"),
                )?;
                headers.insert(header_key.clone(), rewritten);
            }
        }
        Ok(Some(McpTransportConfig::Http { url, headers }))
    } else {
        Ok(None)
    }
}

pub fn convert_mcp(
    source: &Path,
    target_vault: &Path,
    map: &RefMap,
    reach: Option<&Value>,
) -> Result<(usize, usize, Vec<String>), String> {
    let dir = source.join("vault/resources/mcp_server");
    if !dir.exists() {
        return Ok((0, 0, Vec::new()));
    }
    let pref_dir = source.join("vault/state/mcp-preferences");
    let mut servers = Vec::new();
    let mut exported_http_tools = 0usize;
    let mut skipped = Vec::new();
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| format!("read mcp dir: {e}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    for path in files {
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let value: Value =
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("server");
        let name = json_str(&value, &["name"]).unwrap_or_else(|| stem.to_owned());
        let config = value.get("config").unwrap_or(&value);
        let node = config
            .get("transport")
            .or_else(|| value.get("transport"))
            .unwrap_or(config);
        let kind = json_str(node, &["type", "transport", "kind"])
            .or_else(|| json_str(&value, &["transport_type"]))
            .unwrap_or_else(|| {
                if node.get("command").is_some() {
                    "stdio".to_owned()
                } else {
                    "http".to_owned()
                }
            })
            .to_ascii_lowercase();
        let pref_enabled = fs::read_to_string(pref_dir.join(format!("{stem}.json")))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| json_bool(&v, &["enabled"]));
        let enabled = reach
            .and_then(|r| reach_enabled(r, &name))
            .or(pref_enabled)
            .or_else(|| json_bool(&value, &["enabled"]))
            .unwrap_or(true);
        if kind == "http_api" {
            if crate::migrate_v1_http_api::convert_http_api(
                &name,
                &value,
                map,
                target_vault,
                enabled,
            )? {
                exported_http_tools += 1;
            } else {
                skipped.push(format!("mcp/{stem}: http_api conversion skipped"));
            }
            continue;
        }
        let Some(transport) = parse_transport_node(&name, node, &kind, map)? else {
            skipped.push(format!(
                "mcp/{stem}: unsupported transport type `{kind}` (not migrated)"
            ));
            continue;
        };
        let disabled = value
            .get("disabled_tools")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        if disabled > 0 {
            skipped.push(format!(
                "mcp/{stem}: {disabled} disabled_tools entries not representable"
            ));
        }
        servers.push(McpServerConfig {
            name,
            enabled: Some(enabled),
            transport,
        });
    }
    save_mcp_servers(target_vault, &servers).map_err(|e| e.to_string())?;
    Ok((servers.len(), exported_http_tools, skipped))
}
