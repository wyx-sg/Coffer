//! Verify remote commit signatures against local `trusted.toml` before merging.

use crate::paths::AxrelPaths;
use crate::sync::identity::ssh_pubkey_fingerprint;
use crate::sync::{SyncError, git, trust};

const RECORD_SEP: char = '\0';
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

fn valid_machine_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn parse_single_machine(raw: &str) -> Option<String> {
    let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next()?;
    if lines.next().is_some() || !valid_machine_id(first) {
        return None;
    }
    Some(first.to_owned())
}

/// Verify a single commit (`rev`, e.g. `"HEAD"`) is SSH-signed by a locally trusted machine key.
pub fn verify_single_commit(paths: &AxrelPaths, rev: &str) -> Result<(), SyncError> {
    let vault = paths.vault_dir();
    let trusted = trust::load_machines_verified(paths)?;
    let allowed = trust::write_allowed_signers(paths, &trusted)?;
    let args = vec![
        "-c".to_owned(),
        format!("gpg.ssh.allowedSignersFile={}", allowed.display()),
        "log".to_owned(),
        "-1".to_owned(),
        "-z".to_owned(),
        "--format=%H\u{1f}%G?\u{1f}%GK\u{1f}%(trailers:key=Axrel-Machine,valueonly)".to_owned(),
        rev.to_owned(),
    ];
    let out = git::run_args(&vault, &args).map_err(|err| {
        SyncError::new(
            "sync_git_failed",
            err.message(),
            "Check Git 2.40+ is installed and retry sync",
        )
    })?;
    if !out.success {
        return Err(unverified(format!("could not verify commit {rev}")));
    }
    let record = out
        .stdout
        .split(RECORD_SEP)
        .find(|r| !r.trim().is_empty())
        .ok_or_else(|| unverified(format!("commit {rev} not found")))?;
    let fields: Vec<&str> = record.splitn(4, FIELD_SEP).collect();
    let status = fields.get(1).copied().unwrap_or("").trim();
    if status != "G" {
        return Err(unverified(format!(
            "commit {rev} is not signed by a trusted machine key"
        )));
    }
    Ok(())
}

/// Verify every commit in `from..to` (or all reachable from `to` when `from`
/// is `None`) is SSH-signed by a locally trusted device key. Verification is
/// read-only: it never writes `trusted.toml` or adds untrusted descriptors to
/// `allowed_signers`.
pub fn verify_remote_commits(
    paths: &AxrelPaths,
    from: Option<&str>,
    to: &str,
) -> Result<(), SyncError> {
    if from == Some(to) {
        return Ok(());
    }
    let vault = paths.vault_dir();
    let trusted = trust::load_machines_verified(paths)?;
    let allowed = trust::write_allowed_signers(paths, &trusted)?;
    let range = match from.filter(|value| !value.trim().is_empty()) {
        Some(base) => format!("{base}..{to}"),
        None => to.to_owned(),
    };
    let args = vec![
        "-c".to_owned(),
        format!("gpg.ssh.allowedSignersFile={}", allowed.display()),
        "log".to_owned(),
        "-z".to_owned(),
        "--reverse".to_owned(),
        "--format=%H\u{1f}%G?\u{1f}%GK\u{1f}%(trailers:key=Axrel-Machine,valueonly)".to_owned(),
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
        let trailer = fields.get(3).copied().unwrap_or("");
        if commit.is_empty() {
            continue;
        }
        if status != "G" {
            return Err(unverified(format!(
                "commit {} is not signed by a trusted machine key",
                short(commit)
            )));
        }
        let raw_commit = git::run_ok(&vault, &["cat-file", "commit", commit]).map_err(|err| {
            SyncError::new(
                "sync_git_failed",
                err.message(),
                "Retry sync or inspect the remote repository",
            )
        })?;
        let header_block = raw_commit.split("\n\n").next().unwrap_or("");
        if !header_block.contains("\ngpgsig -----BEGIN SSH SIGNATURE-----") {
            return Err(unverified(format!(
                "commit {} does not carry an SSH signature header",
                short(commit)
            )));
        }
        let Some(machine_id) = parse_single_machine(trailer) else {
            return Err(unverified(format!(
                "commit {} has no valid Axrel-Machine trailer",
                short(commit)
            )));
        };
        let Some(expected_key) = trusted.get(&machine_id) else {
            return Err(unverified(format!(
                "commit {} was signed by unknown machine {machine_id}; approve it via pairing first",
                short(commit)
            )));
        };
        let Some(expected_fp) = ssh_pubkey_fingerprint(expected_key) else {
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
    }
    Ok(())
}
