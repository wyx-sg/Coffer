//! Codex `~/.codex/config.toml` projection using comment-preserving `toml_edit`,
//! plus companion `coffer-model-catalog.json` rendering.

use serde_json::{Value, json};
use toml_edit::{Array, DocumentMut, Item, Table, Value as TomlValue, value};

use super::{ProjectionError, shell_quote_path};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexProjection {
    pub proxy_addr: String,
    pub provider: String,
    pub model: String,
    pub coffer_bin: String,
    pub models: Vec<String>,
    pub model_ctas: Vec<u64>,
}

impl CodexProjection {
    fn auth_timeout_ms(&self) -> i64 {
        30_000
    }
}

fn parse_doc(existing: &str) -> Result<DocumentMut, ProjectionError> {
    if existing.trim().is_empty() {
        return Ok(DocumentMut::new());
    }
    existing
        .parse::<DocumentMut>()
        .map_err(|e| ProjectionError::InvalidConfig {
            format: "TOML".to_owned(),
            message: e.to_string(),
        })
}

fn set_auth_table(provider_table: &mut Table, spec: &CodexProjection) {
    let mut auth = Table::new();
    auth.insert("command", value(spec.coffer_bin.as_str()));
    let mut args = Array::new();
    for arg in ["proxy", "token", "--agent", "codex"] {
        args.push(arg);
    }
    auth.insert("args", Item::Value(TomlValue::Array(args)));
    auth.insert("timeout_ms", value(spec.auth_timeout_ms()));
    provider_table.insert("auth", Item::Table(auth));
}

fn ensure_provider_table(doc: &mut DocumentMut, spec: &CodexProjection) {
    let is_table = doc.get("model_providers").is_some_and(Item::is_table);
    if !is_table {
        doc["model_providers"] = Item::Table(Table::new());
    }
    let mut coffer = Table::new();
    coffer.insert(
        "name",
        value(format!("Coffer ({})", spec.provider).as_str()),
    );
    coffer.insert(
        "base_url",
        value(
            format!(
                "http://{}/{}",
                spec.proxy_addr.trim_end_matches('/'),
                spec.provider
            )
            .as_str(),
        ),
    );
    coffer.insert("wire_api", value("responses"));
    coffer.insert("supports_websockets", value(false));
    coffer.insert("requires_openai_auth", value(false));
    set_auth_table(&mut coffer, spec);
    if let Some(providers) = doc.get_mut("model_providers").and_then(Item::as_table_mut) {
        providers.insert("coffer", Item::Table(coffer));
    }
}

/// Insert or update `model_catalog_json` in a Codex `config.toml` document using
/// comment-preserving `toml_edit` rather than string replacement.
pub fn inject_codex_catalog_path(
    toml_text: &str,
    catalog_path: &str,
) -> Result<String, ProjectionError> {
    let mut doc = parse_doc(toml_text)?;
    doc.as_table_mut()
        .insert("model_catalog_json", value(catalog_path));
    Ok(preserve_comment_lines(toml_text, &doc.to_string()))
}

/// Apply Codex projection; returns `(rendered_toml, changed)`.
pub fn project_codex(
    existing: &str,
    spec: &CodexProjection,
) -> Result<(String, bool), ProjectionError> {
    let mut doc = parse_doc(existing)?;
    let table = doc.as_table_mut();
    table.insert("model", value(spec.model.as_str()));
    table.insert("model_provider", value("coffer"));
    ensure_provider_table(&mut doc, spec);
    let rendered = preserve_comment_lines(existing, &doc.to_string());
    let changed = rendered != existing;
    Ok((rendered, changed))
}

/// Remove the Coffer-managed provider table and keys while preserving comments and
/// user-owned settings (`model` only removed when still equal to `last_model`).
pub fn deproject_codex(
    existing: &str,
    last_model: Option<&str>,
    catalog_path: Option<&str>,
) -> Result<(String, bool), ProjectionError> {
    if existing.trim().is_empty() {
        return Ok((String::new(), false));
    }
    let mut doc = parse_doc(existing)?;
    let mut changed = false;
    if let Some(last) = last_model
        && doc.get("model").and_then(Item::as_str) == Some(last)
    {
        doc.remove("model");
        changed = true;
    }
    if doc.get("model_provider").and_then(Item::as_str) == Some("coffer") {
        doc.remove("model_provider");
        changed = true;
    }
    if let Some(path) = catalog_path {
        if doc.get("model_catalog_json").and_then(Item::as_str) == Some(path) {
            doc.remove("model_catalog_json");
            changed = true;
        }
    } else if doc.get("model_catalog_json").is_some_and(|item| {
        item.as_str()
            .is_some_and(|p| p.ends_with("coffer-model-catalog.json"))
    }) {
        doc.remove("model_catalog_json");
        changed = true;
    }
    let removed_provider =
        if let Some(providers) = doc.get_mut("model_providers").and_then(Item::as_table_mut) {
            let existed = providers.remove("coffer").is_some();
            if providers.is_empty() {
                doc.remove("model_providers");
            }
            existed
        } else {
            false
        };
    if removed_provider {
        changed = true;
    }
    let rendered = if changed {
        preserve_comment_lines(existing, &doc.to_string())
    } else {
        existing.to_owned()
    };
    Ok((rendered, changed))
}

fn preserve_comment_lines(original: &str, rendered: &str) -> String {
    let mut missing = Vec::new();
    for line in original.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') && !rendered.lines().any(|l| l.trim() == trimmed) {
            missing.push(line);
        }
    }
    if missing.is_empty() {
        return rendered.to_owned();
    }
    let mut out = String::new();
    for line in missing {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(rendered);
    out
}

/// Render the Codex model catalog JSON with `context_window` when supplied via `windows`.
#[must_use]
pub fn render_codex_catalog(
    provider: &str,
    models: &[String],
    windows: &std::collections::BTreeMap<String, u64>,
) -> String {
    let mut entries = Vec::new();
    for (idx, model) in models.iter().enumerate() {
        let mut item = json!({
            "slug": model,
            "display_name": model,
            "priority": idx + 1,
            "visibility": "list",
            "supported_in_api": true,
            "supported_reasoning_levels": [],
            "base_instructions": "",
            "truncation_policy": { "mode": "tokens", "limit": 10_000 },
        });
        if let Some(window) = windows.get(model)
            && let Some(obj) = item.as_object_mut()
        {
            obj.insert("context_window".to_owned(), Value::from(*window));
            obj.insert(
                "auto_compact_token_limit".to_owned(),
                Value::from(window.saturating_mul(3) / 4),
            );
        }
        entries.push(item);
    }
    let value = json!({
        "provider": provider,
        "models": entries,
    });
    let mut text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned());
    text.push('\n');
    text
}

/// Deterministic absolute token command for tests/diagnostics.
#[must_use]
pub fn codex_auth_command(coffer_bin: &str) -> String {
    format!("{} proxy token --agent codex", shell_quote_path(coffer_bin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn sample() -> CodexProjection {
        CodexProjection {
            proxy_addr: "127.0.0.1:38472".to_owned(),
            provider: "company".to_owned(),
            model: "deepseek-v3".to_owned(),
            coffer_bin: "/usr/local/bin/coffer".to_owned(),
            models: vec!["deepseek-v3".to_owned()],
            model_ctas: vec![98_304],
        }
    }

    #[test]
    fn preserves_comments_and_roundtrips_cleanly() {
        let existing = "# my comment\nmodel = \"gpt-old\"\napproval_policy = \"on-request\"\n";
        let (projected, changed) = project_codex(existing, &sample()).unwrap();
        assert!(changed);
        assert!(projected.contains("# my comment"));
        assert!(projected.contains("approval_policy = \"on-request\""));
        assert!(projected.contains("model = \"deepseek-v3\""));
        assert!(projected.contains("[model_providers.coffer]"));
        assert!(projected.contains("timeout_ms = 30000"));

        let (deprojected, changed) =
            deproject_codex(&projected, Some("deepseek-v3"), None).unwrap();
        assert!(changed);
        assert!(deprojected.contains("# my comment"));
        assert!(!deprojected.contains("model_providers.coffer"));
        assert!(!deprojected.contains("model_provider"));
        // top-level model removed when equal to last model
        assert!(!deprojected.contains("deepseek-v3"));
    }

    #[test]
    fn catalog_contains_expected_fields() {
        let mut windows = BTreeMap::new();
        windows.insert("deepseek-v3".to_owned(), 131_072);
        let rendered = render_codex_catalog("company", &["deepseek-v3".to_owned()], &windows);
        let parsed: Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(parsed["models"][0]["slug"], "deepseek-v3");
        assert_eq!(parsed["models"][0]["visibility"], "list");
        assert_eq!(parsed["models"][0]["context_window"], 131_072);
    }

    #[test]
    fn inject_codex_catalog_path_uses_toml_edit_and_preserves_comments() {
        let input = "# user header\nmodel = \"deepseek-v3\"\n\n[model_providers.coffer]\nname = \"Coffer\"\n";
        let out = inject_codex_catalog_path(input, "/tmp/catalog \"v1\".json").unwrap();
        assert!(out.contains("# user header"));
        let parsed: toml_edit::DocumentMut = out.parse().unwrap();
        assert_eq!(
            parsed["model_catalog_json"].as_str(),
            Some("/tmp/catalog \"v1\".json")
        );
        // Updating existing key replaces rather than duplicating.
        let updated = inject_codex_catalog_path(&out, "/tmp/v2.json").unwrap();
        let parsed2: toml_edit::DocumentMut = updated.parse().unwrap();
        assert_eq!(parsed2["model_catalog_json"].as_str(), Some("/tmp/v2.json"));
    }
}
