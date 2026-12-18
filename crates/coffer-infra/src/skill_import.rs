//! Skill folder validation, multi-skill discovery and local/archive/Git import.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use coffer_app::skill_governance::{SkillNameError, is_archive_path, resolve_import_name};
use coffer_domain::skill_frontmatter::{SkillFrontmatter, parse_skill_frontmatter};
use coffer_domain::skill_git_url::{normalize_subpath, parse_git_url};
use coffer_ipc::{ImportCandidate, ImportedSkill, SkillImportResponse};
use thiserror::Error;

use crate::skill_archive::{TempDirGuard, extract_archive};
use crate::skill_config::{SkillConfigEntry, record_skill_entry};
use crate::skill_git_fetch::{clone_git_source, copy_tree};
pub const MAX_SKILL_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_SKILL_FILES: usize = 10_000;
const MAX_DISCOVERY_DEPTH: usize = 4;
const MAX_DISCOVERY_FOUND: usize = 500;

#[derive(Debug, Error)]
pub enum SkillImportError {
    #[error("skill_source_not_found: {0}")]
    SourceNotFound(String),
    #[error("skill_source_unreachable: {0}")]
    SourceUnreachable(String),
    #[error("invalid_skill: {0}")]
    InvalidSkill(String),
    #[error("skill_already_exists: {0}")]
    AlreadyExists(String),
    #[error("multiple_skills_found: {0}")]
    MultipleSkills(String),
    #[error("invalid_skill_name: {0}")]
    InvalidName(String),
    #[error("import_failed: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Default)]
pub struct SkillValidation {
    pub valid: bool,
    pub name: Option<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    pub ref_name: Option<String>,
    pub subpath: Option<String>,
    pub name: Option<String>,
    pub replace: bool,
    pub dry_run: bool,
    pub yes: bool,
}

/// Validate one skill directory without following unsafe symlinks.
pub fn validate_skill_folder(root: &Path) -> SkillValidation {
    let skill_md = root.join("SKILL.md");
    let meta = match fs::symlink_metadata(&skill_md) {
        Ok(meta) => meta,
        Err(_) => {
            return invalid("missing SKILL.md");
        }
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return invalid("SKILL.md must be a regular file");
    }
    let content = match fs::read_to_string(&skill_md) {
        Ok(c) => c,
        Err(err) => return invalid(&format!("cannot read SKILL.md: {err}")),
    };
    let front = match parse_skill_frontmatter(&content) {
        Ok(f) => f,
        Err(err) => return invalid(&err.to_string()),
    };
    if let Err(reason) = scan_folder_limits(root) {
        return invalid(&reason);
    }
    SkillValidation {
        valid: true,
        name: Some(front.name),
        description: Some(front.description),
        reason: None,
        warnings: front.warnings,
    }
}

fn invalid(reason: &str) -> SkillValidation {
    SkillValidation {
        reason: Some(reason.to_owned()),
        ..Default::default()
    }
}
fn scan_folder_limits(root: &Path) -> Result<(), String> {
    let canonical_root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    let mut queue = VecDeque::from([root.to_path_buf()]);
    let mut files = 0usize;
    let mut bytes = 0u64;
    while let Some(dir) = queue.pop_front() {
        let entries = fs::read_dir(&dir).map_err(|e| e.to_string())?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                let target_meta = fs::metadata(&path).map_err(|_| "broken symlink".to_owned())?;
                if target_meta.is_dir() {
                    return Err("symlink to directory not allowed".to_owned());
                }
                let canonical = fs::canonicalize(&path).map_err(|e| e.to_string())?;
                if !canonical.starts_with(&canonical_root) {
                    return Err("symlink escapes skill root".to_owned());
                }
                files += 1;
                bytes = bytes.saturating_add(target_meta.len());
            } else if meta.is_dir() {
                if entry.file_name() != ".git" {
                    queue.push_back(path);
                }
            } else {
                files += 1;
                bytes = bytes.saturating_add(meta.len());
            }
            if files > MAX_SKILL_FILES {
                return Err(format!("too many files (> {MAX_SKILL_FILES})"));
            }
            if bytes > MAX_SKILL_BYTES {
                return Err(format!("skill folder exceeds {MAX_SKILL_BYTES} bytes"));
            }
        }
    }
    Ok(())
}

/// Find skill folders up to 4 levels deep, skipping junk dependency directories.
#[must_use]
pub fn find_skill_folders(root: &Path) -> Vec<PathBuf> {
    if root.join("SKILL.md").is_file() {
        return vec![root.to_path_buf()];
    }
    let mut found = Vec::new();
    let mut queue = VecDeque::from([(root.to_path_buf(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        if found.len() >= MAX_DISCOVERY_FOUND {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if matches!(
                name.as_str(),
                "__MACOSX" | ".git" | ".github" | "node_modules"
            ) {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            children.push(entry.path());
        }
        children.sort();
        for child in children {
            if child.join("SKILL.md").is_file() {
                found.push(child);
                if found.len() >= MAX_DISCOVERY_FOUND {
                    break;
                }
            } else if depth < MAX_DISCOVERY_DEPTH {
                queue.push_back((child, depth + 1));
            }
        }
    }
    found
}

fn candidate_from(path: &Path, root: &Path) -> ImportCandidate {
    let relative = path
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().into_owned())
        .ok()
        .filter(|rel| !rel.is_empty())
        .unwrap_or_else(|| ".".to_owned());
    let validation = validate_skill_folder(path);
    ImportCandidate {
        relative_path: relative,
        name: validation.name,
        valid: validation.valid,
        description: validation.description,
        reason: validation.reason,
    }
}

/// Import a local folder, archive or Git URL into `vault/skills/`.
pub fn import_skill_source(
    vault_dir: &Path,
    source: &str,
    options: &ImportOptions,
) -> Result<SkillImportResponse, SkillImportError> {
    let source = source.trim();
    if source.is_empty() {
        return Err(SkillImportError::SourceNotFound("empty source".to_owned()));
    }
    let mut _temp_guard: Option<TempDirGuard> = None;
    let mut source_kind = "local";
    let mut source_url: Option<String> = None;
    let mut source_ref: Option<String> = options.ref_name.clone();
    let mut source_subpath: Option<String> = options.subpath.clone();
    let mut source_commit: Option<String> = None;

    let root_path: PathBuf;
    let local_path = Path::new(source);
    let canonical_files = |root: &Path| -> Result<PathBuf, SkillImportError> {
        fs::canonicalize(root).map_err(|e| SkillImportError::Io(e.to_string()))
    };
    if local_path.exists() {
        if local_path.is_file() && is_archive_path(local_path) {
            source_kind = "archive";
            let guard = TempDirGuard::create("skill-archive")
                .map_err(|e| SkillImportError::Io(e.to_string()))?;
            extract_archive(local_path, guard.path())
                .map_err(|e| SkillImportError::InvalidSkill(e.to_string()))?;
            root_path = guard.path().to_path_buf();
            _temp_guard = Some(guard);
        } else if local_path.is_dir() {
            root_path = local_path.to_path_buf();
        } else {
            return Err(SkillImportError::SourceNotFound(source.to_owned()));
        }
    } else {
        let parsed =
            parse_git_url(source).map_err(|e| SkillImportError::SourceNotFound(e.to_string()))?;
        source_kind = "git";
        source_url = Some(parsed.url.clone());
        if source_ref.is_none() {
            source_ref = parsed.git_ref.clone();
        }
        if source_subpath.is_none() {
            source_subpath = parsed.subpath.clone();
        }
        let guard =
            TempDirGuard::create("skill-git").map_err(|e| SkillImportError::Io(e.to_string()))?;
        let commit = clone_git_source(&parsed.url, source_ref.as_deref(), guard.path())?;
        source_commit = Some(commit);
        let _ = fs::remove_dir_all(guard.path().join(".git"));
        root_path = guard.path().to_path_buf();
        _temp_guard = Some(guard);
    }

    let canonical_base =
        fs::canonicalize(&root_path).map_err(|e| SkillImportError::Io(e.to_string()))?;
    let effective_root = if let Some(sub) = source_subpath.clone() {
        let normalized =
            normalize_subpath(&sub).map_err(|e| SkillImportError::InvalidSkill(e.to_string()))?;
        let joined = root_path.join(&normalized);
        let canonical_joined = fs::canonicalize(&joined).map_err(|_| {
            SkillImportError::SourceNotFound(format!("subpath not found: {normalized}"))
        })?;
        if !canonical_joined.starts_with(&canonical_base) {
            return Err(SkillImportError::InvalidSkill(
                "subpath escapes source root".to_owned(),
            ));
        }
        if !canonical_joined.is_dir() {
            return Err(SkillImportError::SourceNotFound(format!(
                "subpath not found: {normalized}"
            )));
        }
        canonical_joined
    } else {
        canonical_base
    };
    let folders = find_skill_folders(&effective_root);
    if folders.is_empty() {
        return Err(SkillImportError::InvalidSkill(
            "no SKILL.md found in source".to_owned(),
        ));
    }
    let candidates: Vec<ImportCandidate> = folders
        .iter()
        .map(|folder| candidate_from(folder, &effective_root))
        .collect();
    if options.dry_run {
        let warnings: Vec<String> = candidates.iter().filter_map(|c| c.reason.clone()).collect();
        return Ok(SkillImportResponse {
            dry_run: true,
            staged: false,
            stage_id: None,
            skills: Vec::new(),
            candidates,
            warnings,
        });
    }
    if folders.len() > 1 && !options.yes {
        let names: Vec<String> = candidates
            .iter()
            .map(|c| format!("{} ({})", c.relative_path, c.name.as_deref().unwrap_or("?")))
            .collect();
        return Err(SkillImportError::MultipleSkills(format!(
            "multiple skills found: {}; pass --yes to import all",
            names.join(", ")
        )));
    }

    let skills_dir = vault_dir.join("skills");
    fs::create_dir_all(&skills_dir).map_err(|e| SkillImportError::Io(e.to_string()))?;
    let mut imported = Vec::new();
    let mut warnings = Vec::new();
    for (folder, candidate) in folders.iter().zip(candidates.iter()) {
        let validation = validate_skill_folder(folder);
        if !validation.valid {
            return Err(SkillImportError::InvalidSkill(format!(
                "{}: {}",
                candidate.relative_path,
                validation.reason.unwrap_or_else(|| "invalid".to_owned())
            )));
        }
        let content = fs::read_to_string(folder.join("SKILL.md"))
            .map_err(|e| SkillImportError::Io(e.to_string()))?;
        let front: SkillFrontmatter = parse_skill_frontmatter(&content)
            .map_err(|e| SkillImportError::InvalidSkill(e.to_string()))?;
        let final_name =
            match resolve_import_name(&front.name, options.name.as_deref(), folders.len() == 1) {
                Ok(name) => name,
                Err(SkillNameError::Invalid) => {
                    let attempted = if folders.len() == 1 {
                        options.name.clone().unwrap_or_else(|| front.name.clone())
                    } else {
                        front.name.clone()
                    };
                    return Err(SkillImportError::InvalidName(attempted));
                }
                Err(SkillNameError::Reserved) => {
                    return Err(SkillImportError::InvalidName(
                        "coffer-guide is generated and cannot be imported".to_owned(),
                    ));
                }
            };
        warnings.extend(validation.warnings.iter().cloned());
        let target = skills_dir.join(&final_name);
        if target.exists() && !options.replace {
            return Err(SkillImportError::AlreadyExists(final_name));
        }
        let staging = skills_dir.join(format!(".tmp-{final_name}"));
        let _ = fs::remove_dir_all(&staging);
        let canonical_folder = canonical_files(folder)?;
        copy_tree(folder, &staging, &canonical_folder)?;
        if target.exists() {
            let backup = TempDirGuard::create("skill-replace")
                .map_err(|e| SkillImportError::Io(e.to_string()))?;
            let backup_path = backup.path().join(&final_name);
            fs::rename(&target, &backup_path).map_err(|e| SkillImportError::Io(e.to_string()))?;
            if let Err(err) = fs::rename(&staging, &target) {
                let _ = fs::rename(&backup_path, &target);
                return Err(SkillImportError::Io(err.to_string()));
            }
        } else if let Err(err) = fs::rename(&staging, &target) {
            let _ = fs::remove_dir_all(&staging);
            return Err(SkillImportError::Io(err.to_string()));
        }
        let entry = SkillConfigEntry {
            name: final_name.clone(),
            enabled: true,
            source_kind: Some(source_kind.to_owned()),
            source: Some(source.to_owned()),
            url: source_url.clone(),
            ref_name: source_ref.clone(),
            subpath: source_subpath.clone(),
            commit: source_commit.clone(),
            original_path: (source_kind == "local").then(|| source.to_owned()),
        };
        record_skill_entry(vault_dir, entry).map_err(|e| SkillImportError::Io(e.to_string()))?;
        imported.push(ImportedSkill {
            name: final_name,
            path: target.display().to_string(),
            source_kind: source_kind.to_owned(),
            source: source.to_owned(),
            warnings: validation.warnings,
        });
    }
    Ok(SkillImportResponse {
        dry_run: false,
        staged: false,
        stage_id: None,
        skills: imported,
        candidates,
        warnings,
    })
}

#[cfg(test)]
#[path = "skill_import_tests.rs"]
mod tests;
