//! Canonical five-host manifest (`claude`, `codex`, `antigravity`, `cursor`, `opencode`)
//! covering provider paths, Skill delivery directories, MCP gateway config and `global.md`.

use std::path::{Path, PathBuf};

use coffer_domain::global_block::GlobalDeliveryMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPathKind {
    ClaudeSettings,
    CodexConfig,
    OpenCodeConfig,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpConfigKind {
    ClaudeJson,
    CodexToml,
    AntigravityJson,
    CursorJson,
    OpenCodeJson,
}

#[derive(Debug, Clone, Copy)]
pub struct HostManifest {
    pub id: &'static str,
    pub display_name: &'static str,
    /// Root relative to user home; env override key is resolved by `root_dir`.
    pub root_rel: &'static str,
    /// Shared `~/.agents/skills` delivery directory.
    pub shared_skills: bool,
    /// Skills subdirectory relative to `root_dir` when `shared_skills == false`.
    pub skills_sub: &'static str,
    /// Legacy skills directories relative to `root_dir`.
    pub legacy_skills_rel: &'static [&'static str],
    pub provider_path: ProviderPathKind,
    pub mcp_kind: McpConfigKind,
    pub global_mode: GlobalDeliveryMode,
    /// Global instructions filename under `root_dir` (None -> unsupported).
    pub global_file: Option<&'static str>,
}

pub const HOST_MANIFESTS: &[HostManifest] = &[
    HostManifest {
        id: "claude",
        display_name: "Claude Code",
        root_rel: ".claude",
        shared_skills: false,
        skills_sub: "skills",
        legacy_skills_rel: &[],
        provider_path: ProviderPathKind::ClaudeSettings,
        mcp_kind: McpConfigKind::ClaudeJson,
        global_mode: GlobalDeliveryMode::Reference,
        global_file: Some("CLAUDE.md"),
    },
    HostManifest {
        id: "codex",
        display_name: "OpenAI Codex",
        root_rel: ".codex",
        shared_skills: true,
        skills_sub: "",
        legacy_skills_rel: &["skills"],
        provider_path: ProviderPathKind::CodexConfig,
        mcp_kind: McpConfigKind::CodexToml,
        global_mode: GlobalDeliveryMode::InlineCopy,
        global_file: Some("AGENTS.md"),
    },
    HostManifest {
        id: "antigravity",
        display_name: "Antigravity",
        root_rel: ".gemini/config",
        shared_skills: false,
        skills_sub: "skills",
        legacy_skills_rel: &["../skills"],
        provider_path: ProviderPathKind::Unsupported,
        mcp_kind: McpConfigKind::AntigravityJson,
        global_mode: GlobalDeliveryMode::InlineCopy,
        global_file: Some("AGENTS.md"),
    },
    HostManifest {
        id: "cursor",
        display_name: "Cursor",
        root_rel: ".cursor",
        shared_skills: true,
        skills_sub: "",
        legacy_skills_rel: &["skills"],
        provider_path: ProviderPathKind::Unsupported,
        mcp_kind: McpConfigKind::CursorJson,
        global_mode: GlobalDeliveryMode::Unsupported,
        global_file: None,
    },
    HostManifest {
        id: "opencode",
        display_name: "OpenCode",
        root_rel: ".config/opencode",
        shared_skills: true,
        skills_sub: "",
        legacy_skills_rel: &["skills"],
        provider_path: ProviderPathKind::OpenCodeConfig,
        mcp_kind: McpConfigKind::OpenCodeJson,
        global_mode: GlobalDeliveryMode::InlineCopy,
        global_file: Some("AGENTS.md"),
    },
];

#[must_use]
pub fn manifest_by_id(id: &str) -> Option<&'static HostManifest> {
    HOST_MANIFESTS.iter().find(|m| m.id == id)
}

fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

impl HostManifest {
    #[must_use]
    pub fn root_dir(&self, user_home: &Path) -> PathBuf {
        match self.id {
            "claude" => {
                env_dir("CLAUDE_CONFIG_DIR").unwrap_or_else(|| user_home.join(self.root_rel))
            }
            "codex" => env_dir("CODEX_HOME").unwrap_or_else(|| user_home.join(self.root_rel)),
            "cursor" => {
                env_dir("CURSOR_CONFIG_DIR").unwrap_or_else(|| user_home.join(self.root_rel))
            }
            "opencode" => {
                env_dir("OPENCODE_CONFIG_DIR").unwrap_or_else(|| user_home.join(self.root_rel))
            }
            _ => user_home.join(self.root_rel),
        }
    }

    #[must_use]
    pub fn skills_dir(&self, user_home: &Path) -> PathBuf {
        if self.shared_skills {
            user_home.join(".agents").join("skills")
        } else {
            self.root_dir(user_home).join(self.skills_sub)
        }
    }

    #[must_use]
    pub fn legacy_skills_dirs(&self, user_home: &Path) -> Vec<PathBuf> {
        let root = self.root_dir(user_home);
        let mut dirs = Vec::new();
        for rel in self.legacy_skills_rel {
            let path = root.join(rel);
            if !dirs.contains(&path) {
                dirs.push(path);
            }
        }
        dirs
    }

    /// All scan locations (primary + legacy + read-only compatible dirs) deduped.
    #[must_use]
    pub fn scan_skills_dirs(&self, user_home: &Path) -> Vec<PathBuf> {
        let mut dirs = vec![self.skills_dir(user_home)];
        dirs.extend(self.legacy_skills_dirs(user_home));
        dirs
    }

    #[must_use]
    pub fn is_installed(&self, user_home: &Path) -> bool {
        self.root_dir(user_home).exists()
            || (self.id == "claude" && user_home.join(".claude.json").exists())
    }

    #[must_use]
    pub fn mcp_config_path(&self, user_home: &Path) -> Option<(PathBuf, McpConfigKind)> {
        let root = self.root_dir(user_home);
        match self.mcp_kind {
            McpConfigKind::ClaudeJson => {
                if env_dir("CLAUDE_CONFIG_DIR").is_some() {
                    Some((root.join(".claude.json"), self.mcp_kind))
                } else {
                    Some((user_home.join(".claude.json"), self.mcp_kind))
                }
            }
            McpConfigKind::CodexToml => Some((root.join("config.toml"), self.mcp_kind)),
            McpConfigKind::AntigravityJson => Some((root.join("mcp_config.json"), self.mcp_kind)),
            McpConfigKind::CursorJson => Some((root.join("mcp.json"), self.mcp_kind)),
            McpConfigKind::OpenCodeJson => {
                let (path, _hint) = opencode_target_path(user_home);
                Some((path, self.mcp_kind))
            }
        }
    }

    #[must_use]
    pub fn global_instructions_path(&self, user_home: &Path) -> Option<PathBuf> {
        let file = self.global_file?;
        Some(self.root_dir(user_home).join(file))
    }
}

/// Resolve Claude Code settings path (`CLAUDE_CONFIG_DIR/settings.json`).
#[must_use]
pub fn claude_settings_path(user_home: &Path) -> PathBuf {
    env_dir("CLAUDE_CONFIG_DIR")
        .unwrap_or_else(|| user_home.join(".claude"))
        .join("settings.json")
}

/// Resolve Codex home dir (`CODEX_HOME` or `~/.codex`).
#[must_use]
pub fn codex_home_dir(user_home: &Path) -> PathBuf {
    env_dir("CODEX_HOME").unwrap_or_else(|| user_home.join(".codex"))
}

/// Resolve OpenCode config dir (`OPENCODE_CONFIG_DIR` or `~/.config/opencode`).
#[must_use]
pub fn opencode_config_dir(user_home: &Path) -> PathBuf {
    env_dir("OPENCODE_CONFIG_DIR").unwrap_or_else(|| user_home.join(".config").join("opencode"))
}

/// Choose OpenCode target file: edit `opencode.json` if present, otherwise create
/// `opencode.json`; if only `.jsonc` exists, never rewrite it and return a hint flag.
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

/// Resolve the `coffer` CLI absolute path used by host configs.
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
    fn canonical_five_hosts_paths_and_modes() {
        assert_eq!(HOST_MANIFESTS.len(), 5);
        for id in ["claude", "codex", "antigravity", "cursor", "opencode"] {
            assert!(manifest_by_id(id).is_some());
        }
        assert_eq!(
            manifest_by_id("antigravity").map(|m| m.provider_path),
            Some(ProviderPathKind::Unsupported)
        );
        assert_eq!(
            manifest_by_id("cursor").map(|m| m.global_mode),
            Some(GlobalDeliveryMode::Unsupported)
        );
        let home = Path::new("/tmp/example-home");
        assert_eq!(
            manifest_by_id("codex").map(|m| m.skills_dir(home)),
            Some(home.join(".agents/skills"))
        );
        assert_eq!(
            manifest_by_id("antigravity").map(|m| m.skills_dir(home)),
            Some(home.join(".gemini/config/skills"))
        );
    }
}
