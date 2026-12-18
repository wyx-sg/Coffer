//! Pre-commit plaintext scanning, large-file detection and working-tree scan.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Stdio;

use coffer_domain::sync_layout::is_binary_bytes;
use coffer_domain::sync_plaintext::{PlaintextHit, scan_known_values, scan_text};
use coffer_ipc::SyncExcludedFile;
use zeroize::Zeroizing;

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::git;
use crate::sync::git::{TreeEntry, cat_blob};
use crate::sync::records::content_hash_hex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFinding {
    pub path: String,
    pub line: u32,
    pub kind: String,
    pub blob_hash: String,
}

#[derive(Debug, Clone, Default)]
pub struct StagedScanOutcome {
    pub findings: Vec<StagedFinding>,
    pub scanned_files: usize,
}

pub fn known_secret_values(secrets: &SecretStore) -> Vec<Zeroizing<Vec<u8>>> {
    let mut values = Vec::new();
    let Ok(list) = secrets.list() else {
        return values;
    };
    for uri in list {
        let name = uri.strip_prefix("secret://").unwrap_or(&uri);
        if let Ok(bytes) = secrets.get(name) {
            values.push(bytes);
        }
    }
    values
}

/// Scan staged text blobs that differ from `base`, returning hits without values.
pub fn scan_staged(
    vault: &Path,
    secrets: &SecretStore,
    allowed_hashes: &[String],
    staged: &BTreeMap<String, TreeEntry>,
    base: &BTreeMap<String, TreeEntry>,
) -> Result<StagedScanOutcome, String> {
    let values = known_secret_values(secrets);
    let allowed: BTreeSet<&str> = allowed_hashes.iter().map(String::as_str).collect();
    let mut outcome = StagedScanOutcome::default();
    for (path, entry) in staged {
        if let Some(old) = base.get(path) {
            if old.sha == entry.sha {
                continue;
            }
        }
        if path.starts_with(".coffer/") {
            continue;
        }
        let Ok(bytes) = cat_blob(vault, &entry.sha) else {
            continue;
        };
        if is_binary_bytes(&bytes) {
            continue;
        }
        outcome.scanned_files += 1;
        let content = String::from_utf8_lossy(&bytes);
        let blob_hash = content_hash_hex(&bytes);
        if allowed.contains(blob_hash.as_str()) {
            continue;
        }
        let mut hits: Vec<PlaintextHit> = scan_text(&content);
        hits.extend(scan_known_values(&content, &values));
        if hits.is_empty() {
            continue;
        }
        hits.sort();
        if let Some(first) = hits.first() {
            outcome.findings.push(StagedFinding {
                path: path.clone(),
                line: u32::try_from(first.line).unwrap_or(u32::MAX),
                kind: first.kind.clone(),
                blob_hash: blob_hash.clone(),
            });
        }
    }
    outcome.findings.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(outcome)
}

fn skip_large_walk(rel: &str, name: &str) -> bool {
    rel.starts_with(".git/")
        || rel.starts_with(".trash/")
        || name == ".DS_Store"
        || name == "__pycache__"
        || name == "node_modules"
        || name == "target"
        || name.ends_with(".tmp")
        || name.ends_with(".bak")
        || name.contains(".db")
}

fn walk_large(
    root: &Path,
    dir: &Path,
    limit: u64,
    allow_large: &BTreeSet<String>,
    out: &mut Vec<SyncExcludedFile>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        if skip_large_walk(&rel, &name) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            walk_large(root, &path, limit, allow_large, out)?;
        } else if file_type.is_file()
            && let Ok(meta) = fs::symlink_metadata(&path)
            && meta.is_file()
            && meta.len() > limit
            && !allow_large.contains(&rel)
        {
            out.push(SyncExcludedFile {
                path: rel,
                size: meta.len(),
            });
        }
    }
    Ok(())
}

/// Files larger than `limit_bytes` (skipped from sync unless allow-listed).
pub fn list_large_files(
    vault: &Path,
    limit_bytes: u64,
    allow_large: &[String],
) -> Result<Vec<SyncExcludedFile>, String> {
    let allow: BTreeSet<String> = allow_large.iter().cloned().collect();
    let mut out = Vec::new();
    walk_large(vault, vault, limit_bytes, &allow, &mut out)?;
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Read-only scan of current working-tree text files (for `coffer sync scan`).
pub fn scan_working_tree(
    paths: &CofferPaths,
    secrets: &SecretStore,
) -> Result<(Vec<StagedFinding>, usize), String> {
    let vault = paths.vault_dir();
    let values = known_secret_values(secrets);
    let mut findings = Vec::new();
    let mut scanned = 0usize;
    fn visit(
        root: &Path,
        dir: &Path,
        values: &[Zeroizing<Vec<u8>>],
        findings: &mut Vec<StagedFinding>,
        scanned: &mut usize,
    ) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" || name == ".trash" || name == "node_modules" || name == "target" {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if file_type.is_dir() {
                visit(root, &path, values, findings, scanned);
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            if is_binary_bytes(&bytes) {
                continue;
            }
            *scanned += 1;
            let content = String::from_utf8_lossy(&bytes);
            let mut hits = scan_text(&content);
            hits.extend(scan_known_values(&content, values));
            if let Some(first) = hits.first() {
                findings.push(StagedFinding {
                    path: rel,
                    line: u32::try_from(first.line).unwrap_or(u32::MAX),
                    kind: first.kind.clone(),
                    blob_hash: content_hash_hex(&bytes),
                });
            }
        }
    }
    visit(&vault, &vault, &values, &mut findings, &mut scanned);
    findings.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((findings, scanned))
}

/// Latest mtime (nanoseconds) under the vault, ignoring `.git` and `.trash`.
pub fn vault_mtime_ns(vault: &Path) -> u128 {
    fn walk(dir: &Path) -> u128 {
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        let mut max_mtime = 0u128;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" || name == ".trash" || name == "node_modules" || name == "target" {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if file_type.is_dir() {
                max_mtime = max_mtime.max(walk(&path));
            } else if file_type.is_file()
                && let Ok(meta) = fs::symlink_metadata(&path)
                && let Ok(modified) = meta.modified()
                && let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH)
            {
                max_mtime = max_mtime.max(duration.as_nanos());
            }
        }
        max_mtime
    }
    walk(vault)
}

/// Read-only scan of added lines across reachable Git history patches.
pub fn scan_history(
    paths: &CofferPaths,
    secrets: &SecretStore,
) -> Result<(Vec<StagedFinding>, usize), String> {
    let vault = paths.vault_dir();
    if !git::is_repo(&vault) || git::head_commit(&vault).is_none() {
        return Ok((Vec::new(), 0));
    }
    let values = known_secret_values(secrets);
    let mut cmd = git::make_command(
        &vault,
        &[
            "log".to_owned(),
            "--all".to_owned(),
            "-p".to_owned(),
            "--no-color".to_owned(),
            "--no-renames".to_owned(),
            "--unified=0".to_owned(),
        ],
    );
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to execute git log: {e}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "git log stdout unavailable".to_owned())?;
    let reader = BufReader::new(stdout);
    let mut current_path: Option<String> = None;
    let mut new_line: i64 = 0;
    let mut in_hunk = false;
    let mut paths_seen: BTreeSet<String> = BTreeSet::new();
    let mut findings: Vec<StagedFinding> = Vec::new();
    let max_lines = 2_000_000usize;
    for (index, line) in reader.lines().enumerate() {
        if index >= max_lines {
            break;
        }
        let Ok(line) = line else {
            continue;
        };
        if line.starts_with("diff --git ") {
            current_path = None;
            in_hunk = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("+++ b/") {
            let path = rest.trim().to_owned();
            if !path.is_empty() {
                paths_seen.insert(path.clone());
                current_path = Some(path);
            }
            continue;
        }
        if line.starts_with("+++ /dev/null") {
            current_path = None;
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@ ") {
            let plus = rest
                .split_whitespace()
                .find(|part| part.starts_with('+'))
                .map(|part| part.trim_start_matches('+'));
            new_line = plus
                .and_then(|spec| spec.split(',').next())
                .and_then(|num| num.parse::<i64>().ok())
                .unwrap_or(0);
            in_hunk = current_path.is_some() && new_line > 0;
            continue;
        }
        if !in_hunk {
            continue;
        }
        if let Some(added) = line.strip_prefix('+') {
            let mut hits = scan_text(added);
            hits.extend(scan_known_values(added, &values));
            if let Some(first) = hits.first() {
                if let Some(path) = current_path.as_ref() {
                    findings.push(StagedFinding {
                        path: path.clone(),
                        line: u32::try_from(new_line).unwrap_or(u32::MAX),
                        kind: first.kind.clone(),
                        blob_hash: content_hash_hex(added.as_bytes()),
                    });
                }
            }
            new_line = new_line.saturating_add(1);
        } else if line.starts_with(' ') {
            new_line = new_line.saturating_add(1);
        }
    }
    let _ = child.wait();
    findings.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    findings.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.kind == b.kind);
    Ok((findings, paths_seen.len()))
}
