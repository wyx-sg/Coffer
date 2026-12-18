use crate::paths::CofferPaths;
use coffer_domain::sync_layout::{DEFAULT_MAX_FILE_SIZE, parse_size_bytes};
use coffer_ipc::{SyncLastRound, SyncRemoteInfo};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
pub const GITIGNORE_START: &str = "# >>> coffer managed";
pub const GITIGNORE_END: &str = "# <<< coffer managed";
pub fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
pub fn random_id(prefix: &str) -> String {
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}_{hex}")
}
pub fn platform_string() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}
pub fn default_machine_name() -> String {
    let output = Command::new("hostname").output().ok();
    let name = output
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().trim_end_matches(".local").to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "This Mac".to_owned());
    name.chars().take(80).collect()
}

#[derive(Debug, Clone, Default)]
pub struct SyncLocalState {
    pub machine_id: String,
    pub remote: Option<String>,
    pub branch: String,
    pub last_seen_remote_tip: Option<String>,
    pub auto_sync: bool,
    pub paused: bool,
    pub paused_until: Option<i64>,
    pub consecutive_failures: u32,
    pub last_round: Option<SyncLastRound>,
    pub last_synced_at: Option<i64>,
    pub behind: usize,
    pub last_error_code: Option<String>,
    pub last_error_detail: Option<String>,
    pub remote_check: Option<SyncRemoteInfo>,
    pub deletion_allow_outbound: Vec<String>,
    pub deletion_allow_inbound: Vec<String>,
    pub keep_local_inbound: Vec<String>,
    pub plaintext_allow_hashes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct StateFile {
    #[serde(default)]
    machine_id: String,
    #[serde(default)]
    remote: String,
    #[serde(default)]
    branch: String,
    #[serde(default)]
    last_seen_remote_tip: String,
    #[serde(default)]
    auto_sync: bool,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    paused_until: i64,
    #[serde(default)]
    consecutive_failures: u32,
    #[serde(default)]
    last_round_json: String,
    #[serde(default)]
    last_synced_at: i64,
    #[serde(default)]
    behind: usize,
    #[serde(default)]
    last_error_code: String,
    #[serde(default)]
    last_error_detail: String,
    #[serde(default)]
    remote_check_json: String,
    #[serde(default)]
    deletion_allow_outbound: Vec<String>,
    #[serde(default)]
    deletion_allow_inbound: Vec<String>,
    #[serde(default)]
    keep_local_inbound: Vec<String>,
    #[serde(default)]
    plaintext_allow_hashes: Vec<String>,
}

fn non_empty(value: String) -> Option<String> {
    (!value.trim().is_empty()).then_some(value)
}

pub fn load_state(paths: &CofferPaths) -> SyncLocalState {
    let raw = fs::read_to_string(paths.sync_state_path()).unwrap_or_default();
    let file: StateFile = toml::from_str(&raw).unwrap_or_default();
    let last_round = serde_json::from_str::<SyncLastRound>(&file.last_round_json).ok();
    let remote_check = if file.remote_check_json.trim().is_empty() {
        None
    } else {
        serde_json::from_str::<SyncRemoteInfo>(&file.remote_check_json).ok()
    };
    SyncLocalState {
        machine_id: file.machine_id,
        remote: non_empty(file.remote),
        branch: if file.branch.trim().is_empty() {
            "main".to_owned()
        } else {
            file.branch
        },
        last_seen_remote_tip: non_empty(file.last_seen_remote_tip),
        auto_sync: file.auto_sync,
        paused: file.paused,
        paused_until: (file.paused_until > 0).then_some(file.paused_until),
        consecutive_failures: file.consecutive_failures,
        last_round,
        last_synced_at: (file.last_synced_at > 0).then_some(file.last_synced_at),
        behind: file.behind,
        last_error_code: non_empty(file.last_error_code),
        last_error_detail: non_empty(file.last_error_detail),
        remote_check,
        deletion_allow_outbound: file.deletion_allow_outbound,
        deletion_allow_inbound: file.deletion_allow_inbound,
        keep_local_inbound: file.keep_local_inbound,
        plaintext_allow_hashes: file.plaintext_allow_hashes,
    }
}

pub fn save_state(paths: &CofferPaths, state: &SyncLocalState) -> Result<(), String> {
    fs::create_dir_all(paths.sync_dir()).map_err(|e| e.to_string())?;
    let file = StateFile {
        machine_id: state.machine_id.clone(),
        remote: state.remote.clone().unwrap_or_default(),
        branch: state.branch.clone(),
        last_seen_remote_tip: state.last_seen_remote_tip.clone().unwrap_or_default(),
        auto_sync: state.auto_sync,
        paused: state.paused,
        paused_until: state.paused_until.unwrap_or(0),
        consecutive_failures: state.consecutive_failures,
        last_round_json: state
            .last_round
            .as_ref()
            .and_then(|round| serde_json::to_string(round).ok())
            .unwrap_or_default(),
        last_synced_at: state.last_synced_at.unwrap_or(0),
        behind: state.behind,
        last_error_code: state.last_error_code.clone().unwrap_or_default(),
        last_error_detail: state.last_error_detail.clone().unwrap_or_default(),
        remote_check_json: state
            .remote_check
            .as_ref()
            .and_then(|info| serde_json::to_string(info).ok())
            .unwrap_or_default(),
        deletion_allow_outbound: state.deletion_allow_outbound.clone(),
        deletion_allow_inbound: state.deletion_allow_inbound.clone(),
        keep_local_inbound: state.keep_local_inbound.clone(),
        plaintext_allow_hashes: state.plaintext_allow_hashes.clone(),
    };
    let text = toml::to_string(&file).map_err(|e| e.to_string())?;
    let target = paths.sync_state_path();
    let temp = target.with_extension("toml.tmp");
    fs::write(&temp, text).map_err(|e| e.to_string())?;
    fs::rename(&temp, &target).map_err(|e| e.to_string())
}

pub fn ensure_machine_id(_paths: &CofferPaths, state: &mut SyncLocalState) -> String {
    if state.machine_id.trim().is_empty() {
        state.machine_id = random_id("m");
    }
    state.machine_id.clone()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultMeta {
    pub format: i64,
    pub vault_id: String,
    pub key_fingerprint: String,
    #[serde(default)]
    pub created_at: String,
}

pub fn vault_meta_path(vault: &Path) -> PathBuf {
    vault.join(".coffer").join("vault.toml")
}

pub fn read_vault_meta(vault: &Path) -> Option<VaultMeta> {
    let raw = fs::read_to_string(vault_meta_path(vault)).ok()?;
    toml::from_str::<VaultMeta>(&raw).ok()
}

pub fn write_vault_meta(vault: &Path, meta: &VaultMeta) -> Result<(), String> {
    let path = vault_meta_path(vault);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = toml::to_string(meta).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

pub fn ensure_vault_meta(
    vault: &Path,
    local_key_fingerprint: &str,
) -> Result<(VaultMeta, bool), String> {
    if let Some(meta) = read_vault_meta(vault) {
        return Ok((meta, false));
    }
    let meta = VaultMeta {
        format: coffer_domain::sync_layout::SUPPORTED_VAULT_FORMAT,
        vault_id: random_id("v"),
        key_fingerprint: local_key_fingerprint.to_owned(),
        created_at: crate::sqlite_backup::format_rfc3339(now_epoch()),
    };
    write_vault_meta(vault, &meta)?;
    Ok((meta, true))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineFile {
    pub machine_id: String,
    pub name: String,
    pub platform: String,
    pub coffer_version: String,
    #[serde(default)]
    pub key_fingerprint: String,
    #[serde(default)]
    pub last_sync_at: i64,
}

pub fn machines_dir(vault: &Path) -> PathBuf {
    vault.join(".coffer").join("machines")
}

pub fn machine_path(vault: &Path, machine_id: &str) -> PathBuf {
    machines_dir(vault).join(format!("{machine_id}.toml"))
}

pub fn read_machine(vault: &Path, machine_id: &str) -> Option<MachineFile> {
    let raw = fs::read_to_string(machine_path(vault, machine_id)).ok()?;
    toml::from_str::<MachineFile>(&raw).ok()
}

pub fn write_machine(vault: &Path, machine: &MachineFile) -> Result<(), String> {
    let dir = machines_dir(vault);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.toml", machine.machine_id));
    let text = toml::to_string(machine).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

pub fn list_machines(vault: &Path) -> Vec<MachineFile> {
    let Ok(entries) = fs::read_dir(machines_dir(vault)) else {
        return Vec::new();
    };
    let mut machines: Vec<MachineFile> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                return None;
            }
            let raw = fs::read_to_string(path).ok()?;
            toml::from_str::<MachineFile>(&raw).ok()
        })
        .collect();
    machines.sort_by(|a, b| a.machine_id.cmp(&b.machine_id));
    machines
}

pub fn ensure_self_machine(
    paths: &CofferPaths,
    state: &mut SyncLocalState,
    local_key_fingerprint: &str,
) -> Result<MachineFile, String> {
    let machine_id = ensure_machine_id(paths, state);
    let vault = paths.vault_dir();
    if let Some(existing) = read_machine(&vault, &machine_id) {
        return Ok(existing);
    }
    let machine = MachineFile {
        machine_id,
        name: default_machine_name(),
        platform: platform_string(),
        coffer_version: env!("CARGO_PKG_VERSION").to_owned(),
        key_fingerprint: local_key_fingerprint.to_owned(),
        last_sync_at: 0,
    };
    write_machine(&vault, &machine)?;
    Ok(machine)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct VaultSyncConfig {
    #[serde(default)]
    pub max_file_size: String,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub allow_large: Vec<String>,
}

impl VaultSyncConfig {
    #[must_use]
    pub fn max_file_size_bytes(&self) -> u64 {
        parse_size_bytes(&self.max_file_size).unwrap_or(DEFAULT_MAX_FILE_SIZE)
    }
}

pub fn read_sync_config(vault: &Path) -> VaultSyncConfig {
    let raw = fs::read_to_string(vault.join(".coffer").join("sync.toml")).unwrap_or_default();
    let mut config: VaultSyncConfig = toml::from_str(&raw).unwrap_or_default();
    if config.max_file_size.trim().is_empty() {
        config.max_file_size = "10MB".to_owned();
    }
    config
}

/// Maintain the Coffer-managed `.gitignore` marker block (preserves user lines).
pub fn ensure_managed_gitignore(
    vault: &Path,
    extra_excludes: &[String],
    allow_large: &[String],
) -> Result<(), String> {
    let mut lines: Vec<String> = vec![
        ".DS_Store".to_owned(),
        "__pycache__/".to_owned(),
        "*.db*".to_owned(),
        "*.tmp".to_owned(),
        "*.bak".to_owned(),
        ".trash/".to_owned(),
    ];
    for item in extra_excludes.iter().chain(allow_large.iter()) {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !lines.iter().any(|l| l == trimmed) {
            lines.push(trimmed.to_owned());
        }
    }
    let path = vault.join(".gitignore");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let existing_lines: Vec<&str> = existing.lines().collect();
    let start_idx = existing_lines
        .iter()
        .position(|l| l.trim() == GITIGNORE_START);
    let end_idx = existing_lines
        .iter()
        .position(|l| l.trim() == GITIGNORE_END);
    let mut output = String::new();
    if let (Some(start), Some(end)) = (start_idx, end_idx) {
        if start < end {
            for line in existing_lines.get(..start).unwrap_or(&[]) {
                output.push_str(line);
                output.push('\n');
            }
            output.push_str(GITIGNORE_START);
            output.push('\n');
            for line in &lines {
                output.push_str(line);
                output.push('\n');
            }
            output.push_str(GITIGNORE_END);
            output.push('\n');
            for line in existing_lines.get(end + 1..).unwrap_or(&[]) {
                output.push_str(line);
                output.push('\n');
            }
        }
    }
    if output.is_empty() {
        output = existing.clone();
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(GITIGNORE_START);
        output.push('\n');
        for line in &lines {
            output.push_str(line);
            output.push('\n');
        }
        output.push_str(GITIGNORE_END);
        output.push('\n');
    }
    if output != existing || !path.exists() {
        fs::write(path, output).map_err(|e| e.to_string())?;
    }
    Ok(())
}
