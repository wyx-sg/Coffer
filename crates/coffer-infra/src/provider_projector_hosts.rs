//! Host-specific provider projection implementations (Claude/Codex/OpenCode).

use std::fs;
use std::path::{Path, PathBuf};

use coffer_app::provider_projector::{
    AgentProviderBinding, ProjectionFailure, ProjectionOutcome, ProviderProjectionSource,
};
use coffer_domain::provider_projection::{
    ClaudeProjection, CodexProjection, OpencodeProjection, TierPins, deproject_claude,
    deproject_codex, deproject_opencode, inject_codex_catalog_path, project_claude, project_codex,
    project_opencode, render_codex_catalog,
};

use crate::agent_config_io::{Priors, rollback_priors};
use crate::provider_projector::{HostProviderProjector, ProjectedAgentState, map_io};

impl HostProviderProjector {
    pub(super) fn reconcile_claude(
        &self,
        binding: &AgentProviderBinding,
        source: &ProviderProjectionSource,
    ) -> Result<ProjectionOutcome, ProjectionFailure> {
        let path = self.claude_path();
        let snap = self.store.read(&path).map_err(map_io)?;
        let spec = ClaudeProjection {
            proxy_addr: source.proxy_addr.clone(),
            provider: source.provider_name.clone(),
            model: binding.model.clone(),
            coffer_bin: source.coffer_bin.clone(),
            tiers: TierPins {
                haiku: binding.tiers.get("haiku").cloned(),
                sonnet: binding.tiers.get("sonnet").cloned(),
                opus: binding.tiers.get("opus").cloned(),
            },
            models: source.models.clone(),
            max_context_tokens: source.model_windows.get(&binding.model).copied(),
        };
        let (rendered, _) =
            project_claude(&snap.content, &spec).map_err(|e| ProjectionFailure::InvalidConfig {
                path: path.display().to_string(),
                message: e.to_string(),
            })?;
        let mut priors = Priors::default();
        let changed = self
            .store
            .write_if_changed(&snap, &rendered, &mut priors)
            .map_err(map_io)?;
        let mut state = self.load_state();
        state.agents.insert(
            "claude".to_owned(),
            ProjectedAgentState {
                last_model: Some(binding.model.clone()),
                catalog_path: None,
                token_file: None,
            },
        );
        self.save_state(&state)?;
        Ok(ProjectionOutcome {
            agent_id: "claude".to_owned(),
            changed,
            files: if changed {
                vec![path.display().to_string()]
            } else {
                Vec::new()
            },
            hint: None,
        })
    }

    pub(super) fn reconcile_codex(
        &self,
        binding: &AgentProviderBinding,
        source: &ProviderProjectionSource,
    ) -> Result<ProjectionOutcome, ProjectionFailure> {
        let home = self.codex_home();
        let config_path = home.join("config.toml");
        let catalog_path = home.join("coffer-model-catalog.json");
        let snap = self.store.read(&config_path).map_err(map_io)?;
        let catalog_snap = self.store.read(&catalog_path).map_err(map_io)?;
        let spec = CodexProjection {
            proxy_addr: source.proxy_addr.clone(),
            provider: source.provider_name.clone(),
            model: binding.model.clone(),
            coffer_bin: source.coffer_bin.clone(),
            models: source.models.clone(),
            model_ctas: Vec::new(),
        };
        let (rendered, _) =
            project_codex(&snap.content, &spec).map_err(|e| ProjectionFailure::InvalidConfig {
                path: config_path.display().to_string(),
                message: e.to_string(),
            })?;
        let rendered_with_catalog = if source.models.is_empty() {
            rendered
        } else {
            let catalog_str = catalog_path.display().to_string();
            inject_codex_catalog_path(&rendered, &catalog_str).map_err(|e| {
                ProjectionFailure::InvalidConfig {
                    path: config_path.display().to_string(),
                    message: e.to_string(),
                }
            })?
        };
        let mut priors = Priors::default();
        let mut files = Vec::new();
        // Write order: catalog first, then config.toml (so Codex never sees dangling ref).
        if !source.models.is_empty() {
            let catalog_json =
                render_codex_catalog(&source.provider_name, &source.models, &source.model_windows);
            let changed_catalog = self
                .store
                .write_if_changed(&catalog_snap, &catalog_json, &mut priors)
                .map_err(map_io)?;
            if changed_catalog {
                files.push(catalog_path.display().to_string());
            }
        }
        match self
            .store
            .write_if_changed(&snap, &rendered_with_catalog, &mut priors)
        {
            Ok(changed) => {
                if changed {
                    files.push(config_path.display().to_string());
                }
            }
            Err(err) => {
                rollback_priors(&self.store, &priors);
                return Err(map_io(err));
            }
        }
        let mut state = self.load_state();
        state.agents.insert(
            "codex".to_owned(),
            ProjectedAgentState {
                last_model: Some(binding.model.clone()),
                catalog_path: Some(catalog_path.display().to_string()),
                token_file: None,
            },
        );
        self.save_state(&state)?;
        Ok(ProjectionOutcome {
            agent_id: "codex".to_owned(),
            changed: !files.is_empty(),
            files,
            hint: None,
        })
    }

    pub(super) fn write_token_file(
        &self,
        path: &Path,
        token: &str,
    ) -> Result<(), ProjectionFailure> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| ProjectionFailure::Io(e.to_string()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }
        crate::fs_atomic::write_0600_atomic(path, token.as_bytes())
            .map_err(|e| ProjectionFailure::Io(e.to_string()))?;
        Ok(())
    }

    pub(super) fn reconcile_opencode(
        &self,
        binding: &AgentProviderBinding,
        source: &ProviderProjectionSource,
    ) -> Result<ProjectionOutcome, ProjectionFailure> {
        let (path, jsonc_hint) = self.opencode_target();
        let snap = self.store.read(&path).map_err(map_io)?;
        let token_path = source
            .opencode_token_file
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.token_file_for("opencode"));
        if let Some(token) = source.opencode_token.as_deref() {
            self.write_token_file(&token_path, token)?;
        }
        let spec = OpencodeProjection {
            proxy_addr: source.proxy_addr.clone(),
            provider: source.provider_name.clone(),
            model: binding.model.clone(),
            token_file: token_path.display().to_string(),
            models: source.models.clone(),
        };
        let (rendered, _) = project_opencode(&snap.content, &spec).map_err(|e| {
            ProjectionFailure::InvalidConfig {
                path: path.display().to_string(),
                message: e.to_string(),
            }
        })?;
        let mut priors = Priors::default();
        let changed = self
            .store
            .write_if_changed(&snap, &rendered, &mut priors)
            .map_err(map_io)?;
        let mut state = self.load_state();
        state.agents.insert(
            "opencode".to_owned(),
            ProjectedAgentState {
                last_model: Some(binding.model.clone()),
                catalog_path: None,
                token_file: Some(token_path.display().to_string()),
            },
        );
        self.save_state(&state)?;
        Ok(ProjectionOutcome {
            agent_id: "opencode".to_owned(),
            changed,
            files: if changed {
                vec![path.display().to_string()]
            } else {
                Vec::new()
            },
            hint: jsonc_hint.then(|| {
                "opencode.jsonc exists and was not modified; Coffer wrote opencode.json instead"
                    .to_owned()
            }),
        })
    }

    pub(super) fn remove_claude(
        &self,
        last_model: Option<&str>,
    ) -> Result<ProjectionOutcome, ProjectionFailure> {
        let path = self.claude_path();
        let snap = self.store.read(&path).map_err(map_io)?;
        let (rendered, _) = deproject_claude(&snap.content, last_model).map_err(|e| {
            ProjectionFailure::InvalidConfig {
                path: path.display().to_string(),
                message: e.to_string(),
            }
        })?;
        let rendered = if rendered.trim() == "{}" {
            String::new()
        } else {
            rendered
        };
        let mut priors = Priors::default();
        let changed = if rendered.is_empty() && snap.existed {
            self.store
                .delete_if_exists(&snap, &mut priors)
                .map_err(map_io)?
        } else {
            self.store
                .write_if_changed(&snap, &rendered, &mut priors)
                .map_err(map_io)?
        };
        Ok(ProjectionOutcome {
            agent_id: "claude".to_owned(),
            changed,
            files: if changed {
                vec![path.display().to_string()]
            } else {
                Vec::new()
            },
            hint: None,
        })
    }

    pub(super) fn remove_codex(
        &self,
        state: Option<&ProjectedAgentState>,
    ) -> Result<ProjectionOutcome, ProjectionFailure> {
        let home = self.codex_home();
        let config_path = home.join("config.toml");
        let catalog_path = home.join("coffer-model-catalog.json");
        let snap = self.store.read(&config_path).map_err(map_io)?;
        let catalog_snap = self.store.read(&catalog_path).map_err(map_io)?;
        let last_model = state.and_then(|s| s.last_model.as_deref());
        let (rendered, _) = deproject_codex(
            &snap.content,
            last_model,
            state.and_then(|s| s.catalog_path.as_deref()),
        )
        .map_err(|e| ProjectionFailure::InvalidConfig {
            path: config_path.display().to_string(),
            message: e.to_string(),
        })?;
        let mut priors = Priors::default();
        let mut files = Vec::new();
        // Reverse write order: edit config.toml first, then delete catalog.
        match self.store.write_if_changed(&snap, &rendered, &mut priors) {
            Ok(changed) => {
                if changed {
                    files.push(config_path.display().to_string());
                }
            }
            Err(err) => return Err(map_io(err)),
        }
        if catalog_snap.existed {
            let changed = self
                .store
                .delete_if_exists(&catalog_snap, &mut priors)
                .map_err(map_io)?;
            if changed {
                files.push(catalog_path.display().to_string());
            }
        }
        Ok(ProjectionOutcome {
            agent_id: "codex".to_owned(),
            changed: !files.is_empty(),
            files,
            hint: None,
        })
    }

    pub(super) fn remove_opencode(
        &self,
        state: Option<&ProjectedAgentState>,
    ) -> Result<ProjectionOutcome, ProjectionFailure> {
        let (path, _) = self.opencode_target();
        let snap = self.store.read(&path).map_err(map_io)?;
        let (rendered, _) =
            deproject_opencode(&snap.content).map_err(|e| ProjectionFailure::InvalidConfig {
                path: path.display().to_string(),
                message: e.to_string(),
            })?;
        let mut priors = Priors::default();
        let changed = self
            .store
            .write_if_changed(&snap, &rendered, &mut priors)
            .map_err(map_io)?;
        let mut files = Vec::new();
        if changed {
            files.push(path.display().to_string());
        }
        let token_path = state
            .and_then(|s| s.token_file.as_deref())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.token_file_for("opencode"));
        if token_path.exists() {
            fs::remove_file(&token_path).map_err(|e| ProjectionFailure::Io(e.to_string()))?;
            files.push(token_path.display().to_string());
        }
        Ok(ProjectionOutcome {
            agent_id: "opencode".to_owned(),
            changed: !files.is_empty(),
            files,
            hint: None,
        })
    }
}
