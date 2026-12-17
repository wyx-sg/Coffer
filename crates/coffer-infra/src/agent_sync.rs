//! Unified five-host sync / status / unsync orchestration for Skills, MCP gateway
//! entries and managed `global.md` blocks.

use std::fs;
use std::path::{Path, PathBuf};

use coffer_ipc::{
    AgentsSyncRequest, AgentsSyncResponse, AgentsUnsyncRequest, AgentsUnsyncResponse,
};

use crate::agent_config_io::ConfigFileStore;
use crate::agent_manifest::{HOST_MANIFESTS, HostManifest};
use crate::agent_mcp_inject::{remove_host_mcp, sync_host_mcp};
pub use crate::agent_status::agents_status;
use crate::agent_status::{host_status, select_manifests};
use crate::global_delivery::{global_md_status, sync_host_global, unsync_host_global};
use crate::paths::CofferPaths;
use crate::skill_config::{enabled_skill_names, is_agent_enabled};
use crate::skill_drift::{detect_drift, repair_drift};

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

fn coffer_skill_name(link: &Path, vault_dir: &Path) -> Option<String> {
    let target = link_target_path(link)?;
    let vault_skills = normalize_lexically(&vault_dir.join("skills"));
    let derived = normalize_lexically(
        &vault_dir
            .parent()
            .unwrap_or(vault_dir)
            .join("derived/skills"),
    );
    for base in [vault_skills, derived] {
        if let Ok(rel) = target.strip_prefix(&base)
            && let Some(first) = rel.components().next()
        {
            return Some(first.as_os_str().to_string_lossy().into_owned());
        }
    }
    None
}

fn ensure_symlink(link: &Path, expected: &Path, warnings: &mut Vec<String>) -> bool {
    match fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let current = link_target_path(link);
            if current.as_deref() == Some(expected) {
                return false;
            }
            if current.as_deref().is_some_and(|t| {
                normalize_lexically(t)
                    .starts_with(normalize_lexically(expected.parent().unwrap_or(expected)))
            }) || current.as_ref().is_some_and(|t| t.exists())
                || current.as_ref().is_some_and(|t| !t.exists())
            {
                // Replace broken or old Coffer links; external existing links are preserved.
                if let Some(target) = &current
                    && target.exists()
                    && !target
                        .starts_with(normalize_lexically(expected.parent().unwrap_or(expected)))
                    && !link_is_managed(link, expected)
                {
                    warnings.push(format!(
                        "tampered link preserved: {} -> {}",
                        link.display(),
                        target.display()
                    ));
                    return false;
                }
                let _ = fs::remove_file(link);
            }
        }
        Ok(_) => {
            warnings.push(format!(
                "refusing to overwrite non-symlink path: {}",
                link.display()
            ));
            return false;
        }
        Err(_) => {}
    }
    if let Some(parent) = link.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            warnings.push(format!("cannot create {}: {err}", parent.display()));
            return false;
        }
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(expected, link).is_ok()
    }
    #[cfg(not(unix))]
    {
        let _ = (link, expected);
        false
    }
}

fn link_is_managed(link: &Path, expected: &Path) -> bool {
    let Some(current) = link_target_path(link) else {
        return false;
    };
    let expected_root = expected
        .parent()
        .and_then(|p| p.parent())
        .map(normalize_lexically);
    let current_norm = normalize_lexically(&current);
    expected_root.is_some_and(|root| current_norm.starts_with(root))
        || current_norm.parent().is_some_and(|p| p.ends_with("skills"))
}

fn sync_host_skills(
    paths: &CofferPaths,
    user_home: &Path,
    manifest: &HostManifest,
    dry_run: bool,
) -> (usize, Vec<String>, Vec<String>) {
    let vault_dir = paths.vault_dir();
    let primary = manifest.skills_dir(user_home);
    let mut warnings = Vec::new();
    let mut migrated = Vec::new();
    let enabled = enabled_skill_names(&vault_dir);
    let enabled_set: std::collections::HashSet<&str> = enabled.iter().map(String::as_str).collect();
    if !dry_run && let Err(err) = fs::create_dir_all(&primary) {
        warnings.push(format!("cannot create {}: {err}", primary.display()));
        return (0, warnings, migrated);
    }
    let mut synced = 0usize;
    for skill in &enabled {
        let expected = normalize_lexically(&vault_dir.join("skills").join(skill));
        let link = primary.join(skill);
        if dry_run {
            if fs::symlink_metadata(&link).is_ok() || !primary.exists() {
                synced += 1;
            }
            continue;
        }
        if fs::symlink_metadata(&link).is_ok() {
            let target = link_target_path(&link);
            if target.as_deref() == Some(expected.as_path()) {
                synced += 1;
                continue;
            }
        }
        if ensure_symlink(&link, &expected, &mut warnings)
            || link_target_path(&link).as_deref() == Some(expected.as_path())
        {
            synced += 1;
        }
    }
    // Remove orphan Coffer symlinks (disabled/deleted skills) from primary dir.
    if !dry_run && let Ok(entries) = fs::read_dir(&primary) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_symlink() {
                continue;
            }
            if let Some(skill) = coffer_skill_name(&path, &vault_dir)
                && !enabled_set.contains(skill.as_str())
            {
                let _ = fs::remove_file(&path);
            }
        }
    }
    // Smoothly clean legacy Coffer symlinks from old directories.
    for legacy in manifest.legacy_skills_dirs(user_home) {
        if legacy == primary {
            continue;
        }
        let Ok(entries) = fs::read_dir(&legacy) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_symlink() {
                continue;
            }
            if coffer_skill_name(&path, &vault_dir).is_some() {
                if !dry_run {
                    let _ = fs::remove_file(&path);
                }
                migrated.push(path.display().to_string());
            }
        }
    }
    (synced, warnings, migrated)
}

pub fn agents_sync(
    paths: &CofferPaths,
    user_home: &Path,
    req: &AgentsSyncRequest,
    coffer_bin: &str,
) -> Result<AgentsSyncResponse, String> {
    let manifests = select_manifests(req.agent.as_deref())?;
    let skills_dir = paths.skills_dir();
    fs::create_dir_all(&skills_dir).map_err(|e| e.to_string())?;
    let (knowledge_docs, guide_updated) = if req.dry_run {
        let content = crate::coffer_guide::render_coffer_guide(
            &paths.knowledge_dir(),
            &paths.vault_dir().display().to_string(),
        )
        .map_err(|e| e.to_string())?;
        let existing =
            fs::read_to_string(skills_dir.join("coffer-guide/SKILL.md")).unwrap_or_default();
        (
            crate::reconciler::list_knowledge_docs(&paths.knowledge_dir())
                .map(|d| d.len())
                .unwrap_or(0),
            existing != content,
        )
    } else {
        crate::coffer_guide::write_coffer_guide(
            &skills_dir,
            &paths.knowledge_dir(),
            &paths.vault_dir().display().to_string(),
        )
        .map_err(|e| e.to_string())?
    };
    let store = ConfigFileStore::new(paths.local_dir().join("config-backups"));
    let mut migrated = Vec::new();
    let mut warnings = Vec::new();
    for manifest in &manifests {
        let installed = manifest.is_installed(user_home);
        let enabled = is_agent_enabled(&paths.local_dir(), manifest.id);
        if !installed || !enabled {
            continue;
        }
        let (_synced, skill_warnings, migrated_paths) =
            sync_host_skills(paths, user_home, manifest, req.dry_run);
        warnings.extend(skill_warnings);
        migrated.extend(migrated_paths);
        match sync_host_mcp(manifest, user_home, coffer_bin, &store, req.dry_run) {
            Ok(outcome) => {
                if let Some(hint) = outcome.hint {
                    warnings.push(hint);
                }
            }
            Err(err) => warnings.push(format!("{}: mcp sync failed: {err}", manifest.id)),
        }
        match sync_host_global(paths, user_home, manifest, &store, req.dry_run) {
            Ok(outcome) => {
                if let Some(warning) = outcome.warning {
                    warnings.push(format!("{}: {warning}", manifest.id));
                }
            }
            Err(err) => warnings.push(format!("{}: global sync failed: {err}", manifest.id)),
        }
    }
    let global_md = global_md_status(paths);
    if let Some(warning) = &global_md.warning {
        warnings.push(warning.clone());
    }
    if !req.dry_run {
        // Repair safe drift items after sync.
        let _ = repair_drift(paths, user_home);
    }
    let drift = detect_drift(paths, user_home);
    let agents = manifests
        .iter()
        .map(|m| host_status(paths, user_home, m, &drift))
        .collect();
    Ok(AgentsSyncResponse {
        agents,
        knowledge_docs,
        guide_updated,
        migrated_legacy_links: migrated,
        warnings,
        global_md,
        dry_run: req.dry_run,
    })
}

/// Non-invasive unsync: remove Coffer skills links, MCP entries and global blocks.
pub fn agents_unsync(
    paths: &CofferPaths,
    user_home: &Path,
    req: &AgentsUnsyncRequest,
    coffer_bin: &str,
) -> Result<AgentsUnsyncResponse, String> {
    let manifests = select_manifests(req.agent.as_deref())?;
    let vault_dir = paths.vault_dir();
    let store = ConfigFileStore::new(paths.local_dir().join("config-backups"));
    let target_ids: std::collections::HashSet<&str> = manifests.iter().map(|m| m.id).collect();
    let remaining_shared = HOST_MANIFESTS.iter().any(|m| {
        m.shared_skills
            && m.is_installed(user_home)
            && is_agent_enabled(&paths.local_dir(), m.id)
            && !target_ids.contains(m.id)
    });
    let mut removed_skills = Vec::new();
    let mut removed_mcp = Vec::new();
    let mut removed_global_blocks = Vec::new();
    let mut warnings = Vec::new();
    for manifest in &manifests {
        let skills_dir = manifest.skills_dir(user_home);
        let can_remove_shared = !manifest.shared_skills || !remaining_shared;
        let mut dirs = vec![(skills_dir.clone(), can_remove_shared)];
        for legacy in manifest.legacy_skills_dirs(user_home) {
            if legacy != skills_dir {
                dirs.push((legacy, true));
            }
        }
        for (dir, allowed) in dirs {
            if !allowed {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if !meta.file_type().is_symlink() {
                    continue;
                }
                if coffer_skill_name(&path, &vault_dir).is_some() && fs::remove_file(&path).is_ok()
                {
                    removed_skills.push(path.display().to_string());
                }
            }
        }
        match remove_host_mcp(manifest, user_home, coffer_bin, &store) {
            Ok((path, changed)) => {
                if changed && let Some(path) = path {
                    removed_mcp.push(path);
                }
            }
            Err(err) => warnings.push(format!("{}: mcp remove failed: {err}", manifest.id)),
        }
        match unsync_host_global(user_home, manifest, &store) {
            Ok((path, changed)) => {
                if changed && let Some(path) = path {
                    removed_global_blocks.push(path);
                }
            }
            Err(err) => warnings.push(format!("{}: global remove failed: {err}", manifest.id)),
        }
    }
    let drift = detect_drift(paths, user_home);
    let agents = manifests
        .iter()
        .map(|m| host_status(paths, user_home, m, &drift))
        .collect();
    let _ = coffer_bin;
    Ok(AgentsUnsyncResponse {
        removed_skills,
        removed_mcp,
        removed_global_blocks,
        deprojected_providers: Vec::new(),
        agents,
    })
}
