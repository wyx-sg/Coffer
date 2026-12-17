//! OpenCode `~/.config/opencode/opencode.json` provider projection.

use serde_json::{Map, Value, json};

use super::ProjectionError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpencodeProjection {
    pub proxy_addr: String,
    pub provider: String,
    pub model: String,
    pub token_file: String,
    pub models: Vec<String>,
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

/// Apply OpenCode projection; returns `(rendered, changed)`.
pub fn project_opencode(
    existing: &str,
    spec: &OpencodeProjection,
) -> Result<(String, bool), ProjectionError> {
    let mut root = parse_object(existing)?;
    let mut models = Map::new();
    for model in &spec.models {
        models.insert(model.clone(), json!({ "name": model }));
    }
    let mut provider_map = match root.remove("provider") {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    provider_map.insert(
        "coffer".to_owned(),
        json!({
            "npm": "@ai-sdk/openai",
            "name": format!("Coffer ({})", spec.provider),
            "options": {
                "baseURL": format!(
                    "http://{}/{}",
                    spec.proxy_addr.trim_end_matches('/'),
                    spec.provider
                ),
                "apiKey": format!("{{file:{}}}", spec.token_file),
            },
            "models": Value::Object(models),
        }),
    );
    root.insert("provider".to_owned(), Value::Object(provider_map));
    root.insert(
        "model".to_owned(),
        Value::String(format!("coffer/{}", spec.model)),
    );
    let rendered = render(&root)?;
    let changed = rendered != existing;
    Ok((rendered, changed))
}

/// Remove `provider.coffer`, `coffer/*` model selection and empty `provider` map.
pub fn deproject_opencode(existing: &str) -> Result<(String, bool), ProjectionError> {
    if existing.trim().is_empty() {
        return Ok((String::new(), false));
    }
    let mut root = parse_object(existing)?;
    let mut changed = false;
    if let Some(Value::Object(provider_map)) = root.get_mut("provider") {
        if provider_map.remove("coffer").is_some() {
            changed = true;
        }
        if provider_map.is_empty() {
            root.remove("provider");
        }
    }
    if root
        .get("model")
        .and_then(Value::as_str)
        .is_some_and(|m| m.starts_with("coffer/"))
    {
        root.remove("model");
        changed = true;
    }
    let rendered = if changed {
        render(&root)?
    } else {
        existing.to_owned()
    };
    Ok((rendered, changed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_and_deproject_keep_other_providers() {
        let existing = r#"{ "provider": { "other": { "npm": "x" } }, "theme": "dark" }"#;
        let spec = OpencodeProjection {
            proxy_addr: "127.0.0.1:38472".to_owned(),
            provider: "company".to_owned(),
            model: "deepseek-v3".to_owned(),
            token_file: "/tmp/opencode".to_owned(),
            models: vec!["deepseek-v3".to_owned()],
        };
        let (projected, changed) = project_opencode(existing, &spec).unwrap();
        assert!(changed);
        let value: Value = serde_json::from_str(&projected).unwrap();
        assert_eq!(value["model"], "coffer/deepseek-v3");
        assert_eq!(
            value["provider"]["coffer"]["options"]["apiKey"],
            "{file:/tmp/opencode}"
        );
        assert!(value["provider"]["other"].is_object());

        let (deprojected, changed) = deproject_opencode(&projected).unwrap();
        assert!(changed);
        let value: Value = serde_json::from_str(&deprojected).unwrap();
        assert!(value["provider"].get("coffer").is_none());
        assert!(value["provider"]["other"].is_object());
        assert!(value.get("model").is_none());
    }
}
