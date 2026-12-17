//! Canonical five-host manifest (`claude`, `codex`, `antigravity`, `cursor`, `opencode`)
//! with host-native config paths for provider projection.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPathKind {
    ClaudeSettings,
    CodexConfig,
    OpenCodeConfig,
    Unsupported,
}

#[derive(Debug, Clone, Copy)]
pub struct HostManifest {
    pub id: &'static str,
    pub display_name: &'static str,
    pub root_rel: &'static str,
    pub skills_rel: &'static str,
    pub provider_path: ProviderPathKind,
}

pub const HOST_MANIFESTS: &[HostManifest] = &[
    HostManifest {
        id: "claude",
        display_name: "Claude Code",
        root_rel: ".claude",
        skills_rel: ".claude/skills",
        provider_path: ProviderPathKind::ClaudeSettings,
    },
    HostManifest {
        id: "codex",
        display_name: "Codex",
        root_rel: ".codex",
        skills_rel: ".codex/skills",
        provider_path: ProviderPathKind::CodexConfig,
    },
    HostManifest {
        id: "antigravity",
        display_name: "Antigravity",
        root_rel: ".gemini",
        skills_rel: ".agents/skills",
        provider_path: ProviderPathKind::Unsupported,
    },
    HostManifest {
        id: "cursor",
        display_name: "Cursor",
        root_rel: ".cursor",
        skills_rel: ".agents/skills",
        provider_path: ProviderPathKind::Unsupported,
    },
    HostManifest {
        id: "opencode",
        display_name: "OpenCode",
        root_rel: ".config/opencode",
        skills_rel: ".agents/skills",
        provider_path: ProviderPathKind::OpenCodeConfig,
    },
];

#[must_use]
pub fn manifest_by_id(id: &str) -> Option<&'static HostManifest> {
    HOST_MANIFESTS.iter().find(|m| m.id == id)
}

/// Resolve Claude Code settings path (`CLAUDE_CONFIG_DIR/settings.json`).
#[must_use]
pub fn claude_settings_path(user_home: &Path) -> PathBuf {
    let root = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home.join(".claude"));
    root.join("settings.json")
}

/// Resolve Codex home dir (`CODEX_HOME` or `~/.codex`).
#[must_use]
pub fn codex_home_dir(user_home: &Path) -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home.join(".codex"))
}

/// Resolve OpenCode config dir (`OPENCODE_CONFIG_DIR` or `~/.config/opencode`).
#[must_use]
pub fn opencode_config_dir(user_home: &Path) -> PathBuf {
    std::env::var_os("OPENCODE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home.join(".config").join("opencode"))
}

/// Choose OpenCode target file per plan: edit `opencode.json` if present, otherwise
/// create `opencode.json`; if only `.jsonc` exists, never rewrite it and report a hint.
#[must_use]
pub fn opencode_target_path(user_home: &Path) -> (PathBuf, bool) {
    let dir = opencode_config_dir(user_home);
    let json = dir.join("opencode.json");
    let jsonc = dir.join("opencode.jsonc");
    if json.exists() || !jsonc.exists() {
        (json, false)
    } else {
        (json, true)
    }
}

/// Resolve the `coffer` CLI absolute path used by host `apiKeyHelper` / auth commands.
#[must_use]
pub fn default_coffer_bin() -> String {
    if let Ok(explicit) = std::env::var("COFFER_BIN")
        && !explicit.trim().is_empty()
    {
        return explicit;
    }
    std::env::current_exe()
        .ok()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "coffer".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_five_hosts_without_provider_projection_for_antigravity_cursor() {
        assert_eq!(HOST_MANIFESTS.len(), 5);
        for id in ["claude", "codex", "antigravity", "cursor", "opencode"] {
            assert!(manifest_by_id(id).is_some());
        }
        assert_eq!(
            manifest_by_id("antigravity").map(|m| m.provider_path),
            Some(ProviderPathKind::Unsupported)
        );
        assert_eq!(
            manifest_by_id("cursor").map(|m| m.provider_path),
            Some(ProviderPathKind::Unsupported)
        );
    }
}
