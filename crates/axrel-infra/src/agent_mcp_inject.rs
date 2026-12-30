//! Non-invasive MCP gateway entry injection/removal for supported hosts.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use toml_edit::{Array, DocumentMut, Item, Table, value};

use crate::agent_config_io::{ConfigFileStore, Priors};
use crate::agent_manifest::default_axrel_bin;
use crate::agent_manifest::{HostManifest, McpConfigKind};

#[derive(Debug, Clone)]
pub struct McpInjectOutcome {
    pub host_id: String,
    pub path: Option<String>,
    pub status: String,
    pub changed: bool,
    pub hint: Option<String>,
}

fn command_args(axrel_bin: &str, host_id: &str) -> (String, Vec<String>) {
    (
        axrel_bin.to_owned(),
        vec![
            "mcp-shim".to_owned(),
            "--agent".to_owned(),
            host_id.to_owned(),
        ],
    )
}

fn json_entry(kind: McpConfigKind, axrel_bin: &str, host_id: &str) -> Value {
    let (command, args) = command_args(axrel_bin, host_id);
    match kind {
        McpConfigKind::AntigravityJson => json!({
            "command": command,
            "args": args,
            "timeoutSeconds": 86400,
        }),
        _ => json!({
            "command": command,
            "args": args,
        }),
    }
}

fn parse_json_object(content: &str) -> Result<serde_json::Map<String, Value>, String> {
    if content.trim().is_empty() {
        return Ok(serde_json::Map::new());
    }
    let value: Value = serde_json::from_str(content).map_err(|e| e.to_string())?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err("root config must be a JSON object".to_owned()),
    }
}

fn render_json(map: &serde_json::Map<String, Value>) -> Result<String, String> {
    let mut text =
        serde_json::to_string_pretty(&Value::Object(map.clone())).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

fn inject_json_mcp(
    content: &str,
    kind: McpConfigKind,
    axrel_bin: &str,
    host_id: &str,
    remove: bool,
) -> Result<(String, bool), String> {
    let mut root = parse_json_object(content)?;
    let expected = json_entry(kind, axrel_bin, host_id);
    let opencode_entry = json!({
        "type": "local",
        "command": [axrel_bin, "mcp-shim", "--agent", host_id],
        "enabled": true,
        "environment": {},
    });
    let changed;
    match kind {
        McpConfigKind::OpenCodeJson => {
            let parent_key = "mcp";
            let entry_key = "axrel";
            let entry = opencode_entry.clone();
            let mut parent = match root.remove(parent_key) {
                Some(Value::Object(map)) => map,
                _ => serde_json::Map::new(),
            };
            let before = parent.get(entry_key).cloned();
            if remove {
                parent.remove(entry_key);
                if parent.is_empty() {
                    changed = before.is_some();
                } else {
                    root.insert(parent_key.to_owned(), Value::Object(parent));
                    changed = before.is_some();
                }
            } else {
                parent.insert(entry_key.to_owned(), entry);
                root.insert(parent_key.to_owned(), Value::Object(parent));
                changed = before.as_ref() != Some(&opencode_entry);
            }
        }
        _ => {
            let parent_key = "mcpServers";
            let mut parent = match root.remove(parent_key) {
                Some(Value::Object(map)) => map,
                _ => serde_json::Map::new(),
            };
            let before = parent.get("axrel").cloned();
            if remove {
                parent.remove("axrel");
                changed = before.is_some();
                if !parent.is_empty() {
                    root.insert(parent_key.to_owned(), Value::Object(parent));
                }
            } else {
                parent.insert("axrel".to_owned(), expected.clone());
                root.insert(parent_key.to_owned(), Value::Object(parent));
                changed = before.as_ref() != Some(&expected);
            }
        }
    }
    let rendered = render_json(&root)?;
    Ok((rendered, changed))
}

fn inject_codex_toml(
    content: &str,
    axrel_bin: &str,
    host_id: &str,
    remove: bool,
) -> Result<(String, bool), String> {
    let mut doc = if content.trim().is_empty() {
        DocumentMut::new()
    } else {
        content.parse::<DocumentMut>().map_err(|e| e.to_string())?
    };
    let changed;
    if remove {
        let mut had = false;
        let mut empty = false;
        if let Some(servers) = doc.get_mut("mcp_servers").and_then(Item::as_table_mut) {
            had = servers.remove("axrel").is_some();
            empty = servers.is_empty();
        }
        if empty {
            doc.remove("mcp_servers");
        }
        changed = had;
    } else {
        if !doc.get("mcp_servers").is_some_and(Item::is_table) {
            let mut table = Table::new();
            table.set_implicit(false);
            doc.as_table_mut().insert("mcp_servers", Item::Table(table));
        }
        let mut axrel = Table::new();
        let (command, args_vec) = command_args(axrel_bin, host_id);
        axrel.insert("command", value(command.as_str()));
        let mut args = Array::new();
        for arg in &args_vec {
            args.push(arg.as_str());
        }
        axrel.insert("args", Item::Value(toml_edit::Value::Array(args)));
        let mut env_vars = Array::new();
        for key in [
            "AXREL_TOOL_SESSION",
            "AXREL_CHANNEL_TURN_TOKEN",
            "AXREL_AGENT_SOCK",
            "AXREL_TRACE_ID",
        ] {
            env_vars.push(key);
        }
        env_vars.set_trailing_comma(false);
        axrel.insert("env_vars", Item::Value(toml_edit::Value::Array(env_vars)));
        axrel.insert("tool_timeout_sec", value(86400));
        if let Some(servers) = doc.get_mut("mcp_servers").and_then(Item::as_table_mut) {
            changed = servers.get("axrel").is_none();
            servers.insert("axrel", Item::Table(axrel));
        } else {
            return Err("failed to arrange [mcp_servers] table".to_owned());
        }
    }
    let rendered = doc.to_string();
    let diff = rendered != content;
    Ok((rendered, changed || (remove && diff)))
}

#[must_use]
pub fn expected_json_entry_matches(
    kind: McpConfigKind,
    existing: &Value,
    axrel_bin: &str,
    host_id: &str,
) -> bool {
    match kind {
        McpConfigKind::OpenCodeJson => {
            existing
                == &json!({
                    "type": "local",
                    "command": [axrel_bin, "mcp-shim", "--agent", host_id],
                    "enabled": true,
                    "environment": {},
                })
        }
        _ => existing == &json_entry(kind, axrel_bin, host_id),
    }
}

pub fn inspect_mcp_config(
    host: &HostManifest,
    user_home: &Path,
    axrel_bin: &str,
) -> (String, Option<String>) {
    let Some((path, kind)) = host.mcp_config_path(user_home) else {
        return ("unsupported".to_owned(), None);
    };
    let path_text = path.display().to_string();
    let Ok(content) = fs::read_to_string(&path) else {
        return ("missing".to_owned(), Some(path_text));
    };
    match kind {
        McpConfigKind::CodexToml => {
            let Ok(doc) = content.parse::<DocumentMut>() else {
                return ("stale".to_owned(), Some(path_text));
            };
            let Some(table) = doc
                .get("mcp_servers")
                .and_then(Item::as_table)
                .and_then(|s| s.get("axrel"))
                .and_then(Item::as_table)
            else {
                return ("missing".to_owned(), Some(path_text));
            };
            let command_ok = table.get("command").and_then(Item::as_str) == Some(axrel_bin);
            let args_ok = table
                .get("args")
                .and_then(Item::as_array)
                .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("mcp-shim")));
            if command_ok && args_ok {
                ("synced".to_owned(), Some(path_text))
            } else {
                ("stale".to_owned(), Some(path_text))
            }
        }
        _ => {
            let Ok(root) = parse_json_object(&content) else {
                return ("stale".to_owned(), Some(path_text));
            };
            let entry = if kind == McpConfigKind::OpenCodeJson {
                root.get("mcp").and_then(|v| v.get("axrel")).cloned()
            } else {
                root.get("mcpServers").and_then(|v| v.get("axrel")).cloned()
            };
            match entry {
                None => ("missing".to_owned(), Some(path_text)),
                Some(value) if expected_json_entry_matches(kind, &value, axrel_bin, host.id) => {
                    ("synced".to_owned(), Some(path_text))
                }
                Some(_) => ("stale".to_owned(), Some(path_text)),
            }
        }
    }
}

pub fn sync_host_mcp(
    host: &HostManifest,
    user_home: &Path,
    axrel_bin: &str,
    store: &ConfigFileStore,
    dry_run: bool,
) -> Result<McpInjectOutcome, String> {
    let Some((path, kind)) = host.mcp_config_path(user_home) else {
        return Ok(McpInjectOutcome {
            host_id: host.id.to_owned(),
            path: None,
            status: "unsupported".to_owned(),
            changed: false,
            hint: None,
        });
    };
    let hint = if kind == McpConfigKind::OpenCodeJson {
        let (_, jsonc_hint) = crate::agent_manifest::opencode_target_path(user_home);
        jsonc_hint.then(|| {
            "opencode.jsonc exists and was not modified; Axrel wrote opencode.json".to_owned()
        })
    } else {
        None
    };
    let snapshot = store.read(&path).map_err(|e| e.to_string())?;
    let (rendered, changed) = match kind {
        McpConfigKind::CodexToml => {
            inject_codex_toml(&snapshot.content, axrel_bin, host.id, false)?
        }
        _ => inject_json_mcp(&snapshot.content, kind, axrel_bin, host.id, false)?,
    };
    let mut priors = Priors::default();
    let wrote = if changed && !dry_run {
        store
            .write_if_changed(&snapshot, &rendered, &mut priors)
            .map_err(|e| e.to_string())?
    } else {
        false
    };
    Ok(McpInjectOutcome {
        host_id: host.id.to_owned(),
        path: Some(path.display().to_string()),
        status: "synced".to_owned(),
        changed: wrote || (dry_run && changed),
        hint,
    })
}

pub fn remove_host_mcp(
    host: &HostManifest,
    user_home: &Path,
    axrel_bin: &str,
    store: &ConfigFileStore,
) -> Result<(Option<String>, bool), String> {
    let Some((path, kind)) = host.mcp_config_path(user_home) else {
        return Ok((None, false));
    };
    let snapshot = store.read(&path).map_err(|e| e.to_string())?;
    if !snapshot.existed {
        return Ok((None, false));
    }
    let (rendered, changed) = match kind {
        McpConfigKind::CodexToml => inject_codex_toml(&snapshot.content, axrel_bin, host.id, true)?,
        _ => inject_json_mcp(&snapshot.content, kind, axrel_bin, host.id, true)?,
    };
    if changed {
        let mut priors = Priors::default();
        store
            .write_if_changed(&snapshot, &rendered, &mut priors)
            .map_err(|e| e.to_string())?;
    }
    Ok((Some(path.display().to_string()), changed))
}

#[must_use]
pub fn default_bin_for_mcp() -> String {
    default_axrel_bin()
}

#[cfg(test)]
#[path = "agent_mcp_inject_tests.rs"]
mod tests;
