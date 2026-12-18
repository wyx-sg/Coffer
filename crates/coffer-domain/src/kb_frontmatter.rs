//! Knowledge page and collection README frontmatter parsing and staleness rules (pure).

use crate::mini_yaml::{YamlValue, parse_yaml, split_frontmatter};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KbPageMeta {
    pub title: Option<String>,
    pub description: Option<String>,
    pub doc_type: Option<String>,
    pub aliases: Vec<String>,
    pub sources: Vec<String>,
    pub has_sources: bool,
    pub verified_at: Option<String>,
    pub applies_to: Vec<String>,
    pub has_applies_to: bool,
    pub malformed: bool,
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbCollectionConfig {
    pub rules: Option<String>,
    pub entry: Option<String>,
    pub uploads: String,
    pub stale_days: Option<i64>,
    pub visibility: Option<String>,
    pub allow_group_chat: Option<bool>,
    pub chat_scope: Option<String>,
    pub malformed: bool,
    pub parse_error: Option<String>,
}

impl Default for KbCollectionConfig {
    fn default() -> Self {
        Self {
            rules: None,
            entry: None,
            uploads: "sources".to_owned(),
            stale_days: None,
            visibility: None,
            allow_group_chat: None,
            chat_scope: None,
            malformed: false,
            parse_error: None,
        }
    }
}

impl KbCollectionConfig {
    /// Fail-closed group-chat privacy rule: explicit `allow_group_chat: false`
    /// or `visibility: private` excludes the collection from group turns.
    #[must_use]
    pub fn is_private_for_group(&self) -> bool {
        self.allow_group_chat == Some(false)
            || self
                .visibility
                .as_deref()
                .is_some_and(|v| v.eq_ignore_ascii_case("private"))
    }
}

pub fn parse_kb_page(content: &str) -> KbPageMeta {
    let mut meta = KbPageMeta::default();
    let (front, body) = match split_frontmatter(content) {
        Ok(Some(pair)) => pair,
        Ok(None) => ("", content),
        Err(err) => {
            meta.malformed = true;
            meta.parse_error = Some(err);
            return meta;
        }
    };
    if !front.is_empty() {
        let root = match parse_yaml(front) {
            Ok(v) => v,
            Err(err) => {
                meta.malformed = true;
                meta.parse_error = Some(err);
                // Still fall back to simple line parsing for verified fields.
                YamlValue::Null
            }
        };
        if !meta.malformed {
            meta.title = root
                .get("title")
                .and_then(YamlValue::as_str)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            meta.description = root
                .get("description")
                .and_then(YamlValue::as_str)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            meta.doc_type = root
                .get("type")
                .and_then(YamlValue::as_str)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            if let Some(value) = root.get("aliases") {
                meta.aliases = value.as_string_list();
            }
            if let Some(value) = root.get("sources") {
                meta.has_sources = true;
                meta.sources = value.as_string_list();
            }
            if let Some(value) = root.get("applies_to") {
                meta.has_applies_to = true;
                meta.applies_to = value.as_string_list();
            }
            if let Some(value) = root.get("verified_at").and_then(YamlValue::as_str) {
                meta.verified_at = Some(value.trim().to_owned());
            }
        }
    } else {
        // No frontmatter: scan legacy `verified:` / `verified_at:` lines in body headings.
    }
    let _ = body;
    meta
}

pub fn parse_collection_config(content: &str) -> KbCollectionConfig {
    let mut cfg = KbCollectionConfig::default();
    let (front, _) = match split_frontmatter(content) {
        Ok(Some(pair)) => pair,
        Ok(None) => ("", content),
        Err(err) => {
            cfg.malformed = true;
            cfg.parse_error = Some(err);
            return cfg;
        }
    };
    if !front.trim().is_empty() {
        let root = match parse_yaml(front) {
            Ok(v) => v,
            Err(err) => {
                cfg.malformed = true;
                cfg.parse_error = Some(err);
                return cfg;
            }
        };
        cfg.rules = root
            .get("rules")
            .and_then(YamlValue::as_str)
            .map(str::to_owned);
        cfg.entry = root
            .get("entry")
            .and_then(YamlValue::as_str)
            .map(str::to_owned);
        if let Some(uploads) = root.get("uploads").and_then(YamlValue::as_str)
            && !uploads.trim().is_empty()
        {
            cfg.uploads = uploads.trim().to_owned();
        }
        cfg.stale_days = root.get("stale_days").and_then(YamlValue::as_i64);
        cfg.visibility = root
            .get("visibility")
            .and_then(YamlValue::as_str)
            .map(str::to_owned);
        cfg.allow_group_chat = root.get("allow_group_chat").and_then(YamlValue::as_bool);
        cfg.chat_scope = root
            .get("chat_scope")
            .and_then(YamlValue::as_str)
            .map(str::to_owned);
    }
    // Lenient fallback: legacy/plain README bodies may contain `key: value` lines.
    for line in content.lines() {
        let normalized = line.trim().trim_start_matches('-').trim();
        let Some((key, value)) = normalized.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim_matches('\'');
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "visibility" if cfg.visibility.is_none() => {
                cfg.visibility = Some(value.to_owned());
            }
            "allow_group_chat" if cfg.allow_group_chat.is_none() => {
                cfg.allow_group_chat = match value.to_ascii_lowercase().as_str() {
                    "false" | "no" | "off" => Some(false),
                    "true" | "yes" | "on" => Some(true),
                    _ => None,
                };
            }
            "stale_days" if cfg.stale_days.is_none() => {
                cfg.stale_days = value.parse::<i64>().ok();
            }
            "uploads" if cfg.uploads == "sources" => {
                cfg.uploads = value.to_owned();
            }
            _ => {}
        }
    }
    cfg
}

pub use crate::kb_verify::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_meta_with_type_and_collection_privacy() {
        let page = "---\ntitle: Auth\nverified_at: 2026-01-01\ntype: how-to\naliases: [auth, 认证]\nsources: [wiki]\napplies_to: live\n---\n# Body\n";
        let meta = parse_kb_page(page);
        assert_eq!(meta.verified_at.as_deref(), Some("2026-01-01"));
        assert_eq!(meta.doc_type.as_deref(), Some("how-to"));
        let legacy = parse_kb_page("---\nverified: 2026-01-01\n---\n# Legacy\n");
        assert!(legacy.verified_at.is_none());

        let readme = "---\nvisibility: private\nallow_group_chat: false\nstale_days: 30\nuploads: sources\n---\n";
        let cfg = parse_collection_config(readme);
        assert!(cfg.is_private_for_group());
        assert_eq!(cfg.stale_days, Some(30));
        assert_eq!(cfg.uploads, "sources");
        let public = parse_collection_config("# public\n");
        assert!(!public.is_private_for_group());
    }

    #[test]
    fn stale_thresholds_follow_path_defaults() {
        let cfg = KbCollectionConfig::default();
        assert_eq!(stale_threshold_days("col/pages/service/a.md", &cfg), 90);
        assert_eq!(stale_threshold_days("col/pages/other/a.md", &cfg), 180);
    }
}
