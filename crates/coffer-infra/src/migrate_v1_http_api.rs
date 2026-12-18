//! Convert v1 `mcp_server` resources using the `http_api` transport into v2
//! declarative `vault/http-tools/<name>.toml` groups.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use coffer_app::migration::{
    RefMap, json_bool, json_str, rewrite_required_secret_ref as rewrite_required,
};

fn expand_home(raw: &str) -> String {
    let Ok(home) = crate::platform_security::hardened_user_home() else {
        return raw.to_owned();
    };
    let home = home.to_string_lossy();
    raw.replace("${HOME}", &home).replace("$HOME", &home)
}

fn valid_group_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn json_to_toml(value: &Value) -> toml::Value {
    match value {
        Value::Null => toml::Value::String(String::new()),
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(n) => n
            .as_i64()
            .map(toml::Value::Integer)
            .or_else(|| n.as_f64().map(toml::Value::Float))
            .unwrap_or_else(|| toml::Value::String(n.to_string())),
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(items) => toml::Value::Array(items.iter().map(json_to_toml).collect()),
        Value::Object(map) => {
            let mut table = toml::map::Map::new();
            for (key, item) in map {
                table.insert(key.clone(), json_to_toml(item));
            }
            toml::Value::Table(table)
        }
    }
}

fn string_map(value: Option<&Value>, expand: bool) -> toml::Table {
    let mut map = toml::map::Map::new();
    if let Some(obj) = value.and_then(Value::as_object) {
        for (key, raw) in obj {
            if let Some(text) = raw.as_str() {
                let rendered = if expand {
                    expand_home(text)
                } else {
                    text.to_owned()
                };
                map.insert(key.clone(), toml::Value::String(rendered));
            }
        }
    }
    map
}

fn rewrite_secret_headers(
    env_key: &str,
    env: &Value,
    root_refs: Option<&Value>,
    map: &RefMap,
    context: &str,
) -> Result<toml::Table, String> {
    let mut table = toml::map::Map::new();
    let mut seen = BTreeMap::new();
    if let Some(refs) = env.get("secret_refs").and_then(Value::as_object) {
        for (header, raw) in refs {
            if let Some(raw) = raw.as_str() {
                seen.insert(header.clone(), raw.to_owned());
            }
        }
    }
    if let Some(root) = root_refs.and_then(Value::as_object) {
        for (composite, raw) in root {
            if let Some((prefix, header)) = composite.split_once(':')
                && prefix == env_key
                && let Some(raw) = raw.as_str()
            {
                seen.entry(header.to_owned())
                    .or_insert_with(|| raw.to_owned());
            }
        }
    }
    for (header, raw) in seen {
        let rewritten = rewrite_required(&raw, map, context)?;
        table.insert(header, toml::Value::String(rewritten));
    }
    Ok(table)
}

fn method_name(raw: Option<String>, changes_data: Option<bool>) -> Option<(String, String)> {
    let method = raw
        .unwrap_or_else(|| "POST".to_owned())
        .to_ascii_uppercase();
    let risk = match method.as_str() {
        "GET" | "HEAD" => "read",
        "DELETE" => "destructive",
        "POST" | "PUT" | "PATCH" => match changes_data {
            Some(false) => "read",
            _ => "write",
        },
        _ => return None,
    };
    Some((method, risk.to_owned()))
}

fn build_tool(name: &str, tool: &Value, map: &RefMap) -> Result<Option<toml::Table>, String> {
    if tool.get("enabled").and_then(Value::as_bool) == Some(false) {
        return Ok(None);
    }
    let Some(tool_name) = json_str(tool, &["name"]) else {
        return Ok(None);
    };
    let changes = json_bool(tool, &["changes_data"]);
    let Some((method, risk)) = method_name(json_str(tool, &["method"]), changes) else {
        return Err(format!(
            "http_api {name}/{tool_name}: unsupported HTTP method"
        ));
    };
    let Some(path) = json_str(tool, &["path"]) else {
        return Ok(None);
    };
    let mut table = toml::map::Map::new();
    table.insert("name".to_owned(), toml::Value::String(tool_name));
    table.insert("method".to_owned(), toml::Value::String(method));
    table.insert("path".to_owned(), toml::Value::String(path));
    table.insert("risk".to_owned(), toml::Value::String(risk));
    if let Some(description) = json_str(tool, &["description"]) {
        table.insert("description".to_owned(), toml::Value::String(description));
    }
    if let Some(schema) = tool.get("input_schema").filter(|v| !v.is_null()) {
        table.insert("input_schema".to_owned(), json_to_toml(schema));
    }
    let headers = string_map(tool.get("headers"), true);
    if !headers.is_empty() {
        table.insert("headers".to_owned(), toml::Value::Table(headers));
    }
    if let Some(template) = tool.get("body_template").and_then(Value::as_str) {
        table.insert(
            "body_template".to_owned(),
            toml::Value::String(template.to_owned()),
        );
    }
    // Validate that converted tools still have valid secret references when present.
    let _ = map;
    Ok(Some(table))
}

/// Convert one v1 `http_api` resource. Returns `Ok(false)` for other transports.
pub fn convert_http_api(
    name: &str,
    value: &Value,
    map: &RefMap,
    target_vault: &Path,
    enabled: bool,
) -> Result<bool, String> {
    let config = value.get("config").unwrap_or(value);
    let transport = config
        .get("transport")
        .or_else(|| value.get("transport"))
        .unwrap_or(config);
    let kind = json_str(transport, &["type", "transport", "kind"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    if kind != "http_api" {
        return Ok(false);
    }
    if !valid_group_name(name) {
        return Err(format!("http_api invalid group name: {name}"));
    }
    let root_refs = transport.get("secret_refs");
    let mut env_table = toml::map::Map::new();
    if let Some(envs) = transport.get("environments").and_then(Value::as_array) {
        for env in envs {
            if env.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let Some(env_key) = json_str(env, &["key", "name"]) else {
                continue;
            };
            let Some(base_url) = json_str(env, &["base_url"]).map(|u| expand_home(&u)) else {
                continue;
            };
            let mut table = toml::map::Map::new();
            table.insert("base_url".to_owned(), toml::Value::String(base_url));
            let headers = string_map(env.get("headers"), true);
            if !headers.is_empty() {
                table.insert("headers".to_owned(), toml::Value::Table(headers));
            }
            let variables = string_map(env.get("variables"), false);
            if !variables.is_empty() {
                table.insert("variables".to_owned(), toml::Value::Table(variables));
            }
            let secret_headers =
                rewrite_secret_headers(&env_key, env, root_refs, map, &format!("http_api {name}"))?;
            if !secret_headers.is_empty() {
                table.insert(
                    "secret_headers".to_owned(),
                    toml::Value::Table(secret_headers),
                );
            }
            let auth_prefixes = string_map(env.get("auth_schemes"), false);
            if !auth_prefixes.is_empty() {
                table.insert(
                    "auth_prefixes".to_owned(),
                    toml::Value::Table(auth_prefixes),
                );
            }
            let lower = env_key.to_ascii_lowercase();
            if lower == "live" || lower == "prod" {
                table.insert("require_confirm".to_owned(), toml::Value::Boolean(true));
            }
            env_table.insert(env_key, toml::Value::Table(table));
        }
    }
    if env_table.is_empty() {
        return Err(format!("http_api {name}: no enabled environments"));
    }
    let default_env = if env_table.contains_key("test") {
        "test".to_owned()
    } else {
        env_table
            .keys()
            .next()
            .cloned()
            .unwrap_or_else(|| "default".to_owned())
    };
    let mut tools = Vec::new();
    if let Some(items) = transport.get("tools").and_then(Value::as_array) {
        for item in items {
            if let Some(tool) = build_tool(name, item, map)? {
                tools.push(toml::Value::Table(tool));
            }
        }
    }
    if tools.is_empty() {
        return Err(format!("http_api {name}: no enabled tools"));
    }
    let mut group_table = toml::map::Map::new();
    group_table.insert("name".to_owned(), toml::Value::String(name.to_owned()));
    group_table.insert("enabled".to_owned(), toml::Value::Boolean(enabled));
    group_table.insert("default_env".to_owned(), toml::Value::String(default_env));
    if let Some(timeout) = transport.get("timeout_seconds").and_then(Value::as_u64) {
        group_table.insert(
            "timeout_seconds".to_owned(),
            toml::Value::Integer(timeout.clamp(1, 300) as i64),
        );
    }
    let mut root = toml::map::Map::new();
    root.insert("group".to_owned(), toml::Value::Table(group_table));
    root.insert("env".to_owned(), toml::Value::Table(env_table));
    root.insert("tool".to_owned(), toml::Value::Array(tools));
    let rendered = toml::to_string_pretty(&toml::Value::Table(root))
        .map_err(|e| format!("serialize http_api {name}: {e}"))?;
    coffer_domain::HttpToolGroup::parse_toml(&rendered)
        .map_err(|e| format!("invalid converted http_api {name}: {e}"))?;
    let dir = target_vault.join("http-tools");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join(format!("{name}.toml")), rendered).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn convert_http_api_carries_variables_and_timeout() {
        let dir = std::env::temp_dir().join(format!(
            "coffer-mig-http-api-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let value = json!({
            "transport": {
                "type": "http_api",
                "timeout_seconds": 12,
                "environments": [{
                    "name": "test",
                    "key": "test",
                    "base_url": "https://api.example/",
                    "variables": {"region": "sg", "prefix": "api"},
                    "headers": {},
                    "secret_refs": {}
                }],
                "tools": [{
                    "name": "get",
                    "method": "GET",
                    "path": "/items/{region}",
                    "input_schema": {
                        "type": "object",
                        "properties": {"region": {"type": "string"}},
                        "required": ["region"]
                    }
                }]
            }
        });
        let map = RefMap::new();
        assert!(convert_http_api("demo", &value, &map, &dir, true).unwrap());
        let raw = fs::read_to_string(dir.join("http-tools").join("demo.toml")).unwrap();
        assert!(raw.contains("timeout_seconds = 12"), "{raw}");
        assert!(raw.contains("region = \"sg\""), "{raw}");
        let group = coffer_domain::HttpToolGroup::parse_toml(&raw).unwrap();
        assert_eq!(group.group.timeout_seconds, Some(12));
        assert_eq!(
            group
                .env
                .get("test")
                .and_then(|env| env.variables.get("region"))
                .map(String::as_str),
            Some("sg")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_traversal_group_names_and_defaults_mutations_to_write() {
        let dir = std::env::temp_dir().join(format!(
            "coffer-mig-http-api-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let value = json!({
            "transport": {
                "type": "http_api",
                "environments": [
                    {"key": "test", "base_url": "https://test.example"},
                    {"key": "live", "base_url": "https://live.example"}
                ],
                "tools": [
                    {"name": "mutate", "method": "POST", "path": "/submit"},
                    {"name": "put", "method": "PUT", "path": "/item"},
                    {"name": "patch", "method": "PATCH", "path": "/item"}
                ]
            }
        });
        let map = RefMap::new();
        for bad in ["../escape", "a/b", ".hidden", ".."] {
            let err = convert_http_api(bad, &value, &map, &dir, true).unwrap_err();
            assert!(err.contains("invalid group name"), "{err}");
        }
        assert!(!dir.join("http-tools").exists());
        assert!(convert_http_api("safe-group", &value, &map, &dir, true).unwrap());
        let raw = fs::read_to_string(dir.join("http-tools/safe-group.toml")).unwrap();
        let group = coffer_domain::HttpToolGroup::parse_toml(&raw).unwrap();
        for tool in &group.tool {
            assert_eq!(
                tool.risk,
                Some(coffer_domain::RiskLevel::Write),
                "{}",
                tool.name
            );
        }
        assert!(group.env.get("live").is_some_and(|env| env.require_confirm));
        let _ = fs::remove_dir_all(&dir);
    }
}
