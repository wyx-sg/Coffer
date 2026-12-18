//! Pure skill-governance decisions: archive path safety, naming, link targets
//! and requirement check evaluation (with an injected probe port).

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use coffer_domain::skill_frontmatter::{RESERVED_SKILL_GUIDE, SkillFrontmatter, is_valid_slug};
use coffer_ipc::{RequirementCheck, SkillCheckItem, SkillCheckResponse, SkillRequiresSummary};

/// Probe port implemented by infrastructure for filesystem/PATH/tool lookups.
pub trait SkillRequirementProbe {
    fn find_command(&mut self, command: &str) -> Option<String>;
    fn secret_present(&mut self, secret: &str) -> bool;
    fn tool_available(&mut self, tool: &str) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillNameError {
    Invalid,
    Reserved,
}

pub fn resolve_adopt_name(
    front_name: &str,
    requested_rename: Option<&str>,
) -> Result<String, SkillNameError> {
    let name = requested_rename.unwrap_or(front_name);
    if !is_valid_slug(name) {
        return Err(SkillNameError::Invalid);
    }
    if name == RESERVED_SKILL_GUIDE {
        return Err(SkillNameError::Reserved);
    }
    Ok(name.to_owned())
}

pub fn resolve_import_name(
    front_name: &str,
    requested_name: Option<&str>,
    single_folder: bool,
) -> Result<String, SkillNameError> {
    let name = if single_folder {
        requested_name.unwrap_or(front_name)
    } else {
        front_name
    };
    if !is_valid_slug(name) {
        return Err(SkillNameError::Invalid);
    }
    if name == RESERVED_SKILL_GUIDE {
        return Err(SkillNameError::Reserved);
    }
    Ok(name.to_owned())
}

#[must_use]
pub fn is_archive_path(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name.ends_with(".zip")
        || name.ends_with(".skill")
        || name.ends_with(".tar.gz")
        || name.ends_with(".tgz")
}

#[must_use]
pub fn is_junk_entry(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    normalized.starts_with("__MACOSX/")
        || normalized.contains("/__MACOSX/")
        || normalized == "__MACOSX"
        || normalized.ends_with("/.DS_Store")
        || normalized == ".DS_Store"
}

/// Validate an archive entry path and convert to a safe relative `PathBuf`.
pub fn safe_archive_entry_path(raw: &str) -> Result<Option<PathBuf>, String> {
    if is_junk_entry(raw) {
        return Ok(None);
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("absolute path: {raw}"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2
        && bytes.get(1) == Some(&b':')
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
    {
        return Err(format!("drive-qualified path: {raw}"));
    }
    let mut rel = PathBuf::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(format!("parent traversal: {raw}"));
        }
        rel.push(segment);
    }
    if rel.as_os_str().is_empty() {
        return Ok(None);
    }
    Ok(Some(rel))
}

#[must_use]
pub fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve a symlink's raw target against the link's parent directory.
#[must_use]
pub fn resolve_link_target(link: &Path, target: &Path) -> PathBuf {
    if target.is_absolute() {
        normalize_lexical_path(target)
    } else {
        let base = link.parent().unwrap_or_else(|| Path::new("."));
        normalize_lexical_path(&base.join(target))
    }
}

/// Whether a host skill symlink already points inside Coffer's vault/derived dirs.
#[must_use]
pub fn link_points_into_vault(link: &Path, target: &Path, vault_dir: &Path) -> bool {
    let resolved = resolve_link_target(link, target);
    let vault_skills = normalize_lexical_path(&vault_dir.join("skills"));
    let derived_skills = normalize_lexical_path(
        &vault_dir
            .parent()
            .unwrap_or(vault_dir)
            .join("derived/skills"),
    );
    resolved.starts_with(&vault_skills) || resolved.starts_with(&derived_skills)
}

/// Return the Coffer skill name a resolved symlink target points to, if any.
#[must_use]
pub fn coffer_skill_name_for_target(target: &Path, vault_dir: &Path) -> Option<String> {
    let normalized = normalize_lexical_path(target);
    let vault_skills = normalize_lexical_path(&vault_dir.join("skills"));
    let derived = normalize_lexical_path(
        &vault_dir
            .parent()
            .unwrap_or(vault_dir)
            .join("derived/skills"),
    );
    if let Ok(rel) = normalized.strip_prefix(&vault_skills)
        && let Some(first) = rel.components().next()
    {
        return Some(first.as_os_str().to_string_lossy().into_owned());
    }
    if let Ok(rel) = normalized.strip_prefix(&derived)
        && let Some(first) = rel.components().next()
    {
        return Some(first.as_os_str().to_string_lossy().into_owned());
    }
    None
}

/// Evaluate one skill's requirements using only the injected probe.
#[must_use]
pub fn evaluate_skill_requirements(
    name: &str,
    front: &SkillFrontmatter,
    probe: &mut dyn SkillRequirementProbe,
) -> SkillCheckItem {
    let commands: Vec<RequirementCheck> = front
        .requires
        .commands
        .iter()
        .map(|req| {
            let found = probe.find_command(&req.command);
            RequirementCheck {
                key: req.command.clone(),
                found: found.is_some(),
                detail: found,
            }
        })
        .collect();
    let secrets: Vec<RequirementCheck> = front
        .requires
        .secrets
        .iter()
        .map(|secret| {
            let present = probe.secret_present(secret);
            RequirementCheck {
                key: secret.clone(),
                found: present,
                detail: present.then(|| "present".to_owned()),
            }
        })
        .collect();
    let tools: Vec<RequirementCheck> = front
        .requires
        .tools
        .iter()
        .map(|tool| {
            let found = probe.tool_available(tool);
            RequirementCheck {
                key: tool.clone(),
                found,
                detail: found.then(|| "configured".to_owned()),
            }
        })
        .collect();
    SkillCheckItem {
        name: name.to_owned(),
        valid: true,
        description: front.description.clone(),
        requires: SkillRequiresSummary {
            commands: front
                .requires
                .commands
                .iter()
                .map(|command| command.command.clone())
                .collect(),
            secrets: front.requires.secrets.clone(),
            tools: front.requires.tools.clone(),
        },
        commands,
        secrets,
        tools,
        warnings: front.warnings.clone(),
    }
}

/// Aggregate missing requirements and warnings from per-skill check items.
#[must_use]
pub fn summarize_skill_checks(items: Vec<SkillCheckItem>) -> SkillCheckResponse {
    let mut missing_commands = BTreeSet::new();
    let mut missing_secrets = BTreeSet::new();
    let mut missing_tools = BTreeSet::new();
    let mut warnings = Vec::new();
    for item in &items {
        for check in &item.commands {
            if !check.found {
                missing_commands.insert(check.key.clone());
            }
        }
        for check in &item.secrets {
            if !check.found {
                missing_secrets.insert(check.key.clone());
            }
        }
        for check in &item.tools {
            if !check.found {
                missing_tools.insert(check.key.clone());
            }
        }
        for warning in &item.warnings {
            warnings.push(format!("{}: {warning}", item.name));
        }
    }
    SkillCheckResponse {
        skills: items,
        missing_commands: missing_commands.into_iter().collect(),
        missing_secrets: missing_secrets.into_iter().collect(),
        missing_tools: missing_tools.into_iter().collect(),
        warnings,
    }
}

#[cfg(test)]
#[path = "skill_governance_tests.rs"]
mod tests;
