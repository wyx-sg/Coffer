//! Synced conflict records, local holds, join plan and apply-stash helpers.

use std::fs;
use std::path::{Component, Path, PathBuf};

use axrel_ipc::{SyncConflictSide, SyncConflictView, SyncHoldView};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::paths::AxrelPaths;
use crate::sync::state::{now_epoch, random_id};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictRecord {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub kept: SyncConflictSide,
    pub other: SyncConflictSide,
    #[serde(default)]
    pub base_blob: String,
    #[serde(default)]
    pub created_by_round: String,
    #[serde(default)]
    pub created_at: i64,
}

impl ConflictRecord {
    #[must_use]
    pub fn to_view(&self) -> SyncConflictView {
        SyncConflictView {
            id: self.id.clone(),
            path: self.path.clone(),
            kind: self.kind.clone(),
            kept: self.kept.clone(),
            other: self.other.clone(),
            base_blob: (!self.base_blob.trim().is_empty()).then(|| self.base_blob.clone()),
            created_by_round: self.created_by_round.clone(),
            created_at: self.created_at,
        }
    }
}

pub fn new_conflict_id() -> String {
    random_id("c")
}

pub fn conflicts_dir(vault: &Path) -> PathBuf {
    vault.join(".axrel").join("conflicts")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

pub fn conflict_path(vault: &Path, id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| conflicts_dir(vault).join(format!("{id}.toml")))
}

pub fn write_conflict(vault: &Path, record: &ConflictRecord) -> Result<(), String> {
    let path = conflict_path(vault, &record.id).ok_or_else(|| "invalid conflict id".to_owned())?;
    let text = toml::to_string(record).map_err(|e| e.to_string())?;
    crate::fs_atomic::write_0600_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())
}

pub fn read_conflict(vault: &Path, id: &str) -> Option<ConflictRecord> {
    let path = conflict_path(vault, id)?;
    let raw = fs::read_to_string(path).ok()?;
    toml::from_str::<ConflictRecord>(&raw).ok()
}

pub fn remove_conflict(vault: &Path, id: &str) -> Result<bool, String> {
    let Some(path) = conflict_path(vault, id) else {
        return Err("invalid conflict id".to_owned());
    };
    if !path.exists() {
        return Ok(false);
    }
    fs::remove_file(path).map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn list_conflicts(vault: &Path) -> Vec<ConflictRecord> {
    let Ok(entries) = fs::read_dir(conflicts_dir(vault)) else {
        return Vec::new();
    };
    let mut records: Vec<ConflictRecord> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                return None;
            }
            let raw = fs::read_to_string(path).ok()?;
            toml::from_str::<ConflictRecord>(&raw).ok()
        })
        .collect();
    records.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    records
}

pub fn save_conflict_undo(
    paths: &AxrelPaths,
    id: &str,
    record: &ConflictRecord,
) -> Result<(), String> {
    if conflict_path(&paths.vault_dir(), id).is_none() {
        return Err("invalid conflict id".to_owned());
    }
    let text = serde_json::to_string(record).map_err(|e| e.to_string())?;
    crate::fs_atomic::write_0600_atomic(
        &paths.sync_undo_dir().join(format!("{id}.json")),
        text.as_bytes(),
    )
    .map_err(|e| e.to_string())
}

pub fn read_conflict_undo(paths: &AxrelPaths, id: &str) -> Option<ConflictRecord> {
    conflict_path(&paths.vault_dir(), id)?;
    let raw = fs::read_to_string(paths.sync_undo_dir().join(format!("{id}.json"))).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn remove_conflict_undo(paths: &AxrelPaths, id: &str) -> Result<(), String> {
    if conflict_path(&paths.vault_dir(), id).is_none() {
        return Err("invalid conflict id".to_owned());
    }
    let path = paths.sync_undo_dir().join(format!("{id}.json"));
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.to_string()),
    }
}

pub fn create_conflict_record(
    path: &str,
    kind: &str,
    kept: SyncConflictSide,
    other: SyncConflictSide,
    base_blob: Option<String>,
    round_id: &str,
) -> ConflictRecord {
    ConflictRecord {
        id: new_conflict_id(),
        path: path.to_owned(),
        kind: kind.to_owned(),
        kept,
        other,
        base_blob: base_blob.unwrap_or_default(),
        created_by_round: round_id.to_owned(),
        created_at: now_epoch(),
    }
}

pub fn stable_hold_id(
    kind: &str,
    paths: &[String],
    line: Option<u32>,
    blob: Option<&str>,
) -> String {
    let mut sorted = paths.to_vec();
    sorted.sort();
    let mut hasher = Sha256::new();
    hasher.update(kind.as_bytes());
    hasher.update(b"|");
    for path in &sorted {
        hasher.update(path.as_bytes());
        hasher.update(b"|");
    }
    if let Some(line) = line {
        hasher.update(line.to_string().as_bytes());
    }
    hasher.update(b"|");
    hasher.update(blob.unwrap_or("").as_bytes());
    let digest = hasher.finalize();
    let short: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("h_{short}")
}

fn valid_hold_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

pub fn holds_dir(paths: &AxrelPaths) -> PathBuf {
    paths.sync_holds_dir()
}

pub fn list_holds(paths: &AxrelPaths) -> Vec<SyncHoldView> {
    let Ok(entries) = fs::read_dir(holds_dir(paths)) else {
        return Vec::new();
    };
    let mut holds: Vec<SyncHoldView> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                return None;
            }
            let raw = fs::read_to_string(path).ok()?;
            serde_json::from_str::<SyncHoldView>(&raw).ok()
        })
        .collect();
    holds.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    holds
}

pub fn read_hold(paths: &AxrelPaths, id: &str) -> Option<SyncHoldView> {
    if !valid_hold_id(id) {
        return None;
    }
    let raw = fs::read_to_string(holds_dir(paths).join(format!("{id}.json"))).ok()?;
    serde_json::from_str::<SyncHoldView>(&raw).ok()
}

pub fn save_hold(paths: &AxrelPaths, hold: &SyncHoldView) -> Result<(), String> {
    static HOLD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = HOLD_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let text = serde_json::to_string_pretty(hold).map_err(|e| e.to_string())?;
    crate::fs_atomic::write_0600_atomic(
        &holds_dir(paths).join(format!("{}.json", hold.id)),
        text.as_bytes(),
    )
    .map_err(|e| e.to_string())
}

pub fn remove_hold(paths: &AxrelPaths, id: &str) -> Result<bool, String> {
    if !valid_hold_id(id) {
        return Err("invalid hold id".to_owned());
    }
    let path = holds_dir(paths).join(format!("{id}.json"));
    if !path.exists() {
        return Ok(false);
    }
    fs::remove_file(path).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Insert or refresh a deterministic hold so repeated rounds do not duplicate it.
pub fn upsert_hold(paths: &AxrelPaths, mut hold: SyncHoldView) -> Result<SyncHoldView, String> {
    hold.id = stable_hold_id(&hold.kind, &hold.paths, hold.line, hold.blob.as_deref());
    hold.count = hold.paths.len();
    if let Some(existing) = read_hold(paths, &hold.id) {
        hold.created_at = existing.created_at;
        hold.message = existing.message;
        hold.detail = existing.detail;
    } else {
        hold.created_at = now_epoch();
    }
    save_hold(paths, &hold)?;
    Ok(hold)
}

/// Keep only holds whose id is present in `keep_ids` for the given kinds.
pub fn prune_holds(paths: &AxrelPaths, kinds: &[&str], keep_ids: &[String]) -> Result<(), String> {
    for hold in list_holds(paths) {
        if kinds.contains(&hold.kind.as_str()) && !keep_ids.contains(&hold.id) {
            let _ = remove_hold(paths, &hold.id);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinPlan {
    pub plan_id: String,
    pub url: String,
    pub display_url: String,
    pub branch: String,
    pub remote_tip: String,
    pub vault_id: String,
    pub key_state: String,
    pub machine_count: usize,
    pub created_at: i64,
}

pub fn save_join_plan(paths: &AxrelPaths, plan: &JoinPlan) -> Result<(), String> {
    static JOIN_PLAN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = JOIN_PLAN_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let text = serde_json::to_string_pretty(plan).map_err(|e| e.to_string())?;
    crate::fs_atomic::write_0600_atomic(&paths.sync_join_plan_path(), text.as_bytes())
        .map_err(|e| e.to_string())
}

pub fn load_join_plan(paths: &AxrelPaths) -> Option<JoinPlan> {
    let raw = fs::read_to_string(paths.sync_join_plan_path()).ok()?;
    serde_json::from_str::<JoinPlan>(&raw).ok()
}

pub fn write_apply_stash(
    paths: &AxrelPaths,
    round_id: &str,
    rel_path: &str,
    bytes: &[u8],
) -> Result<Option<PathBuf>, String> {
    let mut normalized = PathBuf::new();
    for comp in Path::new(rel_path).components() {
        match comp {
            Component::Normal(part) => normalized.push(part),
            _ => return Err("unsafe stash path".to_owned()),
        }
    }
    let target = paths.sync_stash_dir().join(round_id).join(normalized);
    crate::fs_atomic::write_0600_atomic(&target, bytes).map_err(|e| e.to_string())?;
    Ok(Some(target))
}

pub fn content_hash_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn recover_aborted_apply_stash(paths: &AxrelPaths) -> Result<usize, crate::sync::SyncError> {
    let Ok(rounds) = fs::read_dir(paths.sync_stash_dir()) else {
        return Ok(0);
    };
    let (vault, tmp_dir) = (paths.vault_dir(), paths.sync_dir().join("tmp"));
    let mut restored = 0usize;
    for round_dir in rounds.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let mut stack = vec![round_dir.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(children) = fs::read_dir(&dir) else {
                continue;
            };
            for p in children.flatten().map(|c| c.path()) {
                if p.is_dir() {
                    stack.push(p);
                } else if p.is_file()
                    && let Ok(rel) = p.strip_prefix(&round_dir)
                {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    if let Ok(full) = crate::sync::safe_path::safe_join(&vault, &rel_str)
                        && let Ok(bytes) = fs::read(&p)
                    {
                        if let Some(parent) = full.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        if crate::sync::round_apply::write_regular_atomic(
                            &full,
                            &bytes,
                            "100644",
                            &tmp_dir,
                            rel_str.starts_with("secrets/"),
                        )
                        .is_ok()
                        {
                            restored += 1;
                        }
                    }
                }
            }
        }
        let _ = fs::remove_dir_all(&round_dir);
    }
    Ok(restored)
}
