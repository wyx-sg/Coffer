//! Read-only scan of host-owned MCP server configs for non-destructive adoption.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;
use toml_edit::{DocumentMut, Item};

use crate::agent_manifest::{HostManifest, McpConfigKind};
use crate::mcp_config::{McpServerConfig, McpTransportConfig};

fn string_map(value: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(obj) = value.and_then(Value::as_object) {
        for (key, raw) in obj {
            if let Some(text) = raw.as_str() {
                out.insert(key.clone(), text.to_owned());
            }
        }
    }
    out
}

fn parse_json_entry(name: &str, entry: &Value) -> Option<McpServerConfig> {
    let obj = entry.as_object()?;
    if let Some(url) = obj
        .get("url")
        .or_else(|| obj.get("httpUrl"))
        .and_then(Value::as_str)
    {
        return Some(McpServerConfig {
            name: name.to_owned(),
            enabled: Some(true),
            transport: McpTransportConfig::Http {
                url: url.to_owned(),
                headers: string_map(obj.get("headers")),
                allow_insecure_http: false,
            },
        });
    }
    let (command, args) = match obj.get("command") {
        Some(Value::String(text)) => (
            text.clone(),
            obj.get("args")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        ),
        Some(Value::Array(items)) => {
            let mut iter = items.iter().filter_map(Value::as_str);
            let command = iter.next()?.to_owned();
            (command, iter.map(str::to_owned).collect())
        }
        _ => return None,
    };
    if command.trim().is_empty() {
        return None;
    }
    Some(McpServerConfig {
        name: name.to_owned(),
        enabled: Some(true),
        transport: McpTransportConfig::Stdio {
            command,
            args,
            env: string_map(obj.get("env").or_else(|| obj.get("environment"))),
        },
    })
}

fn scan_json(kind: McpConfigKind, raw: &str) -> Vec<McpServerConfig> {
    let Ok(root) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let parent = if kind == McpConfigKind::OpenCodeJson {
        root.get("mcp")
    } else {
        root.get("mcpServers")
    };
    let Some(map) = parent.and_then(Value::as_object) else {
        return Vec::new();
    };
    map.iter()
        .filter(|(name, _)| name.as_str() != "coffer")
        .filter_map(|(name, entry)| parse_json_entry(name, entry))
        .collect()
}

fn scan_codex_toml(raw: &str) -> Vec<McpServerConfig> {
    let Ok(doc) = raw.parse::<DocumentMut>() else {
        return Vec::new();
    };
    let Some(servers) = doc.get("mcp_servers").and_then(Item::as_table) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, item) in servers.iter() {
        if name == "coffer" {
            continue;
        }
        let Some(table) = item.as_table() else {
            continue;
        };
        let Some(command) = table.get("command").and_then(Item::as_str) else {
            continue;
        };
        let args = table
            .get("args")
            .and_then(Item::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let mut env = BTreeMap::new();
        if let Some(env_table) = table.get("env").and_then(Item::as_table) {
            for (key, value) in env_table.iter() {
                if let Some(text) = value.as_str() {
                    env.insert(key.to_owned(), text.to_owned());
                }
            }
        }
        out.push(McpServerConfig {
            name: name.to_owned(),
            enabled: Some(true),
            transport: McpTransportConfig::Stdio {
                command: command.to_owned(),
                args,
                env,
            },
        });
    }
    out
}

/// Scan one host's own MCP server entries (excluding Coffer's gateway entry).
#[must_use]
pub fn scan_host_mcp_servers(host: &HostManifest, user_home: &Path) -> Vec<McpServerConfig> {
    let Some((path, kind)) = host.mcp_config_path(user_home) else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    match kind {
        McpConfigKind::CodexToml => scan_codex_toml(&raw),
        _ => scan_json(kind, &raw),
    }
}
