//! Sync layout constants and pure path/content classification helpers.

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

/// Validate a Git remote URL: non-empty, no control/whitespace, and no
/// embedded credentials (`user:token@` or `https://token@`).
pub fn validate_remote_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("remote URL must not be empty".to_owned());
    }
    if trimmed.len() > 2048 || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("remote URL contains invalid whitespace or control characters".to_owned());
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
    if !trimmed.contains("://") {
        // scp-style `user@host:path`: reject `user:pass@host:path` patterns.
        if let Some((before_slash, after_at)) = trimmed.split_once('@') {
            let user_part = before_slash.split('/').next_back().unwrap_or(before_slash);
            if user_part.contains(':') || after_at.trim().is_empty() {
                return Err("remote URL must not contain credentials; use SSH key auth".to_owned());
            }
        }
    }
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
    if let Some((left, right)) = trimmed.split_once('@') {
        if !left.contains('/') && !left.contains(':') {
            return right.replace(':', "/");
        }
    }
    trimmed.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_sizes_and_binary_probe() {
        assert_eq!(area_of("knowledge/acct/a.md"), "knowledge");
        assert_eq!(area_of("mcp.toml"), "root-config");
        assert_eq!(area_of(".coffer/conflicts/c.toml"), "metadata");
        assert_eq!(parse_size_bytes("10MB"), Some(10 * 1024 * 1024));
        assert_eq!(parse_size_bytes("512 kb"), Some(512 * 1024));
        assert_eq!(parse_size_bytes("oops"), None);
        assert!(is_binary_bytes(b"abc\0def"));
        assert!(!is_binary_bytes(b"plain text"));
    }

    #[test]
    fn validates_and_displays_remote_urls() {
        assert!(validate_remote_url("git@github.com:me/vault.git").is_ok());
        assert!(validate_remote_url("ssh://git@host/me/vault.git").is_ok());
        assert!(validate_remote_url("https://user:token@github.com/me/vault.git").is_err());
        assert!(validate_remote_url("https://ghp_secret@github.com/me/vault.git").is_err());
        assert!(validate_remote_url("").is_err());
        assert_eq!(
            display_remote_url("https://user:token@github.com/me/vault.git"),
            "https://github.com/me/vault.git"
        );
        assert_eq!(
            display_remote_url("git@github.com:me/vault.git"),
            "github.com/me/vault.git"
        );
    }
}
