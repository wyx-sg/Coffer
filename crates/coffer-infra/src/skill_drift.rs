//! Skill delivery drift detection and safe repair across the five hosts.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use coffer_ipc::SkillDriftItem;

use crate::agent_manifest::{HOST_MANIFESTS, HostManifest};
use crate::paths::CofferPaths;
use crate::skill_config::{enabled_skill_names, is_agent_enabled};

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
    if let Ok(rel) = target.strip_prefix(&vault_skills)
        && let Some(first) = rel.components().next()
    {
        return Some(first.as_os_str().to_string_lossy().into_owned());
    }
    if let Ok(rel) = target.strip_prefix(&derived)
        && let Some(first) = rel.components().next()
    {
        return Some(first.as_os_str().to_string_lossy().into_owned());
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn push_item(
    items: &mut Vec<SkillDriftItem>,
    kind: &str,
    agent: &str,
    skill: Option<String>,
    path: &Path,
    target: Option<String>,
    repair: Option<&str>,
    blocked: bool,
) {
    items.push(SkillDriftItem {
        kind: kind.to_owned(),
        agent: agent.to_owned(),
        skill,
        path: path.display().to_string(),
        target,
        repair: repair.map(str::to_owned),
        blocked,
    });
}

/// Detect delivery drift across installed hosts.
#[must_use]
#[allow(clippy::cognitive_complexity)]
pub fn detect_drift(paths: &CofferPaths, user_home: &Path) -> Vec<SkillDriftItem> {
    let vault_dir = paths.vault_dir();
    let vault_skills = vault_dir.join("skills");
    let enabled = enabled_skill_names(&vault_dir);
    let enabled_set: HashSet<String> = enabled.iter().cloned().collect();
    let local_dir = paths.local_dir();
    let mut items = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();

    for manifest in HOST_MANIFESTS {
        if !manifest.is_installed(user_home) {
            continue;
        }
        let host_enabled = is_agent_enabled(&local_dir, manifest.id);
        let primary = manifest.skills_dir(user_home);
        if host_enabled {
            for skill in &enabled {
                let expected = vault_skills.join(skill);
                let link = primary.join(skill);
                match fs::symlink_metadata(&link) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        let target = link_target_path(&link);
                        if target.as_deref().is_some_and(|t| !t.exists()) {
                            push_item(
                                &mut items,
                                "broken_link",
                                manifest.id,
                                Some(skill.clone()),
                                &link,
                                target.map(|p| p.display().to_string()),
                                Some("recreate"),
                                false,
                            );
                        } else if target.as_deref() != Some(expected.as_path()) {
                            push_item(
                                &mut items,
                                "tampered_link",
                                manifest.id,
                                Some(skill.clone()),
                                &link,
                                target.map(|p| p.display().to_string()),
                                None,
                                true,
                            );
                        }
                    }
                    Ok(_) => {
                        push_item(
                            &mut items,
                            "replaced_with_regular",
                            manifest.id,
                            Some(skill.clone()),
                            &link,
                            None,
                            None,
                            true,
                        );
                    }
                    Err(_) => {
                        push_item(
                            &mut items,
                            "missing_link",
                            manifest.id,
                            Some(skill.clone()),
                            &link,
                            Some(expected.display().to_string()),
                            Some("create"),
                            false,
                        );
                    }
                }
            }
        }
        // Legacy Coffer symlinks (Codex/Antigravity/OpenCode old skill dirs).
        for legacy_dir in manifest.legacy_skills_dirs(user_home) {
            if legacy_dir == primary || legacy_dir == user_home.join(".claude/skills") {
                continue;
            }
            let Ok(entries) = fs::read_dir(&legacy_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink()
                    && let Some(skill) = coffer_skill_name(&path, &vault_dir)
                {
                    let key = ("legacy_codex_link".to_owned(), path.display().to_string());
                    if seen.insert(key.clone()) {
                        push_item(
                            &mut items,
                            "legacy_codex_link",
                            manifest.id,
                            Some(skill),
                            &path,
                            link_target_path(&path).map(|p| p.display().to_string()),
                            Some("migrate"),
                            false,
                        );
                    }
                }
            }
        }
        // Orphan, broken and tampered links in the primary skill delivery dir.
        let Ok(entries) = fs::read_dir(&primary) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_symlink() {
                continue;
            }
            if enabled_set.contains(&name) {
                continue;
            }
            let target = link_target_path(&path);
            let target_exists = target.as_deref().is_some_and(|t| t.exists());
            if !target_exists {
                let is_orphan =
                    coffer_skill_name(&path, &vault_dir).is_some_and(|skill| skill == name);
                let kind = if is_orphan {
                    "orphan_link"
                } else {
                    "broken_link"
                };
                let skill = coffer_skill_name(&path, &vault_dir).or(Some(name.clone()));
                let key = (kind.to_owned(), path.display().to_string());
                if seen.insert(key) {
                    push_item(
                        &mut items,
                        kind,
                        manifest.id,
                        skill,
                        &path,
                        target.map(|p| p.display().to_string()),
                        Some(if is_orphan { "remove" } else { "recreate" }),
                        false,
                    );
                }
            } else if let Some(skill) = coffer_skill_name(&path, &vault_dir) {
                if !enabled_set.contains(&skill) || !vault_skills.join(&skill).is_dir() {
                    let key = ("orphan_link".to_owned(), path.display().to_string());
                    if seen.insert(key) {
                        push_item(
                            &mut items,
                            "orphan_link",
                            manifest.id,
                            Some(skill),
                            &path,
                            target.map(|p| p.display().to_string()),
                            Some("remove"),
                            false,
                        );
                    }
                }
            } else {
                let key = ("tampered_link".to_owned(), path.display().to_string());
                if seen.insert(key) {
                    push_item(
                        &mut items,
                        "tampered_link",
                        manifest.id,
                        Some(name),
                        &path,
                        target.map(|p| p.display().to_string()),
                        None,
                        true,
                    );
                }
            }
        }
    }
    items
}

fn create_link(link: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if let Ok(meta) = fs::symlink_metadata(link) {
        if meta.file_type().is_symlink() {
            let _ = fs::remove_file(link);
        } else {
            return Err("refusing to overwrite non-symlink path".to_owned());
        }
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = (link, target);
        Ok(())
    }
}

/// Repair safe drift items; blocked items (tampered_link/replaced_with_regular) are never modified.
pub fn repair_drift(paths: &CofferPaths, user_home: &Path) -> (Vec<SkillDriftItem>, usize) {
    let vault_dir = paths.vault_dir();
    let vault_skills = vault_dir.join("skills");
    let enabled: HashSet<String> = enabled_skill_names(&vault_dir).into_iter().collect();
    let mut items = detect_drift(paths, user_home);
    let mut repaired = 0usize;
    for item in &mut items {
        if item.blocked {
            item.repair = Some("blocked".to_owned());
            continue;
        }
        let path = PathBuf::from(&item.path);
        let result: Result<(), String> = match item.kind.as_str() {
            "missing_link" | "broken_link" => {
                let skill = item.skill.clone().unwrap_or_default();
                let expected = vault_skills.join(&skill);
                if !expected.is_dir() {
                    let _ = fs::remove_file(&path);
                    Ok(())
                } else if fs::symlink_metadata(&path)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
                    || fs::symlink_metadata(&path).is_err()
                {
                    create_link(&path, &expected)
                } else {
                    Err("path replaced by non-symlink".to_owned())
                }
            }
            "orphan_link" => {
                if fs::symlink_metadata(&path)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
                {
                    fs::remove_file(&path).map_err(|e| e.to_string())
                } else {
                    Err("not a symlink".to_owned())
                }
            }
            "legacy_codex_link" => {
                let skill = item.skill.clone().unwrap_or_default();
                let manifest = HOST_MANIFESTS.iter().find(|m| m.id == item.agent);
                if let Some(manifest) = manifest
                    && enabled.contains(&skill)
                {
                    let primary = manifest.skills_dir(user_home);
                    let link_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&skill)
                        .to_owned();
                    let target_link = primary.join(&link_name);
                    let expected = link_target_path(&path)
                        .filter(|p| p.exists())
                        .unwrap_or_else(|| vault_skills.join(&skill));
                    if expected.is_dir()
                        && fs::symlink_metadata(&target_link).is_err()
                        && let Err(err) = create_link(&target_link, &expected)
                    {
                        Err(err)
                    } else if fs::symlink_metadata(&path)
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(false)
                    {
                        let _ = fs::remove_file(&path);
                        Ok(())
                    } else {
                        Err("legacy entry is no longer a symlink".to_owned())
                    }
                } else {
                    Err("legacy skill disabled or host unknown".to_owned())
                }
            }
            _ => Err("unrepairable drift".to_owned()),
        };
        match result {
            Ok(()) => {
                item.repair = Some("repaired".to_owned());
                repaired += 1;
            }
            Err(_) => {
                item.repair = Some("blocked".to_owned());
                item.blocked = true;
            }
        }
    }
    (items, repaired)
}

#[allow(dead_code)]
fn _keep_manifest(_: &HostManifest) {}
