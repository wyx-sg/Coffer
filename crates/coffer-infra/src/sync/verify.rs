//! Verify remote commit signatures against local `trusted.toml` before merging.

use std::collections::BTreeMap;

use crate::paths::CofferPaths;
use crate::sync::identity::ssh_pubkey_fingerprint;
use crate::sync::state::MachineFile;
use crate::sync::{SyncError, git, trust};

const RECORD_SEP: char = '\u{1e}';
const FIELD_SEP: char = '\u{1f}';

fn unverified(detail: impl Into<String>) -> SyncError {
    SyncError::new(
        "unverified_changes",
        format!("Unverified changes: {}", detail.into()),
        "Inspect the remote history before trusting unsigned or unknown machines",
    )
}

fn short(commit: &str) -> String {
    commit.chars().take(10).collect()
}

fn read_descriptors(vault: &std::path::Path, rev: &str) -> BTreeMap<String, MachineFile> {
    let mut out = BTreeMap::new();
    let Ok(entries) = git::ls_tree(vault, rev) else {
        return out;
    };
    for entry in entries {
        if !entry.path.starts_with(".coffer/machines/") || !entry.path.ends_with(".toml") {
            continue;
        }
        if let Ok(bytes) = git::cat_blob(vault, &entry.sha)
            && let Ok(machine) = toml::from_str::<MachineFile>(&String::from_utf8_lossy(&bytes))
        {
            out.insert(machine.machine_id.clone(), machine);
        }
    }
    out
}

fn trailer_machine(body: &str) -> Option<String> {
    body.lines().find_map(|line| {
        line.trim()
            .strip_prefix("Coffer-Machine:")
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    })
}

fn is_join_commit(body: &str) -> bool {
    body.lines()
        .next()
        .map(str::trim)
        .is_some_and(|subject| subject == "chore(sync): join vault")
}

/// Verify every commit in `from..to` (or all reachable from `to` when `from`
/// is `None`) is SSH-signed by a trusted device key. First-time join commits
/// pin the joining machine's descriptor key (TOFU onboarding).
pub fn verify_remote_commits(
    paths: &CofferPaths,
    from: Option<&str>,
    to: &str,
) -> Result<(), SyncError> {
    if from == Some(to) {
        return Ok(());
    }
    let vault = paths.vault_dir();
    let descriptors = read_descriptors(&vault, to);
    let mut trusted = trust::load_machines(paths);
    let allowed = trust::write_allowed_signers(paths, &trusted, &descriptors)?;
    let range = match from.filter(|value| !value.trim().is_empty()) {
        Some(base) => format!("{base}..{to}"),
        None => to.to_owned(),
    };
    let args = vec![
        "-c".to_owned(),
        format!("gpg.ssh.allowedSignersFile={}", allowed.display()),
        "log".to_owned(),
        "--reverse".to_owned(),
        format!("--format=%H{FIELD_SEP}%G?{FIELD_SEP}%GK{FIELD_SEP}%B{RECORD_SEP}"),
        range,
    ];
    let out = git::run_args(&vault, &args).map_err(|err| {
        SyncError::new(
            "sync_git_failed",
            err.message(),
            "Check Git 2.40+ is installed and retry sync",
        )
    })?;
    if !out.success {
        return Err(SyncError::new(
            "sync_git_failed",
            format!("Could not inspect remote signatures: {}", out.stderr),
            "Retry sync or inspect the remote repository",
        ));
    }
    for record in out
        .stdout
        .split(RECORD_SEP)
        .filter(|r| !r.trim().is_empty())
    {
        let fields: Vec<&str> = record.splitn(4, FIELD_SEP).collect();
        let commit = fields.first().copied().unwrap_or("").trim();
        let status = fields.get(1).copied().unwrap_or("").trim();
        let key_fp = fields.get(2).copied().unwrap_or("").trim();
        let body = fields.get(3).copied().unwrap_or("");
        if commit.is_empty() {
            continue;
        }
        if status != "G" {
            return Err(unverified(format!(
                "commit {} is not signed by a trusted machine key",
                short(commit)
            )));
        }
        let Some(machine_id) = trailer_machine(body) else {
            return Err(unverified(format!(
                "commit {} has no Coffer-Machine trailer",
                short(commit)
            )));
        };
        let descriptor_key = descriptors
            .get(&machine_id)
            .map(|machine| machine.device_pubkey.clone())
            .filter(|key| !key.trim().is_empty());
        let trusted_key = trusted.get(&machine_id).cloned();
        let Some(expected_key) = trusted_key.clone().or(descriptor_key.clone()) else {
            return Err(unverified(format!(
                "commit {} was signed by unknown machine {machine_id}",
                short(commit)
            )));
        };
        let Some(expected_fp) = ssh_pubkey_fingerprint(&expected_key) else {
            return Err(unverified(format!(
                "machine {machine_id} has an invalid device public key"
            )));
        };
        if key_fp != expected_fp {
            return Err(unverified(format!(
                "commit {} signature does not match machine {machine_id}",
                short(commit)
            )));
        }
        if trusted_key.is_none() {
            let join_descriptor = descriptor_key.is_some() && is_join_commit(body);
            if !join_descriptor {
                return Err(unverified(format!(
                    "machine {machine_id} is not trusted on this Mac; approve it via pairing first"
                )));
            }
            trust::trust_machine(paths, &machine_id, &expected_key)?;
            trusted.insert(machine_id, expected_key);
        }
    }
    Ok(())
}
