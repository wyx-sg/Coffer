//! Optional human-readable secret labels/descriptions (`local/secret-meta.json`, 0600).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

static SECRET_META_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretMetaEntry {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
}

fn meta_path(local_dir: &Path) -> std::path::PathBuf {
    local_dir.join("secret-meta.json")
}

pub fn load_secret_meta(local_dir: &Path) -> BTreeMap<String, SecretMetaEntry> {
    fs::read_to_string(meta_path(local_dir))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_secret_meta(
    local_dir: &Path,
    meta: &BTreeMap<String, SecretMetaEntry>,
) -> std::io::Result<()> {
    let _guard = SECRET_META_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    save_secret_meta_unlocked(local_dir, meta)
}

fn save_secret_meta_unlocked(
    local_dir: &Path,
    meta: &BTreeMap<String, SecretMetaEntry>,
) -> std::io::Result<()> {
    let encoded = serde_json::to_vec_pretty(meta)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    crate::fs_atomic::write_0600_atomic(&meta_path(local_dir), &encoded)
}

pub fn set_secret_meta(
    local_dir: &Path,
    name: &str,
    label: Option<&str>,
    description: Option<&str>,
) -> std::io::Result<()> {
    let _guard = SECRET_META_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut meta = load_secret_meta(local_dir);
    let entry = meta.entry(name.to_owned()).or_default();
    if let Some(label) = label {
        entry.label = label.trim().chars().take(120).collect();
    }
    if let Some(description) = description {
        entry.description = description.trim().chars().take(500).collect();
    }
    if entry.label.is_empty() && entry.description.is_empty() {
        meta.remove(name);
    }
    save_secret_meta_unlocked(local_dir, &meta)
}

pub fn remove_secret_meta(local_dir: &Path, name: &str) {
    let _guard = SECRET_META_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut meta = load_secret_meta(local_dir);
    if meta.remove(name).is_some() {
        let _ = save_secret_meta_unlocked(local_dir, &meta);
    }
}
