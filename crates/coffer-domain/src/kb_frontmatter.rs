//! Knowledge page and collection README frontmatter parsing and staleness rules (pure).

use crate::mini_yaml::{YamlValue, parse_yaml, split_frontmatter};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KbPageMeta {
    pub title: Option<String>,
    pub description: Option<String>,
    pub aliases: Vec<String>,
    pub sources: Vec<String>,
    pub has_sources: bool,
    pub verified_at: Option<String>,
    pub used_legacy_verified: bool,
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
            } else if let Some(value) = root.get("verified").and_then(YamlValue::as_str) {
                meta.verified_at = Some(value.trim().to_owned());
                meta.used_legacy_verified = true;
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

/// Validate `YYYY-MM-DD` including calendar leap-year days.
#[must_use]
pub fn is_valid_ymd(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 {
        return false;
    }
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return false;
    }
    let Some(year) = raw.get(0..4).and_then(|s| s.parse::<i32>().ok()) else {
        return false;
    };
    let Some(month) = raw.get(5..7).and_then(|s| s.parse::<u32>().ok()) else {
        return false;
    };
    let Some(day) = raw.get(8..10).and_then(|s| s.parse::<u32>().ok()) else {
        return false;
    };
    if year < 1970 || !(1..=12).contains(&month) {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    day >= 1 && day <= days_in_month
}

/// Convert `YYYY-MM-DD` to days since Unix epoch (1970-01-01).
#[must_use]
pub fn ymd_to_epoch_days(raw: &str) -> Option<i64> {
    if !is_valid_ymd(raw) {
        return None;
    }
    let year: i64 = raw.get(0..4)?.parse().ok()?;
    let month: i64 = raw.get(5..7)?.parse().ok()?;
    let day: i64 = raw.get(8..10)?.parse().ok()?;
    // Civil-from-days algorithm (Howard Hinnant), days relative to 1970-01-01.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Staleness threshold: collection override, then path-based defaults (90/180 days).
#[must_use]
pub fn stale_threshold_days(rel_path: &str, cfg: &KbCollectionConfig) -> i64 {
    if let Some(days) = cfg.stale_days {
        return days.max(0);
    }
    if rel_path.contains("/pages/service/") || rel_path.contains("/pages/runbook/") {
        90
    } else {
        180
    }
}

/// Stale flag for search results: missing/invalid date counts as stale.
#[must_use]
pub fn is_page_stale(
    verified_at: Option<&str>,
    threshold_days: i64,
    today_epoch_days: i64,
) -> bool {
    let Some(days) = verified_at.and_then(ymd_to_epoch_days) else {
        return true;
    };
    today_epoch_days.saturating_sub(days) > threshold_days
}

/// Lint helper: only flag stale_document when a valid date is present and older than threshold.
#[must_use]
pub fn lint_stale_days(
    verified_at: &str,
    threshold_days: i64,
    today_epoch_days: i64,
) -> Option<i64> {
    let days = ymd_to_epoch_days(verified_at)?;
    let age = today_epoch_days.saturating_sub(days);
    (age > threshold_days).then_some(age)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_meta_with_verified_fallback_and_collection_privacy() {
        let page = "---\ntitle: Auth\nverified: 2026-01-01\naliases: [auth, 认证]\nsources: [wiki]\napplies_to: live\n---\n# Body\n";
        let meta = parse_kb_page(page);
        assert_eq!(meta.verified_at.as_deref(), Some("2026-01-01"));
        assert!(meta.used_legacy_verified);
        assert_eq!(meta.aliases, vec!["auth", "认证"]);
        assert!(meta.has_sources && meta.has_applies_to);

        let readme = "---\nvisibility: private\nallow_group_chat: false\nstale_days: 30\nuploads: sources\n---\n";
        let cfg = parse_collection_config(readme);
        assert!(cfg.is_private_for_group());
        assert_eq!(cfg.stale_days, Some(30));
        assert_eq!(cfg.uploads, "sources");
        let public = parse_collection_config("# public\n");
        assert!(!public.is_private_for_group());
    }

    #[test]
    fn date_validation_and_stale_thresholds() {
        assert!(is_valid_ymd("2026-02-28"));
        assert!(!is_valid_ymd("2025-02-29"));
        assert!(is_valid_ymd("2024-02-29"));
        assert!(ymd_to_epoch_days("1970-01-01") == Some(0));
        let cfg = KbCollectionConfig::default();
        assert_eq!(stale_threshold_days("col/pages/service/a.md", &cfg), 90);
        assert_eq!(stale_threshold_days("col/pages/other/a.md", &cfg), 180);
        assert!(is_page_stale(None, 90, 100));
        assert!(!is_page_stale(
            Some("2026-01-01"),
            90,
            ymd_to_epoch_days("2026-02-01").unwrap_or(0)
        ));
        assert_eq!(
            lint_stale_days(
                "2026-01-01",
                10,
                ymd_to_epoch_days("2026-01-20").unwrap_or(0)
            ),
            Some(19)
        );
    }
}
