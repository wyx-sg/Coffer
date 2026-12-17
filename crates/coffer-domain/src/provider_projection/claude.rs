//! Claude Code `~/.claude/settings.json` provider projection.

use serde_json::{Map, Value, json};

use super::{ProjectionError, shell_quote_path};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TierPins {
    pub haiku: Option<String>,
    pub sonnet: Option<String>,
    pub opus: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeProjection {
    pub proxy_addr: String,
    pub provider: String,
    pub model: String,
    pub coffer_bin: String,
    pub tiers: TierPins,
    pub models: Vec<String>,
    pub max_context_tokens: Option<u64>,
}

/// Detect whether an `apiKeyHelper` command was written by Coffer.
#[must_use]
pub fn is_managed_api_key_helper(helper: &str) -> bool {
    let trimmed = helper.trim();
    let trimmed = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    let (bin, rest) = split_first_shell_word(trimmed);
    let basename = bin.rsplit('/').next().unwrap_or("");
    let args: Vec<&str> = rest.split_whitespace().collect();
    basename == "coffer" && args.first() == Some(&"proxy") && args.get(1) == Some(&"token")
}

fn split_first_shell_word(input: &str) -> (String, &str) {
    if let Some(rest) = input.strip_prefix('\'') {
        let mut word = String::new();
        let mut cur = rest;
        while let Some(idx) = cur.find('\'') {
            word.push_str(cur.get(..idx).unwrap_or(""));
            let after = cur.get(idx + 1..).unwrap_or("");
            if let Some(escaped) = after.strip_prefix("\\''") {
                word.push('\'');
                cur = escaped;
                continue;
            }
            return (word, after);
        }
        return (word, "");
    }
    match input.split_once(char::is_whitespace) {
        Some((bin, rest)) => (bin.to_owned(), rest),
        None => (input.to_owned(), ""),
    }
}

#[must_use]
pub fn managed_api_key_helper(coffer_bin: &str) -> String {
    format!(
        "{} proxy token --agent claude",
        shell_quote_path(coffer_bin)
    )
}

fn parse_object(existing: &str) -> Result<Map<String, Value>, ProjectionError> {
    if existing.trim().is_empty() {
        return Ok(Map::new());
    }
    let value: Value =
        serde_json::from_str(existing).map_err(|e| ProjectionError::InvalidConfig {
            format: "JSON".to_owned(),
            message: e.to_string(),
        })?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(ProjectionError::InvalidRoot),
    }
}

fn render(map: &Map<String, Value>) -> Result<String, ProjectionError> {
    let mut text = serde_json::to_string_pretty(&Value::Object(map.clone())).map_err(|e| {
        ProjectionError::InvalidConfig {
            format: "JSON".to_owned(),
            message: e.to_string(),
        }
    })?;
    text.push('\n');
    Ok(text)
}

/// Apply Claude Code projection; returns `(rendered, changed)`.
pub fn project_claude(
    existing: &str,
    spec: &ClaudeProjection,
) -> Result<(String, bool), ProjectionError> {
    let mut root = parse_object(existing)?;
    root.insert(
        "apiKeyHelper".to_owned(),
        Value::String(managed_api_key_helper(&spec.coffer_bin)),
    );
    root.insert("model".to_owned(), Value::String(spec.model.clone()));

    let env = root
        .entry("env".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !env.is_object() {
        *env = Value::Object(Map::new());
    }
    if let Value::Object(env_map) = env {
        env_map.insert(
            "ANTHROPIC_BASE_URL".to_owned(),
            Value::String(format!(
                "http://{}/{}",
                spec.proxy_addr.trim_end_matches('/'),
                spec.provider
            )),
        );
        set_or_remove(
            env_map,
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            spec.tiers.haiku.as_deref(),
        );
        set_or_remove(
            env_map,
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            spec.tiers.sonnet.as_deref(),
        );
        set_or_remove(
            env_map,
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            spec.tiers.opus.as_deref(),
        );
        let is_builtin_claude = spec.model.starts_with("claude-");
        let ctx = if is_builtin_claude {
            None
        } else {
            spec.max_context_tokens.map(|n| n.to_string())
        };
        set_or_remove(env_map, "CLAUDE_CODE_MAX_CONTEXT_TOKENS", ctx.as_deref());
        let current_no_proxy = env_map
            .get("NO_PROXY")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let merged = append_loopback_no_proxy(&current_no_proxy);
        env_map.insert("NO_PROXY".to_owned(), Value::String(merged));
    }

    if spec.models.is_empty() {
        root.remove("modelPicker");
    } else {
        let models: Vec<Value> = spec
            .models
            .iter()
            .map(|m| {
                json!({
                    "model": m,
                    "description": super::MANAGED_PICKER_DESCRIPTION,
                })
            })
            .collect();
        root.insert(
            "modelPicker".to_owned(),
            json!({ "type": "default", "models": models }),
        );
    }

    let rendered = render(&root)?;
    let changed = rendered != existing;
    Ok((rendered, changed))
}

fn set_or_remove(map: &mut Map<String, Value>, key: &str, value: Option<&str>) {
    match value {
        Some(v) => {
            map.insert(key.to_owned(), Value::String(v.to_owned()));
        }
        None => {
            map.remove(key);
        }
    }
}

fn append_loopback_no_proxy(current: &str) -> String {
    if current
        .split(',')
        .any(|item| item.trim() == "127.0.0.1" || item.trim() == "localhost")
    {
        return current.to_owned();
    }
    let suffix = "127.0.0.1,localhost";
    if current.trim().is_empty() {
        suffix.to_owned()
    } else {
        format!("{},{suffix}", current.trim_end_matches(','))
    }
}

fn strip_loopback_no_proxy(current: &str) -> Option<String> {
    let suffix = ",127.0.0.1,localhost";
    if current == "127.0.0.1,localhost" {
        None
    } else if let Some(stripped) = current.strip_suffix(suffix) {
        Some(stripped.to_owned())
    } else {
        Some(current.to_owned())
    }
}

fn picker_owned(picker: &Value) -> bool {
    let Some(models) = picker.get("models").and_then(Value::as_array) else {
        return false;
    };
    !models.is_empty()
        && models.iter().all(|entry| {
            entry.get("description").and_then(Value::as_str)
                == Some(super::MANAGED_PICKER_DESCRIPTION)
        })
}

/// Reverse projection with ownership guards. Keeps user-modified `model` when it
/// differs from `last_model`, and removes `NO_PROXY` token only if still at the tail.
pub fn deproject_claude(
    existing: &str,
    last_model: Option<&str>,
) -> Result<(String, bool), ProjectionError> {
    if existing.trim().is_empty() {
        return Ok((String::new(), false));
    }
    let mut root = parse_object(existing)?;
    let managed = root
        .get("apiKeyHelper")
        .and_then(Value::as_str)
        .is_some_and(is_managed_api_key_helper);
    if !managed {
        return Ok((existing.to_owned(), false));
    }
    root.remove("apiKeyHelper");
    if let Some(last) = last_model
        && root.get("model").and_then(Value::as_str) == Some(last)
    {
        root.remove("model");
    }
    if root.get("modelPicker").is_some_and(picker_owned) {
        root.remove("modelPicker");
    }
    if let Some(Value::Object(env_map)) = root.get_mut("env") {
        for key in [
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "CLAUDE_CODE_MAX_CONTEXT_TOKENS",
        ] {
            env_map.remove(key);
        }
        if let Some(no_proxy) = env_map.get("NO_PROXY").and_then(Value::as_str) {
            let updated = strip_loopback_no_proxy(no_proxy);
            match updated {
                Some(v) if !v.is_empty() => {
                    env_map.insert("NO_PROXY".to_owned(), Value::String(v));
                }
                _ => {
                    env_map.remove("NO_PROXY");
                }
            }
        }
    }
    let rendered = render(&root)?;
    let changed = rendered != existing;
    Ok((rendered, changed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ClaudeProjection {
        ClaudeProjection {
            proxy_addr: "127.0.0.1:38472".to_owned(),
            provider: "company".to_owned(),
            model: "deepseek-v3".to_owned(),
            coffer_bin: "/Applications/Coffer App/bin/coffer".to_owned(),
            tiers: TierPins {
                haiku: Some("claude-haiku-4-5".to_owned()),
                sonnet: None,
                opus: None,
            },
            models: vec!["deepseek-v3".to_owned()],
            max_context_tokens: Some(131_072),
        }
    }

    #[test]
    fn project_and_deproject_preserve_user_edits_and_unicode() {
        let existing = r#"{
  "theme": "dark",
  "env": { "NO_PROXY": "corp.local", "FOO": "bar" },
  "model": "claude-old"
}"#;
        let (projected, changed) = project_claude(existing, &sample()).unwrap();
        assert!(changed);
        let value: Value = serde_json::from_str(&projected).unwrap();
        assert_eq!(value["model"], "deepseek-v3");
        assert_eq!(value["env"]["NO_PROXY"], "corp.local,127.0.0.1,localhost");
        assert_eq!(value["env"]["CLAUDE_CODE_MAX_CONTEXT_TOKENS"], "131072");
        assert!(value["apiKeyHelper"].as_str().unwrap().starts_with('\''));
        assert!(
            value["apiKeyHelper"]
                .as_str()
                .unwrap()
                .contains("proxy token --agent claude")
        );
        assert_eq!(
            value["modelPicker"]["models"][0]["description"],
            "via Coffer"
        );
        assert!(value["env"].get("ANTHROPIC_MODEL").is_none());

        let user_switched = projected.replace("deepseek-v3", "claude-user-picked");
        let (deprojected, changed) = deproject_claude(&user_switched, Some("deepseek-v3")).unwrap();
        assert!(changed);
        let value: Value = serde_json::from_str(&deprojected).unwrap();
        assert!(value.get("apiKeyHelper").is_none());
        assert_eq!(value["model"], "claude-user-picked");
        assert_eq!(value["env"]["NO_PROXY"], "corp.local");
        assert_eq!(value["env"]["FOO"], "bar");
        assert!(value.get("modelPicker").is_none());
    }

    #[test]
    fn unmanaged_helper_blocks_deprojection() {
        let existing = r#"{"apiKeyHelper":"/usr/local/bin/my-helper","model":"x"}"#;
        let (out, changed) = deproject_claude(existing, Some("x")).unwrap();
        assert!(!changed);
        assert!(out.contains("my-helper"));
    }
}
