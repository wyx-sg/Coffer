//! Unmanaged skill scanning and non-destructive adoption into `vault/skills/`.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use coffer_app::skill_governance::{
    SkillNameError, link_points_into_vault, normalize_lexical_path, resolve_adopt_name,
};
use coffer_domain::skill_frontmatter::{parse_skill_frontmatter, rename_skill_frontmatter};
use coffer_ipc::{AdoptSkillRequest, AdoptSkillResponse, SkillUnmanagedEntry};
use thiserror::Error;

use crate::agent_manifest::{HOST_MANIFESTS, HostManifest, manifest_by_id};
use crate::paths::CofferPaths;
use crate::skill_config::{SkillConfigEntry, record_skill_entry};
use crate::skill_git_fetch::copy_tree;
use crate::skill_import::validate_skill_folder;

#[derive(Debug, Error)]
pub enum AdoptError {
    #[error("agent_not_found: {0}")]
    AgentNotFound(String),
    #[error("skill_not_found: {0}")]
    SkillNotFound(String),
    #[error("foreign_link_not_adoptable: {0}")]
    ForeignLink(String),
    #[error("invalid_skill: {0}")]
    InvalidSkill(String),
    #[error("skill_already_exists: {0}")]
    AlreadyExists(String),
    #[error("invalid_skill_name: {0}")]
    InvalidName(String),
    #[error("adopt_failed: {0}")]
    Io(String),
}

/// List unmanaged skills across hosts (or one host when `agent_filter` is set).
pub fn scan_unmanaged(
    paths: &CofferPaths,
    user_home: &Path,
    agent_filter: Option<&str>,
) -> Vec<SkillUnmanagedEntry> {
    let vault_dir = paths.vault_dir();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut entries = Vec::new();
    for manifest in HOST_MANIFESTS {
        if let Some(filter) = agent_filter
            && manifest.id != filter
        {
            continue;
        }
        for dir in manifest.scan_skills_dirs(user_home) {
            let Ok(read_dir) = fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<_> = read_dir.flatten().collect();
            children.sort_by_key(|e| e.file_name());
            for child in children {
                let name = child.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let path = child.path();
                let key = normalize_lexical_path(&path);
                if !seen_paths.insert(key) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    let Ok(target) = fs::read_link(&path) else {
                        continue;
                    };
                    if link_points_into_vault(&path, &target, &vault_dir) {
                        continue;
                    }
                    entries.push(SkillUnmanagedEntry {
                        agent: manifest.id.to_owned(),
                        dir_name: name,
                        path: path.display().to_string(),
                        kind: "symlink".to_owned(),
                        foreign_link: true,
                        valid: false,
                        name: None,
                        description: None,
                        reason: Some("symlink points outside the Coffer vault".to_owned()),
                    });
                } else if meta.is_dir() {
                    let validation = validate_skill_folder(&path);
                    entries.push(SkillUnmanagedEntry {
                        agent: manifest.id.to_owned(),
                        dir_name: name,
                        path: path.display().to_string(),
                        kind: "directory".to_owned(),
                        foreign_link: false,
                        valid: validation.valid,
                        name: validation.name,
                        description: validation.description,
                        reason: validation.reason,
                    });
                }
            }
        }
    }
    entries
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn candidate_dirs(
    manifest: &HostManifest,
    user_home: &Path,
    location: Option<&str>,
) -> Vec<PathBuf> {
    let primary = manifest.skills_dir(user_home);
    let legacy = manifest.legacy_skills_dirs(user_home);
    match location {
        Some("skills") => vec![primary],
        Some("agents_dir") | Some("legacy") => legacy,
        _ => {
            let mut dirs = vec![primary];
            for dir in legacy {
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
            dirs
        }
    }
}

fn move_dir_or_copy(source: &Path, target: &Path) -> Result<(), AdoptError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| AdoptError::Io(e.to_string()))?;
    }
    if fs::rename(source, target).is_ok() {
        return Ok(());
    }
    let canonical = fs::canonicalize(source).map_err(|e| AdoptError::Io(e.to_string()))?;
    copy_tree(source, target, &canonical).map_err(|e| AdoptError::Io(e.to_string()))?;
    fs::remove_dir_all(source).map_err(|e| AdoptError::Io(e.to_string()))?;
    Ok(())
}

fn validate_dir_name(raw: &str) -> Result<(), AdoptError> {
    if raw.is_empty()
        || raw.starts_with('.')
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains('\0')
    {
        return Err(AdoptError::InvalidSkill(
            "invalid skill directory name".to_owned(),
        ));
    }
    let mut components = Path::new(raw).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(name)), None) if name.to_str() == Some(raw) => Ok(()),
        _ => Err(AdoptError::InvalidSkill(
            "invalid skill directory name".to_owned(),
        )),
    }
}

/// Adopt a host skill directory into `vault/skills/` and replace the host copy with a symlink.
pub fn adopt_skill(
    paths: &CofferPaths,
    user_home: &Path,
    req: &AdoptSkillRequest,
) -> Result<AdoptSkillResponse, AdoptError> {
    validate_dir_name(&req.dir_name)?;
    let manifest =
        manifest_by_id(&req.agent).ok_or_else(|| AdoptError::AgentNotFound(req.agent.clone()))?;
    let dirs = candidate_dirs(manifest, user_home, req.location.as_deref());
    let mut source_path: Option<PathBuf> = None;
    for dir in dirs {
        let candidate = dir.join(&req.dir_name);
        if fs::symlink_metadata(&candidate).is_ok() {
            source_path = Some(candidate);
            break;
        }
    }
    let Some(source_path) = source_path else {
        return Err(AdoptError::SkillNotFound(req.dir_name.clone()));
    };
    let meta = fs::symlink_metadata(&source_path).map_err(|e| AdoptError::Io(e.to_string()))?;
    if meta.file_type().is_symlink() {
        return Err(AdoptError::ForeignLink(
            "foreign symlinks are not adopted; move the target into Coffer manually".to_owned(),
        ));
    }
    if !meta.is_dir() {
        return Err(AdoptError::SkillNotFound(req.dir_name.clone()));
    }
    let validation = validate_skill_folder(&source_path);
    if !validation.valid {
        return Err(AdoptError::InvalidSkill(
            validation
                .reason
                .unwrap_or_else(|| "invalid skill folder".to_owned()),
        ));
    }
    let content = fs::read_to_string(source_path.join("SKILL.md"))
        .map_err(|e| AdoptError::Io(e.to_string()))?;
    let front =
        parse_skill_frontmatter(&content).map_err(|e| AdoptError::InvalidSkill(e.to_string()))?;
    let final_name = match resolve_adopt_name(&front.name, req.rename.as_deref()) {
        Ok(name) => name,
        Err(SkillNameError::Invalid) => {
            return Err(AdoptError::InvalidName(
                req.rename.clone().unwrap_or_else(|| front.name.clone()),
            ));
        }
        Err(SkillNameError::Reserved) => {
            return Err(AdoptError::InvalidName(
                "coffer-guide is reserved and cannot be adopted".to_owned(),
            ));
        }
    };

    let vault_dir = paths.vault_dir();
    let skills_dir = vault_dir.join("skills");
    fs::create_dir_all(&skills_dir).map_err(|e| AdoptError::Io(e.to_string()))?;
    let vault_target = skills_dir.join(&final_name);
    if vault_target.exists() {
        return Err(AdoptError::AlreadyExists(final_name));
    }

    // Build staged content (renaming frontmatter name when requested).
    let staging = skills_dir.join(format!(".tmp-{final_name}"));
    let _ = fs::remove_dir_all(&staging);
    let canonical_src =
        fs::canonicalize(&source_path).map_err(|e| AdoptError::Io(e.to_string()))?;
    copy_tree(&source_path, &staging, &canonical_src).map_err(|e| AdoptError::Io(e.to_string()))?;
    if let Some(rename) = &req.rename {
        let renamed =
            rename_skill_frontmatter(&content, rename).map_err(AdoptError::InvalidName)?;
        fs::write(staging.join("SKILL.md"), renamed).map_err(|e| AdoptError::Io(e.to_string()))?;
        let revalidation = validate_skill_folder(&staging);
        if !revalidation.valid {
            let _ = fs::remove_dir_all(&staging);
            return Err(AdoptError::InvalidSkill(
                revalidation
                    .reason
                    .unwrap_or_else(|| "renamed skill invalid".to_owned()),
            ));
        }
    }
    if let Err(err) = fs::rename(&staging, &vault_target) {
        let _ = fs::remove_dir_all(&staging);
        return Err(AdoptError::Io(err.to_string()));
    }
    let entry = SkillConfigEntry {
        name: final_name.clone(),
        enabled: true,
        source_kind: Some("adopted".to_owned()),
        source: Some(source_path.display().to_string()),
        url: None,
        ref_name: None,
        subpath: None,
        commit: None,
        original_path: Some(source_path.display().to_string()),
    };
    let _ = record_skill_entry(&vault_dir, entry);

    // Move original host directory to recycle backup, then link standard delivery dir.
    let backup_root = paths.local_dir().join("adopted-backup");
    let backup_path = backup_root.join(format!("{}-{}-{}", now_secs(), manifest.id, req.dir_name));
    if let Err(err) = move_dir_or_copy(&source_path, &backup_path) {
        let _ = fs::remove_dir_all(&vault_target);
        return Err(err);
    }
    let primary_dir = manifest.skills_dir(user_home);
    let link_path = primary_dir.join(&final_name);
    let link_result = (|| -> Result<(), std::io::Error> {
        fs::create_dir_all(&primary_dir)?;
        if fs::symlink_metadata(&link_path).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("delivery path already exists: {}", link_path.display()),
            ));
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&vault_target, &link_path)?;
        Ok(())
    })();
    if let Err(err) = link_result {
        let _ = move_dir_or_copy(&backup_path, &source_path);
        let _ = fs::remove_dir_all(&vault_target);
        return Err(AdoptError::Io(err.to_string()));
    }
    Ok(AdoptSkillResponse {
        name: final_name,
        vault_path: vault_target.display().to_string(),
        host_link: link_path.display().to_string(),
        backup_path: backup_path.display().to_string(),
        renamed: req.rename.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_adopts_with_rename_and_foreign_link_guard() {
        let base = std::env::temp_dir().join(format!("coffer-adopt-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let user_home = base.join("home");
        let paths = CofferPaths::new(user_home.join(".coffer-v2"));
        let claude_skills = user_home.join(".claude/skills");
        let handwritten = claude_skills.join("my-skill");
        fs::create_dir_all(&handwritten).unwrap();
        fs::write(
            handwritten.join("SKILL.md"),
            "---\nname: my-skill\ndescription: hand written\n---\nbody\n",
        )
        .unwrap();
        fs::create_dir_all(paths.vault_dir()).unwrap();
        let unmanaged = scan_unmanaged(&paths, &user_home, Some("claude"));
        assert!(
            unmanaged
                .iter()
                .any(|e| e.dir_name == "my-skill" && e.valid)
        );
        let res = adopt_skill(
            &paths,
            &user_home,
            &AdoptSkillRequest {
                agent: "claude".to_owned(),
                dir_name: "my-skill".to_owned(),
                location: None,
                rename: Some("renamed-skill".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(res.name, "renamed-skill");
        assert!(
            paths
                .vault_dir()
                .join("skills/renamed-skill/SKILL.md")
                .is_file()
        );
        let link = claude_skills.join("renamed-skill");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(Path::new(&res.backup_path).is_dir());
        let after = scan_unmanaged(&paths, &user_home, Some("claude"));
        assert!(!after.iter().any(|e| e.dir_name == "renamed-skill"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_traversal_and_non_normal_dir_names() {
        for bad in ["../escape", "a/b", "/absolute", ".hidden", "a\\b", "", ".."] {
            assert!(validate_dir_name(bad).is_err(), "expected reject: {bad:?}");
        }
        assert!(validate_dir_name("my-skill").is_ok());
        let base =
            std::env::temp_dir().join(format!("coffer-adopt-traversal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let home = base.join("home");
        let paths = CofferPaths::new(home.join(".coffer-v2"));
        fs::create_dir_all(home.join(".claude/skills")).unwrap();
        let err = adopt_skill(
            &paths,
            &home,
            &AdoptSkillRequest {
                agent: "claude".to_owned(),
                dir_name: "../../etc".to_owned(),
                location: None,
                rename: None,
            },
        )
        .unwrap_err();
        assert!(matches!(err, AdoptError::InvalidSkill(_)));
        let _ = fs::remove_dir_all(&base);
    }
}
