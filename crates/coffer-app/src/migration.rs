//! Pure v1 → v2 migration policy: target guards, secret naming and reference
//! rewriting plus v1 JSON field helpers.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use coffer_domain::SecretRef;
use sha2::{Digest, Sha256};

pub type RefMap = BTreeMap<String, String>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationNote {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationTargetError {
    UnsafeTarget(String),
    TargetOverlapsSource(String, String),
    TargetNotEmpty(String),
}

/// Validate source/target paths before any migration write or dry-run.
pub fn validate_migration_targets(
    source_abs: &Path,
    target_abs: &Path,
    home: &Path,
    target_non_empty: bool,
    force_empty_target: bool,
) -> Result<(), MigrationTargetError> {
    if target_abs == Path::new("/") || target_abs == home {
        return Err(MigrationTargetError::UnsafeTarget(
            target_abs.display().to_string(),
        ));
    }
    if target_abs == source_abs
        || target_abs.starts_with(source_abs)
        || source_abs.starts_with(target_abs)
    {
        return Err(MigrationTargetError::TargetOverlapsSource(
            target_abs.display().to_string(),
            source_abs.display().to_string(),
        ));
    }
    if target_non_empty && !force_empty_target {
        return Err(MigrationTargetError::TargetNotEmpty(
            target_abs.display().to_string(),
        ));
    }
    Ok(())
}

/// Rewrite a v1 secret reference through the migration map, preserving valid v2 refs.
#[must_use]
pub fn rewrite_secret_ref(raw: &str, map: &RefMap) -> Option<String> {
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

pub fn rewrite_required_secret_ref(
    raw: &str,
    map: &RefMap,
    context: &str,
) -> Result<String, String> {
    rewrite_secret_ref(raw, map)
        .ok_or_else(|| format!("unresolved secret reference in {context}: {raw}"))
}

#[must_use]
pub fn json_str(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(found) = value.get(*key).and_then(serde_json::Value::as_str)
            && !found.trim().is_empty()
        {
            return Some(found.trim().to_owned());
        }
    }
    None
}

#[must_use]
pub fn json_bool(value: &serde_json::Value, keys: &[&str]) -> Option<bool> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(serde_json::Value::as_bool))
}

#[must_use]
pub fn json_f64(value: &serde_json::Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| {
        value.get(*key).and_then(|raw| {
            raw.as_f64()
                .or_else(|| raw.as_i64().map(|number| number as f64))
        })
    })
}

#[must_use]
pub fn json_string_list(value: &serde_json::Value, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for key in keys {
        if let Some(arr) = value.get(*key).and_then(serde_json::Value::as_array) {
            for item in arr {
                if let Some(text) = item.as_str() {
                    out.push(text.to_owned());
                } else if let Some(text) = item
                    .get("id")
                    .or_else(|| item.get("name"))
                    .and_then(serde_json::Value::as_str)
                {
                    out.push(text.to_owned());
                }
            }
            if !out.is_empty() {
                break;
            }
        }
    }
    out
}

#[must_use]
pub fn infer_channel_type(uid: &str, name: &str, explicit: Option<String>) -> String {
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

fn slugify_label(label: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in label.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').chars().take(48).collect()
}

fn sanitize_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else {
            out.push('.');
        }
    }
    let trimmed = out.trim_matches('.').to_owned();
    if trimmed.is_empty() {
        "v1-secret".to_owned()
    } else {
        trimmed
    }
}

fn hex6(raw: &str) -> String {
    let tail = raw.rsplit('/').next().unwrap_or(raw);
    let hex: String = tail
        .chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_ascii_lowercase();
    if hex.len() >= 6 {
        return hex.chars().take(6).collect();
    }
    let digest = Sha256::digest(raw.as_bytes());
    digest.iter().take(3).map(|b| format!("{b:02x}")).collect()
}

/// Assign deterministic unique v2 secret names from v1 refs and notes.
#[must_use]
pub fn assign_secret_names(old_refs: &[String], notes: &BTreeMap<String, MigrationNote>) -> RefMap {
    let mut map = RefMap::new();
    let mut used: HashSet<String> = HashSet::new();
    for old_ref in old_refs {
        let note = notes.get(old_ref);
        let labeled = note.is_some_and(|item| !item.label.trim().is_empty());
        let mut name = match note
            .map(|item| item.label.trim())
            .filter(|label| !label.is_empty())
        {
            Some(label) => {
                let slug = slugify_label(label);
                if slug.is_empty() {
                    "v1-secret".to_owned()
                } else {
                    slug
                }
            }
            None => {
                if let Some(rest) = old_ref
                    .strip_prefix("secret/")
                    .filter(|rest| !rest.is_empty())
                {
                    sanitize_name(&format!("v1-{rest}"))
                } else {
                    sanitize_name(&old_ref.replace('/', "."))
                }
            }
        };
        if used.contains(&name) && labeled {
            name = format!("{}-{}", name, hex6(old_ref));
        }
        let base = name.clone();
        let mut suffix = 2usize;
        while used.contains(&name) || SecretRef::from_name(&name).is_err() {
            name = format!("{base}-{suffix}");
            suffix += 1;
        }
        used.insert(name.clone());
        map.insert(old_ref.clone(), name);
    }
    map
}

#[cfg(test)]
#[path = "migration_tests.rs"]
mod tests;
