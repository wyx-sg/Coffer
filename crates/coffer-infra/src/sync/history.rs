//! Sync history from Git commits: list, detail, diff and execution-surface flags.

use std::path::Path;

use coffer_domain::sync_layout::is_binary_bytes;
use coffer_ipc::{
    SyncDiffResponse, SyncHistoryDetailResponse, SyncHistoryEntry, SyncHistoryFile,
    SyncHistoryResponse,
};

use crate::paths::CofferPaths;
use crate::sync::{SyncError, git, round_settle::git_err};

const MAX_DIFF_BYTES: usize = 524_288;

fn parse_trailer(body: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    body.lines()
        .find_map(|line| line.trim().strip_prefix(&prefix))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn conflict_ids(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|line| line.trim().strip_prefix("Coffer-Conflict:"))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect()
}

#[must_use]
pub fn is_exec_surface_path(path: &str) -> bool {
    matches!(path, "mcp.toml" | "providers.toml" | "skills.toml")
        || path.starts_with("http-tools/")
        || (path.starts_with("skills/")
            && (path.ends_with(".sh") || path.ends_with(".py") || path.ends_with(".js")))
}

fn exec_flag(path: &str, status: &str, mode: Option<&str>) -> Option<String> {
    if path == "mcp.toml" {
        return Some("MCP config changed".to_owned());
    }
    if path.starts_with("http-tools/") && status.starts_with('A') {
        return Some("New HTTP tool group".to_owned());
    }
    if path.starts_with("skills/") && mode == Some("100755") {
        return Some("executable skill script".to_owned());
    }
    if path.starts_with("skills/")
        && (path.ends_with(".sh") || path.ends_with(".py") || path.ends_with(".js"))
    {
        return Some("skill script".to_owned());
    }
    None
}

fn parent_of(vault: &Path, sha: &str) -> Option<String> {
    let out = git::run_ok(vault, &["rev-list", "--parents", "-n", "1", sha]).ok()?;
    out.split_whitespace().nth(1).map(str::to_owned)
}

fn changed_files(vault: &Path, sha: &str) -> Result<Vec<(String, String)>, SyncError> {
    let out = match parent_of(vault, sha) {
        Some(parent) => git::run_args(
            vault,
            &[
                "diff".to_owned(),
                "--name-status".to_owned(),
                "-z".to_owned(),
                "--no-renames".to_owned(),
                parent,
                sha.to_owned(),
            ],
        ),
        None => git::run_args(
            vault,
            &[
                "diff-tree".to_owned(),
                "--root".to_owned(),
                "--no-commit-id".to_owned(),
                "-r".to_owned(),
                "--name-status".to_owned(),
                "-z".to_owned(),
                "--no-renames".to_owned(),
                sha.to_owned(),
            ],
        ),
    }
    .map_err(git_err)?;
    if !out.success {
        return Err(SyncError::new(
            "sync_history_failed",
            out.stderr,
            "Inspect ~/.coffer/vault with Git",
        ));
    }
    let tokens: Vec<&str> = out.stdout.split('\0').collect();
    let mut result = Vec::new();
    let mut idx = 0usize;
    while idx + 1 < tokens.len() {
        let status = tokens.get(idx).copied().unwrap_or("").trim().to_owned();
        let path = tokens.get(idx + 1).copied().unwrap_or("").to_owned();
        idx += 2;
        if status.is_empty() || path.is_empty() {
            continue;
        }
        result.push((status, path));
    }
    Ok(result)
}

fn build_entry(
    vault: &Path,
    sha: &str,
    timestamp: i64,
    author: String,
    subject: String,
    body: String,
) -> Result<SyncHistoryEntry, SyncError> {
    let files = changed_files(vault, sha)?;
    let short_sha: String = sha.chars().take(7).collect();
    let sample_paths = files
        .iter()
        .map(|(_, path)| path.clone())
        .take(2)
        .collect::<Vec<_>>();
    Ok(SyncHistoryEntry {
        sha: sha.to_owned(),
        short_sha,
        timestamp,
        author,
        subject,
        machine: parse_trailer(&body, "Coffer-Machine"),
        actor: parse_trailer(&body, "Coffer-Actor"),
        round: parse_trailer(&body, "Coffer-Round"),
        files_changed: files.len(),
        sample_paths,
        exec_surface: files.iter().any(|(_, path)| is_exec_surface_path(path)),
        conflict_ids: conflict_ids(&body),
    })
}

pub fn list(
    paths: &CofferPaths,
    path_filter: Option<&str>,
    limit: usize,
    before: Option<i64>,
) -> Result<SyncHistoryResponse, SyncError> {
    let vault = paths.vault_dir();
    let head = git::head_commit(&vault);
    if head.is_none() {
        return Ok(SyncHistoryResponse {
            entries: Vec::new(),
            head: None,
        });
    }
    let limit = limit.clamp(1, 100);
    let max_count = format!("--max-count={}", limit.saturating_mul(2).max(limit));
    let format = "--format=%H%x1f%at%x1f%an%x1f%s%x1f%b%x1e";
    let mut args: Vec<String> = vec![
        "log".to_owned(),
        max_count,
        format.to_owned(),
        "--no-color".to_owned(),
    ];
    if let Some(filter) = path_filter.filter(|v| !v.trim().is_empty()) {
        args.push("--".to_owned());
        args.push(filter.trim().to_owned());
    }
    let out = git::run_args(&vault, &args).map_err(git_err)?;
    if !out.success {
        return Err(SyncError::new(
            "sync_history_failed",
            out.stderr,
            "Inspect ~/.coffer/vault with Git",
        ));
    }
    let mut entries = Vec::new();
    for record in out.stdout.split('\u{1e}') {
        let trimmed = record.trim_start_matches('\n');
        if trimmed.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = trimmed.split('\u{1f}').collect();
        if fields.len() < 5 {
            continue;
        }
        let sha = fields.first().copied().unwrap_or("").trim().to_owned();
        if sha.is_empty() {
            continue;
        }
        let timestamp = fields
            .get(1)
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(0);
        if before.is_some_and(|cutoff| timestamp >= cutoff) {
            continue;
        }
        let author = fields.get(2).copied().unwrap_or("").trim().to_owned();
        let subject = fields.get(3).copied().unwrap_or("").trim().to_owned();
        let body = fields.get(4).copied().unwrap_or("").to_owned();
        entries.push(build_entry(&vault, &sha, timestamp, author, subject, body)?);
        if entries.len() >= limit {
            break;
        }
    }
    Ok(SyncHistoryResponse { entries, head })
}

fn valid_sha(raw: &str) -> bool {
    let trimmed = raw.trim();
    (7..=40).contains(&trimmed.len()) && trimmed.chars().all(|c| c.is_ascii_hexdigit())
}

fn resolve_commit(vault: &Path, raw: &str) -> Result<String, SyncError> {
    if !valid_sha(raw) {
        return Err(SyncError::new(
            "invalid_commit",
            "Commit id must be 7-40 hex characters",
            "Pick a commit from Sync history",
        ));
    }
    git::rev_parse(vault, &format!("{}^0", raw.trim())).ok_or_else(|| {
        SyncError::new(
            "commit_not_found",
            format!("Commit {} was not found", raw.trim()),
            "Refresh Sync history",
        )
    })
}

fn safe_rel(raw: &str) -> Result<String, SyncError> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        return Err(SyncError::new(
            "invalid_path",
            "Path must not be empty",
            "Choose a file from history",
        ));
    }
    let mut parts = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            std::path::Component::Normal(part) => {
                let text = part.to_string_lossy();
                if text.starts_with('.') && text != ".gitignore" && !text.starts_with(".coffer") {
                    return Err(SyncError::new(
                        "invalid_path",
                        "Hidden paths are not allowed",
                        "Choose a file from history",
                    ));
                }
                parts.push(text.into_owned());
            }
            _ => {
                return Err(SyncError::new(
                    "invalid_path",
                    "Unsafe path",
                    "Choose a file from history",
                ));
            }
        }
    }
    Ok(parts.join("/"))
}

pub fn detail(paths: &CofferPaths, raw_sha: &str) -> Result<SyncHistoryDetailResponse, SyncError> {
    let vault = paths.vault_dir();
    let sha = resolve_commit(&vault, raw_sha)?;
    let meta = git::run_ok(
        &vault,
        &["show", "-s", "--format=%H%x1f%at%x1f%an%x1f%s%x1f%b", &sha],
    )
    .map_err(git_err)?;
    let fields: Vec<&str> = meta.split('\u{1f}').collect();
    let timestamp = fields
        .get(1)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let author = fields.get(2).copied().unwrap_or("").trim().to_owned();
    let subject = fields.get(3).copied().unwrap_or("").trim().to_owned();
    let body = fields.get(4).copied().unwrap_or("").to_owned();
    let entry = build_entry(&vault, &sha, timestamp, author, subject, body)?;
    let changes = changed_files(&vault, &sha)?;
    let mut files = Vec::new();
    for (status, path) in changes {
        let entry = git::ls_tree_path(&vault, &sha, &path).map_err(git_err)?;
        let binary = match &entry {
            Some(entry) => git::cat_blob(&vault, &entry.sha)
                .map(|bytes| is_binary_bytes(&bytes))
                .unwrap_or(false),
            None => false,
        };
        let flags = exec_flag(&path, &status, entry.as_ref().map(|e| e.mode.as_str()))
            .into_iter()
            .collect();
        files.push(SyncHistoryFile {
            path,
            status,
            binary,
            exec_flags: flags,
        });
    }
    Ok(SyncHistoryDetailResponse {
        entry,
        parent: parent_of(&vault, &sha),
        files,
    })
}

pub fn diff(
    paths: &CofferPaths,
    raw_sha: &str,
    raw_path: &str,
) -> Result<SyncDiffResponse, SyncError> {
    let vault = paths.vault_dir();
    let sha = resolve_commit(&vault, raw_sha)?;
    let path = safe_rel(raw_path)?;
    let entry = git::ls_tree_path(&vault, &sha, &path).map_err(git_err)?;
    let size_bytes = entry
        .as_ref()
        .and_then(|entry| git::cat_blob(&vault, &entry.sha).ok())
        .map(|bytes| u64::try_from(bytes.len()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    let binary = entry
        .as_ref()
        .and_then(|entry| git::cat_blob(&vault, &entry.sha).ok())
        .map(|bytes| is_binary_bytes(&bytes))
        .unwrap_or(false);
    if binary || size_bytes as usize > MAX_DIFF_BYTES {
        return Ok(SyncDiffResponse {
            sha,
            path,
            binary,
            size_bytes,
            diff: None,
            truncated: !binary,
        });
    }
    let parent = parent_of(&vault, &sha);
    let out = match parent {
        Some(parent) => {
            git::run_allow_fail(&vault, &["diff", "--no-color", &parent, &sha, "--", &path])
                .map_err(git_err)?
        }
        None => git::run_allow_fail(
            &vault,
            &["show", "--format=", "--no-color", &sha, "--", &path],
        )
        .map_err(git_err)?,
    };
    Ok(SyncDiffResponse {
        sha,
        path,
        binary: false,
        size_bytes,
        diff: Some(out.stdout),
        truncated: false,
    })
}
