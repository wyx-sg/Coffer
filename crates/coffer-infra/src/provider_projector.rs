//! Orchestration and ownership tracking for non-invasive host provider projection.
//! Supports Claude Code, Codex and OpenCode; Antigravity returns Unsupported.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use coffer_app::provider_projector::{
    AgentProviderBinding, ProjectionFailure, ProjectionOutcome, ProviderProjectionSource,
    ProviderProjector,
};

use serde::{Deserialize, Serialize};

use crate::agent_config_io::ConfigFileStore;
use crate::agent_manifest::{claude_settings_path, codex_home_dir, opencode_target_path};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct ProjectedAgentState {
    #[serde(default)]
    pub(super) last_model: Option<String>,
    #[serde(default)]
    pub(super) catalog_path: Option<String>,
    #[serde(default)]
    pub(super) token_file: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct ProjectionState {
    #[serde(default)]
    pub(super) agents: BTreeMap<String, ProjectedAgentState>,
}

#[derive(Debug, Clone, Default)]
pub struct HostPathOverrides {
    pub(super) claude_settings: Option<PathBuf>,
    pub(super) codex_home: Option<PathBuf>,
    pub(super) opencode_dir: Option<PathBuf>,
}

pub struct HostProviderProjector {
    pub(super) user_home: PathBuf,
    pub(super) store: ConfigFileStore,
    pub(super) state_path: PathBuf,
    pub(super) token_dir: PathBuf,
    pub(super) overrides: HostPathOverrides,
}

/// Canonical per-agent local proxy token file path (`0600`).
#[must_use]
pub fn proxy_token_file(local_dir: &Path, agent_id: &str) -> PathBuf {
    local_dir.join("proxy-tokens").join(agent_id)
}

impl HostProviderProjector {
    #[must_use]
    pub fn new(user_home: PathBuf, local_dir: PathBuf) -> Self {
        Self {
            user_home,
            store: ConfigFileStore::new(local_dir.join("config-backups")),
            state_path: local_dir.join("projector-state.json"),
            token_dir: local_dir.join("proxy-tokens"),
            overrides: HostPathOverrides::default(),
        }
    }

    #[must_use]
    pub fn with_overrides(mut self, overrides: HostPathOverrides) -> Self {
        self.overrides = overrides;
        self
    }

    pub(super) fn claude_path(&self) -> PathBuf {
        self.overrides
            .claude_settings
            .clone()
            .unwrap_or_else(|| claude_settings_path(&self.user_home))
    }

    pub(super) fn codex_home(&self) -> PathBuf {
        self.overrides
            .codex_home
            .clone()
            .unwrap_or_else(|| codex_home_dir(&self.user_home))
    }

    pub(super) fn opencode_target(&self) -> (PathBuf, bool) {
        if let Some(dir) = &self.overrides.opencode_dir {
            let json = dir.join("opencode.json");
            let jsonc = dir.join("opencode.jsonc");
            if json.exists() || !jsonc.exists() {
                (json, false)
            } else {
                (json, true)
            }
        } else {
            opencode_target_path(&self.user_home)
        }
    }

    #[must_use]
    pub fn token_file_for(&self, agent_id: &str) -> PathBuf {
        self.token_dir.join(agent_id)
    }

    pub(super) fn load_state(&self) -> ProjectionState {
        fs::read_to_string(&self.state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<ProjectionState>(&raw).ok())
            .unwrap_or_default()
    }

    pub(super) fn save_state(&self, state: &ProjectionState) -> Result<(), ProjectionFailure> {
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent).map_err(|e| ProjectionFailure::Io(e.to_string()))?;
        }
        let encoded =
            serde_json::to_vec_pretty(state).map_err(|e| ProjectionFailure::Io(e.to_string()))?;
        fs::write(&self.state_path, encoded).map_err(|e| ProjectionFailure::Io(e.to_string()))?;
        Ok(())
    }
}

pub(super) fn inject_catalog_path(toml_text: &str, catalog_path: &Path) -> String {
    let Some(model_line) = toml_text
        .lines()
        .find(|line| line.trim_start().starts_with("model_provider"))
    else {
        return toml_text.to_owned();
    };
    if toml_text.contains("model_catalog_json") {
        return toml_text.to_owned();
    }
    let escaped = catalog_path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let insertion = format!("model_catalog_json = \"{escaped}\"\n");
    toml_text.replacen(model_line, &format!("{model_line}\n{insertion}"), 1)
}

impl ProviderProjector for HostProviderProjector {
    fn reconcile(
        &self,
        agent_id: &str,
        binding: &AgentProviderBinding,
        source: &ProviderProjectionSource,
    ) -> Result<ProjectionOutcome, ProjectionFailure> {
        match agent_id {
            "claude" => self.reconcile_claude(binding, source),
            "codex" => self.reconcile_codex(binding, source),
            "opencode" => self.reconcile_opencode(binding, source),
            other => Err(ProjectionFailure::Unsupported(other.to_owned())),
        }
    }

    fn remove(&self, agent_id: &str) -> Result<ProjectionOutcome, ProjectionFailure> {
        let mut state = self.load_state();
        let previous = state.agents.remove(agent_id);
        let outcome = match agent_id {
            "claude" => self.remove_claude(previous.as_ref().and_then(|s| s.last_model.as_deref())),
            "codex" => self.remove_codex(previous.as_ref()),
            "opencode" => self.remove_opencode(previous.as_ref()),
            other => Err(ProjectionFailure::Unsupported(other.to_owned())),
        };
        self.save_state(&state)?;
        outcome
    }

    fn deproject_all(&self) -> Result<Vec<ProjectionOutcome>, ProjectionFailure> {
        let mut outcomes = Vec::new();
        for agent in ["claude", "codex", "opencode"] {
            outcomes.push(self.remove(agent)?);
        }
        Ok(outcomes)
    }
}

#[must_use]
pub fn host_is_projection_capable(agent_id: &str) -> bool {
    crate::agent_manifest::manifest_by_id(agent_id).is_some_and(|m| {
        matches!(
            m.provider_path,
            crate::agent_manifest::ProviderPathKind::ClaudeSettings
                | crate::agent_manifest::ProviderPathKind::CodexConfig
                | crate::agent_manifest::ProviderPathKind::OpenCodeConfig
        )
    })
}

pub(super) fn map_io(err: crate::agent_config_io::ConfigIoError) -> ProjectionFailure {
    match err {
        crate::agent_config_io::ConfigIoError::Stale { path } => ProjectionFailure::Stale { path },
        crate::agent_config_io::ConfigIoError::Io(message) => ProjectionFailure::Io(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> ProviderProjectionSource {
        ProviderProjectionSource {
            provider_name: "company".to_owned(),
            models: vec!["deepseek-v3".to_owned()],
            model_windows: BTreeMap::new(),
            proxy_addr: "127.0.0.1:38472".to_owned(),
            coffer_bin: "/usr/local/bin/coffer".to_owned(),
            opencode_token_file: None,
            opencode_token: None,
            last_models: BTreeMap::new(),
        }
    }

    #[test]
    fn projects_and_removes_three_hosts() {
        let base = std::env::temp_dir().join(format!("coffer-proj-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let home = base.join("home");
        let local = base.join("local");
        fs::create_dir_all(&home).unwrap();
        let projector = HostProviderProjector::new(home.clone(), local.clone()).with_overrides(
            HostPathOverrides {
                claude_settings: Some(home.join(".claude/settings.json")),
                codex_home: Some(home.join(".codex")),
                opencode_dir: Some(home.join(".config/opencode")),
            },
        );
        let binding = AgentProviderBinding {
            provider: "company".to_owned(),
            model: "deepseek-v3".to_owned(),
            tiers: BTreeMap::new(),
            replace_builtin_picker: false,
        };
        let out = projector.reconcile("claude", &binding, &source()).unwrap();
        assert!(out.changed);
        assert!(home.join(".claude/settings.json").exists());
        let out = projector.reconcile("codex", &binding, &source()).unwrap();
        assert!(out.changed);
        assert!(home.join(".codex/config.toml").exists());
        assert!(home.join(".codex/coffer-model-catalog.json").exists());
        let out = projector
            .reconcile("opencode", &binding, &source())
            .unwrap();
        assert!(out.changed);
        assert!(home.join(".config/opencode/opencode.json").exists());
        assert!(
            projector
                .reconcile("antigravity", &binding, &source())
                .is_err()
        );

        let removed = projector.deproject_all().unwrap();
        assert_eq!(removed.len(), 3);
        assert!(!home.join(".codex/coffer-model-catalog.json").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
