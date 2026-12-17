//! Read-side helpers for v1 migration: notes, secret decryption, deterministic
//! secret name normalization and target-side crypto/verification helpers.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use coffer_domain::SecretRef;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::migrate_v1_fernet::{FernetKey, decrypt_v1_secret_file};
use crate::migrate_v1_provider_mcp::RefMap;
use crate::migrate_v1_types::{MigrateError, NoteInfo};

pub fn absolute_lexical(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut existing = abs.as_path();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        if let Some(name) = existing.file_name() {
            suffix.push(name.to_os_string());
        }
        match existing.parent() {
            Some(parent) if parent != existing => existing = parent,
            _ => break,
        }
    }
    let mut base = fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    for part in suffix.iter().rev() {
        base.push(part);
    }
    let mut out = PathBuf::new();
    for comp in base.components() {
        use std::path::Component;
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn parse_note_obj(
    obj: &serde_json::Value,
    fallback_ref: Option<&str>,
    out: &mut BTreeMap<String, NoteInfo>,
) {
    let raw_ref = obj
        .get("ref")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .or_else(|| fallback_ref.map(str::to_owned));
    let Some(raw_ref) = raw_ref else {
        return;
    };
    let key = raw_ref
        .trim()
        .strip_prefix(SecretRef::SCHEME)
        .unwrap_or(raw_ref.trim())
        .trim_start_matches('/')
        .to_owned();
    let label = obj
        .get("label")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let description = obj
        .get("description")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    out.insert(key, NoteInfo { label, description });
}

fn parse_notes_value(value: &serde_json::Value, out: &mut BTreeMap<String, NoteInfo>) {
    if let Some(arr) = value.as_array() {
        for item in arr {
            parse_note_obj(item, None, out);
        }
        return;
    }
    let Some(map) = value.as_object() else {
        return;
    };
    if let Some(notes) = map.get("notes") {
        parse_notes_value(notes, out);
    } else if map.values().any(|v| v.is_object()) {
        for (key, item) in map {
            parse_note_obj(item, Some(key), out);
        }
    } else if map.contains_key("label") || map.contains_key("description") {
        parse_note_obj(value, None, out);
    }
}

pub fn load_notes(source: &Path) -> BTreeMap<String, NoteInfo> {
    let path = source.join("vault/state/secret-notes/notes.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    parse_notes_value(&value, &mut out);
    out
}

fn collect_enc_files(
    dir: &Path,
    base: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("read secret dir {}: {e}", dir.display()))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if meta.is_dir() {
            collect_enc_files(&path, base, out)?;
        } else if meta.is_file() && path.extension().and_then(|s| s.to_str()) == Some("enc") {
            let rel = path.strip_prefix(base).map_err(|e| e.to_string())?;
            let old_ref = rel
                .with_extension("")
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((old_ref, path));
        }
    }
    Ok(())
}

pub fn decrypt_all_secrets(
    source: &Path,
    fernet: &FernetKey,
) -> Result<Vec<(String, Zeroizing<String>)>, MigrateError> {
    let secret_root = source.join("vault/secret");
    let mut files = Vec::new();
    collect_enc_files(&secret_root, &secret_root, &mut files)
        .map_err(MigrateError::DecryptFailed)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut decrypted = Vec::new();
    let mut bad = Vec::new();
    for (old_ref, path) in files {
        let content = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(err) => {
                bad.push(format!("{old_ref}: {err}"));
                continue;
            }
        };
        match decrypt_v1_secret_file(fernet, &content) {
            Ok((envelope_ref, value)) => {
                if let Some(env_ref) = envelope_ref {
                    let normalized = env_ref
                        .trim()
                        .strip_prefix(SecretRef::SCHEME)
                        .unwrap_or(env_ref.trim())
                        .trim_start_matches('/')
                        .to_owned();
                    if normalized != old_ref {
                        bad.push(format!(
                            "{old_ref}: envelope ref mismatch (envelope says {normalized})"
                        ));
                        continue;
                    }
                }
                decrypted.push((old_ref, value));
            }
            Err(err) => bad.push(format!("{old_ref}: {err}")),
        }
    }
    if !bad.is_empty() {
        return Err(MigrateError::DecryptFailed(bad.join("; ")));
    }
    Ok(decrypted)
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

pub fn assign_names(old_refs: &[String], notes: &BTreeMap<String, NoteInfo>) -> RefMap {
    let mut map = RefMap::new();
    let mut used: HashSet<String> = HashSet::new();
    for old_ref in old_refs {
        let note = notes.get(old_ref);
        let labeled = note.is_some_and(|n| !n.label.trim().is_empty());
        let mut name = match note.map(|n| n.label.trim()).filter(|l| !l.is_empty()) {
            Some(label) => {
                let slug = slugify_label(label);
                if slug.is_empty() {
                    "v1-secret".to_owned()
                } else {
                    slug
                }
            }
            None => {
                if let Some(rest) = old_ref.strip_prefix("secret/").filter(|r| !r.is_empty()) {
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
