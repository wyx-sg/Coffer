//! Read-only status inspection for the five local agent hosts.

use std::fs;
use std::path::{Path, PathBuf};

use coffer_ipc::{AgentHostStatus, AgentsStatusResponse, SkillDriftItem};

use crate::agent_manifest::{HOST_MANIFESTS, HostManifest, ProviderPathKind, manifest_by_id};
use crate::agent_mcp_inject::inspect_mcp_config;
use crate::global_delivery::{global_md_status, inspect_host_global};
use crate::paths::CofferPaths;
use crate::skill_config::{enabled_skill_names, is_agent_enabled};
use crate::skill_drift::detect_drift;

fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn link_target_path(link: &Path) -> Option<PathBuf> {
    let target = fs::read_link(link).ok()?;
    if target.is_absolute() {
        Some(normalize_lexically(&target))
    } else {
        let base = link.parent().unwrap_or_else(|| Path::new("."));
        Some(normalize_lexically(&base.join(target)))
    }
}

pub(crate) fn provider_status(
    manifest: &HostManifest,
    user_home: &Path,
) -> (String, Option<String>) {
    match manifest.provider_path {
        ProviderPathKind::Unsupported => ("unsupported".to_owned(), None),
        ProviderPathKind::ClaudeSettings => {
            let path = crate::agent_manifest::claude_settings_path(user_home);
            let synced = fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .and_then(|v| {
                    v.get("apiKeyHelper")
                        .and_then(|h| h.as_str())
                        .map(str::to_owned)
                })
                .is_some_and(|helper| {
                    coffer_domain::provider_projection::is_managed_api_key_helper(&helper)
                });
            (
                if synced { "synced" } else { "missing" }.to_owned(),
                Some(path.display().to_string()),
            )
        }
        ProviderPathKind::CodexConfig => {
            let path = crate::agent_manifest::codex_home_dir(user_home).join("config.toml");
            let synced =
                fs::read_to_string(&path).is_ok_and(|raw| raw.contains("[model_providers.coffer]"));
            (
                if synced { "synced" } else { "missing" }.to_owned(),
                Some(path.display().to_string()),
            )
        }
        ProviderPathKind::OpenCodeConfig => {
            let (path, _) = crate::agent_manifest::opencode_target_path(user_home);
            let synced = fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .is_some_and(|v| v.get("provider").and_then(|p| p.get("coffer")).is_some());
            (
                if synced { "synced" } else { "missing" }.to_owned(),
                Some(path.display().to_string()),
            )
        }
    }
}

pub(crate) fn host_status(
    paths: &CofferPaths,
    user_home: &Path,
    manifest: &HostManifest,
    drift: &[SkillDriftItem],
) -> AgentHostStatus {
    let installed = manifest.is_installed(user_home);
    let enabled = is_agent_enabled(&paths.local_dir(), manifest.id);
    let skills_dir = manifest.skills_dir(user_home);
    let vault_dir = paths.vault_dir();
    let enabled_skills = enabled_skill_names(&vault_dir);
    let mut synced_skills = 0usize;
    for skill in &enabled_skills {
        let link = skills_dir.join(skill);
        if fs::symlink_metadata(&link)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
            && link_target_path(&link)
                == Some(normalize_lexically(&vault_dir.join("skills").join(skill)))
        {
            synced_skills += 1;
        }
    }
    let drift_count = drift.iter().filter(|d| d.agent == manifest.id).count();
    let (mcp_status, mcp_path) = inspect_mcp_config(
        manifest,
        user_home,
        &crate::agent_manifest::default_coffer_bin(),
    );
    let (provider_state, provider_file) = provider_status(manifest, user_home);
    let (global_status, global_path) = inspect_host_global(paths, user_home, manifest);
    let mut warnings = Vec::new();
    if manifest.id == "opencode" && crate::agent_manifest::opencode_target_path(user_home).1 {
        warnings.push(
            "opencode.jsonc exists and was not modified; Coffer wrote opencode.json".to_owned(),
        );
    }
    if global_status == "malformed" {
        warnings.push(format!(
            "malformed global managed block in {}",
            global_path.clone().unwrap_or_default()
        ));
    }
    AgentHostStatus {
        id: manifest.id.to_owned(),
        display_name: manifest.display_name.to_owned(),
        installed,
        enabled,
        root_dir: manifest.root_dir(user_home).display().to_string(),
        skills_dir: skills_dir.display().to_string(),
        synced_skills,
        drift_count,
        mcp_status,
        mcp_path,
        provider_status: provider_state,
        provider_file,
        global_instructions_status: global_status,
        global_instructions_path: global_path,
        warnings,
    }
}

pub(crate) fn select_manifests(filter: Option<&str>) -> Result<Vec<&'static HostManifest>, String> {
    match filter {
        Some(id) => manifest_by_id(id)
            .map(|m| vec![m])
            .ok_or_else(|| format!("unknown agent id: {id}")),
        None => Ok(HOST_MANIFESTS.iter().collect()),
    }
}

/// Read-only status for all (or one) hosts.
pub fn agents_status(
    paths: &CofferPaths,
    user_home: &Path,
    agent_filter: Option<&str>,
) -> Result<AgentsStatusResponse, String> {
    let manifests = select_manifests(agent_filter)?;
    let drift = detect_drift(paths, user_home);
    let agents: Vec<AgentHostStatus> = manifests
        .iter()
        .map(|m| host_status(paths, user_home, m, &drift))
        .collect();
    let global_md = global_md_status(paths);
    let mut warnings: Vec<String> = global_md.warning.iter().cloned().collect();
    for agent in &agents {
        warnings.extend(agent.warnings.iter().cloned());
    }
    Ok(AgentsStatusResponse {
        agents,
        global_md,
        warnings,
        skill_drift: drift,
    })
}
