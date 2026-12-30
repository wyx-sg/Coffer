//! Git subprocess safety guards: process-group termination and strict `.git/config` allowlist.

use std::path::Path;

use crate::sync::git::GitError;

#[cfg(unix)]
pub(crate) fn kill_process_group(pid: u32) {
    if let Ok(pgid) = libc::pid_t::try_from(pid)
        && pgid > 0
    {
        // SAFETY: `pgid` is a positive process group ID created by `process_group(0)` on this child.
        #[allow(unsafe_code)]
        unsafe {
            let _ = libc::killpg(pgid, libc::SIGKILL);
        }
    }
}

fn config_err(path: &Path, reason: impl std::fmt::Display) -> GitError {
    GitError::Failed {
        code: -1,
        message: format!("unsafe git config ({reason}) in {}", path.display()),
    }
}

fn is_allowed_section_key(section: &str, key: &str) -> bool {
    match section {
        "core" => matches!(
            key,
            "repositoryformatversion"
                | "filemode"
                | "bare"
                | "logallrefupdates"
                | "ignorecase"
                | "precomposeunicode"
                | "autocrlf"
                | "safecrlf"
                | "eol"
                | "quotepath"
                | "symlinks"
                | "excludesfile"
                | "compression"
                | "loosecompression"
        ),
        "remote" => matches!(key, "url" | "fetch" | "push" | "mirror" | "tagopt"),
        "branch" => matches!(
            key,
            "remote" | "merge" | "rebase" | "pushremote" | "autosetupmerge" | "autosetuprebase"
        ),
        "user" => matches!(key, "name" | "email" | "signingkey"),
        "gpg" => key == "format",
        "gpg.ssh" => key == "allowedsignersfile",
        "commit" => key == "gpgsign",
        "init" => key == "defaultbranch",
        "merge" => matches!(key, "ff" | "conflictstyle" | "renamelimit"),
        "pull" => matches!(key, "rebase" | "ff"),
        "push" => matches!(key, "default" | "autosetupremote"),
        "fetch" => matches!(key, "prune" | "prunetags" | "fsckobjects"),
        "transfer" | "receive" => matches!(key, "fsckobjects" | "denycurrentbranch"),
        "pack" => matches!(key, "window" | "depth" | "threads" | "windowmemory"),
        "extensions" => matches!(key, "objectformat" | "refstorage"),
        _ => false,
    }
}

fn parse_section_header(trimmed: &str) -> Option<String> {
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    // Reject inline key=value after `]` (e.g. `[filter "x"] clean = ...`).
    if !trimmed[close + 1..].trim().is_empty() {
        return None;
    }
    let inside = trimmed[1..close].trim();
    if inside.is_empty() {
        return None;
    }
    let lower = inside.to_ascii_lowercase();
    if lower.starts_with("include") {
        return None;
    }
    let (name, sub) = match inside.split_once(|c: char| c.is_ascii_whitespace()) {
        Some((n, rest)) => (
            n.to_ascii_lowercase(),
            rest.trim().trim_matches('"').to_ascii_lowercase(),
        ),
        None => (lower, String::new()),
    };
    if name == "gpg" && sub == "ssh" {
        return Some("gpg.ssh".to_owned());
    }
    if name == "gpg" && !sub.is_empty() {
        return None;
    }
    Some(name)
}

fn reject_symlink(path: &Path) -> Result<(), GitError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(config_err(path, "symlink rejected")),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(config_err(path, format!("unreadable metadata: {err}"))),
    }
}

fn read_regular_if_exists(path: &Path) -> Result<Option<String>, GitError> {
    reject_symlink(path)?;
    match std::fs::read_to_string(path) {
        Ok(raw) => Ok(Some(raw)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(config_err(path, format!("unreadable file: {err}"))),
    }
}

/// Strictly allowlist `<vault>/.git/config` sections/keys and reject gitfiles, symlinks,
/// `.git/config.worktree`, and non-empty `.git/info/attributes` so same-UID tampering
/// cannot execute hooks/filters/includes.
pub(crate) fn validate_repo_config(cwd: &Path) -> Result<(), GitError> {
    let dot_git = cwd.join(".git");
    match std::fs::symlink_metadata(&dot_git) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(config_err(&dot_git, format!("unreadable .git: {err}"))),
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            return Err(config_err(&dot_git, "gitfile or symlink .git is forbidden"));
        }
        Ok(_) => {}
    }
    let worktree_cfg = dot_git.join("config.worktree");
    match std::fs::symlink_metadata(&worktree_cfg) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err(config_err(&worktree_cfg, "config.worktree is forbidden")),
    }
    let info_dir = dot_git.join("info");
    reject_symlink(&info_dir)?;
    let info_attrs = info_dir.join("attributes");
    if let Some(raw) = read_regular_if_exists(&info_attrs)?
        && raw
            .lines()
            .any(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
    {
        return Err(config_err(&info_attrs, "non-empty .git/info/attributes"));
    }
    let config_path = dot_git.join("config");
    let Some(raw) = read_regular_if_exists(&config_path)? else {
        return Ok(());
    };
    let mut current_section: Option<String> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') {
            let Some(section) = parse_section_header(trimmed) else {
                return Err(config_err(
                    &config_path,
                    format!("unsafe section header '{trimmed}'"),
                ));
            };
            current_section = Some(section);
            continue;
        }
        let key = trimmed
            .split('=')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let allowed = current_section
            .as_deref()
            .is_some_and(|sec| is_allowed_section_key(sec, &key));
        if !allowed {
            return Err(config_err(
                &config_path,
                format!("unsafe executable key '{key}'"),
            ));
        }
    }
    Ok(())
}
