//! Sync layout constants and pure path/content classification helpers.

use std::path::{Component, Path};

pub const SUPPORTED_VAULT_FORMAT: i64 = 2;
pub const DEFAULT_MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;

/// Logical area used by the deletion breaker.
#[must_use]
pub fn area_of(path: &str) -> &'static str {
    let trimmed = path.trim_start_matches('/');
    let first = trimmed.split('/').next().unwrap_or("");
    match first {
        "skills" => "skills",
        "knowledge" => "knowledge",
        "http-tools" => "http-tools",
        "tools" => "tools",
        "instructions" => "instructions",
        "secrets" => "secrets",
        ".coffer" => "metadata",
        _ => "root-config",
    }
}

/// Parse human sizes such as `10MB`, `512KB`, `1GiB` or plain bytes.
#[must_use]
pub fn parse_size_bytes(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let split_at = trimmed
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit() && *c != '.')
        .map_or(trimmed.len(), |(idx, _)| idx);
    let number = trimmed.get(..split_at)?.trim().parse::<f64>().ok()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    let unit = trimmed.get(split_at..)?.trim().to_ascii_lowercase();
    let multiplier: u64 = match unit.as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        _ => return None,
    };
    let bytes = number * multiplier as f64;
    if bytes < 0.0 || bytes > u64::MAX as f64 {
        return None;
    }
    Some(bytes.round() as u64)
}

#[must_use]
pub fn is_binary_bytes(bytes: &[u8]) -> bool {
    let probe_len = bytes.len().min(8192);
    bytes
        .get(..probe_len)
        .is_some_and(|slice| slice.contains(&0))
}

fn authority_has_userinfo(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = rest.get(..authority_end)?;
    let (userinfo, host_and_port) = authority.split_once('@')?;
    Some((
        scheme.to_ascii_lowercase(),
        format!("{userinfo}|{host_and_port}"),
    ))
}

/// Validate a Git remote URL. Only `https://`, `ssh://`, scp-style
/// `user@host:path`, and absolute local paths are accepted. Leading `-`,
/// remote-helper schemes (`ext::`, `fd::`), embedded credentials, control
/// characters and whitespace are rejected.
pub fn validate_remote_url(raw: &str) -> Result<(), String> {
    let trimmed = raw;
    if trimmed.is_empty() {
        return Err("remote URL must not be empty".to_owned());
    }
    if trimmed.len() > 2048 || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("remote URL contains invalid whitespace or control characters".to_owned());
    }
    if trimmed.starts_with('-') {
        return Err("remote URL must not start with '-'".to_owned());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("ext::") || lower.starts_with("fd::") || lower.contains("::") {
        return Err("remote URL must not use a Git remote helper".to_owned());
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let scheme_lower = scheme.to_ascii_lowercase();
        if scheme_lower != "https" && scheme_lower != "ssh" {
            return Err("remote URL must use https:// or ssh://".to_owned());
        }
        if rest.is_empty() || rest.starts_with('/') {
            return Err("remote URL host must not be empty".to_owned());
        }
        if let Some((scheme, parts)) = authority_has_userinfo(trimmed) {
            let (userinfo, _host) = parts.split_once('|').unwrap_or(("", ""));
            if matches!(scheme.as_str(), "http" | "https" | "git") || userinfo.contains(':') {
                return Err(
                    "remote URL must not contain credentials (user:token@); use SSH or git credential helper"
                        .to_owned(),
                );
            }
        }
        return Ok(());
    }
    if trimmed.starts_with('/') {
        if Path::new(trimmed)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err("remote path must not contain '..'".to_owned());
        }
        return Ok(());
    }
    // scp-style `user@host:path`: reject credential-like forms.
    if let Some((user, rest)) = trimmed.split_once('@') {
        let Some((host, path)) = rest.split_once(':') else {
            return Err(
                "remote URL must be https://, ssh://, user@host:path or an absolute path"
                    .to_owned(),
            );
        };
        let user_ok = !user.is_empty()
            && !user.contains('/')
            && !user.contains(':')
            && !user.starts_with('-');
        let host_ok = !host.is_empty() && !host.starts_with('-') && !host.contains('/');
        let path_ok = !path.is_empty() && !path.starts_with('-');
        if user_ok && host_ok && path_ok {
            return Ok(());
        }
        return Err("remote URL must not contain credentials; use SSH key auth".to_owned());
    }
    Err("remote URL must be https://, ssh://, user@host:path or an absolute path".to_owned())
}

/// Validate a branch name used in Git refspecs.
pub fn validate_branch_name(raw: &str) -> Result<(), String> {
    let trimmed = raw;
    if trimmed.is_empty() || trimmed.len() > 255 {
        return Err("branch name must not be empty".to_owned());
    }
    if trimmed.starts_with('-') || trimmed.starts_with(':') || trimmed.contains("..") {
        return Err("branch name contains an unsafe prefix or sequence".to_owned());
    }
    if trimmed.chars().any(|c| {
        c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
    }) {
        return Err("branch name contains invalid characters".to_owned());
    }
    if trimmed.contains("//")
        || trimmed.contains("@{")
        || trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.ends_with('.')
        || trimmed.ends_with(".lock")
    {
        return Err("branch name is malformed".to_owned());
    }
    Ok(())
}

fn is_ignorable_format_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{00ad}'
            | '\u{061c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

fn normalize_path_segment(segment: &str) -> String {
    let cleaned: String = segment
        .chars()
        .filter(|ch| !is_ignorable_format_char(*ch))
        .collect();
    cleaned
        .trim_end_matches(|ch: char| ch == '.' || ch.is_whitespace())
        .to_ascii_lowercase()
}

/// Validate a vault-relative sync path against traversal, control chars, and
/// APFS/HFS+/Windows case-folded or Unicode-obfuscated Git metadata segments
/// (`.git`, `.GIT`, `.git.`, `.git\u{200c}`, `.gitmodules`, `.gitattributes`, `.trash`).
pub fn validate_sync_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Err("sync path must not be empty".to_owned());
    }
    if rel.starts_with('/') || rel.ends_with('/') || rel.contains('\\') {
        return Err(format!("sync path must be vault-relative: {rel}"));
    }
    if rel.chars().any(|ch| ch.is_control()) {
        return Err(format!("sync path contains control characters: {rel}"));
    }
    for segment in rel.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!("sync path contains unsafe segment: {rel}"));
        }
        let norm = normalize_path_segment(segment);
        if norm.is_empty()
            || matches!(
                norm.as_str(),
                "." | ".." | ".git" | ".gitmodules" | ".gitattributes" | ".trash"
            )
        {
            return Err(format!("sync path targets forbidden segment: {rel}"));
        }
    }
    Ok(())
}

/// Validate a symlink target for a link stored at `link_rel` so it cannot be
/// absolute, escape the vault root with `..` components, target forbidden Git
/// metadata, or use post-component `..` hops (`a/..`) that enable chained escapes.
pub fn validate_symlink_target(link_rel: &str, target: &str) -> Result<(), String> {
    validate_sync_rel_path(link_rel)?;
    if target.is_empty() {
        return Err("symlink target must not be empty".to_owned());
    }
    if target.chars().any(|c| c.is_control()) || target.contains('\\') {
        return Err("symlink target contains invalid characters".to_owned());
    }
    let target_path = Path::new(target);
    if target_path.is_absolute() {
        return Err("symlink target must be relative".to_owned());
    }
    let mut stack: Vec<String> = Vec::new();
    if let Some(parent) = Path::new(link_rel).parent() {
        for comp in parent.components() {
            match comp {
                Component::Normal(part) => stack.push(part.to_string_lossy().into_owned()),
                Component::CurDir => {}
                _ => return Err("unsafe symlink path".to_owned()),
            }
        }
    }
    let mut saw_normal = false;
    for comp in target_path.components() {
        match comp {
            Component::Normal(part) => {
                saw_normal = true;
                stack.push(part.to_string_lossy().into_owned());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if saw_normal {
                    return Err(
                        "symlink target must not traverse '..' after a path segment".to_owned()
                    );
                }
                if stack.pop().is_none() {
                    return Err("symlink target escapes the vault".to_owned());
                }
            }
            _ => return Err("symlink target must be relative".to_owned()),
        }
    }
    if stack.is_empty() {
        return Err("symlink target must not point to vault root".to_owned());
    }
    validate_sync_rel_path(&stack.join("/"))
        .map_err(|_| "symlink target points to a forbidden path".to_owned())?;
    Ok(())
}

/// Strip any userinfo from a URL before showing or logging it.
#[must_use]
pub fn display_remote_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let authority_end = rest.find('/').unwrap_or(rest.len());
        let authority = rest.get(..authority_end).unwrap_or("");
        if let Some((_userinfo, host)) = authority.rsplit_once('@') {
            let tail = rest.get(authority_end..).unwrap_or("");
            return format!("{scheme}://{host}{tail}");
        }
        return trimmed.to_owned();
    }
    if let Some((left, right)) = trimmed.split_once('@')
        && !left.contains('/')
        && !left.contains(':')
    {
        return right.replace(':', "/");
    }
    trimmed.to_owned()
}

#[cfg(test)]
#[path = "sync_layout_tests.rs"]
mod tests;
