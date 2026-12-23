//! Pure non-invasive host provider config projections (zero I/O).
//! Hosts: Claude Code (`settings.json`), Codex (`config.toml` + model catalog),
//! OpenCode (`opencode.json`). Antigravity has no local provider projection.

pub mod claude;
pub mod codex;
pub mod opencode;

use thiserror::Error;

pub use claude::{
    ClaudeProjection, TierPins, deproject_claude, is_managed_api_key_helper, project_claude,
};
pub use codex::{
    CodexProjection, deproject_codex, inject_codex_catalog_path, project_codex,
    render_codex_catalog,
};
pub use opencode::{OpencodeProjection, deproject_opencode, project_opencode};

pub const MANAGED_PICKER_DESCRIPTION: &str = "via Coffer";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProjectionError {
    #[error("host config is not valid {format}: {message}")]
    InvalidConfig { format: String, message: String },
    #[error("host config root must be a JSON object")]
    InvalidRoot,
}

/// Canonical 4 host IDs.
pub const CANONICAL_HOSTS: &[&str] = &["claude", "codex", "antigravity", "opencode"];

#[must_use]
pub fn is_canonical_host(id: &str) -> bool {
    CANONICAL_HOSTS.contains(&id)
}

/// POSIX shell quote a CLI path when it contains spaces or shell metacharacters.
#[must_use]
pub fn shell_quote_path(path: &str) -> String {
    let safe = !path.is_empty()
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+'));
    if safe {
        path.to_owned()
    } else {
        let escaped = path.replace('\'', "'\\''");
        format!("'{escaped}'")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_paths_with_spaces_only_when_needed() {
        assert_eq!(
            shell_quote_path("/usr/local/bin/coffer"),
            "/usr/local/bin/coffer"
        );
        assert_eq!(
            shell_quote_path("/Applications/Coffer App/bin/coffer"),
            "'/Applications/Coffer App/bin/coffer'"
        );
    }
}
