//! Git URL validation and GitHub `/tree/<ref>/<path>` decomposition (pure).

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGitUrl {
    pub url: String,
    pub git_ref: Option<String>,
    pub subpath: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GitUrlError {
    #[error("git source is empty or looks like an option")]
    DangerousArgument,
    #[error("git protocol is not allowed: {0}")]
    DisallowedProtocol(String),
    #[error("git URL must not contain plaintext credentials or usernames")]
    CredentialsNotAllowed,
    #[error("invalid git URL or subpath")]
    Invalid,
}

/// Parse and validate a Git source URL or SCP-style address.
pub fn parse_git_url(raw: &str) -> Result<ParsedGitUrl, GitUrlError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(GitUrlError::DangerousArgument);
    }
    if trimmed.to_ascii_lowercase().starts_with("ext::") {
        return Err(GitUrlError::DisallowedProtocol("ext".to_owned()));
    }

    // GitHub directory link: https://github.com/<owner>/<repo>/tree/<ref>/<path>
    if let Some(rest) = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
    {
        let mut parts = rest.split('/');
        let owner = parts.next().ok_or(GitUrlError::Invalid)?;
        let repo_raw = parts.next().ok_or(GitUrlError::Invalid)?;
        if owner.is_empty() || repo_raw.is_empty() {
            return Err(GitUrlError::Invalid);
        }
        let repo = repo_raw.strip_suffix(".git").unwrap_or(repo_raw);
        let next = parts.next();
        if next == Some("tree") {
            let git_ref_raw = parts
                .next()
                .filter(|s| !s.is_empty())
                .ok_or(GitUrlError::Invalid)?;
            let git_ref = validate_git_ref(git_ref_raw)?;
            let subpath_parts: Vec<&str> = parts.filter(|s| !s.is_empty()).collect();
            let subpath = if subpath_parts.is_empty() {
                None
            } else {
                Some(normalize_subpath(&subpath_parts.join("/"))?)
            };
            return Ok(ParsedGitUrl {
                url: format!("https://github.com/{owner}/{repo}.git"),
                git_ref: Some(git_ref),
                subpath,
            });
        }
        return Ok(ParsedGitUrl {
            url: format!("https://github.com/{owner}/{repo}.git"),
            git_ref: None,
            subpath: None,
        });
    }

    if let Some(scheme_end) = trimmed.find("://") {
        let scheme = trimmed.get(..scheme_end).unwrap_or("").to_ascii_lowercase();
        if !matches!(scheme.as_str(), "https" | "http" | "ssh" | "git") {
            return Err(GitUrlError::DisallowedProtocol(scheme));
        }
        let rest = trimmed.get(scheme_end + 3..).unwrap_or("");
        let authority = rest.split('/').next().unwrap_or("");
        if let Some(at) = authority.rfind('@') {
            let userinfo = authority.get(..at).unwrap_or("");
            if userinfo.contains(':') {
                return Err(GitUrlError::CredentialsNotAllowed);
            }
            if !userinfo.is_empty() && scheme != "ssh" && userinfo != "git" {
                return Err(GitUrlError::CredentialsNotAllowed);
            }
            if !userinfo.is_empty() && scheme != "ssh" {
                return Err(GitUrlError::CredentialsNotAllowed);
            }
        }
        return Ok(ParsedGitUrl {
            url: trimmed.to_owned(),
            git_ref: None,
            subpath: None,
        });
    }

    // SCP-style: git@host:org/repo.git
    if let Some((user_host, path)) = trimmed.split_once(':') {
        if user_host.contains('@') && !path.starts_with('/') && !path.is_empty() {
            let user = user_host.split('@').next().unwrap_or("");
            if user.contains(':') || user.is_empty() || user_host.contains(':') {
                return Err(GitUrlError::CredentialsNotAllowed);
            }
            if !matches!(user, "git" | "ssh") {
                return Err(GitUrlError::CredentialsNotAllowed);
            }
            return Ok(ParsedGitUrl {
                url: trimmed.to_owned(),
                git_ref: None,
                subpath: None,
            });
        }
    }
    // Relative/local bare paths are accepted only as plain paths (no scheme/credentials).
    if trimmed.contains('@') || trimmed.contains("::") {
        return Err(GitUrlError::Invalid);
    }
    Err(GitUrlError::Invalid)
}

/// Validate a Git ref name strictly: non-empty, no leading `-`, no `..`, no
/// whitespace/control characters, and only `[A-Za-z0-9._/@-]`.
pub fn validate_git_ref(raw: &str) -> Result<String, GitUrlError> {
    if raw.is_empty() || raw.starts_with('-') || raw.contains("..") {
        return Err(GitUrlError::DangerousArgument);
    }
    let allowed = raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '@' | '-'));
    if !allowed {
        return Err(GitUrlError::DangerousArgument);
    }
    Ok(raw.to_owned())
}

/// Validate a user-supplied subpath (relative, no traversal).
pub fn normalize_subpath(raw: &str) -> Result<String, GitUrlError> {
    let trimmed = raw.trim().trim_start_matches('/').trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(GitUrlError::Invalid);
    }
    let mut parts = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.starts_with('-') || segment.contains('\\') {
            return Err(GitUrlError::Invalid);
        }
        parts.push(segment);
    }
    if parts.is_empty() {
        return Err(GitUrlError::Invalid);
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_tree_and_rejects_dangerous_urls() {
        let parsed =
            parse_git_url("https://github.com/acme/tools/tree/main/skills/review").unwrap();
        assert_eq!(parsed.url, "https://github.com/acme/tools.git");
        assert_eq!(parsed.git_ref.as_deref(), Some("main"));
        assert_eq!(parsed.subpath.as_deref(), Some("skills/review"));

        let scp = parse_git_url("git@github.com:acme/tools.git").unwrap();
        assert_eq!(scp.url, "git@github.com:acme/tools.git");

        assert_eq!(parse_git_url("-oops"), Err(GitUrlError::DangerousArgument));
        assert_eq!(
            parse_git_url("ext::sh -c evil"),
            Err(GitUrlError::DisallowedProtocol("ext".to_owned()))
        );
        assert_eq!(
            parse_git_url("https://user:pass@example.com/repo.git"),
            Err(GitUrlError::CredentialsNotAllowed)
        );
        assert_eq!(
            parse_git_url("https://user@example.com/repo.git"),
            Err(GitUrlError::CredentialsNotAllowed)
        );
        assert!(normalize_subpath("../escape").is_err());
        assert!(normalize_subpath("a/b").is_ok());
    }

    #[test]
    fn rejects_upload_pack_refs_and_file_protocol() {
        assert_eq!(
            parse_git_url("file:///tmp/repo.git"),
            Err(GitUrlError::DisallowedProtocol("file".to_owned()))
        );
        assert!(validate_git_ref("--upload-pack=touch /tmp/pwn").is_err());
        assert!(validate_git_ref("-b").is_err());
        assert!(validate_git_ref("a..b").is_err());
        assert!(validate_git_ref("bad ref").is_err());
        assert!(validate_git_ref("feat/ok_1.0-rc@2").is_ok());
        assert_eq!(
            parse_git_url("https://github.com/acme/tools/tree/--upload-pack=x/skills"),
            Err(GitUrlError::DangerousArgument)
        );
    }
}
