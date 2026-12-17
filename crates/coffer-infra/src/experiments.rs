//! Local experiment flag storage (`local/experiments.toml`, 0600, never in vault git).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use coffer_domain::experiments::{EXPERIMENTS, find_experiment};
use coffer_ipc::{ExperimentItem, ExperimentListResponse};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExperimentError {
    #[error("unknown_experiment: {0}")]
    Unknown(String),
    #[error("experiments i/o error: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ExperimentsFile {
    #[serde(default)]
    flags: BTreeMap<String, bool>,
}

fn file_path(local_dir: &Path) -> std::path::PathBuf {
    local_dir.join("experiments.toml")
}

fn load(local_dir: &Path) -> ExperimentsFile {
    let path = file_path(local_dir);
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| toml::from_str::<ExperimentsFile>(&raw).ok())
        .unwrap_or_default()
}

fn save(local_dir: &Path, file: &ExperimentsFile) -> Result<(), ExperimentError> {
    fs::create_dir_all(local_dir).map_err(|e| ExperimentError::Io(e.to_string()))?;
    let rendered = toml::to_string_pretty(file).map_err(|e| ExperimentError::Io(e.to_string()))?;
    let path = file_path(local_dir);
    fs::write(&path, rendered).map_err(|e| ExperimentError::Io(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn item(
    spec: &coffer_domain::experiments::ExperimentSpec,
    file: &ExperimentsFile,
) -> ExperimentItem {
    let overridden = file.flags.contains_key(spec.key);
    ExperimentItem {
        key: spec.key.to_owned(),
        summary: spec.summary.to_owned(),
        default_enabled: spec.default_enabled,
        requires_restart: spec.requires_restart,
        enabled: file
            .flags
            .get(spec.key)
            .copied()
            .unwrap_or(spec.default_enabled),
        overridden,
    }
}

pub fn list_experiments(local_dir: &Path) -> ExperimentListResponse {
    let file = load(local_dir);
    ExperimentListResponse {
        experiments: EXPERIMENTS.iter().map(|spec| item(spec, &file)).collect(),
    }
}

pub fn set_experiment(
    local_dir: &Path,
    key: &str,
    enabled: Option<bool>,
) -> Result<ExperimentItem, ExperimentError> {
    let spec = find_experiment(key).ok_or_else(|| ExperimentError::Unknown(key.to_owned()))?;
    let mut file = load(local_dir);
    match enabled {
        Some(value) => {
            file.flags.insert(key.to_owned(), value);
        }
        None => {
            file.flags.remove(key);
        }
    }
    save(local_dir, &file)?;
    Ok(item(spec, &file))
}

pub fn is_experiment_enabled(local_dir: &Path, key: &str) -> bool {
    let spec = match find_experiment(key) {
        Some(s) => s,
        None => return false,
    };
    let file = load(local_dir);
    file.flags.get(key).copied().unwrap_or(spec.default_enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_closed_persists_overrides_and_rejects_unknown() {
        let dir = std::env::temp_dir().join(format!("coffer-exp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let listed = list_experiments(&dir);
        assert!(listed.experiments.iter().all(|e| !e.enabled));
        let updated = set_experiment(&dir, "proxy_task_path_routing", Some(true)).unwrap();
        assert!(updated.enabled && updated.overridden);
        assert!(is_experiment_enabled(&dir, "proxy_task_path_routing"));
        let reset = set_experiment(&dir, "proxy_task_path_routing", None).unwrap();
        assert!(!reset.enabled && !reset.overridden);
        assert!(matches!(
            set_experiment(&dir, "auto_backup_runs_db", Some(true)),
            Err(ExperimentError::Unknown(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }
}
